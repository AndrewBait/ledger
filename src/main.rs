use anyhow::{Context, Result, ensure};
use ledger::{api::app, domain::*, outbox::Publisher, store::apply};
use std::{env, time::Duration};
use tokio_util::sync::CancellationToken;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt().init();
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(8)
        .acquire_timeout(Duration::from_secs(8))
        .connect(&env::var("DATABASE_URL")?)
        .await?;
    sqlx::migrate!().run(&pool).await?;
    let key = env::var("API_KEY").context("set API_KEY")?;
    ensure!(
        key.len() >= 16 && key.bytes().all(|c| c.is_ascii_graphic()),
        "set a strong visible ASCII API_KEY (16+ characters)"
    );
    if env::var("SEED_DEMO").as_deref() == Ok("1") {
        for (name, opening_minor) in [("Aurora", 100000), ("Atlas", 50000)] {
            apply(
                &pool,
                "demo",
                &format!("seed-{name}"),
                Action::Open(Open {
                    name: name.to_owned(),
                    currency: Currency::BRL,
                    opening_minor,
                }),
            )
            .await??;
        }
    }
    let port: u16 = env::var("LEDGER_PORT")
        .unwrap_or_else(|_| "8102".into())
        .parse()?;
    let tcp = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let shutdown = CancellationToken::new();
    let worker = if let Ok(k) = env::var("RELAY_API_KEY") {
        let port = env::var("RELAY_PORT")
            .unwrap_or_else(|_| "8101".into())
            .parse()?;
        let publisher = Publisher::new(k, port)?;
        let token = shutdown.clone();
        let db = pool.clone();
        Some(tokio::spawn(async move { publisher.run(db, token).await }))
    } else {
        None
    };
    tracing::info!(port, "ledger listening on localhost");
    axum::serve(tcp, app(pool, key))
        .with_graceful_shutdown(async {
            let mut term =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                    .expect("signal");
            tokio::select! {_=term.recv()=>{},_=tokio::signal::ctrl_c()=>{}}
        })
        .await?;
    shutdown.cancel();
    if let Some(job) = worker {
        job.await?
    }
    Ok(())
}
