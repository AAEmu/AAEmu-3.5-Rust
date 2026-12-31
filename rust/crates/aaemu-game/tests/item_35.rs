//! 3.5 `Item.Write` / `EquipItem.WriteDetails` (PISC) / SummonMate / SummonSlave tests.

use aaemu_commons::{Marshal, PacketStream};
use aaemu_game::models::item::{Item, ItemClass};

fn write_trailer(
    s: &mut PacketStream,
    create: i64,
    life: i32,
    made: u32,
    world: u8,
    unsecure: i64,
    unpack: i64,
    charge_use_skill: i64,
) {
    s.write_i64(create)
        .write_i32(life)
        .write_u32(made)
        .write_u8(world)
        .write_i64(unsecure)
        .write_i64(unpack)
        .write_i64(charge_use_skill);
}

#[test]
fn equip_item_write_35_uses_pisc_details_and_charge_use_skill_time() {
    let mut item = Item::new(3);
    item.class = ItemClass::Armor;
    item.template_id = 0x1122_3344;
    item.id = 0x0102_0304_0506_0708;
    item.grade = 2;
    item.flags = 0x04;
    item.count = 1;
    item.made_unit_id = 0x5566_7788;
    item.create_time = 1_700_000_001;
    item.lifespan_mins = 30;
    item.unsecure_time = 1_700_000_002;
    item.unpack_time = 1_700_000_003;
    item.charge_use_skill_time = 1_700_000_004;
    item.charge_count = 0x1234;
    item.details.durability = 0x5A;
    item.details.charge_time = 1_700_000_000;
    item.details.temper_physical = 0x0102;
    item.details.temper_magical = 0x0304;
    item.details.image_item_template_id = 0x1234_5678;
    item.details.rune_id = 0x1234;
    item.details.dye_item_id = 0x0012_3456;
    item.details.remaining_experience = 0x7F;
    item.details.gem_ids[4..8].copy_from_slice(&[0x11, 0x2222, 0x0033_3333, 0x4444_4444]);
    item.details.gem_ids[8..12].copy_from_slice(&[0, 1, 2, 3]);
    item.details.gem_ids[12..16].copy_from_slice(&[0xFFFF, 0x1_0000, 0x00FF_FFFF, 0x0100_0000]);
    item.details.gem_ids[16..18].copy_from_slice(&[0x00AB_CDEF, 0xFE]);

    let mut got = PacketStream::new();
    item.write(&mut got);

    let mut want = PacketStream::new();
    want.write_u32(0x1122_3344)
        .write_u64(0x0102_0304_0506_0708)
        .write_u8(2)
        .write_u8(0x04)
        .write_i32(1)
        .write_u8(1) // DetailType.Equipment
        .write_u8(0x5A)
        .write_i16(0x1234)
        .write_i64(1_700_000_000)
        .write_u16(0x0102)
        .write_u16(0x0304);
    // PISC group 1: u32, u16, bc, u8 -> header 0x27.
    want.write_u8(0x27)
        .write_u32(0x1234_5678)
        .write_u16(0x1234)
        .write_bc(0x0012_3456)
        .write_u8(0x7F);
    // Group 2: u8, u16, bc, u32 -> header 0xE4.
    want.write_u8(0xE4)
        .write_u8(0x11)
        .write_u16(0x2222)
        .write_bc(0x0033_3333)
        .write_u32(0x4444_4444);
    // Group 3: all u8 -> header 0x00.
    want.write_raw(&[0x00, 0, 1, 2, 3]);
    // Group 4: u16, bc, bc, u32 -> header 0xE9.
    want.write_u8(0xE9)
        .write_u16(0xFFFF)
        .write_bc(0x1_0000)
        .write_bc(0x00FF_FFFF)
        .write_u32(0x0100_0000);
    // Group 5: bc, u8 -> header 0x02.
    want.write_u8(0x02).write_bc(0x00AB_CDEF).write_u8(0xFE);
    write_trailer(
        &mut want,
        1_700_000_001,
        30,
        0x5566_7788,
        3,
        1_700_000_002,
        1_700_000_003,
        1_700_000_004,
    );

    assert_eq!(got.as_bytes(), want.as_bytes());
}

#[test]
fn summon_mate_wire_is_20_bytes_while_db_blob_is_24_bytes() {
    let mut item = Item::new(1);
    item.class = ItemClass::SummonMate;
    item.template_id = 0x1234;
    item.id = 7;
    item.grade = 0;
    item.flags = 0;
    item.count = 1;
    item.create_time = 1_700_000_001;
    item.lifespan_mins = 0;
    item.unsecure_time = 0;
    item.unpack_time = 0;
    item.details.mate_exp = 123_456;
    item.details.mate_level = 55;
    item.details.mate_db_id = 0xAABB_CCDD;
    item.details.mate_repair_time = 1_700_000_000;

    let mut got = PacketStream::new();
    item.write(&mut got);
    let mut want = PacketStream::new();
    want.write_u32(0x1234)
        .write_u64(7)
        .write_u8(0)
        .write_u8(0)
        .write_i32(1)
        .write_u8(3) // DetailType.Mate
        .write_i32(123_456)
        .write_u8(0)
        .write_u8(55)
        .write_i64(1_700_000_000)
        .write_raw(&[0u8; 6]);
    write_trailer(&mut want, 1_700_000_001, 0, 0, 1, 0, 0, 0);
    assert_eq!(got.as_bytes(), want.as_bytes());
    // Detail body starts after template(4)+id(8)+grade(1)+flags(1)+count(4)+detailType(1) = 19.
    assert_eq!(&got.as_bytes()[19..39].len(), &20usize);

    // DB blob (`WriteDetails`) keeps MateDbId and .NET ticks (24 bytes).
    let blob = item.details_blob();
    assert_eq!(blob.len(), 24);
    let mut b = PacketStream::from_bytes(blob);
    assert_eq!(b.read_i32().unwrap(), 123_456);
    assert_eq!(b.read_u8().unwrap(), 0);
    assert_eq!(b.read_u8().unwrap(), 55);
    assert_eq!(b.read_u32().unwrap(), 0xAABB_CCDD);
    assert_eq!(
        b.read_i64().unwrap(),
        1_700_000_000i64 * 10_000_000 + 621_355_968_000_000_000
    );
    assert_eq!(b.read_bytes(6).unwrap(), [0u8; 6]);
}

#[test]
fn summon_slave_wire_35_clears_ticks_when_not_destroyed_and_writes_16_zeros() {
    let mut item = Item::new(1);
    item.class = ItemClass::SummonSlave;
    item.template_id = 0x55;
    item.id = 9;
    item.count = 1;
    item.details.slave_type = 2;
    item.details.slave_db_id = 0x00AB_CDEF;
    item.details.slave_is_destroyed = 0;
    item.details.slave_repair_start_time = 123_456_789;

    let mut got = PacketStream::new();
    item.write(&mut got);
    let mut want = PacketStream::new();
    want.write_u32(0x55)
        .write_u64(9)
        .write_u8(0)
        .write_u8(0)
        .write_i32(1)
        .write_u8(2) // DetailType.Slave
        .write_u8(2)
        .write_bc(0x00AB_CDEF)
        .write_u8(0)
        .write_i64(0)
        .write_raw(&[0u8; 16]);
    write_trailer(&mut want, 0, 0, 0, 1, 0, 0, 0);
    assert_eq!(got.as_bytes(), want.as_bytes());

    // Destroyed slave keeps the .NET ticks field.
    item.details.slave_is_destroyed = 1;
    item.details.slave_repair_start_time = 0x0102_0304_0506_0708;
    let blob = item.details_blob();
    assert_eq!(blob.len(), 29);
    let mut b = PacketStream::from_bytes(blob);
    let _ = b.read_u8().unwrap();
    let _ = b.read_bc().unwrap();
    assert_eq!(b.read_u8().unwrap(), 1);
    assert_eq!(b.read_i64().unwrap(), 0x0102_0304_0506_0708);
    assert_eq!(b.read_bytes(16).unwrap(), [0u8; 16]);
}
