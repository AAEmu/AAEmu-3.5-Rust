//! 3.5 `SCUnitImpulsePacket` (`sub_3C4D2710` -> `sub_3C48D280`): BC target unit id,
//! `SkillCaster`, then the four impulse `Vector3`s (12 floats).

use aaemu_commons::{Marshal, PacketStream};

use super::packets_special::SCUnitImpulsePacket;
use super::types::SkillCaster;

#[test]
fn write_writes_target_id_caster_and_twelve_floats() {
    const TARGET: u32 = 0x123456;
    let packet = SCUnitImpulsePacket {
        target_unit_id: TARGET,
        caster: SkillCaster::Unit(0x0A0B0C),
        vel_impulse: [1.0, 2.0, 3.0],
        angvel_impulse: [4.0, 5.0, 6.0],
        impulse: [7.0, 8.0, 9.0],
        ang_impulse: [10.0, 11.0, 12.0],
    };
    let mut s = PacketStream::new();
    packet.write(&mut s);
    let mut s = PacketStream::from_bytes(s.into_bytes());

    assert_eq!(s.read_bc().unwrap(), TARGET);
    assert_eq!(s.read_u8().unwrap(), super::types::caster_type::UNIT);
    assert_eq!(s.read_bc().unwrap(), 0x0A0B0C);
    for expected in 1..=12 {
        assert_eq!(s.read_f32().unwrap(), expected as f32);
    }
}

#[test]
fn write_writes_item_caster_extra_fields() {
    let packet = SCUnitImpulsePacket {
        target_unit_id: 1,
        caster: SkillCaster::Item {
            obj_id: 2,
            item_id: 0x0102_0304_0506_0708,
            item_template_id: 9,
            type1: 4,
            type2: 11,
        },
        vel_impulse: [0.0; 3],
        angvel_impulse: [0.0; 3],
        impulse: [0.0; 3],
        ang_impulse: [0.0; 3],
    };
    let mut s = PacketStream::new();
    packet.write(&mut s);
    let mut s = PacketStream::from_bytes(s.into_bytes());
    assert_eq!(s.read_bc().unwrap(), 1);
    assert_eq!(s.read_u8().unwrap(), super::types::caster_type::ITEM);
    assert_eq!(s.read_bc().unwrap(), 2);
    assert_eq!(s.read_u64().unwrap(), 0x0102_0304_0506_0708);
    assert_eq!(s.read_u32().unwrap(), 9);
    assert_eq!(s.read_u8().unwrap(), 4);
    assert_eq!(s.read_u32().unwrap(), 11);
}
