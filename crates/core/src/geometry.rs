use crate::track::{Gate2D, Vec2};

/// Result of a valid forward crossing of a 2D gate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateCrossing {
    /// Interpolation factor `t in [0.0, 1.0]` along the movement segment `pos_prev -> pos_curr`.
    pub alpha: f64,
    /// Exact interpolated monotonic timestamp in nanoseconds.
    pub t_cross_ns: u64,
    /// Exact 2D crossing point on the gate segment.
    pub point: Vec2,
    /// Interpolated speed in m/s at the crossing instant.
    pub speed_mps: f32,
}

/// Check if movement from `(pos_prev, t_prev_ns)` to `(pos_curr, t_curr_ns)` crosses `gate`
/// in the forward direction (`dot(move_vec, gate.normal) > 0`).
///
/// Uses exact 2D segment-segment intersection and linear interpolation of timestamp (~1-2 ms accuracy at 60-120 Hz).
pub fn check_gate_crossing(
    pos_prev: Vec2,
    t_prev_ns: u64,
    speed_prev_mps: f32,
    pos_curr: Vec2,
    t_curr_ns: u64,
    speed_curr_mps: f32,
    gate: &Gate2D,
) -> Option<GateCrossing> {
    let r = pos_curr.sub(pos_prev);
    // Ignore stationary frames
    if r.length_sq() < 1e-12 {
        return None;
    }

    // Must cross in the valid forward direction
    if r.dot(gate.normal) <= 0.0 {
        return None;
    }

    let s = gate.b.sub(gate.a);
    let denom = r.cross(s);
    // Parallel or collinear movement
    if denom.abs() < 1e-12 {
        return None;
    }

    let qp = gate.a.sub(pos_prev);
    let t = qp.cross(s) / denom;
    let u = qp.cross(r) / denom;

    // Require t in (0, 1] so a point sitting exactly on the line at pos_prev doesn't double-trigger.
    // Allow tiny epsilon on u for gate endpoints.
    const EPS_U: f64 = 1e-9;
    if t > 0.0 && t <= 1.0 && u >= -EPS_U && u <= 1.0 + EPS_U {
        let alpha = t.clamp(0.0, 1.0);
        let dt_ns = t_curr_ns.saturating_sub(t_prev_ns) as f64;
        let t_cross_ns = t_prev_ns.saturating_add((dt_ns * alpha).round() as u64);
        let point = pos_prev.add(r.scale(alpha));
        let speed_mps = speed_prev_mps + (speed_curr_mps - speed_prev_mps) * (alpha as f32);
        Some(GateCrossing {
            alpha,
            t_cross_ns,
            point,
            speed_mps,
        })
    } else {
        None
    }
}

/// Shortest Euclidean distance from point `p` to 2D line segment `[a, b]`.
/// Used for Live Timing progress sorting between checkpoints (`dist_to_next_m`).
#[inline]
pub fn distance_point_to_segment(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let ab = b.sub(a);
    let len_sq = ab.length_sq();
    if len_sq < 1e-12 {
        return p.distance(a);
    }
    let t = (p.sub(a).dot(ab) / len_sq).clamp(0.0, 1.0);
    let proj = a.add(ab.scale(t));
    p.distance(proj)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::GateKind;

    fn vertical_gate_at_x(x: f64) -> Gate2D {
        Gate2D {
            index: 0,
            kind: GateKind::StartFinish,
            name: "SF".into(),
            a: Vec2::new(x, -15.0),
            b: Vec2::new(x, 15.0),
            normal: Vec2::new(1.0, 0.0),
        }
    }

    #[test]
    fn forward_crossing_interpolates_timestamp_precisely() {
        let gate = vertical_gate_at_x(10.0);
        // Move from x=9.25 to x=10.25 over 10ms (10_000_000 ns) -> crosses at alpha = 0.75 -> +7.5 ms
        let res = check_gate_crossing(
            Vec2::new(9.25, 0.0),
            1_000_000_000,
            30.0,
            Vec2::new(10.25, 0.0),
            1_010_000_000,
            34.0,
            &gate,
        )
        .expect("should cross");

        assert!((res.alpha - 0.75).abs() < 1e-9);
        assert_eq!(res.t_cross_ns, 1_007_500_000);
        assert!((res.point.x - 10.0).abs() < 1e-9);
        assert!((res.speed_mps - 33.0).abs() < 1e-5);
    }

    #[test]
    fn reverse_crossing_is_rejected() {
        let gate = vertical_gate_at_x(10.0);
        let res = check_gate_crossing(
            Vec2::new(10.5, 0.0),
            1_000_000_000,
            10.0,
            Vec2::new(9.5, 0.0),
            1_010_000_000,
            10.0,
            &gate,
        );
        assert!(res.is_none());
    }

    #[test]
    fn passing_outside_gate_width_is_rejected() {
        let gate = vertical_gate_at_x(10.0); // z in [-15, 15]
        let res = check_gate_crossing(
            Vec2::new(9.0, 20.0),
            1_000_000_000,
            30.0,
            Vec2::new(11.0, 20.0),
            1_010_000_000,
            30.0,
            &gate,
        );
        assert!(res.is_none());
    }

    #[test]
    fn exact_landing_on_gate_does_not_double_trigger_next_frame() {
        let gate = vertical_gate_at_x(10.0);
        // Frame 1 lands exactly on x=10.0 (t = 1.0 -> triggers)
        let first = check_gate_crossing(
            Vec2::new(9.0, 0.0),
            1_000_000_000,
            20.0,
            Vec2::new(10.0, 0.0),
            1_010_000_000,
            20.0,
            &gate,
        );
        assert!(first.is_some());

        // Frame 2 starts on x=10.0 and moves to x=11.0 (t = 0.0 -> must NOT re-trigger)
        let second = check_gate_crossing(
            Vec2::new(10.0, 0.0),
            1_010_000_000,
            20.0,
            Vec2::new(11.0, 0.0),
            1_020_000_000,
            20.0,
            &gate,
        );
        assert!(second.is_none());
    }

    #[test]
    fn distance_to_segment_works() {
        let a = Vec2::new(0.0, -10.0);
        let b = Vec2::new(0.0, 10.0);
        assert!((distance_point_to_segment(Vec2::new(5.0, 0.0), a, b) - 5.0).abs() < 1e-9);
        assert!((distance_point_to_segment(Vec2::new(3.0, 14.0), a, b) - 5.0).abs() < 1e-9);
    }
}
