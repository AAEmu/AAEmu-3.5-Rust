//! Authored implicit starter bindings for the client quest-start request.

use crate::server::GameServer;
use crate::world::{PlayerRef, WorldObject};

use super::events::{with_quests, world_position};
use super::model::kind;
use super::templates::ActKind;

pub(super) fn allows_client_start(
    server: &GameServer,
    player: &PlayerRef,
    quest_id: u32,
    npc_obj_id: u32,
    doodad_obj_id: u32,
    sphere_id: u32,
) -> bool {
    let data = &server.game_data.systems.quests;
    let Some(quest) = data.template(quest_id) else {
        return true;
    };
    let start = quest.components_of(&data.components, kind::START);
    let has_implicit_start = start.iter().any(|ct| {
        !ct.acts.iter().any(|&a| {
            matches!(
                data.acts[a].kind,
                ActKind::ConAcceptNpc { .. }
                    | ActKind::ConAcceptNpcKill { .. }
                    | ActKind::ConAcceptNpcEmotion { .. }
                    | ActKind::ConAcceptDoodad { .. }
                    | ActKind::ConAcceptItem { .. }
                    | ActKind::ConAcceptItemGain { .. }
                    | ActKind::ConAcceptItemEquip { .. }
                    | ActKind::ConAcceptSkill { .. }
                    | ActKind::ConAcceptBuff { .. }
                    | ActKind::ConAcceptSphere { .. }
                    | ActKind::ConAcceptLevelUp { .. }
            )
        })
    });
    if !has_implicit_start {
        return true;
    }

    let doodads = &server.game_data.systems.npcs.doodad;
    let doodad_offer = doodads.has_quest_offer(quest_id);
    if doodad_offer && npc_obj_id == 0 && doodad_obj_id != 0 {
        let me = WorldObject::from(player);
        if server
            .world
            .world_of(&me)
            .and_then(|world| world.doodad(doodad_obj_id))
            .is_some_and(|doodad| doodads.phase_offers_quest(doodad.data().func_group_id, quest_id))
        {
            // The ordinary doodad acceptor path checks interaction reach.
            return true;
        }
    }

    // A Start ConAcceptComponent names this quest itself. The predecessor is the
    // quest whose Reward component names this quest as its follow-up.
    let chain =
        data.chain_starters.get(&quest_id).filter(|_| {
            start.iter().any(|component| {
                component.acts.iter().any(|&act| matches!(
                data.acts[act].kind,
                ActKind::ConAcceptComponent { quest_context_id } if quest_context_id == quest_id
            ))
            })
        });
    if let Some(predecessors) = chain {
        let c = player.data();
        if predecessors
            .iter()
            .any(|&id| super::events::has_quest_completed_in(&c, id))
        {
            return true;
        }
    }

    let spheres = &server.systems.quests.spheres;
    let mut area_offer = false;
    for &id in data.area_starters.get(&quest_id).into_iter().flatten() {
        let sphere = &data.spheres[&id];
        let sign_areas: Vec<_> = if sphere.sphere_detail_type == "SphereQuest"
            && data.sphere_id_from_quest(quest_id) == id
        {
            start
                .iter()
                .flat_map(|component| spheres.quest_spheres(component.id))
                .collect()
        } else {
            Vec::new()
        };
        if sign_areas.is_empty() && !spheres.has_sphere_geometry(id) {
            continue;
        }
        area_offer = true;
        if npc_obj_id != 0 || doodad_obj_id != 0 || (sphere_id != 0 && sphere_id != id) {
            continue;
        }
        let me = WorldObject::from(player);
        let pos = world_position(server, &me);
        if server.world.world_of(&me).is_some_and(|world| {
            let name = &world.template.name;
            spheres.is_inside_sphere(name, id, pos, super::spheres::START_TOLERANCE)
                || sign_areas
                    .iter()
                    .any(|area| area.world_id == *name && area.contains(pos))
        }) && with_quests(server, player, None, |ctx| {
            ctx.can_trigger_sphere(sphere.id, sphere.or_unit_reqs)
        })
        .unwrap_or(false)
        {
            return true;
        }
    }

    // Item-bound quests enter via the server's item-use effect, including when
    // the item has already been consumed by the time the effect is dispatched.
    !area_offer
        && !doodad_offer
        && chain.is_none()
        && !data.starter_quests.values().any(|&id| id == quest_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::GameData;
    use crate::models::doodad::Doodad;
    use crate::opcodes::sc;
    use crate::systems::npcs::doodad::templates::{DoodadFunc, DoodadFuncQuest, FuncTemplate};
    use crate::systems::quests::data::{DbSphere, DbSphereQuest, QuestData};
    use crate::systems::quests::events::{add_quest_from_item, start_quest_context};
    use crate::systems::quests::model::trigger;
    use crate::systems::quests::spheres::SphereArea;
    use crate::systems::quests::templates::{QuestComponentTemplate, QuestTemplate};
    use crate::test_support::{
        spawn_player, test_character, test_server_with, TestClient, TEST_ZONE,
    };
    use crate::world::Entity;

    const QUEST: u32 = 99;

    fn starter(d: &mut QuestData) {
        d.add_template(QuestTemplate {
            id: QUEST,
            ..Default::default()
        });
        d.add_component(QuestComponentTemplate {
            id: 1,
            quest_id: QUEST,
            kind_id: kind::START,
            ..Default::default()
        });
    }

    fn started(client: &mut TestClient) -> bool {
        client
            .drain_untagged()
            .iter()
            .any(|(opcode, _)| *opcode == sc::SCQuestContextStartedPacket)
    }

    #[tokio::test]
    async fn implicit_item_quest_starts_through_the_item_effect() {
        let mut data = GameData::empty();
        starter(&mut data.systems.quests);
        data.systems.quests.starter_quests.insert(8, QUEST);
        let server = test_server_with(data);
        let mut client = TestClient::new(&server, 1, 1);
        let player = spawn_player(
            &server,
            &client,
            test_character(1, "Player", 100.0, 100.0),
            0x100,
        );

        start_quest_context(&server, &player, QUEST, 0, 0, 0);
        assert!(!started(&mut client));
        assert_eq!(add_quest_from_item(&server, &player, QUEST, 8), Some(true));
        assert!(started(&mut client));
    }

    #[tokio::test]
    async fn implicit_area_quest_checks_server_position() {
        let mut data = GameData::empty();
        let quests = &mut data.systems.quests;
        starter(quests);
        quests.spheres.insert(
            10,
            DbSphere {
                id: 10,
                sphere_detail_id: 20,
                sphere_detail_type: "SphereQuest".into(),
                ..Default::default()
            },
        );
        quests.sphere_quests.insert(
            20,
            DbSphereQuest {
                id: 20,
                quest_id: QUEST,
                quest_trigger_id: trigger::ACCEPT_CONDITIONAL,
            },
        );
        quests.index_start_sources();
        let server = test_server_with(data);
        server.systems.quests.spheres.set_areas(vec![SphereArea {
            world: "main_world".into(),
            zone: TEST_ZONE,
            sphere_id: 10,
            xyz: (100.0, 100.0, 100.0),
            radius: 5.0,
        }]);
        let mut client = TestClient::new(&server, 1, 1);
        let player = spawn_player(
            &server,
            &client,
            test_character(1, "Player", 200.0, 200.0),
            0x100,
        );

        start_quest_context(&server, &player, QUEST, 0, 0, 0);
        assert!(!started(&mut client));
        player.data().unit.transform.set_xyz(100.0, 100.0, 100.0);
        start_quest_context(&server, &player, QUEST, 0, 0, 10);
        assert!(started(&mut client));
    }

    #[tokio::test]
    async fn explicit_chain_link_requires_the_predecessor_completion() {
        let mut data = GameData::empty();
        let quests = &mut data.systems.quests;
        starter(quests);
        const PREVIOUS: u32 = 98;
        quests.add_template(QuestTemplate {
            id: PREVIOUS,
            ..Default::default()
        });
        quests.add_component(QuestComponentTemplate {
            id: 2,
            quest_id: PREVIOUS,
            kind_id: kind::REWARD,
            ..Default::default()
        });
        for component in [1, 2] {
            quests.add_act(
                component,
                component,
                component,
                0,
                ActKind::ConAcceptComponent {
                    quest_context_id: QUEST,
                },
            );
        }
        quests.index_start_sources();
        let server = test_server_with(data);
        let mut client = TestClient::new(&server, 1, 1);
        let player = spawn_player(
            &server,
            &client,
            test_character(1, "Player", 100.0, 100.0),
            0x100,
        );

        start_quest_context(&server, &player, QUEST, 0, 0, 0);
        assert!(!started(&mut client));
        with_quests(&server, &player, None, |ctx| {
            ctx.set_completed_quest_flag(PREVIOUS, true)
        });
        start_quest_context(&server, &player, QUEST, 0, 0, 0);
        assert!(started(&mut client));
    }

    #[tokio::test]
    async fn implicit_doodad_quest_requires_the_offering_phase() {
        let mut data = GameData::empty();
        starter(&mut data.systems.quests);
        let doodads = &mut data.systems.npcs.doodad;
        doodads
            .func_templates
            .entry("DoodadFuncQuest")
            .or_default()
            .insert(
                11,
                FuncTemplate::Quest(DoodadFuncQuest {
                    id: 11,
                    quest_kind_id: 1,
                    quest_id: QUEST,
                }),
            );
        doodads.funcs_by_groups.insert(
            3,
            vec![DoodadFunc {
                func_id: 11,
                func_type: "DoodadFuncQuest".into(),
                ..Default::default()
            }],
        );
        let server = test_server_with(data);
        let mut client = TestClient::new(&server, 1, 1);
        let player = spawn_player(
            &server,
            &client,
            test_character(1, "Player", 100.0, 100.0),
            0x100,
        );
        let mut doodad = Doodad::new(2);
        doodad.transform.set_xyz(102.0, 100.0, 100.0);
        let doodad = Entity::new(0x200, doodad);
        server
            .world
            .world(0)
            .unwrap()
            .spawn(&doodad, &server.view_ctx());

        start_quest_context(&server, &player, QUEST, 0, 0, 0);
        assert!(!started(&mut client));
        start_quest_context(&server, &player, QUEST, 0, doodad.obj_id, 0);
        assert!(!started(&mut client));
        doodad.data().func_group_id = 3;
        start_quest_context(&server, &player, QUEST, 0, doodad.obj_id, 0);
        assert!(started(&mut client));
    }
}
