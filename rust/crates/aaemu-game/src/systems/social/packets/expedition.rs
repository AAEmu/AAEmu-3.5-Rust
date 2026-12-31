//! Expedition (guild) packets.

use aaemu_commons::PacketStream;

use super::{active_char, cs_packet, sc_packet};
use crate::data::world_data::SystemFaction;
use crate::net::packet::LEVEL_ENCRYPTED;
use crate::net::registry::PacketRegistry;
use crate::opcodes::{cs, sc};
use crate::packets::packet_def;
use crate::packets::world::write_system_faction;
use crate::systems::social::expedition::{self, ExpeditionRolePolicy};

/// `ItemTaskType.ExpeditionCreation`.
pub const ITEM_TASK_EXPEDITION_CREATION: u8 = 73;
/// `SCExpeditionExpAddPacket(addExp)` (`sub_3C414970`: `i32 addExp`; the opcode table
/// keeps the C# name `SCExpeditionExpAddReceivedPacket`).
#[derive(Debug, Clone, PartialEq)]
pub struct SCExpeditionExpAddPacket {
    pub add_exp: i32,
}
packet_def!(
    SCExpeditionExpAddPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCExpeditionExpAddReceivedPacket
);
impl aaemu_commons::Marshal for SCExpeditionExpAddPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i32(self.add_exp);
    }
}

sc_packet!(
    /// `SCExpeditionMemberListEndPacket(total, type)` (`sub_3C414BA0`: `u32 total, u32 type`).
    SCExpeditionMemberListEndPacket { total: u32, type_: u32 } |self, s| {
        s.write_u32(self.total).write_u32(self.type_);
    }
);

sc_packet!(
    /// `SCExpeditionRejoinFailPacket(failType, remainingTime)` (`sub_3C414ED0`:
    /// `u8 failType, u64 remainingTime`).
    SCExpeditionRejoinFailPacket { fail_type: u8, remaining_time: u64 } |self, s| {
        s.write_u8(self.fail_type).write_u64(self.remaining_time);
    }
);

sc_packet!(
    /// `SCExpeditionSummonGetPacket(types)` (`sub_3C415680`: `i32 count` clamped to 50, then
    /// `count` × `u32 type`).
    SCExpeditionSummonGetPacket { types: Vec<u32> } |self, s| {
        let count = self.types.len().min(50);
        s.write_i32(count as i32);
        for &t in self.types.iter().take(50) {
            s.write_u32(t);
        }
    }
);

sc_packet!(
    /// `SCExpeditionWarDeclarationMoneyPacket(id, money)` (`sub_3C415810`:
    /// `BC id, i32 money`).
    SCExpeditionWarDeclarationMoneyPacket { id: u32, money: i32 } |self, s| {
        s.write_bc(self.id).write_i32(self.money);
    }
);

sc_packet!(
    /// `SCExpeditionSummonSuggestPacket(name, zoneId, pos)` (`sub_3C415750`:
    /// `string name, u32 zoneId, 3 × f32 pos`).
    SCExpeditionSummonSuggestPacket { name: String, zone_id: u32, pos: [f32; 3] } |self, s| {
        s.write_str(&self.name)
            .write_u32(self.zone_id)
            .write_f32(self.pos[0])
            .write_f32(self.pos[1])
            .write_f32(self.pos[2]);
    }
);

sc_packet!(
    /// `SCExpeditionApplicantAcceptPacket(id)` (`sub_3C086CC0`: `u32 id`).
    SCExpeditionApplicantAcceptPacket { id: u32 } |self, s| {
        s.write_u32(self.id);
    }
);

sc_packet!(
    /// `SCExpeditionApplicantRejectPacket(id)` (`sub_3C086CC0`: `u32 id`).
    SCExpeditionApplicantRejectPacket { id: u32 } |self, s| {
        s.write_u32(self.id);
    }
);

sc_packet!(
    /// `SCExpeditionApplicantResultPacket(result, name)` (`sub_3C4147E0`:
    /// `bool result, string name`).
    SCExpeditionApplicantResultPacket { result: bool, name: String } |self, s| {
        s.write_bool(self.result).write_str(&self.name);
    }
);

sc_packet!(
    /// `SCExpeditionImmgrationPacket(type, type2)` (`sub_3C414990`: `u32, u32`).
    SCExpeditionImmgrationPacket { type_: u32, type2: u32 } |self, s| {
        s.write_u32(self.type_).write_u32(self.type2);
    }
);

sc_packet!(
    /// `SCExpeditionImmgrationCancelPacket(id)` (`sub_3C086CC0`: `u32 id`).
    SCExpeditionImmgrationCancelPacket { id: u32 } |self, s| {
        s.write_u32(self.id);
    }
);

sc_packet!(
    /// `SCExpeditionImmgrationRequestPacket(id)` (`sub_3C086CC0`: `u32 id`).
    SCExpeditionImmgrationRequestPacket { id: u32 } |self, s| {
        s.write_u32(self.id);
    }
);

sc_packet!(
    /// `SCExpeditionRecruitmentAddPacket(id)` (`sub_3C086CC0`: `u32 id`).
    SCExpeditionRecruitmentAddPacket { id: u32 } |self, s| {
        s.write_u32(self.id);
    }
);

sc_packet!(
    /// `SCExpeditionSummonPacket(count)` (`sub_3C41CAC0`: `u8 count`).
    SCExpeditionSummonPacket { count: u8 } |self, s| {
        s.write_u8(self.count);
    }
);

/// One member row of [`SCExpeditionCreatedPacket`] (`sub_3C44EA30`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpeditionCreatedMember {
    pub obj_id: u32,
    pub type_: u32,
    pub name: String,
}

sc_packet!(
    /// `SCExpeditionCreatedPacket(faction, leaderId, members)` (`sub_3C44EA30`:
    /// `SystemFaction`, `BC leaderId`, `u8 count` clamped to 4, then
    /// `BC objId, u32 type, string name` per member).
    SCExpeditionCreatedPacket {
        faction: SystemFaction,
        leader_id: u32,
        members: Vec<ExpeditionCreatedMember>,
    } |self, s| {
        write_system_faction(&self.faction, s);
        s.write_bc(self.leader_id);
        let count = self.members.len().min(4);
        s.write_u8(count as u8);
        for m in self.members.iter().take(4) {
            s.write_bc(m.obj_id).write_u32(m.type_).write_str(&m.name);
        }
    }
);

sc_packet!(
    /// `SCExpeditionWarStatePacket(type, type2, start, protectDate, terminated)`
    /// (`sub_3C4158A0`): `u32, u32, bool start`, then `u64 protectDate` only when
    /// `start == false`, then `bool terminated`.
    SCExpeditionWarStatePacket {
        type_: u32,
        type2: u32,
        start: bool,
        protect_date: u64,
        terminated: bool,
    } |self, s| {
        s.write_u32(self.type_)
            .write_u32(self.type2)
            .write_bool(self.start);
        if !self.start {
            s.write_u64(self.protect_date);
        }
        s.write_bool(self.terminated);
    }
);

/// One `ExpeditionApplicant` row (`sub_3C4895E0`): `u32 id, string name, u8 level,
/// u8 heirLevel, u32 type, string memo, u64 regTime`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExpeditionApplicant {
    pub id: u32,
    pub name: String,
    pub level: u8,
    pub heir_level: u8,
    pub type_: u32,
    pub memo: String,
    pub reg_time: u64,
}
impl aaemu_commons::Marshal for ExpeditionApplicant {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.id)
            .write_str(&self.name)
            .write_u8(self.level)
            .write_u8(self.heir_level)
            .write_u32(self.type_)
            .write_str(&self.memo)
            .write_u64(self.reg_time);
    }
}

/// `SCExpeditionApplicantsGetPacket(totalCount, count, applicants)` (`sub_3C414890`):
/// `i32 totalCount, i32 count`, then exactly 50 applicant rows (`sub_3C4895E0`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SCExpeditionApplicantsGetPacket {
    pub total_count: i32,
    pub count: i32,
    pub applicants: Vec<ExpeditionApplicant>,
}
packet_def!(
    SCExpeditionApplicantsGetPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCExpeditionApplicantsGetPacket
);
impl aaemu_commons::Marshal for SCExpeditionApplicantsGetPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i32(self.total_count).write_i32(self.count);
        let empty = ExpeditionApplicant::default();
        for i in 0..50 {
            let row = self.applicants.get(i).unwrap_or(&empty);
            row.write(s);
        }
    }
}

/// `SCExpeditionDescPacket(expedition info, motd, war stats)` (`sub_3C489750`):
/// `SystemFaction`, `u32 type`, `i32 exp`, `u64 protectDate`, `i32 warDeposit`,
/// `i32 dailyExp`, `u64 lastExpUpdate`, `bool isLevelUpdate`, `u16 interest`,
/// `string motdTitle`, `string motdContent`, `i32 win, lose, draw`, `u32 type, type`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCExpeditionDescPacket {
    pub faction: SystemFaction,
    pub type_: u32,
    pub exp: i32,
    pub protect_date: u64,
    pub war_deposit: i32,
    pub daily_exp: i32,
    pub last_exp_update: u64,
    pub is_level_update: bool,
    pub interest: u16,
    pub motd_title: String,
    pub motd_content: String,
    pub win: i32,
    pub lose: i32,
    pub draw: i32,
    pub type2: u32,
    pub type3: u32,
}
packet_def!(
    SCExpeditionDescPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCExpeditionDescReceivedPacket
);
impl aaemu_commons::Marshal for SCExpeditionDescPacket {
    fn write(&self, s: &mut PacketStream) {
        write_system_faction(&self.faction, s);
        s.write_u32(self.type_)
            .write_i32(self.exp)
            .write_u64(self.protect_date)
            .write_i32(self.war_deposit)
            .write_i32(self.daily_exp)
            .write_u64(self.last_exp_update)
            .write_bool(self.is_level_update)
            .write_u16(self.interest)
            .write_str(&self.motd_title)
            .write_str(&self.motd_content)
            .write_i32(self.win)
            .write_i32(self.lose)
            .write_i32(self.draw)
            .write_u32(self.type2)
            .write_u32(self.type3);
    }
}

/// One `ExpeditionImmigrationList` row (`sub_3C41C9D0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExpeditionImmigrationEntry {
    pub type_: u32,
    pub type2: u32,
    pub member_count: i32,
    pub total_gear_score: i32,
}

/// `SCExpeditionImmigrationListPacket(entries)` (`sub_3C41C9D0`: `i32 count` clamped to
/// 100, then `count × (u32, u32, i32, i32)`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SCExpeditionImmigrationListPacket {
    pub entries: Vec<ExpeditionImmigrationEntry>,
}
packet_def!(
    SCExpeditionImmigrationListPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCExpeditionImmigrationListPacket
);
impl aaemu_commons::Marshal for SCExpeditionImmigrationListPacket {
    fn write(&self, s: &mut PacketStream) {
        let count = self.entries.len().min(100);
        s.write_i32(count as i32);
        for e in self.entries.iter().take(100) {
            s.write_u32(e.type_)
                .write_u32(e.type2)
                .write_i32(e.member_count)
                .write_i32(e.total_gear_score);
        }
    }
}

/// One `ExpeditionRecruitment` row (`sub_3C489D00`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExpeditionRecruitment {
    pub type_: u32,
    pub name: String,
    pub type2: u32,
    pub owner_name: String,
    pub introduce: String,
    pub reg_time: u64,
    pub end_time: u64,
    pub interest: u16,
    pub member_count: i32,
    pub apply: bool,
}
impl aaemu_commons::Marshal for ExpeditionRecruitment {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.type_)
            .write_str(&self.name)
            .write_u32(self.type2)
            .write_str(&self.owner_name)
            .write_str(&self.introduce)
            .write_u64(self.reg_time)
            .write_u64(self.end_time)
            .write_u16(self.interest)
            .write_i32(self.member_count)
            .write_bool(self.apply);
    }
}

/// `SCExpeditionRecruitmentsGetPacket(total, page, count, recruitments, applyCount)`
/// (`sub_3C414E10`: `i32 total, i32 page, i32 count`, then always 15 `sub_3C489D00`
/// rows, then `u8 applyCount` via vtable +168).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SCExpeditionRecruitmentsGetPacket {
    pub total: i32,
    pub page: i32,
    pub count: i32,
    pub recruitments: Vec<ExpeditionRecruitment>,
    pub apply_count: u8,
}
packet_def!(
    SCExpeditionRecruitmentsGetPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCExpeditionRecruitmentsGetPacket
);
impl aaemu_commons::Marshal for SCExpeditionRecruitmentsGetPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i32(self.total)
            .write_i32(self.page)
            .write_i32(self.count);
        let empty = ExpeditionRecruitment::default();
        for i in 0..15 {
            self.recruitments.get(i).unwrap_or(&empty).write(s);
        }
        s.write_u8(self.apply_count);
    }
}

/// One `ExpeditionWarHistory` row (`sub_3C86ED30`): `u32 type, string declarerName,
/// u32 type2, string defendantName, u64 declareDate, i32 declarerKills, i32 defendantKills`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExpeditionWarHistory {
    pub type_: u32,
    pub declarer_name: String,
    pub type2: u32,
    pub defendant_name: String,
    pub declare_date: u64,
    pub declarer_kills: i32,
    pub defendant_kills: i32,
}
impl aaemu_commons::Marshal for ExpeditionWarHistory {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.type_)
            .write_str(&self.declarer_name)
            .write_u32(self.type2)
            .write_str(&self.defendant_name)
            .write_u64(self.declare_date)
            .write_i32(self.declarer_kills)
            .write_i32(self.defendant_kills);
    }
}

/// `SCExpeditionWarHistoriesPacket(histories)` (`sub_3C41CAE0`: `u8 count` clamped to 30,
/// then `sub_3C86ED30` rows).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SCExpeditionWarHistoriesPacket {
    pub histories: Vec<ExpeditionWarHistory>,
}
packet_def!(
    SCExpeditionWarHistoriesPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCExpeditionWarHistoriesPacket
);
impl aaemu_commons::Marshal for SCExpeditionWarHistoriesPacket {
    fn write(&self, s: &mut PacketStream) {
        let count = self.histories.len().min(30);
        s.write_u8(count as u8);
        for h in self.histories.iter().take(30) {
            h.write(s);
        }
    }
}

/// `SCExpdWarHistoriesPacket(histories)` (`sub_3C41C8E0`, `0x02A`): `i32 count` clamped
/// to 30, then `sub_3C86ED30` rows ([`ExpeditionWarHistory`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SCExpdWarHistoriesPacket {
    pub histories: Vec<ExpeditionWarHistory>,
}
packet_def!(
    SCExpdWarHistoriesPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCExpdWarHistoriesPacket
);
impl aaemu_commons::Marshal for SCExpdWarHistoriesPacket {
    fn write(&self, s: &mut PacketStream) {
        let count = self.histories.len().min(30);
        s.write_i32(count as i32);
        for h in self.histories.iter().take(30) {
            h.write(s);
        }
    }
}

/// `SCNotifyExpeditionWarResultPacket(type, type2, result)` (`sub_3C4C1EC0`, `0x0E2`,
/// init `sub_3C467A10` → `226`): `u32 type, u32 type2, u8 result`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCNotifyExpeditionWarResultPacket {
    pub type_: u32,
    pub type2: u32,
    pub result: u8,
}
packet_def!(
    SCNotifyExpeditionWarResultPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCNotifyExpeditionWarResultPacket
);
impl aaemu_commons::Marshal for SCNotifyExpeditionWarResultPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.type_)
            .write_u32(self.type2)
            .write_u8(self.result);
    }
}

/// One row of the fixed 10-entry `ourKills` table of `SCExpeditionWarKillScorePacket`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExpeditionWarOurKills {
    pub type_: u32,
    pub kills: u16,
}

/// One enemy row of `SCExpeditionWarKillScorePacket` (`sub_3C41CB90`): `u32 type,
/// string name (max 128), u16 kills, 3×u8 eab`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExpeditionWarEnemy {
    pub type_: u32,
    pub name: String,
    pub kills: u16,
    pub eab: [u8; 3],
}
impl aaemu_commons::Marshal for ExpeditionWarEnemy {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.type_)
            .write_str(&self.name)
            .write_u16(self.kills)
            .write_raw(&self.eab);
    }
}

/// `SCExpeditionWarKillScorePacket(remainTime, ourTotalKills, enemyTotalKills, ourKills,
/// enemies)` (`sub_3C41CB90`): `u64 remainTime` (vtable +224), `u32, u32`, then always 10
/// `(u32 type, u16 kills)` rows, `u8 enemyCount ≤10`, then enemy rows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SCExpeditionWarKillScorePacket {
    pub remain_time: u64,
    pub our_total_kills: u32,
    pub enemy_total_kills: u32,
    pub our_kills: Vec<ExpeditionWarOurKills>,
    pub enemies: Vec<ExpeditionWarEnemy>,
}
packet_def!(
    SCExpeditionWarKillScorePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCExpeditionWarKillScorePacket
);
impl aaemu_commons::Marshal for SCExpeditionWarKillScorePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u64(self.remain_time)
            .write_u32(self.our_total_kills)
            .write_u32(self.enemy_total_kills);
        let empty = ExpeditionWarOurKills::default();
        for i in 0..10 {
            let row = self.our_kills.get(i).unwrap_or(&empty);
            s.write_u32(row.type_).write_u16(row.kills);
        }
        let count = self.enemies.len().min(10);
        s.write_u8(count as u8);
        for e in self.enemies.iter().take(10) {
            e.write(s);
        }
    }
}

sc_packet!(
    /// `SCExpeditionListPacket(factions)` (`sub_3C414B00`: `u8 count` clamped to 20,
    /// then `count × SystemFaction` via `sub_3C489F10`).
    SCExpeditionListPacket { factions: Vec<SystemFaction> } |self, s| {
        let count = self.factions.len().min(20);
        s.write_u8(count as u8);
        for f in self.factions.iter().take(20) {
            write_system_faction(f, s);
        }
    }
);

sc_packet!(
    /// `SCExpeditionDismissedPacket(id, success)`.
    SCExpeditionDismissedPacket { id: u32, success: bool } |self, s| {
        s.write_u32(self.id).write_bool(self.success);
    }
);

sc_packet!(
    /// `SCExpeditionInvitationPacket(invitorId, invitorName, factionId, factionName)`.
    SCExpeditionInvitationPacket {
        invitor_id: u32,
        invitor_name: String,
        faction_id: u32,
        faction_name: String,
    } |self, s| {
        s.write_u32(self.invitor_id)
            .write_str(&self.invitor_name)
            .write_u32(self.faction_id)
            .write_str(&self.faction_name);
    }
);

sc_packet!(
    /// `SCExpeditionOwnerChangedPacket(id, id2, charName)`.
    SCExpeditionOwnerChangedPacket { id: u32, id2: u32, char_name: String } |self, s| {
        s.write_u32(self.id).write_u32(self.id2).write_str(&self.char_name);
    }
);

sc_packet!(
    /// `SCExpeditionRoleChangedPacket(id, role, charName)`.
    SCExpeditionRoleChangedPacket { id: u32, role: u8, char_name: String } |self, s| {
        s.write_u32(self.id).write_u8(self.role).write_str(&self.char_name);
    }
);

sc_packet!(
    /// `SCExpeditionRolePolicyChangedPacket(rolePolicy, success)`.
    SCExpeditionRolePolicyChangedPacket { policy: ExpeditionRolePolicy, success: bool } |self, s| {
        s.write(&self.policy).write_bool(self.success);
    }
);

sc_packet!(
    /// `SCExpeditionShowRenameUIPacket()` (empty body; never sent by the 1.2 C#; sent to a guild
    /// leader whose guild may be renamed, see `expedition::rename`). The 1.2 client's only path
    /// to the guild rename dialog (`FUN_391d2310` -> `FUN_392f8db0`).
    SCExpeditionShowRenameUIPacket {} |self, s| {}
);

sc_packet!(
    /// `SCExpeditionSponsorChangedPacket(faction, success)` (never sent by the 1.2 C#).
    SCExpeditionSponsorChangedPacket { faction: SystemFaction, success: bool } |self, s| {
        write_system_faction(&self.faction, s);
        s.write_bool(self.success);
    }
);

sc_packet!(
    /// `SCFactionCreatedPacket(faction, ownerObjId, members)`.
    SCFactionCreatedPacket {
        faction: SystemFaction,
        owner_obj_id: u32,
        /// (member obj id, member id, name)
        members: Vec<(u32, u32, String)>,
    } |self, s| {
        write_system_faction(&self.faction, s);
        s.write_bc(self.owner_obj_id).write_u8(self.members.len() as u8);
        for (obj, id, name) in &self.members {
            s.write_bc(*obj).write_u32(*id).write_str(name);
        }
    }
);

sc_packet!(
    /// `SCUnitExpeditionChangedPacket(unitId, characterId, kicker, unitName, id, expeditionId,
    /// expel)`.
    SCUnitExpeditionChangedPacket {
        obj_id: u32,
        character_id: u32,
        kicker: String,
        unit_name: String,
        id: u32,
        expedition_id: u32,
        expel: bool,
    } |self, s| {
        s.write_bc(self.obj_id)
            .write_u32(self.character_id)
            .write_str(&self.kicker)
            .write_str(&self.unit_name)
            .write_u32(self.id)
            .write_u32(self.expedition_id)
            .write_bool(self.expel);
    }
);

/// `SCItemTaskSuccessPacket(action, [new MoneyChange(amount)], [])`: the money-only form
/// `CreateExpedition` sends, built on the economy subsystem's definition (one per opcode).
pub fn item_task_money_packet(
    action: u8,
    money_change: i32,
) -> crate::systems::economy::item_packets::SCItemTaskSuccessPacket {
    crate::systems::economy::item_packets::SCItemTaskSuccessPacket {
        action,
        tasks: vec![crate::models::item_task::ItemTask::MoneyChange(
            money_change,
        )],
        force_remove: Vec::new(),
    }
}

cs_packet!(
    /// `CSCreateExpeditionPacket`.
    CSCreateExpeditionPacket { name: String, id: u32 }
    read |s| { Ok(Self { name: s.read_string()?, id: s.read_u32()? }) }
    handle |self, server, conn| {
        tracing::debug!("CreateExpedition, name: {}, id: {}", self.name, self.id);
        let p = active_char!(conn);
        expedition::create_expedition(server, &p, &self.name, self.id).await;
        Ok(())
    }
);

cs_packet!(
    /// `CSChangeExpeditionRolePolicyPacket`.
    CSChangeExpeditionRolePolicyPacket { policy: ExpeditionRolePolicy }
    read |s| { Ok(Self { policy: ExpeditionRolePolicy::read(s)? }) }
    handle |self, server, conn| {
        tracing::debug!("ChangeExpeditionRolePolicy, Id: {}, Role: {}", self.policy.expedition_id, self.policy.role);
        let p = active_char!(conn);
        expedition::change_role_policy(server, &p, self.policy).await;
        Ok(())
    }
);

cs_packet!(
    /// `CSChangeExpeditionMemberRolePacket`.
    CSChangeExpeditionMemberRolePacket { role: u8, id: u32 }
    read |s| { Ok(Self { role: s.read_u8()?, id: s.read_u32()? }) }
    handle |self, server, conn| {
        tracing::debug!("ChangeExpeditionMemberRole, Id: {}, Role: {}", self.id, self.role);
        let p = active_char!(conn);
        expedition::change_member_role(server, &p, self.role, self.id).await;
        Ok(())
    }
);

cs_packet!(
    /// `CSChangeExpeditionOwnerPacket`.
    CSChangeExpeditionOwnerPacket { id: u32 }
    read |s| { Ok(Self { id: s.read_u32()? }) }
    handle |self, server, conn| {
        tracing::debug!("ChangeExpeditionOwner, Id: {}", self.id);
        let p = active_char!(conn);
        expedition::change_owner(server, &p, self.id).await;
        Ok(())
    }
);

cs_packet!(
    /// `CSRenameExpeditionPacket` (1.2 `FUN_397ab420`: `{id, name, is_expedition}`). The same
    /// packet carries the guild rename (`is_expedition = 1`, `SCExpeditionShowRenameUI`; see
    /// `expedition::rename`) and the nation rename (`0`, `SCNationShowRenameUI`; RENAME-7).
    /// Not handled by the 1.2 C# (logged only).
    CSRenameExpeditionPacket { id: u32, name: String, is_expedition: bool }
    read |s| { Ok(Self { id: s.read_u32()?, name: s.read_string()?, is_expedition: s.read_bool()? }) }
    handle |self, server, conn| {
        tracing::debug!("RenameExpedition, Id: {}, Name: {}, IsExpedition: {}", self.id, self.name, self.is_expedition);
        let p = active_char!(conn);
        if self.is_expedition {
            expedition::rename(server, &p, self.id, &self.name, true).await;
        } else {
            crate::systems::social::nation::rename_nation(server, &p, self.id, &self.name).await;
        }
        Ok(())
    }
);

cs_packet!(
    /// `CSDismissExpeditionPacket` (empty struct).
    CSDismissExpeditionPacket {}
    read |s| { Ok(Self {}) }
    handle |self, server, conn| {
        tracing::debug!("DismissExpedition");
        let p = active_char!(conn);
        expedition::disband(server, &p).await;
        Ok(())
    }
);

cs_packet!(
    /// `CSInviteToExpeditionPacket`.
    CSInviteToExpeditionPacket { name: String }
    read |s| { Ok(Self { name: s.read_string()? }) }
    handle |self, server, conn| {
        tracing::debug!("InviteToExpedition, Name: {}", self.name);
        let p = active_char!(conn);
        expedition::invite(server, &p, &self.name);
        Ok(())
    }
);

cs_packet!(
    /// `CSReplyExpeditionInvitationPacket`.
    CSReplyExpeditionInvitationPacket { id: u32, id2: u32, join: bool }
    read |s| { Ok(Self { id: s.read_u32()?, id2: s.read_u32()?, join: s.read_bool()? }) }
    handle |self, server, conn| {
        tracing::debug!("ReplyExpeditionInvitation, Id: {}, Id2: {}, Join: {}", self.id, self.id2, self.join);
        let p = active_char!(conn);
        expedition::reply_invite(server, &p, self.id, self.id2, self.join).await;
        Ok(())
    }
);

cs_packet!(
    /// `CSLeaveExpeditionPacket`.
    CSLeaveExpeditionPacket {}
    read |s| { Ok(Self {}) }
    handle |self, server, conn| {
        tracing::debug!("LeaveExpedition");
        let p = active_char!(conn);
        expedition::leave(server, &p).await;
        Ok(())
    }
);

cs_packet!(
    /// `CSKickFromExpeditionPacket`.
    CSKickFromExpeditionPacket { id: u32 }
    read |s| { Ok(Self { id: s.read_u32()? }) }
    handle |self, server, conn| {
        tracing::debug!("KickFromExpedition, Id: {}", self.id);
        let p = active_char!(conn);
        expedition::kick(server, &p, self.id).await;
        Ok(())
    }
);

// 3.5 expedition request bodies from `x2game` vtable slot 2 (`3C2FDCD0`..`3C2FC320`).
// The Rust handlers for these newer operations are not implemented yet, so the packets are
// kept unregistered; the decoders below lock the wire layouts.

cs_packet!(
    /// `CSDeclareExpeditionWarPacket` (`sub_3C2FDCD0`: `BC id, i32 money`).
    CSDeclareExpeditionWarPacket { id: u32, money: i32 }
    read |s| { Ok(Self { id: s.read_bc()?, money: s.read_i32()? }) }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSExpeditionApplicantAcceptPacket` (`sub_3C2FBF20`: `i32 count<=50, u32×count`).
    CSExpeditionApplicantAcceptPacket { ids: Vec<u32> }
    read |s| {
        let count = s.read_i32()?.clamp(0, 50);
        let mut ids = Vec::with_capacity(count as usize);
        for _ in 0..count {
            ids.push(s.read_u32()?);
        }
        Ok(Self { ids })
    }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSExpeditionApplicantRejectPacket` (`sub_3C2FBF20`: `i32 count<=50, u32×count`).
    CSExpeditionApplicantRejectPacket { ids: Vec<u32> }
    read |s| {
        let count = s.read_i32()?.clamp(0, 50);
        let mut ids = Vec::with_capacity(count as usize);
        for _ in 0..count {
            ids.push(s.read_u32()?);
        }
        Ok(Self { ids })
    }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSExpeditionApplicantAddPacket` (`sub_3C2FBFB0`: `u32 type, string memo`).
    CSExpeditionApplicantAddPacket { type_: u32, memo: String }
    read |s| { Ok(Self { type_: s.read_u32()?, memo: s.read_string()? }) }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSExpeditionApplicantDelPacket` (`sub_3C2F1390`: `u32 type`).
    CSExpeditionApplicantDelPacket { type_: u32 }
    read |s| { Ok(Self { type_: s.read_u32()? }) }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSExpeditionApplicantsGetPacket` (`nullsub_1`: empty body).
    CSExpeditionApplicantsGetPacket {}
    read |_s| { Ok(Self {}) }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSExpeditionBeginnerJoinPacket` (`sub_3C0C7E90`: `u32 id`).
    CSExpeditionBeginnerJoinPacket { id: u32 }
    read |s| { Ok(Self { id: s.read_u32()? }) }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSExpeditionExpAddPacket` (`sub_3C2FDE10`: `u32 type, i32 addExp`).
    CSExpeditionExpAddPacket { type_: u32, add_exp: i32 }
    read |s| { Ok(Self { type_: s.read_u32()?, add_exp: s.read_i32()? }) }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSExpeditionImmigrationCancelPacket` (`nullsub_1`: empty body).
    CSExpeditionImmigrationCancelPacket {}
    read |_s| { Ok(Self {}) }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSExpeditionImmigrationReplyPacket` (`sub_3C301910`: `bool result, u32 type`).
    CSExpeditionImmigrationReplyPacket { result: bool, type_: u32 }
    read |s| { Ok(Self { result: s.read_bool()?, type_: s.read_u32()? }) }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSExpeditionImmigrationRequestPacket` (`sub_3C2F1390`: `u32 type`).
    CSExpeditionImmigrationRequestPacket { type_: u32 }
    read |s| { Ok(Self { type_: s.read_u32()? }) }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSExpeditionInterestUpdatePacket` (`sub_3C2FDE60`: `u32 type, u16 interest`).
    CSExpeditionInterestUpdatePacket { type_: u32, interest: u16 }
    read |s| { Ok(Self { type_: s.read_u32()?, interest: s.read_u16()? }) }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSExpeditionLevelUpPacket` (`sub_3C0C7E90`: `u32 id`).
    CSExpeditionLevelUpPacket { id: u32 }
    read |s| { Ok(Self { id: s.read_u32()? }) }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSExpeditionMotdUpdatePacket` (`sub_3C2FDFC0`: `u32 type, string title, string content`).
    CSExpeditionMotdUpdatePacket { type_: u32, title: String, content: String }
    read |s| {
        Ok(Self {
            type_: s.read_u32()?,
            title: s.read_string()?,
            content: s.read_string()?,
        })
    }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSExpeditionRecruitmentAddPacket` (`sub_3C2FC060`: `u16 interest, i32 day, string introduce`).
    CSExpeditionRecruitmentAddPacket { interest: u16, day: i32, introduce: String }
    read |s| {
        Ok(Self {
            interest: s.read_u16()?,
            day: s.read_i32()?,
            introduce: s.read_string()?,
        })
    }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSExpeditionRecruitmentDelPacket` (`nullsub_1`: empty body).
    CSExpeditionRecruitmentDelPacket {}
    read |_s| { Ok(Self {}) }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSExpeditionRecruitmentsGetPacket` (`sub_3C2FC120`: `bool, i16 page, u16 interest,
    /// u32 type, u32 type, string name, u8 sortType`).
    CSExpeditionRecruitmentsGetPacket {
        unk: bool,
        page: i16,
        interest: u16,
        type1: u32,
        type2: u32,
        name: String,
        sort_type: u8,
    }
    read |s| {
        Ok(Self {
            unk: s.read_bool()?,
            page: s.read_i16()?,
            interest: s.read_u16()?,
            type1: s.read_u32()?,
            type2: s.read_u32()?,
            name: s.read_string()?,
            sort_type: s.read_u8()?,
        })
    }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSExpeditionSummonGetPacket` (`sub_3C2FC240`: `i32 count<=50, string×count`).
    CSExpeditionSummonGetPacket { names: Vec<String> }
    read |s| {
        let count = s.read_i32()?.clamp(0, 50);
        let mut names = Vec::with_capacity(count as usize);
        for _ in 0..count {
            names.push(s.read_string()?);
        }
        Ok(Self { names })
    }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSExpeditionSummonReplyPacket` (`sub_3C2FC320`: `bool result, string name`).
    CSExpeditionSummonReplyPacket { result: bool, name: String }
    read |s| { Ok(Self { result: s.read_bool()?, name: s.read_string()? }) }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSExpeditionWarKillScorePacket` (`nullsub_1`: empty body).
    CSExpeditionWarKillScorePacket {}
    read |_s| { Ok(Self {}) }
    handle |self, server, conn| { Ok(()) }
);

pub fn register(reg: &mut PacketRegistry) {
    reg.register::<CSCreateExpeditionPacket>(LEVEL_ENCRYPTED, cs::CSCreateExpeditionPacket);
    // CSChangeExpeditionSponsorPacket has no 1.2 opcode (0xfff).
    reg.register::<CSChangeExpeditionRolePolicyPacket>(
        LEVEL_ENCRYPTED,
        cs::CSChangeExpeditionRolePolicyPacket,
    );
    reg.register::<CSChangeExpeditionMemberRolePacket>(
        LEVEL_ENCRYPTED,
        cs::CSChangeExpeditionMemberRolePacket,
    );
    reg.register::<CSChangeExpeditionOwnerPacket>(
        LEVEL_ENCRYPTED,
        cs::CSChangeExpeditionOwnerPacket,
    );
    reg.register::<CSRenameExpeditionPacket>(LEVEL_ENCRYPTED, cs::CSRenameExpeditionPacket);
    reg.register::<CSDismissExpeditionPacket>(LEVEL_ENCRYPTED, cs::CSDismissExpeditionPacket);
    reg.register::<CSInviteToExpeditionPacket>(LEVEL_ENCRYPTED, cs::CSInviteToExpeditionPacket);
    reg.register::<CSReplyExpeditionInvitationPacket>(
        LEVEL_ENCRYPTED,
        cs::CSReplyExpeditionInvitationPacket,
    );
    reg.register::<CSLeaveExpeditionPacket>(LEVEL_ENCRYPTED, cs::CSLeaveExpeditionPacket);
    reg.register::<CSKickFromExpeditionPacket>(LEVEL_ENCRYPTED, cs::CSKickFromExpeditionPacket);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::systems::social::packets::body;

    #[test]
    fn expedition_packets_are_byte_exact() {
        let mut s = PacketStream::new();
        s.write_bc(0x123456)
            .write_u32(7)
            .write_str("K")
            .write_str("Bob")
            .write_u32(5)
            .write_u32(0)
            .write_bool(true);
        assert_eq!(
            body(&SCUnitExpeditionChangedPacket {
                obj_id: 0x123456,
                character_id: 7,
                kicker: "K".into(),
                unit_name: "Bob".into(),
                id: 5,
                expedition_id: 0,
                expel: true,
            }),
            s.into_bytes()
        );
        assert_eq!(
            body(&item_task_money_packet(
                ITEM_TASK_EXPEDITION_CREATION,
                -10000
            )),
            // action, count, MoneyChange(type, tLogt=0, amount), forceRemove count, type, lockslot, flags
            vec![73, 1, 1, 0, 0xF0, 0xD8, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        let f = SystemFaction {
            id: 9,
            name: "G".into(),
            mother_id: 101,
            owner_id: 3,
            owner_name: "O".into(),
            political_system: 1,
            ..SystemFaction::default()
        };
        let mut s = PacketStream::new();
        write_system_faction(&f, &mut s);
        s.write_bc(0x10)
            .write_u8(1)
            .write_bc(0x10)
            .write_u32(3)
            .write_str("O");
        assert_eq!(
            body(&SCFactionCreatedPacket {
                faction: f,
                owner_obj_id: 0x10,
                members: vec![(0x10, 3, "O".into())],
            }),
            s.into_bytes()
        );
        assert_eq!(
            body(&SCExpeditionRoleChangedPacket {
                id: 1,
                role: 255,
                char_name: "A".into()
            }),
            vec![1, 0, 0, 0, 255, 1, 0, b'A']
        );
        assert_eq!(
            body(&SCExpeditionOwnerChangedPacket {
                id: 1,
                id2: 2,
                char_name: "".into()
            }),
            vec![1, 0, 0, 0, 2, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            body(&SCExpeditionDismissedPacket {
                id: 2,
                success: true
            }),
            vec![2, 0, 0, 0, 1]
        );
        assert_eq!(
            body(&SCExpeditionInvitationPacket {
                invitor_id: 1,
                invitor_name: "a".into(),
                faction_id: 2,
                faction_name: "b".into()
            }),
            vec![1, 0, 0, 0, 1, 0, b'a', 2, 0, 0, 0, 1, 0, b'b']
        );
        assert!(body(&SCExpeditionShowRenameUIPacket {}).is_empty());

        assert_eq!(
            body(&SCExpeditionExpAddPacket { add_exp: -2 }),
            (-2i32).to_le_bytes().to_vec()
        );
        assert_eq!(
            body(&SCExpeditionMemberListEndPacket { total: 3, type_: 4 }),
            vec![3, 0, 0, 0, 4, 0, 0, 0]
        );
        let mut e = vec![7u8];
        e.extend(0x0102_0304_0506_0708u64.to_le_bytes());
        assert_eq!(
            body(&SCExpeditionRejoinFailPacket {
                fail_type: 7,
                remaining_time: 0x0102_0304_0506_0708,
            }),
            e
        );
        assert_eq!(
            body(&SCExpeditionSummonGetPacket { types: vec![5, 6] }),
            vec![2, 0, 0, 0, 5, 0, 0, 0, 6, 0, 0, 0]
        );
        let many = body(&SCExpeditionSummonGetPacket { types: vec![5; 51] });
        assert_eq!(&many[..4], &50i32.to_le_bytes());
        assert_eq!(many.len(), 4 + 50 * 4);
        let mut e = vec![3, 2, 1];
        e.extend(0x1122_3344i32.to_le_bytes());
        assert_eq!(
            body(&SCExpeditionWarDeclarationMoneyPacket {
                id: 0x010203,
                money: 0x1122_3344,
            }),
            e
        );
        let mut e = 2u16.to_le_bytes().to_vec();
        e.extend_from_slice(b"Ab");
        e.extend(9u32.to_le_bytes());
        for v in [1.0f32, 2.5, 3.5] {
            e.extend(v.to_le_bytes());
        }
        assert_eq!(
            body(&SCExpeditionSummonSuggestPacket {
                name: "Ab".into(),
                zone_id: 9,
                pos: [1.0, 2.5, 3.5],
            }),
            e
        );

        assert_eq!(
            body(&SCExpeditionApplicantAcceptPacket { id: 5 }),
            5u32.to_le_bytes().to_vec()
        );
        assert_eq!(
            body(&SCExpeditionApplicantRejectPacket { id: 5 }),
            5u32.to_le_bytes().to_vec()
        );
        let mut e = vec![1];
        e.extend(2u16.to_le_bytes());
        e.extend_from_slice(b"Ab");
        assert_eq!(
            body(&SCExpeditionApplicantResultPacket {
                result: true,
                name: "Ab".into(),
            }),
            e
        );
        assert_eq!(
            body(&SCExpeditionImmgrationPacket { type_: 1, type2: 2 }),
            vec![1, 0, 0, 0, 2, 0, 0, 0]
        );
        assert_eq!(
            body(&SCExpeditionImmgrationCancelPacket { id: 5 }),
            5u32.to_le_bytes().to_vec()
        );
        assert_eq!(
            body(&SCExpeditionImmgrationRequestPacket { id: 5 }),
            5u32.to_le_bytes().to_vec()
        );
        assert_eq!(
            body(&SCExpeditionRecruitmentAddPacket { id: 5 }),
            5u32.to_le_bytes().to_vec()
        );
        assert_eq!(body(&SCExpeditionSummonPacket { count: 7 }), vec![7]);

        let f = SystemFaction {
            id: 9,
            name: "G".into(),
            ..SystemFaction::default()
        };
        let mut e = PacketStream::new();
        write_system_faction(&f, &mut e);
        e.write_bc(0x10).write_u8(1);
        e.write_bc(0x11).write_u32(2).write_str("M");
        let p = SCExpeditionCreatedPacket {
            faction: f,
            leader_id: 0x10,
            members: vec![ExpeditionCreatedMember {
                obj_id: 0x11,
                type_: 2,
                name: "M".into(),
            }],
        };
        assert_eq!(body(&p), e.into_bytes());
        let many = SCExpeditionCreatedPacket {
            faction: SystemFaction::default(),
            leader_id: 1,
            members: vec![
                ExpeditionCreatedMember {
                    obj_id: 2,
                    type_: 0,
                    name: String::new(),
                };
                5
            ],
        };
        let b = body(&many);
        // SystemFaction default: id 4 + mother 4 + name 2 + owner 4 + ownerName 2 + 1 + 1
        // + created 8 + 3 bools/bytes + renameTime 8 = 37; then BC 3 + count 1 + 4*6.
        assert_eq!(b.len(), 37 + 3 + 1 + 4 * (3 + 4 + 2));
        assert_eq!(b[40], 4);

        let checkpoint = SCExpeditionWarStatePacket {
            type_: 1,
            type2: 2,
            start: false,
            protect_date: 0x0102_0304_0506_0708,
            terminated: true,
        };
        let mut e = PacketStream::new();
        e.write_u32(1)
            .write_u32(2)
            .write_bool(false)
            .write_u64(0x0102_0304_0506_0708)
            .write_bool(true);
        assert_eq!(body(&checkpoint), e.into_bytes());
        let started = SCExpeditionWarStatePacket {
            start: true,
            ..checkpoint
        };
        let mut e = PacketStream::new();
        e.write_u32(1)
            .write_u32(2)
            .write_bool(true)
            .write_bool(true);
        assert_eq!(body(&started), e.into_bytes());

        // ApplicantsGet: always writes 50 rows; an empty row is 22 bytes.
        let empty = body(&SCExpeditionApplicantsGetPacket::default());
        assert_eq!(empty.len(), 8 + 50 * 22);
        assert_eq!(&empty[..8], &[0; 8]);
        let applicant = ExpeditionApplicant {
            id: 1,
            name: "A".into(),
            level: 2,
            heir_level: 3,
            type_: 4,
            memo: "m".into(),
            reg_time: 5,
        };
        let one = body(&SCExpeditionApplicantsGetPacket {
            total_count: 9,
            count: 1,
            applicants: vec![applicant],
        });
        let mut e = PacketStream::new();
        e.write_i32(9)
            .write_i32(1)
            .write_u32(1)
            .write_str("A")
            .write_u8(2)
            .write_u8(3)
            .write_u32(4)
            .write_str("m")
            .write_u64(5);
        assert_eq!(&one[..e.as_bytes().len()], e.as_bytes());
        assert_eq!(one.len(), 8 + 50 * 22 + 2);

        let desc = SCExpeditionDescPacket {
            faction: SystemFaction::default(),
            type_: 1,
            exp: -2,
            protect_date: 3,
            war_deposit: -4,
            daily_exp: -5,
            last_exp_update: 6,
            is_level_update: true,
            interest: 7,
            motd_title: "T".into(),
            motd_content: "C".into(),
            win: 8,
            lose: 9,
            draw: 10,
            type2: 11,
            type3: 12,
        };
        let mut e = PacketStream::new();
        write_system_faction(&SystemFaction::default(), &mut e);
        e.write_u32(1)
            .write_i32(-2)
            .write_u64(3)
            .write_i32(-4)
            .write_i32(-5)
            .write_u64(6)
            .write_bool(true)
            .write_u16(7)
            .write_str("T")
            .write_str("C")
            .write_i32(8)
            .write_i32(9)
            .write_i32(10)
            .write_u32(11)
            .write_u32(12);
        assert_eq!(body(&desc), e.into_bytes());

        let rows = body(&SCExpeditionImmigrationListPacket {
            entries: vec![
                ExpeditionImmigrationEntry {
                    type_: 1,
                    type2: 2,
                    member_count: 3,
                    total_gear_score: 4,
                };
                101
            ],
        });
        assert_eq!(&rows[..4], &100i32.to_le_bytes());
        assert_eq!(rows.len(), 4 + 100 * 16);

        let list = body(&SCExpeditionListPacket {
            factions: vec![
                SystemFaction {
                    id: 9,
                    name: "G".into(),
                    ..SystemFaction::default()
                };
                21
            ],
        });
        assert_eq!(list[0], 20);
        assert_eq!(list.len(), 1 + 20 * (37 + 1));

        // RecruitmentsGet: header 12 + always 15 rows (37 bytes each) + applyCount 1.
        let empty_recruits = body(&SCExpeditionRecruitmentsGetPacket::default());
        assert_eq!(empty_recruits.len(), 12 + 15 * 37 + 1);
        assert_eq!(empty_recruits[12 + 15 * 37], 0);
        let one_recruit = body(&SCExpeditionRecruitmentsGetPacket {
            total: 1,
            page: 2,
            count: 3,
            recruitments: vec![ExpeditionRecruitment {
                type_: 4,
                name: "N".into(),
                type2: 5,
                owner_name: "O".into(),
                introduce: "I".into(),
                reg_time: 6,
                end_time: 7,
                interest: 8,
                member_count: 9,
                apply: true,
            }],
            apply_count: 10,
        });
        assert_eq!(one_recruit.len(), 12 + 15 * 37 + 1 + 3);
        assert_eq!(one_recruit[12], 4);
        assert_eq!(*one_recruit.last().unwrap(), 10);

        let histories = body(&SCExpeditionWarHistoriesPacket {
            histories: vec![
                ExpeditionWarHistory {
                    type_: 1,
                    declarer_name: "A".into(),
                    type2: 2,
                    defendant_name: "B".into(),
                    declare_date: 3,
                    declarer_kills: 4,
                    defendant_kills: 5,
                };
                31
            ],
        });
        assert_eq!(histories[0], 30);
        assert_eq!(histories.len(), 1 + 30 * (4 + 3 + 4 + 3 + 8 + 4 + 4));

        let row = ExpeditionWarHistory {
            type_: 1,
            declarer_name: "A".into(),
            type2: 2,
            defendant_name: "B".into(),
            declare_date: 3,
            declarer_kills: 4,
            defendant_kills: 5,
        };
        assert_eq!(
            body(&SCNotifyExpeditionWarResultPacket {
                type_: 1,
                type2: 2,
                result: 3,
            }),
            vec![1, 0, 0, 0, 2, 0, 0, 0, 3]
        );
        let expd = body(&SCExpdWarHistoriesPacket {
            histories: vec![row.clone(); 2],
        });
        assert_eq!(&expd[..4], &2i32.to_le_bytes());
        assert_eq!(expd.len(), 4 + 2 * 30);
        let capped = body(&SCExpdWarHistoriesPacket {
            histories: vec![row; 31],
        });
        assert_eq!(&capped[..4], &30i32.to_le_bytes());
        assert_eq!(capped.len(), 4 + 30 * 30);

        let kills = body(&SCExpeditionWarKillScorePacket {
            remain_time: 0x0102_0304_0506_0708,
            our_total_kills: 1,
            enemy_total_kills: 2,
            our_kills: vec![ExpeditionWarOurKills { type_: 3, kills: 4 }; 11],
            enemies: vec![
                ExpeditionWarEnemy {
                    type_: 5,
                    name: "E".into(),
                    kills: 6,
                    eab: [7, 8, 9],
                };
                11
            ],
        });
        let mut e = PacketStream::new();
        e.write_u64(0x0102_0304_0506_0708).write_u32(1).write_u32(2);
        for _ in 0..10 {
            e.write_u32(3).write_u16(4);
        }
        e.write_u8(10);
        for _ in 0..10 {
            e.write_u32(5)
                .write_str("E")
                .write_u16(6)
                .write_raw(&[7, 8, 9]);
        }
        assert_eq!(kills, e.into_bytes());
    }

    #[test]
    fn system_faction_wire_order_matches_sub_3c489f10() {
        let f = SystemFaction {
            id: 9,
            name: "G".into(),
            mother_id: 101,
            owner_id: 3,
            owner_name: "O".into(),
            unit_owner_type: -2,
            political_system: 1,
            created: 0x0102_0304_0506_0708,
            aggro_link: true,
            diplomacy_target: false,
            allow_change_name: 7,
            rename_time: 0x1112_1314_1516_1718,
            ..SystemFaction::default()
        };
        let mut s = PacketStream::new();
        s.write_u32(9)
            .write_u32(101)
            .write_str("G")
            .write_u32(3)
            .write_str("O")
            .write_i8(-2)
            .write_u8(1)
            .write_i64(0x0102_0304_0506_0708)
            .write_bool(true)
            .write_bool(false)
            .write_u8(7)
            .write_i64(0x1112_1314_1516_1718);
        let mut got = PacketStream::new();
        write_system_faction(&f, &mut got);
        assert_eq!(got.into_bytes(), s.into_bytes());
    }

    #[test]
    fn role_policy_list_clamps_to_20() {
        let p = ExpeditionRolePolicy {
            expedition_id: 1,
            role: 0,
            name: "R".into(),
            dominion_declare: false,
            invite: false,
            expel: false,
            promote: false,
            dismiss: false,
            chat: false,
            manager_chat: false,
            siege_master: false,
            join_siege: false,
        };
        let b = body(&crate::packets::world::SCExpeditionRolePolicyListPacket {
            policies: vec![p; 21],
        });
        assert_eq!(b[0], 20);
        assert_eq!(b.len(), 1 + 20 * (4 + 1 + 2 + 1 + 9));
    }

    #[test]
    fn role_policy_round_trip() {
        let p = ExpeditionRolePolicy {
            expedition_id: 4,
            role: 2,
            name: "Officer".into(),
            dominion_declare: true,
            invite: true,
            expel: false,
            promote: false,
            dismiss: false,
            chat: true,
            manager_chat: false,
            siege_master: false,
            join_siege: true,
        };
        let bytes = body(&SCExpeditionRolePolicyChangedPacket {
            policy: p.clone(),
            success: true,
        });
        let mut s = PacketStream::from_bytes(bytes.clone());
        let read = ExpeditionRolePolicy::read(&mut s).unwrap();
        assert_eq!(read, p);
        assert!(s.read_bool().unwrap());
        assert_eq!(bytes.len(), 4 + 1 + 2 + 7 + 9 + 1);
    }

    #[test]
    fn cs_expedition_35_bodies_decode_from_x2game_layouts() {
        use crate::net::registry::ClientPacket;
        fn decode<T: ClientPacket>(bytes: Vec<u8>) -> T {
            let mut s = PacketStream::from_bytes(bytes);
            T::read(&mut s).unwrap()
        }
        let mut s = PacketStream::new();
        s.write_bc(0x010203).write_i32(-5);
        assert_eq!(
            decode::<CSDeclareExpeditionWarPacket>(s.into_bytes()),
            CSDeclareExpeditionWarPacket {
                id: 0x010203,
                money: -5
            }
        );

        let mut s = PacketStream::new();
        s.write_i32(2).write_u32(5).write_u32(6);
        assert_eq!(
            decode::<CSExpeditionApplicantAcceptPacket>(s.into_bytes()).ids,
            vec![5, 6]
        );
        let mut s = PacketStream::new();
        s.write_i32(51);
        for _ in 0..51 {
            s.write_u32(7);
        }
        let reject = decode::<CSExpeditionApplicantRejectPacket>(s.into_bytes());
        assert_eq!(reject.ids.len(), 50);
        assert!(reject.ids.iter().all(|&id| id == 7));

        let mut s = PacketStream::new();
        s.write_u32(9).write_str("ab");
        assert_eq!(
            decode::<CSExpeditionApplicantAddPacket>(s.into_bytes()),
            CSExpeditionApplicantAddPacket {
                type_: 9,
                memo: "ab".into()
            }
        );
        assert_eq!(
            decode::<CSExpeditionApplicantDelPacket>(9u32.to_le_bytes().to_vec()).type_,
            9
        );
        assert_eq!(
            decode::<CSExpeditionApplicantsGetPacket>(Vec::new()),
            CSExpeditionApplicantsGetPacket {}
        );
        assert_eq!(
            decode::<CSExpeditionBeginnerJoinPacket>(5u32.to_le_bytes().to_vec()).id,
            5
        );
        let mut s = PacketStream::new();
        s.write_u32(3).write_i32(-4);
        assert_eq!(
            decode::<CSExpeditionExpAddPacket>(s.into_bytes()),
            CSExpeditionExpAddPacket {
                type_: 3,
                add_exp: -4
            }
        );
        assert_eq!(
            decode::<CSExpeditionImmigrationCancelPacket>(Vec::new()),
            CSExpeditionImmigrationCancelPacket {}
        );
        let mut s = PacketStream::new();
        s.write_bool(true).write_u32(8);
        assert_eq!(
            decode::<CSExpeditionImmigrationReplyPacket>(s.into_bytes()),
            CSExpeditionImmigrationReplyPacket {
                result: true,
                type_: 8
            }
        );
        assert_eq!(
            decode::<CSExpeditionImmigrationRequestPacket>(8u32.to_le_bytes().to_vec()).type_,
            8
        );
        let mut s = PacketStream::new();
        s.write_u32(2).write_u16(0x1234);
        assert_eq!(
            decode::<CSExpeditionInterestUpdatePacket>(s.into_bytes()),
            CSExpeditionInterestUpdatePacket {
                type_: 2,
                interest: 0x1234
            }
        );
        assert_eq!(
            decode::<CSExpeditionLevelUpPacket>(6u32.to_le_bytes().to_vec()).id,
            6
        );
        let mut s = PacketStream::new();
        s.write_u32(4).write_str("t").write_str("c");
        assert_eq!(
            decode::<CSExpeditionMotdUpdatePacket>(s.into_bytes()),
            CSExpeditionMotdUpdatePacket {
                type_: 4,
                title: "t".into(),
                content: "c".into()
            }
        );
        let mut s = PacketStream::new();
        s.write_u16(11).write_i32(12).write_str("intro");
        assert_eq!(
            decode::<CSExpeditionRecruitmentAddPacket>(s.into_bytes()),
            CSExpeditionRecruitmentAddPacket {
                interest: 11,
                day: 12,
                introduce: "intro".into()
            }
        );
        assert_eq!(
            decode::<CSExpeditionRecruitmentDelPacket>(Vec::new()),
            CSExpeditionRecruitmentDelPacket {}
        );
        let mut s = PacketStream::new();
        s.write_bool(true)
            .write_i16(2)
            .write_u16(3)
            .write_u32(4)
            .write_u32(5)
            .write_str("Name")
            .write_u8(6);
        assert_eq!(
            decode::<CSExpeditionRecruitmentsGetPacket>(s.into_bytes()),
            CSExpeditionRecruitmentsGetPacket {
                unk: true,
                page: 2,
                interest: 3,
                type1: 4,
                type2: 5,
                name: "Name".into(),
                sort_type: 6
            }
        );
        let mut s = PacketStream::new();
        s.write_i32(2).write_str("a").write_str("b");
        assert_eq!(
            decode::<CSExpeditionSummonGetPacket>(s.into_bytes()).names,
            vec!["a".to_string(), "b".to_string()]
        );
        let mut s = PacketStream::new();
        s.write_bool(false).write_str("x");
        assert_eq!(
            decode::<CSExpeditionSummonReplyPacket>(s.into_bytes()),
            CSExpeditionSummonReplyPacket {
                result: false,
                name: "x".into()
            }
        );
        assert_eq!(
            decode::<CSExpeditionWarKillScorePacket>(Vec::new()),
            CSExpeditionWarKillScorePacket {}
        );
    }
}
