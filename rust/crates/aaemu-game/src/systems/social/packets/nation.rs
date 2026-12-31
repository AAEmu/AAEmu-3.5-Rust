//! Nation info / member counter / nation list packets (3.5):
//! `SCNationInfoGetPacket`, `SCNationInfoSetPacket`, `SCNationMemberCountListPacket`,
//! `SCNationListPacket` and their C->S requests.

use aaemu_commons::PacketStream;

use super::{active_char, cs_packet, sc_packet};
use crate::data::world_data::SystemFaction;
use crate::net::packet::LEVEL_ENCRYPTED;
use crate::net::registry::PacketRegistry;
use crate::opcodes::cs;
use crate::packets::world::write_system_faction;
use crate::systems::economy::error_message;
use crate::systems::social::nation;
use crate::systems::social::util::send_error;

/// `SCNationMemberCountListPacket.MaxEntries` (the client caps the list at 100 entries).
pub const MAX_MEMBER_COUNT_ENTRIES: usize = 100;
/// `SCNationListPacket.MaxEntries` (the client caps the list at 20 entries).
pub const MAX_NATION_LIST_ENTRIES: usize = 20;

/// One nation's member counters in [`SCNationMemberCountListPacket`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NationMemberCount {
    pub nation_type: u32,
    pub member_count: u16,
    pub max_member_count: u16,
}

/// One entry of [`SCNationListPacket`].
#[derive(Debug, Clone, PartialEq)]
pub struct NationListEntry {
    pub faction: SystemFaction,
    pub title: String,
    pub content: String,
}

/// One nation-member row (`sub_3C48B460`): `u32 id, string name, u8 level, u8 heirLevel,
/// u32 type2, u32 type3, u8 state`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NationMember {
    pub id: u32,
    pub name: String,
    pub level: u8,
    pub heir_level: u8,
    pub type2: u32,
    pub type3: u32,
    pub state: u8,
}
impl aaemu_commons::Marshal for NationMember {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.id)
            .write_str(&self.name)
            .write_u8(self.level)
            .write_u8(self.heir_level)
            .write_u32(self.type2)
            .write_u32(self.type3)
            .write_u8(self.state);
    }
}

sc_packet!(
    /// `SCNationMemberAddPacket(member)` (`sub_3C4C19B0` -> `sub_3C48B460`).
    SCNationMemberAddPacket { member: NationMember } |self, s| {
        self.member.write(s);
    }
);

sc_packet!(
    /// `SCNationMemberStateChangePacket(member)` — same serializer `sub_3C48B460`.
    SCNationMemberStateChangePacket { member: NationMember } |self, s| {
        self.member.write(s);
    }
);

sc_packet!(
    /// `SCNationMemberListPacket(members)` (`sub_3C4C1AE0`: `u8 count` clamped to 20,
    /// then `sub_3C48B460` rows).
    SCNationMemberListPacket { members: Vec<NationMember> } |self, s| {
        let count = self.members.len().min(20);
        s.write_u8(count as u8);
        for m in self.members.iter().take(20) {
            m.write(s);
        }
    }
);

sc_packet!(
    /// `SCNationMemberRemovePacket(type, type2)` (`sub_3C414990`: `u32, u32`).
    SCNationMemberRemovePacket { type_: u32, type2: u32 } |self, s| {
        s.write_u32(self.type_).write_u32(self.type2);
    }
);

sc_packet!(
    /// `SCNationRelationSetGmPacket(request, vote)` (`sub_3C4C1B80`: `bool, bool`).
    SCNationRelationSetGmPacket { request: bool, vote: bool } |self, s| {
        s.write_bool(self.request).write_bool(self.vote);
    }
);

sc_packet!(
    /// `SCNationRelationVotePacket(type, type2, votePossible)` (`sub_3C4C1BD0`:
    /// `u32, u32, bool`).
    SCNationRelationVotePacket { type_: u32, type2: u32, vote_possible: bool } |self, s| {
        s.write_u32(self.type_)
            .write_u32(self.type2)
            .write_bool(self.vote_possible);
    }
);

sc_packet!(
    /// `SCNationInfoGetPacket(type, title, content, relation)`.
    SCNationInfoGetPacket {
        nation_type: u32,
        title: String,
        content: String,
        relation: bool,
    } |self, s| {
        s.write_u32(self.nation_type)
            .write_str(&self.title)
            .write_str(&self.content)
            .write_bool(self.relation);
    }
);

sc_packet!(
    /// `SCNationInfoSetPacket(title, content)`.
    SCNationInfoSetPacket { title: String, content: String } |self, s| {
        s.write_str(&self.title).write_str(&self.content);
    }
);

sc_packet!(
    /// `SCNationMemberCountListPacket(counts)`: `count u32` (min(count, 100)) then each
    /// `(type u32, memberCount u16, maxMemberCount u16)`.
    SCNationMemberCountListPacket { counts: Vec<NationMemberCount> } |self, s| {
        let count = self.counts.len().min(MAX_MEMBER_COUNT_ENTRIES);
        s.write_u32(count as u32);
        for entry in &self.counts[..count] {
            s.write_u32(entry.nation_type)
                .write_u16(entry.member_count)
                .write_u16(entry.max_member_count);
        }
    }
);

sc_packet!(
    /// `SCNationListPacket(nations)`: `count u8` (min(count, 20)) then each
    /// `(SystemFaction, title, content)`.
    SCNationListPacket { nations: Vec<NationListEntry> } |self, s| {
        let count = self.nations.len().min(MAX_NATION_LIST_ENTRIES);
        s.write_u8(count as u8);
        for entry in &self.nations[..count] {
            write_system_faction(&entry.faction, s);
            s.write_str(&entry.title).write_str(&entry.content);
        }
    }
);

cs_packet!(
    /// `CSSendNationInfoGetPacket` (0x0BE): asks for one nation's info window (u32 type).
    CSSendNationInfoGetPacket { nation_type: u32 }
    read |s| { Ok(Self { nation_type: s.read_u32()? }) }
    handle |self, server, conn| {
        let p = active_char!(conn);
        if let Some((title, content)) = nation::nation_info(server, self.nation_type) {
            p.send(SCNationInfoGetPacket {
                nation_type: self.nation_type,
                title,
                content,
                relation: false,
            });
        }
        Ok(())
    }
);

cs_packet!(
    /// `CSSendNationInfoSetPacket` (0x1B6): the nation owner updates the title/content.
    CSSendNationInfoSetPacket { title: String, content: String }
    read |s| { Ok(Self { title: s.read_string()?, content: s.read_string()? }) }
    handle |self, server, conn| {
        let p = active_char!(conn);
        if !nation::set_nation_info(server, &p, self.title, self.content).await {
            send_error(&p, error_message::ONLY_NATION_OWNER);
        }
        Ok(())
    }
);

cs_packet!(
    /// `CSSendNationMemberCountListPacket` (0x055, empty body): asks for the member counters
    /// of the player nations.
    CSSendNationMemberCountListPacket {}
    read |s| { Ok(Self {}) }
    handle |self, server, conn| {
        let p = active_char!(conn);
        let counts = nation::member_counts(server)
            .into_iter()
            .map(|(nation_type, members, max_members)| NationMemberCount {
                nation_type,
                member_count: members.clamp(0, i32::from(u16::MAX)) as u16,
                max_member_count: max_members.clamp(0, i32::from(u16::MAX)) as u16,
            })
            .collect();
        p.send(SCNationMemberCountListPacket { counts });
        Ok(())
    }
);

cs_packet!(
    /// `CSNationGetNationNamePacket` (0x0E2, empty body): asks for the authored nation list.
    CSNationGetNationNamePacket {}
    read |s| { Ok(Self {}) }
    handle |self, server, conn| {
        let p = active_char!(conn);
        let nations = nation::nation_list(server)
            .into_iter()
            .map(|(faction, title, content)| NationListEntry {
                faction,
                title,
                content,
            })
            .collect();
        p.send(SCNationListPacket { nations });
        Ok(())
    }
);

pub fn register(reg: &mut PacketRegistry) {
    reg.register::<CSSendNationInfoGetPacket>(LEVEL_ENCRYPTED, cs::CSSendNationInfoGetPacket);
    reg.register::<CSSendNationInfoSetPacket>(LEVEL_ENCRYPTED, cs::CSSendNationInfoSetPacket);
    reg.register::<CSSendNationMemberCountListPacket>(
        LEVEL_ENCRYPTED,
        cs::CSSendNationMemberCountListPacket,
    );
    reg.register::<CSNationGetNationNamePacket>(LEVEL_ENCRYPTED, cs::CSNationGetNationNamePacket);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::registry::ClientPacket;
    use crate::systems::social::packets::body;

    fn faction(id: u32) -> SystemFaction {
        SystemFaction {
            id,
            name: format!("N{id}"),
            owner_id: 1,
            owner_name: "K".into(),
            mother_id: 0,
            unit_owner_type: 0,
            political_system: 1,
            diplomacy_target: true,
            diplomacy_link_id: 0,
            aggro_link: false,
            guard_help: false,
            allow_change_name: 0,
            created: 0,
            rename_time: 0,
        }
    }

    #[test]
    fn info_packets_are_byte_exact() {
        assert_eq!(
            body(&SCNationInfoGetPacket {
                nation_type: 0x01020304,
                title: "T".into(),
                content: "C".into(),
                relation: true,
            }),
            vec![4, 3, 2, 1, 1, 0, b'T', 1, 0, b'C', 1]
        );
        assert_eq!(
            body(&SCNationInfoSetPacket {
                title: String::new(),
                content: "C".into(),
            }),
            vec![0, 0, 1, 0, b'C']
        );

        let member = NationMember {
            id: 1,
            name: "N".into(),
            level: 2,
            heir_level: 3,
            type2: 4,
            type3: 5,
            state: 6,
        };
        let mut e = PacketStream::new();
        e.write_u32(1)
            .write_str("N")
            .write_u8(2)
            .write_u8(3)
            .write_u32(4)
            .write_u32(5)
            .write_u8(6);
        assert_eq!(
            body(&SCNationMemberAddPacket {
                member: member.clone(),
            }),
            e.as_bytes().to_vec()
        );
        assert_eq!(
            body(&SCNationMemberStateChangePacket { member }),
            e.as_bytes().to_vec()
        );
        assert_eq!(
            body(&SCNationMemberRemovePacket { type_: 1, type2: 2 }),
            vec![1, 0, 0, 0, 2, 0, 0, 0]
        );
        assert_eq!(
            body(&SCNationRelationSetGmPacket {
                request: true,
                vote: false,
            }),
            vec![1, 0]
        );
        assert_eq!(
            body(&SCNationRelationVotePacket {
                type_: 1,
                type2: 2,
                vote_possible: true,
            }),
            vec![1, 0, 0, 0, 2, 0, 0, 0, 1]
        );
        let list = body(&SCNationMemberListPacket {
            members: vec![
                NationMember {
                    id: 1,
                    ..Default::default()
                };
                21
            ],
        });
        assert_eq!(list[0], 20);
        // empty strings are 2 bytes: 1 + 20 * (4 + 2 + 1 + 1 + 4 + 4 + 1) = 341
        assert_eq!(list.len(), 1 + 20 * 17);
    }

    #[test]
    fn member_count_list_caps_at_100_entries() {
        let mut counts = Vec::new();
        for i in 0..101u32 {
            counts.push(NationMemberCount {
                nation_type: i,
                member_count: i as u16,
                max_member_count: 0xFFFF,
            });
        }
        let b = body(&SCNationMemberCountListPacket { counts });
        assert_eq!(&b[..4], &100u32.to_le_bytes());
        assert_eq!(b.len(), 4 + 100 * 8);
        assert_eq!(&b[4..12], &[0, 0, 0, 0, 0, 0, 0xFF, 0xFF]);
        let last = &b[4 + 99 * 8..4 + 100 * 8];
        assert_eq!(last, &[99, 0, 0, 0, 99, 0, 0xFF, 0xFF]);
    }

    #[test]
    fn nation_list_caps_at_20_entries_and_writes_the_faction() {
        let nations = (0..21u32)
            .map(|i| NationListEntry {
                faction: faction(i),
                title: "T".into(),
                content: String::new(),
            })
            .collect();
        let b = body(&SCNationListPacket { nations });
        let mut s = aaemu_commons::PacketStream::from_bytes(b);
        assert_eq!(s.read_u8().unwrap(), 20);
        for i in 0..20u32 {
            assert_eq!(s.read_u32().unwrap(), i);
            assert_eq!(s.read_u32().unwrap(), 0); // motherId
            assert_eq!(s.read_string().unwrap(), format!("N{i}"));
            assert_eq!(s.read_u32().unwrap(), 1); // ownerId
            assert_eq!(s.read_string().unwrap(), "K");
            s.read_i8().unwrap(); // UnitOwnerType
            s.read_u8().unwrap(); // PoliticalSystem
            s.read_i64().unwrap(); // Created
            s.read_bool().unwrap(); // AggroLink
            s.read_bool().unwrap(); // DiplomacyTarget
            s.read_u8().unwrap(); // AllowChangeName
            s.read_i64().unwrap(); // RenameTime
            assert_eq!(s.read_string().unwrap(), "T");
            assert_eq!(s.read_string().unwrap(), "");
        }
        assert_eq!(s.remaining(), 0);
    }

    #[test]
    fn cs_packets_read_the_client_layout_and_reject_truncation() {
        let mut s = aaemu_commons::PacketStream::new();
        s.write_u32(1001);
        let packet = CSSendNationInfoGetPacket::read(&mut aaemu_commons::PacketStream::from_bytes(
            s.into_bytes(),
        ))
        .expect("get");
        assert_eq!(packet.nation_type, 1001);
        assert!(
            CSSendNationInfoGetPacket::read(&mut aaemu_commons::PacketStream::from_bytes(vec![
                1, 2, 3
            ]))
            .is_err()
        );

        let mut s = aaemu_commons::PacketStream::new();
        s.write_str("Title").write_str("Body");
        let packet = CSSendNationInfoSetPacket::read(&mut aaemu_commons::PacketStream::from_bytes(
            s.into_bytes(),
        ))
        .expect("set");
        assert_eq!(
            (packet.title.as_str(), packet.content.as_str()),
            ("Title", "Body")
        );
        // A string length past the body is rejected.
        assert!(
            CSSendNationInfoSetPacket::read(&mut aaemu_commons::PacketStream::from_bytes(vec![
                9, 0, b'A'
            ]))
            .is_err()
        );

        assert!(CSSendNationMemberCountListPacket::read(
            &mut aaemu_commons::PacketStream::from_bytes(Vec::new())
        )
        .is_ok());
        assert!(
            CSNationGetNationNamePacket::read(&mut aaemu_commons::PacketStream::from_bytes(
                Vec::new()
            ))
            .is_ok()
        );
    }
}
