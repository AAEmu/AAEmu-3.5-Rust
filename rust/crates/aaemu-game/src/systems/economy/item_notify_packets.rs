//! Item and craft notification packets: `SCCraftItemUnlockPacket` 0x242,
//! `SCItemAcquisitionPacket` 0x2d2, `SCItemDetailUpdatedPacket` 0x191 and
//! `SCItemTaskNotifyPacket` 0xfff (3.5 opcodes).
//!
//! The wire layouts are verified against the 3.5 `x2game` packet writers (cited per packet):
//! `SCItemAcquisitionPacket` calls `sub_3C48A8E0` (`Item.Write`) per record and
//! `SCItemDetailUpdatedPacket` calls `sub_3C4EDE50` (detail type byte + fixed client detail
//! body). `SCItemAcquisitionPacket` is sent for loot pickups behind `Loot:AnnounceToParty`
//! (default off, WP-IT1), and `SCItemDetailUpdatedPacket` is sent by 3.5 `RevertItemLook`
//! (special 119; the C# constructor is `new SCItemDetailUpdatedPacket(item)`). The zone
//! binaries still show no trigger for `SCCraftItemUnlockPacket` and `SCItemTaskNotifyPacket`,
//! so the server deliberately never sends them: they stay in the S->C coverage baseline as
//! typed-but-never-sent and are recorded as capture-pending in `PORTING.md` (`ITEM-NOTIFY-1`,
//! `-4`). A future capture that shows a trigger only has to construct the packet; the wire
//! formats are test-locked here.

use aaemu_commons::{Marshal, PacketStream};

use crate::models::item::Item;
use crate::models::item_task::ItemTask;
use crate::net::packet::{LEVEL_ENCRYPTED, LEVEL_PLAIN};
use crate::opcodes::sc;
use crate::packets::packet_def;

/// `ItemDetail`: `u8 detailType` followed by the fixed body of that type, exactly as the 3.5
/// client's item detail writer/reader `sub_3C4EDE50` consumes it: 38 bytes for equipment,
/// 29 slave, 20 mate, 9 UCC, 24 treasure / location, 16 big fish / decoration, 8 music sheet,
/// 4 glider, 12 slave equipment and 11 unknown type 12; `0` (invalid) reads no body.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemDetail {
    pub detail_type: u8,
    pub body: Vec<u8>,
}
impl Marshal for ItemDetail {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.detail_type).write_raw(&self.body);
    }
}
impl ItemDetail {
    /// `SCItemDetailUpdatedPacket(Item)` detail: `(byte)item.DetailType` followed by
    /// `item.WriteDetails(stream)`. `Backpack` overrides `DetailType` and `WriteDetails` for a
    /// glider (`ItemDetailType.Glider` + the u32 image template id).
    pub fn for_item(data: &crate::data::items::ItemData, item: &Item) -> Self {
        if item.class == crate::models::item::ItemClass::Backpack {
            if let Some(crate::data::items::TemplateKind::Backpack { backpack_type }) =
                data.template(item.template_id).map(|t| &t.kind)
            {
                if *backpack_type == crate::data::items::backpack_type::GLIDER {
                    return Self {
                        detail_type: crate::models::item::detail_type::GLIDER,
                        body: item.details.image_item_template_id.to_le_bytes().to_vec(),
                    };
                }
            }
        }
        let bytes = item.detail_type_and_details();
        let detail_type = bytes.first().copied().unwrap_or(0);
        let body = bytes.get(1..).map(<[u8]>::to_vec).unwrap_or_default();
        Self { detail_type, body }
    }
}

/// `SCCraftItemUnlockPacket`: two single bytes.
///
/// 3.5 writer `sub_3C412680`: `u8 type` (`+17`), `u8 index` (`+19`); nothing else is on the
/// wire. The pair is the craft item slot `(slot type, slot index)`. Trigger UNKNOWN-3: our
/// server never locks craft materials, so there is nothing to unlock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCCraftItemUnlockPacket {
    pub slot_type: u8,
    pub slot: u8,
}
packet_def!(
    SCCraftItemUnlockPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCraftItemUnlockPacket
);
impl Marshal for SCCraftItemUnlockPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.slot_type).write_u8(self.slot);
    }
}

/// `SCItemAcquisitionPacket(type, charName, items)`: `u8` type, a string, `u8` count, then that
/// many item records.
///
/// 3.5 writer `sub_3C44F580`: `u8 type` (`+16`), `charName` (string, bounded to 128 bytes),
/// `u8 count` (`+149`, clamped to 15 on read), then `count` records written by `sub_3C48A8E0`
/// (`Item.Write`: template id and, unless zero/BodyPart, the full 3.5 item record with
/// `sub_3C4EDE50` details). The handler acts only for type `1` and builds an item link line
/// naming `charName` (INFERRED: a party/raid member obtained an item). Trigger (INFERRED,
/// WP-IT1): `systems::economy::looting` sends one packet per loot pickup to the other team
/// members in loot range when `Loot:AnnounceToParty` is enabled; which grades / sources the
/// client announces is still decided client-side.
#[derive(Debug, Clone, PartialEq)]
pub struct SCItemAcquisitionPacket {
    pub kind: u8,
    pub char_name: String,
    pub items: Vec<Item>,
}
packet_def!(
    SCItemAcquisitionPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCItemAcquisitionPacket
);
impl Marshal for SCItemAcquisitionPacket {
    fn write(&self, s: &mut PacketStream) {
        // The 3.5 client `sub_3C44F580` clamps the count byte to 15 and reads that many
        // item records.
        let items = self.items.iter().take(15);
        s.write_u8(self.kind)
            .write_str(&self.char_name)
            .write_u8(self.items.len().min(15) as u8);
        for item in items {
            item.write(s);
        }
    }
}

/// `SCItemDetailUpdatedPacket(itemId, type, index, detail)`: `u64`, two single bytes, then an
/// [`ItemDetail`].
///
/// 3.5 writer `sub_3C41AE80`: `u64 id` (`+24`), `u8 type` (`+33`), `u8 index` (`+35`), then
/// `sub_3C4EDE50` (`+36`) writes the detail type byte and its fixed body. Sent by 3.5
/// `RevertItemLook` (special 119), mirroring the C# `new SCItemDetailUpdatedPacket(item)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCItemDetailUpdatedPacket {
    pub item_id: u64,
    pub slot_type: u8,
    pub slot: u8,
    pub detail: ItemDetail,
}
packet_def!(
    SCItemDetailUpdatedPacket,
    level = LEVEL_PLAIN,
    opcode = sc::SCItemDetailUpdatedPacket
);
impl Marshal for SCItemDetailUpdatedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u64(self.item_id)
            .write_u8(self.slot_type)
            .write_u8(self.slot);
        self.detail.write(s);
    }
}

/// `SCItemTaskNotifyPacket(unkId, action, tasks, forceRemove, typeId)`: a `u32` followed by the
/// same body as `SCItemTaskSuccessPacket` (`sub_3C866060`), without the trailing `flags` word.
///
/// 3.5 writer `sub_3C41B280`: first `u32 type` (`+19488`), then `sub_3C866060`: `u8` action,
/// `u8` count (capped at 30), that many item tasks (`sub_3C861300`), `u8` force-remove count
/// (capped at 30), that many `u64`s, `u32 type` (`+19456`) and `i32 lockItemSlotKey`
/// (`+19208`). Trigger UNKNOWN-6 (probably item tasks for an owner other than the viewer).
#[derive(Debug, Clone, PartialEq)]
pub struct SCItemTaskNotifyPacket {
    pub unk_id: u32,
    pub action: u8,
    pub tasks: Vec<ItemTask>,
    pub force_remove: Vec<u64>,
    pub type_id: u32,
}
packet_def!(
    SCItemTaskNotifyPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCItemTaskNotifyPacket
);
impl Marshal for SCItemTaskNotifyPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.unk_id).write_u8(self.action);
        let tasks = self.tasks.iter().take(30);
        s.write_u8(tasks.len() as u8);
        for task in tasks {
            task.write(s);
        }
        let removals = self.force_remove.iter().take(30);
        s.write_u8(removals.len() as u8);
        for id in removals {
            s.write_u64(*id);
        }
        s.write_u32(self.type_id).write_u32(0); // lockItemSlotKey
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::items::{ItemData, ItemTemplate};
    use crate::net::packet::PacketDef;

    fn body(p: &impl Marshal) -> Vec<u8> {
        let mut s = PacketStream::new();
        p.write(&mut s);
        s.into_bytes()
    }

    #[test]
    fn opcodes_are_the_3_5_ones() {
        assert_eq!(SCCraftItemUnlockPacket::OPCODE, sc::SCCraftItemUnlockPacket);
        assert_eq!(SCItemAcquisitionPacket::OPCODE, sc::SCItemAcquisitionPacket);
        assert_eq!(
            SCItemDetailUpdatedPacket::OPCODE,
            sc::SCItemDetailUpdatedPacket
        );
        assert_eq!(SCItemTaskNotifyPacket::OPCODE, sc::SCItemTaskNotifyPacket);
    }

    #[test]
    fn craft_item_unlock_is_two_single_bytes() {
        let p = SCCraftItemUnlockPacket {
            slot_type: 3,
            slot: 7,
        };
        assert_eq!(body(&p), vec![3, 7]);
    }

    #[test]
    fn item_acquisition_is_type_name_count_and_items() {
        let item = Item::create(
            0x0102_0304_0506_0708,
            &ItemTemplate::plain(0x1122_3344, 100),
            1,
            3,
            5,
            &ItemData::default(),
            1000,
        );
        let p = SCItemAcquisitionPacket {
            kind: 1,
            char_name: "Alice".into(),
            items: vec![item],
        };
        let mut want = vec![1, 5, 0, b'A', b'l', b'i', b'c', b'e', 1];
        want.extend_from_slice(&0x1122_3344u32.to_le_bytes());
        want.extend_from_slice(&0x0102_0304_0506_0708u64.to_le_bytes());
        want.push(3); // grade
        want.push(0); // flags
        want.extend_from_slice(&1i32.to_le_bytes()); // stackSize
        want.push(0); // detailType (plain Item)
        want.extend_from_slice(&1000i64.to_le_bytes()); // creationTime
        want.extend_from_slice(&0i32.to_le_bytes()); // lifespanMins
        want.extend_from_slice(&0u32.to_le_bytes()); // madeUnitId
        want.push(5); // worldId
        want.extend_from_slice(&0i64.to_le_bytes()); // unsecureDateTime
        want.extend_from_slice(&0i64.to_le_bytes()); // unpackDateTime
        want.extend_from_slice(&0i64.to_le_bytes()); // chargeUseSkillTime (3.5)
        assert_eq!(body(&p), want);
    }

    #[test]
    fn item_acquisition_announcement_clamps_count_at_15() {
        let item = Item::create(
            1,
            &ItemTemplate::plain(0x1122_3344, 100),
            1,
            0,
            0,
            &ItemData::default(),
            1000,
        );
        let p = SCItemAcquisitionPacket {
            kind: 1,
            char_name: "Alice".into(),
            items: vec![item; 16],
        };
        let b = body(&p);
        assert_eq!(b[8], 15, "the client reads at most 15 records");
    }

    #[test]
    fn item_detail_for_mate_uses_the_20_byte_client_body() {
        let data = ItemData::default();
        let mut item = Item::create(0x42, &ItemTemplate::plain(5, 1), 1, 0, 0, &data, 1000);
        item.class = crate::models::item::ItemClass::SummonMate;
        item.details.mate_exp = 600;
        item.details.mate_level = 7;
        item.details.mate_db_id = 9;
        item.details.mate_repair_time = 1234;
        let detail = ItemDetail::for_item(&data, &item);
        assert_eq!(detail.detail_type, crate::models::item::detail_type::MATE);
        let mut want = 600i32.to_le_bytes().to_vec();
        want.extend_from_slice(&[0, 7]);
        want.extend_from_slice(&1234i64.to_le_bytes());
        want.extend_from_slice(&[0u8; 6]);
        assert_eq!(detail.body, want);
        assert_eq!(detail.body.len(), 20);
    }

    #[test]
    fn item_detail_updated_is_item_id_two_bytes_and_detail() {
        let p = SCItemDetailUpdatedPacket {
            item_id: 0x1122_3344_5566_7788,
            slot_type: 2,
            slot: 9,
            detail: ItemDetail {
                detail_type: 8, // music sheet: 8 body bytes (client reader FUN_3961edf0)
                body: vec![1, 2, 3, 4, 5, 6, 7, 8],
            },
        };
        let mut want = 0x1122_3344_5566_7788u64.to_le_bytes().to_vec();
        want.extend_from_slice(&[2, 9, 8, 1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(body(&p), want);
    }

    #[test]
    fn item_task_notify_is_u32_plus_the_task_success_body() {
        let p = SCItemTaskNotifyPacket {
            unk_id: 0x0102_0304,
            action: 83,
            tasks: vec![ItemTask::MoneyChange(-5)],
            force_remove: vec![9],
            type_id: 0x0a0b_0c0d,
        };
        let mut want = 0x0102_0304u32.to_le_bytes().to_vec();
        want.extend_from_slice(&[83, 1, 1, 0]); // action, task count, MoneyChange, tLogt
        want.extend_from_slice(&(-5i32).to_le_bytes());
        want.push(1); // forceRemoveCount
        want.extend_from_slice(&9u64.to_le_bytes());
        want.extend_from_slice(&0x0a0b_0c0du32.to_le_bytes()); // type(id)
        want.extend_from_slice(&[0; 4]); // lockItemSlotKey (no flags: sub_3C866060 ends here)
        assert_eq!(body(&p), want);
    }
}
