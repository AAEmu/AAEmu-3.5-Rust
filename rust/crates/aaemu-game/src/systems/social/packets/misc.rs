//! Remaining social packets: dominion / national tax, renames, chat bubbles / NPC chat / spam
//! reports and achievements. Most of them have no sender in the 1.2 C# (noted on each); they
//! exist so the owning features can be ported against them.

use aaemu_commons::helpers::convert_coord_to_long;
use aaemu_commons::{Marshal, PacketStream};
use chrono::{DateTime, Utc};

use super::{active_char, cs_packet, sc_packet};
use crate::models::char_data::CountUnreadMail;
use crate::net::packet::LEVEL_ENCRYPTED;
use crate::net::registry::PacketRegistry;
use crate::opcodes::{cs, sc};
use crate::packets::packet_def;
use crate::systems::social::achievement::AchievementInfo;
use crate::systems::social::dominion::{
    DominionData, DominionSiegeTimers, DominionTerritoryData, DominionUnkData,
};

// ---- Dominion ----

sc_packet!(
    /// `SCDominionDataPacket(dominionData, newlyDeclared, finalDataByRequest)` (sent by the
    /// `DeclareDominion` special effect).
    SCDominionDataPacket { dominion: DominionData, newly_declared: bool, final_data_by_request: bool } |self, s| {
        s.write(&self.dominion)
            .write_bool(self.newly_declared)
            .write_bool(self.final_data_by_request);
    }
);

sc_packet!(
    /// Original 1.2 opcode 0xe9. Native Deserialize 0x397B4840 reads the reign timestamp
    /// only when `new_owner` is nonzero; zero is a phase/team update without an owner change.
    SCSiegeStatePacket {
        id: u16,
        territory_data: DominionTerritoryData,
        siege_timers: DominionSiegeTimers,
        new_owner: u32,
        reign_start_time: DateTime<Utc>
    } |self, s| {
        s.write_u16(self.id)
            .write(&self.territory_data)
            .write(&self.siege_timers)
            .write_u32(self.new_owner);
        if self.new_owner != 0 {
            s.write_date_time(self.reign_start_time);
        }
    }
);

sc_packet!(
    /// Native 1.2 Deserialize 0x397B48C0: declaration of the offense expedition/team.
    SCSiegeDeclaredPacket { id: u16, offense: DominionUnkData } |self, s| {
        s.write_u16(self.id).write(&self.offense);
    }
);

sc_packet!(
    /// `SCSiegeSubHqPacket(id, subHq)` (`sub_3C4CC590`: `u16 id`, then `sub_3C89EDC0`
    /// `DominionUnkData`).
    SCSiegeSubHqPacket { id: u16, sub_hq: DominionUnkData } |self, s| {
        s.write_u16(self.id).write(&self.sub_hq);
    }
);

/// `SCSiegeZoneConfigPacket(entries)` (`sub_3C4C7AB0`): `i32 count` clamped to 10, then per
/// entry `u16 type` and `bool declaredominion`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SCSiegeZoneConfigPacket {
    pub entries: Vec<(u16, bool)>,
}
packet_def!(
    SCSiegeZoneConfigPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSiegeZoneConfigPacket
);
impl Marshal for SCSiegeZoneConfigPacket {
    fn write(&self, s: &mut PacketStream) {
        let count = self.entries.len().min(10);
        s.write_i32(count as i32);
        for &(type_, declared) in self.entries.iter().take(10) {
            s.write_u16(type_).write_bool(declared);
        }
    }
}

sc_packet!(
    /// Native 1.2 Deserialize 0x397B48F0. The client sets defender.limit to defender.nr.
    SCSiegeReinforcePacket { id: u16 } |self, s| {
        s.write_u16(self.id);
    }
);

sc_packet!(
    /// Native 1.2 Deserialize 0x397B4910. Names are resolved through CSRequestCharBrief.
    SCSiegeMemberPacket { id: u16, expedition_id: u32, character_id: u32, added: bool } |self, s| {
        s.write_u16(self.id).write_u32(self.expedition_id)
            .write_u32(self.character_id).write_bool(self.added);
    }
);

sc_packet!(
    /// Native 1.2 Deserialize 0x397B4970: seven tower-alert indices (0..6). A character-zero
    /// alert omits the name entirely; otherwise this uses the native CharBrief name encoding.
    SCSiegeAlertPacket { id: u16, alert: u8, character_id: u32, name: String } |self, s| {
        s.write_u16(self.id).write_u8(self.alert).write_u32(self.character_id);
        if self.character_id != 0 {
            s.write_str(&self.name);
        }
    }
);

sc_packet!(
    /// Native 1.2 `OnDominionDeleted` (opcode 0x01e). Deserializer `FUN_397b79f0` reads the
    /// zone group; the client drops its cached dominion record and fires the deleted alarm.
    SCDominionDeletedPacket { id: u16 } |self, s| {
        s.write_u16(self.id);
    }
);

sc_packet!(
    /// Native 1.2: zone group, new expedition, reign-start Unix seconds and the
    /// announcement choice (`true` = bestowed, `false` = declared).
    SCDominionOwnerChangedPacket { id: u16, unk_id: u32, rst: u64, bestowed: bool } |self, s| {
        s.write_u16(self.id)
            .write_u32(self.unk_id)
            .write_u64(self.rst)
            .write_bool(self.bestowed);
    }
);

/// `SCDominionTaxChangedPacket(zoneGroupId, peaceTaxMoney, peaceTaxAaPoint, balanced)`
/// (3.5 opcode 0x079, IDA reader sub_399298C0): peace-tax ledger update; the 1.2 packet was
/// named `SCDominionTaxBalancedPacket` (0x023). The client clears its cached current
/// house/hunt tax and stores the two peace values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCDominionTaxChangedPacket {
    pub id: u16,
    pub peace_tax_money: i32,
    pub peace_tax_aa_point: i32,
    pub balanced: bool,
}

packet_def!(
    SCDominionTaxChangedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCDominionTaxChangedPacket
);

impl Marshal for SCDominionTaxChangedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.id)
            .write_i32(self.peace_tax_money)
            .write_i32(self.peace_tax_aa_point)
            .write_bool(self.balanced);
    }
}

/// `SCDominionNonPvpStartedPacket` (3.5 opcode 0x09B; IDA reader sub_39929920): a u16 zone
/// group, a DateTime start and a u16 duration in minutes. The 1.2 opcode table named it
/// `CDominionStartUnkPacket`. The client caches `start + minutes*60` as the window end.
#[derive(Debug, Clone, PartialEq)]
pub struct SCDominionNonPvPStartedPacket {
    pub id: u16,
    pub start: DateTime<Utc>,
    pub minutes: u16,
}

packet_def!(
    SCDominionNonPvPStartedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCDominionNonPvpStartedPacket
);

impl Marshal for SCDominionNonPvPStartedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.id)
            .write_date_time(self.start)
            .write_u16(self.minutes);
    }
}

/// `SCDominionNonPvpStoppedPacket` (3.5 opcode 0x2C4; IDA reader sub_39929970): the zone
/// group. The 1.2 opcode table named it `SCDominionEndUnkPacket`. The client clears its cached
/// window end.
#[derive(Debug, Clone, PartialEq)]
pub struct SCDominionNonPvPStoppedPacket {
    pub id: u16,
}

packet_def!(
    SCDominionNonPvPStoppedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCDominionNonPvpStoppedPacket
);

impl Marshal for SCDominionNonPvPStoppedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.id);
    }
}

sc_packet!(
    /// `SCDominionTaxRatePacket(id, taxRate)` (not sent by the 1.2 C#).
    SCDominionTaxRatePacket { id: u16, tax_rate: i32 } |self, s| {
        s.write_u16(self.id).write_i32(self.tax_rate);
    }
);

sc_packet!(
    /// `SCNationalMonumentChangedPacket(zone, nationalMonumentDbId, x, y, z)` (0x022; the 1.2
    /// client handler `FUN_392f35f0` stores `dbId` and the three coordinates in the dominion
    /// record; never sent by the 1.2 C#). `dbId` is the persistent doodad row id of the
    /// territory statue (`siege_zones.monument_doodad_id`).
    SCNationalMonumentChangedPacket {
        id: u16,
        national_monument_db_id: i64,
        x: f32,
        y: f32,
        z: f32
    } |self, s| {
        s.write_u16(self.id)
            .write_i64(self.national_monument_db_id)
            .write_i64(convert_coord_to_long(self.x))
            .write_i64(convert_coord_to_long(self.y))
            .write_f32(self.z);
    }
);

sc_packet!(
    /// `SCNationalTaxRatePacket(zone, taxRate, prevTaxRate, changedTime)` (0x021; the 1.2
    /// client handler `FUN_392f39b0` stores the rate and time in the dominion record and shows
    /// ui_texts 5675; never sent by the 1.2 C#). The rate is permille/10 (0-1000).
    SCNationalTaxRatePacket { id: u16, tax_rate: i32, prev_tax_rate: i32, changed_time: DateTime<Utc> } |self, s| {
        s.write_u16(self.id)
            .write_i32(self.tax_rate)
            .write_i32(self.prev_tax_rate)
            .write_date_time(self.changed_time);
    }
);

cs_packet!(
    /// `CSUpdateDominionTaxRatePacket` (0x012): the expedition leader sets the territory tax.
    CSUpdateDominionTaxRatePacket { id: u16, tax_rate: i32 }
    read |s| { Ok(Self { id: s.read_u16()?, tax_rate: s.read_i32()? }) }
    handle |self, server, conn| {
        let player = active_char!(conn);
        crate::systems::social::dominion::update_tax_rate(server, &player, self.id, self.tax_rate);
        Ok(())
    }
);

cs_packet!(
    /// `CSDominionUpdateNationalTaxRatePacket` (0x157, level 5): `{zoneGroup u16, rate i32}`
    /// (C# 3.5 `CSDominionUpdateNationalTaxRatePacket.Read`: `ReadUInt16`, `ReadInt32`).
    CSDominionUpdateNationalTaxRatePacket { id: u16, tax_rate: i32 }
    read |s| { Ok(Self { id: s.read_u16()?, tax_rate: s.read_i32()? }) }
    handle |self, server, conn| {
        let player = active_char!(conn);
        let rate = u32::try_from(self.tax_rate).unwrap_or(u32::MAX);
        crate::systems::social::dominion::update_national_tax_rate(
            server,
            &player,
            self.id,
            rate,
        );
        Ok(())
    }
);

// ---- Names ----

sc_packet!(
    /// `SCCharacterRenamedPacket(characterId, oldName, newName)` (not sent by the 1.2 C#).
    /// Client serializer `FUN_397b7820`; handler `FUN_391df6e0`. Sent by
    /// `systems::services::character_rename` on a GM rename.
    SCCharacterRenamedPacket { character_id: u32, old_name: String, new_name: String } |self, s| {
        s.write_u32(self.character_id)
            .write_str(&self.old_name)
            .write_str(&self.new_name);
    }
);

sc_packet!(
    /// `SCUnitNameChangedPacket(objId, name)` (house / mate renames).
    SCUnitNameChangedPacket { obj_id: u32, name: String } |self, s| {
        s.write_bc(self.obj_id).write_str(&self.name);
    }
);

sc_packet!(
    /// `SCHouseOwnerNameChangedPacket(tl, newName)` (not sent by the 1.2 C#).
    SCHouseOwnerNameChangedPacket { tl: u16, new_name: String } |self, s| {
        s.write_u16(self.tl).write_str(&self.new_name);
    }
);

// ---- Chat ----

sc_packet!(
    /// `SCChatBubblePacket(bc, kind1, kind2, type, text)`: a bubble above a unit; `kind1` is the
    /// bubble style (1 normal, 2 think, 4 no bubble), `kind2` 1 = `text`, otherwise `type`
    /// (bubble id). Sent by the `BubbleEffect` skill effect.
    SCChatBubblePacket { obj_id: u32, kind1: u8, kind2: u8, bubble_type: u32, text: String } |self, s| {
        s.write_bc(self.obj_id).write_u8(self.kind1).write_u8(self.kind2);
        if self.kind2 != 1 {
            s.write_u32(self.bubble_type);
        } else {
            s.write_str(&self.text);
        }
    }
);

/// The `Npc` part of `SCNpcChatMessagePacket` (`npc?.Faction.Id`, `npc?.ObjId`, the name).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NpcChatSender {
    pub obj_id: u32,
    pub faction_id: u32,
    /// `npc.Name`, or when empty `LocalizationManager.Get("npcs", "name", templateId, "")`
    /// (resolved by the caller: the npc names are not loaded by the social subsystem).
    pub name: String,
}

sc_packet!(
    /// `SCNpcChatMessagePacket(chatType, npc, character, kind, type, message)` (the only C#
    /// constructor; `npc` / `character` may be null). `kind` 1 writes `type`, otherwise
    /// `message`. Sent by the AI `TalkBehavior`.
    SCNpcChatMessagePacket {
        chat_type: i16,
        npc: Option<NpcChatSender>,
        /// `character?.ObjId ?? 0`.
        character_obj_id: u32,
        kind: u8,
        msg_type: u32,
        message: String,
    } |self, s| {
        let faction_id = self.npc.as_ref().map_or(0, |n| n.faction_id);
        s.write_i16(self.chat_type)
            .write_i16(faction_id as i16) // subType
            .write_u32(faction_id)
            .write_bc(self.npc.as_ref().map_or(0, |n| n.obj_id))
            .write_str(self.npc.as_ref().map_or("", |n| n.name.as_str()))
            .write_bc(self.character_obj_id)
            .write_u8(self.kind);
        if self.kind == 1 {
            s.write_u32(self.msg_type);
        } else {
            s.write_str(&self.message);
        }
    }
);

sc_packet!(
    /// `SCSpamReportedPacket(mailId, isUnreadMailCountModified, count)` (not sent by the 1.2
    /// C#).
    SCSpamReportedPacket { mail_id: i64, is_unread_mail_count_modified: bool, count: CountUnreadMail } |self, s| {
        s.write_i64(self.mail_id)
            .write_bool(self.is_unread_mail_count_modified)
            .write(&self.count);
    }
);

// ---- Achievements (no achievement manager in the 1.2 C#; the Rust manager sends all of these
// except `SCAchievementResetedPacket`) ----

sc_packet!(
    /// `SCAchievementsPacket(achievements)`: i32 count, then id / amount / complete (the C#
    /// comment says at most 50 per packet; nothing enforces it).
    SCAchievementsPacket { achievements: Vec<AchievementInfo> } |self, s| {
        s.write_i32(self.achievements.len() as i32);
        for a in &self.achievements {
            s.write_u32(a.id).write_u32(a.amount).write_date_time(a.complete);
        }
    }
);

sc_packet!(
    /// `SCAchievementChangedPacket(id, amount)`.
    SCAchievementChangedPacket { id: u32, amount: i32 } |self, s| {
        s.write_u32(self.id).write_i32(self.amount);
    }
);

sc_packet!(
    /// `SCAchievementCompletedPacket(id)`: `complete` is `DateTime.UtcNow` at write time in C#
    /// ([`SCAchievementCompletedPacket::new`] takes it at construction).
    SCAchievementCompletedPacket { id: u32, complete: DateTime<Utc> } |self, s| {
        s.write_u32(self.id).write_date_time(self.complete);
    }
);

impl SCAchievementCompletedPacket {
    pub fn new(id: u32) -> Self {
        Self {
            id,
            complete: Utc::now(),
        }
    }
}

sc_packet!(
    /// `SCAchievementItemSentPacket(id, byMail)`.
    SCAchievementItemSentPacket { id: u32, by_mail: bool } |self, s| {
        s.write_u32(self.id).write_bool(self.by_mail);
    }
);

sc_packet!(
    /// `SCAchievementResetedPacket(id, amount)` (+ `DateTime.UtcNow`, see
    /// [`SCAchievementResetedPacket::new`]). Deliberately never sent: no 1.2 content resets an
    /// achievement (records are high-water marks and completions are one-way).
    SCAchievementResetedPacket { id: u32, amount: i32, complete: DateTime<Utc> } |self, s| {
        s.write_u32(self.id)
            .write_i32(self.amount)
            .write_date_time(self.complete);
    }
);

impl SCAchievementResetedPacket {
    pub fn new(id: u32, amount: i32) -> Self {
        Self {
            id,
            amount,
            complete: Utc::now(),
        }
    }
}

/// The `SCInvitationCanceled` kinds, as mapped by the 1.2 client `FUN_39182930` (RE-UI1).
///
/// EVIDENCED (client decompile): `kind -> popup type` is `1,2 -> 2`, `3 -> 4`, `4 -> 3`,
/// `5 -> 9`, `6 -> 6`, `7 -> 0x29`, and the handler closes **every** popup of that type (there
/// is no invitation id on the wire). The invitation each popup type belongs to follows from
/// the handler that creates it: type 2 = `SCAskToJoinTeam` / `SCAskToJoinTeamArea`, type 3 =
/// `SCExpeditionInvitation`, type 4 = `SCFamilyInvitation`, type 6 = `SCInviteJury`, type 9 =
/// `SCDuelRequested`, type 0x29 = `SCFactionImmigrateInvite`.
///
/// The 1-vs-2 split between the named and the area team invitation is UNKNOWN: both kinds close
/// the same popup type, so the client cannot tell them apart. This server sends kind 1 for a
/// named and kind 2 for an area invitation (INFERRED).
pub mod invitation_canceled_kind {
    /// A named team / raid invitation (`SCAskToJoinTeam`).
    pub const TEAM: u8 = 1;
    /// An area team invitation (`SCAskToJoinTeamArea`); INFERRED, see the module docs.
    pub const TEAM_AREA: u8 = 2;
    /// A family invitation (`SCFamilyInvitation`). Never sent: 1.2 has no server timeout and
    /// the trigger is unknown.
    pub const FAMILY: u8 = 3;
    /// An expedition (guild) invitation (`SCExpeditionInvitation`).
    pub const EXPEDITION: u8 = 4;
    /// A duel challenge (`SCDuelRequested`).
    pub const DUEL: u8 = 5;
    /// A jury / trial invitation (`SCInviteJury`). Never sent: the trigger is unknown.
    pub const JURY: u8 = 6;
    /// A nation (faction) immigrate invitation (`SCFactionImmigrateInvite`).
    pub const NATION: u8 = 7;
}

sc_packet!(
    /// `SCInvitationCanceled(kind)`: closes the invitee's popup of the popup type the kind maps
    /// to. Reader `FUN_397b8490` takes exactly one `u8`; handler `FUN_391d6930` ->
    /// `FUN_39182930`. See [`invitation_canceled_kind`] for the mapping and the evidence.
    SCInvitationCanceledPacket { kind: u8 } |self, s| {
        s.write_u8(self.kind);
    }
);

sc_packet!(
    /// `SCFollowAskPacket(unitId, follow)` (`sub_3C417190`: `BC unitId, bool follow`).
    SCFollowAskPacket { unit_id: u32, follow: bool } |self, s| {
        s.write_bc(self.unit_id).write_bool(self.follow);
    }
);

sc_packet!(
    /// `SCFollowRespPacket(unitId, grant)` (`sub_3C417220`: `BC unitId, bool grant`).
    SCFollowRespPacket { unit_id: u32, grant: bool } |self, s| {
        s.write_bc(self.unit_id).write_bool(self.grant);
    }
);

sc_packet!(
    /// `SCDailyResetPacket(kind)` (`sub_3C412BE0`: `u8 kind`).
    SCDailyResetPacket { kind: u8 } |self, s| {
        s.write_u8(self.kind);
    }
);

sc_packet!(
    /// `SCGamePointInitedPacket(kind, point)` (`sub_3C4174E0`: `u8 kind, i32 point`).
    SCGamePointInitedPacket { kind: u8, point: i32 } |self, s| {
        s.write_u8(self.kind).write_i32(self.point);
    }
);

sc_packet!(
    /// `SCMoneyAmountPacket(moneyAmount)` (`sub_3C4C0950`: `i32 moneyAmount`).
    SCMoneyAmountPacket { money_amount: i32 } |self, s| {
        s.write_i32(self.money_amount);
    }
);

sc_packet!(
    /// `SCSplitCofferItemResultPacket(type, index, type, index, errorMessage)`
    /// (`sub_3C4CD270`: `u8 type1, u8 index1, u8 type2, u8 index2, i16 errorMessage`).
    SCSplitCofferItemResultPacket {
        type1: u8,
        index1: u8,
        type2: u8,
        index2: u8,
        error_message: i16,
    } |self, s| {
        s.write_u8(self.type1)
            .write_u8(self.index1)
            .write_u8(self.type2)
            .write_u8(self.index2)
            .write_i16(self.error_message);
    }
);

sc_packet!(
    /// `SCStoreTradeFailedPacket(buy)` (`sub_3C4CD350`: `bool buy`).
    SCStoreTradeFailedPacket { buy: bool } |self, s| {
        s.write_bool(self.buy);
    }
);

sc_packet!(
    /// `SCSoundAreaEventPacket(enter, unitId, type)` (`sub_3C40F300`:
    /// `bool enter, BC unitId, u32 type`).
    SCSoundAreaEventPacket { enter: bool, unit_id: u32, type_: u32 } |self, s| {
        s.write_bool(self.enter)
            .write_bc(self.unit_id)
            .write_u32(self.type_);
    }
);

sc_packet!(
    /// `SCIsUnitInFarmPacket(type)` (`sub_3C086CC0`: `u32 type`).
    SCIsUnitInFarmPacket { type_: u32 } |self, s| {
        s.write_u32(self.type_);
    }
);

sc_packet!(
    /// `SCShowDemoModeUiPacket(type)` (`sub_3C086CC0`: `u32 type`).
    SCShowDemoModeUiPacket { type_: u32 } |self, s| {
        s.write_u32(self.type_);
    }
);

pub fn register(reg: &mut PacketRegistry) {
    reg.register::<CSUpdateDominionTaxRatePacket>(
        LEVEL_ENCRYPTED,
        cs::CSUpdateDominionTaxRatePacket,
    )
    .register::<CSDominionUpdateNationalTaxRatePacket>(
        LEVEL_ENCRYPTED,
        cs::CSDominionUpdateNationalTaxRatePacket,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::packet::PacketDef;
    use crate::net::registry::ClientPacket;
    use crate::systems::social::dominion;
    use crate::systems::social::packets::body;
    use aaemu_commons::PacketStream;
    use chrono::TimeZone;

    fn t(secs: i64) -> DateTime<Utc> {
        Utc.timestamp_opt(secs, 0).unwrap()
    }

    /// `SCInvitationCanceled`: one `u8` kind, matching the client reader `FUN_397b8490`.
    #[test]
    fn invitation_canceled_is_one_kind_byte() {
        assert_eq!(
            SCInvitationCanceledPacket::OPCODE,
            sc::SCInvitationCanceledPacket
        );
        for kind in [
            invitation_canceled_kind::TEAM,
            invitation_canceled_kind::TEAM_AREA,
            invitation_canceled_kind::EXPEDITION,
            invitation_canceled_kind::DUEL,
            invitation_canceled_kind::NATION,
        ] {
            assert_eq!(body(&SCInvitationCanceledPacket { kind }), vec![kind]);
        }
        // The client reader consumes exactly one byte (slot 0x44).
        let mut s = PacketStream::from_bytes(vec![invitation_canceled_kind::EXPEDITION]);
        assert_eq!(s.read_u8().unwrap(), invitation_canceled_kind::EXPEDITION);
        assert_eq!(s.remaining(), 0);
    }

    #[test]
    fn original_siege_team_and_alert_packets_are_byte_exact() {
        assert_eq!(body(&SCSiegeReinforcePacket { id: 25 }), vec![25, 0]);
        assert_eq!(
            body(&SCSiegeMemberPacket {
                id: 25,
                expedition_id: 77,
                character_id: 0x01020304,
                added: true,
            }),
            vec![25, 0, 77, 0, 0, 0, 4, 3, 2, 1, 1]
        );
        assert_eq!(
            body(&SCSiegeMemberPacket {
                id: 25,
                expedition_id: 88,
                character_id: 0x01020304,
                added: false,
            }),
            vec![25, 0, 88, 0, 0, 0, 4, 3, 2, 1, 0]
        );
        let mut expected = vec![25, 0, 88, 0, 0, 0, 3, 2, 1];
        expected.extend_from_slice(&((4096i64) << 32).to_le_bytes());
        expected.extend_from_slice(&((8192i64) << 32).to_le_bytes());
        expected.extend_from_slice(&3.0f32.to_le_bytes());
        expected.extend_from_slice(&[100, 100, 100, 1, 0x44, 0x33, 0x22, 0x11, 0]);
        assert_eq!(
            body(&SCSiegeDeclaredPacket {
                id: 25,
                offense: DominionUnkData {
                    id: 88,
                    obj_id: 0x010203,
                    x: 1.0,
                    y: 2.0,
                    z: 3.0,
                    ni: 100,
                    nr: 100,
                    limit: 100,
                    unk_ids: vec![0x11223344],
                    units: Vec::new(),
                },
            }),
            expected
        );
        assert_eq!(
            body(&SCSiegeAlertPacket {
                id: 25,
                alert: 6,
                character_id: 0,
                name: "omitted".into(),
            }),
            vec![25, 0, 6, 0, 0, 0, 0]
        );
        assert_eq!(
            body(&SCSiegeAlertPacket {
                id: 25,
                alert: 4,
                character_id: 0x01020304,
                name: "Zoë".into(),
            }),
            vec![25, 0, 4, 4, 3, 2, 1, 4, 0, b'Z', b'o', 0xC3, 0xAB]
        );
        let sub_hq = DominionUnkData {
            id: 1,
            obj_id: 2,
            limit: 3,
            unk_ids: vec![4],
            units: Vec::new(),
            ..Default::default()
        };
        let mut e = PacketStream::new();
        e.write_u16(9).write(&sub_hq);
        assert_eq!(body(&SCSiegeSubHqPacket { id: 9, sub_hq }), e.into_bytes());
        let config = SCSiegeZoneConfigPacket {
            entries: vec![(1, true), (2, false)],
        };
        let mut e = PacketStream::new();
        e.write_i32(2).write_u16(1).write_bool(true);
        e.write_u16(2).write_bool(false);
        assert_eq!(body(&config), e.into_bytes());
        let many = body(&SCSiegeZoneConfigPacket {
            entries: vec![(1, true); 11],
        });
        assert_eq!(&many[..4], &10i32.to_le_bytes());
        assert_eq!(many.len(), 4 + 10 * 3);
    }

    #[test]
    fn original_siege_state_has_variable_teams_and_conditional_reign_timestamp() {
        let mut packet = SCSiegeStatePacket {
            id: 25,
            territory_data: DominionTerritoryData {
                id: 7,
                id2: 4771,
                max_dominion_buildings: 0,
                max_gates: 2,
                max_keeps: 0,
                max_walls: 100,
                radius_declare: 450,
                radius_dominion: 200,
                radius_offense_hq: 120,
                radius_siege: 450,
            },
            siege_timers: DominionSiegeTimers {
                durations: [0, 0, 20, 300, 0],
                started: t(100),
                fixed: t(0),
                siege_period: 3,
                unk_data: dominion::DominionUnkData {
                    id: 77,
                    limit: 100,
                    unk_ids: vec![0x01020304, 0x05060708],
                    units: Vec::new(),
                    ..Default::default()
                },
                unk2_data: dominion::DominionUnkData {
                    id: 88,
                    limit: 100,
                    unk_ids: vec![0x090A0B0C],
                    units: Vec::new(),
                    ..Default::default()
                },
                ..Default::default()
            },
            new_owner: 0,
            reign_start_time: t(90),
        };
        // Independent serialization of the 3.5 field order (territory with
        // maxDominionBuildings/maxKeeps, siege timers, unk blocks with units count,
        // conditional newOwner reign timestamp).
        let expected_body = |new_owner: u32| {
            let mut e = PacketStream::new();
            e.write_u16(25)
                .write_u32(7)
                .write_u32(4771)
                .write_u32(0)
                .write_u8(2)
                .write_u8(0)
                .write_u8(100)
                .write_i16(450)
                .write_u16(200)
                .write_i16(120)
                .write_i16(450);
            for d in [0, 0, 20, 300, 0] {
                e.write_i32(d);
            }
            e.write_i64(100).write_i64(0).write_i32(0).write_u8(3);
            e.write_u32(77)
                .write_bc(0)
                .write_i64(0)
                .write_i64(0)
                .write_f32(0.0)
                .write_u8(0)
                .write_u8(0)
                .write_u8(100)
                .write_u8(2)
                .write_u32(0x01020304)
                .write_u32(0x05060708)
                .write_u8(0);
            e.write_u32(88)
                .write_bc(0)
                .write_i64(0)
                .write_i64(0)
                .write_f32(0.0)
                .write_u8(0)
                .write_u8(0)
                .write_u8(100)
                .write_u8(1)
                .write_u32(0x090A0B0C)
                .write_u8(0);
            e.write_u32(new_owner);
            if new_owner != 0 {
                e.write_i64(90);
            }
            e.into_bytes()
        };
        assert_eq!(body(&packet), expected_body(0));
        assert_eq!(body(&packet).len(), 146);
        packet.new_owner = 77;
        assert_eq!(body(&packet), expected_body(77));
        assert_eq!(body(&packet).len(), 154);
    }

    #[test]
    fn dominion_packets_are_byte_exact() {
        let mut e = dominion::tests::sample_bytes();
        e.extend_from_slice(&[1, 0]);
        assert_eq!(
            body(&SCDominionDataPacket {
                dominion: dominion::tests::sample(),
                newly_declared: true,
                final_data_by_request: false
            }),
            e
        );
        assert_eq!(SCDominionDeletedPacket::OPCODE, sc::SCDominionDeletedPacket);
        assert_eq!(body(&SCDominionDeletedPacket { id: 0x0102 }), vec![2, 1]);
        let mut e = PacketStream::new();
        e.write_u16(3).write_u32(4).write_u64(5).write_bool(true);
        assert_eq!(
            body(&SCDominionOwnerChangedPacket {
                id: 3,
                unk_id: 4,
                rst: 5,
                bestowed: true
            }),
            e.into_bytes()
        );
        assert_eq!(
            SCDominionTaxChangedPacket::OPCODE,
            sc::SCDominionTaxChangedPacket
        );
        assert_eq!(
            body(&SCDominionTaxChangedPacket {
                id: 1,
                peace_tax_money: 2,
                peace_tax_aa_point: -1,
                balanced: true
            }),
            vec![1, 0, 2, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 1]
        );
        // Native Deserialize 0x397B7BB0: u16 zone group, DateTime start, u16 minutes.
        assert_eq!(
            SCDominionNonPvPStartedPacket::OPCODE,
            sc::SCDominionNonPvpStartedPacket
        );
        let mut e = PacketStream::new();
        e.write_u16(25).write_i64(1000).write_u16(120);
        assert_eq!(
            body(&SCDominionNonPvPStartedPacket {
                id: 25,
                start: t(1000),
                minutes: 120
            }),
            e.into_bytes()
        );
        // Native Deserialize 0x397B7C00: only the zone group.
        assert_eq!(
            SCDominionNonPvPStoppedPacket::OPCODE,
            sc::SCDominionNonPvpStoppedPacket
        );
        assert_eq!(
            body(&SCDominionNonPvPStoppedPacket { id: 0x0102 }),
            vec![2, 1]
        );
        assert_eq!(
            body(&SCDominionTaxRatePacket {
                id: 1,
                tax_rate: 10
            }),
            vec![1, 0, 10, 0, 0, 0]
        );
        let mut e = PacketStream::new();
        e.write_u16(1)
            .write_i64(2)
            .write_i64(((10.5f32 * 4096.0) as i64) << 32)
            .write_i64(((20.0f32 * 4096.0) as i64) << 32)
            .write_f32(30.0);
        assert_eq!(
            body(&SCNationalMonumentChangedPacket {
                id: 1,
                national_monument_db_id: 2,
                x: 10.5,
                y: 20.0,
                z: 30.0
            }),
            e.into_bytes()
        );
        let mut e = PacketStream::new();
        e.write_u16(1).write_i32(5).write_i32(3).write_i64(1000);
        assert_eq!(
            body(&SCNationalTaxRatePacket {
                id: 1,
                tax_rate: 5,
                prev_tax_rate: 3,
                changed_time: t(1000)
            }),
            e.into_bytes()
        );
    }

    #[test]
    fn name_packets_are_byte_exact() {
        assert_eq!(
            body(&SCCharacterRenamedPacket {
                character_id: 7,
                old_name: "A".into(),
                new_name: "Bo".into()
            }),
            vec![7, 0, 0, 0, 1, 0, b'A', 2, 0, b'B', b'o']
        );
        assert_eq!(
            body(&SCUnitNameChangedPacket {
                obj_id: 0x0A0B0C,
                name: "H".into()
            }),
            vec![0x0C, 0x0B, 0x0A, 1, 0, b'H']
        );
        assert_eq!(
            body(&SCHouseOwnerNameChangedPacket {
                tl: 0x0102,
                new_name: "N".into()
            }),
            vec![2, 1, 1, 0, b'N']
        );
    }

    #[test]
    fn chat_packets_are_byte_exact() {
        // kind2 = 1: text.
        assert_eq!(
            body(&SCChatBubblePacket {
                obj_id: 0x11,
                kind1: 2,
                kind2: 1,
                bubble_type: 9,
                text: "hi".into()
            }),
            vec![0x11, 0, 0, 2, 1, 2, 0, b'h', b'i']
        );
        // Otherwise the bubble id.
        assert_eq!(
            body(&SCChatBubblePacket {
                obj_id: 0x11,
                kind1: 1,
                kind2: 2,
                bubble_type: 9,
                text: String::new()
            }),
            vec![0x11, 0, 0, 1, 2, 9, 0, 0, 0]
        );
        let npc = NpcChatSender {
            obj_id: 0x22,
            faction_id: 0x10094,
            name: "Judge".into(),
        };
        let mut e = PacketStream::new();
        e.write_i16(-3)
            .write_i16(0x0094)
            .write_u32(0x10094)
            .write_bc(0x22)
            .write_str("Judge")
            .write_bc(0x33)
            .write_u8(1)
            .write_u32(113);
        assert_eq!(
            body(&SCNpcChatMessagePacket {
                chat_type: -3,
                npc: Some(npc),
                character_obj_id: 0x33,
                kind: 1,
                msg_type: 113,
                message: "x".into()
            }),
            e.into_bytes()
        );
        // No npc / character, kind != 1: the message.
        assert_eq!(
            body(&SCNpcChatMessagePacket {
                chat_type: 1,
                npc: None,
                character_obj_id: 0,
                kind: 0,
                msg_type: 113,
                message: "m".into()
            }),
            vec![1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, b'm']
        );
        let mut e = PacketStream::new();
        e.write_i64(-2)
            .write_bool(true)
            .write_i32(1)
            .write_i32(2)
            .write_i32(3)
            .write_i32(4)
            .write_i32(5)
            .write_i32(6)
            .write_i32(7)
            .write_i32(8);
        assert_eq!(
            body(&SCSpamReportedPacket {
                mail_id: -2,
                is_unread_mail_count_modified: true,
                count: CountUnreadMail {
                    total_sent: 1,
                    total_received: 2,
                    total_mia_received: 3,
                    total_commercial_received: 4,
                    unread_sent: 5,
                    unread_received: 6,
                    unread_mia_received: 7,
                    unread_commercial_received: 8,
                }
            }),
            e.into_bytes()
        );
    }

    #[test]
    fn achievement_packets_are_byte_exact() {
        let mut e = PacketStream::new();
        e.write_i32(2)
            .write_u32(1)
            .write_u32(10)
            .write_i64(100)
            .write_u32(2)
            .write_u32(0)
            .write_i64(0);
        assert_eq!(
            body(&SCAchievementsPacket {
                achievements: vec![
                    AchievementInfo {
                        id: 1,
                        amount: 10,
                        complete: t(100)
                    },
                    AchievementInfo {
                        id: 2,
                        ..Default::default()
                    }
                ]
            }),
            e.into_bytes()
        );
        assert_eq!(
            body(&SCAchievementChangedPacket { id: 1, amount: -1 }),
            vec![1, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF]
        );
        let mut e = vec![5, 0, 0, 0];
        e.extend_from_slice(&200i64.to_le_bytes());
        assert_eq!(
            body(&SCAchievementCompletedPacket {
                id: 5,
                complete: t(200)
            }),
            e
        );
        assert_eq!(
            body(&SCAchievementItemSentPacket {
                id: 5,
                by_mail: true
            }),
            vec![5, 0, 0, 0, 1]
        );
        let mut e = vec![5, 0, 0, 0, 3, 0, 0, 0];
        e.extend_from_slice(&200i64.to_le_bytes());
        assert_eq!(
            body(&SCAchievementResetedPacket {
                id: 5,
                amount: 3,
                complete: t(200)
            }),
            e
        );
        let now = Utc::now().timestamp();
        let p = SCAchievementCompletedPacket::new(9);
        assert!((p.complete.timestamp() - now).abs() <= 1);
        assert_eq!(SCAchievementResetedPacket::new(9, 2).amount, 2);
    }

    #[test]
    fn misc_requests_decode() {
        let mut s = PacketStream::from_bytes(vec![2, 1, 10, 0, 0, 0]);
        assert_eq!(
            CSUpdateDominionTaxRatePacket::read(&mut s).unwrap(),
            CSUpdateDominionTaxRatePacket {
                id: 0x0102,
                tax_rate: 10
            }
        );
        // CS 0x157 `{zoneGroup u16, rate i32}` (3.5 C#; rate is 0..=1000).
        let mut s = PacketStream::from_bytes(vec![2, 1, 0xE8, 3, 0, 0]);
        assert_eq!(
            CSDominionUpdateNationalTaxRatePacket::read(&mut s).unwrap(),
            CSDominionUpdateNationalTaxRatePacket {
                id: 0x0102,
                tax_rate: 1000
            }
        );
    }

    #[test]
    fn follow_and_daily_reset_bodies_match_x2game() {
        let mut want = vec![0x03, 0x02, 0x01, 1];
        assert_eq!(
            body(&SCFollowAskPacket {
                unit_id: 0x010203,
                follow: true,
            }),
            want
        );
        want[3] = 0;
        assert_eq!(
            body(&SCFollowRespPacket {
                unit_id: 0x010203,
                grant: false,
            }),
            want
        );
        assert_eq!(body(&SCDailyResetPacket { kind: 7 }), vec![7]);
    }

    #[test]
    fn small_sc_packets_match_x2game() {
        assert_eq!(body(&SCGamePointInitedPacket { kind: 3, point: -4 }), {
            let mut x = vec![3];
            x.extend_from_slice(&(-4i32).to_le_bytes());
            x
        });
        assert_eq!(
            body(&SCMoneyAmountPacket { money_amount: -9 }),
            (-9i32).to_le_bytes()
        );
        assert_eq!(
            body(&SCSplitCofferItemResultPacket {
                type1: 1,
                index1: 2,
                type2: 3,
                index2: 4,
                error_message: -5,
            }),
            vec![1, 2, 3, 4, 0xfb, 0xff]
        );
        assert_eq!(body(&SCStoreTradeFailedPacket { buy: true }), vec![1]);
        assert_eq!(
            body(&SCSoundAreaEventPacket {
                enter: true,
                unit_id: 0x010203,
                type_: 0x1122_3344,
            }),
            {
                let mut x = vec![1, 3, 2, 1];
                x.extend_from_slice(&0x1122_3344u32.to_le_bytes());
                x
            }
        );
        assert_eq!(
            body(&SCIsUnitInFarmPacket { type_: 0x0102_0304 }),
            0x0102_0304u32.to_le_bytes()
        );
        assert_eq!(
            body(&SCShowDemoModeUiPacket { type_: 0x0506_0708 }),
            0x0506_0708u32.to_le_bytes()
        );
    }
}
