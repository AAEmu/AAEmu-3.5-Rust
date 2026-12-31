//! 3.5 `NpcSpawnerDespawnEffect` -> `SpawnManager.DespawnNpcEventSpawners` ->
//! `NpcSpawner.QueueEffectDespawns` (`TryQueueEffectDespawn(.., scheduleRespawn: false)`).

use std::time::Duration;

use aaemu_game::config::AppConfig;
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::GameData;
use aaemu_game::models::npc::Npc;
use aaemu_game::server::GameServer;
use aaemu_game::systems::npcs::doodad::spawner::{NpcSpawnerDef, SpawnerBase};
use aaemu_game::systems::npcs::npc::data::NpcTemplate;
use aaemu_game::systems::skills::data::effects::{EffectKind, EffectTemplate};
use aaemu_game::systems::skills::effects::{self, EffectArgs, EffectSource};
use aaemu_game::systems::skills::geometry::Target;
use aaemu_game::systems::skills::types::{CastAction, SkillCastTarget, SkillCaster, SkillObject};
use aaemu_game::world::{Entity, WorldObject};

const ZONE: u32 = 1;
const UNIT: u32 = 300;
const EVENT_SPAWNER_ID: u32 = 9001;
const EVENT_SPAWNER_KEY: u32 = 9002;

fn test_server() -> GameServer {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, ZONE)],
        Vec::new(),
    )
    .expect("world templates");
    data.systems.npcs.npc.templates.insert(
        UNIT,
        NpcTemplate {
            id: UNIT,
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
    aaemu_game::systems::npcs::install_hooks(&server);
    server
}

fn npc_obj(id: u32, x: f32, y: f32) -> WorldObject {
    let obj = WorldObject::from(Entity::new(id, Npc::new(UNIT)));
    obj.with_transform(|t| t.set_xyz(x, y, 10.0));
    obj
}

fn pending_ids(server: &GameServer) -> Vec<u32> {
    let mut ids: Vec<u32> = server
        .systems
        .npcs
        .spawns
        .get(0)
        .expect("spawn manager")
        .pending_despawns()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    ids.sort_unstable();
    ids
}

fn apply_npc_spawner_despawn(server: &GameServer, caster: &WorldObject, spawner_id: u32) {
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
    let template = EffectTemplate::NpcSpawnerDespawn { id: 55, spawner_id };
    effects::apply(
        server,
        EffectKind::NpcSpawnerDespawnEffect,
        &template,
        &args,
        None,
    );
}

#[tokio::test]
async fn npc_spawner_despawn_queues_only_the_matching_event_spawner_npcs() {
    let server = test_server();
    let world = server.world.world(0).expect("world");
    let ctx = server.view_ctx();
    let manager = server.systems.npcs.spawns.get_or_create(&world);
    let mut def = NpcSpawnerDef {
        base: SpawnerBase {
            spawner_id: EVENT_SPAWNER_KEY,
            unit_id: UNIT,
            ..SpawnerBase::default()
        },
        count: 1,
        npc_spawner_ids: vec![EVENT_SPAWNER_ID],
        placement_schedule_id: 0,
    };
    def.base.position.world_id = 0;
    def.base.position.zone_id = ZONE;
    def.base.position.x = 100.0;
    def.base.position.y = 100.0;
    def.base.position.z = 10.0;
    assert_eq!(manager.add_npc_spawner(&server, def), Ok(0));
    let spawner = manager
        .get_npc_spawner(EVENT_SPAWNER_ID)
        .into_iter()
        .next()
        .expect("event spawner");
    assert_eq!(spawner.spawner_id, EVENT_SPAWNER_KEY);

    // One NPC owned by the event spawner, one unlinked NPC in the same world.
    let caster = npc_obj(500, 100.0, 100.0);
    let owned = npc_obj(501, 101.0, 100.0);
    let other = npc_obj(502, 102.0, 100.0);
    for obj in [&caster, &owned, &other] {
        world.spawn(obj.clone(), &ctx);
    }
    world
        .npc(owned.obj_id())
        .expect("live owned")
        .data()
        .spawner_id = spawner.id;
    assert!(spawner.try_add_spawned(EVENT_SPAWNER_KEY, vec![owned.as_npc().unwrap().clone()]));
    server
        .systems
        .npcs
        .spawns
        .set_npc_spawner(owned.obj_id(), spawner.clone());

    // SpawnerId 0 and an unknown id do nothing.
    apply_npc_spawner_despawn(&server, &caster, 0);
    apply_npc_spawner_despawn(&server, &caster, 123_456);
    assert!(pending_ids(&server).is_empty());

    // Matching id queues the spawner-owned NPC once; the unlinked NPC is not its own.
    apply_npc_spawner_despawn(&server, &caster, EVENT_SPAWNER_ID);
    apply_npc_spawner_despawn(&server, &caster, EVENT_SPAWNER_ID);
    assert_eq!(pending_ids(&server), vec![owned.obj_id()]);
    assert!(
        world.npc(owned.obj_id()).is_some(),
        "queued, not deleted yet"
    );

    tokio::time::sleep(Duration::from_millis(140)).await;
    manager.check_respawns_tick(&server);
    assert!(pending_ids(&server).is_empty());
    assert!(world.npc(owned.obj_id()).is_none());
    assert!(world.npc(other.obj_id()).is_some());
    assert!(world.npc(caster.obj_id()).is_some());
    assert!(
        spawner.spawned_npcs().values().all(|v| v.is_empty()),
        "the spawner's despawn removed its NPC from SpawnedNpcs"
    );
    assert!(
        manager.pending_respawns().is_empty(),
        "NpcDespawn schedules no respawn"
    );
}
