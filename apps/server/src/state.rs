use std::collections::HashMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use draggy_core::{
    DriverInfo, DriverRole, DriverStatus, FalseStartPolicy, RoomPhase, ServerMsg, TrackConfig,
};
use tokio::sync::{RwLock, broadcast, mpsc};

use crate::db::Database;
use crate::timing::{DriverLiveState, compute_final_results, compute_standings};

pub struct RoomState {
    pub room_code: String,
    pub host_id: String,
    pub password: Option<String>,
    pub track: Option<TrackConfig>,
    pub phase: RoomPhase,
    pub drivers: HashMap<String, DriverLiveState>,
    pub direct_senders: HashMap<String, mpsc::UnboundedSender<String>>,
    /// Grace-period map (`driver_id -> disconnect_unix_ms`) so brief disconnects preserve role & race state.
    pub disconnected_at_ms: HashMap<String, u64>,
    pub tick: u64,
    pub race_epoch: u64,
    pub false_start_policy: FalseStartPolicy,
    pub dnf_timeout_sec: u16,
    pub dnf_timer_started: bool,
    pub last_live_broadcast_ms: u64,
    pub tx: broadcast::Sender<Arc<String>>,
}

impl RoomState {
    pub fn new(room_code: String, host_id: String) -> Self {
        let (tx, _) = broadcast::channel(256);
        Self {
            room_code,
            host_id,
            password: None,
            track: None,
            phase: RoomPhase::Lobby,
            drivers: HashMap::new(),
            direct_senders: HashMap::new(),
            disconnected_at_ms: HashMap::new(),
            tick: 0,
            race_epoch: 0,
            false_start_policy: FalseStartPolicy::WarnOnly,
            dnf_timeout_sec: 0,
            dnf_timer_started: false,
            last_live_broadcast_ms: 0,
            tx,
        }
    }

    pub fn broadcast(&self, msg: &ServerMsg) {
        if let Ok(json) = serde_json::to_string(msg) {
            let _ = self.tx.send(Arc::new(json));
        }
    }

    pub fn room_state_msg(&self) -> ServerMsg {
        let mut drivers: Vec<DriverInfo> = self
            .drivers
            .values()
            .map(|d| DriverInfo {
                driver_id: d.driver_id.clone(),
                name: d.name.clone(),
                truck_label: d.truck_label.clone(),
                ready: d.ready,
                status: d.status,
                spectator: d.role.is_non_racer(),
                role: d.role,
                false_start: d.false_start,
                penalty_ms: d.penalty_ms,
                selected_for_race: d.selected_for_race,
                speed_kph: d.speed_kph,
                gear: d.gear,
                elapsed_ms: d.elapsed_ms,
                in_start_zone: d.in_start_zone,
            })
            .collect();
        drivers.sort_by(|a, b| a.name.cmp(&b.name));

        ServerMsg::RoomState {
            room_code: self.room_code.clone(),
            host_id: self.host_id.clone(),
            track: self.track.clone(),
            drivers,
            phase: self.phase,
            has_password: self.password.is_some(),
            false_start_policy: self.false_start_policy,
            dnf_timeout_sec: self.dnf_timeout_sec,
        }
    }

    pub fn broadcast_standings(&mut self) {
        self.tick += 1;
        let refs: Vec<&DriverLiveState> = self.drivers.values().collect();
        let entries = compute_standings(&refs);
        self.broadcast(&ServerMsg::LiveStandings {
            tick: self.tick,
            entries,
        });
    }

    pub fn has_explicit_judge(&self) -> bool {
        self.drivers.values().any(|d| d.role == DriverRole::Judge)
    }

    pub fn is_effective_judge(&self, driver_id: &str) -> bool {
        if self.drivers.get(driver_id).map(|d| d.role == DriverRole::Judge).unwrap_or(false) {
            return true;
        }
        self.host_id == driver_id && !self.has_explicit_judge()
    }

    pub fn all_finished(&self) -> bool {
        let racers: Vec<_> = self
            .drivers
            .values()
            .filter(|d| !d.role.is_non_racer() && d.selected_for_race)
            .collect();
        !racers.is_empty()
            && racers.iter().all(|d| {
                matches!(
                    d.status,
                    DriverStatus::Finished | DriverStatus::Dnf | DriverStatus::Dsq
                )
            })
    }

    pub fn final_results(&self) -> Vec<draggy_core::FinalEntry> {
        let refs: Vec<&DriverLiveState> = self.drivers.values().collect();
        compute_final_results(&refs)
    }
}

#[derive(Clone)]
pub struct AppState {
    pub rooms: Arc<RwLock<HashMap<String, Arc<RwLock<RoomState>>>>>,
    pub db: Database,
    pub discord_webhook: Option<String>,
}

impl AppState {
    pub fn new(db: Database, discord_webhook: Option<String>) -> Self {
        Self {
            rooms: Arc::new(RwLock::new(HashMap::new())),
            db,
            discord_webhook,
        }
    }

    pub async fn get_or_create_room(
        &self,
        room_code: &str,
        creator_id: &str,
    ) -> Arc<RwLock<RoomState>> {
        let code = room_code.trim().to_uppercase();
        let mut rooms = self.rooms.write().await;
        rooms
            .entry(code.clone())
            .or_insert_with(|| Arc::new(RwLock::new(RoomState::new(code, creator_id.to_string()))))
            .clone()
    }
}

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
