use crate::systems::instances::encounters::hooks as encounter_hooks;
use crate::systems::skills::buffs;
use crate::systems::skills::controllers::{calculate_distance, Vec3};
use crate::world::{now_ms, WorldObject};

use super::super::framework::{AiCtx, BehaviorKind, ChasePath};

use super::ledge::{chase_move, ChaseStep};
use super::npc;
use super::skill_use::{cast_path_blocked, is_using_skill, MELEE_ATTACK_RANGE};
use super::support::{base_move_speed, delta_seconds, owner_pos, template_scalars};

pub(super) fn geo_data_mode(c: &AiCtx<'_>) -> bool {
    c.server.config.world.geo_data_mode
}

/// Drops the chase route and its bookkeeping, so the next chase step plans from scratch.
pub(super) fn reset_chase_path(c: &mut AiCtx<'_>) {
    c.ai.path_node.found_path.clear();
    c.ai.path_node.end_point_pos = Vec3::default();
    c.ai.chase_path = None;
    // A wait at a ledge belongs to that chase as well; a later fight starts its own.
    c.ai.ledge_block = None;
}

/// Flying and swimming NPCs (`ActorModel.MovementId == 2` / `bUnderwaterCreature`) move in
/// 3D. The A* graph is a walking-surface navmesh, so following its (ground level, detouring)
/// waypoints only drags them off the straight line to the victim.
pub(super) fn moves_freely(c: &AiCtx<'_>) -> bool {
    if c.ai.is_kraken {
        return true;
    }
    let n = c.npc.data();
    n.can_fly
        || c.server
            .game_data
            .systems
            .ai
            .ai
            .actor_model(n.unit.model_id)
            .is_some_and(|m| m.underwater_creature)
}

/// `Npc.FindPath(abuser)` (geodata A*); `reason` is only logged. Free movers
/// ([`moves_freely`]) never get a route (deviation from the C# code, see `PORTING.md`).
pub(super) fn find_path(c: &mut AiCtx<'_>, abuser: &WorldObject, reason: &str) {
    let goal = npc::world_pos(c.server, abuser);
    find_path_to(c, abuser, goal, reason);
}

fn find_path_to(c: &mut AiCtx<'_>, abuser: &WorldObject, goal: Vec3, reason: &str) {
    if moves_freely(c) {
        reset_chase_path(c);
        return;
    }
    super::geodata::plan_route(c, goal);
    let had_route = !c.ai.path_node.found_path.is_empty();
    let now = now_ms();
    c.ai.chase_path = Some(ChasePath {
        target: abuser.obj_id(),
        at_ms: now,
        had_route,
        progress_pos: owner_pos(c),
        progress_at_ms: now,
    });
    tracing::debug!(
        npc = c.npc.obj_id,
        target = abuser.obj_id(),
        reason,
        steps = c.ai.path_node.found_path.len(),
        "chase path planned"
    );
}

/// The victim has to move this far (m) from the route's end before the route is planned
/// again; the lower bound of [`REPATH_MOVE_FRACTION`] of the distance to the victim. A
/// player's reported position wobbles by a few tenths of a metre while standing or fighting,
/// and every replan starts at the NPC's new position, so replanning at the 0.5 m model-size
/// threshold flipped the route around navmesh obstacles on every other tick.
const REPATH_MIN_MOVE: f32 = 2.0;
/// Fraction of the NPC-to-victim distance the victim may move before a replan: a far chaser
/// does not need a fresh route for a small sidestep, a near one is limited by the minimum.
const REPATH_MOVE_FRACTION: f32 = 0.2;
/// Minimum time between two plans for the same victim (ms); the AI ticks every 100 ms.
const REPATH_MIN_INTERVAL_MS: i64 = 500;

/// Why the chase route must be planned again, or `None` to keep following it.
fn repath_reason(
    c: &AiCtx<'_>,
    target_id: u32,
    my_pos: Vec3,
    target_pos: Vec3,
    now: i64,
) -> Option<&'static str> {
    let end = c.ai.path_node.end_point_pos;
    let moved = calculate_distance(end, target_pos, true)
        > REPATH_MIN_MOVE.max(REPATH_MOVE_FRACTION * calculate_distance(my_pos, target_pos, true));
    let Some(last) = c.ai.chase_path else {
        // No bookkeeping: reset (zero end point) or a route set outside the chase loop.
        return if end == Vec3::default() {
            Some("new target")
        } else {
            moved.then_some("target moved")
        };
    };
    if last.target != target_id {
        return Some("new target");
    }
    if now - last.at_ms < REPATH_MIN_INTERVAL_MS {
        return None;
    }
    if moved {
        Some("target moved")
    } else if last.had_route && c.ai.path_node.found_path.is_empty() {
        Some("path exhausted")
    } else {
        None
    }
}

/// `BaseCombatBehavior.CheckPipeName()`.
///
/// `phase_dragon_ground` / phase 1 grounds the owner. The C# used `GeoData.GetHeight` (the
/// navigation mesh) for every NPC; the 1.2 navmesh is a walking-surface graph that lies above
/// the terrain (measured navmesh minus raw heightmap: 2.8 m at the Dewstone Nui statue, 4.9 m
/// south of Vedisa, 4.5-5.7 m at the Cloaked Forest flesh-golem camp), so grounding a walker
/// on it hovered it: `AlertBehavior.Enter` runs this and then `StopMovement`, which broadcasts
/// the lifted Z. A ground walker therefore uses the same floor as its movement steps
/// (`reference_height_in`: collision floor, then the navmesh / heightmap fallback); flying and
/// swimming NPCs keep the authored navigation height.
pub(super) fn check_pipe_name(c: &mut AiCtx<'_>, k: BehaviorKind) {
    let (pipe, phase) = {
        let s = c.st(k);
        (s.pipe_name.clone(), s.phase_type)
    };
    if pipe == "phase_dragon_ground" || phase == 1 {
        // Ground walkers take the floor their movement steps use (collision floor, then the
        // bounded navmesh / heightmap fallback, else their current Z). Flyers and swimmers keep
        // the C# navigation height: `geo_data_height` (navmesh, else heightmap), which answers
        // 0.0 when there is no geodata at all.
        let pos = owner_pos(c);
        let z = if moves_freely(c) {
            super::geodata::geo_data_height(c.server, &c.obj, pos)
        } else {
            let (instance_id, zone_id, spawner_z) = {
                let n = c.npc.data();
                (
                    n.unit.transform.instance_id,
                    n.unit.transform.zone_id,
                    n.spawner_z,
                )
            };
            npc::reference_height_in(
                c.server,
                instance_id,
                Some(crate::systems::npcs::heightmap::ReferenceHeightAi {
                    can_fly: false,
                    hold_or_idle: false,
                    spawner_z,
                    world_z: pos.z,
                }),
                pos.x,
                pos.y,
                pos.z,
                zone_id,
            )
        };
        c.obj.with_transform(|t| t.set_height(z));
    } else if pipe == "phase_dragon_fly_hovering" || phase == 2 {
        // The C# did `SetHeight(Z + 15f)` on every AI tick (~10 Hz), sending the
        // hovering boss into the stratosphere. Hover is an absolute altitude: terrain
        // height plus 15 m, recomputed without accumulating. Without any loaded surface
        // keep the current Z (fail-closed, never drift upward).
        if let Some(ground) =
            super::super::geodata::geo_data_try_height(c.server, &c.obj, owner_pos(c))
        {
            let target_z = ground + 15.0;
            if target_z.is_finite() {
                c.obj.with_transform(|t| t.set_height(target_z));
            }
        }
        npc::stop_movement(c.server, &c.npc);
    } else if pipe == "phase_dragon_fly_path" {
        // Only leave combat for a flight path when one is actually loaded and the NPC can run it
        // (Red Dragon 12411 spawns in main_world with no FollowPath; transitioning unconditionally
        // cancelled its active skill and left it frozen in FollowPath dealing zero damage).
        if c.ai.has_simulation && c.ai.path_handler.has_path_movement_data() && !is_using_skill(c) {
            c.go_to_follow_path();
        }
    }
}

/// Arrival tolerance for a chaser's assigned point around a shared victim.
const FORMATION_ARRIVAL: f32 = 0.35;
/// Arc spacing (m) between consecutive chasers around a shared victim.
const FORMATION_SPACING: f32 = 1.0;

/// When several NPCs chase the same victim, assign each a distinct point on a ring around it
/// instead of letting every chaser follow the same final waypoint and collapse onto one
/// coordinate. A single chaser keeps the exact C# goal and stop radius.
fn formation_goal(
    c: &AiCtx<'_>,
    target: &WorldObject,
    target_pos: Vec3,
    range: f32,
) -> Option<Vec3> {
    let world = c.server.world.world(target.transform().instance_id)?;
    let mut chasers: Vec<u32> = world
        .get_units_targeting(target)
        .into_iter()
        .filter(|o| {
            o.as_npc().is_some()
                && o.obj_id() != target.obj_id()
                && o.with_unit(|u| !u.unit().is_dead()).unwrap_or(false)
        })
        .map(|o| o.obj_id())
        .collect();
    if chasers.len() <= 1 {
        return None;
    }
    chasers.sort_unstable();
    let index = chasers.binary_search(&c.npc.obj_id).ok()?;
    let count = chasers.len();
    // Preserve the edge-to-edge stop distance (model sizes are subtracted by `distance_to`),
    // but spread the slots evenly around the victim. The ring is stable while the chaser set
    // is unchanged, so followers do not orbit a stationary victim.
    let standoff = range + npc::model_size(c.server, &c.obj) + npc::model_size(c.server, target);
    let standoff = standoff.max(FORMATION_SPACING * count as f32 / std::f32::consts::TAU);
    let angle = (index as f32 / count as f32) * std::f32::consts::TAU
        + (target.obj_id() % 360) as f32 * std::f32::consts::PI / 180.0;
    Some(Vec3::new(
        target_pos.x + standoff * angle.cos(),
        target_pos.y + standoff * angle.sin(),
        target_pos.z,
    ))
}

/// `BaseCombatBehavior.MoveInRange(target, delta)`.
pub(super) fn move_in_range(
    c: &mut AiCtx<'_>,
    k: BehaviorKind,
    target: Option<&WorldObject>,
    delta_ms: i64,
) {
    move_in_range_with_limit(c, k, target, delta_ms, None);
}

pub(super) fn move_in_range_with_limit(
    c: &mut AiCtx<'_>,
    k: BehaviorKind,
    target: Option<&WorldObject>,
    delta_ms: i64,
    attack_range: Option<f32>,
) {
    if npc::is_displaced(&c.obj) {
        return;
    }
    if npc::is_rooted(c.server, &c.obj) || npc::is_dead(&c.obj) {
        return;
    }
    if npc::is_snared(c.server, &c.obj) {
        return;
    }
    if npc::skill_controller_running(&c.obj) {
        return;
    }
    let mut speed = npc::real_movement_speed(&c.obj, f64::from(base_move_speed(c)));
    let move_flags = npc::real_movement_flags(speed);
    speed *= if c.ai.is_kraken {
        crate::world::kraken::step_seconds(delta_ms)
    } else {
        delta_seconds(delta_ms)
    };
    // Sport-fish direction plots provide bounded movement through SkillController.
    // The former C# experimental global-axis drift added movement after each controller
    // and changed the heading used by the next relative plot (Dive even moved along Y).
    // Between authored controllers, stop without changing fish position or rotation.
    if buffs::check_buffs_by_tag(c.server, &c.obj, npc::tags::FISH) {
        npc::stop_movement(c.server, &c.npc);
        return;
    }
    let t = template_scalars(c);
    let mut range = attack_range.unwrap_or_else(|| {
        let mut range = t.attack_start_range_scale;
        let max_weapon_range = c.st(k).max_weapon_range;
        if t.use_range_mod && max_weapon_range != 0.0 {
            range *= max_weapon_range;
        }
        if t.base_skill_id == 2 && t.skills_count == 0 && range == 4.0 {
            range -= 1.0; // Fix that ID=7927, Plateau Earth Elemental can hit with a melee attack
        }
        let min_weapon_range = c.st(k).min_weapon_range;
        if min_weapon_range > 0.0 {
            // Stay safely outside the base skill's minimum range so a movement step cannot overshoot
            // into the dead zone where every cast returns TOO_CLOSE_RANGE (e.g. Kraken 7607 with
            // min_range 10 and attack_start_range_scale 10).
            let base_max = c
                .server
                .game_data
                .systems
                .skills
                .skill(t.base_skill_id as u32)
                .map_or(0.0, |s| s.max_range as f32);
            let margin = if base_max > min_weapon_range {
                ((base_max - min_weapon_range) * 0.5).clamp(0.5, 2.0)
            } else {
                2.0
            };
            range = range.max(min_weapon_range + margin);
        }
        range
    });
    if k == BehaviorKind::Attack
        && c.npc.data().unit.template_id
            == crate::systems::instances::encounters::howling_abyss::FROZEN_MARAUDER
    {
        range =
            range.min(crate::systems::instances::encounters::howling_abyss::MARAUDER_ATTACK_RANGE);
    }
    let distance_to_target = match target {
        Some(t) => npc::distance_to(c.server, &c.obj, t, true),
        None => 0.0,
    };
    let Some(target) = target else {
        npc::stop_movement(c.server, &c.npc);
        return;
    };
    let target_pos = npc::world_pos(c.server, target);
    let formation = formation_goal(c, target, target_pos, range);
    let chase_goal = formation.unwrap_or(target_pos);
    if track_chase_progress(c, distance_to_target <= range) {
        return;
    }
    if c.ai.is_kraken && distance_to_target < crate::world::kraken::MINIMUM_CLEARANCE {
        let radii = npc::model_size(c.server, &c.obj) + npc::model_size(c.server, target);
        let destination = crate::world::kraken::combat_destination(
            owner_pos(c),
            target_pos,
            radii,
            crate::world::kraken::COMBAT_CLEARANCE,
        );
        super::support::npc_move_towards(c, destination, speed as f32, move_flags, 0.1);
        return;
    }
    if formation.is_some() {
        if calculate_distance(owner_pos(c), chase_goal, false) <= FORMATION_ARRIVAL {
            c.ai.ledge_block = None;
            npc::stop_movement(c.server, &c.npc);
            return;
        }
    } else if distance_to_target <= range {
        let ranged_base = c
            .server
            .game_data
            .systems
            .skills
            .skill(t.base_skill_id as u32);
        let needs_line_of_sight = ranged_base.is_some_and(|skill| {
            skill.max_range > MELEE_ATTACK_RANGE as i32 && cast_path_blocked(c, skill, target)
        });
        if !needs_line_of_sight {
            // The victim is in reach again: a wait at a ledge is over.
            c.ai.ledge_block = None;
            npc::stop_movement(c.server, &c.npc);
            return;
        }
    }
    if c.ai.is_kraken {
        super::support::npc_move_towards(c, target_pos, speed as f32, move_flags, range);
        return;
    }
    if encounter_hooks::for_zone(c.obj.transform().zone_id).chase(c, target_pos, speed, move_flags)
    {
        return;
    }
    if geo_data_mode(c) && moves_freely(c) {
        // Flyers and swimmers chase in a straight 3D line; drop any route left over.
        if c.ai.chase_path.is_some() || !c.ai.path_node.found_path.is_empty() {
            reset_chase_path(c);
        }
    } else if geo_data_mode(c) {
        // COPStick::Execute (10.x cryaisystem_dedicate 0x310F24D8) retains its route
        // until the target moves beyond the regeneration distance. The C# test was
        // reversed: a stationary target restarted the route at its first node every tick.
        let target_id = target.obj_id();
        if let Some(reason) = repath_reason(c, target_id, owner_pos(c), chase_goal, now_ms()) {
            let started = std::time::Instant::now();
            find_path_to(c, target, chase_goal, reason);
            if started.elapsed() >= std::time::Duration::from_millis(1) {
                tracing::warn!(
                    "FindPath took {:?} for Ai.Owner.ObjId:{}",
                    started.elapsed(),
                    c.npc.obj_id
                );
            }
            c.ai.path_node.end_point_pos = chase_goal;
        }
        // Navigation heights can differ from the collision floor, and a walking NPC follows
        // the ground, so waypoints are reached in XY; attack range applies to the victim,
        // not path corners.
        let pos = owner_pos(c);
        const WAYPOINT_TOLERANCE: f32 = 0.25;
        const CHASE_STALL_MS: i64 = 500;
        const CHASE_PROGRESS_MIN: f32 = 0.15;
        if !c.ai.path_node.found_path.is_empty() {
            let now = now_ms();
            if let Some(cp) = &mut c.ai.chase_path {
                if calculate_distance(pos, cp.progress_pos, false) >= CHASE_PROGRESS_MIN {
                    cp.progress_pos = pos;
                    cp.progress_at_ms = now;
                } else if now - cp.progress_at_ms >= CHASE_STALL_MS {
                    // Large-radius bosses (e.g. Rotten Flesh Golem, 4 m radius) can stall on a
                    // narrow navmesh corner without reaching `WAYPOINT_TOLERANCE`. Drop the
                    // blocked route and fall back to direct chase until the target moves again.
                    c.ai.path_node.found_path.clear();
                    cp.had_route = false;
                    cp.progress_pos = pos;
                    cp.progress_at_ms = now;
                }
            }
        }
        // 3.5 `BaseCombatBehavior`: a `Vector3.Zero` front waypoint is not a valid route corner;
        // discard it instead of chasing the world origin.
        while c.ai.path_node.found_path.front().copied() == Some(Vec3::default()) {
            c.ai.path_node.found_path.pop_front();
        }
        let leash = super::nazar::pursuit_leash(c);
        while let Some(next) = c.ai.path_node.found_path.front().copied() {
            if leash
                .is_some_and(|(anchor, radius)| calculate_distance(anchor, next, false) > radius)
            {
                c.ai.path_node.found_path.clear();
                npc::stop_movement(c.server, &c.npc);
                return;
            }
            if calculate_distance(pos, next, false) > WAYPOINT_TOLERANCE {
                // Every corner before the last is a step along the planned route; the last one
                // is the victim's position when the route was planned.
                let route_corner = c.ai.path_node.found_path.len() > 1;
                chase_move(
                    c,
                    target,
                    next,
                    ChaseStep {
                        distance: speed as f32,
                        flags: move_flags,
                        tolerance: WAYPOINT_TOLERANCE,
                        route_corner,
                    },
                );
                return;
            }
            c.ai.path_node.current_target_pos = next;
            c.ai.path_node.found_path.pop_front();
        }
    }
    chase_move(
        c,
        target,
        chase_goal,
        ChaseStep {
            distance: speed as f32,
            flags: move_flags,
            tolerance: if formation.is_some() {
                FORMATION_ARRIVAL
            } else {
                1.0
            },
            route_corner: false,
        },
    );
}

/// `BaseCombatBehavior.TrackChaseProgress`: a target outside attack reach that the NPC cannot
/// close in on for [`super::super::evade::STUCK_WINDOW_MS`] makes the NPC evade and return home.
/// Returns true when the NPC was sent to the return state this tick.
fn track_chase_progress(c: &mut AiCtx<'_>, in_reach: bool) -> bool {
    if !super::super::evade::enabled(c.server) {
        return false;
    }
    let position = owner_pos(c);
    if c.ai.combat_evade.observe(now_ms(), position, in_reach) {
        c.evade_from_unreachable_target();
        return true;
    }
    false
}
