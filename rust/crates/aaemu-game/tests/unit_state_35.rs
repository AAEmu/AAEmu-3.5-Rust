//! Byte-exact 3.5 `SCCharacterStatePacket` / `SCUnitStatePacket` bodies
//! (`Core/Packets/G2C/CharacterStatePacket.cs`, `SCUnitStatePacket.cs`).

use aaemu_commons::{Marshal, PacketStream};

use aaemu_game::data::skills::{BuffKind, BuffTemplate};
use aaemu_game::data::GameData;
use aaemu_game::models::buff::{persisted_source_kind, Buff, SkillCaster};
use aaemu_game::models::char_data::{ability, BlessUthstin, CountUnreadMail, Skill, VisualOptions};
use aaemu_game::models::character::Character;
use aaemu_game::models::house::House;
use aaemu_game::models::item::{Item, ItemRow};
use aaemu_game::models::mate::Mate;
use aaemu_game::models::npc::Npc;
use aaemu_game::models::shipyard::{Shipyard, ShipyardData};
use aaemu_game::models::slave::Slave;
use aaemu_game::models::transfer::Transfer;
use aaemu_game::models::unit::UnitBase;
use aaemu_game::models::unit_model::{UnitCustomModelParams, UnitCustomModelType};
use aaemu_game::systems::npcs::npc::data::{NpcPassiveBuff, NpcSkill, NpcTemplate};
use aaemu_game::world::unit_state::{
    character_state, house_unit_state, mate_unit_state, npc_unit_state, shipyard_unit_state,
    slave_unit_state, transfer_unit_state, unit_state,
};

fn assert_bytes_eq(got: &[u8], want: &[u8], what: &str) {
    if got == want {
        return;
    }
    let n = got.len().min(want.len());
    let i = (0..n).find(|&i| got[i] != want[i]).unwrap_or(n);
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    panic!(
        "{what}: len got {} want {}; first diff at {i}; got {:02x?} want {:02x?}; before got {:02x?} want {:02x?}\ngot  {}\nwant {}",
        got.len(), want.len(),
        &got[i..(i + 24).min(got.len())], &want[i..(i + 24).min(want.len())],
        &got[i.saturating_sub(8)..i], &want[i.saturating_sub(8)..i],
        hex(got), hex(want)
    );
}
fn item(class: &str, id: u64, template_id: u32, grade: u8) -> Item {
    let mut i = Item::from_row(
        ItemRow {
            type_name: class.into(),
            id,
            template_id,
            ..ItemRow::default()
        },
        None,
        1,
    );
    i.grade = grade;
    i
}

fn base(name: &str, template_id: u32) -> UnitBase {
    let mut u = UnitBase {
        template_id,
        name: name.into(),
        level: 5,
        model_id: 77,
        hp: 100,
        mp: 50,
        faction_id: 13,
        scale: 1.5,
        ..UnitBase::default()
    };
    u.transform
        .set_position(10.0, 20.0, 30.0, 0.0, 0.0, std::f32::consts::PI);
    u
}

/// Common prefix after the base-unit-type header: owner name, position, scale, level,
/// heir level, the 3.5 zero byte, four `-1` slots and the model id.
fn pos_scale_level_model(e: &mut PacketStream) {
    e.write_position(10.0, 20.0, 30.0)
        .write_f32(1.5)
        .write_u8(5)
        .write_u8(0)
        .write_u8(0);
    for _ in 0..4 {
        e.write_i8(-1);
    }
    e.write_u32(77);
}

fn pos_scale_level_model_for(e: &mut PacketStream, level: u8, heir_level: u8, model_id: u32) {
    e.write_position(10.0, 20.0, 30.0)
        .write_f32(1.5)
        .write_u8(level)
        .write_u8(heir_level)
        .write_u8(0);
    for _ in 0..4 {
        e.write_i8(-1);
    }
    e.write_u32(model_id);
}

fn precise_health_mana(e: &mut PacketStream) {
    e.write_bc(0).write_i32(10_000).write_i32(5_000);
}

#[test]
fn character_state_packet_bytes_35() {
    let mut c = Character::new(0x1122_3344, 7, UnitCustomModelParams::default());
    c.unit.name = "Hero".into();
    c.unit.transform.instance_id = 0x0A0B_0C0D;
    c.unit.hp = 10;
    c.unit.mp = 20;
    c.race = 1;
    c.gender = 2;
    c.experience = 111;
    c.heir_exp = 222;
    c.recoverable_exp = 333;
    c.last_exp_loss = 444;
    c.return_district_id = 555;
    c.resurrection_district_id = 666;
    c.ability1 = 3;
    c.ability2 = 5;
    c.ability3 = ability::NONE;
    c.high_ability1 = 3;
    c.high_ability2 = ability::NONE;
    c.high_ability3 = 5;
    for a in c.abilities.abilities.iter_mut() {
        a.exp = i32::from(a.id) * 100;
    }
    c.abilities.set_ability(3, 1); // writes order+1 = 2
    c.abilities.set_ability(5, 0); // writes order+1 = 1
    c.unread_mail = CountUnreadMail {
        total_sent: 1,
        total_received: 2,
        total_mia_received: 3,
        total_commercial_received: 4,
        unread_sent: 5, // not written by CharacterStatePacket
        unread_received: 6,
        unread_mia_received: 7,
        unread_commercial_received: 8,
    };
    c.num_inventory_slots = 50;
    c.num_bank_slots = 60;
    c.money = 1000;
    c.money2 = 2000;
    c.auto_use_aa_point = true;
    c.expanded_expert = 4;
    c.daily_leadership_point = 77;
    c.last_daily_leadership_point_time = 1_700_000_000;
    c.bless_uthstin = BlessUthstin {
        applied: [1, 2, 3, 4, 5],
        extend_max_stats: 6,
        apply_extend_count: 7,
        normal_apply_count: 8,
        special_apply_count: 9,
        ..BlessUthstin::default()
    };

    let got = character_state(&c, 1_700_000_001_500);

    let mut e = PacketStream::new();
    e.write_u32(0x0A0B_0C0D)
        .write_u16(16)
        .write_raw(&c.guid)
        .write_i32(0);
    c.write(&mut e);
    e.write_raw(&[
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xDB, 0xFB, 0x17, 0xC0,
    ]);
    e.write_i32(111)
        .write_u32(222)
        .write_i32(333)
        .write_i32(444)
        .write_u32(555)
        .write_u32(555)
        .write_u32(666);
    for i in 0..13u8 {
        let exp = if i == 0 { 0 } else { i32::from(i) * 100 };
        e.write_i32(exp);
    }
    e.write_i32(1)
        .write_i32(2)
        .write_i32(3)
        .write_i32(4)
        .write_i32(6)
        .write_i32(7)
        .write_i32(8)
        .write_u8(50)
        .write_i16(60)
        .write_i64(1000)
        .write_i64(2000)
        .write_i64(0)
        .write_i64(0)
        .write_bool(true)
        .write_i32(0)
        .write_i32(0)
        .write_i64(0)
        .write_i64(0)
        .write_i32(0)
        .write_i32(0)
        .write_i32(0)
        .write_i64(1_700_000_001) // createdTime = now seconds
        .write_u8(4)
        .write_i64(0)
        .write_u8(0)
        .write_i16(0);
    for _ in 0..8 {
        e.write_i64(0);
    }
    e.write_u32(77)
        .write_i64(1_700_000_000)
        .write_i32(0)
        .write_u8(0);
    // WriteHighAbilityInfos: kind 0 (all inactive), then kind 1 with abilities 3 and 5 active.
    for kind in 0..2u8 {
        for a in 0..13u8 {
            let active = kind == 1 && matches!(a, 3 | 5);
            let order = match (active, a) {
                (true, 3) => 2,
                (true, 5) => 1,
                _ => 0,
            };
            e.write_bool(active)
                .write_u8(order)
                .write_u8(0)
                .write_u32(222);
        }
    }
    for v in [1, 2, 3, 4, 5, 6, 7, 8, 9] {
        e.write_i32(v);
    }
    assert_bytes_eq(&got.body, e.as_bytes(), "unit_state");
}

/// Penalty exp is `max(PenaltiedExp, RecoverableExp)` (`CaptureExperienceState`).
#[test]
fn character_state_penalty_is_max_of_both() {
    let mut c = Character::new(7, 1, UnitCustomModelParams::default());
    c.recoverable_exp = 333;
    c.last_exp_loss = 100;
    let got = character_state(&c, 0);
    // Find the field after Character.Write + angles: use the known prefix size.
    let mut prefix = PacketStream::new();
    prefix
        .write_u32(0)
        .write_u16(16)
        .write_raw(&c.guid)
        .write_i32(0);
    c.write(&mut prefix);
    prefix.write_raw(&[
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xDB, 0xFB, 0x17, 0xC0,
    ]);
    let at = prefix.len();
    assert_eq!(&got.body[at..at + 4], &c.experience.to_le_bytes());
    assert_eq!(&got.body[at + 4..at + 8], &c.heir_exp.to_le_bytes());
    assert_eq!(&got.body[at + 8..at + 12], &333i32.to_le_bytes());
    assert_eq!(&got.body[at + 12..at + 16], &333i32.to_le_bytes());
}

fn character_for_unit_state() -> Character {
    let mut c = Character::new(0x1122_3344, 1, UnitCustomModelParams::default());
    c.obj_id = 0x010203;
    c.unit.name = "Hero".into();
    c.unit.level = 42;
    c.unit.heir_level = 9;
    c.unit.model_id = 306;
    c.unit.hp = 1234;
    c.unit.mp = 567;
    c.unit.scale = 1.5;
    c.unit.active_weapon = 7;
    c.unit.invisible = true;
    c.unit.is_in_battle = true;
    c.unit.idle_status = true;
    c.unit.faction_id = 13;
    c.unit.expedition_id = 3;
    c.unit
        .transform
        .set_position(10.0, 20.0, 30.0, 0.0, 0.0, std::f32::consts::PI);
    c.race = 1;
    c.gender = 2;
    c.ability1 = 3;
    c.ability2 = 5;
    c.ability3 = ability::NONE;
    c.unit.high_ability_rsc = 44;
    for a in c.abilities.abilities.iter_mut() {
        a.exp = i32::from(a.id) * 100;
    }
    c.abilities.set_ability(3, 1);
    c.abilities.set_ability(5, 0);
    c.skills.skills.push(Skill { id: 100, level: 1 });
    c.skills.skills.push(Skill { id: 101, level: 1 });
    c.skills.passive_buffs.push(200);
    c.appellations.active = 77;
    c.honor_gained_in_combat = 9;
    c.hostile_faction_kills = 2;
    c.visual_options = Some(VisualOptions {
        flag: 0x20,
        cosplay_visual: true,
        ..Default::default()
    });
    c.bless_uthstin = BlessUthstin {
        applied: [1, 2, 3, 4, 5],
        extend_max_stats: 6,
        apply_extend_count: 7,
        normal_apply_count: 8,
        special_apply_count: 9,
        ..BlessUthstin::default()
    };
    {
        let container = c.inventory.equipment();
        let mut eq = container.lock().unwrap();
        let mut it = Item::new(0);
        it.slot = 3;
        it.flags = 5;
        eq.items.push(it);
    }
    c
}

fn push_named_buff(
    c: &mut Character,
    id: u32,
    kind: BuffKind,
    index: u32,
    skill_caster: SkillCaster,
) {
    let mut t = BuffTemplate::simple(id, kind);
    t.cooldown_skill_id = 88;
    let mut b = Buff::new(t, skill_caster, Some((7, 9)), 1_000);
    b.index = index;
    b.duration = 60_000;
    b.ab_level = 12;
    b.charge = 3;
    b.stack = 2;
    b.net_count = 4;
    b.tick = 2.5;
    c.unit.buffs.effects.push(b);
}

#[test]
fn character_unit_state_bytes_35() {
    let mut c = character_for_unit_state();
    push_named_buff(
        &mut c,
        42,
        BuffKind::Good,
        5,
        SkillCaster {
            kind: 1,
            obj_id: 0x334455,
        },
    );
    push_named_buff(&mut c, 43, BuffKind::Bad, 6, SkillCaster::default());
    push_named_buff(&mut c, 44, BuffKind::Hidden, 7, SkillCaster::default());
    let now_ms = 3_000;

    let got = unit_state(&c, now_ms);

    let mut e = PacketStream::new();
    e.write_bc(c.obj_id).write_str("Hero").write_u8(0);
    e.write_u32(c.id).write_i64(0).write_str("");
    pos_scale_level_model_for(&mut e, 42, 9, 306);
    // Inventory_Equip3 (Character): validFlags (slot 3), the single item, packed ItemFlags.
    e.write_u32(1 << 3).write_u32(0).write_i32(5);
    c.unit.model_params.write(&mut e);
    e.write_bc(0).write_i32(1234 * 100).write_i32(567 * 100);
    e.write_u8(255).write_u8(255); // AttachPoint1 System, AttachPoint2 System
    e.write_u8(0).write_bool(false); // ModelPostureType.None, has loot
    e.write_u8(7); // ActiveWeapon
                   // Skills block.
    e.write_u8(2).write_u8(1).write_i32(44);
    e.write_pisc(&[100, 101]);
    e.write_pisc(&[200]);
    // Rotation and race/gender.
    e.write_i8(0).write_i8(0).write_i8(64).write_u8(33);
    e.write_pisc(&[0, 0, 77, 0]);
    e.write_pisc(&[13, 3, 0, 0]);
    e.write_pisc(&[9, 2, 0, 0]);
    e.write_u16((1 << 5) | (1 << 9) | (1 << 13));
    // Abilities, first pass.
    for a in &c.abilities.abilities {
        e.write_i32(a.exp).write_u8(a.order);
    }
    e.write_u8(2).write_u8(3).write_u8(5);
    // Abilities, second pass.
    for a in &c.abilities.abilities {
        e.write_i32(a.exp).write_u8(a.order).write_bool(false);
    }
    e.write_u8(0).write_u8(0);
    e.write_bc(0).write_u8(0);
    for b in [30u8, 60, 50, 0, 40, 100] {
        e.write_u8(b);
    }
    e.write_u8(7);
    e.write_bool(true); // VisualOptions.Write(stream, 0x20): cosplay_visual
    e.write_i32(2); // premium
    c.bless_uthstin.write_stats(&mut e);
    e.write_pisc(&[0, 0, 0, 0]);
    e.write_pisc(&[0, 0]);
    e.write_u8(0); // accountPrivilege
                   // NetBuff lists: each list writes its count followed by its buffs.
    for buff_index in 0..3 {
        e.write_u8(1);
        c.unit.buffs.effects[buff_index].write_net(&mut e, now_ms);
    }

    assert_bytes_eq(&got.body, e.as_bytes(), "unit_state");
}

/// No `VisualOptions` aborts the write after the flags byte (0x07) and truncates the packet.
#[test]
fn character_unit_state_without_visual_options_truncates_after_flags() {
    let mut c = character_for_unit_state();
    c.visual_options = None;
    let truncated = unit_state(&c, 3_000);
    assert_eq!(truncated.body.last(), Some(&7u8));

    c.visual_options = Some(VisualOptions {
        flag: 0x20,
        cosplay_visual: true,
        ..Default::default()
    });
    let full = unit_state(&c, 3_000);
    assert!(full.body.len() > truncated.body.len());
    assert!(full.body.starts_with(&truncated.body));
}

/// An unknown buff kind throws in `GetAllBuffs` before any list is written: the body stops
/// right after `accountPrivilege` (0x00).
#[test]
fn character_unit_state_unknown_buff_kind_truncates() {
    let mut c = character_for_unit_state();
    let clean = unit_state(&c, 3_000);
    assert_eq!(&clean.body[clean.body.len() - 3..], &[0, 0, 0]);

    push_named_buff(&mut c, 45, BuffKind::Other(9), 5, SkillCaster::default());
    let truncated = unit_state(&c, 3_000);
    assert_eq!(truncated.body.len(), clean.body.len() - 3);
    assert_eq!(truncated.body, clean.body[..clean.body.len() - 3]);
}

#[test]
fn npc_unit_state_bytes_35_without_template() {
    let mut npc = Npc::new(1234);
    npc.unit = base("Wolf", 1234);
    npc.template_gender = 1;
    npc.template_race = 2;
    let data = GameData::empty();
    let p = npc_unit_state(0x010203, &mut npc, &data, "", 0);

    let mut e = PacketStream::new();
    e.write_bc(0x010203).write_str("").write_u8(1); // NPC name is always empty
    e.write_bc(0x010203)
        .write_u32(1234)
        .write_u32(0)
        .write_u8(0);
    e.write_str(""); // no owner
    pos_scale_level_model(&mut e);
    e.write_u32(0); // validFlags = 0
                    // ModelParams.SetType(Skin) 3.5: type 2 + hair block (4 u32 + 2 f32) + skin block
                    // (3 u32 + 1 f32), all zero.
    e.write_u8(2);
    for _ in 0..6 {
        e.write_u32(0); // hair
    }
    for _ in 0..4 {
        e.write_u32(0); // skin
    }
    precise_health_mana(&mut e);
    e.write_u8(255).write_u8(255); // AttachPoint1/2 System
    e.write_u8(0).write_bool(false); // posture None
    e.write_u8(0); // ActiveWeapon
    e.write_u8(0).write_u8(0).write_i32(0); // skills block
    e.write_i8(0).write_i8(0).write_i8(64).write_u8(0x12);
    e.write_pisc(&[0, 0, 0, 0]);
    e.write_pisc(&[13, 0, 0, 0]);
    e.write_pisc(&[0, 0, 0, 0]);
    e.write_u16(8192);
    e.write_u8(0).write_u8(0).write_u8(0);
    assert_bytes_eq(&p.body, e.as_bytes(), "unit_state");
    assert_eq!(npc.unit.model_params.kind, UnitCustomModelType::SKIN);
}

#[test]
fn npc_unit_state_template_skills_passive_filter_and_fish_owner_hide() {
    let mut data = GameData::empty();
    data.systems.npcs.npc.templates.insert(
        1234,
        NpcTemplate {
            id: 1234,
            faction_id: 172, // Fish: hide owner name
            base_skill_id: 900,
            skills: vec![(
                1,
                vec![NpcSkill {
                    id: 1,
                    owner_id: 1234,
                    owner_type: "Npc".into(),
                    skill_id: 901,
                    skill_use_condition: 0,
                    skill_use_param1: 0.0,
                    skill_use_param2: 0.0,
                }],
            )],
            passive_buffs: vec![NpcPassiveBuff {
                id: 1,
                owner_id: 1234,
                owner_type: "Npc".into(),
                passive_buff_id: 50,
            }],
            ..Default::default()
        },
    );
    data.skills.passive_buffs.insert(
        50,
        aaemu_game::data::skills::PassiveBuffTemplate {
            id: 50,
            ability_id: 0,
            level: 1,
            buff_id: 42,
            req_points: 0,
            active: true,
            ..Default::default()
        },
    );

    let mut npc = Npc::new(1234);
    npc.unit = base("Wolf", 1234);
    npc.unit.owner_id = 7;
    npc.spawner_id = 321;
    // Buff 42 matches the NPC template's passive buff and is filtered out; 43 survives.
    let mut t42 = BuffTemplate::simple(42, BuffKind::Hidden);
    t42.cooldown_skill_id = 0;
    npc.unit
        .buffs
        .effects
        .push(Buff::new(t42, SkillCaster::default(), None, 0));
    let mut t43 = BuffTemplate::simple(43, BuffKind::Good);
    t43.cooldown_skill_id = 0;
    npc.unit
        .buffs
        .effects
        .push(Buff::new(t43, SkillCaster::default(), None, 0));

    let p = npc_unit_state(0x010203, &mut npc, &data, "Owner", 0);

    let mut e = PacketStream::new();
    e.write_bc(0x010203).write_str("").write_u8(1);
    e.write_bc(0x010203)
        .write_u32(1234)
        .write_u32(7)
        .write_u8(0);
    e.write_str(""); // Fish faction hides the owner name
    pos_scale_level_model(&mut e);
    e.write_u32(0); // no equipment -> Skin fallback
    e.write_u8(2);
    for _ in 0..6 {
        e.write_u32(0); // hair
    }
    for _ in 0..4 {
        e.write_u32(0); // skin
    }
    precise_health_mana(&mut e);
    e.write_u8(255).write_u8(255);
    e.write_u8(0).write_bool(false);
    e.write_u8(0);
    e.write_u8(2).write_u8(1).write_i32(0);
    e.write_pisc(&[900, 901]);
    e.write_pisc(&[50]);
    e.write_i8(0).write_i8(0).write_i8(64).write_u8(0);
    e.write_pisc(&[0, 321, 0, 0]);
    e.write_pisc(&[13, 0, 0, 0]);
    e.write_pisc(&[0, 0, 0, 0]);
    e.write_u16(8192);
    e.write_u8(1);
    npc.unit.buffs.effects[1].write_net(&mut e, 0);
    e.write_u8(0); // bad
    e.write_u8(0); // hidden
    assert_bytes_eq(&p.body, e.as_bytes(), "unit_state");

    // A non-fish faction writes the owner name.
    data.systems
        .npcs
        .npc
        .templates
        .get_mut(&1234)
        .unwrap()
        .faction_id = 2;
    let p2 = npc_unit_state(0x010203, &mut npc, &data, "Owner", 0);
    let mut e2 = PacketStream::new();
    e2.write_bc(0x010203).write_str("").write_u8(1);
    e2.write_bc(0x010203)
        .write_u32(1234)
        .write_u32(7)
        .write_u8(0);
    e2.write_str("Owner");
    // Remaining bytes after the owner name are identical to the owner-hiding packet
    // (`Owner` is 5 bytes longer than the empty owner-hiding name).
    let at = e2.len() - 5;
    e2.write_raw(&e.as_bytes()[at..]);
    assert_eq!(p2.body, e2.as_bytes());
}

#[test]
fn npc_unit_state_equipment_slots_35() {
    let mut npc = Npc::new(1234);
    npc.unit = base("Wolf", 1234);
    npc.unit.owner_id = 9;
    npc.anim_action_id = 0x55;
    npc.equipment[0] = Some(item("Item", 0x1122334455, 500, 3));
    npc.equipment[19] = Some(item("BodyPart", 6, 600, 0));
    npc.equipment[27] = Some(item("Item", 0x0102030405060708, 700, 4));
    let data = GameData::empty();
    let p = npc_unit_state(0x10, &mut npc, &data, "Owner", 0);

    let mut e = PacketStream::new();
    e.write_bc(0x10).write_str("").write_u8(1);
    e.write_bc(0x10).write_u32(1234).write_u32(9).write_u8(0);
    e.write_str("Owner");
    pos_scale_level_model(&mut e);
    let flags = (1u32 << 0) | (1u32 << 19) | (1u32 << 27);
    e.write_u32(flags);
    // Slot 0 (plain item, not 27): template id + 0L + 0.
    e.write_u32(500).write_i64(0).write_u8(0);
    // Slot 19 (BodyPart): template id only.
    e.write_u32(600);
    // Slot 27 (non-BodyPart): full Item.Write.
    npc.equipment[27].as_ref().unwrap().write(&mut e);
    npc.unit.model_params.write(&mut e); // untouched (has equipment)
    precise_health_mana(&mut e);
    e.write_u8(255).write_u8(255);
    // Npc with AnimActionId > 0: ActorModelState posture.
    e.write_u8(4)
        .write_bool(false)
        .write_u32(0x55)
        .write_bool(true);
    e.write_u8(0);
    e.write_u8(0).write_u8(0).write_i32(0);
    e.write_i8(0).write_i8(0).write_i8(64).write_u8(0);
    e.write_pisc(&[0, 0, 0, 0]);
    e.write_pisc(&[13, 0, 0, 0]);
    e.write_pisc(&[0, 0, 0, 0]);
    e.write_u16(8192);
    e.write_u8(0).write_u8(0).write_u8(0);
    assert_bytes_eq(&p.body, e.as_bytes(), "unit_state");
}

#[test]
fn slave_unit_state_bytes_35() {
    let mut sl = Slave::new(321, 55);
    sl.unit = base("Boat", 55);
    sl.unit.tl_id = 7;
    sl.summoner_id = 99;
    sl.attach_point_id = 3;
    sl.owner_obj_id = 0x0A0B0C;
    sl.bonding_obj_id = 0x000102;
    let data = GameData::empty();
    let p = slave_unit_state(0x20, &mut sl, &data, "", 0);

    let mut e = PacketStream::new();
    e.write_bc(0x20).write_str("Boat").write_u8(2);
    e.write_u32(321).write_u16(7).write_u32(55).write_u32(99);
    e.write_str("");
    pos_scale_level_model(&mut e);
    e.write_u32(0); // no equipment: validFlags only
    sl.unit.model_params.write(&mut e);
    precise_health_mana(&mut e);
    // AttachPoint1 Slave: point 3 + OwnerObjId bc.
    e.write_i8(3).write_bc(0x0A0B0C);
    // AttachPoint2: BondingObjId bc + space/spot/type.
    e.write_bc(0x000102).write_i32(0).write_i32(0).write_i32(0);
    // Every 3.5 Slave is ModelPostureType.TurretState (8) and carries its aim (0/0).
    e.write_u8(8)
        .write_bool(false)
        .write_f32(0.0)
        .write_f32(0.0);
    e.write_u8(0);
    e.write_u8(0).write_u8(0).write_i32(0); // slave skills block
    e.write_i8(0).write_i8(0).write_i8(64).write_u8(0);
    e.write_pisc(&[0, 0, 0, 0]);
    e.write_pisc(&[13, 0, 0, 0]);
    e.write_pisc(&[0, 0, 0, 0]);
    e.write_u16(0x800);
    e.write_u8(0).write_u8(0).write_u8(0);
    assert_bytes_eq(&p.body, e.as_bytes(), "unit_state");

    // Detached: AttachPoint1 -1 (one byte, no owner) and AttachPoint2 System (one byte)
    // replace 4 + 15 bytes.
    sl.attach_point_id = -1;
    sl.bonding_obj_id = 0;
    let p2 = slave_unit_state(0x20, &mut sl, &data, "", 0);
    assert_eq!(p2.body.len(), p.body.len() - 17);

    // The stored turret aim is written in the posture payload (every slave is a turret),
    // and spawn-effect hiding clears 0x800 in place (same size).
    sl.turret_pitch = 0.25;
    sl.turret_yaw = -0.5;
    sl.hide_spawn_effect = true;
    let p3 = slave_unit_state(0x20, &mut sl, &data, "", 0);
    assert_eq!(p3.body.len(), p2.body.len());
    let mut aim = PacketStream::new();
    aim.write_f32(0.25).write_f32(-0.5);
    assert!(p3
        .body
        .windows(aim.as_bytes().len())
        .any(|w| w == aim.as_bytes()));
    assert_eq!(
        &p2.body[p2.body.len() - 5..p2.body.len() - 3],
        &[0x00, 0x08]
    );
    assert_eq!(
        &p3.body[p3.body.len() - 5..p3.body.len() - 3],
        &[0x00, 0x00]
    );
}

#[test]
fn house_unit_state_bytes_35() {
    let mut h = House::new(1, 300);
    h.unit = base("Home", 300);
    h.unit.tl_id = 4;
    h.build_step_count = 5;
    h.current_step = 2;
    let p = house_unit_state(0x30, &mut h, "", 0);

    let mut e = PacketStream::new();
    e.write_bc(0x30).write_str("Home").write_u8(3);
    e.write_u16(4).write_u32(300).write_i16(-3);
    e.write_str("");
    pos_scale_level_model(&mut e);
    e.write_u32(0); // no equipment: validFlags only
    h.unit.model_params.write(&mut e);
    precise_health_mana(&mut e);
    e.write_u8(255).write_u8(255);
    // Under construction: no model posture (3.5 House.ModelPostureType is None until done).
    e.write_u8(0).write_bool(false);
    e.write_u8(0);
    e.write_u8(0).write_u8(0).write_i32(0);
    // Housing rotation is the float rot_z (PI).
    e.write_f32(std::f32::consts::PI);
    e.write_u8(0); // race/gender
    e.write_pisc(&[0, 0, 0, 0]);
    e.write_pisc(&[13, 0, 0, 0]);
    e.write_pisc(&[0, 0, 0, 0]);
    e.write_u16(0x2000);
    e.write_u8(0).write_u8(0).write_u8(0);
    assert_bytes_eq(&p.body, e.as_bytes(), "unit_state");

    // CurrentStep == -1 writes build step 0 and the packed HouseState posture.
    h.current_step = -1;
    let p = house_unit_state(0x30, &mut h, "", 0);
    let mut e = PacketStream::new();
    e.write_bc(0x30).write_str("Home").write_u8(3);
    e.write_u16(4).write_u32(300).write_i16(0);
    e.write_str("");
    pos_scale_level_model(&mut e);
    e.write_u32(0); // no equipment: validFlags only
    h.unit.model_params.write(&mut e);
    precise_health_mana(&mut e);
    e.write_u8(255).write_u8(255);
    // Completed house: HouseState type 1, loot flag, packed door/window flags 0xFF.
    e.write_u8(1).write_bool(false).write_u8(0xFF);
    e.write_u8(0);
    e.write_u8(0).write_u8(0).write_i32(0);
    e.write_f32(std::f32::consts::PI);
    e.write_u8(0); // race/gender
    e.write_pisc(&[0, 0, 0, 0]);
    e.write_pisc(&[13, 0, 0, 0]);
    e.write_pisc(&[0, 0, 0, 0]);
    e.write_u16(0x2000);
    e.write_u8(0).write_u8(0).write_u8(0);
    assert_bytes_eq(&p.body, e.as_bytes(), "unit_state completed");
}

#[test]
fn transfer_and_shipyard_unit_state_bytes_35() {
    let mut t = Transfer::new(66);
    t.unit = base("Cart", 66);
    t.unit.tl_id = 2;
    t.attach_point_id = 1;
    t.bonding_obj_id = 0x11;
    let p = transfer_unit_state(0x40, &mut t, "", 0);

    let mut e = PacketStream::new();
    e.write_bc(0x40).write_str("Cart").write_u8(4);
    e.write_u16(2).write_u32(66);
    e.write_str("");
    pos_scale_level_model(&mut e);
    e.write_u32(0); // Transfer/Shipyard: validFlags only
    t.unit.model_params.write(&mut e);
    precise_health_mana(&mut e);
    // AttachPoint1 Transfer: non-zero bonding -> point + bc(bonding).
    e.write_u8(1).write_bc(0x11);
    e.write_u8(255); // AttachPoint2 System
                     // TurretState: type 8, loot, 0f, 0f.
    e.write_u8(8)
        .write_bool(false)
        .write_f32(0.0)
        .write_f32(0.0);
    e.write_u8(0);
    e.write_u8(0).write_u8(0).write_i32(0);
    e.write_i8(0).write_i8(0).write_i8(64).write_u8(0);
    e.write_pisc(&[0, 0, 0, 0]);
    e.write_pisc(&[13, 0, 0, 0]);
    e.write_pisc(&[0, 0, 0, 0]);
    e.write_u16(0);
    e.write_u8(0).write_u8(0).write_u8(0);
    assert_bytes_eq(&p.body, e.as_bytes(), "unit_state");

    let mut sy = Shipyard::new(ShipyardData {
        id: 0x0102030405060708,
        template_id: 9,
        ..ShipyardData::default()
    });
    sy.unit = base("Yard", 9);
    let p = shipyard_unit_state(0x50, &mut sy, "", 0);
    let mut e = PacketStream::new();
    e.write_bc(0x50).write_str("Yard").write_u8(6);
    e.write_u64(0x0102030405060708).write_u32(9);
    e.write_str("");
    pos_scale_level_model(&mut e);
    e.write_u32(0);
    sy.unit.model_params.write(&mut e);
    precise_health_mana(&mut e);
    e.write_u8(255).write_u8(255);
    e.write_u8(0).write_bool(false);
    e.write_u8(0);
    e.write_u8(0).write_u8(0).write_i32(0);
    e.write_i8(0).write_i8(0).write_i8(64).write_u8(0);
    e.write_pisc(&[0, 0, 0, 0]);
    e.write_pisc(&[13, 0, 0, 0]);
    e.write_pisc(&[0, 0, 0, 0]);
    e.write_u16(0);
    e.write_u8(0).write_u8(0).write_u8(0);
    assert_bytes_eq(&p.body, e.as_bytes(), "unit_state");
}

#[test]
fn mate_unit_state_bytes_35() {
    let mut m = Mate::new(5, 88);
    m.unit = base("Horse", 88);
    m.unit.tl_id = 3;
    m.unit.owner_id = 1000;
    m.equipment[0] = Some(item("Item", 1, 900, 2));
    let p = mate_unit_state(0x60, &mut m, "Rider", 0);

    let mut e = PacketStream::new();
    e.write_bc(0x60).write_str("Horse").write_u8(5);
    e.write_u16(3).write_u32(88).write_u32(1000);
    e.write_str("Rider");
    pos_scale_level_model(&mut e);
    e.write_u32(1); // validFlags slot 0
    m.equipment[0].as_ref().unwrap().write(&mut e); // full Item.Write
    m.unit.model_params.write(&mut e);
    precise_health_mana(&mut e);
    e.write_u8(255).write_u8(255); // AttachPoint1/2 System
    e.write_u8(0).write_bool(false); // posture None
    e.write_u8(0);
    e.write_u8(0).write_u8(0).write_i32(0);
    e.write_i8(0).write_i8(0).write_i8(64).write_u8(0);
    e.write_pisc(&[0, 0, 0, 0]);
    e.write_pisc(&[13, 0, 0, 0]);
    e.write_pisc(&[0, 0, 0, 0]);
    e.write_u16(0);
    e.write_u8(0).write_u8(0).write_u8(0);
    assert_bytes_eq(&p.body, e.as_bytes(), "unit_state");
}

/// A restored buff keeps its persisted source identity on the wire (`CasterId` 0 with no
/// live caster writes caster id 0 / level 1).
#[test]
fn restored_buff_net_fields_35() {
    let mut t = BuffTemplate::simple(500, BuffKind::Good);
    t.cooldown_skill_id = 77;
    let mut b = Buff::new(t, SkillCaster::default(), None, 1_000);
    b.index = 2;
    b.is_restored = true;
    b.restored_source_kind = persisted_source_kind::CHARACTER;
    b.restored_caster_id = 99;
    b.duration = 10_000;
    b.stack = 3;
    b.charge = 2;
    let mut s = PacketStream::new();
    b.write_net(&mut s, 1_500);
    let mut e = PacketStream::new();
    e.write_u32(2);
    e.write_u8(0).write_bc(0);
    e.write_u32(0).write_u8(1).write_u16(1);
    e.write_pisc(&[10_000, 500, 0, 1]);
    e.write_pisc(&[500, 3, 2, 77]);
    assert_eq!(s.as_bytes(), e.as_bytes());
}
