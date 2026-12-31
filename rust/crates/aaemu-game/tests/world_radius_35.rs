//! 3.5 `WorldInstance.GetUnitsWithinRadius` / `GetDoodadsWithinRadius`
//! (`GetObjectsWithinRadius`): sector-box radius queries and the sparse-index branch.

use std::time::Duration;

use aaemu_game::config::AppConfig;
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::GameData;
use aaemu_game::models::doodad::Doodad;
use aaemu_game::models::npc::Npc;
use aaemu_game::server::GameServer;
use aaemu_game::world::{Entity, ViewCtx, WorldInstance, WorldObject};

fn test_server() -> GameServer {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, 1)],
        Vec::new(),
    )
    .expect("world templates");
    let mut config = AppConfig::default();
    config.connections.mysql_provider.host = "127.0.0.1".into();
    config.connections.mysql_provider.port = 1;
    let db = sqlx::mysql::MySqlPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy_with(config.connections.mysql_provider.connect_options());
    GameServer::new(config, db, data)
}

fn npc_at(id: u32, x: f32, y: f32) -> WorldObject {
    let obj = WorldObject::from(Entity::new(id, Npc::new(1)));
    obj.with_transform(|t| t.set_xyz(x, y, 0.0));
    obj
}

fn doodad_at(id: u32, x: f32, y: f32) -> WorldObject {
    let obj = WorldObject::from(Entity::new(id, Doodad::new(1)));
    obj.with_transform(|t| t.set_xyz(x, y, 0.0));
    obj
}

fn spawn(world: &WorldInstance, ctx: &ViewCtx<'_>, obj: &WorldObject) {
    world.spawn(obj.clone(), ctx);
}

fn ids(mut objects: Vec<WorldObject>) -> Vec<u32> {
    let mut v: Vec<u32> = objects.drain(..).map(|o| o.obj_id()).collect();
    v.sort_unstable();
    v
}

#[tokio::test]
async fn units_within_radius_matches_csharp_grid_and_sparse_index_branches() {
    let server = test_server();
    let world = server.world.world(0).expect("main world");
    let ctx = server.view_ctx();

    // 2x2 cells = 32x32 regions of 64 m. Source at (256, 256) is in region (4, 4).
    let source = npc_at(1, 256.0, 256.0);
    let near = npc_at(2, 261.0, 256.0); // dist 5
    let inside = npc_at(3, 256.0, 265.9); // dist 9.9
    let edge = npc_at(4, 256.0, 266.0); // dist 10: strict < excludes it
    let far_region = npc_at(5, 60.0, 256.0); // dist 196, region (0,4), 4 regions away
    let far = npc_at(6, 60.0, 200.0); // dist > 200
    let doodad_in = doodad_at(7, 259.0, 256.0);
    let doodad_far = doodad_at(8, 256.0, 300.0); // dist 44
    let orphan = npc_at(9, 256.0, 256.0);
    world.add_object(orphan.clone()); // object table only, no region (C# obj.Region == null)
    for obj in [
        &source,
        &near,
        &inside,
        &edge,
        &far_region,
        &far,
        &doodad_in,
        &doodad_far,
    ] {
        spawn(&world, &ctx, obj);
    }

    // Small radius: sector box path (2x1 sectors), excludes source / non-units / outside.
    let small = ids(world.units_within_radius(&source, 10.0));
    assert_eq!(
        small,
        vec![2, 3],
        "edge at exactly 10 m is outside (strict <)"
    );
    assert!(!small.contains(&source.obj_id()));
    assert!(!small.contains(&doodad_in.obj_id()));
    assert!(!small.contains(&orphan.obj_id()));

    // Radius 200 spans 7x7 sectors (> 25) and the sparse index path finds the unit four
    // regions away (196 m) while rejecting the one beyond 200 m; orphan (no region) skipped.
    let large = ids(world.units_within_radius(&source, 200.0));
    assert_eq!(large, vec![2, 3, 4, 5]);
    assert!(!large.contains(&far.obj_id()));

    // Doodads are indexed separately.
    let mut doodads: Vec<u32> = world
        .doodads_within_radius(&source, 200.0)
        .into_iter()
        .map(|d| d.obj_id)
        .collect();
    doodads.sort_unstable();
    assert_eq!(doodads, vec![7, 8]);
    assert!(world.doodads_within_radius(&source, 0.0).is_empty());
    assert!(world.units_within_radius(&source, 0.0).is_empty());
    assert!(world.units_within_radius(&source, -1.0).is_empty());

    // A doodad as source excludes itself too.
    let doodad_obj = WorldObject::from(world.doodad(doodad_in.obj_id()).expect("doodad"));
    let near_doodads: Vec<u32> = world
        .doodads_within_radius(&doodad_obj, 5.0)
        .into_iter()
        .map(|d| d.obj_id)
        .collect();
    assert!(!near_doodads.contains(&doodad_in.obj_id()));
    assert!(near_doodads.is_empty());
}

#[tokio::test]
async fn units_within_radius_crosses_a_sector_boundary() {
    let server = test_server();
    let world = server.world.world(0).expect("main world");
    let ctx = server.view_ctx();
    let source = npc_at(11, 63.0, 63.0); // region (0,0)
    let across = npc_at(12, 65.0, 64.0); // region (1,1), dist sqrt(5) < 3
    let too_far = npc_at(13, 67.0, 63.0); // dist 4 > 3
    for obj in [&source, &across, &too_far] {
        spawn(&world, &ctx, obj);
    }
    assert_eq!(ids(world.units_within_radius(&source, 3.0)), vec![12]);
}

#[tokio::test]
async fn units_within_radius_uses_parent_composed_world_position() {
    let server = test_server();
    let world = server.world.world(0).expect("main world");
    let ctx = server.view_ctx();
    let parent = npc_at(21, 300.0, 300.0);
    let child = npc_at(22, 10.0, 0.0); // local offset to the parent
    spawn(&world, &ctx, &parent);
    world.attach_child(&parent, &child);
    spawn(&world, &ctx, &child);
    // Child's world position is (310, 300): near a source at (309, 300); local (10,0) would
    // not be near a source at (10, 0).
    let near_child = npc_at(23, 309.0, 300.0);
    spawn(&world, &ctx, &near_child);
    let at_local = npc_at(24, 10.0, 0.0);
    spawn(&world, &ctx, &at_local);
    let from_near_child = ids(world.units_within_radius(&near_child, 2.0));
    assert!(
        from_near_child.contains(&22),
        "child composed with parent transform"
    );
    assert!(!from_near_child.contains(&24));
    let from_local = ids(world.units_within_radius(&at_local, 2.0));
    assert!(!from_local.contains(&22));
    assert!(!from_local.contains(&21));
}
