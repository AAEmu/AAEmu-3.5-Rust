//! Buff behaviour: the runtime half of `Units/Buffs` (`AddBuff` with tolerance and duration
//! modifiers, `RemoveBuffs`, `TriggerRemoveOn`, `RemoveEffectsOnDeath`, absorption), `Buff`
//! (`ScheduleEffect` / `UpdateEffect` / `Exit` / `StopEffectTask` / `ConsumeCharge`),
//! `BuffTemplate` (`Apply`, `Start`, `TimeToTimeApply`, `DoAreaTick`, `Dispel`), the dispel
//! tasks (`EffectTaskManager` / `DispelTask`), and `BuffTriggersHandler` / `BuffTrigger` /
//! `DamagedBuffTrigger` with the unit events they listen to.
//!
//! The bookkeeping (`models::buff::Buffs`) queues a `BuffEvent` for every effect that enters,
//! is refreshed in or leaves a unit; [`on_buff_event`] (the installed `UnitHooks`) runs the
//! behaviour the C# runs inline at those points.

use std::sync::Arc;

use crate::data::skills::BuffTemplate as NetBuffTemplate;
use crate::models::buff::{
    effect_state, Buff, BuffEvent, DoodadBuffOrigin, SkillCaster as NetSkillCaster,
};
use crate::models::unit::UnitAttribute;
use crate::server::GameServer;
use crate::world::{now_ms, WorldObject};

use self::lifecycle::{dispel, is_nerta_bomb_drop, schedule_dispel_task};
use self::triggers::{
    fire_breaker_trigger, fire_buff_trigger, subscribe_triggers, unsubscribe_triggers,
};
use super::data::BuffTemplate;
use super::effects::{EffectArgs, EffectSource};
use super::geometry::Target;
use super::state::SkillRun;
use super::types::{
    tags, BuffEventTriggerKind, BuffRemoveOn, CastAction, DamageType, KillReason, SkillCastTarget,
    SkillCaster, SkillObject, SkillTargetRelation,
};
use super::{
    combat, controllers, effects, geometry, regen, relation, skill, state, stats, tasks, types,
};

mod application;
mod combat_effects;
mod form_passives;
mod lifecycle;
mod removal;
mod triggers;

pub use self::application::{
    add_buff, add_buff_by_id, add_buff_by_id_with_charge, apply_template, buff_ab_level,
};
pub use self::combat_effects::{
    absorption_effects, has_detect_stealth, has_stealth, reflection_effects, stealth_state,
    ReflectionBuff, StealthState,
};
pub(super) use self::lifecycle::nerta_bomb_drop_active;
pub use self::lifecycle::{
    buff_created_packet, consume_charge, dispel_task, exit, schedule_effect, start,
};
pub use self::removal::{
    finish_effect_by_skill, remove_all_effects, remove_bad_buffs_from_caster, remove_buff,
    remove_buffs_by_kind, remove_buffs_by_tag, remove_effect_by_skill, remove_effects_except,
    remove_effects_on_death, remove_stealth, take_resurrection_buff, trigger_remove_on,
    trigger_remove_on_keep_stealth,
};
pub(super) use self::removal::{remove_on_attack, remove_on_damage, remove_on_source_death};
pub(crate) use self::triggers::{fire_immortality, immortality_subscribers};
pub use self::triggers::{
    fire_kill_triggers, fire_kill_triggers_on, fire_unit_event, fire_unit_event_with, TriggerSub,
};

/// Salphira's Fire (normal and hard): 3.5 `buffs` has no `remove_on_water` column, but both
/// templates say the burn disappears in water.
pub const SALPHIRA_FIRE: u32 = 2_574;
pub const SALPHIRA_FIRE_HARD: u32 = 15_454;

/// Whether the buff is removed on water contact (`BuffRemoveOn.Water`).
pub fn is_water_dispelled(buff_id: u32) -> bool {
    matches!(buff_id, SALPHIRA_FIRE | SALPHIRA_FIRE_HARD)
}

/// The full template of a buff (`SkillManager.GetBuffTemplate`); buffs created from a phase-2/// The full template of a buff (`SkillManager.GetBuffTemplate`); buffs created from a phase-2
/// subset template that the skills tables lack get a template with the subset's values.
pub fn full_template(server: &GameServer, t: &NetBuffTemplate) -> Arc<BuffTemplate> {
    match server.game_data.systems.skills.buff(t.id) {
        Some(b) => b.clone(),
        None => Arc::new(BuffTemplate {
            id: t.id,
            kind: match t.kind {
                crate::data::skills::BuffKind::Good => 1,
                crate::data::skills::BuffKind::Bad => 2,
                crate::data::skills::BuffKind::Hidden => 3,
                crate::data::skills::BuffKind::Other(k) => k,
            },
            duration: t.duration,
            level_duration: t.level_duration,
            tick: t.tick,
            stack_rule: t.stack_rule,
            max_stack: t.max_stack,
            init_min_charge: t.init_min_charge,
            save_rule_id: t.save_rule_id,
            real_time: t.real_time,
            cooldown_skill_id: t.cooldown_skill_id,
            fix_ability_level_to_one: t.fix_ability_level_to_one,
            remove_on_source_dead: t.remove_on_source_dead,
            init_max_charge: t.init_max_charge,
            max_charge: t.max_charge,
            impossible_targeting: t.impossible_targeting,
            impossible_change_targeting: t.impossible_change_targeting,
            targeting_relation_id: t.targeting_relation_id,
            targeting_use_origin_source: t.targeting_use_origin_source,
            group_id: t.group_id,
            group_rank: t.group_rank,
            ..BuffTemplate::default()
        }),
    }
}

/// The phase-2 bookkeeping template for a full template.
pub fn net_template(server: &GameServer, t: &BuffTemplate) -> NetBuffTemplate {
    if let Some(b) = server.game_data.skills.buff(t.id) {
        return b.clone();
    }
    NetBuffTemplate {
        id: t.id,
        kind: crate::data::skills::BuffKind::from(t.kind),
        duration: t.duration,
        level_duration: t.level_duration,
        tick: t.tick,
        stack_rule: t.stack_rule,
        max_stack: t.max_stack,
        init_min_charge: t.init_min_charge,
        save_rule_id: t.save_rule_id,
        real_time: t.real_time,
        cooldown_skill_id: t.cooldown_skill_id,
        fix_ability_level_to_one: t.fix_ability_level_to_one,
        max_life_time: 0,
        remove_on_source_dead: t.remove_on_source_dead,
        init_max_charge: t.init_max_charge,
        max_charge: t.max_charge,
        impossible_targeting: t.impossible_targeting,
        impossible_change_targeting: t.impossible_change_targeting,
        targeting_relation_id: t.targeting_relation_id,
        targeting_use_origin_source: t.targeting_use_origin_source,
        group_id: t.group_id,
        group_rank: t.group_rank,
    }
}

/// `Buffs.GetImmortalityForDamage(damageType, killReason)`: the live buff that saves the owner
/// from lethal damage, as `(position, one_time)`. A normal (non-one-time) protection wins over
/// any one-time protection that came before it; otherwise the first one-time buff is used.
pub(crate) fn select_immortality(
    server: &GameServer,
    effects: &[Buff],
    damage_type: Option<DamageType>,
    kill_reason: KillReason,
) -> Option<(usize, bool)> {
    let data = &server.game_data.systems.skills;
    let mut first_one_time = None;
    for (pos, b) in effects.iter().enumerate() {
        if !b.in_use || b.is_ended() {
            continue;
        }
        let Some(t) = data.buff(b.template.id) else {
            continue;
        };
        let protects = match damage_type {
            Some(DamageType::Melee) => t.melee_immortality,
            Some(DamageType::Ranged) => t.ranged_immortality,
            Some(DamageType::Magic) => t.spell_immortality,
            Some(DamageType::Siege) => t.siege_immortality,
            _ => kill_reason == KillReason::Fall && t.fall_damage_immortality,
        };
        if !protects {
            continue;
        }
        if !t.one_time_immortality {
            return Some((pos, false));
        }
        first_one_time.get_or_insert(pos);
    }
    first_one_time.map(|pos| (pos, true))
}

/// `Buffs.HasEffectsMatchingCondition(buff => buff.InUse && !buff.IsEnded() &&
/// buff.Template.NoExpPenalty)` (3.5 `Character.ApplyDeathExperiencePenalty`).
pub fn has_no_exp_penalty(server: &GameServer, owner: &WorldObject) -> bool {
    let data = &server.game_data.systems.skills;
    let effect_ids: Vec<u32> = owner.with_base_unit(|b| {
        b.buffs()
            .effects
            .iter()
            .filter(|b| b.in_use && !b.is_ended())
            .map(|b| b.template.id)
            .collect::<Vec<u32>>()
    });
    effect_ids
        .into_iter()
        .any(|id| data.buff(id).is_some_and(|t| t.no_exp_penalty))
}

/// `Buff.CompleteDispel()` for a buff already marked `FINISHED` by an atomic one-time
/// protection claim (`TryBeginDispel`): removes the effect and runs its normal dispel path.
pub fn complete_dispel(server: &GameServer, owner: &WorldObject, index: u32) {
    lifecycle::stop_effect_task(server, owner, index, false);
}

/// `new Buff(owner, caster, skillCaster, template, skill, time)`.
pub fn new_buff(
    server: &GameServer,
    template: &BuffTemplate,
    caster: Option<&WorldObject>,
    skill_caster: &SkillCaster,
    skill: Option<&SkillRun>,
    now: i64,
) -> Buff {
    let caster_info = caster.and_then(|c| {
        // `Caster.Id`: character id, `Npc.Id` = template id, slave / mate db id (read before
        // `with_unit` takes the object lock).
        let db_id = match c {
            WorldObject::Slave(s) => Some(s.data().id),
            WorldObject::Mate(m) => Some(m.data().id),
            _ => None,
        };
        c.with_unit(|u| {
            let id = match c {
                WorldObject::Player(p) => p.character_id,
                WorldObject::Npc(_) => u.unit().template_id,
                _ => db_id.unwrap_or(0),
            };
            (id, u.unit().level)
        })
    });
    let mut b = Buff::new(
        net_template(server, template),
        skill_caster.to_net(),
        caster_info,
        now,
    );
    b.caster_obj_id = caster.map_or(0, WorldObject::obj_id);
    if !template.tick_effects.is_empty() {
        b.doodad_origin = caster
            .and_then(WorldObject::as_doodad)
            .cloned()
            .map(DoodadBuffOrigin);
    }
    if template.aura_slave_buff_id > 0 || template.id == super::harpoon::FADING_NIGHTMARE {
        b.unit_origin = caster.and_then(crate::models::buff::BuffCasterRef::of);
    }
    if let Some(s) = skill {
        b.skill_id = s.template.id;
        b.skill_level = s.level;
        if template.id == crate::systems::economy::fishing::SPORT_FISHING_LINE {
            b.fishing_cast_id = s.fishing_cast_id();
        }
        if template.id == 2_260 && s.id == 15_238 {
            b.skill_target_obj_id = s.state().initial_target;
        }
    }
    if !matches!(skill_caster, SkillCaster::Unit(_)) {
        let mut s = aaemu_commons::PacketStream::new();
        skill_caster.write(&mut s);
        b.skill_caster_bytes = s.into_bytes();
    }
    b
}

/// The full `SkillCaster` of a buff.
pub fn buff_skill_caster(b: &Buff) -> SkillCaster {
    if !b.skill_caster_bytes.is_empty() {
        let mut s = aaemu_commons::PacketStream::from_bytes(b.skill_caster_bytes.clone());
        if let Ok(kind) = s.read_u8() {
            if let Ok(c) = SkillCaster::read(kind, &mut s) {
                return c;
            }
        }
    }
    SkillCaster::from_net(b.skill_caster)
}

/// The `Skill` of a buff (rebuilt from its template id and level).
pub fn buff_skill(server: &GameServer, b: &Buff) -> Option<Arc<SkillRun>> {
    if b.skill_id == 0 {
        return None;
    }
    let t = server.game_data.systems.skills.skill(b.skill_id)?.clone();
    Some(SkillRun::new(t, b.skill_level))
}

pub(crate) fn find_obj(server: &GameServer, obj_id: u32) -> Option<WorldObject> {
    if obj_id == 0 {
        return None;
    }
    server.world.object(obj_id).or_else(|| {
        server
            .world
            .character_by_obj_id(obj_id)
            .map(WorldObject::from)
    })
}

/// The buff with `index` on `owner` (a copy).
pub fn get_buff(owner: &WorldObject, index: u32) -> Option<Buff> {
    owner.with_base_unit(|b| b.buffs().effect_by_index(index).cloned())
}

fn current_buff(owner: &WorldObject, expected: &Buff) -> Option<Buff> {
    get_buff(owner, expected.index).filter(|b| b.same_instance(expected))
}

fn set_buff<R>(owner: &WorldObject, index: u32, f: impl FnOnce(&mut Buff) -> R) -> Option<R> {
    owner.with_base_unit(|b| b.buffs_mut().effect_by_index_mut(index).map(f))
}

/// `SkillTargetingUtil.IsTargetRestricted(targeter, target)` (3.5): the target is another
/// unit whose active `impossible_targeting` buffs restrict `targeter`.
pub fn is_target_restricted(
    server: &GameServer,
    targeter: &WorldObject,
    target: &WorldObject,
) -> bool {
    target.is_unit()
        && !targeter.same(target)
        && restricts_target_selection(server, target, targeter)
}

/// `Buffs.RestrictsTargetSelection(targeter)` (3.5): true when `unit` carries an active
/// `impossible_targeting` buff whose authored relation blocks `targeter` (from the buff's
/// owner, or its caster with `targeting_use_origin_source`). Snapshots the rules first so no
/// object lock is held while relations / teams are read.
pub fn restricts_target_selection(
    server: &GameServer,
    unit: &WorldObject,
    targeter: &WorldObject,
) -> bool {
    let raw: Vec<(u32, bool, u32)> = unit.with_base_unit(|b| {
        b.buffs()
            .effects
            .iter()
            .filter(|e| e.in_use && !e.is_ended() && e.template.impossible_targeting)
            .map(|e| {
                (
                    e.template.targeting_relation_id,
                    e.template.targeting_use_origin_source,
                    e.caster_obj_id,
                )
            })
            .collect::<Vec<_>>()
    });
    for (relation_id, use_origin, caster_obj_id) in raw {
        let Some(relation) = (relation_id <= u32::from(u8::MAX))
            .then(|| SkillTargetRelation::from_raw(i64::from(relation_id)))
            .flatten()
        else {
            continue;
        };
        let subject = if use_origin {
            find_obj(server, caster_obj_id).unwrap_or_else(|| unit.clone())
        } else {
            unit.clone()
        };
        let subject_t = Target::Obj(subject);
        let targeter_t = Target::Obj(targeter.clone());
        let blocked = match relation {
            SkillTargetRelation::Any => true,
            SkillTargetRelation::Party => relation::is_relation_valid(
                server,
                SkillTargetRelation::Party,
                &subject_t,
                &targeter_t,
            ),
            SkillTargetRelation::Friendly
            | SkillTargetRelation::Hostile
            | SkillTargetRelation::Raid
            | SkillTargetRelation::Others => {
                relation::is_relation_valid(server, relation, &subject_t, &targeter_t)
            }
        };
        if blocked {
            return true;
        }
    }
    false
}

/// `Buffs.HoldsCurrentTarget()` (3.5): an active `impossible_change_targeting` buff pins the
/// owner's current target (new targets are refused with `NoTarget`).
pub fn holds_current_target(owner: &WorldObject) -> bool {
    owner.with_base_unit(|b| {
        b.buffs()
            .effects
            .iter()
            .any(|e| e.in_use && !e.is_ended() && e.template.impossible_change_targeting)
    })
}

/// `Buffs.CheckBuffTag(tagId)`.
pub fn check_buff_tag(server: &GameServer, owner: &WorldObject, tag: u32) -> bool {
    let Some(ids) = server.game_data.systems.skills.buffs_by_tag(tag) else {
        return false;
    };
    owner.with_base_unit(|b| {
        b.buffs()
            .effects
            .iter()
            .any(|e| ids.contains(&e.template.id))
    })
}

/// `Buffs.CheckBuffs(SkillManager.GetBuffsByTagId(tag))`.
pub fn check_buffs_by_tag(server: &GameServer, owner: &WorldObject, tag: u32) -> bool {
    let ids = server
        .game_data
        .systems
        .skills
        .buffs_by_tag(tag)
        .unwrap_or(&[]);
    if ids.is_empty() {
        return false;
    }
    owner.with_base_unit(|b| {
        b.buffs()
            .effects
            .iter()
            .any(|e| e.template.id > 0 && ids.contains(&e.template.id))
    })
}

/// `SkillTargetingUtil.HasBuffTag(holder, tagId, caster, fromCaster)`:
/// `fromCaster` restricts the active buff to the one applied by `caster`
/// (`Buffs.CheckBuffs(ids, caster)`: in use, not ended, `Caster` reference-equal); otherwise any
/// active buff with a matching template id counts (`Buffs.CheckBuffs(ids)`).
pub fn has_buff_tag(
    server: &GameServer,
    holder: &WorldObject,
    tag: u32,
    caster: Option<&WorldObject>,
    from_caster: bool,
) -> bool {
    if !from_caster {
        return check_buffs_by_tag(server, holder, tag);
    }
    let Some(caster) = caster else {
        return false;
    };
    let caster_id = caster.obj_id();
    if caster_id == 0 {
        return false;
    }
    let ids = server
        .game_data
        .systems
        .skills
        .buffs_by_tag(tag)
        .unwrap_or(&[]);
    if ids.is_empty() {
        return false;
    }
    holder.with_base_unit(|b| {
        b.buffs().effects.iter().any(|e| {
            e.in_use
                && !e.is_ended()
                && e.template.id > 0
                && ids.contains(&e.template.id)
                && e.caster_obj_id == caster_id
        })
    })
}

/// `TickEffect.MeetsTargetBuffTags(target, caster)`.
pub fn tick_meets_target_buff_tags(
    server: &GameServer,
    tick: &super::data::TickEffect,
    target: &WorldObject,
    caster: Option<&WorldObject>,
) -> bool {
    (tick.target_buff_tag_id == 0
        || has_buff_tag(
            server,
            target,
            tick.target_buff_tag_id,
            caster,
            tick.check_target_tag_src,
        ))
        && (tick.target_no_buff_tag_id == 0
            || !has_buff_tag(
                server,
                target,
                tick.target_no_buff_tag_id,
                caster,
                tick.check_no_target_tag_src,
            ))
}

/// `Buffs.CheckBuffImmune(buffId)`.
pub fn check_buff_immune(server: &GameServer, owner: &WorldObject, buff_id: u32) -> bool {
    let Some(candidate) = server.game_data.systems.skills.buff(buff_id) else {
        return false;
    };
    check_buff_immune_for(server, owner, candidate, None, None)
}

/// `BuffTemplate.CanApplyTo(target, caster, castingSkill)`: required buff id, required buff tags
/// (`tagged_require_buffs`) and immunity (`CheckBuffImmune`).
pub fn can_apply_to(
    server: &GameServer,
    target: &WorldObject,
    template: &BuffTemplate,
    caster: Option<&WorldObject>,
    casting_skill: Option<&SkillRun>,
) -> bool {
    let data = &server.game_data.systems.skills;
    if template.require_buff_id > 0
        && !target.with_base_unit(|b| b.buffs().check_buff(template.require_buff_id))
    {
        return false;
    }
    if let Some(tags) = data.buff_game_data.required_buff_tags_for(template.id) {
        if tags.iter().any(|&tag| !check_buff_tag(server, target, tag)) {
            return false;
        }
    }
    !check_buff_immune_for(server, target, template, caster, casting_skill)
}

/// 3.5 `Buffs.CheckBuffImmune(candidate, caster, castingSkill)`.
pub fn check_buff_immune_for(
    server: &GameServer,
    owner: &WorldObject,
    candidate: &BuffTemplate,
    caster: Option<&WorldObject>,
    casting_skill: Option<&SkillRun>,
) -> bool {
    let data = &server.game_data.systems.skills;
    let candidate_tags = data.buff_tags(candidate.id);
    if candidate_tags.is_empty() {
        return false;
    }
    let effects: Vec<Buff> = owner.with_base_unit(|b| {
        b.buffs()
            .effects
            .iter()
            .filter(|e| e.in_use && !e.is_ended())
            .cloned()
            .collect()
    });
    for effect in effects {
        let Some(immunity) = data.buff(effect.template.id) else {
            continue;
        };
        let Some(immune_tags) = data.buff_game_data.immune_buff_tags_for(immunity.id) else {
            continue;
        };
        let mut blocked = false;
        for &tag in candidate_tags {
            if !immune_tags.contains(&tag) {
                continue;
            }
            // A shared immunity tag permits the granting buff's own refresh or stack. An
            // exclusive tag still gates reapplication, as with internal cooldown buffs.
            if immunity.id == candidate.id
                && can_reapply_to_shared_tag(candidate)
                && data.buffs_by_tag(tag).is_some_and(|ids| ids.len() > 1)
            {
                continue;
            }
            blocked = true;
            break;
        }
        if !blocked {
            continue;
        }
        if immunity.immune_except_creator {
            if let Some(caster) = caster {
                if caster.obj_id() != 0 && caster.obj_id() == effect.caster_obj_id {
                    continue;
                }
            }
        }
        if immunity.immune_except_skill_tag_id != 0 {
            if let Some(skill) = casting_skill {
                if data
                    .skill_tags(skill.id)
                    .contains(&immunity.immune_except_skill_tag_id)
                {
                    continue;
                }
            }
        }
        if immunity.immune_except_creator_relation_check {
            if let Some(caster) = caster {
                let relation_id = immunity.immune_except_creator_relation_id;
                if (1..=u32::from(u8::MAX)).contains(&relation_id) {
                    if let Some(relation) = SkillTargetRelation::from_raw(i64::from(relation_id)) {
                        if relation::is_relation_valid(
                            server,
                            relation,
                            &Target::Obj(caster.clone()),
                            &Target::Obj(owner.clone()),
                        ) {
                            continue;
                        }
                    }
                }
            }
        }
        if effect.in_use && !effect.is_ended() {
            return true;
        }
    }
    false
}

/// `Buffs.CanReapplyToSharedTag`: which stack rules allow re-applying the same buff through a
/// shared immunity tag.
fn can_reapply_to_shared_tag(template: &BuffTemplate) -> bool {
    use crate::data::skills::stack_rule;
    match template.stack_rule {
        stack_rule::REFRESH | stack_rule::CHARGE_REFRESH | stack_rule::EXTEND => true,
        stack_rule::MULTIPLE => template.max_stack > 1,
        _ => false,
    }
}

/// Whether a buff template marks the given damage type as immune.
fn has_immune_flag(t: &BuffTemplate, dt: Option<DamageType>) -> bool {
    match dt {
        Some(DamageType::Melee) => t.melee_immune,
        Some(DamageType::Magic) => t.spell_immune,
        Some(DamageType::Ranged) => t.ranged_immune,
        Some(DamageType::Siege) => t.siege_immune,
        _ => false,
    }
}

/// `Buffs.CheckDamageImmune(damageType)`: full immunity from a flagged buff that has no
/// `immune_damage` threshold (229 real rows). A flagged buff with a positive `immune_damage`
/// only ignores hits up to that amount; see [`damage_immune_threshold`].
pub fn check_damage_immune(
    server: &GameServer,
    owner: &WorldObject,
    dt: Option<DamageType>,
) -> bool {
    let data = &server.game_data.systems.skills;
    let ids: Vec<u32> =
        owner.with_base_unit(|b| b.buffs().effects.iter().map(|e| e.template.id).collect());
    ids.into_iter().any(|id| {
        let Some(t) = data.buff(id) else { return false };
        t.immune_damage <= 0 && has_immune_flag(t, dt)
    })
}

/// The largest `buffs.immune_damage` threshold among the owner's live buffs that flag `dt`.
/// The six threshold buffs (275, 276, 176, 2071, 3615, 4609) ignore only a hit whose final
/// amount is at or below their value, unlike the `immune_damage == 0` full immunity above.
/// The 1.2 client loads the column (`LoadBuffDescs`, dll.c:1579862) and reads it at column
/// `0x42` (dll.c:1580052); their descriptions say "ignore hits of N or less".
pub fn damage_immune_threshold(
    server: &GameServer,
    owner: &WorldObject,
    dt: Option<DamageType>,
) -> Option<i64> {
    let data = &server.game_data.systems.skills;
    let ids: Vec<u32> =
        owner.with_base_unit(|b| b.buffs().effects.iter().map(|e| e.template.id).collect());
    ids.into_iter()
        .filter_map(|id| data.buff(id))
        .filter(|t| t.immune_damage > 0 && has_immune_flag(t, dt))
        .map(|t| i64::from(t.immune_damage))
        .max()
}

// ------------------------------------------------------------------ events

/// `UnitHooks.on_buff_event`: the inline C# behaviour around `_effects` changes.
pub fn on_buff_event(server: &GameServer, owner: &WorldObject, event: &BuffEvent) {
    match event {
        BuffEvent::Started(b) => {
            // An earlier event in the same batch can already have removed this effect.
            if current_buff(owner, b).is_some() {
                on_started(server, owner, b);
                remove_broken_buffs(server, owner, b.caster_obj_id);
            }
        }
        BuffEvent::Refreshed {
            buff,
            previous_caster_obj_id,
        } => {
            if current_buff(owner, buff).is_some() {
                on_refreshed(server, owner, buff, *previous_caster_obj_id);
                remove_broken_buffs(server, owner, buff.caster_obj_id);
            }
        }
        BuffEvent::Removed(b) => on_removed(server, owner, b),
    }
}

/// Reconcile authored breaker tags after an accepted start/refresh, including effects
/// applied by buff timers. Immunity/requirements/tolerance/stack rejection happens before
/// these events. Immediate accepted-state reconciliation is the server compatibility
/// policy. The native loaders establish direction, but the available client/zone dumps
/// do not establish an authoritative consumer's apply-vs-tick timing.
fn remove_broken_buffs(server: &GameServer, owner: &WorldObject, breaker_obj_id: u32) {
    let data = &server.game_data.systems.skills;
    let mut broken: Vec<Buff> = owner.with_base_unit(|u| {
        let effects = &u.buffs().effects;
        effects
            .iter()
            .filter(|b| !b.is_ended())
            .filter(|b| {
                data.buff_breakers.get(&b.template.id).is_some_and(|tags| {
                    effects.iter().any(|other| {
                        other.index != b.index
                            && !other.is_ended()
                            && data
                                .buff_tags(other.template.id)
                                .iter()
                                .any(|t| tags.contains(t))
                    })
                })
            })
            .cloned()
            .collect()
    });
    // Decide from one accepted snapshot. Mutual breakers and duplicate tags must not
    // depend on HashMap order, or on callbacks changing the remaining candidates.
    broken.sort_unstable_by_key(|b| b.index);
    for b in broken {
        // A preceding removal callback may have replaced a later candidate at its index.
        if current_buff(owner, &b).is_none() {
            continue;
        }
        let channel = owner
            .with_unit(|u| u.unit().skill_state.skill_task.clone())
            .flatten()
            .filter(|task| {
                b.caster_obj_id == owner.obj_id()
                    && task.skill.template.id == b.skill_id
                    && (task.skill.template.channeling_buff_id == b.template.id
                        || task.skill.template.toggle_buff_id == b.template.id)
            });
        let breaker = find_obj(server, breaker_obj_id);
        fire_breaker_trigger(server, owner, &b, breaker.as_ref());
        exit(server, owner, b.index, false);
        // A batch may contain an effect whose Started hook has not run yet. Finish its
        // explicit exit now; the stale Started event above must not revive its controller.
        if current_buff(owner, &b).is_some_and(|e| e.state == effect_state::FINISHING) {
            schedule_effect(server, owner, b.index, false);
        }
        // Remove first: stopping a channel can itself remove its channel/toggle buffs.
        // Only cancel the channel that owns this buff, outside all object/controller locks.
        if let Some(task) = channel {
            // A removal callback can start a different cast of the same skill.
            let still_current = owner
                .with_unit(|u| {
                    u.unit()
                        .skill_state
                        .skill_task
                        .as_ref()
                        .is_some_and(|live| Arc::ptr_eq(&live.skill, &task.skill))
                })
                .unwrap_or(false);
            if still_current {
                if let super::state::SkillTaskKind::EndChanneling { channel_doodad } = task.kind {
                    super::skill::stop(server, &task.skill, owner, channel_doodad);
                }
            }
        }
    }
}

fn on_started(server: &GameServer, owner: &WorldObject, b: &Buff) {
    let data = &server.game_data.systems.skills;
    let template = full_template(server, &b.template);
    removal::track_source_death(server, owner, b);
    // Triggers.SubscribeEvents + Events.OnBuffStarted
    subscribe_triggers(server, owner, b);
    fire_buff_trigger(server, owner, b.index, BuffEventTriggerKind::Started);
    // Started effects run synchronously and can dispel/end this CREATED buff, apply a
    // breaker, or replace it at the same explicit index. Preserve trigger order, but do
    // not install modifiers, unmount, interrupt, or start a controller/timer afterwards.
    let Some(b) = resume_started_buff(server, owner, b) else {
        return;
    };
    // Exemption is a transition on applying the grant. The active grant can itself
    // be marked remove_on_exempt, so only other instances receive this event.
    if template.exempt {
        removal::remove_on_exempt(server, owner, &b);
        if resume_started_buff(server, owner, &b).is_none() {
            return;
        }
    }
    if template.id > 0 {
        let skill_mods = data.skill_modifiers_by_owner(template.id).to_vec();
        let buff_mods = data.buff_modifiers_for_buff(template.id).to_vec();
        let combat = data.combat_buffs_for(template.id).to_vec();
        owner.with_unit(|u| {
            let u = u.unit_mut();
            u.skill_modifiers.add_modifiers(&skill_mods);
            u.buff_modifiers.add_modifiers(&buff_mods);
            u.combat_buffs.add_combat_buffs(&combat);
        });
        // A riding character is thrown off its mount (vehicles subsystem).
        if template.stun || template.sleep || template.root {
            if let Some(p) = owner.as_player() {
                crate::systems::vehicles::mates::unmount_riding_character(server, p, false);
            }
        }
        if template.stun || template.silence || template.sleep {
            if resume_started_buff(server, owner, &b).is_none() {
                return;
            }
            super::skill::interrupt_skills(server, owner);
        }
    }
    let Some(b) = resume_started_buff(server, owner, &b) else {
        return;
    };
    // 10.x NpcAggroTable::TauntedBy on buff creation (10x-ONLY; see PORTING.md).
    combat::on_taunt_buff_applied(server, owner, &b);
    // `Buff.ScheduleTimer` only starts a timer when a tick interval is set or the buff
    // expires by duration. A permanent buff with `tick == 0` and `tick_effects` (e.g. 4544
    // taunt "토끼몰이_02") never ticks, but stays active; scheduling it with a `-1` time left
    // removed it immediately and cancelled the taunt.
    let has_tick_timer = template.tick > 0.0
        && (b.duration > 0
            || !template.tick_effects.is_empty()
            || template.tick_mana_cost > 0
            || super::ability_resource::buff_tick_cost(
                template.min_high_ability_resource,
                template.max_high_ability_resource,
            ) > 0);
    if b.duration > 0 || has_tick_timer {
        // SetInUse(true, false) -> ScheduleEffect(false)
        schedule_effect(server, owner, b.index, false);
    } else {
        set_buff(owner, b.index, |e| {
            e.in_use = true;
            e.state = effect_state::ACTING;
        });
        start(server, owner, b.index);
    }
    if let Some(live) = current_buff(owner, &b) {
        form_passives::apply_form_passives(server, owner, &live);
    }
    super::aura::on_buff_started(server, owner, &b);
    let tags = data.buff_tags(template.id);
    if (tags.contains(&tags::NO_FIGHT) || tags.contains(&tags::RETURNING)) && owner.is_unit() {
        combat::clear_all_aggro(server, owner);
        combat::set_in_battle(server, owner, false);
    }
}

/// `Buffs.CancelAllEffectTasks()`: detaches the owner's runtime buff world effects (aura /
/// crowd registrations and the buffs they applied) without removing the buffs themselves.
/// Used by the spawn tick before an effect-queued NPC is deleted (the buff timers then stop
/// resolving the owner) and before a logout-style detach where the buffs must be saved.
pub fn cancel_world_effects(server: &GameServer, owner: &WorldObject) {
    let effects: Vec<Buff> = owner.with_base_unit(|b| b.buffs().effects.clone());
    for b in &effects {
        super::aura::on_buff_removed(server, owner, b);
    }
}

/// Finish an explicit exit deferred while the buff was CREATED. The existing queued
/// CREATED removal path still runs Started triggers before reaching this boundary.
fn resume_started_buff(server: &GameServer, owner: &WorldObject, b: &Buff) -> Option<Buff> {
    let live = current_buff(owner, b)?;
    if live.is_ended() {
        if live.state == effect_state::FINISHING {
            schedule_effect(server, owner, live.index, false);
        }
        return None;
    }
    Some(live)
}

fn on_refreshed(server: &GameServer, owner: &WorldObject, b: &Buff, previous_caster_obj_id: u32) {
    if b.caster_obj_id != previous_caster_obj_id {
        removal::untrack_source_death(server, owner, b, previous_caster_obj_id);
        removal::track_source_death(server, owner, b);
    }
    // SetInUse(true, true) -> UpdateEffect
    let template = full_template(server, &b.template);
    start(server, owner, b.index);
    if !current_buff(owner, b).is_some_and(|live| !live.is_ended()) {
        return;
    }
    // Re-stamp the taunt on refresh (TAUNT-1: the 10x refresh path is unknown); a refresh by a
    // different caster also releases the previous caster's stamp.
    combat::on_taunt_buff_refreshed(server, owner, b, previous_caster_obj_id);
    let now = now_ms();
    let Some(gen) = set_buff(owner, b.index, |e| {
        if e.duration == 0 && !e.permanent {
            e.duration = template.get_duration(e.effective_ab_level());
        }
        e.tick = template.tick;
        if e.tick > 0.0 {
            let time = e.time_left(now);
            e.count = if time > 0.0 {
                ((time / e.tick + 0.5) as i32).max(1)
            } else {
                -1
            };
        }
        e.task_gen = super::state::next_task_gen();
        (e.task_gen, e.tick, e.time_left(now))
    }) else {
        return;
    };
    let (gen, tick, time_left) = gen;
    // GetTimeLeft=-1 denotes a permanent buff, not an immediate expiry. Keep
    // the new generation above to invalidate old tasks; only timed/ticking
    // effects need another task after refresh.
    if tick > 0.0 || time_left >= 0.0 {
        schedule_dispel_task(
            server,
            owner,
            b.index,
            gen,
            if tick > 0.0 { tick } else { time_left },
        );
    }
}

fn remove_modifiers(server: &GameServer, owner: &WorldObject, buff_id: u32) {
    let data = &server.game_data.systems.skills;
    let skill_mods = data.skill_modifiers_by_owner(buff_id).to_vec();
    let buff_mods = data.buff_modifiers_for_buff(buff_id).to_vec();
    let combat = data.combat_buffs_for(buff_id).to_vec();
    owner.with_unit(|u| {
        let u = u.unit_mut();
        u.skill_modifiers.remove_modifiers(&skill_mods);
        u.buff_modifiers.remove_modifiers(&buff_mods);
        u.combat_buffs.remove_combat_buffs(&combat);
    });
}

fn on_removed(server: &GameServer, owner: &WorldObject, b: &Buff) {
    removal::untrack_source_death(server, owner, b, b.caster_obj_id);
    // An aura / crowd source unregisters and strips what it applied before the rest of the
    // removal behaviour runs (AURA-3 / AURA-6 / CROWD-4).
    super::aura::on_buff_removed(server, owner, b);
    let form_passives_removed = form_passives::detach_form_passives(server, owner, b);
    let template = full_template(server, &b.template);
    let caster = find_obj(server, b.caster_obj_id);
    if b.state == effect_state::FINISHED {
        // `Buff.StopEffectTask` -> `Buffs.RemoveEffect(buff)` -> `Template.Dispel(replace)`.
        remove_modifiers(server, owner, template.id);
        if template.gliding {
            trigger_remove_on(server, owner, BuffRemoveOn::Land, 0);
        }
        dispel(server, &template, caster.as_ref(), owner, b, b.exit_replace);
        restore_faction(server, owner, &template);
    } else {
        // Explicit removal fires Dispelled through unsubscribe, never Timeout.
        dispel(server, &template, caster.as_ref(), owner, b, false);
        unsubscribe_triggers(server, owner, b);
        restore_faction(server, owner, &template);
        remove_modifiers(server, owner, template.id);
    }
    if template.taunt {
        // 10x CancelTauntedBy, after Dispelled has run (10x-ONLY; see PORTING.md).
        combat::cancel_taunted_by(server, owner, b.caster_obj_id);
    }
    if is_nerta_bomb_drop(owner, b.template.id) && !nerta_bomb_drop_active(owner) {
        combat::set_invisible(server, owner, false);
    }
    super::stats::refresh_cached_stats(server, owner);
    if form_passives_removed {
        crate::systems::dispatch_buff_events(server, owner);
    }
}

fn restore_faction(server: &GameServer, owner: &WorldObject, template: &BuffTemplate) {
    if template.faction_id == 0 || !owner.is_unit() {
        return;
    }
    if owner.as_npc().is_some() {
        // npc.SetFaction(npc.Template.FactionId): the template faction is the origin faction.
        let origin = owner.with_base_unit(|b| b.faction_id());
        let origin = owner
            .with_unit(|u| u.unit().origin_faction_id)
            .filter(|f| *f != 0)
            .unwrap_or(origin);
        combat::set_faction(server, owner, origin);
    } else {
        // owner.SetFaction(saveFactions[owner.Id]): never filled in the C# (KeyNotFound).
        tracing::error!(
            "Buff {}: saveFactions has no entry for owner {} (KeyNotFoundException in C#)",
            template.id,
            owner.obj_id()
        );
    }
}

/// `BuffTemplate.DoAreaTick`.
pub(crate) fn do_area_tick(
    server: &GameServer,
    template: &Arc<BuffTemplate>,
    caster: Option<&WorldObject>,
    owner: &WorldObject,
    b: &Buff,
) {
    let mut units: Vec<WorldObject> = super::geometry::around_radius(
        server,
        &Target::Obj(owner.clone()),
        template.tick_area_radius,
        false,
    )
    .into_iter()
    .filter(WorldObject::is_unit)
    .collect();
    if template.tick_area_exclude_source && owner.is_unit() {
        units.retain(|u| !u.same(owner));
    } else if owner.is_unit() && !units.iter().any(|u| u.same(owner)) {
        units.push(owner.clone());
    }
    let Some(caster) = caster else {
        tracing::error!(
            "DoAreaTick of buff {} without a caster (NullReferenceException)",
            template.id
        );
        return;
    };
    let units = if template.tick_area_relation_id == super::relation::TICK_AREA_HOLDER_ALLIES {
        super::relation::filter_holder_allies(server, owner, caster, units)
    } else {
        let relation = SkillTargetRelation::from_raw(i64::from(template.tick_area_relation_id))
            .unwrap_or(SkillTargetRelation::Any);
        super::relation::filter_with_relation(server, relation, &Target::Obj(caster.clone()), units)
    };
    let data = &server.game_data.systems.skills;
    let cast = CastAction::Buff {
        buff_id: template.id,
        owner_obj_id: owner.obj_id(),
        index: b.index,
    };
    for tick in &template.tick_effects {
        let eff = data.effect_by_type_id(tick.effect_id);
        for trg in &units {
            if !tick_meets_target_buff_tags(server, tick, trg, Some(caster)) {
                continue;
            }
            let Some((kind, eff)) = eff else {
                tracing::error!(
                    "Tick effect {} of buff {} has no template (NullReferenceException)",
                    tick.effect_id,
                    template.id
                );
                continue;
            };
            let skill_object = SkillObject::None;
            let mut source = EffectSource::from_buff(template.clone());
            source.buff_permanent = b.permanent || (b.duration == 0 && b.count == -1);
            source.range_multiplier = Some(b.range_damage_multiplier);
            source.height_multiplier = Some(b.height_damage_multiplier);
            let args = EffectArgs {
                caster: Some(caster.clone()),
                caster_caster: buff_skill_caster(b),
                target: Target::Obj(trg.clone()),
                target_caster: SkillCastTarget::Unit(trg.obj_id()),
                cast,
                source,
                skill_object: &skill_object,
            };
            effects::apply(server, kind, eff, &args, None);
        }
    }
}

/// `NetSkillCaster` of a unit (`new SkillCasterUnit(objId)`).
pub fn unit_caster(obj_id: u32) -> NetSkillCaster {
    NetSkillCaster { kind: 0, obj_id }
}

/// `UnitAttribute` helper re-export for callers that build bonuses.
pub type Attr = UnitAttribute;

#[cfg(test)]
mod buff_removal_tests;

#[cfg(test)]
mod buff_breaker_tests;

#[cfg(test)]
mod buff_transform_tests;

#[cfg(test)]
mod form_passive_tests;

#[cfg(test)]
mod tolerance_tests;
#[cfg(test)]
mod trigger_35_tests;

#[cfg(test)]
mod group_rank_tests;
#[cfg(test)]
mod immune_tests;
