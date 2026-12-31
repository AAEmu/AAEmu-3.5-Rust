//! S->C packets of the character lifecycle and the world (`AAEmu.Game.Core.Packets.G2C`).
//! Field order and widths follow the 1.2 C# `Write` methods; all are level 1.
//!
//! Packets whose C# `Write` reads live game objects (`SCCharacterStatePacket`,
//! `SCUnitStatePacket`, `SCCreateCharacterResponsePacket`) carry their body pre-encoded by the
//! builders in [`crate::world::unit_state`].

use aaemu_commons::{Marshal, PacketStream};

use super::{packet_def, raw_body_packet};
use crate::data::world_data::{FactionRelation, SystemFaction};
use crate::managers::expedition::{ExpeditionMember, ExpeditionRolePolicy};
use crate::models::char_data::{
    write_action_slots, Actability, ActionSlot, ActiveQuest, BlockedInfo, CompletedQuest,
    CountUnreadMail, FriendInfo,
};
use crate::models::item::{Item, UnixTime};
use crate::models::movement::{write_sc_one_unit_movement, write_sc_unit_movements, MoveType};
use crate::net::packet::{LEVEL_ENCRYPTED, LEVEL_PLAIN};
use crate::opcodes::sc;

raw_body_packet!(SCCharacterStatePacket, sc::SCCharacterStatePacket);
raw_body_packet!(SCUnitStatePacket, sc::SCUnitStatePacket);
raw_body_packet!(
    SCCreateCharacterResponsePacket,
    sc::SCCreateCharacterResponsePacket
);
raw_body_packet!(
    SCEditCharacterResponsePacket,
    sc::SCEditCharacterResponsePacket
);

/// `SCCharacterGamePointsPacket(character)`: 14 `i32` points (x2game 3.5 / C# 3.5):
/// `honor, vocation, contribution, 0×9, leadership, lastSeasonLeadership`.
#[derive(Debug, Clone)]
pub struct SCCharacterGamePointsPacket {
    pub honor_point: i32,
    pub vocation_point: i32,
    pub contribution_point: i32,
    pub leadership_point: i32,
    pub last_season_leadership: i32,
}
packet_def!(
    SCCharacterGamePointsPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCharacterGamePointsPacket
);
impl Marshal for SCCharacterGamePointsPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i32(self.honor_point)
            .write_i32(self.vocation_point)
            .write_i32(self.contribution_point);
        for _ in 3..=11 {
            s.write_i32(0);
        }
        s.write_i32(self.leadership_point)
            .write_i32(self.last_season_leadership);
    }
}

/// `SCAddCharacterPStatPacket(id, pstat, add)` (x2game `sub_3C40EED0`: `BC id` 3 bytes via
/// `+408/+416`, `i16 pstat` via `+160`, `i32 add` via `+152`). C# 3.5 has only the opcode
/// `0x201`.
#[derive(Debug, Clone, Copy)]
pub struct SCAddCharacterPStatPacket {
    pub id: u32,
    pub pstat: i16,
    pub add: i32,
}
packet_def!(
    SCAddCharacterPStatPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAddCharacterPStatPacket
);
impl Marshal for SCAddCharacterPStatPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.id)
            .write_i16(self.pstat)
            .write_i32(self.add);
    }
}

pub use crate::models::char_data::AbilitySetInfo;

/// `SCAbilitySetUpdatedPacket(responseType, slotIndex, usedFreeActivationCount)`:
/// `sbyte responseType, u32 slotIndex, sbyte usedFreeActivationCount`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCAbilitySetUpdatedPacket {
    pub response_type: i8,
    pub slot_index: u32,
    pub used_free_activation_count: i8,
}
packet_def!(
    SCAbilitySetUpdatedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAbilitySetUpdatedPacket
);
impl Marshal for SCAbilitySetUpdatedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i8(self.response_type)
            .write_u32(self.slot_index)
            .write_i8(self.used_free_activation_count);
    }
}

/// `SCAbilitySetAllInfoPacket(character)`: x2game 3.5 serializer `sub_3C44E4C0`.
/// `freeActivationCount u8`, then 3 sets: `typeCount i32`, 3 × (`savedAbilitySets u8`,
/// `savedHighAbilitySets u8`), `typeCount × u32`, `extraTypeCount i32`, `extraTypeCount × u32`.
#[derive(Debug, Clone, Default)]
pub struct SCAbilitySetAllInfoPacket {
    pub free_activation_count: u8,
    pub sets: Vec<AbilitySetInfo>,
}
packet_def!(
    SCAbilitySetAllInfoPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAbilitySetAllInfoPacket
);
impl Marshal for SCAbilitySetAllInfoPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.free_activation_count);
        for i in 0..3 {
            let empty = AbilitySetInfo::default();
            let set = self.sets.get(i).unwrap_or(&empty);
            let type_count = set.types.len().min(36);
            s.write_i32(type_count as i32);
            for j in 0..3 {
                s.write_u8(set.saved_ability_sets[j])
                    .write_u8(set.saved_high_ability_sets[j]);
            }
            for &t in &set.types[..type_count] {
                s.write_u32(t);
            }
            let extra_count = set.extra_types.len().min(32);
            s.write_i32(extra_count as i32);
            for &t in &set.extra_types[..extra_count] {
                s.write_u32(t);
            }
        }
    }
}

/// `SCTodayAssignmentChangedPacket(stepId, groupId, questId, state, initial)`:
/// `u32 stepId, u32 groupId, u32 questId, u8 state, u8 initial`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCTodayAssignmentChangedPacket {
    pub step_id: u32,
    pub group_id: u32,
    pub quest_id: u32,
    pub state: u8,
    pub initial: u8,
}
packet_def!(
    SCTodayAssignmentChangedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCTodayAssignmentChangedPacket
);
impl Marshal for SCTodayAssignmentChangedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.step_id)
            .write_u32(self.group_id)
            .write_u32(self.quest_id)
            .write_u8(self.state)
            .write_u8(self.initial);
    }
}

/// `SCTodayAssignmentGoalPacket(type)`: one `u32`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCTodayAssignmentGoalPacket {
    pub kind: u32,
}
packet_def!(
    SCTodayAssignmentGoalPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCTodayAssignmentGoalPacket
);
impl Marshal for SCTodayAssignmentGoalPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.kind);
    }
}

/// `SCTodayAssignmentItemSentPacket(todayAssignmentGoal, byMail)`: `u32 goal, bool byMail`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCTodayAssignmentItemSentPacket {
    pub today_assignment_goal: u32,
    pub by_mail: bool,
}
packet_def!(
    SCTodayAssignmentItemSentPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCTodayAssignmentItemSentPacket
);
impl Marshal for SCTodayAssignmentItemSentPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.today_assignment_goal)
            .write_bool(self.by_mail);
    }
}

/// `VisitCountItem` for `SCInstanceVisitCountsPacket`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VisitCountItem {
    pub zone_id: i32,
    pub data: u32,
    pub count: i32,
}

/// `SCInstanceVisitCountsPacket(items)`: `count i32`, then `[zoneId i32, data u32, count i32]`.
#[derive(Debug, Clone, Default)]
pub struct SCInstanceVisitCountsPacket {
    pub items: Vec<VisitCountItem>,
}
packet_def!(
    SCInstanceVisitCountsPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCInstanceVisitCountsPacket
);
impl Marshal for SCInstanceVisitCountsPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i32(self.items.len() as i32);
        for item in &self.items {
            s.write_i32(item.zone_id)
                .write_u32(item.data)
                .write_i32(item.count);
        }
    }
}

/// `SCInstanceVisitCountChangePacket(item)`: one `[zoneId i32, data u32, count i32]`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SCInstanceVisitCountChangePacket {
    pub item: VisitCountItem,
}
packet_def!(
    SCInstanceVisitCountChangePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCInstanceVisitCountChangePacket
);
impl Marshal for SCInstanceVisitCountChangePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i32(self.item.zone_id)
            .write_u32(self.item.data)
            .write_i32(self.item.count);
    }
}

/// `SCAccountAttendancePacket(long[] days)`: 31 `i64` Unix timestamps (3.5).
#[derive(Debug, Clone, Default)]
pub struct SCAccountAttendancePacket {
    pub days: [i64; 31],
}
packet_def!(
    SCAccountAttendancePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAccountAttendancePacket
);
impl Marshal for SCAccountAttendancePacket {
    fn write(&self, s: &mut PacketStream) {
        for d in self.days {
            s.write_i64(d);
        }
    }
}

/// `SCAccountAttendanceAddedPacket(result, dbAttendanceTime)` (`sub_3C4C6700`, `0x252`,
/// init `594`): `bool result`, `u64 dbAttendanceTime` (Unix seconds).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCAccountAttendanceAddedPacket {
    pub result: bool,
    pub db_attendance_time: i64,
}
packet_def!(
    SCAccountAttendanceAddedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAccountAttendanceAddedPacket
);
impl Marshal for SCAccountAttendanceAddedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bool(self.result).write_i64(self.db_attendance_time);
    }
}

/// `SCProtectFactionPacket(byte protectFaction, DateTime time)`: `u8`, `i64` (Unix time),
/// then `year, month, day, hour, min` as `i32` (C# 3.5 `Write(DateTime)` = `Helpers.UnixTime`).
#[derive(Debug, Clone, Default)]
pub struct SCProtectFactionPacket {
    pub protect_faction: u8,
    pub time: UnixTime,
    pub year: i32,
    pub month: i32,
    pub day: i32,
    pub hour: i32,
    pub min: i32,
}
packet_def!(
    SCProtectFactionPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCProtectFactionPacket
);
impl Marshal for SCProtectFactionPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.protect_faction)
            .write_i64(self.time)
            .write_i32(self.year)
            .write_i32(self.month)
            .write_i32(self.day)
            .write_i32(self.hour)
            .write_i32(self.min);
    }
}

/// `SCCharacterInvenInitPacket(numInvenSlots, numBankSlots)`.
#[derive(Debug, Clone)]
pub struct SCCharacterInvenInitPacket {
    pub num_inven_slots: u32,
    pub num_bank_slots: u32,
}
packet_def!(
    SCCharacterInvenInitPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCharacterInvenInitPacket
);
impl Marshal for SCCharacterInvenInitPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.num_inven_slots)
            .write_u32(self.num_bank_slots);
    }
}

/// `SCCharacterInvenContentsPacket(type, numChunks, startChunkIdx, items)`.
#[derive(Debug, Clone)]
pub struct SCCharacterInvenContentsPacket {
    pub slot_type: u8,
    pub num_chunks: u8,
    pub start_chunk_idx: u8,
    pub items: Vec<Option<Item>>,
}
packet_def!(
    SCCharacterInvenContentsPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCharacterInvenContentsPacket
);
impl Marshal for SCCharacterInvenContentsPacket {
    fn write(&self, s: &mut PacketStream) {
        // The 3.5 client `sub_3C411240` clamps `numChunks` to 5 and reads that many fixed
        // 10-slot chunks (`sub_3C879AB0`, `sub_3C48A8E0` item record).
        let chunks = usize::from(self.num_chunks.min(5));
        s.write_u8(self.slot_type)
            .write_u8(chunks as u8)
            .write_u8(self.start_chunk_idx);
        for chunk in 0..chunks {
            for slot in 0..10 {
                match self.items.get(chunk * 10 + slot) {
                    Some(Some(item)) => item.write(s),
                    _ => {
                        s.write_i32(0);
                    }
                }
            }
        }
    }
}

/// `SCActionSlotsPacket(slots)`.
#[derive(Debug, Clone)]
pub struct SCActionSlotsPacket {
    pub slots: Vec<ActionSlot>,
}
packet_def!(
    SCActionSlotsPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCActionSlotsPacket
);
impl Marshal for SCActionSlotsPacket {
    fn write(&self, s: &mut PacketStream) {
        // x2game 3.5 serializer `sub_3C41BF00`: exactly 133 slots (C# 3.5 `MaxActionSlots`).
        // Types 1/2/5/6 write u32 actionId, type 4 writes u64 itemId, other types write no id.
        let none = ActionSlot::default();
        for i in 0..crate::models::char_data::MAX_ACTION_SLOTS {
            let slot = self.slots.get(i).unwrap_or(&none);
            write_action_slots(std::slice::from_ref(slot), s, true);
        }
    }
}

/// `SCQuestsPacket(quests)`; `now_ms` is the encode time used by `Quest.Write`.
#[derive(Debug, Clone)]
pub struct SCQuestsPacket {
    pub quests: Vec<ActiveQuest>,
    pub now_ms: i64,
}
packet_def!(
    SCQuestsPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCQuestsPacket
);
impl Marshal for SCQuestsPacket {
    fn write(&self, s: &mut PacketStream) {
        // The 3.5 client `sub_3C4EDAB0` clamps the active-quest count to 20 per packet.
        let count = self.quests.len().min(20);
        s.write_i32(count as i32);
        for q in self.quests.iter().take(count) {
            q.write(s, self.now_ms);
        }
    }
}

/// `SCCompletedQuestsPacket(quests)`.
#[derive(Debug, Clone)]
pub struct SCCompletedQuestsPacket {
    pub quests: Vec<CompletedQuest>,
}
packet_def!(
    SCCompletedQuestsPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCompletedQuestsPacket
);
impl Marshal for SCCompletedQuestsPacket {
    fn write(&self, s: &mut PacketStream) {
        // The wire block id is 16 bits: blocks of quest ids >= 4194304 cannot be represented
        // (the client has no flag for them) and are left out.
        let blocks: Vec<&CompletedQuest> = self
            .quests
            .iter()
            .filter(|q| q.id <= u32::from(u16::MAX))
            .collect();
        s.write_i32(blocks.len() as i32);
        for q in blocks {
            s.write_u16(q.id as u16).write_raw(&q.body8());
        }
    }
}

/// One `SCQuestListPacket` row (`sub_3C48E580`): `u32 type, u8 status, u32 objs[5]`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QuestListEntry {
    pub type_: u32,
    pub status: u8,
    pub objs: [u32; 5],
}

/// `SCQuestListPacket(name, quests)` (`sub_3C4D6020`, `0x27C`): `string name` (max 128),
/// `i32 count` (clamped 100), then `count ×` [`QuestListEntry`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCQuestListPacket {
    pub name: String,
    pub quests: Vec<QuestListEntry>,
}
packet_def!(
    SCQuestListPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCQuestListPacket
);
impl Marshal for SCQuestListPacket {
    fn write(&self, s: &mut PacketStream) {
        let count = self.quests.len().min(100);
        s.write_str(&self.name).write_i32(count as i32);
        for q in self.quests.iter().take(100) {
            s.write_u32(q.type_).write_u8(q.status);
            for v in q.objs {
                s.write_u32(v);
            }
        }
    }
}

/// `SCActabilityPacket(last, actabilities)`.
#[derive(Debug, Clone)]
pub struct SCActabilityPacket {
    pub last: bool,
    pub actabilities: Vec<Actability>,
}
packet_def!(
    SCActabilityPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCActabilityPacket
);
impl Marshal for SCActabilityPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bool(self.last)
            .write_u8(self.actabilities.len() as u8);
        for a in &self.actabilities {
            s.write_u32(a.id).write_i32(a.point).write_u8(a.step);
        }
    }
}

/// `SCCountTotalMailPacket(count)`.
#[derive(Debug, Clone)]
pub struct SCCountTotalMailPacket {
    pub count: CountUnreadMail,
}
packet_def!(
    SCCountTotalMailPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCountTotalMailPacket
);
impl Marshal for SCCountTotalMailPacket {
    fn write(&self, s: &mut PacketStream) {
        self.count.write(s);
    }
}

/// `SCAppellationsPacket((id, active)[])`.
#[derive(Debug, Clone)]
pub struct SCAppellationsPacket {
    pub appellations: Vec<(u32, bool)>,
}
packet_def!(
    SCAppellationsPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAppellationsPacket
);
impl Marshal for SCAppellationsPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i32(self.appellations.len() as i32);
        for (id, active) in &self.appellations {
            s.write_u32(*id).write_bool(*active);
        }
    }
}

/// `Portal.Write` with the zone-origin offsets already applied.
#[derive(Debug, Clone, PartialEq)]
pub struct PortalWire {
    pub id: u32,
    pub name: String,
    pub zone_id: u32,
    pub off_x: f32,
    pub off_y: f32,
    pub z: f32,
    pub z_rot: f32,
    /// 3.5 `Portal.Write`: `isFavorite` after `zRot`.
    pub is_favorite: bool,
}

impl Marshal for PortalWire {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.id)
            .write_str(&self.name)
            .write_u32(self.zone_id)
            .write_f32(self.off_x)
            .write_f32(self.off_y)
            .write_f32(self.z)
            .write_f32(self.z_rot)
            .write_bool(self.is_favorite);
    }
}

/// `SCCharacterPortalsPacket(portals)`.
#[derive(Debug, Clone)]
pub struct SCCharacterPortalsPacket {
    pub portals: Vec<PortalWire>,
}
packet_def!(
    SCCharacterPortalsPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCharacterPortalsPacket
);
impl Marshal for SCCharacterPortalsPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i32(self.portals.len() as i32);
        for p in &self.portals {
            p.write(s);
        }
    }
}

/// `SCCharacterReturnDistrictsPacket(portals, returnDistrictId)`.
#[derive(Debug, Clone)]
pub struct SCCharacterReturnDistrictsPacket {
    pub portals: Vec<PortalWire>,
    pub return_district_id: u32,
}
packet_def!(
    SCCharacterReturnDistrictsPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCharacterReturnDistrictsPacket
);
impl Marshal for SCCharacterReturnDistrictsPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i32(self.portals.len() as i32);
        for p in &self.portals {
            p.write(s);
        }
        s.write_u32(self.return_district_id);
    }
}

/// `SCFriendsPacket(total, friends)`.
#[derive(Debug, Clone)]
pub struct SCFriendsPacket {
    pub friends: Vec<FriendInfo>,
}
packet_def!(
    SCFriendsPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCFriendsPacket
);
impl Marshal for SCFriendsPacket {
    fn write(&self, s: &mut PacketStream) {
        // The 3.5 client `sub_3C417350` clamps the friend count to 200.
        let count = self.friends.len().min(200);
        s.write_i32(self.friends.len() as i32)
            .write_i32(count as i32);
        for f in self.friends.iter().take(count) {
            f.write(s);
        }
    }
}

/// `SCFriendStatusChangedPacket(friend)`.
#[derive(Debug, Clone)]
pub struct SCFriendStatusChangedPacket {
    pub friend: FriendInfo,
}
packet_def!(
    SCFriendStatusChangedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCFriendStatusChangedPacket
);
impl Marshal for SCFriendStatusChangedPacket {
    fn write(&self, s: &mut PacketStream) {
        self.friend.write(s);
    }
}

/// `SCBlockedUsersPacket(total, blocked)`.
#[derive(Debug, Clone)]
pub struct SCBlockedUsersPacket {
    pub blocked: Vec<BlockedInfo>,
}
packet_def!(
    SCBlockedUsersPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCBlockedUsersPacket
);
impl Marshal for SCBlockedUsersPacket {
    fn write(&self, s: &mut PacketStream) {
        // The 3.5 client `sub_3C41C390` clamps the blocked-user count to 500.
        let count = self.blocked.len().min(500);
        s.write_i32(self.blocked.len() as i32)
            .write_i32(count as i32);
        for b in self.blocked.iter().take(count) {
            b.write(s);
        }
    }
}

/// `SCConflictZoneStatePacket(zoneId, state, endTime)`.
#[derive(Debug, Clone)]
pub struct SCConflictZoneStatePacket {
    pub zone_group_id: u16,
    pub state: u8,
    pub end_time: UnixTime,
}
packet_def!(
    SCConflictZoneStatePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCConflictZoneStatePacket
);
impl Marshal for SCConflictZoneStatePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.zone_group_id)
            .write_u8(self.state)
            .write_i64(self.end_time);
    }
}

/// `SystemFaction.Write`.
pub fn write_system_faction(f: &SystemFaction, s: &mut PacketStream) {
    // `sub_3C489F10` / C# `SystemFaction.Write`.
    s.write_u32(f.id)
        .write_u32(f.mother_id)
        .write_str(&f.name)
        .write_u32(f.owner_id)
        .write_str(&f.owner_name)
        .write_i8(f.unit_owner_type)
        .write_u8(f.political_system)
        .write_i64(f.created)
        .write_bool(f.aggro_link)
        .write_bool(f.diplomacy_target)
        .write_u8(f.allow_change_name)
        .write_i64(f.rename_time);
}

/// `SCFactionListPacket(SystemFaction[])`.
#[derive(Debug, Clone)]
pub struct SCFactionListPacket {
    pub factions: Vec<SystemFaction>,
}
packet_def!(
    SCFactionListPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCFactionListPacket
);
impl Marshal for SCFactionListPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.factions.len() as u8);
        for f in &self.factions {
            write_system_faction(f, s);
        }
    }
}

/// `new SCSystemFactionListPacket()` (no factions; C# `new SCFactionListPacket()`). 3.5 server
/// packet on level 5; the opcode is the 3.5 `SCSystemFactionListPacket` `0x296`.
#[derive(Debug, Clone, Default)]
pub struct SCFactionListEmptyPacket;
impl crate::net::packet::PacketDef for SCFactionListEmptyPacket {
    const OPCODE: u16 = sc::SCFactionListPacket;
    const LEVEL: u8 = LEVEL_ENCRYPTED;
    const NAME: &'static str = "SCSystemFactionListPacket";
}
impl Marshal for SCFactionListEmptyPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(0);
    }
}

/// `SCFactionRelationListPacket(FactionRelation[])`.
#[derive(Debug, Clone)]
pub struct SCFactionRelationListPacket {
    pub relations: Vec<FactionRelation>,
}
packet_def!(
    SCFactionRelationListPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCFactionRelationListPacket
);

fn write_relations(relations: &[FactionRelation], s: &mut PacketStream) {
    // x2game 3.5 serializer `sub_3C4160E0`: uiRequest, relationRequest, relationVotePeriod,
    // count u8, then the relation rows (C# 3.5 SCFactionRelationListPacket.Write).
    s.write_bool(false) // uiRequest
        .write_bool(false) // relationRequest
        .write_bool(false) // relationVotePeriod
        .write_u8(relations.len() as u8);
    for r in relations {
        s.write_u32(r.id) // faction1Id
            .write_u32(r.id2) // faction2Id
            .write_u8(r.state)
            .write_u8(0) // nState
            .write_i64(0) // type(id)
            .write_i64(0) // updateTime
            .write_i64(0) // changeTime
            .write_u32(r.id) // type
            .write_str("") // updaterName
            .write_i32(0) // updaterItemCount
            .write_str("") // memo
            .write_bool(false); // votePossible
    }
}

impl Marshal for SCFactionRelationListPacket {
    fn write(&self, s: &mut PacketStream) {
        write_relations(&self.relations, s);
    }
}

/// `new SCFactionRelationListPacket()` (no relations; three false flags + zero count), a
/// level-5 3.5 packet (`SCOffsets.SCFactionRelationListPacket`).
#[derive(Debug, Clone, Default)]
pub struct SCFactionRelationListEmptyPacket;
impl crate::net::packet::PacketDef for SCFactionRelationListEmptyPacket {
    const OPCODE: u16 = sc::SCFactionRelationListPacket;
    const LEVEL: u8 = LEVEL_ENCRYPTED;
    const NAME: &'static str = "SCFactionRelationListPacket";
}
impl Marshal for SCFactionRelationListEmptyPacket {
    fn write(&self, s: &mut PacketStream) {
        write_relations(&[], s);
    }
}

/// `SCExpeditionRolePolicyListPacket(policies)`.
#[derive(Debug, Clone)]
pub struct SCExpeditionRolePolicyListPacket {
    pub policies: Vec<ExpeditionRolePolicy>,
}
packet_def!(
    SCExpeditionRolePolicyListPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCExpeditionRolePolicyListPacket
);
impl Marshal for SCExpeditionRolePolicyListPacket {
    fn write(&self, s: &mut PacketStream) {
        // `sub_3C415530`: count clamped to 20.
        let count = self.policies.len().min(20);
        s.write_u8(count as u8);
        for p in self.policies.iter().take(20) {
            p.write(s);
        }
    }
}

/// `SCExpeditionMemberListPacket(id, members)` (C# 3.5: `u8 count`, `u32 expeditionId`,
/// then the member rows).
#[derive(Debug, Clone)]
pub struct SCExpeditionMemberListPacket {
    pub id: u32,
    pub members: Vec<ExpeditionMember>,
}
packet_def!(
    SCExpeditionMemberListPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCExpeditionMemberListPacket
);
impl Marshal for SCExpeditionMemberListPacket {
    fn write(&self, s: &mut PacketStream) {
        // `sub_3C414BF0`: member count clamped to 20.
        let count = self.members.len().min(20);
        s.write_u8(count as u8).write_u32(self.id);
        for m in self.members.iter().take(20) {
            m.write(s);
        }
    }
}

/// `SCListSkillActiveTypePacket(entries)`: `u32 count` (<= 100), then `(u32 skillId, u8
/// activeType)` rows (C# 3.5 `SCListSkillActiveTypePacket` on `SCListSkillActiveTypsPacket`
/// opcode 0x1FC).
#[derive(Debug, Clone)]
pub struct SCListSkillActiveTypePacket {
    pub entries: Vec<(u32, u8)>,
}
packet_def!(
    SCListSkillActiveTypePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCListSkillActiveTypsPacket
);
impl Marshal for SCListSkillActiveTypePacket {
    fn write(&self, s: &mut PacketStream) {
        let entries = &self.entries[..self.entries.len().min(100)];
        s.write_u32(entries.len() as u32);
        for (skill_id, active_type) in entries {
            s.write_u32(*skill_id).write_u8(*active_type);
        }
    }
}

/// `SCSkillActiveTypeChangedPacket(type, activeType)` (`sub_3C4C0B40`, `0x034`,
/// init `52`): `u32 type`, `u8 activeType`.
#[derive(Debug, Clone, Copy)]
pub struct SCSkillActiveTypeChangedPacket {
    pub skill_id: u32,
    pub active_type: u8,
}
packet_def!(
    SCSkillActiveTypeChangedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSkillActiveTypeChangedPacket
);
impl Marshal for SCSkillActiveTypeChangedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.skill_id).write_u8(self.active_type);
    }
}

/// `SCAddHousePacket(houses)`: `u8 count` (<= 20), then `House.WriteAddHouse` per house.
#[derive(Debug, Clone)]
pub struct SCAddHousePacket {
    /// Pre-encoded `House.WriteAddHouse` bodies (built under each house's lock).
    pub houses: Vec<Vec<u8>>,
}
impl SCAddHousePacket {
    pub const MAX_COUNT_PER_PACKET: usize = 20;
}
packet_def!(
    SCAddHousePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAddHousePacket
);
impl Marshal for SCAddHousePacket {
    fn write(&self, s: &mut PacketStream) {
        let count = self.houses.len().min(Self::MAX_COUNT_PER_PACKET);
        s.write_u8(count as u8);
        for body in &self.houses[..count] {
            s.write_raw(body);
        }
    }
}

/// `SCAbilitySetSlotCountUpdatedPacket(usableCount)` (C# 3.5: one byte, clamped).
#[derive(Debug, Clone, Copy)]
pub struct SCAbilitySetSlotCountUpdatedPacket {
    pub usable_slot_count: u8,
}
packet_def!(
    SCAbilitySetSlotCountUpdatedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAbilitySetSlotCountUpdatedPacket
);
impl Marshal for SCAbilitySetSlotCountUpdatedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.usable_slot_count);
    }
}

/// `HeirSkillEntry` for `SCHeirSkillListPacket`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeirSkillEntry {
    pub group_id: u16,
    pub origin_id: u16,
    pub successor_id: u16,
    pub skill_level: u32,
    pub ability: u8,
    pub high_ability: u8,
    pub is_active: bool,
}

/// `SCHeirSkillListPacket(entries)` (C# 3.5): `u32 count`, then per entry `u16 groupId,
/// u16 originId, u16 successorId, u32 skillLevel, u8 ability, u8 highAbility, bool active`.
#[derive(Debug, Clone, Default)]
pub struct SCHeirSkillListPacket {
    pub entries: Vec<HeirSkillEntry>,
}
packet_def!(
    SCHeirSkillListPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCHeirSkillListPacket
);
impl Marshal for SCHeirSkillListPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.entries.len() as u32);
        for e in &self.entries {
            s.write_u16(e.group_id)
                .write_u16(e.origin_id)
                .write_u16(e.successor_id)
                .write_u32(e.skill_level)
                .write_u8(e.ability)
                .write_u8(e.high_ability)
                .write_bool(e.is_active);
        }
    }
}

/// `SCBlessUthstinApplyStatsPacket(objId, result, stats, normal, special, login)`.
/// 3.5 wire order: `bc objId, bool result, 5×i32 stats, i32 specialApplyCount,
/// i32 normalApplyCount, bool login`.
#[derive(Debug, Clone, Copy)]
pub struct SCBlessUthstinApplyStatsPacket {
    pub obj_id: u32,
    pub result: bool,
    pub stats: [i32; 5],
    pub normal_apply_count: i32,
    pub special_apply_count: i32,
    pub login: bool,
}
packet_def!(
    SCBlessUthstinApplyStatsPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCBlessUthstinApplyStatsPacket
);
impl Marshal for SCBlessUthstinApplyStatsPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id).write_bool(self.result);
        for v in self.stats {
            s.write_i32(v);
        }
        s.write_i32(self.special_apply_count)
            .write_i32(self.normal_apply_count)
            .write_bool(self.login);
    }
}

/// `SCBlessUthstinInitStatsPacket(objId, result)`: `bc objId, bool result`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCBlessUthstinInitStatsPacket {
    pub obj_id: u32,
    pub result: bool,
}
packet_def!(
    SCBlessUthstinInitStatsPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCBlessUthstinInitStatsPacket
);
impl Marshal for SCBlessUthstinInitStatsPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id).write_bool(self.result);
    }
}

/// `SCBlessUthstinExtendMaxStatsPacket(objId, result, extendMaxStats, applyExtendCount)`:
/// `bc objId, bool result, i32 extendMaxStats, i32 applyExtendCount`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCBlessUthstinExtendMaxStatsPacket {
    pub obj_id: u32,
    pub result: bool,
    pub extend_max_stats: i32,
    pub apply_extend_count: i32,
}
packet_def!(
    SCBlessUthstinExtendMaxStatsPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCBlessUthstinExtendMaxStatsPacket
);
impl Marshal for SCBlessUthstinExtendMaxStatsPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id)
            .write_bool(self.result)
            .write_i32(self.extend_max_stats)
            .write_i32(self.apply_extend_count);
    }
}

/// `SCBlessUthstinConsumeApplyStatsPacket(objId, result, skillType, incStatsKind, decStatsKind,
/// incStatsPoint, decStatsPoint)`: `bc objId, bool result, 5×i32`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCBlessUthstinConsumeApplyStatsPacket {
    pub obj_id: u32,
    pub result: bool,
    pub skill_type: i32,
    pub inc_stats_kind: i32,
    pub dec_stats_kind: i32,
    pub inc_stats_points: i32,
    pub dec_stats_points: i32,
}
packet_def!(
    SCBlessUthstinConsumeApplyStatsPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCBlessUthstinConsumeApplyStatsPacket
);
impl Marshal for SCBlessUthstinConsumeApplyStatsPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id)
            .write_bool(self.result)
            .write_i32(self.skill_type)
            .write_i32(self.inc_stats_kind)
            .write_i32(self.dec_stats_kind)
            .write_i32(self.inc_stats_points)
            .write_i32(self.dec_stats_points);
    }
}

/// `SCQuestNotifierInitPacket(init)` (C# 3.5: one bool byte).
#[derive(Debug, Clone, Copy)]
pub struct SCQuestNotifierInitPacket {
    pub init: bool,
}
packet_def!(
    SCQuestNotifierInitPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCQuestNotifierInitPacket
);
impl Marshal for SCQuestNotifierInitPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bool(self.init);
    }
}

/// `SCDelayedTaskOnInGameNotifyPacket` (empty body, level 5).
#[derive(Debug, Clone, Copy, Default)]
pub struct SCDelayedTaskOnInGameNotifyPacket;
packet_def!(
    SCDelayedTaskOnInGameNotifyPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCDelayedTaskOnInGameNotifyPacket
);
impl Marshal for SCDelayedTaskOnInGameNotifyPacket {
    fn write(&self, _s: &mut PacketStream) {}
}

/// `SCDailyResetInstanceVisitsPacket` (C# 3.5: single byte `3`).
#[derive(Debug, Clone, Copy, Default)]
pub struct SCDailyResetInstanceVisitsPacket;
packet_def!(
    SCDailyResetInstanceVisitsPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCDailyResetPacket
);
impl Marshal for SCDailyResetInstanceVisitsPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(3);
    }
}

/// `SCExpeditionMemberStatusChangedPacket(member, flag)`.
#[derive(Debug, Clone)]
pub struct SCExpeditionMemberStatusChangedPacket {
    pub member: ExpeditionMember,
    pub flag: u8,
}
packet_def!(
    SCExpeditionMemberStatusChangedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCExpeditionMemberStatusChangedPacket
);
impl Marshal for SCExpeditionMemberStatusChangedPacket {
    fn write(&self, s: &mut PacketStream) {
        self.member.write(s);
        s.write_u8(self.flag);
    }
}

/// `SCResponseUIDataPacket(characterId, uiDataType, uiData)`.
#[derive(Debug, Clone)]
pub struct SCResponseUIDataPacket {
    pub character_id: u32,
    pub ui_data_type: u16,
    pub ui_data: String,
}
packet_def!(
    SCResponseUIDataPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCResponseUIDataPacket
);
impl Marshal for SCResponseUIDataPacket {
    fn write(&self, s: &mut PacketStream) {
        let bytes =
            crate::systems::services::ui_data::to_client_bytes(self.ui_data_type, &self.ui_data);
        s.write_u32(self.character_id)
            .write_u16(self.ui_data_type)
            .write_bytes_sized(&bytes)
            // Byte count + 1: the native consumers (391e57e0 -> memcpy / Data::Load) use the i32
            // as a byte count, so UTF-16 units would truncate non-ASCII text (identical for ASCII).
            .write_i32(bytes.len() as i32 + 1);
    }
}

/// `SCUnitPointsPacket(id, health, mana, highAbilityRsc)`.
#[derive(Debug, Clone)]
pub struct SCUnitPointsPacket {
    pub obj_id: u32,
    pub hp: i32,
    pub mp: i32,
    pub high_ability_rsc: i32,
}
packet_def!(
    SCUnitPointsPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCUnitPointsPacket
);
impl Marshal for SCUnitPointsPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id)
            .write_i32(self.hp.wrapping_mul(100))
            .write_i32(self.mp.wrapping_mul(100))
            .write_i32(self.high_ability_rsc);
    }
}

/// `SCUnitTrackedPacket(unitId, duration)`: `sub_3C4D2ED0` writes `BC unitId, u32 duration`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCUnitTrackedPacket {
    pub unit_id: u32,
    pub duration: u32,
}
packet_def!(
    SCUnitTrackedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCUnitTrackedPacket
);
impl Marshal for SCUnitTrackedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.unit_id).write_u32(self.duration);
    }
}

/// `SCUnitOpenEquipInfoPacket(unitId, operation)`: `sub_3C4D2C00` writes `BC unitId, bool`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCUnitOpenEquipInfoPacket {
    pub unit_id: u32,
    pub operation: bool,
}
packet_def!(
    SCUnitOpenEquipInfoPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCUnitOpenEquipInfoPacket
);
impl Marshal for SCUnitOpenEquipInfoPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.unit_id).write_bool(self.operation);
    }
}

/// `SCUnitCollisionResultPacket(x, y, z, impactVel)`: `sub_3C4D6390` writes an encoded
/// position (`sub_3C48DA30`: `u64 x, u64 y, f32 z`) followed by the impact velocity `f32`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SCUnitCollisionResultPacket {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub impact_vel: f32,
}
packet_def!(
    SCUnitCollisionResultPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCUnitCollisionResultDebugPacket
);
impl Marshal for SCUnitCollisionResultPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i64(aaemu_commons::helpers::convert_coord_to_long(self.x))
            .write_i64(aaemu_commons::helpers::convert_coord_to_long(self.y))
            .write_f32(self.z)
            .write_f32(self.impact_vel);
    }
}

/// `SCUnitEquipmentIdsPacket(objId, ids)`: `sub_3C4D2480` writes `BC objId` and 29 `u64` ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCUnitEquipmentIdsPacket {
    pub obj_id: u32,
    pub ids: [u64; 29],
}
packet_def!(
    SCUnitEquipmentIdsPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCUnitEquipmentIdsPacket
);
impl Marshal for SCUnitEquipmentIdsPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id);
        for id in self.ids {
            s.write_u64(id);
        }
    }
}

/// `SCUnitsRemovedPacket(ids)`.
#[derive(Debug, Clone)]
pub struct SCUnitsRemovedPacket {
    pub ids: Vec<u32>,
}
impl SCUnitsRemovedPacket {
    /// `MaxCountPerPacket` (`sub_3C4D2F80`: count clamped to 350).
    pub const MAX_COUNT_PER_PACKET: usize = 350;
}
packet_def!(
    SCUnitsRemovedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCUnitsRemovedPacket
);
impl Marshal for SCUnitsRemovedPacket {
    fn write(&self, s: &mut PacketStream) {
        let count = self.ids.len().min(Self::MAX_COUNT_PER_PACKET);
        s.write_u16(count as u16);
        for &id in self.ids.iter().take(Self::MAX_COUNT_PER_PACKET) {
            s.write_bc(id);
        }
    }
}

/// `SCOneUnitMovementPacket(id, moveType)`.
#[derive(Debug, Clone)]
pub struct SCOneUnitMovementPacket {
    pub obj_id: u32,
    pub move_type: MoveType,
}
packet_def!(
    SCOneUnitMovementPacket,
    level = LEVEL_PLAIN,
    opcode = sc::SCOneUnitMovementPacket
);
impl Marshal for SCOneUnitMovementPacket {
    fn write(&self, s: &mut PacketStream) {
        write_sc_one_unit_movement(s, self.obj_id, &self.move_type);
    }
}

/// `SCUnitMovementsPacket(movements)`: the batched movement packet the 3.5 client
/// (`sub_3C4D1FB0` -> `sub_3C11C3C0`) uses to feed locomotion animation.
#[derive(Debug, Clone)]
pub struct SCUnitMovementsPacket {
    pub movements: Vec<(u32, MoveType)>,
}
impl SCUnitMovementsPacket {
    /// The 3.5 client clamps the count to 350 (`sub_3C4D2930`); senders split batches.
    pub const MAX_COUNT_PER_PACKET: usize = 350;
}
packet_def!(
    SCUnitMovementsPacket,
    level = LEVEL_PLAIN,
    opcode = sc::SCUnitMovementsPacket
);
impl Marshal for SCUnitMovementsPacket {
    fn write(&self, s: &mut PacketStream) {
        write_sc_unit_movements(s, self.movements.iter().map(|(id, mt)| (*id, mt)));
    }
}

/// `SCDetailedTimeOfDayPacket(time)`.
#[derive(Debug, Clone)]
pub struct SCDetailedTimeOfDayPacket {
    pub time: f32,
}
packet_def!(
    SCDetailedTimeOfDayPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCDetailedTimeOfDayPacket
);
impl Marshal for SCDetailedTimeOfDayPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_f32(self.time)
            .write_f32(0.001_666_6) // speed
            .write_f32(0.0) // start
            .write_f32(24.0); // end
    }
}

/// `SCTimeOfDayPacket(time)`.
#[derive(Debug, Clone)]
pub struct SCTimeOfDayPacket {
    pub time: f32,
}
packet_def!(
    SCTimeOfDayPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCTimeOfDayPacket
);
impl Marshal for SCTimeOfDayPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_f32(self.time);
    }
}

/// `SCSnowingEverywherePacket(on)` (3.5 `SCSnowingEverywherePacket.cs`, opcode `0x032`).
#[derive(Debug, Clone)]
pub struct SCSnowingEverywherePacket {
    pub on: bool,
}
packet_def!(
    SCSnowingEverywherePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSnowingEverywherePacket
);
impl Marshal for SCSnowingEverywherePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bool(self.on);
    }
}

/// `SCEnsembleSuggestedPacket(unitId)` (`sub_3C410D40`, `0x0B2`): one `BC unitId`
/// (3 bytes via `+408`/`+416` with the `"bc"` descriptor).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCEnsembleSuggestedPacket {
    pub unit_id: u32,
}
packet_def!(
    SCEnsembleSuggestedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCEnsembleSuggestedPacket
);
impl Marshal for SCEnsembleSuggestedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.unit_id);
    }
}

/// `SCNuonsArrowMsgPacket(type, shooter, type2)` (`sub_3C4C23F0`, `0x118`):
/// `u16 type`, `string shooter` (max 128), `u32 type2`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCNuonsArrowMsgPacket {
    pub type_: u16,
    pub shooter: String,
    pub type2: u32,
}
packet_def!(
    SCNuonsArrowMsgPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCNuonsArrowMsgPacket
);
impl Marshal for SCNuonsArrowMsgPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.type_)
            .write_str(&self.shooter)
            .write_u32(self.type2);
    }
}

/// `SCFestivalZoneStatePacket(type)` (`sub_3C413960`, `0x040`): one `u16 type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCFestivalZoneStatePacket {
    pub type_: u16,
}
packet_def!(
    SCFestivalZoneStatePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCFestivalZoneStatePacket
);
impl Marshal for SCFestivalZoneStatePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.type_);
    }
}

/// `SCWorldRayCastingResultPacket(id, x, y, z, text)` (`sub_3C4D51F0`, `0x24E`):
/// `i32 id`, `i64 x`, `i64 y`, `f32 z` (via `sub_3C48DA30`), `string text` (max 511).
#[derive(Debug, Clone, PartialEq)]
pub struct SCWorldRayCastingResultPacket {
    pub id: i32,
    pub x: i64,
    pub y: i64,
    pub z: f32,
    pub text: String,
}
packet_def!(
    SCWorldRayCastingResultPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCWorldRayCastingResultPacket
);
impl Marshal for SCWorldRayCastingResultPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i32(self.id)
            .write_i64(self.x)
            .write_i64(self.y)
            .write_f32(self.z)
            .write_str(&self.text);
    }
}

/// Variant body of `SCWorldAimPointPacket` (`sub_3C48DBE0`); the leading `u8 type` on
/// the wire is derived from the variant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WorldAimPointKind {
    /// `type == 0`: `i64 cx, i64 cy, f32 cz, f32 radius`.
    Point {
        cx: i64,
        cy: i64,
        cz: f32,
        radius: f32,
    },
    /// `type == 1`: `f32 bx/by/bz/bw, i64 cx, i64 cy, f32 cz, f32 sx/sy/sz`.
    Box {
        bx: f32,
        by: f32,
        bz: f32,
        bw: f32,
        cx: i64,
        cy: i64,
        cz: f32,
        sx: f32,
        sy: f32,
        sz: f32,
    },
    /// `type == 2 или 3`: `i64 cx, i64 cy, f32 cz, f32 ax/ay/az, f32 radius,
    /// f32 halfHeight`.
    Cylinder {
        type_: u8,
        cx: i64,
        cy: i64,
        cz: f32,
        ax: f32,
        ay: f32,
        az: f32,
        radius: f32,
        half_height: f32,
    },
    /// Любой другой `type`: только байт `type`.
    Other(u8),
}

/// `SCWorldAimPointPacket(kind)` (`sub_3C4C8370` → `sub_3C48DBE0`, `0x174`):
/// variant-зависимое тело, см. [`WorldAimPointKind`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SCWorldAimPointPacket {
    pub kind: WorldAimPointKind,
}
packet_def!(
    SCWorldAimPointPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCWorldAimPointPacket
);
impl Marshal for SCWorldAimPointPacket {
    fn write(&self, s: &mut PacketStream) {
        match self.kind {
            WorldAimPointKind::Point { cx, cy, cz, radius } => {
                s.write_u8(0)
                    .write_i64(cx)
                    .write_i64(cy)
                    .write_f32(cz)
                    .write_f32(radius);
            }
            WorldAimPointKind::Box {
                bx,
                by,
                bz,
                bw,
                cx,
                cy,
                cz,
                sx,
                sy,
                sz,
            } => {
                s.write_u8(1)
                    .write_f32(bx)
                    .write_f32(by)
                    .write_f32(bz)
                    .write_f32(bw)
                    .write_i64(cx)
                    .write_i64(cy)
                    .write_f32(cz)
                    .write_f32(sx)
                    .write_f32(sy)
                    .write_f32(sz);
            }
            WorldAimPointKind::Cylinder {
                type_,
                cx,
                cy,
                cz,
                ax,
                ay,
                az,
                radius,
                half_height,
            } => {
                s.write_u8(type_)
                    .write_i64(cx)
                    .write_i64(cy)
                    .write_f32(cz)
                    .write_f32(ax)
                    .write_f32(ay)
                    .write_f32(az)
                    .write_f32(radius)
                    .write_f32(half_height);
            }
            WorldAimPointKind::Other(type_) => {
                s.write_u8(type_);
            }
        }
    }
}

/// `SCHouseRotatedPacket(objId, zRot)` (`sub_3C419AB0`, `0x15B`): `BC objId` (3 bytes),
/// `f32 zRot`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SCHouseRotatedPacket {
    pub obj_id: u32,
    pub z_rot: f32,
}
packet_def!(
    SCHouseRotatedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCHouseRotatedPacket
);
impl Marshal for SCHouseRotatedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.obj_id).write_f32(self.z_rot);
    }
}

/// `SCHousingDecoLimitExpandedPacket(houseId, count)` (`sub_3C419F30`, `0x0A4`):
/// optional `u16 houseId` (`+40`, в 3.5 всегда присутствует) then `u32 count`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCHousingDecoLimitExpandedPacket {
    pub house_id: u16,
    pub count: u32,
}
packet_def!(
    SCHousingDecoLimitExpandedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCHousingDecoLimitExpandedPacket
);
impl Marshal for SCHousingDecoLimitExpandedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.house_id).write_u32(self.count);
    }
}

/// `SCIndunDirectTelPacket(invitorName, type, id, indunZoneKey, portalZoneKey)`
/// (`sub_3C41A350`, `0x23F`): `string invitorName` (max 128), `u32 type`, `BC id`
/// (3 bytes), `u32 indunZoneKey`, `u32 portalZoneKey`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCIndunDirectTelPacket {
    pub invitor_name: String,
    pub type_: u32,
    pub id: u32,
    pub indun_zone_key: u32,
    pub portal_zone_key: u32,
}
packet_def!(
    SCIndunDirectTelPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCIndunDirectTelPacket
);
impl Marshal for SCIndunDirectTelPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_str(&self.invitor_name)
            .write_u32(self.type_)
            .write_bc(self.id)
            .write_u32(self.indun_zone_key)
            .write_u32(self.portal_zone_key);
    }
}

/// One `SCRebuildHouseTaxInfo` entry (`sub_3C4C4820`): `u32 bt, bool vt, u64 pd,
/// u32 wp, u32 dtr`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RebuildHouseTaxEntry {
    pub bt: u32,
    pub vt: bool,
    pub pd: u64,
    pub wp: u32,
    pub dtr: u32,
}

/// `SCRebuildHouseTaxInfo(tl, dr, entries)` (`sub_3C4C4820`, `0x0D0`):
/// `u16 tl`, `u32 dr`, `u32 count` (clamped to 100), then per entry
/// [`RebuildHouseTaxEntry`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCRebuildHouseTaxInfo {
    pub tl: u16,
    pub dr: u32,
    pub entries: Vec<RebuildHouseTaxEntry>,
}
packet_def!(
    SCRebuildHouseTaxInfo,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCRebuildHouseTaxInfo
);
impl Marshal for SCRebuildHouseTaxInfo {
    fn write(&self, s: &mut PacketStream) {
        let count = self.entries.len().min(100);
        s.write_u16(self.tl)
            .write_u32(self.dr)
            .write_u32(count as u32);
        for e in self.entries.iter().take(100) {
            s.write_u32(e.bt)
                .write_bool(e.vt)
                .write_u64(e.pd)
                .write_u32(e.wp)
                .write_u32(e.dtr);
        }
    }
}

/// `SCHighAbilityOrderChangedPacket(id, highAbility, ability, order)` (`sub_3C4194C0`,
/// `0x2B9`): `BC id` (3 bytes), `u8 highAbility`, `u8 ability`, `u8 order`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCHighAbilityOrderChangedPacket {
    pub id: u32,
    pub high_ability: u8,
    pub ability: u8,
    pub order: u8,
}
packet_def!(
    SCHighAbilityOrderChangedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCHighAbilityOrderChangedPacket
);
impl Marshal for SCHighAbilityOrderChangedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.id)
            .write_u8(self.high_ability)
            .write_u8(self.ability)
            .write_u8(self.order);
    }
}

/// `SCIncreasedFavoritePortalLimitPacket(amount)` (`sub_3C41A330`, `0x205`): one `u32`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCIncreasedFavoritePortalLimitPacket {
    pub amount: u32,
}
packet_def!(
    SCIncreasedFavoritePortalLimitPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCIncreasedFavoritePortalLimitPacket
);
impl Marshal for SCIncreasedFavoritePortalLimitPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.amount);
    }
}

/// `SCToggleBeautyshopResponsePacket(isToggle)` (`sub_3C4D0520`, `0x02D`): one `bool`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCToggleBeautyshopResponsePacket {
    pub is_toggle: bool,
}
packet_def!(
    SCToggleBeautyshopResponsePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCToggleBeautyshopResponsePacket
);
impl Marshal for SCToggleBeautyshopResponsePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bool(self.is_toggle);
    }
}

/// `SCJoinedChatChannelPacket(type, subType, factionId)`.
#[derive(Debug, Clone)]
pub struct SCJoinedChatChannelPacket {
    pub chat_type: i16,
    pub sub_type: i16,
    pub faction_id: u32,
}
packet_def!(
    SCJoinedChatChannelPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCJoinedChatChannelPacket
);
impl Marshal for SCJoinedChatChannelPacket {
    fn write(&self, s: &mut PacketStream) {
        // x2game 3.5 serializer `sub_3C41B330`: single s64 `chat` then `name` string:
        // bits 0..15 chatType, 16..31 subType, 32..63 factionId.
        let chat = i64::from(self.chat_type)
            | (i64::from(self.sub_type) << 16)
            | (i64::from(self.faction_id) << 32);
        s.write_i64(chat).write_str(""); // name
    }
}

/// `SCLeavedChatChannelPacket(type, subType, factionId)`.
#[derive(Debug, Clone)]
pub struct SCLeavedChatChannelPacket {
    pub chat_type: i16,
    pub sub_type: i16,
    pub faction_id: u32,
}
packet_def!(
    SCLeavedChatChannelPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCLeavedChatChannelPacket
);
impl Marshal for SCLeavedChatChannelPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i16(self.chat_type)
            .write_i16(self.sub_type)
            .write_u32(self.faction_id);
    }
}

/// The sender fields `SCChatMessagePacket` reads from its `Character`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatSender {
    pub faction_id: u32,
    pub obj_id: u32,
    pub id: u32,
    pub race: u8,
    pub name: String,
    /// `Connection?.GetAttribute("gmFlag") != null` (never set in 1.2).
    pub gm: bool,
}

/// One of the four 3.5 chat link slots (`CSSendChatMessagePacket` / `SCChatMessagePacket`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatLink {
    pub link_type: u8,
    pub start: u16,
    pub length: u16,
    /// 208-byte fixed payload for `link_type == 1` (item/quest tooltip block).
    pub data: [u8; 208],
    pub q_type: u32,
    pub item_id: u64,
}

impl Default for ChatLink {
    fn default() -> Self {
        Self {
            link_type: 0,
            start: 0,
            length: 0,
            data: [0; 208],
            q_type: 0,
            item_id: 0,
        }
    }
}

/// `SCChatMessagePacket(type, [character], message, ability, languageType, links)`.
#[derive(Debug, Clone, Default)]
pub struct SCChatMessagePacket {
    pub chat_type: i16,
    pub sender: Option<ChatSender>,
    pub message: String,
    pub ability: i32,
    pub language_type: u8,
    pub links: [ChatLink; 4],
}
packet_def!(
    SCChatMessagePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCChatMessagePacket
);
impl Marshal for SCChatMessagePacket {
    fn write(&self, s: &mut PacketStream) {
        let c = self.sender.as_ref();
        let faction = c.map_or(0, |c| c.faction_id);
        // The first eight bytes are the packed chat identity `(type, sub type, faction)`; direct
        // Say / whisper / system text has no channel (`0, 0`) and the sender faction stays below.
        s.write_i16(self.chat_type)
            .write_i16(0) // subType (0 in the 3.5 capture)
            .write_u32(faction) // chat factionId
            .write_bc(c.map_or(0, |c| c.obj_id))
            .write_u32(c.map_or(0, |c| c.id))
            .write_u8(if c.is_some() { self.language_type } else { 0 })
            .write_u8(c.map_or(0, |c| c.race))
            .write_u32(faction); // type
        match c {
            Some(c) if c.gm => s.write_str(&format!("GM {}", c.name)),
            Some(c) => s.write_str(&c.name),
            None => s.write_str(""),
        };
        s.write_str(&self.message);
        // Four 3.5 link slots: `linkType` byte, then start/length and the type-specific payload
        // when linked (0 = no link data).
        for link in &self.links {
            s.write_u8(link.link_type);
            if link.link_type > 0 {
                s.write_u16(link.start).write_u16(link.length);
                match link.link_type {
                    1 => {
                        s.write_raw(&link.data);
                    }
                    3 => {
                        s.write_u32(link.q_type);
                    }
                    4 => {
                        s.write_u64(link.item_id);
                    }
                    _ => {}
                }
            }
        }
        s.write_i32(if c.is_some() { self.ability } else { 0 })
            .write_u8(0); // option (byte since 3.0.3.0)
    }
}

/// `SCErrorMsgPacket(errorMessage, type, isNotify)`.
#[derive(Debug, Clone)]
pub struct SCErrorMsgPacket {
    pub error1: i16,
    pub error2: i16,
    pub kind: u32,
    pub is_notify: bool,
}
packet_def!(
    SCErrorMsgPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCErrorMsgPacket
);
impl SCErrorMsgPacket {
    pub fn new(error: i16, kind: u32, is_notify: bool) -> Self {
        Self {
            error1: error,
            error2: error,
            kind,
            is_notify,
        }
    }
}
impl Marshal for SCErrorMsgPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i16(self.error1)
            .write_i16(self.error2)
            .write_u32(self.kind)
            .write_bool(self.is_notify);
    }
}

/// `SCPrepareLeaveWorldPacket(time, target, idleKick)`.
#[derive(Debug, Clone)]
pub struct SCPrepareLeaveWorldPacket {
    pub time: i32,
    pub target: u8,
    pub idle_kick: bool,
}
packet_def!(
    SCPrepareLeaveWorldPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCPrepareLeaveWorldPacket
);
impl Marshal for SCPrepareLeaveWorldPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i32(self.time)
            .write_u8(self.target)
            .write_bool(self.idle_kick);
    }
}

/// `SCLeaveWorldGrantedPacket(target)`.
#[derive(Debug, Clone)]
pub struct SCLeaveWorldGrantedPacket {
    pub target: u8,
}
packet_def!(
    SCLeaveWorldGrantedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCLeaveWorldGrantedPacket
);
impl Marshal for SCLeaveWorldGrantedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.target);
    }
}

/// `SCCharacterCreationFailedPacket(reason)`.
#[derive(Debug, Clone)]
pub struct SCCharacterCreationFailedPacket {
    pub reason: u8,
}
packet_def!(
    SCCharacterCreationFailedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCharacterCreationFailedPacket
);
impl Marshal for SCCharacterCreationFailedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.reason);
    }
}

/// `SCDeleteCharacterResponsePacket(characterId, status, deleteRequestedTime, deleteDelay)`.
#[derive(Debug, Clone)]
pub struct SCDeleteCharacterResponsePacket {
    pub character_id: u32,
    pub status: u8,
    pub delete_request_time: UnixTime,
    pub delete_time: UnixTime,
}
packet_def!(
    SCDeleteCharacterResponsePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCDeleteCharacterResponsePacket
);
impl Marshal for SCDeleteCharacterResponsePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.character_id)
            .write_u8(self.status)
            .write_i64(self.delete_request_time)
            .write_i64(self.delete_time);
    }
}

/// `SCCancelCharacterDeleteResponsePacket(characterId, deleteStatus)`.
#[derive(Debug, Clone)]
pub struct SCCancelCharacterDeleteResponsePacket {
    pub character_id: u32,
    pub status: u8,
}
packet_def!(
    SCCancelCharacterDeleteResponsePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCancelCharacterDeleteResponsePacket
);
impl Marshal for SCCancelCharacterDeleteResponsePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.character_id).write_u8(self.status);
    }
}

/// `SCCharacterDeletedPacket(characterId, characterName)`.
#[derive(Debug, Clone)]
pub struct SCCharacterDeletedPacket {
    pub character_id: u32,
    pub name: String,
}
packet_def!(
    SCCharacterDeletedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCharacterDeletedPacket
);
impl Marshal for SCCharacterDeletedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.character_id).write_str(&self.name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::packet::encode;

    fn body(p: &dyn crate::net::packet::ServerPacket) -> Vec<u8> {
        encode(p)[4..].to_vec()
    }

    #[test]
    fn small_packets_are_byte_exact() {
        assert_eq!(
            body(&SCUnitPointsPacket {
                obj_id: 0x01_02_03,
                hp: 5,
                mp: 7,
                high_ability_rsc: 9
            }),
            vec![3, 2, 1, 0xF4, 1, 0, 0, 0xBC, 2, 0, 0, 9, 0, 0, 0]
        );
        assert_eq!(
            body(&SCUnitsRemovedPacket {
                ids: vec![0x100, 0x101]
            }),
            vec![2, 0, 0, 1, 0, 1, 1, 0]
        );
        let many = SCUnitsRemovedPacket {
            ids: vec![0x010203; 351],
        };
        let bytes = body(&many);
        assert_eq!(&bytes[..2], &350u16.to_le_bytes());
        assert_eq!(bytes.len(), 2 + 350 * 3);
        let tracked = SCUnitTrackedPacket {
            unit_id: 0x010203,
            duration: 0x0A0B0C0D,
        };
        assert_eq!(body(&tracked), vec![3, 2, 1, 0x0D, 0x0C, 0x0B, 0x0A]);
        let open = SCUnitOpenEquipInfoPacket {
            unit_id: 0x010203,
            operation: true,
        };
        assert_eq!(body(&open), vec![3, 2, 1, 1]);
        let collision = SCUnitCollisionResultPacket {
            x: 1.0,
            y: 2.0,
            z: 3.5,
            impact_vel: 4.5,
        };
        let mut e = PacketStream::new();
        e.write_i64(aaemu_commons::helpers::convert_coord_to_long(1.0))
            .write_i64(aaemu_commons::helpers::convert_coord_to_long(2.0))
            .write_f32(3.5)
            .write_f32(4.5);
        assert_eq!(body(&collision), e.into_bytes());
        let equipment = SCUnitEquipmentIdsPacket {
            obj_id: 0x010203,
            ids: [7; 29],
        };
        let mut e = PacketStream::new();
        e.write_bc(0x010203);
        for _ in 0..29 {
            e.write_u64(7);
        }
        assert_eq!(body(&equipment), e.into_bytes());
        assert_eq!(
            body(&SCResponseUIDataPacket {
                character_id: 1,
                ui_data_type: 2,
                ui_data: "ab".into()
            }),
            vec![1, 0, 0, 0, 2, 0, 2, 0, b'a', b'b', 3, 0, 0, 0]
        );
        assert_eq!(
            body(&SCJoinedChatChannelPacket {
                chat_type: 1,
                sub_type: 4,
                faction_id: 0
            }),
            vec![1, 0, 4, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            body(&SCErrorMsgPacket::new(300, 0, true)),
            vec![0x2C, 1, 0x2C, 1, 0, 0, 0, 0, 1]
        );
        // A bind refusal: `isNotify = false` is the form the client's `HandleErrorMessage`
        // processes through `FUN_393457e0`, which clears the pending bind request (`local+0x10`)
        // for 0x48/0x60/0x61/0x66/0x9a.
        assert_eq!(
            body(&SCErrorMsgPacket::new(154, 0, false)),
            vec![0x9A, 0, 0x9A, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            body(&SCPrepareLeaveWorldPacket {
                time: 10_000,
                target: 1,
                idle_kick: false
            }),
            vec![0x10, 0x27, 0, 0, 1, 0]
        );
        assert_eq!(body(&SCLeaveWorldGrantedPacket { target: 0 }), vec![0]);
        assert_eq!(
            body(&SCDeleteCharacterResponsePacket {
                character_id: 9,
                status: 2,
                delete_request_time: 1,
                delete_time: 2
            }),
            vec![9, 0, 0, 0, 2, 1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            body(&SCCancelCharacterDeleteResponsePacket {
                character_id: 9,
                status: 3
            }),
            vec![9, 0, 0, 0, 3]
        );
        assert_eq!(
            body(&SCCharacterDeletedPacket {
                character_id: 0x1122_3344,
                name: "N".into(),
            }),
            vec![0x44, 0x33, 0x22, 0x11, 1, 0, b'N']
        );
        let mut want_points = Vec::new();
        for v in [1i32, 2, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 5] {
            want_points.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(
            body(&SCCharacterGamePointsPacket {
                honor_point: 1,
                vocation_point: 2,
                contribution_point: 3,
                leadership_point: 4,
                last_season_leadership: 5,
            }),
            want_points
        );
        assert_eq!(body(&SCSnowingEverywherePacket { on: false }), vec![0]);
        assert_eq!(
            body(&SCEnsembleSuggestedPacket { unit_id: 0x010203 }),
            vec![3, 2, 1]
        );
        assert_eq!(
            body(&SCToggleBeautyshopResponsePacket { is_toggle: true }),
            vec![1]
        );
        assert_eq!(
            body(&SCToggleBeautyshopResponsePacket { is_toggle: false }),
            vec![0]
        );
        assert_eq!(
            body(&SCIncreasedFavoritePortalLimitPacket {
                amount: 0x1122_3344,
            }),
            vec![0x44, 0x33, 0x22, 0x11]
        );
        assert_eq!(
            body(&SCNuonsArrowMsgPacket {
                type_: 0x1234,
                shooter: "A".into(),
                type2: 0x1122_3344,
            }),
            vec![0x34, 0x12, 1, 0, b'A', 0x44, 0x33, 0x22, 0x11]
        );
        assert_eq!(
            body(&SCFestivalZoneStatePacket { type_: 0x1234 }),
            vec![0x34, 0x12]
        );
        let mut want = vec![0u8];
        want.extend_from_slice(&1i64.to_le_bytes());
        want.extend_from_slice(&(-2i64).to_le_bytes());
        want.extend_from_slice(&1.5f32.to_le_bytes());
        want.extend_from_slice(&2.5f32.to_le_bytes());
        assert_eq!(
            body(&SCWorldAimPointPacket {
                kind: WorldAimPointKind::Point {
                    cx: 1,
                    cy: -2,
                    cz: 1.5,
                    radius: 2.5,
                },
            }),
            want
        );
        let mut want = vec![1u8];
        for v in [1.0f32, 2.0, 3.0, 4.0] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        want.extend_from_slice(&5i64.to_le_bytes());
        want.extend_from_slice(&6i64.to_le_bytes());
        for v in [7.0f32, 8.0, 9.0, 10.0] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(
            body(&SCWorldAimPointPacket {
                kind: WorldAimPointKind::Box {
                    bx: 1.0,
                    by: 2.0,
                    bz: 3.0,
                    bw: 4.0,
                    cx: 5,
                    cy: 6,
                    cz: 7.0,
                    sx: 8.0,
                    sy: 9.0,
                    sz: 10.0,
                },
            }),
            want
        );
        let mut want = vec![3u8];
        want.extend_from_slice(&1i64.to_le_bytes());
        want.extend_from_slice(&2i64.to_le_bytes());
        for v in [3.0f32, 4.0, 5.0, 6.0, 7.0, 8.0] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(
            body(&SCWorldAimPointPacket {
                kind: WorldAimPointKind::Cylinder {
                    type_: 3,
                    cx: 1,
                    cy: 2,
                    cz: 3.0,
                    ax: 4.0,
                    ay: 5.0,
                    az: 6.0,
                    radius: 7.0,
                    half_height: 8.0,
                },
            }),
            want
        );
        assert_eq!(
            body(&SCWorldAimPointPacket {
                kind: WorldAimPointKind::Other(9),
            }),
            vec![9]
        );
        assert_eq!(
            body(&SCHouseRotatedPacket {
                obj_id: 0x010203,
                z_rot: 1.5,
            }),
            vec![3, 2, 1, 0, 0, 0xc0, 0x3f]
        );
        assert_eq!(
            body(&SCHousingDecoLimitExpandedPacket {
                house_id: 0x1234,
                count: 0x1122_3344,
            }),
            vec![0x34, 0x12, 0x44, 0x33, 0x22, 0x11]
        );
        assert_eq!(
            body(&SCIndunDirectTelPacket {
                invitor_name: "I".into(),
                type_: 2,
                id: 0x010203,
                indun_zone_key: 4,
                portal_zone_key: 5,
            }),
            vec![1, 0, b'I', 2, 0, 0, 0, 3, 2, 1, 4, 0, 0, 0, 5, 0, 0, 0]
        );
        let entry = RebuildHouseTaxEntry {
            bt: 1,
            vt: true,
            pd: 0x1122_3344_5566_7788,
            wp: 2,
            dtr: 3,
        };
        let tax = SCRebuildHouseTaxInfo {
            tl: 0x1234,
            dr: 4,
            entries: vec![entry],
        };
        let mut want = vec![0x34, 0x12, 4, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1];
        want.extend_from_slice(&0x1122_3344_5566_7788u64.to_le_bytes());
        want.extend_from_slice(&2u32.to_le_bytes());
        want.extend_from_slice(&3u32.to_le_bytes());
        assert_eq!(body(&tax), want);
        let capped = body(&SCRebuildHouseTaxInfo {
            tl: 0,
            dr: 0,
            entries: vec![entry; 101],
        });
        assert_eq!(&capped[6..10], &100u32.to_le_bytes());
        assert_eq!(capped.len(), 10 + 100 * 21);
        assert_eq!(
            body(&SCHighAbilityOrderChangedPacket {
                id: 0x010203,
                high_ability: 4,
                ability: 5,
                order: 6,
            }),
            vec![3, 2, 1, 4, 5, 6]
        );
        let ray = SCWorldRayCastingResultPacket {
            id: -2,
            x: 0x0102_0304_0506_0708,
            y: -3,
            z: 1.5,
            text: "T".into(),
        };
        let mut want = (-2i32).to_le_bytes().to_vec();
        want.extend_from_slice(&0x0102_0304_0506_0708i64.to_le_bytes());
        want.extend_from_slice(&(-3i64).to_le_bytes());
        want.extend_from_slice(&1.5f32.to_le_bytes());
        want.extend_from_slice(&[1, 0, b'T']);
        assert_eq!(body(&ray), want);
        assert_eq!(
            body(&SCDetailedTimeOfDayPacket { time: 12.0 }),
            [12.0f32, 0.001_666_6, 0.0, 24.0]
                .iter()
                .flat_map(|f| f.to_le_bytes())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn add_character_pstat_matches_x2game() {
        // `sub_3C40EED0`: BC id (3 bytes), i16 pstat, i32 add.
        assert_eq!(
            body(&SCAddCharacterPStatPacket {
                id: 0x010203,
                pstat: -2,
                add: 0x1122_3344,
            }),
            vec![3, 2, 1, 0xfe, 0xff, 0x44, 0x33, 0x22, 0x11]
        );
    }

    #[test]
    fn quest_list_matches_x2game() {
        let entry = QuestListEntry {
            type_: 1,
            status: 2,
            objs: [3, 4, 5, 6, 7],
        };
        let mut want = vec![1, 0, b'Q'];
        want.extend_from_slice(&1i32.to_le_bytes());
        want.extend_from_slice(&1u32.to_le_bytes());
        want.push(2);
        for v in [3u32, 4, 5, 6, 7] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(
            body(&SCQuestListPacket {
                name: "Q".into(),
                quests: vec![entry],
            }),
            want
        );
        let capped = body(&SCQuestListPacket {
            name: "Q".into(),
            quests: vec![entry; 101],
        });
        assert_eq!(&capped[3..7], &100i32.to_le_bytes());
        assert_eq!(capped.len(), 3 + 4 + 100 * 25);
    }

    #[test]
    fn empty_faction_lists_use_their_own_opcodes() {
        let e = encode(&SCFactionListEmptyPacket);
        assert_eq!(e, vec![0xDD, 5, 0x96, 0x02, 0]);
        let e = encode(&SCFactionRelationListEmptyPacket);
        assert_eq!(e, vec![0xDD, 5, 0x48, 0x01, 0, 0, 0, 0]);
    }

    /// The trailer is a byte count (+1): the client's consumers `memcpy` that many bytes, so
    /// counting UTF-16 units would truncate non-ASCII data.
    #[test]
    fn response_ui_data_trailer_counts_bytes() {
        let p = SCResponseUIDataPacket {
            character_id: 7,
            ui_data_type: 2,
            ui_data: "ab\u{3b1}".into(), // 2 + 2 UTF-8 bytes
        };
        let mut want = vec![0xDD, 5, 0x58, 0x02];
        want.extend(7u32.to_le_bytes());
        want.extend(2u16.to_le_bytes());
        want.extend(4u16.to_le_bytes());
        want.extend("ab\u{3b1}".as_bytes());
        want.extend(5i32.to_le_bytes());
        assert_eq!(encode(&p), want);
    }

    #[test]
    fn chat_message_layout() {
        let p = SCChatMessagePacket {
            chat_type: 0,
            sender: Some(ChatSender {
                faction_id: 101,
                obj_id: 0x100,
                id: 5,
                race: 1,
                name: "Ab".into(),
                gm: false,
            }),
            message: "hi".into(),
            ability: 3,
            language_type: 0,
            ..Default::default()
        };
        let mut want = PacketStream::new();
        want.write_i16(0)
            .write_i16(0)
            .write_u32(101)
            .write_bc(0x100)
            .write_u32(5)
            .write_u8(0)
            .write_u8(1)
            .write_u32(101)
            .write_str("Ab")
            .write_str("hi")
            .write_raw(&[0u8; 4])
            .write_i32(3)
            .write_u8(0);
        assert_eq!(body(&p), want.into_bytes());
        // System message: no sender, ability forced to 0.
        let p = SCChatMessagePacket {
            chat_type: -2,
            sender: None,
            message: "m".into(),
            ability: 9,
            language_type: 0,
            ..Default::default()
        };
        let b = body(&p);
        assert_eq!(b[..2], (-2i16).to_le_bytes());
        assert_eq!(b[b.len() - 5..], [0; 5]);
    }
}

/// `ErrorMessageType` values used by this phase.
pub mod error_message {
    pub const WHISPER_NO_TARGET: i16 = 265;
    pub const CHAT_NOT_IN_PARTY: i16 = 267;
    pub const CHAT_NOT_IN_RAID: i16 = 268;
    pub const CLOSED_ZONE: i16 = 287;
    pub const CHAT_NOT_IN_EXPEDITION: i16 = 311;
    pub const CHAT_NOT_IN_FAMILY: i16 = 412;
    pub const CHAT_CANNOT_WHISPER_TO_HOSTILE: i16 = 437;
    pub const CHAT_NOT_RAID_OWNER: i16 = 496;
}

/// `SCLeaveWorldCanceledPacket()`.
#[derive(Debug, Clone, Default)]
pub struct SCLeaveWorldCanceledPacket;
packet_def!(
    SCLeaveWorldCanceledPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCLeaveWorldCanceledPacket
);
impl Marshal for SCLeaveWorldCanceledPacket {
    fn write(&self, _s: &mut PacketStream) {}
}

#[cfg(test)]
mod inven_contents_tests {
    use super::*;

    fn body(p: &SCCharacterInvenContentsPacket) -> Vec<u8> {
        let mut s = PacketStream::new();
        p.write(&mut s);
        s.into_bytes()
    }

    #[test]
    fn inven_contents_writes_fixed_ten_slot_chunks_and_clamps() {
        let p = SCCharacterInvenContentsPacket {
            slot_type: 1,
            num_chunks: 1,
            start_chunk_idx: 2,
            items: vec![None, None],
        };
        let b = body(&p);
        assert_eq!(&b[..3], &[1, 1, 2]);
        assert_eq!(b.len(), 3 + 10 * 4, "one chunk always has 10 empty slots");

        let p = SCCharacterInvenContentsPacket {
            slot_type: 1,
            num_chunks: 9,
            start_chunk_idx: 0,
            items: vec![None; 90],
        };
        let b = body(&p);
        assert_eq!(b[1], 5, "the client clamps numChunks to 5");
        assert_eq!(b.len(), 3 + 5 * 10 * 4);
    }
}
