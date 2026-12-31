//! `Doodad.ItemChange.cs` and `DoodadItemChangeEffect` (3.5): the item-change menu of a doodad
//! phase. A `DoodadFuncItemChangerUiOpen` func grants the menu, `DoodadFuncItemChanger` phase
//! funcs are its options (item id/count, skill, next phase) and a cast of the option's
//! `DoodadItemChangeEffect` consumes the item and advances the phase.
//!
//! Locking: a doodad phase operation (`phase::Operation`) wraps the check / consume / phase
//! change; the bag is locked only for the item lookup or consumption, never across a phase
//! change.

use std::sync::{MutexGuard, PoisonError};

use crate::models::container::{ContainerRef, ItemContainer};
use crate::models::doodad::doodad_owner_type;
use crate::models::item_task::task_type;
use crate::server::GameServer;
use crate::systems::economy::error_message;
use crate::systems::economy::inventory::{Inv, ItemTxn};
use crate::systems::skills::data::effects::DoodadItemChangeEffect;
use crate::systems::skills::data::{EffectTemplate, SkillTemplate};
use crate::systems::skills::effects::EffectArgs;
use crate::systems::skills::geometry::{distance_to, world_of, Target};
use crate::systems::skills::types::{skill_result, SkillCastTarget};
use crate::world::{DoodadRef, PlayerRef, WorldObject};

use super::data::DoodadData;
use super::phase;
use super::templates::{DoodadFuncItemChanger, FuncTemplate};

const ITEM_CHANGER_FUNC: &str = "DoodadFuncItemChanger";
const ITEM_CHANGER_MENU_FUNC: &str = "DoodadFuncItemChangerUiOpen";
const REQUIRE_QUEST_FUNC: &str = "DoodadFuncRequireQuest";
/// `Doodad.ItemChange.CookingSuppliesPhase`: the cooking event's supply cabinet gives every
/// option its own skill with effect index 0, selected by `skill_id`.
const COOKING_SUPPLIES_PHASE: u32 = 30870;

fn lock(container: &ContainerRef) -> MutexGuard<'_, ItemContainer> {
    container.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `DoodadItemChangeEffect.GetInteractionError(SkillResult)`.
pub fn interaction_error(result: u8) -> i16 {
    match result {
        skill_result::NEED_REAGENT => error_message::NOT_ENOUGH_REQUIRED_ITEM,
        skill_result::NO_PERM => error_message::INTERACTION_PERMISSION_DENY,
        skill_result::TOO_FAR_RANGE => error_message::TOO_FAR_AWAY,
        _ => error_message::NO_INTERACTION_AVAILABLE,
    }
}

/// `Doodad.FindItemChange(skillId, index)`. `skill_id != 0` selects an option by its skill id
/// (the cooking supplies cabinet gives every option its own skill at index 0).
fn find_item_change(
    data: &DoodadData,
    func_group_id: u32,
    skill_id: u32,
    index: i32,
) -> Option<DoodadFuncItemChanger> {
    if index < 0 {
        return None;
    }
    let select_by_skill = skill_id != 0 && func_group_id == COOKING_SUPPLIES_PHASE && index == 0;
    let mut position = 0i32;
    for func in data.phase_funcs(func_group_id) {
        if func.func_type != ITEM_CHANGER_FUNC {
            continue;
        }
        if position != index && !select_by_skill {
            position += 1;
            continue;
        }
        position += 1;
        if let Some(FuncTemplate::ItemChanger(option)) =
            data.phase_func_template(func.func_id, &func.func_type)
        {
            if skill_id == 0 || option.skill_id == skill_id {
                return Some(option.clone());
            }
        }
        if !select_by_skill {
            continue;
        }
    }
    None
}

/// `Doodad.CanUseItemChangeMenu(player)`.
fn can_use_item_change_menu(server: &GameServer, doodad: &DoodadRef, player: &PlayerRef) -> bool {
    let data = &server.game_data.systems.npcs.doodad;
    let (func_group_id, owner_type, owner_id, owner_db_id) = {
        let d = doodad.data();
        (d.func_group_id, d.owner_type, d.owner_id, d.owner_db_id)
    };
    let mut permission = u32::MAX;
    for func in data.funcs_for_group(func_group_id) {
        if func.func_type != ITEM_CHANGER_MENU_FUNC {
            continue;
        }
        permission = func.perm_id;
        break;
    }
    // `Doodad.AllowedToInteract` is the `GameObject` base (`true`); the public/owner rules of
    // the item-change menu go through `permission` and the owner checks below.
    if permission > 1 {
        return false;
    }
    if owner_type == doodad_owner_type::HOUSING {
        let Some(house) = crate::systems::npcs::hooks::house_by_db_id(server, owner_db_id) else {
            return false;
        };
        if !crate::systems::housing::allowed_to_interact(server, &house, player) {
            return false;
        }
    }
    if permission == 1
        && owner_type == doodad_owner_type::CHARACTER
        && owner_id != player.character_id
    {
        return false;
    }
    for phase_func in data.phase_funcs(func_group_id) {
        if phase_func.func_type != REQUIRE_QUEST_FUNC {
            continue;
        }
        let Some(FuncTemplate::RequireQuest(requirement)) =
            data.phase_func_template(phase_func.func_id, &phase_func.func_type)
        else {
            return false;
        };
        if !crate::systems::quests::events::has_quest(player, requirement.quest_id) {
            return false;
        }
    }
    true
}

/// `Doodad.CheckItemChange(player, skill, index)`. `Err` is a `SkillResult` byte.
pub fn check_item_change(
    server: &GameServer,
    player: &PlayerRef,
    doodad: &DoodadRef,
    skill: &SkillTemplate,
    index: i32,
) -> Result<DoodadFuncItemChanger, u8> {
    let player_obj = WorldObject::from(player);
    let doodad_obj = WorldObject::from(doodad);
    let invalid_target = || Err(skill_result::INVALID_TARGET);
    let (deleted, despawn_ms, visible, instance_id, func_group_id) = {
        let d = doodad.data();
        (
            d.phase.deleted,
            d.phase.despawn_ms,
            doodad.is_visible(),
            d.transform.instance_id,
            d.func_group_id,
        )
    };
    if deleted
        || despawn_ms != 0
        || server
            .systems
            .npcs
            .spawns
            .despawn_field(doodad.obj_id)
            .is_some()
        || !visible
    {
        return invalid_target();
    }
    let Some(player_world) = world_of(server, &player_obj) else {
        return invalid_target();
    };
    let Some(doodad_world) = world_of(server, &doodad_obj) else {
        return invalid_target();
    };
    if !std::sync::Arc::ptr_eq(&player_world, &doodad_world)
        || player_obj.transform().instance_id != instance_id
    {
        return invalid_target();
    }
    let data = &server.game_data.systems.npcs.doodad;
    let Some(option) = find_item_change(data, func_group_id, skill.id, index) else {
        return Err(skill_result::INVALID_SKILL);
    };
    if option.item_id == 0
        || option.item_count <= 0
        || option.next_phase <= 0
        || option.next_phase as u32 == func_group_id
    {
        return Err(skill_result::INVALID_SKILL);
    }
    let distance = distance_to(
        server,
        &Target::Obj(player_obj),
        &Target::Obj(doodad_obj),
        true,
    );
    if distance > skill.max_range as f32 {
        return Err(skill_result::TOO_FAR_RANGE);
    }
    if !can_use_item_change_menu(server, doodad, player) {
        return Err(skill_result::NO_PERM);
    }
    Ok(option)
}

/// `Doodad.ResolveItemChangeSkill(player, index, out skill)`: the `CSItemChangerPacket`
/// selection check before the option skill is cast.
pub fn resolve_item_change_skill(
    server: &GameServer,
    player: &PlayerRef,
    doodad: &DoodadRef,
    index: i32,
) -> Result<std::sync::Arc<SkillTemplate>, u8> {
    let data = &server.game_data.systems.npcs.doodad;
    let func_group_id = doodad.data().func_group_id;
    let Some(selected) = find_item_change(data, func_group_id, 0, index) else {
        return Err(skill_result::INVALID_SKILL);
    };
    let Some(skill) = server
        .game_data
        .systems
        .skills
        .skill(selected.skill_id)
        .cloned()
    else {
        return Err(skill_result::INVALID_SKILL);
    };
    let skills = &server.game_data.systems.skills;
    for effect in &skill.effects {
        let Some((kind, id)) = effect.template else {
            continue;
        };
        let Some(EffectTemplate::DoodadItemChange(change)) = skills.effect(kind, id) else {
            continue;
        };
        let option = check_item_change(server, player, doodad, &skill, change.idx)?;
        if option.id != selected.id {
            return Err(skill_result::INVALID_SKILL);
        }
        let bag = Inv::of(player).bag();
        let available = lock(&bag).items_by_template(selected.item_id, -1).1;
        if available < selected.item_count {
            return Err(skill_result::NEED_REAGENT);
        }
        return Ok(skill);
    }
    Err(skill_result::INVALID_SKILL)
}

/// `Doodad.ApplyItemChange(player, skill, index)`.
pub fn apply_item_change(
    server: &GameServer,
    player: &PlayerRef,
    doodad: &DoodadRef,
    skill: &SkillTemplate,
    index: i32,
) -> u8 {
    let Some(_operation) = phase::Operation::enter(doodad) else {
        return skill_result::INVALID_TARGET;
    };
    let option = match check_item_change(server, player, doodad, skill, index) {
        Ok(option) => option,
        Err(result) => return result,
    };
    let mut txn = ItemTxn::begin(server);
    let inv = Inv::of(player);
    let bag = inv.bag();
    let consumed = {
        let mut g = lock(&bag);
        let available = g.items_by_template(option.item_id, -1).1;
        if available < option.item_count {
            drop(g);
            drop(txn);
            return skill_result::NEED_REAGENT;
        }
        g.consume_item(
            task_type::DOODAD_ITEM_CHANGER,
            option.item_id,
            option.item_count,
            None,
            &mut txn.env,
        )
    };
    drop(txn);
    if consumed != option.item_count {
        return skill_result::NEED_REAGENT;
    }
    {
        let mut d = doodad.data();
        d.phase.list_group_id.clear();
        d.phase.to_next_phase = false;
    }
    if let Some(ctx) = super::runtime::DoodadCtx::of(server, doodad) {
        phase::do_change_phase(&ctx, Some(&WorldObject::from(player)), option.next_phase);
    }
    skill_result::SUCCESS
}

/// `DoodadItemChangeEffect.Apply`.
pub fn apply_effect(server: &GameServer, effect: &DoodadItemChangeEffect, args: &EffectArgs<'_>) {
    let Some(player) = args.caster.as_ref().and_then(WorldObject::as_player) else {
        return;
    };
    let Some(skill) = args.source.skill() else {
        return;
    };
    let result = match args
        .target
        .as_obj()
        .and_then(WorldObject::as_doodad)
        .cloned()
    {
        Some(doodad) => apply_item_change(server, player, &doodad, &skill.template, effect.idx),
        None => skill_result::INVALID_TARGET,
    };
    if result == skill_result::SUCCESS {
        return;
    }
    {
        let mut state = skill.state();
        state.cancelled = true;
        state.effect_cancelled = true;
    }
    crate::systems::economy::inventory::send_error_message(
        player,
        interaction_error(result),
        0,
        true,
    );
}

/// `SkillAuthority.CheckUnit`'s `DoodadItemChangeEffect` rule: a Unit cast whose skill carries
/// the effect is validated against the doodad's item-change menu (`Some(result)` stops the
/// authority check with that result, `None` = no such effect).
pub fn authority_check(
    server: &GameServer,
    player: &PlayerRef,
    template: &SkillTemplate,
    target_caster: &SkillCastTarget,
) -> Option<u8> {
    let skills = &server.game_data.systems.skills;
    for effect in &template.effects {
        let Some((kind, id)) = effect.template else {
            continue;
        };
        let Some(EffectTemplate::DoodadItemChange(change)) = skills.effect(kind, id) else {
            continue;
        };
        let result = match *target_caster {
            SkillCastTarget::Doodad(obj_id) => world_of(server, &WorldObject::from(player))
                .and_then(|world| world.doodad(obj_id))
                .map_or(Err(skill_result::INVALID_TARGET), |doodad| {
                    check_item_change(server, player, &doodad, template, change.idx)
                }),
            _ => Err(skill_result::INVALID_TARGET),
        };
        return Some(match result {
            Ok(_) => skill_result::SUCCESS,
            Err(result) => result,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::items::ItemTemplate;
    use crate::data::GameData;
    use crate::models::doodad::Doodad;
    use crate::systems::skills::data::{EffectKind, SkillEffect};
    use crate::systems::skills::state::SkillRun;
    use crate::systems::skills::types::{ApplicationMethod, SkillCaster, SkillObject};
    use crate::test_support::{spawn_player, test_character, test_server_with, TestClient};
    use crate::world::Entity;

    use super::super::data::DoodadData;
    use super::super::templates::{DoodadFunc, DoodadFuncGroups, DoodadPhaseFunc, DoodadTemplate};

    const PLOT: u32 = 5001;
    const START_GROUP: u32 = 24993;
    const NEXT_GROUP: u32 = 24994;
    const CUCUMBER_GROUP: u32 = 25890;
    const SEED: u32 = 15659;
    const CUCUMBER: u32 = 15664;
    const SEED_SKILL: u32 = 29236;
    const CUCUMBER_SKILL: u32 = 29237;
    const SEED_EFFECT: u32 = 46426;
    const CUCUMBER_EFFECT: u32 = 46428;

    fn doodad_data(menu_perm: u32) -> DoodadData {
        let mut data = DoodadData::default();
        let groups = [(START_GROUP, 1u32), (NEXT_GROUP, 2), (CUCUMBER_GROUP, 2)];
        let mut tpl = DoodadTemplate {
            id: PLOT,
            ..DoodadTemplate::default()
        };
        for (id, kind) in groups {
            let g = DoodadFuncGroups {
                id,
                almighty: PLOT,
                group_kind_id: kind,
                ..DoodadFuncGroups::default()
            };
            tpl.func_groups.push(g.clone());
            data.all_func_groups_index
                .insert(id, data.all_func_groups.len());
            data.all_func_groups.push(g);
        }
        data.template_order.push(PLOT);
        data.templates.insert(PLOT, tpl);
        // `DoodadFuncItemChangerUiOpen` in the start group grants the menu (permission 0).
        let menu = DoodadFunc {
            group_id: START_GROUP,
            func_id: 1,
            func_key: 1,
            func_type: ITEM_CHANGER_MENU_FUNC.into(),
            perm_id: menu_perm,
            ..DoodadFunc::default()
        };
        data.funcs_by_id.insert(1, menu.clone());
        data.funcs_by_groups
            .entry(START_GROUP)
            .or_default()
            .push(menu);
        data.func_templates
            .entry(ITEM_CHANGER_MENU_FUNC.into())
            .or_default();
        for (id, item, next, skill) in [
            (1u32, SEED, NEXT_GROUP as i32, SEED_SKILL),
            (2, CUCUMBER, CUCUMBER_GROUP as i32, CUCUMBER_SKILL),
        ] {
            data.phase_func_templates
                .entry(ITEM_CHANGER_FUNC.into())
                .or_default()
                .insert(
                    id,
                    FuncTemplate::ItemChanger(DoodadFuncItemChanger {
                        id,
                        next_phase: next,
                        item_id: item,
                        item_count: 50,
                        skill_id: skill,
                    }),
                );
            data.phase_funcs
                .entry(START_GROUP)
                .or_default()
                .push(DoodadPhaseFunc {
                    group_id: START_GROUP,
                    func_id: id,
                    func_type: ITEM_CHANGER_FUNC.into(),
                });
        }
        data
    }

    fn data(menu_perm: u32) -> GameData {
        let mut d = GameData::empty();
        d.items
            .templates
            .insert(SEED, ItemTemplate::plain(SEED, 100));
        d.items
            .templates
            .insert(CUCUMBER, ItemTemplate::plain(CUCUMBER, 100));
        for (skill_id, effect_id, idx) in [
            (SEED_SKILL, SEED_EFFECT, 0),
            (CUCUMBER_SKILL, CUCUMBER_EFFECT, 1),
        ] {
            d.systems.skills.add_effect(
                EffectKind::DoodadItemChangeEffect,
                EffectTemplate::DoodadItemChange(DoodadItemChangeEffect { id: effect_id, idx }),
                effect_id,
            );
            let mut skill = crate::systems::skills::tests::skill_template(skill_id);
            skill.target_type = crate::systems::skills::types::SkillTargetType::Doodad as i32;
            skill.max_range = 4;
            skill.effects.push(SkillEffect {
                effect_id,
                template: Some((EffectKind::DoodadItemChangeEffect, effect_id)),
                weight: 0,
                start_level: 0,
                end_level: 255,
                friendly: true,
                non_friendly: true,
                target_buff_tag_id: 0,
                target_no_buff_tag_id: 0,
                source_buff_tag_id: 0,
                source_no_buff_tag_id: 0,
                chance: 100,
                front: false,
                back: false,
                target_npc_tag_id: 0,
                application_method: ApplicationMethod::Target as u32,
                consume_source_item: false,
                consume_item_id: 0,
                consume_item_count: 1,
                always_hit: true,
                item_set_id: 0,
                interaction_success_hit: false,
                ..SkillEffect::default()
            });
            d.systems.skills.add_skill(skill);
        }
        d.systems.npcs.doodad = doodad_data(menu_perm);
        d
    }

    struct Fx {
        server: std::sync::Arc<GameServer>,
        client: TestClient,
        player: PlayerRef,
        doodad: DoodadRef,
    }

    fn fx_with(menu_perm: u32) -> Fx {
        let server = std::sync::Arc::new(test_server_with(data(menu_perm)));
        server.set_self();
        crate::systems::skills::bind(&server);
        let mut client = TestClient::new(&server, 1, 1001);
        let mut c = test_character(1, "Player", 100.0, 100.0);
        c.unit.hp = 1000;
        c.unit.max_hp = 1000;
        let player = spawn_player(&server, &client, c, 0x100);
        client.conn.active_char = Some(player.clone());
        client.drain_untagged();
        let mut d = Doodad::new(PLOT);
        d.func_group_id = START_GROUP;
        d.transform.set_xyz(101.0, 100.0, 100.0);
        d.owner_type = doodad_owner_type::SYSTEM;
        let doodad = Entity::new(0x300, d);
        server
            .world
            .world(0)
            .expect("world 0")
            .spawn(&doodad, &server.view_ctx());
        Fx {
            server,
            client,
            player,
            doodad,
        }
    }

    fn make_fx() -> Fx {
        fx_with(0)
    }

    fn give(fx: &Fx, template: u32, count: i32, slot: i32) -> u64 {
        let item = fx
            .server
            .items
            .create(
                template,
                count,
                0,
                1,
                &fx.server.game_data.items,
                &fx.server.ids.item,
                0,
            )
            .expect("item");
        let id = item.id;
        let bag = Inv::of(&fx.player).bag();
        lock(&bag)
            .add_new_item(item, slot, &fx.server.game_data.items)
            .expect("add item");
        id
    }

    fn item_count(fx: &Fx, id: u64) -> Option<i32> {
        let bag = Inv::of(&fx.player).bag();
        let count = lock(&bag).get_item_by_id(id).map(|i| i.count);
        count
    }

    fn cast(fx: &Fx, skill_id: u32) -> (u8, u32) {
        let template = fx
            .server
            .game_data
            .systems
            .skills
            .skill(skill_id)
            .expect("skill")
            .clone();
        let skill = SkillRun::new(template, 1);
        let mut target = SkillCastTarget::Doodad(fx.doodad.obj_id);
        crate::systems::skills::skill::use_skill(
            &fx.server,
            &skill,
            &WorldObject::from(&fx.player),
            SkillCaster::Unit(fx.player.obj_id),
            &mut target,
            Some(SkillObject::None),
            false,
        )
    }

    #[tokio::test]
    async fn resolve_item_change_skill_checks_the_selected_option_and_material() {
        let fx = make_fx();
        let seed = give(&fx, SEED, 50, 0);
        let cucumber = give(&fx, CUCUMBER, 50, 1);
        let skill =
            resolve_item_change_skill(&fx.server, &fx.player, &fx.doodad, 0).expect("option 0");
        assert_eq!(skill.id, SEED_SKILL);
        assert_eq!(
            resolve_item_change_skill(&fx.server, &fx.player, &fx.doodad, 1)
                .expect("option 1")
                .id,
            CUCUMBER_SKILL
        );
        assert_eq!(
            resolve_item_change_skill(&fx.server, &fx.player, &fx.doodad, 2).unwrap_err(),
            skill_result::INVALID_SKILL
        );
        assert_eq!(
            resolve_item_change_skill(&fx.server, &fx.player, &fx.doodad, -1).unwrap_err(),
            skill_result::INVALID_SKILL
        );
        assert_eq!(item_count(&fx, seed), Some(50));
        assert_eq!(item_count(&fx, cucumber), Some(50));

        // Missing requirement: the option is valid but the bag lacks 50 seeds.
        let fx2 = make_fx();
        let seed2 = give(&fx2, SEED, 49, 0);
        assert_eq!(
            resolve_item_change_skill(&fx2.server, &fx2.player, &fx2.doodad, 0).unwrap_err(),
            skill_result::NEED_REAGENT
        );
        assert_eq!(item_count(&fx2, seed2), Some(49));
    }

    #[tokio::test]
    async fn selecting_the_second_seed_consumes_only_its_item_and_changes_phase_once() {
        let fx = make_fx();
        let potato = give(&fx, SEED, 51, 0);
        let cucumber = give(&fx, CUCUMBER, 51, 1);
        let (result, _) = cast(&fx, CUCUMBER_SKILL);
        assert_eq!(result, skill_result::SUCCESS);
        assert_eq!(fx.doodad.data().func_group_id, CUCUMBER_GROUP);
        assert_eq!(item_count(&fx, cucumber), Some(1));
        assert_eq!(item_count(&fx, potato), Some(51));

        // The phase no longer offers the option: the authority check refuses it before the
        // item is touched.
        let (result, _) = cast(&fx, CUCUMBER_SKILL);
        assert_eq!(result, skill_result::INVALID_SKILL);
        assert_eq!(fx.doodad.data().func_group_id, CUCUMBER_GROUP);
        assert_eq!(item_count(&fx, cucumber), Some(1));
    }

    #[tokio::test]
    async fn insufficient_materials_leave_the_plot_and_bag_untouched() {
        let fx = make_fx();
        let seed = give(&fx, SEED, 49, 0);
        let _ = cast(&fx, SEED_SKILL);
        assert_eq!(fx.doodad.data().func_group_id, START_GROUP);
        assert_eq!(item_count(&fx, seed), Some(49));
    }

    #[tokio::test]
    async fn a_foreign_owned_menu_with_permission_denies_the_selection() {
        let fx = fx_with(1);
        {
            let mut d = fx.doodad.data();
            d.owner_type = doodad_owner_type::CHARACTER;
            d.owner_id = 17;
        }
        let _seed = give(&fx, SEED, 51, 0);
        let (result, _) = cast(&fx, SEED_SKILL);
        assert_eq!(result, skill_result::NO_PERM);
        assert_eq!(fx.doodad.data().func_group_id, START_GROUP);
    }
}
