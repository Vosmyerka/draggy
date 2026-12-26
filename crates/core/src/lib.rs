pub mod engine;
pub mod geometry;
pub mod mock;
pub mod protocol;
pub mod scs_shm;
pub mod telemetry;
pub mod track;

pub use engine::{
    AntiCheatMonitor, CircuitEngine, CircuitEvent, CircuitState, DragEngine, DragEvent, DragState,
    FreeDragyEngine, FreeDragyEvent, FreeDragyState, TrackRecorder,
};
pub use geometry::{GateCrossing, check_gate_crossing, distance_point_to_segment};
pub use protocol::{
    ClientMsg, DragMetrics, DriverInfo, DriverRole, DriverStatus, FalseStartPolicy, FinalEntry,
    GateSplitRecord, PROTOCOL_VERSION, RoomPhase, ServerMsg, StandingEntry, TrailPoint,
    ViolationKind,
};
pub use telemetry::{GameId, TelemetryError, TelemetrySnapshot, TelemetrySource};
pub use track::{
    GameKind, Gate2D, GateKind, RaceMode, Regulations, StartType, StartZone, TrackConfig, Vec2,
};
