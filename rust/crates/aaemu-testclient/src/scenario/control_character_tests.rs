use super::control_character;
use crate::game::CharInfo;

/// 3.5 `SCCharacterListPacket` body with two characters, serialised by the game crate's
/// `Character.Write` (the same writer the C# 3.5 server uses).
fn two_character_body() -> Vec<u8> {
    use aaemu_commons::{Marshal, PacketStream};
    use aaemu_game::models::character::Character;
    use aaemu_game::models::unit_model::UnitCustomModelParams;
    use aaemu_game::packets::g2c::SCCharacterListPacket;
    let mut first = Character::new(10, 1, UnitCustomModelParams::default());
    first.unit.name = "First".into();
    let mut second = Character::new(42, 1, UnitCustomModelParams::default());
    second.unit.name = "Owner".into();
    let list = SCCharacterListPacket {
        last: true,
        characters: vec![first, second],
    };
    let mut out = PacketStream::new();
    list.write(&mut out);
    out.into_bytes()
}

#[test]
fn native_two_character_packet_selects_its_second_existing_id() {
    use crate::game::{GameState, Packet, LEVEL_GAME};
    use aaemu_game::opcodes::sc;
    let body = two_character_body();
    let mut state = GameState::default();
    state
        .observe(&Packet {
            level: LEVEL_GAME,
            opcode: sc::SCCharacterListPacket,
            body: body.clone(),
        })
        .unwrap();
    assert!(state.char_list_done);
    assert_eq!(
        state.characters.iter().map(|c| c.id).collect::<Vec<_>>(),
        [10, 42]
    );
    assert_eq!(
        control_character(&state.characters, "Owner", None).unwrap(),
        42
    );
    assert_eq!(
        control_character(&state.characters, "ignored", Some(42)).unwrap(),
        42
    );
    assert_eq!(state.characters[1].name, "Owner");
    let mut truncated = GameState::default();
    assert!(truncated
        .observe(&Packet {
            level: LEVEL_GAME,
            opcode: sc::SCCharacterListPacket,
            body: body[..body.len() - 1].to_vec()
        })
        .is_err());
    assert!(truncated.characters.is_empty());
    assert!(!truncated.char_list_done);
}

#[test]
fn enter_world_response_3_5_reads_token_and_port_without_a_gm_byte() {
    use crate::game::{GameState, Packet, LEVEL_GAME};
    use aaemu_commons::{Marshal, PacketStream};
    use aaemu_game::opcodes::sc;
    use aaemu_game::packets::g2c::X2EnterWorldResponsePacket;
    let response = X2EnterWorldResponsePacket {
        reason: 0,
        token: 0x1122_3344,
        port: 1250,
        world_time: 0x0102_0304_0506_0708,
        connection_id: 0,
    };
    let mut s = PacketStream::new();
    response.write(&mut s);
    let body = s.into_bytes();
    let mut state = GameState::default();
    state
        .observe(&Packet {
            level: LEVEL_GAME,
            opcode: sc::X2EnterWorldResponsePacket,
            body,
        })
        .unwrap();
    assert_eq!(state.token, 0x1122_3344);
    assert_eq!(state.stream_port, 1250);
}

#[test]
fn control_never_falls_back_to_first_or_creates_a_missing_character() {
    let characters = [
        CharInfo {
            id: 10,
            name: "Unrelated".into(),
            appearance: Default::default(),
        },
        CharInfo {
            id: 42,
            name: "Owner".into(),
            appearance: Default::default(),
        },
    ];
    assert_eq!(control_character(&characters, "owner", None).unwrap(), 42);
    assert!(control_character(&characters, "missing", None).is_err());
    assert!(control_character(&[], "Owner", None).is_err());
    assert_eq!(
        control_character(&characters, "renamed", Some(42)).unwrap(),
        42
    );
    assert!(control_character(&characters, "Owner", Some(43)).is_err());
    assert!(control_character(&characters, "Owner", Some(0)).is_err());
}
