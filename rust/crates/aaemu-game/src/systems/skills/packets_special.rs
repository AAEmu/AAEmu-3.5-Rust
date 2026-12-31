//! S->C packets sent by the special effect actions (`Effects/SpecialEffects/*`) and by
//! `BubbleEffect` / `ImpulseEffect`. Field order and widths follow the C# `Write`; the 3.5
//! `SCImpulseUnitPacket` is level 5 like the other encrypted G2C packets.

use aaemu_commons::{Marshal, PacketStream};

use crate::net::packet::LEVEL_ENCRYPTED;
use crate::opcodes::sc;
use crate::packets::packet_def;

use super::types::{convert_long, SkillCaster};

/// `SCSpecialAbilityLearnedPacket(activeAbility)` (`sub_3C4CD050`, `0x179`, init
/// `sub_3C4CD050` → `377`): `u8 activeAbility`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCSpecialAbilityLearnedPacket {
    pub ability: u8,
}
packet_def!(
    SCSpecialAbilityLearnedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSpecialAbilityLearnedPacket
);
impl Marshal for SCSpecialAbilityLearnedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.ability);
    }
}

/// `SCToggleBeautyshopResponsePacket(state)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCToggleBeautyshopResponsePacket {
    pub state: u8,
}
packet_def!(
    SCToggleBeautyshopResponsePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCToggleBeautyshopResponsePacket
);
impl Marshal for SCToggleBeautyshopResponsePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.state);
    }
}

/// `SCBmPointPacket`: one definition per opcode (`crate::systems::economy::cash_shop::SCBmPointPacket`).
pub use crate::systems::economy::cash_shop::SCBmPointPacket;

/// `SCICSCashPointPacket`: one definition per opcode (`crate::systems::economy::cash_shop::SCICSCashPointPacket`).
pub use crate::systems::economy::cash_shop::SCICSCashPointPacket;

/// `SCNotifyResurrectionPacket(skillCaster)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCNotifyResurrectionPacket {
    pub caster: SkillCaster,
}
packet_def!(
    SCNotifyResurrectionPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCNotifyResurrectionPacket
);
impl Marshal for SCNotifyResurrectionPacket {
    fn write(&self, s: &mut PacketStream) {
        self.caster.write(s);
    }
}

/// `SCCharacterResurrectedPacket(unitId, x, y, z, zRot)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SCCharacterResurrectedPacket {
    pub unit_id: u32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub z_rot: f32,
}
packet_def!(
    SCCharacterResurrectedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCharacterResurrectedPacket
);
impl Marshal for SCCharacterResurrectedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.unit_id)
            .write_position(self.x, self.y, self.z)
            .write_f32(self.z_rot);
    }
}

/// `SCBlinkUnitPacket(objId, distance, degree, x, y, z)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SCBlinkUnitPacket {
    pub obj_id: u32,
    pub distance: f32,
    pub degree: f32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
}
packet_def!(
    SCBlinkUnitPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCBlinkUnitPacket
);
impl Marshal for SCBlinkUnitPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id)
            .write_f32(self.distance)
            .write_f32(self.degree)
            .write_i64(convert_long(self.x))
            .write_i64(convert_long(self.y))
            .write_f32(self.z);
    }
}

/// `SCPauseUserMusicPacket(playerObjId)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCPauseUserMusicPacket {
    pub obj_id: u32,
}
packet_def!(
    SCPauseUserMusicPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCPauseUserMusicPacket
);
impl Marshal for SCPauseUserMusicPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id);
    }
}

/// `SCSendUserMusicPacket(playerObjId, author, midiData)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCSendUserMusicPacket {
    pub obj_id: u32,
    pub author: String,
    pub midi: Vec<u8>,
}
packet_def!(
    SCSendUserMusicPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSendUserMusicPacket
);
impl Marshal for SCSendUserMusicPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.midi.len() as u32)
            .write_bc(self.obj_id)
            .write_str(&self.author)
            .write_bytes_sized(&self.midi);
    }
}

/// `SCBotSuspectReportedPacket(reporter, suspect)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCBotSuspectReportedPacket {
    pub reporter: String,
    pub suspect: String,
}
packet_def!(
    SCBotSuspectReportedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCBotSuspectReportedPacket
);
impl Marshal for SCBotSuspectReportedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_str(&self.reporter).write_str(&self.suspect);
    }
}

/// `SCLoadInstancePacket(instanceId, zoneId, x, y, z, angX, angY, angZ)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SCLoadInstancePacket {
    pub instance_id: u32,
    pub zone_id: u32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub ang_x: f32,
    pub ang_y: f32,
    pub ang_z: f32,
}
packet_def!(
    SCLoadInstancePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCLoadInstancePacket
);
impl Marshal for SCLoadInstancePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.instance_id)
            .write_u32(self.zone_id)
            .write_f32(self.x)
            .write_f32(self.y)
            .write_f32(self.z)
            .write_f32(self.ang_x)
            .write_f32(self.ang_y)
            .write_f32(self.ang_z);
    }
}

/// `TeleportReason.Etc`.
pub const TELEPORT_REASON_ETC: u8 = 11;
/// `TeleportReason.MoveToLocation`.
pub const TELEPORT_REASON_MOVE_TO_LOCATION: u8 = 14;

/// `SCTeleportUnitPacket(reason, errorMessage, x, y, z, z2)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SCTeleportUnitPacket {
    pub reason: u8,
    pub error_message: i16,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub z2: f32,
}
packet_def!(
    SCTeleportUnitPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCTeleportUnitPacket
);
impl Marshal for SCTeleportUnitPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.reason)
            .write_i16(self.error_message)
            .write_position(self.x, self.y, self.z)
            .write_f32(self.z2);
    }
}

/// `SCChatBubblePacket(bc, kind1, kind2, type, text)`: `kind2 == 1` writes the text, any other
/// value the bubble id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCChatBubblePacket {
    pub bc: u32,
    pub kind1: u8,
    pub kind2: u8,
    pub bubble_type: u32,
    pub text: String,
}
packet_def!(
    SCChatBubblePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCChatBubblePacket
);
impl Marshal for SCChatBubblePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.bc)
            .write_u8(self.kind1)
            .write_u8(self.kind2);
        if self.kind2 != 1 {
            s.write_u32(self.bubble_type);
        } else {
            s.write_str(&self.text);
        }
    }
}

/// `SCUnitImpulsePacket(targetUnitId, caster, velImpulse, angvelImpulse, impulse, angImpulse)`.
///
/// 3.5 client `sub_3C4D2710` -> `sub_3C48D280`: `BC targetUnitId`, a `SkillCaster`, then the
/// four `Vector3` floats (`vel`, `angvel`, `impulse`, `angimpulse`) in that order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SCUnitImpulsePacket {
    pub target_unit_id: u32,
    pub caster: SkillCaster,
    pub vel_impulse: [f32; 3],
    pub angvel_impulse: [f32; 3],
    pub impulse: [f32; 3],
    pub ang_impulse: [f32; 3],
}
packet_def!(
    SCUnitImpulsePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCUnitImpulsePacket
);
impl Marshal for SCUnitImpulsePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.target_unit_id);
        self.caster.write(s);
        for v in self
            .vel_impulse
            .iter()
            .chain(&self.angvel_impulse)
            .chain(&self.impulse)
            .chain(&self.ang_impulse)
        {
            s.write_f32(*v);
        }
    }
}

/// The 3.5 `SCImpulseUnitPacket` name for the same opcode (`0x16E`) layout.
pub type SCImpulseUnitPacket = SCUnitImpulsePacket;

// `SCImpulseUnitPacket` is an alias of `SCUnitImpulsePacket` (same 0x16E x2game layout).

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::packet::{encode, ServerPacket, LEVEL_ENCRYPTED};

    fn body(p: &dyn ServerPacket) -> Vec<u8> {
        let mut s = PacketStream::new();
        p.write_body(&mut s);
        s.into_bytes()
    }

    fn header(op: u16) -> [u8; 4] {
        let o = op.to_le_bytes();
        [0xDD, 0x05, o[0], o[1]]
    }

    #[test]
    fn beautyshop_bm_cash_layouts() {
        let p = SCToggleBeautyshopResponsePacket { state: 1 };
        assert_eq!(body(&p), vec![1]);
        assert_eq!(
            &encode(&p)[..4],
            &header(sc::SCToggleBeautyshopResponsePacket)
        );

        let p = SCBmPointPacket {
            bm_point: 0x0102_0304_0506_0708,
        };
        let mut e = PacketStream::new();
        e.write_i64(0x0102_0304_0506_0708);
        assert_eq!(body(&p), e.into_bytes());
        assert_eq!(&encode(&p)[..4], &header(sc::SCBmPointPacket));

        let p = SCICSCashPointPacket {
            point: -5,
            ..Default::default()
        };
        let mut e = PacketStream::new();
        e.write_i32(-5).write_i32(0).write_bool(false);
        assert_eq!(body(&p), e.into_bytes());
        assert_eq!(&encode(&p)[..4], &header(sc::SCICSCashPointPacket));
    }

    #[test]
    fn notify_resurrection_writes_skill_caster() {
        let p = SCNotifyResurrectionPacket {
            caster: SkillCaster::Item {
                obj_id: 0x0A0B0C,
                item_id: 77,
                item_template_id: 8000,
                type1: 2,
                type2: 3,
            },
        };
        let mut e = PacketStream::new();
        e.write_u8(2)
            .write_bc(0x0A0B0C)
            .write_u64(77)
            .write_u32(8000)
            .write_u8(2)
            .write_u32(3);
        assert_eq!(body(&p), e.into_bytes());
        assert_eq!(&encode(&p)[..4], &header(sc::SCNotifyResurrectionPacket));
    }

    #[test]
    fn character_resurrected_layout() {
        let p = SCCharacterResurrectedPacket {
            unit_id: 0x123456,
            x: 100.5,
            y: 200.25,
            z: 30.0,
            z_rot: 1.5,
        };
        let mut e = PacketStream::new();
        e.write_bc(0x123456)
            .write_position(100.5, 200.25, 30.0)
            .write_f32(1.5);
        assert_eq!(body(&p), e.into_bytes());
        assert_eq!(&encode(&p)[..4], &header(sc::SCCharacterResurrectedPacket));
    }

    #[test]
    fn blink_unit_layout() {
        let p = SCBlinkUnitPacket {
            obj_id: 0x010203,
            distance: 15.0,
            degree: 90.0,
            x: 1.0,
            y: 2.0,
            z: 3.5,
        };
        let mut e = PacketStream::new();
        e.write_bc(0x010203)
            .write_f32(15.0)
            .write_f32(90.0)
            .write_i64(4096i64 << 32)
            .write_i64(8192i64 << 32)
            .write_f32(3.5);
        assert_eq!(body(&p), e.into_bytes());
        assert_eq!(&encode(&p)[..4], &header(sc::SCBlinkUnitPacket));
    }

    #[test]
    fn user_music_layouts() {
        let p = SCPauseUserMusicPacket { obj_id: 0x000102 };
        assert_eq!(body(&p), vec![0x02, 0x01, 0x00]);
        assert_eq!(&encode(&p)[..4], &header(sc::SCPauseUserMusicPacket));

        let p = SCSendUserMusicPacket {
            obj_id: 0x0A,
            author: "Bard".into(),
            midi: vec![0x90, 0x3C, 0x40],
        };
        let mut e = PacketStream::new();
        e.write_u32(3)
            .write_bc(0x0A)
            .write_u16(4)
            .write_raw(b"Bard")
            .write_u16(3)
            .write_raw(&[0x90, 0x3C, 0x40]);
        assert_eq!(body(&p), e.into_bytes());
        assert_eq!(&encode(&p)[..4], &header(sc::SCSendUserMusicPacket));
    }

    #[test]
    fn bot_suspect_reported_layout() {
        let p = SCBotSuspectReportedPacket {
            reporter: "Ann".into(),
            suspect: "Bob".into(),
        };
        let mut e = PacketStream::new();
        e.write_u16(3)
            .write_raw(b"Ann")
            .write_u16(3)
            .write_raw(b"Bob");
        assert_eq!(body(&p), e.into_bytes());
        assert_eq!(&encode(&p)[..4], &header(sc::SCBotSuspectReportedPacket));
    }

    #[test]
    fn load_instance_and_teleport_layouts() {
        let p = SCLoadInstancePacket {
            instance_id: 1,
            zone_id: 129,
            x: 10.0,
            y: 20.0,
            z: 30.0,
            ang_x: 0.0,
            ang_y: 0.0,
            ang_z: 3.0,
        };
        let mut e = PacketStream::new();
        e.write_u32(1)
            .write_u32(129)
            .write_f32(10.0)
            .write_f32(20.0)
            .write_f32(30.0)
            .write_f32(0.0)
            .write_f32(0.0)
            .write_f32(3.0);
        assert_eq!(body(&p), e.into_bytes());
        assert_eq!(&encode(&p)[..4], &header(sc::SCLoadInstancePacket));

        let p = SCTeleportUnitPacket {
            reason: TELEPORT_REASON_MOVE_TO_LOCATION,
            error_message: 0,
            x: 10.0,
            y: 20.0,
            z: 30.0,
            z2: 1.25,
        };
        let mut e = PacketStream::new();
        e.write_u8(14)
            .write_i16(0)
            .write_position(10.0, 20.0, 30.0)
            .write_f32(1.25);
        assert_eq!(body(&p), e.into_bytes());
        assert_eq!(&encode(&p)[..4], &header(sc::SCTeleportUnitPacket));
    }

    #[test]
    fn chat_bubble_type_and_text_layouts() {
        let p = SCChatBubblePacket {
            bc: 0x0102,
            kind1: 1,
            kind2: 2,
            bubble_type: 4321,
            text: String::new(),
        };
        let mut e = PacketStream::new();
        e.write_bc(0x0102).write_u8(1).write_u8(2).write_u32(4321);
        assert_eq!(body(&p), e.into_bytes());
        assert_eq!(&encode(&p)[..4], &header(sc::SCChatBubblePacket));

        let p = SCChatBubblePacket {
            bc: 0x0102,
            kind1: 1,
            kind2: 1,
            bubble_type: 4321,
            text: "hi".into(),
        };
        let mut e = PacketStream::new();
        e.write_bc(0x0102)
            .write_u8(1)
            .write_u8(1)
            .write_u16(2)
            .write_raw(b"hi");
        assert_eq!(body(&p), e.into_bytes());
    }

    #[test]
    fn unit_impulse_layout() {
        let p = SCUnitImpulsePacket {
            target_unit_id: 0x00AB_CDEF,
            caster: SkillCaster::Unit(0x00AB_CDEF),
            vel_impulse: [1.0, 2.0, 3.0],
            angvel_impulse: [4.0, 5.0, 6.0],
            impulse: [7.0, 8.0, 9.0],
            ang_impulse: [10.0, 11.0, 12.0],
        };
        let mut e = PacketStream::new();
        e.write_bc(0x00AB_CDEF)
            .write_u8(super::super::types::caster_type::UNIT)
            .write_bc(0x00AB_CDEF);
        for v in 1..=12 {
            e.write_f32(v as f32);
        }
        assert_eq!(body(&p), e.into_bytes());
        assert_eq!(&encode(&p)[..4], &header(sc::SCUnitImpulsePacket));
    }

    #[test]
    fn impulse_unit_layout() {
        let p = SCImpulseUnitPacket {
            target_unit_id: 0x00AB_CDEF,
            caster: SkillCaster::Mount {
                obj_id: 0x0012_3456,
                mount_skill_template_id: 0x0A0B_0C0D,
            },
            vel_impulse: [1.0, 2.0, 3.0],
            angvel_impulse: [4.0, 5.0, 6.0],
            impulse: [7.0, 8.0, 9.0],
            ang_impulse: [10.0, 11.0, 12.0],
        };
        let mut e = PacketStream::new();
        e.write_bc(0x00AB_CDEF)
            .write_u8(super::super::types::caster_type::MOUNT)
            .write_bc(0x0012_3456)
            .write_u32(0x0A0B_0C0D);
        for v in 1..=12 {
            e.write_f32(v as f32);
        }
        assert_eq!(body(&p), e.into_bytes());
        assert_eq!(&encode(&p)[..4], &header(sc::SCImpulseUnitPacket));
    }
}
