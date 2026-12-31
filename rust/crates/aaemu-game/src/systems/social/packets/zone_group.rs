//! 3.5 zone-group state and world-restrict packets, verified against `x2game` vtable
//! slot 2 (`sub_3C48DAA0`, `sub_3C4D52B0`, `sub_3C4D5580`..`sub_3C4D6780`, `sub_3C48DB20`).

use super::sc_packet;

/// `ZoneGroupHeader` (`sub_3C48DAA0`): `u16 type, u8 zoneGroupState`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ZoneGroupHeader {
    pub type_: u16,
    pub state: u8,
}

/// `SCZoneGroupStateBriefingPacket` entry: `u32 type, u32 type, i32 rank`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ZoneGroupBriefingEntry {
    pub type1: u32,
    pub type2: u32,
    pub rank: i32,
}

/// `SCZoneGroupStateScorePacket` entry: `u32 type, i32 score, i32 rank`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ZoneGroupScoreEntry {
    pub type_: u32,
    pub score: i32,
    pub rank: i32,
}

sc_packet!(
    /// `SCZoneGroupStateStartPacket` (`sub_3C4D5580` → `sub_3C48DAA0`: `u16 type, u8 state`).
    SCZoneGroupStateStartPacket { type_: u16, state: u8 } |self, s| {
        s.write_u16(self.type_).write_u8(self.state);
    }
);

sc_packet!(
    /// `SCZoneGroupStateEndPacket` (`sub_3C4D5580` → `sub_3C48DAA0`: `u16 type, u8 state`).
    SCZoneGroupStateEndPacket { type_: u16, state: u8 } |self, s| {
        s.write_u16(self.type_).write_u8(self.state);
    }
);

sc_packet!(
    /// `SCZoneGroupStateWinnerPacket` (`sub_3C4D5590`: header `u16, u8`, then `u32 type`).
    SCZoneGroupStateWinnerPacket { type_: u16, state: u8, winner_type: u32 } |self, s| {
        s.write_u16(self.type_)
            .write_u8(self.state)
            .write_u32(self.winner_type);
    }
);

sc_packet!(
    /// `SCZoneGroupStateBriefingPacket` (`sub_3C4D6530`: header, `u32 remainTime`,
    /// `u8 count≤6`, then per entry `u32 type, u32 type, i32 rank`).
    SCZoneGroupStateBriefingPacket {
        type_: u16,
        state: u8,
        remain_time: u32,
        entries: Vec<ZoneGroupBriefingEntry>,
    } |self, s| {
        let count = self.entries.len().min(6);
        s.write_u16(self.type_)
            .write_u8(self.state)
            .write_u32(self.remain_time)
            .write_u8(count as u8);
        for e in self.entries.iter().take(6) {
            s.write_u32(e.type1)
                .write_u32(e.type2)
                .write_i32(e.rank);
        }
    }
);

sc_packet!(
    /// `SCZoneGroupStateScorePacket` (`sub_3C4D6780`: header, `u8 count≤20`, then per entry
    /// `u32 type, i32 score, i32 rank`).
    SCZoneGroupStateScorePacket {
        type_: u16,
        state: u8,
        entries: Vec<ZoneGroupScoreEntry>,
    } |self, s| {
        let count = self.entries.len().min(20);
        s.write_u16(self.type_)
            .write_u8(self.state)
            .write_u8(count as u8);
        for e in self.entries.iter().take(20) {
            s.write_u32(e.type_)
                .write_i32(e.score)
                .write_i32(e.rank);
        }
    }
);

sc_packet!(
    /// `SCZonePermissionChangedPacket` (`sub_3C4D55D0` → `sub_3C48DB20`:
    /// `u32 type, u16 type, u32 type, u8 permission, i32 waitingNum`).
    SCZonePermissionChangedPacket {
        type1: u32,
        type2: u16,
        type3: u32,
        permission: u8,
        waiting_num: i32,
    } |self, s| {
        s.write_u32(self.type1)
            .write_u16(self.type2)
            .write_u32(self.type3)
            .write_u8(self.permission)
            .write_i32(self.waiting_num);
    }
);

sc_packet!(
    /// `SCWorldRestrictOwnerChangePacket(worldRestrictOwner)` (`sub_3C4D52B0`: `bool`).
    SCWorldRestrictOwnerChangePacket { world_restrict_owner: bool } |self, s| {
        s.write_bool(self.world_restrict_owner);
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::systems::social::packets::body;

    #[test]
    fn zone_group_bodies_match_x2game_serializers() {
        assert_eq!(
            body(&SCZoneGroupStateStartPacket {
                type_: 0x1234,
                state: 5
            }),
            vec![0x34, 0x12, 5]
        );
        assert_eq!(
            body(&SCZoneGroupStateEndPacket {
                type_: 0x1234,
                state: 6
            }),
            vec![0x34, 0x12, 6]
        );
        let mut want = vec![0x34, 0x12, 7];
        want.extend_from_slice(&0x0102_0304u32.to_le_bytes());
        assert_eq!(
            body(&SCZoneGroupStateWinnerPacket {
                type_: 0x1234,
                state: 7,
                winner_type: 0x0102_0304,
            }),
            want
        );

        let e = ZoneGroupBriefingEntry {
            type1: 1,
            type2: 2,
            rank: -3,
        };
        let mut want = vec![0x34, 0x12, 8];
        want.extend_from_slice(&0x1122_3344u32.to_le_bytes());
        want.push(2);
        for v in [1u32, 2u32] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        want.extend_from_slice(&(-3i32).to_le_bytes());
        for v in [1u32, 2u32] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        want.extend_from_slice(&(-3i32).to_le_bytes());
        assert_eq!(
            body(&SCZoneGroupStateBriefingPacket {
                type_: 0x1234,
                state: 8,
                remain_time: 0x1122_3344,
                entries: vec![e, e],
            }),
            want
        );
        let capped = body(&SCZoneGroupStateBriefingPacket {
            type_: 1,
            state: 2,
            remain_time: 3,
            entries: vec![e; 7],
        });
        assert_eq!(capped[7], 6);
        assert_eq!(capped.len(), 8 + 6 * 12);

        let s = ZoneGroupScoreEntry {
            type_: 4,
            score: -5,
            rank: 6,
        };
        let mut want = vec![0x34, 0x12, 9, 2];
        want.extend_from_slice(&4u32.to_le_bytes());
        want.extend_from_slice(&(-5i32).to_le_bytes());
        want.extend_from_slice(&6i32.to_le_bytes());
        want.extend_from_slice(&4u32.to_le_bytes());
        want.extend_from_slice(&(-5i32).to_le_bytes());
        want.extend_from_slice(&6i32.to_le_bytes());
        assert_eq!(
            body(&SCZoneGroupStateScorePacket {
                type_: 0x1234,
                state: 9,
                entries: vec![s, s],
            }),
            want
        );
        let capped = body(&SCZoneGroupStateScorePacket {
            type_: 1,
            state: 2,
            entries: vec![s; 21],
        });
        assert_eq!(capped[3], 20);
        assert_eq!(capped.len(), 4 + 20 * 12);

        let mut want = 0x0102_0304u32.to_le_bytes().to_vec();
        want.extend_from_slice(&0x1122u16.to_le_bytes());
        want.extend_from_slice(&0x0506_0708u32.to_le_bytes());
        want.extend_from_slice(&[9, 0xfd, 0xff, 0xff, 0xff]);
        assert_eq!(
            body(&SCZonePermissionChangedPacket {
                type1: 0x0102_0304,
                type2: 0x1122,
                type3: 0x0506_0708,
                permission: 9,
                waiting_num: -3,
            }),
            want
        );
        assert_eq!(
            body(&SCWorldRestrictOwnerChangePacket {
                world_restrict_owner: true
            }),
            vec![1]
        );
    }
}
