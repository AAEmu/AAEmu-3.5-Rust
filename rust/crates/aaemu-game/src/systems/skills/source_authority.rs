//! Source checks for plain player casts that have no ability, item caster or vehicle caster.

use crate::models::container::slot_type;
use crate::server::GameServer;
use crate::systems::economy::inventory::Inv;
use crate::world::{PlayerRef, WorldObject};

use super::data::SkillTemplate;
use super::types::{SkillCastTarget, SkillTargetType};

pub(super) fn allows_start(
    server: &GameServer,
    player: &PlayerRef,
    skill: &SkillTemplate,
    target: SkillCastTarget,
) -> bool {
    let Some(sources) = server.game_data.skills.client_context(skill.id) else {
        return true;
    };
    if sources.context_free {
        return true;
    }

    if !sources.buffs.is_empty()
        && (player
            .data()
            .unit
            .buffs
            .effects
            .iter()
            .any(|buff| !buff.is_ended() && sources.buffs.contains(&buff.template.id))
            || (super::glider::is_glider_fold_skill(skill)
                && super::glider::has_gliding_buff(server, &WorldObject::from(player))))
    {
        return true;
    }

    if sources.items.iter().any(|&item| {
        // An item that pays for its skill must use the item-caster path.
        server
            .game_data
            .items
            .template(item)
            .is_some_and(|t| !t.use_skill_as_reagent)
            && [slot_type::INVENTORY, slot_type::EQUIPMENT]
                .into_iter()
                .any(|slot| Inv::of(player).items_count_in(slot, item, -1) > 0)
    }) {
        return true;
    }

    if sources.craft && pending_craft_matches(server, player, skill.id, target) {
        return true;
    }

    if sources.doodad && phase_offers_skill(server, player, skill, target) {
        return true;
    }

    if target_offers_skill(server, player, skill, target) {
        return true;
    }

    if sources.quest
        && !sources.quest_components.is_empty()
        && crate::systems::quests::events::has_active_component(
            player,
            &server.game_data.systems.quests,
            &sources.quest_components,
        )
    {
        return true;
    }

    // Reverse references can describe actions taken by the world or the quest engine.
    // The runtime may also have missed a client-side quest transition or an indirect doodad cast.
    if sources.quest
        || sources.other_context
        || (sources.doodad && skill.target_type != SkillTargetType::Doodad as i32)
    {
        return allow_uncertain(server, player, skill.id, "player source");
    }
    allow_missing(server, player, skill.id, "player source")
}

/// 3.5 `SkillAuthority.IsClientCommand`: skills the client may send without a learned or
/// data-sourced connection, provided the target shape matches.
pub(super) fn is_client_command(
    sender_obj_id: u32,
    target: SkillCastTarget,
    skill_id: u32,
) -> bool {
    match skill_id {
        30_666 => matches!(target, SkillCastTarget::Item { .. }),
        17_063 | 26_152 | 31_602 | 31_603 | 32_189 | 33_995 => {
            matches!(target, SkillCastTarget::Unit(id) if id == sender_obj_id)
        }
        _ => false,
    }
}

fn pending_craft_matches(
    server: &GameServer,
    player: &PlayerRef,
    skill_id: u32,
    target: SkillCastTarget,
) -> bool {
    craft_matches(
        server.systems.economy.craft.state(player.character_id),
        &server.game_data.systems.economy.craft,
        player.obj_id,
        skill_id,
        target,
    )
}

fn craft_matches(
    state: crate::systems::economy::craft::CraftState,
    recipes: &crate::systems::economy::craft_data::CraftData,
    player_obj: u32,
    skill_id: u32,
    target: SkillCastTarget,
) -> bool {
    state.is_crafting
        && state.count > 0
        && state
            .current_craft
            .and_then(|id| recipes.craft(id))
            .is_some_and(|craft| craft.skill_id == skill_id)
        && if state.doodad_id == 0 {
            matches!(target, SkillCastTarget::Unit(id) if id == 0 || id == player_obj)
        } else {
            target == SkillCastTarget::Doodad(state.doodad_id)
        }
}

/// 3.5 `SkillAuthority.CheckUnit` target offers: `UnitOffers` for an NPC, mate, slave, house
/// or shipyard target, and `DoodadOffers` for a doodad target.
pub(super) fn target_offers_skill(
    server: &GameServer,
    player: &PlayerRef,
    skill: &SkillTemplate,
    target: SkillCastTarget,
) -> bool {
    let caster = WorldObject::from(player);
    let Some(world) = super::geometry::world_of(server, &caster) else {
        return false;
    };
    let id = match target {
        SkillCastTarget::Doodad(_) => {
            return phase_offers_skill(server, player, skill, target);
        }
        SkillCastTarget::Unit(id) => id,
        _ => return false,
    };
    if world.doodad(id).is_some() {
        return phase_offers_skill(server, player, skill, SkillCastTarget::Doodad(id));
    }
    let Some(object) = world.unit(id) else {
        return false;
    };
    unit_offers_skill(server, player, skill.id, &object)
}

/// 3.5 `SkillAuthority.UnitOffers` (+ the building build-step/launch/demolish rules).
fn unit_offers_skill(
    server: &GameServer,
    player: &PlayerRef,
    skill_id: u32,
    target: &WorldObject,
) -> bool {
    match target {
        WorldObject::Npc(npc) => {
            let template_id = npc.data().unit.template_id;
            let data = &server.game_data.systems.npcs.npc;
            let Some(template) = data.template(template_id) else {
                return false;
            };
            let interaction = template.npc_interaction_set_id > 0
                && data
                    .interactions
                    .get(&template.npc_interaction_set_id)
                    .is_some_and(|skills| skills.contains(&skill_id));
            interaction
                || crate::systems::npcs::npc::packets::interaction_option(template) == skill_id
                || skill_id == 12_081 && template.skill_trainer
                || skill_id == 12_085 && template.teleporter
        }
        WorldObject::Mate(mate) => {
            let owner_obj_id = mate.data().owner_obj_id;
            skill_id == crate::systems::npcs::npc::packets::skills_enum::SLAVE_MOUNTING
                || owner_obj_id == player.obj_id && skill_id == 13_719
        }
        WorldObject::Slave(slave) => {
            let template_id = slave.data().unit.template_id;
            server
                .game_data
                .skills
                .is_slave_interaction(template_id, skill_id)
        }
        WorldObject::House(house) => {
            let (owner_id, step) = {
                let h = house.data();
                (h.unit.owner_id, h.current_step)
            };
            const HOUSE_DEMOLISH_SKILL: u32 = 12_945;
            if owner_id == player.character_id
                && (skill_id == HOUSE_DEMOLISH_SKILL
                    || server.game_data.skills.is_housing_rebuild_skill(skill_id))
            {
                return true;
            }
            step >= 0
                && crate::systems::housing::manager::template_of(server, house)
                    .and_then(|t| t.build_steps.get(&step))
                    .is_some_and(|s| s.skill_id == skill_id)
                && crate::systems::housing::allowed_to_interact(server, house, player)
        }
        WorldObject::Shipyard(shipyard) => {
            if crate::systems::vehicles::shipyards::current_step_template(server, shipyard)
                == Some(skill_id)
            {
                return true;
            }
            if skill_id == crate::systems::vehicles::shipyards::LAUNCH_SKILL_ID {
                let (current_step, step, owner_id, owner_name) = {
                    let s = shipyard.data();
                    (
                        s.current_step,
                        s.data.step,
                        s.data.kind2,
                        s.data.owner_name.clone(),
                    )
                };
                let is_owner = if owner_id != 0 {
                    owner_id == player.character_id
                } else {
                    owner_name == player.data().unit.name
                };
                return current_step == -1 && step != 1000 && is_owner;
            }
            false
        }
        _ => false,
    }
}

fn phase_offers_skill(
    server: &GameServer,
    player: &PlayerRef,
    skill: &SkillTemplate,
    target: SkillCastTarget,
) -> bool {
    let SkillCastTarget::Doodad(id) = target else {
        return false;
    };
    let caster = WorldObject::from(player);
    super::geometry::world_of(server, &caster)
        .and_then(|world| world.doodad(id))
        .is_some_and(|doodad| {
            let (group, owner_id) = {
                let d = doodad.data();
                (d.func_group_id, d.owner_id)
            };
            // Normal skill validation checks this target's range and gathering requirements.
            server.game_data.systems.npcs.doodad.phase_offers_skill(
                group,
                skill.id,
                owner_id,
                player.character_id,
            )
        })
}

/// A start whose source the server checked and found missing: refused unless the operator
/// switched the checks to audit-only.
pub(super) fn allow_missing(
    server: &GameServer,
    player: &PlayerRef,
    skill_id: u32,
    source: &'static str,
) -> bool {
    let enforced = server.config.world.enforce_client_source_checks;
    tracing::debug!(target: "sus", character = player.character_id, skill_id, source, enforced,
        "Client cast source is missing");
    !enforced
}

pub(super) fn allow_uncertain(
    server: &GameServer,
    player: &PlayerRef,
    skill_id: u32,
    source: &'static str,
) -> bool {
    let enforced = server.config.world.enforce_uncertain_skill_sources;
    tracing::debug!(target: "sus", character = player.character_id, skill_id, source, enforced,
        "Client cast source could not be confirmed");
    !enforced
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::skills::{BuffKind, BuffTemplate, ClientSkillSources};
    use crate::data::GameData;
    use crate::models::buff::{Buff, SkillCaster};
    use crate::models::doodad::Doodad;
    use crate::systems::economy::craft::CraftState;
    use crate::systems::economy::craft_data::{Craft, CraftData};
    use crate::systems::npcs::doodad::templates::DoodadFunc;
    use crate::test_support::{spawn_player, test_character, test_server_with, TestClient};
    use crate::world::{now_ms, Entity};

    const SKILL: u32 = 31_000;

    #[tokio::test]
    async fn buff_source_must_be_active() {
        let mut data = GameData::empty();
        let grant = BuffTemplate::simple(41_000, BuffKind::Good);
        data.skills.set_client_context(
            SKILL,
            ClientSkillSources {
                buffs: vec![grant.id],
                ..Default::default()
            },
        );
        let server = test_server_with(data);
        let client = TestClient::new(&server, 1, 1);
        let player = spawn_player(
            &server,
            &client,
            test_character(1, "Caster", 100.0, 100.0),
            0x100,
        );
        let skill = super::super::tests::skill_template(SKILL);
        let target = SkillCastTarget::Unit(player.obj_id);
        assert!(!allows_start(&server, &player, &skill, target));
        // Audit-only mode lets the same start through.
        server
            .config
            .update(|c| c.world.enforce_client_source_checks = false);
        assert!(allows_start(&server, &player, &skill, target));
        server
            .config
            .update(|c| c.world.enforce_client_source_checks = true);

        player.data().unit.buffs.effects.push(Buff::new(
            grant,
            SkillCaster {
                kind: 0,
                obj_id: player.obj_id,
            },
            None,
            now_ms(),
        ));
        assert!(allows_start(&server, &player, &skill, target));
    }

    #[tokio::test]
    async fn doodad_source_must_be_on_the_target_phase() {
        let mut data = GameData::empty();
        data.skills.set_client_context(
            SKILL,
            ClientSkillSources {
                doodad: true,
                ..Default::default()
            },
        );
        data.systems.npcs.doodad.funcs_by_groups.insert(
            3,
            vec![DoodadFunc {
                skill_id: SKILL,
                ..Default::default()
            }],
        );
        let server = test_server_with(data);
        let client = TestClient::new(&server, 1, 1);
        let player = spawn_player(
            &server,
            &client,
            test_character(1, "Caster", 100.0, 100.0),
            0x100,
        );
        let mut skill = super::super::tests::skill_template(SKILL);
        skill.target_type = SkillTargetType::Doodad as i32;
        let mut doodad = Doodad::new(2);
        doodad.transform.set_xyz(102.0, 100.0, 100.0);
        let doodad = Entity::new(0x200, doodad);
        let target = SkillCastTarget::Doodad(doodad.obj_id);
        assert!(!allows_start(&server, &player, &skill, target));
        server
            .world
            .world(0)
            .unwrap()
            .spawn(&doodad, &server.view_ctx());
        assert!(!allows_start(&server, &player, &skill, target));
        doodad.data().func_group_id = 3;
        assert!(allows_start(&server, &player, &skill, target));
    }

    #[tokio::test]
    async fn doodad_35_skill_less_action_map_authorizes_cast() {
        use crate::systems::npcs::doodad::templates::{DoodadFuncButcher, FuncTemplate};

        let mut data = GameData::empty();
        for id in [10_212u32, 10_213] {
            data.skills.set_client_context(
                id,
                ClientSkillSources {
                    doodad: true,
                    ..Default::default()
                },
            );
        }
        data.systems.npcs.doodad.funcs_by_groups.insert(
            3,
            vec![DoodadFunc {
                func_id: 1,
                func_type: "DoodadFuncButcher".into(),
                skill_id: 0,
                ..Default::default()
            }],
        );
        data.systems
            .npcs
            .doodad
            .func_templates
            .entry("DoodadFuncButcher".into())
            .or_default()
            .insert(1, FuncTemplate::Butcher(DoodadFuncButcher::default()));
        let server = test_server_with(data);
        let client = TestClient::new(&server, 1, 1);
        let player = spawn_player(
            &server,
            &client,
            test_character(1, "Caster", 100.0, 100.0),
            0x100,
        );
        let mut butcher = super::super::tests::skill_template(10_212);
        butcher.target_type = SkillTargetType::Doodad as i32;
        let mut other = super::super::tests::skill_template(10_213);
        other.target_type = SkillTargetType::Doodad as i32;
        let mut doodad = Doodad::new(2);
        doodad.transform.set_xyz(102.0, 100.0, 100.0);
        doodad.func_group_id = 3;
        let doodad = Entity::new(0x200, doodad);
        server
            .world
            .world(0)
            .unwrap()
            .spawn(&doodad, &server.view_ctx());
        let target = SkillCastTarget::Doodad(doodad.obj_id);
        assert!(
            allows_start(&server, &player, &butcher, target),
            "3.5 Butcher accepts implicit skill 10212"
        );
        assert!(
            !allows_start(&server, &player, &other, target),
            "10213 is not offered by the Butcher action map"
        );
    }

    #[tokio::test]
    async fn shared_item_source_must_be_in_the_bag_or_equipped() {
        let mut data = GameData::empty();
        const ITEM: u32 = 22;
        data.items
            .templates
            .insert(ITEM, crate::data::items::ItemTemplate::plain(ITEM, 1));
        data.skills.set_client_context(
            SKILL,
            ClientSkillSources {
                items: vec![ITEM],
                ..Default::default()
            },
        );
        let server = test_server_with(data);
        let client = TestClient::new(&server, 1, 1);
        let player = spawn_player(
            &server,
            &client,
            test_character(1, "Caster", 100.0, 100.0),
            0x100,
        );
        let skill = super::super::tests::skill_template(SKILL);
        let target = SkillCastTarget::Unit(player.obj_id);
        let item = crate::models::item::Item {
            id: 5,
            template_id: ITEM,
            count: 1,
            slot: 0,
            owner_id: 1,
            slot_type: slot_type::BANK,
            ..crate::models::item::Item::new(1)
        };
        player
            .data()
            .inventory
            .warehouse()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .items
            .push(item.clone());
        assert!(!allows_start(&server, &player, &skill, target));
        let item = player
            .data()
            .inventory
            .warehouse()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .items
            .pop()
            .unwrap();
        player
            .data()
            .inventory
            .bag()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .items
            .push(crate::models::item::Item {
                slot_type: slot_type::INVENTORY,
                ..item
            });
        assert!(allows_start(&server, &player, &skill, target));
    }

    #[test]
    fn craft_source_must_match_the_pending_recipe_and_station() {
        let mut recipes = CraftData::default();
        recipes.crafts.insert(
            1,
            Craft {
                id: 1,
                skill_id: SKILL,
                ..Default::default()
            },
        );
        let station = SkillCastTarget::Doodad(14);
        let mut pending = CraftState::default();
        assert!(!craft_matches(pending, &recipes, 10, SKILL, station));
        pending.count = 1;
        pending.current_craft = Some(1);
        pending.doodad_id = 14;
        pending.is_crafting = true;
        assert!(!craft_matches(pending, &recipes, 10, SKILL + 1, station));
        assert!(!craft_matches(
            pending,
            &recipes,
            10,
            SKILL,
            SkillCastTarget::Doodad(15)
        ));
        assert!(craft_matches(pending, &recipes, 10, SKILL, station));
    }

    #[test]
    fn client_command_requires_the_exact_target_shape() {
        let self_id = 0x100;
        assert!(is_client_command(
            self_id,
            SkillCastTarget::Item {
                obj_id: self_id,
                id: 1,
                type1: 0,
                type2: 0,
            },
            30_666
        ));
        assert!(!is_client_command(
            self_id,
            SkillCastTarget::Unit(self_id),
            30_666
        ));
        for id in [17_063, 26_152, 31_602, 31_603, 32_189, 33_995] {
            assert!(is_client_command(
                self_id,
                SkillCastTarget::Unit(self_id),
                id
            ));
            assert!(!is_client_command(
                self_id,
                SkillCastTarget::Unit(self_id + 1),
                id
            ));
            assert!(!is_client_command(
                self_id,
                SkillCastTarget::Doodad(0x200),
                id
            ));
        }
        assert!(!is_client_command(
            self_id,
            SkillCastTarget::Unit(self_id),
            31_000
        ));
    }

    #[tokio::test]
    async fn uncertain_source_is_log_only_until_enabled() {
        let mut data = GameData::empty();
        data.skills.set_client_context(
            SKILL,
            ClientSkillSources {
                quest: true,
                quest_components: vec![7],
                ..Default::default()
            },
        );
        let quests = &mut data.systems.quests;
        quests.add_template(crate::systems::quests::templates::QuestTemplate {
            id: 2,
            ..Default::default()
        });
        let step = crate::systems::quests::model::kind::PROGRESS;
        quests.add_component(crate::systems::quests::templates::QuestComponentTemplate {
            id: 7,
            quest_id: 2,
            kind_id: step,
            ..Default::default()
        });
        let server = test_server_with(data);
        let client = TestClient::new(&server, 1, 1);
        let player = spawn_player(
            &server,
            &client,
            test_character(1, "Caster", 100.0, 100.0),
            0x100,
        );
        let skill = super::super::tests::skill_template(SKILL);
        let target = SkillCastTarget::Unit(player.obj_id);
        assert!(allows_start(&server, &player, &skill, target));
        server
            .config
            .update(|c| c.world.enforce_uncertain_skill_sources = true);
        assert!(!allows_start(&server, &player, &skill, target));
        player
            .data()
            .quests
            .active
            .push(crate::systems::quests::state::Quest::new_blank(1, 2).row());
        player.data().quests.active[0].component_id = 7;
        assert!(!allows_start(&server, &player, &skill, target));
        player.data().quests.active[0].step = step;
        assert!(allows_start(&server, &player, &skill, target));
    }

    #[tokio::test]
    async fn unit_offers_cover_npc_mate_slave_and_house_targets() {
        use crate::models::house::House;
        use crate::models::mate::Mate;
        use crate::models::slave::Slave;
        use crate::systems::npcs::npc::data::NpcTemplate;

        let mut data = GameData::empty();
        data.systems.npcs.npc.templates.insert(
            500,
            NpcTemplate {
                id: 500,
                npc_interaction_set_id: 7,
                banker: true,
                skill_trainer: true,
                teleporter: true,
                ..Default::default()
            },
        );
        data.systems.npcs.npc.interactions.insert(7, vec![9001]);
        data.skills.slave_interactions.insert((600, 9002));
        data.skills.housing_rebuild_skills.insert(9003);
        let server = test_server_with(data);
        let client = TestClient::new(&server, 1, 1);
        let player = spawn_player(
            &server,
            &client,
            test_character(1, "Caster", 100.0, 100.0),
            0x100,
        );
        let world = server.world.world(0).expect("main_world");
        let skill = |id| super::super::tests::skill_template(id);

        let npc = Entity::new(0x200, crate::models::npc::Npc::new(500));
        world.spawn(&WorldObject::from(&npc), &server.view_ctx());
        for id in [9001, 13238, 12081, 12085] {
            assert!(
                target_offers_skill(
                    &server,
                    &player,
                    &skill(id),
                    SkillCastTarget::Unit(npc.obj_id)
                ),
                "npc offers {id}"
            );
        }
        assert!(!target_offers_skill(
            &server,
            &player,
            &skill(9004),
            SkillCastTarget::Unit(npc.obj_id)
        ));

        let mut mate_data = Mate::new(1, 100);
        mate_data.owner_obj_id = player.obj_id;
        let mate = Entity::new(0x201, mate_data);
        world.spawn(&WorldObject::from(&mate), &server.view_ctx());
        for id in [12077, 13719] {
            assert!(target_offers_skill(
                &server,
                &player,
                &skill(id),
                SkillCastTarget::Unit(mate.obj_id)
            ));
        }
        let mut stranger_data = Mate::new(2, 100);
        stranger_data.owner_obj_id = 0x999;
        let stranger_mate = Entity::new(0x202, stranger_data);
        world.spawn(&WorldObject::from(&stranger_mate), &server.view_ctx());
        assert!(target_offers_skill(
            &server,
            &player,
            &skill(12077),
            SkillCastTarget::Unit(stranger_mate.obj_id)
        ));
        assert!(!target_offers_skill(
            &server,
            &player,
            &skill(13719),
            SkillCastTarget::Unit(stranger_mate.obj_id)
        ));

        let slave = Entity::new(0x203, Slave::new(1, 600));
        world.spawn(&WorldObject::from(&slave), &server.view_ctx());
        assert!(target_offers_skill(
            &server,
            &player,
            &skill(9002),
            SkillCastTarget::Unit(slave.obj_id)
        ));
        assert!(!target_offers_skill(
            &server,
            &player,
            &skill(9004),
            SkillCastTarget::Unit(slave.obj_id)
        ));

        let house = Entity::new(0x204, House::new(1, 100));
        {
            let mut h = house.data();
            h.unit.owner_id = player.character_id;
            h.current_step = -1;
        }
        world.spawn(&WorldObject::from(&house), &server.view_ctx());
        for id in [12945, 9003] {
            assert!(target_offers_skill(
                &server,
                &player,
                &skill(id),
                SkillCastTarget::Unit(house.obj_id)
            ));
        }
        house.data().unit.owner_id = 0x999;
        for id in [12945, 9003] {
            assert!(!target_offers_skill(
                &server,
                &player,
                &skill(id),
                SkillCastTarget::Unit(house.obj_id)
            ));
        }
    }

    #[tokio::test]
    async fn handler_accepts_a_skill_offered_by_the_target_npc() {
        use crate::models::npc::Npc;
        use crate::systems::npcs::npc::data::NpcTemplate;
        use crate::systems::skills::handlers::{start_skill, CSStartSkillPacket};
        use crate::systems::skills::types::{SkillCaster, SkillObject};

        let mut data = GameData::empty();
        data.systems.npcs.npc.templates.insert(
            500,
            NpcTemplate {
                id: 500,
                banker: true,
                ..Default::default()
            },
        );
        for id in [13238u32, 9999] {
            let mut t = super::super::tests::skill_template(id);
            t.target_type = 9;
            t.max_range = 5;
            t.damage_type_id = 0;
            data.systems.skills.add_skill(t);
        }
        let server = std::sync::Arc::new(test_server_with(data));
        crate::systems::skills::bind(&server);
        let mut client = TestClient::new(&server, 1, 1);
        let player = spawn_player(
            &server,
            &client,
            test_character(1, "Caster", 100.0, 100.0),
            0x100,
        );
        client.conn.active_char = Some(player.clone());
        client.drain_untagged();
        let npc = Entity::new(0x200, Npc::new(500));
        npc.data().unit.transform.set_xyz(101.0, 100.0, 100.0);
        let world = server.world.world(0).expect("main_world");
        world.spawn(&WorldObject::from(&npc), &server.view_ctx());
        let packet = |id| CSStartSkillPacket {
            skill_id: id,
            caster: SkillCaster::Unit(player.obj_id),
            target: SkillCastTarget::Unit(npc.obj_id),
            flag: 0,
            skill_object: SkillObject::None,
        };
        start_skill(&server, &mut client.conn, packet(9999));
        assert_eq!(
            player.data().unit.skill_last_used_ms,
            0,
            "an unoffered skill stays refused"
        );
        player.data().unit.skill_last_used_ms = 0;
        player.data().unit.global_cooldown_ms = 0;
        start_skill(&server, &mut client.conn, packet(13238));
        assert!(
            player.data().unit.skill_last_used_ms > 0,
            "the banker target offers 13238"
        );
    }
}
