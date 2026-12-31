//! S->C packets of `Core/Packets/G2C` that no subsystem sends yet (the C# defines them, most
//! have no caller in the 1.2 C# either). Field order and widths follow the C# `Write` methods
//! byte for byte; each one is a level-1 packet.

use aaemu_commons::{Marshal, PacketStream};

use super::packet_def;
use crate::models::char_data::FriendInfo;
use crate::models::character::{convert_long, Character};
use crate::models::item::UnixTime;
use crate::net::packet::{ServerPacket, LEVEL_ENCRYPTED, LEVEL_PLAIN};
use crate::opcodes::sc;
use crate::systems::npcs::schedule_items::MAX_ITEMS_IN_PACKET;

/// Declares a level-1 packet whose fields are written in declaration order.
macro_rules! simple_packet {
    ($(#[$m:meta])* $ty:ident { $($field:ident : $fty:ty => $w:ident),* $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, PartialEq)]
        pub struct $ty {
            $(pub $field: $fty,)*
        }
        packet_def!($ty, level = LEVEL_ENCRYPTED, opcode = sc::$ty);
        impl Marshal for $ty {
            #[allow(unused_variables)]
            fn write(&self, s: &mut PacketStream) {
                $(s.$w(self.$field);)*
            }
        }
    };
}

simple_packet!(
    /// `SCAddActionPointPacket(int action, int value)`.
    SCAddActionPointPacket { action: i32 => write_i32, value: i32 => write_i32 }
);

simple_packet!(
    /// `SCConflictZoneHonorPointSumPacket(ushort zoneId, int sum)`.
    SCConflictZoneHonorPointSumPacket { zone_id: u16 => write_u16, sum: i32 => write_i32 }
);

simple_packet!(
    /// `SCHackGuardRetAddrsRequestPacket(bool sendAddrs, bool spMd5)`.
    SCHackGuardRetAddrsRequestPacket { send_addrs: bool => write_bool, sp_md5: bool => write_bool }
);

simple_packet!(
    /// `SCIdleKickPacket()` (empty body). Never sent: the 1.2 client reader `FUN_39184540` is
    /// empty and the client kicks itself from `SCInitialConfig.idleKickTime` (WP-J).
    SCIdleKickPacket {}
);

simple_packet!(
    /// `SCKnockBackUnitPacket(uint objId, float x, float y, float z)`.
    SCKnockBackUnitPacket {
        obj_id: u32 => write_bc,
        x: f32 => write_f32,
        y: f32 => write_f32,
        z: f32 => write_f32,
    }
);

simple_packet!(
    /// `SCMileageChangedPacket(uint objId, int mileage)`.
    SCMileageChangedPacket { obj_id: u32 => write_bc, mileage: i32 => write_i32 }
);

simple_packet!(
    /// `SCMineAmountPacket(int amount)`.
    SCMineAmountPacket { amount: i32 => write_i32 }
);

simple_packet!(
    /// `SCPlayTimeNoticePacket(playTime)` (`sub_3C4C0970`, `0x1D4`): `u32 playTime`.
    SCPlayTimeNoticePacket { play_time: u32 => write_u32 }
);

simple_packet!(
    /// `SCRankAlarmPacket(uint type, byte rankAlarmKind)`.
    SCRankAlarmPacket { kind: u32 => write_u32, rank_alarm_kind: u8 => write_u8 }
);

simple_packet!(
    /// `SCUnderWaterPacket(bool start)`.
    SCUnderWaterPacket { start: bool => write_bool }
);

simple_packet!(
    /// `SCUnitGmModeChangedPacket(uint unitId, int mode, byte value)`.
    SCUnitGmModeChangedPacket {
        unit_id: u32 => write_bc,
        mode: i32 => write_i32,
        value: u8 => write_u8,
    }
);

simple_packet!(
    /// `SCUnitOfflinePacket(uint objId, bool isOffline)`.
    SCUnitOfflinePacket { obj_id: u32 => write_bc, is_offline: bool => write_bool }
);

simple_packet!(
    /// `SCUnitPvPPointsChangedPacket(uint unitId, byte kind, int point)`.
    SCUnitPvPPointsChangedPacket {
        unit_id: u32 => write_bc,
        kind: u8 => write_u8,
        point: i32 => write_i32,
    }
);

simple_packet!(
    /// `SCUnknownPacket(SlotType slotType, byte slot, SlotType slotType2, byte slot2,
    /// short errorMessage)` (debug packet, opcode `SCUnknownPacket`).
    SCUnknownPacket {
        slot_type: u8 => write_u8,
        slot: u8 => write_u8,
        slot_type2: u8 => write_u8,
        slot2: u8 => write_u8,
        error_message: i16 => write_i16,
    }
);

simple_packet!(
    /// `SCUnlockCurrencySlotPacket(SlotType slotType, byte slot)`.
    SCUnlockCurrencySlotPacket { slot_type: u8 => write_u8, slot: u8 => write_u8 }
);

simple_packet!(
    /// `SCWorldQueuePacket(byte worldId, bool isPremium, ushort myTurn, ushort normalLenght,
    /// ushort premiumLenght)`.
    SCWorldQueuePacket {
        world_id: u8 => write_u8,
        is_premium: bool => write_bool,
        my_turn: u16 => write_u16,
        normal_length: u16 => write_u16,
        premium_length: u16 => write_u16,
    }
);

/// `KickedReason` (byte).
pub mod kicked_reason {
    pub const KICK_DUPLICATE_ACCOUNT: u8 = 0x0;
    pub const KICK_BY_GM: u8 = 0x1;
    pub const KICK_BY_MAINTENANCE: u8 = 0x2;
    pub const KICK_BY_INVALID_DOODAD_INTERACTION: u8 = 0x3;
}

/// `SCKickedPacket(KickedReason reason, string msg)`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCKickedPacket {
    /// [`kicked_reason`].
    pub reason: u8,
    pub msg: String,
}
packet_def!(
    SCKickedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCKickedPacket
);
impl Marshal for SCKickedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.reason).write_str(&self.msg);
    }
}

/// `SCWorldMessagePacket(byte source, byte messageType, string msg)`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCWorldMessagePacket {
    pub source: u8,
    pub message_type: u8,
    pub msg: String,
}
packet_def!(
    SCWorldMessagePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCWorldMessagePacket
);
impl Marshal for SCWorldMessagePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.source)
            .write_u8(self.message_type)
            .write_str(&self.msg);
    }
}

/// `SCCharBriefPacket(uint charId, string name, Race race)`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCCharBriefPacket {
    pub char_id: u32,
    pub name: String,
    pub race: u8,
}
packet_def!(
    SCCharBriefPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCharBriefPacket
);
impl Marshal for SCCharBriefPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.char_id)
            .write_str(&self.name)
            .write_u8(self.race);
    }
}

/// `SCCharacterBoundPacket(unitObjId, returnDistrict, resurrectionDistrict,
/// returnDistrictChanged, id, name, zoneKey, pos, zRot, isFavorite)`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCCharacterBoundPacket {
    pub unit_obj_id: u32,
    pub return_district: u32,
    pub resurrection_district: u32,
    pub return_district_changed: bool,
    pub id: u32,
    pub name: String,
    pub zone_key: u32,
    pub pos: [f32; 3],
    pub z_rot: f32,
    pub is_favorite: bool,
}
packet_def!(
    SCCharacterBoundPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCharacterBoundPacket
);
impl Marshal for SCCharacterBoundPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.unit_obj_id)
            .write_u32(self.return_district)
            .write_u32(self.resurrection_district)
            .write_bool(self.return_district_changed)
            .write_u32(self.id)
            .write_str(&self.name)
            .write_u32(self.zone_key)
            .write_f32(self.pos[0])
            .write_f32(self.pos[1])
            .write_f32(self.pos[2])
            .write_f32(self.z_rot)
            .write_bool(self.is_favorite);
    }
}

/// `(long x, byte unitRelationshipCode, byte unitRelationshipReason)` of the
/// `SC{C,F}vFCombatRelationshipPacket`s.
pub type CombatRelationship = (i64, u8, u8);

fn write_relationships(s: &mut PacketStream, relationships: &[CombatRelationship]) {
    s.write_u8(relationships.len() as u8);
    for &(x, code, reason) in relationships {
        s.write_i64(x).write_u8(code).write_u8(reason);
    }
}

/// `SCCvFCombatRelationshipPacket(relationships)`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCCvFCombatRelationshipPacket {
    pub relationships: Vec<CombatRelationship>,
}
packet_def!(
    SCCvFCombatRelationshipPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCvFCombatRelationshipPacket
);
impl Marshal for SCCvFCombatRelationshipPacket {
    fn write(&self, s: &mut PacketStream) {
        write_relationships(s, &self.relationships);
    }
}

/// `SCFvFCombatRelationshipPacket(relationships)`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCFvFCombatRelationshipPacket {
    pub relationships: Vec<CombatRelationship>,
}
packet_def!(
    SCFvFCombatRelationshipPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCFvFCombatRelationshipPacket
);
impl Marshal for SCFvFCombatRelationshipPacket {
    fn write(&self, s: &mut PacketStream) {
        write_relationships(s, &self.relationships);
    }
}

/// `Models/Game/ScheduleItem` (a `PacketMarshaler`; the 1.2 C# never builds one). The client
/// treats `item_template_id` as the schedule row id (`scheduleType`), which is why the 10.x
/// upstream renamed it `Type`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScheduleItem {
    pub item_template_id: u32,
    pub gave: u8,
    pub acumulated: i32,
    pub updated: UnixTime,
}
impl Marshal for ScheduleItem {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.item_template_id)
            .write_u8(self.gave)
            .write_i32(self.acumulated)
            .write_i64(self.updated);
    }
}

/// `SCScheduleItemUpdatePacket(List<ScheduleItem>)`. The 1.2 C# wrote the count as an `int` and
/// never built the packet; the client reads one byte, so the serializer writes a `u8` and caps the
/// list at [`MAX_ITEMS_IN_PACKET`] rows like the 10.x `ScheduleItemRules` helper (verified against
/// the real client through a local proxy).
#[derive(Debug, Clone, PartialEq)]
pub struct SCScheduleItemUpdatePacket {
    pub schedule_items: Vec<ScheduleItem>,
}
packet_def!(
    SCScheduleItemUpdatePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCScheduleItemUpdatePacket
);
impl Marshal for SCScheduleItemUpdatePacket {
    fn write(&self, s: &mut PacketStream) {
        let count = self.schedule_items.len().min(MAX_ITEMS_IN_PACKET);
        s.write_u8(count as u8);
        for item in &self.schedule_items[..count] {
            item.write(s);
        }
    }
}

/// `SCScheduleItemSentPacket(uint scheduleType, bool byMail)` (0x151): the answer to a take. The
/// 1.2 client handler (`OnScheduleItemSent`) reads a `u32` (the schedule row id, the same value the
/// update rows carry as `item_template_id`) and one `u8` flag (1 = the reward went to the mailbox).
/// The layout is the 5.0 C# `SCScheduleItemSentPacket(itemTemplateId, byMail)`; the 1.2 C# never
/// built it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCScheduleItemSentPacket {
    pub item_template_id: u32,
    pub by_mail: bool,
}
packet_def!(
    SCScheduleItemSentPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCScheduleItemSentPacket
);
impl Marshal for SCScheduleItemSentPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.item_template_id).write_bool(self.by_mail);
    }
}

/// `SCSearchListPacket(int total, Friend[] friends, bool success)`.
#[derive(Debug, Clone, PartialEq)]
pub struct SCSearchListPacket {
    pub total: i32,
    pub friends: Vec<FriendInfo>,
    pub success: bool,
}
packet_def!(
    SCSearchListPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSearchListPacket
);
impl Marshal for SCSearchListPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_i32(self.total).write_i32(self.friends.len() as i32);
        for f in &self.friends {
            f.write(s);
        }
        s.write_bool(self.success);
    }
}

/// `SCCharDetailPacket(Character character, bool success)`: built from the character while
/// its lock is held (the equipment items are written with their full `Item.Write`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCCharDetailPacket {
    pub body: Vec<u8>,
}
packet_def!(
    SCCharDetailPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCharDetailPacket
);
impl Marshal for SCCharDetailPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_raw(&self.body);
    }
}

impl SCCharDetailPacket {
    pub fn with_position(
        character: &Character,
        success: bool,
        position: Option<(f32, f32, f32)>,
    ) -> Self {
        let (x, y, z) = position.unwrap_or_default();
        let mut s = PacketStream::new();
        s.write_u32(character.id)
            .write_str(&character.unit.name)
            .write_u8(character.race)
            // Hp x100, as the C# writes it (display only)
            .write_i32(character.unit.hp.wrapping_mul(100))
            .write_u8(character.unit.level)
            .write_u8(character.ability1)
            .write_u8(character.ability2)
            .write_u8(character.ability3)
            .write_i64(convert_long(x))
            .write_i64(convert_long(y))
            .write_f32(z)
            .write_u32(character.unit.transform.zone_id)
            // last world leave (Unix seconds, like Write(DateTime))
            .write_i64(character.leave_time);
        for item in character.inventory.equipment_slots() {
            match item {
                None => {
                    s.write_i32(0);
                }
                Some(item) => item.write(&mut s),
            }
        }
        s.write_bool(success);
        Self {
            body: s.into_bytes(),
        }
    }
}

/// `SCRawPacket(ushort opcode, byte[] payload)`: a level-1 packet with an arbitrary opcode
/// and body (used by the C# debug tooling).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCRawPacket {
    pub opcode: u16,
    pub payload: Vec<u8>,
}
impl ServerPacket for SCRawPacket {
    fn opcode(&self) -> u16 {
        self.opcode
    }
    fn level(&self) -> u8 {
        LEVEL_PLAIN
    }
    fn name(&self) -> &'static str {
        "SCRawPacket"
    }
    fn write_body(&self, stream: &mut PacketStream) {
        stream.write_raw(&self.payload);
    }
}

/// `SCAntibotPunishPacket(size, data)` (`sub_3C41BFE0`, `0x142`, dispatcher offset `0xA18`):
/// `u16 size` (client
/// buffer maximum via `+128`) followed by length-prefixed `data` (`u16 dataLen` + bytes via
/// `+440/+448`, capped by `size` on the client).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCAntibotPunishPacket {
    pub size: u16,
    pub data: Vec<u8>,
}
packet_def!(
    SCAntibotPunishPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAntibotPunishPacket
);
impl Marshal for SCAntibotPunishPacket {
    fn write(&self, s: &mut PacketStream) {
        let len = self.data.len().min(u16::MAX as usize);
        s.write_u16(self.size)
            .write_u16(len as u16)
            .write_raw(&self.data[..len]);
    }
}

/// `SCTencentHealthCareMsgPacket(mode, message)` (`sub_3C4C7FE0`, `0x10D`, init `269`):
/// `u8 mode`, `string message` (max 1023).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCTencentHealthCareMsgPacket {
    pub mode: u8,
    pub message: String,
}
packet_def!(
    SCTencentHealthCareMsgPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCTencentHealthCareMsgPacket
);
impl Marshal for SCTencentHealthCareMsgPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.mode).write_str(&self.message);
    }
}

/// `SCScaleEnchantBroadcastPacket(result, resultItemByMagic, itemId, type)`
/// (`sub_3C4C78C0`, `0x8F`, init `143`): `u8 result, u8 resultItemByMagic, u64 itemId,
/// u32 type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCScaleEnchantBroadcastPacket {
    pub result: u8,
    pub result_item_by_magic: u8,
    pub item_id: u64,
    pub type_: u32,
}
packet_def!(
    SCScaleEnchantBroadcastPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCScaleEnchantBroadcastPacket
);
impl Marshal for SCScaleEnchantBroadcastPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.result)
            .write_u8(self.result_item_by_magic)
            .write_u64(self.item_id)
            .write_u32(self.type_);
    }
}

/// `SCCountTotalReportBadUser(totalCount, dailyCount, dailyMaxCount)`
/// (`sub_3C412500`, `0x215`): `u8 totalCount, u8 dailyCount, u8 dailyMaxCount`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCCountTotalReportBadUser {
    pub total_count: u8,
    pub daily_count: u8,
    pub daily_max_count: u8,
}
packet_def!(
    SCCountTotalReportBadUser,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCountTotalReportBadUser
);
impl Marshal for SCCountTotalReportBadUser {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.total_count)
            .write_u8(self.daily_count)
            .write_u8(self.daily_max_count);
    }
}

/// `SCIndunPortalSpawnPacket(show, indunZoneKey, portalZoneKey, portalPosVec)`
/// (`sub_3C41A480`, `0x0C2`): `u8 show, u32 indunZoneKey, u32 portalZoneKey,
/// u32[3] portalPosVec`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCIndunPortalSpawnPacket {
    pub show: u8,
    pub indun_zone_key: u32,
    pub portal_zone_key: u32,
    pub portal_pos_vec: [u32; 3],
}
packet_def!(
    SCIndunPortalSpawnPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCIndunPortalSpawnPacket
);
impl Marshal for SCIndunPortalSpawnPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.show)
            .write_u32(self.indun_zone_key)
            .write_u32(self.portal_zone_key);
        for v in self.portal_pos_vec {
            s.write_u32(v);
        }
    }
}

/// One `SCIndunPortalsPacket` row (`sub_3C41D860`): `u32 indunZoneKey,
/// u32 portalZoneKey, u32[3] portalPosVec`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IndunPortalRow {
    pub indun_zone_key: u32,
    pub portal_zone_key: u32,
    pub portal_pos_vec: [u32; 3],
}

/// `SCIndunPortalsPacket(rows)` (`sub_3C41D860`, `0x0BF`): `u32 count` (кламп 128), затем
/// `count ×` [`IndunPortalRow`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCIndunPortalsPacket {
    pub rows: Vec<IndunPortalRow>,
}
packet_def!(
    SCIndunPortalsPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCIndunPortalsPacket
);
impl Marshal for SCIndunPortalsPacket {
    fn write(&self, s: &mut PacketStream) {
        let count = self.rows.len().min(128);
        s.write_u32(count as u32);
        for row in self.rows.iter().take(128) {
            s.write_u32(row.indun_zone_key)
                .write_u32(row.portal_zone_key);
            for v in row.portal_pos_vec {
                s.write_u32(v);
            }
        }
    }
}

/// `SCEventInfoCountPacket(count, loadedTime)` (`sub_3C414640`, `0x1B2`):
/// `u32 count, u64 loadedTime`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCEventInfoCountPacket {
    pub count: u32,
    pub loaded_time: u64,
}
packet_def!(
    SCEventInfoCountPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCEventInfoCountPacket
);
impl Marshal for SCEventInfoCountPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.count).write_u64(self.loaded_time);
    }
}

/// `SCAccountAttributeUpdatedPacket(accountAttribute, extraKind, worldId, count, startDate,
/// endDate)` (`sub_3C40E8C0` → `sub_3C4883F0`, `0x2BE`): `u8 accountAttribute,
/// u32 extraKind, u8 worldId, u32 count, u64 startDate, u64 endDate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCAccountAttributeUpdatedPacket {
    pub account_attribute: u8,
    pub extra_kind: u32,
    pub world_id: u8,
    pub count: u32,
    pub start_date: u64,
    pub end_date: u64,
}
packet_def!(
    SCAccountAttributeUpdatedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAccountAttributeUpdatedPacket
);
impl Marshal for SCAccountAttributeUpdatedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.account_attribute)
            .write_u32(self.extra_kind)
            .write_u8(self.world_id)
            .write_u32(self.count)
            .write_u64(self.start_date)
            .write_u64(self.end_date);
    }
}

/// `SCMouldTakenPacket(type)` (`0x182`, `sub_3C086CC0`): `u32 type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCMouldTakenPacket {
    pub type_: u32,
}
packet_def!(
    SCMouldTakenPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCMouldTakenPacket
);
impl Marshal for SCMouldTakenPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.type_);
    }
}

/// One `SCHouseTradeListPacket` row (`sub_3C41D5C0`): `u32 decoLimit,
/// u32 expandedDecoLimit, string name ≤128, u16 test, u32 type, u64 price,
/// u32[3] pos, u32 zoneId, u32 category`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HouseTradeListRow {
    pub deco_limit: u32,
    pub expanded_deco_limit: u32,
    pub name: String,
    pub test: u16,
    pub type_: u32,
    pub price: u64,
    pub pos: [u32; 3],
    pub zone_id: u32,
    pub category: u32,
}

/// `SCHouseTradeListPacket(first, final, rows)` (`sub_3C41D5C0`, `0x2C8`):
/// `u32 count` (кламп 50), `u8 first`, `u8 final`, затем `count ×` [`HouseTradeListRow`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCHouseTradeListPacket {
    pub first: u8,
    pub final_: u8,
    pub rows: Vec<HouseTradeListRow>,
}
packet_def!(
    SCHouseTradeListPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCHouseTradeListPacket
);
impl Marshal for SCHouseTradeListPacket {
    fn write(&self, s: &mut PacketStream) {
        let count = self.rows.len().min(50);
        s.write_u32(count as u32)
            .write_u8(self.first)
            .write_u8(self.final_);
        for row in self.rows.iter().take(50) {
            s.write_u32(row.deco_limit)
                .write_u32(row.expanded_deco_limit)
                .write_str(&row.name)
                .write_u16(row.test)
                .write_u32(row.type_)
                .write_u64(row.price);
            for v in row.pos {
                s.write_u32(v);
            }
            s.write_u32(row.zone_id).write_u32(row.category);
        }
    }
}

/// `SCAccountAttendanceRewardedPacket(type, byMail)` (`sub_3C40E700`, `0x09F`,
/// init `sub_3C3D6C30`): `u32 type, u8 byMail`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCAccountAttendanceRewardedPacket {
    pub type_: u32,
    pub by_mail: u8,
}
packet_def!(
    SCAccountAttendanceRewardedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAccountAttendanceRewardedPacket
);
impl Marshal for SCAccountAttendanceRewardedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.type_).write_u8(self.by_mail);
    }
}

/// `SCGameGuardRequestPacket(data)` (`sub_3C41CF00`, `0x05E`): `u32 len` + `len` байт.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCGameGuardRequestPacket {
    pub data: Vec<u8>,
}
packet_def!(
    SCGameGuardRequestPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCGameGuardRequestPacket
);
impl Marshal for SCGameGuardRequestPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.data.len() as u32).write_raw(&self.data);
    }
}

/// `SCInstantTimePacket(type, time)` (`sub_3C41AC20`, `0x077`):
/// `u32 type, u64 time`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCInstantTimePacket {
    pub type_: u32,
    pub time: u64,
}
packet_def!(
    SCInstantTimePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCInstantTimePacket
);
impl Marshal for SCInstantTimePacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.type_).write_u64(self.time);
    }
}

/// `SCEventEmptyPacket` (`0x249`): пустое тело.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCEventEmptyPacket;
packet_def!(
    SCEventEmptyPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCEventEmptyPacket
);
impl Marshal for SCEventEmptyPacket {
    fn write(&self, _s: &mut PacketStream) {}
}

/// `SCTenProtectStubCallPacket2` (`0x045`): пустое тело.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCTenProtectStubCallPacket2;
packet_def!(
    SCTenProtectStubCallPacket2,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCTenProtectStubCallPacket2
);
impl Marshal for SCTenProtectStubCallPacket2 {
    fn write(&self, _s: &mut PacketStream) {}
}

/// `SCTenProtectStubCallPacket3` (`0x14E`): пустое тело.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCTenProtectStubCallPacket3;
packet_def!(
    SCTenProtectStubCallPacket3,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCTenProtectStubCallPacket3
);
impl Marshal for SCTenProtectStubCallPacket3 {
    fn write(&self, _s: &mut PacketStream) {}
}

/// `SCTenProtectStubCallPacket4` (`0x24D`): пустое тело.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCTenProtectStubCallPacket4;
packet_def!(
    SCTenProtectStubCallPacket4,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCTenProtectStubCallPacket4
);
impl Marshal for SCTenProtectStubCallPacket4 {
    fn write(&self, _s: &mut PacketStream) {}
}

/// `SCTenProtectStubCallPacket5` (`0x05A`): пустое тело.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCTenProtectStubCallPacket5;
packet_def!(
    SCTenProtectStubCallPacket5,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCTenProtectStubCallPacket5
);
impl Marshal for SCTenProtectStubCallPacket5 {
    fn write(&self, _s: &mut PacketStream) {}
}

/// One `SCGachaLootLogListPacket` row (`sub_3C4C0490`): `u32 type, u8 kind, u32 stack`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GachaLootLog {
    pub type_: u32,
    pub kind: u8,
    pub stack: u32,
}

/// `SCGachaLootLogListPacket(rows)` (`sub_3C4C0490`, `0x2C2`, init `706`): `u8 count`,
/// затем `count ×` [`GachaLootLog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCGachaLootLogListPacket {
    pub rows: Vec<GachaLootLog>,
}
packet_def!(
    SCGachaLootLogListPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCGachaLootLogListPacket
);
impl Marshal for SCGachaLootLogListPacket {
    fn write(&self, s: &mut PacketStream) {
        let count = self.rows.len().min(255);
        s.write_u8(count as u8);
        for row in &self.rows[..count] {
            s.write_u32(row.type_)
                .write_u8(row.kind)
                .write_u32(row.stack);
        }
    }
}

/// `SCDepartureServerGrantedPacket` (`0x223`, dispatcher offset `0x1120`): пустое тело.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCDepartureServerGrantedPacket;
packet_def!(
    SCDepartureServerGrantedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCDepartureServerGrantedPacket
);
impl Marshal for SCDepartureServerGrantedPacket {
    fn write(&self, _s: &mut PacketStream) {}
}

/// `SCExpeditionRecruitmentDelPacket` (`0x21E`, dispatcher offset `0x10F8`): пустое тело.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCExpeditionRecruitmentDelPacket;
packet_def!(
    SCExpeditionRecruitmentDelPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCExpeditionRecruitmentDelPacket
);
impl Marshal for SCExpeditionRecruitmentDelPacket {
    fn write(&self, _s: &mut PacketStream) {}
}

/// `SCExpeditionApplicantDelPacket(type)` (`0x186`, dispatcher offset `0xC38`,
/// `sub_3C086CC0`): `u32 type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCExpeditionApplicantDelPacket {
    pub type_: u32,
}
packet_def!(
    SCExpeditionApplicantDelPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCExpeditionApplicantDelPacket
);
impl Marshal for SCExpeditionApplicantDelPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.type_);
    }
}

/// `SCProtectSensitiveOperationResultPacket(protectSensitive, remainTime)`
/// (`sub_3C4C3470`, `0x17D`): `u8 protectSensitive, u32 remainTime`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCProtectSensitiveOperationResultPacket {
    pub protect_sensitive: u8,
    pub remain_time: u32,
}
packet_def!(
    SCProtectSensitiveOperationResultPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCProtectSensitiveOperationResultPacket
);
impl Marshal for SCProtectSensitiveOperationResultPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.protect_sensitive)
            .write_u32(self.remain_time);
    }
}

/// `SCResidentBalanceInfoPacket(type, type, memberCount, point, zonePoint, charge)`
/// (`sub_3C4C4DB0`, `0x239`): `u16, u32, u32, u32, u32, u64`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCResidentBalanceInfoPacket {
    pub type1: u16,
    pub type2: u32,
    pub member_count: u32,
    pub point: u32,
    pub zone_point: u32,
    pub charge: u64,
}
packet_def!(
    SCResidentBalanceInfoPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCResidentBalanceInfoPacket
);
impl Marshal for SCResidentBalanceInfoPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.type1)
            .write_u32(self.type2)
            .write_u32(self.member_count)
            .write_u32(self.point)
            .write_u32(self.zone_point)
            .write_u64(self.charge);
    }
}

/// `SCResidentMapPacket(type, option)` (`sub_3C4C4E70`, `0x1C6`): `u16 type, u8 option`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCResidentMapPacket {
    pub type_: u16,
    pub option: u8,
}
packet_def!(
    SCResidentMapPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCResidentMapPacket
);
impl Marshal for SCResidentMapPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.type_).write_u8(self.option);
    }
}

/// `SCSensitiveOperationVerifyUrlPacket(seqNum, url)` (`sub_3C4CC0D0`, `0x1BE`):
/// `u32 seqNum`, `string url` (max 4095).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCSensitiveOperationVerifyUrlPacket {
    pub seq_num: u32,
    pub url: String,
}
packet_def!(
    SCSensitiveOperationVerifyUrlPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSensitiveOperationVerifyUrlPacket
);
impl Marshal for SCSensitiveOperationVerifyUrlPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.seq_num).write_str(&self.url);
    }
}

/// `SCSensitiveOperationVerifySuccessPacket()` (`0x140`): пустое тело (`slot 2 = nullsub`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCSensitiveOperationVerifySuccessPacket;
packet_def!(
    SCSensitiveOperationVerifySuccessPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSensitiveOperationVerifySuccessPacket
);
impl Marshal for SCSensitiveOperationVerifySuccessPacket {
    fn write(&self, _s: &mut PacketStream) {}
}

/// One `SCResidentInfoListPacket` row (`sub_3C4C75E0`): `u16 type1, u32 point,
/// u64 charge, u32 type2`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ResidentInfoEntry {
    pub type1: u16,
    pub point: u32,
    pub charge: u64,
    pub type2: u32,
}

/// `SCResidentInfoListPacket(total, final, entries)` (`sub_3C4C75E0`, `0xC9`):
/// `i32 total`, `i32 count` (clamped 100), `bool final`, then `count` rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCResidentInfoListPacket {
    pub total: i32,
    pub final_: bool,
    pub entries: Vec<ResidentInfoEntry>,
}
packet_def!(
    SCResidentInfoListPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCResidentInfoListPacket
);
impl Marshal for SCResidentInfoListPacket {
    fn write(&self, s: &mut PacketStream) {
        let count = self.entries.len().min(100);
        s.write_i32(self.total)
            .write_i32(count as i32)
            .write_bool(self.final_);
        for e in self.entries.iter().take(100) {
            s.write_u16(e.type1)
                .write_u32(e.point)
                .write_u64(e.charge)
                .write_u32(e.type2);
        }
    }
}

/// `SCInstantGameUnearnedWinPacket(remainTime)` (`sub_3C41AB80`, `0x171`): one `u32`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCInstantGameUnearnedWinPacket {
    pub remain_time: u32,
}
packet_def!(
    SCInstantGameUnearnedWinPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCInstantGameUnearnedWinPacket
);
impl Marshal for SCInstantGameUnearnedWinPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.remain_time);
    }
}

/// `SCInstantGamePickShipCountPacket(pickShipCount)` (`sub_3C41A9B0`, `0x2B8`): one `u32`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCInstantGamePickShipCountPacket {
    pub pick_ship_count: u32,
}
packet_def!(
    SCInstantGamePickShipCountPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCInstantGamePickShipCountPacket
);
impl Marshal for SCInstantGamePickShipCountPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.pick_ship_count);
    }
}

/// `SCRequestQuizPacket` (`0x226`, init `sub_3C469BF0` → `550`): пустое тело
/// (`slot 2 = nullsub_1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCRequestQuizPacket;
packet_def!(
    SCRequestQuizPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCRequestQuizPacket
);
impl Marshal for SCRequestQuizPacket {
    fn write(&self, _s: &mut PacketStream) {}
}

/// `SCAuctionMoneyPacket(type, baseMoney, auctionMoney)` (`sub_3C4C6810`, `0x1DC`,
/// init `sub_3C47C5C0` → `476`): `u16 type, u64 baseMoney, u64 auctionMoney`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCAuctionMoneyPacket {
    pub type_: u16,
    pub base_money: u64,
    pub auction_money: u64,
}
packet_def!(
    SCAuctionMoneyPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCAuctionMoneyPacket
);
impl Marshal for SCAuctionMoneyPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.type_)
            .write_u64(self.base_money)
            .write_u64(self.auction_money);
    }
}

/// `SCResidentServicePointPacket(type1, type2, point)` (`sub_3C4C0AD0`, `0x225`,
/// init `sub_3C4B9F30` → `549`): `u16 type1, u32 type2, u32 point`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCResidentServicePointPacket {
    pub type1: u16,
    pub type2: u32,
    pub point: u32,
}
packet_def!(
    SCResidentServicePointPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCResidentServicePointPacket
);
impl Marshal for SCResidentServicePointPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.type1)
            .write_u32(self.type2)
            .write_u32(self.point);
    }
}

/// `SCNewDayStartPacket(curTime)` (`sub_3C4C1D30`, `0x85`, init `133`): `u64 curTime`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCNewDayStartPacket {
    pub cur_time: u64,
}
packet_def!(
    SCNewDayStartPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCNewDayStartPacket
);
impl Marshal for SCNewDayStartPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u64(self.cur_time);
    }
}

/// `SCSpecialtyEventMsgPacket(msg)` (`sub_3C4CD0C0`, `0x281`, init `641`):
/// `string msg` (max 255).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCSpecialtyEventMsgPacket {
    pub msg: String,
}
packet_def!(
    SCSpecialtyEventMsgPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSpecialtyEventMsgPacket
);
impl Marshal for SCSpecialtyEventMsgPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_str(&self.msg);
    }
}

/// `SCUpdatedSlaveSourceItemPacket(unitId, itemId, health)` (`sub_3C4D3150`, `0x3E`,
/// init `62`): `BC unitId` (3 байта), `u64 itemId`, `u32 health`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCUpdatedSlaveSourceItemPacket {
    pub unit_id: u32,
    pub item_id: u64,
    pub health: u32,
}
packet_def!(
    SCUpdatedSlaveSourceItemPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCUpdatedSlaveSourceItemPacket
);
impl Marshal for SCUpdatedSlaveSourceItemPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.unit_id)
            .write_u64(self.item_id)
            .write_u32(self.health);
    }
}

/// `SCRevenueSanctionPacket` (`0x1F0`, init `496`): пустое тело (`slot 2 = nullsub_1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCRevenueSanctionPacket;
packet_def!(
    SCRevenueSanctionPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCRevenueSanctionPacket
);
impl Marshal for SCRevenueSanctionPacket {
    fn write(&self, _s: &mut PacketStream) {}
}

/// `SCSpamMailReportedPacket` (`0xC4`, init `196`): пустое тело (`slot 2 = nullsub_1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCSpamMailReportedPacket;
packet_def!(
    SCSpamMailReportedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCSpamMailReportedPacket
);
impl Marshal for SCSpamMailReportedPacket {
    fn write(&self, _s: &mut PacketStream) {}
}

/// `SCTowerDefActiveInfoListPacket` (`0x127`, init `295`): пустое тело
/// (`slot 2 = nullsub_1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCTowerDefActiveInfoListPacket;
packet_def!(
    SCTowerDefActiveInfoListPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCTowerDefActiveInfoListPacket
);
impl Marshal for SCTowerDefActiveInfoListPacket {
    fn write(&self, _s: &mut PacketStream) {}
}

/// `SCFogExploredBitsPacket(allClearForDebug, type, flag)` (`sub_3C4C6B20`, `0x1ED`,
/// init `493`): `u8 allClearForDebug, u16 type, u32 flag`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCFogExploredBitsPacket {
    pub all_clear_for_debug: u8,
    pub type_: u16,
    pub flag: u32,
}
packet_def!(
    SCFogExploredBitsPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCFogExploredBitsPacket
);
impl Marshal for SCFogExploredBitsPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.all_clear_for_debug)
            .write_u16(self.type_)
            .write_u32(self.flag);
    }
}

/// `SCUccCharacterNameLoadedPacket(type, name)` (`sub_3C411180`, `0x18E`, init `398`):
/// `u32 type`, `string name` (max 128).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCUccCharacterNameLoadedPacket {
    pub type_: u32,
    pub name: String,
}
packet_def!(
    SCUccCharacterNameLoadedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCUccCharacterNameLoadedPacket
);
impl Marshal for SCUccCharacterNameLoadedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.type_).write_str(&self.name);
    }
}

/// `SCUccCheckecPacket(v0, v1, v2, v3, modified, type)` (`sub_3C4D21E0`, `0x009`,
/// init `9`): `sub_3C48D080` reads 5 × `u64` (`+144` at offsets 20, 36, 28, 44, `+112`
/// at 52), затем `u32 type` (`+120` at 60).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCUccCheckecPacket {
    pub v0: u64,
    pub v1: u64,
    pub v2: u64,
    pub v3: u64,
    pub modified: u64,
    pub type_: u32,
}
packet_def!(
    SCUccCheckecPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCUccCheckecPacket
);
impl Marshal for SCUccCheckecPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u64(self.v0)
            .write_u64(self.v1)
            .write_u64(self.v2)
            .write_u64(self.v3)
            .write_u64(self.modified)
            .write_u32(self.type_);
    }
}

/// `SCWorldAABBPacket(x, y, z, v, w, scale, aabbMin, aabbMax)` (`sub_3C4D63D0`, `0x24A`,
/// init `586`): `sub_3C48DA30` пишет `u64 x, u64 y, f32 z`; затем `u32[3] v`,
/// `f32 w`, `f32 scale`, `u32[3] aabbMin`, `u32[3] aabbMax`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SCWorldAABBPacket {
    pub x: u64,
    pub y: u64,
    pub z: f32,
    pub v: [u32; 3],
    pub w: f32,
    pub scale: f32,
    pub aabb_min: [u32; 3],
    pub aabb_max: [u32; 3],
}
packet_def!(
    SCWorldAABBPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCWorldAABBPacket
);
impl Marshal for SCWorldAABBPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u64(self.x).write_u64(self.y).write_f32(self.z);
        for value in self.v {
            s.write_u32(value);
        }
        s.write_f32(self.w).write_f32(self.scale);
        for value in self.aabb_min {
            s.write_u32(value);
        }
        for value in self.aabb_max {
            s.write_u32(value);
        }
    }
}

/// One `SCInstantGameMemberValuesPacket` row (`sub_3C4D5E70`): `u32 type, u8 slot,
/// u32 type2, u8 kind`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InstantGameMemberValue {
    pub type_: u32,
    pub slot: u8,
    pub type2: u32,
    pub kind: u8,
}

/// `SCInstantGameMemberValuesPacket(values)` (`sub_3C4D5E70`, `0x0A8`, init `168`):
/// `u32 count` (кламп 50), затем `count ×` [`InstantGameMemberValue`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCInstantGameMemberValuesPacket {
    pub values: Vec<InstantGameMemberValue>,
}
packet_def!(
    SCInstantGameMemberValuesPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCInstantGameMemberValuesPacket
);
impl Marshal for SCInstantGameMemberValuesPacket {
    fn write(&self, s: &mut PacketStream) {
        let count = self.values.len().min(50);
        s.write_u32(count as u32);
        for v in self.values.iter().take(50) {
            s.write_u32(v.type_)
                .write_u8(v.slot)
                .write_u32(v.type2)
                .write_u8(v.kind);
        }
    }
}

/// One `SCBattleFieldRecordUpdatedPacket` row (`sub_3C4C8380` → `sub_3C488A60`):
/// `u32 key` + `score, rating, win, lose, draw, play, kill, death, assist` (9 × `u32`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BattleFieldRecord {
    pub key: u32,
    pub score: u32,
    pub rating: u32,
    pub win: u32,
    pub lose: u32,
    pub draw: u32,
    pub play: u32,
    pub kill: u32,
    pub death: u32,
    pub assist: u32,
}

/// `SCBattleFieldRecordUpdatedPacket(records)` (`sub_3C4C6880` → `sub_3C4C8380`,
/// `0x207`, init `519`): `u32 count`, затем `count ×` [`BattleFieldRecord`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCBattleFieldRecordUpdatedPacket {
    pub records: Vec<BattleFieldRecord>,
}
packet_def!(
    SCBattleFieldRecordUpdatedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCBattleFieldRecordUpdatedPacket
);
impl Marshal for SCBattleFieldRecordUpdatedPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.records.len() as u32);
        for r in &self.records {
            s.write_u32(r.key)
                .write_u32(r.score)
                .write_u32(r.rating)
                .write_u32(r.win)
                .write_u32(r.lose)
                .write_u32(r.draw)
                .write_u32(r.play)
                .write_u32(r.kill)
                .write_u32(r.death)
                .write_u32(r.assist);
        }
    }
}

/// One `SCInstantGameEnterMessagesPacket` row (`sub_3C4C6E90`): `u32 type, u8 kind,
/// u32 count`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InstantGameEnterMessage {
    pub type_: u32,
    pub kind: u8,
    pub count: u32,
}

/// `SCInstantGameEnterMessagesPacket(isCharInit, consumedItemId, messages)`
/// (`sub_3C4C6E90`, `0x286`, init `646`): `u32 count` (кламп 50), `u8 isCharInit`,
/// `u64 consumedItemId`, затем `count ×` [`InstantGameEnterMessage`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCInstantGameEnterMessagesPacket {
    pub is_char_init: u8,
    pub consumed_item_id: u64,
    pub messages: Vec<InstantGameEnterMessage>,
}
packet_def!(
    SCInstantGameEnterMessagesPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCInstantGameEnterMessagesPacket
);
impl Marshal for SCInstantGameEnterMessagesPacket {
    fn write(&self, s: &mut PacketStream) {
        let count = self.messages.len().min(50);
        s.write_u32(count as u32)
            .write_u8(self.is_char_init)
            .write_u64(self.consumed_item_id);
        for m in self.messages.iter().take(50) {
            s.write_u32(m.type_).write_u8(m.kind).write_u32(m.count);
        }
    }
}

/// One `SCReportBadUserDataPacket` row (`sub_3C28E790`): `u8 reasonType`,
/// `string name` ≤128, `u64 time`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportBadUserEntry {
    pub report_reason_type: u8,
    pub name: String,
    pub time: u64,
}

/// `SCReportBadUserDataPacket(entries)` (`sub_3C4C7420` → `sub_3C28E790`, `0x1FF`,
/// init `511`): `u8 count` (кламп 150), затем `count ×` [`ReportBadUserEntry`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCReportBadUserDataPacket {
    pub entries: Vec<ReportBadUserEntry>,
}
packet_def!(
    SCReportBadUserDataPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCReportBadUserDataPacket
);
impl Marshal for SCReportBadUserDataPacket {
    fn write(&self, s: &mut PacketStream) {
        let count = self.entries.len().min(150);
        s.write_u8(count as u8);
        for e in self.entries.iter().take(150) {
            s.write_u8(e.report_reason_type)
                .write_str(&e.name)
                .write_u64(e.time);
        }
    }
}

/// `SCRankerAppearance(type, race, abilities, ...)` (`sub_3C4C72D0` → `sub_3C48E8D0`,
/// `0x276`, init `630`): `u32 type`, `u8 race`, `u8[3] ability`, `u32 health`, `u32 mana`,
/// `u8 lvl`, `u32 gearScore`, `u32 leadership`, `u32 pvpHonorPoint`, `u32 pvpKillCount`,
/// `string expeditionName` ≤128.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCRankerAppearance {
    pub type_: u32,
    pub race: u8,
    pub abilities: [u8; 3],
    pub health: u32,
    pub mana: u32,
    pub lvl: u8,
    pub gear_score: u32,
    pub leadership: u32,
    pub pvp_honor_point: u32,
    pub pvp_kill_count: u32,
    pub expedition_name: String,
}
packet_def!(
    SCRankerAppearance,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCRankerAppearance
);
impl Marshal for SCRankerAppearance {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.type_)
            .write_u8(self.race)
            .write_raw(&self.abilities)
            .write_u32(self.health)
            .write_u32(self.mana)
            .write_u8(self.lvl)
            .write_u32(self.gear_score)
            .write_u32(self.leadership)
            .write_u32(self.pvp_honor_point)
            .write_u32(self.pvp_kill_count)
            .write_str(&self.expedition_name);
    }
}

/// Одна строка `SCZoneFogMasksPacket` (`sub_3C4C0D00`): `u16 type, u32 flag`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ZoneFogMask {
    pub type_: u16,
    pub flag: u32,
}

/// `SCZoneFogMasksPacket(masks)` (`sub_3C4C0D00`, `0x1C3`, init `sub_3C4BBC70` → `451`):
/// `i32 count` (кламп 1024), затем `count ×` [`ZoneFogMask`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCZoneFogMasksPacket {
    pub masks: Vec<ZoneFogMask>,
}
packet_def!(
    SCZoneFogMasksPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCZoneFogMasksPacket
);
impl Marshal for SCZoneFogMasksPacket {
    fn write(&self, s: &mut PacketStream) {
        let count = self.masks.len().min(1024);
        s.write_i32(count as i32);
        for m in self.masks.iter().take(1024) {
            s.write_u16(m.type_).write_u32(m.flag);
        }
    }
}

/// `SCBuffStatePacket` (`0x04E`, init sets opcode `78`): пустое тело
/// (`slot 2 = nullsub_1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCBuffStatePacket;
packet_def!(
    SCBuffStatePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCBuffStatePacket
);
impl Marshal for SCBuffStatePacket {
    fn write(&self, _s: &mut PacketStream) {}
}

/// Shared writer for `SCInstantGameScorePacket` / `SCInstantGameShipStatusPacket`
/// (`sub_3C44F440`): `u64 zId`, `u8 mode`, `u16 packetSize = innerSize + 4`,
/// then a sized `packet` block (`u16 blockLen = innerSize + 4`, `blockLen` bytes whose
/// first `u16` is `innerSize`).
fn write_instant_game_wrapped(s: &mut PacketStream, z_id: u64, mode: u8, packet: &[u8]) {
    let inner_size = if packet.len() >= 2 {
        u16::from_le_bytes([packet[0], packet[1]])
    } else {
        0
    };
    let block_len = inner_size.wrapping_add(4);
    s.write_u64(z_id)
        .write_u8(mode)
        .write_u16(block_len)
        .write_u16(block_len);
    for i in 0..block_len as usize {
        s.write_u8(packet.get(i).copied().unwrap_or(0));
    }
}

/// `SCInstantGameScorePacket(zId, mode, packet)` (`sub_3C44F440`, `0x190`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCInstantGameScorePacket {
    pub z_id: u64,
    pub mode: u8,
    pub packet: Vec<u8>,
}
packet_def!(
    SCInstantGameScorePacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCInstantGameScorePacket
);
impl Marshal for SCInstantGameScorePacket {
    fn write(&self, s: &mut PacketStream) {
        write_instant_game_wrapped(s, self.z_id, self.mode, &self.packet);
    }
}

/// `SCInstantGameShipStatusPacket(zId, mode, packet)` (`sub_3C44F440`, `0x058`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCInstantGameShipStatusPacket {
    pub z_id: u64,
    pub mode: u8,
    pub packet: Vec<u8>,
}
packet_def!(
    SCInstantGameShipStatusPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCInstantGameShipStatusPacket
);
impl Marshal for SCInstantGameShipStatusPacket {
    fn write(&self, s: &mut PacketStream) {
        write_instant_game_wrapped(s, self.z_id, self.mode, &self.packet);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::packet::encode;

    fn body<P: Marshal>(p: &P) -> Vec<u8> {
        let mut s = PacketStream::new();
        p.write(&mut s);
        s.into_bytes()
    }

    #[test]
    fn simple_packets_match_csharp_layout() {
        assert_eq!(
            body(&SCAddActionPointPacket {
                action: 1,
                value: -2
            }),
            [1, 0, 0, 0, 0xfe, 0xff, 0xff, 0xff]
        );
        assert_eq!(
            body(&SCConflictZoneHonorPointSumPacket {
                zone_id: 0x102,
                sum: 5
            }),
            [2, 1, 5, 0, 0, 0]
        );
        assert_eq!(
            body(&SCHackGuardRetAddrsRequestPacket {
                send_addrs: true,
                sp_md5: false
            }),
            [1, 0]
        );
        assert!(body(&SCIdleKickPacket {}).is_empty());
        assert_eq!(
            body(&SCKnockBackUnitPacket {
                obj_id: 0x030201,
                x: 1.0,
                y: 0.0,
                z: -1.0
            }),
            [1, 2, 3, 0, 0, 0x80, 0x3f, 0, 0, 0, 0, 0, 0, 0x80, 0xbf]
        );
        assert_eq!(
            body(&SCMileageChangedPacket {
                obj_id: 7,
                mileage: 9
            }),
            [7, 0, 0, 9, 0, 0, 0]
        );
        assert_eq!(body(&SCMineAmountPacket { amount: 3 }), [3, 0, 0, 0]);
        assert_eq!(
            body(&SCPlayTimeNoticePacket { play_time: 60 }),
            [60, 0, 0, 0]
        );
        assert_eq!(
            body(&SCRankAlarmPacket {
                kind: 2,
                rank_alarm_kind: 4
            }),
            [2, 0, 0, 0, 4]
        );
        assert_eq!(body(&SCUnderWaterPacket { start: true }), [1]);
        assert_eq!(
            body(&SCUnitGmModeChangedPacket {
                unit_id: 5,
                mode: 1,
                value: 1
            }),
            [5, 0, 0, 1, 0, 0, 0, 1]
        );
        assert_eq!(
            body(&SCUnitOfflinePacket {
                obj_id: 5,
                is_offline: true
            }),
            [5, 0, 0, 1]
        );
        assert_eq!(
            body(&SCUnitPvPPointsChangedPacket {
                unit_id: 5,
                kind: 2,
                point: 10
            }),
            [5, 0, 0, 2, 10, 0, 0, 0]
        );
        assert_eq!(
            body(&SCUnknownPacket {
                slot_type: 2,
                slot: 3,
                slot_type2: 1,
                slot2: 4,
                error_message: -1
            }),
            [2, 3, 1, 4, 0xff, 0xff]
        );
        assert_eq!(
            body(&SCUnlockCurrencySlotPacket {
                slot_type: 2,
                slot: 9
            }),
            [2, 9]
        );
        assert_eq!(
            body(&SCWorldQueuePacket {
                world_id: 1,
                is_premium: false,
                my_turn: 3,
                normal_length: 4,
                premium_length: 5
            }),
            [1, 0, 3, 0, 4, 0, 5, 0]
        );
    }

    /// The 1.2 client's SC reader FUN_397ae880 reads `worldId`, `isPremium`, `myTurn`,
    /// `normalLength` and `premiumLength` in that order; `myTurn == 0` ends the queue wait
    /// (handler FUN_39406b80). The login server's AC 0x009 packet has the same body.
    #[test]
    fn world_queue_bytes_match_the_client_reader() {
        assert_eq!(
            body(&SCWorldQueuePacket {
                world_id: 7,
                is_premium: false,
                my_turn: 1,
                normal_length: 2,
                premium_length: 0
            }),
            [7, 0, 1, 0, 2, 0, 0, 0]
        );
        assert_eq!(
            body(&SCWorldQueuePacket {
                world_id: 3,
                is_premium: true,
                my_turn: 0,
                normal_length: 0,
                premium_length: 1
            }),
            [3, 1, 0, 0, 0, 0, 1, 0]
        );
    }

    #[test]
    fn string_packets_match_csharp_layout() {
        assert_eq!(
            body(&SCKickedPacket {
                reason: kicked_reason::KICK_BY_GM,
                msg: "ab".into()
            }),
            [1, 2, 0, b'a', b'b']
        );
        assert_eq!(
            body(&SCWorldMessagePacket {
                source: 1,
                message_type: 2,
                msg: "x".into()
            }),
            [1, 2, 1, 0, b'x']
        );
        assert_eq!(
            body(&SCCharBriefPacket {
                char_id: 3,
                name: "n".into(),
                race: 4
            }),
            [3, 0, 0, 0, 1, 0, b'n', 4]
        );
        let p = SCCharacterBoundPacket {
            unit_obj_id: 1,
            return_district: 2,
            resurrection_district: 3,
            return_district_changed: true,
            id: 4,
            name: "a".into(),
            zone_key: 5,
            pos: [0.0, 0.0, 1.0],
            z_rot: 0.0,
            is_favorite: true,
        };
        let mut want = vec![1, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 1, 4, 0, 0, 0, 1, 0, b'a'];
        want.extend([5, 0, 0, 0]);
        want.extend([0; 8]);
        want.extend(1.0f32.to_le_bytes());
        want.extend([0; 4]);
        want.push(1);
        assert_eq!(body(&p), want);
    }

    #[test]
    fn list_packets_match_csharp_layout() {
        let rel = vec![(-1i64, 2u8, 3u8)];
        let mut want = vec![1];
        want.extend((-1i64).to_le_bytes());
        want.extend([2, 3]);
        assert_eq!(
            body(&SCCvFCombatRelationshipPacket {
                relationships: rel.clone()
            }),
            want
        );
        assert_eq!(
            body(&SCFvFCombatRelationshipPacket { relationships: rel }),
            want
        );

        let f = FriendInfo {
            character_id: 1,
            name: "f".into(),
            ..Default::default()
        };
        let p = SCSearchListPacket {
            total: 9,
            friends: vec![f.clone()],
            success: true,
        };
        let mut want = vec![9, 0, 0, 0, 1, 0, 0, 0];
        want.extend(body(&f));
        want.push(1);
        assert_eq!(body(&p), want);
    }

    #[test]
    fn schedule_item_sent_packet_is_byte_exact() {
        let packet = SCScheduleItemSentPacket {
            item_template_id: 28,
            by_mail: true,
        };
        let want = [28u8, 0, 0, 0, 1];
        assert_eq!(body(&packet), want);
        assert_eq!(
            body(&SCScheduleItemSentPacket {
                item_template_id: 0x0102_0304,
                by_mail: false
            }),
            [4, 3, 2, 1, 0]
        );
        // Level 5 frame on 3.5 opcode 0x105.
        let mut frame = vec![0xdd, 0x05, 0x05, 0x01];
        frame.extend(want);
        assert_eq!(encode(&packet), frame);
    }

    #[test]
    fn schedule_item_update_packet_is_byte_exact() {
        // Empty list: the u8 count alone (the 1.2 C# wrote an i32 zero here; the client reads one
        // byte).
        assert_eq!(
            body(&SCScheduleItemUpdatePacket {
                schedule_items: vec![]
            }),
            [0]
        );

        // One row: count + <u32 type, u8 gave, i32 cumulated, i64 updated unix seconds> = 17
        // bytes, on opcode 0x1eb (verified against the real client as `<BIbiq`).
        let packet = SCScheduleItemUpdatePacket {
            schedule_items: vec![ScheduleItem {
                item_template_id: 28,
                gave: 0,
                acumulated: 0,
                updated: 1_385_528_340,
            }],
        };
        let mut want = vec![1u8];
        want.extend(28u32.to_le_bytes());
        want.extend([0, 0, 0, 0, 0]);
        want.extend(1_385_528_340i64.to_le_bytes());
        assert_eq!(body(&packet), want);
        assert_eq!(want.len(), 18);
        let mut frame = vec![0xdd, 0x05, 0x36, 0x01];
        frame.extend(&want);
        assert_eq!(encode(&packet), frame);

        // The historical cap: 40 rows serialize as the first 32 (1 + 32 * 17 bytes).
        let rows: Vec<ScheduleItem> = (1..=40)
            .map(|id| ScheduleItem {
                item_template_id: id,
                gave: 0,
                acumulated: 0,
                updated: 0,
            })
            .collect();
        let capped = body(&SCScheduleItemUpdatePacket {
            schedule_items: rows,
        });
        assert_eq!(capped.len(), 1 + MAX_ITEMS_IN_PACKET * 17);
        assert_eq!(capped[0], 32);
        let first = 1;
        assert_eq!(&capped[first..first + 4], 1u32.to_le_bytes());
        let last = 1 + 31 * 17;
        let mut last_row = Vec::new();
        last_row.extend(32u32.to_le_bytes());
        last_row.extend([0u8; 5]);
        last_row.extend(0i64.to_le_bytes());
        assert_eq!(&capped[last..last + last_row.len()], last_row.as_slice());
    }

    #[test]
    fn antibot_punish_is_size_and_sized_data() {
        let p = SCAntibotPunishPacket {
            size: 4,
            data: vec![1, 2, 3, 4],
        };
        assert_eq!(body(&p), vec![4, 0, 4, 0, 1, 2, 3, 4]);
        let p = SCAntibotPunishPacket {
            size: 8,
            data: vec![9],
        };
        assert_eq!(body(&p), vec![8, 0, 1, 0, 9]);
    }

    #[test]
    fn report_count_indun_event_account_attr_mould_and_housetrade_match_x2game() {
        assert_eq!(
            body(&SCCountTotalReportBadUser {
                total_count: 1,
                daily_count: 2,
                daily_max_count: 3,
            }),
            vec![1, 2, 3]
        );
        let mut want = vec![1];
        for v in [2u32, 3, 4, 5, 6] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(
            body(&SCIndunPortalSpawnPacket {
                show: 1,
                indun_zone_key: 2,
                portal_zone_key: 3,
                portal_pos_vec: [4, 5, 6],
            }),
            want
        );
        let row = IndunPortalRow {
            indun_zone_key: 1,
            portal_zone_key: 2,
            portal_pos_vec: [3, 4, 5],
        };
        let mut want = 1u32.to_le_bytes().to_vec();
        for v in [1u32, 2, 3, 4, 5] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(body(&SCIndunPortalsPacket { rows: vec![row] }), want);
        let capped = body(&SCIndunPortalsPacket {
            rows: vec![row; 129],
        });
        assert_eq!(&capped[..4], &128u32.to_le_bytes());
        assert_eq!(capped.len(), 4 + 128 * 20);
        let mut want = 1u32.to_le_bytes().to_vec();
        want.extend_from_slice(&2u64.to_le_bytes());
        assert_eq!(
            body(&SCEventInfoCountPacket {
                count: 1,
                loaded_time: 2,
            }),
            want
        );
        let mut want = vec![1];
        want.extend_from_slice(&2u32.to_le_bytes());
        want.push(3);
        want.extend_from_slice(&4u32.to_le_bytes());
        want.extend_from_slice(&5u64.to_le_bytes());
        want.extend_from_slice(&6u64.to_le_bytes());
        assert_eq!(
            body(&SCAccountAttributeUpdatedPacket {
                account_attribute: 1,
                extra_kind: 2,
                world_id: 3,
                count: 4,
                start_date: 5,
                end_date: 6,
            }),
            want
        );
        assert_eq!(
            body(&SCMouldTakenPacket { type_: 0x1122_3344 }),
            vec![0x44, 0x33, 0x22, 0x11]
        );
        let mut want = 1u32.to_le_bytes().to_vec();
        want.extend_from_slice(&[1, 2]);
        want.extend_from_slice(&[1, 0, 0, 0, 2, 0, 0, 0, 2, 0, b'H', b'i', 4, 0]);
        want.extend_from_slice(&5u32.to_le_bytes());
        want.extend_from_slice(&6u64.to_le_bytes());
        for v in [7u32, 8, 9, 10, 11] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(
            body(&SCHouseTradeListPacket {
                first: 1,
                final_: 2,
                rows: vec![HouseTradeListRow {
                    deco_limit: 1,
                    expanded_deco_limit: 2,
                    name: "Hi".into(),
                    test: 4,
                    type_: 5,
                    price: 6,
                    pos: [7, 8, 9],
                    zone_id: 10,
                    category: 11,
                }],
            }),
            want
        );
    }

    #[test]
    fn attendance_rewarded_gameguard_instant_time_and_stubs_match_x2game() {
        assert_eq!(
            body(&SCAccountAttendanceRewardedPacket {
                type_: 0x1122_3344,
                by_mail: 1,
            }),
            vec![0x44, 0x33, 0x22, 0x11, 1]
        );
        assert_eq!(
            body(&SCGameGuardRequestPacket {
                data: vec![1, 2, 3],
            }),
            vec![3, 0, 0, 0, 1, 2, 3]
        );
        let mut want = 1u32.to_le_bytes().to_vec();
        want.extend_from_slice(&2u64.to_le_bytes());
        assert_eq!(body(&SCInstantTimePacket { type_: 1, time: 2 }), want);
        assert_eq!(body(&SCEventEmptyPacket), Vec::<u8>::new());
        assert_eq!(body(&SCTenProtectStubCallPacket2), Vec::<u8>::new());
        assert_eq!(body(&SCTenProtectStubCallPacket3), Vec::<u8>::new());
        assert_eq!(body(&SCTenProtectStubCallPacket4), Vec::<u8>::new());
        assert_eq!(body(&SCTenProtectStubCallPacket5), Vec::<u8>::new());
    }

    #[test]
    fn tencent_gacha_log_and_expedition_del_packets_match_x2game() {
        assert_eq!(
            body(&SCTencentHealthCareMsgPacket {
                mode: 2,
                message: "Hi".into(),
            }),
            vec![2, 2, 0, b'H', b'i']
        );
        let mut want = vec![1, 2];
        want.extend_from_slice(&0x1122_3344_5566_7788u64.to_le_bytes());
        want.extend_from_slice(&9u32.to_le_bytes());
        assert_eq!(
            body(&SCScaleEnchantBroadcastPacket {
                result: 1,
                result_item_by_magic: 2,
                item_id: 0x1122_3344_5566_7788,
                type_: 9,
            }),
            want
        );
        assert_eq!(
            body(&SCGachaLootLogListPacket {
                rows: vec![GachaLootLog {
                    type_: 1,
                    kind: 2,
                    stack: 0x1122_3344,
                }],
            }),
            vec![1, 1, 0, 0, 0, 2, 0x44, 0x33, 0x22, 0x11]
        );
        assert_eq!(body(&SCDepartureServerGrantedPacket), Vec::<u8>::new());
        assert_eq!(body(&SCExpeditionRecruitmentDelPacket), Vec::<u8>::new());
        assert_eq!(
            body(&SCExpeditionApplicantDelPacket { type_: 0x1122_3344 }),
            vec![0x44, 0x33, 0x22, 0x11]
        );
    }

    #[test]
    fn sensitive_resident_and_protect_packets_match_x2game() {
        assert_eq!(
            body(&SCProtectSensitiveOperationResultPacket {
                protect_sensitive: 1,
                remain_time: 0x1122_3344,
            }),
            vec![1, 0x44, 0x33, 0x22, 0x11]
        );
        let mut want = 0x1234u16.to_le_bytes().to_vec();
        want.extend_from_slice(&2u32.to_le_bytes());
        for v in [3u32, 4, 5] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        want.extend_from_slice(&6u64.to_le_bytes());
        assert_eq!(
            body(&SCResidentBalanceInfoPacket {
                type1: 0x1234,
                type2: 2,
                member_count: 3,
                point: 4,
                zone_point: 5,
                charge: 6,
            }),
            want
        );
        assert_eq!(
            body(&SCResidentMapPacket {
                type_: 0x1234,
                option: 7,
            }),
            vec![0x34, 0x12, 7]
        );
        assert_eq!(
            body(&SCSensitiveOperationVerifyUrlPacket {
                seq_num: 2,
                url: "U".into(),
            }),
            vec![2, 0, 0, 0, 1, 0, b'U']
        );
        assert_eq!(
            body(&SCSensitiveOperationVerifySuccessPacket),
            Vec::<u8>::new()
        );
        assert_eq!(
            body(&SCInstantGameUnearnedWinPacket {
                remain_time: 0x1122_3344,
            }),
            vec![0x44, 0x33, 0x22, 0x11]
        );
        assert_eq!(
            body(&SCInstantGamePickShipCountPacket {
                pick_ship_count: 0x5566_7788,
            }),
            vec![0x88, 0x77, 0x66, 0x55]
        );
        let row = ResidentInfoEntry {
            type1: 0x1234,
            point: 2,
            charge: 3,
            type2: 4,
        };
        let mut want = 10i32.to_le_bytes().to_vec();
        want.extend_from_slice(&1i32.to_le_bytes());
        want.push(1);
        want.extend_from_slice(&0x1234u16.to_le_bytes());
        want.extend_from_slice(&2u32.to_le_bytes());
        want.extend_from_slice(&3u64.to_le_bytes());
        want.extend_from_slice(&4u32.to_le_bytes());
        assert_eq!(
            body(&SCResidentInfoListPacket {
                total: 10,
                final_: true,
                entries: vec![row],
            }),
            want
        );
        let capped = body(&SCResidentInfoListPacket {
            total: 0,
            final_: false,
            entries: vec![row; 101],
        });
        assert_eq!(&capped[4..8], &100i32.to_le_bytes());
        assert_eq!(capped.len(), 9 + 100 * 18);
    }

    #[test]
    fn quiz_auction_money_resident_and_fog_packets_match_x2game() {
        assert_eq!(body(&SCRequestQuizPacket), Vec::<u8>::new());
        let mut want = 0x1234u16.to_le_bytes().to_vec();
        want.extend_from_slice(&2u64.to_le_bytes());
        want.extend_from_slice(&3u64.to_le_bytes());
        assert_eq!(
            body(&SCAuctionMoneyPacket {
                type_: 0x1234,
                base_money: 2,
                auction_money: 3,
            }),
            want
        );
        assert_eq!(
            body(&SCResidentServicePointPacket {
                type1: 0x1234,
                type2: 2,
                point: 3,
            }),
            vec![0x34, 0x12, 2, 0, 0, 0, 3, 0, 0, 0]
        );
        let mask = ZoneFogMask {
            type_: 0x1234,
            flag: 2,
        };
        let mut want = 1i32.to_le_bytes().to_vec();
        want.extend_from_slice(&[0x34, 0x12, 2, 0, 0, 0]);
        assert_eq!(body(&SCZoneFogMasksPacket { masks: vec![mask] }), want);
        let capped = body(&SCZoneFogMasksPacket {
            masks: vec![mask; 1025],
        });
        assert_eq!(&capped[..4], &1024i32.to_le_bytes());
        assert_eq!(capped.len(), 4 + 1024 * 6);
    }

    #[test]
    fn new_day_specialty_slave_fog_and_empty_packets_match_x2game() {
        assert_eq!(
            body(&SCNewDayStartPacket {
                cur_time: 0x1122_3344_5566_7788,
            }),
            0x1122_3344_5566_7788u64.to_le_bytes()
        );
        assert_eq!(
            body(&SCSpecialtyEventMsgPacket { msg: "AB".into() }),
            vec![2, 0, b'A', b'B']
        );
        let mut want = vec![3, 2, 1];
        want.extend_from_slice(&0x1122_3344_5566_7788u64.to_le_bytes());
        want.extend_from_slice(&9u32.to_le_bytes());
        assert_eq!(
            body(&SCUpdatedSlaveSourceItemPacket {
                unit_id: 0x010203,
                item_id: 0x1122_3344_5566_7788,
                health: 9,
            }),
            want
        );
        assert_eq!(body(&SCRevenueSanctionPacket), Vec::<u8>::new());
        assert_eq!(body(&SCSpamMailReportedPacket), Vec::<u8>::new());
        assert_eq!(body(&SCTowerDefActiveInfoListPacket), Vec::<u8>::new());
        assert_eq!(
            body(&SCFogExploredBitsPacket {
                all_clear_for_debug: 1,
                type_: 0x1234,
                flag: 0x1122_3344,
            }),
            vec![1, 0x34, 0x12, 0x44, 0x33, 0x22, 0x11]
        );
    }

    #[test]
    fn ucc_aabb_and_instant_game_member_values_match_x2game() {
        assert_eq!(
            body(&SCUccCharacterNameLoadedPacket {
                type_: 0x1122_3344,
                name: "N".into(),
            }),
            vec![0x44, 0x33, 0x22, 0x11, 1, 0, b'N']
        );
        let mut want = Vec::new();
        for v in [1u64, 2, 3, 4, 5] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        want.extend_from_slice(&6u32.to_le_bytes());
        assert_eq!(
            body(&SCUccCheckecPacket {
                v0: 1,
                v1: 2,
                v2: 3,
                v3: 4,
                modified: 5,
                type_: 6,
            }),
            want
        );
        let aabb = SCWorldAABBPacket {
            x: 1,
            y: 2,
            z: 3.5,
            v: [4, 5, 6],
            w: 7.5,
            scale: 8.5,
            aabb_min: [9, 10, 11],
            aabb_max: [12, 13, 14],
        };
        let mut want = Vec::new();
        want.extend_from_slice(&1u64.to_le_bytes());
        want.extend_from_slice(&2u64.to_le_bytes());
        want.extend_from_slice(&3.5f32.to_le_bytes());
        for v in [4u32, 5, 6] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        want.extend_from_slice(&7.5f32.to_le_bytes());
        want.extend_from_slice(&8.5f32.to_le_bytes());
        for v in [9u32, 10, 11, 12, 13, 14] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(body(&aabb), want);
        let row = InstantGameMemberValue {
            type_: 1,
            slot: 2,
            type2: 3,
            kind: 4,
        };
        let mut want = 1u32.to_le_bytes().to_vec();
        want.extend_from_slice(&[1, 0, 0, 0, 2, 3, 0, 0, 0, 4]);
        assert_eq!(
            body(&SCInstantGameMemberValuesPacket { values: vec![row] }),
            want
        );
        let capped = body(&SCInstantGameMemberValuesPacket {
            values: vec![row; 51],
        });
        assert_eq!(&capped[..4], &50u32.to_le_bytes());
        assert_eq!(capped.len(), 4 + 50 * 10);
    }

    #[test]
    fn battlefield_enter_report_ranker_and_ics_packets_match_x2game() {
        let record = BattleFieldRecord {
            key: 1,
            score: 2,
            rating: 3,
            win: 4,
            lose: 5,
            draw: 6,
            play: 7,
            kill: 8,
            death: 9,
            assist: 10,
        };
        let mut want = 1u32.to_le_bytes().to_vec();
        for v in [1u32, 2, 3, 4, 5, 6, 7, 8, 9, 10] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(
            body(&SCBattleFieldRecordUpdatedPacket {
                records: vec![record],
            }),
            want
        );

        let mut want = 1u32.to_le_bytes().to_vec();
        want.push(1);
        want.extend_from_slice(&2u64.to_le_bytes());
        want.extend_from_slice(&3u32.to_le_bytes());
        want.push(4);
        want.extend_from_slice(&5u32.to_le_bytes());
        assert_eq!(
            body(&SCInstantGameEnterMessagesPacket {
                is_char_init: 1,
                consumed_item_id: 2,
                messages: vec![InstantGameEnterMessage {
                    type_: 3,
                    kind: 4,
                    count: 5,
                }],
            }),
            want
        );

        let mut want = vec![1, 1];
        want.extend_from_slice(&[1, 0, b'A']);
        want.extend_from_slice(&2u64.to_le_bytes());
        assert_eq!(
            body(&SCReportBadUserDataPacket {
                entries: vec![ReportBadUserEntry {
                    report_reason_type: 1,
                    name: "A".into(),
                    time: 2,
                }],
            }),
            want
        );

        let mut want = 1u32.to_le_bytes().to_vec();
        want.push(2);
        want.extend_from_slice(&[3, 4, 5]);
        for v in [6u32, 7] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        want.push(8);
        for v in [9u32, 10, 11, 12] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        want.extend_from_slice(&[1, 0, b'E']);
        assert_eq!(
            body(&SCRankerAppearance {
                type_: 1,
                race: 2,
                abilities: [3, 4, 5],
                health: 6,
                mana: 7,
                lvl: 8,
                gear_score: 9,
                leadership: 10,
                pvp_honor_point: 11,
                pvp_kill_count: 12,
                expedition_name: "E".into(),
            }),
            want
        );
    }

    #[test]
    fn buff_state_packet_is_empty() {
        assert_eq!(body(&SCBuffStatePacket), Vec::<u8>::new());
        assert_eq!(encode(&SCBuffStatePacket)[2..4], 0x04Eu16.to_le_bytes());
    }

    #[test]
    fn instant_game_wrapped_packets_match_x2game() {
        let packet = vec![0x02, 0x00, 0xAA, 0xBB, 0xCC, 0xDD];
        let mut want = 0x0102_0304_0506_0708u64.to_le_bytes().to_vec();
        want.push(9);
        want.extend_from_slice(&6u16.to_le_bytes());
        want.extend_from_slice(&6u16.to_le_bytes());
        want.extend_from_slice(&packet);
        assert_eq!(
            body(&SCInstantGameScorePacket {
                z_id: 0x0102_0304_0506_0708,
                mode: 9,
                packet: packet.clone(),
            }),
            want
        );
        assert_eq!(
            body(&SCInstantGameShipStatusPacket {
                z_id: 0x0102_0304_0506_0708,
                mode: 9,
                packet,
            }),
            want
        );
    }

    #[test]
    fn raw_packet_uses_its_own_opcode() {
        let p = SCRawPacket {
            opcode: 0x123,
            payload: vec![9, 8],
        };
        assert_eq!(encode(&p), [0xdd, 1, 0, 0, 0x23, 0x01, 9, 8]);
    }
}
