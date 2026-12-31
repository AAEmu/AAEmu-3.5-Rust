//! 3.5 `SpawnGimmickEffect.Apply` post-spawn targeting: an NPC caster's gimmick gets
//! `CurrentTarget` from the caster's `CurrentTarget` when it is a `Character`, else the first
//! `Character` from `WorldManager.GetAround<Character>(casterUnit)`; a non-NPC caster does not
//! link `Unit.Gimmick` and leaves the gimmick target unset.

use std::net::SocketAddr;
use std::time::Duration;

use aaemu_game::config::AppConfig;
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::GameData;
use aaemu_game::models::character::Character;
use aaemu_game::models::npc::Npc;
use aaemu_game::net::connection::ConnectionHandle;
use aaemu_game::server::GameServer;
use aaemu_game::systems::npcs::gimmick::GimmickTemplate;
use aaemu_game::systems::skills::data::effects::{EffectKind, EffectTemplate, SpawnGimmickEffect};
use aaemu_game::systems::skills::effects::{self, EffectArgs, EffectSource};
use aaemu_game::systems::skills::geometry::Target;
use aaemu_game::systems::skills::types::{CastAction, SkillCastTarget, SkillCaster, SkillObject};
use aaemu_game::world::{Entity, Player, PlayerRef, WorldObject};

const ZONE: u32 = 1;
const GIMMICK: u32 = 50;

fn test_server() -> GameServer {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 4, 4, ZONE)],
        Vec::new(),
    )
    .expect("world templates");
    data.systems.npcs.gimmick.templates.insert(
        GIMMICK,
        GimmickTemplate {
            id: GIMMICK,
            life_time: 10_000,
            ..GimmickTemplate::default()
        },
    );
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

fn npc_at(server: &GameServer, id: u32, x: f32, y: f32) -> WorldObject {
    let obj = WorldObject::from(Entity::new(id, Npc::new(1)));
    obj.with_transform(|t| t.set_xyz(x, y, 10.0));
    let world = server.world.world(0).expect("world");
    world.spawn(obj.clone(), &server.view_ctx());
    obj
}

fn player_at(server: &GameServer, obj_id: u32, x: f32, y: f32) -> PlayerRef {
    let mut c = Character::new(obj_id, 1001, Default::default());
    c.obj_id = obj_id;
    c.unit.name = format!("P{obj_id}");
    c.unit.level = 10;
    c.unit.transform.set_xyz(x, y, 10.0);
    c.unit.transform.zone_id = ZONE;
    let peer: SocketAddr = "127.0.0.1:50000".parse().expect("peer");
    let p = Player::new(c, ConnectionHandle::detached(1, peer, 1001));
    assert!(server.world.try_add_character(&p));
    let world = server.world.world(0).expect("world");
    world.spawn(&p, &server.view_ctx());
    p
}

fn apply_spawn_gimmick(server: &GameServer, caster: &WorldObject) {
    let args = EffectArgs {
        caster: Some(caster.clone()),
        caster_caster: SkillCaster::Unit(caster.obj_id()),
        target: Target::Obj(caster.clone()),
        target_caster: SkillCastTarget::Unit(caster.obj_id()),
        cast: CastAction::Skill {
            skill_id: 1,
            tl_id: 1,
        },
        source: EffectSource::default(),
        skill_object: &SkillObject::None,
    };
    let template = EffectTemplate::SpawnGimmick(SpawnGimmickEffect {
        id: 1,
        gimmick_id: GIMMICK,
        offset_from_source: false,
        offset_coordinate_id: 1,
        offset: [0.0; 3],
        scale: 1.0,
        velocity_coordinate_id: 0,
        velocity: [0.0; 3],
        ang_vel_coordinate_id: 0,
        ang_vel: [0.0; 3],
    });
    effects::apply(
        server,
        EffectKind::SpawnGimmickEffect,
        &template,
        &args,
        None,
    );
}

fn gimmick_target(server: &GameServer) -> u32 {
    let active = server.systems.npcs.gimmicks.for_world(0).active();
    assert_eq!(active.len(), 1, "one gimmick spawned");
    let target = active[0].gimmick.data().unit.current_target;
    target
}

#[tokio::test]
async fn npc_spawn_gimmick_targets_its_character_target_then_a_nearby_character() {
    // 1. Caster CurrentTarget is a Character (even far away): it wins over a closer player.
    let server = test_server();
    let caster = npc_at(&server, 10, 100.0, 100.0);
    let far = player_at(&server, 100, 500.0, 500.0);
    let _near = player_at(&server, 101, 101.0, 100.0);
    caster.with_unit(|u| u.unit_mut().current_target = far.obj_id);
    apply_spawn_gimmick(&server, &caster);
    assert_eq!(gimmick_target(&server), far.obj_id);

    // 2. No Character CurrentTarget: first Character from GetAround<Character>(caster).
    let server = test_server();
    let caster = npc_at(&server, 10, 100.0, 100.0);
    let near = player_at(&server, 100, 101.0, 100.0);
    apply_spawn_gimmick(&server, &caster);
    assert_eq!(gimmick_target(&server), near.obj_id);

    // 3. A non-Character CurrentTarget falls through to GetAround<Character>(caster).
    let server = test_server();
    let caster = npc_at(&server, 10, 100.0, 100.0);
    let other = npc_at(&server, 11, 102.0, 100.0);
    let near = player_at(&server, 100, 103.0, 100.0);
    caster.with_unit(|u| u.unit_mut().current_target = other.obj_id());
    apply_spawn_gimmick(&server, &caster);
    assert_eq!(gimmick_target(&server), near.obj_id);
}

#[tokio::test]
async fn non_npc_spawn_gimmick_leaves_the_gimmick_target_unset() {
    let server = test_server();
    let caster = player_at(&server, 100, 100.0, 100.0);
    let _near = player_at(&server, 101, 101.0, 100.0);
    apply_spawn_gimmick(&server, &WorldObject::from(&caster));
    assert_eq!(
        gimmick_target(&server),
        0,
        "C# links Unit.Gimmick only for an Npc caster"
    );
}
