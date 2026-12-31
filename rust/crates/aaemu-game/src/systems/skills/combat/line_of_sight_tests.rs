//! 3.5 combat line of sight tests (`AAC3500` 5e23fb2): chest ray, static geometry, closed and
//! opened door/gate phase models, non-blocking ordinary doodads, friendly/non-character targets,
//! clearances and non-finite fail-closed input.

use std::sync::Arc;

use aaemu_physics::math::Vec3;

use crate::data::world_data::{FactionRelation, SystemFaction};
use crate::data::GameData;
use crate::models::doodad::{doodad_owner_type, Doodad};
use crate::models::npc::Npc;
use crate::systems::ai::collision::flow_tests::{add_static_wall, enable_collision};
use crate::systems::skills::combat::line_of_sight::*;
use crate::systems::skills::geometry::Target;
use crate::systems::skills::types::RelationState;
use crate::test_support::{spawn_player, test_character, TestClient};
use crate::world::{Entity, WorldObject};

fn faction(id: u32) -> SystemFaction {
    SystemFaction {
        id,
        mother_id: 0,
        ..SystemFaction::default()
    }
}

fn server_with_hostiles() -> Arc<crate::server::GameServer> {
    let mut data = GameData::empty();
    data.factions.add(faction(101));
    data.factions.add(faction(115));
    data.factions.relations.push(FactionRelation {
        id: 101,
        id2: 115,
        state: RelationState::Hostile as u8,
        exp_time: 0,
    });
    let server = Arc::new(crate::test_support::test_server_with(data));
    enable_collision(&server, 100.0);
    server
}

fn spawn_caster(server: &Arc<crate::server::GameServer>) -> (crate::world::PlayerRef, WorldObject) {
    let client = TestClient::new(server, 1, 1);
    let caster = spawn_player(
        server,
        &client,
        test_character(1, "Caster", 500.0, 500.0),
        0x101,
    );
    let obj = WorldObject::from(&caster);
    (caster, obj)
}

fn spawn_npc(
    server: &Arc<crate::server::GameServer>,
    obj_id: u32,
    x: f32,
    faction_id: u32,
) -> WorldObject {
    let mut npc = Npc::new(7000);
    npc.unit.faction_id = faction_id;
    npc.unit.hp = 1000;
    npc.unit.max_hp = 1000;
    npc.unit.transform.set_xyz(x, 500.0, 100.0);
    let npc = Entity::new(obj_id, npc);
    server
        .world
        .world(0)
        .unwrap()
        .spawn(&npc, &server.view_ctx());
    WorldObject::from(&npc)
}

#[test]
fn barrier_model_tokens_follow_the_file_name() {
    assert!(is_barrier_model(
        "cgf://objects/dungeon/mari_store_door02_default.cgf"
    ));
    assert!(is_barrier_model(
        "prefab://prefabs/interaction_d.xml/env.water_gate"
    ));
    assert!(is_barrier_model("cgf:\\objects\\Door_Closed.cgf"));
    assert!(!is_barrier_model(""));
    assert!(!is_barrier_model("   "));
    assert!(!is_barrier_model("cgf://objects/wall/stonewall.cgf"));
    assert!(!is_barrier_model("cgf://objects/doorway/arch.cgf"));
    assert!(!is_barrier_model("cgf://objects/gatehouse/wall.cgf"));
}

#[tokio::test]
async fn static_wall_blocks_hostile_unit_targets_but_not_friendly_or_other_targets() {
    let server = server_with_hostiles();
    let (_caster, caster_obj) = spawn_caster(&server);
    // Wall between the caster (x=500) and targets at x=505, spanning the chest ray (z=101.2).
    add_static_wall(
        &server,
        Vec3::new(502.5, 500.0, 101.0),
        Vec3::new(0.2, 3.0, 3.0),
    );
    let enemy = spawn_npc(&server, 0x201, 505.0, 115);
    let friendly_player = {
        let client = TestClient::new(&server, 2, 2);
        spawn_player(
            &server,
            &client,
            test_character(2, "Ally", 505.0, 500.0),
            0x202,
        )
    };
    let friendly_obj = WorldObject::from(&friendly_player);
    let front_enemy = spawn_npc(&server, 0x203, 501.0, 115);
    let mut targets = vec![
        Target::Obj(enemy.clone()),
        Target::Obj(friendly_obj.clone()),
        Target::Obj(front_enemy.clone()),
    ];
    filter_targets_by_line_of_sight(&server, &caster_obj, &mut targets);
    let kept: Vec<u32> = targets
        .iter()
        .filter_map(|t| t.as_obj().map(WorldObject::obj_id))
        .collect();
    assert_eq!(
        kept,
        vec![friendly_obj.obj_id(), front_enemy.obj_id()],
        "only the hostile unit hidden by the wall is dropped"
    );

    // A pet is not a Npc/Character target and is never filtered by combat line of sight.
    let mut pet = crate::models::mate::Mate::new(1, 900);
    pet.owner_obj_id = caster_obj.obj_id();
    pet.unit.transform.set_xyz(505.0, 500.0, 100.0);
    let pet = Entity::new(0x204, pet);
    server
        .world
        .world(0)
        .unwrap()
        .spawn(&pet, &server.view_ctx());
    let mut targets = vec![Target::Obj(WorldObject::from(&pet))];
    filter_targets_by_line_of_sight(&server, &caster_obj, &mut targets);
    assert_eq!(targets.len(), 1, "pets keep range-only targeting");
}

#[tokio::test]
async fn closed_door_blocks_and_opened_phase_or_ordinary_prop_does_not() {
    let mut data = GameData::empty();
    data.factions.add(faction(101));
    data.factions.add(faction(115));
    data.factions.relations.push(FactionRelation {
        id: 101,
        id2: 115,
        state: RelationState::Hostile as u8,
        exp_time: 0,
    });
    data.systems.npcs.doodad.templates.insert(
        7,
        crate::systems::npcs::doodad::templates::DoodadTemplate {
            id: 7,
            no_collision: false,
            ..Default::default()
        },
    );
    data.systems.npcs.doodad.templates.insert(
        8,
        crate::systems::npcs::doodad::templates::DoodadTemplate {
            id: 8,
            no_collision: false,
            ..Default::default()
        },
    );
    data.systems
        .ai
        .collision
        .func_group_models
        .insert(3, "cgf://objects/test/door_closed.cgf".into());
    data.systems
        .ai
        .collision
        .func_group_models
        .insert(4, "cgf://objects/test/door_open.cgf".into());
    data.systems
        .ai
        .collision
        .func_group_models
        .insert(5, "cgf://objects/test/box.cgf".into());
    let server = Arc::new(crate::test_support::test_server_with(data));
    enable_collision(&server, 100.0);
    let (_caster, caster_obj) = spawn_caster(&server);
    let enemy = spawn_npc(&server, 0x201, 505.0, 115);
    let world = server.world.world(0).unwrap();
    let ctx = server.view_ctx();
    let pw = crate::systems::ai::collision::phys_world(&server, 0).expect("collision world");
    crate::systems::ai::collision::load_cell(&server, &pw, (0, 0));

    let mut d = Doodad::new(0x301);
    d.template_id = 7;
    d.func_group_id = 3;
    d.owner_type = doodad_owner_type::SYSTEM;
    d.transform.set_position(502.5, 500.0, 101.0, 0.0, 0.0, 0.0);
    let door = Entity::new(0x301, d);
    world.spawn(&door, &ctx);
    crate::systems::ai::collision::objects::sync_doodad(&server, &WorldObject::from(&door));

    let blocked = |server: &Arc<crate::server::GameServer>| {
        let mut targets = vec![Target::Obj(enemy.clone())];
        filter_targets_by_line_of_sight(server, &caster_obj, &mut targets);
        targets.is_empty()
    };
    assert!(blocked(&server), "closed door leaf blocks the chest ray");

    // The phase change swaps the door to the opened mesh and immediately rebuilds the collider.
    crate::systems::npcs::doodad::phase::set_func_group_id(&server, &door, 4);
    assert!(!blocked(&server), "opened door phase no longer blocks");

    // An ordinary box doodad (not a door/gate) still collides physically but never blocks sight.
    let mut prop = Doodad::new(0x302);
    prop.template_id = 8;
    prop.func_group_id = 5;
    prop.owner_type = doodad_owner_type::SYSTEM;
    prop.transform
        .set_position(502.5, 500.0, 101.0, 0.0, 0.0, 0.0);
    let prop = Entity::new(0x302, prop);
    world.spawn(&prop, &ctx);
    crate::systems::ai::collision::objects::sync_doodad(&server, &WorldObject::from(&prop));
    assert!(
        !blocked(&server),
        "an ordinary prop is not a combat obstacle"
    );
    assert!(
        crate::systems::ai::collision::raycast(
            &server,
            0,
            [500.0, 500.0, 101.2],
            [505.0, 500.0, 101.2],
            crate::systems::ai::collision::query::mask::STATIC,
            crate::systems::ai::collision::query::ray_flags::DEFAULT,
        )
        .is_some_and(|hit| hit.is_some()),
        "the prop still has a physical collider"
    );
}

#[tokio::test]
async fn no_collision_door_template_never_blocks_sight() {
    let mut data = GameData::empty();
    data.factions.add(faction(101));
    data.factions.add(faction(115));
    data.factions.relations.push(FactionRelation {
        id: 101,
        id2: 115,
        state: RelationState::Hostile as u8,
        exp_time: 0,
    });
    data.systems.npcs.doodad.templates.insert(
        9,
        crate::systems::npcs::doodad::templates::DoodadTemplate {
            id: 9,
            no_collision: true,
            ..Default::default()
        },
    );
    data.systems
        .ai
        .collision
        .func_group_models
        .insert(6, "cgf://objects/test/door_closed.cgf".into());
    let server = Arc::new(crate::test_support::test_server_with(data));
    enable_collision(&server, 100.0);
    let (_caster, caster_obj) = spawn_caster(&server);
    let enemy = spawn_npc(&server, 0x201, 505.0, 115);
    let world = server.world.world(0).unwrap();
    let pw = crate::systems::ai::collision::phys_world(&server, 0).expect("collision world");
    crate::systems::ai::collision::load_cell(&server, &pw, (0, 0));
    let mut d = Doodad::new(0x301);
    d.template_id = 9;
    d.func_group_id = 6;
    d.owner_type = doodad_owner_type::SYSTEM;
    d.transform.set_position(502.5, 500.0, 101.0, 0.0, 0.0, 0.0);
    let door = Entity::new(0x301, d);
    world.spawn(&door, &server.view_ctx());
    crate::systems::ai::collision::objects::sync_doodad(&server, &WorldObject::from(&door));
    let mut targets = vec![Target::Obj(enemy)];
    filter_targets_by_line_of_sight(&server, &caster_obj, &mut targets);
    assert_eq!(targets.len(), 1);
}

#[tokio::test]
async fn ray_clearances_degenerate_segments_and_non_finite_points() {
    let server = server_with_hostiles();
    // Wall behind the caster clearance: its near face is at x=500.20, the ray starts at 500.25.
    add_static_wall(
        &server,
        Vec3::new(500.15, 500.0, 101.2),
        Vec3::new(0.05, 2.0, 2.0),
    );
    assert!(!is_occluded(
        &server,
        0,
        [500.0, 500.0, 101.2],
        [510.0, 500.0, 101.2]
    ));
    // Wall just past the clearance blocks.
    add_static_wall(
        &server,
        Vec3::new(500.40, 500.0, 101.2),
        Vec3::new(0.05, 2.0, 2.0),
    );
    assert!(is_occluded(
        &server,
        0,
        [500.0, 500.0, 101.2],
        [510.0, 500.0, 101.2]
    ));
    // A segment no longer than the two clearances is never occluded.
    assert!(!is_occluded(
        &server,
        0,
        [500.0, 500.0, 101.2],
        [500.2, 500.0, 101.2]
    ));
    // A target flush against a wall behind it stays reachable (the ray ends 0.10 m early).
    let target_server = server_with_hostiles();
    add_static_wall(
        &target_server,
        Vec3::new(510.0, 500.0, 101.2),
        Vec3::new(0.05, 2.0, 2.0),
    );
    assert!(!is_occluded(
        &target_server,
        0,
        [500.0, 500.0, 101.2],
        [510.0, 500.0, 101.2]
    ));
    // Non-finite endpoints fail closed; a zero-length segment is not occluded.
    assert!(is_occluded(
        &server,
        0,
        [f32::NAN, 500.0, 101.2],
        [510.0, 500.0, 101.2]
    ));
    assert!(is_occluded(
        &server,
        0,
        [500.0, 500.0, 101.2],
        [f32::INFINITY, 500.0, 101.2]
    ));
    assert!(!is_occluded(
        &server,
        0,
        [500.0, 500.0, 101.2],
        [500.0, 500.0, 101.2]
    ));
}
