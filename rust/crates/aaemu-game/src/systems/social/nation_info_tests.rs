//! Nation info window, member counters and nation list (3.5 packets).

use aaemu_commons::PacketStream;

use super::nation::{self, Nation, NationMemberLimit};
use super::packets::nation::MAX_NATION_LIST_ENTRIES;
use crate::data::character_templates::CharacterTemplate;
use crate::data::world_data::SystemFaction;
use crate::data::GameData;
use crate::opcodes::{cs, sc};
use crate::server::GameServer;
use crate::systems::housing::dominion::{DominionState, TowerIdentity};
use crate::systems::social::expedition::{self, Expedition};
use crate::test_support::{spawn_player, test_character, test_server_with, TestClient};

const NATION: u32 = 9_000;
const EXPEDITION: u32 = 1_000;
const ZONE: u32 = 25;
const ONLY_NATION_OWNER: i16 = 748;

fn data() -> GameData {
    let mut data = GameData::empty();
    for (id, mother) in [(101, 0), (148, 0), (149, 0)] {
        data.factions.add(SystemFaction {
            id,
            mother_id: mother,
            name: format!("Faction{id}"),
            ..SystemFaction::default()
        });
    }
    data.characters.templates.insert(
        16 + 1,
        CharacterTemplate {
            race: 1,
            gender: 1,
            faction_id: 101,
            ..CharacterTemplate::default()
        },
    );
    data.systems.social.nation_data.member_limits = vec![
        NationMemberLimit {
            id: 1,
            dominion_count: 0,
            member_count: 100,
        },
        NationMemberLimit {
            id: 2,
            dominion_count: 1,
            member_count: 70_000,
        },
        NationMemberLimit {
            id: 3,
            dominion_count: 2,
            member_count: 150,
        },
    ];
    data
}

struct Fixture {
    server: GameServer,
    king_client: TestClient,
    subject_client: TestClient,
}

impl Fixture {
    fn new() -> Self {
        let server = test_server_with(data());
        crate::systems::social::install_hooks(&server);
        let mut king_client = TestClient::new(&server, 1, 1001);
        let king = spawn_player(
            &server,
            &king_client,
            test_character(1, "King", 100.0, 100.0),
            0x100,
        );
        let mut subject_client = TestClient::new(&server, 2, 1002);
        let subject = spawn_player(
            &server,
            &subject_client,
            test_character(2, "Subject", 101.0, 100.0),
            0x101,
        );
        server.names.add_character(1, "King", 1001);
        server.names.add_character(2, "Subject", 1002);
        server.systems.social.nations.add(Nation {
            id: NATION,
            expedition_id: EXPEDITION,
            owner_character_id: 1,
            owner_name: "King".into(),
            name: "Kingdom".into(),
            title: String::new(),
            content: String::new(),
            created_at: 1,
            allow_change_name: 0,
            relations: Vec::new(),
            offline_members: Vec::new(),
        });
        let faction = SystemFaction {
            id: EXPEDITION,
            mother_id: NATION,
            name: "Guild".into(),
            owner_id: 1,
            owner_name: "King".into(),
            ..SystemFaction::default()
        };
        server.expeditions.add(Expedition {
            faction,
            members: vec![
                expedition::member_from_character(&server, EXPEDITION, &king, true),
                expedition::member_from_character(&server, EXPEDITION, &subject, false),
            ],
            policies: Vec::new(),
            removed_members: Vec::new(),
            is_disbanded: false,
            level: 1,
            total_exp: 0,
            daily_exp: 0,
            daily_exp_date: 0,
        });
        let mut state = DominionState::unowned(
            ZONE,
            TowerIdentity {
                house_id: 500,
                instance_id: 0,
                guard_tower_setting_id: 6,
            },
        );
        state.owner_expedition_id = EXPEDITION;
        state.ownership_generation = 1;
        state.reign_start_at = 1_000;
        server
            .systems
            .housing
            .dominions
            .restore(vec![state])
            .expect("dominion fixture");
        king.data().unit.faction_id = NATION;
        king.data().unit.expedition_id = EXPEDITION;
        subject.data().unit.faction_id = NATION;
        subject.data().unit.expedition_id = EXPEDITION;
        king_client.conn.active_char = Some(king.clone());
        subject_client.conn.active_char = Some(subject.clone());
        king_client.drain_untagged();
        subject_client.drain_untagged();
        Self {
            server,
            king_client,
            subject_client,
        }
    }

    async fn send_as(
        server: &GameServer,
        client: &mut TestClient,
        opcode: u16,
        body: PacketStream,
    ) {
        server
            .handle_plain_35(&mut client.conn, opcode, body.as_bytes())
            .await
            .expect("handler");
    }
}

fn frames_of(frames: &[(u16, Vec<u8>)], opcode: u16) -> Vec<Vec<u8>> {
    frames
        .iter()
        .filter(|(op, _)| *op == opcode)
        .map(|(_, body)| body.clone())
        .collect()
}

fn error_of(frames: &[(u16, Vec<u8>)], opcode: u16) -> Option<i16> {
    frames_of(frames, opcode)
        .first()
        .map(|body| i16::from_le_bytes([body[0], body[1]]))
}

fn info_set_body(title: &str, content: &str) -> PacketStream {
    let mut s = PacketStream::new();
    s.write_str(title).write_str(content);
    s
}

#[tokio::test]
async fn king_updates_info_get_and_every_client_sees_the_broadcast() {
    let mut f = Fixture::new();
    Fixture::send_as(
        &f.server,
        &mut f.king_client,
        cs::CSSendNationInfoSetPacket,
        info_set_body("Headline", "Body"),
    )
    .await;

    let nation = f.server.systems.social.nations.get(NATION).unwrap();
    assert_eq!(
        (nation.title.as_str(), nation.content.as_str()),
        ("Headline", "Body")
    );

    let mut expected = Vec::new();
    expected.extend_from_slice(&[8, 0]);
    expected.extend_from_slice(b"Headline");
    expected.extend_from_slice(&[4, 0]);
    expected.extend_from_slice(b"Body");
    for client in [&mut f.king_client, &mut f.subject_client] {
        let frames = client.drain_untagged();
        let set = frames_of(&frames, sc::SCNationInfoSetPacket);
        assert_eq!(set, vec![expected.clone()]);
    }

    // The info window request returns type, title, content, relation=false.
    Fixture::send_as(
        &f.server,
        &mut f.king_client,
        cs::CSSendNationInfoGetPacket,
        {
            let mut s = PacketStream::new();
            s.write_u32(NATION);
            s
        },
    )
    .await;
    let frames = f.king_client.drain_untagged();
    let got = frames_of(&frames, sc::SCNationInfoGetPacket);
    assert_eq!(got.len(), 1);
    let mut expected = Vec::new();
    expected.extend_from_slice(&NATION.to_le_bytes());
    expected.extend_from_slice(&[8, 0]);
    expected.extend_from_slice(b"Headline");
    expected.extend_from_slice(&[4, 0]);
    expected.extend_from_slice(b"Body");
    expected.push(0);
    assert_eq!(got[0], expected);

    // An unknown nation id gets no answer.
    Fixture::send_as(
        &f.server,
        &mut f.king_client,
        cs::CSSendNationInfoGetPacket,
        {
            let mut s = PacketStream::new();
            s.write_u32(NATION + 1);
            s
        },
    )
    .await;
    assert!(f.king_client.drain_untagged().is_empty());
}

#[tokio::test]
async fn non_owner_oversized_and_truncated_info_updates_are_refused() {
    let mut f = Fixture::new();
    // The non-owner gets OnlyNationOwner and nothing is broadcast or changed.
    for client in [&mut f.king_client, &mut f.subject_client] {
        client.drain_untagged();
    }
    Fixture::send_as(
        &f.server,
        &mut f.subject_client,
        cs::CSSendNationInfoSetPacket,
        info_set_body("Bad", "Bad"),
    )
    .await;
    let frames = f.subject_client.drain_untagged();
    assert_eq!(
        error_of(&frames, sc::SCErrorMsgPacket),
        Some(ONLY_NATION_OWNER)
    );
    assert!(frames_of(&frames, sc::SCNationInfoSetPacket).is_empty());
    assert!(f.king_client.drain_untagged().is_empty());
    let nation = f.server.systems.social.nations.get(NATION).unwrap();
    assert!(nation.title.is_empty() && nation.content.is_empty());

    // Over 1024 UTF-16 code units (C# string.Length) is refused with the same error.
    let long = "a".repeat(1025);
    Fixture::send_as(
        &f.server,
        &mut f.king_client,
        cs::CSSendNationInfoSetPacket,
        info_set_body(&long, "ok"),
    )
    .await;
    let frames = f.king_client.drain_untagged();
    assert_eq!(
        error_of(&frames, sc::SCErrorMsgPacket),
        Some(ONLY_NATION_OWNER)
    );
    assert!(frames_of(&frames, sc::SCNationInfoSetPacket).is_empty());
    assert!(f
        .server
        .systems
        .social
        .nations
        .get(NATION)
        .unwrap()
        .title
        .is_empty());

    // A truncated body fails in the packet reader and changes nothing.
    let result = f
        .server
        .handle_plain_35(
            &mut f.king_client.conn,
            cs::CSSendNationInfoSetPacket,
            &[9, 0, b'A'],
        )
        .await;
    assert!(result.is_err());
    assert!(f.king_client.drain_untagged().is_empty());
    assert!(f
        .server
        .systems
        .social
        .nations
        .get(NATION)
        .unwrap()
        .title
        .is_empty());
}

#[tokio::test]
async fn member_count_list_uses_expedition_size_dominions_and_clamps_u16() {
    let mut f = Fixture::new();
    Fixture::send_as(
        &f.server,
        &mut f.king_client,
        cs::CSSendNationMemberCountListPacket,
        PacketStream::new(),
    )
    .await;
    let frames = f.king_client.drain_untagged();
    let bodies = frames_of(&frames, sc::SCNationMemberCountListPacket);
    assert_eq!(bodies.len(), 1);
    // One nation, id 9000, 2 members; the 1-dominion row says 70000 -> clamped to 65535.
    assert_eq!(
        bodies[0],
        vec![1, 0, 0, 0, 0x28, 0x23, 0, 0, 2, 0, 0xFF, 0xFF]
    );
}

#[tokio::test]
async fn nation_list_returns_the_faction_title_and_content_and_caps_at_20() {
    let mut f = Fixture::new();
    assert_eq!(
        f.server
            .systems
            .social
            .nations
            .set_info(NATION, 0, 1, "T", "C"),
        Some(NATION)
    );
    assert_eq!(
        f.server.systems.social.nations.get(NATION).unwrap().title,
        "T"
    );
    Fixture::send_as(
        &f.server,
        &mut f.king_client,
        cs::CSNationGetNationNamePacket,
        PacketStream::new(),
    )
    .await;
    let frames = f.king_client.drain_untagged();
    let bodies = frames_of(&frames, sc::SCNationListPacket);
    assert_eq!(bodies.len(), 1);
    let mut s = PacketStream::from_bytes(bodies[0].clone());
    assert_eq!(s.read_u8().unwrap(), 1);
    assert_eq!(s.read_u32().unwrap(), NATION);
    assert_eq!(s.read_u32().unwrap(), 0); // motherId
    assert_eq!(s.read_string().unwrap(), "Kingdom");
    assert_eq!(s.read_u32().unwrap(), 1);
    assert_eq!(s.read_string().unwrap(), "King");
    assert_eq!(s.read_i8().unwrap(), 0);
    assert_eq!(s.read_u8().unwrap(), 1);
    assert_eq!(s.read_i64().unwrap(), 1);
    assert!(!s.read_bool().unwrap()); // aggroLink
    assert!(s.read_bool().unwrap()); // diplomacyTarget
    assert_eq!(s.read_u8().unwrap(), 0);
    assert_eq!(s.read_i64().unwrap(), 0); // renameTime
    assert_eq!(s.read_string().unwrap(), "T");
    assert_eq!(s.read_string().unwrap(), "C");
    assert!(s.remaining() == 0);

    // Adding 21 more nations still caps the packet at 20 entries.
    for i in 1..=21u32 {
        f.server.systems.social.nations.add(Nation {
            id: NATION + i,
            expedition_id: 0,
            owner_character_id: 0,
            owner_name: String::new(),
            name: format!("N{i}"),
            title: String::new(),
            content: String::new(),
            created_at: 0,
            allow_change_name: 0,
            relations: Vec::new(),
            offline_members: Vec::new(),
        });
    }
    Fixture::send_as(
        &f.server,
        &mut f.king_client,
        cs::CSNationGetNationNamePacket,
        PacketStream::new(),
    )
    .await;
    let frames = f.king_client.drain_untagged();
    let bodies = frames_of(&frames, sc::SCNationListPacket);
    assert_eq!(bodies[0][0], MAX_NATION_LIST_ENTRIES as u8);
}

#[tokio::test]
async fn nation_info_lookup_and_max_members_rules() {
    let f = Fixture::new();
    let nations = &f.server.systems.social.nations;
    // Faction id first, founding expedition as the fallback.
    assert_eq!(nations.for_character(NATION, 0).unwrap().id, NATION);
    assert_eq!(nations.for_character(101, EXPEDITION).unwrap().id, NATION);
    assert!(nations.for_character(101, 0).is_none());
    assert_eq!(
        nations.set_info(101, EXPEDITION, 1, "Fallback", "Body"),
        Some(NATION)
    );
    assert_eq!(nations.get(NATION).unwrap().title, "Fallback");
    assert_eq!(nations.set_info(101, EXPEDITION, 2, "No", "Body"), None);

    let limits = &f.server.game_data.systems.social.nation_data;
    assert_eq!(limits.max_members_for_dominions(0), 100);
    assert_eq!(limits.max_members_for_dominions(1), 70_000);
    assert_eq!(limits.max_members_for_dominions(2), 150);
    // Above the highest row uses that row; between rows uses the highest row below.
    assert_eq!(limits.max_members_for_dominions(3), 150);
    assert_eq!(limits.max_members_for_dominions(-1), 100);
    // No rows -> 0.
    let empty = nation::NationGameData::default();
    assert_eq!(empty.max_members_for_dominions(3), 0);
    // Unsorted rows still follow the authored ordering rule.
    let unsorted = nation::NationGameData {
        member_limits: vec![
            NationMemberLimit {
                id: 2,
                dominion_count: 5,
                member_count: 300,
            },
            NationMemberLimit {
                id: 1,
                dominion_count: 0,
                member_count: 50,
            },
        ],
    };
    assert_eq!(unsorted.max_members_for_dominions(0), 50);
    assert_eq!(unsorted.max_members_for_dominions(4), 50);
    assert_eq!(unsorted.max_members_for_dominions(5), 300);
    assert_eq!(unsorted.max_members_for_dominions(9), 300);
}
