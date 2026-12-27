use serde::{Deserialize, Serialize};

use crate::track::TrackConfig;

/// Current multiplayer WebSocket protocol version for client/server compatibility checks.
pub const PROTOCOL_VERSION: u16 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomPhase {
    Lobby,
    Countdown,
    Racing,
    Finished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriverStatus {
    Lobby,
    Ready,
    Running,
    Finished,
    Dnf,
    Dsq,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViolationKind {
    FalseStart,
    TeleportOrF7,
    ShortcutMissedGate,
    CargoRegulation,
    TruckSwapped,
    ExcessiveDamage,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DragMetrics {
    pub total_ms: u64,
    pub reaction_ms: Option<u64>,
    pub zero_to_100_kph_ms: Option<u64>,
    pub zero_to_60_mph_ms: Option<u64>,
    #[serde(default)]
    pub zero_to_100_mph_ms: Option<u64>,
    #[serde(default)]
    pub sixty_ft_ms: Option<u64>,
    #[serde(default)]
    pub eighth_mile_ms: Option<u64>,
    #[serde(default)]
    pub eighth_mile_trap_kph: Option<f32>,
    pub quarter_mile_ms: Option<u64>,
    pub quarter_mile_trap_kph: Option<f32>,
    #[serde(default)]
    pub half_mile_ms: Option<u64>,
    #[serde(default)]
    pub half_mile_trap_kph: Option<f32>,
    #[serde(default)]
    pub km_1_ms: Option<u64>,
    #[serde(default)]
    pub km_1_trap_kph: Option<f32>,
    #[serde(default)]
    pub roll_60_100_kph_ms: Option<u64>,
    #[serde(default)]
    pub roll_40_80_mph_ms: Option<u64>,
    #[serde(default)]
    pub roll_100_200_kph_ms: Option<u64>,
    #[serde(default)]
    pub roll_60_130_mph_ms: Option<u64>,
    #[serde(default)]
    pub brake_100_0_kph_ms: Option<u64>,
    #[serde(default)]
    pub brake_100_0_kph_m: Option<f32>,
    #[serde(default)]
    pub brake_60_0_mph_ms: Option<u64>,
    #[serde(default)]
    pub brake_60_0_mph_m: Option<f32>,
    pub max_speed_kph: f32,
    pub elevation_delta_m: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriverRole {
    #[default]
    Racer,
    Spectator,
    Judge,
}

impl DriverRole {
    #[inline]
    pub fn is_non_racer(self) -> bool {
        !matches!(self, Self::Racer)
    }

    #[inline]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Racer => "racer",
            Self::Spectator => "spectator",
            Self::Judge => "judge",
        }
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum FalseStartPolicy {
    #[default]
    WarnOnly,
    TimePenalty {
        seconds: u16,
    },
    Dsq,
    AutoRestart,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DriverInfo {
    pub driver_id: String,
    pub name: String,
    pub truck_label: String,
    pub ready: bool,
    pub status: DriverStatus,
    #[serde(default)]
    pub spectator: bool,
    #[serde(default)]
    pub role: DriverRole,
    #[serde(default)]
    pub false_start: bool,
    #[serde(default)]
    pub penalty_ms: u64,
    #[serde(default = "default_true")]
    pub selected_for_race: bool,
    #[serde(default)]
    pub speed_kph: f32,
    #[serde(default)]
    pub gear: i32,
    #[serde(default)]
    pub elapsed_ms: u64,
    #[serde(default)]
    pub in_start_zone: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StandingEntry {
    pub position: u16,
    pub driver_id: String,
    pub name: String,
    pub status: DriverStatus,
    pub lap: u16,
    pub gate_idx: u16,
    pub dist_to_next_m: f32,
    pub speed_kph: f32,
    pub gap_to_leader_ms: Option<i64>,
    pub interval_ms: Option<i64>,
    pub last_lap_ms: Option<u64>,
    pub best_lap_ms: Option<u64>,
    pub valid: bool,
    #[serde(default)]
    pub pos_x: f64,
    #[serde(default)]
    pub pos_z: f64,
    #[serde(default)]
    pub heading_rad: f32,
    #[serde(default)]
    pub gear: i32,
    #[serde(default)]
    pub false_start: bool,
    #[serde(default)]
    pub penalty_ms: u64,
    #[serde(default)]
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GateSplitRecord {
    pub driver_id: String,
    pub driver_name: String,
    pub lap: u16,
    pub gate_idx: u16,
    pub gate_name: String,
    pub race_time_ms: u64,
    pub split_ms: u64,
    pub speed_kph: f32,
    pub gear: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TrailPoint {
    pub x: f64,
    pub z: f64,
    pub speed_kph: f32,
    #[serde(default)]
    pub gear: i32,
    #[serde(default)]
    pub rpm_pct: u8,
    #[serde(default)]
    pub throttle_pct: u8,
    #[serde(default)]
    pub brake_pct: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FinalEntry {
    pub position: u16,
    pub driver_id: String,
    pub name: String,
    #[serde(default)]
    pub vehicle_name: Option<String>,
    pub status: DriverStatus,
    pub total_ms: Option<u64>,
    pub best_lap_ms: Option<u64>,
    pub drag_metrics: Option<DragMetrics>,
    pub valid: bool,
    #[serde(default)]
    pub invalid_reasons: Vec<String>,
    #[serde(default)]
    pub trail: Vec<TrailPoint>,
    #[serde(default)]
    pub false_start: bool,
    #[serde(default)]
    pub penalty_ms: u64,
    #[serde(default)]
    pub best_sectors_ms: Vec<Option<u64>>,
}

/// Messages sent from Desktop Client -> Live Timing Server over WebSocket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    Ping {
        client_t_ms: u64,
    },
    JoinRoom {
        room_code: String,
        driver_name: String,
        truck_label: String,
        #[serde(default)]
        password: Option<String>,
        #[serde(default)]
        role: DriverRole,
        #[serde(default)]
        client_id: Option<String>,
        #[serde(default)]
        protocol_version: u16,
    },
    SetReady {
        ready: bool,
    },
    SetSpectator {
        spectator: bool,
    },
    HostSetRole {
        target_driver_id: String,
        role: DriverRole,
    },
    HostSetTrack {
        track: TrackConfig,
    },
    HostStartCountdown {
        /// Total delay until green light in milliseconds (typically 5000 ms).
        delay_ms: u32,
    },
    /// Judge opens rolling start (crossing start line now starts the timer for selected racers).
    JudgeStartRolling,
    /// Judge immediately finishes the active race (remaining running drivers marked DNF).
    JudgeFinishRace,
    /// Judge manually sets a driver's status (DSQ / DNF / Running).
    JudgeSetDriverStatus {
        target_driver_id: String,
        status: DriverStatus,
    },
    /// Judge sets/adds a time penalty in milliseconds for a driver (0 clears penalty).
    JudgeAddPenalty {
        target_driver_id: String,
        penalty_ms: u64,
    },
    /// Judge selects which racers participate in the next heat (both Drag and Circuit).
    JudgeSetSelectedDrivers {
        driver_ids: Vec<String>,
    },
    /// Judge configures false-start policy and auto-DNF timeout after leader finishes.
    JudgeSetRoomRaceConfig {
        false_start_policy: FalseStartPolicy,
        dnf_timeout_sec: u16,
    },
    /// Judge broadcasts a quick banner announcement to all participants' HUDs.
    JudgeAnnounce {
        text: String,
        kind: String,
    },
    HostResetRace,
    HostTransferAdmin {
        target_driver_id: String,
    },
    HostKickDriver {
        target_driver_id: String,
    },
    /// Periodic low-cost progress update (3-4 Hz).
    Progress {
        lap: u16,
        gate_idx: u16,
        dist_to_next_m: f32,
        speed_kph: f32,
        #[serde(default)]
        pos_x: f64,
        #[serde(default)]
        pos_z: f64,
        #[serde(default)]
        heading_rad: f32,
        #[serde(default)]
        gear: i32,
        #[serde(default)]
        elapsed_ms: u64,
        #[serde(default)]
        in_start_zone: bool,
    },
    /// Sent immediately upon interpolated gate crossing.
    GateCrossed {
        lap: u16,
        gate_idx: u16,
        race_time_ms: u64,
        split_ms: u64,
        speed_kph: f32,
        #[serde(default)]
        gear: i32,
    },
    RaceFinished {
        total_ms: u64,
        best_lap_ms: Option<u64>,
        drag_metrics: Option<DragMetrics>,
        valid: bool,
        #[serde(default)]
        trail: Vec<TrailPoint>,
        #[serde(default)]
        best_sectors_ms: Vec<Option<u64>>,
    },
    Violation {
        kind: ViolationKind,
        lap: u16,
        details: String,
    },
}

/// Messages broadcast from Live Timing Server -> Desktop Clients over WebSocket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMsg {
    Pong {
        client_t_ms: u64,
        server_t_ms: u64,
    },
    Welcome {
        driver_id: String,
        is_host: bool,
        #[serde(default)]
        protocol_version: u16,
    },
    RoomState {
        room_code: String,
        host_id: String,
        track: Option<TrackConfig>,
        drivers: Vec<DriverInfo>,
        phase: RoomPhase,
        #[serde(default)]
        has_password: bool,
        #[serde(default)]
        false_start_policy: FalseStartPolicy,
        #[serde(default)]
        dnf_timeout_sec: u16,
    },
    Kicked {
        reason: String,
    },
    CountdownStart {
        start_in_ms: u32,
        lights_sequence_ms: [u32; 5],
    },
    RollingStartOpen,
    Announcement {
        text: String,
        kind: String,
    },
    RaceReset,
    LiveStandings {
        tick: u64,
        entries: Vec<StandingEntry>,
    },
    GateSplit {
        record: GateSplitRecord,
    },
    FinalResults {
        results: Vec<FinalEntry>,
    },
    Error {
        message: String,
    },
}
