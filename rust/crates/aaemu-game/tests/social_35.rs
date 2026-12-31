//! Byte-exact 3.5 social packets: `SCJoinedChatChannel`, `SCLeavedChatChannel`,
//! `SCFactionRelationList`, `SCExpeditionRolePolicyList`, `SCConflictZoneState`
//! (x2game serializers `sub_3C41B330`, `sub_3C41B630`, `sub_3C4160E0`, `sub_3C415530`,
//! `sub_3C412340` and C# 3.5 `Write`).

use aaemu_commons::PacketStream;

use aaemu_game::data::world_data::FactionRelation;
use aaemu_game::managers::expedition::ExpeditionRolePolicy;
use aaemu_game::net::packet::encode;
use aaemu_game::opcodes::sc;
use aaemu_game::packets::world::{
    SCConflictZoneStatePacket, SCExpeditionMemberListPacket, SCExpeditionRolePolicyListPacket,
    SCFactionListEmptyPacket, SCFactionRelationListEmptyPacket, SCFactionRelationListPacket,
    SCJoinedChatChannelPacket, SCLeavedChatChannelPacket,
};

fn body(packet: &dyn aaemu_game::net::packet::ServerPacket) -> (Vec<u8>, Vec<u8>) {
    let frame = encode(packet);
    assert_eq!(&frame[..2], &[0xDD, 5], "3.5 G2C frame is level 5");
    let opcode = u16::from_le_bytes([frame[2], frame[3]]);
    (opcode.to_le_bytes().to_vec(), frame[4..].to_vec())
}

#[test]
fn joined_and_leaved_chat_channel_35_bytes() {
    let joined = SCJoinedChatChannelPacket {
        chat_type: 2,
        sub_type: 0x0102,
        faction_id: 0x1122_3344,
    };
    // C# 3.5 packs `(long)(short)type | ((long)subType << 16) | ((long)(uint)factionId << 32)`
    // into one s64 (`chat`), then the (empty) channel name string.
    let mut want = PacketStream::new();
    want.write_i64(0x1122_3344_0102_0002).write_str("");
    assert_eq!(
        body(&joined),
        (
            sc::SCJoinedChatChannelPacket.to_le_bytes().to_vec(),
            want.into_bytes()
        )
    );

    // The client's `SCLeavedChatChannelPacket` serializer reads the same 8-byte packed `chat`
    // (C# writes the three fields separately; little-endian bytes are identical).
    let leaved = SCLeavedChatChannelPacket {
        chat_type: 2,
        sub_type: 0x0102,
        faction_id: 0x1122_3344,
    };
    let mut want = PacketStream::new();
    want.write_i64(0x1122_3344_0102_0002);
    assert_eq!(
        body(&leaved),
        (
            sc::SCLeavedChatChannelPacket.to_le_bytes().to_vec(),
            want.into_bytes()
        )
    );
    assert_eq!(body(&leaved).1.len(), 8);
    assert_eq!(body(&joined).1[..8], body(&leaved).1[..]);
}

#[test]
fn faction_relation_list_35_bytes() {
    let relations = vec![
        FactionRelation {
            id: 101,
            id2: 202,
            state: 3,
            exp_time: 0,
        },
        FactionRelation {
            id: 7,
            id2: 300,
            state: 0,
            exp_time: 0,
        },
    ];
    let mut want = PacketStream::new();
    want.write_bool(false) // uiRequest
        .write_bool(false) // relationRequest
        .write_bool(false) // relationVotePeriod
        .write_u8(2);
    for r in &relations {
        want.write_u32(r.id) // faction1Id
            .write_u32(r.id2) // faction2Id
            .write_u8(r.state)
            .write_u8(0) // nState
            .write_i64(0) // type(id)
            .write_i64(0) // updateTime (DateTime.MinValue)
            .write_i64(0) // changeTime
            .write_u32(r.id) // type (faction1Id again)
            .write_str("") // updaterName
            .write_i32(0) // updaterItemCount
            .write_str("") // memo
            .write_bool(false); // votePossible
    }
    let packet = SCFactionRelationListPacket { relations };
    assert_eq!(
        body(&packet),
        (
            sc::SCFactionRelationListPacket.to_le_bytes().to_vec(),
            want.into_bytes()
        )
    );

    // Empty list: three false flags + zero count on level 5 (the manual empty packet now
    // uses the same encrypted level as the populated one).
    assert_eq!(
        body(&SCFactionRelationListEmptyPacket),
        (
            sc::SCFactionRelationListPacket.to_le_bytes().to_vec(),
            vec![0, 0, 0, 0]
        )
    );
    // `SCSystemFactionListPacket` empty list is level 5 too.
    assert_eq!(
        body(&SCFactionListEmptyPacket),
        (sc::SCFactionListPacket.to_le_bytes().to_vec(), vec![0])
    );
}

#[test]
fn expedition_role_policy_list_35_bytes() {
    let policy = ExpeditionRolePolicy {
        expedition_id: 0x5566_7788,
        role: 4,
        name: "Captain".into(),
        dominion_declare: true,
        invite: false,
        expel: true,
        promote: false,
        dismiss: true,
        chat: false,
        manager_chat: true,
        siege_master: false,
        join_siege: true,
    };
    let packet = SCExpeditionRolePolicyListPacket {
        policies: vec![policy.clone()],
    };
    let mut want = PacketStream::new();
    want.write_u8(1)
        .write_u32(policy.expedition_id)
        .write_u8(policy.role)
        .write_str(&policy.name)
        .write_bool(policy.dominion_declare)
        .write_bool(policy.invite)
        .write_bool(policy.expel)
        .write_bool(policy.promote)
        .write_bool(policy.dismiss)
        .write_bool(policy.chat)
        .write_bool(policy.manager_chat)
        .write_bool(policy.siege_master)
        .write_bool(policy.join_siege);
    // `sub_3C48A160`: u32, u8 role, string, 9 single-byte flags; count u8 before the rows.
    assert_eq!(want.len(), 1 + 4 + 1 + (2 + 7) + 9);
    assert_eq!(
        body(&packet),
        (
            sc::SCExpeditionRolePolicyListPacket.to_le_bytes().to_vec(),
            want.into_bytes()
        )
    );

    assert_eq!(
        body(&SCExpeditionRolePolicyListPacket { policies: vec![] }),
        (
            sc::SCExpeditionRolePolicyListPacket.to_le_bytes().to_vec(),
            vec![0]
        )
    );
}

#[test]
fn expedition_member_list_35_bytes() {
    use aaemu_game::managers::expedition::ExpeditionMember;
    use aaemu_game::models::transform::convert_long;
    let member = ExpeditionMember {
        expedition_id: 77,
        character_id: 0x1122_3344,
        in_party: true,
        is_online: true,
        last_world_leave_time: 1_700_000_000,
        name: "Cap".into(),
        level: 55,
        heir_level: 7,
        zone_id: 3,
        id3: 4,
        abilities: [1, 2, 3],
        role: 255,
        position: (100.5, -20.25, 30.5),
        memo: "hi".into(),
        transfer_requested_time: 1_700_000_100,
        nation_join_time: 1_700_000_200,
        contribution_point: 12345,
        gear_score: 678,
    };
    let packet = SCExpeditionMemberListPacket {
        id: 77,
        members: vec![member.clone()],
    };
    // C# 3.5 `SCExpeditionMemberListPacket`: u8 count, u32 expedition id, then each member
    // (`ExpeditionMember.Write`, including heirLevel/nationJoinTime/contribution/gearScore).
    let mut want = PacketStream::new();
    want.write_u8(1).write_u32(77);
    want.write_u32(member.expedition_id)
        .write_u32(member.character_id)
        .write_bool(member.in_party)
        .write_bool(member.is_online)
        .write_i64(member.last_world_leave_time)
        .write_str(&member.name)
        .write_u8(member.level)
        .write_u8(member.heir_level)
        .write_u32(member.zone_id)
        .write_u32(member.id3)
        .write_raw(&member.abilities)
        .write_u8(member.role)
        .write_i64(convert_long(member.position.0))
        .write_i64(convert_long(member.position.1))
        .write_f32(member.position.2)
        .write_str(&member.memo)
        .write_i64(member.transfer_requested_time)
        .write_i64(member.nation_join_time)
        .write_i32(member.contribution_point)
        .write_i32(member.gear_score);
    assert_eq!(
        body(&packet),
        (
            sc::SCExpeditionMemberListPacket.to_le_bytes().to_vec(),
            want.into_bytes()
        )
    );
    assert_eq!(
        body(&SCExpeditionMemberListPacket {
            id: 5,
            members: vec![]
        }),
        (
            sc::SCExpeditionMemberListPacket.to_le_bytes().to_vec(),
            vec![0, 5, 0, 0, 0]
        )
    );
}

#[test]
fn skill_active_type_and_arena_visit_packets_35_bytes() {
    use aaemu_game::packets::world::{
        SCDailyResetInstanceVisitsPacket, SCInstanceVisitCountsPacket, SCListSkillActiveTypePacket,
        SCSkillActiveTypeChangedPacket, VisitCountItem,
    };
    let active = SCListSkillActiveTypePacket {
        entries: vec![(0x1122_3344, 2), (7, 1)],
    };
    let mut want = PacketStream::new();
    want.write_u32(2)
        .write_u32(0x1122_3344)
        .write_u8(2)
        .write_u32(7)
        .write_u8(1);
    assert_eq!(
        body(&active),
        (
            sc::SCListSkillActiveTypsPacket.to_le_bytes().to_vec(),
            want.into_bytes()
        )
    );
    // Limit: the client packet carries at most 100 entries.
    let oversized = SCListSkillActiveTypePacket {
        entries: (0..120).map(|i| (i, 1)).collect(),
    };
    assert_eq!(
        u32::from_le_bytes(body(&oversized).1[..4].try_into().unwrap()),
        100
    );

    let update = SCSkillActiveTypeChangedPacket {
        skill_id: 0x0102_0304,
        active_type: 3,
    };
    assert_eq!(
        body(&update),
        (
            sc::SCSkillActiveTypeChangedPacket.to_le_bytes().to_vec(),
            vec![4, 3, 2, 1, 3]
        )
    );

    let visits = SCInstanceVisitCountsPacket {
        items: vec![
            VisitCountItem {
                zone_id: 12,
                data: 0x1122_3344,
                count: 3,
            },
            VisitCountItem {
                zone_id: -1,
                data: 0,
                count: 0,
            },
        ],
    };
    let mut want = PacketStream::new();
    want.write_i32(2)
        .write_i32(12)
        .write_u32(0x1122_3344)
        .write_i32(3)
        .write_i32(-1)
        .write_u32(0)
        .write_i32(0);
    assert_eq!(
        body(&visits),
        (
            sc::SCInstanceVisitCountsPacket.to_le_bytes().to_vec(),
            want.into_bytes()
        )
    );
    assert_eq!(
        body(&SCInstanceVisitCountsPacket { items: vec![] }),
        (
            sc::SCInstanceVisitCountsPacket.to_le_bytes().to_vec(),
            vec![0, 0, 0, 0]
        )
    );
    assert_eq!(
        body(&SCDailyResetInstanceVisitsPacket),
        (sc::SCDailyResetPacket.to_le_bytes().to_vec(), vec![3])
    );
}

#[test]
fn add_house_packet_and_write_add_house_35_bytes() {
    use aaemu_game::models::house::{housing_permission, House};
    use aaemu_game::models::transform::convert_long;
    use aaemu_game::models::unit::UnitBase;
    use aaemu_game::models::unit_model::UnitCustomModelParams;
    use aaemu_game::packets::world::SCAddHousePacket;

    let mut h = House::new(1, 300);
    h.unit = UnitBase {
        template_id: 300,
        tl_id: 4,
        owner_id: 7,
        name: "Home".into(),
        model_id: 99,
        model_params: UnitCustomModelParams::default(),
        ..UnitBase::default()
    };
    h.account_id = 5;
    h.permission = housing_permission::PUBLIC;
    h.unit
        .transform
        .set_position(10.5, 20.25, 30.0, 0.0, 0.0, 0.0);
    let pos = h.unit.transform.local();
    let mut body_bytes = PacketStream::new();
    h.write_add_house(0x010203, &pos, "Owner", &mut body_bytes);
    let mut want = PacketStream::new();
    want.write_u16(4)
        .write_u32(300)
        .write_bc(0x010203)
        .write_u32(5)
        .write_str("Owner")
        .write_i64(convert_long(10.5))
        .write_i64(convert_long(20.25))
        .write_f32(30.0)
        .write_u32(7)
        .write_u8(housing_permission::PUBLIC)
        .write_str("Home");
    assert_eq!(body_bytes.as_bytes(), want.as_bytes());

    // SCAddHousePacket: u8 count, WriteAddHouse rows; at most 20 per packet.
    let packet = SCAddHousePacket {
        houses: (0..21).map(|i| vec![i as u8]).collect(),
    };
    let got = body(&packet).1;
    assert_eq!(got[0], 20);
    assert_eq!(&got[1..], &(0..20u8).collect::<Vec<_>>()[..]);
    assert_eq!(body(&SCAddHousePacket { houses: vec![] }).1, vec![0]);
}

#[test]
fn ability_set_usable_slot_count_updated_35_bytes() {
    use aaemu_game::packets::world::SCAbilitySetSlotCountUpdatedPacket;
    assert_eq!(
        body(&SCAbilitySetSlotCountUpdatedPacket {
            usable_slot_count: 1
        }),
        (
            sc::SCAbilitySetSlotCountUpdatedPacket
                .to_le_bytes()
                .to_vec(),
            vec![1]
        )
    );
    assert_eq!(
        body(&SCAbilitySetSlotCountUpdatedPacket {
            usable_slot_count: 255
        })
        .1,
        vec![255]
    );
}

#[test]
fn portal_wire_writes_is_favorite_after_zrot_35() {
    use aaemu_commons::Marshal;
    use aaemu_game::packets::world::PortalWire;
    let p = PortalWire {
        id: 4097,
        name: "Nuia".into(),
        zone_id: 129,
        off_x: 1.5,
        off_y: -2.5,
        z: 30.0,
        z_rot: 45.0,
        is_favorite: true,
    };
    let mut s = PacketStream::new();
    p.write(&mut s);
    let mut want = PacketStream::new();
    want.write_u32(4097)
        .write_str("Nuia")
        .write_u32(129)
        .write_f32(1.5)
        .write_f32(-2.5)
        .write_f32(30.0)
        .write_f32(45.0)
        .write_bool(true);
    assert_eq!(s.as_bytes(), want.as_bytes());
    let mut off = p;
    off.is_favorite = false;
    let mut s = PacketStream::new();
    off.write(&mut s);
    assert_eq!(*s.as_bytes().last().unwrap(), 0);
}

#[test]
fn spawn_and_notify_packets_35_bytes() {
    use aaemu_game::packets::world::{
        HeirSkillEntry, SCAbilitySetAllInfoPacket, SCBlessUthstinApplyStatsPacket,
        SCDelayedTaskOnInGameNotifyPacket, SCHeirSkillListPacket, SCQuestNotifierInitPacket,
    };
    // `SCHeirSkillListPacket`: u32 count (0 for a character with no heir selections).
    assert_eq!(
        body(&SCHeirSkillListPacket::default()),
        (
            sc::SCHeirSkillListPacket.to_le_bytes().to_vec(),
            vec![0, 0, 0, 0]
        )
    );
    let entry = HeirSkillEntry {
        group_id: 0x0102,
        origin_id: 0x0304,
        successor_id: 0x0506,
        skill_level: 0x1122_3344,
        ability: 7,
        high_ability: 8,
        is_active: true,
    };
    let mut want = PacketStream::new();
    want.write_u32(1)
        .write_u16(0x0102)
        .write_u16(0x0304)
        .write_u16(0x0506)
        .write_u32(0x1122_3344)
        .write_u8(7)
        .write_u8(8)
        .write_bool(true);
    assert_eq!(
        body(&SCHeirSkillListPacket {
            entries: vec![entry]
        }),
        (
            sc::SCHeirSkillListPacket.to_le_bytes().to_vec(),
            want.into_bytes()
        )
    );

    // `SCAbilitySetAllInfoPacket`: freeActivation u8, then 3 × (i32 0, 6×u8 0, i32 0) = 43 bytes.
    let ability_sets = body(&SCAbilitySetAllInfoPacket {
        free_activation_count: 0,
        sets: Vec::new(),
    });
    assert_eq!(
        ability_sets,
        (
            sc::SCAbilitySetAllInfoPacket.to_le_bytes().to_vec(),
            vec![0u8; 1 + 3 * (4 + 6 + 4)]
        )
    );

    // `SCBlessUthstinApplyStatsPacket`: bc objId, bool result, 5×i32 stats, special, normal, login.
    let bless = SCBlessUthstinApplyStatsPacket {
        obj_id: 0x010203,
        result: true,
        stats: [1, 2, 3, 4, 5],
        normal_apply_count: 11,
        special_apply_count: 22,
        login: true,
    };
    let mut want = PacketStream::new();
    want.write_bc(0x010203)
        .write_bool(true)
        .write_i32(1)
        .write_i32(2)
        .write_i32(3)
        .write_i32(4)
        .write_i32(5)
        .write_i32(22) // special before normal on the wire
        .write_i32(11)
        .write_bool(true);
    assert_eq!(
        body(&bless),
        (
            sc::SCBlessUthstinApplyStatsPacket.to_le_bytes().to_vec(),
            want.into_bytes()
        )
    );

    assert_eq!(
        body(&SCQuestNotifierInitPacket { init: true }),
        (
            sc::SCQuestNotifierInitPacket.to_le_bytes().to_vec(),
            vec![1]
        )
    );
    assert_eq!(
        body(&SCDelayedTaskOnInGameNotifyPacket),
        (
            sc::SCDelayedTaskOnInGameNotifyPacket.to_le_bytes().to_vec(),
            vec![]
        )
    );
}

#[test]
fn conflict_zone_state_35_bytes() {
    let packet = SCConflictZoneStatePacket {
        zone_group_id: 0x1234,
        state: 2,
        end_time: 1_700_000_000,
    };
    // `sub_3C412340`: u16 zone group, u8 state, i64 Unix end time.
    let mut want = PacketStream::new();
    want.write_u16(0x1234).write_u8(2).write_i64(1_700_000_000);
    assert_eq!(want.len(), 11);
    assert_eq!(
        body(&packet),
        (
            sc::SCConflictZoneStatePacket.to_le_bytes().to_vec(),
            want.into_bytes()
        )
    );
    // Negative / max values keep the same width (state is one byte, time is signed 64-bit).
    let edge = SCConflictZoneStatePacket {
        zone_group_id: 0xFFFF,
        state: 0xFF,
        end_time: i64::MAX,
    };
    let mut want = PacketStream::new();
    want.write_u16(0xFFFF).write_u8(0xFF).write_i64(i64::MAX);
    assert_eq!(body(&edge).1, want.into_bytes());
}
