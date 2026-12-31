use std::sync::Arc;

use crate::models::unit::UnitAttribute;
use crate::server::GameServer;
use crate::world::{now_ms, WorldObject};

use super::super::data::SkillTemplate;
use super::super::geometry::{distance_to, Target};
use super::super::relation::can_attack;
use super::super::state::{AutoAttackSlot, CancelToken, SkillRef, SkillRun};
use super::super::stats::{equip_slot, slot_type, stat, StatKind};
use super::super::types::{SkillCastTarget, SkillCaster, SkillObject};
use super::{cast_skill_level, rank_inc, use_skill};

/// `SkillManager.GetAttackDelay(template, caster, includeCooldown, additionalDelay)`.
///
/// `level` is the effective skill level `L` the caster runs the skill at (see
/// [`cast_skill_level`]), for the 1.2 `(int)(casting_time * (1 + T))` term of the
/// non-auto-attack branch.
pub fn attack_delay(
    server: &GameServer,
    t: &SkillTemplate,
    level: i32,
    caster: &WorldObject,
    include_cooldown: bool,
    additional: f64,
) -> f64 {
    let gcd_mul = stat(server, caster, StatKind::GlobalCooldownMul);
    if matches!(t.id, 2..=4) && caster.as_player().is_some() {
        let slot = match t.weapon_slot_for_auto_attack_id {
            equip_slot::MAINHAND | equip_slot::OFFHAND | equip_slot::RANGED => {
                t.weapon_slot_for_auto_attack_id
            }
            _ => match t.id {
                2 => equip_slot::MAINHAND,
                3 => equip_slot::OFFHAND,
                _ => equip_slot::RANGED,
            },
        };
        let fallback = if slot == equip_slot::RANGED {
            1800.0
        } else {
            1500.0
        };
        let mut speed = server
            .systems
            .skills
            .ext
            .items()
            .weapon_holdable(server, caster, slot)
            .filter(|h| h.speed.is_finite() && h.speed > 0.0)
            .map_or(fallback, |h| f64::from(h.speed));
        // Native 1.2 offhand basic attack runs at double the offhand weapon interval (`#166`).
        if t.id == 3 {
            speed *= 2.0;
        }
        let attr = if slot == equip_slot::RANGED {
            UnitAttribute::RangedSpeedMul
        } else {
            UnitAttribute::MeleeSpeedMul
        };
        let haste = caster
            .with_unit(|u| u.unit().calculate_with_bonuses(0.0, attr, now_ms()))
            .unwrap_or(0.0);
        // Native 1.2 sub_398B49E0: weapon delay * 1000 / (1000 + haste),
        // guarding the denominator at 1. Offhand uses melee haste, ranged its own.
        // Only this server repeat timer applies haste; the GCD remains once-only.
        return (speed * (gcd_mul / 100.0) * 1000.0 / (1000.0 + haste.max(-999.0)))
            .max(0.0)
            .min(f64::from(i32::MAX));
    }
    let cast_mul = stat(server, caster, StatKind::CastTimeMul);
    let cast =
        f64::from((f64::from(t.casting_time) * (1.0 + rank_inc(t, level))) as i32) * cast_mul;
    let cd = if include_cooldown {
        f64::from(t.cooldown_time) * (gcd_mul / 100.0)
    } else {
        0.0
    };
    cast + cd + additional * (gcd_mul / 100.0)
}

/// Independent attack cycle for one weapon hand (`#166`).
#[derive(Debug, Clone, Default)]
struct HandCycle {
    enabled: bool,
    cycle_start_ms: i64,
    interval_ms: i64,
}

impl HandCycle {
    fn refresh(&mut self, now: i64, interval_ms: i64, enabled: bool) {
        if enabled && !self.enabled {
            self.cycle_start_ms = now;
        }
        self.enabled = enabled;
        self.interval_ms = interval_ms.max(1);
    }

    fn due_ms(&self) -> Option<i64> {
        self.enabled
            .then(|| self.cycle_start_ms.saturating_add(self.interval_ms))
    }

    fn try_consume(&mut self, now: i64) -> bool {
        if !self.enabled || now < self.cycle_start_ms.saturating_add(self.interval_ms) {
            return false;
        }
        self.cycle_start_ms = now;
        true
    }
}

/// `Unit.StartAutoSkill(skill)` (characters only).
pub fn start_auto_skill(server: &GameServer, caster: &WorldObject, skill: &SkillRef) {
    let Some(p) = caster.as_player() else { return };
    {
        let mut c = p.data();
        if let Some(prev) = &c.unit.skill_state.auto_attack {
            if !prev.cancel.is_cancelled() && prev.skill.template.id == skill.template.id {
                return;
            }
            prev.cancel.cancel();
        }
        let cancel = CancelToken::new();
        c.unit.is_auto_attack = true;
        c.unit.skill_state.auto_attack = Some(AutoAttackSlot {
            skill: skill.clone(),
            cancel: cancel.clone(),
        });
        drop(c);
        let level = cast_skill_level(server, skill, caster);
        let delay =
            (attack_delay(server, &skill.template, level, caster, true, 1000.0) as i64).max(1);
        let now = now_ms();
        let mut mainhand = HandCycle::default();
        mainhand.refresh(now, delay, true);
        let mut offhand = HandCycle::default();
        if skill.template.id == 2 {
            let items = server.systems.skills.ext.items();
            let dual = items
                .weapon_holdable(server, caster, equip_slot::OFFHAND)
                .is_some_and(|h| h.slot_type_id != slot_type::SHIELD);
            if dual {
                if let Some(t3) = server.game_data.systems.skills.skill(3) {
                    let off_delay =
                        (attack_delay(server, t3, 1, caster, true, 1000.0) as i64).max(1);
                    offhand.refresh(now, off_delay, true);
                }
            }
        }
        let obj_id = p.obj_id;
        let skill = skill.clone();
        if !schedule_auto_attack_cycle(server, obj_id, skill, cancel, delay, mainhand, offhand) {
            // No scheduler: clear the slot so the stale auto-attack state does not stay behind.
            let mut c = p.data();
            c.unit.is_auto_attack = false;
            c.unit.skill_state.auto_attack = None;
        }
    }
}

#[cfg(test)]
pub(super) fn schedule_auto_attack(
    server: &GameServer,
    obj_id: u32,
    skill: SkillRef,
    cancel: CancelToken,
    delay: i64,
) -> bool {
    let now = now_ms();
    let mut mainhand = HandCycle::default();
    mainhand.refresh(now, delay.max(1), true);
    schedule_auto_attack_cycle(
        server,
        obj_id,
        skill,
        cancel,
        delay,
        mainhand,
        HandCycle::default(),
    )
}

fn schedule_auto_attack_cycle(
    server: &GameServer,
    obj_id: u32,
    skill: SkillRef,
    cancel: CancelToken,
    delay: i64,
    mut mainhand: HandCycle,
    mut offhand: HandCycle,
) -> bool {
    super::tasks::schedule(server, delay, move |srv| {
        if cancel.is_cancelled() {
            return;
        }
        let Some(p) = srv.world.character_by_obj_id(obj_id) else {
            return;
        };
        let next =
            auto_attack_tick_with_cycles(&srv, &p, &skill, &cancel, &mut mainhand, &mut offhand);
        if let Some(next) = next {
            schedule_auto_attack_cycle(&srv, obj_id, skill, cancel, next, mainhand, offhand);
        }
    })
}

/// `UseAutoAttackSkillTask.Execute`: `Some(next delay)` while it keeps running.
#[cfg(test)]
pub(super) fn auto_attack_tick(
    server: &GameServer,
    p: &crate::world::PlayerRef,
    skill: &SkillRef,
    cancel: &CancelToken,
) -> Option<i64> {
    let mut mainhand = HandCycle {
        enabled: true,
        cycle_start_ms: 0,
        interval_ms: 1,
    };
    let mut offhand = HandCycle {
        enabled: true,
        cycle_start_ms: 0,
        interval_ms: 1,
    };
    auto_attack_tick_with_cycles(server, p, skill, cancel, &mut mainhand, &mut offhand)
}

fn auto_attack_tick_with_cycles(
    server: &GameServer,
    p: &crate::world::PlayerRef,
    skill: &SkillRef,
    cancel: &CancelToken,
    mainhand: &mut HandCycle,
    offhand: &mut HandCycle,
) -> Option<i64> {
    let owns_slot = p
        .data()
        .unit
        .skill_state
        .auto_attack
        .as_ref()
        .is_some_and(|slot| slot.cancel == *cancel && Arc::ptr_eq(&slot.skill, skill));
    if !owns_slot {
        cancel.cancel();
        return None;
    }
    let me = WorldObject::from(p);
    let (hp, target_id, has_task, has_plot_cast, gcd) = {
        let c = p.data();
        let has_plot_cast = c
            .unit
            .skill_state
            .player_plots
            .iter()
            .any(|pl| pl.0.has_active_cast_wait());
        (
            c.unit.hp,
            c.unit.current_target,
            c.unit.skill_state.skill_task.is_some(),
            has_plot_cast,
            c.unit.global_cooldown_ms,
        )
    };
    let target = (target_id != 0)
        .then(|| server.world.object(target_id))
        .flatten()
        .filter(WorldObject::is_unit);
    let target_hp = target
        .as_ref()
        .and_then(|t| t.with_unit(|u| u.unit().hp))
        .unwrap_or(0);
    if hp <= 0
        || target.is_none()
        || target_hp <= 0
        || target_id == p.obj_id
        || cancel.is_cancelled()
    {
        // StopAutoAttack
        cancel.cancel();
        let mut c = p.data();
        c.unit.is_auto_attack = false;
        c.unit.skill_state.auto_attack = None;
        return None;
    }
    let target = target?;
    let level = cast_skill_level(server, skill, &me);
    let delay = (attack_delay(server, &skill.template, level, &me, true, 1000.0) as i64).max(1);
    let now = now_ms();
    mainhand.refresh(now, delay, true);
    let items = server.systems.skills.ext.items();
    let off_template = if skill.template.id == 2 {
        items
            .weapon_holdable(server, &me, equip_slot::OFFHAND)
            .filter(|h| h.slot_type_id != slot_type::SHIELD)
            .and_then(|_| server.game_data.systems.skills.skill(3).cloned())
    } else {
        None
    };
    if let Some(t3) = &off_template {
        let off_delay = (attack_delay(server, t3, 1, &me, true, 1000.0) as i64).max(1);
        offhand.refresh(now, off_delay, true);
    } else {
        offhand.refresh(now, delay, false);
    }
    if has_task || has_plot_cast {
        return Some(delay.min(100));
    }
    if gcd >= now {
        // Wake right when the GCD finishes instead of skipping a full 1.5-1.8 s swing.
        return Some((gcd - now).max(25).min(delay));
    }
    let me_t = Target::Obj(me.clone());
    let tt = Target::Obj(target.clone());
    if !can_attack(server, &me_t, &tt) {
        return Some(delay);
    }
    let slot = if skill.template.id == 4 {
        equip_slot::RANGED
    } else {
        equip_slot::MAINHAND
    };
    let max_range = items
        .weapon_holdable(server, &me, slot)
        .filter(|h| h.max_range > 0.0)
        .map(|h| h.max_range)
        .unwrap_or(if skill.template.max_range > 0 {
            skill.template.max_range as f32
        } else {
            3.0
        });
    let range_leeway = server
        .config
        .world
        .skill_range_leeway_meters
        .clamp(0.0, 4.0);
    if distance_to(server, &me_t, &tt, false) > max_range + range_leeway {
        return Some(delay);
    }
    if mainhand.try_consume(now) {
        let mut sct = SkillCastTarget::Unit(target.obj_id());
        use_skill(
            server,
            skill,
            &me,
            SkillCaster::Unit(me.obj_id()),
            &mut sct,
            Some(SkillObject::None),
            true,
        );
    }
    if let Some(t3) = off_template {
        if offhand.try_consume(now) {
            let off_skill = SkillRun::new(t3, 1);
            let mut sct = SkillCastTarget::Unit(target.obj_id());
            use_skill(
                server,
                &off_skill,
                &me,
                SkillCaster::Unit(me.obj_id()),
                &mut sct,
                Some(SkillObject::None),
                true,
            );
        }
    }
    let next_due = [mainhand.due_ms(), offhand.due_ms()]
        .into_iter()
        .flatten()
        .min()
        .map_or(delay, |due| (due - now).max(1));
    Some(next_due)
}
