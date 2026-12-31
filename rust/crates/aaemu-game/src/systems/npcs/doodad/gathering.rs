//! Gathering authorization is separate from `func_for_skill`'s skill-less chaining fallback.

use super::data::DoodadData;
use super::templates::{DoodadFunc, FuncTemplate};
use crate::server::GameServer;
use crate::systems::skills::data::{EffectTemplate, SkillTemplate};
use crate::world::{DoodadRef, WorldObject};

/// Intentional server compatibility policy for legacy funcs with no `func_skill_id`.
/// The shipped basic skills match their names, tool assets and InteractionEffects: ore
/// 11106 costs 3 LP, rock 11107 costs 0 LP, shear 11642 costs 0 LP and requires quest 266.
/// Local 1.2 UI/native selection of these skills was NOT verified. This adapter defines
/// server behavior rather than claiming native dispatch parity. Explicit bindings win;
/// the normal skill engine still enforces the selected template's costs/requirements.
#[derive(Clone, Copy)]
#[repr(u32)]
enum LegacyGatheringSkill {
    OreMine = 11106,
    RockMine = 11107,
    Shear = 11642,
}

pub(super) fn legacy_skill(template: &FuncTemplate) -> Option<u32> {
    Some(match template {
        FuncTemplate::OreMine(_) => LegacyGatheringSkill::OreMine,
        FuncTemplate::RockMine(_) => LegacyGatheringSkill::RockMine,
        FuncTemplate::Shear(_) => LegacyGatheringSkill::Shear,
        _ => return None,
    } as u32)
}

/// 3.5 `SkillAuthority.IsSkillLessDoodadAction` (compiled client action map): the implicit
/// skill id a skill-less doodad func type accepts, from the 3.5 client action initializer /
/// secondary mapper.
pub(super) fn skill_less_action(
    func_type: &str,
    owner_id: u32,
    caster_id: u32,
    skill_id: u32,
) -> bool {
    match func_type {
        "DoodadFuncButcher" => skill_id == 10212,
        "DoodadFuncCutdown" => skill_id == 10741,
        "DoodadFuncDig" => skill_id == 10199,
        "DoodadFuncFeed" => skill_id == 10204,
        "DoodadFuncHarvest" => skill_id == 10744,
        "DoodadFuncMow" => skill_id == 11007,
        "DoodadFuncShear" => skill_id == 10203,
        "DoodadFuncUse" | "DoodadFuncFakeUse" | "DoodadFuncConditionalUse" => skill_id == 10999,
        "DoodadFuncClimb" => skill_id == 11004,
        "DoodadFuncBinding" => skill_id == 11005,
        "DoodadFuncQuest" => skill_id == 11006 || skill_id == 11008,
        "DoodadFuncCraftStart" | "DoodadFuncCraftPack" => skill_id == 11000,
        "DoodadFuncCraftInfo" => skill_id == 11001,
        "DoodadFuncCraftCancel" => skill_id == 11003,
        "DoodadFuncCraftGetItem" => skill_id == 11002,
        "DoodadFuncGassExtract" => skill_id == 11099,
        "DoodadFuncSkinOff" => skill_id == 11100,
        "DoodadFuncCrystalCollect" => skill_id == 11101,
        "DoodadFuncOreMine" => skill_id == 11106,
        "DoodadFuncTreeByProductsCollect" => skill_id == 11102,
        "DoodadFuncDairyCollect" => skill_id == 11103,
        "DoodadFuncCatch" => skill_id == 11104,
        "DoodadFuncFiberCollect" => skill_id == 11105,
        "DoodadFuncRockMine" => skill_id == 11107,
        "DoodadFuncMedicalingredientMine" => skill_id == 11108,
        "DoodadFuncFruitPick" => skill_id == 11109,
        "DoodadFuncDyeingredientCollect" => skill_id == 11110,
        "DoodadFuncCropHarvest" => skill_id == 11111,
        "DoodadFuncSeedCollect" => skill_id == 11112,
        "DoodadFuncCerealHarvest" => skill_id == 11113,
        "DoodadFuncSoilCollect" => skill_id == 11114,
        "DoodadFuncSpiceCollect" => skill_id == 11115,
        "DoodadFuncPlantCollect" => skill_id == 11116,
        "DoodadFuncMachinePartsCollect" => skill_id == 11223,
        "DoodadFuncRemoveItem" => skill_id == 10993,
        "DoodadFuncNaviNaming" => skill_id == 11399,
        "DoodadFuncNaviOpenMailbox" => skill_id == 11400,
        "DoodadFuncNaviMarkPosToMap" => skill_id == 11401,
        "DoodadFuncNaviRemove" => skill_id == 11398,
        "DoodadFuncNaviOpenPortal" => skill_id == 11406,
        "DoodadFuncNaviTeleport" => skill_id == 11407,
        "DoodadFuncLootPack" => skill_id == 10991 || skill_id == 12079,
        "DoodadFuncLootItem" => skill_id == 14047 || skill_id == 12079,
        "DoodadFuncEnterInstance" => skill_id == 12015,
        "DoodadFuncRemoveInstance" => skill_id == 12016,
        "DoodadFuncCleanupLogicLink" => skill_id == 12033,
        "DoodadFuncCoffer" => skill_id == 13337,
        "DoodadFuncNaviOpenBounty" => skill_id == 20558,
        "DoodadFuncRecoverItem" => skill_id == 11361 && owner_id == caster_id,
        _ => false,
    }
}

fn is_gathering_func(template: &FuncTemplate) -> bool {
    legacy_skill(template).is_some()
}

fn is_gathering_skill(server: &GameServer, id: u32) -> bool {
    let skills = &server.game_data.systems.skills;
    let Some(skill) = skills.skill(id) else {
        return false;
    };
    // Tool ids here identify the authored skill, not an equipped-item requirement. The
    // 1.2 pickaxe/shears assets are not inventory item templates. In particular, shearing
    // uses both Use (19) and SkinOff (67); interaction 19 alone is not authorization.
    skill.effects.iter().any(|effect| {
        let Some(EffectTemplate::Interaction {
            world_interaction, ..
        }) = effect
            .template
            .and_then(|(kind, id)| skills.effect(kind, id))
        else {
            return false;
        };
        match skill.mainhand_tool_id {
            2654 => *world_interaction == 73,
            15607 => matches!(world_interaction, 19 | 67),
            _ => false,
        }
    })
}

fn bound_skills(data: &DoodadData, func: &DoodadFunc) -> [u32; 2] {
    let template_skill = match data.func_template(func.func_id, &func.func_type) {
        Some(FuncTemplate::Use(t)) => t.skill_id,
        Some(FuncTemplate::FakeUse(t)) => t.fake_skill_id,
        _ => 0,
    };
    [func.skill_id, template_skill]
}

/// Check only gathering funcs and gathering Use/FakeUse dispatch. All other skill-less
/// fallback behavior, including automatic loot rows, retains its existing semantics.
pub(super) fn allows_func(
    server: &GameServer,
    func: &DoodadFunc,
    skill_id: u32,
    caster: Option<&WorldObject>,
) -> bool {
    let data = &server.game_data.systems.npcs.doodad;
    let Some(template) = data.func_template(func.func_id, &func.func_type) else {
        return true;
    };
    // Only characters pay labor and receive gathering loot. A Mount caster naming an
    // owned mate/slave must not advance a paid gathering phase on the character's behalf.
    let player_caster = caster.is_some_and(|caster| caster.as_player().is_some());
    if let Some(implicit) = legacy_skill(template) {
        let expected = if func.skill_id == 0 {
            implicit
        } else {
            func.skill_id
        };
        return player_caster && skill_id != 0 && skill_id == expected;
    }
    let bound = bound_skills(data, func);
    let dispatches_gathering = matches!(template, FuncTemplate::Use(_) | FuncTemplate::FakeUse(_))
        && (bound
            .iter()
            .any(|&id| id != 0 && is_gathering_skill(server, id))
            || (func.next_phase > 0
                && data
                    .funcs_for_group(func.next_phase as u32)
                    .iter()
                    .any(|next| {
                        data.func_template(next.func_id, &next.func_type)
                            .is_some_and(is_gathering_func)
                    })));
    !dispatches_gathering || (player_caster && skill_id != 0 && bound.contains(&skill_id))
}

/// Some interactions call the template directly rather than `DoFunc`.
pub(super) fn allows_template(
    server: &GameServer,
    doodad: &DoodadRef,
    template: &FuncTemplate,
    skill_id: u32,
    caster: Option<&WorldObject>,
) -> bool {
    if !is_gathering_func(template) {
        return true;
    }
    let group = doodad.data().func_group_id;
    server
        .game_data
        .systems
        .npcs
        .doodad
        .funcs_for_group(group)
        .iter()
        .any(|func| {
            func.func_type == template.func_type()
                && func.func_id == template.id()
                && allows_func(server, func, skill_id, caster)
        })
}

/// Resolve against the current phase before cast resources, buffs or effects change. The
/// phase executor checks again because a cast can finish after the phase has changed.
pub fn allows_skill(
    server: &GameServer,
    doodad: &DoodadRef,
    skill: &SkillTemplate,
    caster: &WorldObject,
) -> bool {
    let data = &server.game_data.systems.npcs.doodad;
    let group = doodad.data().func_group_id;
    // Restrict only skills that actually dispatch a doodad interaction. Unrelated combat
    // skills targeting a doodad must not acquire new gathering restrictions.
    let interacts = skill.effects.iter().any(|effect| {
        effect
            .template
            .and_then(|(kind, id)| server.game_data.systems.skills.effect(kind, id))
            .is_some_and(|effect| matches!(effect, EffectTemplate::Interaction { .. }))
    });
    if !interacts {
        return true;
    }
    match data.func_for_skill(group, skill.id) {
        Some(func) => allows_func(server, func, skill.id, Some(caster)),
        // No fallback row exists when the phase has only explicitly bound funcs. Refuse
        // a wrong gathering skill here too, before it can spend cast resources.
        None => data
            .funcs_for_group(group)
            .iter()
            .all(|func| allows_func(server, func, skill.id, Some(caster))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_less_action_map_35() {
        for (func, skill) in [
            ("DoodadFuncButcher", 10212),
            ("DoodadFuncCutdown", 10741),
            ("DoodadFuncDig", 10199),
            ("DoodadFuncFeed", 10204),
            ("DoodadFuncHarvest", 10744),
            ("DoodadFuncMow", 11007),
            ("DoodadFuncShear", 10203),
            ("DoodadFuncUse", 10999),
            ("DoodadFuncFakeUse", 10999),
            ("DoodadFuncConditionalUse", 10999),
            ("DoodadFuncClimb", 11004),
            ("DoodadFuncBinding", 11005),
            ("DoodadFuncQuest", 11006),
            ("DoodadFuncQuest", 11008),
            ("DoodadFuncCraftStart", 11000),
            ("DoodadFuncCraftPack", 11000),
            ("DoodadFuncCraftInfo", 11001),
            ("DoodadFuncCraftCancel", 11003),
            ("DoodadFuncCraftGetItem", 11002),
            ("DoodadFuncGassExtract", 11099),
            ("DoodadFuncSkinOff", 11100),
            ("DoodadFuncCrystalCollect", 11101),
            ("DoodadFuncOreMine", 11106),
            ("DoodadFuncTreeByProductsCollect", 11102),
            ("DoodadFuncDairyCollect", 11103),
            ("DoodadFuncCatch", 11104),
            ("DoodadFuncFiberCollect", 11105),
            ("DoodadFuncRockMine", 11107),
            ("DoodadFuncMedicalingredientMine", 11108),
            ("DoodadFuncFruitPick", 11109),
            ("DoodadFuncDyeingredientCollect", 11110),
            ("DoodadFuncCropHarvest", 11111),
            ("DoodadFuncSeedCollect", 11112),
            ("DoodadFuncCerealHarvest", 11113),
            ("DoodadFuncSoilCollect", 11114),
            ("DoodadFuncSpiceCollect", 11115),
            ("DoodadFuncPlantCollect", 11116),
            ("DoodadFuncMachinePartsCollect", 11223),
            ("DoodadFuncRemoveItem", 10993),
            ("DoodadFuncNaviNaming", 11399),
            ("DoodadFuncNaviOpenMailbox", 11400),
            ("DoodadFuncNaviMarkPosToMap", 11401),
            ("DoodadFuncNaviRemove", 11398),
            ("DoodadFuncNaviOpenPortal", 11406),
            ("DoodadFuncNaviTeleport", 11407),
            ("DoodadFuncLootPack", 10991),
            ("DoodadFuncLootPack", 12079),
            ("DoodadFuncLootItem", 14047),
            ("DoodadFuncLootItem", 12079),
            ("DoodadFuncEnterInstance", 12015),
            ("DoodadFuncRemoveInstance", 12016),
            ("DoodadFuncCleanupLogicLink", 12033),
            ("DoodadFuncCoffer", 13337),
            ("DoodadFuncNaviOpenBounty", 20558),
        ] {
            assert!(skill_less_action(func, 1, 1, skill), "{func} -> {skill}");
            assert!(
                !skill_less_action(func, 1, 1, skill + 1),
                "{func} -> {}",
                skill + 1
            );
        }
        // RecoverItem requires the doodad owner.
        assert!(!skill_less_action("DoodadFuncRecoverItem", 1, 2, 11361));
        assert!(skill_less_action("DoodadFuncRecoverItem", 2, 2, 11361));
        assert!(!skill_less_action("DoodadFuncUnknown", 1, 1, 10999));
    }
}
