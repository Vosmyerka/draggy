pub mod db;
pub mod discord;
pub mod state;
pub mod timing;
pub mod ws;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use draggy_core::RoomPhase;
use tokio::sync::oneshot;
use tower_http::cors::CorsLayer;

use crate::db::Database;
use crate::state::AppState;

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub bind_addr: SocketAddr,
    pub db_path: PathBuf,
    pub discord_webhook: Option<String>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind_addr: "0.0.0.0:7878".parse().unwrap(),
            db_path: PathBuf::from("draggy.db"),
            discord_webhook: None,
        }
    }
}

pub struct ServerHandle {
    pub local_addr: SocketAddr,
    shutdown_tx: Option<oneshot::Sender<()>>,
}

impl ServerHandle {
    pub fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/api/tracks", get(list_tracks))
        .route("/api/history", get(list_history))
        .route("/ws", get(ws::ws_handler))
        .layer(CorsLayer::permissive())
        .with_state(state)
}

async fn health() -> &'static str {
    "OK"
}

async fn list_tracks(State(state): State<AppState>) -> Json<Vec<draggy_core::TrackConfig>> {
    let tracks = state.db.list_tracks().await.unwrap_or_default();
    Json(tracks)
}

async fn list_history(State(state): State<AppState>) -> Json<Vec<crate::db::RaceHistoryRecord>> {
    let items = state.db.list_race_history(50).await.unwrap_or_default();
    Json(items)
}

/// Start the DRAGGY Live Timing server (can be called from standalone binary OR embedded in desktop client).
pub async fn start_server(config: ServerConfig) -> Result<ServerHandle, String> {
    let db = Database::open(&config.db_path).map_err(|e| format!("DB open failed: {}", e))?;
    let state = AppState::new(db, config.discord_webhook);

    // Background 4 Hz Live Standings broadcaster for all active racing rooms
    let ticker_state = state.clone();
    let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();
    let (ticker_stop_tx, mut ticker_stop_rx) = oneshot::channel::<()>();

    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(250));
        loop {
            tokio::select! {
                _ = interval.tick() => {
                    let rooms: Vec<_> = {
                        let map = ticker_state.rooms.read().await;
                        map.values().cloned().collect()
                    };
                    for room in rooms {
                        let mut r = room.write().await;
                        if r.phase == RoomPhase::Racing && !r.drivers.is_empty() {
                            r.broadcast_standings();
                        }
                    }
                }
                _ = &mut ticker_stop_rx => break,
            }
        }
    });

    let listener = tokio::net::TcpListener::bind(config.bind_addr)
        .await
        .map_err(|e| format!("Failed to bind {}: {}", config.bind_addr, e))?;
    let local_addr = listener
        .local_addr()
        .map_err(|e| format!("local_addr error: {}", e))?;

    let app = build_router(state);
    tokio::spawn(async move {
        let server = axum::serve(listener, app).with_graceful_shutdown(async move {
            let _ = (&mut shutdown_rx).await;
            let _ = ticker_stop_tx.send(());
        });
        if let Err(e) = server.await {
            tracing::error!("DRAGGY server error: {}", e);
        }
    });

    Ok(ServerHandle {
        local_addr,
        shutdown_tx: Some(shutdown_tx),
    })
}
