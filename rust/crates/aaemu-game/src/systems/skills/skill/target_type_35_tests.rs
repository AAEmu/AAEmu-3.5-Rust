//! 3.5 `SkillTargetType.Slave` (20) and `IgnoreProtected` (25): `Skill.GetInitialTarget`
//! resolves a unit cast target to the slave with that object id in the caster's world.

use std::sync::Arc;

use crate::data::GameData;
use crate::models::slave::Slave;
use crate::systems::skills::state::SkillRun;
use crate::systems::skills::types::{SkillCastTarget, SkillCaster, SkillTargetType};
use crate::test_support::{spawn_player, test_character, test_server_with, TestClient};
use crate::world::{Entity, WorldObject};

const SKILL: u32 = 91_020;
const PLAYER: u32 = 0x100;
const SLAVE: u32 = 0x300;

fn data(target_type: u8) -> GameData {
    let mut data = GameData::empty();
    let mut skill = crate::systems::skills::tests::skill_template(SKILL);
    skill.target_type = i32::from(target_type);
    data.systems.skills.add_skill(skill);
    data
}

fn fixture(
    target_type: u8,
) -> (
    Arc<crate::server::GameServer>,
    WorldObject,
    WorldObject,
    WorldObject,
) {
    let server = Arc::new(test_server_with(data(target_type)));
    crate::systems::skills::bind(&server);
    let client = TestClient::new(&server, 1, 1001);
    let player = spawn_player(
        &server,
        &client,
        test_character(1, "Caster", 100.0, 100.0),
        PLAYER,
    );
    let mut slave = Slave::new(1, 1);
    slave.unit.transform.set_xyz(103.0, 100.0, 100.0);
    let slave = Entity::new(SLAVE, slave);
    server
        .world
        .world(0)
        .expect("world")
        .spawn(&slave, &server.view_ctx());
    let caster = WorldObject::from(&player);
    let slave_obj = WorldObject::from(&slave);
    let other = WorldObject::from(&player);
    (server, caster, slave_obj, other)
}

fn resolve(
    server: &crate::server::GameServer,
    caster: &WorldObject,
    target: SkillCastTarget,
) -> Option<crate::systems::skills::geometry::Target> {
    let template = server
        .game_data
        .systems
        .skills
        .skill(SKILL)
        .unwrap()
        .clone();
    let skill = SkillRun::new(template, 1);
    let mut target_caster = target;
    super::targeting::initial_target(
        server,
        &skill,
        caster,
        &SkillCaster::Unit(caster.obj_id()),
        &mut target_caster,
    )
}

#[tokio::test]
async fn slave_and_ignore_protected_target_types_resolve_world_slaves() {
    for raw in [
        SkillTargetType::Slave as u8,
        SkillTargetType::IgnoreProtected as u8,
    ] {
        assert!(SkillTargetType::from_raw(i64::from(raw)).is_some());
        let (server, caster, slave, other) = fixture(raw);
        let resolved =
            resolve(&server, &caster, SkillCastTarget::Unit(slave.obj_id())).expect("slave target");
        assert_eq!(
            resolved.as_obj().map(WorldObject::obj_id),
            Some(slave.obj_id()),
            "type {raw}"
        );
        // A unit id that is not a slave in the world resolves to null.
        assert!(resolve(&server, &caster, SkillCastTarget::Unit(other.obj_id())).is_none());
        // Only SkillCastUnitTarget resolves; a position target returns null.
        assert!(resolve(
            &server,
            &caster,
            SkillCastTarget::Position {
                obj_id: 0,
                x: 103.0,
                y: 100.0,
                z: 100.0,
                rot: 0.0,
                obj_id1: 0,
                obj_id2: 0,
                obj_id3: 0,
            }
        )
        .is_none());
    }
}

#[tokio::test]
async fn other_3_5_target_types_still_use_their_existing_paths() {
    // `AnyUnit` resolves the unit target normally (the new Slave/IgnoreProtected arm must not
    // swallow it).
    let (server, caster, _slave, other) = fixture(SkillTargetType::AnyUnit as u8);
    let resolved =
        resolve(&server, &caster, SkillCastTarget::Unit(other.obj_id())).expect("AnyUnit target");
    assert_eq!(
        resolved.as_obj().map(WorldObject::obj_id),
        Some(other.obj_id())
    );
    // Raw data values 22 and 24 have no 3.5 enum member: null target, not a panic.
    for raw in [22u8, 24u8] {
        let (server, caster, _slave, other) = fixture(raw);
        assert!(resolve(&server, &caster, SkillCastTarget::Unit(other.obj_id())).is_none());
    }
}
