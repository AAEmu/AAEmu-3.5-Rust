//! S->C packets of the skills subsystem (`AAEmu.Game.Core.Packets.G2C`), all level 1, plus
//! `CompressedGamePackets` (the level-4 `DD04` batch). Field order and widths follow the 1.2 C#
//! `Write`. `SCUnitPointsPacket` / `SCTargetChangedPacket` live in `packets::world*`.

use aaemu_commons::{Marshal, PacketStream};

use crate::net::packet::{PacketDef, ServerPacket, LEVEL_ENCRYPTED};
use crate::opcodes::sc;
use crate::packets::packet_def;

use super::types::{
    CastAction, HealHitType, HealType, KillReason, PlotObject, SkillCastTarget, SkillCaster,
    SkillHitType, SkillObject,
};

/// `SCSkillStartedPacket` (`ExtraDataFlags`: 1 = byte (`SkillResult`), 2 = ushort, 4 = uint).
#[derive(Debug, Clone, PartialEq)]
pub struct SCSkillStartedPacket {
    pub id: u32,
    pub tl: u16,
    pub caster: SkillCaster,
    pub target: SkillCastTarget,
    pub skill_object: SkillObject,
    pub real_cast_time_div10: u16,
    pub base_cast_time_div10: u16,
    pub cast_synergy: u8,
    pub extra_flags: u8,
    pub extra_byte: u8,
    pub extra_ushort: u16,
    pub extra_uint: u32,
}
packet_def!(
    SCSkillStartedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSkillStartedPacket
);
impl SCSkillStartedPacket {
    pub fn new(
        id: u32,
        tl: u16,
        caster: SkillCaster,
        target: SkillCastTarget,
        skill_object: SkillObject,
    ) -> Self {
        Self {
            id,
            tl,
            caster,
            target,
            skill_object,
            real_cast_time_div10: 0,
            base_cast_time_div10: 0,
            cast_synergy: 0,
            extra_flags: 0,
            extra_byte: 0,
            extra_ushort: 0,
            extra_uint: 0,
        }
    }

    /// `SetSkillResult`.
    pub fn set_skill_result(&mut self, result: u8) -> &mut Self {
        if result != 0 {
            self.extra_flags |= 1;
        } else {
            self.extra_flags &= !1;
        }
        self.extra_byte = result;
        self
    }

    /// `SetResultUShort`.
    pub fn set_result_ushort(&mut self, v: u16) -> &mut Self {
        if v != 0 {
            self.extra_flags |= 2;
        } else {
            self.extra_flags &= !2;
        }
        self.extra_ushort = v;
        self
    }

    /// `SetResultUInt`.
    pub fn set_result_uint(&mut self, v: u32) -> &mut Self {
        if v != 0 {
            self.extra_flags |= 4;
        } else {
            self.extra_flags &= !4;
        }
        self.extra_uint = v;
        self
    }
}
impl Marshal for SCSkillStartedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.id).write_u16(self.tl);
        self.caster.write(s);
        self.target.write(s);
        self.skill_object.write(s);
        s.write_u16(self.real_cast_time_div10)
            .write_u16(self.base_cast_time_div10)
            .write_u8(self.cast_synergy)
            .write_u8(self.extra_flags);
        if self.extra_flags & 1 != 0 {
            s.write_u8(self.extra_byte);
        }
        if self.extra_flags & 2 != 0 {
            s.write_u16(self.extra_ushort);
        }
        if self.extra_flags & 4 != 0 {
            s.write_u32(self.extra_uint);
        }
    }
}

/// r208022 SkillStarted (0x7da290) and SkillFired (0x7da390) use the same
/// unsigned, 10 ms duration codec at RVA 0x7c2160 as plot events.
pub(super) fn wire_duration_div10(duration_ms: i32) -> u16 {
    (duration_ms / 10).clamp(0, i32::from(u16::MAX)) as u16
}

/// The fired packet's delay and channel fields keep the server's long-standing 100 ms bias
/// (`ms / 10 + 10`). The client codec has no bias of its own, and whether native servers
/// added one is unverified, so this keeps the client timing unchanged and only stops the
/// value from wrapping.
fn wire_fired_duration_div10(duration_ms: i32) -> u16 {
    (duration_ms / 10)
        .saturating_add(10)
        .clamp(0, i32::from(u16::MAX)) as u16
}

/// `SCSkillFiredPacket`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCSkillFiredPacket {
    pub id: u32,
    pub tl: u16,
    pub caster: SkillCaster,
    pub target: SkillCastTarget,
    pub skill_object: SkillObject,
    pub computed_delay: i32,
    /// `Skill.Template.ChannelingTime`.
    pub channeling_time: i32,
    /// `FireAnimId` (default: the template's `FireAnim?.Id`).
    pub fire_anim_id: u32,
}
packet_def!(
    SCSkillFiredPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSkillFiredPacket
);
impl Marshal for SCSkillFiredPacket {
    fn write(&self, s: &mut PacketStream) {
        // 3.5 client `sub_3C4CEC90`: `sid` (tl u16) first, then caster / target / skill object.
        // The skill id is not a prefix; it travels in the trailing two-field PISC group together
        // with the fire animation id.
        s.write_u16(self.tl);
        self.caster.write(s);
        self.target.write(s);
        self.skill_object.write(s);
        s.write_u16(wire_fired_duration_div10(self.computed_delay))
            .write_u16(wire_fired_duration_div10(self.channeling_time))
            .write_u8(0) // f: extra-data flags
            .write_pisc(&[i64::from(self.id), i64::from(self.fire_anim_id)])
            .write_u8(0); // flag
    }
}

/// Test-only decoder for the 3.5 `SCSkillFiredPacket` body (`sub_3C4CEC90`).
#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    #[derive(Debug, Clone, PartialEq)]
    pub(crate) struct DecodedSkillFired {
        pub id: u32,
        pub tl: u16,
        pub caster: SkillCaster,
        pub target: SkillCastTarget,
        pub skill_object: SkillObject,
        /// Raw wire delay (`ms / 10 + 10`).
        pub delay: u16,
        /// Raw wire channeling time (`ms / 10 + 10`).
        pub channel: u16,
        pub fire_anim_id: u32,
    }

    pub(crate) fn decode_skill_fired(body: &[u8]) -> Option<DecodedSkillFired> {
        let mut s = PacketStream::from_bytes(body.to_vec());
        let tl = s.read_u16().ok()?;
        let caster = SkillCaster::read(s.read_u8().ok()?, &mut s).ok()?;
        let target = SkillCastTarget::read(s.read_u8().ok()?, &mut s).ok()?;
        let skill_object = SkillObject::read(s.read_u8().ok()?, &mut s).ok()?;
        let delay = s.read_u16().ok()?;
        let channel = s.read_u16().ok()?;
        if s.read_u8().ok()? != 0 {
            return None; // no optional extra-data payload is ever emitted
        }
        let pisc = s.read_pisc(2).ok()?;
        let flag = s.read_u8().ok()?;
        if flag != 0 || s.remaining() != 0 {
            return None;
        }
        Some(DecodedSkillFired {
            id: pisc[0] as u32,
            tl,
            caster,
            target,
            skill_object,
            delay,
            channel,
            fire_anim_id: pisc[1] as u32,
        })
    }
}

/// `SCSkillEndedPacket(tlId)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCSkillEndedPacket {
    pub tl: u16,
}
packet_def!(
    SCSkillEndedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSkillEndedPacket
);
impl Marshal for SCSkillEndedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.tl);
    }
}

/// `SCSkillStoppedPacket(unitObjId, skillId)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCSkillStoppedPacket {
    pub obj_id: u32,
    pub skill_id: u32,
}
packet_def!(
    SCSkillStoppedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSkillStoppedPacket
);
impl Marshal for SCSkillStoppedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id).write_u32(self.skill_id);
    }
}

/// `SCCastingStoppedPacket(tlId, duration)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCCastingStoppedPacket {
    pub tl: u16,
    pub duration: u32,
}
packet_def!(
    SCCastingStoppedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCastingStoppedPacket
);
impl Marshal for SCCastingStoppedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.tl).write_u32(self.duration);
    }
}

/// Extends the direct skill timeline or the plot timeline named in the packet.
/// r208022 dispatches them to RVAs 0x3a5760 and 0x39c520; zero leaves that timeline absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCCastingDelayedPacket {
    pub tl: u16,
    pub plot_tl: u16,
    pub delay: u32,
}
packet_def!(
    SCCastingDelayedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCastingDelayedPacket
);
impl Marshal for SCCastingDelayedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.tl)
            .write_u16(self.plot_tl)
            .write_u32(self.delay);
    }
}

/// `SCBuffCreatedPacket(buff)`: the fields the C# reads from the live `Buff`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCBuffCreatedPacket {
    pub skill_caster: SkillCaster,
    /// `Caster?.Id ?? 0`.
    pub caster_id: u32,
    pub owner_obj_id: u32,
    pub index: u32,
    pub buff_id: u32,
    /// `Caster?.Level ?? 1`.
    pub caster_level: u8,
    pub ab_level: u32,
    /// `Skill.Template.Id` when the skill's toggle buff is this buff, else 0.
    pub skill_id: u32,
    /// `Buff.Stack` (3.5 `stack` after `skillId`, before the `WriteData` bitfield).
    pub stack: i32,
    pub charge: i32,
    pub duration: i32,
    /// `Template.Tick`.
    pub tick: f64,
}
packet_def!(
    SCBuffCreatedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCBuffCreatedPacket
);
impl Marshal for SCBuffCreatedPacket {
    fn write(&self, s: &mut PacketStream) {
        self.skill_caster.write(s);
        s.write_u32(self.caster_id)
            .write_bc(self.owner_obj_id)
            .write_u32(self.index)
            .write_u32(self.buff_id)
            .write_u8(self.caster_level)
            .write_i16(self.ab_level as i16)
            .write_u32(self.skill_id)
            .write_i32(self.stack);
        // Buff.WriteData: WritePisc(Charge, Duration / 10, 0, (long)(Template.Tick / 10))
        s.write_pisc(&[
            i64::from(self.charge),
            i64::from(self.duration / 10),
            0,
            (self.tick / 10.0) as i64,
        ]);
    }
}

/// `SCBuffUpdatedPacket(objId, index, stack, charged)` (opcode 0x0b9).
///
/// The C# 1.2 server had only the opcode constant (`SCOffsets.cs:183`), no packet type or
/// caller. The layout is from the 1.2 client's serializer `FUN_397c63f0`
/// (`D:/aa-re/client12/out-x2game/x2game.dll.c:1721165`): BC3 unit object id, u32 buff
/// instance index (named `buffId` by the client), i32 `stack`, i32 `charged` — 15 bytes. The
/// client handler `0x391d5f20` fires Lua `OnBuffUpdated` (analysis:
/// `D:/aaemu-client/wt/tps/docs/aa-net.md:7185-7187`). `charge` is the live `Buff.Charge`
/// (`charged` on the wire). `stack` is sent as 1, as the C# `SCUnitStatePacket.WriteBuff`
/// wrote it; the 1.2 meaning of that field is not verified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCBuffUpdatedPacket {
    pub obj_id: u32,
    pub index: u32,
    pub stack: i32,
    pub charge: i32,
}
packet_def!(
    SCBuffUpdatedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCBuffUpdatedPacket
);
impl Marshal for SCBuffUpdatedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id)
            .write_u32(self.index)
            .write_i32(self.stack)
            .write_i32(self.charge);
    }
}

/// `SCBuffRemovedPacket(objId, index)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCBuffRemovedPacket {
    pub obj_id: u32,
    pub index: u32,
}
packet_def!(
    SCBuffRemovedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCBuffRemovedPacket
);
impl Marshal for SCBuffRemovedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id).write_u32(self.index);
    }
}

/// `SCBuffLearnedPacket(objId, buffId)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCBuffLearnedPacket {
    pub obj_id: u32,
    pub buff_id: u32,
}
packet_def!(
    SCBuffLearnedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCBuffLearnedPacket
);
impl Marshal for SCBuffLearnedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id).write_u32(self.buff_id);
    }
}

/// `SCUnitDamagedPacket`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCUnitDamagedPacket {
    pub cast_action: CastAction,
    pub skill_caster: SkillCaster,
    pub caster_id: u32,
    pub target_id: u32,
    pub damage: i32,
    pub absorbed: i32,
    pub mana_burn: i32,
    pub holdable_id: u8,
    pub hit_type: SkillHitType,
    pub is_synergy: bool,
}
packet_def!(
    SCUnitDamagedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCUnitDamagedPacket
);
impl SCUnitDamagedPacket {
    pub fn new(
        cast_action: CastAction,
        skill_caster: SkillCaster,
        caster_id: u32,
        target_id: u32,
        damage: i32,
        absorbed: i32,
    ) -> Self {
        Self {
            cast_action,
            skill_caster,
            caster_id,
            target_id,
            damage,
            absorbed,
            mana_burn: 0,
            holdable_id: 0,
            hit_type: SkillHitType::Invalid,
            is_synergy: false,
        }
    }
}
impl Marshal for SCUnitDamagedPacket {
    fn write(&self, s: &mut PacketStream) {
        self.cast_action.write(s);
        self.skill_caster.write(s);
        s.write_bc(self.caster_id)
            .write_bc(self.target_id)
            .write_u8(0) // crimeState
            .write_pisc(&[i64::from(self.damage), i64::from(self.absorbed), 0])
            .write_pisc(&[0, 0, i64::from(self.mana_burn)])
            .write_u8(self.holdable_id)
            .write_u16(288 | self.hit_type as u16)
            .write_u8(0x01 | if self.is_synergy { 0x02 } else { 0 }) // flag
            .write_u8(1); // result
    }
}

/// `SCUnitHealedPacket`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCUnitHealedPacket {
    pub cast_action: CastAction,
    pub skill_caster: SkillCaster,
    pub target_id: u32,
    pub heal_type: HealType,
    pub heal_hit_type: HealHitType,
    pub value: i32,
}
packet_def!(
    SCUnitHealedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCUnitHealedPacket
);
impl Marshal for SCUnitHealedPacket {
    fn write(&self, s: &mut PacketStream) {
        self.cast_action.write(s);
        self.skill_caster.write(s);
        s.write_bc(self.target_id)
            .write_u8(self.heal_type as u8)
            .write_u8(self.heal_hit_type as u8)
            .write_i32(self.value)
            .write_i32(0) // o
            .write_bool(false) // c (3.5: the client reads this before `result`)
            .write_u8(1); // result
    }
}

/// Default `SCUnitDeathPacket` resurrection wait (3.5 `Unit.DoDie` / portal / slave ctor default).
pub const DEFAULT_RESURRECT_WAIT_MS: i32 = 15_000;
/// Default auto-resurrection wait of the 3.5 `SCUnitDeathPacket` constructor.
pub const DEFAULT_AUTO_RESURRECT_WAIT_MS: i32 = 75_000;
/// `CharacterCombat.AutoResurrectionWaitMs` in 3.5.
pub const CHARACTER_AUTO_RESURRECT_WAIT_MS: i32 = 300_000;

/// `SCUnitDeathPacket`; `killer` = (obj id, name) of a killer unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCUnitDeathPacket {
    pub obj_id: u32,
    pub kill_reason: KillReason,
    pub resurrect_wait_time: i32,
    /// 3.5 `AutoResurrectionWaitingTime` (`sub_3C4893A0`: second `u32` after the wait time).
    pub auto_resurrection_wait_time: i32,
    pub lost_exp: i32,
    pub durability_loss_rate: u8,
    pub killer: Option<(u32, String)>,
    /// `SCUnitDeathPacket.ArenaKillerCorps` (`None` = regular death; `Some(corps)` = arena).
    pub arena_killer_corps: Option<u8>,
    /// `SCUnitDeathPacket.FirstRound` (arena suffix).
    pub first_round: bool,
}
packet_def!(
    SCUnitDeathPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCUnitDeathPacket
);
impl SCUnitDeathPacket {
    /// `SCUnitDeathPacket.ForArenaRound(victimId, killer, waitMs, firstRound, killerCorps)`.
    pub fn for_arena_round(
        victim_id: u32,
        killer: Option<(u32, String)>,
        wait_ms: u32,
        first_round: bool,
        killer_corps: u8,
    ) -> Self {
        Self {
            obj_id: victim_id,
            kill_reason: KillReason::PvpBattleField,
            resurrect_wait_time: wait_ms.min(i32::MAX as u32) as i32,
            auto_resurrection_wait_time: wait_ms.min(i32::MAX as u32) as i32,
            lost_exp: 0,
            durability_loss_rate: 0,
            killer,
            arena_killer_corps: Some(killer_corps),
            first_round,
        }
    }
}
impl Marshal for SCUnitDeathPacket {
    fn write(&self, s: &mut PacketStream) {
        // 3.5 client `sub_3C4D32F0`: bc objId, reason u8, resurrectWait u32, autoResurrectWait
        // u32, lostExp i32, durabilityLoss u8, killer bc, then the killer block when id != 0.
        s.write_bc(self.obj_id)
            .write_u8(self.kill_reason as u8)
            .write_i32(self.resurrect_wait_time)
            .write_i32(self.auto_resurrection_wait_time)
            .write_i32(self.lost_exp)
            .write_u8(self.durability_loss_rate)
            .write_bc(self.killer.as_ref().map_or(0, |k| k.0));
        if let Some((killer_id, name)) = &self.killer {
            if *killer_id == 0 {
                return;
            }
            let arena = self.arena_killer_corps.is_some();
            s.write_u8(u8::from(arena)) // GameType
                .write_u16(u16::from(arena)) // killStreak
                .write_u8(u8::from(self.first_round))
                .write_u8(0)
                .write_u8(self.arena_killer_corps.unwrap_or(0))
                .write_str(name);
        }
    }
}

/// One `SCCooldownsPacket` entry (client record reader `397b2350`, per Bevy RE notes): the id
/// and two u32 millisecond values, in this wire order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CooldownEntry {
    pub id: u32,
    pub total_ms: u32,
    pub remaining_ms: u32,
}

/// `SCCooldownsPacket`: the unit's running skill / tag cooldowns (`i32` count + entries each).
/// The C# only ever sent it empty. The client's record reader (`397b64d0` -> `397b2350`)
/// appends to its cooldown manager (an empty packet is not a reset) and holds 150 entries per
/// list, so the writer never emits more. The server keeps expiry times for both stores,
/// so `total` is reported as the remaining time.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SCCooldownsPacket {
    pub skills: Vec<CooldownEntry>,
    pub tags: Vec<CooldownEntry>,
}
impl SCCooldownsPacket {
    /// Entry cap per list of the client's record.
    pub const MAX_ENTRIES: usize = 150;

    /// Still-running individual and shared cooldowns, each ordered by id and capped.
    pub fn from_cooldowns(cooldowns: &crate::models::unit::UnitCooldowns, now_ms: i64) -> Self {
        Self::from_cooldowns_with_data(cooldowns, now_ms, None)
    }

    /// Like [`Self::from_cooldowns`], with the 3.5 authored max tag cooldown: a shared tag
    /// entry's `total` is `max(authored max cooldown for the tag, remaining)` so the client
    /// restores its radial sweep proportionally after a restart. Individual entries keep the
    /// remaining time as their total.
    pub fn from_cooldowns_with_data(
        cooldowns: &crate::models::unit::UnitCooldowns,
        now_ms: i64,
        data: Option<&crate::systems::skills::data::Data>,
    ) -> Self {
        let entries = |store: &std::collections::HashMap<u32, i64>, tag_totals: bool| {
            let mut entries: Vec<CooldownEntry> = store
                .iter()
                .filter(|(_, &end)| end > now_ms)
                .map(|(&id, &end)| {
                    let remaining = end.saturating_sub(now_ms).min(i64::from(u32::MAX)) as u32;
                    let total_ms = if tag_totals {
                        data.map_or(remaining, |d| {
                            let authored = d.max_tag_cooldown_time(id as i32);
                            if authored > 0 {
                                remaining.max(authored as u32)
                            } else {
                                remaining
                            }
                        })
                    } else {
                        remaining
                    };
                    CooldownEntry {
                        id,
                        total_ms,
                        remaining_ms: remaining,
                    }
                })
                .collect();
            entries.sort_by_key(|e| e.id);
            entries.truncate(Self::MAX_ENTRIES);
            entries
        };
        Self {
            skills: entries(&cooldowns.cooldowns, false),
            tags: entries(&cooldowns.tag_cooldowns, true),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.skills.is_empty() && self.tags.is_empty()
    }
}
packet_def!(
    SCCooldownsPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCooldownsPacket
);
impl Marshal for SCCooldownsPacket {
    fn write(&self, s: &mut PacketStream) {
        for list in [&self.skills, &self.tags] {
            let list = &list[..list.len().min(Self::MAX_ENTRIES)];
            s.write_i32(list.len() as i32);
            for e in list {
                s.write_u32(e.id)
                    .write_u32(e.total_ms)
                    .write_u32(e.remaining_ms);
            }
        }
    }
}

/// `SCSkillCooldownResetPacket(chr, skillId, tagId, gcd, resetSkillTags)`.
///
/// 3.5 client `sub_3C4CC700`: BC objId, `u32 skillId`, `u32 tagId`, then four bools
/// `gc, rstc, rtsc, rtstc`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCSkillCooldownResetPacket {
    pub obj_id: u32,
    pub skill_id: u32,
    pub tag_id: u32,
    pub gcd: bool,
    pub rstc: bool,
    pub rtsc: bool,
    pub rtstc: bool,
}
packet_def!(
    SCSkillCooldownResetPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSkillCooldownResetPacket
);
impl Marshal for SCSkillCooldownResetPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id)
            .write_u32(self.skill_id)
            .write_u32(self.tag_id)
            .write_bool(self.gcd)
            .write_bool(self.rstc)
            .write_bool(self.rtsc)
            .write_bool(self.rtstc);
    }
}

/// `SCPlotEventPacket`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCPlotEventPacket {
    pub tl: u16,
    pub event_id: u32,
    pub skill_id: u32,
    pub caster: PlotObject,
    pub target: PlotObject,
    pub obj_id: u32,
    pub casting_time: u16,
    pub flag: u8,
    pub item_id: u64,
    pub target_unit_count: u8,
}
packet_def!(
    SCPlotEventPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCPlotEventPacket
);
impl Marshal for SCPlotEventPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.tl)
            .write_u32(self.event_id)
            .write_u32(self.skill_id);
        self.caster.write(s);
        self.target.write(s);
        s.write_u64(self.item_id)
            .write_bc(self.obj_id)
            .write_u16(self.casting_time)
            .write_bc(0)
            .write_i16(0);
        // `sub_3C4C3A60` caps the read count at 201 (201 entries are read).
        let count = usize::from(self.target_unit_count.min(201));
        s.write_u8(count as u8);
        for _ in 0..count {
            s.write_bc(self.target.unit_id());
        }
        s.write_u8(self.flag);
        if (self.flag >> 3) & 1 != 1 {
            return;
        }
        for _ in 0..13 {
            s.write_i32(0);
        }
    }
}

/// `SCPlotEndedPacket(tl)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCPlotEndedPacket {
    pub tl: u16,
}
packet_def!(
    SCPlotEndedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCPlotEndedPacket
);
impl Marshal for SCPlotEndedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.tl);
    }
}

/// `SCPlotCastingStoppedPacket(tl, duration, lastEvent)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCPlotCastingStoppedPacket {
    pub tl: u16,
    pub duration: u32,
    pub last_event: u8,
}
packet_def!(
    SCPlotCastingStoppedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCPlotCastingStoppedPacket
);
impl Marshal for SCPlotCastingStoppedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.tl)
            .write_u32(self.duration)
            .write_u8(self.last_event);
    }
}

/// `SCPlotProcessingTimePacket(type, processingTime)`:
/// `sub_3C4C3090` writes `u32 type` then `u64 processingTime`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCPlotProcessingTimePacket {
    pub type_: u32,
    pub processing_time: u64,
}
packet_def!(
    SCPlotProcessingTimePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCPlotProcessingTimePacket
);
impl Marshal for SCPlotProcessingTimePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.type_).write_u64(self.processing_time);
    }
}

/// `SCPlotChannelingStoppedPacket(tl, duration, lastEvent)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCPlotChannelingStoppedPacket {
    pub tl: u16,
    pub duration: u32,
    pub last_event: u8,
}
packet_def!(
    SCPlotChannelingStoppedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCPlotChannelingStoppedPacket
);
impl Marshal for SCPlotChannelingStoppedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.tl)
            .write_u32(self.duration)
            .write_u8(self.last_event);
    }
}

macro_rules! bc_packet {
    ($(#[$m:meta])* $name:ident, $op:expr) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct $name {
            pub obj_id: u32,
        }
        packet_def!($name, level = LEVEL_ENCRYPTED, opcode = $op);
        impl Marshal for $name {
            fn write(&self, s: &mut PacketStream) {
                s.write_bc(self.obj_id);
            }
        }
    };
}

bc_packet!(
    /// `SCCombatClearedPacket(objId)`.
    SCCombatClearedPacket,
    sc::SCCombatClearedPacket
);
bc_packet!(
    /// `SCCombatEngagedPacket(objId)`.
    SCCombatEngagedPacket,
    sc::SCCombatEngagedPacket
);

/// `SCCombatFirstHitPacket(vuId, huId, htId)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCCombatFirstHitPacket {
    pub victim: u32,
    pub hitter: u32,
    pub hit_type: u32,
}
packet_def!(
    SCCombatFirstHitPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCombatFirstHitPacket
);
impl Marshal for SCCombatFirstHitPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.victim)
            .write_bc(self.hitter)
            .write_u32(self.hit_type);
    }
}

/// One `SCAiAggroPacket` row: `BC hostileUnitId, i32 summarizeDamage, i32 val2, i32 val3,
/// u8 topFlags` (`sub_3C4C0030`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCAiAggroEntry {
    pub hostile_unit_id: u32,
    pub summarize_damage: i32,
    pub val2: i32,
    pub val3: i32,
    pub top_flags: u8,
}
impl Default for SCAiAggroEntry {
    fn default() -> Self {
        Self {
            hostile_unit_id: 0,
            summarize_damage: 0,
            val2: 0,
            val3: 0,
            top_flags: 135,
        }
    }
}

/// `SCAiAggroPacket(npcId, entries)`. The 3.5 serializer (`sub_3C4C0030`) writes
/// `BC npcId, i32 count (clamped to 100)` and then `count` entries.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SCAiAggroPacket {
    pub npc_id: u32,
    pub entries: Vec<SCAiAggroEntry>,
}
impl SCAiAggroPacket {
    /// `new SCAiAggroPacket(npcId, 0)`.
    pub fn new(npc_id: u32) -> Self {
        Self {
            npc_id,
            entries: Vec::new(),
        }
    }

    /// Single-entry packet (`npcId, count=1`, one hostile unit).
    pub fn single(npc_id: u32, hostile_unit_id: u32, summarize_damage: i32) -> Self {
        Self {
            npc_id,
            entries: vec![SCAiAggroEntry {
                hostile_unit_id,
                summarize_damage,
                ..Default::default()
            }],
        }
    }

    pub const MAX_ENTRIES: usize = 100;
}
packet_def!(
    SCAiAggroPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAiAggroPacket
);
impl Marshal for SCAiAggroPacket {
    fn write(&self, s: &mut PacketStream) {
        let count = self.entries.len().min(Self::MAX_ENTRIES);
        s.write_bc(self.npc_id).write_i32(count as i32);
        for e in self.entries.iter().take(Self::MAX_ENTRIES) {
            s.write_bc(e.hostile_unit_id)
                .write_i32(e.summarize_damage)
                .write_i32(e.val2)
                .write_i32(e.val3)
                .write_u8(e.top_flags);
        }
    }
}

/// `SCForceAttackSetPacket(objId, on)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCForceAttackSetPacket {
    pub obj_id: u32,
    pub on: bool,
}
packet_def!(
    SCForceAttackSetPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCForceAttackSetPacket
);
impl Marshal for SCForceAttackSetPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id).write_bool(self.on);
    }
}

/// `SCUnitInvisiblePacket(objId, invisible)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCUnitInvisiblePacket {
    pub obj_id: u32,
    pub invisible: bool,
}
packet_def!(
    SCUnitInvisiblePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCUnitInvisiblePacket
);
impl Marshal for SCUnitInvisiblePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id).write_bool(self.invisible);
    }
}

/// `SCUnitFactionChangedPacket`: the social subsystem's definition (one per opcode).
pub use crate::systems::social::packets::faction::SCUnitFactionChangedPacket;

/// `EnvSource`.
pub mod env_source {
    pub const FALLING: u8 = 0;
    pub const GIMMICK: u8 = 1;
    pub const DROWNING: u8 = 2;
    /// Ship hull collisions (systems::ai physics).
    pub const COLLISION: u8 = 3;
}

/// `SCEnvDamagePacket(source, target, amount, gimmickId)`; the x2game 3.5 serializer
/// (`sub_3C489420`) also carries collision fields for `source == Collision`:
/// `u64 collisionPosX, u64 collisionPosY, f32 collisionPosZ, f32 collisionImpact, u8 p`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SCEnvDamagePacket {
    pub source: u8,
    pub target: u32,
    pub amount: u32,
    pub gimmick_id: u32,
    pub collision_pos_x: i64,
    pub collision_pos_y: i64,
    pub collision_pos_z: f32,
    pub collision_impac: f32,
    pub p: u8,
}
packet_def!(
    SCEnvDamagePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCEnvDamagePacket
);
impl Marshal for SCEnvDamagePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.source)
            .write_bc(self.target)
            .write_u32(self.amount);
        if self.source == env_source::GIMMICK {
            s.write_u32(self.gimmick_id);
        } else if self.source == env_source::COLLISION {
            s.write_i64(self.collision_pos_x)
                .write_i64(self.collision_pos_y)
                .write_f32(self.collision_pos_z)
                .write_f32(self.collision_impac)
                .write_u8(self.p);
        }
    }
}

/// `SCCombatTextPacket(sourceUnitId, targetUnitId, textType)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCCombatTextPacket {
    pub source: u32,
    pub target: u32,
    pub text_type: u8,
}
packet_def!(
    SCCombatTextPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCombatTextPacket
);
impl Marshal for SCCombatTextPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.source)
            .write_bc(self.target)
            .write_u8(self.text_type);
    }
}

/// `SCSkillLearnedPacket(skill)`: 3.5 writes only the u32 skill id (the client computes the
/// level from the ability); `sub_3993E8B0` reads a UInt32, no level byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCSkillLearnedPacket {
    pub skill_id: u32,
}
packet_def!(
    SCSkillLearnedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSkillLearnedPacket
);
impl Marshal for SCSkillLearnedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.skill_id);
    }
}

/// `SCSkillsResetPacket(objId, ability)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCSkillsResetPacket {
    pub obj_id: u32,
    pub ability: u8,
}
packet_def!(
    SCSkillsResetPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSkillsResetPacket
);
impl Marshal for SCSkillsResetPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id).write_u8(self.ability);
    }
}

/// `SCAbilityExpChangedPacket(objId, ability, exp)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCAbilityExpChangedPacket {
    pub obj_id: u32,
    pub ability: u8,
    pub exp: i32,
}
packet_def!(
    SCAbilityExpChangedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAbilityExpChangedPacket
);
impl Marshal for SCAbilityExpChangedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id)
            .write_u8(self.ability)
            .write_i32(self.exp);
    }
}

/// `SCExpChangedPacket(objId, exp, shouldAddAbilityExp)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCExpChangedPacket {
    pub obj_id: u32,
    pub exp: i32,
    pub should_add_ability_exp: bool,
}
packet_def!(
    SCExpChangedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCExpChangedPacket
);
impl Marshal for SCExpChangedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id)
            .write_i32(self.exp)
            .write_bool(self.should_add_ability_exp);
    }
}

/// `SCAbilitySwappedPacket(objId, oldAbilities, newAbilities)` (3.5): `bc objId`, then three
/// `(u8 old, u8 new)` pairs. The single-ability C# constructor fills the other two pairs with
/// `AbilityType.General` (0); the ability-set activation passes the full triples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCAbilitySwappedPacket {
    pub obj_id: u32,
    pub old_abilities: [u8; 3],
    pub new_abilities: [u8; 3],
}
packet_def!(
    SCAbilitySwappedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAbilitySwappedPacket
);
impl Marshal for SCAbilitySwappedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id);
        for i in 0..3 {
            s.write_u8(self.old_abilities[i])
                .write_u8(self.new_abilities[i]);
        }
    }
}

/// `SCSkillControllerStatePacket(objId, scType, len, teared, cutouted)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SCSkillControllerStatePacket {
    pub obj_id: u32,
    pub sc_type: u8,
    pub len: f32,
    pub teared: bool,
    pub cutouted: bool,
}
packet_def!(
    SCSkillControllerStatePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSkillControllerStatePacket
);
impl Marshal for SCSkillControllerStatePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id).write_u8(self.sc_type);
        // `sub_3C23BDA0`: len/teared/cutouted are serialized only for scType == 0.
        if self.sc_type == 0 {
            s.write_f32(self.len)
                .write_bool(self.teared)
                .write_bool(self.cutouted);
        }
    }
}

/// `SCUnitFlyingStateChangedPacket(objId, isFlying)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCUnitFlyingStateChangedPacket {
    pub obj_id: u32,
    pub flying: bool,
}
packet_def!(
    SCUnitFlyingStateChangedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCUnitFlyingStateChangedPacket
);
impl Marshal for SCUnitFlyingStateChangedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id).write_bool(self.flying);
    }
}

/// `SCLeftTimeNoticePacket(leftTime)` (`sub_3C4C0930`, `0x20F`, init
/// `sub_3C4B97F0` → `527`): `u32 leftTime` (бывший C# `SCSetBreathPacket`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCLeftTimeNoticePacket {
    pub left_time: u32,
}
packet_def!(
    SCLeftTimeNoticePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCLeftTimeNoticePacket
);
impl Marshal for SCLeftTimeNoticePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.left_time);
    }
}

// ---------------------------------------------------------------- CompressedGamePackets

/// Level of `CompressedGamePackets` (`GamePacket(0, 4)`).
pub const LEVEL_COMPRESSED: u8 = 4;

/// `CompressedGamePackets`: `[dd][04][u16 count][deflate([u16 0][u16 typeId][body] ...)]`.
/// The `u16` after the level is the packet count, so it is this packet's "opcode" for
/// `net::packet::encode_raw`. The payload is a raw deflate stream; the C# uses
/// `DeflateStream(Optimal)`, here stored (uncompressed) deflate blocks are written, which every
/// inflater decodes to the same bytes (the compressed bytes themselves differ).
#[derive(Debug, Default)]
pub struct CompressedGamePackets {
    /// (opcode, body) per packet.
    pub packets: Vec<(u16, Vec<u8>)>,
}

impl CompressedGamePackets {
    pub fn new() -> Self {
        Self::default()
    }

    /// `AddPacket`.
    pub fn add(&mut self, packet: &dyn ServerPacket) {
        let mut body = PacketStream::new();
        packet.write_body(&mut body);
        self.packets.push((packet.opcode(), body.into_bytes()));
    }

    pub fn is_empty(&self) -> bool {
        self.packets.is_empty()
    }

    pub fn len(&self) -> usize {
        self.packets.len()
    }

    /// The uncompressed payload.
    pub fn raw_payload(&self) -> Vec<u8> {
        let mut s = PacketStream::new();
        for (op, body) in &self.packets {
            s.write_u16(0).write_u16(*op).write_raw(body);
        }
        s.into_bytes()
    }
}

/// Raw deflate with stored blocks (RFC 1951 BTYPE=00).
pub fn deflate_stored(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 65535 * 5 + 5);
    let mut chunks = data.chunks(0xFFFF).peekable();
    if chunks.peek().is_none() {
        out.extend_from_slice(&[0x01, 0x00, 0x00, 0xFF, 0xFF]);
        return out;
    }
    while let Some(chunk) = chunks.next() {
        let last = chunks.peek().is_none();
        out.push(u8::from(last));
        let len = chunk.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out
}

/// Inflates a stored-block deflate stream (tests).
pub fn inflate_stored(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut i = 0;
    loop {
        let header = *data.get(i)?;
        if header & 0b110 != 0 {
            return None;
        }
        let len = u16::from_le_bytes([*data.get(i + 1)?, *data.get(i + 2)?]) as usize;
        out.extend_from_slice(data.get(i + 5..i + 5 + len)?);
        i += 5 + len;
        if header & 1 == 1 {
            return Some(out);
        }
    }
}

impl ServerPacket for CompressedGamePackets {
    fn opcode(&self) -> u16 {
        self.packets.len() as u16
    }
    fn level(&self) -> u8 {
        LEVEL_COMPRESSED
    }
    fn name(&self) -> &'static str {
        "CompressedGamePackets"
    }
    fn write_body(&self, stream: &mut PacketStream) {
        stream.write_raw(&deflate_stored(&self.raw_payload()));
    }
}

/// `SCHighAbilityActivedPacket(objId, oldKind, oldAbility, newKind, newAbility, isSwapAbilitySet)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCHighAbilityActivedPacket {
    pub obj_id: u32,
    pub old_kind: u8,
    pub old_ability: u8,
    pub new_kind: u8,
    pub new_ability: u8,
    pub is_swap_ability_set: bool,
}
packet_def!(
    SCHighAbilityActivedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCHighAbilityActivedPacket
);
impl Marshal for SCHighAbilityActivedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id)
            .write_u8(self.old_kind)
            .write_u8(self.old_ability)
            .write_u8(self.new_kind)
            .write_u8(self.new_ability)
            .write_bool(self.is_swap_ability_set);
    }
}

/// Encodes one packet body (helper for the raw-body packets and tests).
pub fn body_of<P: PacketDef + Marshal>(p: &P) -> Vec<u8> {
    let mut s = PacketStream::new();
    p.write(&mut s);
    s.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::packet::encode;

    fn body(p: &dyn ServerPacket) -> Vec<u8> {
        let mut s = PacketStream::new();
        p.write_body(&mut s);
        s.into_bytes()
    }

    #[test]
    fn skill_started_layout_with_error() {
        let mut p = SCSkillStartedPacket::new(
            0x0102_0304,
            0x0A0B,
            SkillCaster::Unit(0x112233),
            SkillCastTarget::Unit(0x445566),
            SkillObject::None,
        );
        p.real_cast_time_div10 = 150;
        p.base_cast_time_div10 = 150;
        p.set_skill_result(0x0F).set_result_uint(7);
        let mut e = PacketStream::new();
        e.write_u32(0x0102_0304)
            .write_u16(0x0A0B)
            .write_u8(0)
            .write_bc(0x112233)
            .write_u8(0)
            .write_bc(0x445566)
            .write_u8(0)
            .write_u16(150)
            .write_u16(150)
            .write_u8(0)
            .write_u8(5)
            .write_u8(0x0F)
            .write_u32(7);
        assert_eq!(body(&p), e.into_bytes());
        assert_eq!(&encode(&p)[..4], &[0xDD, 0x05, 0xDB, 0x01]);
    }

    #[test]
    fn casting_delayed_layout() {
        let direct = SCCastingDelayedPacket {
            tl: 12_390,
            plot_tl: 0,
            delay: 1_000,
        };
        assert_eq!(
            body(&direct),
            vec![0x66, 0x30, 0x00, 0x00, 0xE8, 0x03, 0x00, 0x00]
        );
        let plot = SCCastingDelayedPacket {
            tl: 0,
            plot_tl: 77,
            delay: 70_000,
        };
        assert_eq!(
            body(&plot),
            vec![0x00, 0x00, 0x4D, 0x00, 0x70, 0x11, 0x01, 0x00]
        );
        assert_eq!(&encode(&direct)[..4], &[0xDD, 0x05, 0xF6, 0x01]);
    }

    #[test]
    fn skill_fired_layout() {
        let p = SCSkillFiredPacket {
            id: 5,
            tl: 11,
            caster: SkillCaster::Unit(1),
            target: SkillCastTarget::Position {
                obj_id: 0,
                x: 1.0,
                y: 2.0,
                z: 3.0,
                rot: 0.5,
                obj_id1: 0,
                obj_id2: 0,
                obj_id3: 0,
            },
            skill_object: SkillObject::None,
            computed_delay: 455,
            channeling_time: 2000,
            fire_anim_id: 87,
        };
        let mut e = PacketStream::new();
        e.write_u16(11) // tl (no leading skill id in 3.5)
            .write_u8(0)
            .write_bc(1)
            .write_u8(1);
        e.write_i64(4096i64 << 32)
            .write_i64(8192i64 << 32)
            .write_f32(3.0)
            .write_f32(0.5)
            .write_bc(0)
            .write_bc(0)
            .write_bc(0)
            .write_u8(0)
            .write_u16(55)
            .write_u16(210)
            .write_u8(0)
            .write_pisc(&[5, 87])
            .write_u8(0);
        assert_eq!(body(&p), e.into_bytes());
    }

    #[test]
    fn buff_created_layout() {
        let p = SCBuffCreatedPacket {
            skill_caster: SkillCaster::Unit(0x10),
            caster_id: 77,
            owner_obj_id: 0x20,
            index: 3,
            buff_id: 1482,
            caster_level: 50,
            ab_level: 30,
            skill_id: 0,
            stack: 1,
            charge: 0,
            duration: 30_000,
            tick: 1000.0,
        };
        let mut e = PacketStream::new();
        e.write_u8(0)
            .write_bc(0x10)
            .write_u32(77)
            .write_bc(0x20)
            .write_u32(3)
            .write_u32(1482)
            .write_u8(50)
            .write_i16(30)
            .write_u32(0)
            .write_i32(1)
            .write_pisc(&[0, 3000, 0, 100]);
        assert_eq!(body(&p), e.into_bytes());
    }

    /// 15 bytes: BC3 obj id, u32 instance index, i32 stack, i32 charged (client serializer
    /// `FUN_397c63f0`).
    #[test]
    fn buff_updated_layout() {
        let p = SCBuffUpdatedPacket {
            obj_id: 0x20,
            index: 3,
            stack: 1,
            charge: 7,
        };
        assert_eq!(
            body(&p),
            vec![0x20, 0x00, 0x00, 3, 0, 0, 0, 1, 0, 0, 0, 7, 0, 0, 0]
        );
    }

    #[test]
    fn unit_damaged_layout() {
        let mut p = SCUnitDamagedPacket::new(
            CastAction::Skill {
                skill_id: 2,
                tl_id: 10,
            },
            SkillCaster::Unit(5),
            5,
            6,
            300,
            40,
        );
        p.hit_type = SkillHitType::MeleeCritical;
        let mut e = PacketStream::new();
        e.write_u8(0)
            .write_u32(2)
            .write_u16(10)
            .write_u8(0)
            .write_bc(5)
            .write_bc(5)
            .write_bc(6)
            .write_u8(0)
            .write_pisc(&[300, 40, 0])
            .write_pisc(&[0, 0, 0])
            .write_u8(0)
            .write_u16(288 | 3)
            .write_u8(1)
            .write_u8(1);
        assert_eq!(body(&p), e.into_bytes());
    }

    #[test]
    fn heal_and_death_layout() {
        let h = SCUnitHealedPacket {
            cast_action: CastAction::Buff {
                buff_id: 9,
                owner_obj_id: 4,
                index: 2,
            },
            skill_caster: SkillCaster::Unit(4),
            target_id: 4,
            heal_type: HealType::Health,
            heal_hit_type: HealHitType::HealHit,
            value: 123,
        };
        let mut e = PacketStream::new();
        e.write_u8(2)
            .write_u32(9)
            .write_bc(4)
            .write_u32(2)
            .write_bool(true)
            .write_bool(false)
            .write_u8(0)
            .write_bc(4)
            .write_bc(4)
            .write_u8(0)
            .write_u8(13)
            .write_i32(123)
            .write_i32(0)
            .write_bool(false)
            .write_u8(1);
        assert_eq!(body(&h), e.into_bytes());

        let d = SCUnitDeathPacket {
            obj_id: 7,
            kill_reason: KillReason::Damage,
            resurrect_wait_time: 0,
            auto_resurrection_wait_time: 0,
            lost_exp: 0,
            durability_loss_rate: 0,
            killer: Some((9, "Bob".into())),

            arena_killer_corps: None,
            first_round: false,
        };
        let mut e = PacketStream::new();
        e.write_bc(7)
            .write_u8(1)
            .write_i32(0)
            .write_i32(0)
            .write_i32(0)
            .write_u8(0)
            .write_bc(9)
            .write_u8(0)
            .write_u16(0)
            .write_u8(0)
            .write_u8(0)
            .write_u8(0)
            .write_str("Bob");
        assert_eq!(body(&d), e.into_bytes());
    }

    #[test]
    fn plot_event_layout() {
        let p = SCPlotEventPacket {
            tl: 12,
            event_id: 100,
            skill_id: 200,
            caster: PlotObject::Unit(1),
            target: PlotObject::Unit(2),
            obj_id: 0,
            casting_time: 0,
            flag: 2,
            item_id: 0,
            target_unit_count: 2,
        };
        let mut e = PacketStream::new();
        e.write_u16(12)
            .write_u32(100)
            .write_u32(200)
            .write_u8(1)
            .write_bc(1)
            .write_u8(1)
            .write_bc(2)
            .write_u64(0)
            .write_bc(0)
            .write_u16(0)
            .write_bc(0)
            .write_i16(0)
            .write_u8(2)
            .write_bc(2)
            .write_bc(2)
            .write_u8(2);
        assert_eq!(body(&p), e.into_bytes());
        let p8 = SCPlotEventPacket { flag: 8, ..p };
        assert_eq!(body(&p8).len(), body(&p).len() + 52);

        // Position object: type 2 + packed position + 3 rotations, twice (`sub_3C4EEE80`).
        let pos = PlotObject::Position {
            x: 1.0,
            y: 2.0,
            z: 3.5,
            roll: 4,
            pitch: 5,
            yaw: 6,
            x2: 7.0,
            y2: 8.0,
            z2: 9.5,
            roll2: 10,
            pitch2: 11,
            yaw2: 12,
        };
        let mut expected = PacketStream::new();
        expected
            .write_u8(2)
            .write_position(1.0, 2.0, 3.5)
            .write_i8(4)
            .write_i8(5)
            .write_i8(6)
            .write_position(7.0, 8.0, 9.5)
            .write_i8(10)
            .write_i8(11)
            .write_i8(12);
        let mut got = PacketStream::new();
        pos.write(&mut got);
        let got = got.into_bytes();
        assert_eq!(got, expected.into_bytes());
        assert_eq!(got.len(), 1 + 9 + 3 + 9 + 3);

        // targetUnitCount is capped at 201.
        let many = SCPlotEventPacket {
            target_unit_count: 202,
            ..p
        };
        let many_body = body(&many);
        assert_eq!(many_body[36], 201);
        assert_eq!(many_body.len(), 37 + 201 * 3 + 1);
    }

    #[test]
    fn plot_processing_time_layout() {
        let p = SCPlotProcessingTimePacket {
            type_: 0x0102_0304,
            processing_time: 0x0A0B_0C0D_0E0F_1011,
        };
        let mut e = PacketStream::new();
        e.write_u32(0x0102_0304).write_u64(0x0A0B_0C0D_0E0F_1011);
        assert_eq!(body(&p), e.into_bytes());
    }

    #[test]
    fn small_packets() {
        assert_eq!(body(&SCSkillEndedPacket { tl: 0x1234 }), vec![0x34, 0x12]);
        assert_eq!(
            body(&SCBuffRemovedPacket {
                obj_id: 1,
                index: 2
            }),
            vec![1, 0, 0, 2, 0, 0, 0]
        );
        assert_eq!(body(&SCAiAggroPacket::new(1)), vec![1, 0, 0, 0, 0, 0, 0]);
        let single = SCAiAggroPacket::single(1, 2, 3);
        assert_eq!(body(&single).len(), 3 + 4 + 3 + 12 + 1);
        // `sub_3C4C0030` writes `count` entries (capped to 100).
        let many = SCAiAggroPacket {
            npc_id: 1,
            entries: vec![SCAiAggroEntry::default(); 101],
        };
        let bytes = body(&many);
        assert_eq!(&bytes[3..7], &100i32.to_le_bytes());
        assert_eq!(bytes.len(), 3 + 4 + 100 * (3 + 12 + 1));
        assert_eq!(body(&SCCooldownsPacket::default()), vec![0; 8]);
        // Native record: i32 skillCount, (id, total, remaining) u32 triples, i32 tagCount, triples.
        let cd = SCCooldownsPacket {
            skills: vec![
                CooldownEntry {
                    id: 7,
                    total_ms: 3000,
                    remaining_ms: 1500,
                },
                CooldownEntry {
                    id: 9,
                    total_ms: 10,
                    remaining_ms: 10,
                },
            ],
            tags: vec![CooldownEntry {
                id: 2,
                total_ms: 5,
                remaining_ms: 4,
            }],
        };
        let mut want = PacketStream::new();
        want.write_i32(2)
            .write_u32(7)
            .write_u32(3000)
            .write_u32(1500)
            .write_u32(9)
            .write_u32(10)
            .write_u32(10)
            .write_i32(1)
            .write_u32(2)
            .write_u32(5)
            .write_u32(4);
        assert_eq!(body(&cd), want.into_bytes());
        // Built from a unit's cooldown map: only running entries, by id; the 150 entry cap holds.
        let mut cds = crate::models::unit::UnitCooldowns::default();
        cds.cooldowns.insert(30, 1_000 + 2_500);
        cds.cooldowns.insert(10, 1_000 + 400);
        cds.cooldowns.insert(20, 900); // already over
        let built = SCCooldownsPacket::from_cooldowns(&cds, 1_000);
        assert_eq!(
            built
                .skills
                .iter()
                .map(|e| (e.id, e.remaining_ms))
                .collect::<Vec<_>>(),
            vec![(10, 400), (30, 2_500)]
        );
        let many = SCCooldownsPacket {
            skills: vec![
                CooldownEntry {
                    id: 1,
                    total_ms: 1,
                    remaining_ms: 1
                };
                200
            ],
            tags: Vec::new(),
        };
        assert_eq!(body(&many).len(), 4 + 150 * 12 + 4);
        assert_eq!(
            body(&SCCombatFirstHitPacket {
                victim: 1,
                hitter: 2,
                hit_type: 0
            }),
            vec![1, 0, 0, 2, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            body(&SCPlotCastingStoppedPacket {
                tl: 1,
                duration: 0,
                last_event: 1
            }),
            vec![1, 0, 0, 0, 0, 0, 1]
        );
        assert_eq!(
            body(&SCEnvDamagePacket {
                source: env_source::FALLING,
                target: 3,
                amount: 10,
                gimmick_id: 9,
                ..Default::default()
            }),
            vec![0, 3, 0, 0, 10, 0, 0, 0]
        );
        assert_eq!(
            body(&SCEnvDamagePacket {
                source: env_source::GIMMICK,
                target: 3,
                amount: 10,
                gimmick_id: 9,
                ..Default::default()
            }),
            vec![1, 3, 0, 0, 10, 0, 0, 0, 9, 0, 0, 0]
        );
        let mut collision = vec![3, 3, 0, 0, 10, 0, 0, 0];
        collision.extend(1i64.to_le_bytes());
        collision.extend(2i64.to_le_bytes());
        collision.extend(3.5f32.to_le_bytes());
        collision.extend(4.5f32.to_le_bytes());
        collision.push(7);
        assert_eq!(
            body(&SCEnvDamagePacket {
                source: env_source::COLLISION,
                target: 3,
                amount: 10,
                gimmick_id: 0,
                collision_pos_x: 1,
                collision_pos_y: 2,
                collision_pos_z: 3.5,
                collision_impac: 4.5,
                p: 7,
            }),
            collision
        );
        assert_eq!(
            body(&SCSkillControllerStatePacket {
                obj_id: 1,
                sc_type: 0,
                len: 2.5,
                teared: true,
                cutouted: false,
            }),
            vec![1, 0, 0, 0, 0, 0, 0x20, 0x40, 1, 0]
        );
        assert_eq!(
            body(&SCSkillControllerStatePacket {
                obj_id: 1,
                sc_type: 2,
                len: 2.5,
                teared: true,
                cutouted: false,
            }),
            vec![1, 0, 0, 2]
        );
    }

    #[test]
    fn compressed_packets_roundtrip() {
        let mut c = CompressedGamePackets::new();
        c.add(&SCSkillEndedPacket { tl: 7 });
        c.add(&SCBuffRemovedPacket {
            obj_id: 1,
            index: 2,
        });
        let frame = encode(&c);
        assert_eq!(&frame[..4], &[0xDD, 0x04, 0x02, 0x00]);
        let raw = inflate_stored(&frame[4..]).unwrap();
        let mut e = PacketStream::new();
        e.write_u16(0)
            .write_u16(sc::SCSkillEndedPacket)
            .write_u16(7)
            .write_u16(0)
            .write_u16(sc::SCBuffRemovedPacket)
            .write_bc(1)
            .write_u32(2);
        assert_eq!(raw, e.into_bytes());
        let big = vec![7u8; 70_000];
        assert_eq!(inflate_stored(&deflate_stored(&big)).unwrap(), big);
        assert_eq!(
            inflate_stored(&deflate_stored(&[])).unwrap(),
            Vec::<u8>::new()
        );
    }
    #[test]
    fn arena_round_death_packet_suffix() {
        let p = SCUnitDeathPacket::for_arena_round(7, Some((9, "Bob".into())), 5_000, true, 1);
        assert_eq!(p.kill_reason, KillReason::PvpBattleField);
        assert_eq!(p.resurrect_wait_time, 5_000);
        assert_eq!(p.auto_resurrection_wait_time, 5_000);
        let bytes = body(&p);
        let mut suffix = vec![9, 0, 0, 1, 1, 0, 1, 0, 1];
        suffix.extend_from_slice(&[3, 0, b'B', b'o', b'b']);
        assert!(bytes.ends_with(&suffix), "{bytes:?}");
    }
}
