//! 3.5 `CombatChaseRules`, `StructureFloorRules` and `ReturnMovementRules`:
//! chase replan hysteresis, structure-floor probe and return-home spec constants/env gates.
//!
//! Pure rules are ported for parity and boundary testing; the live tuned chase loop in
//! [`super::chase`] keeps its own repath hysteresis until validated against 3.5 live traffic.
#![allow(dead_code)]

use crate::systems::skills::controllers::Vec3;

/// `CombatChaseRules.ChaseReplanMs`.
pub const CHASE_REPLAN_MS: i64 = 500;
/// `CombatChaseRules.ChaseReplanMetres`.
pub const CHASE_REPLAN_METRES: f32 = 1.5;
/// `CombatChaseRules.ChaseStartExtraMetres` (hysteresis).
pub const CHASE_START_EXTRA_METRES: f32 = 0.5;
/// `CombatChaseRules.ChaseWaypointArrivalMetres`.
pub const CHASE_WAYPOINT_ARRIVAL_METRES: f32 = 0.8;

/// `StructureFloorRules.FlatMetres` / `RiseMetres` / `MinLiftMetres`.
pub const STRUCTURE_FLOOR_FLAT_METRES: f32 = 3.0;
pub const STRUCTURE_FLOOR_RISE_METRES: f32 = 1.0;
pub const STRUCTURE_FLOOR_MIN_LIFT_METRES: f32 = 0.25;

/// `AAEMU_STRUCTURE_FLOOR` / `AAEMU_ZONE_STRUCTURE_FLOORS`.
pub fn structure_floor_enabled() -> bool {
    let env = std::env::var("AAEMU_STRUCTURE_FLOOR")
        .or_else(|_| std::env::var("AAEMU_ZONE_STRUCTURE_FLOORS"));
    !matches!(env.as_deref(), Ok("0" | "false" | "False"))
}

/// `ReturnMovementRules.ReturnTimeoutMs` / `HomeRadiusMetres` / `ReturnPlanRetries` /
/// `ReturnWaypointArrivalMetres`.
pub const RETURN_TIMEOUT_MS: i64 = 20_000;
pub const HOME_RADIUS_METRES: f32 = 2.0;
pub const RETURN_PLAN_RETRIES: u32 = 3;
pub const RETURN_WAYPOINT_ARRIVAL_METRES: f32 = 0.8;

/// `AAEMU_ZONE_RETURN_STOPS_SHORT`.
pub fn return_stops_short() -> bool {
    std::env::var("AAEMU_ZONE_RETURN_STOPS_SHORT").as_deref() != Ok("0")
}
/// `AAEMU_ZONE_RETURN_WITHOUT_ROUTE`.
pub fn return_without_route_enabled() -> bool {
    std::env::var("AAEMU_ZONE_RETURN_WITHOUT_ROUTE").as_deref() != Ok("0")
}
/// `AAEMU_ZONE_TELEPORT_HOME_HEIGHT`.
pub fn teleport_home_height_enabled() -> bool {
    std::env::var("AAEMU_ZONE_TELEPORT_HOME_HEIGHT").as_deref() != Ok("0")
}
/// `AAEMU_ZONE_TELEPORT_ENDS_WALK`.
pub fn teleport_ends_walk_enabled() -> bool {
    std::env::var("AAEMU_ZONE_TELEPORT_ENDS_WALK").as_deref() != Ok("0")
}
/// `AAEMU_ZONE_RETURN_NEW_HOSTILES`.
pub fn return_keeps_new_hostiles() -> bool {
    std::env::var("AAEMU_ZONE_RETURN_NEW_HOSTILES").as_deref() != Ok("0")
}

/// `CombatChaseRules.ChaseStopRange`.
pub fn chase_stop_range(attack_start_range_scale: f32) -> f32 {
    attack_start_range_scale
}

/// `CombatChaseRules.ChaseStartRange`: standing fighters start approaching `0.5 m` farther out.
pub fn chase_start_range(attack_start_range_scale: f32, approach_moving: bool) -> f32 {
    if approach_moving {
        attack_start_range_scale
    } else {
        attack_start_range_scale + CHASE_START_EXTRA_METRES
    }
}

/// `CombatChaseRules.ShouldReplanPath`: stationary target always replans; a moving approach
/// replans at most every 500 ms and only after the goal moved > 1.5 m (3D) from the last plan.
pub fn should_replan_path(
    approach_moving: bool,
    last_plan_ms: i64,
    now_ms: i64,
    last_plan_target: Vec3,
    goal: Vec3,
) -> bool {
    if !approach_moving {
        return true;
    }
    if now_ms - last_plan_ms < CHASE_REPLAN_MS {
        return false;
    }
    let dx = goal.x - last_plan_target.x;
    let dy = goal.y - last_plan_target.y;
    let dz = goal.z - last_plan_target.z;
    dx.hypot(dy).hypot(dz) > CHASE_REPLAN_METRES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chase_replan_and_hysteresis_match_csharp() {
        assert_eq!(CHASE_REPLAN_MS, 500);
        assert_eq!(CHASE_REPLAN_METRES, 1.5);
        assert_eq!(CHASE_START_EXTRA_METRES, 0.5);
        assert_eq!(CHASE_WAYPOINT_ARRIVAL_METRES, 0.8);

        assert_eq!(chase_stop_range(4.0), 4.0);
        assert_eq!(chase_start_range(4.0, true), 4.0);
        assert_eq!(chase_start_range(4.0, false), 4.5);

        let old = Vec3::new(100.0, 100.0, 10.0);
        // Not moving: always replan, even within the 500 ms window.
        assert!(should_replan_path(false, 1_000, 1_100, old, old));
        // Moving within window: never replan even if goal moved far.
        assert!(!should_replan_path(
            true,
            1_000,
            1_499,
            old,
            Vec3::new(200.0, 200.0, 10.0)
        ));
        // After window: only when goal moved > 1.5 m (3D).
        assert!(!should_replan_path(
            true,
            1_000,
            1_500,
            old,
            Vec3::new(101.5, 100.0, 10.0)
        ));
        assert!(should_replan_path(
            true,
            1_000,
            1_500,
            old,
            Vec3::new(101.6, 100.0, 10.0)
        ));
        // Z movement counts too.
        assert!(should_replan_path(
            true,
            1_000,
            1_500,
            old,
            Vec3::new(100.0, 100.0, 12.0)
        ));
    }

    #[test]
    fn structure_floor_and_return_spec_constants() {
        assert_eq!(STRUCTURE_FLOOR_FLAT_METRES, 3.0);
        assert_eq!(STRUCTURE_FLOOR_RISE_METRES, 1.0);
        assert_eq!(STRUCTURE_FLOOR_MIN_LIFT_METRES, 0.25);
        assert!(structure_floor_enabled());
        assert_eq!(RETURN_TIMEOUT_MS, 20_000);
        assert_eq!(HOME_RADIUS_METRES, 2.0);
        assert_eq!(RETURN_PLAN_RETRIES, 3);
        assert_eq!(RETURN_WAYPOINT_ARRIVAL_METRES, 0.8);
        assert!(return_stops_short());
        assert!(return_without_route_enabled());
        assert!(teleport_home_height_enabled());
        assert!(teleport_ends_walk_enabled());
        assert!(return_keeps_new_hostiles());
    }
}
