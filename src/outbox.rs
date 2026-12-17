use reqwest::Client;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub struct Publisher {
    client: Client,
    key: String,
    port: u16,
}

impl Publisher {
    pub fn new(key: String, port: u16) -> reqwest::Result<Self> {
        Ok(Self {
            key,
            port,
            client: Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(4))
                .build()?,
        })
    }

    pub async fn run(self, db: PgPool, shutdown: CancellationToken) {
        loop {
            if shutdown.is_cancelled() {
                break;
            }
            match self.step(&db).await {
                Ok(true) => continue,
                Err(e) => tracing::warn!(error=%e,"outbox delayed"),
                Ok(false) => {}
            }
            tokio::select! {
                _=shutdown.cancelled()=>break,
                _=tokio::time::sleep(Duration::from_millis(250))=>{}
            }
        }
    }

    pub async fn step(&self, db: &PgPool) -> sqlx::Result<bool> {
        // Lease via a short atomic claim. The HTTP call never holds a transaction.
        let next: Option<(Uuid, Value, i32)> = sqlx::query_as(
            "UPDATE outbox SET next_try=now()+interval '15 seconds',attempts=attempts+1
          WHERE id=(SELECT id FROM outbox WHERE delivered_at IS NULL AND next_try<=now()
          ORDER BY next_try LIMIT 1 FOR UPDATE SKIP LOCKED) RETURNING id,event,attempts",
        )
        .fetch_optional(db)
        .await?;
        let Some((id, event, n)) = next else {
            return Ok(false);
        };
        let result = self
            .client
            .post(format!("http://127.0.0.1:{}/v1/events", self.port))
            .bearer_auth(&self.key)
            .header("Idempotency-Key", id.to_string())
            .json(&json!({"endpoint_id":"00000000-0000-0000-0000-000000000001","event":event}))
            .send()
            .await;
        if result.is_ok_and(|r| r.status() == reqwest::StatusCode::ACCEPTED) {
            sqlx::query("UPDATE outbox SET delivered_at=now() WHERE id=$1 AND attempts=$2")
                .bind(id)
                .bind(n)
                .execute(db)
                .await?;
            tracing::info!(%id,n,"relay accepted event");
            Ok(true)
        } else {
            let seconds = 2_f64.powi(n.min(6));
            sqlx::query("UPDATE outbox SET next_try=now()+make_interval(secs=>$3) WHERE id=$1 AND attempts=$2")
                .bind(id).bind(n).bind(seconds).execute(db).await?;
            tracing::warn!(%id,n,"relay not acknowledged");
            Ok(false)
        }
    }
}
