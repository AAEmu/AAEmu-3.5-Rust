use std::ops::RangeInclusive;

use crate::models::container::slot_type;
use crate::world::{PlayerRef, WorldObject};

use super::types::{CastAction, SkillCaster};

type Grant = (RangeInclusive<u32>, u32);

/// Compact 1.2 equipment items that grant shortcut skills through `buff_skills` rather than
/// `items.use_skill_id` (e.g. Yata / Greenman costumes and special footwear).
pub(super) fn grant(skill: u32) -> Option<Grant> {
    match skill {
        14_793 => Some((23_386..=23_386, 3_685)),
        22_126 => Some((27_700..=27_700, 5_948)),
        22_127 => Some((28_000..=28_000, 5_970)),
        22_643 => Some((28_347..=28_347, 6_241)),
        24_388 => Some((30_729..=30_732, 7_270)),
        24_446 => Some((30_748..=30_751, 7_305)),
        _ => None,
    }
}

pub(super) fn allows(player: &PlayerRef, caster: SkillCaster, (costumes, buff): Grant) -> bool {
    let obj = caster.obj_id();
    if obj != 0 && obj != player.obj_id {
        return false;
    }
    let source = match caster {
        SkillCaster::Unit(_) => None,
        SkillCaster::Item {
            item_id,
            item_template_id,
            ..
        } if item_id != 0 => Some((item_id, item_template_id)),
        _ => return false,
    };
    let (owner_id, equipment) = {
        let character = player.data();
        if !character.unit.buffs.check_buff(buff) {
            return false;
        }
        let Some(equipment) = character.inventory.get(slot_type::EQUIPMENT).cloned() else {
            return false;
        };
        (u64::from(character.id), equipment)
    };
    let equipment = equipment
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    equipment.items.iter().any(|item| {
        costumes.contains(&item.template_id)
            && item.owner_id == owner_id
            && item.count == 1
            && item.slot_type == slot_type::EQUIPMENT
            && source.is_none_or(|(id, template)| {
                item.id == id && (template == 0 || item.template_id == template)
            })
    })
}

pub(super) fn is_dance_follow_up(caster: &WorldObject, action: CastAction, skill: i32) -> bool {
    skill == 24_459
        && caster.as_player().is_some()
        && matches!(
            action,
            CastAction::Buff {
                buff_id: 7_271,
                owner_obj_id,
                ..
            } if owner_obj_id == caster.obj_id()
        )
}
