use crate::models::movement::{GameStanceType, MoveTypeAlertness};
use crate::systems::skills::controllers::{calculate_distance, Vec3};
use crate::world::now_ms;

use super::super::framework::{AiCtx, BehaviorKind, NpcIntervalSite};
use super::super::params::AiParamsKind;
use super::super::path_handler::{
    resolve_route_simulation_mode, AiPathHandler, PathStep, RouteSimulationMode,
    VirtualSpeedContext, TARGET_STALL_TIMEOUT_MS,
};
use super::super::skills as ai_skills;
use crate::systems::skills::types::skill_result;

use super::npc;
use super::perception::{check_aggression, check_alert};
use super::skill_use::{can_use_skill, refresh_skill_queue, use_skill};
use super::support::{
    base_move_speed, broadcast_posture, npc_move_towards_with_pace, owner_pos, resolve_route_speed,
    template_ai_params, template_scalars,
};
use super::targeting::{current_target, set_target, update_target};

/// `FollowPathBehavior.FullRouteMovementStepMs`.
const FULL_ROUTE_MOVEMENT_STEP_MS: i64 = 100;
/// `FollowPathBehavior.MaxFullRouteMovementStepsPerTick`.
const MAX_FULL_ROUTE_MOVEMENT_STEPS_PER_TICK: usize = 5;
/// `FollowPathBehavior.MaxFullRouteMovementBacklog`.
const MAX_FULL_ROUTE_MOVEMENT_BACKLOG_MS: i64 =
    FULL_ROUTE_MOVEMENT_STEP_MS * MAX_FULL_ROUTE_MOVEMENT_STEPS_PER_TICK as i64;
/// `NpcPathfindingConfig.OffscreenRouteTickIntervalMs` / `OffscreenRouteMaxPointsPerTick`.
const OFFSCREEN_ROUTE_TICK_INTERVAL_MS: i64 = 1000;
const OFFSCREEN_ROUTE_MAX_POINTS_PER_TICK: usize = 128;

/// 3.5 `PathWalkerRules.CruiseFactor` (spec constant, referenced by tests).
#[allow(dead_code)]
pub const CRUISE_FACTOR: f32 = 0.88;
/// 3.5 `PathWalkerRules.StartDelayMs` (spec constant, referenced by tests).
#[allow(dead_code)]
pub const START_DELAY_MS: i64 = 5_500;

/// 3.5 `PathWalkerRules.GroupPathWalkEnabled` (`AAEMU_ZONE_GROUP_PATH_WALK`).
pub(super) fn group_path_walk_enabled() -> bool {
    std::env::var("AAEMU_ZONE_GROUP_PATH_WALK").as_deref() != Ok("0")
}

/// 3.5 `PathWalkerRules.OpenWorldDesignerPatrolEnabled` (`AAEMU_ZONE_OPEN_WORLD_PATROL`).
pub(super) fn open_world_designer_patrol_enabled() -> bool {
    std::env::var("AAEMU_ZONE_OPEN_WORLD_PATROL").as_deref() != Ok("0")
}

/// Pure 3.5 `PathWalkerRules.ShouldEnterFollowPath` decision for a designer `AIPath_*` route.
pub(super) fn enter_follow_path_allowed(
    follow_path: &str,
    has_path: bool,
    in_instance: bool,
    open_world_patrol: bool,
    group_path_walk: bool,
    walks_group_placement: bool,
) -> bool {
    if !has_path {
        return false;
    }
    let follow = follow_path.trim();
    if follow.is_empty() || !follow.to_ascii_lowercase().starts_with("aipath_") {
        return true;
    }
    open_world_patrol || in_instance || (group_path_walk && walks_group_placement)
}

/// 3.5 `PathWalkerRules.WalksGroupPlacementPath`: a ground member of an NPC group whose move
/// leader is a flier/swimmer (underwater-leader proxy).
pub(super) fn walks_group_placement_path(c: &AiCtx<'_>) -> bool {
    let (template_id, can_fly) = {
        let n = c.npc.data();
        (n.unit.template_id, n.can_fly)
    };
    if can_fly {
        return false;
    }
    let Some(spawner) = c.server.systems.npcs.spawns.npc_spawner_of(c.npc.obj_id) else {
        return false;
    };
    let Some(template) = spawner.template() else {
        return false;
    };
    let gd = &c.server.game_data.systems;
    let group_line = template.npcs.iter().find(|line| {
        line.member_type.eq_ignore_ascii_case("NpcGroup")
            && gd
                .instances
                .tower_defs
                .groups
                .get(&line.member_id)
                .is_some_and(|members| members.iter().any(|m| m.npc_id == template_id))
    });
    let Some(group) =
        group_line.and_then(|line| gd.instances.tower_defs.groups.get(&line.member_id))
    else {
        return false;
    };
    let leader = group.iter().find(|m| m.is_leader).or_else(|| group.first());
    leader.is_some_and(|m| {
        gd.npcs
            .npc
            .template(m.npc_id)
            .is_some_and(|lt| gd.npcs.npc.is_fly_or_swim(lt.model_id))
    })
}

/// `Behavior.CheckFollowPath()` + 3.5 `PathWalkerRules.ShouldEnterFollowPath`.
pub(super) fn check_follow_path(c: &AiCtx<'_>) -> bool {
    let has_path = c.ai.path_handler.has_path_movement_data();
    // `AiPathHandler.path_name` is the loaded route stem (`AIPath_...` or legacy name),
    // read without touching the spawner manager's lock during the AI tick.
    let follow = c.ai.path_handler.path_name.clone();
    let in_instance =
        c.obj.transform().instance_id != crate::models::character::DEFAULT_INSTANCE_ID;
    let open_world = open_world_designer_patrol_enabled();
    let group_walk = group_path_walk_enabled();
    let walks_group = if !open_world && !in_instance && group_walk {
        walks_group_placement_path(c)
    } else {
        false
    };
    enter_follow_path_allowed(
        &follow,
        has_path,
        in_instance,
        open_world,
        group_walk,
        walks_group,
    )
}

pub(super) fn follow_path_enter(c: &mut AiCtx<'_>, k: BehaviorKind) {
    ai_skills::interrupt_skills(c);
    c.st(k).skill_queue.clear();
    npc::set_game_stance(&c.npc, GameStanceType::RELAXED);
    npc::set_alertness(&c.npc, MoveTypeAlertness::IDLE);
    c.ai.param = template_ai_params(c);
    npc::stop_movement(c.server, &c.npc);
    // Keep `is_in_patrol` true for the duration of FollowPath even for dynamically spawned NPCs
    // without a route Simulation (`53d26b79`); `behaviors::exit` clears it when FollowPath ends.
    c.npc.data().unit.is_in_patrol = true;
    // A target carried over from an interrupted run gets a fresh stall window.
    let pos = owner_pos(c);
    let include_z = c.npc.data().can_fly;
    c.ai.path_handler
        .reset_target_progress(pos, include_z, now_ms());
    // `RegisterRouteAi` / `InitializePathFollowing`.
    c.ai.route_simulation_mode = RouteSimulationMode::Full;
    c.ai.last_route_simulation_ms = now_ms();
    c.ai.next_virtual_route_tick_ms = 0;
    c.ai.pending_virtual_route_elapsed_ms = 0;
    c.ai.last_full_route_movement_ms = 0;
    c.ai.pending_full_route_movement_ms = 0;
    // Deactivate the idle posture so the client plays walk/run animation while moving.
    broadcast_posture(c, false);
    c.st(k).combat_start_time = now_ms();
    c.st(k).enter = true;
}

fn world_is_ayanad_library(c: &AiCtx<'_>) -> bool {
    c.server
        .world
        .world_of(&c.obj)
        .is_some_and(|w| w.template.name.eq_ignore_ascii_case("instance_library"))
}

fn nearest_player_distance_squared(c: &AiCtx<'_>) -> f32 {
    let Some(world) = c.server.world.world_of(&c.obj) else {
        return f32::MAX;
    };
    let instance_id = world.id;
    let pos = owner_pos(c);
    let mut best = f32::MAX;
    for player in world.all_characters() {
        if !player
            .region()
            .is_some_and(|(inst, _, _)| inst == instance_id)
        {
            continue;
        }
        let obj = crate::world::WorldObject::from(&player);
        let p = npc::world_pos(c.server, &obj);
        let dx = pos.x - p.x;
        let dy = pos.y - p.y;
        let d2 = dx * dx + dy * dy;
        if d2 < best {
            best = d2;
        }
    }
    best
}

fn resolve_route_mode(c: &AiCtx<'_>) -> RouteSimulationMode {
    let (in_battle, has_aggro) = {
        let n = c.npc.data();
        (
            n.unit.is_in_battle,
            !n.unit.skill_state.aggro_table.is_empty(),
        )
    };
    let force_full =
        world_is_ayanad_library(c) || in_battle || has_aggro || c.ai.has_non_path_persistent_ai();
    resolve_route_simulation_mode(
        c.ai.route_simulation_mode,
        nearest_player_distance_squared(c),
        force_full,
    )
}

fn next_virtual_route_deadline(previous_deadline: i64, now: i64, interval: i64) -> i64 {
    if interval <= 0 {
        return now;
    }
    if previous_deadline <= 0 {
        return now.saturating_add(interval);
    }
    if previous_deadline > now {
        return previous_deadline;
    }
    let missed_intervals = (now - previous_deadline) / interval;
    previous_deadline.saturating_add(missed_intervals.saturating_add(1).saturating_mul(interval))
}

pub(super) fn follow_path_tick(c: &mut AiCtx<'_>, k: BehaviorKind, delta_ms: i64) {
    if !c.st(k).enter {
        return;
    }
    let now = now_ms();
    let mode = resolve_route_mode(c);
    let mut entered_virtual = false;
    if mode != c.ai.route_simulation_mode {
        let previous = c.ai.route_simulation_mode;
        c.ai.route_simulation_mode = mode;
        if mode == RouteSimulationMode::Full {
            c.ai.next_virtual_route_tick_ms = 0;
            c.ai.pending_virtual_route_elapsed_ms = 0;
            if previous == RouteSimulationMode::Virtual {
                c.ai.last_full_route_movement_ms = 0;
                c.ai.pending_full_route_movement_ms = 0;
                // Sync the idle posture after virtual movement (no packets in Virtual mode).
                broadcast_posture(c, false);
            }
        } else {
            c.ai.last_route_simulation_ms = now;
            c.ai.next_virtual_route_tick_ms = now;
            c.ai.pending_virtual_route_elapsed_ms = 0;
            entered_virtual = true;
        }
    }
    if mode == RouteSimulationMode::Virtual {
        if !entered_virtual {
            process_virtual_route(c, now);
        }
        return;
    }
    // Full mode: keep the route clock current (used as the Virtual entry baseline).
    c.ai.last_route_simulation_ms = now;
    c.ai.next_virtual_route_tick_ms = 0;
    c.ai.pending_virtual_route_elapsed_ms = 0;
    // These paths lead into a boss spawn. Let the actor finish the route
    // and run the remaining commands before responding to nearby combat.
    if c.running_encounter_intro() {
        process_full_route_movement(c, delta_ms, now);
        return;
    }
    if !update_target(c) {
        set_target(c, None);
    }
    if check_aggression(c, k) {
        return;
    }
    // If still aggro, go back to combat. Nearby players alone never stop the route.
    let (in_battle, has_aggro) = {
        let n = c.npc.data();
        (
            n.unit.is_in_battle,
            !n.unit.skill_state.aggro_table.is_empty(),
        )
    };
    if in_battle && has_aggro {
        c.go_to_combat();
        return;
    }
    process_full_route_movement(c, delta_ms, now);
    if c.ai.current_behavior() == Some(k) {
        follow_path_skills(c, k);
    }
}

/// `AiTickSlicePolicy.CreateFixedStepPlan` (millisecond form).
/// Whether a ground walker's current floor and the authored floor at the target are the same
/// layer. `current` / `at_owner` / `at_authored` are floor probes under the walker and under
/// the target from the owner / authored heights. Without geometry (all `None`) the point is
/// reachable.
pub(super) fn same_floor_layer(
    current: Option<f32>,
    at_owner: Option<f32>,
    at_authored: Option<f32>,
) -> bool {
    match (current, at_owner, at_authored) {
        (Some(current), Some(at_owner), Some(at_authored)) => {
            !((at_authored - current).abs() > 2.5 && (at_authored - at_owner).abs() > 2.5)
        }
        _ => true,
    }
}

fn path_point_reachable(
    server: &crate::server::GameServer,
    obj: &crate::world::WorldObject,
    owner_pos: Vec3,
    target: Vec3,
    include_z: bool,
) -> bool {
    if include_z {
        return true;
    }
    let instance_id = obj.transform().instance_id;
    let floor = |x: f32, y: f32, z: f32| {
        crate::systems::ai::collision::ground_height_probe(
            server,
            instance_id,
            x,
            y,
            z,
            crate::systems::ai::collision::GROUND_PROBE_UP,
            crate::systems::ai::collision::GROUND_PROBE_DOWN,
        )
        .flatten()
        .filter(|z| z.is_finite())
    };
    same_floor_layer(
        floor(owner_pos.x, owner_pos.y, owner_pos.z),
        floor(target.x, target.y, owner_pos.z),
        floor(target.x, target.y, target.z),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FixedStepPlan {
    pub full_steps: usize,
    pub final_ms: i64,
    pub remaining_ms: i64,
}

pub(super) fn fixed_step_plan(
    scheduled_delta_ms: i64,
    pending_ms: i64,
    step_ms: i64,
    max_steps: usize,
) -> FixedStepPlan {
    if step_ms <= 0 || max_steps == 0 {
        return FixedStepPlan {
            full_steps: 0,
            final_ms: 0,
            remaining_ms: 0,
        };
    }
    let elapsed = scheduled_delta_ms.max(0);
    let total = pending_ms.max(0).saturating_add(elapsed);
    let maximum_processed = step_ms.saturating_mul(max_steps as i64);
    let processed = total.min(maximum_processed);
    FixedStepPlan {
        full_steps: (processed / step_ms) as usize,
        final_ms: processed % step_ms,
        remaining_ms: total - processed,
    }
}

fn process_full_route_movement(c: &mut AiCtx<'_>, scheduled_delta_ms: i64, now: i64) {
    let plan = fixed_step_plan(
        scheduled_delta_ms,
        c.ai.pending_full_route_movement_ms,
        FULL_ROUTE_MOVEMENT_STEP_MS,
        MAX_FULL_ROUTE_MOVEMENT_STEPS_PER_TICK,
    );
    c.ai.last_full_route_movement_ms = now;
    c.ai.pending_full_route_movement_ms = plan
        .remaining_ms
        .clamp(0, MAX_FULL_ROUTE_MOVEMENT_BACKLOG_MS);
    let movement_step_count = plan.full_steps + usize::from(plan.final_ms > 0);
    let mut movement_step_index = 0usize;
    for _ in 0..plan.full_steps {
        movement_step_index += 1;
        if !process_path_following(
            c,
            FULL_ROUTE_MOVEMENT_STEP_MS,
            movement_step_index == movement_step_count,
        ) {
            return;
        }
    }
    if plan.final_ms > 0 {
        let _ = process_path_following(c, plan.final_ms, true);
    }
}

fn process_path_following(c: &mut AiCtx<'_>, step_ms: i64, publish: bool) -> bool {
    let has_path_movement = match run_current_path_step(c, step_ms, publish) {
        RouteStepResult::Path(result) => result,
        RouteStepResult::LeftBehavior | RouteStepResult::Despawned => return false,
    };
    // A path action can switch behavior (ReturnToCommandSet / Despawn); stop this catch-up
    // slice before another step overwrites that transition.
    if c.ai.current_behavior() != Some(BehaviorKind::FollowPath) {
        return false;
    }
    if has_path_movement {
        return true;
    }
    if c.ai.path_handler.despawn_requested() {
        return false;
    }
    if c.ai.path_handler.has_completed_authored_finite_path() {
        let scheduled = c
            .server
            .systems
            .npcs
            .spawns
            .npc_spawner_of(c.npc.obj_id)
            .is_some_and(|spawner| {
                spawner.schedule_completed_scenario_path_despawn(c.server, &c.npc)
            });
        if scheduled {
            return false;
        }
    }
    c.go_to_idle();
    false
}

fn process_virtual_route(c: &mut AiCtx<'_>, now: i64) {
    if c.ai.path_handler.despawn_requested() {
        return;
    }
    if now < c.ai.next_virtual_route_tick_ms {
        return;
    }
    let previous_deadline = c.ai.next_virtual_route_tick_ms;
    let elapsed_ms = (now - c.ai.last_route_simulation_ms)
        .max(0)
        .saturating_add(c.ai.pending_virtual_route_elapsed_ms.max(0));
    let pos = owner_pos(c);
    let include_z = c.npc.data().can_fly;
    let speeds = npc::path_stance_speeds(c.server, &c.npc);
    let speed_ctx = VirtualSpeedContext {
        move_speed_mul: npc::move_speed_mul(&c.obj),
        base_move_speed: base_move_speed(c),
        patrol: true,
    };
    let (result, mut new_pos) = c.ai.path_handler.advance_virtual_path(
        elapsed_ms,
        OFFSCREEN_ROUTE_MAX_POINTS_PER_TICK,
        pos,
        include_z,
        speeds,
        speed_ctx,
    );
    c.ai.last_route_simulation_ms = now;
    c.ai.pending_virtual_route_elapsed_ms = result.remaining_elapsed_ms.max(0);
    c.ai.next_virtual_route_tick_ms = if result.remaining_elapsed_ms > 0 {
        previous_deadline.min(now)
    } else {
        next_virtual_route_deadline(previous_deadline, now, OFFSCREEN_ROUTE_TICK_INTERVAL_MS)
    };
    if new_pos != pos {
        if include_z {
            new_pos =
                crate::systems::npcs::red_dragon::keep_above_terrain(c.server, &c.obj, new_pos);
        }
        let yaw = result.yaw_radians;
        c.obj.with_transform(|t| {
            t.set_xyz(new_pos.x, new_pos.y, new_pos.z);
            if let Some(yaw) = yaw {
                t.rot_x = 0.0;
                t.rot_y = 0.0;
                t.rot_z = yaw;
            }
        });
        npc::check_moved_position(c.server, &c.obj);
        c.ai.idle_position = owner_pos(c);
    }
    if result.left_follow_path {
        c.go_to_run_command_set();
        return;
    }
    if result.despawn {
        if let Some(spawner) = c.server.systems.npcs.spawns.npc_spawner_of(c.npc.obj_id) {
            spawner.schedule_immediate_despawn(c.server, &c.npc, true);
        }
        return;
    }
    if let Some(v) = result.unsupported {
        tracing::error!("Not supported nextPos.Action value: {v} (NotSupportedException)");
        c.go_to_idle();
        return;
    }
    if !result.has_work {
        if c.ai.path_handler.has_completed_authored_finite_path() {
            let scheduled = c
                .server
                .systems
                .npcs
                .spawns
                .npc_spawner_of(c.npc.obj_id)
                .is_some_and(|spawner| {
                    spawner.schedule_completed_scenario_path_despawn(c.server, &c.npc)
                });
            if scheduled {
                return;
            }
        }
        c.go_to_idle();
    }
}

/// `FollowPathBehavior`: apply `AiPathSkillLists` (then `AiSkillLists`) while moving along the
/// route, e.g. Delphinad Ghost Ship 15092 broadside fire. The 3.5 C# had this block commented
/// out; guard empty lists / missing target / cooldowns so path movement never stalls or panics.
fn follow_path_skills(c: &mut AiCtx<'_>, k: BehaviorKind) {
    let Some(params) = c.ai.param.clone() else {
        return;
    };
    let AiParamsKind::Almighty {
        ai_skill_lists,
        ai_path_skill_lists,
        ..
    } = &params.kind
    else {
        return;
    };
    if ai_path_skill_lists.is_empty() && ai_skill_lists.is_empty() {
        return;
    }
    let Some(target) = current_target(c) else {
        return;
    };
    if !can_use_skill(c, k) || !c.npc_check_interval(NpcIntervalSite::AttackBehavior, 150) {
        return;
    }
    if c.st(k).skill_queue.is_empty() {
        // Preserve the combat pipe/phase: a path list may name a phase we are not entering.
        let (pipe, phase) = {
            let s = c.st(k);
            (s.pipe_name.clone(), s.phase_type)
        };
        let filled = refresh_skill_queue(c, k, ai_path_skill_lists, &params)
            || refresh_skill_queue(c, k, ai_skill_lists, &params);
        if !filled {
            let s = c.st(k);
            s.pipe_name = pipe;
            s.phase_type = phase;
            return;
        }
        let s = c.st(k);
        s.pipe_name = pipe;
        s.phase_type = phase;
    }
    let Some(selected) = c.st(k).skill_queue.pop_front() else {
        return;
    };
    let Some(skill) = ai_skills::new_skill(c, selected.skill_id) else {
        return;
    };
    let result = use_skill(c, k, skill, Some(&target), selected.delay);
    c.st(k).strafe_during_delay = result == skill_result::SUCCESS && selected.strafe;
}

enum RouteStepResult {
    Path(bool),
    LeftBehavior,
    Despawned,
}

/// Legacy per-tick route step (Red Dragon flight phase).
pub(super) fn run_current_path(c: &mut AiCtx<'_>, delta_ms: i64) -> bool {
    match run_current_path_step(c, delta_ms.max(0), true) {
        RouteStepResult::Path(result) => result,
        _ => false,
    }
}

/// `AiPathHandler.RunCurrentPath(delta)` for one explicit route step.
fn run_current_path_step(c: &mut AiCtx<'_>, step_ms: i64, publish: bool) -> RouteStepResult {
    let pos = owner_pos(c);
    let is_kraken = c.ai.is_kraken;
    let scale = if is_kraken {
        1.0
    } else {
        template_scalars(c).scale
    };
    // Ground walkers and Kraken follow horizontal arrival; flying NPCs move along authored Z.
    let include_z = !is_kraken && c.npc.data().can_fly;
    let speeds = if is_kraken {
        None
    } else {
        npc::path_stance_speeds(c.server, &c.npc)
    };
    let reachable = |target: Vec3| path_point_reachable(c.server, &c.obj, pos, target, include_z);
    let step = c.ai.path_handler.run_current_path_checked(
        pos,
        scale,
        include_z,
        now_ms(),
        speeds,
        &reachable,
    );
    match step {
        PathStep::ReturnToCommandSet => {
            // `FollowPathBehavior.Exit` stops the client's dead-reckoning run/walk motion when it
            // leaves Full mode.
            c.go_to_run_command_set();
            RouteStepResult::LeftBehavior
        }
        PathStep::Despawn => {
            if let Some(spawner) = c.server.systems.npcs.spawns.npc_spawner_of(c.npc.obj_id) {
                spawner.schedule_immediate_despawn(c.server, &c.npc, true);
            }
            RouteStepResult::Despawned
        }
        PathStep::Move {
            target,
            speed,
            actor_flags,
            result,
        } => {
            let seconds = step_ms.max(0) as f64 / 1000.0;
            let (pace, flags, tolerance) = if is_kraken {
                (
                    f64::from(base_move_speed(c) * 0.35),
                    if actor_flags == 3 { 5 } else { actor_flags },
                    0.5,
                )
            } else {
                let pace = resolve_route_speed(c, speed, true);
                let flags = if c.ai.path_handler.ai_path_actor_flags_authored {
                    if actor_flags == 3 {
                        5
                    } else {
                        actor_flags
                    }
                } else {
                    npc::real_movement_flags(f64::from(pace))
                };
                (
                    f64::from(pace),
                    flags,
                    AiPathHandler::reach_tolerance(scale),
                )
            };
            let outcome = npc::move_patrol_towards(
                c.server,
                &c.npc,
                target,
                (pace * seconds) as f32,
                flags,
                tolerance,
                publish,
                Some(pace),
            );
            match outcome {
                npc::MoveOutcome::Reached => {
                    // The handler's arrival radius closes the point on the next step; keeping
                    // the target for the rest of this tick mirrors the per-tick route step.
                    c.ai.idle_position = owner_pos(c);
                }
                npc::MoveOutcome::Moving => {
                    c.ai.path_handler.reset_stuck_tracking();
                    c.ai.idle_position = owner_pos(c);
                }
                npc::MoveOutcome::CannotMove => {
                    if publish {
                        npc::stop_movement(c.server, &c.npc);
                    }
                    let target_distance = calculate_distance(owner_pos(c), target, include_z);
                    if c.ai
                        .path_handler
                        .should_advance_after_near_target_stuck(target_distance, tolerance)
                    {
                        c.ai.path_handler.reset_active_path_target();
                        c.ai.idle_position = owner_pos(c);
                    }
                }
            }
            RouteStepResult::Path(result)
        }
        PathStep::Idle(r) => RouteStepResult::Path(r),
        PathStep::Stalled {
            target,
            path,
            result,
        } => {
            tracing::warn!(
                "NPC {}: follow path '{}' target ({}, {}, {}) made no progress for {} ms, skipping it",
                c.npc.obj_id,
                if path.is_empty() { "?" } else { &path },
                target.x,
                target.y,
                target.z,
                TARGET_STALL_TIMEOUT_MS
            );
            RouteStepResult::Path(result)
        }
        PathStep::Unsupported(msg) => {
            tracing::error!("{msg} (NotSupportedException)");
            RouteStepResult::Path(true)
        }
    }
}

pub(super) fn follow_unit_tick(c: &mut AiCtx<'_>, k: BehaviorKind, delta_ms: i64) {
    if !c.st(k).enter {
        return;
    }
    if !update_target(c) {
        set_target(c, None);
    }
    if check_aggression(c, k) {
        return;
    }
    if check_alert(c, k) {
        return;
    }
    // `#325`/`#326`: escorted guards with an authored `QuestEscortPath` walk their route once and
    // retrace visited waypoints home when released.
    if c.ai.quest_escort_path.is_some() {
        move_along_quest_escort_path(c, delta_ms);
        return;
    }
    // `#162`: stop following when patrolling, target is dead/offline, or target changed worlds.
    if c.npc.data().unit.is_in_patrol {
        release_follow_and_idle(c);
        return;
    }
    let follow = c.ai.follow_unit.clone();
    let npc_inst = c.obj.transform().instance_id;
    let valid_target = follow.as_ref().is_some_and(|f| {
        let alive = f
            .with_unit(|u| u.unit().hp > 0 && !u.unit().is_dead())
            .unwrap_or(false);
        let online = f.as_player().is_none_or(|p| p.data().is_online);
        let same_world = f.transform().instance_id == npc_inst
            && c.server
                .world
                .world(npc_inst)
                .is_some_and(|w| w.object(f.obj_id()).is_some());
        alive && online && same_world
    });
    let Some(follow) = follow.filter(|_| valid_target) else {
        release_follow_and_idle(c);
        return;
    };
    let target_distance = npc::distance_to(c.server, &c.obj, &follow, true);
    let follow_speed_multiplier = (f64::from(target_distance) / 1.5).min(5.0) as f32;
    let pace = f64::from(resolve_route_speed(c, base_move_speed(c), true))
        * f64::from(follow_speed_multiplier);
    let move_flags = npc::real_movement_flags(pace);
    // `#162`: use total seconds (`delta_ms / 1000.0`), not sub-second remainder, so ticks >= 1 s
    // never stall escort movement.
    let move_speed = pace * (delta_ms.max(0) as f64) / 1000.0;
    let fp = npc::world_pos(c.server, &follow);
    npc_move_towards_with_pace(c, fp, move_speed as f32, move_flags, 1.0, pace);
    c.ai.idle_position = owner_pos(c);
}

fn release_follow_and_idle(c: &mut AiCtx<'_>) {
    if let Some(lease) = c.ai.quest_follow.take() {
        c.ai.idle_position = lease.saved_idle_position;
    }
    c.ai.follow_unit = None;
    // A `FollowUnit` AI command's set ends with the follow (INFERRED, see PORTING.md).
    super::interaction::release(c);
    c.go_to_idle();
}

/// Advances one tick of an active [`crate::systems::ai::framework::QuestEscortPath`] (`#325`/`#326`).
fn move_along_quest_escort_path(c: &mut AiCtx<'_>, delta_ms: i64) {
    let pos = owner_pos(c);
    let scale = template_scalars(c).scale;
    let include_z = c.npc.data().can_fly;
    let mut start_returning_posture = false;
    let mut stop_posture = false;
    let mut finished_return = false;
    let mut step = PathStep::Idle(false);
    if let Some(escort) = c.ai.quest_escort_path.as_mut() {
        if escort.return_requested && !escort.returning {
            let mut visited = escort
                .points
                .len()
                .saturating_sub(escort.handler.ai_path_points_remaining.len());
            let t = escort.handler.target_position;
            if t.x != 0.0 || t.y != 0.0 || t.z != 0.0 {
                visited = visited.saturating_sub(1);
            }
            escort.handler.target_position = Default::default();
            escort.handler.ai_path_points_remaining.clear();
            let last_idx = visited.saturating_sub(1);
            for i in (0..=last_idx).rev() {
                if let Some(pt) = escort.points.get(i).cloned() {
                    escort.handler.ai_path_points_remaining.push_back(pt);
                }
            }
            escort.returning = true;
            escort.stopped = false;
            start_returning_posture = true;
        }
        let speeds = npc::path_stance_speeds(c.server, &c.npc);
        step = escort
            .handler
            .run_current_path_with_speeds(pos, scale, include_z, now_ms(), speeds);
        let moving = matches!(step, PathStep::Move { .. })
            || matches!(
                step,
                PathStep::Idle(true) | PathStep::Stalled { result: true, .. }
            );
        if !moving {
            if !escort.stopped {
                escort.stopped = true;
                stop_posture = true;
            }
            finished_return = escort.returning;
        }
    }
    if start_returning_posture {
        c.set_quest_escort_walking(true);
    }
    if let PathStep::Move {
        target,
        speed,
        actor_flags,
        ..
    } = step
    {
        let seconds = (delta_ms.max(0) as f64) / 1000.0;
        let pace = f64::from(resolve_route_speed(c, speed, true));
        let flags = if actor_flags == 3 { 5 } else { actor_flags };
        let dist = (pace * seconds) as f32;
        npc_move_towards_with_pace(
            c,
            target,
            dist,
            flags,
            AiPathHandler::reach_tolerance(scale),
            pace,
        );
        c.ai.idle_position = owner_pos(c);
    } else if stop_posture {
        npc::stop_movement(c.server, &c.npc);
        c.set_quest_escort_walking(false);
    }
    if finished_return {
        c.clear_quest_escort_path();
        c.go_to_idle();
    }
}

#[cfg(test)]
mod route_movement_tests {
    use super::*;

    #[test]
    fn fixed_step_plan_matches_the_csharp_policy() {
        let plan = fixed_step_plan(450, 0, 100, 5);
        assert_eq!(
            plan,
            FixedStepPlan {
                full_steps: 4,
                final_ms: 50,
                remaining_ms: 0,
            }
        );
        let plan = fixed_step_plan(1500, 0, 100, 5);
        assert_eq!(
            plan,
            FixedStepPlan {
                full_steps: 5,
                final_ms: 0,
                remaining_ms: 1000,
            }
        );
        let plan = fixed_step_plan(30, 80, 100, 5);
        assert_eq!(
            plan,
            FixedStepPlan {
                full_steps: 1,
                final_ms: 10,
                remaining_ms: 0,
            }
        );
        assert_eq!(
            fixed_step_plan(-10, -5, 100, 5),
            FixedStepPlan {
                full_steps: 0,
                final_ms: 0,
                remaining_ms: 0,
            }
        );
    }

    #[test]
    fn floor_layer_check_rejects_only_a_different_floor() {
        assert!(same_floor_layer(Some(100.0), Some(100.0), Some(101.0)));
        assert!(same_floor_layer(None, None, None));
        assert!(same_floor_layer(Some(100.0), None, None));
        // Authored floor is 20 m above both the owner probe and the owner floor.
        assert!(!same_floor_layer(Some(100.0), Some(100.0), Some(120.0)));
        assert!(!same_floor_layer(Some(120.0), Some(120.0), Some(100.0)));
    }

    #[test]
    fn route_simulation_policy_hysteresis_is_320_and_384() {
        use super::super::super::path_handler::resolve_route_simulation_mode;
        let full = RouteSimulationMode::Full;
        let virtual_mode = RouteSimulationMode::Virtual;
        let enter2 = 320.0f32 * 320.0;
        let exit2 = 384.0f32 * 384.0;
        // Full -> Virtual only beyond 384 m.
        assert_eq!(resolve_route_simulation_mode(full, exit2, false), full);
        assert_eq!(
            resolve_route_simulation_mode(full, exit2 + 1.0, false),
            virtual_mode
        );
        // Virtual -> Full inside 320 m (hysteresis band stays Virtual).
        assert_eq!(
            resolve_route_simulation_mode(virtual_mode, enter2, false),
            full
        );
        assert_eq!(
            resolve_route_simulation_mode(virtual_mode, enter2 + 1.0, false),
            virtual_mode
        );
        // force_full always resolves Full.
        assert_eq!(
            resolve_route_simulation_mode(virtual_mode, f32::MAX, true),
            full
        );
    }
}

#[cfg(test)]
mod path_walker_rules_tests {
    use super::*;

    #[test]
    fn should_enter_follow_path_matches_csharp_gates() {
        assert_eq!(CRUISE_FACTOR, 0.88);
        assert_eq!(START_DELAY_MS, 5_500);
        assert!(group_path_walk_enabled());
        assert!(open_world_designer_patrol_enabled());

        // Without path movement data, never enter.
        assert!(!enter_follow_path_allowed(
            "AIPath_264_x",
            false,
            false,
            true,
            true,
            true
        ));
        // Empty or non-designer routes always enter.
        for follow in ["", "   ", "test_path", "walk_route"] {
            assert!(enter_follow_path_allowed(
                follow, true, false, false, false, false
            ));
        }
        // Designer AIPath_* routes: open-world patrol on (default) allows all.
        assert!(enter_follow_path_allowed(
            "AIPath_264_x",
            true,
            false,
            true,
            false,
            false
        ));
        // Open-world off: instance placements still walk, and so do ground members of a
        // group whose move leader flies/swims.
        assert!(!enter_follow_path_allowed(
            "AIPath_264_x",
            true,
            false,
            false,
            true,
            false
        ));
        assert!(enter_follow_path_allowed(
            "AIPath_264_x",
            true,
            true,
            false,
            false,
            false
        ));
        assert!(enter_follow_path_allowed(
            "AIPath_264_x",
            true,
            false,
            false,
            true,
            true
        ));
        assert!(!enter_follow_path_allowed(
            "AIPath_264_x",
            true,
            false,
            false,
            false,
            true
        ));
        // Case-insensitive prefix.
        assert!(enter_follow_path_allowed(
            "aipath_42_y",
            true,
            false,
            true,
            false,
            false
        ));
    }
}
