//! 3.5 `Models/Game/AI/RoamMovementRules` (`MovementRules.IsRoamDetour` / `IsAcceptableRoamPath`):
//! rejects roam routes whose length is excessive relative to the straight chord.
//!
//! The pure detour / polyline helpers and spec constants are ported ahead of the A* NavPlanner
//! leg wiring; they are exercised by the boundary tests below.
#![allow(dead_code)]

use crate::systems::skills::controllers::Vec3;

/// `RoamMovementRules.RoamDetourFactor`.
pub const ROAM_DETOUR_FACTOR: f32 = 2.0;
/// `RoamMovementRules.RoamDetourSlackMetres`.
pub const ROAM_DETOUR_SLACK_METRES: f32 = 3.0;
/// `RoamMovementRules.RoamTargetAttempts`.
pub const ROAM_TARGET_ATTEMPTS: usize = 4;
/// `RoamMovementRules.RoamWaypointArrivalMetres` (intermediate A* leg waypoint).
pub const ROAM_WAYPOINT_ARRIVAL_METRES: f32 = 0.75;
/// `RoamMovementRules.RoamGoalArrivalMetres` (end of a roam leg).
pub const ROAM_GOAL_ARRIVAL_METRES: f32 = 1.0;
/// `RoamMovementRules.RoamWallProbeHeightMetres`.
pub const ROAM_WALL_PROBE_HEIGHT_METRES: f32 = 1.0;

/// `AAEMU_ROAM_DETOUR` / `AAEMU_ZONE_ROAM_DETOUR`.
pub fn roam_detour_enabled() -> bool {
    let env =
        std::env::var("AAEMU_ROAM_DETOUR").or_else(|_| std::env::var("AAEMU_ZONE_ROAM_DETOUR"));
    !matches!(env.as_deref(), Ok("0" | "false" | "False"))
}

/// `RoamMovementRules.Flat`: horizontal distance between two points.
pub fn flat(from: Vec3, to: Vec3) -> f32 {
    (to.x - from.x).hypot(to.y - from.y)
}

/// `RoamMovementRules.RouteLength`: horizontal length along a polyline.
pub fn route_length(waypoints: &[Vec3]) -> f32 {
    if waypoints.len() < 2 {
        return 0.0;
    }
    let mut length = 0.0;
    for pair in waypoints.windows(2) {
        length += flat(pair[0], pair[1]);
    }
    length
}

/// `RoamMovementRules.IsRoamDetour`: route > `2 * chord + 3 m`.
pub fn is_roam_detour(route_metres: f32, chord_metres: f32) -> bool {
    roam_detour_enabled()
        && route_metres > ROAM_DETOUR_FACTOR * chord_metres + ROAM_DETOUR_SLACK_METRES
}

/// `RoamMovementRules.IsAcceptableRoamPath`: short chords need no path, longer ones require a
/// non-empty route that is not an excessive detour.
pub fn is_acceptable_roam_path(path: &[Vec3], chord_metres: f32) -> bool {
    if chord_metres <= 0.5 {
        return true;
    }
    if path.is_empty() {
        return false;
    }
    !is_roam_detour(route_length(path), chord_metres)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32) -> Vec3 {
        Vec3::new(x, y, 100.0)
    }

    #[test]
    fn spec_constants_match_csharp() {
        assert_eq!(ROAM_DETOUR_FACTOR, 2.0);
        assert_eq!(ROAM_DETOUR_SLACK_METRES, 3.0);
        assert_eq!(ROAM_TARGET_ATTEMPTS, 4);
        assert_eq!(ROAM_WAYPOINT_ARRIVAL_METRES, 0.75);
        assert_eq!(ROAM_GOAL_ARRIVAL_METRES, 1.0);
        assert_eq!(ROAM_WALL_PROBE_HEIGHT_METRES, 1.0);
        assert!(roam_detour_enabled());
    }

    #[test]
    fn flat_and_route_length_ignore_z() {
        assert_eq!(flat(v(0.0, 0.0), Vec3::new(3.0, 4.0, 250.0)), 5.0);
        assert_eq!(route_length(&[]), 0.0);
        assert_eq!(route_length(&[v(0.0, 0.0)]), 0.0);
        assert_eq!(
            route_length(&[v(0.0, 0.0), v(3.0, 4.0), v(3.0, 10.0)]),
            11.0
        );
    }

    #[test]
    fn detour_and_acceptable_path_follow_csharp_thresholds() {
        assert!(!is_roam_detour(9.0, 3.0)); // 2*3+3 = 9
        assert!(is_roam_detour(9.1, 3.0));

        // Short chord: no route needed.
        assert!(is_acceptable_roam_path(&[], 0.5));
        // Longer chord: empty route rejected.
        assert!(!is_acceptable_roam_path(&[], 6.0));
        // Straight route of 6 m for a 6 m chord: acceptable.
        let straight = [v(0.0, 0.0), v(3.0, 0.0), v(6.0, 0.0)];
        assert!(is_acceptable_roam_path(&straight, 6.0));
        // Zig-zag route of > 15 m for the same chord: excessive detour.
        let detour = [v(0.0, 0.0), v(3.0, 9.0), v(6.0, 0.0)];
        assert!((route_length(&detour) - 2.0 * 9.0f32.hypot(3.0)).abs() < 1e-4);
        assert!(!is_acceptable_roam_path(&detour, 6.0));
    }
}
