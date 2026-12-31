//! 3.5 `RecoverExpEffect`: `HasPriestInReach` uses `WorldManager.GetAround<Npc>(character,
//! 25f)` (2D center distance, without model size), excludes dead NPCs, requires the character
//! itself as caster when `NeedPriest` is set, and answers `PriestCannotCreateBuff` (150).

use std::net::SocketAddr;
use std::time::Duration;

use aaemu_game::config::AppConfig;
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::{ExperienceTable, GameData, LevelTemplate};
use aaemu_game::models::character::Character;
use aaemu_game::models::npc::Npc;
use aaemu_game::net::connection::ConnectionHandle;
use aaemu_game::server::GameServer;
use aaemu_game::systems::npcs::npc::data::NpcTemplate;
use aaemu_game::systems::skills::data::effects::{EffectKind, EffectTemplate, RecoverExpEffect};
use aaemu_game::systems::skills::effects::{self, EffectArgs, EffectSource};
use aaemu_game::systems::skills::geometry::Target;
use aaemu_game::systems::skills::types::{CastAction, SkillCastTarget, SkillCaster, SkillObject};
use aaemu_game::world::{Entity, Player, PlayerRef, WorldObject};

const ZONE: u32 = 1;
const PRIEST: u32 = 502;
const LEVEL_10_START: i32 = 10_000;

fn test_server() -> GameServer {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, ZONE)],
        Vec::new(),
    )
    .expect("world templates");
    data.experience = ExperienceTable::from_templates(
        (1..=55u8)
            .map(|level| LevelTemplate {
                level,
                total_exp: i32::from(level) * 1_000,
                total_mate_exp: i32::from(level) * 1_000,
                skill_points: i32::from(level),
            })
            .collect(),
        55,
    )
    .expect("experience");
    data.systems.npcs.npc.templates.insert(
        PRIEST,
        NpcTemplate {
            id: PRIEST,
            name: "Nui Temple Priest".into(),
            level: 50,
            priest: true,
            ..NpcTemplate::default()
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
    aaemu_game::systems::economy::bridges::install(&server);
    server
}

fn player_at(server: &GameServer, obj_id: u32, x: f32, y: f32) -> PlayerRef {
    let mut c = Character::new(1, 1001, Default::default());
    c.obj_id = obj_id;
    c.unit.name = "Hero".into();
    c.unit.level = 10;
    c.experience = LEVEL_10_START;
    c.recoverable_exp = 500;
    c.unit.hp = 5_000;
    c.unit.max_hp = 5_000;
    c.labor_power = 100;
    c.unit.transform.set_xyz(x, y, 0.0);
    c.unit.transform.zone_id = ZONE;
    let peer: SocketAddr = "127.0.0.1:50000".parse().expect("peer");
    let p = Player::new(c, ConnectionHandle::detached(1, peer, 1001));
    assert!(server.world.try_add_character(&p));
    let world = server.world.world(0).expect("world");
    world.spawn(&p, &server.view_ctx());
    p
}

fn priest_at(server: &GameServer, obj_id: u32, x: f32, y: f32, hp: i32) -> WorldObject {
    let obj = WorldObject::from(Entity::new(obj_id, Npc::new(PRIEST)));
    obj.with_transform(|t| t.set_xyz(x, y, 0.0));
    obj.with_unit(|u| {
        u.unit_mut().hp = hp;
        u.unit_mut().max_hp = 5_000;
    });
    let world = server.world.world(0).expect("world");
    world.spawn(obj.clone(), &server.view_ctx());
    obj
}

fn apply_recover(
    server: &GameServer,
    caster: &WorldObject,
    target: &WorldObject,
    need_priest: bool,
    need_labor: bool,
) {
    let args = EffectArgs {
        caster: Some(caster.clone()),
        caster_caster: SkillCaster::Unit(caster.obj_id()),
        target: Target::Obj(target.clone()),
        target_caster: SkillCastTarget::Unit(target.obj_id()),
        cast: CastAction::Skill {
            skill_id: 1,
            tl_id: 1,
        },
        source: EffectSource::default(),
        skill_object: &SkillObject::None,
    };
    let template = EffectTemplate::RecoverExp(RecoverExpEffect {
        id: 1,
        need_money: false,
        need_labor_power: need_labor,
        need_priest,
        penaltied: false,
    });
    effects::apply(server, EffectKind::RecoverExpEffect, &template, &args, None);
}

fn state(player: &PlayerRef) -> (i32, i32, i16) {
    let c = player.data();
    (c.experience, c.recoverable_exp, c.labor_power)
}

#[tokio::test]
async fn priest_reach_is_25m_strict_two_dimensional_and_ignores_dead_priests() {
    // 24.99 m: inside GetAround<Npc>(character, 25f) -> the prayer restores exp and labor.
    let server = test_server();
    let player = player_at(&server, 100, 100.0, 100.0);
    let _priest = priest_at(&server, 200, 124.99, 100.0, 5_000);
    let p = WorldObject::from(&player);
    apply_recover(&server, &p, &p, true, true);
    assert_eq!(
        state(&player),
        (LEVEL_10_START + 500, 0, 90),
        "a priest within 25 m restores the recoverable exp and spends level labor"
    );

    // Exactly 25.0 m is outside (strict <): nothing changes.
    let server = test_server();
    let player = player_at(&server, 100, 100.0, 100.0);
    let _priest = priest_at(&server, 201, 125.0, 100.0, 5_000);
    let p = WorldObject::from(&player);
    apply_recover(&server, &p, &p, true, true);
    assert_eq!(
        state(&player),
        (LEVEL_10_START, 500, 100),
        "the 25 m radius is strict"
    );

    // A dead priest in reach is ignored (`!npc.IsDead`).
    let server = test_server();
    let player = player_at(&server, 100, 100.0, 100.0);
    let _priest = priest_at(&server, 202, 101.0, 100.0, 0);
    let p = WorldObject::from(&player);
    apply_recover(&server, &p, &p, true, true);
    assert_eq!(
        state(&player),
        (LEVEL_10_START, 500, 100),
        "a dead priest does not satisfy HasPriestInReach"
    );
}

#[tokio::test]
async fn recover_exp_requires_target_character_and_self_caster_for_the_priest_check() {
    let server = test_server();
    let player = player_at(&server, 100, 100.0, 100.0);
    let priest = priest_at(&server, 200, 102.0, 100.0, 5_000);
    let p = WorldObject::from(&player);

    // Caster is not the character (`!ReferenceEquals(caster, character)`).
    apply_recover(&server, &priest, &p, true, true);
    assert_eq!(state(&player), (LEVEL_10_START, 500, 100));

    // Target is not a Character (`target is not Character -> return`).
    apply_recover(&server, &p, &priest, true, true);
    assert_eq!(state(&player), (LEVEL_10_START, 500, 100));

    // Without NeedPriest the distant priest is irrelevant and no labor is spent.
    let server = test_server();
    let player = player_at(&server, 100, 100.0, 100.0);
    let p = WorldObject::from(&player);
    apply_recover(&server, &p, &p, false, false);
    assert_eq!(state(&player), (LEVEL_10_START + 500, 0, 100));
}
