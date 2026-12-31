//! 3.5 Winters meteor plots (162 / 1533 / 1868): the data declares the skill as a self-targeted
//! cast, but each `RandomArea` impact is centered on the boss's current combat target (with a
//! fallback to the previous target when there is none). Other plots keep the authored center.

use std::sync::Arc;
use std::time::Duration;

use aaemu_game::config::AppConfig;
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::GameData;
use aaemu_game::models::npc::Npc;
use aaemu_game::server::GameServer;
use aaemu_game::systems::npcs::npc::data::NpcTemplate;
use aaemu_game::systems::npcs::npc::spawner_data::{
    NpcSpawnerData, NpcSpawnerNpc, NpcSpawnerTemplate,
};
use aaemu_game::systems::skills::data::effects::{EffectKind, EffectTemplate, SpawnEffect};
use aaemu_game::systems::skills::data::plots::{
    PlotEventEffect, PlotEventTemplate, PlotNextEvent, PlotNode, PlotTree,
};
use aaemu_game::systems::skills::data::SkillTemplate;
use aaemu_game::systems::skills::geometry::Target;
use aaemu_game::systems::skills::plots::{execute_tree, PlotState};
use aaemu_game::systems::skills::skill::CastCtx;
use aaemu_game::systems::skills::state::SkillRun;
use aaemu_game::systems::skills::types::{
    SkillCastTarget, SkillCaster, SkillObject, SkillTargetSelection,
};
use aaemu_game::world::{Entity, WorldObject};

const ZONE: u32 = 1;
const BOSS: u32 = 600;
const VICTIM: u32 = 601;
const METEOR_SPIRIT: u32 = 602;
const METEOR_SKILL: u32 = 15541;
const BOSS_POS: (f32, f32, f32) = (100.0, 100.0, 100.0);
const VICTIM_POS: (f32, f32, f32) = (130.0, 100.0, 100.0);

fn test_server(plot_id: u32) -> Arc<GameServer> {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, ZONE)],
        Vec::new(),
    )
    .expect("world templates");
    for (id, name) in [
        (BOSS, "Winters"),
        (VICTIM, "Raider"),
        (METEOR_SPIRIT, "Meteor Spirit"),
    ] {
        data.systems.npcs.npc.templates.insert(
            id,
            NpcTemplate {
                id,
                name: name.into(),
                level: 50,
                ..NpcTemplate::default()
            },
        );
    }
    data.systems.npcs.npc_spawners = NpcSpawnerData::from_parts(
        vec![NpcSpawnerTemplate {
            id: 20,
            name: "meteor spirit spawner".into(),
            max_population: 10,
            spawn_delay_min: 0.0,
            spawn_delay_max: 0.0,
            ..NpcSpawnerTemplate::default()
        }],
        vec![NpcSpawnerNpc {
            id: 200,
            npc_spawner_template_id: 20,
            member_id: METEOR_SPIRIT,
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
            owner_type_id: 1, // BaseUnitType.Npc
            sub_type: METEOR_SPIRIT,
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
    let root = PlotEventTemplate {
        id: 1,
        plot_id,
        position: 1,
        target_update_method_id: 2, // OriginalTarget: the self-targeted boss
        tickets: 1,
        next_events: vec![PlotNextEvent {
            id: 10,
            event_id: 2,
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
        }],
        ..PlotEventTemplate::default()
    };
    let mut params = [0i32; 9];
    params[0] = 1; // shape (unused with max_targets 0)
    params[1] = 0; // max_targets: a bare random area
    params[2] = 1000; // 1 m scatter around the center
    params[6] = 4; // Hostile
    params[7] = 127;
    let child = PlotEventTemplate {
        id: 2,
        plot_id,
        position: 2,
        target_update_method_id: 7, // RandomArea
        target_update_method_params: params,
        tickets: 1,
        effects: vec![PlotEventEffect {
            position: 1,
            source_id: 1,
            target_id: 4,
            actual_id: 1,
            actual_type: "SpawnEffect".into(),
        }],
        ..PlotEventTemplate::default()
    };
    data.systems.skills.plots.events.insert(1, root);
    data.systems.skills.plots.events.insert(2, child);
    data.systems.skills.plots.trees.insert(
        plot_id,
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
                    children: Vec::new(),
                },
            ],
        },
    );
    data.systems.skills.add_skill(SkillTemplate {
        id: METEOR_SKILL,
        plot_id: Some(plot_id),
        plot_only: true,
        target_selection: SkillTargetSelection::Source as i32,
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
) -> WorldObject {
    let entity = Entity::new(obj_id, Npc::new(template_id));
    {
        let mut d = entity.data();
        d.unit.template_id = template_id;
        d.unit.hp = 1_000;
        d.unit.max_hp = 1_000;
        d.unit.transform.set_xyz(x, y, z);
        d.unit.transform.zone_id = ZONE;
    }
    let world = server.world.world(0).expect("world");
    world.spawn(&entity, &server.view_ctx());
    WorldObject::from(&entity)
}

async fn scatter_for(plot_id: u32, has_combat_target: bool) -> Vec<(f32, f32)> {
    let server = test_server(plot_id);
    let boss = spawn_npc(&server, 0x2000, BOSS, BOSS_POS);
    let victim = spawn_npc(&server, 0x2001, VICTIM, VICTIM_POS);
    if has_combat_target {
        boss.with_unit(|u| u.unit_mut().current_target = victim.obj_id());
    }
    let skill = SkillRun::new(
        server
            .game_data
            .systems
            .skills
            .skill(METEOR_SKILL)
            .expect("skill template")
            .clone(),
        50,
    );
    skill.state().tl_id = server
        .systems
        .skills
        .tl_ids
        .next_id(boss.obj_id(), METEOR_SKILL);
    let ctx = CastCtx {
        caster: boss.clone(),
        caster_caster: SkillCaster::Unit(boss.obj_id()),
        target: Target::Obj(boss.clone()),
        target_caster: SkillCastTarget::Unit(boss.obj_id()),
        skill_object: SkillObject::None,
    };
    let state = PlotState::new(skill.clone(), ctx);
    skill.state().active_plot = Some(state.clone());
    execute_tree(&server, plot_id, &state).await;
    let world = server.world.world(0).expect("world");
    world
        .all_npcs()
        .into_iter()
        .filter_map(|npc| {
            let d = npc.data();
            (d.unit.template_id == METEOR_SPIRIT)
                .then_some((d.unit.transform.x, d.unit.transform.y))
        })
        .collect()
}

fn distance(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

#[tokio::test]
async fn winter_meteor_random_area_follows_the_boss_combat_target() {
    let boss = (BOSS_POS.0, BOSS_POS.1);
    let victim = (VICTIM_POS.0, VICTIM_POS.1);
    for plot_id in [162, 1533, 1868] {
        // With a live current target the scatter centers on that target, not on the self-targeted boss.
        let positions = scatter_for(plot_id, true).await;
        assert_eq!(positions.len(), 1, "plot {plot_id} spawns one spirit");
        let p = positions[0];
        assert!(
            distance(p, victim) <= 5.0 && distance(p, boss) >= 20.0,
            "plot {plot_id}: spirit at {p:?} must center on the boss target {victim:?}, not {boss:?}"
        );
        // Without a combat target the previous (self) target remains the fallback center.
        let positions = scatter_for(plot_id, false).await;
        assert_eq!(positions.len(), 1, "plot {plot_id} spawns one spirit");
        let p = positions[0];
        assert!(
            distance(p, boss) <= 5.0 && distance(p, victim) >= 20.0,
            "plot {plot_id}: without a combat target the fallback center is {boss:?}, got {p:?}"
        );
    }
}

#[tokio::test]
async fn non_meteor_random_area_keeps_its_authored_center() {
    let boss = (BOSS_POS.0, BOSS_POS.1);
    let victim = (VICTIM_POS.0, VICTIM_POS.1);
    // A different plot with the same self-target + RandomArea shape still uses the previous
    // target (the boss) even when the boss has a current combat target.
    let positions = scatter_for(999, true).await;
    assert_eq!(positions.len(), 1);
    let p = positions[0];
    assert!(
        distance(p, boss) <= 5.0 && distance(p, victim) >= 20.0,
        "non-meteor plot 999 must keep the authored center {boss:?}, got {p:?}"
    );
}
