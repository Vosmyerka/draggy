use std::net::SocketAddr;
use std::path::PathBuf;

use draggy_server::{ServerConfig, start_server};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let bind_addr: SocketAddr = std::env::var("DRAGGY_BIND")
        .unwrap_or_else(|_| "0.0.0.0:7878".into())
        .parse()
        .expect("valid DRAGGY_BIND socket address");
    let db_path = PathBuf::from(
        std::env::var("DRAGGY_DB").unwrap_or_else(|_| "draggy.db".into()),
    );
    let discord_webhook = std::env::var("DRAGGY_DISCORD_WEBHOOK").ok();

    let handle = start_server(ServerConfig {
        bind_addr,
        db_path,
        discord_webhook,
    })
    .await
    .expect("failed to start DRAGGY server");

    tracing::info!("DRAGGY Live Timing server listening on ws://{}/ws", handle.local_addr);

    tokio::signal::ctrl_c()
        .await
        .expect("failed to listen for Ctrl+C");
    tracing::info!("Shutting down DRAGGY server...");
    handle.shutdown();
}
