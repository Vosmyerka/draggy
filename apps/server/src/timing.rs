use std::cmp::Ordering;
use std::collections::HashMap;

use draggy_core::{DragMetrics, DriverRole, DriverStatus, FinalEntry, StandingEntry, TrailPoint};

/// Live in-memory telemetry/timing state for a single driver in a room.
#[derive(Debug, Clone)]
pub struct DriverLiveState {
    pub driver_id: String,
    pub name: String,
    pub truck_label: String,
    pub ready: bool,
    pub spectator: bool,
    pub role: DriverRole,
    pub status: DriverStatus,
    pub lap: u16,
    pub gate_idx: u16,
    pub dist_to_next_m: f32,
    pub speed_kph: f32,
    pub pos_x: f64,
    pub pos_z: f64,
    pub heading_rad: f32,
    pub gear: i32,
    pub elapsed_ms: u64,
    pub in_start_zone: bool,
    pub false_start: bool,
    pub penalty_ms: u64,
    pub selected_for_race: bool,
    pub last_lap_ms: Option<u64>,
    pub best_lap_ms: Option<u64>,
    pub best_sectors_ms: Vec<Option<u64>>,
    pub total_ms: Option<u64>,
    pub drag_metrics: Option<DragMetrics>,
    pub valid: bool,
    pub invalid_reasons: Vec<String>,
    /// Map `(lap, gate_idx) -> race_time_ms` for exact checkpoint-based Gap / Interval calculation.
    pub gate_times: HashMap<(u16, u16), u64>,
    pub last_crossed_key: Option<(u16, u16)>,
    pub trail: Vec<TrailPoint>,
}

impl DriverLiveState {
    pub fn new(driver_id: String, name: String, truck_label: String) -> Self {
        Self {
            driver_id,
            name,
            truck_label,
            ready: false,
            spectator: false,
            role: DriverRole::Racer,
            status: DriverStatus::Lobby,
            lap: 0,
            gate_idx: 0,
            dist_to_next_m: f32::MAX,
            speed_kph: 0.0,
            pos_x: 0.0,
            pos_z: 0.0,
            heading_rad: 0.0,
            gear: 0,
            elapsed_ms: 0,
            in_start_zone: false,
            false_start: false,
            penalty_ms: 0,
            selected_for_race: true,
            last_lap_ms: None,
            best_lap_ms: None,
            best_sectors_ms: Vec::new(),
            total_ms: None,
            drag_metrics: None,
            valid: true,
            invalid_reasons: Vec::new(),
            gate_times: HashMap::new(),
            last_crossed_key: None,
            trail: Vec::new(),
        }
    }

    pub fn reset_for_race(&mut self) {
        self.status = if self.spectator || !self.selected_for_race {
            DriverStatus::Lobby
        } else {
            DriverStatus::Running
        };
        self.lap = 1;
        self.gate_idx = 0;
        self.dist_to_next_m = f32::MAX;
        self.elapsed_ms = 0;
        self.false_start = false;
        self.penalty_ms = 0;
        self.last_lap_ms = None;
        self.best_lap_ms = None;
        self.best_sectors_ms.clear();
        self.total_ms = None;
        self.drag_metrics = None;
        self.valid = true;
        self.invalid_reasons.clear();
        self.gate_times.clear();
        self.last_crossed_key = None;
        self.trail.clear();
    }
}

fn status_rank(status: DriverStatus) -> u8 {
    match status {
        DriverStatus::Finished => 0,
        DriverStatus::Running => 1,
        DriverStatus::Ready | DriverStatus::Lobby => 2,
        DriverStatus::Dnf => 3,
        DriverStatus::Dsq => 4,
    }
}

/// Sort drivers in real time:
/// 1. Status (Finished < Running < DNF < DSQ)
/// 2. If both Finished: `total_ms` ASC
/// 3. If both Running: `lap` DESC -> `gate_idx` DESC -> `dist_to_next_m` ASC
///
/// Then compute `gap_to_leader_ms` and `interval_ms` using the difference in `race_time_ms`
/// at the SAME `(lap, gate_idx)` checkpoint (so gaps never jump in slow corners!).
pub fn compute_standings(drivers: &[&DriverLiveState]) -> Vec<StandingEntry> {
    let mut sorted: Vec<&DriverLiveState> = drivers
        .iter()
        .copied()
        .filter(|d| !d.spectator && d.selected_for_race)
        .collect();
    sorted.sort_by(|a, b| {
        status_rank(a.status)
            .cmp(&status_rank(b.status))
            .then_with(|| match (a.status, b.status) {
                (DriverStatus::Finished, DriverStatus::Finished) => {
                    let ta = a.total_ms.map(|t| t.saturating_add(a.penalty_ms)).unwrap_or(u64::MAX);
                    let tb = b.total_ms.map(|t| t.saturating_add(b.penalty_ms)).unwrap_or(u64::MAX);
                    ta.cmp(&tb)
                }
                _ => b
                    .lap
                    .cmp(&a.lap)
                    .then_with(|| b.gate_idx.cmp(&a.gate_idx))
                    .then_with(|| {
                        a.dist_to_next_m
                            .partial_cmp(&b.dist_to_next_m)
                            .unwrap_or(Ordering::Equal)
                    }),
            })
    });

    let leader = sorted.first().copied();
    let mut entries = Vec::with_capacity(sorted.len());

    for (idx, d) in sorted.iter().enumerate() {
        let gap_to_leader_ms = if idx == 0 {
            Some(0)
        } else if let Some(lead) = leader {
            compute_time_gap(d, lead)
        } else {
            None
        };

        let interval_ms = if idx == 0 {
            Some(0)
        } else {
            compute_time_gap(d, sorted[idx - 1])
        };

        entries.push(StandingEntry {
            position: (idx + 1) as u16,
            driver_id: d.driver_id.clone(),
            name: d.name.clone(),
            status: d.status,
            lap: d.lap,
            gate_idx: d.gate_idx,
            dist_to_next_m: if d.dist_to_next_m.is_finite() && d.dist_to_next_m < 1e9 {
                d.dist_to_next_m
            } else {
                0.0
            },
            speed_kph: d.speed_kph,
            gap_to_leader_ms,
            interval_ms,
            last_lap_ms: d.last_lap_ms,
            best_lap_ms: d.best_lap_ms,
            valid: d.valid,
            pos_x: d.pos_x,
            pos_z: d.pos_z,
            heading_rad: d.heading_rad,
            gear: d.gear,
            false_start: d.false_start,
            penalty_ms: d.penalty_ms,
            elapsed_ms: d.elapsed_ms,
        });
    }

    entries
}

/// Difference in milliseconds between `behind` and `ahead` at `behind`'s latest crossed checkpoint
/// (or final finish time if both finished).
fn compute_time_gap(behind: &DriverLiveState, ahead: &DriverLiveState) -> Option<i64> {
    if let (Some(t_b), Some(t_a)) = (behind.total_ms, ahead.total_ms) {
        let tb = t_b.saturating_add(behind.penalty_ms);
        let ta = t_a.saturating_add(ahead.penalty_ms);
        return Some(tb as i64 - ta as i64);
    }
    if let Some(key) = behind.last_crossed_key {
        if let (Some(&t_b), Some(&t_a)) = (behind.gate_times.get(&key), ahead.gate_times.get(&key))
        {
            return Some(t_b as i64 - t_a as i64);
        }
    }
    None
}

pub fn compute_final_results(drivers: &[&DriverLiveState]) -> Vec<FinalEntry> {
    let standings = compute_standings(drivers);
    let by_id: HashMap<&str, &DriverLiveState> =
        drivers.iter().map(|d| (d.driver_id.as_str(), *d)).collect();

    standings
        .into_iter()
        .filter_map(|s| {
            let d = by_id.get(s.driver_id.as_str())?;
            Some(FinalEntry {
                position: s.position,
                driver_id: d.driver_id.clone(),
                name: d.name.clone(),
                vehicle_name: Some(d.truck_label.clone()),
                status: d.status,
                total_ms: d.total_ms.map(|t| t.saturating_add(d.penalty_ms)),
                best_lap_ms: d.best_lap_ms,
                drag_metrics: d.drag_metrics.clone(),
                valid: d.valid,
                invalid_reasons: d.invalid_reasons.clone(),
                trail: d.trail.clone(),
                false_start: d.false_start,
                penalty_ms: d.penalty_ms,
                best_sectors_ms: d.best_sectors_ms.clone(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standings_sort_by_lap_gate_dist_and_compute_checkpoint_gaps() {
        let mut p1 = DriverLiveState::new("1".into(), "Alice".into(), "Kenworth".into());
        p1.reset_for_race();
        p1.lap = 2;
        p1.gate_idx = 1;
        p1.dist_to_next_m = 40.0;
        p1.gate_times.insert((2, 1), 45_000);
        p1.last_crossed_key = Some((2, 1));

        let mut p2 = DriverLiveState::new("2".into(), "Bob".into(), "Peterbilt".into());
        p2.reset_for_race();
        p2.lap = 2;
        p2.gate_idx = 1;
        p2.dist_to_next_m = 120.0;
        p2.gate_times.insert((2, 1), 46_250);
        p2.last_crossed_key = Some((2, 1));

        let entries = compute_standings(&[&p2, &p1]);
        assert_eq!(entries[0].name, "Alice");
        assert_eq!(entries[0].position, 1);
        assert_eq!(entries[0].gap_to_leader_ms, Some(0));

        assert_eq!(entries[1].name, "Bob");
        assert_eq!(entries[1].position, 2);
        assert_eq!(entries[1].gap_to_leader_ms, Some(1_250));
        assert_eq!(entries[1].interval_ms, Some(1_250));
    }

    #[test]
    fn penalties_dsq_dnf_and_heat_selection_work_correctly() {
        let mut p1 = DriverLiveState::new("1".into(), "Alice".into(), "Viper".into());
        p1.reset_for_race();
        p1.status = DriverStatus::Finished;
        p1.total_ms = Some(12_000);
        p1.penalty_ms = 5_000; // +5s penalty -> 17_000 effective!
        p1.false_start = true;

        let mut p2 = DriverLiveState::new("2".into(), "Bob".into(), "Mustang".into());
        p2.reset_for_race();
        p2.status = DriverStatus::Finished;
        p2.total_ms = Some(14_000);

        let mut p3 = DriverLiveState::new("3".into(), "Charlie".into(), "Kenworth".into());
        p3.reset_for_race();
        p3.status = DriverStatus::Dsq;

        let mut p4 = DriverLiveState::new("4".into(), "Bench".into(), "Peterbilt".into());
        p4.selected_for_race = false; // Not selected for this heat
        p4.reset_for_race();

        let entries = compute_standings(&[&p1, &p2, &p3, &p4]);
        assert_eq!(entries.len(), 3, "unselected racer must be excluded");
        assert_eq!(entries[0].name, "Bob");
        assert_eq!(entries[1].name, "Alice");
        assert!(entries[1].false_start);
        assert_eq!(entries[1].penalty_ms, 5_000);
        assert_eq!(entries[1].gap_to_leader_ms, Some(3_000));
        assert_eq!(entries[2].name, "Charlie");
        assert_eq!(entries[2].status, DriverStatus::Dsq);

        let finals = compute_final_results(&[&p1, &p2, &p3, &p4]);
        assert_eq!(finals[0].total_ms, Some(14_000));
        assert_eq!(finals[1].total_ms, Some(17_000));
        assert!(finals[1].false_start);
    }
}
