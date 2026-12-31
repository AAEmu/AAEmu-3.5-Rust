//! Port of AAEmu.UnitTests/Game/Models/Game/Skills/Effects/ImpulseEffectTests.cs
//!
//! `local_impulse_to_world_displacement` takes the horizontal (x, y) positions only: the C#
//! zeroes the direction's Z, so the vertical offset never takes part.

use super::unit_fx::local_impulse_to_world_displacement;

fn xy(p: [f32; 3]) -> (f32, f32) {
    (p[0], p[1])
}

#[test]
fn local_impulse_to_world_displacement_degenerate_direction_returns_unit_scaled_impulse() {
    let pos = [100.0, 100.0, 50.0];
    let result = local_impulse_to_world_displacement([0.0, 5000.0, 0.0], xy(pos), xy(pos));
    assert_eq!(result, [0.0, 5.0, 0.0]);
}

#[test]
fn local_impulse_to_world_displacement_target_east_of_caster_forward_impulse_pushes_east() {
    let result = local_impulse_to_world_displacement(
        [0.0, 5000.0, 0.0],
        xy([0.0, 0.0, 0.0]),
        xy([10.0, 0.0, 0.0]),
    );
    assert!((result[0] - 5.0).abs() < 0.001);
    assert!(result[1].abs() < 0.001);
    assert!(result[2].abs() < 0.001);
}

#[test]
fn local_impulse_to_world_displacement_right_impulse_perpendicular_to_forward() {
    // forward = +X, right = (-dir.Y, dir.X, 0) = (0, 1, 0)
    let result = local_impulse_to_world_displacement(
        [3000.0, 0.0, 0.0],
        xy([0.0, 0.0, 0.0]),
        xy([10.0, 0.0, 0.0]),
    );
    assert!(result[0].abs() < 0.001);
    assert!((result[1] - 3.0).abs() < 0.001);
    assert!(result[2].abs() < 0.001);
}

#[test]
fn local_impulse_to_world_displacement_up_impulse_always_along_world_z() {
    let result = local_impulse_to_world_displacement(
        [0.0, 0.0, 4000.0],
        xy([0.0, 0.0, 0.0]),
        xy([7.0, 3.0, 0.0]),
    );
    assert!(result[0].abs() < 0.001);
    assert!(result[1].abs() < 0.001);
    assert!((result[2] - 4.0).abs() < 0.001);
}

#[test]
fn local_impulse_to_world_displacement_z_component_ignored_in_direction_calc() {
    let impulse = [0.0, 5000.0, 0.0];
    let with_z =
        local_impulse_to_world_displacement(impulse, xy([0.0, 0.0, 50.0]), xy([10.0, 0.0, 0.0]));
    let no_z =
        local_impulse_to_world_displacement(impulse, xy([0.0, 0.0, 0.0]), xy([10.0, 0.0, 0.0]));
    assert_eq!(with_z, no_z);
}

/// 3.5 `SCImpulseUnitPacket`: a non-maritime slave target receives the level-5 impulse packet
/// (target id + SkillCaster + 12 floats) instead of the legacy `SCUnitImpulsePacket` layout.
#[tokio::test]
async fn impulse_on_a_land_slave_sends_sc_impulse_unit_packet() {
    use crate::models::slave::Slave;
    use crate::opcodes::sc;
    use crate::systems::skills::data::effects::ImpulseEffect;
    use crate::systems::skills::effects::{EffectArgs, EffectSource};
    use crate::systems::skills::geometry::Target;
    use crate::systems::skills::types::{CastAction, SkillCastTarget, SkillCaster, SkillObject};
    use crate::world::{Entity, WorldObject};
    use aaemu_commons::PacketStream;

    let (server, mut client, player, _npc) =
        super::super::cast_validation_tests::fixture(crate::data::GameData::empty());
    let mut slave = Slave::new(0x300, 1);
    slave.unit.hp = 1000;
    slave.unit.max_hp = 1000;
    slave.unit.transform.set_xyz(101.0, 100.0, 100.0);
    let slave = Entity::new(0x300, slave);
    server
        .world
        .world(0)
        .unwrap()
        .spawn(&slave, &server.view_ctx());
    client.drain_untagged();

    let effect = ImpulseEffect {
        id: 1,
        vel_impulse: [1.5, 2.5, 3.5],
        angvel_impulse: [4.0, 5.0, 6.0],
        impulse: [7.0, 8.0, 9.0],
        ang_impulse: [10.0, 11.0, 12.0],
    };
    let skill_object = SkillObject::None;
    let args = EffectArgs {
        caster: Some(WorldObject::from(&player)),
        caster_caster: SkillCaster::Unit(player.obj_id),
        target: Target::Obj(WorldObject::from(&slave)),
        target_caster: SkillCastTarget::Unit(slave.obj_id),
        cast: CastAction::Skill {
            skill_id: 1,
            tl_id: 0,
        },
        source: EffectSource::default(),
        skill_object: &skill_object,
    };
    super::unit_fx::impulse(&server, &effect, &args);

    let mut expected = PacketStream::new();
    expected.write_bc(slave.obj_id);
    SkillCaster::Unit(player.obj_id).write(&mut expected);
    for v in [
        1.5f32, 2.5, 3.5, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0,
    ] {
        expected.write_f32(v);
    }
    assert_eq!(
        client.drain_untagged(),
        vec![(sc::SCImpulseUnitPacket, expected.into_bytes())]
    );
}
