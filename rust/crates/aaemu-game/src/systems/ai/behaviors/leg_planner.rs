//! 3.5 `Models/Game/AI/LegPlannerRules` (`MovementRules.OffMeshLegAllowed`, planner budget by
//! chord length) and `PathWalkerRules.AnchorPlacementPoint` / `JsonPatrolSupersededByClient`.
//!
//! Pure rules are ported ahead of the C# `NavPlanner` / `NavMeshGround` integration; exercised
//! by the boundary tests below.
#![allow(dead_code)]

use crate::systems::skills::controllers::Vec3;

/// `LegPlannerRules.DefaultActorRadius`.
pub const DEFAULT_ACTOR_RADIUS: f32 = 0.55;
/// `LegPlannerRules.OffMeshLegMaxMetres`.
pub const OFF_MESH_LEG_MAX_METRES: f32 = 15.0;

/// `AAEMU_OFF_MESH_ROAM` / `AAEMU_ZONE_OFFMESH_ROAM`.
pub fn off_mesh_roam_enabled() -> bool {
    let env =
        std::env::var("AAEMU_OFF_MESH_ROAM").or_else(|_| std::env::var("AAEMU_ZONE_OFFMESH_ROAM"));
    !matches!(env.as_deref(), Ok("0" | "false" | "False"))
}

/// 3.5 `LegPlannerRules.OffMeshLegAllowed`.
pub fn off_mesh_leg_allowed(
    start_walkable: bool,
    unreachable: bool,
    formation_walk: bool,
    flat_metres: f32,
) -> bool {
    off_mesh_roam_enabled()
        && flat_metres > 0.01
        && flat_metres <= OFF_MESH_LEG_MAX_METRES
        && (!start_walkable || unreachable || formation_walk)
}

/// `LegPlannerRules.TryStraightLeg` (without `NavMeshGround`: `start_walkable` is supplied by
/// the caller). Returns the two-point straight leg when allowed.
pub fn try_straight_leg(
    from: Vec3,
    to: Vec3,
    start_walkable: bool,
    unreachable: bool,
    formation_member: bool,
) -> Option<[Vec3; 2]> {
    let chord = (to.x - from.x).hypot(to.y - from.y);
    off_mesh_leg_allowed(start_walkable, unreachable, formation_member, chord).then_some([from, to])
}

/// 3.5 `LegPlannerRules.NavOptions` subset: planner budget for one leg.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LegBudget {
    pub actor_radius: f32,
    pub max_water_depth: f32,
    pub max_search_nodes: u32,
    pub deadline_ms: i64,
}

/// `LegPlannerRules.ChaseOptions` (6000 nodes, 25 ms).
pub fn chase_options(actor_radius: f32) -> LegBudget {
    LegBudget {
        actor_radius: actor_radius.min(DEFAULT_ACTOR_RADIUS),
        max_water_depth: 1.0,
        max_search_nodes: 6_000,
        deadline_ms: 25,
    }
}

/// `LegPlannerRules.RoamOptions` (2000 nodes, 20 ms).
pub fn roam_options(actor_radius: f32) -> LegBudget {
    LegBudget {
        actor_radius: actor_radius.min(DEFAULT_ACTOR_RADIUS),
        max_water_depth: 1.0,
        max_search_nodes: 2_000,
        deadline_ms: 20,
    }
}

/// `LegPlannerRules.ForLeg`: chords <= `OffMeshLegMaxMetres` use the roam budget, longer ones
/// use the chase budget.
pub fn for_leg(from: Vec3, to: Vec3, actor_radius: f32) -> LegBudget {
    let chord = (to.x - from.x).hypot(to.y - from.y);
    if chord <= OFF_MESH_LEG_MAX_METRES {
        roam_options(actor_radius)
    } else {
        chase_options(actor_radius)
    }
}

/// `PathWalkerRules.AnchorPlacementPoint`: nearest authored XY placement point to `member_local`.
pub fn anchor_placement_point(points: &[Vec3], member_local: Vec3) -> Option<Vec3> {
    let mut best = *points.first()?;
    let mut best_d2 = f32::MAX;
    for &p in points {
        let dx = p.x - member_local.x;
        let dy = p.y - member_local.y;
        let d2 = dx * dx + dy * dy;
        if d2 < best_d2 {
            best_d2 = d2;
            best = p;
        }
    }
    Some(best)
}

/// `PathWalkerRules.JsonPatrolSupersededByClient`: a designer JSON patrol row is dropped when
/// `client_spawn_enabled` and its `AIPath_{zoneKey}_...` zone key is in the client's spawner file.
pub fn json_patrol_superseded_by_client(
    follow_path: &str,
    client_zones_with_spawner_file: &[u32],
    client_spawn_enabled: bool,
) -> bool {
    if !client_spawn_enabled || follow_path.trim().is_empty() {
        return false;
    }
    crate::systems::ai::path_handler::try_parse_zone_key_from_path_name(follow_path)
        .is_some_and(|key| client_zones_with_spawner_file.contains(&key))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32) -> Vec3 {
        Vec3::new(x, y, 100.0)
    }

    #[test]
    fn off_mesh_leg_allowed_respects_all_conditions() {
        assert_eq!(DEFAULT_ACTOR_RADIUS, 0.55);
        assert_eq!(OFF_MESH_LEG_MAX_METRES, 15.0);
        assert!(off_mesh_roam_enabled());

        // Walkable start and reachable target: no off-mesh leg needed.
        assert!(!off_mesh_leg_allowed(true, false, false, 5.0));
        assert!(off_mesh_leg_allowed(false, false, false, 5.0));
        assert!(off_mesh_leg_allowed(true, true, false, 5.0));
        assert!(off_mesh_leg_allowed(true, false, true, 5.0));
        // Distance bounds (0.01, 15].
        assert!(!off_mesh_leg_allowed(false, true, false, 0.0));
        assert!(!off_mesh_leg_allowed(false, true, false, 0.01));
        assert!(off_mesh_leg_allowed(false, true, false, 0.02));
        assert!(off_mesh_leg_allowed(false, true, false, 15.0));
        assert!(!off_mesh_leg_allowed(false, true, false, 15.1));

        assert_eq!(
            try_straight_leg(v(0.0, 0.0), v(10.0, 0.0), false, true, false),
            Some([v(0.0, 0.0), v(10.0, 0.0)])
        );
        assert_eq!(
            try_straight_leg(v(0.0, 0.0), v(20.0, 0.0), false, true, false),
            None
        );
    }

    #[test]
    fn leg_budget_switches_at_fifteen_metres() {
        assert_eq!(
            chase_options(2.0),
            LegBudget {
                actor_radius: 0.55,
                max_water_depth: 1.0,
                max_search_nodes: 6_000,
                deadline_ms: 25,
            }
        );
        assert_eq!(roam_options(0.3).actor_radius, 0.3);
        assert_eq!(for_leg(v(0.0, 0.0), v(15.0, 0.0), 1.0), roam_options(1.0));
        assert_eq!(for_leg(v(0.0, 0.0), v(15.1, 0.0), 1.0), chase_options(1.0));
    }

    #[test]
    fn anchor_point_and_json_patrol_supersede() {
        assert_eq!(anchor_placement_point(&[], v(0.0, 0.0)), None);
        let points = [v(0.0, 0.0), v(100.0, 100.0), v(10.0, 12.0)];
        assert_eq!(
            anchor_placement_point(&points, v(11.0, 11.0)),
            Some(v(10.0, 12.0))
        );
        assert_eq!(
            anchor_placement_point(&points, v(-50.0, 0.0)),
            Some(v(0.0, 0.0))
        );

        assert!(json_patrol_superseded_by_client(
            "AIPath_264_x",
            &[264],
            true
        ));
        assert!(!json_patrol_superseded_by_client(
            "AIPath_264_x",
            &[264],
            false
        ));
        assert!(!json_patrol_superseded_by_client(
            "AIPath_264_x",
            &[100],
            true
        ));
        assert!(!json_patrol_superseded_by_client(
            "walk_route",
            &[264],
            true
        ));
    }
}
