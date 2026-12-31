//! 3.5 NPC friendship packets (`SCNpcFriendshipChanged/List`), verified against `x2game`
//! vtable slot 2 (`sub_3C48BAE0`, `sub_3C4C21C0`, `sub_3C4C2230`).

use super::sc_packet;

/// One `SCNpcFriendshipListPacket` row (`sub_3C48BAE0`): `u32 type, i16 value, u64 time`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NpcFriendshipEntry {
    pub type_: u32,
    pub value: i16,
    pub time: u64,
}

sc_packet!(
    /// `SCNpcFriendshipChangedPacket(type, value, time)` (`sub_3C4C21C0`:
    /// `u32 type, i16 value, u64 time`).
    SCNpcFriendshipChangedPacket { type_: u32, value: i16, time: u64 } |self, s| {
        s.write_u32(self.type_)
            .write_i16(self.value)
            .write_u64(self.time);
    }
);

sc_packet!(
    /// `SCNpcFriendshipListPacket(entries)` (`sub_3C4C2230`: `i32 count≤200`, then per row
    /// `u32 type, i16 value, u64 time`).
    SCNpcFriendshipListPacket { entries: Vec<NpcFriendshipEntry> } |self, s| {
        let count = self.entries.len().min(200);
        s.write_i32(count as i32);
        for e in self.entries.iter().take(200) {
            s.write_u32(e.type_)
                .write_i16(e.value)
                .write_u64(e.time);
        }
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::systems::social::packets::body;

    #[test]
    fn npc_friendship_bodies_match_x2game_serializers() {
        let mut want = 0x1122_3344u32.to_le_bytes().to_vec();
        want.extend_from_slice(&(-5i16).to_le_bytes());
        want.extend_from_slice(&0x0102_0304_0506_0708u64.to_le_bytes());
        assert_eq!(
            body(&SCNpcFriendshipChangedPacket {
                type_: 0x1122_3344,
                value: -5,
                time: 0x0102_0304_0506_0708,
            }),
            want
        );

        let e = NpcFriendshipEntry {
            type_: 9,
            value: -2,
            time: 0x1112_1314_1516_1718,
        };
        let mut want = 2i32.to_le_bytes().to_vec();
        for _ in 0..2 {
            want.extend_from_slice(&9u32.to_le_bytes());
            want.extend_from_slice(&(-2i16).to_le_bytes());
            want.extend_from_slice(&0x1112_1314_1516_1718u64.to_le_bytes());
        }
        assert_eq!(
            body(&SCNpcFriendshipListPacket {
                entries: vec![e, e],
            }),
            want
        );
        let capped = body(&SCNpcFriendshipListPacket {
            entries: vec![e; 201],
        });
        assert_eq!(&capped[..4], &200i32.to_le_bytes());
        assert_eq!(capped.len(), 4 + 200 * 14);
    }
}
