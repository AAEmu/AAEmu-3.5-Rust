//! 3.5 Salphira's Fire buffs 2574 / 15454 are put out on water contact (`BuffRemoveOn.Water`)
//! even in shallow water (the character may not be submerged), while other buffs stay.

use std::net::SocketAddr;
use std::time::Duration;

use aaemu_game::config::AppConfig;
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::GameData;
use aaemu_game::models::character::{Character, Inventory};
use aaemu_game::net::connection::ConnectionHandle;
use aaemu_game::server::GameServer;
use aaemu_game::systems::ai::physics;
use aaemu_game::systems::ai::physics::water::{WaterBodyArea, WaterBodyAreaType};
use aaemu_game::systems::skills::buffs;
use aaemu_game::systems::skills::controllers::Vec3;
use aaemu_game::systems::skills::data::BuffTemplate;
use aaemu_game::systems::skills::water;
use aaemu_game::world::{Player, PlayerRef, WorldObject};

const ZONE: u32 = 1;
const SALPHIRA_FIRE: u32 = 2574;
const SALPHIRA_FIRE_HARD: u32 = 15454;
const CONTROL: u32 = 9500;

fn test_server() -> GameServer {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, ZONE)],
        Vec::new(),
    )
    .expect("world templates");
    for id in [SALPHIRA_FIRE, SALPHIRA_FIRE_HARD, CONTROL] {
        data.systems.skills.add_buff(BuffTemplate {
            id,
            duration: 600_000,
            kind: 2,
            ..BuffTemplate::default()
        });
    }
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

fn player_at(server: &GameServer, x: f32, y: f32, z: f32) -> PlayerRef {
    let mut c = Character::new(1, 1001, Default::default());
    c.obj_id = 0x100;
    c.unit.name = "Hero".into();
    c.unit.level = 10;
    c.unit.hp = 1_000;
    c.unit.max_hp = 1_000;
    c.unit.mp = 1_000;
    c.unit.max_mp = 1_000;
    c.inventory = Inventory::standalone(1, 50, 50);
    c.unit.transform.set_xyz(x, y, z);
    c.unit.transform.zone_id = ZONE;
    let peer: SocketAddr = "127.0.0.1:50000".parse().expect("peer");
    let p = Player::new(c, ConnectionHandle::detached(1, peer, 1001));
    assert!(server.world.try_add_character(&p));
    let world = server.world.world(0).expect("world");
    world.spawn(&p, &server.view_ctx());
    p
}

fn add(server: &GameServer, p: &WorldObject, buff_id: u32) {
    buffs::add_buff_by_id(server, p, buff_id, p, 0);
    assert!(p.with_base_unit(|b| b.buffs().check_buff(buff_id)));
}

fn has(p: &WorldObject, buff_id: u32) -> bool {
    p.with_base_unit(|b| b.buffs().check_buff(buff_id))
}

#[tokio::test]
async fn salphira_fire_extinguishes_in_shallow_water_but_other_buffs_stay() {
    let server = test_server();
    let world = server.world.world(0).expect("world");
    let mut pool = WaterBodyArea::new("test pool", WaterBodyAreaType::Polygon);
    pool.depth = 5.0;
    pool.points = vec![
        Vec3::new(10.0, 10.0, 110.0),
        Vec3::new(20.0, 10.0, 110.0),
        Vec3::new(20.0, 20.0, 110.0),
        Vec3::new(10.0, 20.0, 110.0),
        Vec3::new(10.0, 10.0, 110.0),
    ];
    pool.update_bounds();
    physics::world_water(&server, &world).add(pool);

    // Dry ground above the ocean keeps all three buffs.
    let player = player_at(&server, 30.0, 30.0, 109.0);
    let obj = WorldObject::from(&player);
    for id in [SALPHIRA_FIRE, SALPHIRA_FIRE_HARD, CONTROL] {
        add(&server, &obj, id);
    }
    water::update_character_under_water(&server, &player);
    for id in [SALPHIRA_FIRE, SALPHIRA_FIRE_HARD, CONTROL] {
        assert!(has(&obj, id), "dry ground keeps buff {id}");
    }

    // The pool is 1 m shallow (feet at 109, surface at 110): the character is not submerged,
    // yet water contact triggers BuffRemoveOn.Water for both Salphira's Fire debuffs.
    obj.with_transform(|t| t.set_xyz(15.0, 15.0, 109.0));
    water::update_character_under_water(&server, &player);
    assert!(
        !player.data().unit.is_under_water,
        "shallow water does not submerge the character"
    );
    assert!(
        !has(&obj, SALPHIRA_FIRE),
        "Salphira's Fire (2574) is extinguished by water contact"
    );
    assert!(
        !has(&obj, SALPHIRA_FIRE_HARD),
        "Salphira's Fire (15454) is extinguished by water contact"
    );
    assert!(
        has(&obj, CONTROL),
        "an unrelated buff is not removed by Water"
    );

    // Re-applying the fire while already standing in the water is extinguished on the next
    // water-contact update (the Wet early-return must not skip the removal check).
    add(&server, &obj, SALPHIRA_FIRE);
    add(&server, &obj, SALPHIRA_FIRE_HARD);
    water::update_character_under_water(&server, &player);
    assert!(!has(&obj, SALPHIRA_FIRE));
    assert!(!has(&obj, SALPHIRA_FIRE_HARD));
    assert!(has(&obj, CONTROL));
}
