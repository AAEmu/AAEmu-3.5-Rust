//! 3.5 protocol helpers: handshake C2G parsers and registration levels.

use aaemu_commons::PacketStream;
use aaemu_game::net::packet::{LEVEL_ENCRYPTED, LEVEL_PLAIN};
use aaemu_game::net::registry::ClientPacket;
use aaemu_game::opcodes::cs;
use aaemu_game::packets::c2g::{
    CSHgResponse05Packet, CSHgResponsePacket, CSResturnAddrs05Packet, CSResturnAddrsPacket,
};

#[test]
fn resturn_addrs_parses_three_u32_and_rejects_truncated() {
    let mut s = PacketStream::new();
    s.write_u32(0x1111_2222)
        .write_u32(0x3333_4444)
        .write_u32(0x5555_6666);
    let p = CSResturnAddrsPacket::read(&mut s).unwrap();
    assert_eq!(p.code_base, 0x1111_2222);
    assert_eq!(p.code_size, 0x3333_4444);
    assert_eq!(p.func, 0x5555_6666);
    assert!(CSResturnAddrs05Packet::read(&mut s).is_err());

    let mut short = PacketStream::from_bytes(vec![1, 0, 0, 0, 2]);
    assert!(CSResturnAddrsPacket::read(&mut short).is_err());
}

#[test]
fn hg_response_parses_byte_and_two_strings_and_rejects_truncated() {
    let mut s = PacketStream::new();
    s.write_u8(7).write_str("val").write_str("dir/one");
    let p = CSHgResponsePacket::read(&mut s).unwrap();
    assert_eq!(
        (p.unk, p.value.as_str(), p.dir.as_str()),
        (7, "val", "dir/one")
    );
    assert!(CSHgResponse05Packet::read(&mut s).is_err());

    // Truncated string length must be an error (no panic / no over-read).
    let mut short = PacketStream::from_bytes(vec![0, 5, 0, b'a']);
    assert!(CSHgResponsePacket::read(&mut short).is_err());
}

#[test]
fn cs_select_character_reads_id_gm_and_unknown_byte_35() {
    use aaemu_game::net::registry::ClientPacket;
    use aaemu_game::opcodes::cs;
    use aaemu_game::packets::c2g_world::CSSelectCharacterPacket;

    let reg = aaemu_game::packets::build_registry();
    assert_eq!(cs::CSSelectCharacterPacket, 0x03d);
    assert!(reg
        .get(LEVEL_ENCRYPTED, cs::CSSelectCharacterPacket)
        .is_some());
    assert!(reg.get(LEVEL_PLAIN, cs::CSSelectCharacterPacket).is_none());
    // C# 3.5 `CSSelectCharacterPacket.Read`: u32 characterId, bool gm, byte unk (6 bytes).
    let mut s = PacketStream::from_bytes(vec![0x44, 0x33, 0x22, 0x11, 1, 0xAB]);
    let p = CSSelectCharacterPacket::read(&mut s).unwrap();
    assert_eq!(
        p,
        CSSelectCharacterPacket {
            character_id: 0x1122_3344,
            gm: true,
            unk: 0xAB,
        }
    );
    // Truncated frames (any missing field) are rejected without reading past the buffer.
    for n in 0..6 {
        let mut short = PacketStream::from_bytes(vec![0u8; n]);
        assert!(
            CSSelectCharacterPacket::read(&mut short).is_err(),
            "len {n}"
        );
    }
}

#[test]
fn sc_response_ui_data_layout_and_real_35_ui_types() {
    use aaemu_commons::Marshal;
    use aaemu_game::packets::world::SCResponseUIDataPacket;
    use aaemu_game::systems::services::ui_data::{
        to_client_bytes, try_decode, WORLD_ENTRY_UI_DATA_TYPES,
    };

    // C# 3.5 `Character.SendWorldOptions`: UiBound(3), ChatTab(4), UiState(5).
    assert_eq!(WORLD_ENTRY_UI_DATA_TYPES, [3, 4, 5]);

    // x2game `SCResponseUIDataPacket::Write` (sub_3C4C5010 + XlNetInputSerialize read side):
    // u32 type, u16 uiDataType, u16 string length + UTF-8 bytes, i32 size (bytes + 1).
    let cases: [(u16, &str); 6] = [
        (1, r#"{"lang":"ru","quest":true}"#),              // GameOption
        (2, "move_forward=87;jump=32"),                    // KeyBinding
        (3, "<ui_bound>1024x768</ui_bound>"),              // UiBound
        (4, "<chat_tabs><tab name=\"All\"/></chat_tabs>"), // ChatTab
        (5, "<data>quest_notifier_list ( 330 )</data>"),   // UiState
        (5, ""),                                           // empty option still gets a frame
    ];
    for (ui_type, value) in cases {
        let bytes = to_client_bytes(ui_type, value);
        let p = SCResponseUIDataPacket {
            character_id: 0x1122_3344,
            ui_data_type: ui_type,
            ui_data: value.into(),
        };
        let mut body = PacketStream::new();
        p.write(&mut body);
        let mut want = PacketStream::new();
        want.write_u32(0x1122_3344)
            .write_u16(ui_type)
            .write_u16(bytes.len() as u16)
            .write_raw(&bytes)
            .write_i32(bytes.len() as i32 + 1);
        assert_eq!(body.as_bytes(), want.as_bytes(), "ui type {ui_type}");
        // The client's +440 reader copies `length` bytes and NUL-terminates its 0x1FFF buffer.
        assert!(bytes.len() < 0x1fff);
    }

    // 3.5 UI data saved by the client is UTF-8 text with trailing NUL padding stripped
    // (C# `TrimEnd('\0')`), and echoed back byte-for-byte.
    let utf8 = "настройки=значение\u{1f600}";
    let mut wire = utf8.as_bytes().to_vec();
    wire.extend_from_slice(&[0, 0, 0]);
    let stored = try_decode(5, &wire).expect("trailing NULs and UTF-8");
    assert_eq!(stored, utf8);
    assert_eq!(to_client_bytes(5, &stored), utf8.as_bytes());
    // A key-binding blob larger than one 16-bit length still fits (client cap 0x1FFF).
    let big = "k".repeat(4_708);
    assert_eq!(try_decode(2, big.as_bytes()).as_deref(), Some(big.as_str()));
}

#[test]
fn list_character_placeholder_0xfff_is_not_registered_35() {
    let reg = aaemu_game::packets::build_registry();
    let placeholder = aaemu_game::opcodes::cs::CSListCharacterPacket;
    assert_eq!(placeholder, 0xfff);
    // C# `GameNetwork.RegisterPacket` returns immediately for 0xFFF; the 3.5 client never
    // dispatches a `CSListCharacterPacket`. The list arrives from the key-exchange packets.
    assert!(
        !reg.iter()
            .any(|((_, opcode), reg)| opcode == placeholder && reg.name == "CSListCharacterPacket"),
        "CSListCharacterPacket (0xFFF) must not be registered"
    );
    assert_eq!(aaemu_game::opcodes::cs::CSAesXorKeyPacket, 0x094);
    assert!(reg.get(LEVEL_PLAIN, 0x094).is_some());
    assert!(reg
        .get(
            LEVEL_ENCRYPTED,
            aaemu_game::opcodes::cs::CSAesXorKey_05_Packet
        )
        .is_some());
    // The real client refresh packet is registered at level 5.
    assert!(reg
        .get(
            LEVEL_ENCRYPTED,
            aaemu_game::opcodes::cs::CSRefreshInCharacterListPacket
        )
        .is_some());

    type ListPacket = aaemu_game::packets::c2g::CSListCharacterPacket;
    let mut s = PacketStream::new();
    s.write_i32(3).write_bytes_sized(&[7, 8, 9]);
    let p = ListPacket::read(&mut s).unwrap();
    assert_eq!((p.size, p.data.as_slice()), (3, &[7u8, 8, 9][..]));
    // A truncated sized payload is rejected, not read past the buffer.
    let mut short = PacketStream::from_bytes(vec![0, 0, 0, 0, 5, 0, 1]);
    assert!(ListPacket::read(&mut short).is_err());
}

#[test]
fn item_socketing_skill_object_35_roundtrips_captured_wire() {
    use aaemu_game::systems::skills::types::{skill_object_type, SkillObject};

    // C# `SocketingSkillObjectTests`: 0x0B, bool AutoUseAaPoint=false, i32 Count=1, bool Continuous=false.
    let captured = [0x0B, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00];
    let mut s = PacketStream::from_bytes(captured.to_vec());
    let flag = s.read_u8().unwrap();
    assert_eq!(flag, skill_object_type::ITEM_SOCKETING_SUPPORT);
    let obj = SkillObject::read(flag, &mut s).unwrap();
    assert_eq!(
        obj,
        SkillObject::ItemSocketingSupport {
            auto_use_aa_point: false,
            count: 1,
            continuous: false,
        }
    );
    let mut out = PacketStream::new();
    obj.write(&mut out);
    assert_eq!(out.into_bytes(), captured);

    // Truncated field payloads are rejected (never read past the buffer).
    for n in 1..captured.len() {
        let mut short = PacketStream::from_bytes(captured[..n].to_vec());
        let flag = short.read_u8().unwrap();
        assert!(
            SkillObject::read(flag, &mut short).is_err(),
            "truncated skill object of {n} bytes"
        );
    }
}

#[test]
fn cs_item_changer_packet_is_level_five_and_decodes_doodad_and_option() {
    use aaemu_game::systems::npcs::doodad::packets::CSItemChangerPacket;

    let reg = aaemu_game::packets::build_registry();
    assert_eq!(cs::CSItemChangerPacket, 0x00f);
    assert!(reg.get(LEVEL_ENCRYPTED, cs::CSItemChangerPacket).is_some());
    let mut s = PacketStream::from_bytes(vec![0x0A, 0x02, 0x03, 0x01, 0x00, 0x00, 0x00]);
    let p = CSItemChangerPacket::read(&mut s).unwrap();
    assert_eq!(
        p,
        CSItemChangerPacket {
            doodad_obj_id: 0x03020A,
            selection_index: 1,
        }
    );
    assert_eq!(s.remaining(), 0);
    for n in 0..7 {
        let mut short = PacketStream::from_bytes(vec![0u8; n]);
        assert!(CSItemChangerPacket::read(&mut short).is_err(), "len {n}");
    }
}

#[test]
fn handshake_packets_are_registered_on_their_35_levels() {
    let reg = aaemu_game::packets::build_registry();
    assert!(reg.get(LEVEL_PLAIN, cs::X2EnterWorldPacket).is_some());
    assert!(reg.get(LEVEL_PLAIN, cs::CSAesXorKeyPacket).is_some());
    assert!(reg
        .get(LEVEL_ENCRYPTED, cs::CSAesXorKey_05_Packet)
        .is_some());
    assert!(reg.get(LEVEL_PLAIN, cs::CSResturnAddrsPacket).is_some());
    assert!(reg
        .get(LEVEL_ENCRYPTED, cs::CSResturnAddrs_05_Packet)
        .is_some());
    assert!(reg.get(LEVEL_PLAIN, cs::CSHgResponsePacket).is_some());
    assert!(reg
        .get(LEVEL_ENCRYPTED, cs::CSHgResponse_05_Packet)
        .is_some());
}

#[test]
fn item_evolving_skill_object_35_roundtrips_wire() {
    use aaemu_game::systems::skills::types::{skill_object_type, SkillObject};

    // C# `SynthesisSkillObjectTests`: captured 09 81A946C8E3AB0000 01BE35CCE3AB0000 FFFFFFFF 00.
    let captured = vec![
        0x09, 0x81, 0xA9, 0x46, 0xC8, 0xE3, 0xAB, 0x00, 0x00, 0x01, 0xBE, 0x35, 0xCC, 0xE3, 0xAB,
        0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x00,
    ];
    let obj = SkillObject::ItemEvolvingSupport {
        first_material_id: 188_994_806_000_001,
        second_material_id: 188_994_872_000_001,
        change_index: -1,
        auto_use_aa_point: false,
    };
    assert_eq!(skill_object_type::ITEM_EVOLVING_SUPPORT, 9);
    assert_eq!(obj.flag(), 9);
    let mut out = PacketStream::new();
    obj.write(&mut out);
    assert_eq!(out.into_bytes(), captured);

    let mut s = PacketStream::from_bytes(captured.clone());
    let flag = s.read_u8().unwrap();
    assert_eq!(SkillObject::read(flag, &mut s).unwrap(), obj);
    assert_eq!(s.remaining(), 0);
    for n in 1..captured.len() {
        let mut short = PacketStream::from_bytes(captured[..n].to_vec());
        let flag = short.read_u8().unwrap();
        assert!(
            SkillObject::read(flag, &mut short).is_err(),
            "truncated evolving skill object of {n} bytes"
        );
    }
}

#[test]
fn sc_item_evolving_packet_is_level_five_and_writes_35_layout() {
    use aaemu_commons::Marshal;
    use aaemu_game::net::packet::PacketDef;
    use aaemu_game::opcodes::sc;
    use aaemu_game::systems::economy::item_packets::{
        SCItemSmeltingResultPacket, SmeltingAttribute,
    };

    assert_eq!(sc::SCItemSmeltingResultPacket, 0x131);
    assert_eq!(SCItemSmeltingResultPacket::OPCODE, 0x131);
    assert_eq!(SCItemSmeltingResultPacket::LEVEL, LEVEL_ENCRYPTED);
    assert_eq!(LEVEL_ENCRYPTED, 5);
    assert_eq!(
        SCItemSmeltingResultPacket::NAME,
        "SCItemSmeltingResultPacket"
    );

    let no_attr = SmeltingAttribute {
        attr: 219,
        modifier_type: 0,
        value: 0,
    };
    // C# `ItemSynthesisGameDataTests.AddedAttributeMatchesCapturedResult` captured wire.
    let captured = SCItemSmeltingResultPacket {
        is_evolving: true,
        item_id: 73_789_630_000_001,
        item_type: 2,
        attr1: no_attr,
        attr2: no_attr,
        evolving_type: 0,
        change_attr: false,
        added: vec![SmeltingAttribute {
            attr: 64, // MagicResist
            modifier_type: 0,
            value: 65,
        }],
    };
    let mut body = PacketStream::new();
    captured.write(&mut body);
    let hex: String = body.as_bytes().iter().map(|b| format!("{b:02X}")).collect();
    assert_eq!(
        hex,
        "01812BAF7C1C43000002DB000000000000DB00000000000000000140000041000000"
    );

    // Two added attributes: two fixed NoAttribute (219) placeholders, then 7 bytes each.
    let packet = SCItemSmeltingResultPacket {
        is_evolving: true,
        item_id: 0x1122_3344_5566_7788,
        item_type: 5,
        attr1: no_attr,
        attr2: no_attr,
        evolving_type: 2,
        change_attr: false,
        added: vec![
            SmeltingAttribute {
                attr: 6,
                modifier_type: 0,
                value: 585,
            },
            SmeltingAttribute {
                attr: 8,
                modifier_type: 0,
                value: 408,
            },
        ],
    };
    let mut body = PacketStream::new();
    packet.write(&mut body);
    let mut want = PacketStream::new();
    want.write_bool(true)
        .write_u64(0x1122_3344_5566_7788)
        .write_u8(5);
    for _ in 0..2 {
        want.write_u16(219).write_u8(0).write_i32(0);
    }
    want.write_u8(2)
        .write_bool(false)
        .write_u8(2)
        .write_u16(6)
        .write_u8(0)
        .write_i32(585)
        .write_u16(8)
        .write_u8(0)
        .write_i32(408);
    assert_eq!(body.as_bytes(), want.as_bytes());
    assert_eq!(body.as_bytes().len(), 27 + 2 * 7);
}
