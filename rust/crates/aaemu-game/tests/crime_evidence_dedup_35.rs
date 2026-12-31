//! 3.5 `CrimeManager.GenerateEvidenceFromDamage`: the duplicate small-bloodstain check uses
//! `GetAround<Doodad>(victim, 1.5f)` (strict 2D center radius) and matches the stain's
//! template 877, owner character id and victim id in `Data`; `GenerateEvidenceFromKill` has no
//! such deduplication.

use std::net::SocketAddr;
use std::time::Duration;

use aaemu_game::config::AppConfig;
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::GameData;
use aaemu_game::models::character::Character;
use aaemu_game::models::doodad::{doodad_owner_type, Doodad};
use aaemu_game::net::connection::ConnectionHandle;
use aaemu_game::server::GameServer;
use aaemu_game::systems::npcs::doodad::templates::DoodadTemplate;
use aaemu_game::world::{Entity, Player, PlayerRef, WorldObject};

const ZONE: u32 = 1;
const SMALL_BLOODSTAIN: u32 = 877;
const LARGE_BLOODSTAIN: u32 = 878;

fn test_server() -> GameServer {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, ZONE)],
        Vec::new(),
    )
    .expect("world templates");
    for id in [SMALL_BLOODSTAIN, LARGE_BLOODSTAIN] {
        data.systems.npcs.doodad.templates.insert(
            id,
            DoodadTemplate {
                id,
                ..DoodadTemplate::default()
            },
        );
    }
    let mut config = AppConfig::default();
    config.connections.mysql_provider.host = "127.0.0.1".into();
    config.connections.mysql_provider.port = 1;
    let db = sqlx::mysql::MySqlPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy_with(config.connections.mysql_provider.connect_options());
    let server = GameServer::new(config, db, data);
    aaemu_game::systems::social::install_hooks(&server);
    aaemu_game::systems::npcs::install_hooks(&server);
    server
}

fn player_at(server: &GameServer, id: u32, obj_id: u32, x: f32, y: f32) -> PlayerRef {
    let mut c = Character::new(id, 1001, Default::default());
    c.obj_id = obj_id;
    c.unit.name = format!("P{id}");
    c.unit.level = 10;
    c.unit.transform.set_xyz(x, y, 110.0);
    c.unit.transform.zone_id = ZONE;
    let peer: SocketAddr = "127.0.0.1:50000".parse().expect("peer");
    let p = Player::new(c, ConnectionHandle::detached(id, peer, 1001));
    assert!(server.world.try_add_character(&p));
    let world = server.world.world(0).expect("world");
    world.spawn(&p, &server.view_ctx());
    p
}

fn bloodstains(server: &GameServer, template_id: u32) -> Vec<(u32, i32)> {
    let world = server.world.world(0).expect("world");
    let mut v: Vec<(u32, i32)> = world
        .all_doodads()
        .into_iter()
        .filter_map(|d| {
            let data = d.data();
            (data.template_id == template_id).then_some((data.owner_id, data.data))
        })
        .collect();
    v.sort_unstable();
    v
}

#[tokio::test]
async fn damage_evidence_is_deduplicated_within_1_5m_of_the_victim() {
    let server = test_server();
    let criminal = player_at(&server, 1, 100, 100.0, 100.0);
    let victim = player_at(&server, 3, 103, 103.0, 100.0);
    let c_obj = WorldObject::from(&criminal);
    let v_obj = WorldObject::from(&victim);
    let crimes = &server.systems.social.crimes;

    let first = crimes.generate_evidence_from_damage(
        &server,
        &c_obj,
        &v_obj,
        Some(&criminal),
        Some(&victim),
    );
    assert!(first.is_some());
    assert_eq!(bloodstains(&server, SMALL_BLOODSTAIN), vec![(1, 3)]);
    // A second damage at the same position finds the stain within 1.5 m and creates nothing.
    let second = crimes.generate_evidence_from_damage(
        &server,
        &c_obj,
        &v_obj,
        Some(&criminal),
        Some(&victim),
    );
    assert!(second.is_none());
    assert_eq!(bloodstains(&server, SMALL_BLOODSTAIN), vec![(1, 3)]);

    // Moving the victim out of the 1.5 m radius allows a new stain.
    victim.data().unit.transform.set_xyz(110.0, 100.0, 110.0);
    let moved = crimes.generate_evidence_from_damage(
        &server,
        &c_obj,
        &v_obj,
        Some(&criminal),
        Some(&victim),
    );
    assert!(moved.is_some());
    assert_eq!(bloodstains(&server, SMALL_BLOODSTAIN), vec![(1, 3), (1, 3)]);

    // GenerateEvidenceFromKill has no duplicate check (large bloodstains).
    let k1 = crimes.generate_evidence_from_kill(&server, &c_obj, Some(&criminal), Some(&victim));
    let k2 = crimes.generate_evidence_from_kill(&server, &c_obj, Some(&criminal), Some(&victim));
    assert!(k1.is_some() && k2.is_some());
    assert_eq!(bloodstains(&server, LARGE_BLOODSTAIN).len(), 2);
}

#[tokio::test]
async fn damage_evidence_radius_is_strict_and_requires_the_same_owner_and_victim_data() {
    let server = test_server();
    let criminal = player_at(&server, 1, 100, 100.0, 100.0);
    let victim = player_at(&server, 3, 103, 100.0, 100.0);
    let c_obj = WorldObject::from(&criminal);
    let v_obj = WorldObject::from(&victim);
    let crimes = &server.systems.social.crimes;
    let world = server.world.world(0).expect("world");

    // At exactly 1.5 m the existing small stain is outside the strict radius.
    let stain = Entity::new(0x500, {
        let mut d = Doodad::new(SMALL_BLOODSTAIN);
        d.owner_type = doodad_owner_type::CHARACTER;
        d.owner_id = 1;
        d.data = 3;
        d
    });
    stain.data().transform.set_xyz(101.5, 100.0, 110.0);
    world.spawn(&stain, &server.view_ctx());
    let created = crimes
        .generate_evidence_from_damage(&server, &c_obj, &v_obj, Some(&criminal), Some(&victim))
        .expect("1.5 m boundary is excluded (strict <)");
    world.delete(&created);

    // Just inside 1.5 m: same owner and victim data suppress the new stain.
    stain.data().transform.set_xyz(101.4, 100.0, 110.0);
    let suppressed = crimes.generate_evidence_from_damage(
        &server,
        &c_obj,
        &v_obj,
        Some(&criminal),
        Some(&victim),
    );
    assert!(suppressed.is_none());

    // Another owner or another victim id does not suppress it.
    stain.data().owner_id = 2;
    let other_owner = crimes
        .generate_evidence_from_damage(&server, &c_obj, &v_obj, Some(&criminal), Some(&victim))
        .expect("different owner is not suppressed");
    world.delete(&other_owner);
    stain.data().owner_id = 1;
    stain.data().data = 99;
    let other_victim = crimes
        .generate_evidence_from_damage(&server, &c_obj, &v_obj, Some(&criminal), Some(&victim))
        .expect("different victim data is not suppressed");
    world.delete(&other_victim);
}
