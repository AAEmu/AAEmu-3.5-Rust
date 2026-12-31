//! 3.5 `CharacterListPacket` / `Character.Write` / `Inventory_Equip` byte-exact tests.

use aaemu_commons::{Marshal, PacketStream};
use aaemu_game::models::character::{convert_long, Character};
use aaemu_game::models::item::Item;
use aaemu_game::models::unit_model::UnitCustomModelParams;

#[test]
fn character_list_empty_and_header() {
    let mut p = aaemu_game::packets::g2c::CharacterListPacket {
        last: true,
        characters: vec![],
    };
    let mut s = PacketStream::new();
    p.write(&mut s);
    assert_eq!(s.as_bytes(), &[1, 0]);
    p.last = false;
    let mut s = PacketStream::new();
    p.write(&mut s);
    assert_eq!(s.as_bytes(), &[0, 0]);
}

#[test]
fn character_write_35_with_empty_equipment_is_byte_exact() {
    let mut c = Character::new(0x01020304, 7, UnitCustomModelParams::default());
    c.unit.name = "Bob".into();
    c.race = 1;
    c.gender = 2;
    c.unit.level = 55;
    c.heir_exp = 0x1122_3344;
    c.unit.hp = 1234;
    c.unit.mp = 567;
    c.unit.transform.zone_id = 77;
    c.unit.faction_id = 3;
    c.faction_name = "Nuia".into();
    c.unit.expedition_id = 9;
    c.family = 4;
    c.ability1 = 11;
    c.ability2 = 22;
    c.ability3 = 33;
    c.unit.transform.x = 123.5;
    c.unit.transform.y = -45.25;
    c.unit.transform.z = 6.5;
    c.labor_power = 400;
    c.labor_power_modified = 1700000000;
    c.local_labor_power = 350;
    c.dead_count = 2;
    c.dead_time = 1700000001;
    c.rez_wait_duration = 10;
    c.rez_time = 1700000002;
    c.rez_penalty_duration = 20;
    c.leave_time = 1700000003;
    c.money = 999;
    c.crime_point = 5;
    c.infamy_point = 12;
    c.crime_score = 3;
    c.delete_request_time = 1700000004;
    c.transfer_request_time = 1700000005;
    c.delete_time = 1700000006;
    c.consumed_labor_power = 100;
    c.bm_point = 77;
    c.money2 = 555;
    c.auto_use_aa_point = true;
    c.prev_point = 8;
    c.point = 9;
    c.gift = 10;
    c.updated = 1700000007;
    c.force_name_change = 1;
    c.unit.high_ability_rsc = 44;

    let mut got = PacketStream::new();
    c.write(&mut got);

    let mut want = PacketStream::new();
    want.write_u32(0x0102_0304)
        .write_str("Bob")
        .write_u8(1)
        .write_u8(2)
        .write_u8(55)
        .write_u32(0x1122_3344)
        .write_i32(1234)
        .write_i32(567)
        .write_u32(77)
        .write_u32(3)
        .write_str("Nuia")
        .write_u32(9)
        .write_u32(4)
        .write_u32(0) // validFlags: empty equipment
        .write_i32(0) // packed ItemFlags
        .write_u8(11)
        .write_u8(22)
        .write_u8(33)
        .write_i64(convert_long(123.5))
        .write_i64(convert_long(-45.25))
        .write_f32(6.5);
    c.unit.model_params.write(&mut want);
    want.write_i16(400)
        .write_i64(1_700_000_000)
        .write_i16(350)
        .write_i16(2)
        .write_i64(1_700_000_001)
        .write_i32(10)
        .write_i64(1_700_000_002)
        .write_i32(20)
        .write_i64(1_700_000_003)
        .write_i64(999)
        .write_i64(0)
        .write_i16(5)
        .write_i32(12)
        .write_i16(3)
        .write_i64(1_700_000_004)
        .write_i64(1_700_000_005)
        .write_i64(1_700_000_006)
        .write_i32(100)
        .write_i64(77)
        .write_i64(555)
        .write_i64(0)
        .write_bool(true)
        .write_i32(8)
        .write_i32(9)
        .write_i32(10)
        .write_i64(1_700_000_007)
        .write_u8(1)
        .write_i32(44);

    assert_eq!(got.as_bytes(), want.as_bytes());
}

#[test]
fn inventory_equip_uses_valid_flags_and_only_non_null_items() {
    let mut c = Character::new(1, 1, UnitCustomModelParams::default());
    c.unit.name = String::new();
    // Equipment container: put a trivial template-0 item in slot 3 (Item.Write = u32 0 only)
    // with flags 5; verify validFlags bit 3 and packed flags shifted by the non-null index.
    {
        let container = c.inventory.equipment();
        let mut eq = container.lock().unwrap();
        let mut item = Item::new(0);
        item.slot = 3;
        item.flags = 5;
        eq.items.push(item);
    }
    let mut got = PacketStream::new();
    c.write(&mut got);
    // Header before validFlags: id4 + name len2 + race/gender/level3 + heir4 + hp4 + mp4 +
    // zone4 + faction4 + faction_name len2 + expedition4 + family4 = 39 bytes.
    assert_eq!(&got.as_bytes()[39..43], &8u32.to_le_bytes());
    // First non-null item: template id 0 (4 bytes), then packed item flags (i32) = 5 << 0.
    assert_eq!(&got.as_bytes()[43..47], &0u32.to_le_bytes());
    assert_eq!(&got.as_bytes()[47..51], &5i32.to_le_bytes());
}
