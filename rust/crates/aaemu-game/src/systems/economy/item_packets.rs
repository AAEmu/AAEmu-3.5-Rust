//! The S->C packets of the core item layer: `SCItemTaskSuccessPacket`,
//! `SCSyncItemLifespanPacket`, `SCUnitEquipmentsChangedPacket`, `SCInvenExpandedPacket`,
//! `SCGamePointChangedPacket`, `SCCharacterLaborPowerChangedPacket`.

use aaemu_commons::{Marshal, PacketStream};

use crate::models::item::{Item, UnixTime};
use crate::models::item_task::ItemTask;
use crate::net::packet::LEVEL_ENCRYPTED;
use crate::opcodes::sc;
use crate::packets::packet_def;

/// `SCItemTaskSuccessPacket(action, tasks, forceRemove)`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCItemTaskSuccessPacket {
    pub action: u8,
    pub tasks: Vec<ItemTask>,
    pub force_remove: Vec<u64>,
}
packet_def!(
    SCItemTaskSuccessPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCItemTaskSuccessPacket
);
impl Marshal for SCItemTaskSuccessPacket {
    fn write(&self, s: &mut PacketStream) {
        // Both client readers clamp the count byte to 30 and then read exactly 30 entries
        // (`sub_3C866060`); writing more would desynchronise the rest of the packet.
        s.write_u8(self.action);
        let tasks = self.tasks.iter().take(30);
        s.write_u8(tasks.len() as u8);
        for t in tasks {
            t.write(s);
        }
        let removals = self.force_remove.iter().take(30);
        s.write_u8(removals.len() as u8);
        for r in removals {
            s.write_u64(*r);
        }
        // 3.5 client `sub_3C41E420` → `sub_3C866060`: type(id), lockItemSlotKey, flags.
        s.write_u32(0) // type(id)
            .write_u32(0) // lockItemSlotKey
            .write_u32(0); // flags
    }
}

/// `SCSyncItemLifespanPacket(added, itemId, itemTemplateId, expireTime)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCSyncItemLifespanPacket {
    pub added: bool,
    pub item_id: u64,
    pub template_id: u32,
    pub expire_time: UnixTime,
}
packet_def!(
    SCSyncItemLifespanPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSyncItemLifespanPacket
);
impl Marshal for SCSyncItemLifespanPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bool(self.added)
            .write_u64(self.item_id)
            .write_u32(self.template_id)
            .write_i64(self.expire_time);
    }
}

/// `SCUnitEquipmentsChangedPacket(objId, (slot, item)[])`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCUnitEquipmentsChangedPacket {
    pub obj_id: u32,
    pub items: Vec<(u8, Option<Item>)>,
}
packet_def!(
    SCUnitEquipmentsChangedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCUnitEquipmentsChangedPacket
);
impl Marshal for SCUnitEquipmentsChangedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id);
        s.write_u8(self.items.len() as u8); // TODO max 28
        for (slot, item) in &self.items {
            s.write_u8(*slot);
            match item {
                None => {
                    s.write_i32(0);
                }
                Some(i) => i.write(s),
            }
        }
    }
}

/// `SCRefurbishmentResultPacket(itemId, materialTemplateId, oldPhysical, oldMagical, physical,
/// magical)`: the client shows the refurbishment result; the leading `1` is the C# constant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCRefurbishmentResultPacket {
    pub item_id: u64,
    pub material_template_id: u32,
    pub old_physical: u16,
    pub old_magical: u16,
    pub physical: u16,
    pub magical: u16,
}
packet_def!(
    SCRefurbishmentResultPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCRefurbishmentResultPacket
);
impl Marshal for SCRefurbishmentResultPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(1)
            .write_u64(self.item_id)
            .write_u32(self.material_template_id)
            .write_u16(self.old_physical)
            .write_u16(self.old_magical)
            .write_u16(self.physical)
            .write_u16(self.magical);
    }
}

/// `SmeltingAttribute` body of `sub_3C41BCB0`: `u16 attr, u8 type, i32 value`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SmeltingAttribute {
    pub attr: u16,
    pub modifier_type: u8,
    pub value: i32,
}
impl Marshal for SmeltingAttribute {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.attr)
            .write_u8(self.modifier_type)
            .write_i32(self.value);
    }
}

/// `SCItemSmeltingResultPacket(isEvolving, itemId, type, attr1, attr2, evolving...)` from
/// `sub_3C41D990`: `bool isEvolving, u64 itemId, u8 type`, two fixed
/// [`SmeltingAttribute`]s, then (only when `is_evolving`) `u8 evolvingType, bool changeAttr,
/// u8 addedCount<=5` and that many [`SmeltingAttribute`]s.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SCItemSmeltingResultPacket {
    pub is_evolving: bool,
    pub item_id: u64,
    pub item_type: u8,
    pub attr1: SmeltingAttribute,
    pub attr2: SmeltingAttribute,
    pub evolving_type: u8,
    pub change_attr: bool,
    pub added: Vec<SmeltingAttribute>,
}
packet_def!(
    SCItemSmeltingResultPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCItemSmeltingResultPacket
);
impl Marshal for SCItemSmeltingResultPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bool(self.is_evolving)
            .write_u64(self.item_id)
            .write_u8(self.item_type);
        self.attr1.write(s);
        self.attr2.write(s);
        if self.is_evolving {
            let added = self.added.iter().take(5);
            s.write_u8(self.evolving_type)
                .write_bool(self.change_attr)
                .write_u8(added.len() as u8);
            for attr in added {
                attr.write(s);
            }
        }
    }
}

/// `SCInvenExpandedPacket(slotType, numSlots)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCInvenExpandedPacket {
    pub slot_type: u8,
    pub num_slots: u8,
}
packet_def!(
    SCInvenExpandedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCInvenExpandedPacket
);
impl Marshal for SCInvenExpandedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.slot_type).write_u8(self.num_slots);
    }
}

/// `SCGamePointChangedPacket`: one definition per opcode (`crate::systems::skills::progress::SCGamePointChangedPacket`).
pub use crate::systems::skills::progress::SCGamePointChangedPacket;

/// `SCCharacterLaborPowerChangedPacket`: one definition per opcode (`crate::systems::skills::progress::SCCharacterLaborPowerChangedPacket`).
pub use crate::systems::skills::progress::SCCharacterLaborPowerChangedPacket;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::packet::encode;

    #[test]
    fn item_task_success_layout() {
        let p = SCItemTaskSuccessPacket {
            action: 83,
            tasks: vec![ItemTask::MoneyChange(-5), ItemTask::MoneyChangeBank(5)],
            force_remove: vec![9],
        };
        let mut w = PacketStream::new();
        w.write_u8(83)
            .write_u8(2)
            .write_u8(1)
            .write_u8(0) // MoneyChange tLogt
            .write_i32(-5)
            .write_u8(2)
            .write_u8(0) // MoneyChangeBank tLogt
            .write_i32(5)
            .write_u8(1)
            .write_u64(9)
            .write_u32(0) // type(id)
            .write_u32(0) // lockItemSlotKey
            .write_u32(0); // flags
        let f = encode(&p);
        assert_eq!(&f[4..], w.as_bytes());
        assert_eq!(
            u16::from_le_bytes([f[2], f[3]]),
            sc::SCItemTaskSuccessPacket
        );
    }

    #[test]
    fn refurbishment_result_layout() {
        let p = SCRefurbishmentResultPacket {
            item_id: 0x0102_0304_0506_0708,
            material_template_id: 0x1122_3344,
            old_physical: 0x5566,
            old_magical: 0x7788,
            physical: 0x99AA,
            magical: 0xBBCC,
        };
        let f = encode(&p);
        let mut w = PacketStream::new();
        w.write_u8(1)
            .write_u64(0x0102_0304_0506_0708)
            .write_u32(0x1122_3344)
            .write_u16(0x5566)
            .write_u16(0x7788)
            .write_u16(0x99AA)
            .write_u16(0xBBCC);
        assert_eq!(&f[4..], w.as_bytes());
        assert_eq!(
            u16::from_le_bytes([f[2], f[3]]),
            sc::SCRefurbishmentResultPacket
        );
    }

    #[test]
    fn small_packets_layout() {
        let f = encode(&SCSyncItemLifespanPacket {
            added: true,
            item_id: 7,
            template_id: 8,
            expire_time: 9,
        });
        let mut w = PacketStream::new();
        w.write_bool(true).write_u64(7).write_u32(8).write_i64(9);
        assert_eq!(&f[4..], w.as_bytes());

        let f = encode(&SCUnitEquipmentsChangedPacket {
            obj_id: 0x0102,
            items: vec![(3, None)],
        });
        let mut w = PacketStream::new();
        w.write_bc(0x0102).write_u8(1).write_u8(3).write_i32(0);
        assert_eq!(&f[4..], w.as_bytes());

        let f = encode(&SCInvenExpandedPacket {
            slot_type: 2,
            num_slots: 60,
        });
        assert_eq!(&f[4..], &[2, 60]);

        let f = encode(&SCGamePointChangedPacket {
            kind: 1,
            amount: -3,
        });
        assert_eq!(&f[4..], &[1, 0xfd, 0xff, 0xff, 0xff]);

        // 3.5 (`4af9625`): amount, localAmount, PISC(action, point), step.
        let f = encode(&SCCharacterLaborPowerChangedPacket {
            amount: -10,
            local_amount: 7,
            action: 200,
            point: 300,
            step: 4,
        });
        let mut w = PacketStream::new();
        w.write_i32(-10)
            .write_i32(7)
            .write_u8(0x04) // PISC: value 0 = u8 (200), value 1 = u16 (300)
            .write_u8(200)
            .write_u16(300)
            .write_u8(4);
        assert_eq!(&f[4..], w.as_bytes());
        assert_eq!(f.len(), 4 + 4 + 4 + 1 + 1 + 2 + 1);
    }

    #[test]
    fn smelting_result_matches_sub_3c41d990() {
        let attr = |attr, modifier_type, value| SmeltingAttribute {
            attr,
            modifier_type,
            value,
        };
        let base = SCItemSmeltingResultPacket {
            is_evolving: false,
            item_id: 0x0102_0304_0506_0708,
            item_type: 7,
            attr1: attr(0x1122, 3, -4),
            attr2: attr(0x5566, 8, 9),
            evolving_type: 0xaa,
            change_attr: true,
            added: vec![attr(1, 2, 3); 6],
        };
        let mut want = PacketStream::new();
        want.write_bool(false)
            .write_u64(0x0102_0304_0506_0708)
            .write_u8(7)
            .write_u16(0x1122)
            .write_u8(3)
            .write_i32(-4)
            .write_u16(0x5566)
            .write_u8(8)
            .write_i32(9);
        let f = encode(&base);
        assert_eq!(
            u16::from_le_bytes([f[2], f[3]]),
            sc::SCItemSmeltingResultPacket
        );
        assert_eq!(&f[4..], want.as_bytes());

        let evolving = SCItemSmeltingResultPacket {
            is_evolving: true,
            ..base
        };
        let mut want = PacketStream::new();
        want.write_bool(true)
            .write_u64(0x0102_0304_0506_0708)
            .write_u8(7)
            .write_u16(0x1122)
            .write_u8(3)
            .write_i32(-4)
            .write_u16(0x5566)
            .write_u8(8)
            .write_i32(9)
            .write_u8(0xaa)
            .write_bool(true)
            .write_u8(5);
        for _ in 0..5 {
            want.write_u16(1).write_u8(2).write_i32(3);
        }
        let f = encode(&evolving);
        assert_eq!(&f[4..], want.as_bytes());
    }
}
