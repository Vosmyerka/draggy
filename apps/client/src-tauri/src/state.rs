use std::collections::{HashMap, VecDeque};
use std::fs::OpenOptions;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use draggy_core::mock::{MockCircuitGenerator, MockDragGenerator};
use draggy_core::scs_shm::ScsSharedMemorySource;
use draggy_core::{
    CircuitEngine, CircuitEvent, ClientMsg, DragEngine, DragEvent, DragMetrics, DriverInfo,
    DriverRole, DriverStatus, FalseStartPolicy, FinalEntry, FreeDragyEngine, FreeDragyEvent,
    GameKind, Gate2D, GateKind, GateSplitRecord, PROTOCOL_VERSION, RaceMode, Regulations,
    RoomPhase, ServerMsg, StandingEntry, StartType, StartZone, TelemetrySnapshot, TelemetrySource,
    TrackConfig, TrackRecorder, TrailPoint, Vec2,
};
use draggy_server::ServerHandle;
use draggy_server::db::Database;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tauri::ipc::Channel;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

use crate::p2p::{P2pGuestHandle, P2pHostHandle};

fn default_f32_one() -> f32 {
    1.0
}
fn default_f32_opacity() -> f32 {
    0.9
}
fn default_true() -> bool {
    true
}
fn default_f32_volume() -> f32 {
    0.7
}
fn default_lights_style() -> String {
    "f1".into()
}
fn default_hotkey_hud() -> String {
    "F9".into()
}
fn default_hotkey_toggle_hud() -> String {
    "F6".into()
}
fn default_hotkey_gate() -> String {
    "F10".into()
}
fn default_hotkey_lights() -> String {
    "F7".into()
}
fn default_hotkey_reset() -> String {
    "F8".into()
}
fn default_language() -> String {
    "auto".into()
}
fn default_speed_board_rect() -> WidgetRect {
    WidgetRect {
        x: 24.0,
        y: 280.0,
        visible: false,
    }
}
fn default_obs_w() -> u32 {
    1920
}
fn default_obs_h() -> u32 {
    1080
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    /// "auto" (ATS->MPH, ETS2->KM/H) | "kph" | "mph"
    pub speed_unit: String,
    pub vps_server_url: String,
    pub driver_name: String,
    pub truck_label: String,
    pub room_code: String,
    #[serde(default)]
    pub github_repo: String,
    #[serde(default = "default_f32_one")]
    pub hud_scale: f32,
    #[serde(default = "default_f32_opacity")]
    pub hud_opacity: f32,
    #[serde(default)]
    pub auto_hide_hud: bool,
    #[serde(default = "default_true")]
    pub sound_enabled: bool,
    #[serde(default = "default_f32_volume")]
    pub sound_volume: f32,
    #[serde(default = "default_lights_style")]
    pub lights_style: String,
    #[serde(default = "default_hotkey_hud")]
    pub hotkey_hud: String,
    #[serde(default = "default_hotkey_toggle_hud")]
    pub hotkey_toggle_hud: String,
    #[serde(default = "default_hotkey_gate")]
    pub hotkey_gate: String,
    #[serde(default = "default_hotkey_lights")]
    pub hotkey_lights: String,
    #[serde(default = "default_hotkey_reset")]
    pub hotkey_reset: String,
    #[serde(default)]
    pub discord_webhook: String,
    /// "auto" (system language) | "ru" | "en"
    #[serde(default = "default_language")]
    pub language: String,
    /// Run WebView2 with `--disable-gpu --disable-gpu-compositing` to prevent 90+ FPS GPU starvation.
    #[serde(default = "default_true")]
    pub hud_software_render: bool,
    /// Optional CSS backdrop-blur on HUD overlay widgets (off by default for lower GPU/DWM overhead).
    #[serde(default)]
    pub hud_blur: bool,
    /// Ultra-compact horizontal speedometer mode (hides Dragy grid tiles during circuit races).
    #[serde(default)]
    pub hud_compact: bool,
    /// Rotate Mini-Map around truck heading (GPS navigator style) instead of fixed North-up.
    #[serde(default)]
    pub minimap_rotate: bool,
    /// Show LED shift-lights strip on the Speedometer HUD widget (toggleable).
    #[serde(default = "default_true")]
    pub hud_shift_lights: bool,
    /// Persistent client UUID for preserving Admin/Judge/race state across reconnects.
    #[serde(default)]
    pub client_id: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            speed_unit: "auto".into(),
            vps_server_url: "ws://127.0.0.1:7878/ws".into(),
            driver_name: "Racer".into(),
            truck_label: "Kenworth W900".into(),
            room_code: "DRAG01".into(),
            github_repo: "Vosmyerka/draggy".into(),
            hud_scale: 1.0,
            hud_opacity: 0.9,
            auto_hide_hud: false,
            sound_enabled: true,
            sound_volume: 0.7,
            lights_style: "f1".into(),
            hotkey_hud: "F9".into(),
            hotkey_toggle_hud: "F6".into(),
            hotkey_gate: "F10".into(),
            hotkey_lights: "F7".into(),
            hotkey_reset: "F8".into(),
            discord_webhook: String::new(),
            language: "auto".into(),
            hud_software_render: true,
            hud_blur: false,
            hud_compact: false,
            minimap_rotate: false,
            hud_shift_lights: true,
            client_id: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WidgetRect {
    pub x: f32,
    pub y: f32,
    pub visible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HudWidgetLayout {
    pub speedometer: WidgetRect,
    pub minimap: WidgetRect,
    pub standings: WidgetRect,
    pub lights: WidgetRect,
    #[serde(default = "default_speed_board_rect")]
    pub speed_board: WidgetRect,
}

impl Default for HudWidgetLayout {
    fn default() -> Self {
        Self {
            speedometer: WidgetRect { x: 1020.0, y: 540.0, visible: true },
            minimap: WidgetRect { x: 850.0, y: 550.0, visible: true },
            standings: WidgetRect { x: 24.0, y: 24.0, visible: true },
            lights: WidgetRect { x: 520.0, y: 32.0, visible: true },
            speed_board: default_speed_board_rect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObsWidgetItem {
    pub id: String,
    /// "speedometer" | "standings" | "speed_board" | "lights" | "drag_metrics" | "race_header"
    pub kind: String,
    pub x: f32,
    pub y: f32,
    #[serde(default = "default_f32_one")]
    pub scale: f32,
    #[serde(default = "default_true")]
    pub visible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObsOverlayLayout {
    #[serde(default = "default_obs_w")]
    pub canvas_width: u32,
    #[serde(default = "default_obs_h")]
    pub canvas_height: u32,
    #[serde(default = "default_f32_opacity")]
    pub opacity: f32,
    #[serde(default)]
    pub widgets: Vec<ObsWidgetItem>,
}

impl Default for ObsOverlayLayout {
    fn default() -> Self {
        Self {
            canvas_width: 1920,
            canvas_height: 1080,
            opacity: 0.9,
            widgets: vec![
                ObsWidgetItem {
                    id: "obs-lights".into(),
                    kind: "lights".into(),
                    x: 820.0,
                    y: 28.0,
                    scale: 1.0,
                    visible: true,
                },
                ObsWidgetItem {
                    id: "obs-standings".into(),
                    kind: "standings".into(),
                    x: 28.0,
                    y: 28.0,
                    scale: 1.0,
                    visible: true,
                },
                ObsWidgetItem {
                    id: "obs-speed-board".into(),
                    kind: "speed_board".into(),
                    x: 28.0,
                    y: 360.0,
                    scale: 1.0,
                    visible: true,
                },
                ObsWidgetItem {
                    id: "obs-speedometer".into(),
                    kind: "speedometer".into(),
                    x: 1590.0,
                    y: 830.0,
                    scale: 1.0,
                    visible: true,
                },
            ],
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct HudSnapshot {
    pub connected_telemetry: bool,
    pub source_name: String,
    pub game: String,
    pub speed_kph: f32,
    pub rpm: f32,
    pub rpm_max: f32,
    pub gear: i32,
    pub pos_x: f64,
    pub pos_y: f64,
    pub pos_z: f64,
    pub heading_rad: f32,
    pub cargo_mass_kg: f32,
    pub wear_pct: f32,
    pub race_state: String,
    pub elapsed_ms: u64,
    pub current_lap: u16,
    pub total_laps: u16,
    pub best_lap_ms: Option<u64>,
    pub theoretical_best_ms: Option<u64>,
    pub best_sectors_ms: Vec<Option<u64>>,
    pub last_sector_ms: Option<u64>,
    pub last_delta_ms: Option<i64>,
    pub last_sector_pb: bool,
    pub drag_metrics: Option<DragMetrics>,
    /// 0 = hidden, 1..5 = red lights, 6 = GREEN!
    pub lights_active: u8,
    pub false_start: bool,
    pub last_violation: Option<String>,
    pub standings: Vec<StandingEntry>,
    pub room_code: Option<String>,
    pub room_phase: String,
    pub room_has_password: bool,
    pub host_id: Option<String>,
    pub my_driver_id: Option<String>,
    pub is_host: bool,
    pub spectator_mode: bool,
    pub my_role: String,
    pub is_judge: bool,
    pub speed_unit: String,
    pub language: String,
    pub kicked_message: Option<String>,
    pub drivers: Vec<DriverInfo>,
    pub track_name: Option<String>,
    pub track_mode: Option<String>,
    pub overlay_edit_mode: bool,
    pub rtt_ms: u64,
    pub recorder_active: bool,
    pub recorder_gate_count: usize,
    pub map_gates: Vec<Gate2D>,
    pub map_start_zone: Option<StartZone>,
    pub gate_splits: Vec<GateSplitRecord>,
    pub final_results: Vec<FinalEntry>,
    pub widget_layout: HudWidgetLayout,
    pub obs_layout: ObsOverlayLayout,
    pub hud_scale: f32,
    pub hud_opacity: f32,
    pub hud_blur: bool,
    pub hud_compact: bool,
    pub minimap_rotate: bool,
    pub hud_shift_lights: bool,
    pub auto_hide_hud: bool,
    pub game_window_focused: bool,
    pub sound_enabled: bool,
    pub sound_volume: f32,
    pub lights_style: String,
    pub sound_event_seq: u64,
    pub sound_event_kind: String,
    pub detected_vehicle: Option<String>,
    /// Live Ghost Delta vs personal best on this track (negative = faster/ahead, positive = slower/behind).
    pub ghost_delta_ms: Option<i64>,
    pub ghost_pos_x: Option<f64>,
    pub ghost_pos_z: Option<f64>,
    pub custom_ghost_label: Option<String>,
    pub free_dragy_target_m: f64,
    pub free_dragy_dist_m: f64,
    pub p2p_invite_code: Option<String>,
    pub ws_reconnecting: bool,
    pub false_start_policy: FalseStartPolicy,
    pub dnf_timeout_sec: u16,
    pub my_selected_for_race: bool,
    pub my_penalty_ms: u64,
    pub my_status: String,
    pub announcement_text: Option<String>,
    pub announcement_kind: String,
    pub announcement_seq: u64,
    pub announcement_progress: f32,
    pub server_error_msg: Option<String>,
    pub server_error_seq: u64,
}

impl Default for HudSnapshot {
    fn default() -> Self {
        Self {
            connected_telemetry: false,
            source_name: "SCS Shared Memory".into(),
            game: "UNKNOWN".into(),
            speed_kph: 0.0,
            rpm: 0.0,
            rpm_max: 2200.0,
            gear: 0,
            pos_x: 0.0,
            pos_y: 0.0,
            pos_z: 0.0,
            heading_rad: 0.0,
            cargo_mass_kg: 0.0,
            wear_pct: 0.0,
            race_state: "idle".into(),
            elapsed_ms: 0,
            current_lap: 0,
            total_laps: 1,
            best_lap_ms: None,
            theoretical_best_ms: None,
            best_sectors_ms: Vec::new(),
            last_sector_ms: None,
            last_delta_ms: None,
            last_sector_pb: false,
            drag_metrics: None,
            lights_active: 0,
            false_start: false,
            last_violation: None,
            standings: Vec::new(),
            room_code: None,
            room_phase: "lobby".into(),
            room_has_password: false,
            host_id: None,
            my_driver_id: None,
            is_host: false,
            spectator_mode: false,
            my_role: "racer".into(),
            is_judge: false,
            speed_unit: "auto".into(),
            language: "auto".into(),
            kicked_message: None,
            drivers: Vec::new(),
            track_name: None,
            track_mode: None,
            overlay_edit_mode: false,
            rtt_ms: 0,
            recorder_active: false,
            recorder_gate_count: 0,
            map_gates: Vec::new(),
            map_start_zone: None,
            gate_splits: Vec::new(),
            final_results: Vec::new(),
            widget_layout: HudWidgetLayout::default(),
            obs_layout: ObsOverlayLayout::default(),
            hud_scale: 1.0,
            hud_opacity: 0.9,
            hud_blur: false,
            hud_compact: false,
            minimap_rotate: false,
            hud_shift_lights: true,
            auto_hide_hud: false,
            game_window_focused: true,
            sound_enabled: true,
            sound_volume: 0.7,
            lights_style: "f1".into(),
            sound_event_seq: 0,
            sound_event_kind: String::new(),
            detected_vehicle: None,
            ghost_delta_ms: None,
            ghost_pos_x: None,
            ghost_pos_z: None,
            custom_ghost_label: None,
            free_dragy_target_m: 402.336,
            free_dragy_dist_m: 0.0,
            p2p_invite_code: None,
            ws_reconnecting: false,
            false_start_policy: FalseStartPolicy::WarnOnly,
            dnf_timeout_sec: 0,
            my_selected_for_race: true,
            my_penalty_ms: 0,
            my_status: "lobby".into(),
            announcement_text: None,
            announcement_kind: String::new(),
            announcement_seq: 0,
            announcement_progress: 0.0,
            server_error_msg: None,
            server_error_seq: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct GhostSample {
    pub dist_m: f64,
    pub elapsed_ms: u64,
    pub x: f64,
    pub z: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedGhostTrace {
    pub best_ms: u64,
    pub samples: Vec<GhostSample>,
}

pub enum ActiveEngine {
    None,
    Drag(DragEngine),
    Circuit(CircuitEngine),
    FreeDragy(FreeDragyEngine),
}

pub struct CountdownVisual {
    pub started_at: Instant,
    pub green_at: Instant,
    pub seq_ms: [u32; 5],
}

pub enum TelemetrySourceChoice {
    Scs,
    MockDrag,
    MockCircuit,
}

pub struct ClientRuntime {
    pub epoch: Instant,
    pub hud: HudSnapshot,
    pub latest_snap: TelemetrySnapshot,
    pub active_track: Option<TrackConfig>,
    pub engine: ActiveEngine,
    pub countdown: Option<CountdownVisual>,
    pub recorder: Option<TrackRecorder>,
    pub pending_source: Option<TelemetrySourceChoice>,
    pub hud_channels: Vec<Channel<HudSnapshot>>,
    pub ws_out_tx: Option<mpsc::UnboundedSender<ClientMsg>>,
    pub ws_abort: Option<tokio::task::JoinHandle<()>>,
    pub local_server: Option<ServerHandle>,
    pub p2p_host: Option<P2pHostHandle>,
    pub p2p_guest: Option<P2pGuestHandle>,
    pub overlay_visible: bool,
    pub logs: VecDeque<String>,
    pub local_driver_name: String,
    pub client_id: String,
    pub local_invalid_reasons: Vec<String>,
    pub discord_webhook: String,
    pub hotkey_hud_code: String,
    pub hotkey_toggle_hud_code: String,
    pub hotkey_gate_code: String,
    pub hotkey_lights_code: String,
    pub hotkey_reset_code: String,
    pub last_truck_hash: u64,
    pub current_trail: Vec<TrailPoint>,
    pub opponent_trails: HashMap<String, Vec<TrailPoint>>,
    pub last_room_track: Option<TrackConfig>,
    pub free_dragy_target_m: f64,
    // Live Ghost Delta state (persisted to Documents\DRAGGY\ghosts.json)
    pub ghost_prev_pos: Option<(f64, f64)>,
    pub ghost_dist_m: f64,
    pub current_ghost_samples: Vec<GhostSample>,
    pub best_ghost_traces: HashMap<String, SavedGhostTrace>,
    pub announcement_expires_at: Option<Instant>,
}

impl ClientRuntime {
    pub fn new() -> Self {
        let mut rt = Self {
            epoch: Instant::now(),
            hud: HudSnapshot::default(),
            latest_snap: TelemetrySnapshot::default(),
            active_track: None,
            engine: ActiveEngine::None,
            countdown: None,
            recorder: None,
            pending_source: None,
            hud_channels: Vec::new(),
            ws_out_tx: None,
            ws_abort: None,
            local_server: None,
            p2p_host: None,
            p2p_guest: None,
            overlay_visible: true,
            logs: VecDeque::with_capacity(400),
            local_driver_name: "Racer".into(),
            client_id: String::new(),
            local_invalid_reasons: Vec::new(),
            discord_webhook: String::new(),
            hotkey_hud_code: "F9".into(),
            hotkey_toggle_hud_code: "F6".into(),
            hotkey_gate_code: "F10".into(),
            hotkey_lights_code: "F7".into(),
            hotkey_reset_code: "F8".into(),
            last_truck_hash: 0,
            current_trail: Vec::with_capacity(512),
            opponent_trails: HashMap::new(),
            last_room_track: None,
            free_dragy_target_m: 402.336,
            ghost_prev_pos: None,
            ghost_dist_m: 0.0,
            current_ghost_samples: Vec::with_capacity(512),
            best_ghost_traces: Self::load_saved_ghosts(),
            announcement_expires_at: None,
        };
        rt.log("INFO", "DRAGGY клиент запущен");
        rt
    }

    fn load_saved_ghosts() -> HashMap<String, SavedGhostTrace> {
        std::fs::read_to_string(crate::paths::ghosts_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn persist_saved_ghosts(&self) {
        let map = self.best_ghost_traces.clone();
        let path = crate::paths::ghosts_path();
        std::thread::spawn(move || {
            if let Ok(json) = serde_json::to_string(&map) {
                let _ = std::fs::write(path, json);
            }
        });
    }

    /// Record a breadcrumb trail point with dynamic decimation so long tracks NEVER cut off before Finish.
    pub fn record_trail_point(&mut self, snap: &TelemetrySnapshot) {
        if self.current_trail.len() >= 2400 {
            // Keep first, last, and every 2nd point -> halves to ~1200 points seamlessly
            let last = *self.current_trail.last().unwrap();
            let mut decimated: Vec<TrailPoint> = self
                .current_trail
                .iter()
                .step_by(2)
                .copied()
                .collect();
            if decimated.last() != Some(&last) {
                decimated.push(last);
            }
            self.current_trail = decimated;
        }
        let should_push = match self.current_trail.last() {
            None => true,
            Some(last) => {
                let dx = snap.pos_x - last.x;
                let dz = snap.pos_z - last.z;
                dx * dx + dz * dz >= 16.0 || (snap.gear > 0 && snap.gear != last.gear)
            }
        };
        if should_push {
            let rpm_pct = ((snap.rpm / snap.rpm_max.max(1000.0)).clamp(0.0, 1.0) * 100.0).round() as u8;
            let throttle_pct = (snap.throttle.clamp(0.0, 1.0) * 100.0).round() as u8;
            let brake_pct = (snap.brake.clamp(0.0, 1.0) * 100.0).round() as u8;
            self.current_trail.push(TrailPoint {
                x: snap.pos_x,
                z: snap.pos_z,
                speed_kph: snap.speed_kph().max(0.0),
                gear: snap.gear,
                rpm_pct,
                throttle_pct,
                brake_pct,
            });
        }
    }

    /// Load any historical run's trail (self or rival) as the active Ghost trace!
    pub fn set_custom_ghost(
        &mut self,
        track_key: String,
        trail: &[TrailPoint],
        total_ms: u64,
        label: String,
    ) -> Result<(), String> {
        if trail.len() < 2 || total_ms == 0 {
            return Err("У выбранного заезда недостаточно точек маршрута для Призрака".into());
        }
        // Compute cumulative distance along trail and interpolate elapsed_ms proportionally by segment time (dist / speed)
        let mut cum_dist = Vec::with_capacity(trail.len());
        let mut cum_weight = Vec::with_capacity(trail.len());
        let mut d = 0.0_f64;
        let mut w = 0.0_f64;
        cum_dist.push(0.0);
        cum_weight.push(0.0);
        for i in 1..trail.len() {
            let seg = ((trail[i].x - trail[i - 1].x).powi(2) + (trail[i].z - trail[i - 1].z).powi(2)).sqrt();
            let avg_mps = (((trail[i].speed_kph + trail[i - 1].speed_kph) * 0.5) / 3.6).max(2.0) as f64;
            d += seg;
            w += seg / avg_mps;
            cum_dist.push(d);
            cum_weight.push(w);
        }
        let total_w = w.max(1e-6);
        let samples: Vec<GhostSample> = trail
            .iter()
            .enumerate()
            .map(|(i, p)| GhostSample {
                dist_m: cum_dist[i],
                elapsed_ms: ((cum_weight[i] / total_w) * (total_ms as f64)).round() as u64,
                x: p.x,
                z: p.z,
            })
            .collect();
        self.best_ghost_traces.insert(
            track_key,
            SavedGhostTrace {
                best_ms: total_ms,
                samples,
            },
        );
        self.hud.custom_ghost_label = Some(label);
        self.persist_saved_ghosts();
        Ok(())
    }

    pub fn active_ghost_key(&self) -> String {
        if let Some(t) = &self.active_track {
            t.id.clone()
        } else {
            format!("free-dragy-{:.0}m", self.free_dragy_target_m)
        }
    }

    pub fn reset_ghost_run(&mut self) {
        self.ghost_prev_pos = None;
        self.ghost_dist_m = 0.0;
        self.current_ghost_samples.clear();
        self.hud.ghost_delta_ms = None;
        self.hud.ghost_pos_x = None;
        self.hud.ghost_pos_z = None;
    }

    pub fn update_ghost_delta(&mut self, snap: &TelemetrySnapshot, elapsed_ms: u64) {
        if let Some((px, pz)) = self.ghost_prev_pos {
            let step = ((snap.pos_x - px).powi(2) + (snap.pos_z - pz).powi(2)).sqrt();
            if step < 120.0 {
                self.ghost_dist_m += step;
            }
        }
        self.ghost_prev_pos = Some((snap.pos_x, snap.pos_z));

        let should_sample = match self.current_ghost_samples.last() {
            None => true,
            Some(last) => self.ghost_dist_m - last.dist_m >= 5.0,
        };
        if should_sample && self.current_ghost_samples.len() < 4000 {
            self.current_ghost_samples.push(GhostSample {
                dist_m: self.ghost_dist_m,
                elapsed_ms,
                x: snap.pos_x,
                z: snap.pos_z,
            });
        }

        let key = self.active_ghost_key();
        if let Some(saved) = self.best_ghost_traces.get(&key) {
            let pb_trace = &saved.samples;
            if pb_trace.len() >= 2 {
                // 1. Distance-based delta (how many ms ahead/behind PB at current distance)
                let d = self.ghost_dist_m;
                let idx = pb_trace.partition_point(|s| s.dist_m < d);
                let pb_ms = if idx == 0 {
                    Some(pb_trace[0].elapsed_ms)
                } else if idx < pb_trace.len() {
                    let s0 = pb_trace[idx - 1];
                    let s1 = pb_trace[idx];
                    let span = (s1.dist_m - s0.dist_m).max(1e-6);
                    let alpha = ((d - s0.dist_m) / span).clamp(0.0, 1.0);
                    Some(
                        s0.elapsed_ms
                            + ((s1.elapsed_ms.saturating_sub(s0.elapsed_ms)) as f64 * alpha)
                                .round() as u64,
                    )
                } else {
                    None
                };
                self.hud.ghost_delta_ms = pb_ms.map(|pb| elapsed_ms as i64 - pb as i64);

                // 2. Time-based Ghost position (where PB car WAS at `elapsed_ms`) for MiniMap dot!
                let tidx = pb_trace.partition_point(|s| s.elapsed_ms < elapsed_ms);
                if tidx == 0 {
                    self.hud.ghost_pos_x = Some(pb_trace[0].x);
                    self.hud.ghost_pos_z = Some(pb_trace[0].z);
                } else if tidx < pb_trace.len() {
                    let s0 = pb_trace[tidx - 1];
                    let s1 = pb_trace[tidx];
                    let span = s1.elapsed_ms.saturating_sub(s0.elapsed_ms).max(1) as f64;
                    let alpha = ((elapsed_ms.saturating_sub(s0.elapsed_ms)) as f64 / span).clamp(0.0, 1.0);
                    self.hud.ghost_pos_x = Some(s0.x + (s1.x - s0.x) * alpha);
                    self.hud.ghost_pos_z = Some(s0.z + (s1.z - s0.z) * alpha);
                } else if let Some(last) = pb_trace.last() {
                    self.hud.ghost_pos_x = Some(last.x);
                    self.hud.ghost_pos_z = Some(last.z);
                }
            }
        }
    }

    pub fn commit_ghost_pb(&mut self, valid: bool, run_time_ms: u64) {
        if !valid || run_time_ms == 0 || self.current_ghost_samples.len() < 5 {
            return;
        }
        let key = self.active_ghost_key();
        let is_better = match self.best_ghost_traces.get(&key) {
            None => true,
            Some(saved) => run_time_ms < saved.best_ms,
        };
        if is_better {
            let mut trace = self.current_ghost_samples.clone();
            if let Some(last) = trace.last().copied() {
                trace.push(GhostSample {
                    dist_m: self.ghost_dist_m,
                    elapsed_ms: run_time_ms,
                    x: last.x,
                    z: last.z,
                });
            }
            self.best_ghost_traces.insert(
                key,
                SavedGhostTrace {
                    best_ms: run_time_ms,
                    samples: trace,
                },
            );
            self.hud.custom_ghost_label = None;
            self.persist_saved_ghosts();
        }
    }

    pub fn start_free_dragy(&mut self) {
        self.start_free_dragy_with_distance(self.free_dragy_target_m);
    }

    pub fn start_free_dragy_with_distance(&mut self, target_m: f64) {
        let clamped = target_m.clamp(100.0, 5000.0);
        self.free_dragy_target_m = clamped;
        self.active_track = None;
        let dist_label = if (clamped - 402.336).abs() < 2.0 {
            "1/4 mi (402m)"
        } else if (clamped - 804.672).abs() < 2.0 {
            "1/2 mi (804m)"
        } else if (clamped - 1000.0).abs() < 2.0 {
            "1 km (1000m)"
        } else {
            "Custom"
        };
        self.hud.track_name = Some(format!("Free Dragy / Roll · {}", dist_label));
        self.hud.track_mode = Some("free_dragy".into());
        self.hud.free_dragy_target_m = clamped;
        self.hud.free_dragy_dist_m = 0.0;
        self.hud.total_laps = 1;
        self.hud.drag_metrics = None;
        self.hud.best_lap_ms = None;
        self.hud.theoretical_best_ms = None;
        self.hud.best_sectors_ms.clear();
        self.hud.last_sector_ms = None;
        self.hud.last_delta_ms = None;
        self.hud.ghost_delta_ms = None;
        self.hud.false_start = false;
        self.hud.last_violation = None;
        self.hud.race_state = "ready (0 или roll)".into();
        self.hud.elapsed_ms = 0;
        self.hud.map_gates.clear();
        self.hud.map_start_zone = None;
        self.hud.gate_splits.clear();
        self.hud.final_results.clear();
        self.current_trail.clear();
        self.reset_ghost_run();
        self.engine = ActiveEngine::FreeDragy(FreeDragyEngine::with_target_distance(clamped));
    }

    pub fn emit_sound(&mut self, kind: &str) {
        self.hud.sound_event_seq += 1;
        self.hud.sound_event_kind = kind.to_string();
    }

    pub fn log(&mut self, level: &str, msg: impl AsRef<str>) {
        let ts = chrono::Local::now().format("%H:%M:%S%.3f");
        let line = format!("[{}] [{}] {}", ts, level, msg.as_ref());
        if self.logs.len() >= 400 {
            self.logs.pop_front();
        }
        self.logs.push_back(line.clone());
        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(crate::paths::log_path())
        {
            let _ = writeln!(f, "{}", line);
        }
    }

    pub fn set_track(&mut self, track: TrackConfig) {
        if self.active_track.as_ref().map(|t| t.id.as_str()) != Some(track.id.as_str()) {
            self.hud.custom_ghost_label = None;
        }
        self.hud.track_name = Some(track.name.clone());
        self.hud.track_mode = Some(match track.mode {
            RaceMode::Drag => "drag".into(),
            RaceMode::Circuit => "circuit".into(),
        });
        self.hud.total_laps = track.laps;
        self.hud.drag_metrics = None;
        self.hud.best_lap_ms = None;
        self.hud.theoretical_best_ms = None;
        self.hud.best_sectors_ms.clear();
        self.hud.last_sector_ms = None;
        self.hud.last_delta_ms = None;
        self.hud.false_start = false;
        self.hud.last_violation = None;
        self.hud.race_state = "idle".into();
        self.hud.elapsed_ms = 0;
        self.hud.current_lap = 0;
        self.hud.lights_active = 0;
        self.countdown = None;
        self.local_invalid_reasons.clear();
        self.hud.map_gates = track.gates.clone();
        self.hud.map_start_zone = track.start_zone.clone();
        self.hud.gate_splits.clear();
        self.hud.final_results.clear();
        self.current_trail.clear();
        self.reset_ghost_run();

        let mp_locked = self.ws_out_tx.is_some();
        self.engine = match track.mode {
            RaceMode::Drag => {
                let mut e = DragEngine::new(track.clone());
                e.set_multiplayer_locked(mp_locked);
                ActiveEngine::Drag(e)
            }
            RaceMode::Circuit => {
                let mut e = CircuitEngine::new(track.clone());
                e.set_multiplayer_locked(mp_locked);
                ActiveEngine::Circuit(e)
            }
        };
        self.active_track = Some(track);
    }

    pub fn set_engine_mp_locked(&mut self, locked: bool) {
        match &mut self.engine {
            ActiveEngine::Drag(e) => e.set_multiplayer_locked(locked),
            ActiveEngine::Circuit(e) => e.set_multiplayer_locked(locked),
            _ => {}
        }
    }

    pub fn arm_rolling_start(&mut self) {
        self.hud.false_start = false;
        self.hud.last_violation = None;
        self.hud.drag_metrics = None;
        self.hud.gate_splits.clear();
        self.hud.final_results.clear();
        self.local_invalid_reasons.clear();
        self.countdown = None;
        self.hud.lights_active = 6;
        self.current_trail.clear();
        self.reset_ghost_run();
        match &mut self.engine {
            ActiveEngine::Drag(e) => e.arm_rolling_start(),
            ActiveEngine::Circuit(e) => e.arm_rolling_start(),
            ActiveEngine::FreeDragy(e) => e.reset(),
            ActiveEngine::None => {}
        }
    }

    pub fn arm_countdown(&mut self, start_in_ms: u32, seq_ms: [u32; 5]) {
        // Compensate for network RTT/2
        let half_rtt_ms = self.hud.rtt_ms / 2;
        let adjusted_ms = (start_in_ms as u64).saturating_sub(half_rtt_ms);
        let now = Instant::now();
        let green_at = now + Duration::from_millis(adjusted_ms);
        let green_mono_ns = self.epoch.elapsed().as_nanos() as u64 + adjusted_ms * 1_000_000;

        self.hud.false_start = false;
        self.hud.last_violation = None;
        self.hud.drag_metrics = None;
        self.hud.gate_splits.clear();
        self.hud.final_results.clear();
        self.local_invalid_reasons.clear();

        if !self.hud.spectator_mode && self.hud.my_selected_for_race {
            match &mut self.engine {
                ActiveEngine::Drag(e) => e.arm_countdown(green_mono_ns),
                ActiveEngine::Circuit(e) => e.arm_countdown(green_mono_ns),
                ActiveEngine::FreeDragy(e) => e.reset(),
                ActiveEngine::None => {}
            }
        }
        self.current_trail.clear();
        self.reset_ghost_run();
        self.countdown = Some(CountdownVisual {
            started_at: now,
            green_at,
            seq_ms,
        });
    }

    pub fn send_ws(&self, msg: ClientMsg) {
        if let Some(tx) = &self.ws_out_tx {
            let _ = tx.send(msg);
        }
    }

    pub fn push_hud(&mut self) {
        let mut snapshot = self.hud.clone();
        // Strip heavy breadcrumb trails from 30 Hz live HUD IPC payloads (trails are only needed in History DB)
        for fin in &mut snapshot.final_results {
            fin.trail.clear();
        }
        self.hud_channels.retain(|ch| ch.send(snapshot.clone()).is_ok());
    }
}

#[cfg(windows)]
fn is_game_window_foreground() -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };

    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return false;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return false;
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        if ok == 0 {
            return false;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]).to_ascii_lowercase();
        path.ends_with("amtrucks.exe")
            || path.ends_with("eurotrucks2.exe")
            || path.ends_with("draggy.exe")
            || path.ends_with("draggy-client.exe")
    }
}

#[cfg(not(windows))]
fn is_game_window_foreground() -> bool {
    true
}

/// Resolve the persistent SQLite database path inside `Documents\DRAGGY`.
pub fn local_db_path() -> std::path::PathBuf {
    crate::paths::db_path()
}

/// Persist a completed race record to `draggy_local.db` asynchronously (never blocks telemetry loop).
fn save_history_async(
    runtime: Arc<Mutex<ClientRuntime>>,
    room_code: String,
    track_id: String,
    track_name: String,
    results: Vec<FinalEntry>,
) {
    let db_path = local_db_path();
    let track_label = track_name.clone();
    std::thread::spawn(move || {
        match Database::open(&db_path) {
            Ok(db) => {
                match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => {
                        match rt.block_on(db.save_race_results(
                            room_code,
                            track_id,
                            track_name,
                            results,
                        )) {
                            Ok(()) => {
                                if let Ok(mut guard) = runtime.lock() {
                                    guard.log(
                                        "INFO",
                                        format!("Заезд сохранён в историю ({})", track_label),
                                    );
                                }
                            }
                            Err(e) => {
                                if let Ok(mut guard) = runtime.lock() {
                                    guard.log(
                                        "ERROR",
                                        format!("Ошибка сохранения истории заезда: {}", e),
                                    );
                                }
                            }
                        }
                    }
                    Err(e) => {
                        if let Ok(mut guard) = runtime.lock() {
                            guard.log(
                                "ERROR",
                                format!("Ошибка Tokio runtime при сохранении истории: {}", e),
                            );
                        }
                    }
                }
            }
            Err(e) => {
                if let Ok(mut guard) = runtime.lock() {
                    guard.log(
                        "ERROR",
                        format!(
                            "Не удалось открыть БД истории ({}): {}",
                            db_path.display(),
                            e
                        ),
                    );
                }
            }
        }
    });
}

/// Spawn the dedicated 120 Hz telemetry OS thread (zero Tokio overhead, minimal CPU).
pub fn spawn_telemetry_thread(runtime: Arc<Mutex<ClientRuntime>>) {
    std::thread::Builder::new()
        .name("draggy-telemetry-120hz".into())
        .spawn(move || {
            let epoch = { runtime.lock().unwrap().epoch };
            let mut source: Box<dyn TelemetrySource> = Box::new(ScsSharedMemorySource::new(epoch));
            let tick_duration = Duration::from_micros(8_333); // 120 Hz
            let mut tick_count: u64 = 0;

            loop {
                let tick_start = Instant::now();
                tick_count += 1;

                // Check if user switched source (Real SCS / Mock Drag / Mock Circuit)
                {
                    let mut rt = runtime.lock().unwrap();
                    if let Some(choice) = rt.pending_source.take() {
                        source = match choice {
                            TelemetrySourceChoice::Scs => {
                                Box::new(ScsSharedMemorySource::new(rt.epoch))
                            }
                            TelemetrySourceChoice::MockDrag => {
                                let mut m = MockDragGenerator::new(120, 4.0, 50.0)
                                    .with_elevation_slope(0.015);
                                m.start_delay_frames = 30;
                                Box::new(m)
                            }
                            TelemetrySourceChoice::MockCircuit => Box::new(
                                MockCircuitGenerator::new(Vec2::new(0.0, 0.0), 200.0, 40.0, 120),
                            ),
                        };
                        rt.hud.source_name = source.source_name().into();
                    }
                }

                let sample = source.sample();
                let mut force_push = false;

                {
                    let mut guard = runtime.lock().unwrap();
                    let rt = &mut *guard;

                    // Poll foreground window at ~4 Hz when auto-hide HUD is enabled
                    if tick_count % 30 == 0 && rt.hud.auto_hide_hud {
                        let focused = is_game_window_foreground();
                        if focused != rt.hud.game_window_focused {
                            rt.hud.game_window_focused = focused;
                            force_push = true;
                        }
                    } else if !rt.hud.auto_hide_hud && !rt.hud.game_window_focused {
                        rt.hud.game_window_focused = true;
                        force_push = true;
                    }
                    // Update countdown lights visual state
                    let mut clear_countdown = false;
                    if let Some(cd) = &rt.countdown {
                        let elapsed_ms = cd.started_at.elapsed().as_millis() as u32;
                        let now = Instant::now();
                        let new_lights = if now >= cd.green_at {
                            if now.duration_since(cd.green_at) > Duration::from_secs(2) {
                                0
                            } else {
                                6 // GREEN
                            }
                        } else {
                            let mut count = 0u8;
                            for &t in &cd.seq_ms {
                                if elapsed_ms >= t {
                                    count += 1;
                                }
                            }
                            count.max(1).min(5)
                        };
                        if new_lights != rt.hud.lights_active {
                            rt.hud.lights_active = new_lights;
                            force_push = true;
                        }
                        if new_lights == 0 && now > cd.green_at {
                            clear_countdown = true;
                        }
                    }
                    if clear_countdown {
                        rt.countdown = None;
                    }
                    // Update / expire HUD Judge announcement progress (6s duration)
                    if let Some(exp) = rt.announcement_expires_at {
                        let now = Instant::now();
                        if now >= exp {
                            rt.announcement_expires_at = None;
                            rt.hud.announcement_text = None;
                            rt.hud.announcement_progress = 0.0;
                            force_push = true;
                        } else {
                            let rem = exp.duration_since(now).as_secs_f32();
                            rt.hud.announcement_progress = (rem / 6.0).clamp(0.0, 1.0);
                        }
                    }

                    match sample {
                        Ok(snap) => {
                            // Auto-detect vehicle Brand + Model from SCS telemetry whenever vehicle changes
                            if snap.sdk_active && snap.truck_id_hash != 0 && snap.truck_id_hash != rt.last_truck_hash {
                                rt.last_truck_hash = snap.truck_id_hash;
                                if let Some(vname) = source.vehicle_name() {
                                    rt.log("INFO", format!("Автоопределено ТС из игры: {}", vname));
                                    rt.hud.detected_vehicle = Some(vname);
                                    force_push = true;
                                }
                            }
                            rt.latest_snap = snap;
                            rt.hud.connected_telemetry = snap.sdk_active;
                            rt.hud.game = format!("{:?}", snap.game).to_uppercase();
                            rt.hud.speed_kph = snap.speed_kph();
                            rt.hud.rpm = snap.rpm;
                            rt.hud.rpm_max = snap.rpm_max.max(1000.0);
                            rt.hud.gear = snap.gear;
                            rt.hud.pos_x = snap.pos_x;
                            rt.hud.pos_y = snap.pos_y;
                            rt.hud.pos_z = snap.pos_z;
                            rt.hud.heading_rad = snap.heading_rad;
                            rt.hud.cargo_mass_kg = snap.cargo_mass_kg;
                            rt.hud.wear_pct = snap.wear_max * 100.0;

                            // Feed active race engine (skip if in Spectator / Judge mode)
                            let mut ws_msgs: Vec<ClientMsg> = Vec::new();
                            let mut log_warnings: Vec<String> = Vec::new();
                            let mut pending_sound: Option<&'static str> = None;
                            let mut should_record_trail = false;
                            let mut should_clear_trail = false;
                            let mut should_update_ghost = false;
                            let mut ghost_reset = false;
                            let mut ghost_commit: Option<(bool, u64)> = None;
                            if !rt.hud.spectator_mode {
                            match &mut rt.engine {
                                ActiveEngine::Drag(eng) => {
                                    let events = eng.update(&snap);
                                    rt.hud.race_state = format!("{:?}", eng.state()).to_lowercase();
                                    rt.hud.elapsed_ms = eng.elapsed_ms(snap.t_mono_ns);
                                    if matches!(eng.state(), draggy_core::DragState::Running) {
                                        should_record_trail = true;
                                        should_update_ghost = true;
                                    }
                                    for ev in events {
                                        force_push = true;
                                        match ev {
                                            DragEvent::Started { .. } => {
                                                should_clear_trail = true;
                                                should_record_trail = true;
                                                ghost_reset = true;
                                            }
                                            DragEvent::FalseStart { .. } => {
                                                rt.hud.false_start = true;
                                                pending_sound = Some("false_start");
                                            }
                                            DragEvent::GateCrossed {
                                                gate_idx,
                                                race_time_ms,
                                                split_ms,
                                                speed_kph,
                                                gear,
                                            } => {
                                                pending_sound = Some("gate");
                                                let gate_name = rt
                                                    .active_track
                                                    .as_ref()
                                                    .and_then(|t| t.gates.get(gate_idx as usize))
                                                    .map(|g| g.name.clone())
                                                    .unwrap_or_else(|| format!("Gate {}", gate_idx));
                                                let my_id = rt
                                                    .hud
                                                    .my_driver_id
                                                    .clone()
                                                    .unwrap_or_else(|| "local".into());
                                                let already = rt.hud.gate_splits.iter().any(|s| {
                                                    s.driver_id == my_id
                                                        && s.lap == 1
                                                        && s.gate_idx == gate_idx
                                                });
                                                if !already {
                                                    rt.hud.gate_splits.push(GateSplitRecord {
                                                        driver_id: my_id,
                                                        driver_name: rt.local_driver_name.clone(),
                                                        lap: 1,
                                                        gate_idx,
                                                        gate_name,
                                                        race_time_ms,
                                                        split_ms,
                                                        speed_kph,
                                                        gear,
                                                    });
                                                }
                                                ws_msgs.push(ClientMsg::GateCrossed {
                                                    lap: 1,
                                                    gate_idx,
                                                    race_time_ms,
                                                    split_ms,
                                                    speed_kph,
                                                    gear,
                                                });
                                            }
                                            DragEvent::Finished { metrics, valid } => {
                                                rt.hud.drag_metrics = Some(metrics.clone());
                                                pending_sound = Some("finish");
                                                ghost_commit = Some((valid, metrics.total_ms));
                                                rt.current_trail.push(TrailPoint {
                                                    x: snap.pos_x,
                                                    z: snap.pos_z,
                                                    speed_kph: snap.speed_kph().max(0.0),
                                                    gear: snap.gear,
                                                    rpm_pct: ((snap.rpm / snap.rpm_max.max(1000.0)).clamp(0.0, 1.0) * 100.0).round() as u8,
                                                    throttle_pct: (snap.throttle.clamp(0.0, 1.0) * 100.0).round() as u8,
                                                    brake_pct: (snap.brake.clamp(0.0, 1.0) * 100.0).round() as u8,
                                                });
                                                if !valid {
                                                    let reasons = if rt.local_invalid_reasons.is_empty() {
                                                        "неизвестная причина".into()
                                                    } else {
                                                        rt.local_invalid_reasons.join("; ")
                                                    };
                                                    log_warnings.push(format!(
                                                        "Drag завершён как НЕВАЛИД. Причина: {}",
                                                        reasons
                                                    ));
                                                }
                                                // Always show local FinalEntry and persist to local history
                                                // (even in a room / remote VPS that may not echo FinalResults).
                                                let my_id = rt
                                                    .hud
                                                    .my_driver_id
                                                    .clone()
                                                    .unwrap_or_else(|| "local".into());
                                                let entry = FinalEntry {
                                                    position: 1,
                                                    driver_id: my_id,
                                                    name: rt.local_driver_name.clone(),
                                                    vehicle_name: rt.hud.detected_vehicle.clone(),
                                                    status: DriverStatus::Finished,
                                                    total_ms: Some(metrics.total_ms),
                                                    best_lap_ms: None,
                                                    drag_metrics: Some(metrics.clone()),
                                                    valid,
                                                    invalid_reasons: rt.local_invalid_reasons.clone(),
                                                    trail: rt.current_trail.clone(),
                                                    false_start: rt.hud.false_start,
                                                    penalty_ms: 0,
                                                    best_sectors_ms: Vec::new(),
                                                };
                                                if rt.hud.final_results.is_empty() {
                                                    rt.hud.final_results = vec![entry.clone()];
                                                }
                                                let rc = rt
                                                    .hud
                                                    .room_code
                                                    .clone()
                                                    .unwrap_or_else(|| "SOLO".into());
                                                let (tid, tname) = rt
                                                    .active_track
                                                    .as_ref()
                                                    .map(|t| (t.id.clone(), t.name.clone()))
                                                    .unwrap_or_else(|| {
                                                        ("solo-drag".into(), "Solo Drag".into())
                                                    });
                                                save_history_async(
                                                    runtime.clone(),
                                                    rc,
                                                    tid,
                                                    tname,
                                                    vec![entry],
                                                );
                                                ws_msgs.push(ClientMsg::RaceFinished {
                                                    total_ms: metrics.total_ms,
                                                    best_lap_ms: None,
                                                    drag_metrics: Some(metrics),
                                                    valid,
                                                    trail: downsample_trail(&rt.current_trail, 400),
                                                    best_sectors_ms: Vec::new(),
                                                });
                                            }
                                            DragEvent::Violation { kind, details } => {
                                                let reason = format!("{:?}: {}", kind, details);
                                                log_warnings.push(format!("НЕВАЛИД (Drag) — {}", reason));
                                                if !rt.local_invalid_reasons.contains(&reason) {
                                                    rt.local_invalid_reasons.push(reason);
                                                }
                                                rt.hud.last_violation = Some(details.clone());
                                                ws_msgs.push(ClientMsg::Violation {
                                                    kind,
                                                    lap: 1,
                                                    details,
                                                });
                                            }
                                            _ => {}
                                        }
                                    }
                                }
                                ActiveEngine::Circuit(eng) => {
                                    let events = eng.update(&snap);
                                    rt.hud.race_state = format!("{:?}", eng.state()).to_lowercase();
                                    rt.hud.elapsed_ms = eng.current_lap_elapsed_ms(snap.t_mono_ns);
                                    rt.hud.current_lap = eng.current_lap();
                                    rt.hud.best_lap_ms = eng.best_lap_ms();
                                    let sectors = eng.best_sectors_ms();
                                    rt.hud.best_sectors_ms = sectors.to_vec();
                                    rt.hud.theoretical_best_ms = if !sectors.is_empty()
                                        && sectors.iter().all(|s| s.is_some())
                                    {
                                        Some(sectors.iter().filter_map(|s| *s).sum())
                                    } else {
                                        None
                                    };
                                    if matches!(eng.state(), draggy_core::CircuitState::Racing) {
                                        should_record_trail = true;
                                        should_update_ghost = true;
                                    }
                                    for ev in events {
                                        force_push = true;
                                        match ev {
                                            CircuitEvent::RaceStarted { .. } => {
                                                should_clear_trail = true;
                                                should_record_trail = true;
                                                ghost_reset = true;
                                            }
                                            CircuitEvent::LapCompleted {
                                                lap_time_ms,
                                                lap_valid,
                                                ..
                                            } => {
                                                ghost_commit = Some((lap_valid, lap_time_ms));
                                                ghost_reset = true;
                                            }
                                            CircuitEvent::FalseStart { .. } => {
                                                rt.hud.false_start = true;
                                                pending_sound = Some("false_start");
                                            }
                                            CircuitEvent::GateCrossed {
                                                lap,
                                                gate_idx,
                                                race_time_ms,
                                                sector_ms,
                                                delta_ms,
                                                is_best_sector,
                                                speed_kph,
                                                gear,
                                            } => {
                                                rt.hud.last_sector_ms = Some(sector_ms);
                                                rt.hud.last_delta_ms = delta_ms;
                                                rt.hud.last_sector_pb = is_best_sector;
                                                pending_sound = Some(if is_best_sector { "pb" } else { "gate" });
                                                let gate_name = rt
                                                    .active_track
                                                    .as_ref()
                                                    .and_then(|t| t.gates.get(gate_idx as usize))
                                                    .map(|g| g.name.clone())
                                                    .unwrap_or_else(|| format!("Gate {}", gate_idx));
                                                let my_id = rt
                                                    .hud
                                                    .my_driver_id
                                                    .clone()
                                                    .unwrap_or_else(|| "local".into());
                                                let already = rt.hud.gate_splits.iter().any(|s| {
                                                    s.driver_id == my_id
                                                        && s.lap == lap
                                                        && s.gate_idx == gate_idx
                                                });
                                                if !already {
                                                    rt.hud.gate_splits.push(GateSplitRecord {
                                                        driver_id: my_id,
                                                        driver_name: rt.local_driver_name.clone(),
                                                        lap,
                                                        gate_idx,
                                                        gate_name,
                                                        race_time_ms,
                                                        split_ms: sector_ms,
                                                        speed_kph,
                                                        gear,
                                                    });
                                                }
                                                ws_msgs.push(ClientMsg::GateCrossed {
                                                    lap,
                                                    gate_idx,
                                                    race_time_ms,
                                                    split_ms: sector_ms,
                                                    speed_kph,
                                                    gear,
                                                });
                                            }
                                            CircuitEvent::RaceFinished {
                                                total_ms,
                                                best_lap_ms,
                                                valid,
                                            } => {
                                                pending_sound = Some("finish");
                                                rt.current_trail.push(TrailPoint {
                                                    x: snap.pos_x,
                                                    z: snap.pos_z,
                                                    speed_kph: snap.speed_kph().max(0.0),
                                                    gear: snap.gear,
                                                    rpm_pct: ((snap.rpm / snap.rpm_max.max(1000.0)).clamp(0.0, 1.0) * 100.0).round() as u8,
                                                    throttle_pct: (snap.throttle.clamp(0.0, 1.0) * 100.0).round() as u8,
                                                    brake_pct: (snap.brake.clamp(0.0, 1.0) * 100.0).round() as u8,
                                                });
                                                if !valid {
                                                    let reasons = if rt.local_invalid_reasons.is_empty() {
                                                        "неизвестная причина".into()
                                                    } else {
                                                        rt.local_invalid_reasons.join("; ")
                                                    };
                                                    log_warnings.push(format!(
                                                        "Заезд завершён как НЕВАЛИД. Причина: {}",
                                                        reasons
                                                    ));
                                                }
                                                // Always show local FinalEntry and persist to local history
                                                // (even in a room / remote VPS that may not echo FinalResults).
                                                let my_id = rt
                                                    .hud
                                                    .my_driver_id
                                                    .clone()
                                                    .unwrap_or_else(|| "local".into());
                                                let entry = FinalEntry {
                                                    position: 1,
                                                    driver_id: my_id,
                                                    name: rt.local_driver_name.clone(),
                                                    vehicle_name: rt.hud.detected_vehicle.clone(),
                                                    status: DriverStatus::Finished,
                                                    total_ms: Some(total_ms),
                                                    best_lap_ms,
                                                    drag_metrics: None,
                                                    valid,
                                                    invalid_reasons: rt.local_invalid_reasons.clone(),
                                                    trail: rt.current_trail.clone(),
                                                    false_start: rt.hud.false_start,
                                                    penalty_ms: 0,
                                                    best_sectors_ms: rt.hud.best_sectors_ms.clone(),
                                                };
                                                if rt.hud.final_results.is_empty() {
                                                    rt.hud.final_results = vec![entry.clone()];
                                                }
                                                let rc = rt
                                                    .hud
                                                    .room_code
                                                    .clone()
                                                    .unwrap_or_else(|| "SOLO".into());
                                                let (tid, tname) = rt
                                                    .active_track
                                                    .as_ref()
                                                    .map(|t| (t.id.clone(), t.name.clone()))
                                                    .unwrap_or_else(|| {
                                                        ("solo-circuit".into(), "Solo Circuit".into())
                                                    });
                                                save_history_async(
                                                    runtime.clone(),
                                                    rc,
                                                    tid,
                                                    tname,
                                                    vec![entry],
                                                );
                                                ws_msgs.push(ClientMsg::RaceFinished {
                                                    total_ms,
                                                    best_lap_ms,
                                                    drag_metrics: None,
                                                    valid,
                                                    trail: downsample_trail(&rt.current_trail, 400),
                                                    best_sectors_ms: rt.hud.best_sectors_ms.clone(),
                                                });
                                            }
                                            CircuitEvent::Violation { kind, lap, details } => {
                                                let reason = format!("{:?} (круг {}): {}", kind, lap, details);
                                                log_warnings.push(format!("НЕВАЛИД (Circuit) — {}", reason));
                                                if !rt.local_invalid_reasons.contains(&reason) {
                                                    rt.local_invalid_reasons.push(reason);
                                                }
                                                rt.hud.last_violation = Some(details.clone());
                                                ws_msgs.push(ClientMsg::Violation {
                                                    kind,
                                                    lap,
                                                    details,
                                                });
                                            }
                                        }
                                    }
                                }
                                ActiveEngine::FreeDragy(eng) => {
                                    let events = eng.update(&snap);
                                    rt.hud.race_state = eng.status_label().into();
                                    rt.hud.elapsed_ms = eng.elapsed_ms(snap.t_mono_ns);
                                    rt.hud.free_dragy_dist_m = eng.distance_m();
                                    if matches!(eng.state(), draggy_core::FreeDragyState::Running) {
                                        should_record_trail = true;
                                        should_update_ghost = true;
                                    }
                                    for ev in events {
                                        force_push = true;
                                        match ev {
                                            FreeDragyEvent::Started => {
                                                should_clear_trail = true;
                                                should_record_trail = true;
                                                ghost_reset = true;
                                            }
                                            FreeDragyEvent::MetricsUpdated(m) => {
                                                rt.hud.drag_metrics = Some(m);
                                                pending_sound = Some("gate");
                                            }
                                            FreeDragyEvent::RollFinished {
                                                label,
                                                time_ms,
                                                metrics,
                                            } => {
                                                rt.hud.drag_metrics = Some(metrics.clone());
                                                pending_sound = Some("finish");
                                                let entry = FinalEntry {
                                                    position: 1,
                                                    driver_id: "local".into(),
                                                    name: rt.local_driver_name.clone(),
                                                    vehicle_name: rt.hud.detected_vehicle.clone(),
                                                    status: DriverStatus::Finished,
                                                    total_ms: Some(time_ms),
                                                    best_lap_ms: None,
                                                    drag_metrics: Some(metrics),
                                                    valid: true,
                                                    invalid_reasons: Vec::new(),
                                                    trail: rt.current_trail.clone(),
                                                    false_start: false,
                                                    penalty_ms: 0,
                                                    best_sectors_ms: Vec::new(),
                                                };
                                                rt.hud.final_results = vec![entry.clone()];
                                                let slug = label
                                                    .to_ascii_lowercase()
                                                    .replace(' ', "-")
                                                    .replace('/', "-");
                                                save_history_async(
                                                    runtime.clone(),
                                                    "FREE".into(),
                                                    format!("free-{}", slug),
                                                    format!("Free Dragy ({})", label),
                                                    vec![entry],
                                                );
                                            }
                                            FreeDragyEvent::RunFinished(m) => {
                                                rt.hud.drag_metrics = Some(m.clone());
                                                pending_sound = Some("finish");
                                                ghost_commit = Some((true, m.total_ms));
                                                rt.current_trail.push(TrailPoint {
                                                    x: snap.pos_x,
                                                    z: snap.pos_z,
                                                    speed_kph: snap.speed_kph().max(0.0),
                                                    gear: snap.gear,
                                                    rpm_pct: ((snap.rpm / snap.rpm_max.max(1000.0)).clamp(0.0, 1.0) * 100.0).round() as u8,
                                                    throttle_pct: (snap.throttle.clamp(0.0, 1.0) * 100.0).round() as u8,
                                                    brake_pct: (snap.brake.clamp(0.0, 1.0) * 100.0).round() as u8,
                                                });
                                                let entry = FinalEntry {
                                                    position: 1,
                                                    driver_id: "local".into(),
                                                    name: rt.local_driver_name.clone(),
                                                    vehicle_name: rt.hud.detected_vehicle.clone(),
                                                    status: DriverStatus::Finished,
                                                    total_ms: Some(m.total_ms),
                                                    best_lap_ms: None,
                                                    drag_metrics: Some(m),
                                                    valid: true,
                                                    invalid_reasons: Vec::new(),
                                                    trail: rt.current_trail.clone(),
                                                    false_start: false,
                                                    penalty_ms: 0,
                                                    best_sectors_ms: Vec::new(),
                                                };
                                                rt.hud.final_results = vec![entry.clone()];
                                                let dist_m = rt.free_dragy_target_m.round() as u32;
                                                save_history_async(
                                                    runtime.clone(),
                                                    "FREE".into(),
                                                    format!("free-dragy-{}m", dist_m),
                                                    format!("Free Dragy ({}m)", dist_m),
                                                    vec![entry],
                                                );
                                            }
                                            FreeDragyEvent::Staged => {}
                                        }
                                    }
                                }
                                ActiveEngine::None => {}
                            }
                            }

                            if let Some((valid, run_ms)) = ghost_commit {
                                rt.commit_ghost_pb(valid, run_ms);
                            }
                            if ghost_reset {
                                rt.reset_ghost_run();
                            }
                            if should_update_ghost {
                                let el = rt.hud.elapsed_ms;
                                rt.update_ghost_delta(&snap, el);
                            }

                            if should_clear_trail {
                                rt.current_trail.clear();
                            }
                            if should_record_trail {
                                rt.record_trail_point(&snap);
                            }

                            if let Some(s) = pending_sound {
                                rt.emit_sound(s);
                            }
                            for w in log_warnings {
                                rt.log("WARN", w);
                            }
                            for m in ws_msgs {
                                rt.send_ws(m);
                            }
                            // Broadcast live speed/position/staging at ~4 Hz whenever in a multiplayer room as a Racer
                            if tick_count % 30 == 0
                                && rt.ws_out_tx.is_some()
                                && !rt.hud.spectator_mode
                            {
                                let (lap, gate_idx, dist_to_next_m, in_start_zone) = match &rt.engine {
                                    ActiveEngine::Circuit(eng) => (
                                        eng.current_lap(),
                                        eng.last_crossed_gate_idx(),
                                        eng.dist_to_next_gate_m(&snap),
                                        eng.is_in_start_zone(&snap),
                                    ),
                                    ActiveEngine::Drag(eng) => (
                                        1,
                                        eng.next_gate_idx(),
                                        eng.dist_to_next_gate_m(&snap),
                                        eng.is_in_start_zone(&snap),
                                    ),
                                    _ => (0, 0, f32::MAX, snap.speed_mps.abs() <= 0.5),
                                };
                                rt.send_ws(ClientMsg::Progress {
                                    lap,
                                    gate_idx,
                                    dist_to_next_m,
                                    speed_kph: snap.speed_kph().max(0.0),
                                    pos_x: snap.pos_x,
                                    pos_z: snap.pos_z,
                                    heading_rad: snap.heading_rad,
                                    gear: snap.gear,
                                    elapsed_ms: rt.hud.elapsed_ms,
                                    in_start_zone,
                                });
                            }
                        }
                        Err(_) => {
                            if rt.hud.connected_telemetry {
                                rt.hud.connected_telemetry = false;
                                force_push = true;
                            }
                        }
                    }

                    // Throttle HUD IPC updates to ~30 Hz (every 4 ticks at 120 Hz) or immediately on event
                    if force_push || tick_count % 4 == 0 {
                        rt.push_hud();
                    }
                }

                let spent = tick_start.elapsed();
                if spent < tick_duration {
                    std::thread::sleep(tick_duration - spent);
                }
            }
        })
        .expect("spawn telemetry thread");
}

/// Spawn WebSocket client task connected to a DRAGGY Live Timing server with automatic reconnect.
pub async fn connect_ws_room(
    runtime: Arc<Mutex<ClientRuntime>>,
    server_url: String,
    room_code: String,
    driver_name: String,
    truck_label: String,
    password: Option<String>,
    role: DriverRole,
) -> Result<(), String> {
    let (ws_stream, _) = tokio_tungstenite::connect_async(&server_url)
        .await
        .map_err(|e| format!("Не удалось подключиться к {}: {}", server_url, e))?;

    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<ClientMsg>();

    let (t_ms, client_id) = {
        let mut rt = runtime.lock().unwrap();
        rt.hud.kicked_message = None;
        rt.hud.ws_reconnecting = false;
        rt.hud.my_driver_id = None;
        rt.hud.my_role = role.as_str().into();
        rt.hud.spectator_mode = role.is_non_racer();
        let cid = if rt.client_id.trim().is_empty() {
            None
        } else {
            Some(rt.client_id.clone())
        };
        (rt.epoch.elapsed().as_millis() as u64, cid)
    };
    let join_msg = ClientMsg::JoinRoom {
        room_code: room_code.clone(),
        driver_name: driver_name.clone(),
        truck_label: truck_label.clone(),
        password: password.clone(),
        role,
        client_id: client_id.clone(),
        protocol_version: PROTOCOL_VERSION,
    };
    let _ = out_tx.send(ClientMsg::Ping { client_t_ms: t_ms });
    let _ = out_tx.send(join_msg.clone());

    let rt_clone = runtime.clone();
    let reconnect_url = server_url.clone();
    let handle = tokio::spawn(async move {
        let mut current_stream = Some(ws_stream);
        let mut backoff_secs = 1u64;

        'reconnect: loop {
            let mut is_reconnect = false;
            let stream = match current_stream.take() {
                Some(s) => s,
                None => {
                    is_reconnect = true;
                    {
                        let mut rt = rt_clone.lock().unwrap();
                        rt.hud.ws_reconnecting = true;
                        rt.log(
                            "WARN",
                            format!("Связь с сервером потеряна — переподключение через {}с...", backoff_secs),
                        );
                        rt.push_hud();
                    }
                    tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                    backoff_secs = (backoff_secs * 2).min(5);
                    match tokio_tungstenite::connect_async(&reconnect_url).await {
                        Ok((s, _)) => {
                            let mut rt = rt_clone.lock().unwrap();
                            rt.hud.ws_reconnecting = false;
                            rt.log("INFO", "Соединение с комнатой восстановлено!");
                            rt.push_hud();
                            backoff_secs = 1;
                            s
                        }
                        Err(_) => continue 'reconnect,
                    }
                }
            };

            let (mut ws_tx, mut ws_rx) = stream.split();
            if is_reconnect {
                // Drain stale Progress messages queued while disconnected before sending fresh JoinRoom
                while out_rx.try_recv().is_ok() {}
                let t = rt_clone.lock().unwrap().epoch.elapsed().as_millis() as u64;
                if let Ok(pj) = serde_json::to_string(&ClientMsg::Ping { client_t_ms: t }) {
                    let _ = ws_tx.send(Message::Text(pj.into())).await;
                }
                if let Ok(jj) = serde_json::to_string(&join_msg) {
                    let _ = ws_tx.send(Message::Text(jj.into())).await;
                }
            }

            let mut ping_interval = tokio::time::interval(Duration::from_secs(5));
            let mut kicked = false;
            loop {
                tokio::select! {
                    _ = ping_interval.tick() => {
                        let t_ms = { rt_clone.lock().unwrap().epoch.elapsed().as_millis() as u64 };
                        if let Ok(json) = serde_json::to_string(&ClientMsg::Ping { client_t_ms: t_ms }) {
                            if ws_tx.send(Message::Text(json.into())).await.is_err() {
                                break;
                            }
                        }
                    }
                    Some(msg) = out_rx.recv() => {
                        if let Ok(json) = serde_json::to_string(&msg) {
                            if ws_tx.send(Message::Text(json.into())).await.is_err() {
                                break;
                            }
                        }
                    }
                    maybe_in = ws_rx.next() => {
                        let Some(Ok(msg)) = maybe_in else { break; };
                        if let Message::Text(text) = msg {
                            match serde_json::from_str::<ServerMsg>(&text) {
                                Err(e) => {
                                    let preview: String = text.chars().take(180).collect();
                                    if let Ok(mut rt) = rt_clone.lock() {
                                        rt.log(
                                            "WARN",
                                            format!(
                                                "Неизвестный формат сообщения от сервера: {} | {}",
                                                e, preview
                                            ),
                                        );
                                    }
                                }
                                Ok(srv_msg) => {
                                let mut rt = rt_clone.lock().unwrap();
                                match srv_msg {
                                    ServerMsg::Pong { client_t_ms, .. } => {
                                        let now_ms = rt.epoch.elapsed().as_millis() as u64;
                                        rt.hud.rtt_ms = now_ms.saturating_sub(client_t_ms);
                                    }
                                    ServerMsg::Welcome { driver_id, is_host, protocol_version } => {
                                        rt.hud.my_driver_id = Some(driver_id);
                                        rt.hud.is_host = is_host;
                                        rt.hud.ws_reconnecting = false;
                                        if protocol_version != PROTOCOL_VERSION {
                                            let warn = format!(
                                                "Версия сервера (v{}) отличается от клиента (v{}) — обновите draggy-server!",
                                                protocol_version, PROTOCOL_VERSION
                                            );
                                            rt.log("WARN", &warn);
                                            rt.hud.server_error_msg = Some(warn);
                                            rt.hud.server_error_seq += 1;
                                        }
                                        // Sync spectator mode if already toggled before joining
                                        if rt.hud.spectator_mode {
                                            rt.send_ws(ClientMsg::SetSpectator { spectator: true });
                                        }
                                        // If host already selected a track before creating the room, push it immediately
                                        if is_host {
                                            if let Some(t) = rt.active_track.clone() {
                                                rt.send_ws(ClientMsg::HostSetTrack { track: t });
                                            }
                                        }
                                        rt.push_hud();
                                    }
                                ServerMsg::RoomState {
                                    room_code,
                                    host_id,
                                    track,
                                    drivers,
                                    phase,
                                    has_password,
                                    false_start_policy,
                                    dnf_timeout_sec,
                                } => {
                                    let prev_phase = rt.hud.room_phase.clone();
                                    rt.hud.room_code = Some(room_code);
                                    rt.hud.room_has_password = has_password;
                                    rt.hud.host_id = Some(host_id.clone());
                                    rt.hud.false_start_policy = false_start_policy;
                                    rt.hud.dnf_timeout_sec = dnf_timeout_sec;
                                    if let Some(my_id) = rt.hud.my_driver_id.clone() {
                                        rt.hud.is_host = my_id == host_id;
                                        let any_explicit_judge =
                                            drivers.iter().any(|d| d.role == DriverRole::Judge);
                                        if let Some(me) = drivers.iter().find(|d| d.driver_id == my_id) {
                                            rt.hud.my_role = me.role.as_str().into();
                                            rt.hud.spectator_mode = me.role.is_non_racer();
                                            rt.hud.my_selected_for_race = me.selected_for_race;
                                            rt.hud.my_penalty_ms = me.penalty_ms;
                                            rt.hud.my_status = format!("{:?}", me.status).to_lowercase();
                                            rt.hud.is_judge = me.role == DriverRole::Judge
                                                || (rt.hud.is_host && !any_explicit_judge);
                                        }
                                    }
                                    rt.hud.drivers = drivers;
                                    rt.hud.room_phase = match phase {
                                        RoomPhase::Lobby => "lobby",
                                        RoomPhase::Countdown => "countdown",
                                        RoomPhase::Racing => "racing",
                                        RoomPhase::Finished => "finished",
                                    }.into();
                                    // Reset local engine if server returned room to Lobby from an active race/countdown
                                    // (ensures reset works even with older draggy-server binaries!)
                                    let in_free_dragy =
                                        matches!(rt.engine, ActiveEngine::FreeDragy(_));
                                    if !in_free_dragy
                                        && phase == RoomPhase::Lobby
                                        && matches!(prev_phase.as_str(), "countdown" | "racing" | "finished")
                                    {
                                        if let Some(t) = rt.active_track.clone() {
                                            rt.set_track(t);
                                        } else {
                                            rt.countdown = None;
                                            rt.hud.lights_active = 0;
                                            rt.hud.elapsed_ms = 0;
                                            rt.hud.race_state = "idle".into();
                                            rt.hud.gate_splits.clear();
                                            rt.hud.final_results.clear();
                                            rt.reset_ghost_run();
                                        }
                                    } else if let Some(t) = track {
                                        let track_changed_on_server =
                                            rt.last_room_track.as_ref() != Some(&t);
                                        rt.last_room_track = Some(t.clone());
                                        // Only switch off FreeDragy if the host actually loaded a NEW track
                                        if (!in_free_dragy || track_changed_on_server)
                                            && rt.active_track.as_ref() != Some(&t)
                                        {
                                            rt.set_track(t);
                                        }
                                    }
                                    rt.push_hud();
                                }
                                ServerMsg::Kicked { reason } => {
                                    rt.log("WARN", format!("Исключён из комнаты: {}", reason));
                                    rt.hud.room_code = None;
                                    rt.hud.room_has_password = false;
                                    rt.hud.host_id = None;
                                    rt.hud.my_driver_id = None;
                                    rt.hud.is_host = false;
                                    rt.hud.standings.clear();
                                    rt.hud.drivers.clear();
                                    rt.hud.kicked_message = Some(reason);
                                    rt.ws_out_tx = None;
                                    rt.push_hud();
                                    kicked = true;
                                    break;
                                }
                                ServerMsg::CountdownStart { start_in_ms, lights_sequence_ms } => {
                                    rt.log("INFO", format!("Судья запустил светофор ({} мс)", start_in_ms));
                                    rt.opponent_trails.clear();
                                    rt.arm_countdown(start_in_ms, lights_sequence_ms);
                                    rt.push_hud();
                                }
                                ServerMsg::RollingStartOpen => {
                                    rt.log("INFO", "Судья открыл старт с хода — пересеките стартовую линию!");
                                    rt.opponent_trails.clear();
                                    if !rt.hud.spectator_mode && rt.hud.my_selected_for_race {
                                        rt.arm_rolling_start();
                                    }
                                    rt.push_hud();
                                }
                                ServerMsg::Announcement { text, kind } => {
                                    rt.log("INFO", format!("Объявление судьи: {}", text));
                                    let snd = if kind == "red_flag" { "alert_red" } else { "notify" };
                                    rt.emit_sound(snd);
                                    rt.hud.announcement_text = Some(text);
                                    rt.hud.announcement_kind = kind;
                                    rt.hud.announcement_seq += 1;
                                    rt.hud.announcement_progress = 1.0;
                                    rt.announcement_expires_at = Some(Instant::now() + Duration::from_secs(6));
                                    rt.push_hud();
                                }
                                ServerMsg::RaceReset => {
                                    rt.log("INFO", "Админ сбросил заезд для всех участников");
                                    rt.opponent_trails.clear();
                                    if let Some(t) = rt.active_track.clone() {
                                        rt.set_track(t);
                                    } else {
                                        rt.hud.gate_splits.clear();
                                        rt.hud.final_results.clear();
                                        rt.hud.elapsed_ms = 0;
                                        rt.hud.lights_active = 0;
                                        rt.countdown = None;
                                        rt.reset_ghost_run();
                                    }
                                    rt.push_hud();
                                }
                                ServerMsg::LiveStandings { entries, .. } => {
                                    // Record fallback live trails for all running participants so Compare works even with older servers
                                    if rt.hud.room_phase == "racing" || rt.hud.room_phase == "countdown" {
                                        for e in &entries {
                                            if matches!(e.status, DriverStatus::Running)
                                                && (e.pos_x != 0.0 || e.pos_z != 0.0)
                                            {
                                                let buf = rt
                                                    .opponent_trails
                                                    .entry(e.driver_id.clone())
                                                    .or_default();
                                                if buf.len() < 600 {
                                                        let push_pt = match buf.last() {
                                                            None => true,
                                                            Some(last) => {
                                                                let dx = e.pos_x - last.x;
                                                                let dz = e.pos_z - last.z;
                                                                dx * dx + dz * dz >= 9.0
                                                                    || (e.gear > 0 && e.gear != last.gear)
                                                            }
                                                        };
                                                        if push_pt {
                                                            buf.push(TrailPoint {
                                                                x: e.pos_x,
                                                                z: e.pos_z,
                                                                speed_kph: e.speed_kph.max(0.0),
                                                                gear: e.gear,
                                                                rpm_pct: 0,
                                                                throttle_pct: 0,
                                                                brake_pct: 0,
                                                            });
                                                        }
                                                }
                                            }
                                        }
                                    }
                                    rt.hud.standings = entries;
                                    rt.push_hud();
                                }
                                ServerMsg::GateSplit { record } => {
                                    let dup = rt.hud.gate_splits.iter().any(|s| {
                                        s.driver_id == record.driver_id
                                            && s.lap == record.lap
                                            && s.gate_idx == record.gate_idx
                                    });
                                    if !dup {
                                        rt.hud.gate_splits.push(record);
                                    }
                                    rt.push_hud();
                                }
                                ServerMsg::FinalResults { mut results } => {
                                    rt.hud.room_phase = "finished".into();
                                    // Attach local trail for self, and fallback recorded trails for opponents if server didn't send them
                                    let my_id_opt = rt.hud.my_driver_id.clone();
                                    for entry in &mut results {
                                        if Some(&entry.driver_id) == my_id_opt.as_ref() {
                                            if entry.trail.is_empty() && !rt.current_trail.is_empty() {
                                                entry.trail = rt.current_trail.clone();
                                            }
                                            if entry.vehicle_name.is_none() {
                                                entry.vehicle_name = rt.hud.detected_vehicle.clone();
                                            }
                                        } else if entry.trail.is_empty() {
                                            if let Some(opp_trail) = rt.opponent_trails.get(&entry.driver_id) {
                                                if !opp_trail.is_empty() {
                                                    entry.trail = opp_trail.clone();
                                                }
                                            }
                                        }
                                    }
                                    rt.hud.final_results = results.clone();
                                    // Save multiplayer results locally when connected to a remote server
                                    // (for >1 drivers or spectator mode; single local driver is already saved on finish)
                                    let has_any_time = results.iter().any(|e| {
                                        e.total_ms.is_some()
                                            || e.best_lap_ms.is_some()
                                            || e.drag_metrics.is_some()
                                    });
                                    let should_save = rt.local_server.is_none()
                                        && !results.is_empty()
                                        && has_any_time
                                        && (results.len() > 1 || rt.hud.spectator_mode);
                                    if should_save {
                                        let rc = rt.hud.room_code.clone().unwrap_or_else(|| "MP".into());
                                        let (tid, tname) = rt
                                            .active_track
                                            .as_ref()
                                            .map(|t| (t.id.clone(), t.name.clone()))
                                            .unwrap_or_else(|| ("mp-track".into(), "Track".into()));
                                        save_history_async(rt_clone.clone(), rc, tid, tname, results);
                                    }
                                    rt.push_hud();
                                }
                                ServerMsg::Error { message } => {
                                    let friendly = if message.contains("unknown variant `judge_") {
                                        format!(
                                            "Сервер не поддерживает судейские команды (нужно обновить draggy-server на VPS/сервере!): {}",
                                            message
                                        )
                                    } else {
                                        message
                                    };
                                    rt.log("ERROR", format!("Ошибка сервера: {}", friendly));
                                    rt.hud.last_violation = Some(friendly.clone());
                                    rt.hud.server_error_msg = Some(friendly);
                                    rt.hud.server_error_seq += 1;
                                    rt.push_hud();
                                }
                                }
                            }
                            }
                        }
                    }
                }
            }
            if kicked {
                break 'reconnect;
            }
        }
    });

    let mut rt = runtime.lock().unwrap();
    if let Some(old) = rt.ws_abort.take() {
        old.abort();
    }
    rt.ws_out_tx = Some(out_tx);
    rt.ws_abort = Some(handle);
    rt.set_engine_mp_locked(true);
    Ok(())
}

/// Downsample trail while ALWAYS preserving every gear-shift transition point!
fn downsample_trail(points: &[TrailPoint], max_points: usize) -> Vec<TrailPoint> {
    if points.len() <= max_points || max_points < 2 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;

    // 1. Always keep gear shift points (both the point before and the new gear point)
    let mut prev_gear = 0;
    for (i, p) in points.iter().enumerate() {
        if p.gear > 0 {
            if prev_gear > 0 && p.gear != prev_gear {
                keep[i] = true;
                if i > 0 {
                    keep[i - 1] = true;
                }
            }
            prev_gear = p.gear;
        }
    }

    // 2. Fill remaining budget with evenly spaced samples
    let kept_count = keep.iter().filter(|&&k| k).count();
    let remaining = max_points.saturating_sub(kept_count);
    if remaining > 0 {
        let last_idx = points.len() - 1;
        for i in 0..remaining {
            let idx = ((i + 1) * last_idx) / (remaining + 1);
            keep[idx] = true;
        }
    }

    points
        .iter()
        .enumerate()
        .filter(|(i, _)| keep[*i])
        .map(|(_, p)| *p)
        .collect()
}

pub fn make_demo_track(kind: &str) -> TrackConfig {
    if kind == "drag" {
        TrackConfig {
            schema_version: 1,
            id: "ats-demo-drag-402m".into(),
            name: "Demo 1/4 Mile Drag Strip (402m)".into(),
            game: GameKind::Ats,
            mode: RaceMode::Drag,
            laps: 1,
            start_type: StartType::AutoRollout,
            start_zone: Some(StartZone {
                center: Vec2::new(0.0, 0.0),
                radius_m: 15.0,
                trigger_speed_mps: 0.1,
            }),
            gates: vec![Gate2D {
                index: 0,
                kind: GateKind::Finish,
                name: "Finish (402.3m)".into(),
                a: Vec2::new(402.336, -15.0),
                b: Vec2::new(402.336, 15.0),
                normal: Vec2::new(1.0, 0.0),
            }],
            regulations: Regulations::default(),
        }
    } else {
        TrackConfig {
            schema_version: 1,
            id: "ats-demo-circuit-ring".into(),
            name: "Demo Oval Circuit (3 Laps)".into(),
            game: GameKind::Ats,
            mode: RaceMode::Circuit,
            laps: 3,
            start_type: StartType::Rolling,
            start_zone: None,
            gates: vec![
                Gate2D {
                    index: 0,
                    kind: GateKind::StartFinish,
                    name: "Start / Finish".into(),
                    a: Vec2::new(185.0, 0.0),
                    b: Vec2::new(215.0, 0.0),
                    normal: Vec2::new(0.0, 1.0),
                },
                Gate2D {
                    index: 1,
                    kind: GateKind::Sector,
                    name: "Sector 1".into(),
                    a: Vec2::new(0.0, 185.0),
                    b: Vec2::new(0.0, 215.0),
                    normal: Vec2::new(-1.0, 0.0),
                },
                Gate2D {
                    index: 2,
                    kind: GateKind::Sector,
                    name: "Sector 2".into(),
                    a: Vec2::new(-215.0, 0.0),
                    b: Vec2::new(-185.0, 0.0),
                    normal: Vec2::new(0.0, -1.0),
                },
                Gate2D {
                    index: 3,
                    kind: GateKind::Sector,
                    name: "Sector 3".into(),
                    a: Vec2::new(0.0, -215.0),
                    b: Vec2::new(0.0, -185.0),
                    normal: Vec2::new(1.0, 0.0),
                },
            ],
            regulations: Regulations::default(),
        }
    }
}
