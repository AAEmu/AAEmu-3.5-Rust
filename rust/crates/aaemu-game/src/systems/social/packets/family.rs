//! Family packets.

use super::{active_char, cs_packet, sc_packet};
use crate::net::packet::LEVEL_ENCRYPTED;
use crate::net::registry::PacketRegistry;
use crate::opcodes::cs;
use crate::systems::social::family::{self, FamilyInfo};

sc_packet!(
    /// `SCFamilyCreatedPacket(family)`.
    SCFamilyCreatedPacket { family: FamilyInfo } |self, s| {
        self.family.write(s);
    }
);

sc_packet!(
    /// `SCFamilyDescPacket(family)`.
    SCFamilyDescPacket { family: FamilyInfo } |self, s| {
        self.family.write(s);
    }
);

sc_packet!(
    /// `SCFamilyInvitationPacket(invitorId, invitorName, familyId, role)`.
    SCFamilyInvitationPacket { invitor_id: u32, invitor_name: String, family_id: u32, role: String } |self, s| {
        s.write_u32(self.invitor_id)
            .write_str(&self.invitor_name)
            .write_u32(self.family_id)
            .write_str(&self.role);
    }
);

sc_packet!(
    /// `SCFamilyMemberAddedPacket(family, addedIndex)`.
    SCFamilyMemberAddedPacket { family: FamilyInfo, added_index: i32 } |self, s| {
        self.family.write(s);
        s.write_i32(self.added_index);
    }
);

sc_packet!(
    /// `SCFamilyMemberNameChangedPacket(familyId, charId, newName)` (never sent by the 1.2 C#).
    SCFamilyMemberNameChangedPacket { family_id: u32, char_id: u32, new_name: String } |self, s| {
        s.write_u32(self.family_id)
            .write_u32(self.char_id)
            .write_str(&self.new_name);
    }
);

sc_packet!(
    /// `SCFamilyMemberOnlinePacket(familyId, memberId, online)`.
    SCFamilyMemberOnlinePacket { family_id: u32, member_id: u32, online: bool } |self, s| {
        s.write_u32(self.family_id)
            .write_u32(self.member_id)
            .write_bool(self.online);
    }
);

sc_packet!(
    /// `SCFamilyMemberRemovedPacket(familyId, kicked, memberId)` (writes the member id before
    /// the kicked flag).
    SCFamilyMemberRemovedPacket { family_id: u32, kicked: bool, member_id: u32 } |self, s| {
        s.write_u32(self.family_id)
            .write_u32(self.member_id)
            .write_bool(self.kicked);
    }
);

sc_packet!(
    /// `SCFamilyOwnerChangedPacket(familyId, memberId)`.
    SCFamilyOwnerChangedPacket { family_id: u32, member_id: u32 } |self, s| {
        s.write_u32(self.family_id).write_u32(self.member_id);
    }
);

sc_packet!(
    /// `SCFamilyRemovedPacket(familyId)`.
    SCFamilyRemovedPacket { family_id: u32 } |self, s| {
        s.write_u32(self.family_id);
    }
);

sc_packet!(
    /// `SCFamilyTitleChangedPacket(familyId, memberId, title)`.
    SCFamilyTitleChangedPacket { family_id: u32, member_id: u32, title: String } |self, s| {
        s.write_u32(self.family_id)
            .write_u32(self.member_id)
            .write_str(&self.title);
    }
);

sc_packet!(
    /// `SCFamilyTitlePacket(unitId, role, owner, title)` (never sent by the 1.2 C#).
    SCFamilyTitlePacket { unit_id: u32, role: u8, owner: String, title: String } |self, s| {
        s.write_bc(self.unit_id)
            .write_u8(self.role)
            .write_str(&self.owner)
            .write_str(&self.title);
    }
);

cs_packet!(
    /// `CSFamilyInviteMemberPacket`.
    CSFamilyInviteMemberPacket { name: String, title: String }
    read |s| { Ok(Self { name: s.read_string()?, title: s.read_string()? }) }
    handle |self, server, conn| {
        tracing::debug!("FamilyInviteMember, Name: {}, Title: {}", self.name, self.title);
        let p = active_char!(conn);
        family::invite_to_family(server, &p, &self.name, &self.title);
        Ok(())
    }
);

cs_packet!(
    /// `CSFamilyReplyInvitationPacket`.
    CSFamilyReplyInvitationPacket { invitor_id: u32, join: bool, role: String }
    read |s| { Ok(Self { invitor_id: s.read_u32()?, join: s.read_bool()?, role: s.read_string()? }) }
    handle |self, server, conn| {
        tracing::debug!("FamilyReplyInvitation, invitorId: {}, join: {}, role: {}", self.invitor_id, self.join, self.role);
        let p = active_char!(conn);
        family::reply_to_invite(server, self.invitor_id, &p, self.join, &self.role).await;
        Ok(())
    }
);

cs_packet!(
    /// `CSFamilyLeavePacket`.
    CSFamilyLeavePacket {}
    read |s| { Ok(Self {}) }
    handle |self, server, conn| {
        let p = active_char!(conn);
        family::leave_family(server, &p).await;
        tracing::debug!("FamilyLeave");
        Ok(())
    }
);

cs_packet!(
    /// `CSFamilyKickPacket`.
    CSFamilyKickPacket { member_id: u32 }
    read |s| { Ok(Self { member_id: s.read_u32()? }) }
    handle |self, server, conn| {
        let p = active_char!(conn);
        family::kick_member(server, &p, self.member_id).await;
        tracing::debug!("FamilyKick, memberId: {}", self.member_id);
        Ok(())
    }
);

cs_packet!(
    /// `CSFamilyChangeTitlePacket`.
    CSFamilyChangeTitlePacket { member_id: u32, title: String }
    read |s| { Ok(Self { member_id: s.read_u32()?, title: s.read_string()? }) }
    handle |self, server, conn| {
        let p = active_char!(conn);
        family::change_title_and_save(server, &p, self.member_id, &self.title).await;
        tracing::debug!("FamilyChangeTitle, memberId: {}, title: {}", self.member_id, self.title);
        Ok(())
    }
);

cs_packet!(
    /// `CSFamilyChangeOwnerPacket`.
    CSFamilyChangeOwnerPacket { id: u32 }
    read |s| { Ok(Self { id: s.read_u32()? }) }
    handle |self, server, conn| {
        let p = active_char!(conn);
        family::change_owner_and_save(server, &p, self.id).await;
        tracing::debug!("FamilyChangeOwner, Id: {}", self.id);
        Ok(())
    }
);

pub fn register(reg: &mut PacketRegistry) {
    reg.register::<CSFamilyInviteMemberPacket>(LEVEL_ENCRYPTED, cs::CSFamilyInviteMemberPacket);
    reg.register::<CSFamilyReplyInvitationPacket>(
        LEVEL_ENCRYPTED,
        cs::CSFamilyReplyInvitationPacket,
    );
    reg.register::<CSFamilyLeavePacket>(LEVEL_ENCRYPTED, cs::CSFamilyLeavePacket);
    reg.register::<CSFamilyKickPacket>(LEVEL_ENCRYPTED, cs::CSFamilyKickPacket);
    reg.register::<CSFamilyChangeTitlePacket>(LEVEL_ENCRYPTED, cs::CSFamilyChangeTitlePacket);
    reg.register::<CSFamilyChangeOwnerPacket>(LEVEL_ENCRYPTED, cs::CSFamilyChangeOwnerPacket);
}

sc_packet!(
    /// `SCFamilyExpChangeNotifyPacket(familyId, type, level, exp)` (`sub_3C4167D0`, `0x091`):
    /// `u32 familyId, u32 type, u32 level, u32 exp`.
    SCFamilyExpChangeNotifyPacket { family_id: u32, type_: u32, level: u32, exp: u32 } |self, s| {
        s.write_u32(self.family_id)
            .write_u32(self.type_)
            .write_u32(self.level)
            .write_u32(self.exp);
    }
);

sc_packet!(
    /// `SCFamilyInfoSetPacket(familyId, level, exp, name, content1, content2, type,
    /// incMemberCount, changeNameTime)` (`sub_3C416850`, `0x056`): `u32 familyId, u32 level,
    /// u32 exp, string name≤256, string content1≤1024, string content2≤1024, u32 type,
    /// u32 incMemberCount, u64 changeNameTime`.
    SCFamilyInfoSetPacket {
        family_id: u32,
        level: u32,
        exp: u32,
        name: String,
        content1: String,
        content2: String,
        type_: u32,
        inc_member_count: u32,
        change_name_time: u64,
    } |self, s| {
        s.write_u32(self.family_id)
            .write_u32(self.level)
            .write_u32(self.exp)
            .write_str(&self.name)
            .write_str(&self.content1)
            .write_str(&self.content2)
            .write_u32(self.type_)
            .write_u32(self.inc_member_count)
            .write_u64(self.change_name_time);
    }
);

sc_packet!(
    /// `SCFamilyNameChangeNotifyPacket(changeName)` (`sub_3C416DA0`, `0x129`):
    /// one `string changeName` (max 256).
    SCFamilyNameChangeNotifyPacket { change_name: String } |self, s| {
        s.write_str(&self.change_name);
    }
);

sc_packet!(
    /// `SCFamilyChangeMemberLevelPacket(familyId, type, level, heirLevel)`
    /// (`sub_3C4166E0`, `0x0D6`): `u32 familyId, u32 type, u8 level, u8 heirLevel`.
    SCFamilyChangeMemberLevelPacket {
        family_id: u32,
        type_: u32,
        level: u8,
        heir_level: u8,
    } |self, s| {
        s.write_u32(self.family_id)
            .write_u32(self.type_)
            .write_u8(self.level)
            .write_u8(self.heir_level);
    }
);

sc_packet!(
    /// `SCFamilyChangeMemberRolePacket(familyId, type, value)` (`sub_3C416760`, `0x09C`):
    /// three `u32` values (`familyId`, `type`, and the new value).
    SCFamilyChangeMemberRolePacket { family_id: u32, type_: u32, value: u32 } |self, s| {
        s.write_u32(self.family_id)
            .write_u32(self.type_)
            .write_u32(self.value);
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::systems::social::packets::body;

    fn fam() -> FamilyInfo {
        FamilyInfo {
            id: 9,
            members: vec![
                (1, "A".into(), 1, true, "".into()),
                (2, "B".into(), 0, false, "Son".into()),
            ],
        }
    }

    #[test]
    fn family_packets_are_byte_exact() {
        assert_eq!(
            body(&SCFamilyExpChangeNotifyPacket {
                family_id: 1,
                type_: 2,
                level: 3,
                exp: 4,
            }),
            vec![1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0]
        );
        assert_eq!(
            body(&SCFamilyInfoSetPacket {
                family_id: 1,
                level: 2,
                exp: 3,
                name: "F".into(),
                content1: "A".into(),
                content2: "B".into(),
                type_: 4,
                inc_member_count: 5,
                change_name_time: 6,
            }),
            vec![
                1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 1, 0, b'F', 1, 0, b'A', 1, 0, b'B', 4, 0, 0, 0,
                5, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0
            ]
        );
        assert_eq!(
            body(&SCFamilyNameChangeNotifyPacket {
                change_name: "N".into(),
            }),
            vec![1, 0, b'N']
        );
        assert_eq!(
            body(&SCFamilyChangeMemberLevelPacket {
                family_id: 1,
                type_: 2,
                level: 3,
                heir_level: 4,
            }),
            vec![1, 0, 0, 0, 2, 0, 0, 0, 3, 4]
        );
        assert_eq!(
            body(&SCFamilyChangeMemberRolePacket {
                family_id: 1,
                type_: 2,
                value: 3,
            }),
            vec![1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0]
        );
        let f = vec![
            9, 0, 0, 0, 2, 0, 0, 0, // id, count
            1, 0, 0, 0, 1, 0, b'A', 1, 1, 0, 0, // member 1
            2, 0, 0, 0, 1, 0, b'B', 0, 0, 3, 0, b'S', b'o', b'n', // member 2
        ];
        assert_eq!(body(&SCFamilyCreatedPacket { family: fam() }), f);
        assert_eq!(body(&SCFamilyDescPacket { family: fam() }), f);
        let mut added = f.clone();
        added.extend([1, 0, 0, 0]);
        assert_eq!(
            body(&SCFamilyMemberAddedPacket {
                family: fam(),
                added_index: 1
            }),
            added
        );
        assert_eq!(
            body(&SCFamilyMemberRemovedPacket {
                family_id: 9,
                kicked: true,
                member_id: 2
            }),
            vec![9, 0, 0, 0, 2, 0, 0, 0, 1]
        );
        assert_eq!(
            body(&SCFamilyMemberOnlinePacket {
                family_id: 9,
                member_id: 2,
                online: true
            }),
            vec![9, 0, 0, 0, 2, 0, 0, 0, 1]
        );
        assert_eq!(
            body(&SCFamilyInvitationPacket {
                invitor_id: 1,
                invitor_name: "A".into(),
                family_id: 1,
                role: "x".into()
            }),
            vec![1, 0, 0, 0, 1, 0, b'A', 1, 0, 0, 0, 1, 0, b'x']
        );
        assert_eq!(
            body(&SCFamilyTitleChangedPacket {
                family_id: 9,
                member_id: 2,
                title: "T".into()
            }),
            vec![9, 0, 0, 0, 2, 0, 0, 0, 1, 0, b'T']
        );
        assert_eq!(
            body(&SCFamilyOwnerChangedPacket {
                family_id: 9,
                member_id: 2
            }),
            vec![9, 0, 0, 0, 2, 0, 0, 0]
        );
        assert_eq!(
            body(&SCFamilyRemovedPacket { family_id: 9 }),
            vec![9, 0, 0, 0]
        );
        assert_eq!(
            body(&SCFamilyTitlePacket {
                unit_id: 5,
                role: 1,
                owner: "O".into(),
                title: "T".into()
            }),
            vec![5, 0, 0, 1, 1, 0, b'O', 1, 0, b'T']
        );
        assert_eq!(
            body(&SCFamilyMemberNameChangedPacket {
                family_id: 9,
                char_id: 2,
                new_name: "N".into()
            }),
            vec![9, 0, 0, 0, 2, 0, 0, 0, 1, 0, b'N']
        );
    }
}
