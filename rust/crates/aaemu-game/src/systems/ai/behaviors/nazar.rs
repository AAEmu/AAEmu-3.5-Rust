//! Nazar (`13042`) Almighty combat rotation and pursuit leash.

use rand::Rng;

use crate::systems::skills::controllers::Vec3;
use crate::systems::skills::types::skill_result;
use crate::world::{now_ms, WorldObject};

use super::super::framework::{AiCtx, BehaviorKind};
use super::super::params::{AiSkill, AiSkillList};
use super::super::skills as ai_skills;
use super::npc;
use super::skill_use::{health_and_time_ok, use_skill};

pub(in crate::systems::ai) use crate::systems::npcs::nazar::BOSS as TEMPLATE;
const BASIC_ATTACK: u32 = 21767;

#[derive(Clone, Debug, Default)]
pub(in crate::systems::ai) struct Rotation {
    sequence: Option<(usize, usize)>,
}

impl Rotation {
    fn next(
        &mut self,
        lists: &[AiSkillList],
        health: i32,
        elapsed: f64,
        available: impl Fn(u32) -> bool,
        roll: impl FnOnce(u32) -> u32,
    ) -> Option<AiSkill> {
        let continuation = self.sequence.take();
        if health <= 0 {
            return None;
        }
        let continuation = continuation.and_then(|(phase, index)| {
            let list = lists
                .get(phase)
                .filter(|list| in_window(list, health, elapsed))?;
            let skill = list.skill_lists.first()?.skills.get(index)?;
            available(skill.skill_id).then_some((phase, index, *skill))
        });
        if let Some((phase, index, skill)) = continuation {
            self.sequence = Some((phase, index + 1));
            return Some(skill);
        }

        let candidates = lists.iter().enumerate().filter(|(_, list)| {
            in_window(list, health, elapsed)
                && matches!(list.skill_lists.as_slice(), [sequence] if !sequence.skills.is_empty() && sequence.skills.iter().all(|skill| available(skill.skill_id)))
        });
        let weight = candidates
            .clone()
            .map(|(_, list)| list.dice.max(1) as u32)
            .sum();
        if weight > 0 {
            let mut ticket = roll(weight);
            for (phase, list) in candidates {
                let weight = list.dice.max(1) as u32;
                if ticket < weight {
                    self.sequence = Some((phase, 1));
                    return Some(list.skill_lists[0].skills[0]);
                }
                ticket -= weight;
            }
        }

        if !available(BASIC_ATTACK) {
            return None;
        }
        lists
            .iter()
            .flat_map(|list| &list.skill_lists)
            .flat_map(|sequence| &sequence.skills)
            .find(|skill| skill.skill_id == BASIC_ATTACK)
            .copied()
    }
}

fn in_window(list: &AiSkillList, health: i32, elapsed: f64) -> bool {
    health_and_time_ok(
        health,
        elapsed,
        list.health_range_min,
        list.health_range_max,
        list.time_range_start,
        list.time_range_end,
    )
}

fn health_percent(hp: i32, max_hp: i32) -> i32 {
    if hp <= 0 {
        return 0;
    }
    (i64::from(hp) * 100 / i64::from(max_hp.max(1))).max(1) as i32
}

pub(super) fn enter(c: &mut AiCtx<'_>, k: BehaviorKind) {
    clear_path(c);
    set_basic_range(c, k, BASIC_ATTACK);
    let slot = c.st(k);
    slot.nazar = Some(Box::default());
    slot.delay_end = i64::MIN;
}

pub(super) fn clear_path(c: &mut AiCtx<'_>) {
    c.ai.path_node.found_path.clear();
    c.ai.path_node.end_point_pos = Vec3::default();
}

pub(super) fn set_basic_range(c: &mut AiCtx<'_>, k: BehaviorKind, skill_id: u32) {
    let (min, max) = c
        .server
        .game_data
        .systems
        .skills
        .skill(skill_id)
        .map_or((0.0, 0.0), |template| ai_skills::attack_range(c, template));
    let slot = c.st(k);
    slot.min_weapon_range = min;
    slot.max_weapon_range = max;
}

pub(in crate::systems::ai) fn pursuit_leash(c: &AiCtx<'_>) -> Option<(Vec3, f32)> {
    let in_encounter = {
        let data = c.npc.data();
        data.unit.template_id == TEMPLATE
            || (matches!(data.unit.template_id, 13060 | 13061) && data.summoner_obj_id != 0)
    };
    in_encounter.then(|| {
        let radius = npc::template(c.server, &c.npc)
            .map(|template| template.return_distance)
            .filter(|distance| *distance > 0.0)
            .unwrap_or(50.0);
        (c.ai.idle_position, radius)
    })
}

pub(super) fn attack(
    c: &mut AiCtx<'_>,
    k: BehaviorKind,
    lists: &[AiSkillList],
    enemy: &WorldObject,
) {
    let Some(mut rotation) = c.st(k).nazar.take() else {
        return;
    };
    let distance = npc::distance_to(c.server, &c.obj, enemy, true);
    let health = {
        let unit = &c.npc.data().unit;
        health_percent(unit.hp, unit.max_hp)
    };
    let elapsed = (now_ms() - c.st(k).combat_start_time) as f64 / 1000.0;
    let selected = rotation.next(
        lists,
        health,
        elapsed,
        |id| {
            !ai_skills::on_cooldown(c, id)
                && c.server
                    .game_data
                    .systems
                    .skills
                    .skill(id)
                    .is_some_and(|template| {
                        (ai_skills::is_self_target(template)
                            && template.min_range == 0
                            && template.target_area_radius == 0)
                            || (template.min_range as f32..=template.max_range as f32)
                                .contains(&distance)
                    })
        },
        |weight| rand::thread_rng().gen_range(0..weight),
    );
    c.st(k).nazar = Some(rotation);
    let Some(selected) = selected else {
        return;
    };
    let Some(skill) = ai_skills::new_skill(c, selected.skill_id) else {
        c.st(k).nazar.as_mut().unwrap().sequence = None;
        return;
    };
    let caster = c.obj.clone();
    let target = if ai_skills::is_self_target(&skill.template) {
        &caster
    } else {
        enemy
    };
    let result = use_skill(c, k, skill, Some(target), selected.delay);
    if result != skill_result::SUCCESS {
        c.st(k).nazar.as_mut().unwrap().sequence = None;
    }
    c.st(k).strafe_during_delay = selected.strafe;
}
