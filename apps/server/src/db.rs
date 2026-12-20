use std::path::{Path, PathBuf};
use std::sync::Arc;

use draggy_core::{FinalEntry, TrackConfig};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RaceHistoryRecord {
    pub id: i64,
    pub room_code: String,
    pub track_id: String,
    pub track_name: String,
    pub finished_at: String,
    pub results: Vec<FinalEntry>,
}

#[derive(Clone)]
pub struct Database {
    path: Arc<PathBuf>,
}

impl Database {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, rusqlite::Error> {
        let path_buf = path.as_ref().to_path_buf();
        if let Some(parent) = path_buf.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        let conn = Connection::open(&path_buf)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS tracks (
                 id TEXT PRIMARY KEY,
                 name TEXT NOT NULL,
                 game TEXT NOT NULL,
                 mode TEXT NOT NULL,
                 config_json TEXT NOT NULL,
                 updated_at TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS race_results (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 room_code TEXT NOT NULL,
                 track_id TEXT NOT NULL,
                 track_name TEXT NOT NULL,
                 finished_at TEXT NOT NULL,
                 results_json TEXT NOT NULL
             );",
        )?;
        Ok(Self {
            path: Arc::new(path_buf),
        })
    }

    pub async fn save_track(&self, track: TrackConfig) -> Result<(), String> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || {
            let conn = Connection::open(&*path).map_err(|e| e.to_string())?;
            let json = serde_json::to_string(&track).map_err(|e| e.to_string())?;
            let now = chrono::Utc::now().to_rfc3339();
            let game = serde_json::to_string(&track.game).unwrap_or_default();
            let mode = serde_json::to_string(&track.mode).unwrap_or_default();
            conn.execute(
                "INSERT INTO tracks (id, name, game, mode, config_json, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(id) DO UPDATE SET
                   name = excluded.name,
                   game = excluded.game,
                   mode = excluded.mode,
                   config_json = excluded.config_json,
                   updated_at = excluded.updated_at",
                params![track.id, track.name, game, mode, json, now],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())?
    }

    pub async fn list_tracks(&self) -> Result<Vec<TrackConfig>, String> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || {
            let conn = Connection::open(&*path).map_err(|e| e.to_string())?;
            let mut stmt = conn
                .prepare("SELECT config_json FROM tracks ORDER BY updated_at DESC")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            let mut tracks = Vec::new();
            for row in rows.flatten() {
                if let Ok(cfg) = serde_json::from_str::<TrackConfig>(&row) {
                    tracks.push(cfg);
                }
            }
            Ok(tracks)
        })
        .await
        .map_err(|e| e.to_string())?
    }

    pub async fn save_race_results(
        &self,
        room_code: String,
        track_id: String,
        track_name: String,
        results: Vec<FinalEntry>,
    ) -> Result<(), String> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || {
            let conn = Connection::open(&*path).map_err(|e| e.to_string())?;
            let json = serde_json::to_string(&results).map_err(|e| e.to_string())?;
            let now = chrono::Utc::now().to_rfc3339();
            conn.execute(
                "INSERT INTO race_results (room_code, track_id, track_name, finished_at, results_json)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![room_code, track_id, track_name, now, json],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())?
    }

    pub async fn list_race_history(&self, limit: u32) -> Result<Vec<RaceHistoryRecord>, String> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || {
            let conn = Connection::open(&*path).map_err(|e| e.to_string())?;
            let mut stmt = conn
                .prepare(
                    "SELECT id, room_code, track_id, track_name, finished_at, results_json
                     FROM race_results ORDER BY id DESC LIMIT ?1",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![limit], |row| {
                    let results_json: String = row.get(5)?;
                    let results = serde_json::from_str(&results_json).unwrap_or_default();
                    Ok(RaceHistoryRecord {
                        id: row.get(0)?,
                        room_code: row.get(1)?,
                        track_id: row.get(2)?,
                        track_name: row.get(3)?,
                        finished_at: row.get(4)?,
                        results,
                    })
                })
                .map_err(|e| e.to_string())?;
            let mut list = Vec::new();
            for r in rows.flatten() {
                list.push(r);
            }
            Ok(list)
        })
        .await
        .map_err(|e| e.to_string())?
    }

    pub async fn delete_race_history(&self, id: i64) -> Result<(), String> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || {
            let conn = Connection::open(&*path).map_err(|e| e.to_string())?;
            conn.execute("DELETE FROM race_results WHERE id = ?1", params![id])
                .map_err(|e| e.to_string())?;
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// Delete all local history rows where every driver result is invalid (`valid == false`).
    pub async fn delete_invalid_race_history(&self) -> Result<usize, String> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || {
            let conn = Connection::open(&*path).map_err(|e| e.to_string())?;
            let mut stmt = conn
                .prepare("SELECT id, results_json FROM race_results")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))
                .map_err(|e| e.to_string())?;
            let mut to_delete: Vec<i64> = Vec::new();
            for r in rows.flatten() {
                if let Ok(entries) = serde_json::from_str::<Vec<FinalEntry>>(&r.1) {
                    if !entries.is_empty() && entries.iter().all(|e| !e.valid) {
                        to_delete.push(r.0);
                    }
                }
            }
            drop(stmt);
            let count = to_delete.len();
            for id in to_delete {
                let _ = conn.execute("DELETE FROM race_results WHERE id = ?1", params![id]);
            }
            Ok(count)
        })
        .await
        .map_err(|e| e.to_string())?
    }
}
