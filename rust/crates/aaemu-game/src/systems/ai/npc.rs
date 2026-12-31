//! The AI-facing members of `Models/Game/NPChar/Npc` and the `Unit` / `BaseUnit` helpers the
//! behaviors call: `MoveTowards`, `LookTowards`, `StopMovement`, `SetTarget`,
//! `CurrentAggroTarget`, `CurrentGameStance`, `BaseMoveSpeed`, `MoveSpeedMul`,
//! `NpcAi.GetRealMovementSpeed` / `GetRealMovementFlags`, `CanSeeTarget`, `UnitIsVisible`,
//! `CheckMovedPosition` and the buff gates of the movement code.
//!
//! Locking: every function copies what it needs out of an object's data lock and releases it
//! before calling into the world (broadcasts, visibility) or into another object.

use std::collections::HashMap;
use std::sync::Once;

use crate::data::formulas::FormulaKind;
use crate::models::movement::{
    GameStanceType, MoveKind, MoveType, MoveTypeActorFlags, MoveTypeAlertness, MoveTypeFlags,
    UnitMove,
};
use crate::models::transform::PositionAndRotation;
use crate::models::unit::UnitAttribute;
use crate::packets::world::SCUnitMovementsPacket;
use crate::packets::world_objects::SCTargetChangedPacket;
use crate::server::GameServer;
use crate::systems::instances::encounters::hooks as encounter_hooks;
use crate::systems::instances::encounters::registry as encounters;
use crate::systems::npcs::heightmap::ReferenceHeightAi;
use crate::systems::npcs::npc::data::NpcTemplate;
use crate::systems::npcs::npc::packets::SCAggroTargetChangedPacket;
use crate::systems::skills::controllers::{
    add_distance_to_front, add_distance_to_front_between, calculate_angle_from, calculate_distance,
    roll_pitch_yaw_sbytes_movement, skill_constants, ScState, Vec3,
};
use crate::systems::skills::data::BuffTemplate;
use crate::systems::skills::geometry::{self, Target};
use crate::systems::skills::{broadcast, buffs};
use crate::world::{now_ms, NpcRef, WorldObject};

/// `TagsEnum` values the AI checks.
pub mod tags {
    pub const RETURNING: u32 = 148;
    pub const NO_FIGHT: u32 = 345;
    pub const RIGHT: u32 = 1020;
    pub const LEFT: u32 = 1021;
    pub const DESCEND: u32 = 1022;
    pub const BACK: u32 = 1023;
    pub const FISH: u32 = 1025;
}

/// `BuffConstants.NpcReturn`.
pub const BUFF_NPC_RETURN: u32 = 550;

/// `Transform.World.Position` of an object.
pub fn world_pos(server: &GameServer, obj: &WorldObject) -> Vec3 {
    let p = geometry::world_pos(server, &Target::Obj(obj.clone()));
    Vec3::new(p.x, p.y, p.z)
}

/// `Transform.World` of an object (position and rotation).
pub fn world_pos_and_rot(server: &GameServer, obj: &WorldObject) -> PositionAndRotation {
    geometry::world_pos(server, &Target::Obj(obj.clone()))
}

/// `Transform.Local.Position`.
pub fn local_pos(obj: &WorldObject) -> Vec3 {
    let t = obj.transform();
    Vec3::new(t.x, t.y, t.z)
}

/// `MathUtil.CalculateDistance(GameObject, GameObject, includeZ)` (world positions).
pub fn distance_raw(server: &GameServer, a: &WorldObject, b: &WorldObject, include_z: bool) -> f32 {
    calculate_distance(world_pos(server, a), world_pos(server, b), include_z)
}

/// `BaseUnit.GetDistanceTo(target, includeZ)` (model radii subtracted).
pub fn distance_to(server: &GameServer, a: &WorldObject, b: &WorldObject, include_z: bool) -> f32 {
    geometry::distance_to(
        server,
        &Target::Obj(a.clone()),
        &Target::Obj(b.clone()),
        include_z,
    )
}

/// `Unit.ModelSize`.
pub fn model_size(server: &GameServer, obj: &WorldObject) -> f32 {
    geometry::model_size(server, &Target::Obj(obj.clone()))
}

/// `Npc.Template`.
pub fn template<'a>(server: &'a GameServer, npc: &NpcRef) -> Option<&'a NpcTemplate> {
    let id = npc.data().unit.template_id;
    server.game_data.systems.npcs.npc.template(id)
}

pub(crate) fn holds_spawn_position(server: &GameServer, npc: &crate::models::npc::Npc) -> bool {
    server
        .game_data
        .systems
        .npcs
        .npc
        .template(npc.unit.template_id)
        .is_some_and(|t| t.ai_file_id == super::params::AiParamType::HoldPosition as i32)
}

/// Encodes a speed in m/s as the client's `vel.x/y` short.
/// The 3.5 client (`x2game.i64`, `sub_3C3C0B90`) decodes unit `vel` as `short * 60/32767` m/s.
fn packet_velocity(speed: f64) -> f32 {
    if !speed.is_finite() || speed <= 0.0 {
        return 0.0;
    }
    (speed * f64::from(i16::MAX) / 60.0).min(f64::from(i16::MAX)) as f32
}

/// The single source of truth for NPC locomotion animation fields, taken from the 3.5 retail
/// captures (`2022-04-02 ... AAFree_Quest` and `2022-04-04 ... Quest for Human (6)`):
/// `vel` is the actual pace on the client's `short * 60/32767` m/s scale for BOTH walk
/// (`actor.flags=5`, e.g. 950 short = 1.75 m/s, guard 1270 = 2.33 m/s) and run
/// (`actor.flags=4`, e.g. 2935 = 5.37 m/s, 4900 = 8.97 m/s) — median `vel / (dist/dt)` = 549
/// across 28190 consecutive movement samples, i.e. `32767/60`. Walk uses `deltaMovement.y`
/// ~93–95 (up to 113/127 at faster gaits), outer `flags=0`; run uses `deltaMovement.y=127`,
/// outer `flags=MOVING` (+ `IN_COMBAT` in battle). Stand still (`actor.flags=3`) sends no advance.
/// Returns `(vel_short, delta_y, actor_flags, move_type_flags)`.
pub(super) fn step_animation(
    pace_mps: f64,
    actor_flags: u8,
    in_battle: bool,
) -> (f32, i8, u16, MoveTypeFlags) {
    let vel = packet_velocity(pace_mps);
    match actor_flags {
        4 => (
            vel,
            127,
            4,
            if in_battle {
                MoveTypeFlags::MOVING | MoveTypeFlags::IN_COMBAT
            } else {
                MoveTypeFlags::MOVING
            },
        ),
        5 => (vel, 95, 5, MoveTypeFlags::NONE),
        _ => (0.0, 0, actor_flags.into(), MoveTypeFlags::NONE),
    }
}

/// `Unit.MoveSpeedMul` (`CalculateWithBonuses(1000, MoveSpeedMul) / 1000`).
pub fn move_speed_mul(obj: &WorldObject) -> f32 {
    let now = now_ms();
    obj.with_unit(|u| (u.unit().move_speed_mul_raw(now) as f32) / 1000.0)
        .unwrap_or(1.0)
}

/// `NpcAi.GetRealMovementSpeed(baseMoveSpeed)`.
pub fn real_movement_speed(obj: &WorldObject, base_move_speed: f64) -> f64 {
    let now = now_ms();
    // The native limit bounds the complete raw attribute, including its neutral 1000,
    // with the `#385` non-negative physical floor on both flat and percent factors.
    let speed_mul = obj
        .with_unit(|u| u.unit().move_speed_mul_raw(now))
        .unwrap_or(1000.0)
        / 1000.0;
    if (speed_mul - 1.0).abs() > f64::EPSILON {
        base_move_speed * speed_mul
    } else {
        base_move_speed
    }
}

/// `NpcAi.GetRealMovementFlags(moveSpeed)`: 3 = stand still, 5 = walk, 4 = run.
pub fn real_movement_flags(move_speed: f64) -> u8 {
    if move_speed < 0.1 {
        3
    } else if move_speed < 2.0 {
        5
    } else {
        4
    }
}

/// Result of one movement step (`Npc.MoveResult` subset the AI uses).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveOutcome {
    Moving,
    Reached,
    CannotMove,
}

/// Actor-model stance speeds for an authored `SpeedScale` route point.
pub fn path_stance_speeds(
    server: &GameServer,
    npc: &NpcRef,
) -> Option<super::path_handler::PathStanceSpeeds> {
    let (template_id, stance) = {
        let n = npc.data();
        (n.unit.template_id, n.current_game_stance)
    };
    let model_id = server
        .game_data
        .systems
        .npcs
        .npc
        .template(template_id)?
        .model_id;
    let model = server.game_data.systems.ai.ai.actor_model(model_id)?;
    let stance = model.stance(stance)?;
    Some(super::path_handler::PathStanceSpeeds {
        slow: stance.ai_move_speed_slow,
        walk: stance.ai_move_speed_walk,
        run: stance.ai_move_speed_run,
        sprint: stance.ai_move_speed_sprint,
        max_speed: stance.max_speed,
    })
}

/// `AiPathHandler.ResolveMovementSpeed(bool patrol)`: route speed in m/s with the actor's
/// `MoveSpeedMul` applied once. Authored patrol routes never stop because a modifier or model
/// field resolves to zero: fall back to the authored absolute speed, then `BaseMoveSpeed`, then
/// `1 m/s`.
pub fn resolve_route_speed(
    server: &GameServer,
    npc: &NpcRef,
    ai_path_speed: f32,
    patrol: bool,
) -> f32 {
    let obj = WorldObject::from(npc);
    let speed = real_movement_speed(&obj, f64::from(ai_path_speed));
    if !patrol || (speed.is_finite() && speed > 0.0) {
        return speed as f32;
    }
    let s = if ai_path_speed.is_finite() && ai_path_speed > 0.0 {
        ai_path_speed
    } else {
        base_move_speed(server, npc, false)
    };
    if s.is_finite() && s > 0.0 {
        s
    } else {
        1.0
    }
}

/// `Npc.BaseMoveSpeed` (`returning` = the current behavior is `ReturnStateBehavior`).
pub fn base_move_speed(server: &GameServer, npc: &NpcRef, returning: bool) -> f32 {
    movement_speed(
        server,
        npc,
        if returning { Pace::Sprint } else { Pace::Base },
    )
}

pub fn running_move_speed(server: &GameServer, npc: &NpcRef) -> f32 {
    movement_speed(server, npc, Pace::Run)
}

/// The actor stance's walking pace (`ai_move_speed_walk`, capped by `max_speed`), also while
/// the NPC is in battle.
pub fn walking_move_speed(server: &GameServer, npc: &NpcRef) -> f32 {
    movement_speed(server, npc, Pace::Walk)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pace {
    /// Walk, or run while in battle.
    Base,
    Sprint,
    Run,
    Walk,
}

fn movement_speed(server: &GameServer, npc: &NpcRef, pace: Pace) -> f32 {
    let (template_id, stance, running_in_combat) = {
        let n = npc.data();
        (
            n.unit.template_id,
            n.current_game_stance,
            // An NPC answering a call for help can start chasing before exchanging damage.
            // Its movement alertness is already Combat even if the damage timer has expired.
            n.unit.is_in_battle || n.current_alertness == MoveTypeAlertness::COMBAT,
        )
    };
    let Some(model_id) = server
        .game_data
        .systems
        .npcs
        .npc
        .template(template_id)
        .map(|t| t.model_id)
    else {
        return 1.0;
    };
    let Some(model) = server.game_data.systems.ai.ai.actor_model(model_id) else {
        return 1.0;
    };
    let Some(stance) = model.stance(stance) else {
        return 1.0;
    };
    if pace == Pace::Sprint {
        return stance.ai_move_speed_sprint;
    }
    if pace == Pace::Run || (pace == Pace::Base && running_in_combat) {
        return stance.ai_move_speed_run.min(stance.max_speed);
    }
    stance.ai_move_speed_walk.min(stance.max_speed)
}

/// `Npc.CurrentGameStance` setter.
pub fn set_game_stance(npc: &NpcRef, value: GameStanceType) {
    let mut n = npc.data();
    if n.unit.template_id == crate::world::kraken::TEMPLATE {
        n.current_game_stance = if matches!(value, GameStanceType::COMBAT | GameStanceType::CO_SWIM)
        {
            GameStanceType::CO_SWIM
        } else {
            GameStanceType::SWIM
        };
        return;
    }
    if n.current_game_stance == value {
        return;
    }
    if n.can_fly {
        n.current_game_stance = GameStanceType::FLY;
        return;
    }
    if n.unit.is_under_water {
        n.current_game_stance = if value == GameStanceType::COMBAT {
            GameStanceType::CO_SWIM
        } else {
            GameStanceType::SWIM
        };
        return;
    }
    n.current_game_stance = value;
}

/// `Npc.CurrentAlertness = value`.
pub fn set_alertness(npc: &NpcRef, value: crate::models::movement::MoveTypeAlertness) {
    npc.data().current_alertness = value;
}

/// The templates of the buffs on `obj` (`Buffs.HasEffectsMatchingCondition(e => ...)`).
fn has_effect(
    server: &GameServer,
    obj: &WorldObject,
    pred: impl Fn(&BuffTemplate) -> bool,
) -> bool {
    let ids: Vec<u32> =
        obj.with_base_unit(|b| b.buffs().effects.iter().map(|e| e.template.id).collect());
    let data = &server.game_data.systems.skills;
    ids.into_iter()
        .any(|id| data.buff(id).is_some_and(|t| pred(t)))
}

/// `Buffs.HasEffectsMatchingCondition(Stun || Sleep || Root || Knockdown || Fastened)`.
pub fn is_rooted(server: &GameServer, obj: &WorldObject) -> bool {
    let data = &server.game_data.systems.skills;
    let npc = obj.as_npc().is_some();
    obj.with_base_unit(|owner| {
        let nightmare_boss =
            npc && crate::systems::skills::harpoon::is_nightmare_boss(owner.template_id());
        owner.buffs().effects.iter().any(|effect| {
            data.buff(effect.template.id).is_some_and(|template| {
                let own_nightmare_time = nightmare_boss
                    && effect.template.id == crate::systems::skills::harpoon::NIGHTMARE_TIME_ROOT
                    && effect.skill_id == crate::systems::skills::harpoon::NIGHTMARE_TIME
                    && effect.caster_obj_id == obj.obj_id();
                template.stun
                    || template.sleep
                    || template.knockdown
                    || template.fastened
                    || (template.root && !own_nightmare_time)
            })
        })
    })
}

/// `Buffs.HasEffectsMatchingCondition(Stun || Sleep || Silence)`.
pub fn is_silenced(server: &GameServer, obj: &WorldObject) -> bool {
    has_effect(server, obj, |t| t.stun || t.sleep || t.silence)
}

/// `Buffs.HasEffectsMatchingCondition(Stun)`.
pub fn is_stunned(server: &GameServer, obj: &WorldObject) -> bool {
    has_effect(server, obj, |t| t.stun)
}

/// `Buffs.HasEffectsMatchingCondition(Sleep || Silence)`.
pub fn is_asleep_or_silenced(server: &GameServer, obj: &WorldObject) -> bool {
    has_effect(server, obj, |t| t.sleep || t.silence)
}

/// The Shackle tag also groups slows. Only Snare is a movement restriction by itself.
pub fn is_snared(server: &GameServer, obj: &WorldObject) -> bool {
    buffs::check_buffs_by_tag(server, obj, skill_constants::SNARE)
}

/// `(ActiveSkillController?.State ?? Ended) == Running`.
pub fn skill_controller_running(obj: &WorldObject) -> bool {
    crate::systems::skills::controllers::active(obj)
        .is_some_and(|sc| sc.state() == ScState::Running)
}

/// `Unit.CanMove(allowWhileSkillControllerRunning)`: dead units, hard crowd control
/// (Stun / Sleep / Root / Knockdown / Fastened), Shackle tags other than a pure
/// DecreaseMoveSpeed slow, and Snare block movement; an active skill controller blocks unless
/// the caller explicitly admits it (client-driven leaps / dashes).
pub fn can_move(
    server: &GameServer,
    obj: &WorldObject,
    allow_while_skill_controller_running: bool,
) -> bool {
    if is_dead(obj) || is_rooted(server, obj) {
        return false;
    }
    let data = &server.game_data.systems.skills;
    let shackle = data.buffs_by_tag(skill_constants::SHACKLE);
    let shackled = obj.with_base_unit(|b| {
        b.buffs().check_buffs_excluding_tags(
            shackle,
            &[skill_constants::DECREASE_MOVE_SPEED],
            |buff_id| data.buff_tags(buff_id),
        )
    });
    if shackled || is_snared(server, obj) {
        return false;
    }
    if !allow_while_skill_controller_running && skill_controller_running(obj) {
        return false;
    }
    true
}

/// `DisplacedUntil.HasValue && DisplacedUntil.Value > DateTime.UtcNow`.
pub fn is_displaced(obj: &WorldObject) -> bool {
    let now = now_ms();
    obj.with_unit(|u| {
        let s = u.unit().skill_state.displaced_until_ms;
        let d = u.unit().displaced_until_ms;
        s > now || d.is_some_and(|d| d > now)
    })
    .unwrap_or(false)
}

/// `IsDead`.
pub fn is_dead(obj: &WorldObject) -> bool {
    obj.with_unit(|u| u.unit().is_dead()).unwrap_or(false)
}

/// The unit that owns `obj` (`BaseUnit.Owner` link of the client's `CanDetect`): mates and
/// slaves only, 0 when it has no live owner.
fn owner_obj_id(obj: &WorldObject) -> Option<u32> {
    let id = match obj {
        WorldObject::Mate(m) => m.data().owner_obj_id,
        WorldObject::Slave(s) => {
            let d = s.data();
            if d.summoner_obj_id != 0 {
                d.summoner_obj_id
            } else {
                d.owner_obj_id
            }
        }
        _ => 0,
    };
    (id != 0).then_some(id)
}

/// The client's party/raid slot rule of `CanDetect` (`FUN_39308ca0`): the target is one of the
/// observer's team members. Only players are in teams; an NPC observer skips the lookup.
fn same_team(server: &GameServer, observer: &WorldObject, target: &WorldObject) -> bool {
    if observer.as_player().is_none() || target.as_player().is_none() {
        return false;
    }
    let Some(team) = server
        .systems
        .social
        .teams
        .team_by_obj_id(observer.obj_id())
    else {
        return false;
    };
    let target_id = target.obj_id();
    team.members
        .iter()
        .flatten()
        .any(|m| m.character.obj_id == target_id)
}

/// The `FUN_39358ab0` half of the client's party rule is not resolved: it compares the +0x24 /
/// +0x2c fields of the block at unit +0x3c28 (capture-pending), not a faction relation. The
/// server approximates it with the faction relation not being hostile.
fn not_hostile(server: &GameServer, observer: &WorldObject, target: &WorldObject) -> bool {
    let faction = |o: &WorldObject| o.with_unit(|u| u.unit().faction_id).unwrap_or(0);
    crate::systems::social::faction::relation_state_live(server, faction(observer), faction(target))
        != crate::systems::social::faction::relation_state::HOSTILE
}

fn unit_level(obj: &WorldObject) -> u8 {
    obj.with_unit(|u| u.unit().level).unwrap_or(1)
}

/// `UnitAttribute.DetectStealthRangeMul` (`unit attribute 94`), the `+percent` detection range
/// modifier the client reads with `FUN_390B3A80(94, 0)`.
fn detect_stealth_range_mul(obj: &WorldObject) -> f64 {
    obj.with_unit(|u| {
        u.unit()
            .calculate_with_bonuses(0.0, UnitAttribute::DetectStealthRangeMul, now_ms())
    })
    .unwrap_or(0.0)
}

/// The 1.2 client's `ClientUnit::CanDetect(observer, target)` (x2game `FUN_3935a2b0`), the
/// stealth visibility rule the server mirrors for its own decisions:
///
/// 1. the same unit / the observer's owner link is always visible;
/// 2. a party / raid member that is not hostile is always visible (`FUN_39308ca0` +
///    `FUN_39358ab0`);
/// 3. a target with an `buffs.anti_stealth` effect (the client's "cannot hide" byte at +8) is
///    always visible;
/// 4. an observer with a `buffs.detect_stealth` effect sees stealthed units at any distance
///    (server-side use of the column; the client's `CanDetect` does not read it);
/// 5. otherwise the target is visible only inside the detection range: formula 4
///    `DetectStealthRangeFront` when the target is in front of the observer, formula 10
///    `DetectStealthRangeBack` when it is behind, with `source_level` = observer level,
///    `target_level` = target level and `stealth_level` = the highest `ab_level` of the target's
///    `buffs.stealth` effects, scaled by `(100 + DetectStealthRangeMul) / 100`
///    (`DAT_3999cf90` = 0.01).
///
/// Deviation: the client compares the range with the distance between the two colliders; the
/// server uses `BaseUnit.GetDistanceTo` (planar centre distance with both model radii
/// subtracted).
pub fn can_detect(server: &GameServer, observer: &WorldObject, target: &WorldObject) -> bool {
    let (observer_id, target_id) = (observer.obj_id(), target.obj_id());
    if observer_id == target_id {
        return true;
    }
    // The client checks only `observer.Owner == target`; the server also accepts the reverse
    // (the observer is the target's owner), so a stealthed mate / slave is visible to its owner.
    if owner_obj_id(observer) == Some(target_id) || owner_obj_id(target) == Some(observer_id) {
        return true;
    }
    if same_team(server, observer, target) && not_hostile(server, observer, target) {
        return true;
    }
    let state = buffs::stealth_state(server, target);
    if !state.stealthed || state.anti_stealth {
        return true;
    }
    if buffs::has_detect_stealth(server, observer) {
        return true;
    }
    let front = is_front(server, observer, target, 1.0);
    let kind = if front {
        FormulaKind::DetectStealthRangeFront
    } else {
        FormulaKind::DetectStealthRangeBack
    };
    let Some(formula) = server.game_data.formulas.get_formula_by_kind(kind) else {
        stealth_formula_unavailable(kind);
        return true;
    };
    let Some(expression) = formula.expression() else {
        stealth_formula_unavailable(kind);
        return true;
    };
    let mut params = HashMap::new();
    params.insert("source_level", f64::from(unit_level(observer)));
    params.insert("target_level", f64::from(unit_level(target)));
    params.insert("stealth_level", f64::from(state.level));
    let Ok(base) = expression.evaluate(&params) else {
        stealth_formula_unavailable(kind);
        return true;
    };
    let range = (detect_stealth_range_mul(observer) + 100.0) * 0.01 * base;
    let distance = f64::from(distance_to(server, observer, target, false));
    distance < range
}

/// A missing or broken stealth formula must not blind the AI, and a failed evaluation must not
/// log on every tick: both use the visible fallback and report once per process.
fn stealth_formula_unavailable(kind: FormulaKind) {
    static WARNED: Once = Once::new();
    WARNED.call_once(|| {
        tracing::error!(
            "stealth detection: formula {kind:?} is missing or failed to evaluate;              stealthed units stay visible"
        );
    });
}

/// `BaseUnit.CanSeeTarget(target)`: visible and detectable (see [`can_detect`]).
///
/// Deviation from the C#: `CanSeeTarget` tested buff tag 100 (`TagsEnum.Stealth`) with no
/// distance / angle, but the 1.2 client hides a unit from `buffs.stealth` and decides with its
/// `CanDetect` formulas / unit attribute 94, so the server mirrors that (71 stealth buffs; 30
/// lack tag 100, 10 tag-100 buffs are not stealth).
pub fn can_see_target(server: &GameServer, observer: &WorldObject, target: &WorldObject) -> bool {
    let _profile = super::profile::step(super::profile::Step::CanSee);
    target.is_visible() && can_detect(server, observer, target)
}

/// `BaseUnit.UnitIsVisible(unit)`: the unit's region is one of the owner's neighbour regions.
pub fn unit_is_visible(server: &GameServer, owner: &WorldObject, unit: &WorldObject) -> bool {
    let (Some((inst, rx, ry)), unit_region) = (owner.region(), unit.region()) else {
        return false;
    };
    let Some(world) = server.world.world(inst) else {
        return false;
    };
    // `unit.Region?.Id ?? 0` compared with the neighbours' ids: a unit without a region never
    // matches (region ids start at 1 in C# regions? they are x * CellY + y, so (0, 0) is id 0
    // and matches a null region; mirrored by treating "no region" as region (0, 0) of the
    // owner's instance).
    let unit_key = match unit_region {
        Some((ui, ux, uy)) if ui == inst => (ux, uy),
        Some(_) => return false,
        None => (0, 0),
    };
    world.neighbors((rx, ry)).contains(&unit_key)
}

/// `Unit.CheckMovedPosition(oldPosition)`: `WorldManager.AddVisibleObject(this)` (the
/// `OnMovement` event has no subscribers).
pub fn check_moved_position(server: &GameServer, obj: &WorldObject) {
    if let Some(world) = geometry::world_of(server, obj) {
        let changes = world.add_visible_object(obj, &server.view_ctx());
        crate::world::session::handle_zone_changes(server, changes);
    }
}

/// `(uint)(DateTime.UtcNow - DateTime.UtcNow.Date).TotalMilliseconds`.
pub fn ms_of_day() -> u32 {
    now_ms().rem_euclid(86_400_000) as u32
}

fn in_combat_flag(obj: &WorldObject, base: MoveTypeFlags) -> MoveTypeFlags {
    let in_battle = obj.with_unit(|u| u.unit().is_in_battle).unwrap_or(false);
    if in_battle {
        base | MoveTypeFlags::IN_COMBAT
    } else {
        base
    }
}

fn send_move(server: &GameServer, obj: &WorldObject, mt: MoveType) {
    // The 3.5 client feeds its NPC locomotion animation queue from `SCUnitMovements` only
    // (`OnUnitMovements` -> `sub_3C11C3C0`); `SCOneUnitMovement` updates position without it.
    send_movement_packets(server, obj, vec![(obj.obj_id(), mt)]);
}

/// Broadcasts movement entries in `SCUnitMovementsPacket` chunks of at most 350 entries
/// (the client's per-packet cap).
pub fn send_movement_packets(
    server: &GameServer,
    obj: &WorldObject,
    movements: Vec<(u32, MoveType)>,
) {
    for chunk in movements.chunks(SCUnitMovementsPacket::MAX_COUNT_PER_PACKET) {
        broadcast(
            server,
            obj,
            &SCUnitMovementsPacket {
                movements: chunk.to_vec(),
            },
            false,
        );
    }
}

/// What `MoveTowards` needs from the NPC's AI for `WorldManager.GetReferenceHeight(ai, ...)`.
#[derive(Debug, Clone, Copy)]
pub struct MoveAi {
    /// `ai.GetCurrentBehavior() is HoldPositionBehavior or IdleBehavior`.
    pub hold_or_idle: bool,
}

/// `Npc.MoveTowards(other, distance, actorFlags, rangeTolerance)`: one movement step of at most
/// `distance` metres towards `other`, broadcast as `SCUnitMovementsPacket`. Returns true when
/// already within `range_tolerance`.
///
/// `distance` already carries `MoveSpeedMul`: every AI caller takes its pace from
/// [`real_movement_speed`]. The C# multiplied by `MoveSpeedMul` here as well, so a slowed or
/// hasted NPC moved at the square of its modifier (deviation, see PORTING.md).
pub fn move_towards(
    server: &GameServer,
    npc: &NpcRef,
    ai: Option<MoveAi>,
    other: Vec3,
    distance: f32,
    actor_flags: u8,
    range_tolerance: f32,
) -> bool {
    move_towards_core(
        server,
        npc,
        ai,
        other,
        distance,
        actor_flags,
        range_tolerance,
        MoveOptions::default(),
    ) == MoveOutcome::Reached
}

#[derive(Debug, Clone, Copy)]
struct MoveOptions {
    returning: bool,
    limit_combat_wading: bool,
    authored_route: bool,
    publish: bool,
    pace_mps: Option<f64>,
}

impl Default for MoveOptions {
    fn default() -> Self {
        Self {
            returning: false,
            limit_combat_wading: false,
            authored_route: false,
            publish: true,
            pace_mps: None,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn move_towards_with_options(
    server: &GameServer,
    npc: &NpcRef,
    ai: Option<MoveAi>,
    other: Vec3,
    distance: f32,
    actor_flags: u8,
    range_tolerance: f32,
    returning: bool,
    limit_combat_wading: bool,
) -> bool {
    move_towards_core(
        server,
        npc,
        ai,
        other,
        distance,
        actor_flags,
        range_tolerance,
        MoveOptions {
            returning,
            limit_combat_wading,
            ..MoveOptions::default()
        },
    ) == MoveOutcome::Reached
}

/// [`move_towards_with_options`] with an explicit packet/animation pace (m/s, already resolved
/// with `MoveSpeedMul`). Used by movement behaviors whose pace differs from `BaseMoveSpeed`.
#[allow(clippy::too_many_arguments)]
pub(super) fn move_towards_with_pace(
    server: &GameServer,
    npc: &NpcRef,
    ai: Option<MoveAi>,
    other: Vec3,
    distance: f32,
    actor_flags: u8,
    range_tolerance: f32,
    returning: bool,
    limit_combat_wading: bool,
    pace_mps: Option<f64>,
) -> bool {
    move_towards_core(
        server,
        npc,
        ai,
        other,
        distance,
        actor_flags,
        range_tolerance,
        MoveOptions {
            returning,
            limit_combat_wading,
            pace_mps,
            ..MoveOptions::default()
        },
    ) == MoveOutcome::Reached
}

/// `Npc.MovePatrol`: authored-route step that ignores hard crowd control / crowd-control
/// gait gates (only death, displacement and invalid coordinates block it), keeps the authored
/// Z when no floor is available and can suppress the movement packet for intermediate fixed
/// steps / virtual simulation.
#[allow(clippy::too_many_arguments)]
pub fn move_patrol_towards(
    server: &GameServer,
    npc: &NpcRef,
    other: Vec3,
    distance: f32,
    actor_flags: u8,
    range_tolerance: f32,
    publish: bool,
    pace_mps: Option<f64>,
) -> MoveOutcome {
    move_towards_core(
        server,
        npc,
        None,
        other,
        distance,
        actor_flags,
        range_tolerance,
        MoveOptions {
            authored_route: true,
            publish,
            pace_mps,
            ..MoveOptions::default()
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn move_towards_core(
    server: &GameServer,
    npc: &NpcRef,
    ai: Option<MoveAi>,
    other: Vec3,
    distance: f32,
    actor_flags: u8,
    range_tolerance: f32,
    opts: MoveOptions,
) -> MoveOutcome {
    let obj = WorldObject::from(npc);
    if !opts.authored_route && skill_controller_running(&obj) {
        return MoveOutcome::CannotMove;
    }
    if is_displaced(&obj) {
        return MoveOutcome::CannotMove;
    }
    if !distance.is_finite() || distance < 0.01 {
        npc.data()
            .record_walker_step(false, 0.0, distance, now_ms());
        return MoveOutcome::CannotMove;
    }
    if !other.x.is_finite() || !other.y.is_finite() || !other.z.is_finite() {
        return MoveOutcome::CannotMove;
    }
    if is_dead(&obj) {
        return MoveOutcome::CannotMove;
    }
    if !opts.authored_route && (is_rooted(server, &obj) || is_snared(server, &obj)) {
        return MoveOutcome::CannotMove;
    }
    let (pos, zone_id, can_fly, spawner_z, stance, alertness, model_id, template_id) = {
        let n = npc.data();
        let t = n.unit.transform;
        (
            Vec3::new(t.x, t.y, t.z),
            t.zone_id,
            n.can_fly,
            n.spawner_z,
            n.current_game_stance,
            n.current_alertness,
            n.unit.model_id,
            n.unit.template_id,
        )
    };
    let model = server.game_data.systems.ai.ai.actor_model(model_id);
    let underwater = model.is_some_and(|m| m.underwater_creature);
    let is_kraken = template_id == crate::world::kraken::TEMPLATE;
    let other = if is_kraken {
        Vec3::new(other.x, other.y, pos.z)
    } else {
        other
    };
    let include_z_distance = if opts.authored_route {
        can_fly
    } else {
        can_fly || underwater
    };
    let target_dist = calculate_distance(pos, other, include_z_distance);
    if target_dist <= range_tolerance {
        // Arrived: an NPC group follower reads this as "the leader stopped".
        npc.data().last_move_ms = 0;
        return MoveOutcome::Reached;
    }
    let travel_dist = target_dist.min(distance);
    let new = add_distance_to_front_between(travel_dist, target_dist, pos, other);
    let progress = if target_dist > 0.001 {
        (travel_dist / target_dist).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let new = if is_kraken {
        kraken_swim_step(server, &obj, pos, new)
    } else if underwater {
        // Native bUnderwaterCreature uses 3D movement. Keep the authored step height;
        // projecting onto the seabed would move a surface fish away from its angler.
        underwater_step(server, obj.transform().instance_id, model_id, pos, new)
    } else if opts.authored_route {
        if can_fly {
            // Flying patrols keep the authored 3D Z; the Red Dragon also keeps clear of terrain.
            let new = if template_id == crate::systems::npcs::red_dragon::BOSS {
                crate::systems::npcs::red_dragon::keep_above_terrain(server, &obj, new)
            } else {
                new
            };
            new
        } else {
            // Authored ground patrol: use the floor when it is reachable at this step,
            // otherwise interpolate the authored Z instead of rejecting the step.
            let instance_id = obj.transform().instance_id;
            let floor = super::collision::ground_height_probe(
                server,
                instance_id,
                new.x,
                new.y,
                pos.z,
                super::collision::GROUND_PROBE_UP,
                super::collision::GROUND_PROBE_DOWN,
            )
            .flatten();
            let z = match floor {
                Some(g)
                    if g.is_finite()
                        && g <= pos.z + super::collision::GROUND_PROBE_UP
                        && g >= pos.z - walker_max_drop(zone_id) =>
                {
                    g
                }
                _ => pos.z + (other.z - pos.z) * progress,
            };
            Vec3::new(new.x, new.y, z)
        }
    } else if can_fly {
        // Flying NPCs keep the interpolated 3D step: taking their reference height like a
        // walker would snap every step back to the spawner's altitude and discard the climb
        // or descent that `AddDistanceToFrontBetween` just computed.
        new
    } else if template_id == crate::systems::npcs::red_dragon::BOSS {
        let support =
            crate::systems::npcs::red_dragon::supported_height(server, &obj, new.x, new.y, pos.z);
        Vec3::new(new.x, new.y, support.unwrap_or(pos.z))
    } else {
        let mut target_z = reference_height_in(
            server,
            obj.transform().instance_id,
            ai.map(|a| ReferenceHeightAi {
                can_fly,
                hold_or_idle: a.hold_or_idle,
                spawner_z,
                world_z: world_pos(server, &obj).z,
            }),
            new.x,
            new.y,
            new.z,
            zone_id,
        );
        target_z = encounter_hooks::for_zone(zone_id).walker_floor(
            template_id,
            zone_id,
            pos,
            new,
            spawner_z,
            target_z,
        );
        let step = Vec3::new(new.x, new.y, target_z);
        // Drowned Corpse (556) can pursue through deep water; open-world walkers do not wade in.
        const DROWNED_CORPSE: u32 = 556;
        if opts.limit_combat_wading && template_id != DROWNED_CORPSE {
            let transform = obj.transform();
            let limit = (model.map_or(2.0, |m| m.height) * 0.25).clamp(0.35, 0.8);
            if transform.parent_obj_id == 0
                && server
                    .world
                    .world(transform.instance_id)
                    .is_some_and(|world| world.template.xml_world.is_instance == 0)
                && super::physics::water_surface(server, transform.instance_id, step)
                    .is_some_and(|(surface, _)| surface - step.z > limit)
            {
                let (pose, stance, alertness) = {
                    let mut n = npc.data();
                    n.last_move_ms = 0;
                    (n.unit.transform, n.current_game_stance, n.current_alertness)
                };
                send_stop_movement(server, &obj, pose, stance, alertness);
                npc.data()
                    .record_walker_step(false, 0.0, travel_dist, now_ms());
                return MoveOutcome::CannotMove;
            }
        }
        step
    };
    // A vertical-only step retains the previous facing and sends no horizontal advance.
    let horizontal_step = (new.x, new.y) != (pos.x, pos.y);
    let horizontal_step_meters = if horizontal_step {
        (new.x - pos.x).hypot(new.y - pos.y)
    } else {
        0.0
    };
    npc.data()
        .record_walker_step(false, horizontal_step_meters, travel_dist, now_ms());
    let in_battle = obj.with_unit(|u| u.unit().is_in_battle).unwrap_or(false);
    let pace = match opts.pace_mps {
        Some(p) if p.is_finite() && p > 0.0 => p,
        _ => {
            let base = base_move_speed(server, npc, opts.returning);
            real_movement_speed(&obj, f64::from(base))
        }
    };
    let moving_flags = if horizontal_step && horizontal_step_meters >= 0.02 && actor_flags == 3 {
        5
    } else {
        actor_flags
    };
    let (anim_vel, delta_y, af, mt_flags) = if horizontal_step && horizontal_step_meters >= 0.02 {
        step_animation(pace, moving_flags, in_battle)
    } else {
        (0.0, 0, u16::from(actor_flags), MoveTypeFlags::NONE)
    };
    let ((vel_x, vel_y), yaw) = if horizontal_step {
        let angle = calculate_angle_from(pos, new);
        let velocity = add_distance_to_front(
            anim_vel,
            0.0,
            0.0,
            (std::f64::consts::PI / 180.0 * angle) as f32,
        );
        let yaw = std::f32::consts::PI / 180.0 * (angle as f32 - 90.0);
        (velocity, Some(yaw))
    } else {
        ((0.0, 0.0), None)
    };
    let (roll, pitch, yaw) = obj.with_transform(|t| {
        t.set_xyz(new.x, new.y, new.z);
        if let Some(yaw) = yaw {
            t.rot_x = 0.0;
            t.rot_y = 0.0;
            t.rot_z = yaw;
        }
        (t.rot_x, t.rot_y, t.rot_z)
    });
    let (rx, ry, rz) = roll_pitch_yaw_sbytes_movement(roll, pitch, yaw);
    let um = UnitMove {
        x: new.x,
        y: new.y,
        z: new.z,
        vel_x: vel_x as i16,
        vel_y: vel_y as i16,
        rotation_x: rx,
        rotation_y: ry,
        rotation_z: rz,
        actor_flags: MoveTypeActorFlags(af),
        delta_movement: [0, delta_y, 0],
        stance,
        alertness,
        ..UnitMove::default()
    };
    let mut mt = MoveType::new(MoveKind::Unit(um));
    mt.flags = mt_flags;
    mt.time = ms_of_day();
    crate::world::kraken::track_movement(&obj, &mut mt);
    npc.data().last_move_ms = now_ms();
    check_moved_position(server, &obj);
    if opts.publish {
        send_move(server, &obj, mt);
    }
    MoveOutcome::Moving
}

pub(crate) fn kraken_swim_step(
    server: &GameServer,
    obj: &WorldObject,
    current: Vec3,
    next: Vec3,
) -> Vec3 {
    let anchor = server
        .systems
        .npcs
        .spawns
        .npc_spawner_of(obj.obj_id())
        .map_or(current, |spawner| {
            let spawn = spawner.position();
            Vec3::new(spawn.x, spawn.y, spawn.z)
        });
    let instance = obj.transform().instance_id;
    let surface = |point| super::physics::water_surface(server, instance, point).map(|(z, _)| z);
    let z = surface(anchor)
        .zip(surface(Vec3::new(next.x, next.y, anchor.z)))
        .map_or(current.z, |(spawn_surface, current_surface)| {
            crate::world::kraken::swim_height(anchor.z, spawn_surface, current_surface)
        });
    Vec3::new(next.x, next.y, z)
}

/// A 3D living-collider step without the ground projection used by walking NPCs.
fn underwater_step(
    server: &GameServer,
    instance_id: u32,
    model_id: u32,
    from: Vec3,
    to: Vec3,
) -> Vec3 {
    let collider = server
        .game_data
        .systems
        .ai
        .collision
        .living
        .get(&model_id)
        .map(crate::systems::ai::collision::displacement::Collider::from_living)
        .unwrap_or_default();
    let hit = crate::systems::ai::collision::sweep_capsule(
        server,
        instance_id,
        [from.x, from.y, from.z + collider.height],
        [to.x, to.y, to.z + collider.height],
        collider.radius,
        collider.half_height,
        crate::systems::ai::collision::query::mask::SOLID_TERRAIN,
    );
    if let Some(Some(contact)) = hit {
        let distance = calculate_distance(from, to, true);
        if distance > f32::EPSILON {
            return add_distance_to_front_between(
                (contact.dist - 0.1).max(0.0).min(distance),
                distance,
                from,
                to,
            );
        }
        return from;
    }
    to
}

/// `WorldManager.GetReferenceHeight(ai, x, y, z, zoneId)` (terrain / navmesh height, or the
/// spawner height for hold-position / idle / flying NPCs). Without heightmaps (tests,
/// `HeightMapsEnable = false`) the C# `GetHeight` returns 0 and the spawner / own Z is used.
pub fn reference_height(
    server: &GameServer,
    ai: Option<ReferenceHeightAi>,
    x: f32,
    y: f32,
    z: f32,
    zone_id: u32,
) -> f32 {
    match server.systems.npcs.heightmaps.get() {
        Some(h) => h.get_reference_height(ai.as_ref(), x, y, z, zone_id),
        None => match ai {
            None => 0.0,
            Some(a) => a.spawner_z.unwrap_or(a.world_z),
        },
    }
}

/// How far below its current level a walker can find its floor in one step (m): a steep slope or a
/// ledge. The ground probe reaches [`crate::systems::ai::collision::GROUND_PROBE_DOWN`] down, and
/// where the floor a unit stands on is not in the collision world, the only thing it hits is the
/// terrain far below: the halls of the instance dungeons are brushes of the cell's `visareas.dat`
/// (loaded by the collision world since 2026-11-08; the bound stays as a safety net for halls
/// whose file fails to parse), so before that the NPCs of Kroloal Cradle (about
/// 191 m above their world's terrain), Howling Abyss (86 m), Sharpwind Mines (138 m), the Library
/// (77 m) and others fell to that terrain with their first step. A floor deeper than this is not the
/// ground under the walker.
pub const WALKER_MAX_DROP: f32 = 12.0;

pub(crate) use crate::systems::instances::encounters::sharpwind::in_stonebrother_arena;

/// The raised passages have another walkable floor only a few meters underneath.
pub(crate) fn walker_max_drop(zone_id: u32) -> f32 {
    encounters::raised_floor_drop(zone_id).unwrap_or(WALKER_MAX_DROP)
}

/// How far (m) past a missing floor [`step_leaves_ledge`] looks for the walker's floor going on.
pub const LEDGE_GAP_REACH: f32 = 1.5;

/// How far (m) above or below the walker the floor past a gap may lie.
const LEDGE_GAP_LEVEL: f32 = 1.0;

/// Whether a walker at level `world_z` stepping in direction `dir` (a horizontal unit vector)
/// would step off a ledge at `at`: the collision floor there lies deeper below it than
/// [`walker_max_drop`], and its floor does not go on at its level within [`LEDGE_GAP_REACH`]
/// beyond. [`reference_height_in`] keeps such a walker at its level (or takes a navigation
/// height), so a chaser following its victim over the edge walked through the air. `false`
/// without the collision service or without any floor.
///
/// A narrow gap is not a ledge: Calleil's north gate (Greater Howling Abyss, gate 6360 at
/// (329.5, 523.9)) has a strip about a metre wide with no collision floor along the gate line,
/// which the players and the waypoint graph cross. Calleil stopped there and gave up a victim
/// standing in the corridor behind it.
pub fn step_leaves_ledge(
    server: &GameServer,
    instance_id: u32,
    zone_id: u32,
    world_z: f32,
    at: (f32, f32),
    dir: (f32, f32),
) -> bool {
    use crate::systems::ai::collision::{ground_height_probe, GROUND_PROBE_DOWN, GROUND_PROBE_UP};
    let drop = walker_max_drop(zone_id);
    let floor = |x: f32, y: f32| {
        ground_height_probe(
            server,
            instance_id,
            x,
            y,
            world_z,
            GROUND_PROBE_UP,
            GROUND_PROBE_DOWN,
        )
    };
    if !matches!(floor(at.0, at.1), Some(Some(g)) if g < world_z - drop) {
        return false;
    }
    let mut reach = 0.5;
    while reach <= LEDGE_GAP_REACH {
        let (x, y) = (at.0 + dir.0 * reach, at.1 + dir.1 * reach);
        if matches!(floor(x, y), Some(Some(g)) if (g - world_z).abs() <= LEDGE_GAP_LEVEL) {
            return false;
        }
        reach += 0.5;
    }
    true
}

/// [`reference_height`] with the zone's ground: an NPC that walks (not flying, not holding /
/// idling at its spawner) stands on the physics ground (static geometry + terrain, the
/// collision service) under its position, like the zone's NPC living entities; the C#
/// reference height without the service.
///
/// A walker is never resolved above its current level plus the collision service's step-up
/// allowance ([`crate::systems::ai::collision::GROUND_PROBE_UP`], 2 m): a cave's heightmap
/// column is the surface above its roof, so accepting that (or the spawner Z) would teleport
/// the walker out of the cave. With no reachable floor the current level is kept.
#[allow(clippy::too_many_arguments)]
pub fn reference_height_in(
    server: &GameServer,
    instance_id: u32,
    ai: Option<ReferenceHeightAi>,
    x: f32,
    y: f32,
    z: f32,
    zone_id: u32,
) -> f32 {
    let Some(a) = ai else {
        return reference_height(server, None, x, y, z, zone_id);
    };
    if a.can_fly || a.hold_or_idle {
        return reference_height(server, Some(a), x, y, z, zone_id);
    }
    let step_limit = a.world_z + crate::systems::ai::collision::GROUND_PROBE_UP;
    let drop_limit = a.world_z - walker_max_drop(zone_id);
    // Prefer the actual collision floor below / within the step range: the probe starts at
    // the current level + 2 m, so a hit is always reachable, and a hit at Z = 0 is a valid
    // surface. A missed probe is not a floor; its terrain fallback (in a cave the surface
    // above the walker) is only usable through the heightmap query below.
    if let Some(Some(g)) = crate::systems::ai::collision::ground_height_probe(
        server,
        instance_id,
        x,
        y,
        a.world_z,
        crate::systems::ai::collision::GROUND_PROBE_UP,
        crate::systems::ai::collision::GROUND_PROBE_DOWN,
    ) {
        if g <= step_limit && g >= drop_limit {
            return g;
        }
    }
    // Terrain / navigation fallback (heightmap or navmesh): only a known, reachable floor
    // (0 = unknown, as in `GetHeight`).
    let terrain = crate::systems::npcs::heightmap::get_height(server, zone_id, x, y, z);
    if terrain != 0.0 && terrain <= step_limit && terrain >= drop_limit {
        return terrain;
    }
    // No reachable floor: keep the walker at its current level instead of the spawner Z.
    a.world_z
}

/// `Npc.LookTowards(other, flags)`.
pub fn look_towards(server: &GameServer, npc: &NpcRef, other: Vec3, flags: u8) {
    let obj = WorldObject::from(npc);
    let (pos, alertness, velocity, stance) = {
        let n = npc.data();
        let t = n.unit.transform;
        let (velocity, stance) = if n.unit.template_id == crate::world::kraken::TEMPLATE {
            (n.kraken_velocity, n.current_game_stance)
        } else {
            ([0; 2], GameStanceType(0))
        };
        (
            Vec3::new(t.x, t.y, t.z),
            n.current_alertness,
            velocity,
            stance,
        )
    };
    let angle = calculate_angle_from(pos, other);
    let yaw = std::f32::consts::PI / 180.0 * (angle as f32 - 90.0);
    obj.with_transform(|t| {
        t.rot_x = 0.0;
        t.rot_y = 0.0;
        t.rot_z = yaw;
    });
    let (rx, ry, rz) = roll_pitch_yaw_sbytes_movement(0.0, 0.0, yaw);
    let um = UnitMove {
        x: pos.x,
        y: pos.y,
        z: pos.z,
        vel_x: velocity[0],
        vel_y: velocity[1],
        rotation_x: rx,
        rotation_y: ry,
        rotation_z: rz,
        actor_flags: MoveTypeActorFlags(u16::from(flags)),
        delta_movement: [0, if velocity != [0; 2] { 127 } else { 0 }, 0],
        stance,
        alertness,
        ..UnitMove::default()
    };
    let mut mt = MoveType::new(MoveKind::Unit(um));
    mt.flags = in_combat_flag(&obj, MoveTypeFlags::MOVING);
    mt.time = ms_of_day();
    send_move(server, &obj, mt);
}

const GROUND_LAYER_TOLERANCE: f32 = 4.0;

/// `Npc.StopMovement()`.
pub fn stop_movement(server: &GameServer, npc: &NpcRef) {
    let obj = WorldObject::from(npc);
    let is_fish = crate::systems::economy::fishing::owned_sport_fish_owner(server, npc).is_some();
    let (mut t, stance, alertness, can_ground, template_id, holds_spawn) = {
        let mut n = npc.data();
        n.last_move_ms = 0;
        if let Some(movement) =
            crate::world::rift_cloud::stationary_packet(&n, npc.obj_id, now_ms())
        {
            drop(n);
            broadcast(server, &obj, &movement, false);
            return;
        }
        let can_ground = !is_fish
            && !n.can_fly
            && n.unit.template_id != crate::world::kraken::TEMPLATE
            && n.unit.transform.parent_obj_id == 0
            && !server
                .game_data
                .systems
                .ai
                .ai
                .actor_model(n.unit.model_id)
                .is_some_and(|model| model.underwater_creature);
        (
            n.unit.transform,
            n.current_game_stance,
            n.current_alertness,
            can_ground,
            n.unit.template_id,
            holds_spawn_position(server, &n),
        )
    };
    if can_ground
        && !buffs::check_buffs_by_tag(server, &obj, tags::FISH)
        && !skill_controller_running(&obj)
        && !is_displaced(&obj)
    {
        if let Some(z) = stationary_ground_height(server, &obj, t, template_id, holds_spawn) {
            let mut data = npc.data();
            let current = &mut data.unit.transform;
            // A GM move, attachment or transfer may have changed the probe's reference.
            if *current == t {
                current.set_height(z);
            }
            t = *current;
        }
    }
    send_stop_movement(server, &obj, t, stance, alertness);
}

/// `Npc.TeleportToHome(position)`: unconditional teleport home that ignores walls and CC.
pub fn teleport_to_home(server: &GameServer, npc: &NpcRef, position: Vec3) {
    stop_movement(server, npc);
    {
        let mut n = npc.data();
        n.reset_walker_progress();
        n.unit.transform.set_xyz(position.x, position.y, position.z);
    }
    let packet = crate::systems::skills::packets_special::SCTeleportUnitPacket {
        reason: crate::systems::skills::packets_special::TELEPORT_REASON_ETC,
        error_message: 0,
        x: position.x,
        y: position.y,
        z: position.z,
        z2: 0.0,
    };
    broadcast(server, &WorldObject::from(npc), &packet, true);
}

fn send_stop_movement(
    server: &GameServer,
    obj: &WorldObject,
    t: crate::models::transform::Transform,
    stance: GameStanceType,
    alertness: MoveTypeAlertness,
) {
    let (_, _, rz) = roll_pitch_yaw_sbytes_movement(t.rot_x, t.rot_y, t.rot_z);
    let um = UnitMove {
        x: t.x,
        y: t.y,
        z: t.z,
        rotation_z: rz,
        delta_movement: [0, 0, 0],
        stance,
        alertness,
        ..UnitMove::default()
    };
    let mut mt = MoveType::new(MoveKind::Unit(um));
    mt.flags = in_combat_flag(obj, MoveTypeFlags::STOPPING);
    mt.time = ms_of_day();
    crate::world::kraken::track_movement(obj, &mut mt);
    send_move(server, obj, mt);
}

fn stationary_ground_height(
    server: &GameServer,
    obj: &WorldObject,
    t: crate::models::transform::Transform,
    template_id: u32,
    holds_spawn: bool,
) -> Option<f32> {
    if !t.x.is_finite() || !t.y.is_finite() || !t.z.is_finite() {
        return None;
    }
    if template_id == crate::systems::npcs::red_dragon::BOSS {
        return crate::systems::npcs::red_dragon::supported_height(server, obj, t.x, t.y, t.z)
            .filter(|&height| height != t.z);
    }
    let ground = super::collision::ground_height_probe(
        server,
        t.instance_id,
        t.x,
        t.y,
        t.z,
        super::collision::GROUND_PROBE_UP,
        GROUND_LAYER_TOLERANCE,
    )
    .flatten()
    .or_else(|| {
        let world = server.world.world(t.instance_id)?;
        let heightmaps = server.systems.npcs.heightmaps.get()?;
        heightmaps
            .template(world.template.id)?
            .loaded_height(heightmaps.files(), t.x, t.y)
    })?;
    if !ground.is_finite() || ground == t.z || (ground - t.z).abs() > GROUND_LAYER_TOLERANCE {
        return None;
    }
    if holds_spawn
        && server
            .systems
            .npcs
            .spawns
            .npc_spawner_of(obj.obj_id())
            .is_some_and(|spawner| {
                let anchor = spawner.position();
                ground < anchor.z
                    && (t.x - anchor.x).hypot(t.y - anchor.y) <= 0.25
                    && (t.z - anchor.z).abs() <= 0.25
            })
    {
        return None;
    }
    Some(ground)
}

/// `Npc.SetTarget(other)` minus `Ai.AlreadyTargeted` (set by the caller):
/// `CurrentTarget = other` and `SCTargetChangedPacket` to everyone around.
pub fn set_target(server: &GameServer, npc: &NpcRef, other: Option<&WorldObject>) {
    let id = other.map_or(0, WorldObject::obj_id);
    npc.data().unit.current_target = id;
    broadcast(
        server,
        &WorldObject::from(npc),
        &SCTargetChangedPacket {
            obj_id: npc.obj_id,
            target_obj_id: id,
        },
        true,
    );
}

/// `Npc.CurrentAggroTarget = value`: a new non-null target receives
/// `SCAggroTargetChangedPacket` (when it is a player).
pub fn set_current_aggro_target(npc: &NpcRef, value: Option<&WorldObject>) {
    let id = value.map_or(0, WorldObject::obj_id);
    {
        let mut n = npc.data();
        if n.current_aggro_target == id {
            return;
        }
        n.current_aggro_target = id;
    }
    if let Some(p) = value.and_then(WorldObject::as_player) {
        p.send(SCAggroTargetChangedPacket {
            npc_id: npc.obj_id,
            target_id: id,
        });
    }
}

/// `MathUtil.IsFront(obj1, obj2, fovScale)`.
pub fn is_front(server: &GameServer, a: &WorldObject, b: &WorldObject, fov_scale: f64) -> bool {
    if fov_scale >= 2.0 {
        return true;
    }
    if fov_scale <= 0.0 {
        return false;
    }
    let pa = geometry::world_pos(server, &Target::Obj(a.clone()));
    let pb = geometry::world_pos(server, &Target::Obj(b.clone()));
    // CalculateAngleFrom(obj1, obj2) = angle(obj1 -> obj2) - 90 - obj1.Rotation.Z (degrees)
    let angle =
        f64::from(pb.y - pa.y).atan2(f64::from(pb.x - pa.x)) * 180.0 / std::f64::consts::PI % 360.0;
    let deg = clamp_deg_angle(angle - 90.0 - f64::from(pa.rot_z) * 180.0 / std::f64::consts::PI);
    deg >= -90.0 * fov_scale && deg <= 90.0 * fov_scale
}

/// `MathUtil.ClampDegAngle`.
pub fn clamp_deg_angle(mut a: f64) -> f64 {
    while a > 180.0 {
        a -= 360.0;
    }
    while a < -180.0 {
        a += 360.0;
    }
    a
}

/// `Ai.Owner.BroadcastPacket(packet, false)` (an NPC is never its own receiver).
pub fn broadcast_packet(
    c: &super::framework::AiCtx<'_>,
    packet: &dyn crate::net::packet::ServerPacket,
) {
    broadcast(c.server, &c.obj, packet, false);
}

/// `owner.ParentWorld.GetUnit(objId)`.
pub fn world_unit(server: &GameServer, owner: &WorldObject, obj_id: u32) -> Option<WorldObject> {
    geometry::world_of(server, owner)?.unit(obj_id)
}

/// `WorldManager.GetAround<T>(obj, radius, useModelSize)` for every kind (callers filter), with
/// the objects' world positions. The one timed scan path: [`around`] and [`units_around`] both
/// go through it, so every region scan records exactly one [`super::profile::Step::Around`].
fn scan_around(
    server: &GameServer,
    obj: &WorldObject,
    radius: f32,
    use_model_size: bool,
) -> Vec<(WorldObject, PositionAndRotation)> {
    let _profile = super::profile::step(super::profile::Step::Around);
    if let Some(entries) = super::tick_view::around_entries(server, obj, radius, use_model_size) {
        return entries;
    }
    geometry::around_radius_entries(server, &Target::Obj(obj.clone()), radius, use_model_size)
}

/// `WorldManager.GetAround<T>(obj, radius, useModelSize)` for every kind (callers filter).
pub fn around(
    server: &GameServer,
    obj: &WorldObject,
    radius: f32,
    use_model_size: bool,
) -> Vec<WorldObject> {
    scan_around(server, obj, radius, use_model_size)
        .into_iter()
        .map(|(o, _)| o)
        .collect()
}

/// `WorldManager.GetAround<Unit>(obj, radius, useModelSize)` with the units' world positions, so
/// the perception scans do not read every unit's position a second time. Uses the AI tick view
/// during a tick (see [`super::tick_view`]) and live positions outside it.
pub fn units_around(
    server: &GameServer,
    obj: &WorldObject,
    radius: f32,
    use_model_size: bool,
) -> Vec<(WorldObject, PositionAndRotation)> {
    scan_around(server, obj, radius, use_model_size)
        .into_iter()
        .filter(|(o, _)| o.is_unit())
        .collect()
}

/// `MathUtil.IsFront(a, b, fovScale)` with the already known world positions.
pub fn is_front_at(a: &PositionAndRotation, b: &PositionAndRotation, fov_scale: f64) -> bool {
    if fov_scale >= 2.0 {
        return true;
    }
    if fov_scale <= 0.0 {
        return false;
    }
    let angle =
        f64::from(b.y - a.y).atan2(f64::from(b.x - a.x)) * 180.0 / std::f64::consts::PI % 360.0;
    let deg = clamp_deg_angle(angle - 90.0 - f64::from(a.rot_z) * 180.0 / std::f64::consts::PI);
    deg >= -90.0 * fov_scale && deg <= 90.0 * fov_scale
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Arc;

    use aaemu_physics::geometry::primitives::BoxPrim;
    use aaemu_physics::geometry::shapes::stream::{save_phys_geometry, PhysGeomHeader};
    use aaemu_physics::geometry::shapes::BoxGeom;
    use aaemu_physics::math::{Quat, Vec3 as PhysicsVec3};

    use crate::data::GameData;
    use crate::models::npc::Npc;
    use crate::opcodes::sc;
    use crate::systems::ai::collision::objects::{apply_doodads, collision_flags, DoodadInfo};
    use crate::systems::ai::collision::terrain::tests::Plane;
    use crate::systems::ai::data::ActorModel;
    use crate::test_support::{
        spawn_player, test_character, test_server, test_server_with, TestClient,
    };
    use crate::world::Entity;

    #[test]
    fn movement_flags() {
        assert_eq!(real_movement_flags(0.05), 3);
        assert_eq!(real_movement_flags(1.9), 5);
        assert_eq!(real_movement_flags(2.0), 4);
    }

    #[test]
    fn step_animation_matches_retail_35_capture() {
        // Walk: 1.8 m/s -> 983 short (~1.8 m/s on the client's 60/32767 scale).
        let (vel, delta, af, flags) = step_animation(1.8, 5, false);
        assert!((vel - 983.0).abs() < 1.0);
        assert_eq!((delta, af, flags), (95, 5, MoveTypeFlags::NONE));
        // Guard patrol: 2.33 m/s -> 1273 short (2022-04-04 guard capture).
        let (vel, delta, af, flags) = step_animation(2.33, 5, false);
        assert!((vel - 1273.0).abs() < 1.0);
        assert_eq!((delta, af, flags), (95, 5, MoveTypeFlags::NONE));
        // Run: vel tracks actual pace (5.37 m/s -> 2935, 8.97 m/s -> 4900), full forward
        // delta, MOVING (+ IN_COMBAT in battle).
        let (vel, delta, af, flags) = step_animation(5.37, 4, false);
        assert!((vel - packet_velocity(5.37)).abs() < 0.01);
        assert!((vel - 2933.0).abs() < 1.0);
        assert_eq!((delta, af, flags), (127, 4, MoveTypeFlags::MOVING));
        let (vel, _, _, _) = step_animation(8.97, 4, false);
        assert!((vel - 4899.0).abs() < 1.0);
        assert_eq!(
            step_animation(5.37, 4, true),
            (
                packet_velocity(5.37),
                127,
                4,
                MoveTypeFlags::MOVING | MoveTypeFlags::IN_COMBAT
            )
        );
        assert_eq!(
            step_animation(0.0, 3, false),
            (0.0, 0, 3, MoveTypeFlags::NONE)
        );
    }

    /// The enemy and greeting searches use `units_around`, so it must record the `Around` step
    /// like `around` does, exactly once per scan (no double counting).
    #[tokio::test]
    async fn units_around_records_one_around_step() {
        let server = test_server();
        let world = server.world.world(0).expect("world");
        let ctx = server.view_ctx();
        let mut origin = Npc::new(1);
        origin.unit.transform.set_xyz(100.0, 100.0, 100.0);
        origin.unit.transform.zone_id = crate::test_support::TEST_ZONE;
        let origin = Entity::new(0x700, origin);
        world.spawn(&origin, &ctx);
        let origin = WorldObject::from(&origin);
        let mut other = Npc::new(1);
        other.unit.transform.set_xyz(104.0, 100.0, 100.0);
        other.unit.transform.zone_id = crate::test_support::TEST_ZONE;
        let other = Entity::new(0x701, other);
        world.spawn(&other, &ctx);

        let around_step = super::super::profile::Step::Around as usize;
        super::super::profile::force_enabled(true);
        let before = super::super::profile::snapshot();
        let found = super::units_around(&server, &origin, 10.0, false);
        let after = super::super::profile::snapshot();
        assert!(!found.is_empty(), "the other NPC is in range");
        assert_eq!(
            after.step_calls[around_step] - before.step_calls[around_step],
            1,
            "units_around times its region scan once"
        );
        let before = after;
        let _ = super::around(&server, &origin, 10.0, false);
        let after = super::super::profile::snapshot();
        super::super::profile::force_enabled(false);
        assert_eq!(
            after.step_calls[around_step] - before.step_calls[around_step],
            1,
            "around is not double counted"
        );
    }

    #[test]
    fn clamp_angles() {
        assert_eq!(clamp_deg_angle(270.0), -90.0);
        assert_eq!(clamp_deg_angle(-190.0), 170.0);
        assert_eq!(clamp_deg_angle(180.0), 180.0);
    }

    fn water_server() -> GameServer {
        let mut data = GameData::empty();
        for (model, underwater) in [(1373, true), (1374, false)] {
            data.systems.ai.ai.actor_models.insert(
                model,
                Arc::new(ActorModel {
                    id: if underwater { 633 } else { 634 },
                    radius: 0.5,
                    height: 0.5,
                    movement_id: 0,
                    underwater_creature: underwater,
                    ..ActorModel::default()
                }),
            );
            data.systems.skills.model_radii.insert(model, 0.5);
            data.systems.ai.collision.living.insert(
                model,
                crate::systems::ai::collision::data::LivingParams::default(),
            );
        }
        let server = test_server_with(data);
        let shape = BoxGeom::new(&BoxPrim::aligned(
            PhysicsVec3::ZERO,
            PhysicsVec3::splat(1.0),
        ));
        let header = PhysGeomHeader {
            inertia: PhysicsVec3::splat(1.0),
            q: Quat::IDENTITY,
            origin: PhysicsVec3::ZERO,
            volume: 8.0,
            unk52: 1,
            surface_idx: 0,
        };
        let mut blob = Vec::new();
        save_phys_geometry(&header, &shape, &mut blob);
        let files = HashMap::from([(
            "game/objects/test/water_wall.cgf".into(),
            crate::systems::ai::collision::cgf::tests::synthetic_cgf(&blob),
        )]);
        assert!(server
            .systems
            .ai
            .collision
            .test_files
            .set(Arc::new(files))
            .is_ok());
        assert!(server
            .systems
            .ai
            .collision
            .test_terrain
            .set(Arc::new(Plane {
                a: 103.795,
                b: 0.0,
                c: 0.0,
                n: 1024,
            }))
            .is_ok());
        server
    }

    fn water_npc(server: &GameServer, obj_id: u32, model: u32, can_fly: bool) -> NpcRef {
        let mut n = Npc::new(13072);
        n.unit.model_id = model;
        n.unit.scale = 1.0;
        n.unit.hp = 1000;
        n.unit.max_hp = 1000;
        n.unit.transform.set_xyz(500.0, 500.0, 113.7);
        n.spawner_z = Some(113.7);
        n.can_fly = can_fly;
        let npc = Entity::new(obj_id, n);
        server
            .world
            .world(0)
            .unwrap()
            .spawn(&npc, &server.view_ctx());
        npc
    }

    #[tokio::test]
    async fn underwater_move_preserves_height_and_fishing_range_while_walkers_snap() {
        let server = water_server();
        let mut client = TestClient::new(&server, 1, 1);
        let mut character = test_character(1, "Angler", 430.0, 500.0);
        character.unit.transform.z = 113.7;
        let angler = spawn_player(&server, &client, character, 0x100);
        let fish = water_npc(&server, 0x200, 1373, false);
        let walker = water_npc(&server, 0x201, 1374, false);
        let flyer = water_npc(&server, 0x202, 1374, true);
        client.drain();
        for npc in [&fish, &walker, &flyer] {
            move_towards(
                &server,
                npc,
                Some(MoveAi {
                    hold_or_idle: false,
                }),
                Vec3::new(520.0, 500.0, 113.7),
                10.0,
                4,
                1.0,
            );
        }
        let fish_pos = fish.data().unit.transform;
        assert!((fish_pos.x - 510.0).abs() < 0.001);
        assert!((fish_pos.z - 113.7).abs() < 0.001);
        assert!((walker.data().unit.transform.z - 103.795).abs() < 0.001);
        assert!((flyer.data().unit.transform.z - 113.7).abs() < 0.001);
        // The real response skills have an 80 m range. A spurious 10 m seabed drop
        // would put this fish outside it despite the same horizontal movement.
        assert!(
            distance_to(
                &server,
                &WorldObject::from(&fish),
                &WorldObject::from(&angler),
                true
            ) <= 80.0
        );
        assert!(client.drain_ops().contains(&sc::SCUnitMovementsPacket));
    }

    #[tokio::test]
    async fn underwater_move_sweeps_solids_without_projecting_onto_seabed() {
        let server = water_server();
        let fish = water_npc(&server, 0x200, 1373, false);
        let world = crate::systems::ai::collision::phys_world(&server, 0).unwrap();
        let files = crate::systems::ai::collision::files(&server).unwrap();
        let models = crate::systems::ai::collision::model_cache(&server, &files);
        let obstacle = DoodadInfo {
            obj_id: 42,
            model: "cgf://objects/test/water_wall.cgf".into(),
            pos: PhysicsVec3::new(505.0, 500.0, 114.2),
            q: Quat::IDENTITY,
            scale: 1.0,
            flags: collision_flags(false, false, false),
        };
        let mut shapes = HashMap::new();
        assert_eq!(
            apply_doodads(&world, &files, &models, &mut shapes, &[obstacle]),
            (1, 0)
        );
        move_towards(
            &server,
            &fish,
            Some(MoveAi {
                hold_or_idle: false,
            }),
            Vec3::new(520.0, 500.0, 113.7),
            10.0,
            4,
            1.0,
        );
        let position = fish.data().unit.transform;
        assert!(position.x > 500.0 && position.x < 504.0, "{position:?}");
        assert!((position.z - 113.7).abs() < 0.001);
    }

    /// The AI's pace already carries `MoveSpeedMul` (`real_movement_speed`); the step does not
    /// apply it a second time. With the C#'s second multiplication the Cradle squad's Stealth
    /// 4566 (MoveSpeedMul -300) walked its last leg at 0.88 m/s (1.8 x 0.7 x 0.7).
    #[tokio::test]
    async fn a_speed_modifier_scales_an_ai_step_once() {
        use crate::models::unit::{Bonus, BonusTemplate, UnitAttribute, UnitModifierType};
        let server = water_server();
        let fish = water_npc(&server, 0x200, 1373, false);
        let template = BonusTemplate {
            attribute: UnitAttribute::MoveSpeedMul,
            modifier_type: UnitModifierType::Value,
            value: -300,
            linear_level_bonus: 0,
        };
        fish.data().unit.bonuses.add_bonus(
            1,
            Bonus {
                template,
                value: -300,
            },
        );
        let obj = WorldObject::from(&fish);
        let pace = real_movement_speed(&obj, 1.8);
        assert!(
            (pace - 1.26).abs() < 1e-4,
            "the walk under the slow: {pace}"
        );
        move_towards(
            &server,
            &fish,
            Some(MoveAi {
                hold_or_idle: false,
            }),
            Vec3::new(520.0, 500.0, 113.7),
            pace as f32,
            5,
            0.0,
        );
        let x = fish.data().unit.transform.x;
        assert!(
            (x - 501.26).abs() < 1e-3,
            "one second at 1.26 m/s, moved to {x}"
        );
    }
}

#[cfg(test)]
#[path = "npc_height_tests.rs"]
mod npc_height_tests;
