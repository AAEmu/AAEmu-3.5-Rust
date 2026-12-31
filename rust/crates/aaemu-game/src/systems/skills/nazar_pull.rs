//! Nazar (`13042`) AoE pull (`21985`) pulling nearby hostile units via `npc_lasso`.

use crate::server::GameServer;
use crate::systems::npcs::nazar;
use crate::world::WorldObject;

use super::data::SkillTemplate;
use super::geometry::{distance_to, world_of, Target};

pub(crate) const SKILL: u32 = 21985;

pub(crate) fn handles(skill_id: u32, caster: &WorldObject) -> bool {
    skill_id == SKILL
        && caster
            .as_npc()
            .is_some_and(|npc| npc.data().unit.template_id == nazar::BOSS)
}

pub(super) fn apply(server: &GameServer, template: &SkillTemplate, caster: &WorldObject) {
    if caster.with_unit(|unit| unit.unit().is_dead()) != Some(false) {
        return;
    }
    let Some(world) = world_of(server, caster) else {
        return;
    };
    let center = Target::from(caster);
    let range = template.min_range as f32..=template.max_range as f32;
    let mut targets = world.around(caster, |obj| {
        obj.is_unit().then(|| (0.0, Target::from(obj)))
    });
    targets.retain_mut(|(distance, target)| {
        *distance = distance_to(server, &center, target, true);
        range.contains(distance) && super::relation::can_attack(server, &center, target)
    });
    targets.sort_by(|left, right| left.0.total_cmp(&right.0));
    let mut pulled = 0;
    for (_, target) in targets {
        if super::npc_lasso::apply(server, caster, &target) {
            pulled += 1;
            if template.target_area_count > 0 && pulled >= template.target_area_count {
                break;
            }
        }
    }
}
