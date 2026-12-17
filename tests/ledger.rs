use ledger::{domain::*, store};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::sync::{Arc, atomic::Ordering};
use uuid::Uuid;
async fn setup() -> (PgPool, String) {
    let url =
        std::env::var("TEST_DATABASE_URL").expect("set TEST_DATABASE_URL to a disposable database");
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .connect(&url)
        .await
        .unwrap();
    sqlx::migrate!().run(&pool).await.unwrap();
    (pool, Uuid::new_v4().to_string())
}
async fn account(pool: &PgPool, t: &str, n: i64) -> AccountId {
    AccountId(
        store::apply(
            pool,
            t,
            &Uuid::new_v4().to_string(),
            Action::Open(Open {
                name: "Test".to_owned(),
                currency: Currency::BRL,
                opening_minor: n,
            }),
        )
        .await
        .unwrap()
        .unwrap(),
    )
}
async fn movement(p: &PgPool, t: &str) -> Movement {
    Movement {
        from_id: account(p, t, 100000).await,
        to_id: account(p, t, 0).await,
        currency: Currency::BRL,
        amount_minor: Money(100),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "runs a full 10k contention test"]
async fn stress() {
    let (pool, t) = setup().await;
    let m = movement(&pool, &t).await;
    let barrier = Arc::new(tokio::sync::Barrier::new(10001));
    let mut jobs = tokio::task::JoinSet::new();
    for i in 0..10000 {
        let (db, tenant, b) = (pool.clone(), t.clone(), barrier.clone());
        jobs.spawn(async move {
            b.wait().await;
            store::apply(&db, &tenant, &format!("stress-{i}"), Action::Transfer(m)).await
        });
    }
    let start = std::time::Instant::now();
    barrier.wait().await;
    let (mut ok, mut denied, mut failed) = (0, 0, 0);
    while let Some(job) = jobs.join_next().await {
        match job.unwrap() {
            Ok(Ok(_)) => ok += 1,
            Ok(Err(Rejection::InsufficientFunds)) => denied += 1,
            other => {
                if failed == 0 {
                    eprintln!("{other:?}");
                }
                failed += 1;
            }
        }
    }
    let buckets = store::LOCK_BUCKETS
        .iter()
        .map(|n| n.load(Ordering::Relaxed))
        .collect::<Vec<_>>();
    println!(
        "tenant={t} elapsed={:?} approved={ok} denied={denied} errors={failed} lock_read_ms_bounds={:?} buckets={buckets:?}",
        start.elapsed(),
        store::LOCK_BOUNDS
    );
    assert_eq!((ok, denied, failed), (1000, 9000, 0));
    let totals:(i64,i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM entries e JOIN transactions t ON e.transfer_id=t.id WHERE t.tenant=$1 AND kind='transfer'),
        (SELECT count(*) FROM outbox o JOIN transactions t ON t.id=o.transfer_id WHERE t.tenant=$1),
        (SELECT posted FROM accounts WHERE id=$2),(SELECT posted FROM accounts WHERE id=$3)")
        .bind(&t).bind(m.from_id).bind(m.to_id).fetch_one(&pool).await.unwrap();
    let min:i64=sqlx::query_scalar("SELECT min(balance)::bigint FROM (SELECT sum(amount_minor) OVER (ORDER BY seq) balance FROM entries WHERE account_id=$1) e")
        .bind(m.from_id).fetch_one(&pool).await.unwrap();
    println!("entries,outbox,source,destination={totals:?} minimum={min}");
    assert_eq!(totals, (2000, 1000, 0, 100000));
    assert_eq!(min, 0);
}

use ledger::api::{app, reconcile};
use tokio::join;

async fn balance(db: &PgPool, id: AccountId) -> (i64, i64) {
    sqlx::query_as("SELECT posted,reserved FROM accounts WHERE id=$1")
        .bind(id)
        .fetch_one(db)
        .await
        .unwrap()
}

#[tokio::test]
async fn concurrent_idempotency_reversals_and_conflicts() {
    let (db, t) = setup().await;
    let m = movement(&db, &t).await;
    let (first, replay) = join!(
        store::apply(&db, &t, "a", Action::Transfer(m)),
        store::apply(&db, &t, "a", Action::Transfer(m))
    );
    let id = TransferId(first.unwrap().unwrap());
    assert_eq!(replay.unwrap(), Ok(id.0));
    assert_eq!(balance(&db, m.from_id).await, (99900, 0));
    let different = Movement {
        amount_minor: Money(1),
        ..m
    };
    assert_eq!(
        store::apply(&db, &t, "a", Action::Transfer(different))
            .await
            .unwrap(),
        Err(Rejection::KeyConflict)
    );
    let (a, b) = join!(
        store::apply(&db, &t, "revA", Action::Reverse(id)),
        store::apply(&db, &t, "revB", Action::Reverse(id))
    );
    let decisions = [a.unwrap(), b.unwrap()];
    assert!(decisions.contains(&Err(Rejection::AlreadyReversed)));
    assert_eq!(decisions.iter().filter(|x| x.is_ok()).count(), 1);
    assert_eq!(balance(&db, m.from_id).await, (100000, 0));
    assert_eq!(reconcile(&db, &t).await.unwrap()["ok"], true);
}

#[tokio::test]
async fn capture_release_race_and_reservation() {
    let (db, t) = setup().await;
    let m = movement(&db, &t).await;
    let id = store::apply(&db, &t, "a", Action::Hold(m))
        .await
        .unwrap()
        .unwrap();
    let all = Movement {
        amount_minor: Money(100000),
        ..m
    };
    assert_eq!(
        store::apply(&db, &t, "all", Action::Transfer(all))
            .await
            .unwrap(),
        Err(Rejection::InsufficientFunds)
    );
    let (a, b) = join!(
        store::apply(&db, &t, "capture", Action::Capture(id)),
        store::apply(&db, &t, "release", Action::Release(id))
    );
    let decisions = [a.unwrap(), b.unwrap()];
    assert!(decisions.contains(&Err(Rejection::AlreadyFinal)));
    assert_eq!(decisions.iter().filter(|x| x.is_ok()).count(), 1);
    assert_eq!(
        balance(&db, m.from_id).await,
        (if decisions[0].is_ok() { 99900 } else { 100000 }, 0)
    );
    assert_eq!(reconcile(&db, &t).await.unwrap()["ok"], true);
}

#[tokio::test]
async fn tenant_currency_and_opposite_transfers() {
    let (db, t) = setup().await;
    let m = movement(&db, &t).await;
    assert_eq!(
        store::apply(&db, "other", &t, Action::Transfer(m))
            .await
            .unwrap(),
        Err(Rejection::Missing)
    );
    let bad = Movement {
        currency: Currency::USD,
        ..m
    };
    assert_eq!(
        store::apply(&db, &t, "bad", Action::Transfer(bad))
            .await
            .unwrap(),
        Err(Rejection::CurrencyMismatch)
    );
    store::apply(&db, &t, "fund", Action::Transfer(m))
        .await
        .unwrap()
        .unwrap();
    let back = Movement {
        from_id: m.to_id,
        to_id: m.from_id,
        ..m
    };
    let (a, b) = join!(
        store::apply(&db, &t, "right", Action::Transfer(m)),
        store::apply(&db, &t, "left", Action::Transfer(back))
    );
    a.unwrap().unwrap();
    b.unwrap().unwrap();
    assert_eq!(balance(&db, m.from_id).await, (99900, 0));
    assert_eq!(reconcile(&db, &t).await.unwrap()["ok"], true);
}

#[tokio::test]
async fn journal_integrity_rollback_and_drift_detection() {
    let (db, t) = setup().await;
    let m = movement(&db, &t).await;
    let mut tx = db.begin().await.unwrap();
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO transactions(id,tenant,from_id,to_id,currency,amount_minor,kind) VALUES($1,$2,$3,$4,'BRL',100,'transfer')")
        .bind(id).bind(&t).bind(m.from_id).bind(m.to_id).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO entries(transfer_id,tenant,currency,account_id,amount_minor) VALUES($1,$2,'BRL',$3,-100)")
        .bind(id).bind(&t).bind(m.from_id).execute(&mut *tx).await.unwrap();
    assert!(tx.commit().await.is_err());
    assert_eq!(reconcile(&db, &t).await.unwrap()["ok"], true);
    assert!(
        sqlx::query("UPDATE entries SET amount_minor=1 WHERE tenant=$1")
            .bind(&t)
            .execute(&db)
            .await
            .is_err()
    );
    sqlx::query("UPDATE accounts SET posted=posted+5 WHERE id=$1")
        .bind(m.from_id)
        .execute(&db)
        .await
        .unwrap();
    let report = reconcile(&db, &t).await.unwrap();
    assert_eq!(report["ok"], false);
    assert_eq!(report["issues"][0]["posted_diff"], 5);
}

#[tokio::test]
async fn api_auth_schema_payload_limits() {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;
    let (db, _) = setup().await;
    let router = app(db, "test-local-only-token".to_owned());
    let req = |method: &str, path: &str, key: &str, body: &str| {
        Request::builder()
            .method(method)
            .uri(path)
            .header("Authorization", format!("Bearer {key}"))
            .header("Content-Type", "application/json")
            .body(Body::from(body.to_owned()))
            .unwrap()
    };
    for (method, path, key, body, status) in [
        ("GET", "/openapi.json", "", "", 200),
        ("GET", "/health/ready", "", "", 200),
        ("GET", "/v1/accounts", "wrong", "", 401),
        ("GET", "/v1/accounts", "test-local-only-token", "", 200),
        (
            "POST",
            "/v1/accounts",
            "test-local-only-token",
            r#"{"name":"test","currency":"USD"}"#,
            400,
        ),
        (
            "POST",
            "/v1/accounts",
            "test-local-only-token",
            r#"{"name":"test","currency":"USD","tenant":"spoof"}"#,
            422,
        ),
        (
            "POST",
            "/v1/accounts",
            "test-local-only-token",
            &"0".repeat(8193),
            413,
        ),
    ] {
        let response = router
            .clone()
            .oneshot(req(method, path, key, body))
            .await
            .unwrap();
        assert_eq!(response.status(), status, "{path}");
    }
}

// Compare generated sequences with an independent two-wallet model after each operation.
#[test]
fn generated_hold_lifecycle() {
    use proptest::test_runner::{Config, TestRunner};
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (db, _) = runtime.block_on(setup());
    let strategy = proptest::collection::vec((0u8..=3, 1i64..=50000), 5..21);
    TestRunner::new(Config {
        cases: 12,
        ..Config::default()
    })
    .run(&strategy, |steps| {
        runtime.block_on(async {
            let t = Uuid::new_v4().to_string();
            let m = movement(&db, &t).await;
            let (mut total, mut reserved) = (100000i64, 0i64);
            let mut active = Vec::new();
            let mut posted = Vec::new();
            for (i, (op, value)) in steps.into_iter().enumerate() {
                let key = i.to_string();
                match op {
                    1 | 2 if !active.is_empty() => {
                        let (id, amount) = active.pop().unwrap();
                        let action = if op == 1 {
                            Action::Capture(id)
                        } else {
                            Action::Release(id)
                        };
                        let result = store::apply(&db, &t, &key, action).await.unwrap().unwrap();
                        reserved -= amount;
                        if op == 1 {
                            total -= amount;
                            posted.push((TransferId(result), amount))
                        }
                    }
                    3 if !posted.is_empty() => {
                        let (id, amount) = posted.pop().unwrap();
                        store::apply(&db, &t, &key, Action::Reverse(id))
                            .await
                            .unwrap()
                            .unwrap();
                        total += amount;
                    }
                    _ => {
                        let req = Movement {
                            amount_minor: Money(value),
                            ..m
                        };
                        let result = store::apply(&db, &t, &key, Action::Hold(req))
                            .await
                            .unwrap();
                        if total - reserved >= value {
                            reserved += value;
                            active.push((result.unwrap(), value))
                        } else {
                            proptest::prop_assert_eq!(result, Err(Rejection::InsufficientFunds))
                        }
                    }
                }
                proptest::prop_assert_eq!(balance(&db, m.from_id).await, (total, reserved));
                proptest::prop_assert_eq!(balance(&db, m.to_id).await, (100000 - total, 0));
            }
            Ok(())
        })
    })
    .unwrap()
}
