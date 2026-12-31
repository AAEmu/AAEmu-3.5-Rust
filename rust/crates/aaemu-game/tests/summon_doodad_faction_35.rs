//! 3.5 `SummonDoodad`: a skill-summoned doodad inherits its summoner's faction (or the
//! template's explicit faction when `use_creator_faction` is false), so a later clout phase
//! that falls back to the doodad itself keeps the summoner's side instead of a null faction.

use std::time::Duration;

use aaemu_game::config::AppConfig;
use aaemu_game::data::world_data::SystemFaction;
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::GameData;
use aaemu_game::models::npc::Npc;
use aaemu_game::models::transform::PositionAndRotation;
use aaemu_game::server::GameServer;
use aaemu_game::systems::npcs::doodad::interactions::{self, world_interaction_type as wi};
use aaemu_game::systems::npcs::doodad::templates::DoodadTemplate;
use aaemu_game::systems::skills::geometry::PosUnit;
use aaemu_game::world::{Entity, NpcRef, WorldObject};

const ZONE: u32 = 1;
const CREATOR_FACTION: u32 = 115;
const TEMPLATE_FACTION: u32 = 102;
const UNKNOWN_FACTION: u32 = 9_999;
const TEMPLATE_CREATOR: u32 = 8_001;
const TEMPLATE_EXPLICIT: u32 = 8_002;
const TEMPLATE_INVALID: u32 = 8_003;
const TEMPLATE_UNKNOWN: u32 = 8_004;

fn test_server() -> GameServer {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, ZONE)],
        Vec::new(),
    )
    .expect("world templates");
    data.factions.add(SystemFaction {
        id: TEMPLATE_FACTION,
        ..SystemFaction::default()
    });
    data.systems.npcs.doodad.templates.insert(
        TEMPLATE_CREATOR,
        DoodadTemplate {
            id: TEMPLATE_CREATOR,
            use_creator_faction: true,
            faction_id: TEMPLATE_FACTION,
            ..DoodadTemplate::default()
        },
    );
    data.systems.npcs.doodad.templates.insert(
        TEMPLATE_EXPLICIT,
        DoodadTemplate {
            id: TEMPLATE_EXPLICIT,
            use_creator_faction: false,
            faction_id: TEMPLATE_FACTION,
            ..DoodadTemplate::default()
        },
    );
    data.systems.npcs.doodad.templates.insert(
        TEMPLATE_INVALID,
        DoodadTemplate {
            id: TEMPLATE_INVALID,
            use_creator_faction: false,
            faction_id: 0,
            ..DoodadTemplate::default()
        },
    );
    data.systems.npcs.doodad.templates.insert(
        TEMPLATE_UNKNOWN,
        DoodadTemplate {
            id: TEMPLATE_UNKNOWN,
            use_creator_faction: false,
            faction_id: UNKNOWN_FACTION,
            ..DoodadTemplate::default()
        },
    );
    let mut config = AppConfig::default();
    config.connections.mysql_provider.host = "127.0.0.1".into();
    config.connections.mysql_provider.port = 1;
    let db = sqlx::mysql::MySqlPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy_with(config.connections.mysql_provider.connect_options());
    GameServer::new(config, db, data)
}

fn spawn_npc(server: &GameServer, obj_id: u32, x: f32, y: f32, faction: u32) -> NpcRef {
    let npc = Entity::new(obj_id, Npc::new(1));
    {
        let mut d = npc.data();
        d.unit.hp = 1000;
        d.unit.max_hp = 1000;
        d.unit.faction_id = faction;
        d.unit.transform.set_xyz(x, y, 10.0);
    }
    let world = server.world.world(0).expect("world");
    world.spawn(&npc, &server.view_ctx());
    npc
}

fn summoned(server: &GameServer, template_id: u32) -> aaemu_game::world::DoodadRef {
    let world = server.world.world(0).expect("world");
    world
        .all_doodads()
        .into_iter()
        .find(|doodad| doodad.data().template_id == template_id)
        .expect("the interaction must summon the doodad")
}

#[tokio::test]
async fn object_target_summon_inherits_creator_or_template_faction() {
    for (template, expected) in [
        (TEMPLATE_CREATOR, CREATOR_FACTION),
        (TEMPLATE_EXPLICIT, TEMPLATE_FACTION),
        (TEMPLATE_INVALID, CREATOR_FACTION),
        (TEMPLATE_UNKNOWN, 0),
    ] {
        let server = test_server();
        let caster = spawn_npc(&server, 0x500, 100.0, 100.0, CREATOR_FACTION);
        let target = spawn_npc(&server, 0x501, 102.0, 100.0, TEMPLATE_FACTION);
        let caster_obj = WorldObject::from(&caster);
        let target_obj = WorldObject::from(&target);
        assert!(interactions::execute_interaction(
            &server,
            wi::SUMMON_DOODAD,
            &caster_obj,
            Some(&target_obj),
            1,
            template,
            None,
        ));
        assert_eq!(
            summoned(&server, template).data().faction_id,
            expected,
            "template {template}"
        );
    }
}

#[tokio::test]
async fn position_target_summon_inherits_creator_or_template_faction() {
    for (template, expected) in [
        (TEMPLATE_CREATOR, CREATOR_FACTION),
        (TEMPLATE_EXPLICIT, TEMPLATE_FACTION),
        (TEMPLATE_INVALID, CREATOR_FACTION),
        (TEMPLATE_UNKNOWN, 0),
    ] {
        let server = test_server();
        let caster = spawn_npc(&server, 0x500, 100.0, 100.0, CREATOR_FACTION);
        let caster_obj = WorldObject::from(&caster);
        let pos = PosUnit {
            instance_id: 0,
            zone_id: ZONE,
            pos: PositionAndRotation {
                x: 104.0,
                y: 100.0,
                z: 10.0,
                ..Default::default()
            },
        };
        interactions::summon_doodad_at(&server, &caster_obj, &pos, template);
        assert_eq!(
            summoned(&server, template).data().faction_id,
            expected,
            "template {template}"
        );
    }
}
