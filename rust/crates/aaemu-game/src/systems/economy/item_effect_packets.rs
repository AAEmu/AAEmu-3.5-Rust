//! S->C packets of the item skill effects and of the mate / slave gear moves:
//! `SCGradeEnchantResultPacket`, `SCGradeEnchantBroadcastPacket`,
//! `SCItemSocketingLunagemResultPacket`, `SCItemSocketingLunastoneResultPacket`,
//! `SCItemUccDataChangedPacket`, `SCMateEquipmentChangedPacket`, `SCMateEquipmentExpiredPacket`,
//! `SCSlaveEquipmentChangedPacket` and a local `SCSkillEndedPacket` (the effect bodies send it;
//! dedup with `systems::skills`).

use aaemu_commons::{Marshal, PacketStream};

use crate::models::item::Item;
use crate::net::packet::LEVEL_ENCRYPTED;
use crate::opcodes::sc;
use crate::packets::packet_def;

/// `GradeEnchantResult` (the `result` byte of the grade enchant packets).
pub mod grade_enchant_result {
    pub const BREAK: u8 = 0;
    pub const DOWNGRADE: u8 = 1;
    pub const FAIL: u8 = 2;
    pub const SUCCESS: u8 = 3;
    pub const GREAT_SUCCESS: u8 = 4;
}

/// `stream.Write(item)` of an `Item` reference that may be null (`stream.Write(0)` = an `int` 0).
fn write_opt_item(s: &mut PacketStream, item: Option<&Item>) {
    match item {
        None => {
            s.write_i32(0);
        }
        Some(i) => i.write(s),
    }
}

/// `SCGradeEnchantResultPacket(result, item, type1, type2)`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCGradeEnchantResultPacket {
    pub result: u8,
    pub item: Item,
    /// The grade before the enchant.
    pub type1: u8,
    /// The grade after the enchant.
    pub type2: u8,
}
packet_def!(
    SCGradeEnchantResultPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCGradeEnchantResultPacket
);
impl Marshal for SCGradeEnchantResultPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.result);
        self.item.write(s);
        s.write_u8(self.type1).write_u8(self.type2);
    }
}

/// `SCGradeEnchantBroadcastPacket(charName, result, item, type1, type2)`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCGradeEnchantBroadcastPacket {
    pub char_name: String,
    pub result: u8,
    pub item: Item,
    pub type1: u8,
    pub type2: u8,
}
packet_def!(
    SCGradeEnchantBroadcastPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCGradeEnchantBroadcastPacket
);
impl Marshal for SCGradeEnchantBroadcastPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_str(&self.char_name).write_u8(self.result);
        self.item.write(s);
        s.write_u8(self.type1).write_u8(self.type2);
    }
}

/// `SCItemSocketingLunagemResultPacket(result, itemId, type, install)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCItemSocketingLunagemResultPacket {
    pub result: u8,
    pub item_id: u64,
    pub template_id: u32,
    pub install: bool,
}
packet_def!(
    SCItemSocketingLunagemResultPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCItemSocketingLunagemResultPacket
);
impl Marshal for SCItemSocketingLunagemResultPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.result)
            .write_u64(self.item_id)
            .write_u32(self.template_id)
            .write_bool(self.install);
    }
}

/// `SCItemSocketingLunastoneResultPacket(result, itemId, type)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCItemSocketingLunastoneResultPacket {
    pub result: bool,
    pub item_id: u64,
    pub template_id: u32,
}
packet_def!(
    SCItemSocketingLunastoneResultPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCItemSocketingLunastoneResultPacket
);
impl Marshal for SCItemSocketingLunastoneResultPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bool(self.result)
            .write_u64(self.item_id)
            .write_u32(self.template_id);
    }
}

/// `SCItemEvolvingResultPacket` wire body from `sub_3C41AF00`: `u8 result`, full [`Item`],
/// `u8 type1`, `u8 type2`, `u32 typeId`, `i32 breakRewardItem`, `bool breakRewardByM`.
/// The client packet table registers the body even though the 3.5 C# offsets do not carry
/// a usable opcode constant yet.
#[derive(Debug, Clone, PartialEq)]
pub struct SCItemEvolvingResultPacket {
    pub result: u8,
    pub item: Item,
    pub type1: u8,
    pub type2: u8,
    pub type_id: u32,
    pub break_reward_item: i32,
    pub break_reward_by_m: bool,
}
impl Marshal for SCItemEvolvingResultPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.result);
        self.item.write(s);
        s.write_u8(self.type1)
            .write_u8(self.type2)
            .write_u32(self.type_id)
            .write_i32(self.break_reward_item)
            .write_bool(self.break_reward_by_m);
    }
}

/// `SCItemReRollEvolvingResultPacket` wire body from `sub_3C41B000`: `u8 result`,
/// `u64 itemId`, `u32 type`, `u8 kind`, `bool success`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCItemReRollEvolvingResultPacket {
    pub result: u8,
    pub item_id: u64,
    pub template_id: u32,
    pub kind: u8,
    pub success: bool,
}
impl Marshal for SCItemReRollEvolvingResultPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.result)
            .write_u64(self.item_id)
            .write_u32(self.template_id)
            .write_u8(self.kind)
            .write_bool(self.success);
    }
}

/// `SCItemRefurbishmentResultPacket` wire body from `sub_3C41B0F0`:
/// `bool result`, `u64 itemId`, `u32 type`. This is the 3.5 item-result packet distinct
/// from the older `SCRefurbishmentResultPacket` (opcode `0x1f1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCItemRefurbishmentResultPacket {
    pub result: bool,
    pub item_id: u64,
    pub template_id: u32,
}
impl Marshal for SCItemRefurbishmentResultPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bool(self.result)
            .write_u64(self.item_id)
            .write_u32(self.template_id);
    }
}

/// `SCItemTaskConfirmAskPacket` wire body from `sub_3C41B160`: `string charName`,
/// `u8 result`, full [`Item`], `u8 type`, `u8 type`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCItemTaskConfirmAskPacket {
    pub char_name: String,
    pub result: u8,
    pub item: Item,
    pub type1: u8,
    pub type2: u8,
}
impl Marshal for SCItemTaskConfirmAskPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_str(&self.char_name).write_u8(self.result);
        self.item.write(s);
        s.write_u8(self.type1).write_u8(self.type2);
    }
}

/// `SCItemUccDataChangedPacket(uccId, playerId, targetItemId)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCItemUccDataChangedPacket {
    pub ucc_id: u64,
    pub player_id: u32,
    pub target_item_id: u64,
}
packet_def!(
    SCItemUccDataChangedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCItemUccDataChangedPacket
);
impl Marshal for SCItemUccDataChangedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u64(self.ucc_id)
            .write_u32(self.player_id)
            .write_u64(self.target_item_id);
    }
}

/// `SCSkillEndedPacket`: one definition per opcode (`crate::systems::skills::packets::SCSkillEndedPacket`).
pub use crate::systems::skills::packets::SCSkillEndedPacket;

/// `ItemAndLocation` (an item reference + where it is / goes).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ItemAndLocation {
    pub item: Option<Item>,
    pub slot_type: u8,
    pub slot: u8,
}

/// `SCMateEquipmentChangedPacket(itemOnPet, itemInBag, mateTlId, characterId, passengerId, bts,
/// success)`. `num` is always 1. The C# ignored `success` and always wrote `true`; the client
/// (OnMateEquipmentChanged 394e1c10) applies the item copy only when it is set, so a rejected
/// move now writes `false` (Bevy protocol audit M6).
#[derive(Debug, Clone, PartialEq)]
pub struct SCMateEquipmentChangedPacket {
    pub item_on_pet: ItemAndLocation,
    pub item_in_bag: ItemAndLocation,
    pub mate_tl_id: u16,
    pub character_id: u32,
    pub passenger_id: u32,
    pub bts: bool,
    pub success: bool,
}
packet_def!(
    SCMateEquipmentChangedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCMateEquipmentChangedPacket
);
impl Marshal for SCMateEquipmentChangedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.character_id)
            .write_u16(self.mate_tl_id)
            .write_u32(self.passenger_id)
            .write_bool(self.bts)
            .write_u8(1); // num
        write_opt_item(s, self.item_on_pet.item.as_ref());
        write_opt_item(s, self.item_in_bag.item.as_ref());
        s.write_u8(self.item_on_pet.slot_type)
            .write_u8(self.item_on_pet.slot)
            .write_u8(self.item_in_bag.slot_type)
            .write_u8(self.item_in_bag.slot)
            .write_bool(self.success);
    }
}

/// `SCMateEquipmentExpiredPacket(mateTlId, slotType, slotIndex)`: the client removes the item
/// from the gear of the mate whose tl id matches its current pet, when `slotType` is
/// `slot_type::EQUIPMENT_MATE` and `slotIndex < 28` (`OnMateEquipmentExpired` `FUN_391db280` ->
/// `FUN_394e5a90`, `dll.c:368834`, `dll.c:1022714`; the reader `FUN_397b5530` reads `u16`, `u8`,
/// `u8`, `dll.c:1708939`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCMateEquipmentExpiredPacket {
    pub mate_tl_id: u16,
    pub slot_type: u8,
    pub slot_index: u8,
}
packet_def!(
    SCMateEquipmentExpiredPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCMateEquipmentExpiredPacket
);
impl Marshal for SCMateEquipmentExpiredPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.mate_tl_id)
            .write_u8(self.slot_type)
            .write_u8(self.slot_index);
    }
}

/// `SCMateEquipmentFlagsChangedPacket(mateTlId, type, index, flags)` (`sub_3C4BD8A0`:
/// `u16 tl` via `+128`, then `u8 type`, `u8 index`, `u8 flags` via `+136`; the zeroed
/// struct padding bytes at `+20/+22` are not on the wire). Opcode `0x0BC`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCMateEquipmentFlagsChangedPacket {
    pub mate_tl_id: u16,
    pub type_: u8,
    pub index: u8,
    pub flags: u8,
}
packet_def!(
    SCMateEquipmentFlagsChangedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCMateEquipmentFlagsChangedPacket
);
impl Marshal for SCMateEquipmentFlagsChangedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.mate_tl_id)
            .write_u8(self.type_)
            .write_u8(self.index)
            .write_u8(self.flags);
    }
}

/// `SCSlaveEquipmentExpiredPacket(slaveTlId, type, index)` (`sub_3C4BD810`, `0x25C`):
/// `u16 tl` (`+128`), `u8 type`, `u8 index` (`+136`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCSlaveEquipmentExpiredPacket {
    pub slave_tl_id: u16,
    pub type_: u8,
    pub index: u8,
}
packet_def!(
    SCSlaveEquipmentExpiredPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSlaveEquipmentExpiredPacket
);
impl Marshal for SCSlaveEquipmentExpiredPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.slave_tl_id)
            .write_u8(self.type_)
            .write_u8(self.index);
    }
}

/// `SCSlaveEquipmentFlagsChangedPacket(slaveTlId, type, index, flags)`
/// (`sub_3C4BD8A0`, `0x2D3`): `u16 tl`, `u8 type`, `u8 index`, `u8 flags`;
/// same serializer as [`SCMateEquipmentFlagsChangedPacket`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCSlaveEquipmentFlagsChangedPacket {
    pub slave_tl_id: u16,
    pub type_: u8,
    pub index: u8,
    pub flags: u8,
}
packet_def!(
    SCSlaveEquipmentFlagsChangedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSlaveEquipmentFlagsChangedPacket
);
impl Marshal for SCSlaveEquipmentFlagsChangedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.slave_tl_id)
            .write_u8(self.type_)
            .write_u8(self.index)
            .write_u8(self.flags);
    }
}

/// `SCSlaveEquipmentChangedPacket(itemOnSlave, itemInBag, slaveTlId, characterId, dbSlaveId,
/// bts, success, expireTime)` (`expireTime` is not written). Nothing sends it in the 1.2 C#.
#[derive(Debug, Clone, PartialEq)]
pub struct SCSlaveEquipmentChangedPacket {
    pub item_on_slave: ItemAndLocation,
    pub item_in_bag: ItemAndLocation,
    pub slave_tl_id: u16,
    pub character_id: u32,
    pub db_slave_id: u32,
    pub bts: bool,
    pub success: bool,
}
packet_def!(
    SCSlaveEquipmentChangedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSlaveEquipmentChangedPacket
);
impl Marshal for SCSlaveEquipmentChangedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.character_id)
            .write_u16(self.slave_tl_id)
            .write_u32(self.db_slave_id)
            .write_bool(self.bts);
        write_opt_item(s, self.item_on_slave.item.as_ref());
        write_opt_item(s, self.item_in_bag.item.as_ref());
        s.write_u8(self.item_on_slave.slot_type)
            .write_u8(self.item_on_slave.slot)
            .write_u8(self.item_in_bag.slot_type)
            .write_u8(self.item_in_bag.slot)
            .write_bool(self.success);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::items::{EquipTemplate, ItemTemplate, TemplateKind};
    use crate::data::ItemData;

    fn body(p: &impl Marshal) -> Vec<u8> {
        let mut s = PacketStream::new();
        p.write(&mut s);
        s.into_bytes()
    }

    fn equip_item() -> Item {
        let d = ItemData::default();
        let t = ItemTemplate::new(
            700,
            TemplateKind::Armor(EquipTemplate {
                slot_type_id: 3,
                ..EquipTemplate::default()
            }),
        );
        let mut i = Item::create(0x55, &t, 1, 4, 1, &d, 1_000);
        i.class = t.class_type(); // no grade data: `create` fell back to a plain item
        i.details.gem_ids[0] = 9;
        i
    }

    fn item_bytes(i: &Item) -> Vec<u8> {
        let mut s = PacketStream::new();
        // `Item.Write` 3.5 is locked byte for byte by `models::item::tests`.
        i.write(&mut s);
        s.into_bytes()
    }

    #[test]
    fn grade_enchant_result_and_broadcast() {
        let i = equip_item();
        let p = SCGradeEnchantResultPacket {
            result: grade_enchant_result::SUCCESS,
            item: i.clone(),
            type1: 4,
            type2: 5,
        };
        let mut want = vec![3u8];
        want.extend(item_bytes(&i));
        want.extend([4, 5]);
        assert_eq!(body(&p), want);

        let p = SCGradeEnchantBroadcastPacket {
            char_name: "Alice".into(),
            result: grade_enchant_result::GREAT_SUCCESS,
            item: i.clone(),
            type1: 7,
            type2: 9,
        };
        let mut want = vec![5u8, 0, b'A', b'l', b'i', b'c', b'e', 4];
        want.extend(item_bytes(&i));
        want.extend([7, 9]);
        assert_eq!(body(&p), want);
    }

    #[test]
    fn socketing_and_ucc_packets() {
        let p = SCItemSocketingLunagemResultPacket {
            result: 1,
            item_id: 0x0102_0304_0506_0708,
            template_id: 0x1122_3344,
            install: true,
        };
        assert_eq!(
            body(&p),
            [1, 8, 7, 6, 5, 4, 3, 2, 1, 0x44, 0x33, 0x22, 0x11, 1]
        );
        let p = SCItemSocketingLunastoneResultPacket {
            result: true,
            item_id: 2,
            template_id: 3,
        };
        assert_eq!(body(&p), [1, 2, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0]);
        let p = SCItemUccDataChangedPacket {
            ucc_id: 0x10,
            player_id: 0x20,
            target_item_id: 0x30,
        };
        assert_eq!(
            body(&p),
            [0x10, 0, 0, 0, 0, 0, 0, 0, 0x20, 0, 0, 0, 0x30, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(body(&SCSkillEndedPacket { tl: 0x1234 }), [0x34, 0x12]);
    }

    /// The reader `FUN_397b5530` (`dll.c:1708939`) transfers `u16` (stream slot 0x40) then `u8`
    /// (0x44) then `u8` (0x44); `FUN_394e5a90` (`dll.c:1022714`) reads the slot type at `+1` and
    /// the index at `+3` of the struct at `+0x10`, so the wire has no padding bytes.
    #[test]
    fn mate_equipment_expired_layout() {
        let p = SCMateEquipmentExpiredPacket {
            mate_tl_id: 0x1234,
            slot_type: 0xfc,
            slot_index: 0x1b,
        };
        assert_eq!(body(&p), [0x34, 0x12, 0xfc, 0x1b]);
    }

    #[test]
    fn mate_equipment_flags_changed_layout() {
        let p = SCMateEquipmentFlagsChangedPacket {
            mate_tl_id: 0x1234,
            type_: 0xfc,
            index: 0x1b,
            flags: 0x7f,
        };
        assert_eq!(body(&p), [0x34, 0x12, 0xfc, 0x1b, 0x7f]);
    }

    #[test]
    fn slave_equipment_expired_and_flags_layout() {
        assert_eq!(
            body(&SCSlaveEquipmentExpiredPacket {
                slave_tl_id: 0x1234,
                type_: 0xfc,
                index: 0x1b,
            }),
            [0x34, 0x12, 0xfc, 0x1b]
        );
        assert_eq!(
            body(&SCSlaveEquipmentFlagsChangedPacket {
                slave_tl_id: 0x1234,
                type_: 0xfc,
                index: 0x1b,
                flags: 0x7f,
            }),
            [0x34, 0x12, 0xfc, 0x1b, 0x7f]
        );
    }

    #[test]
    fn mate_and_slave_equipment_changed() {
        let i = equip_item();
        let p = SCMateEquipmentChangedPacket {
            item_on_pet: ItemAndLocation {
                item: Some(i.clone()),
                slot_type: 2,
                slot: 7,
            },
            item_in_bag: ItemAndLocation {
                item: None,
                slot_type: 252,
                slot: 3,
            },
            mate_tl_id: 0x0a0b,
            character_id: 9,
            passenger_id: 0,
            bts: false,
            success: true,
        };
        let mut want = vec![9, 0, 0, 0, 0x0b, 0x0a, 0, 0, 0, 0, 0, 1];
        want.extend(item_bytes(&i));
        want.extend([0, 0, 0, 0]); // null item: int 0
        want.extend([2, 7, 252, 3, 1]);
        assert_eq!(body(&p), want);
        // A rejected move clears the trailing success flag (the client then skips the item copy).
        let rejected = SCMateEquipmentChangedPacket {
            success: false,
            ..p
        };
        *want.last_mut().unwrap() = 0;
        assert_eq!(body(&rejected), want);

        let p = SCSlaveEquipmentChangedPacket {
            item_on_slave: ItemAndLocation::default(),
            item_in_bag: ItemAndLocation {
                item: Some(i.clone()),
                slot_type: 2,
                slot: 1,
            },
            slave_tl_id: 5,
            character_id: 6,
            db_slave_id: 7,
            bts: true,
            success: false,
        };
        let mut want = vec![6, 0, 0, 0, 5, 0, 7, 0, 0, 0, 1];
        want.extend([0, 0, 0, 0]);
        want.extend(item_bytes(&i));
        want.extend([0, 0, 2, 1, 0]);
        assert_eq!(body(&p), want);
    }

    #[test]
    fn evolving_refurbishment_and_confirm_ask_bodies() {
        let i = equip_item();

        let evolving = SCItemEvolvingResultPacket {
            result: 9,
            item: i.clone(),
            type1: 1,
            type2: 2,
            type_id: 0x1122_3344,
            break_reward_item: -5,
            break_reward_by_m: true,
        };
        let mut want = vec![9];
        want.extend(item_bytes(&i));
        want.extend([1, 2, 0x44, 0x33, 0x22, 0x11]);
        want.extend((-5i32).to_le_bytes());
        want.push(1);
        assert_eq!(body(&evolving), want);

        let reroll = SCItemReRollEvolvingResultPacket {
            result: 7,
            item_id: 0x0102_0304_0506_0708,
            template_id: 0x1122_3344,
            kind: 3,
            success: true,
        };
        let mut want = vec![7];
        want.extend(0x0102_0304_0506_0708u64.to_le_bytes());
        want.extend(0x1122_3344u32.to_le_bytes());
        want.extend([3, 1]);
        assert_eq!(body(&reroll), want);

        let refurb = SCItemRefurbishmentResultPacket {
            result: true,
            item_id: 0x0102_0304_0506_0708,
            template_id: 0x1122_3344,
        };
        let mut want = vec![1];
        want.extend(0x0102_0304_0506_0708u64.to_le_bytes());
        want.extend(0x1122_3344u32.to_le_bytes());
        assert_eq!(body(&refurb), want);

        let ask = SCItemTaskConfirmAskPacket {
            char_name: "Alice".into(),
            result: 4,
            item: i.clone(),
            type1: 6,
            type2: 7,
        };
        let mut want = vec![5, 0, b'A', b'l', b'i', b'c', b'e', 4];
        want.extend(item_bytes(&i));
        want.extend([6, 7]);
        assert_eq!(body(&ask), want);
    }
}
