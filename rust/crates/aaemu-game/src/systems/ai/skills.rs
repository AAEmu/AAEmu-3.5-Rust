//! The skill side of the AI: `NpcTemplate.Skills` lookups (`SkillUseConditionKind`),
//! `SkillManager.GetNpSkillTemplate`, `new Skill(template)`, `Skill.Use` for an NPC caster with
//! the behavior's `OnSkillEnded` callback, `Unit.InterruptSkills`, cooldown checks.

use std::sync::Arc;

use crate::systems::skills::data::SkillTemplate;
use crate::systems::skills::state::{SkillRef, SkillRun};
use crate::systems::skills::types::{SkillCastTarget, SkillCaster, SkillTargetType};
use crate::world::{now_ms, WorldObject};

use super::framework::{AiCtx, BehaviorKind};

/// `SkillUseConditionKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SkillUseConditionKind {
    None,
    InCombat,
    InIdle,
    OnDeath,
    InAlert,
    InDead,
    OnSpawn,
    OnDespawn,
    OnAlert,
}

impl SkillUseConditionKind {
    /// The raw `np_skills.skill_use_condition_id` value.
    pub fn raw(self) -> u32 {
        match self {
            Self::None => u32::MAX, // -1
            Self::InCombat => 0,
            Self::InIdle => 1,
            Self::OnDeath => 2,
            Self::InAlert => 3,
            Self::InDead => 4,
            Self::OnSpawn => 5,
            Self::OnDespawn => 6,
            Self::OnAlert => 7,
        }
    }
}

/// `Ai.Owner.Template.Skills.TryGetValue(kind, ...)`: the skill ids (`None` when the template
/// has no entry for that condition).
pub fn template_skills_if_any(c: &AiCtx<'_>, kind: SkillUseConditionKind) -> Option<Vec<u32>> {
    let t = super::npc::template(c.server, &c.npc)?;
    t.skills
        .iter()
        .find(|(cond, _)| *cond == kind.raw())
        .map(|(_, l)| l.iter().map(|s| s.skill_id).collect())
}

/// The skill ids of `kind` (empty when none).
pub fn template_skills(c: &AiCtx<'_>, kind: SkillUseConditionKind) -> Vec<u32> {
    template_skills_if_any(c, kind).unwrap_or_default()
}

/// `Ai.Owner.Cooldowns.CheckCooldown(skillId)`.
pub fn on_cooldown(c: &AiCtx<'_>, skill_id: u32) -> bool {
    let now = now_ms();
    c.npc.data().unit.cooldowns.check_cooldown(skill_id, now)
}

/// Constructs a skill picked by an AI behavior (`None` when its template is missing).
pub fn new_skill(c: &AiCtx<'_>, skill_id: u32) -> Option<SkillRef> {
    let t = c.server.game_data.systems.skills.skill(skill_id)?.clone();
    Some(SkillRun::new_ai_chosen(t))
}

/// `SkillManager.GetNpSkillTemplate(npcSkill)`: `InCombat` skills must ignore the global
/// cooldown and have no plot ("temporary condition to filter for dungeon OnCombat skills").
pub fn np_skill(c: &AiCtx<'_>, skill_id: u32, kind: SkillUseConditionKind) -> Option<SkillRef> {
    let t: Arc<SkillTemplate> = c.server.game_data.systems.skills.skill(skill_id)?.clone();
    if kind == SkillUseConditionKind::InCombat && (!t.ignore_global_cooldown || t.plot_id.is_some())
    {
        return None;
    }
    // Combat and alert reactions belong to the behavior that raised them: a mob settling back
    // into Idle drops them as before (27 of the 37 1.2 `InAlert` rows have a cast time). Spawn,
    // idle, death and despawn skills are authored events and survive the settle.
    Some(match kind {
        SkillUseConditionKind::InCombat | SkillUseConditionKind::InAlert => {
            SkillRun::new_ai_chosen(t)
        }
        _ => SkillRun::new(t, 1),
    })
}

/// `template.TargetType == SkillTargetType.Self`.
pub fn is_self_target(t: &SkillTemplate) -> bool {
    t.target_type == SkillTargetType::SelfTarget as i32
}

/// Filter mandatory health conditions without evaluating alternative requirements early.
pub(super) fn meets_combat_health_requirements(
    c: &AiCtx<'_>,
    template: &SkillTemplate,
    target: &WorldObject,
) -> bool {
    if template.or_unit_reqs {
        return true;
    }
    let Some(range) = c
        .server
        .game_data
        .systems
        .skills
        .skill_health_ranges
        .get(&template.id)
    else {
        return true;
    };
    let subject = if is_self_target(template) {
        &c.obj
    } else {
        target
    };
    subject
        .with_unit(|unit| range.contains(&unit.unit().hpp()))
        .unwrap_or(false)
}

/// `template.TargetType == SkillTargetType.Pos`.
pub fn is_pos_target(t: &SkillTemplate) -> bool {
    t.target_type == SkillTargetType::Pos as i32
}

/// `skill.Use(Ai.Owner, caster, target, null, bypassGcd, out _)`.
pub fn use_skill(
    c: &AiCtx<'_>,
    skill: &SkillRef,
    caster: SkillCaster,
    target: &mut SkillCastTarget,
    bypass_gcd: bool,
) -> u8 {
    crate::systems::skills::skill::use_skill(
        c.server, skill, &c.obj, caster, target, None, bypass_gcd,
    )
    .0
}

/// `skill.Callback = OnSkillEnded` of behavior `k` (runs on the AI when the skill ends).
pub fn set_skill_ended_callback(c: &AiCtx<'_>, skill: &SkillRef, k: BehaviorKind) {
    let Some(server) = c.server.self_arc().map(|s| Arc::downgrade(&s)) else {
        return;
    };
    let obj_id = c.npc.obj_id;
    *skill
        .callback
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Box::new(move || {
        if let Some(s) = server.upgrade() {
            super::manager::post(&s, obj_id, move |a| super::behaviors::on_skill_ended(a, k));
        }
    }));
}

/// `Unit.InterruptSkills()`.
pub fn interrupt_skills(c: &AiCtx<'_>) {
    crate::systems::skills::skill::interrupt_skills(c.server, &c.obj);
}

/// `unit.Equipment.GetItemBySlot(slot)?.Template is WeaponTemplate` → (min, max) range of its
/// holdable.
pub fn weapon_holdable(
    c: &AiCtx<'_>,
    unit: &crate::world::WorldObject,
    slot: i32,
) -> Option<(f32, f32)> {
    c.server
        .systems
        .skills
        .ext
        .items()
        .weapon_holdable(c.server, unit, slot)
        .map(|h| (h.min_range, h.max_range))
}

/// Native template range, or the NPC's weapon range for skills tied to an equipment slot.
pub(super) fn attack_range(c: &AiCtx<'_>, skill: &SkillTemplate) -> (f32, f32) {
    if skill.weapon_slot_for_range_id <= 0 {
        return (skill.min_range as f32, skill.max_range as f32);
    }
    weapon_holdable(c, &c.obj, skill.weapon_slot_for_range_id).unwrap_or((0.0, 3.0))
}
