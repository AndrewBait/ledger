use crate::domain::*;
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool, types::Json};
use std::{
    sync::atomic::{AtomicU64, Ordering::Relaxed},
    time::Instant,
};
use uuid::Uuid;

type Db<T> = Result<T, sqlx::Error>;
pub static LOCK_BUCKETS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
pub const LOCK_BOUNDS: [u64; 6] = [1, 5, 20, 100, 500, u64::MAX];

/// The decision and all its side effects live in one transaction. A conflicting
/// unique insert waits for the original transaction before reading its decision.
pub async fn apply(pool: &PgPool, tenant: &str, key: &str, action: Action) -> Db<Decision> {
    let op = action.operation();
    let digest =
        Sha256::digest(serde_json::to_vec(&action).expect("serializable command")).to_vec();
    let mut tx = pool.begin().await?;
    let fresh=sqlx::query("INSERT INTO decisions(tenant,operation,key,digest) VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING")
        .bind(tenant).bind(op).bind(key).bind(&digest).execute(&mut *tx).await?.rows_affected()>0;
    if !fresh {
        let (previous, Json(result)): (Vec<u8>, Json<Decision>) = sqlx::query_as(
            "SELECT digest,result FROM decisions WHERE tenant=$1 AND operation=$2 AND key=$3",
        )
        .bind(tenant)
        .bind(op)
        .bind(key)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        return Ok(if previous == digest {
            result
        } else {
            Err(Rejection::KeyConflict)
        });
    }
    let result = match action {
        Action::Open(request) => open(&mut tx, tenant, request).await?,
        Action::Transfer(m) => execute(&mut tx, tenant, m, Mode::Transfer).await?,
        Action::Hold(m) => execute(&mut tx, tenant, m, Mode::Reserve).await?,
        Action::Release(id) => finish(&mut tx, tenant, id, false).await?,
        Action::Capture(id) => finish(&mut tx, tenant, id, true).await?,
        Action::Reverse(id) => reverse(&mut tx, tenant, id).await?,
    };
    sqlx::query("UPDATE decisions SET result=$4 WHERE tenant=$1 AND operation=$2 AND key=$3")
        .bind(tenant)
        .bind(op)
        .bind(key)
        .bind(Json(result))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(result)
}

async fn open(db: &mut PgConnection, tenant: &str, o: Open) -> Db<Decision> {
    if !(0..=MAX_MINOR).contains(&o.opening_minor) {
        return Ok(Err(Rejection::InvalidAmount));
    }
    if !(1..=80).contains(&o.name.trim().chars().count()) || o.name.chars().any(char::is_control) {
        return Ok(Err(Rejection::InvalidName));
    }
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO accounts(id,tenant,name,currency) VALUES($1,$2,$3,$4)")
        .bind(id)
        .bind(tenant)
        .bind(o.name.trim())
        .bind(o.currency)
        .execute(&mut *db)
        .await?;
    if o.opening_minor > 0 {
        let contra = Uuid::new_v4();
        sqlx::query("INSERT INTO accounts(id,tenant,name,currency,system_account) VALUES($1,$2,'Demo funding',$3,true)")
            .bind(contra).bind(tenant).bind(o.currency).execute(&mut *db).await?;
        post(
            db,
            tenant,
            Movement {
                from_id: AccountId(contra),
                to_id: AccountId(id),
                amount_minor: Money(o.opening_minor),
                currency: o.currency,
            },
            "opening",
            None,
            None,
        )
        .await?;
    }
    Ok(Ok(id))
}

async fn reverse(db: &mut PgConnection, tenant: &str, id: TransferId) -> Db<Decision> {
    // Lock the original first so two reversals cannot both pass the precondition.
    let movement = sqlx::query_as::<_, Movement>(
        "SELECT from_id AS to_id,to_id AS from_id,currency,amount_minor FROM transactions
        WHERE id=$1 AND tenant=$2 AND kind IN ('transfer','capture') FOR UPDATE",
    )
    .bind(id)
    .bind(tenant)
    .fetch_optional(&mut *db)
    .await?;
    let Some(m) = movement else {
        return Ok(Err(Rejection::InvalidReversal));
    };
    if sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT FROM transactions WHERE reversal_of=$1)")
        .bind(id)
        .fetch_one(&mut *db)
        .await?
    {
        return Ok(Err(Rejection::AlreadyReversed));
    }
    execute(db, tenant, m, Mode::Reverse(id)).await
}

async fn finish(db: &mut PgConnection, tenant: &str, id: Uuid, capture: bool) -> Db<Decision> {
    let movement = sqlx::query_as::<_, Movement>(
        "SELECT * FROM holds WHERE id=$1 AND tenant=$2 AND status='active' FOR UPDATE",
    )
    .bind(id)
    .bind(tenant)
    .fetch_optional(&mut *db)
    .await?;
    let Some(m) = movement else {
        return Ok(Err(Rejection::AlreadyFinal));
    };
    execute(
        db,
        tenant,
        m,
        if capture {
            Mode::Capture(id)
        } else {
            Mode::Release(id)
        },
    )
    .await
}

#[derive(Clone, Copy)]
enum Mode {
    Reserve,
    Release(Uuid),
    Capture(Uuid),
    Transfer,
    Reverse(TransferId),
}

async fn execute(db: &mut PgConnection, tenant: &str, m: Movement, mode: Mode) -> Db<Decision> {
    if m.from_id == m.to_id {
        return Ok(Err(Rejection::SameAccount));
    }
    let start = Instant::now();
    let accounts = sqlx::query_as::<_, (AccountId, String, i64, i64)>(
        "SELECT id,currency,posted,reserved FROM accounts
        WHERE id IN ($1,$2) AND tenant=$3 AND NOT system_account ORDER BY id FOR UPDATE",
    )
    .bind(m.from_id)
    .bind(m.to_id)
    .bind(tenant)
    .fetch_all(&mut *db)
    .await?;
    let wait = start.elapsed().as_micros();
    for (bucket, bound) in LOCK_BUCKETS.iter().zip(LOCK_BOUNDS) {
        if wait <= u128::from(bound) * 1000 {
            bucket.fetch_add(1, Relaxed);
            break;
        }
    }
    if accounts.len() != 2 {
        return Ok(Err(Rejection::Missing));
    }
    let (from, to) = if accounts[0].0 == m.from_id {
        (&accounts[0], &accounts[1])
    } else {
        (&accounts[1], &accounts[0])
    };
    if from.1 != to.1 || from.1 != format!("{:?}", m.currency) {
        return Ok(Err(Rejection::CurrencyMismatch));
    }
    let finishing = matches!(mode, Mode::Capture(_) | Mode::Release(_));
    let available = if finishing { from.3 } else { from.2 - from.3 };
    if let Err(e) = validate(
        m,
        available,
        to.2,
        !matches!(mode, Mode::Reserve | Mode::Release(_)),
    ) {
        return Ok(Err(e));
    }
    // All business rejections precede writes. Technical errors roll back the full transaction.
    match mode {
        Mode::Reserve => {
            let id = Uuid::new_v4();
            sqlx::query("INSERT INTO holds(id,tenant,from_id,to_id,amount_minor,currency) VALUES($1,$2,$3,$4,$5,$6)")
                .bind(id).bind(tenant).bind(m.from_id).bind(m.to_id).bind(m.amount_minor).bind(m.currency).execute(&mut *db).await?;
            sqlx::query("UPDATE accounts SET reserved=reserved+$1 WHERE id=$2")
                .bind(m.amount_minor)
                .bind(m.from_id)
                .execute(&mut *db)
                .await?;
            Ok(Ok(id))
        }
        Mode::Release(id) | Mode::Capture(id) => {
            let release = matches!(mode, Mode::Release(_));
            sqlx::query("UPDATE holds SET status=$1 WHERE id=$2")
                .bind(if release { "released" } else { "captured" })
                .bind(id)
                .execute(&mut *db)
                .await?;
            sqlx::query("UPDATE accounts SET reserved=reserved-$1 WHERE id=$2")
                .bind(m.amount_minor)
                .bind(m.from_id)
                .execute(&mut *db)
                .await?;
            if release {
                return Ok(Ok(id));
            }
            post(db, tenant, m, "capture", None, Some(id)).await.map(Ok)
        }
        Mode::Reverse(id) => post(db, tenant, m, "reversal", Some(id), None)
            .await
            .map(Ok),
        Mode::Transfer => post(db, tenant, m, "transfer", None, None).await.map(Ok),
    }
}

async fn post(
    db: &mut PgConnection,
    tenant: &str,
    m: Movement,
    kind: &str,
    original: Option<TransferId>,
    hold: Option<Uuid>,
) -> Db<Uuid> {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO transactions(id,tenant,from_id,to_id,amount_minor,currency,kind,reversal_of,hold_id)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)")
        .bind(id).bind(tenant).bind(m.from_id).bind(m.to_id).bind(m.amount_minor).bind(m.currency)
        .bind(kind).bind(original).bind(hold).execute(&mut *db).await?;
    sqlx::query(
        "INSERT INTO entries(transfer_id,tenant,currency,account_id,amount_minor)
        VALUES($1,$2,$3,$4,-($6::bigint)),($1,$2,$3,$5,$6)",
    )
    .bind(id)
    .bind(tenant)
    .bind(m.currency)
    .bind(m.from_id)
    .bind(m.to_id)
    .bind(m.amount_minor)
    .execute(&mut *db)
    .await?;
    sqlx::query("UPDATE accounts SET posted=posted+CASE WHEN id=$1 THEN -($3::bigint) ELSE $3 END WHERE id IN ($1,$2)")
        .bind(m.from_id).bind(m.to_id).bind(m.amount_minor).execute(&mut *db).await?;
    if kind != "opening" {
        let event_id = Uuid::new_v4();
        let event = json!({"event_id":event_id,"type":if kind=="reversal"{"transfer.reversed.v1"}else{"transfer.completed.v1"},
            "data":{"transfer_id":id,"amount_minor":m.amount_minor,"currency":m.currency,"reversal_of":original}});
        sqlx::query("INSERT INTO outbox(id,transfer_id,event) SELECT $1,$2,$3::jsonb || jsonb_build_object('occurred_at',created_at) FROM transactions WHERE id=$2")
            .bind(event_id)
            .bind(id)
            .bind(event)
            .execute(&mut *db)
            .await?;
    }
    Ok(id)
}
