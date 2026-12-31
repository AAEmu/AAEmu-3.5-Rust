//! Additional 3.5 SC packets verified against `x2game` vtable slot 2
//! (`sub_3C40E840`, `sub_3C412C50`, `sub_3C4CC3B0`, `sub_3C4C3270`,
//! `sub_3C4CD4B0`, `sub_3C4C7EC0`, `sub_3C41CDC0`, `sub_3C44EC10`).

use aaemu_commons::{Marshal, PacketStream};

use super::sc_packet;
use crate::models::item::Item;
use crate::net::packet::LEVEL_ENCRYPTED;
use crate::opcodes::sc;
use crate::packets::packet_def;

sc_packet!(
    /// `SCAccountAttributeRemovedPacket(accountAttribute, extraKind)` (`sub_3C40E840`:
    /// `u8 accountAttribute, i32 extraKind`).
    SCAccountAttributeRemovedPacket { account_attribute: u8, extra_kind: i32 } |self, s| {
        s.write_u8(self.account_attribute).write_i32(self.extra_kind);
    }
);

sc_packet!(
    /// `SCDeclarationFailureReasonPacket(errorMessage, param)` (`sub_3C412C50`:
    /// `i16 errorMessage, i32 param`).
    SCDeclarationFailureReasonPacket { error_message: i16, param: i32 } |self, s| {
        s.write_i16(self.error_message).write_i32(self.param);
    }
);

sc_packet!(
    /// `SCSetExpeditionProtectDatePacket(date)` (`sub_3C4CC3B0`: `u64 date`).
    SCSetExpeditionProtectDatePacket { date: u64 } |self, s| {
        s.write_u64(self.date);
    }
);

/// `MouldEntry` (`sub_3C489280`): `u32 type, u64 started`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MouldEntry {
    pub type_: u32,
    pub started: u64,
}

sc_packet!(
    /// `SCMouldListPacket(entries)` (`sub_3C4BDB30`: `i32 count≤128`, then
    /// `count × (u32 type, u64 started)` via `sub_3C489280`).
    SCMouldListPacket { entries: Vec<MouldEntry> } |self, s| {
        let count = self.entries.len().min(128);
        s.write_i32(count as i32);
        for e in self.entries.iter().take(128) {
            s.write_u32(e.type_).write_u64(e.started);
        }
    }
);

/// `SpecialtyGoodsEntry` (`sub_3C48C850`): `u32 type, i32 refund,
/// i32 noEventRefund, i32 ratio, i32 stock, bool canProduce, u8 currency, u8 type`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpecialtyGoodsEntry {
    pub type_: u32,
    pub refund: i32,
    pub no_event_refund: i32,
    pub ratio: i32,
    pub stock: i32,
    pub can_produce: bool,
    pub currency: u8,
    pub type2: u8,
}

sc_packet!(
    /// `SCSpecialtyGoodsListPacket(isBegin, isEnd, entries)` (`sub_3C4C7CF0`:
    /// `i32 count≤20, bool isBegin, bool isEnd`, then entries via `sub_3C48C850`).
    SCSpecialtyGoodsListPacket {
        is_begin: bool,
        is_end: bool,
        entries: Vec<SpecialtyGoodsEntry>,
    } |self, s| {
        let count = self.entries.len().min(20);
        s.write_i32(count as i32)
            .write_bool(self.is_begin)
            .write_bool(self.is_end);
        for e in self.entries.iter().take(20) {
            s.write_u32(e.type_)
                .write_i32(e.refund)
                .write_i32(e.no_event_refund)
                .write_i32(e.ratio)
                .write_i32(e.stock)
                .write_bool(e.can_produce)
                .write_u8(e.currency)
                .write_u8(e.type2);
        }
    }
);

/// `SpecialtyRecordEntry` (`sub_3C489350`): `i32 ratio, u64 recorded`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpecialtyRecordEntry {
    pub ratio: i32,
    pub recorded: u64,
}

sc_packet!(
    /// `SCSpecialtyRecordsPacket(type, type, records)` (`sub_3C4CD150`:
    /// `u16 type, u32 type, i32 count≤256`, then entries via `sub_3C489350`).
    SCSpecialtyRecordsPacket {
        type1: u16,
        type2: u32,
        records: Vec<SpecialtyRecordEntry>,
    } |self, s| {
        let count = self.records.len().min(256);
        s.write_u16(self.type1)
            .write_u32(self.type2)
            .write_i32(count as i32);
        for r in self.records.iter().take(256) {
            s.write_i32(r.ratio).write_u64(r.recorded);
        }
    }
);

sc_packet!(
    /// `SCAboxBlessUthstinApplyStatsPacket(unitId, bResult, stats[5])`
    /// (`sub_3C40E520`: `BC unitId, bool bResult, i32×5 stats`).
    SCAboxBlessUthstinApplyStatsPacket { unit_id: u32, b_result: bool, stats: [i32; 5] }
    |self, s| {
        s.write_bc(self.unit_id).write_bool(self.b_result);
        for v in self.stats {
            s.write_i32(v);
        }
    }
);

sc_packet!(
    /// `SCHighAbilityExpChangedPacket(id, highAbility, ability, exp, errorMessage)`
    /// (`sub_3C419250`: `BC id, u8 highAbility, u8 ability, i32 exp, i16 errorMessage`).
    SCHighAbilityExpChangedPacket {
        id: u32,
        high_ability: u8,
        ability: u8,
        exp: i32,
        error_message: i16,
    } |self, s| {
        s.write_bc(self.id)
            .write_u8(self.high_ability)
            .write_u8(self.ability)
            .write_i32(self.exp)
            .write_i16(self.error_message);
    }
);

sc_packet!(
    /// `SCHighAbilityLevelUpPacket(id, highAbility, ability)` (`sub_3C4193B0`:
    /// `BC id, u8 highAbility, u8 ability`).
    SCHighAbilityLevelUpPacket { id: u32, high_ability: u8, ability: u8 } |self, s| {
        s.write_bc(self.id)
            .write_u8(self.high_ability)
            .write_u8(self.ability);
    }
);

sc_packet!(
    /// `SCReportedSpammerPacket(errorMessage, targetName)` (`sub_3C4C4BF0`:
    /// `i16 errorMessage, string targetName`).
    SCReportedSpammerPacket { error_message: i16, target_name: String } |self, s| {
        s.write_i16(self.error_message).write_str(&self.target_name);
    }
);

sc_packet!(
    /// `SCMouldAskedPacket(type)` (`sub_3C086CC0`: `u32 type`).
    SCMouldAskedPacket { type_: u32 } |self, s| {
        s.write_u32(self.type_);
    }
);

sc_packet!(
    /// `SCRepreSentCharacterPacket` (`nullsub_1`: empty body).
    SCRepreSentCharacterPacket {} |self, s| {}
);

sc_packet!(
    /// `SCPremiumBonusListPacket(pbid, type, bcount)` (`sub_3C4C3170`:
    /// `i32 pbid, u32 type, i32 bcount`).
    SCPremiumBonusListPacket { pbid: i32, type_: u32, bcount: i32 } |self, s| {
        s.write_i32(self.pbid)
            .write_u32(self.type_)
            .write_i32(self.bcount);
    }
);

sc_packet!(
    /// `SCPremiumServiceBuyCountPacket(pids[10], buyCounts[10])` (`sub_3C4C3270`: ten `i32`
    /// product ids followed by ten `i32` buy counts).
    SCPremiumServiceBuyCountPacket { pids: [i32; 10], buy_counts: [i32; 10] } |self, s| {
        for &pid in &self.pids {
            s.write_i32(pid);
        }
        for &count in &self.buy_counts {
            s.write_i32(count);
        }
    }
);

sc_packet!(
    /// `SCSysIndunIndexPacket(zoneId, instanceId, instanceIndex)` (`sub_3C4CD4B0`:
    /// `i32 zoneId, u32 instanceId, i32 instanceIndex`).
    SCSysIndunIndexPacket { zone_id: i32, instance_id: u32, instance_index: i32 } |self, s| {
        s.write_i32(self.zone_id)
            .write_u32(self.instance_id)
            .write_i32(self.instance_index);
    }
);

/// One `SCSysIndunStatPacket` entry: `i32 idx, u32 instId, i32 restrict, i32 current`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SysIndunStatEntry {
    pub idx: i32,
    pub inst_id: u32,
    pub restrict: i32,
    pub current: i32,
}

sc_packet!(
    /// `SCSysIndunStatPacket(type, entries)` (`sub_3C4C7EC0`: `u32 type, i32 count≤32`, then
    /// per entry `i32 idx, u32 instId, i32 restrict, i32 current`).
    SCSysIndunStatPacket { type_: u32, entries: Vec<SysIndunStatEntry> } |self, s| {
        let count = self.entries.len().min(32);
        s.write_u32(self.type_).write_i32(count as i32);
        for e in self.entries.iter().take(32) {
            s.write_i32(e.idx)
                .write_u32(e.inst_id)
                .write_i32(e.restrict)
                .write_i32(e.current);
        }
    }
);

/// One `SCGachaLootPackItemLogPacket` entry: `i32 galpId, i32 lastRound`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GachaLogEntry {
    pub galp_id: i32,
    pub last_round: i32,
}

sc_packet!(
    /// `SCGachaLootPackItemLogPacket(count, glpId, totalCount, entries)` (`sub_3C41CDC0`:
    /// `i32 count≤10, i32 glpId, i32 totalCount`, then per entry `i32 galpId, i32 lastRound`).
    SCGachaLootPackItemLogPacket {
        glp_id: i32,
        total_count: i32,
        entries: Vec<GachaLogEntry>,
    } |self, s| {
        let count = self.entries.len().min(10);
        s.write_i32(count as i32)
            .write_i32(self.glp_id)
            .write_i32(self.total_count);
        for e in self.entries.iter().take(10) {
            s.write_i32(e.galp_id).write_i32(e.last_round);
        }
    }
);

sc_packet!(
    /// `SCMonitorNpcSpawnedPacket(type, spawned)` (`sub_3C4BDAE0`: `u32 type, bool spawned`).
    SCMonitorNpcSpawnedPacket { type_: u32, spawned: bool } |self, s| {
        s.write_u32(self.type_).write_bool(self.spawned);
    }
);

sc_packet!(
    /// `SCSpawnedMonitorNpcsPacket(count, types)` (`sub_3C4CCFD0`: `u16 count`, then
    /// `count × u32 type`).
    SCSpawnedMonitorNpcsPacket { types: Vec<u32> } |self, s| {
        let count = self.types.len().min(u16::MAX as usize);
        s.write_u16(count as u16);
        for &t in self.types.iter().take(count) {
            s.write_u32(t);
        }
    }
);

sc_packet!(
    /// `SCSuspectGoingBotTrialPacket(type, type, kicked)` (`sub_3C4CD400`:
    /// `u32 type, u32 type, bool kicked`).
    SCSuspectGoingBotTrialPacket { type1: u32, type2: u32, kicked: bool } |self, s| {
        s.write_u32(self.type1)
            .write_u32(self.type2)
            .write_bool(self.kicked);
    }
);

sc_packet!(
    /// `SCUnitEquipmentsRndAttrUnitModifierAvtivateChangedPacket(flags)`
    /// (`sub_3C4D4A30`: one `u32 flags` bitfield of 29 boolean slots).
    SCUnitEquipmentsRndAttrUnitModifierAvtivateChangedPacket { flags: u32 } |self, s| {
        s.write_u32(self.flags);
    }
);

sc_packet!(
    /// `SCBossTelescopeToggledPacket(on, range)` (`sub_3C410590`: `bool on, f32 range`).
    SCBossTelescopeToggledPacket { on: bool, range: f32 } |self, s| {
        s.write_bool(self.on).write_f32(self.range);
    }
);

/// `BossTelescopeUnit` (`sub_3C48CDC0`): `BC id, u32 type, 3×f32 position, string name`.
#[derive(Debug, Clone, PartialEq)]
pub struct BossTelescopeUnit {
    pub id: u32,
    pub type_: u32,
    pub pos: [f32; 3],
    pub name: String,
}

sc_packet!(
    /// `SCBossTelescopeUnitsPacket(last, units)` (`sub_3C4105E0`: `bool last,
    /// u8 count≤10`, then `count × BossTelescopeUnit`).
    SCBossTelescopeUnitsPacket { last: bool, units: Vec<BossTelescopeUnit> } |self, s| {
        let count = self.units.len().min(10);
        s.write_bool(self.last).write_u8(count as u8);
        for u in self.units.iter().take(10) {
            s.write_bc(u.id)
                .write_u32(u.type_)
                .write_position(u.pos[0], u.pos[1], u.pos[2])
                .write_str(&u.name);
        }
    }
);

sc_packet!(
    /// `SCDisarmamentChangedPacket(unitId, useDisarmament, disarmaments[4])`
    /// (`sub_3C413800`: `BC unitId, bool useDisarmament, u8×4`; the `vtable +40/+48`
    /// hooks are `return 1`/`nullsub_1` in `XlNetInputSerialize`).
    SCDisarmamentChangedPacket {
        unit_id: u32,
        use_disarmament: bool,
        disarmaments: [u8; 4],
    } |self, s| {
        s.write_bc(self.unit_id).write_bool(self.use_disarmament);
        for v in self.disarmaments {
            s.write_u8(v);
        }
    }
);

sc_packet!(
    /// `SCGlideBuffRemovedPacket(unitId, type, position)` (`sub_3C4178C0`:
    /// `BC unitId, u32 type, packed position via sub_3C4EE460`; the `vtable +40/+48`
    /// hooks are `return 1`/`nullsub_1`).
    SCGlideBuffRemovedPacket { unit_id: u32, type_: u32, position: [f32; 3] } |self, s| {
        s.write_bc(self.unit_id)
            .write_u32(self.type_)
            .write_position(self.position[0], self.position[1], self.position[2]);
    }
);

/// `EmblemData` (`sub_3C87F330`): `u64 type, i32 size (bytes clamped to 3072), bytes, u64 modified`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EmblemData {
    pub type_: u64,
    pub emblem: Vec<u8>,
    pub modified: u64,
}

fn write_emblem(s: &mut PacketStream, e: &EmblemData) {
    let size = e.emblem.len().min(3072);
    s.write_u64(e.type_).write_i32(size as i32);
    if size > 0 {
        s.write_raw(&e.emblem[..size]);
    }
    s.write_u64(e.modified);
}

sc_packet!(
    /// `SCEmblemUploadedPacket(success, emblem)` (`sub_3C4142F0`: `bool success`, then
    /// `EmblemData` via `sub_3C87F330`).
    SCEmblemUploadedPacket { success: bool, emblem: EmblemData } |self, s| {
        s.write_bool(self.success);
        write_emblem(s, &self.emblem);
    }
);

sc_packet!(
    /// `SCEmblemDownloadedPacket(emblem)` (`sub_3C4142E0`: `EmblemData` via `sub_3C87F330`).
    SCEmblemDownloadedPacket { emblem: EmblemData } |self, s| {
        write_emblem(s, &self.emblem);
    }
);

/// `SCGachaLootPackItemResultPacket(errorMessage, count, itemCount, finish, items)` from
/// `sub_3C44EC10`: always `i16 errorMessage`; when zero, `i32 count, i32 itemCount≤15,
/// bool finish`, then `itemCount × Item`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCGachaLootPackItemResultPacket {
    pub error_message: i16,
    pub count: i32,
    pub item_count: i32,
    pub finish: bool,
    pub items: Vec<Item>,
}
packet_def!(
    SCGachaLootPackItemResultPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCGachaLootPackItemResultPacket
);
impl Marshal for SCGachaLootPackItemResultPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i16(self.error_message);
        if self.error_message == 0 {
            let item_count = self.items.len().min(15) as i32;
            s.write_i32(self.count)
                .write_i32(item_count)
                .write_bool(self.finish);
            for item in self.items.iter().take(15) {
                item.write(s);
            }
        }
    }
}

sc_packet!(
    /// `SCBalanceLevelChangedPacket(unitId, balance)` (`sub_3C40FAA0`): optional
    /// `BC unitId` gated by `vtable +40` (the 3.5 `XlNetInputSerialize` always returns 1),
    /// then `u8 balance`.
    SCBalanceLevelChangedPacket { unit_id: u32, balance: u8 } |self, s| {
        s.write_bc(self.unit_id).write_u8(self.balance);
    }
);

sc_packet!(
    /// `SCBombUpdatedPacket(bombId)` (`sub_3C410480`): optional `BC bombId` gated by
    /// `vtable +40` (the 3.5 `XlNetInputSerialize` always returns 1).
    SCBombUpdatedPacket { bomb_id: u32 } |self, s| {
        s.write_bc(self.bomb_id);
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::systems::social::packets::body;

    #[test]
    fn misc_sc_bodies_match_x2game_serializers() {
        assert_eq!(
            body(&SCAccountAttributeRemovedPacket {
                account_attribute: 1,
                extra_kind: -2,
            }),
            vec![1, 0xfe, 0xff, 0xff, 0xff]
        );
        assert_eq!(
            body(&SCDeclarationFailureReasonPacket {
                error_message: -3,
                param: 4,
            }),
            vec![0xfd, 0xff, 4, 0, 0, 0]
        );
        assert_eq!(
            body(&SCSetExpeditionProtectDatePacket {
                date: 0x0102_0304_0506_0708
            }),
            0x0102_0304_0506_0708u64.to_le_bytes()
        );

        let mut want = Vec::new();
        for v in 1..=10i32 {
            want.extend_from_slice(&v.to_le_bytes());
        }
        for v in 11..=20i32 {
            want.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(
            body(&SCPremiumServiceBuyCountPacket {
                pids: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
                buy_counts: [11, 12, 13, 14, 15, 16, 17, 18, 19, 20],
            }),
            want
        );
        let mut want = (-1i32).to_le_bytes().to_vec();
        want.extend_from_slice(&3u32.to_le_bytes());
        want.extend_from_slice(&(-4i32).to_le_bytes());
        assert_eq!(
            body(&SCPremiumBonusListPacket {
                pbid: -1,
                type_: 3,
                bcount: -4,
            }),
            want
        );
        let mut want = (-5i16).to_le_bytes().to_vec();
        want.extend_from_slice(&[1, 0, b'S']);
        assert_eq!(
            body(&SCReportedSpammerPacket {
                error_message: -5,
                target_name: "S".into(),
            }),
            want
        );
        assert_eq!(body(&SCMouldAskedPacket { type_: 7 }), 7u32.to_le_bytes());
        assert!(body(&SCRepreSentCharacterPacket {}).is_empty());

        let mut want = vec![3, 2, 1, 1];
        for v in [1i32, -2, 3, -4, 5] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(
            body(&SCAboxBlessUthstinApplyStatsPacket {
                unit_id: 0x010203,
                b_result: true,
                stats: [1, -2, 3, -4, 5],
            }),
            want
        );

        let mut want = vec![3, 2, 1, 4, 5];
        want.extend_from_slice(&(-6i32).to_le_bytes());
        want.extend_from_slice(&(-7i16).to_le_bytes());
        assert_eq!(
            body(&SCHighAbilityExpChangedPacket {
                id: 0x010203,
                high_ability: 4,
                ability: 5,
                exp: -6,
                error_message: -7,
            }),
            want
        );
        assert_eq!(
            body(&SCHighAbilityLevelUpPacket {
                id: 0x010203,
                high_ability: 4,
                ability: 5,
            }),
            vec![3, 2, 1, 4, 5]
        );

        let m = MouldEntry {
            type_: 9,
            started: 0x0102_0304_0506_0708,
        };
        let mut want = 2i32.to_le_bytes().to_vec();
        for _ in 0..2 {
            want.extend_from_slice(&9u32.to_le_bytes());
            want.extend_from_slice(&0x0102_0304_0506_0708u64.to_le_bytes());
        }
        assert_eq!(
            body(&SCMouldListPacket {
                entries: vec![m, m]
            }),
            want
        );
        let capped = body(&SCMouldListPacket {
            entries: vec![m; 129],
        });
        assert_eq!(&capped[..4], &128i32.to_le_bytes());
        assert_eq!(capped.len(), 4 + 128 * 12);

        let goods = SpecialtyGoodsEntry {
            type_: 1,
            refund: -2,
            no_event_refund: 3,
            ratio: -4,
            stock: 5,
            can_produce: true,
            currency: 6,
            type2: 7,
        };
        let mut want = 1i32.to_le_bytes().to_vec();
        want.extend_from_slice(&[1, 0]);
        want.extend_from_slice(&1u32.to_le_bytes());
        want.extend_from_slice(&(-2i32).to_le_bytes());
        want.extend_from_slice(&3i32.to_le_bytes());
        want.extend_from_slice(&(-4i32).to_le_bytes());
        want.extend_from_slice(&5i32.to_le_bytes());
        want.extend_from_slice(&[1, 6, 7]);
        assert_eq!(
            body(&SCSpecialtyGoodsListPacket {
                is_begin: true,
                is_end: false,
                entries: vec![goods],
            }),
            want
        );
        let capped = body(&SCSpecialtyGoodsListPacket {
            is_begin: true,
            is_end: false,
            entries: vec![goods; 21],
        });
        assert_eq!(&capped[..4], &20i32.to_le_bytes());
        assert_eq!(capped.len(), 4 + 2 + 20 * 23);

        let rec = SpecialtyRecordEntry {
            ratio: -1,
            recorded: 0x1112_1314_1516_1718,
        };
        let mut want = 0x0102u16.to_le_bytes().to_vec();
        want.extend_from_slice(&0x1122_3344u32.to_le_bytes());
        want.extend_from_slice(&2i32.to_le_bytes());
        for _ in 0..2 {
            want.extend_from_slice(&(-1i32).to_le_bytes());
            want.extend_from_slice(&0x1112_1314_1516_1718u64.to_le_bytes());
        }
        assert_eq!(
            body(&SCSpecialtyRecordsPacket {
                type1: 0x0102,
                type2: 0x1122_3344,
                records: vec![rec, rec],
            }),
            want
        );
        let capped = body(&SCSpecialtyRecordsPacket {
            type1: 1,
            type2: 2,
            records: vec![rec; 257],
        });
        assert_eq!(&capped[6..10], &256i32.to_le_bytes());
        assert_eq!(capped.len(), 10 + 256 * 12);

        let mut want = 5i32.to_le_bytes().to_vec();
        want.extend_from_slice(&0x1122_3344u32.to_le_bytes());
        want.extend_from_slice(&(-6i32).to_le_bytes());
        assert_eq!(
            body(&SCSysIndunIndexPacket {
                zone_id: 5,
                instance_id: 0x1122_3344,
                instance_index: -6,
            }),
            want
        );

        let e = SysIndunStatEntry {
            idx: 1,
            inst_id: 2,
            restrict: -3,
            current: 4,
        };
        let mut want = 7u32.to_le_bytes().to_vec();
        want.extend_from_slice(&2i32.to_le_bytes());
        for _ in 0..2 {
            want.extend_from_slice(&1i32.to_le_bytes());
            want.extend_from_slice(&2u32.to_le_bytes());
            want.extend_from_slice(&(-3i32).to_le_bytes());
            want.extend_from_slice(&4i32.to_le_bytes());
        }
        assert_eq!(
            body(&SCSysIndunStatPacket {
                type_: 7,
                entries: vec![e, e],
            }),
            want
        );
        let capped = body(&SCSysIndunStatPacket {
            type_: 7,
            entries: vec![e; 33],
        });
        assert_eq!(&capped[4..8], &32i32.to_le_bytes());
        assert_eq!(capped.len(), 8 + 32 * 16);

        let log = GachaLogEntry {
            galp_id: 5,
            last_round: -6,
        };
        let mut want = 2i32.to_le_bytes().to_vec();
        want.extend_from_slice(&8i32.to_le_bytes());
        want.extend_from_slice(&9i32.to_le_bytes());
        for _ in 0..2 {
            want.extend_from_slice(&5i32.to_le_bytes());
            want.extend_from_slice(&(-6i32).to_le_bytes());
        }
        assert_eq!(
            body(&SCGachaLootPackItemLogPacket {
                glp_id: 8,
                total_count: 9,
                entries: vec![log, log],
            }),
            want
        );
        let capped = body(&SCGachaLootPackItemLogPacket {
            glp_id: 8,
            total_count: 9,
            entries: vec![log; 11],
        });
        assert_eq!(&capped[..4], &10i32.to_le_bytes());
        assert_eq!(capped.len(), 12 + 10 * 8);

        assert_eq!(
            body(&SCGachaLootPackItemResultPacket {
                error_message: -1,
                count: 1,
                item_count: 1,
                finish: true,
                items: Vec::new(),
            }),
            vec![0xff, 0xff]
        );
        let mut want = vec![0, 0];
        want.extend_from_slice(&3i32.to_le_bytes());
        want.extend_from_slice(&0i32.to_le_bytes());
        want.push(1);
        assert_eq!(
            body(&SCGachaLootPackItemResultPacket {
                error_message: 0,
                count: 3,
                item_count: 0,
                finish: true,
                items: Vec::new(),
            }),
            want
        );

        let emblem = EmblemData {
            type_: 0x0102_0304_0506_0708,
            emblem: vec![1, 2, 3],
            modified: 0x1112_1314_1516_1718,
        };
        let mut want = 0x0102_0304_0506_0708u64.to_le_bytes().to_vec();
        want.extend_from_slice(&3i32.to_le_bytes());
        want.extend_from_slice(&[1, 2, 3]);
        want.extend_from_slice(&0x1112_1314_1516_1718u64.to_le_bytes());
        assert_eq!(
            body(&SCEmblemDownloadedPacket {
                emblem: emblem.clone()
            }),
            want
        );
        let mut up = vec![1];
        up.extend_from_slice(&want);
        assert_eq!(
            body(&SCEmblemUploadedPacket {
                success: true,
                emblem: emblem.clone(),
            }),
            up
        );
        let capped = body(&SCEmblemDownloadedPacket {
            emblem: EmblemData {
                emblem: vec![9; 3073],
                ..emblem
            },
        });
        assert_eq!(&capped[8..12], &3072i32.to_le_bytes());
        assert_eq!(capped.len(), 8 + 4 + 3072 + 8);

        let mut want = 0x1122_3344u32.to_le_bytes().to_vec();
        want.push(1);
        assert_eq!(
            body(&SCMonitorNpcSpawnedPacket {
                type_: 0x1122_3344,
                spawned: true,
            }),
            want
        );
        let mut want = 2u16.to_le_bytes().to_vec();
        want.extend_from_slice(&5u32.to_le_bytes());
        want.extend_from_slice(&6u32.to_le_bytes());
        assert_eq!(
            body(&SCSpawnedMonitorNpcsPacket { types: vec![5, 6] }),
            want
        );
        let mut want = 7u32.to_le_bytes().to_vec();
        want.extend_from_slice(&8u32.to_le_bytes());
        want.push(1);
        assert_eq!(
            body(&SCSuspectGoingBotTrialPacket {
                type1: 7,
                type2: 8,
                kicked: true,
            }),
            want
        );
        assert_eq!(
            body(&SCUnitEquipmentsRndAttrUnitModifierAvtivateChangedPacket { flags: 0x1234_5678 }),
            0x1234_5678u32.to_le_bytes()
        );
        let mut want = vec![1];
        want.extend_from_slice(&1.5f32.to_le_bytes());
        assert_eq!(
            body(&SCBossTelescopeToggledPacket {
                on: true,
                range: 1.5,
            }),
            want
        );

        let unit = BossTelescopeUnit {
            id: 0x010203,
            type_: 0x1122_3344,
            pos: [1.0, 2.5, -3.0],
            name: "U".into(),
        };
        let mut want = vec![1, 1, 3, 2, 1];
        want.extend_from_slice(&0x1122_3344u32.to_le_bytes());
        let mut pos = PacketStream::new();
        pos.write_position(1.0, 2.5, -3.0);
        want.extend_from_slice(pos.as_bytes());
        want.extend_from_slice(&[1, 0, b'U']);
        assert_eq!(
            body(&SCBossTelescopeUnitsPacket {
                last: true,
                units: vec![unit.clone()],
            }),
            want
        );
        let capped = body(&SCBossTelescopeUnitsPacket {
            last: false,
            units: vec![unit; 11],
        });
        assert_eq!(capped[1], 10);
        assert_eq!(capped.len(), 2 + 10 * (3 + 4 + 9 + 3));

        let mut want = vec![3, 2, 1, 1, 9, 8, 7, 6];
        assert_eq!(
            body(&SCDisarmamentChangedPacket {
                unit_id: 0x010203,
                use_disarmament: true,
                disarmaments: [9, 8, 7, 6],
            }),
            want
        );
        want.clear();
        want.extend_from_slice(&[3, 2, 1]);
        want.extend_from_slice(&0x1122_3344u32.to_le_bytes());
        let mut pos = PacketStream::new();
        pos.write_position(1.0, 2.5, -3.0);
        want.extend_from_slice(pos.as_bytes());
        assert_eq!(
            body(&SCGlideBuffRemovedPacket {
                unit_id: 0x010203,
                type_: 0x1122_3344,
                position: [1.0, 2.5, -3.0],
            }),
            want
        );

        assert_eq!(
            body(&SCBalanceLevelChangedPacket {
                unit_id: 0x010203,
                balance: 7,
            }),
            vec![3, 2, 1, 7]
        );
        assert_eq!(
            body(&SCBombUpdatedPacket { bomb_id: 0x112233 }),
            vec![0x33, 0x22, 0x11]
        );
    }
}
