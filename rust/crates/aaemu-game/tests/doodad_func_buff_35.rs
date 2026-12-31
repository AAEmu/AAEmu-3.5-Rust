//! 3.5 `DoodadFuncBuff.Use`: `GetAround<BaseUnit>(caster, radius, useModelSize: true)` (every
//! base unit, including a `Gimmick`; the caster only for a non-positive radius) and no phase or
//! phase-data advance (`Count` is unused in 3.5).

use std::time::Duration;

use aaemu_game::config::AppConfig;
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::GameData;
use aaemu_game::models::doodad::Doodad;
use aaemu_game::models::gimmick::Gimmick;
use aaemu_game::models::npc::Npc;
use aaemu_game::server::GameServer;
use aaemu_game::systems::npcs::doodad::funcs::use_func;
use aaemu_game::systems::npcs::doodad::runtime::DoodadCtx;
use aaemu_game::systems::npcs::doodad::templates::{DoodadFuncBuff, FuncTemplate};
use aaemu_game::systems::skills::data::BuffTemplate;
use aaemu_game::world::{Entity, WorldObject};

const ZONE: u32 = 1;
const BUFF: u32 = 700;
const DOODAD: u32 = 1000;

fn test_server() -> GameServer {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, ZONE)],
        Vec::new(),
    )
    .expect("world templates");
    data.systems.skills.add_buff(BuffTemplate {
        id: BUFF,
        duration: 600_000,
        ..BuffTemplate::default()
    });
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

fn npc_at(id: u32, x: f32, y: f32) -> WorldObject {
    let obj = WorldObject::from(Entity::new(id, Npc::new(1)));
    obj.with_transform(|t| t.set_xyz(x, y, 0.0));
    obj
}

fn has_buff(obj: &WorldObject, buff_id: u32) -> bool {
    obj.with_base_unit(|b| b.buffs().check_buff(buff_id))
}

#[tokio::test]
async fn doodad_func_buff_applies_around_base_units_without_advancing_the_phase() {
    let server = test_server();
    let world = server.world.world(0).expect("world");
    let ctx = server.view_ctx();
    let caster = npc_at(10, 100.0, 100.0);
    let near = npc_at(11, 101.0, 100.0);
    let far = npc_at(12, 120.0, 100.0);
    let doodad_obj = WorldObject::from(Entity::new(13, Doodad::new(DOODAD)));
    doodad_obj.with_transform(|t| t.set_xyz(102.0, 100.0, 0.0));
    let gimmick = WorldObject::from(Entity::new(14, Gimmick::new(1)));
    gimmick.with_transform(|t| t.set_xyz(103.0, 100.0, 0.0));
    for obj in [&caster, &near, &far, &doodad_obj, &gimmick] {
        world.spawn(obj.clone(), &ctx);
    }
    let doodad = doodad_obj.as_doodad().expect("doodad").clone();
    {
        let mut d = doodad.data();
        d.phase.to_next_phase = false;
        d.data = 0;
    }
    let doodad_ctx = DoodadCtx::new(&server, world.clone(), doodad.clone());

    // Non-positive radius: the caster only; Count is not a phase/progress counter in 3.5.
    let caster_only = FuncTemplate::Buff(DoodadFuncBuff {
        id: 1,
        buff_id: BUFF,
        radius: 0.0,
        count: 3,
        ..Default::default()
    });
    assert!(use_func(&caster_only, &doodad_ctx, Some(&caster), 0, 0));
    assert!(has_buff(&caster, BUFF), "radius 0 buffs the caster");
    assert!(!has_buff(&near, BUFF));
    assert!(!has_buff(&doodad_obj, BUFF));
    assert!(!has_buff(&gimmick, BUFF));
    {
        let d = doodad.data();
        assert!(
            !d.phase.to_next_phase,
            "DoodadFuncBuff must not advance the phase"
        );
        assert_eq!(d.data, 0, "DoodadFuncBuff must not touch phase data");
    }

    // Positive radius: GetAround<BaseUnit>(caster, radius, useModelSize: true), excluding the
    // caster, including the doodad and a Gimmick (Unit : BaseUnit), excluding the far NPC.
    let around = FuncTemplate::Buff(DoodadFuncBuff {
        id: 2,
        buff_id: BUFF,
        radius: 10.0,
        count: 3,
        ..Default::default()
    });
    assert!(use_func(&around, &doodad_ctx, Some(&caster), 0, 0));
    assert!(has_buff(&near, BUFF), "nearby unit receives the buff");
    assert!(
        has_buff(&doodad_obj, BUFF),
        "doodad is a BaseUnit and receives it"
    );
    assert!(
        has_buff(&gimmick, BUFF),
        "Gimmick is a Unit/BaseUnit and receives it"
    );
    assert!(!has_buff(&far, BUFF), "unit outside the radius is skipped");
    {
        let d = doodad.data();
        assert!(!d.phase.to_next_phase);
        assert_eq!(d.data, 0);
    }
}
