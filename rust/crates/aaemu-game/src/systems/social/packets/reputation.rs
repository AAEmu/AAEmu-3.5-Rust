//! 3.5 reputation packets (`SCReputation*`), verified against `x2game` vtable slot 2
//! (`sub_3C4C4CC0`, `sub_3C4C09F0`, `sub_3C4C74D0`).

use super::sc_packet;

/// One row of `SCReputationRelationsPacket`: `u32 type, i32 good, i32 bad, u64 updated`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReputationRelation {
    pub type_: u32,
    pub good: i32,
    pub bad: i32,
    pub updated: u64,
}

sc_packet!(
    /// `SCReputationChangedPacket(reputationUpdate, weeklyReset)` (`sub_3C4C4CC0`:
    /// `u64 + bool`).
    SCReputationChangedPacket { reputation_update: u64, weekly_reset: bool } |self, s| {
        s.write_u64(self.reputation_update)
            .write_bool(self.weekly_reset);
    }
);

sc_packet!(
    /// `SCReputationRelationChangedPacket(type, good, bad, updated, errorMessage)`
    /// (`sub_3C4C09F0`: `u32 type, i32 good, i32 bad, u64 updated, i16 errorMessage`).
    SCReputationRelationChangedPacket {
        type_: u32,
        good: i32,
        bad: i32,
        updated: u64,
        error_message: i16,
    } |self, s| {
        s.write_u32(self.type_)
            .write_i32(self.good)
            .write_i32(self.bad)
            .write_u64(self.updated)
            .write_i16(self.error_message);
    }
);

sc_packet!(
    /// `SCReputationRelationsPacket(relations)` (`sub_3C4C74D0`: `u8 count≤50`, then per row
    /// `u32 type, i32 good, i32 bad, u64 updated`).
    SCReputationRelationsPacket { relations: Vec<ReputationRelation> } |self, s| {
        let count = self.relations.len().min(50);
        s.write_u8(count as u8);
        for r in self.relations.iter().take(50) {
            s.write_u32(r.type_)
                .write_i32(r.good)
                .write_i32(r.bad)
                .write_u64(r.updated);
        }
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::systems::social::packets::body;

    #[test]
    fn reputation_bodies_match_x2game_serializers() {
        let mut want = 0x0102_0304_0506_0708u64.to_le_bytes().to_vec();
        want.push(1);
        assert_eq!(
            body(&SCReputationChangedPacket {
                reputation_update: 0x0102_0304_0506_0708,
                weekly_reset: true,
            }),
            want
        );

        let mut want = 0x1122_3344u32.to_le_bytes().to_vec();
        want.extend_from_slice(&(-5i32).to_le_bytes());
        want.extend_from_slice(&6i32.to_le_bytes());
        want.extend_from_slice(&0x0102_0304_0506_0708u64.to_le_bytes());
        want.extend_from_slice(&(-7i16).to_le_bytes());
        assert_eq!(
            body(&SCReputationRelationChangedPacket {
                type_: 0x1122_3344,
                good: -5,
                bad: 6,
                updated: 0x0102_0304_0506_0708,
                error_message: -7,
            }),
            want
        );

        let r = ReputationRelation {
            type_: 9,
            good: -1,
            bad: 2,
            updated: 0x1112_1314_1516_1718,
        };
        let mut want = vec![2];
        for _ in 0..2 {
            want.extend_from_slice(&9u32.to_le_bytes());
            want.extend_from_slice(&(-1i32).to_le_bytes());
            want.extend_from_slice(&2i32.to_le_bytes());
            want.extend_from_slice(&0x1112_1314_1516_1718u64.to_le_bytes());
        }
        assert_eq!(
            body(&SCReputationRelationsPacket {
                relations: vec![r, r],
            }),
            want
        );
        let capped = body(&SCReputationRelationsPacket {
            relations: vec![r; 51],
        });
        assert_eq!(capped[0], 50);
        assert_eq!(capped.len(), 1 + 50 * 20);
    }
}
