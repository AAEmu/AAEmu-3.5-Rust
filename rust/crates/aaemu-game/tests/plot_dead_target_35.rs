//! 3.5 plot tree dead-target guard: a single-target plot stops when its original target is
//! dead, while chain/area plots (`RandomUnit`, `RandomArea`, `Area`) continue after the primary
//! target dies (e.g. Chain Lightning 11967 / plot 4 continuing to a nearby enemy).

use std::sync::Arc;
use std::time::Duration;

use aaemu_game::config::AppConfig;
use aaemu_game::data::world_data::{FactionRelation, SystemFaction};
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::GameData;
use aaemu_game::models::npc::Npc;
use aaemu_game::server::GameServer;
use aaemu_game::systems::npcs::npc::data::NpcTemplate;
use aaemu_game::systems::npcs::npc::spawner_data::{
    NpcSpawnerData, NpcSpawnerNpc, NpcSpawnerTemplate,
};
use aaemu_game::systems::skills::data::effects::{EffectKind, EffectTemplate, SpawnEffect};
use aaemu_game::systems::skills::data::misc::{area_shape_type, AreaShape};
use aaemu_game::systems::skills::data::plots::{
    PlotEventEffect, PlotEventTemplate, PlotNextEvent, PlotNode, PlotTree,
};
use aaemu_game::systems::skills::data::SkillTemplate;
use aaemu_game::systems::skills::geometry::Target;
use aaemu_game::systems::skills::plots::{execute_tree, PlotState};
use aaemu_game::systems::skills::skill::CastCtx;
use aaemu_game::systems::skills::state::SkillRun;
use aaemu_game::systems::skills::types::{
    SkillCastTarget, SkillCaster, SkillObject, SkillTargetRelation, SkillTargetSelection,
};
use aaemu_game::world::{Entity, WorldObject};

const ZONE: u32 = 1;
const BOSS: u32 = 600;
const PRIMARY: u32 = 601;
const NEIGHBOR: u32 = 603;
const SPIRIT: u32 = 602;
const SKILL: u32 = 11967;
const CASTER_POS: (f32, f32, f32) = (100.0, 100.0, 100.0);
const PRIMARY_POS: (f32, f32, f32) = (130.0, 100.0, 100.0);
const NEIGHBOR_POS: (f32, f32, f32) = (132.0, 100.0, 100.0);

fn next_event(id: u32, event_id: u32) -> PlotNextEvent {
    PlotNextEvent {
        id,
        event_id,
        position: 1,
        per_target: false,
        casting: false,
        casting_useable: false,
        delay: 0,
        speed: 0,
        channeling: false,
        casting_inc: 0,
        add_anim_cs_time: false,
        casting_delayable: false,
        casting_cancelable: false,
        cancel_on_big_hit: false,
        use_exe_time: false,
        fail: false,
    }
}

fn spawn_effect(id: u32) -> PlotEventEffect {
    PlotEventEffect {
        position: 1,
        source_id: 1,
        target_id: 4,
        actual_id: id,
        actual_type: "SpawnEffect".into(),
    }
}

fn event(id: u32, plot_id: u32, position: i32, source: u32, target: u32) -> PlotEventTemplate {
    PlotEventTemplate {
        id,
        plot_id,
        position,
        source_update_method_id: source,
        target_update_method_id: target,
        tickets: 1,
        ..PlotEventTemplate::default()
    }
}

/// Builds a plot in `server` with the given event rows and tree nodes.
fn test_server(plot_id: u32, chain: bool) -> Arc<GameServer> {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, ZONE)],
        Vec::new(),
    )
    .expect("world templates");
    for id in [101u32, 109] {
        data.factions.add(SystemFaction {
            id,
            ..SystemFaction::default()
        });
    }
    data.factions.relations.push(FactionRelation {
        id: 101,
        id2: 109,
        state: aaemu_game::systems::skills::types::RelationState::Hostile as u8,
        exp_time: 0,
    });
    for (id, name) in [
        (BOSS, "Chain Caster"),
        (PRIMARY, "Primary"),
        (NEIGHBOR, "Neighbor"),
        (SPIRIT, "Spirit"),
    ] {
        data.systems.npcs.npc.templates.insert(
            id,
            NpcTemplate {
                id,
                name: name.into(),
                level: 10,
                ..NpcTemplate::default()
            },
        );
    }
    data.systems.npcs.npc_spawners = NpcSpawnerData::from_parts(
        vec![NpcSpawnerTemplate {
            id: 20,
            name: "spirit spawner".into(),
            max_population: 10,
            spawn_delay_min: 0.0,
            spawn_delay_max: 0.0,
            ..NpcSpawnerTemplate::default()
        }],
        vec![NpcSpawnerNpc {
            id: 200,
            npc_spawner_template_id: 20,
            member_id: SPIRIT,
            member_type: "Npc".into(),
            weight: 1.0,
            unit_id: 0,
        }],
    )
    .expect("spawner data");
    data.systems.skills.add_effect(
        EffectKind::SpawnEffect,
        EffectTemplate::Spawn(SpawnEffect {
            id: 1,
            owner_type_id: 1,
            sub_type: SPIRIT,
            pos_dir_id: 1,
            pos_angle_min: 0.0,
            pos_angle_max: 0.0,
            pos_distance_min: 2.0,
            pos_distance_max: 2.0,
            ori_dir_id: 1,
            ori_angle: 0.0,
            use_summoner_faction: false,
            life_time: 0.0,
            despawn_on_creator_death: false,
            use_summoner_aggro_target: false,
            mate_state_id: 0,
        }),
        1,
    );
    data.systems.skills.area_shapes.insert(
        1,
        AreaShape {
            id: 1,
            kind: area_shape_type::SPHERE,
            value1: 5.0,
            value2: 0.0,
            value3: 0.0,
        },
    );

    let tree = if chain {
        // root -> hit1 (primary, spawns a spirit) -> nextTarget (RandomUnit around primary)
        // -> hit2 (previous target = neighbor, spawns a spirit).
        let root = PlotEventTemplate {
            next_events: vec![next_event(9, 2)],
            ..event(1, plot_id, 1, 1, 2)
        };
        let hit1 = PlotEventTemplate {
            effects: vec![spawn_effect(1)],
            next_events: vec![next_event(10, 3)],
            ..event(2, plot_id, 2, 1, 2)
        };
        let mut next_target = event(3, plot_id, 3, 4, 6);
        next_target.target_update_method_params[0] = 1; // shape 1 (5 m sphere)
        next_target.target_update_method_params[1] = 0; // hit_once false
        next_target.target_update_method_params[2] = SkillTargetRelation::Hostile as i32;
        next_target.target_update_method_params[3] = 127;
        next_target.next_events = vec![next_event(11, 4)];
        let hit2 = PlotEventTemplate {
            effects: vec![spawn_effect(1)],
            ..event(4, plot_id, 4, 1, 4)
        };
        data.systems.skills.plots.events.insert(1, root);
        data.systems.skills.plots.events.insert(2, hit1);
        data.systems.skills.plots.events.insert(3, next_target);
        data.systems.skills.plots.events.insert(4, hit2);
        PlotTree {
            plot_id,
            nodes: vec![
                PlotNode {
                    event_id: 1,
                    parent: None,
                    parent_next_event: None,
                    children: vec![1],
                },
                PlotNode {
                    event_id: 2,
                    parent: Some(0),
                    parent_next_event: Some((1, 0)),
                    children: vec![2],
                },
                PlotNode {
                    event_id: 3,
                    parent: Some(1),
                    parent_next_event: Some((2, 0)),
                    children: vec![3],
                },
                PlotNode {
                    event_id: 4,
                    parent: Some(2),
                    parent_next_event: Some((3, 0)),
                    children: Vec::new(),
                },
            ],
        }
    } else {
        let root = PlotEventTemplate {
            effects: vec![spawn_effect(1)],
            ..event(1, plot_id, 1, 1, 2)
        };
        data.systems.skills.plots.events.insert(1, root);
        PlotTree {
            plot_id,
            nodes: vec![PlotNode {
                event_id: 1,
                parent: None,
                parent_next_event: None,
                children: Vec::new(),
            }],
        }
    };
    data.systems.skills.plots.trees.insert(plot_id, tree);
    data.systems.skills.add_skill(SkillTemplate {
        id: SKILL,
        plot_id: Some(plot_id),
        plot_only: true,
        target_selection: SkillTargetSelection::Target as i32,
        target_alive: true,
        target_dead: false,
        ..SkillTemplate::default()
    });
    let mut config = AppConfig::default();
    config.connections.mysql_provider.host = "127.0.0.1".into();
    config.connections.mysql_provider.port = 1;
    let db = sqlx::mysql::MySqlPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy_with(config.connections.mysql_provider.connect_options());
    let server = Arc::new(GameServer::new(config, db, data));
    aaemu_game::systems::skills::bind(&server);
    aaemu_game::systems::npcs::install_hooks(&server);
    server
}

fn spawn_npc(
    server: &GameServer,
    obj_id: u32,
    template_id: u32,
    (x, y, z): (f32, f32, f32),
    hp: i32,
    faction_id: u32,
) -> WorldObject {
    let entity = Entity::new(obj_id, Npc::new(template_id));
    {
        let mut d = entity.data();
        d.unit.template_id = template_id;
        d.unit.hp = hp;
        d.unit.max_hp = 100;
        d.unit.faction_id = faction_id;
        d.unit.transform.set_xyz(x, y, z);
        d.unit.transform.zone_id = ZONE;
    }
    let world = server.world.world(0).expect("world");
    world.spawn(&entity, &server.view_ctx());
    WorldObject::from(&entity)
}

async fn run_plot(plot_id: u32, chain: bool, primary_hp: i32) -> (Vec<(f32, f32)>, u16) {
    let server = test_server(plot_id, chain);
    let caster = spawn_npc(&server, 0x2000, BOSS, CASTER_POS, 100, 101);
    let primary = spawn_npc(&server, 0x2001, PRIMARY, PRIMARY_POS, primary_hp, 109);
    let _neighbor = spawn_npc(&server, 0x2002, NEIGHBOR, NEIGHBOR_POS, 100, 109);
    let skill = SkillRun::new(
        server
            .game_data
            .systems
            .skills
            .skill(SKILL)
            .expect("skill template")
            .clone(),
        10,
    );
    let tl = server.systems.skills.tl_ids.next_id(caster.obj_id(), SKILL);
    skill.state().tl_id = tl;
    let ctx = CastCtx {
        caster: caster.clone(),
        caster_caster: SkillCaster::Unit(caster.obj_id()),
        target: Target::Obj(primary.clone()),
        target_caster: SkillCastTarget::Unit(primary.obj_id()),
        skill_object: SkillObject::None,
    };
    let state = PlotState::new(skill.clone(), ctx);
    skill.state().active_plot = Some(state.clone());
    execute_tree(&server, plot_id, &state).await;
    let world = server.world.world(0).expect("world");
    let spirits: Vec<(f32, f32)> = world
        .all_npcs()
        .into_iter()
        .filter_map(|npc| {
            let d = npc.data();
            (d.unit.template_id == SPIRIT).then_some((d.unit.transform.x, d.unit.transform.y))
        })
        .collect();
    let remaining_tl = skill.state().tl_id;
    (spirits, remaining_tl)
}

#[tokio::test]
async fn chain_plot_continues_after_the_primary_target_dies() {
    let (spirits, tl) = run_plot(4, true, 0).await;
    assert_eq!(tl, 0, "the finished plot releases its timeline id");
    assert_eq!(
        spirits.len(),
        2,
        "Chain Lightning reaches the neighbor after killing the primary: {spirits:?}"
    );
    let near = |p: (f32, f32), c: (f32, f32)| (p.0 - c.0).hypot(p.1 - c.1) <= 5.0;
    assert!(
        spirits
            .iter()
            .any(|p| near(*p, (PRIMARY_POS.0, PRIMARY_POS.1))),
        "one spirit is near the primary target: {spirits:?}"
    );
    assert!(
        spirits
            .iter()
            .any(|p| near(*p, (NEIGHBOR_POS.0, NEIGHBOR_POS.1))),
        "the second spirit is near the chained neighbor: {spirits:?}"
    );
}

#[tokio::test]
async fn single_target_plot_stops_when_the_primary_target_is_dead() {
    let (dead_spirits, dead_tl) = run_plot(500, false, 0).await;
    assert!(
        dead_spirits.is_empty(),
        "a single-target plot must not execute effects on a dead target: {dead_spirits:?}"
    );
    assert_eq!(dead_tl, 0, "the aborted plot releases its timeline id");

    let (alive_spirits, alive_tl) = run_plot(500, false, 100).await;
    assert_eq!(
        alive_spirits.len(),
        1,
        "the same plot still runs for a live target: {alive_spirits:?}"
    );
    assert_eq!(alive_tl, 0);
}
