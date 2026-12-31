//! Focused unit tests covering Batch 6 authentic 1.2 retail encounters:
//! Red Dragon, Nazar, Morpheus ship cannons, Twisted Gate, GHA Godfrey & Viboros,
//! Grimghast Rift trebuchet & Nightmare boss root immunity, and Two Crowns Malcolm (quest 3991).

use std::sync::Arc;

use crate::data::skills::{BuffKind, BuffTemplate as ModelBuffTemplate};
use crate::data::world_data::{FactionRelation, SystemFaction};
use crate::data::world_templates::{WorldSpawnPosition, WorldTemplate};
use crate::data::GameData;
use crate::models::buff::{Buff, SkillCaster as BuffSkillCaster};
use crate::models::npc::Npc;
use crate::models::transform::PositionAndRotation;
use crate::models::unit::{BonusTemplate, UnitAttribute, UnitModifierType};
use crate::systems::ai::framework::{AiCtx, AiKind, BehaviorKind, NpcAi};
use crate::systems::ai::npc as ai_npc;
use crate::systems::instances::encounters::howling_abyss;
use crate::systems::npcs::doodad::grimghast_trebuchet;
use crate::systems::npcs::doodad::spawner::{NpcSpawnerDef, SpawnerBase};
use crate::systems::npcs::npc::data::NpcTemplate;
use crate::systems::npcs::npc::spawner_data::{NpcSpawnerNpc, NpcSpawnerTemplate};
use crate::systems::npcs::spawn_manager::{malcolm, morpheus};
use crate::systems::npcs::{nazar, red_dragon, twisted_gate, viboros};
use crate::systems::quests::model::kind as quest_kind;
use crate::systems::quests::state::Quest;
use crate::systems::skills::data::{BuffTemplate, SkillTemplate};
use crate::systems::skills::geometry::PosUnit;
use crate::systems::skills::harpoon;
use crate::systems::skills::nazar_pull;
use crate::systems::skills::state::SkillRun;
use crate::systems::skills::types::{buff_constants, RelationState};
use crate::test_support::{spawn_player, test_character, test_server_with, TestClient};
use crate::world::{Entity, WorldInstance, WorldObject};

fn hostile_factions(data: &mut GameData) {
    for id in [101, 115] {
        data.factions.add(SystemFaction {
            id,
            ..Default::default()
        });
    }
    data.factions.relations.push(FactionRelation {
        id: 101,
        id2: 115,
        state: RelationState::Hostile as u8,
        exp_time: 0,
    });
}

fn world_named(server: &crate::server::GameServer, id: u32, name: &str) -> Arc<WorldInstance> {
    let tpl = WorldTemplate::synthetic(id + 10, name, 20, 20, 1);
    server.world.create_world_instance(Arc::new(tpl), id)
}

fn spawner_def(unit_id: u32, x: f32, y: f32, z: f32, npc_spawner_ids: Vec<u32>) -> NpcSpawnerDef {
    NpcSpawnerDef {
        base: SpawnerBase {
            spawn_group_id: 0,
            id: 0,
            spawner_id: 0,
            unit_id,
            follow_path: String::new(),
            follow_npc: 0,
            position: WorldSpawnPosition {
                x,
                y,
                z,
                ..Default::default()
            },
            respawn_time: 15,
            despawn_time: 20,
            special_link: String::new(),
            preserve_authored_height: false,
        },
        count: 1,
        npc_spawner_ids,
        placement_schedule_id: 0,
    }
}

fn register_spawner_template(data: &mut GameData, spawner_id: u32, npc_tid: u32) {
    data.systems.npcs.npc.templates.insert(
        npc_tid,
        NpcTemplate {
            id: npc_tid,
            level: 50,
            bonuses: vec![BonusTemplate {
                attribute: UnitAttribute::MaxHealth,
                modifier_type: UnitModifierType::Value,
                value: 10_000,
                linear_level_bonus: 0,
            }],
            ..Default::default()
        },
    );
    let mut member = NpcSpawnerNpc::with_member(spawner_id, npc_tid);
    member.id = spawner_id;
    let mut tpl = NpcSpawnerTemplate::with_member(spawner_id, npc_tid);
    tpl.npcs[0].id = spawner_id;
    tpl.spawn_delay_min = 0.0;
    tpl.spawn_delay_max = 0.0;
    data.systems.npcs.npc_spawners.add_npc_spawner(tpl);
    data.systems
        .npcs
        .npc_spawners
        .add_npc_spawner_npc(member.clone());
    data.systems
        .npcs
        .npc_spawners
        .add_member_and_spawner_template_ids(&member);
}

#[tokio::test]
async fn red_dragon_event_spawner_and_exit_cleans_buffs_and_ground_summons() {
    let mut data = GameData::empty();
    data.systems.skills.add_buff(BuffTemplate {
        id: 6582,
        duration: 60_000,
        ..Default::default()
    });
    let server = Arc::new(test_server_with(data));
    server.set_self();
    crate::systems::skills::bind(&server);
    let main = world_named(&server, 1, "main_world");
    let other = world_named(&server, 2, "instance_other");

    assert!(red_dragon::uses_event_spawner(&main, red_dragon::BOSS, &[]));
    assert!(red_dragon::uses_event_spawner(
        &main,
        red_dragon::BOSS,
        &[0]
    ));
    assert!(!red_dragon::uses_event_spawner(
        &other,
        red_dragon::BOSS,
        &[]
    ));
    assert!(!red_dragon::uses_event_spawner(
        &main,
        red_dragon::BOSS,
        &[red_dragon::EVENT_SPAWNER]
    ));

    let mut boss_npc = Npc::new(red_dragon::BOSS);
    boss_npc.unit.hp = 100_000;
    boss_npc.unit.max_hp = 100_000;
    boss_npc.unit.transform.instance_id = main.id;
    boss_npc.unit.transform.set_xyz(500.0, 500.0, 100.0);
    let boss = Entity::new(0x8001, boss_npc);
    main.spawn(&boss, &server.view_ctx());

    let mut add_npc = Npc::new(13584);
    add_npc.summoner_obj_id = boss.obj_id;
    add_npc.unit.hp = 5_000;
    add_npc.unit.max_hp = 5_000;
    add_npc.unit.transform.instance_id = main.id;
    add_npc.unit.transform.set_xyz(505.0, 500.0, 100.0);
    let add = Entity::new(0x8002, add_npc);
    main.spawn(&add, &server.view_ctx());
    assert!(red_dragon::is_ground_summon(13584));

    let boss_obj = WorldObject::from(&boss);
    crate::systems::skills::buffs::add_buff_by_id(&server, &boss_obj, 6582, &boss_obj, 0);
    assert!(boss.data().unit.buffs.check_buff(6582));

    let mut ai = NpcAi::new(AiKind::AlmightyNpc, &boss);
    {
        let mut ctx = AiCtx {
            server: &server,
            npc: boss.clone(),
            obj: boss_obj.clone(),
            ai: &mut ai,
        };
        ctx.go_to_combat();
        assert_eq!(
            ctx.ai.current_behavior(),
            Some(BehaviorKind::AlmightyAttack)
        );
        ctx.go_to_return();
    }
    assert!(
        !boss.data().unit.buffs.check_buff(6582),
        "encounter buff 6582 must be cleared on combat exit"
    );
    assert!(
        main.npc(add.obj_id).is_none(),
        "ground summon must despawn on Red Dragon combat exit"
    );
}

#[tokio::test]
async fn nazar_pull_identification_and_summon_cleanup() {
    let mut data = GameData::empty();
    hostile_factions(&mut data);
    let server = Arc::new(test_server_with(data));
    server.set_self();
    let world = server.world.world(0).unwrap();

    let mut boss_npc = Npc::new(nazar::BOSS);
    boss_npc.unit.faction_id = 115;
    boss_npc.unit.hp = 50_000;
    boss_npc.unit.max_hp = 50_000;
    boss_npc.unit.transform.set_xyz(200.0, 200.0, 50.0);
    let boss = Entity::new(0x8101, boss_npc);
    world.spawn(&boss, &server.view_ctx());

    let boss_obj = WorldObject::from(&boss);
    assert!(nazar_pull::handles(nazar_pull::SKILL, &boss_obj));
    assert!(!nazar_pull::handles(2, &boss_obj));

    let mut summon_npc = Npc::new(13060);
    summon_npc.summoner_obj_id = boss.obj_id;
    summon_npc.unit.faction_id = 115;
    summon_npc.unit.hp = 5_000;
    summon_npc.unit.max_hp = 5_000;
    summon_npc.unit.transform.set_xyz(205.0, 200.0, 50.0);
    let summon = Entity::new(0x8102, summon_npc);
    world.spawn(&summon, &server.view_ctx());
    assert!(nazar::is_summon(&summon));
    assert!(!nazar_pull::handles(
        nazar_pull::SKILL,
        &WorldObject::from(&summon)
    ));

    nazar::cleanup(&server, &boss);
    assert!(
        world.npc(summon.obj_id).is_none(),
        "Nazar cleanup must remove owned summons"
    );
}

#[tokio::test]
async fn morpheus_cannons_gate_on_living_boss_and_despawn_when_boss_dies() {
    let mut data = GameData::empty();
    register_spawner_template(&mut data, 8766, 8766);
    register_spawner_template(&mut data, 8775, 8775);
    let server = Arc::new(test_server_with(data));
    server.set_self();
    let world = server.world.world(0).unwrap();
    let manager = server.systems.npcs.spawns.get_or_create(&world);

    assert!(morpheus::is_cannon(8775));
    assert!(morpheus::is_cannon(8776));
    assert!(!morpheus::boss_is_alive(&server, Some(world.id)));

    let mut boss_npc = Npc::new(8766);
    boss_npc.unit.hp = 100_000;
    boss_npc.unit.max_hp = 100_000;
    boss_npc.unit.transform.set_xyz(300.0, 300.0, 20.0);
    let boss = Entity::new(0x8201, boss_npc);
    world.spawn(&boss, &server.view_ctx());
    assert!(morpheus::boss_is_alive(&server, Some(world.id)));

    manager
        .add_npc_spawner(&server, spawner_def(8775, 305.0, 300.0, 20.0, Vec::new()))
        .expect("cannon spawner added");
    let spawner = manager
        .get_all_spawners()
        .into_values()
        .flatten()
        .find(|s| s.unit_id == 8775)
        .expect("cannon spawner registered");
    let cannon = spawner
        .force_spawn(&server, 0)
        .expect("cannon must spawn while Morpheus lives");
    assert!(world.npc(cannon.obj_id).is_some());

    boss.data().unit.hp = 0;
    morpheus::on_npc_died(&server, &boss);
    assert!(!morpheus::boss_is_alive(&server, Some(world.id)));
    assert!(
        world.npc(cannon.obj_id).is_none(),
        "Morpheus ship cannon must despawn when Morpheus dies"
    );
}

#[tokio::test]
async fn twisted_gate_portal_phases_dedup_and_cleanup() {
    let mut data = GameData::empty();
    data.systems.npcs.doodad.templates.insert(
        twisted_gate::PORTAL_DOODAD,
        crate::systems::npcs::doodad::templates::DoodadTemplate {
            id: twisted_gate::PORTAL_DOODAD,
            ..Default::default()
        },
    );
    let server = Arc::new(test_server_with(data));
    server.set_self();
    let world = server.world.world(0).unwrap();

    let mut boss_npc = Npc::new(twisted_gate::BOSS);
    boss_npc.unit.max_hp = 1000;
    boss_npc.unit.hp = 800;
    boss_npc.unit.is_in_battle = true;
    boss_npc.unit.transform.set_xyz(400.0, 400.0, 50.0);
    let boss = Entity::new(0x8301, boss_npc);
    world.spawn(&boss, &server.view_ctx());

    assert!(!twisted_gate::portal_phase_due(&boss, 0));
    boss.data().unit.hp = 700;
    assert!(twisted_gate::portal_phase_due(&boss, 0));
    assert!(!twisted_gate::portal_phase_due(&boss, 1));
    boss.data().unit.hp = 300;
    assert!(twisted_gate::portal_phase_due(&boss, 1));
    assert!(!twisted_gate::portal_phase_due(&boss, 2));

    let skill = SkillRun::new(
        Arc::new(SkillTemplate {
            id: twisted_gate::PORTAL_SKILL,
            ..Default::default()
        }),
        1,
    );
    let boss_obj = WorldObject::from(&boss);
    let target = crate::systems::skills::geometry::Target::Obj(boss_obj.clone());
    twisted_gate::spawn_portal(&server, &boss_obj, &boss, &target, &skill);
    twisted_gate::spawn_portal(&server, &boss_obj, &boss, &target, &skill);
    let portals: Vec<_> = world
        .all_doodads()
        .into_iter()
        .filter(|d| d.data().template_id == twisted_gate::PORTAL_DOODAD)
        .collect();
    assert_eq!(portals.len(), 1);

    let mut fiend_npc = Npc::new(twisted_gate::MISTFIEND);
    fiend_npc.summoner_obj_id = boss.obj_id;
    fiend_npc.unit.hp = 100;
    fiend_npc.unit.max_hp = 100;
    fiend_npc.unit.transform.set_xyz(403.0, 400.0, 50.0);
    let fiend = Entity::new(0x8302, fiend_npc);
    world.spawn(&fiend, &server.view_ctx());

    twisted_gate::cleanup(&server, &boss);
    assert!(world.npc(fiend.obj_id).is_none());
    assert!(world
        .all_doodads()
        .into_iter()
        .all(|d| d.data().template_id != twisted_gate::PORTAL_DOODAD));
}

#[tokio::test]
async fn gha_godfrey_fire_tornado_mitigation_marauder_cap_and_cold_breath_aura() {
    let mut data = GameData::empty();
    for id in [
        5378u32,
        5379,
        5380,
        buff_constants::LUTE_PLAY,
        buff_constants::FLUTE_PLAY,
    ] {
        data.systems.skills.add_buff(BuffTemplate {
            id,
            duration: 10_000,
            ..Default::default()
        });
    }
    let server = Arc::new(test_server_with(data));
    server.set_self();
    crate::systems::skills::bind(&server);
    let gha = world_named(&server, 5, howling_abyss::GREATER_WORLD);

    let mut godfrey_npc = Npc::new(howling_abyss::GODFREY_BOSS);
    godfrey_npc.unit.hp = 50_000;
    godfrey_npc.unit.max_hp = 50_000;
    godfrey_npc.unit.transform.instance_id = gha.id;
    godfrey_npc.unit.transform.set_xyz(100.0, 100.0, 10.0);
    let godfrey = Entity::new(0x8401, godfrey_npc);
    gha.spawn(&godfrey, &server.view_ctx());
    let godfrey_obj = WorldObject::from(&godfrey);

    let client = TestClient::new(&server, 84, 84);
    let mut ch = test_character(84, "Bard", 102.0, 100.0);
    ch.unit.transform.instance_id = gha.id;
    ch.unit.transform.set_xyz(102.0, 100.0, 10.0);
    ch.unit.hp = 5_000;
    ch.unit.max_hp = 5_000;
    let player = spawn_player(&server, &client, ch, 0x8402);
    let player_obj = WorldObject::from(&player);

    assert_eq!(
        howling_abyss::fire_tornado_damage(&server, Some(21167), &godfrey_obj, &player_obj, 5000),
        5000
    );
    crate::systems::skills::buffs::add_buff_by_id(
        &server,
        &player_obj,
        buff_constants::LUTE_PLAY,
        &player_obj,
        0,
    );
    assert_eq!(
        howling_abyss::fire_tornado_damage(&server, Some(21167), &godfrey_obj, &player_obj, 5000),
        1000
    );

    howling_abyss::apply_frozen_marauder_aura(&server, &godfrey_obj, &player_obj, 10_000);
    assert!(player.data().unit.buffs.check_buff(5378));
    howling_abyss::apply_frozen_marauder_aura(&server, &godfrey_obj, &player_obj, 11_000);
    assert!(player.data().unit.buffs.check_buff(5379));
    howling_abyss::apply_frozen_marauder_aura(&server, &godfrey_obj, &player_obj, 12_000);
    assert!(player.data().unit.buffs.check_buff(5380));
    assert!(!player.data().unit.buffs.check_buff(5378));
    assert!(!player.data().unit.buffs.check_buff(5379));
    assert_eq!(
        player.data().skill_char.frozen_marauder_immunity_until_ms,
        26_000
    );

    howling_abyss::apply_frozen_marauder_aura(&server, &godfrey_obj, &player_obj, 20_000);
    assert!(!player.data().unit.buffs.check_buff(5378));

    let mut slots = [0u32; 8];
    for (idx, slot) in slots.iter_mut().enumerate() {
        let mut m = Npc::new(howling_abyss::FROZEN_MARAUDER);
        m.summoner_obj_id = godfrey.obj_id;
        m.unit.hp = if idx == 0 { 0 } else { 100 };
        m.unit.max_hp = 100;
        m.unit.transform.instance_id = gha.id;
        let e = Entity::new(0x8410 + idx as u32, m);
        gha.spawn(&e, &server.view_ctx());
        *slot = e.obj_id;
    }
    godfrey.data().godfrey_marauders = Some(Box::new(slots));
    let active_slots = howling_abyss::marauder_slots(&gha, &godfrey);
    assert_eq!(active_slots[0], 0, "dead marauder slot must be freed");
    assert!(active_slots[1..].iter().all(|&id| id != 0));
}

#[tokio::test]
async fn gha_viboros_double_hatch_guard_ice_trap_and_idle_preserve() {
    let mut data = GameData::empty();
    data.systems.npcs.doodad.templates.insert(
        viboros::ICE_TRAP,
        crate::systems::npcs::doodad::templates::DoodadTemplate {
            id: viboros::ICE_TRAP,
            ..Default::default()
        },
    );
    let server = Arc::new(test_server_with(data));
    server.set_self();
    let gha = world_named(&server, 6, howling_abyss::GREATER_WORLD);

    let mut egg_npc = Npc::new(viboros::EGG);
    egg_npc.unit.hp = 100;
    egg_npc.unit.max_hp = 100;
    egg_npc.unit.transform.instance_id = gha.id;
    let egg = Entity::new(0x8501, egg_npc);
    gha.spawn(&egg, &server.view_ctx());
    assert!(viboros::can_hatch(&server, &gha, &egg));
    egg.data().viboros_egg_hatched = true;
    assert!(!viboros::can_hatch(&server, &gha, &egg));

    let mut boss_npc = Npc::new(12762);
    boss_npc.unit.hp = 50_000;
    boss_npc.unit.max_hp = 50_000;
    boss_npc.unit.transform.instance_id = gha.id;
    let boss = Entity::new(0x8502, boss_npc);
    gha.spawn(&boss, &server.view_ctx());
    let center = PosUnit {
        instance_id: gha.id,
        zone_id: 0,
        pos: PositionAndRotation {
            x: 150.0,
            y: 160.0,
            z: 10.0,
            ..Default::default()
        },
    };
    viboros::spawn_ice_trap(&server, &WorldObject::from(&boss), &center);
    assert!(gha
        .all_doodads()
        .into_iter()
        .any(|d| d.data().template_id == viboros::ICE_TRAP));

    let mut hatchling_npc = Npc::new(viboros::HATCHLING);
    hatchling_npc.unit.transform.instance_id = gha.id;
    let hatchling = Entity::new(0x8503, hatchling_npc);
    gha.spawn(&hatchling, &server.view_ctx());
    assert!(!viboros::preserve_in_idle(
        &server,
        &WorldObject::from(&hatchling),
        &hatchling
    ));
    hatchling
        .data()
        .unit
        .skill_state
        .aggro_table
        .insert(0x999, Default::default());
    assert!(viboros::preserve_in_idle(
        &server,
        &WorldObject::from(&hatchling),
        &hatchling
    ));
}

#[tokio::test]
async fn grimghast_nightmare_boss_ignores_own_root_and_trebuchet_phases() {
    let mut data = GameData::empty();
    data.systems.skills.add_buff(BuffTemplate {
        id: harpoon::NIGHTMARE_TIME_ROOT,
        root: true,
        duration: 10_000,
        ..Default::default()
    });
    let server = Arc::new(test_server_with(data));
    server.set_self();

    assert_eq!(
        grimghast_trebuchet::construction_phases(6191),
        Some((16712, 16509))
    );
    assert_eq!(
        grimghast_trebuchet::construction_phases(6317),
        Some((16706, 16711))
    );
    assert_eq!(grimghast_trebuchet::construction_phases(1), None);

    let mut boss_npc = Npc::new(12723);
    boss_npc.unit.hp = 100_000;
    boss_npc.unit.max_hp = 100_000;
    let boss = Entity::new(0x8601, boss_npc);
    let boss_obj = WorldObject::from(&boss);
    let mut tpl = ModelBuffTemplate::simple(harpoon::NIGHTMARE_TIME_ROOT, BuffKind::Bad);
    tpl.duration = 10_000;
    let mut self_root = Buff::new(tpl, BuffSkillCaster::default(), None, 1000);
    self_root.caster_obj_id = boss.obj_id;
    self_root.skill_id = harpoon::NIGHTMARE_TIME;
    boss.data().unit.buffs.effects.push(self_root);

    assert!(
        !ai_npc::is_rooted(&server, &boss_obj),
        "Nightmare boss must not be rooted by its own Nightmare Time cast"
    );
    boss.data().unit.buffs.effects[0].caster_obj_id = 0x9999;
    assert!(
        ai_npc::is_rooted(&server, &boss_obj),
        "external root buff must still root Nightmare boss"
    );
}

#[tokio::test]
async fn malcolm_quest_3991_swaps_giver_and_enemy_and_restores_on_finish() {
    let mut data = GameData::empty();
    register_spawner_template(&mut data, 1001, malcolm::GIVER);
    register_spawner_template(&mut data, 72476, 10896);
    let server = Arc::new(test_server_with(data));
    server.set_self();
    let main = world_named(&server, 7, "main_world");
    let manager = server.systems.npcs.spawns.get_or_create(&main);

    manager
        .add_npc_spawner(
            &server,
            spawner_def(malcolm::GIVER, 12383.14, 12165.6, 100.0, Vec::new()),
        )
        .expect("giver spawner added");
    manager
        .add_npc_spawner(
            &server,
            spawner_def(10896, 12383.311, 12165.49, 100.0, vec![72476]),
        )
        .expect("enemy event spawner added");

    let giver_spawner = manager
        .get_all_spawners()
        .into_values()
        .flatten()
        .find(|s| s.unit_id == malcolm::GIVER)
        .expect("giver spawner present");
    let giver_npc = giver_spawner
        .force_spawn(&server, 0)
        .expect("giver spawned");
    assert!(main.npc(giver_npc.obj_id).is_some());

    let client = TestClient::new(&server, 91, 91);
    let mut ch = test_character(91, "Challenger", 12383.0, 12165.0);
    ch.obj_id = 0x8701;
    ch.unit.transform.instance_id = main.id;
    let mut quest = Quest::new_blank(1, malcolm::QUEST);
    quest.step = quest_kind::PROGRESS;
    let handle = ch.quest_state.alloc(quest);
    ch.quest_state.active.add(malcolm::QUEST, handle);
    let player = crate::world::Player::new(ch, client.conn.handle());
    server.world.try_add_character(&player);
    main.spawn(&player, &server.view_ctx());

    malcolm::start(&server, main.id, &player, handle);
    assert!(
        !main
            .all_npcs()
            .into_iter()
            .any(|n| n.data().unit.template_id == malcolm::GIVER),
        "quest giver Malcolm must despawn during duel"
    );
    assert!(
        main.all_npcs()
            .into_iter()
            .any(|n| n.data().unit.template_id == 10896),
        "enemy Malcolm (10896) must spawn during quest 3991"
    );

    malcolm::finish_for_player(&server, main.id, &player, handle);
    assert!(
        !main
            .all_npcs()
            .into_iter()
            .any(|n| n.data().unit.template_id == 10896),
        "enemy Malcolm (10896) must despawn after duel finishes"
    );
    assert!(
        main.all_npcs()
            .into_iter()
            .any(|n| n.data().unit.template_id == malcolm::GIVER),
        "quest giver Malcolm must return after duel finishes"
    );
}
