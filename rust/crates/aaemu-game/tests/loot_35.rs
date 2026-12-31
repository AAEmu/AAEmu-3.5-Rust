//! 3.5 loot wire layouts verified against the client readers in `skills/x2game`
//! (`SCLootItemTookPacket` `sub_3C41BA70`, `SCLootItemFailedPacket` `sub_3C41B990`,
//! `SCLootableStatePacket` `sub_3C41BAE0`, `SCLootDiceSummaryPacket` `sub_3C8661D0`,
//! `CSLootItemPacket` `sub_3C458D00`) and the item-task layout (`sub_3C861300`).

use aaemu_commons::{Marshal, PacketStream};
use aaemu_game::models::item_task::ItemTask;
use aaemu_game::net::registry::ClientPacket;
use aaemu_game::systems::economy::item_packets::SCItemTaskSuccessPacket;
use aaemu_game::systems::economy::loot_packets::{
    loot_iid, loot_owner_type, SCLootDiceSummaryPacket, SCLootItemFailedPacket,
    SCLootItemTookPacket, SCLootableStatePacket,
};
use aaemu_game::systems::economy::looting::CSLootItemPacket;

fn body<T: Marshal>(p: &T) -> Vec<u8> {
    let mut s = PacketStream::new();
    p.write(&mut s);
    s.into_bytes()
}

#[test]
fn loot_iid_packs_owner_type_and_index_at_the_boundaries() {
    assert_eq!(loot_iid(0, 0, 0), 0);
    assert_eq!(loot_iid(1, 2, 3), 0x0000_0001_0002_0003);
    assert_eq!(loot_iid(u32::MAX, u16::MAX, u16::MAX), u64::MAX);
    // Owner object id occupies the high half even when its low bits are zero; the index is
    // the low half with the owner type in bits 16..32.
    assert_eq!(
        loot_iid(0x8000_0000, 0, 0xFFFF),
        (0x8000_0000u64 << 32) | 0xFFFF
    );
}

#[test]
fn loot_item_took_is_u32_type_u64_iid_i32_count() {
    let took = SCLootItemTookPacket {
        item_template_id: u32::MAX,
        item_index: u16::MAX,
        loot_owner_type: loot_owner_type::DOODAD,
        loot_owner_id: u32::MAX,
        count: -1,
    };
    let b = body(&took);
    assert_eq!(b.len(), 16);
    assert_eq!(&b[..4], &u32::MAX.to_le_bytes());
    let expected_iid =
        (u64::from(u32::MAX) << 32) | (u64::from(loot_owner_type::DOODAD) << 16) | 0xFFFF;
    assert_eq!(&b[4..12], &expected_iid.to_le_bytes());
    assert_eq!(&b[12..], &(-1i32).to_le_bytes());

    let minimal = SCLootItemTookPacket {
        item_template_id: 0,
        item_index: 0,
        loot_owner_type: loot_owner_type::NPC,
        loot_owner_id: 0,
        count: 0,
    };
    assert_eq!(
        body(&minimal),
        vec![0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    );
}

#[test]
fn loot_item_failed_is_i16_error_u64_iid_u32_owner_type_bc_owner() {
    for error in [i16::MIN, -257, -1, 0, 1, 25, i16::MAX] {
        let p = SCLootItemFailedPacket {
            error_message: error,
            loot_owner_type: loot_owner_type::DOODAD,
            loot_owner_obj_id: 0x00ab_cdef,
            item_index: 0x1234,
        };
        let b = body(&p);
        assert_eq!(b.len(), 17);
        assert_eq!(&b[..2], &error.to_le_bytes(), "signed i16 error {error}");
        let expected_iid = (0x00ab_cdefu64 << 32) | (2u64 << 16) | 0x1234;
        assert_eq!(&b[2..10], &expected_iid.to_le_bytes());
        assert_eq!(&b[10..14], &2u32.to_le_bytes(), "type is the owner type");
        assert_eq!(&b[14..17], &[0xef, 0xcd, 0xab], "3-byte object id");
    }
}

#[test]
fn lootable_state_carries_owner_iid_with_zero_index_and_bool() {
    let on = SCLootableStatePacket {
        loot_owner_type: loot_owner_type::DOODAD,
        loot_owner_obj_id: 0x0102_0304,
        has_loot: true,
    };
    let b = body(&on);
    assert_eq!(
        b,
        [
            0, 0, 2, 0, 4, 3, 2, 1, // iid = (0x01020304<<32)|(2<<16)|0
            1
        ]
    );
    // The object id is never truncated to the 3-byte BC width: high-bit ids survive.
    let high = SCLootableStatePacket {
        loot_owner_type: loot_owner_type::NPC,
        loot_owner_obj_id: 0x8000_0000,
        has_loot: false,
    };
    assert_eq!(
        body(&high),
        [
            0, 0, 1, 0, 0, 0, 0, 0x80, // iid
            0
        ]
    );
}

#[test]
fn cs_loot_item_decodes_iid_and_count_and_rejects_truncation() {
    let iid = (0xDEAD_BEEFu64 << 32) | (1u64 << 16) | 0x2345;
    let mut s = PacketStream::new();
    s.write_u64(iid).write_u32(7);
    let p = <CSLootItemPacket as ClientPacket>::read(&mut s).expect("decode");
    assert_eq!(p.item_index, 0x2345);
    assert_eq!(p.owner_type, 1);
    assert_eq!(p.owner_obj_id, 0xDEAD_BEEF);
    assert_eq!(p.count, 7);

    // Every proper prefix of the 12-byte client body is rejected.
    let full = [&iid.to_le_bytes()[..], &7u32.to_le_bytes()[..]].concat();
    for n in 0..full.len() {
        let mut short = PacketStream::from_bytes(full[..n].to_vec());
        assert!(
            <CSLootItemPacket as ClientPacket>::read(&mut short).is_err(),
            "prefix {n} must not decode"
        );
    }
}

#[test]
fn loot_dice_summary_is_iid_count_then_interleaved_type_and_dice() {
    let p = SCLootDiceSummaryPacket {
        loot_owner_type: 1,
        loot_owner: 5,
        item_index: 1,
        dice_list: vec![(1, 50), (2, -1), (u32::MAX, i8::MIN)],
    };
    let b = body(&p);
    assert_eq!(b.len(), 8 + 4 + 3 * 5);
    assert_eq!(&b[..8], &loot_iid(5, 1, 1).to_le_bytes());
    assert_eq!(&b[8..12], &3i32.to_le_bytes());
    assert_eq!(
        &b[12..],
        &[1, 0, 0, 0, 50, 2, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0x80]
    );
    let empty = SCLootDiceSummaryPacket {
        dice_list: Vec::new(),
        ..p
    };
    assert_eq!(&body(&empty)[8..], &0i32.to_le_bytes());
}

#[test]
fn item_task_success_caps_tasks_and_force_removals_at_the_client_limit() {
    let p = SCItemTaskSuccessPacket {
        action: 83,
        tasks: (0..35).map(ItemTask::MoneyChange).collect(),
        force_remove: (0..40u64).collect(),
    };
    let b = body(&p);
    assert_eq!(b[0], 83);
    assert_eq!(b[1], 30, "client clamps the task count to 30");
    let after_tasks = 2 + 30 * 6; // each MoneyChange: action, tLogt, i32
    assert_eq!(
        b[after_tasks], 30,
        "client clamps the forceRemove count to 30"
    );
    assert_eq!(b.len(), after_tasks + 1 + 30 * 8 + 12);
    assert_eq!(&b[after_tasks + 1..after_tasks + 9], &0u64.to_le_bytes());
    assert_eq!(
        &b[after_tasks + 1 + 29 * 8..after_tasks + 1 + 30 * 8],
        &29u64.to_le_bytes()
    );
    assert_eq!(
        &b[b.len() - 12..],
        &[0u8; 12],
        "type, lockItemSlotKey, flags"
    );
}

#[test]
fn item_task_success_carries_tlogt_and_the_3_5_tail() {
    let p = SCItemTaskSuccessPacket {
        action: 83,
        tasks: vec![ItemTask::MoneyChange(-5)],
        force_remove: vec![9],
    };
    assert_eq!(
        body(&p),
        vec![
            83, 1, // action, task count
            1, 0, // MoneyChange, tLogt UpdateOnly
            0xfb, 0xff, 0xff, 0xff, // -5
            1,    // forceRemove count
            9, 0, 0, 0, 0, 0, 0, 0, // forceRemove id
            0, 0, 0, 0, // type(id)
            0, 0, 0, 0, // lockItemSlotKey
            0, 0, 0, 0, // flags
        ]
    );
}
