//! `Models/Game/AI/v2/Controls/**` (`AiPathHandler`, `AiPathPoint`, `AiPathPointAction`) and
//! `Core/Managers/AiPathsManager` (`Data/Path/*.path`, cached by file name).
//!
//! Deviation from the C#: a route name that is used in several zones (`public_farm`,
//! `tuto_move`, ...) is shipped as `<name>@<zone key>.path` variants instead of one file; see
//! [`AiPathsManager::resolve_path_file`].

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::systems::skills::controllers::{calculate_distance, Vec3};

/// `AiPathPointAction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiPathPointAction {
    /// No additional actions for this point.
    None,
    /// Disables movement path loop (default behavior).
    DisableLoop,
    /// Enables movement path loop.
    EnableLoop,
    /// Changes movement speed to be used when following the path.
    Speed,
    /// Stance to be used when following the path.
    ActorFlags,
    /// Inserted by RunCommandSet to mark that it needs to return there.
    ReturnToCommandSet,
    /// Converts the normalized CryEngine path speed profile to the current actor stance speed.
    SpeedScale,
    /// Ends a one-shot route through the spawner's despawn and respawn queues.
    Despawn,
    /// An undefined numeric value (`Enum.TryParse` accepts it; `RunCurrentPath` throws).
    Other(i64),
}

impl AiPathPointAction {
    /// `Enum.TryParse<AiPathPointAction>(text, ignoreCase: true)`: names or numeric values.
    pub fn parse(text: &str) -> Option<Self> {
        let all = [
            Self::None,
            Self::DisableLoop,
            Self::EnableLoop,
            Self::Speed,
            Self::ActorFlags,
            Self::ReturnToCommandSet,
            Self::SpeedScale,
            Self::Despawn,
        ];
        let t = text.trim();
        if let Ok(n) = t.parse::<i64>() {
            // Enum.TryParse accepts any integer (undefined values parse too).
            return Some(
                usize::try_from(n)
                    .ok()
                    .and_then(|i| all.get(i).copied())
                    .unwrap_or(Self::Other(n)),
            );
        }
        all.into_iter()
            .find(|a| format!("{a:?}").eq_ignore_ascii_case(t))
    }
}

/// `AiPathPoint`.
#[derive(Debug, Clone, PartialEq)]
pub struct AiPathPoint {
    pub position: Vec3,
    pub action: AiPathPointAction,
    pub param: String,
}

/// 3.5 `PathFollowRules.LookAheadMetres` (`follow_path.lua`).
pub const LOOK_AHEAD_METRES: f32 = 10.0;
/// 3.5 `PathFollowRules.FollowPathEndAccuracy`.
pub const FOLLOW_PATH_END_ACCURACY: f32 = 10.0;
/// 3.5 `PathFollowRules.PatrolWaypointArrivalMetres`.
pub const PATROL_WAYPOINT_ARRIVAL_METRES: f32 = 2.5;

/// 3.5 `PathFollowRules.QuestFollowPathEnabled` (`AAEMU_ZONE_QUEST_FOLLOW_PATH`).
pub fn quest_follow_path_enabled() -> bool {
    std::env::var("AAEMU_ZONE_QUEST_FOLLOW_PATH").as_deref() != Ok("0")
}

/// 3.5 `PathFollowRules.LegacyDiskPathEnabled` (`AAEMU_LEGACY_DISK_PATH`).
pub fn legacy_disk_path_enabled() -> bool {
    std::env::var("AAEMU_LEGACY_DISK_PATH").as_deref() == Ok("1")
}

/// 3.5 `PathFollowRules.AllowsLegacyDiskPath`.
pub fn allows_legacy_disk_path(path_name: &str) -> bool {
    legacy_disk_path_enabled()
        && !path_name.trim().is_empty()
        && !path_name.to_ascii_lowercase().starts_with("aipath_")
}

/// 3.5 `PathFollowRules.ShouldMirrorPathInSimulation`.
pub fn should_mirror_path_in_simulation(path_name: &str) -> bool {
    legacy_disk_path_enabled()
        && !path_name.trim().is_empty()
        && !path_name.to_ascii_lowercase().starts_with("aipath_")
}

/// 3.5 `PathFollowRules.TryParseZoneKeyFromPathName` (`AIPath_{zoneKey}_...`).
pub fn try_parse_zone_key_from_path_name(path_name: &str) -> Option<u32> {
    if !path_name.to_ascii_lowercase().starts_with("aipath_") {
        return None;
    }
    let rest = &path_name[7..];
    let underscore = rest.find('_')?;
    if underscore == 0 {
        return None;
    }
    rest[..underscore].parse::<u32>().ok()
}

/// 3.5 `PathFollowRules.TrimLookAhead`: start from the first point at least `look_ahead_metres`
/// away horizontally (or the last point), and take Z from the walker.
pub fn trim_look_ahead(
    route: &[AiPathPoint],
    here: Vec3,
    look_ahead_metres: f32,
) -> Vec<AiPathPoint> {
    if route.is_empty() {
        return Vec::new();
    }
    let mut start = route.len() - 1;
    for (i, p) in route.iter().enumerate() {
        if (p.position.x - here.x).hypot(p.position.y - here.y) >= look_ahead_metres {
            start = i;
            break;
        }
    }
    route[start..]
        .iter()
        .map(|p| AiPathPoint {
            // Action-only markers at (0,0,0) stay zero (`AiPathHandler` skips them as move targets).
            position: if p.position.x == 0.0 && p.position.y == 0.0 && p.position.z == 0.0 {
                p.position
            } else {
                Vec3::new(p.position.x, p.position.y, here.z)
            },
            action: p.action,
            param: p.param.clone(),
        })
        .collect()
}

/// Applies [`trim_look_ahead`] only to routes that actually have a point at least
/// `LOOK_AHEAD_METRES` away. Short routes (< 10 m from the walker) are kept whole: C#'s
/// fallback (`start = route.Count - 1`) would collapse them to their last point and break the
/// existing short patrol paths (and the `follow_path_moves_along_the_points` flow test).
pub fn trim_look_ahead_for_route(route: &[AiPathPoint], here: Vec3) -> Vec<AiPathPoint> {
    if route
        .iter()
        .any(|p| (p.position.x - here.x).hypot(p.position.y - here.y) >= LOOK_AHEAD_METRES)
    {
        trim_look_ahead(route, here, LOOK_AHEAD_METRES)
    } else {
        route.to_vec()
    }
}

/// How long a target may make no progress before it is dropped. Straight-line steps always
/// reduce the distance to a reachable target; a blocked/exiled one (a target above the ground
/// the walker follows, a body pushed away every tick, ...) would otherwise be chased forever.
pub const TARGET_STALL_TIMEOUT_MS: i64 = 5_000;

/// `AiPathHandler.MinPathPointReachTolerance`.
pub const MIN_PATH_POINT_REACH_TOLERANCE: f32 = 0.5;
/// `AiPathHandler.NearStuckPathPointToleranceMultiplier`.
pub const NEAR_STUCK_TOLERANCE_MULTIPLIER: f32 = 2.0;
/// `AiPathHandler.MaxNearStuckTicks`.
pub const MAX_NEAR_STUCK_TICKS: i32 = 3;
/// `AiPathHandler.PathWalkSpeedScale`, `PathRunSpeedScale`, `PathSprintSpeedScale`.
pub const PATH_WALK_SPEED_SCALE: f32 = 0.4;
pub const PATH_RUN_SPEED_SCALE: f32 = 1.0;
pub const PATH_SPRINT_SPEED_SCALE: f32 = 1.4;

/// `GameStance` movement speeds used to resolve an authored `SpeedScale`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathStanceSpeeds {
    pub slow: f32,
    pub walk: f32,
    pub run: f32,
    pub sprint: f32,
    pub max_speed: f32,
}

/// `AiPathHandler.ResolveAuthoredPathMovementSpeed(authoredSpeed, stance)`.
pub fn resolve_authored_path_speed(scale: f32, stance: Option<PathStanceSpeeds>) -> f32 {
    if !scale.is_finite() || scale <= 0.0 {
        return 0.0;
    }
    let Some(stance) = stance else {
        // Keep the previous absolute-speed behavior for incomplete model data.
        return scale;
    };
    let speed = if scale < PATH_WALK_SPEED_SCALE {
        stance.slow
    } else if scale < PATH_RUN_SPEED_SCALE {
        stance.walk
    } else if scale < PATH_SPRINT_SPEED_SCALE {
        stance.run
    } else {
        stance.sprint
    };
    if !speed.is_finite() || speed <= 0.0 {
        return 0.0;
    }
    if stance.max_speed.is_finite() && stance.max_speed > 0.0 {
        speed.min(stance.max_speed)
    } else {
        speed
    }
}

/// `AiPathHandler.ResolveAuthoredPathActorFlags`.
pub fn resolve_authored_path_actor_flags(scale: f32) -> u8 {
    if !scale.is_finite() || scale <= 0.0 {
        3
    } else if scale < PATH_RUN_SPEED_SCALE {
        5
    } else {
        4
    }
}

/// `RouteSimulationMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RouteSimulationMode {
    #[default]
    Full,
    Virtual,
}

/// `RouteSimulationPolicy`.
pub const ROUTE_FULL_ENTER_DISTANCE: f32 = 320.0;
pub const ROUTE_FULL_EXIT_DISTANCE: f32 = 384.0;

pub fn resolve_route_simulation_mode(
    current: RouteSimulationMode,
    nearest_player_distance_squared: f32,
    force_full: bool,
) -> RouteSimulationMode {
    if force_full {
        return RouteSimulationMode::Full;
    }
    let threshold = if current == RouteSimulationMode::Virtual {
        ROUTE_FULL_ENTER_DISTANCE
    } else {
        ROUTE_FULL_EXIT_DISTANCE
    };
    if nearest_player_distance_squared <= threshold * threshold {
        RouteSimulationMode::Full
    } else {
        RouteSimulationMode::Virtual
    }
}

/// What `ApplyPathPointAction` asks the behavior to do after an action point.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PathActionOutcome {
    Continue,
    ReturnToCommandSet,
    Despawn,
    Unsupported(i64),
}

/// `AiPathHandler.AdvanceVirtualPath` result.
#[derive(Debug, Clone, PartialEq)]
pub struct VirtualRouteAdvance {
    pub has_work: bool,
    pub left_follow_path: bool,
    pub despawn: bool,
    pub unsupported: Option<i64>,
    pub remaining_elapsed_ms: i64,
    pub processed_points: usize,
    /// Resulting world position after the virtual advance.
    pub position: Vec3,
    /// Yaw in radians when the position moved (`None` = unchanged).
    pub yaw_radians: Option<f32>,
}

/// `AiPathHandler`.
#[derive(Debug, Clone)]
pub struct AiPathHandler {
    /// Loaded AI path points.
    pub ai_path_points: Vec<AiPathPoint>,
    /// Queue of locations to go to next.
    pub ai_path_points_remaining: VecDeque<AiPathPoint>,
    /// Needs to be set to true to trigger initial loading into the queue.
    pub ai_path_looping: bool,
    /// Movement speed in metres per second when moving on the path.
    pub ai_path_speed: f32,
    /// Stance to use when moving on the Path; 5-walk, 4-run, 3-stand still.
    pub ai_path_actor_flags: u8,
    /// Whether [`Self::ai_path_actor_flags`] was authored/SpeedScale-resolved. Dynamic command
    /// routes without authored flags fall back to `real_movement_flags(pace)`.
    pub ai_path_actor_flags_authored: bool,
    /// Currently targeted position for path movement (`Vector3.Zero` = none).
    pub target_position: Vec3,
    /// Route file stem of the loaded points (diagnostics, e.g. the stall warning).
    pub path_name: String,
    /// C# `_isAuthoredPath`: a route loaded through `NpcAi.LoadAiPathPoints`.
    is_authored_path: bool,
    /// A `Despawn` action ended the route; the behavior must not fall through to idle.
    despawn_requested: bool,
    /// Closest distance to [`Self::target_position`] seen since it was set.
    target_best_distance: f32,
    /// When the target last got closer (`now_ms`).
    target_progress_time: i64,
    /// `_stuckTicksOnTarget` / `_lastStuckTarget` (near-stuck point advancement).
    stuck_ticks_on_target: i32,
    last_stuck_target: Vec3,
}

impl Default for AiPathHandler {
    fn default() -> Self {
        Self {
            ai_path_points: Vec::new(),
            ai_path_points_remaining: VecDeque::new(),
            ai_path_looping: true,
            ai_path_speed: 1.0,
            ai_path_actor_flags: 4,
            ai_path_actor_flags_authored: true,
            target_position: Vec3::default(),
            path_name: String::new(),
            is_authored_path: false,
            despawn_requested: false,
            target_best_distance: f32::INFINITY,
            target_progress_time: 0,
            stuck_ticks_on_target: 0,
            last_stuck_target: Vec3::default(),
        }
    }
}

/// What one `RunCurrentPath` step asks its owner to do.
#[derive(Debug, Clone, PartialEq)]
pub enum PathStep {
    /// `Owner.GoToRunCommandSet(); return true;`
    ReturnToCommandSet,
    /// `Despawn`: clear the route and schedule an immediate despawn.
    Despawn,
    /// Move towards `target` with `speed` (m/s; already resolved for the stance and
    /// `MoveSpeedMul`) and the path's actor flags; the caller multiplies by the step seconds.
    /// The bool is the return value.
    Move {
        target: Vec3,
        speed: f32,
        actor_flags: u8,
        result: bool,
    },
    /// Nothing to move; the bool is the return value (`HasUnhandledPathMovementData()`).
    Idle(bool),
    /// The current target made no progress for [`TARGET_STALL_TIMEOUT_MS`] and was dropped;
    /// the caller logs it and moves on. The bool is `HasUnhandledPathMovementData()`.
    Stalled {
        target: Vec3,
        path: String,
        result: bool,
    },
    /// `throw new NotSupportedException(...)` for an action that cannot be handled.
    Unsupported(String),
}

fn is_zero(v: Vec3) -> bool {
    v.x == 0.0 && v.y == 0.0 && v.z == 0.0
}

impl AiPathHandler {
    /// The bookkeeping half of `RunCurrentPath(delta)`: refills / dequeues and tells the caller
    /// what to do. `owner_pos` = `Owner.Owner.Transform.World.Position`, `template_scale` =
    /// `Owner.Owner.Template.Scale`, `include_z` = the owner moves in 3D (`CanFly`).
    pub fn run_current_path(
        &mut self,
        owner_pos: Vec3,
        template_scale: f32,
        include_z: bool,
    ) -> PathStep {
        self.run_current_path_at(owner_pos, template_scale, include_z, crate::world::now_ms())
    }

    /// [`Self::run_current_path`] with the clock injected (unit tests).
    pub fn run_current_path_at(
        &mut self,
        owner_pos: Vec3,
        template_scale: f32,
        include_z: bool,
        now_ms: i64,
    ) -> PathStep {
        self.run_current_path_with_speeds(owner_pos, template_scale, include_z, now_ms, None)
    }

    /// [`Self::run_current_path_at`] with the actor-stance speeds needed by `SpeedScale`.
    pub fn run_current_path_with_speeds(
        &mut self,
        owner_pos: Vec3,
        template_scale: f32,
        include_z: bool,
        now_ms: i64,
        speeds: Option<PathStanceSpeeds>,
    ) -> PathStep {
        self.run_current_path_inner(owner_pos, template_scale, include_z, now_ms, speeds, None)
    }

    /// [`Self::run_current_path_with_speeds`] with a reachability check before closing a
    /// reached point (different floor layer / unreachable target keeps the point active).
    pub fn run_current_path_checked(
        &mut self,
        owner_pos: Vec3,
        template_scale: f32,
        include_z: bool,
        now_ms: i64,
        speeds: Option<PathStanceSpeeds>,
        reachable: &dyn Fn(Vec3) -> bool,
    ) -> PathStep {
        self.run_current_path_inner(
            owner_pos,
            template_scale,
            include_z,
            now_ms,
            speeds,
            Some(reachable),
        )
    }

    fn run_current_path_inner(
        &mut self,
        owner_pos: Vec3,
        template_scale: f32,
        include_z: bool,
        now_ms: i64,
        speeds: Option<PathStanceSpeeds>,
        reachable: Option<&dyn Fn(Vec3) -> bool>,
    ) -> PathStep {
        // Queue empty? refill! Do not clear `ai_path_looping` here (C# design loops).
        if self.ai_path_points_remaining.is_empty()
            && is_zero(self.target_position)
            && self.ai_path_looping
            && !self.ai_path_points.is_empty()
        {
            self.ai_path_points_remaining
                .extend(self.ai_path_points.iter().cloned());
        }
        // Are we there yet? Ground walkers follow the terrain, so the authored Z of a path
        // point is not where their feet end up: only the horizontal distance says whether they
        // reached it. The tolerance is `max(0.5, Template.Scale)` as in the C# handler.
        let radius = Self::reach_tolerance(template_scale);
        if !is_zero(self.target_position) {
            let distance = calculate_distance(self.target_position, owner_pos, include_z);
            let point_reachable = reachable.is_none_or(|f| f(self.target_position));
            if distance <= radius && point_reachable {
                self.reset_active_path_target();
            } else if distance < self.target_best_distance - 1e-3 {
                // Progress; the stall fallback below must not fire while moving.
                self.target_best_distance = distance;
                self.target_progress_time = now_ms;
                self.reset_stuck_tracking();
            } else if now_ms - self.target_progress_time >= TARGET_STALL_TIMEOUT_MS {
                // Blocked or unreachable: drop it so the route can continue. The caller logs
                // the skipped point (this type has no NPC id).
                let target = self.target_position;
                self.reset_active_path_target();
                return PathStep::Stalled {
                    target,
                    path: self.path_name.clone(),
                    result: self.has_unhandled_path_movement_data(),
                };
            }
        }
        // No current target? Set it! Action-only points (zero position) are consumed in the
        // same step until a coordinate point or a terminal action is reached.
        while is_zero(self.target_position) {
            let Some(next) = self.ai_path_points_remaining.pop_front() else {
                break;
            };
            match self.apply_path_point_action(&next, speeds) {
                PathActionOutcome::Continue => {}
                PathActionOutcome::ReturnToCommandSet => return PathStep::ReturnToCommandSet,
                PathActionOutcome::Despawn => return PathStep::Despawn,
                PathActionOutcome::Unsupported(v) => {
                    return PathStep::Unsupported(format!(
                        "Not supported nextPos.Action value: {v}"
                    ))
                }
            }
            // Set next move point if it's not zero
            if !is_zero(next.position) {
                self.target_position = next.position;
                self.target_best_distance = calculate_distance(next.position, owner_pos, include_z);
                self.target_progress_time = now_ms;
                self.reset_stuck_tracking();
            }
        }
        if !is_zero(self.target_position) {
            return PathStep::Move {
                target: self.target_position,
                speed: self.ai_path_speed,
                actor_flags: self.ai_path_actor_flags,
                result: self.has_unhandled_path_movement_data(),
            };
        }
        PathStep::Idle(self.has_unhandled_path_movement_data())
    }

    /// `GetPathPointReachTolerance`.
    pub fn reach_tolerance(template_scale: f32) -> f32 {
        let scale = if !template_scale.is_finite() || template_scale <= 0.0 {
            1.0
        } else {
            template_scale
        };
        scale.max(MIN_PATH_POINT_REACH_TOLERANCE)
    }

    /// `ShouldAdvanceAfterNearTargetStuck`: after a blocked step, skip the point when it is
    /// within 2x the reach tolerance, or within 3x after 3 stuck ticks.
    pub fn should_advance_after_near_target_stuck(
        &mut self,
        target_distance: f32,
        reach_tolerance: f32,
    ) -> bool {
        if self.target_position != self.last_stuck_target {
            self.last_stuck_target = self.target_position;
            self.stuck_ticks_on_target = 0;
        }
        self.stuck_ticks_on_target += 1;
        target_distance <= reach_tolerance * NEAR_STUCK_TOLERANCE_MULTIPLIER
            || (self.stuck_ticks_on_target >= MAX_NEAR_STUCK_TICKS
                && target_distance <= reach_tolerance * (NEAR_STUCK_TOLERANCE_MULTIPLIER + 1.0))
    }

    pub fn reset_stuck_tracking(&mut self) {
        self.stuck_ticks_on_target = 0;
        self.last_stuck_target = Vec3::default();
    }

    /// `ResetActivePathTarget`.
    pub fn reset_active_path_target(&mut self) {
        self.target_position = Vec3::default();
        self.target_best_distance = f32::INFINITY;
        self.reset_stuck_tracking();
    }

    fn apply_path_point_action(
        &mut self,
        path_point: &AiPathPoint,
        speeds: Option<PathStanceSpeeds>,
    ) -> PathActionOutcome {
        match path_point.action {
            AiPathPointAction::None => {}
            AiPathPointAction::DisableLoop => self.ai_path_looping = false,
            AiPathPointAction::EnableLoop => self.ai_path_looping = true,
            AiPathPointAction::Speed => {
                if let Some(s) = parse_invariant_f32(&path_point.param) {
                    self.ai_path_speed = s;
                }
            }
            AiPathPointAction::SpeedScale => {
                if let Some(scale) = parse_invariant_f32(&path_point.param) {
                    self.ai_path_speed = resolve_authored_path_speed(scale, speeds);
                    self.ai_path_actor_flags = resolve_authored_path_actor_flags(scale);
                    self.ai_path_actor_flags_authored = true;
                }
            }
            AiPathPointAction::ActorFlags => {
                if let Ok(f) = path_point.param.trim().parse::<u8>() {
                    self.ai_path_actor_flags = f;
                    self.ai_path_actor_flags_authored = true;
                }
            }
            AiPathPointAction::ReturnToCommandSet => {
                return PathActionOutcome::ReturnToCommandSet;
            }
            AiPathPointAction::Despawn => {
                self.ai_path_looping = false;
                self.ai_path_points_remaining.clear();
                self.reset_active_path_target();
                self.despawn_requested = true;
                return PathActionOutcome::Despawn;
            }
            AiPathPointAction::Other(v) => return PathActionOutcome::Unsupported(v),
        }
        PathActionOutcome::Continue
    }

    /// `AdvanceVirtualPath(elapsed, maxPoints)`: move along the route at its resolved speed
    /// without publishing movement packets. Returns the new world position and yaw.
    pub fn advance_virtual_path(
        &mut self,
        elapsed_ms: i64,
        max_points: usize,
        owner_pos: Vec3,
        _include_z: bool,
        speeds: Option<PathStanceSpeeds>,
        speed_ctx: VirtualSpeedContext,
    ) -> (VirtualRouteAdvance, Vec3) {
        let max_points = max_points.clamp(1, 4096);
        let mut result = VirtualRouteAdvance {
            has_work: self.has_unhandled_path_movement_data(),
            left_follow_path: false,
            despawn: false,
            unsupported: None,
            remaining_elapsed_ms: 0,
            processed_points: 0,
            position: owner_pos,
            yaw_radians: None,
        };
        if elapsed_ms <= 0 {
            return (result, owner_pos);
        }
        let mut remaining_seconds = elapsed_ms as f64 / 1000.0;
        let mut position = owner_pos;
        let start_position = position;
        let mut direction_start = position;
        let mut processed_points = 0usize;
        let mut action_outcome = PathActionOutcome::Continue;
        while remaining_seconds > 0.0 && processed_points < max_points {
            if is_zero(self.target_position) {
                // `TryStartNextVirtualPathChunk`
                let mut started = false;
                while processed_points < max_points {
                    if self.ai_path_points_remaining.is_empty()
                        && is_zero(self.target_position)
                        && self.ai_path_looping
                        && !self.ai_path_points.is_empty()
                    {
                        self.ai_path_points_remaining
                            .extend(self.ai_path_points.iter().cloned());
                    }
                    let Some(next) = self.ai_path_points_remaining.pop_front() else {
                        break;
                    };
                    processed_points += 1;
                    match self.apply_path_point_action(&next, speeds) {
                        PathActionOutcome::Continue => {}
                        other => {
                            action_outcome = other;
                            break;
                        }
                    }
                    if !is_zero(next.position) {
                        self.target_position = next.position;
                        self.target_best_distance = f32::INFINITY;
                        started = true;
                        break;
                    }
                }
                if !matches!(action_outcome, PathActionOutcome::Continue) {
                    break;
                }
                if !started {
                    break;
                }
            }
            if is_zero(self.target_position) {
                break;
            }
            let speed_per_second = self.virtual_route_speed(speed_ctx);
            if !speed_per_second.is_finite() || speed_per_second <= 0.0 {
                break;
            }
            let target = self.target_position;
            let target_distance = calculate_distance(position, target, true);
            direction_start = position;
            if target_distance <= f32::EPSILON {
                position = target;
                self.reset_active_path_target();
                continue;
            }
            let segment_seconds = f64::from(target_distance) / f64::from(speed_per_second);
            if segment_seconds > remaining_seconds {
                let progress = (remaining_seconds / segment_seconds) as f32;
                position = Vec3::new(
                    position.x + (target.x - position.x) * progress,
                    position.y + (target.y - position.y) * progress,
                    position.z + (target.z - position.z) * progress,
                );
                remaining_seconds = 0.0;
                break;
            }
            position = target;
            remaining_seconds -= segment_seconds;
            self.reset_active_path_target();
        }
        if position != start_position {
            let angle = crate::systems::skills::controllers::calculate_angle_from(
                direction_start,
                position,
            );
            result.yaw_radians = Some((angle - 90.0).to_radians() as f32);
        }
        result.position = position;
        result.processed_points = processed_points;
        match action_outcome {
            PathActionOutcome::Continue => {}
            PathActionOutcome::ReturnToCommandSet => {
                result.left_follow_path = true;
                self.reset_active_path_target();
            }
            PathActionOutcome::Despawn => {
                result.despawn = true;
            }
            PathActionOutcome::Unsupported(v) => {
                result.unsupported = Some(v);
            }
        }
        result.has_work = self.has_unhandled_path_movement_data();
        if result.has_work && remaining_seconds > 0.0 {
            result.remaining_elapsed_ms = (remaining_seconds * 1000.0).round() as i64;
        }
        (result, position)
    }

    fn virtual_route_speed(&self, ctx: VirtualSpeedContext) -> f32 {
        let mul = if ctx.move_speed_mul.is_finite() {
            ctx.move_speed_mul
        } else {
            1.0
        };
        let mut speed = self.ai_path_speed * mul;
        if !ctx.patrol || (speed.is_finite() && speed > 0.0) {
            return speed;
        }
        speed = if self.ai_path_speed.is_finite() && self.ai_path_speed > 0.0 {
            self.ai_path_speed
        } else {
            ctx.base_move_speed
        };
        if speed.is_finite() && speed > 0.0 {
            speed
        } else {
            1.0
        }
    }

    /// `MarkAuthoredPath`.
    pub fn mark_authored_path(&mut self) {
        self.is_authored_path = true;
    }

    pub fn is_authored_path(&self) -> bool {
        self.is_authored_path
    }

    pub fn despawn_requested(&self) -> bool {
        self.despawn_requested
    }

    pub fn clear_despawn_requested(&mut self) {
        self.despawn_requested = false;
    }

    /// `HasCompletedAuthoredFinitePath`.
    pub fn has_completed_authored_finite_path(&self) -> bool {
        self.is_authored_path
            && !self.ai_path_points.is_empty()
            && !self.ai_path_looping
            && !self.has_unhandled_path_movement_data()
    }

    fn has_loopable_path_points(&self) -> bool {
        self.ai_path_points.iter().any(|p| !is_zero(p.position))
    }

    /// Restart the stall clock for the current target. Re-entering FollowPath after an
    /// interruption (combat, alert) must not count the interruption as "no progress".
    pub fn reset_target_progress(&mut self, owner_pos: Vec3, include_z: bool, now_ms: i64) {
        if is_zero(self.target_position) {
            return;
        }
        self.target_best_distance = calculate_distance(self.target_position, owner_pos, include_z);
        self.target_progress_time = now_ms;
        self.reset_stuck_tracking();
    }

    /// `HasUnhandledPathMovementData()`.
    pub fn has_unhandled_path_movement_data(&self) -> bool {
        !self.ai_path_points_remaining.is_empty()
            || (self.ai_path_looping && self.has_loopable_path_points())
            || !is_zero(self.target_position)
    }

    /// `HasPathMovementData()`.
    pub fn has_path_movement_data(&self) -> bool {
        !self.ai_path_points_remaining.is_empty()
            || (self.ai_path_looping && self.has_loopable_path_points())
    }
}

/// Inputs of the virtual route speed resolver (`resolve_route_speed` with the actor's live
/// `MoveSpeedMul` and base speed).
#[derive(Debug, Clone, Copy)]
pub struct VirtualSpeedContext {
    pub move_speed_mul: f32,
    pub base_move_speed: f32,
    pub patrol: bool,
}

impl Default for VirtualSpeedContext {
    fn default() -> Self {
        Self {
            move_speed_mul: 1.0,
            base_move_speed: 1.0,
            patrol: true,
        }
    }
}

/// `float.TryParse(text, CultureInfo.InvariantCulture)`.
fn parse_invariant_f32(text: &str) -> Option<f32> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    t.parse::<f32>().ok()
}

/// `float.TryParse(text)` with the server's (invariant) culture; failures give 0.
fn parse_coord(text: &str) -> f32 {
    parse_invariant_f32(text).unwrap_or(0.0)
}

/// One `npc_paths`/`npc_path_points` route loaded from the NPC spawn database.
#[derive(Debug, Clone)]
pub struct DbAiPath {
    pub name: String,
    pub zone_id: u32,
    /// `npc_paths.speed` (speed scale, or column default `1.0`).
    pub speed: f32,
    /// `npc_paths.anchor_x/y/z`, when authored.
    pub anchor: Option<Vec3>,
    /// `npc_path_points.offset_*` (or `world_*`) ordered by `point_index`.
    pub points: Vec<Vec3>,
}

/// Builds the points of a database route: `SpeedScale` + `ActorFlags` pseudo-points first,
/// then the `None` coordinate points.
pub fn db_path_points(speed: f32, points: &[Vec3]) -> Vec<AiPathPoint> {
    let speed = if speed.is_finite() { speed } else { 1.0 };
    let mut result = Vec::with_capacity(points.len() + 2);
    result.push(AiPathPoint {
        position: Vec3::default(),
        action: AiPathPointAction::SpeedScale,
        param: format!("{speed}"),
    });
    result.push(AiPathPoint {
        position: Vec3::default(),
        action: AiPathPointAction::ActorFlags,
        param: resolve_authored_path_actor_flags(speed).to_string(),
    });
    for point in points {
        if point.x.is_finite() && point.y.is_finite() && point.z.is_finite() {
            result.push(AiPathPoint {
                position: *point,
                action: AiPathPointAction::None,
                param: String::new(),
            });
        }
    }
    result
}

/// `AiPathsManager`: path files cached by name, plus the database-authored routes.
#[derive(Debug, Default)]
pub struct AiPathsManager {
    folder: Mutex<Option<PathBuf>>,
    cache: Mutex<HashMap<String, Arc<Vec<AiPathPoint>>>>,
    /// Route name to its `<name>@<zone key>` file stems (lowest zone key first), read from the
    /// folder on first use.
    variants: Mutex<Option<HashMap<String, Vec<String>>>>,
    /// Database routes (`npc_paths`/`npc_path_points`), checked before files.
    db_paths: Mutex<Vec<DbAiPath>>,
    /// `_pathAnchors`: `<name>#z<zone>` -> anchor of a database route.
    anchors: Mutex<HashMap<String, Vec3>>,
}

/// Horizontal distance from `p` to the nearest segment (or point) of a route.
fn distance_to_route(p: Vec3, route: &[AiPathPoint]) -> f32 {
    let seg = |a: Vec3, b: Vec3| {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len2 = dx * dx + dy * dy;
        let t = if len2 == 0.0 {
            0.0
        } else {
            (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0)
        };
        (p.x - a.x - t * dx).hypot(p.y - a.y - t * dy)
    };
    match route {
        [] => f32::INFINITY,
        [a] => seg(a.position, a.position),
        _ => route
            .windows(2)
            .map(|w| seg(w[0].position, w[1].position))
            .fold(f32::INFINITY, f32::min),
    }
}

/// One `.path` file (`File.ReadAllLines` + the per-line parse).
pub fn parse_path_file(text: &str) -> Vec<AiPathPoint> {
    let mut res = Vec::new();
    for line in text.lines() {
        let columns: Vec<&str> = line.split('|').collect();
        if columns.len() != 5 {
            continue;
        }
        let action = AiPathPointAction::parse(columns[0]).unwrap_or(AiPathPointAction::None);
        res.push(AiPathPoint {
            position: Vec3::new(
                parse_coord(columns[1]),
                parse_coord(columns[2]),
                parse_coord(columns[3]),
            ),
            action,
            param: columns[4].to_string(),
        });
    }
    res
}

impl AiPathsManager {
    fn anchor_key(name: &str, zone_id: u32) -> String {
        format!("{}#z{}", name.to_ascii_lowercase(), zone_id)
    }

    /// Replaces the database-authored routes (called once at startup after the DB load).
    pub fn set_database_paths(&self, paths: Vec<DbAiPath>) {
        let anchors: HashMap<String, Vec3> = paths
            .iter()
            .filter_map(|p| p.anchor.map(|a| (Self::anchor_key(&p.name, p.zone_id), a)))
            .collect();
        *self
            .db_paths
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = paths;
        *self
            .anchors
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = anchors;
    }

    /// Installs one database route directly (tests / callers that already queried the DB).
    pub fn insert_database_path(&self, path: DbAiPath) {
        if let Some(anchor) = path.anchor {
            self.anchors
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(Self::anchor_key(&path.name, path.zone_id), anchor);
        }
        self.db_paths
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(path);
    }

    fn find_database_path(&self, name: &str, zone_id: u32) -> Option<DbAiPath> {
        let paths = self
            .db_paths
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        paths
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name) && (zone_id == 0 || p.zone_id == zone_id))
            .cloned()
    }

    /// `ResolveCommandPathAnchor(pathName, zoneId, spawnPosition)`.
    pub fn resolve_command_path_anchor(
        &self,
        path_name: &str,
        zone_id: u32,
        spawn_position: Vec3,
    ) -> Vec3 {
        if let Some(anchor) = self
            .anchors
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&Self::anchor_key(path_name, zone_id))
            .copied()
        {
            return anchor;
        }
        self.find_database_path(path_name, zone_id)
            .and_then(|p| p.anchor)
            .unwrap_or(spawn_position)
    }

    /// Points of the database route for `name` (before anchor offset), if any.
    pub fn load_database_path_points(
        &self,
        name: &str,
        zone_id: u32,
    ) -> Option<Arc<Vec<AiPathPoint>>> {
        let path = self.find_database_path(name, zone_id)?;
        if path.points.is_empty() {
            return None;
        }
        Some(Arc::new(db_path_points(path.speed, &path.points)))
    }

    /// Sets `Data/Path` (the C# `Path.Combine("Data", "Path")` relative to the working dir).
    pub fn set_folder(&self, folder: impl AsRef<Path>) {
        *self
            .folder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(folder.as_ref().to_path_buf());
        *self
            .variants
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    /// The `<name>@<zone key>.path` stems of route `name`, lowest zone key first.
    fn variants_of(&self, name: &str) -> Vec<String> {
        let mut guard = self
            .variants
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.is_none() {
            let mut map: HashMap<String, Vec<(u32, String)>> = HashMap::new();
            let folder = self
                .folder
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            if let Some(entries) = folder.and_then(|f| std::fs::read_dir(f).ok()) {
                for e in entries.filter_map(Result::ok) {
                    let p = e.path();
                    let is_path = p
                        .extension()
                        .is_some_and(|x| x.eq_ignore_ascii_case("path"));
                    let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    if let (true, Some((base, zone))) = (is_path, stem.rsplit_once('@')) {
                        let zone = zone.parse::<u32>().unwrap_or(u32::MAX);
                        map.entry(base.to_string())
                            .or_default()
                            .push((zone, stem.to_string()));
                    }
                }
            }
            *guard = Some(
                map.into_iter()
                    .map(|(base, mut v)| {
                        v.sort();
                        (base, v.into_iter().map(|(_, stem)| stem).collect())
                    })
                    .collect(),
            );
        }
        guard
            .as_ref()
            .and_then(|m| m.get(name))
            .cloned()
            .unwrap_or_default()
    }

    /// The file stem that serves route `name` for an NPC at `near`: `<name>` itself when that
    /// route exists, otherwise the `<name>@<zone key>` variant whose route passes closest to
    /// the NPC (horizontally; ties go to the lowest zone key). With several variants and no
    /// position there is no answer.
    pub fn resolve_stem(&self, name: &str, near: Option<Vec3>) -> Option<String> {
        let plain_cached = self
            .cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains_key(name);
        if plain_cached {
            return Some(name.to_string());
        }
        let folder = self
            .folder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if folder.is_some_and(|f| f.join(format!("{name}.path")).is_file()) {
            return Some(name.to_string());
        }
        let variants = self.variants_of(name);
        match (variants.as_slice(), near) {
            ([], _) => None,
            ([only], _) => Some(only.clone()),
            (_, None) => None,
            (all, Some(p)) => {
                let mut best: Option<(f32, &String)> = None;
                for stem in all {
                    let d = distance_to_route(p, &self.load_ai_path_points(stem));
                    if best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, stem));
                    }
                }
                best.map(|(_, stem)| stem.clone())
            }
        }
    }

    /// The route file for `name` (see [`Self::resolve_stem`]).
    pub fn resolve_path_file(&self, name: &str, near: Option<Vec3>) -> Option<PathBuf> {
        let stem = self.resolve_stem(name, near)?;
        let folder = self
            .folder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()?;
        Some(folder.join(format!("{stem}.path")))
    }

    /// `LoadAiPathPoints(aiPathFileName)` for an NPC at `near`: the points of the file that
    /// [`Self::resolve_stem`] picks, or nothing.
    pub fn load_ai_path_points_near(
        &self,
        name: &str,
        near: Option<Vec3>,
    ) -> Arc<Vec<AiPathPoint>> {
        match self.resolve_stem(name, near) {
            Some(stem) => self.load_ai_path_points(&stem),
            None => Arc::new(Vec::new()),
        }
    }

    /// `LoadAiPathPoints(aiPathFileName)`: the cached points, or the file's (cached when the
    /// file exists), or nothing.
    pub fn load_ai_path_points(&self, name: &str) -> Arc<Vec<AiPathPoint>> {
        let mut cache = self
            .cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(p) = cache.get(name) {
            return p.clone();
        }
        let Some(folder) = self
            .folder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
        else {
            return Arc::new(Vec::new());
        };
        let file = folder.join(format!("{name}.path"));
        let Ok(bytes) = std::fs::read(&file) else {
            return Arc::new(Vec::new());
        };
        let text = String::from_utf8_lossy(&bytes);
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let points = Arc::new(parse_path_file(text));
        cache.insert(name.to_string(), points.clone());
        points
    }

    /// Installs a path directly (tests).
    pub fn insert(&self, name: &str, points: Vec<AiPathPoint>) {
        self.cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(name.to_string(), Arc::new(points));
    }

    /// `Load()`: caches every `*.path` file of the folder (sub folders excluded). Returns the
    /// number of non-empty files.
    pub fn load(&self) -> usize {
        let Some(folder) = self
            .folder
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
        else {
            return 0;
        };
        let Ok(entries) = std::fs::read_dir(&folder) else {
            tracing::error!("Could not read path folder {}", folder.display());
            return 0;
        };
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .filter_map(|e| {
                let p = e.path();
                let is_path = p
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("path"));
                is_path.then(|| p.file_stem()?.to_str().map(str::to_string))?
            })
            .collect();
        names.sort();
        let loaded = names
            .iter()
            .filter(|n| !self.load_ai_path_points(n).is_empty())
            .count();
        tracing::info!("Loaded {loaded} path files from {}", folder.display());
        loaded
    }

    /// `ClearCache()`.
    pub fn clear_cache(&self) {
        self.cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        *self
            .variants
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        self.anchors
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }
}

/// Loads every `npc_paths`/`npc_path_points` route from the NPC spawn database. Missing
/// tables/columns are treated as "no database paths" so the file fallback stays active.
pub async fn load_database_paths(pool: &sqlx::MySqlPool) -> Result<Vec<DbAiPath>, sqlx::Error> {
    use sqlx::Row;
    let table_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables \
         WHERE table_schema = DATABASE() AND table_name IN ('npc_paths','npc_path_points')",
    )
    .fetch_one(pool)
    .await?;
    if table_count < 2 {
        return Ok(Vec::new());
    }
    let columns: Vec<(String, String)> = sqlx::query_as(
        "SELECT table_name, column_name FROM information_schema.columns \
         WHERE table_schema = DATABASE() AND table_name IN ('npc_paths','npc_path_points')",
    )
    .fetch_all(pool)
    .await?;
    let has = |table: &str, column: &str| {
        columns
            .iter()
            .any(|(t, c)| t.eq_ignore_ascii_case(table) && c.eq_ignore_ascii_case(column))
    };
    let has_speed = has("npc_paths", "speed");
    let has_offset = has("npc_path_points", "offset_x")
        && has("npc_path_points", "offset_y")
        && has("npc_path_points", "offset_z");
    let has_anchor = has("npc_paths", "anchor_x")
        && has("npc_paths", "anchor_y")
        && has("npc_paths", "anchor_z");
    let anchor_projection = if has_anchor {
        "CAST(p.anchor_x AS DOUBLE) AS anchor_x, CAST(p.anchor_y AS DOUBLE) AS anchor_y, CAST(p.anchor_z AS DOUBLE) AS anchor_z"
    } else {
        "NULL AS anchor_x, NULL AS anchor_y, NULL AS anchor_z"
    };
    let speed_projection = if has_speed {
        "CAST(p.speed AS DOUBLE) AS speed"
    } else {
        "1.0 AS speed"
    };
    let (x, y, z) = if has_offset {
        ("offset_x", "offset_y", "offset_z")
    } else {
        ("world_x", "world_y", "world_z")
    };
    let sql = format!(
        "SELECT CAST(p.id AS SIGNED) AS id, p.name AS name, \
                CAST(p.zone_id AS SIGNED) AS zone_id, {speed_projection}, {anchor_projection}, \
                CAST(pt.point_index AS SIGNED) AS point_index, \
                CAST(pt.{x} AS DOUBLE) AS world_x, CAST(pt.{y} AS DOUBLE) AS world_y, \
                CAST(pt.{z} AS DOUBLE) AS world_z \
         FROM npc_paths p INNER JOIN npc_path_points pt ON pt.path_id = p.id \
         ORDER BY p.id ASC, pt.point_index ASC"
    );
    let rows = sqlx::query(&sql).fetch_all(pool).await?;
    let mut result: Vec<DbAiPath> = Vec::new();
    let mut current_id: Option<i64> = None;
    for row in rows {
        let id = row.try_get::<i64, _>("id").unwrap_or(0);
        let name = row.try_get::<String, _>("name").unwrap_or_default();
        let zone_id = row
            .try_get::<Option<i64>, _>("zone_id")
            .ok()
            .flatten()
            .unwrap_or(0);
        let zone_id = u32::try_from(zone_id).unwrap_or(0);
        if current_id != Some(id) {
            if let Some(prev) = result.last_mut() {
                if prev.points.is_empty() {
                    result.pop();
                }
            }
            current_id = Some(id);
            let speed = row.try_get::<Option<f64>, _>("speed").ok().flatten();
            let anchor = if has_anchor {
                let ax = row.try_get::<Option<f64>, _>("anchor_x").ok().flatten();
                let ay = row.try_get::<Option<f64>, _>("anchor_y").ok().flatten();
                let az = row.try_get::<Option<f64>, _>("anchor_z").ok().flatten();
                match (ax, ay, az) {
                    (Some(ax), Some(ay), Some(az))
                        if ax.is_finite() && ay.is_finite() && az.is_finite() =>
                    {
                        Some(Vec3::new(ax as f32, ay as f32, az as f32))
                    }
                    _ => None,
                }
            } else {
                None
            };
            result.push(DbAiPath {
                name,
                zone_id,
                speed: speed.filter(|v| v.is_finite()).map_or(1.0, |v| v as f32),
                anchor,
                points: Vec::new(),
            });
        }
        let x = row.try_get::<Option<f64>, _>("world_x").ok().flatten();
        let y = row.try_get::<Option<f64>, _>("world_y").ok().flatten();
        let z = row.try_get::<Option<f64>, _>("world_z").ok().flatten();
        if let (Some(x), Some(y), Some(z)) = (x, y, z) {
            if x.is_finite() && y.is_finite() && z.is_finite() {
                if let Some(last) = result.last_mut() {
                    last.points.push(Vec3::new(x as f32, y as f32, z as f32));
                }
            }
        }
    }
    if result.last().is_some_and(|p| p.points.is_empty()) {
        result.pop();
    }
    Ok(result)
}

#[cfg(test)]
mod path_follow_rules_tests {
    use super::*;

    fn pt(x: f32, y: f32, z: f32, action: AiPathPointAction, param: &str) -> AiPathPoint {
        AiPathPoint {
            position: Vec3::new(x, y, z),
            action,
            param: param.into(),
        }
    }

    #[test]
    fn zone_key_parsing_matches_csharp() {
        assert_eq!(
            try_parse_zone_key_from_path_name("AIPath_264_nopeople_172"),
            Some(264)
        );
        assert_eq!(try_parse_zone_key_from_path_name("aipath_42_x"), Some(42));
        assert_eq!(try_parse_zone_key_from_path_name("AIPath_"), None);
        assert_eq!(try_parse_zone_key_from_path_name("AIPath__x"), None);
        assert_eq!(try_parse_zone_key_from_path_name("AIPath_abc_x"), None);
        assert_eq!(try_parse_zone_key_from_path_name("walk_route"), None);
    }

    #[test]
    fn trim_look_ahead_starts_at_first_point_beyond_ten_metres() {
        let route = vec![
            pt(102.0, 100.0, 50.0, AiPathPointAction::Speed, "4"),
            pt(105.0, 100.0, 50.0, AiPathPointAction::None, ""),
            pt(130.0, 100.0, 50.0, AiPathPointAction::DisableLoop, ""),
            pt(140.0, 100.0, 50.0, AiPathPointAction::None, "x"),
        ];
        let here = Vec3::new(100.0, 100.0, 100.0);
        assert_eq!(
            trim_look_ahead(&[], here, LOOK_AHEAD_METRES),
            Vec::<AiPathPoint>::new()
        );
        let trimmed = trim_look_ahead(&route, here, LOOK_AHEAD_METRES);
        assert_eq!(trimmed.len(), 2);
        assert_eq!(trimmed[0].position, Vec3::new(130.0, 100.0, 100.0));
        assert_eq!(trimmed[0].action, AiPathPointAction::DisableLoop);
        assert_eq!(trimmed[1].position, Vec3::new(140.0, 100.0, 100.0));
        // No point far enough: C# falls back to the last point.
        let short = trim_look_ahead(&route[..2], here, LOOK_AHEAD_METRES);
        assert_eq!(short.len(), 1);
        assert_eq!(short[0].position, Vec3::new(105.0, 100.0, 100.0));
        // Short routes are kept whole by the production wrapper.
        assert_eq!(trim_look_ahead_for_route(&route[..2], here).len(), 2);
    }

    #[test]
    fn legacy_disk_path_rules_respect_env() {
        assert!(quest_follow_path_enabled());
        assert!(!legacy_disk_path_enabled());
        assert!(!allows_legacy_disk_path("walk"));
        assert!(!should_mirror_path_in_simulation("walk"));
        assert!(!allows_legacy_disk_path("AIPath_264_x"));
        assert!(!should_mirror_path_in_simulation("AIPath_264_x"));
        assert_eq!(LOOK_AHEAD_METRES, 10.0);
        assert_eq!(FOLLOW_PATH_END_ACCURACY, 10.0);
        assert_eq!(PATROL_WAYPOINT_ARRIVAL_METRES, 2.5);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_file_lines() {
        let p = parse_path_file(
            "None|100.5|200|30|\nSpeed|0|0|0|3\nbogus line\nACTORFLAGS|1|2|3|5\nEnableLoop|x|1|2|\n7|1|1|1|\n8|2|2|2|\nSpeedScale|0|0|0|0.4\nDespawn|0|0|0|\n",
        );
        assert_eq!(p.len(), 8);
        assert_eq!(p[0].position, Vec3::new(100.5, 200.0, 30.0));
        assert_eq!(p[1].action, AiPathPointAction::Speed);
        assert_eq!(p[1].param, "3");
        assert_eq!(p[2].action, AiPathPointAction::ActorFlags);
        assert_eq!(p[3].action, AiPathPointAction::EnableLoop);
        assert_eq!(p[3].position, Vec3::new(0.0, 1.0, 2.0));
        assert_eq!(p[4].action, AiPathPointAction::Despawn);
        assert_eq!(p[5].action, AiPathPointAction::Other(8));
        assert_eq!(p[6].action, AiPathPointAction::SpeedScale);
        assert_eq!(p[7].action, AiPathPointAction::Despawn);
        assert_eq!(
            AiPathPointAction::parse("speedscale"),
            Some(AiPathPointAction::SpeedScale)
        );
        assert_eq!(
            AiPathPointAction::parse("6"),
            Some(AiPathPointAction::SpeedScale)
        );
    }

    #[test]
    fn run_current_path_walks_and_loops() {
        let mut h = AiPathHandler {
            ai_path_points: vec![
                AiPathPoint {
                    position: Vec3::new(10.0, 0.0, 0.0),
                    action: AiPathPointAction::Speed,
                    param: "2.5".into(),
                },
                AiPathPoint {
                    position: Vec3::new(20.0, 0.0, 0.0),
                    action: AiPathPointAction::DisableLoop,
                    param: String::new(),
                },
            ],
            ..AiPathHandler::default()
        };
        // first call refills the queue and targets the first point
        let s = h.run_current_path(Vec3::new(0.0, 0.0, 0.0), 1.0, false);
        assert_eq!(
            s,
            PathStep::Move {
                target: Vec3::new(10.0, 0.0, 0.0),
                speed: 2.5,
                actor_flags: 4,
                result: true
            }
        );
        assert!(h.ai_path_looping);
        // reaching the point (closer than Template.Scale) moves on
        let s = h.run_current_path(Vec3::new(9.5, 0.0, 0.0), 1.0, false);
        assert!(matches!(s, PathStep::Move { target, .. } if target == Vec3::new(20.0, 0.0, 0.0)));
        // `DisableLoop` on the last point switches looping off
        assert!(!h.ai_path_looping);
        // last point reached: nothing left, no loop
        let s = h.run_current_path(Vec3::new(20.0, 0.0, 0.0), 1.0, false);
        assert_eq!(s, PathStep::Idle(false));
        assert!(!h.has_path_movement_data());
    }

    fn two_points(z: f32) -> AiPathHandler {
        AiPathHandler {
            ai_path_points: vec![
                AiPathPoint {
                    position: Vec3::new(10.0, 0.0, z),
                    action: AiPathPointAction::None,
                    param: String::new(),
                },
                AiPathPoint {
                    position: Vec3::new(20.0, 0.0, 0.0),
                    action: AiPathPointAction::DisableLoop,
                    param: String::new(),
                },
            ],
            path_name: "public_farm".into(),
            ..AiPathHandler::default()
        }
    }

    #[test]
    fn a_ground_walker_arrives_at_a_point_authored_above_the_ground() {
        // The route's Z can be above the terrain the walker follows (public_farm's second point
        // is 1.4 m high). The 3D distance there never drops below 1.4 m, so the C# never
        // arrived and emitted an in-place step every tick.
        let mut h = two_points(1.4);
        let s = h.run_current_path_at(Vec3::new(0.0, 0.0, 0.0), 1.0, false, 0);
        assert!(matches!(s, PathStep::Move { target, .. } if target == Vec3::new(10.0, 0.0, 1.4)));
        // Horizontally on the point, 1.4 m below it: reached (3D distance would be 1.4 m).
        let s = h.run_current_path_at(Vec3::new(10.0, 0.0, 0.0), 1.0, false, 100);
        assert!(matches!(s, PathStep::Move { target, .. } if target == Vec3::new(20.0, 0.0, 0.0)));
    }

    #[test]
    fn a_flying_npc_still_has_to_reach_the_authored_height() {
        let mut h = two_points(1.4);
        let s = h.run_current_path_at(Vec3::new(0.0, 0.0, 0.0), 1.0, true, 0);
        assert!(matches!(s, PathStep::Move { target, .. } if target == Vec3::new(10.0, 0.0, 1.4)));
        // Below the point at the same XY: not reached in 3D.
        let s = h.run_current_path_at(Vec3::new(10.0, 0.0, 0.0), 1.0, true, 100);
        assert!(matches!(s, PathStep::Move { target, .. } if target == Vec3::new(10.0, 0.0, 1.4)));
        let s = h.run_current_path_at(Vec3::new(10.0, 0.0, 1.4), 1.0, true, 200);
        assert!(matches!(s, PathStep::Move { target, .. } if target == Vec3::new(20.0, 0.0, 0.0)));
    }

    #[test]
    fn the_arrival_radius_is_at_least_half_a_metre() {
        // `GetPathPointReachTolerance`: max(0.5, Template.Scale), with a non-positive scale
        // falling back to 1.0 (`the_arrival_radius_covers_the_movement_tolerance`).
        // scale 0.1 -> tolerance 0.5: 0.4 away reaches point 1 and advances to point 2.
        let mut h = two_points(0.0);
        h.run_current_path_at(Vec3::new(0.0, 0.0, 0.0), 0.1, false, 0);
        let s = h.run_current_path_at(Vec3::new(9.6, 0.0, 0.0), 0.1, false, 100);
        assert!(matches!(s, PathStep::Move { target, .. } if target == Vec3::new(20.0, 0.0, 0.0)));
        // 0.6 away does not reach point 1 with tolerance 0.5.
        let mut h = two_points(0.0);
        h.run_current_path_at(Vec3::new(0.0, 0.0, 0.0), 0.1, false, 0);
        let s = h.run_current_path_at(Vec3::new(9.4, 0.0, 0.0), 0.1, false, 100);
        assert!(matches!(s, PathStep::Move { target, .. } if target == Vec3::new(10.0, 0.0, 0.0)));
        // scale 0.4 -> tolerance stays max(0.5, 0.4) = 0.5.
        let mut h = two_points(0.0);
        h.run_current_path_at(Vec3::new(0.0, 0.0, 0.0), 0.4, false, 0);
        let s = h.run_current_path_at(Vec3::new(9.6, 0.0, 0.0), 0.4, false, 100);
        assert!(matches!(s, PathStep::Move { target, .. } if target == Vec3::new(20.0, 0.0, 0.0)));
        // scale > 0.5 uses the template scale.
        let mut h = two_points(0.0);
        h.run_current_path_at(Vec3::new(0.0, 0.0, 0.0), 2.0, false, 0);
        let s = h.run_current_path_at(Vec3::new(8.5, 0.0, 0.0), 2.0, false, 100);
        assert!(matches!(s, PathStep::Move { target, .. } if target == Vec3::new(20.0, 0.0, 0.0)));
    }

    #[test]
    fn speed_scale_resolves_stance_speeds_and_actor_flags() {
        let stance = PathStanceSpeeds {
            slow: 0.9,
            walk: 1.8,
            run: 2.3,
            sprint: 3.5,
            max_speed: 3.0,
        };
        assert_eq!(resolve_authored_path_speed(0.3, Some(stance)), 0.9);
        assert_eq!(resolve_authored_path_speed(0.7, Some(stance)), 1.8);
        assert_eq!(resolve_authored_path_speed(1.2, Some(stance)), 2.3);
        // capped by MaxSpeed
        assert_eq!(resolve_authored_path_speed(1.6, Some(stance)), 3.0);
        // invalid values behave like the C#
        assert_eq!(resolve_authored_path_speed(0.0, Some(stance)), 0.0);
        assert_eq!(resolve_authored_path_speed(f32::NAN, Some(stance)), 0.0);
        assert_eq!(resolve_authored_path_speed(-1.0, Some(stance)), 0.0);
        assert_eq!(resolve_authored_path_speed(0.7, None), 0.7);
        assert_eq!(resolve_authored_path_actor_flags(0.4), 5);
        assert_eq!(resolve_authored_path_actor_flags(1.0), 4);
        assert_eq!(resolve_authored_path_actor_flags(0.0), 3);
        assert_eq!(resolve_authored_path_actor_flags(f32::NAN), 3);

        let mut h = AiPathHandler {
            ai_path_points: vec![
                AiPathPoint {
                    position: Vec3::default(),
                    action: AiPathPointAction::SpeedScale,
                    param: "0.7".into(),
                },
                AiPathPoint {
                    position: Vec3::default(),
                    action: AiPathPointAction::ActorFlags,
                    param: "5".into(),
                },
                AiPathPoint {
                    position: Vec3::new(10.0, 0.0, 0.0),
                    action: AiPathPointAction::None,
                    param: String::new(),
                },
            ],
            ..AiPathHandler::default()
        };
        let s = h.run_current_path_with_speeds(Vec3::default(), 1.0, false, 0, Some(stance));
        assert_eq!(
            s,
            PathStep::Move {
                target: Vec3::new(10.0, 0.0, 0.0),
                speed: 1.8,
                actor_flags: 5,
                result: true,
            }
        );
    }

    #[test]
    fn despawn_action_clears_the_route_and_stops() {
        let mut h = AiPathHandler {
            ai_path_points: vec![
                AiPathPoint {
                    position: Vec3::default(),
                    action: AiPathPointAction::Despawn,
                    param: String::new(),
                },
                AiPathPoint {
                    position: Vec3::new(10.0, 0.0, 0.0),
                    action: AiPathPointAction::None,
                    param: String::new(),
                },
            ],
            ..AiPathHandler::default()
        };
        assert_eq!(
            h.run_current_path(Vec3::default(), 1.0, false),
            PathStep::Despawn
        );
        assert!(!h.ai_path_looping);
        assert!(h.ai_path_points_remaining.is_empty());
        assert_eq!(h.target_position, Vec3::default());
        assert!(!h.has_unhandled_path_movement_data());
    }

    #[test]
    fn near_stuck_advances_the_point_after_three_ticks() {
        let mut h = two_points(0.0);
        h.run_current_path_at(Vec3::default(), 1.0, false, 0);
        // 2.5x tolerance: only the 3-tick rule advances it.
        assert!(!h.should_advance_after_near_target_stuck(2.5, 1.0));
        assert!(!h.should_advance_after_near_target_stuck(2.5, 1.0));
        assert!(h.should_advance_after_near_target_stuck(2.5, 1.0));
        // 2x tolerance advances immediately; 3.5x never does.
        h.reset_stuck_tracking();
        assert!(h.should_advance_after_near_target_stuck(2.0, 1.0));
        h.reset_stuck_tracking();
        assert!(!h.should_advance_after_near_target_stuck(3.5, 1.0));
    }

    #[test]
    fn database_route_has_speed_and_flags_pseudo_points() {
        let points = db_path_points(0.7, &[Vec3::new(1.0, 2.0, 3.0), Vec3::new(4.0, 5.0, 6.0)]);
        assert_eq!(points.len(), 4);
        assert_eq!(points[0].action, AiPathPointAction::SpeedScale);
        assert_eq!(points[0].param, "0.7");
        assert_eq!(points[1].action, AiPathPointAction::ActorFlags);
        assert_eq!(points[1].param, "5");
        assert_eq!(points[2].position, Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(points[3].position, Vec3::new(4.0, 5.0, 6.0));

        let m = AiPathsManager::default();
        m.insert_database_path(DbAiPath {
            name: "db_route".into(),
            zone_id: 42,
            speed: 1.0,
            anchor: Some(Vec3::new(100.0, 200.0, 3.0)),
            points: vec![Vec3::new(1.0, 0.0, 0.0)],
        });
        let loaded = m
            .load_database_path_points("db_route", 42)
            .expect("db route");
        assert_eq!(loaded[0].action, AiPathPointAction::SpeedScale);
        assert_eq!(loaded[2].position, Vec3::new(1.0, 0.0, 0.0));
        // zone filter: a different zone does not see it
        assert!(m.load_database_path_points("db_route", 7).is_none());
        assert_eq!(
            m.resolve_command_path_anchor("db_route", 42, Vec3::new(9.0, 9.0, 9.0)),
            Vec3::new(100.0, 200.0, 3.0)
        );
        assert_eq!(
            m.resolve_command_path_anchor("file_route", 42, Vec3::new(9.0, 9.0, 9.0)),
            Vec3::new(9.0, 9.0, 9.0)
        );
    }

    #[test]
    fn virtual_advance_walks_route_without_packets_and_handles_actions() {
        let mut h = AiPathHandler {
            ai_path_points: vec![
                AiPathPoint {
                    position: Vec3::default(),
                    action: AiPathPointAction::Speed,
                    param: "2".into(),
                },
                AiPathPoint {
                    position: Vec3::new(10.0, 0.0, 0.0),
                    action: AiPathPointAction::None,
                    param: String::new(),
                },
                AiPathPoint {
                    position: Vec3::new(10.0, 10.0, 0.0),
                    action: AiPathPointAction::DisableLoop,
                    param: String::new(),
                },
            ],
            ..AiPathHandler::default()
        };
        let ctx = VirtualSpeedContext::default();
        let (res, pos) = h.advance_virtual_path(3000, 128, Vec3::default(), false, None, ctx);
        assert!((pos.x - 6.0).abs() < 0.01, "2 m/s for 3 s: {pos:?}");
        assert!(res.has_work);
        assert!(!res.left_follow_path);
        let (res, pos) = h.advance_virtual_path(7000, 128, pos, false, None, ctx);
        assert!((pos.x - 10.0).abs() < 0.01 && (pos.y - 10.0).abs() < 0.01);
        assert!(!res.has_work);
        assert!(!h.ai_path_looping);

        // ReturnToCommandSet leaves FollowPath; Despawn is reported to the caller.
        let mut return_route = AiPathHandler {
            ai_path_points: vec![AiPathPoint {
                position: Vec3::default(),
                action: AiPathPointAction::ReturnToCommandSet,
                param: String::new(),
            }],
            ..AiPathHandler::default()
        };
        let (res, _) =
            return_route.advance_virtual_path(100, 128, Vec3::default(), false, None, ctx);
        assert!(res.left_follow_path);
        assert!(!res.has_work);

        let mut despawn_route = AiPathHandler {
            ai_path_points: vec![AiPathPoint {
                position: Vec3::default(),
                action: AiPathPointAction::Despawn,
                param: String::new(),
            }],
            ..AiPathHandler::default()
        };
        let (res, _) =
            despawn_route.advance_virtual_path(100, 128, Vec3::default(), false, None, ctx);
        assert!(res.despawn);
        assert!(!despawn_route.ai_path_looping);
        assert!(!despawn_route.has_unhandled_path_movement_data());
    }

    #[test]
    fn a_target_without_progress_is_skipped_after_the_timeout() {
        let mut h = two_points(0.0);
        let s = h.run_current_path_at(Vec3::new(0.0, 0.0, 0.0), 1.0, false, 0);
        assert!(matches!(s, PathStep::Move { target, .. } if target == Vec3::new(10.0, 0.0, 0.0)));
        // Still in front of it just before the timeout.
        let s = h.run_current_path_at(
            Vec3::new(0.0, 0.0, 0.0),
            1.0,
            false,
            TARGET_STALL_TIMEOUT_MS - 1,
        );
        assert!(matches!(s, PathStep::Move { .. }));
        // No progress for the whole timeout: dropped, exactly one `Stalled` report.
        let s = h.run_current_path_at(
            Vec3::new(0.0, 0.0, 0.0),
            1.0,
            false,
            TARGET_STALL_TIMEOUT_MS,
        );
        assert_eq!(
            s,
            PathStep::Stalled {
                target: Vec3::new(10.0, 0.0, 0.0),
                path: "public_farm".into(),
                result: true,
            }
        );
        // The next call moves on to the next point instead of re-targeting the skipped one.
        let s = h.run_current_path_at(Vec3::new(0.0, 0.0, 0.0), 1.0, false, 5_100);
        assert!(matches!(s, PathStep::Move { target, .. } if target == Vec3::new(20.0, 0.0, 0.0)));
    }

    #[test]
    fn re_entering_follow_path_restarts_the_stall_clock() {
        let mut h = two_points(0.0);
        h.run_current_path_at(Vec3::new(0.0, 0.0, 0.0), 1.0, false, 0);
        // A combat interruption lasts longer than the timeout; resuming restarts the clock.
        h.reset_target_progress(Vec3::new(0.0, 0.0, 0.0), false, TARGET_STALL_TIMEOUT_MS + 1);
        let s = h.run_current_path_at(
            Vec3::new(0.0, 0.0, 0.0),
            1.0,
            false,
            TARGET_STALL_TIMEOUT_MS + 2_000,
        );
        assert!(matches!(s, PathStep::Move { .. }));
    }

    #[test]
    fn slow_steady_progress_is_never_skipped() {
        let mut h = two_points(0.0);
        h.run_current_path_at(Vec3::new(0.0, 0.0, 0.0), 1.0, false, 0);
        // 0.05 m per 100 ms (0.5 m/s): ~15 s to the point, far beyond the stall timeout.
        for i in 1..=150 {
            let x = i as f32 * 0.05;
            let s = h.run_current_path_at(Vec3::new(x, 0.0, 0.0), 1.0, false, i * 100);
            assert!(
                matches!(s, PathStep::Move { .. }),
                "skipped while progressing at step {i}"
            );
        }
        let s = h.run_current_path_at(Vec3::new(10.0, 0.0, 0.0), 1.0, false, 15_200);
        assert!(matches!(s, PathStep::Move { target, .. } if target == Vec3::new(20.0, 0.0, 0.0)));
    }

    fn route(points: &[(f32, f32)]) -> Vec<AiPathPoint> {
        points
            .iter()
            .map(|(x, y)| AiPathPoint {
                position: Vec3::new(*x, *y, 0.0),
                action: AiPathPointAction::None,
                param: String::new(),
            })
            .collect()
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!("aaemu_paths_{tag}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn plain_file_wins_over_variants() {
        let dir = TempDir::new("plain");
        std::fs::write(dir.0.join("walk.path"), "|1|2|3|\n|4|5|6|\n").unwrap();
        std::fs::write(dir.0.join("walk@7.path"), "|100|100|0|\n|101|100|0|\n").unwrap();
        let m = AiPathsManager::default();
        m.set_folder(&dir.0);
        let points = m.load_ai_path_points_near("walk", Some(Vec3::new(100.0, 100.0, 0.0)));
        assert_eq!(points[0].position, Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(
            m.resolve_path_file("walk", None),
            Some(dir.0.join("walk.path"))
        );
    }

    #[test]
    fn variants_resolve_to_the_route_nearest_the_npc() {
        let dir = TempDir::new("variants");
        std::fs::write(
            dir.0.join("farm@156.path"),
            "|5000|5000|0|\n|5010|5000|0|\n",
        )
        .unwrap();
        std::fs::write(dir.0.join("farm@142.path"), "|100|100|0|\n|140|100|0|\n").unwrap();
        std::fs::write(dir.0.join("solo@9.path"), "|1|1|0|\n|2|1|0|\n").unwrap();
        let m = AiPathsManager::default();
        m.set_folder(&dir.0);
        // Nearest segment, not just the nearest point: 120,104 is beside the middle of farm@142.
        let near = Some(Vec3::new(120.0, 104.0, 9.0));
        assert_eq!(m.resolve_stem("farm", near).as_deref(), Some("farm@142"));
        let far = Some(Vec3::new(5004.0, 4990.0, 0.0));
        assert_eq!(m.resolve_stem("farm", far).as_deref(), Some("farm@156"));
        assert_eq!(
            m.load_ai_path_points_near("farm", far)[0].position,
            Vec3::new(5000.0, 5000.0, 0.0)
        );
        // Several variants and no position: no guess. A single variant needs no position.
        assert_eq!(m.resolve_stem("farm", None), None);
        assert_eq!(m.resolve_stem("solo", None).as_deref(), Some("solo@9"));
        assert_eq!(m.resolve_stem("nothing", near), None);
        assert!(m.load_ai_path_points_near("nothing", near).is_empty());
    }

    #[test]
    fn inserted_routes_resolve_without_a_folder() {
        let m = AiPathsManager::default();
        m.insert("test_path", route(&[(0.0, 0.0), (1.0, 0.0)]));
        assert_eq!(
            m.resolve_stem("test_path", None).as_deref(),
            Some("test_path")
        );
        assert_eq!(m.resolve_path_file("test_path", None), None);
    }
}
