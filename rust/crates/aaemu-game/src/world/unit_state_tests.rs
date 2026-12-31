//! 3.5 `SCCharacterStatePacket` / `SCUnitStatePacket` layout (moved from the 1.2 byte-exact
//! suite). The full byte-exact coverage is in `tests/unit_state_35.rs`.

use aaemu_commons::{Marshal, PacketStream};

use super::unit_state::*;
use crate::data::GameData;
use crate::models::character::Character;
use crate::models::npc::Npc;
use crate::models::unit::{BaseUnitType, UnitBase};
use crate::models::unit_model::{UnitCustomModelParams, UnitCustomModelType};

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

#[test]
fn character_state_header_and_guid_block() {
    let mut c = Character::new(0x1122_3344, 7, UnitCustomModelParams::default());
    c.unit.name = "Hero".into();
    c.unit.transform.instance_id = 0x0A0B0C0D;
    let p = character_state(&c, 0);
    assert_eq!(&p.body[0..4], &0x0A0B0C0Du32.to_le_bytes());
    assert_eq!(&p.body[4..6], &16u16.to_le_bytes());
    assert_eq!(&p.body[6..22], &c.guid);
    assert_eq!(&p.body[22..26], &0i32.to_le_bytes());
    let mut expected = PacketStream::new();
    c.write(&mut expected);
    assert_eq!(&p.body[26..26 + expected.len()], expected.as_bytes());
}

#[test]
fn npc_unit_state_suppresses_client_do_not_translate_name_tag() {
    let mut data = GameData::empty();
    data.systems.npcs.npc.untranslated_names.insert(16567);
    data.systems
        .npcs
        .npc
        .localized_names
        .insert(16567, String::new());

    let mut npc = Npc::new(16567);
    npc.unit = base("455719 DO NOT TRANSLATE", 16567);
    let p = npc_unit_state(0x010203, &mut npc, &data, "", 0);
    let mut s = PacketStream::from_bytes(p.body);
    assert_eq!(s.read_bc().unwrap(), 0x010203);
    // A single space overrides the client's DNT fallback without inventing a name.
    assert_eq!(s.read_string().unwrap(), " ");
    assert_eq!(s.read_u8().unwrap(), BaseUnitType::Npc as u8);
}

#[test]
fn npc_unit_state_35_writes_empty_name_and_skin_fallback() {
    let mut npc = Npc::new(1234);
    npc.unit = base("Wolf", 1234);
    let p = npc_unit_state(0x010203, &mut npc, &GameData::empty(), "", 0);
    assert_eq!(npc.unit.model_params.kind, UnitCustomModelType::SKIN);
    let mut s = PacketStream::from_bytes(p.body.clone());
    assert_eq!(s.read_bc().unwrap(), 0x010203);
    assert_eq!(s.read_string().unwrap(), "");
    assert_eq!(s.read_u8().unwrap(), BaseUnitType::Npc as u8);
    assert_eq!(s.read_bc().unwrap(), 0x010203);
    assert_eq!(s.read_u32().unwrap(), 1234);
    assert_eq!(s.read_u32().unwrap(), 0);
    assert_eq!(s.read_u8().unwrap(), 0);
    assert_eq!(s.read_string().unwrap(), "");
    let _ = s.read_position().unwrap();
    assert_eq!(s.read_f32().unwrap(), 1.5);
    assert_eq!(s.read_u8().unwrap(), 5);
    assert_eq!(s.read_u8().unwrap(), 0);
    assert_eq!(s.read_u8().unwrap(), 0);
    for _ in 0..4 {
        assert_eq!(s.read_i8().unwrap(), -1);
    }
    assert_eq!(s.read_u32().unwrap(), 77);
    assert_eq!(s.read_u32().unwrap(), 0); // validFlags
    assert_eq!(s.read_u8().unwrap(), 2); // ModelParams kind Skin
    for _ in 0..6 {
        assert_eq!(s.read_u32().unwrap(), 0); // hair block: 4 u32 + 2 f32
    }
    for _ in 0..4 {
        assert_eq!(s.read_u32().unwrap(), 0); // skin block: 3 u32 + 1 f32
    }
    assert_eq!(s.read_bc().unwrap(), 0);
    assert_eq!(s.read_i32().unwrap(), 10_000);
    assert_eq!(s.read_i32().unwrap(), 5_000);
}
