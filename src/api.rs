use crate::{domain::*, store};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use subtle::ConstantTimeEq;
use utoipa::{
    Modify, OpenApi,
    openapi::security::{Http, HttpAuthScheme, SecurityScheme},
};

use uuid::Uuid;

type Reply = Result<Json<Value>, Failure>;
struct Failure(StatusCode, Value);

impl From<sqlx::Error> for Failure {
    fn from(e: sqlx::Error) -> Self {
        tracing::error!(error=%e,"database failure");
        Self(
            StatusCode::SERVICE_UNAVAILABLE,
            json!("database_unavailable"),
        )
    }
}
impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":self.1}))).into_response()
    }
}
#[derive(Clone)]
struct Tenant(&'static str);

async fn authorize(State(key): State<String>, mut req: Request, next: Next) -> Response {
    let token = req
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .unwrap_or_default();
    if token.is_empty() || !bool::from(key.as_bytes().ct_eq(token.as_bytes())) {
        return Failure(StatusCode::UNAUTHORIZED, json!("unauthorized")).into_response();
    }
    req.extensions_mut().insert(Tenant("demo"));
    let mut res = next.run(req).await;
    res.headers_mut()
        .insert("cache-control", "no-store".parse().unwrap());
    res
}

async fn mutate(db: PgPool, tenant: Tenant, h: HeaderMap, a: Action) -> Reply {
    let key = h
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.trim().is_empty() && v.len() <= 128)
        .ok_or_else(|| Failure(StatusCode::BAD_REQUEST, json!("idempotency_key_required")))?;
    let op = a.operation();
    let started = std::time::Instant::now();
    let decision = store::apply(&db, tenant.0, key, a).await?;
    tracing::debug!(
        op,
        elapsed_ms = started.elapsed().as_millis(),
        "decision persisted"
    );
    match decision {
        Ok(id) => Ok(Json(json!({"id":id}))),
        Err(e) => Err(Failure(
            match e {
                Rejection::KeyConflict | Rejection::AlreadyFinal | Rejection::AlreadyReversed => {
                    StatusCode::CONFLICT
                }
                Rejection::Missing => StatusCode::NOT_FOUND,
                _ => StatusCode::UNPROCESSABLE_ENTITY,
            },
            json!(e),
        )),
    }
}

#[utoipa::path(post,path="/v1/accounts",request_body=Open,params(("Idempotency-Key"=String,Header)),security(("bearer"=[])),
responses((status=200,description="Persisted decision with id"),(status=409,description="Key or state conflict"),(status=422,description="Business rule rejection")))]
async fn open(
    State(db): State<PgPool>,
    Extension(tenant): Extension<Tenant>,
    h: HeaderMap,
    Json(body): Json<Open>,
) -> Reply {
    mutate(db, tenant, h, Action::Open(body)).await
}

#[utoipa::path(post,path="/v1/transfers",request_body=Movement,params(("Idempotency-Key"=String,Header)),security(("bearer"=[])),
responses((status=200,description="Persisted decision with id"),(status=409,description="Key or state conflict"),(status=422,description="Business rule rejection")))]
async fn transfer(
    State(db): State<PgPool>,
    Extension(tenant): Extension<Tenant>,
    h: HeaderMap,
    Json(body): Json<Movement>,
) -> Reply {
    mutate(db, tenant, h, Action::Transfer(body)).await
}

#[utoipa::path(post,path="/v1/holds",request_body=Movement,params(("Idempotency-Key"=String,Header)),security(("bearer"=[])),
responses((status=200,description="Persisted decision with id"),(status=409,description="Key or state conflict"),(status=422,description="Business rule rejection")))]
async fn reserve(
    State(db): State<PgPool>,
    Extension(tenant): Extension<Tenant>,
    h: HeaderMap,
    Json(body): Json<Movement>,
) -> Reply {
    mutate(db, tenant, h, Action::Hold(body)).await
}

#[utoipa::path(post,path="/v1/holds/{id}/capture",params(("Idempotency-Key"=String,Header)),security(("bearer"=[])),
responses((status=200,description="Persisted decision with id"),(status=409,description="Key or state conflict"),(status=422,description="Business rule rejection")))]
async fn capture(
    State(db): State<PgPool>,
    Extension(tenant): Extension<Tenant>,
    h: HeaderMap,
    Path(id): Path<Uuid>,
) -> Reply {
    mutate(db, tenant, h, Action::Capture(id)).await
}

#[utoipa::path(post,path="/v1/holds/{id}/release",params(("Idempotency-Key"=String,Header)),security(("bearer"=[])),
responses((status=200,description="Persisted decision with id"),(status=409,description="Key or state conflict"),(status=422,description="Business rule rejection")))]
async fn release(
    State(db): State<PgPool>,
    Extension(tenant): Extension<Tenant>,
    h: HeaderMap,
    Path(id): Path<Uuid>,
) -> Reply {
    mutate(db, tenant, h, Action::Release(id)).await
}

#[utoipa::path(post,path="/v1/transfers/{id}/reversals",params(("Idempotency-Key"=String,Header)),security(("bearer"=[])),
responses((status=200,description="Persisted decision with id"),(status=409,description="Key or state conflict"),(status=422,description="Business rule rejection")))]
async fn reverse(
    State(db): State<PgPool>,
    Extension(tenant): Extension<Tenant>,
    h: HeaderMap,
    Path(id): Path<Uuid>,
) -> Reply {
    mutate(db, tenant, h, Action::Reverse(TransferId(id))).await
}

async fn list(db: PgPool, t: Tenant, sql: &'static str) -> Reply {
    let rows = sqlx::query_scalar::<_, Value>(sql)
        .bind(t.0)
        .fetch_all(&db)
        .await?;
    Ok(Json(Value::Array(rows)))
}

#[utoipa::path(get,path="/v1/accounts",security(("bearer"=[])), responses((status=200,description="Wallet balances in minor units")))]
async fn accounts(State(db): State<PgPool>, Extension(t): Extension<Tenant>) -> Reply {
    list(db,t,"SELECT to_jsonb(a) FROM (SELECT id,name,currency,posted,reserved,posted-reserved AS available
        FROM accounts WHERE tenant=$1 AND NOT system_account ORDER BY created_at,id) a").await
}

#[utoipa::path(get,path="/v1/transfers",security(("bearer"=[])), responses((status=200,description="Last 100 transfers and outbox state")))]
async fn transfers(State(db): State<PgPool>, Extension(t): Extension<Tenant>) -> Reply {
    list(db,t,"SELECT to_jsonb(a) FROM (SELECT t.id,t.from_id,t.to_id,t.amount_minor,t.currency,t.kind,t.created_at,t.reversal_of,
        o.id AS event_id,o.delivered_at IS NOT NULL AS delivered, o.attempts,
        EXISTS(SELECT FROM transactions r WHERE r.reversal_of=t.id) AS reversed
        FROM transactions t JOIN outbox o ON o.transfer_id=t.id WHERE t.tenant=$1 ORDER BY t.created_at DESC,t.id LIMIT 100) a").await
}

#[utoipa::path(get,path="/v1/holds",security(("bearer"=[])), responses((status=200,description="All active holds and history")))]
async fn holds(State(db): State<PgPool>, Extension(t): Extension<Tenant>) -> Reply {
    list(
        db,
        t,
        "SELECT to_jsonb(h)-'tenant' FROM holds h WHERE tenant=$1 ORDER BY created_at DESC,id",
    )
    .await
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in=Query)]
struct Cursor {
    before: Option<i64>,
}

#[utoipa::path(get,path="/v1/accounts/{id}/entries",params(Cursor),security(("bearer"=[])), responses((status=200,description="50 rows. Use last seq as before for next page.")))]
async fn entries(
    State(db): State<PgPool>,
    Extension(t): Extension<Tenant>,
    Path(id): Path<Uuid>,
    Query(cursor): Query<Cursor>,
) -> Reply {
    let rows=sqlx::query_scalar::<_,Value>("SELECT to_jsonb(s) FROM (SELECT e.seq,e.transfer_id,e.amount_minor,e.currency,t.kind,t.created_at
        FROM entries e JOIN transactions t ON t.id=e.transfer_id JOIN accounts a ON e.account_id=a.id
        WHERE e.tenant=$1 AND e.account_id=$2 AND NOT a.system_account AND e.seq<$3
        ORDER BY seq DESC LIMIT 50) s")
        .bind(t.0).bind(id).bind(cursor.before.unwrap_or(i64::MAX)).fetch_all(&db).await?;
    Ok(Json(Value::Array(rows)))
}

#[utoipa::path(get,path="/v1/reconciliation",security(("bearer"=[])), responses((status=200,description="Single snapshot reconciliation and pending events")))]
async fn reconciliation(State(db): State<PgPool>, Extension(t): Extension<Tenant>) -> Reply {
    Ok(Json(reconcile(&db, t.0).await?))
}

pub async fn reconcile(db: &PgPool, t: &str) -> sqlx::Result<Value> {
    sqlx::query_scalar(r#"
      WITH balances AS (
         SELECT account_id,sum(amount_minor) balance FROM entries WHERE tenant=$1 GROUP BY account_id
      ), active AS (
         SELECT from_id,sum(amount_minor) held FROM holds WHERE tenant=$1 AND status='active' GROUP BY from_id
      ), issues AS (
         SELECT jsonb_build_object('account_id',a.id,'currency',a.currency,
             'posted_diff', a.posted-coalesce(b.balance,0),'reserved_diff',a.reserved-coalesce(h.held,0)) issue
         FROM accounts a LEFT JOIN balances b ON a.id=b.account_id LEFT JOIN active h ON a.id=h.from_id
         WHERE a.tenant=$1 AND (a.posted<>coalesce(b.balance,0) OR a.reserved<>coalesce(h.held,0))
         UNION ALL
         SELECT jsonb_build_object('transaction_id',t.id,'currency',t.currency)
         FROM transactions t LEFT JOIN entries e ON e.transfer_id=t.id WHERE t.tenant=$1
         GROUP BY t.id HAVING count(e.seq)<>2 OR sum(e.amount_minor)<>0
      )
      SELECT jsonb_build_object('ok',count(*)=0,'issues',coalesce(jsonb_agg(issue),'[]'::jsonb),
         'pending_events',(SELECT count(*) FROM outbox o JOIN transactions t ON o.transfer_id=t.id
                          WHERE t.tenant=$1 AND o.delivered_at IS NULL)) FROM issues
    "#).bind(t).fetch_one(db).await
}

async fn ready(State(db): State<PgPool>) -> StatusCode {
    if sqlx::query("SELECT id FROM accounts LIMIT 0")
        .execute(&db)
        .await
        .is_ok()
    {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    }
}

async fn metrics(State(db): State<PgPool>) -> Result<String, Failure> {
    let (pending, done): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE delivered_at IS NULL),count(delivered_at) FROM outbox",
    )
    .fetch_one(&db)
    .await?;
    let mut out =
        format!("ledger_outbox_pending {pending}\nledger_outbox_published_total {done}\n");
    let mut n = 0;
    for (bucket, bound) in store::LOCK_BUCKETS.iter().zip(store::LOCK_BOUNDS) {
        n += bucket.load(std::sync::atomic::Ordering::Relaxed);
        let label = if bound == u64::MAX {
            "+Inf".to_owned()
        } else {
            bound.to_string()
        };
        out += &format!("ledger_lock_read_ms_bucket{{le=\"{label}\"}} {n}\n");
    }
    Ok(out)
}

struct Security;
impl Modify for Security {
    fn modify(&self, api: &mut utoipa::openapi::OpenApi) {
        api.components.get_or_insert_default().add_security_scheme(
            "bearer",
            SecurityScheme::Http(Http::new(HttpAuthScheme::Bearer)),
        );
    }
}
#[derive(OpenApi)]
#[openapi(paths(open,transfer,reserve,capture,release,reverse,accounts,transfers,holds,entries,reconciliation),modifiers(&Security))]
struct Docs;

pub fn app(db: PgPool, key: String) -> Router {
    Router::new()
        .route("/v1/accounts", get(accounts).post(open))
        .route("/v1/accounts/{id}/entries", get(entries))
        .route("/v1/transfers", get(transfers).post(transfer))
        .route("/v1/transfers/{id}/reversals", axum::routing::post(reverse))
        .route("/v1/holds", get(holds).post(reserve))
        .route("/v1/holds/{id}/capture", axum::routing::post(capture))
        .route("/v1/holds/{id}/release", axum::routing::post(release))
        .route("/v1/reconciliation", get(reconciliation))
        .route("/metrics", get(metrics))
        .route_layer(middleware::from_fn_with_state(key, authorize))
        .layer(DefaultBodyLimit::max(8192))
        .layer(tower::limit::ConcurrencyLimitLayer::new(64))
        .route("/health/live", get(|| async { StatusCode::OK }))
        .route("/health/ready", get(ready))
        .route("/openapi.json", get(|| async { Json(Docs::openapi()) }))
        .route(
            "/docs",
            get(|| async {
                axum::response::Redirect::temporary(
                    if std::env::var("LEDGER_STANDALONE").as_deref() == Ok("1") {
                        "http://127.0.0.1:8332/ledger/docs"
                    } else {
                        "http://127.0.0.1:8310/ledger/docs"
                    },
                )
            }),
        )
        .with_state(db)
}
