//! 3.5 second-password packets (`SCSecondPass*`, `CS*SecondPassword*`) verified against
//! `x2game` vtable slot 2 (`sub_3C4CBD30`..`sub_3C4CC050`, `sub_3C457DC0`, `sub_3C457F40`).

use super::{cs_packet, sc_packet};

sc_packet!(
    /// `SCSecondPassAccountLockedPacket(accountUnlockTime)` (`sub_3C4CBD30`: `u64`).
    SCSecondPassAccountLockedPacket { account_unlock_time: u64 } |self, s| {
        s.write_u64(self.account_unlock_time);
    }
);

sc_packet!(
    /// `SCSecondPassCheckOverFailedPacket(accountUnlockTime)` (`sub_3C4CBD30`: `u64`).
    SCSecondPassCheckOverFailedPacket { account_unlock_time: u64 } |self, s| {
        s.write_u64(self.account_unlock_time);
    }
);

sc_packet!(
    /// `SCSecondPassChangedPacket(result, failedCount)` (`sub_3C4CBD50`: `u8 result, u8 count`).
    SCSecondPassChangedPacket { result: u8, failed_count: u8 } |self, s| {
        s.write_u8(self.result).write_u8(self.failed_count);
    }
);

sc_packet!(
    /// `SCSecondPassCheckedPacket(success, failedCount)` (`sub_3C4CBDD0`: `bool, u8`).
    SCSecondPassCheckedPacket { success: bool, failed_count: u8 } |self, s| {
        s.write_bool(self.success).write_u8(self.failed_count);
    }
);

sc_packet!(
    /// `SCSecondPassClearedPacket(success, failedCount)` (`sub_3C4CBDD0`: `bool, u8`).
    SCSecondPassClearedPacket { success: bool, failed_count: u8 } |self, s| {
        s.write_bool(self.success).write_u8(self.failed_count);
    }
);

sc_packet!(
    /// `SCSecondPassCreatedPacket(success)` (`sub_3C4CBE20`: `bool`).
    SCSecondPassCreatedPacket { success: bool } |self, s| {
        s.write_bool(self.success);
    }
);

sc_packet!(
    /// `SCSecondPassKeyTablesPacket(pktm, time, keys[4])` (`sub_3C4CBE40`: `u8 pktm, u32 time`,
    /// then four length-prefixed strings).
    SCSecondPassKeyTablesPacket { pkt_m: u8, time: u32, keys: [String; 4] } |self, s| {
        s.write_u8(self.pkt_m).write_u32(self.time);
        for key in &self.keys {
            s.write_str(key);
        }
    }
);

sc_packet!(
    /// `SCSecondPassReservedClearTimePacket(clearReserveTime)` (`sub_3C4CC030`: `u64`).
    SCSecondPassReservedClearTimePacket { clear_reserve_time: u64 } |self, s| {
        s.write_u64(self.clear_reserve_time);
    }
);

sc_packet!(
    /// `SCSecondPassSettedPacket(passed, accountUnlockTime, clearReserveTime, failedCount)`
    /// (`sub_3C4CC050`: `bool, u64, u64, u8`).
    SCSecondPassSettedPacket {
        passed: bool,
        account_unlock_time: u64,
        clear_reserve_time: u64,
        failed_count: u8,
    } |self, s| {
        s.write_bool(self.passed)
            .write_u64(self.account_unlock_time)
            .write_u64(self.clear_reserve_time)
            .write_u8(self.failed_count);
    }
);

// C->S second-password requests (not registered: the feature is log-only/not ported).

cs_packet!(
    /// `CSChangeSecondPasswordPacket` (`sub_3C457DC0`: `u32 time, u8 oldTable, u8 newTable,
    /// string oldPass, string newPass`).
    CSChangeSecondPasswordPacket {
        time: u32,
        old_table_index: u8,
        new_table_index: u8,
        old_pass: String,
        new_pass: String,
    }
    read |s| {
        Ok(Self {
            time: s.read_u32()?,
            old_table_index: s.read_u8()?,
            new_table_index: s.read_u8()?,
            old_pass: s.read_string()?,
            new_pass: s.read_string()?,
        })
    }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSCheckSecondPasswordPacket` (`sub_3C457F40`: `u32 time, u8 tableIndex, string pass`).
    CSCheckSecondPasswordPacket { time: u32, table_index: u8, pass: String }
    read |s| {
        Ok(Self {
            time: s.read_u32()?,
            table_index: s.read_u8()?,
            pass: s.read_string()?,
        })
    }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSClearSecondPasswordPacket` (`sub_3C457F40`: `u32 time, u8 tableIndex, string pass`).
    CSClearSecondPasswordPacket { time: u32, table_index: u8, pass: String }
    read |s| {
        Ok(Self {
            time: s.read_u32()?,
            table_index: s.read_u8()?,
            pass: s.read_string()?,
        })
    }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSCreateSecondPasswordPacket` (`sub_3C457F40`: `u32 time, u8 tableIndex, string pass`).
    CSCreateSecondPasswordPacket { time: u32, table_index: u8, pass: String }
    read |s| {
        Ok(Self {
            time: s.read_u32()?,
            table_index: s.read_u8()?,
            pass: s.read_string()?,
        })
    }
    handle |self, server, conn| { Ok(()) }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::registry::ClientPacket;
    use crate::systems::social::packets::body;
    use aaemu_commons::PacketStream;

    #[test]
    fn second_pass_sc_bodies_match_x2game_serializers() {
        assert_eq!(
            body(&SCSecondPassAccountLockedPacket {
                account_unlock_time: 0x0102_0304_0506_0708
            }),
            0x0102_0304_0506_0708u64.to_le_bytes()
        );
        assert_eq!(
            body(&SCSecondPassCheckOverFailedPacket {
                account_unlock_time: 0x0102_0304_0506_0708
            }),
            0x0102_0304_0506_0708u64.to_le_bytes()
        );
        assert_eq!(
            body(&SCSecondPassChangedPacket {
                result: 3,
                failed_count: 4
            }),
            vec![3, 4]
        );
        assert_eq!(
            body(&SCSecondPassCheckedPacket {
                success: true,
                failed_count: 5
            }),
            vec![1, 5]
        );
        assert_eq!(
            body(&SCSecondPassClearedPacket {
                success: false,
                failed_count: 6
            }),
            vec![0, 6]
        );
        assert_eq!(body(&SCSecondPassCreatedPacket { success: true }), vec![1]);
        let mut correct = vec![2];
        correct.extend_from_slice(&0x1122_3344u32.to_le_bytes());
        for key in ["a", "bb", "ccc", "dddd"] {
            correct.extend_from_slice(&(key.len() as u16).to_le_bytes());
            correct.extend_from_slice(key.as_bytes());
        }
        assert_eq!(
            body(&SCSecondPassKeyTablesPacket {
                pkt_m: 2,
                time: 0x1122_3344,
                keys: ["a".into(), "bb".into(), "ccc".into(), "dddd".into()],
            }),
            correct
        );
        assert_eq!(
            body(&SCSecondPassReservedClearTimePacket {
                clear_reserve_time: 9
            }),
            9u64.to_le_bytes()
        );
        let mut want = vec![1];
        want.extend_from_slice(&0x0102_0304_0506_0708u64.to_le_bytes());
        want.extend_from_slice(&0x1112_1314_1516_1718u64.to_le_bytes());
        want.push(5);
        assert_eq!(
            body(&SCSecondPassSettedPacket {
                passed: true,
                account_unlock_time: 0x0102_0304_0506_0708,
                clear_reserve_time: 0x1112_1314_1516_1718,
                failed_count: 5,
            }),
            want
        );
    }

    #[test]
    fn second_pass_cs_bodies_decode() {
        fn decode<T: ClientPacket>(bytes: Vec<u8>) -> T {
            let mut s = PacketStream::from_bytes(bytes);
            T::read(&mut s).unwrap()
        }
        let mut s = PacketStream::new();
        s.write_u32(10)
            .write_u8(1)
            .write_u8(2)
            .write_str("old")
            .write_str("new");
        assert_eq!(
            decode::<CSChangeSecondPasswordPacket>(s.into_bytes()),
            CSChangeSecondPasswordPacket {
                time: 10,
                old_table_index: 1,
                new_table_index: 2,
                old_pass: "old".into(),
                new_pass: "new".into(),
            }
        );
        let mut s = PacketStream::new();
        s.write_u32(11).write_u8(3).write_str("pw");
        let bytes = s.into_bytes();
        assert_eq!(
            decode::<CSCheckSecondPasswordPacket>(bytes.clone()),
            CSCheckSecondPasswordPacket {
                time: 11,
                table_index: 3,
                pass: "pw".into(),
            }
        );
        assert_eq!(
            decode::<CSClearSecondPasswordPacket>(bytes.clone()),
            CSClearSecondPasswordPacket {
                time: 11,
                table_index: 3,
                pass: "pw".into(),
            }
        );
        assert_eq!(
            decode::<CSCreateSecondPasswordPacket>(bytes),
            CSCreateSecondPasswordPacket {
                time: 11,
                table_index: 3,
                pass: "pw".into(),
            }
        );
    }
}
