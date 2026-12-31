use crate::models::buff::Buff;
use crate::server::GameServer;
use crate::systems::instances::encounters::registry as encounters;
use crate::systems::instances::encounters::registry::TriggerCaster;
use crate::world::{now_ms, WorldObject};

use super::super::combat;
use super::super::data::{BuffTriggerTemplate, EffectTemplate};
use super::super::effects;
use super::super::effects::{EffectArgs, EffectSource};
use super::super::geometry::Target;
use super::super::types::{
    BuffEventTriggerKind, CastAction, SkillCastTarget, SkillCaster, SkillObject,
};
use super::{buff_skill, check_buff_tag, find_obj, full_template, get_buff};

// ------------------------------------------------------------------ triggers

/// One subscribed `BuffTrigger` (`BuffTriggersHandler._triggers` entry).
#[derive(Debug, Clone, PartialEq)]
pub struct TriggerSub {
    /// The buff owner whose unit events are listened to, 0 for buff events.
    pub source_obj: u32,
    pub owner_obj: u32,
    pub buff_index: u32,
    /// Internal buff lifetime, since an explicit index can be reused by a callback.
    pub buff_instance_id: u64,
    pub template: BuffTriggerTemplate,
}

/// `BuffTriggersHandler.SubscribeEvents` (3.5 `ChangeSubscription` table).
pub(super) fn subscribe_triggers(server: &GameServer, owner: &WorldObject, b: &Buff) {
    let data = &server.game_data.systems.skills;
    let templates = data.buff_triggers_for(b.template.id);
    if templates.is_empty() {
        return;
    }
    // `BuffTrigger.Execute` only warns and returns when the owner is not a Unit (a doodad hit by
    // an area skill), so such a trigger can never run: do not subscribe it.
    if !owner.is_unit() {
        tracing::trace!(
            "Buff {} on non-unit owner {}: triggers not subscribed",
            b.template.id,
            owner.obj_id()
        );
        return;
    }
    let mut subs = server
        .systems
        .skills
        .triggers
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    use BuffEventTriggerKind as K;
    for t in templates {
        let kind = K::from_raw(i64::from(t.kind));
        let (unit_event, buff_event) = match kind {
            Some(K::Started | K::Dispelled | K::Timeout | K::Any | K::Breaker | K::Immortality) => {
                (false, true)
            }
            Some(
                K::Attack
                | K::Attacked
                | K::Damage
                | K::DamageMelee
                | K::DamageSpell
                | K::DamageRanged
                | K::DamageSiege
                | K::Damaged
                | K::RemoveOnDamage
                | K::DamagedMelee
                | K::DamagedRanged
                | K::DamagedSpell
                | K::DamagedSiege
                | K::DamagedCollision
                | K::Landing
                | K::RemoveOnMove
                | K::ChannelingCancel
                | K::Death
                | K::Kill
                | K::KillAny
                | K::Unmount,
            ) => (true, false),
            // `Time` is scheduled by `RearmTimeTrigger`, not subscribed to an event.
            _ => {
                tracing::trace!("Unimplemented BuffTrigger[\"{:?}\"]", kind);
                continue;
            }
        };
        let _ = buff_event;
        subs.push(TriggerSub {
            source_obj: if unit_event { owner.obj_id() } else { 0 },
            owner_obj: owner.obj_id(),
            buff_index: b.index,
            buff_instance_id: b.instance_id,
            template: t.clone(),
        });
    }
}

/// `BuffTriggersHandler.UnsubscribeEvents` (fires `OnDispelled` first).
pub(super) fn unsubscribe_triggers(server: &GameServer, owner: &WorldObject, b: &Buff) {
    fire_buff_trigger_with(server, owner, b, BuffEventTriggerKind::Dispelled);
    let owner_id = owner.obj_id();
    server
        .systems
        .skills
        .triggers
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|s| {
            !(s.owner_obj == owner_id
                && s.buff_index == b.index
                && s.buff_instance_id == b.instance_id)
        });
}

/// Fires a buff-level event (`Started`, `Timeout`, `Dispelled`) of the buff at `index`.
pub(super) fn fire_buff_trigger(
    server: &GameServer,
    owner: &WorldObject,
    index: u32,
    kind: BuffEventTriggerKind,
) {
    if let Some(b) = get_buff(owner, index) {
        fire_buff_trigger_with(server, owner, &b, kind);
    }
}

fn fire_buff_trigger_with(
    server: &GameServer,
    owner: &WorldObject,
    b: &Buff,
    kind: BuffEventTriggerKind,
) {
    let owner_id = owner.obj_id();
    // `Any` listens to both the timeout and dispelled buff events.
    let any = kind == BuffEventTriggerKind::Timeout || kind == BuffEventTriggerKind::Dispelled;
    let subs: Vec<TriggerSub> = server
        .systems
        .skills
        .triggers
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .filter(|s| {
            s.owner_obj == owner_id
                && s.buff_index == b.index
                && s.buff_instance_id == b.instance_id
                && (s.template.kind == kind as u16
                    || (any && s.template.kind == BuffEventTriggerKind::Any as u16))
        })
        .cloned()
        .collect();
    for s in subs {
        execute_trigger_event(
            server,
            owner,
            b,
            &s,
            TriggerEvent {
                source: None,
                target: None,
                amount: 0,
            },
        );
    }
}

/// Fires the buff-level `OnBroken` event (`BuffEventTriggerKind::Breaker`) with the breaker
/// as the event source and the owner as the event target.
pub(super) fn fire_breaker_trigger(
    server: &GameServer,
    owner: &WorldObject,
    b: &Buff,
    breaker: Option<&WorldObject>,
) {
    let owner_id = owner.obj_id();
    let subs: Vec<TriggerSub> = server
        .systems
        .skills
        .triggers
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .filter(|s| {
            s.owner_obj == owner_id
                && s.buff_index == b.index
                && s.buff_instance_id == b.instance_id
                && s.source_obj == 0
                && s.template.kind == BuffEventTriggerKind::Breaker as u16
        })
        .cloned()
        .collect();
    for s in subs {
        execute_trigger_event(
            server,
            owner,
            b,
            &s,
            TriggerEvent {
                source: breaker,
                target: Some(owner),
                amount: 0,
            },
        );
    }
}

/// Fires a unit event (`OnAttack`, `OnDamage`, `OnDamaged*`, `OnDeath`) of `unit` for every
/// trigger subscribed to it.
pub fn fire_unit_event(server: &GameServer, unit: u32, kind: BuffEventTriggerKind, amount: i32) {
    fire_unit_event_with(server, unit, kind, None, None, amount);
}

/// Like [`fire_unit_event`] with the C# event args: `event_source`/`event_target` feed
/// `BuffTrigger.ResolveAgent` (`source_agent_id` 1/2) and tag checks.
pub fn fire_unit_event_with(
    server: &GameServer,
    unit: u32,
    kind: BuffEventTriggerKind,
    event_source: Option<&WorldObject>,
    event_target: Option<&WorldObject>,
    amount: i32,
) {
    let subs: Vec<TriggerSub> = server
        .systems
        .skills
        .triggers
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .filter(|s| {
            s.source_obj == unit
                && (s.template.kind == kind as u16
                    || (kind == BuffEventTriggerKind::Damaged
                        && s.template.kind == BuffEventTriggerKind::RemoveOnDamage as u16))
        })
        .cloned()
        .collect();
    for s in subs {
        let Some(owner) = find_obj(server, s.owner_obj) else {
            continue;
        };
        let Some(b) = get_buff(&owner, s.buff_index) else {
            continue;
        };
        if b.instance_id != s.buff_instance_id {
            continue;
        }
        execute_trigger_event(
            server,
            &owner,
            &b,
            &s,
            TriggerEvent {
                source: event_source,
                target: event_target,
                amount,
            },
        );
    }
}

/// The trigger subscriptions listening for `OnImmortality` of `b`. Captured before the
/// one-time protection is removed (`Buff.TryBeginDispel` + `CompleteDispel`), as in the C#
/// `survived = protection.Events.OnImmortality` snapshot.
pub(crate) fn immortality_subscribers(
    server: &GameServer,
    owner: &WorldObject,
    b: &Buff,
) -> Vec<TriggerSub> {
    let owner_id = owner.obj_id();
    server
        .systems
        .skills
        .triggers
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .filter(|s| {
            s.owner_obj == owner_id
                && s.buff_index == b.index
                && s.buff_instance_id == b.instance_id
                && s.source_obj == 0
                && s.template.kind == BuffEventTriggerKind::Immortality as u16
        })
        .cloned()
        .collect()
}

/// `BuffTrigger.Fire` for the buff-level `OnImmortality` event: the attacker is the event
/// source, the buff owner the event target and the survived damage the event amount.
pub(crate) fn fire_immortality(
    server: &GameServer,
    owner: &WorldObject,
    b: &Buff,
    attacker: Option<&WorldObject>,
    amount: i32,
    subs: &[TriggerSub],
) {
    for s in subs {
        execute_trigger_event(
            server,
            owner,
            b,
            s,
            TriggerEvent {
                source: attacker,
                target: Some(owner),
                amount,
            },
        );
    }
}

/// `Unit.DoDie` / `Npc.NotifyAggroQuestsOnDeath`: `Events.OnKill` fires both the `Kill` and
/// `KillAny` buff triggers of the killer unit with the killer as event source and the victim as
/// event target. `BuffTrigger.Fire` ignores a kill with a null or self victim.
pub fn fire_kill_triggers(server: &GameServer, killer: &WorldObject, victim: &WorldObject) {
    fire_kill_triggers_on(server, killer, killer, victim);
}

/// `Events.OnKill` delivered to `subscriber` (the killer unit, or an aggro participant character
/// of an NPC victim): the event source is `killer`, the event target `victim`.
pub fn fire_kill_triggers_on(
    server: &GameServer,
    subscriber: &WorldObject,
    killer: &WorldObject,
    victim: &WorldObject,
) {
    if !killer.is_unit() || killer.same(victim) {
        return;
    }
    for kind in [BuffEventTriggerKind::Kill, BuffEventTriggerKind::KillAny] {
        fire_unit_event_with(
            server,
            subscriber.obj_id(),
            kind,
            Some(killer),
            Some(victim),
            0,
        );
    }
}

/// The event arguments of one `BuffTrigger.Fire` call (`eventSource`, `eventTarget`, `damage`).
struct TriggerEvent<'a> {
    source: Option<&'a WorldObject>,
    target: Option<&'a WorldObject>,
    amount: i32,
}

/// `BuffTrigger.RearmTimeTriggers` / `RearmTimeTrigger`: (re)schedule every `Time` trigger of
/// the buff at `DelayTime` (negative continues from the buff duration). A refresh increments
/// the buff's time-trigger generation so stale scheduled tasks do nothing.
pub(super) fn rearm_time_triggers(server: &GameServer, owner: &WorldObject, index: u32) {
    let Some(b) = get_buff(owner, index) else {
        return;
    };
    if !b.in_use || b.is_ended() {
        return;
    }
    let templates: Vec<BuffTriggerTemplate> = server
        .game_data
        .systems
        .skills
        .buff_triggers_for(b.template.id)
        .iter()
        .filter(|t| t.kind == BuffEventTriggerKind::Time as u16)
        .cloned()
        .collect();
    if templates.is_empty() {
        return;
    }
    let Some(gen) = super::set_buff(owner, index, |e| {
        e.trigger_time_gen = e.trigger_time_gen.wrapping_add(1);
        e.trigger_time_gen
    }) else {
        return;
    };
    let now = now_ms();
    for template in templates {
        let offset = if template.delay_time < 0 {
            (i64::from(b.duration) + i64::from(template.delay_time)).max(0)
        } else {
            i64::from(template.delay_time)
        };
        let delay_ms = (b.start_time_ms.saturating_add(offset) - now).max(0);
        let owner = owner.clone();
        let sub = TriggerSub {
            source_obj: 0,
            owner_obj: owner.obj_id(),
            buff_index: index,
            buff_instance_id: b.instance_id,
            template,
        };
        super::super::tasks::schedule(server, delay_ms, move |srv| {
            let Some(live) = get_buff(&owner, index) else {
                return;
            };
            if live.instance_id != sub.buff_instance_id
                || live.trigger_time_gen != gen
                || !live.in_use
                || live.is_ended()
            {
                return;
            }
            execute_trigger_event_with_delay(
                srv.as_ref(),
                &owner,
                &live,
                &sub,
                TriggerEvent {
                    source: None,
                    target: None,
                    amount: 0,
                },
                Some(0),
            );
        });
    }
}

/// `BuffTrigger.Fire` / `Apply` (3.5 generic buff trigger; the old 1.2 trigger subclasses are
/// not used by the 3.5 handler).
fn execute_trigger_event(
    server: &GameServer,
    owner: &WorldObject,
    b: &Buff,
    s: &TriggerSub,
    event: TriggerEvent<'_>,
) {
    execute_trigger_event_with_delay(server, owner, b, s, event, None);
}

fn execute_trigger_event_with_delay(
    server: &GameServer,
    owner: &WorldObject,
    b: &Buff,
    s: &TriggerSub,
    event: TriggerEvent<'_>,
    delay_override: Option<i64>,
) {
    if !owner.is_unit() {
        tracing::warn!(
            "Owner is not a Unit (buff {}, owner obj {})",
            b.template.id,
            owner.obj_id()
        );
        return;
    }
    let data = &server.game_data.systems.skills;
    let Some(effect) = data.effect(s.template.effect.0, s.template.effect.1) else {
        return;
    };
    let t = &s.template;
    if let EffectTemplate::Special(special) = effect {
        // The completed Grimghast site creates the trebuchet at its own position.
        // Its last delivery buffs still apply and their legacy summon casts are skipped.
        if t.kind == BuffEventTriggerKind::Started as u16
            && special.special_effect_type_id == 33
            && matches!(
                (b.template.id, special.value1),
                (4971, 20976) | (4974, 21317)
            )
        {
            return;
        }
    }
    let caster = find_obj(server, b.caster_obj_id);
    let caster_source = encounters::trigger_source_is_caster(
        b.template.id,
        || {
            caster
                .as_ref()
                .and_then(WorldObject::as_doodad)
                .map(|doodad| doodad.data().template_id)
        },
        || {
            caster
                .as_ref()
                .and_then(WorldObject::as_npc)
                .map(|npc| npc.data().unit.template_id)
        },
    );
    // The floor spear's Injured trigger is authored with the victim as its
    // source. Use the trap that applied it so self-attack rules do not stop
    // the environmental damage.
    let floor_spear = caster_source == Some(TriggerCaster::FloorSpear);
    // The tombstone marks its victim, but Lady Velarre casts the follow-up
    // skill that owns the hostile souls.
    let velarre_tombstone = caster_source == Some(TriggerCaster::VelarreTombstone);
    // `BuffTrigger.ResolveAgent`: 0 owner, 1 event source (else caster), 2 event target
    // (else owner), 3 original caster.
    let resolve = |agent: u32| -> Option<WorldObject> {
        match agent {
            0 => Some(owner.clone()),
            1 => event.source.cloned().or_else(|| caster.clone()),
            2 => event.target.cloned().or_else(|| Some(owner.clone())),
            3 => caster.clone(),
            _ => None,
        }
    };
    let source = if t.use_original_source || floor_spear || velarre_tombstone {
        caster.clone()
    } else {
        resolve(t.source_agent_id)
    };
    let target = if t.effect_on_source {
        source.clone()
    } else {
        resolve(t.target_agent_id)
    };
    let (Some(source), Some(target)) = (source, target) else {
        return;
    };
    let matches_tags = |unit: &WorldObject, required: u32, forbidden: u32| -> bool {
        (required == 0 || check_buff_tag(server, unit, required))
            && (forbidden == 0 || !check_buff_tag(server, unit, forbidden))
    };
    let required_source = if t.check_tag_src_in_owner {
        owner
    } else if t.check_tag_src_in_target {
        &target
    } else {
        &source
    };
    let excluded_source = if t.check_no_tag_src_in_owner {
        owner
    } else if t.check_no_tag_src_in_target {
        &target
    } else {
        &source
    };
    if !matches_tags(owner, t.owner_buff_tag_id, t.owner_no_buff_tag_id)
        || !matches_tags(required_source, t.source_buff_tag_id, 0)
        || !matches_tags(excluded_source, 0, t.source_no_buff_tag_id)
        || !matches_tags(&target, t.target_buff_tag_id, t.target_no_buff_tag_id)
    {
        return;
    }
    let template = full_template(server, &b.template);
    if template.id == super::super::harpoon::FADING_NIGHTMARE
        && t.kind == BuffEventTriggerKind::Timeout as u16
    {
        if let EffectTemplate::KillNpcWithoutCorpse(effect) = effect {
            if effect.give_exp && !effect.vanish {
                let original = super::super::harpoon::fading_caster(server, &target, b);
                combat::execute_fading_nightmare(server, &target, original.as_ref(), effect.npc_id);
                return;
            }
        }
    }
    let mut amount = if t.use_damage_amount {
        event.amount
    } else {
        1000
    };
    if t.use_stack_count {
        amount = (i64::from(amount) * i64::from(b.stack.max(1)))
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    }
    let source_info = EffectSource {
        skill: buff_skill(server, b),
        buff: Some(template.clone()),
        cast_target: None,
        range_multiplier: None,
        height_multiplier: None,
        amount,
        is_trigger: true,
        buff_permanent: false,
        use_damage_amount: t.use_damage_amount,
        always_hit: false,
        source_item: None,
        source_item_debited: false,
    };
    let caster_caster = if floor_spear {
        SkillCaster::Doodad(b.caster_obj_id)
    } else if velarre_tombstone {
        SkillCaster::Unit(b.caster_obj_id)
    } else {
        SkillCaster::Unit(source.obj_id())
    };
    let delay_ms = delay_override.unwrap_or_else(|| i64::from(t.delay_time));
    if delay_ms > 0 {
        let terminal = matches!(
            BuffEventTriggerKind::from_raw(i64::from(t.kind)),
            Some(
                BuffEventTriggerKind::Timeout
                    | BuffEventTriggerKind::Dispelled
                    | BuffEventTriggerKind::Any
                    | BuffEventTriggerKind::Breaker
                    | BuffEventTriggerKind::Immortality
            )
        );
        schedule_trigger_effect(
            server,
            owner,
            b,
            s,
            source,
            target,
            source_info,
            caster_caster,
            delay_ms,
            terminal,
        );
        return;
    }
    apply_trigger_effect(
        server,
        owner,
        b,
        s,
        effect,
        source,
        target,
        source_info,
        caster_caster,
    );
}

#[allow(clippy::too_many_arguments)]
fn schedule_trigger_effect(
    server: &GameServer,
    owner: &WorldObject,
    b: &Buff,
    s: &TriggerSub,
    source: WorldObject,
    target: WorldObject,
    source_info: EffectSource,
    caster_caster: SkillCaster,
    delay_ms: i64,
    terminal: bool,
) {
    let owner = owner.clone();
    let buff = b.clone();
    let sub = s.clone();
    super::super::tasks::schedule(server, delay_ms, move |srv| {
        if !terminal {
            // `DeferredTriggerTask.TryClaim`: the buff must still be the same live lifetime.
            let Some(live) = get_buff(&owner, buff.index) else {
                return;
            };
            if live.instance_id != buff.instance_id || !live.in_use || live.is_ended() {
                return;
            }
        }
        let Some(effect) = srv
            .game_data
            .systems
            .skills
            .effect(sub.template.effect.0, sub.template.effect.1)
        else {
            return;
        };
        apply_trigger_effect(
            srv.as_ref(),
            &owner,
            &buff,
            &sub,
            effect,
            source.clone(),
            target.clone(),
            source_info.clone(),
            caster_caster,
        );
    });
}

#[allow(clippy::too_many_arguments)]
fn apply_trigger_effect(
    server: &GameServer,
    owner: &WorldObject,
    b: &Buff,
    s: &TriggerSub,
    effect: &EffectTemplate,
    source: WorldObject,
    target: WorldObject,
    source_info: EffectSource,
    caster_caster: SkillCaster,
) {
    let template = full_template(server, &b.template);
    let skill_object = SkillObject::None;
    let args = EffectArgs {
        caster: Some(source),
        caster_caster,
        target: Target::Obj(target.clone()),
        target_caster: SkillCastTarget::Unit(target.obj_id()),
        cast: CastAction::Buff {
            buff_id: template.id,
            owner_obj_id: owner.obj_id(),
            index: b.index,
        },
        source: source_info,
        skill_object: &skill_object,
    };
    effects::apply(server, s.template.effect.0, effect, &args, None);
}
