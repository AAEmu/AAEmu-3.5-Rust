//! 3.5 weighted effect selection and `SpawnEffect` placement:
//! * effect rows of different template types are independent alternatives (one weighted choice
//!   per type);
//! * `SpawnEffect` rows at distinct placements all apply (three Chained Souls around Hadir's
//!   tombstone, skill 16442), while rows at the same placement stay weighted alternatives;
//! * ordinary `BuffEffect` links are independent rows;
//! * `SpawnEffect.Apply` rolls `PosAngleMin..Max` and `PosDistanceMin..Max` (0 distance bounds
//!   fall back to 2..3 m).

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use aaemu_game::config::AppConfig;
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::GameData;
use aaemu_game::models::character::Character;
use aaemu_game::net::connection::ConnectionHandle;
use aaemu_game::server::GameServer;
use aaemu_game::systems::npcs::npc::data::NpcTemplate;
use aaemu_game::systems::npcs::npc::spawner_data::{
    NpcSpawnerData, NpcSpawnerNpc, NpcSpawnerTemplate,
};
use aaemu_game::systems::skills::data::effects::{
    BuffEffect, EffectKind, EffectTemplate, SpawnEffect,
};
use aaemu_game::systems::skills::data::{BuffTemplate, SkillEffect, SkillTemplate};
use aaemu_game::systems::skills::geometry::Target;
use aaemu_game::systems::skills::skill::{apply_effects, CastCtx};
use aaemu_game::systems::skills::state::SkillRun;
use aaemu_game::systems::skills::types::{
    ApplicationMethod, SkillCastTarget, SkillCaster, SkillObject, SkillTargetSelection,
};
use aaemu_game::world::{Player, PlayerRef, WorldObject};

const ZONE: u32 = 1;
const SOUL: u32 = 600;
const OTHER_SOUL: u32 = 601;

fn spawn_effect(id: u32, sub_type: u32, angle: f32, distance: f32) -> SpawnEffect {
    SpawnEffect {
        id,
        owner_type_id: 1,
        sub_type,
        pos_dir_id: 2,
        pos_angle_min: angle,
        pos_angle_max: angle,
        pos_distance_min: distance,
        pos_distance_max: distance,
        ori_dir_id: 2,
        ori_angle: 0.0,
        use_summoner_faction: false,
        life_time: 0.0,
        despawn_on_creator_death: false,
        use_summoner_aggro_target: false,
        mate_state_id: 0,
    }
}

fn skill_effect(effect_id: u32, kind: EffectKind, actual_id: u32, weight: i32) -> SkillEffect {
    SkillEffect {
        effect_id,
        template: Some((kind, actual_id)),
        weight,
        start_level: 0,
        end_level: 255,
        friendly: true,
        non_friendly: true,
        chance: 100,
        application_method: ApplicationMethod::Source as u32,
        ..SkillEffect::default()
    }
}

fn skill_template(id: u32, effects: Vec<SkillEffect>) -> SkillTemplate {
    SkillTemplate {
        id,
        target_type: 0,
        target_selection: SkillTargetSelection::Source as i32,
        target_area_radius: 0,
        effects,
        ..SkillTemplate::default()
    }
}

fn test_server(spawns: Vec<SpawnEffect>, mut extra: impl FnMut(&mut GameData)) -> GameServer {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, ZONE)],
        Vec::new(),
    )
    .expect("world templates");
    for id in [SOUL, OTHER_SOUL] {
        data.systems.npcs.npc.templates.insert(
            id,
            NpcTemplate {
                id,
                name: format!("Soul {id}"),
                level: 10,
                ..NpcTemplate::default()
            },
        );
    }
    let spawner_template = |id: u32| NpcSpawnerTemplate {
        id,
        name: format!("soul spawner {id}"),
        max_population: 10,
        spawn_delay_min: 0.0,
        spawn_delay_max: 0.0,
        ..NpcSpawnerTemplate::default()
    };
    data.systems.npcs.npc_spawners = NpcSpawnerData::from_parts(
        vec![spawner_template(20), spawner_template(21)],
        vec![
            NpcSpawnerNpc {
                id: 200,
                npc_spawner_template_id: 20,
                member_id: SOUL,
                member_type: "Npc".into(),
                weight: 1.0,
                unit_id: 0,
            },
            NpcSpawnerNpc {
                id: 201,
                npc_spawner_template_id: 21,
                member_id: OTHER_SOUL,
                member_type: "Npc".into(),
                weight: 1.0,
                unit_id: 0,
            },
        ],
    )
    .expect("spawner data");
    for spawn in spawns {
        let id = spawn.id;
        data.systems
            .skills
            .add_effect(EffectKind::SpawnEffect, EffectTemplate::Spawn(spawn), id);
    }
    extra(&mut data);
    let mut config = AppConfig::default();
    config.connections.mysql_provider.host = "127.0.0.1".into();
    config.connections.mysql_provider.port = 1;
    let db = sqlx::mysql::MySqlPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy_with(config.connections.mysql_provider.connect_options());
    let server = GameServer::new(config, db, data);
    aaemu_game::systems::skills::install_hooks(&server);
    aaemu_game::systems::npcs::install_hooks(&server);
    server
}

fn player_at(server: &GameServer, obj_id: u32, x: f32, y: f32) -> PlayerRef {
    let mut c = Character::new(1, 1001, Default::default());
    c.obj_id = obj_id;
    c.unit.name = "Hero".into();
    c.unit.level = 10;
    c.unit.hp = 5_000;
    c.unit.max_hp = 5_000;
    c.unit.transform.set_xyz(x, y, 10.0);
    c.unit.transform.zone_id = ZONE;
    let peer: SocketAddr = "127.0.0.1:50000".parse().expect("peer");
    let p = Player::new(c, ConnectionHandle::detached(1, peer, 1001));
    assert!(server.world.try_add_character(&p));
    let world = server.world.world(0).expect("world");
    world.spawn(&p, &server.view_ctx());
    p
}

fn apply_skill(server: &GameServer, player: &PlayerRef, template: SkillTemplate) {
    let skill = SkillRun::new(Arc::new(template), 1);
    let caster = WorldObject::from(player);
    apply_effects(
        server,
        &skill,
        &CastCtx {
            caster: caster.clone(),
            caster_caster: SkillCaster::Unit(caster.obj_id()),
            target: Target::Obj(caster.clone()),
            target_caster: SkillCastTarget::Unit(caster.obj_id()),
            skill_object: SkillObject::None,
        },
    );
}

fn spawned_positions(server: &GameServer, template_id: u32) -> Vec<(f32, f32)> {
    let world = server.world.world(0).expect("world");
    world
        .all_npcs()
        .into_iter()
        .filter_map(|npc| {
            let d = npc.data();
            (d.unit.template_id == template_id).then_some((d.unit.transform.x, d.unit.transform.y))
        })
        .collect()
}

#[tokio::test]
async fn distinct_spawn_effect_placements_all_apply() {
    let spawns = vec![
        spawn_effect(101, SOUL, 0.0, 5.0),
        spawn_effect(102, SOUL, 30.0, 5.0),
        spawn_effect(103, SOUL, 330.0, 5.0),
    ];
    let server = test_server(spawns, |_| {});
    let player = player_at(&server, 100, 100.0, 100.0);
    let template = skill_template(
        16442,
        vec![
            skill_effect(1, EffectKind::SpawnEffect, 101, 1),
            skill_effect(2, EffectKind::SpawnEffect, 102, 1),
            skill_effect(3, EffectKind::SpawnEffect, 103, 1),
        ],
    );
    apply_skill(&server, &player, template);
    let positions = spawned_positions(&server, SOUL);
    assert_eq!(
        positions.len(),
        3,
        "three SpawnEffects at distinct angles (0/30/330) spawn three NPCs"
    );
    for (x, y) in &positions {
        let distance = (x - 100.0).hypot(y - 100.0);
        assert!(
            (distance - 5.0).abs() < 0.01,
            "each summon is 5 m from the caster, got {distance}"
        );
    }
    let mut unique = positions.clone();
    unique.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    unique.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3);
    assert_eq!(
        unique.len(),
        3,
        "the three summons stand at distinct points"
    );
}

#[tokio::test]
async fn same_spawn_effect_placement_stays_a_weighted_alternative() {
    let spawns = vec![
        spawn_effect(101, SOUL, 15.0, 5.0),
        spawn_effect(102, OTHER_SOUL, 15.0, 5.0),
    ];
    let server = test_server(spawns, |_| {});
    let player = player_at(&server, 100, 100.0, 100.0);
    let template = skill_template(
        50001,
        vec![
            skill_effect(1, EffectKind::SpawnEffect, 101, 1),
            skill_effect(2, EffectKind::SpawnEffect, 102, 1),
        ],
    );
    apply_skill(&server, &player, template);
    let total =
        spawned_positions(&server, SOUL).len() + spawned_positions(&server, OTHER_SOUL).len();
    assert_eq!(
        total, 1,
        "SpawnEffect rows at the same placement are one weighted alternative group"
    );
}

#[tokio::test]
async fn ordinary_buff_links_and_another_effect_type_are_independent() {
    let spawns = vec![spawn_effect(101, SOUL, 0.0, 5.0)];
    let server = test_server(spawns, |data| {
        for buff_id in [700u32, 701] {
            data.systems.skills.add_buff(BuffTemplate {
                id: buff_id,
                duration: 600_000,
                ..BuffTemplate::default()
            });
        }
        for (actual_id, buff_id) in [(7001u32, 700u32), (7002, 701)] {
            data.systems.skills.add_effect(
                EffectKind::BuffEffect,
                EffectTemplate::Buff(BuffEffect {
                    id: actual_id,
                    buff_id: Some(buff_id),
                    chance: 100,
                    stack: 1,
                    ab_level: 0,
                }),
                actual_id,
            );
        }
    });
    let player = player_at(&server, 100, 100.0, 100.0);
    let template = skill_template(
        50002,
        vec![
            skill_effect(1, EffectKind::BuffEffect, 7001, 1),
            skill_effect(2, EffectKind::BuffEffect, 7002, 1),
            skill_effect(3, EffectKind::SpawnEffect, 101, 1),
        ],
    );
    apply_skill(&server, &player, template);
    let caster = WorldObject::from(&player);
    for buff_id in [700u32, 701] {
        assert!(
            caster.with_base_unit(|b| b.buffs().check_buff(buff_id)),
            "ordinary BuffEffect links apply independently (buff {buff_id})"
        );
    }
    assert_eq!(
        spawned_positions(&server, SOUL).len(),
        1,
        "the SpawnEffect type is selected in its own group"
    );
}

#[test]
fn spawn_effect_rolls_35_placement_ranges() {
    let fixed = spawn_effect(1, SOUL, 30.0, 5.0);
    for _ in 0..32 {
        assert_eq!(fixed.roll_placement(), (30.0, 5.0));
    }
    let ranged = SpawnEffect {
        pos_angle_min: 10.0,
        pos_angle_max: 20.0,
        pos_distance_min: 2.0,
        pos_distance_max: 4.0,
        ..spawn_effect(2, SOUL, 0.0, 0.0)
    };
    let mut angles = Vec::new();
    let mut distances = Vec::new();
    for _ in 0..128 {
        let (angle, distance) = ranged.roll_placement();
        assert!((10.0..20.0).contains(&angle), "angle {angle} in min..max");
        assert!(
            (2.0..4.0).contains(&distance),
            "distance {distance} in min..max"
        );
        angles.push(angle);
        distances.push(distance);
    }
    assert!(
        angles.windows(2).any(|w| w[0] != w[1]),
        "angle range rolls values"
    );
    assert!(
        distances.windows(2).any(|w| w[0] != w[1]),
        "distance range rolls values"
    );
    let zero_distance = spawn_effect(3, SOUL, 0.0, 0.0);
    for _ in 0..128 {
        let (angle, distance) = zero_distance.roll_placement();
        assert_eq!(angle, 0.0);
        assert!(
            (2.0..3.0).contains(&distance),
            "zero distance falls back to 2..3 m, got {distance}"
        );
    }
}
