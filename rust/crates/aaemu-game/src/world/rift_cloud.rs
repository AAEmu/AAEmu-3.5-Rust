//! Airborne state snapshots for the original 1.2 rift cloud emitters.

use crate::models::movement::{GameStanceType, MoveKind, MoveType, MoveTypeFlags, UnitMove};
use crate::models::npc::Npc;
use crate::packets::world::SCOneUnitMovementPacket;
use crate::systems::skills::controllers::roll_pitch_yaw_sbytes_movement;

pub(crate) fn stationary_packet(
    npc: &Npc,
    obj_id: u32,
    now_ms: i64,
) -> Option<SCOneUnitMovementPacket> {
    if !matches!(npc.unit.template_id, 8828 | 12322 | 12911 | 12994) {
        return None;
    }
    let position = npc.unit.transform;
    let (rotation_x, rotation_y, rotation_z) =
        roll_pitch_yaw_sbytes_movement(position.rot_x, position.rot_y, position.rot_z);
    let mut movement = MoveType::new(MoveKind::Unit(UnitMove {
        x: position.x,
        y: position.y,
        z: position.z,
        rotation_x,
        rotation_y,
        rotation_z,
        stance: GameStanceType::FLY,
        alertness: npc.current_alertness,
        ..Default::default()
    }));
    // The client keeps a stationary emitter airborne with Moving and zero velocity.
    movement.flags = MoveTypeFlags::MOVING;
    movement.time = now_ms.rem_euclid(86_400_000) as u32;
    Some(SCOneUnitMovementPacket {
        obj_id,
        move_type: movement,
    })
}

#[cfg(test)]
mod tests {
    use aaemu_commons::PacketStream;

    use super::*;
    use crate::opcodes::sc;
    use crate::systems::ai::npc::stop_movement;
    use crate::test_support::{spawn_player, test_character, test_server, TestClient};
    use crate::world::Entity;

    fn assert_airborne(body: Vec<u8>, obj_id: u32) {
        let mut packet = PacketStream::from_bytes(body);
        assert_eq!(packet.read_bc().unwrap(), obj_id);
        let kind = packet.read_u8().unwrap();
        let movement = MoveType::read(kind, &mut packet).unwrap();
        assert_eq!(movement.flags, MoveTypeFlags::MOVING);
        let MoveKind::Unit(unit) = movement.kind else {
            panic!("expected unit movement")
        };
        assert_eq!([unit.x, unit.y], [103.0, 104.0]);
        let height_step = 4196.0 / 4_194_304.0;
        assert!((unit.z - 200.25).abs() < height_step, "height: {}", unit.z);
        assert_eq!([unit.vel_x, unit.vel_y, unit.vel_z], [0; 3]);
        assert_eq!(unit.delta_movement, [0; 3]);
        assert_eq!(unit.stance, GameStanceType::FLY);
        assert_eq!(unit.actor_flags.0, 0);
    }

    #[tokio::test]
    async fn rift_clouds_keep_airborne_state_on_visibility_and_stop() {
        let server = test_server();
        let world = server.world.world(0).unwrap();
        let ctx = server.view_ctx();
        let mut client = TestClient::new(&server, 1, 1001);
        let _player = spawn_player(
            &server,
            &client,
            test_character(1, "Rift observer", 100.0, 100.0),
            100,
        );
        client.drain_untagged();
        for (obj_id, template) in [(101, 8828), (102, 12322), (103, 12911), (104, 12994)] {
            let npc = Entity::new(obj_id, Npc::new(template));
            npc.data().unit.transform.set_xyz(103.0, 104.0, 200.25);
            world.spawn(&npc, &ctx);
            let packets = client.drain_untagged();
            let (index, _) = packets
                .iter()
                .enumerate()
                .find(|(_, (op, _))| *op == sc::SCUnitStatePacket)
                .unwrap();
            let (opcode, body) = &packets[index + 1];
            assert_eq!(*opcode, sc::SCOneUnitMovementPacket);
            assert_airborne(body.clone(), obj_id);
            stop_movement(&server, &npc);
            let (_, body) = client
                .drain_untagged()
                .into_iter()
                .find(|(op, _)| *op == sc::SCOneUnitMovementPacket)
                .unwrap();
            assert_airborne(body, obj_id);
        }
    }
}
