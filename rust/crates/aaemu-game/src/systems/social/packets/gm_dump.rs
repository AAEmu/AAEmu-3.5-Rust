//! 3.5 GM dump packets with simple helper layouts, verified against `x2game` vtable
//! slot 2 (`sub_3C417970`/`sub_3C4884D0`, `sub_3C4C6D60`/`sub_3C4891C0`,
//! `sub_3C417DA0`/`sub_3C48A350`).

use crate::models::item::Item;
use crate::systems::economy::item_notify_packets::ItemDetail;

use aaemu_commons::PacketStream;

use super::sc_packet;

/// One `SCGmDumpAchievementPacket` entry (`sub_3C4884D0`): `u32 type, u64 completes`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GmAchievementEntry {
    pub type_: u32,
    pub completes: u64,
}

sc_packet!(
    /// `SCGmDumpAchievementPacket(name, achievements)` (`sub_3C417970` → `sub_3C4884D0`:
    /// `string name, i32 count≤50`, then per entry `u32 type, u64 completes`).
    SCGmDumpAchievementPacket {
        name: String,
        achievements: Vec<GmAchievementEntry>,
    } |self, s| {
        let count = self.achievements.len().min(50);
        s.write_str(&self.name).write_i32(count as i32);
        for a in self.achievements.iter().take(50) {
            s.write_u32(a.type_).write_u64(a.completes);
        }
    }
);

/// One `SCGmDumpAppellationPacket` entry (`sub_3C4BF0E0`): `u32 type, u8 selected`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GmAppellationEntry {
    pub type_: u32,
    pub selected: u8,
}

sc_packet!(
    /// `SCGmDumpAppellationPacket(name, entries)` (`sub_3C4C0610` → `sub_3C4BF0E0`:
    /// `string name, i32 count≤512`, then per entry `u32 type, u8 selected`).
    SCGmDumpAppellationPacket { name: String, entries: Vec<GmAppellationEntry> } |self, s| {
        let count = self.entries.len().min(512);
        s.write_str(&self.name).write_i32(count as i32);
        for e in self.entries.iter().take(512) {
            s.write_u32(e.type_).write_u8(e.selected);
        }
    }
);

/// One of the 11 fixed `SCGmDumpDailyResetPacket` entries (`sub_3C4891C0`:
/// `i32 value, u64 latest`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GmDailyResetEntry {
    pub value: i32,
    pub latest: u64,
}

sc_packet!(
    /// `SCGmDumpDailyResetPacket(name, entries[11])` (`sub_3C4C6D60`:
    /// `string name`, then 11 × `i32 value, u64 latest`).
    SCGmDumpDailyResetPacket { name: String, entries: [GmDailyResetEntry; 11] } |self, s| {
        s.write_str(&self.name);
        for e in &self.entries {
            s.write_i32(e.value).write_u64(e.latest);
        }
    }
);

sc_packet!(
    /// `SCGmDumpMailPacket(name, mail)` (`sub_3C4184A0` → `sub_3C48ACB0`: `string name`,
    /// then `u64 type, u8 type, u8 status, u32 type, u64 openDate, u32 type, u32 type,
    /// u64 extra, 3×i32 moneyAmount, string title, string text, u8 attachments,
    /// bool returned, 10×u64 itemId, 10×Item`).
    SCGmDumpMailPacket {
        name: String,
        type1: u64,
        type2: u8,
        status: u8,
        type3: u32,
        open_date: u64,
        type4: u32,
        type5: u32,
        extra: u64,
        money_amounts: [i32; 3],
        title: String,
        text: String,
        attachments: u8,
        returned: bool,
        item_ids: [u64; 10],
        items: [Item; 10],
    } |self, s| {
        s.write_str(&self.name)
            .write_u64(self.type1)
            .write_u8(self.type2)
            .write_u8(self.status)
            .write_u32(self.type3)
            .write_u64(self.open_date)
            .write_u32(self.type4)
            .write_u32(self.type5)
            .write_u64(self.extra);
        for amount in self.money_amounts {
            s.write_i32(amount);
        }
        s.write_str(&self.title)
            .write_str(&self.text)
            .write_u8(self.attachments)
            .write_bool(self.returned);
        for id in self.item_ids {
            s.write_u64(id);
        }
        for item in &self.items {
            item.write(s);
        }
    }
);

/// One `SCGmDumpBuyCodePacket` entry (`sub_3C4BF020`): `u8 type, u64 itemId,
/// u64 buyCode, u8 status, u64 registered, u64 updated`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GmBuyCodeEntry {
    pub type_: u8,
    pub item_id: u64,
    pub buy_code: u64,
    pub status: u8,
    pub registered: u64,
    pub updated: u64,
}

sc_packet!(
    /// `SCGmDumpBuyCodePacket(name, entries)` (`sub_3C4C06B0` → `sub_3C4BF190` →
    /// `sub_3C4BF020`: `string name, i32 count≤128`, then entries).
    SCGmDumpBuyCodePacket { name: String, entries: Vec<GmBuyCodeEntry> } |self, s| {
        let count = self.entries.len().min(128);
        s.write_str(&self.name).write_i32(count as i32);
        for e in self.entries.iter().take(128) {
            s.write_u8(e.type_)
                .write_u64(e.item_id)
                .write_u64(e.buy_code)
                .write_u8(e.status)
                .write_u64(e.registered)
                .write_u64(e.updated);
        }
    }
);

/// One `SCGmDumpRecordPacket` entry (`sub_3C89BF20`): `u32 type, i32 value`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GmRecordEntry {
    pub type_: u32,
    pub value: i32,
}

sc_packet!(
    /// `SCGmDumpRecordPacket(name, entries)` (`sub_3C4C0890` → `sub_3C89BF20`:
    /// `string name, i32 count≤50`, then per entry `u32 type, i32 value`).
    SCGmDumpRecordPacket { name: String, entries: Vec<GmRecordEntry> } |self, s| {
        let count = self.entries.len().min(50);
        s.write_str(&self.name).write_i32(count as i32);
        for e in self.entries.iter().take(50) {
            s.write_u32(e.type_).write_i32(e.value);
        }
    }
);

/// One `SCGmDumpNpcPacket` entry (`sub_3C44F2C0`): `u16 idx, u64 body`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GmDumpNpcEntry {
    pub idx: u16,
    pub body: u64,
}

sc_packet!(
    /// `SCGmDumpNpcPacket(unitId, charName, entries)` (`sub_3C44F2C0`, `0x2B6`):
    /// `BC unitId` (`sub_3C41E750`), `string charName` (max 128), `i32 count` (max 200),
    /// then per entry `u16 idx, u64 body`.
    SCGmDumpNpcPacket {
        unit_id: u32,
        char_name: String,
        entries: Vec<GmDumpNpcEntry>,
    } |self, s| {
        let count = self.entries.len().min(200);
        s.write_bc(self.unit_id)
            .write_str(&self.char_name)
            .write_i32(count as i32);
        for e in self.entries.iter().take(200) {
            s.write_u16(e.idx).write_u64(e.body);
        }
    }
);

/// One `SCGmDumpReturnDistrictPacket` entry (`sub_3C41D2E0`):
/// `i32 id, u32 type, bool isFavorite`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GmDumpReturnDistrictEntry {
    pub id: i32,
    pub type_: u32,
    pub is_favorite: bool,
}

sc_packet!(
    /// `SCGmDumpReturnDistrictPacket(name, districts)` (`sub_3C41D2E0`: `string name,
    /// i32 count≤160`, then per entry `i32 id, u32 type, bool isFavorite`).
    SCGmDumpReturnDistrictPacket { name: String, districts: Vec<GmDumpReturnDistrictEntry> }
    |self, s| {
        let count = self.districts.len().min(160);
        s.write_str(&self.name).write_i32(count as i32);
        for d in self.districts.iter().take(160) {
            s.write_i32(d.id)
                .write_u32(d.type_)
                .write_bool(d.is_favorite);
        }
    }
);

sc_packet!(
    /// `SCGmDumpGamePointPacket(name, points[14])` (`sub_3C417DA0` → `sub_3C48A350`:
    /// `string name`, then 14 × `u32`).
    SCGmDumpGamePointPacket { name: String, points: [u32; 14] } |self, s| {
        s.write_str(&self.name);
        for &p in &self.points {
            s.write_u32(p);
        }
    }
);

sc_packet!(
    /// `SCGmDumpCharPacket(ranges[5], types[3])` (`sub_3C417A10`: 5 × `i32` via
    /// `vtable +120`, then 3 × `u8` via `vtable +136`).
    SCGmDumpCharPacket { ranges: [i32; 5], types: [u8; 3] } |self, s| {
        for v in self.ranges {
            s.write_i32(v);
        }
        for v in self.types {
            s.write_u8(v);
        }
    }
);

sc_packet!(
    /// `SCGmDumpPStatPacket(name, pstats[6])` (`sub_3C4185E0`: `string name`, then
    /// 6 × `i32` via `vtable +152`).
    SCGmDumpPStatPacket { name: String, pstats: [i32; 6] } |self, s| {
        s.write_str(&self.name);
        for v in self.pstats {
            s.write_i32(v);
        }
    }
);

/// One `SCGmDumpCompletedQuestsPacket` entry (`sub_3C4ED590`): the five `flags`
/// are bit-packed in chunks of up to four values via `sub_3C4EDD70`/
/// `sub_3C4EE0C0` (a header byte with two size bits per value, then little-endian
/// `1..=4`-byte payloads).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GmCompletedQuestEntry {
    pub type1: u64,
    pub type2: i32,
    pub status: u8,
    pub flags: [u32; 5],
    pub is_checkset: bool,
    pub bc_a: u32,
    pub type3: u32,
    pub bc_b: u32,
    pub bc_c: u32,
    pub left_time: i32,
    pub type4: u32,
    pub doodad_id: u64,
    pub accept_time: u64,
    pub type5: u8,
    pub acceptor_type: u32,
}

fn write_packed_u32_chunks(s: &mut PacketStream, values: &[u32]) {
    for chunk in values.chunks(4) {
        let mut header = 0u8;
        for (i, &v) in chunk.iter().enumerate() {
            let code = if v < 0x100 {
                0u8
            } else if v < 0x1_0000 {
                1
            } else if v < 0x100_0000 {
                2
            } else {
                3
            };
            header |= code << (2 * i);
        }
        s.write_u8(header);
        for &v in chunk {
            let bytes = if v < 0x100 {
                1
            } else if v < 0x1_0000 {
                2
            } else if v < 0x100_0000 {
                3
            } else {
                4
            };
            for b in 0..bytes {
                s.write_u8((v >> (8 * b)) as u8);
            }
        }
    }
}

sc_packet!(
    /// `SCGmDumpCompletedQuestsPacket(unitId, charName, completedQuests)`
    /// (`sub_3C44F160`: `BC unitId, string charName, i32 count≤20`, then
    /// `sub_3C4ED590` entries).
    SCGmDumpCompletedQuestsPacket {
        unit_id: u32,
        char_name: String,
        completed_quests: Vec<GmCompletedQuestEntry>,
    } |self, s| {
        let count = self.completed_quests.len().min(20);
        s.write_bc(self.unit_id)
            .write_str(&self.char_name)
            .write_i32(count as i32);
        for q in self.completed_quests.iter().take(20) {
            s.write_u64(q.type1)
                .write_i32(q.type2)
                .write_u8(q.status);
            write_packed_u32_chunks(s, &q.flags);
            s.write_bool(q.is_checkset)
                .write_bc(q.bc_a)
                .write_u32(q.type3)
                .write_bc(q.bc_b)
                .write_bc(q.bc_c)
                .write_i32(q.left_time)
                .write_u32(q.type4)
                .write_u64(q.doodad_id)
                .write_u64(q.accept_time)
                .write_u8(q.type5)
                .write_u32(q.acceptor_type);
        }
    }
);

/// Detail payload of a quest slot (`sub_3C4EDE50`): one `u8 detailType`, followed
/// by a type-specific body. Kind 1 is the large packed item-detail record from
/// `sub_3C4EE140`; kinds 2..=12 are opaque fixed blobs (29, 20, 9, 24, 16, 16,
/// 8, 4, 12, 24 and 11 bytes respectively in `sub_3C4EDE50`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum GmQuestDetail {
    #[default]
    None,
    Item {
        field1: u32,
        durability: u8,
        charge_count: u16,
        field2: u32,
        charge_time: u64,
        field3: u32,
        values9: [u32; 9],
        scaled_a: u16,
        scaled_b: u16,
        field4: u32,
        values5: [u32; 5],
    },
    Fixed {
        kind: u8,
        data: Vec<u8>,
    },
}

/// One of the 29 quest slots from `sub_3C48A8E0` (also embedded at the end of
/// `SCGmDumpQuestsPacket`, `SCGmDumpMatePacket` and `SCGmDumpSlavePacket`).
/// `type_ == 0` is the default slot value and is omitted from `validFlags`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GmQuestEntry {
    pub type_: i32,
    pub id: u64,
    pub byte12: u8,
    pub byte13: u8,
    pub stack_size: i32,
    pub detail: GmQuestDetail,
    pub creation_time: u64,
    pub lifespan_minutes: i32,
    pub field_type: i32,
    pub world_id: u8,
    pub unsecured_at: u64,
    pub unpack_at: u64,
    pub charge_use_skill: u64,
}

fn write_quest_entry(s: &mut PacketStream, q: &GmQuestEntry) {
    s.write_i32(q.type_);
    if q.type_ == 0 {
        return;
    }
    s.write_u64(q.id)
        .write_u8(q.byte12)
        .write_u8(q.byte13)
        .write_i32(q.stack_size);
    match &q.detail {
        GmQuestDetail::None => {
            s.write_u8(0);
        }
        GmQuestDetail::Item {
            field1,
            durability,
            charge_count,
            field2,
            charge_time,
            field3,
            values9,
            scaled_a,
            scaled_b,
            field4,
            values5,
        } => {
            s.write_u8(1)
                .write_u8(*durability)
                .write_u16(*charge_count)
                .write_u64(*charge_time)
                .write_u16(*scaled_a)
                .write_u16(*scaled_b);
            write_packed_u32_chunks(s, &[*field1, *field2, *field3, *field4]);
            let mut values14 = [0u32; 14];
            values14[..9].copy_from_slice(values9);
            values14[9..].copy_from_slice(values5);
            write_packed_u32_chunks(s, &values14);
        }
        GmQuestDetail::Fixed { kind, data } => {
            s.write_u8(*kind).write_raw(data);
        }
    }
    s.write_u64(q.creation_time)
        .write_i32(q.lifespan_minutes)
        .write_i32(q.field_type)
        .write_u8(q.world_id)
        .write_u64(q.unsecured_at)
        .write_u64(q.unpack_at)
        .write_u64(q.charge_use_skill);
}

fn quest_valid_mask(entries: &[GmQuestEntry; 29]) -> i32 {
    let mut mask = 0u32;
    for (i, q) in entries.iter().enumerate() {
        if q.type_ != 0 {
            mask |= 1 << i;
        }
    }
    mask as i32
}

/// `sub_3C4E04D0(..., mode)` for modes 0 (Quests) and 5 (Mate): slots 19..=25
/// only carry their `i32 type`; all other set slots carry a full record.
fn write_quest_slots(s: &mut PacketStream, entries: &[GmQuestEntry; 29]) {
    s.write_i32(quest_valid_mask(entries));
    for (i, q) in entries.iter().enumerate() {
        if q.type_ == 0 {
            continue;
        }
        if (19..=25).contains(&i) {
            s.write_i32(q.type_);
        } else {
            write_quest_entry(s, q);
        }
    }
}

sc_packet!(
    /// `SCGmDumpQuestsPacket(unitId, charName, quests[29], flags)`
    /// (`sub_3C41E160`: `BC unitId, string charName`, then `sub_3C4E04D0`
    /// mode 0: `i32 validFlags`, records for set bits, trailing `i32 flags`).
    SCGmDumpQuestsPacket {
        unit_id: u32,
        char_name: String,
        quests: [GmQuestEntry; 29],
        flags: i32,
    } |self, s| {
        s.write_bc(self.unit_id).write_str(&self.char_name);
        write_quest_slots(s, &self.quests);
        s.write_i32(self.flags);
    }
);

sc_packet!(
    /// `SCGmDumpMatePacket` (`sub_3C418540` -> `sub_3C4ECA80` ->
    /// `sub_3C89D5A0`): `i32 type, string name, i32 type/exp/mileage, u8 userState,
    /// u64 itemId, f64 x, f64 y, f32 z, f32 rot, i32 hp/mp, u64 deadTime,
    /// i32 types[10]`, then `sub_3C4E04D0` mode 5 (no trailing flags).
    SCGmDumpMatePacket {
        type_: i32,
        name: String,
        type2: i32,
        exp: i32,
        mileage: i32,
        user_state: u8,
        item_id: u64,
        x: f64,
        y: f64,
        z: f32,
        rot: f32,
        hp: i32,
        mp: i32,
        dead_time: u64,
        types: [i32; 10],
        quests: [GmQuestEntry; 29],
    } |self, s| {
        s.write_i32(self.type_)
            .write_str(&self.name)
            .write_i32(self.type2)
            .write_i32(self.exp)
            .write_i32(self.mileage)
            .write_u8(self.user_state)
            .write_u64(self.item_id)
            .write_f64(self.x)
            .write_f64(self.y)
            .write_f32(self.z)
            .write_f32(self.rot)
            .write_i32(self.hp)
            .write_i32(self.mp)
            .write_u64(self.dead_time);
        for t in self.types {
            s.write_i32(t);
        }
        write_quest_slots(s, &self.quests);
    }
);

sc_packet!(
    /// `SCGmDumpSlavePacket` (`sub_3C4186A0` -> `sub_3C89D7D0`): `i32 dbId,
    /// string name, i32 type[3], u64 itemId, u8 byte1, u8 byte2, f64 x, f64 y,
    /// f32 z, f32 rot, i32 hp, u64 deadTime, bool hideSpawnEffect, u64 field168`,
    /// then the 29-slot validFlags mask and full quest records for set bits.
    SCGmDumpSlavePacket {
        dbid: i32,
        name: String,
        type1: i32,
        type2: i32,
        type3: i32,
        item_id: u64,
        byte1: u8,
        byte2: u8,
        x: f64,
        y: f64,
        z: f32,
        rot: f32,
        hp: i32,
        dead_time: u64,
        hide_spawn_effect: bool,
        field168: u64,
        quests: [GmQuestEntry; 29],
    } |self, s| {
        s.write_i32(self.dbid)
            .write_str(&self.name)
            .write_i32(self.type1)
            .write_i32(self.type2)
            .write_i32(self.type3)
            .write_u64(self.item_id)
            .write_u8(self.byte1)
            .write_u8(self.byte2)
            .write_f64(self.x)
            .write_f64(self.y)
            .write_f32(self.z)
            .write_f32(self.rot)
            .write_i32(self.hp)
            .write_u64(self.dead_time)
            .write_bool(self.hide_spawn_effect)
            .write_u64(self.field168);
        s.write_i32(quest_valid_mask(&self.quests));
        for q in &self.quests {
            if q.type_ != 0 {
                write_quest_entry(s, q);
            }
        }
    }
);

/// Body/movement customization record of the `ext != 2` branch in `sub_3C48E020`
/// (`sub_3C48EAA0`): `i32 type, f32 weight, f32 scale, f32 rotate, u16 moveX, u16 moveY`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GmCharCustomPart {
    pub type_: i32,
    pub weight: f32,
    pub scale: f32,
    pub rotate: f32,
    pub move_x: u16,
    pub move_y: u16,
}

/// `SCGmDumpCharCustomPacket` appearance customization block (`sub_3C48E020`).
/// The wire layout depends on the leading `u8 ext`:
/// - `ext == 0`: only `ext`;
/// - `ext != 0`: two `i32` ids, default hair color, two-tone hair flag, two `f32` weights;
/// - `ext != 1`: three more `i32` ids and one `f32` weight;
/// - `ext != 2`: [`GmCharCustomPart`], packed `u32[6]` (chunks 4+2), packed `u32[3]`,
///   six `f32` weights, one `f32`, five `i32` makeup ids and a `string modifiers`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GmCharCustomExt {
    pub ext: u8,
    pub type1: i32,
    pub type2: i32,
    pub default_hair_color: i32,
    pub two_tone_hair: i32,
    pub two_tone_first_weight: f32,
    pub two_tone_second_weight: f32,
    pub type3: i32,
    pub type4: i32,
    pub type5: i32,
    pub weight: f32,
    pub part: GmCharCustomPart,
    pub packed_a: [u32; 6],
    pub packed_b: [u32; 3],
    pub weights: [f32; 6],
    pub extra_weight: f32,
    pub lip: i32,
    pub left_pupil: i32,
    pub right_pupil: i32,
    pub eyebrow: i32,
    pub deco: i32,
    pub modifiers: String,
}

impl GmCharCustomExt {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.ext);
        if self.ext == 0 {
            return;
        }
        s.write_i32(self.type1)
            .write_i32(self.type2)
            .write_i32(self.default_hair_color)
            .write_i32(self.two_tone_hair)
            .write_f32(self.two_tone_first_weight)
            .write_f32(self.two_tone_second_weight);
        if self.ext == 1 {
            return;
        }
        s.write_i32(self.type3)
            .write_i32(self.type4)
            .write_i32(self.type5)
            .write_f32(self.weight);
        if self.ext == 2 {
            return;
        }
        s.write_i32(self.part.type_)
            .write_f32(self.part.weight)
            .write_f32(self.part.scale)
            .write_f32(self.part.rotate)
            .write_u16(self.part.move_x)
            .write_u16(self.part.move_y);
        write_packed_u32_chunks(s, &self.packed_a);
        write_packed_u32_chunks(s, &self.packed_b);
        for w in self.weights {
            s.write_f32(w);
        }
        s.write_f32(self.extra_weight)
            .write_i32(self.lip)
            .write_i32(self.left_pupil)
            .write_i32(self.right_pupil)
            .write_i32(self.eyebrow)
            .write_i32(self.deco)
            .write_str(&self.modifiers);
    }
}

sc_packet!(
    /// `SCGmDumpCharCustomPacket` (`sub_3C40E020` → `sub_3C4DFE10`):
    /// `i32 type`, `string name` (max 128),
    /// `u8 race, u8 gender, u8 level, i32 heirExp, i32 health, i32 mana, i32 zid,
    /// i32 type2, string factionName` (max 128), `i32 type3, i32 family`,
    /// `sub_3C4E04D0` mode 0 quest slots (including trailing `i32 flags`),
    /// `u8 abilities[3]`, `f64 x, f64 y, f32 z`, [`GmCharCustomExt`], then
    /// `u16 laborPower, i64 lastLaborPower, u16 localLaborPower, u16 deadCount,
    /// i64 deadTime, i32 rezWaitDuration, i64 rezTime, i32 rezPenaltyDuration,
    /// i64 lastWorldLeave, i64 moneyAmount, i64 moneyAmount2, u16 crimePoint,
    /// i32 crimeRecord, u16 crimeScore, i64 deleteRequested, i64 transferRequested,
    /// i64 deleteDelay, i32 consumedLp, i64 bmPoint, i64 moneyAmount3,
    /// i64 moneyAmount4, u8 autoUseAaPoint, i32 prevPoint, i32 point, i32 gift,
    /// i64 updated, u8 forceNameChange, i32 highAbilityRsc`.
    SCGmDumpCharCustomPacket {
        type_: i32,
        name: String,
        char_race: u8,
        char_gender: u8,
        level: u8,
        heir_exp: i32,
        health: i32,
        mana: i32,
        zid: i32,
        type2: i32,
        faction_name: String,
        type3: i32,
        family: i32,
        quests: [GmQuestEntry; 29],
        flags: i32,
        abilities: [u8; 3],
        x: f64,
        y: f64,
        z: f32,
        ext: GmCharCustomExt,
        labor_power: u16,
        last_labor_power: i64,
        local_labor_power: u16,
        dead_count: u16,
        dead_time: i64,
        rez_wait_duration: i32,
        rez_time: i64,
        rez_penalty_duration: i32,
        last_world_leave: i64,
        money_amount: i64,
        money_amount2: i64,
        crime_point: u16,
        crime_record: i32,
        crime_score: u16,
        delete_requested: i64,
        transfer_requested: i64,
        delete_delay: i64,
        consumed_lp: i32,
        bm_point: i64,
        money_amount3: i64,
        money_amount4: i64,
        auto_use_aa_point: u8,
        prev_point: i32,
        point: i32,
        gift: i32,
        updated: i64,
        force_name_change: u8,
        high_ability_rsc: i32,
    } |self, s| {
        s.write_i32(self.type_)
            .write_str(&self.name)
            .write_u8(self.char_race)
            .write_u8(self.char_gender)
            .write_u8(self.level)
            .write_i32(self.heir_exp)
            .write_i32(self.health)
            .write_i32(self.mana)
            .write_i32(self.zid)
            .write_i32(self.type2)
            .write_str(&self.faction_name)
            .write_i32(self.type3)
            .write_i32(self.family);
        write_quest_slots(s, &self.quests);
        s.write_i32(self.flags);
        for a in self.abilities {
            s.write_u8(a);
        }
        s.write_f64(self.x)
            .write_f64(self.y)
            .write_f32(self.z);
        self.ext.write(s);
        s.write_u16(self.labor_power)
            .write_i64(self.last_labor_power)
            .write_u16(self.local_labor_power)
            .write_u16(self.dead_count)
            .write_i64(self.dead_time)
            .write_i32(self.rez_wait_duration)
            .write_i64(self.rez_time)
            .write_i32(self.rez_penalty_duration)
            .write_i64(self.last_world_leave)
            .write_i64(self.money_amount)
            .write_i64(self.money_amount2)
            .write_u16(self.crime_point)
            .write_i32(self.crime_record)
            .write_u16(self.crime_score)
            .write_i64(self.delete_requested)
            .write_i64(self.transfer_requested)
            .write_i64(self.delete_delay)
            .write_i32(self.consumed_lp)
            .write_i64(self.bm_point)
            .write_i64(self.money_amount3)
            .write_i64(self.money_amount4)
            .write_u8(self.auto_use_aa_point)
            .write_i32(self.prev_point)
            .write_i32(self.point)
            .write_i32(self.gift)
            .write_i64(self.updated)
            .write_u8(self.force_name_change)
            .write_i32(self.high_ability_rsc);
    }
);

/// 51 stat values of `SCGmDumpSubStatPacket` (`sub_3C48D380`). The first 42
/// values and the final 7 floats are emitted as `f32`; `max_health`, `max_mana`
/// and `max_ability_resource` are `i32` (wire-identical via +152).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GmSubStatValues {
    pub melee_dps: f32,
    pub ranged_dps: f32,
    pub spell_dps: f32,
    pub heal_dps: f32,
    pub armor: f32,
    pub armor_percent: f32,
    pub magic_resist: f32,
    pub magic_resist_percent: f32,
    pub move_speed: f32,
    pub casting_time: f32,
    pub main_hand_melee_speed: f32,
    pub off_hand_melee_speed: f32,
    pub melee_success_rate: f32,
    pub melee_critical_rate: f32,
    pub ranged_speed: f32,
    pub ranged_success_rate: f32,
    pub ranged_critical_rate: f32,
    pub bullseye: f32,
    pub spell_success_rate: f32,
    pub spell_critical_rate: f32,
    pub heal_critical_rate: f32,
    pub melee_parry_rate: f32,
    pub ranged_parry_rate: f32,
    pub block_rate: f32,
    pub dodge_rate: f32,
    pub flexibility: f32,
    pub battle_resist: f32,
    pub health_regen: f32,
    pub persistent_heal: f32,
    pub mana_regen: f32,
    pub persistent_mana: f32,
    pub string1: f32,
    pub dexterity: f32,
    pub stamina: f32,
    pub intelligence: f32,
    pub spirit: f32,
    pub melee_min_dps: f32,
    pub melee_max_dps: f32,
    pub ranged_min_dps: f32,
    pub ranged_max_dps: f32,
    pub casting_time_mul: f32,
    pub magic_effect_resist: f32,
    pub max_health: i32,
    pub max_mana: i32,
    pub global_cooldown: f32,
    pub attack_anim_speed: f32,
    pub gear_score: f32,
    pub bare_gear_score: f32,
    pub max_ability_resource: i32,
    pub ability_resource: f32,
    pub field348: f32,
}

sc_packet!(
    /// `SCGmDumpSubStatPacket` (`0x2b1`, `sub_3C418740` → writer `sub_3C48D380`):
    /// `string name` (max 128) followed by the 51 stat values of
    /// [`GmSubStatValues`] in writer order. Slot `+232` fields are `f32`; slots
    /// `+152` (`max_health`, `max_mana`, `max_ability_resource`) are `i32`.
    SCGmDumpSubStatPacket {
        name: String,
        values: GmSubStatValues,
    } |self, s| {
        s.write_str(&self.name);
        let v = &self.values;
        s.write_f32(v.melee_dps)
            .write_f32(v.ranged_dps)
            .write_f32(v.spell_dps)
            .write_f32(v.heal_dps)
            .write_f32(v.armor)
            .write_f32(v.armor_percent)
            .write_f32(v.magic_resist)
            .write_f32(v.magic_resist_percent)
            .write_f32(v.move_speed)
            .write_f32(v.casting_time)
            .write_f32(v.main_hand_melee_speed)
            .write_f32(v.off_hand_melee_speed)
            .write_f32(v.melee_success_rate)
            .write_f32(v.melee_critical_rate)
            .write_f32(v.ranged_speed)
            .write_f32(v.ranged_success_rate)
            .write_f32(v.ranged_critical_rate)
            .write_f32(v.bullseye)
            .write_f32(v.spell_success_rate)
            .write_f32(v.spell_critical_rate)
            .write_f32(v.heal_critical_rate)
            .write_f32(v.melee_parry_rate)
            .write_f32(v.ranged_parry_rate)
            .write_f32(v.block_rate)
            .write_f32(v.dodge_rate)
            .write_f32(v.flexibility)
            .write_f32(v.battle_resist)
            .write_f32(v.health_regen)
            .write_f32(v.persistent_heal)
            .write_f32(v.mana_regen)
            .write_f32(v.persistent_mana)
            .write_f32(v.string1)
            .write_f32(v.dexterity)
            .write_f32(v.stamina)
            .write_f32(v.intelligence)
            .write_f32(v.spirit)
            .write_f32(v.melee_min_dps)
            .write_f32(v.melee_max_dps)
            .write_f32(v.ranged_min_dps)
            .write_f32(v.ranged_max_dps)
            .write_f32(v.casting_time_mul)
            .write_f32(v.magic_effect_resist)
            .write_i32(v.max_health)
            .write_i32(v.max_mana)
            .write_f32(v.global_cooldown)
            .write_f32(v.attack_anim_speed)
            .write_f32(v.gear_score)
            .write_f32(v.bare_gear_score)
            .write_i32(v.max_ability_resource)
            .write_f32(v.ability_resource)
            .write_f32(v.field348);
    }
);

/// One fixed `SCGmDumpActabilityPacket` entry (`sub_3C4EE860`, 12 bytes in the client
/// object): `id u32` and `point i32` are packed together as two variable-width u32 values
/// (`sub_3C4EDD70`/`sub_3C4EE0C0`), followed by `u8 step`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GmActabilityEntry {
    pub id: u32,
    pub point: i32,
    pub step: u8,
}

sc_packet!(
    /// `SCGmDumpActabilityPacket(name, entries[100])` (`sub_3C4C0560`, `0x1A6`):
    /// `string name` max 128, then exactly 100 entries via `sub_3C4EE860`: each entry is a
    /// packed chunk of `(u32 id, i32 point)` (1-byte header with 2-bit width codes, then
    /// minimal little-endian payload bytes) followed by `u8 step`.
    SCGmDumpActabilityPacket { name: String, entries: [GmActabilityEntry; 100] } |self, s| {
        s.write_str(&self.name);
        for e in &self.entries {
            write_packed_u32_chunks(s, &[e.id, e.point as u32]);
            s.write_u8(e.step);
        }
    }
);

/// One `SCGmDumpRestrictInfoPacket` entry (`sub_3C48C140`): `u32 index, u8 restrictCode,
/// u32 duration, u64 startDate, u64 endDate`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GmRestrictEntry {
    pub index: u32,
    pub restrict_code: u8,
    pub duration: u32,
    pub start_date: u64,
    pub end_date: u64,
}

sc_packet!(
    /// `SCGmDumpRestrictInfoPacket(name, entries[3])` (`sub_3C4D55E0`: `string name` max 128,
    /// then 3 fixed entries via `sub_3C48C140`: `u32 index, u8 restrictCode, u32 duration,
    /// u64 startDate, u64 endDate`). Opcode 0x147 (C# `SCGmDumpRestirctPacket`).
    SCGmDumpRestrictInfoPacket { name: String, entries: [GmRestrictEntry; 3] } |self, s| {
        s.write_str(&self.name);
        for e in &self.entries {
            s.write_u32(e.index)
                .write_u8(e.restrict_code)
                .write_u32(e.duration)
                .write_u64(e.start_date)
                .write_u64(e.end_date);
        }
    }
);

/// One slot of `SCGmDumpInventoryPacket` (`sub_3C879AB0`). A zero `template_id` is the
/// empty-slot sentinel and ends the record after the `u32`; otherwise the layout mirrors
/// `Item.Write`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GmInventoryItem {
    pub template_id: u32,
    pub id: u64,
    pub grade: u8,
    pub flags: u8,
    pub count: i32,
    pub detail: ItemDetail,
    pub create_time: i64,
    pub lifespan_mins: i32,
    pub crafter: u32,
    pub world_id: u8,
    pub unsecure_time: i64,
    pub unpack_time: i64,
    pub charge_use_skill_time: i64,
}

impl GmInventoryItem {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.template_id);
        if self.template_id == 0 {
            return;
        }
        s.write_u64(self.id)
            .write_u8(self.grade)
            .write_u8(self.flags)
            .write_i32(self.count);
        s.write(&self.detail);
        s.write_i64(self.create_time)
            .write_i32(self.lifespan_mins)
            .write_u32(self.crafter)
            .write_u8(self.world_id)
            .write_i64(self.unsecure_time)
            .write_i64(self.unpack_time)
            .write_i64(self.charge_use_skill_time);
    }
}

/// One 10-slot `SCGmDumpInventoryPacket` chunk (`sub_3C879AB0` loops exactly 10 slots).
#[derive(Debug, Clone, PartialEq)]
pub struct GmInventoryChunk {
    pub items: [GmInventoryItem; 10],
}

impl Default for GmInventoryChunk {
    fn default() -> Self {
        Self {
            items: std::array::from_fn(|_| GmInventoryItem::default()),
        }
    }
}

// `SCGmDumpInventoryPacket(unitId, charName, inventoryType, startChunkIdx, chunks)`
// (`sub_3C4C0760`, `0x149`): `BC unitId`, `string charName` (max 128), `u8 inventoryType`,
// `u8 numChunks`, `u8 startChunkIdx`, then `numChunks` × 10 slots via `sub_3C879AB0`.
// The client object holds 5 chunks (5 × 2000 bytes), so the chunk count is clamped to 5.
sc_packet!(
    SCGmDumpInventoryPacket {
        unit_id: u32,
        char_name: String,
        inventory_type: u8,
        start_chunk_idx: u8,
        chunks: Vec<GmInventoryChunk>,
    } |self, s| {
        let count = self.chunks.len().min(5);
        s.write_bc(self.unit_id)
            .write_str(&self.char_name)
            .write_u8(self.inventory_type)
            .write_u8(count as u8)
            .write_u8(self.start_chunk_idx);
        for chunk in self.chunks.iter().take(5) {
            for item in &chunk.items {
                item.write(s);
            }
        }
    }
);

sc_packet!(
    /// `SCGmDumpSkillsPacket(name, skills)` (`sub_3C41D470`, `0x1B1`): `string name` max 128,
    /// `i32 count` clamped to 128, then `count × u32 type` (skill ids).
    SCGmDumpSkillsPacket { name: String, skills: Vec<u32> } |self, s| {
        let count = self.skills.len().min(128);
        s.write_str(&self.name).write_i32(count as i32);
        for &skill in self.skills.iter().take(128) {
            s.write_u32(skill);
        }
    }
);

/// One `SCGmDumpGuidActionSlotPacket` entry (`sub_3C41D170`): `u16 type, u32 flag`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GmGuidActionSlotEntry {
    pub type_: u16,
    pub flag: u32,
}

sc_packet!(
    /// `SCGmDumpGuidActionSlotPacket(name, entries)` (`sub_3C41D170`, `0x02C`):
    /// `string name` max 128, `i32 count` clamped 1024, then `count × (u16 type, u32 flag)`.
    SCGmDumpGuidActionSlotPacket { name: String, entries: Vec<GmGuidActionSlotEntry> } |self, s| {
        let count = self.entries.len().min(1024);
        s.write_str(&self.name).write_i32(count as i32);
        for e in self.entries.iter().take(1024) {
            s.write_u16(e.type_).write_u32(e.flag);
        }
    }
);

sc_packet!(
    /// `SCGmDumpEquipmentPacket(unitId, cmd, level, params)` (`sub_3C417C20`, `0x154`):
    /// optional `BC unitId` via `+40` (always present in the 3.5 input stream), `u8 cmd`
    /// (tag `"cmd"`), `u8 level`, and `string params` (max 1023).
    SCGmDumpEquipmentPacket {
        unit_id: u32,
        cmd: u8,
        level: u8,
        params: String,
    } |self, s| {
        s.write_bc(self.unit_id)
            .write_u8(self.cmd)
            .write_u8(self.level)
            .write_str(&self.params);
    }
);

/// One `SCGmDumpDoodadPacket` entry (`sub_3C89D370`; 336 bytes in the client object).
/// Wire order: `u64 type0, u32 type1, u32 type2, u32 id, u32 type3, u8 sub_type,
/// u32 sub_id, u64 type4, i64 x, i64 y, f32 z, [f32; 4] rot, u32 type5, u32 data,
/// u64 type6, u64 updated, u64 plant_time, Item item, u32 owner_house_id,
/// u32 consume_lp_after, u32 type7`.
#[derive(Debug, Clone, PartialEq)]
pub struct GmDoodadEntry {
    pub type0: u64,
    pub type1: u32,
    pub type2: u32,
    pub id: u32,
    pub type3: u32,
    pub sub_type: u8,
    pub sub_id: u32,
    pub type4: u64,
    pub x: i64,
    pub y: i64,
    pub z: f32,
    pub rot: [f32; 4],
    pub type5: u32,
    pub data: u32,
    pub type6: u64,
    pub updated: u64,
    pub plant_time: u64,
    pub item: Item,
    pub owner_house_id: u32,
    pub consume_lp_after: u32,
    pub type7: u32,
}

sc_packet!(
    /// `SCGmDumpDoodadPacket(name, entries)` (`sub_3C417B80`, `0x1B4`): `string name`
    /// (max 128), `i32 count` (at most 16 entries are read/written), then `count ×`
    /// [`GmDoodadEntry`] via `sub_3C89D370` (includes `sub_3C89BFE0` `{ u8 type, u32 id }`,
    /// a 16-byte `rot` field and `Item.Write`). The count is clamped to 16.
    SCGmDumpDoodadPacket { name: String, entries: Vec<GmDoodadEntry> } |self, s| {
        let count = self.entries.len().min(16);
        s.write_str(&self.name).write_i32(count as i32);
        for e in self.entries.iter().take(16) {
            s.write_u64(e.type0)
                .write_u32(e.type1)
                .write_u32(e.type2)
                .write_u32(e.id)
                .write_u32(e.type3)
                .write_u8(e.sub_type)
                .write_u32(e.sub_id)
                .write_u64(e.type4)
                .write_i64(e.x)
                .write_i64(e.y)
                .write_f32(e.z);
            for v in e.rot {
                s.write_f32(v);
            }
            s.write_u32(e.type5)
                .write_u32(e.data)
                .write_u64(e.type6)
                .write_u64(e.updated)
                .write_u64(e.plant_time);
            s.write(&e.item);
            s.write_u32(e.owner_house_id)
                .write_u32(e.consume_lp_after)
                .write_u32(e.type7);
        }
    }
);

sc_packet!(
    /// `SCGmDumpItemGradeEnchantRatioPacket` (`0x0F5`, `sub_3C418490` → `sub_3C4ECA90`):
    /// `BC unitId, BC targetId, u32 zoneId, i64 zoneOrigin[3], u32 spawnerId,
    /// f32 spawnPos[3], f32 pos[3]`. `zoneOrigin` is 24 bytes via `+192`; `spawnPos` and
    /// `pos` are 12 bytes each via `+200`.
    SCGmDumpItemGradeEnchantRatioPacket {
        unit_id: u32,
        target_id: u32,
        zone_id: u32,
        zone_origin: [i64; 3],
        spawner_id: u32,
        spawn_pos: [f32; 3],
        pos: [f32; 3],
    } |self, s| {
        s.write_bc(self.unit_id)
            .write_bc(self.target_id)
            .write_u32(self.zone_id);
        for v in self.zone_origin {
            s.write_i64(v);
        }
        s.write_u32(self.spawner_id);
        for v in self.spawn_pos {
            s.write_f32(v);
        }
        for v in self.pos {
            s.write_f32(v);
        }
    }
);

sc_packet!(
    /// `SCGmDumpCharProfilePacket` (глобальный `SCGmDumpCharPacket`, `0x2A1`,
    /// `sub_3C4C0750` → `sub_3C4BF260`): полный профиль персонажа. Поля в порядке
    /// сериализатора: `u64 accountId, string name (≤128), u8 race, u8 gender,
    /// u32 factionId, u8 ability[3], u8 level, f64 posX, f64 posY, f32 posZ,
    /// f32 angleX/Y/Z, u32 exp, i64 money, u32 zoneId, u32 nudeFace/Hair/Glasses/
    /// Horns/Tail/Body/Beard, u64 deleted, u32 health, u32 mana, i16 crimePoint,
    /// u32 crimeRecord, i16 crimeScore, u32 returnDistrict, u32 resurrectionDistrict,
    /// u8 invenSlots, i16 bankSlots, u64 lastWorldLeave, u32 expeditionId,
    /// u64 deleteRequestTime, string uqName (≤128), u64 createdAt, u32 recoverableExp,
    /// u32 juryPoint, i64 bankMoney, i16 deadCount, u64 rezTime, u32 rezPenaltyDuration,
    /// i16 gm, u64 deadTime, u32 rezWaitDuration, u64 transferRequest,
    /// u32 totalPlayTime, u8 expandExpert, i64 aaPoint, i64 bankAaPoint,
    /// u8 autoUseAaPoint, u8 forceNameChange, u32 penaltiedExp, string deleteRequest
    /// (≤14), u64 lastWorldLogin, u32 highAbilityRsc`.
    SCGmDumpCharProfilePacket {
        account_id: u64,
        name: String,
        race: u8,
        gender: u8,
        faction_id: u32,
        ability0: u8,
        ability1: u8,
        ability2: u8,
        level: u8,
        pos_x: f64,
        pos_y: f64,
        pos_z: f32,
        angle_x: f32,
        angle_y: f32,
        angle_z: f32,
        exp: u32,
        money: i64,
        zone_id: u32,
        nude_face: u32,
        nude_hair: u32,
        nude_glasses: u32,
        nude_horns: u32,
        nude_tail: u32,
        nude_body: u32,
        nude_beard: u32,
        deleted: u64,
        health: u32,
        mana: u32,
        crime_point: i16,
        crime_record: u32,
        crime_score: i16,
        return_district: u32,
        resurrection_district: u32,
        inven_slots: u8,
        bank_slots: i16,
        last_world_leave: u64,
        expedition_id: u32,
        delete_request_time: u64,
        uq_name: String,
        created_at: u64,
        recoverable_exp: u32,
        jury_point: u32,
        bank_money: i64,
        dead_count: i16,
        rez_time: u64,
        rez_penalty_duration: u32,
        gm: i16,
        dead_time: u64,
        rez_wait_duration: u32,
        transfer_request: u64,
        total_play_time: u32,
        expand_expert: u8,
        aa_point: i64,
        bank_aa_point: i64,
        auto_use_aa_point: u8,
        force_name_change: u8,
        penaltied_exp: u32,
        delete_request: String,
        last_world_login: u64,
        high_ability_rsc: u32,
    } |self, s| {
        s.write_u64(self.account_id)
            .write_str(&self.name)
            .write_u8(self.race)
            .write_u8(self.gender)
            .write_u32(self.faction_id)
            .write_u8(self.ability0)
            .write_u8(self.ability1)
            .write_u8(self.ability2)
            .write_u8(self.level)
            .write_f64(self.pos_x)
            .write_f64(self.pos_y)
            .write_f32(self.pos_z)
            .write_f32(self.angle_x)
            .write_f32(self.angle_y)
            .write_f32(self.angle_z)
            .write_u32(self.exp)
            .write_i64(self.money)
            .write_u32(self.zone_id)
            .write_u32(self.nude_face)
            .write_u32(self.nude_hair)
            .write_u32(self.nude_glasses)
            .write_u32(self.nude_horns)
            .write_u32(self.nude_tail)
            .write_u32(self.nude_body)
            .write_u32(self.nude_beard)
            .write_u64(self.deleted)
            .write_u32(self.health)
            .write_u32(self.mana)
            .write_i16(self.crime_point)
            .write_u32(self.crime_record)
            .write_i16(self.crime_score)
            .write_u32(self.return_district)
            .write_u32(self.resurrection_district)
            .write_u8(self.inven_slots)
            .write_i16(self.bank_slots)
            .write_u64(self.last_world_leave)
            .write_u32(self.expedition_id)
            .write_u64(self.delete_request_time)
            .write_str(&self.uq_name)
            .write_u64(self.created_at)
            .write_u32(self.recoverable_exp)
            .write_u32(self.jury_point)
            .write_i64(self.bank_money)
            .write_i16(self.dead_count)
            .write_u64(self.rez_time)
            .write_u32(self.rez_penalty_duration)
            .write_i16(self.gm)
            .write_u64(self.dead_time)
            .write_u32(self.rez_wait_duration)
            .write_u64(self.transfer_request)
            .write_u32(self.total_play_time)
            .write_u8(self.expand_expert)
            .write_i64(self.aa_point)
            .write_i64(self.bank_aa_point)
            .write_u8(self.auto_use_aa_point)
            .write_u8(self.force_name_change)
            .write_u32(self.penaltied_exp)
            .write_str(&self.delete_request)
            .write_u64(self.last_world_login)
            .write_u32(self.high_ability_rsc);
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::items::{ItemData, ItemTemplate};
    use crate::systems::social::packets::body;
    use aaemu_commons::{Marshal, PacketStream};

    #[test]
    fn gm_dump_simple_helpers_match_x2game() {
        let a = GmAchievementEntry {
            type_: 7,
            completes: 0x0102_0304_0506_0708,
        };
        let mut want = vec![1, 0, b'A'];
        want.extend_from_slice(&2i32.to_le_bytes());
        let mut entry = 7u32.to_le_bytes().to_vec();
        entry.extend_from_slice(&0x0102_0304_0506_0708u64.to_le_bytes());
        want.extend_from_slice(&entry);
        want.extend_from_slice(&entry);
        assert_eq!(
            body(&SCGmDumpAchievementPacket {
                name: "A".into(),
                achievements: vec![a, a],
            }),
            want
        );
        let capped = body(&SCGmDumpAchievementPacket {
            name: "A".into(),
            achievements: vec![a; 51],
        });
        assert_eq!(&capped[3..7], &50i32.to_le_bytes());
        assert_eq!(capped.len(), 7 + 50 * 12);

        let app = GmAppellationEntry {
            type_: 9,
            selected: 1,
        };
        let mut want = vec![1, 0, b'N'];
        want.extend_from_slice(&2i32.to_le_bytes());
        for _ in 0..2 {
            want.extend_from_slice(&9u32.to_le_bytes());
            want.push(1);
        }
        assert_eq!(
            body(&SCGmDumpAppellationPacket {
                name: "N".into(),
                entries: vec![app, app],
            }),
            want
        );
        let capped = body(&SCGmDumpAppellationPacket {
            name: "N".into(),
            entries: vec![app; 513],
        });
        assert_eq!(&capped[3..7], &512i32.to_le_bytes());
        assert_eq!(capped.len(), 7 + 512 * 5);

        let npc = GmDumpNpcEntry {
            idx: 7,
            body: 0x0102_0304_0506_0708,
        };
        let mut want = vec![3, 2, 1, 1, 0, b'N'];
        want.extend_from_slice(&2i32.to_le_bytes());
        for _ in 0..2 {
            want.extend_from_slice(&7u16.to_le_bytes());
            want.extend_from_slice(&0x0102_0304_0506_0708u64.to_le_bytes());
        }
        assert_eq!(
            body(&SCGmDumpNpcPacket {
                unit_id: 0x010203,
                char_name: "N".into(),
                entries: vec![npc, npc],
            }),
            want
        );
        let capped = body(&SCGmDumpNpcPacket {
            unit_id: 0x010203,
            char_name: "N".into(),
            entries: vec![npc; 201],
        });
        assert_eq!(&capped[6..10], &200i32.to_le_bytes());
        assert_eq!(capped.len(), 10 + 200 * 10);

        let district = GmDumpReturnDistrictEntry {
            id: -2,
            type_: 3,
            is_favorite: true,
        };
        let mut want = vec![1, 0, b'D'];
        want.extend_from_slice(&2i32.to_le_bytes());
        for _ in 0..2 {
            want.extend_from_slice(&(-2i32).to_le_bytes());
            want.extend_from_slice(&3u32.to_le_bytes());
            want.push(1);
        }
        assert_eq!(
            body(&SCGmDumpReturnDistrictPacket {
                name: "D".into(),
                districts: vec![district, district],
            }),
            want
        );
        let capped = body(&SCGmDumpReturnDistrictPacket {
            name: "D".into(),
            districts: vec![district; 161],
        });
        assert_eq!(&capped[3..7], &160i32.to_le_bytes());
        assert_eq!(capped.len(), 7 + 160 * 9);

        let buy = GmBuyCodeEntry {
            type_: 1,
            item_id: 2,
            buy_code: 3,
            status: 4,
            registered: 5,
            updated: 6,
        };
        let mut want = vec![1, 0, b'B'];
        want.extend_from_slice(&2i32.to_le_bytes());
        for _ in 0..2 {
            want.push(1);
            want.extend_from_slice(&2u64.to_le_bytes());
            want.extend_from_slice(&3u64.to_le_bytes());
            want.push(4);
            want.extend_from_slice(&5u64.to_le_bytes());
            want.extend_from_slice(&6u64.to_le_bytes());
        }
        assert_eq!(
            body(&SCGmDumpBuyCodePacket {
                name: "B".into(),
                entries: vec![buy, buy],
            }),
            want
        );
        let capped = body(&SCGmDumpBuyCodePacket {
            name: "B".into(),
            entries: vec![buy; 129],
        });
        assert_eq!(&capped[3..7], &128i32.to_le_bytes());
        assert_eq!(capped.len(), 7 + 128 * 34);

        let rec = GmRecordEntry {
            type_: 7,
            value: -8,
        };
        let mut want = vec![1, 0, b'R'];
        want.extend_from_slice(&2i32.to_le_bytes());
        for _ in 0..2 {
            want.extend_from_slice(&7u32.to_le_bytes());
            want.extend_from_slice(&(-8i32).to_le_bytes());
        }
        assert_eq!(
            body(&SCGmDumpRecordPacket {
                name: "R".into(),
                entries: vec![rec, rec],
            }),
            want
        );
        let capped = body(&SCGmDumpRecordPacket {
            name: "R".into(),
            entries: vec![rec; 51],
        });
        assert_eq!(&capped[3..7], &50i32.to_le_bytes());
        assert_eq!(capped.len(), 7 + 50 * 8);

        let e = GmDailyResetEntry {
            value: -3,
            latest: 0x1112_1314_1516_1718,
        };
        let mut want = vec![1, 0, b'D'];
        for _ in 0..11 {
            want.extend_from_slice(&(-3i32).to_le_bytes());
            want.extend_from_slice(&0x1112_1314_1516_1718u64.to_le_bytes());
        }
        assert_eq!(
            body(&SCGmDumpDailyResetPacket {
                name: "D".into(),
                entries: [e; 11],
            }),
            want
        );

        let mut want = vec![1, 0, b'G'];
        let points: [u32; 14] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14];
        for p in points {
            want.extend_from_slice(&p.to_le_bytes());
        }
        assert_eq!(
            body(&SCGmDumpGamePointPacket {
                name: "G".into(),
                points,
            }),
            want
        );

        let item = Item::create(
            0x55,
            &ItemTemplate::plain(700, 1),
            1,
            0,
            1,
            &ItemData::default(),
            1000,
        );
        let items: [Item; 10] = std::array::from_fn(|_| item.clone());
        let item_ids = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
        let packet = SCGmDumpMailPacket {
            name: "M".into(),
            type1: 11,
            type2: 12,
            status: 13,
            type3: 14,
            open_date: 15,
            type4: 16,
            type5: 17,
            extra: 18,
            money_amounts: [-1, 2, -3],
            title: "T".into(),
            text: "X".into(),
            attachments: 19,
            returned: true,
            item_ids,
            items,
        };
        let mut w = PacketStream::new();
        w.write_str("M")
            .write_u64(11)
            .write_u8(12)
            .write_u8(13)
            .write_u32(14)
            .write_u64(15)
            .write_u32(16)
            .write_u32(17)
            .write_u64(18);
        for a in [-1i32, 2, -3] {
            w.write_i32(a);
        }
        w.write_str("T")
            .write_str("X")
            .write_u8(19)
            .write_bool(true);
        for id in 1..=10u64 {
            w.write_u64(id);
        }
        for _ in 0..10 {
            item.write(&mut w);
        }
        assert_eq!(body(&packet), w.into_bytes());
    }

    #[test]
    fn gm_dump_restrict_info_matches_x2game() {
        let e = |n: u32| GmRestrictEntry {
            index: n,
            restrict_code: n as u8 + 1,
            duration: 0x1000_0000 + n,
            start_date: 0x0102_0304_0506_0708 + u64::from(n),
            end_date: 0x1112_1314_1516_1718 + u64::from(n),
        };
        let p = SCGmDumpRestrictInfoPacket {
            name: "R".into(),
            entries: [e(1), e(2), e(3)],
        };
        let mut want = vec![1, 0, b'R'];
        for n in 1..=3u32 {
            want.extend_from_slice(&n.to_le_bytes());
            want.push(n as u8 + 1);
            want.extend_from_slice(&(0x1000_0000 + n).to_le_bytes());
            want.extend_from_slice(&(0x0102_0304_0506_0708u64 + u64::from(n)).to_le_bytes());
            want.extend_from_slice(&(0x1112_1314_1516_1718u64 + u64::from(n)).to_le_bytes());
        }
        assert_eq!(body(&p), want);
    }

    #[test]
    fn gm_dump_char_profile_matches_x2game() {
        let p = SCGmDumpCharProfilePacket {
            account_id: 0x0102_0304_0506_0708,
            name: "Name".into(),
            race: 1,
            gender: 2,
            faction_id: 3,
            ability0: 4,
            ability1: 5,
            ability2: 6,
            level: 7,
            pos_x: 1.5,
            pos_y: -2.5,
            pos_z: 3.5,
            angle_x: 4.5,
            angle_y: 5.5,
            angle_z: 6.5,
            exp: 8,
            money: 9,
            zone_id: 10,
            nude_face: 11,
            nude_hair: 12,
            nude_glasses: 13,
            nude_horns: 14,
            nude_tail: 15,
            nude_body: 16,
            nude_beard: 17,
            deleted: 18,
            health: 19,
            mana: 20,
            crime_point: -21,
            crime_record: 22,
            crime_score: -23,
            return_district: 24,
            resurrection_district: 25,
            inven_slots: 26,
            bank_slots: -27,
            last_world_leave: 28,
            expedition_id: 29,
            delete_request_time: 30,
            uq_name: "UQ".into(),
            created_at: 31,
            recoverable_exp: 32,
            jury_point: 33,
            bank_money: 34,
            dead_count: -35,
            rez_time: 36,
            rez_penalty_duration: 37,
            gm: -38,
            dead_time: 39,
            rez_wait_duration: 40,
            transfer_request: 41,
            total_play_time: 42,
            expand_expert: 43,
            aa_point: 44,
            bank_aa_point: 45,
            auto_use_aa_point: 46,
            force_name_change: 47,
            penaltied_exp: 48,
            delete_request: "Del".into(),
            last_world_login: 49,
            high_ability_rsc: 50,
        };
        let mut w = PacketStream::new();
        w.write_u64(0x0102_0304_0506_0708)
            .write_str("Name")
            .write_u8(1)
            .write_u8(2)
            .write_u32(3)
            .write_u8(4)
            .write_u8(5)
            .write_u8(6)
            .write_u8(7)
            .write_f64(1.5)
            .write_f64(-2.5)
            .write_f32(3.5)
            .write_f32(4.5)
            .write_f32(5.5)
            .write_f32(6.5)
            .write_u32(8)
            .write_i64(9)
            .write_u32(10)
            .write_u32(11)
            .write_u32(12)
            .write_u32(13)
            .write_u32(14)
            .write_u32(15)
            .write_u32(16)
            .write_u32(17)
            .write_u64(18)
            .write_u32(19)
            .write_u32(20)
            .write_i16(-21)
            .write_u32(22)
            .write_i16(-23)
            .write_u32(24)
            .write_u32(25)
            .write_u8(26)
            .write_i16(-27)
            .write_u64(28)
            .write_u32(29)
            .write_u64(30)
            .write_str("UQ")
            .write_u64(31)
            .write_u32(32)
            .write_u32(33)
            .write_i64(34)
            .write_i16(-35)
            .write_u64(36)
            .write_u32(37)
            .write_i16(-38)
            .write_u64(39)
            .write_u32(40)
            .write_u64(41)
            .write_u32(42)
            .write_u8(43)
            .write_i64(44)
            .write_i64(45)
            .write_u8(46)
            .write_u8(47)
            .write_u32(48)
            .write_str("Del")
            .write_u64(49)
            .write_u32(50);
        assert_eq!(body(&p), w.into_bytes());
    }

    #[test]
    fn gm_dump_item_grade_enchant_ratio_matches_x2game() {
        let packet = SCGmDumpItemGradeEnchantRatioPacket {
            unit_id: 0x010203,
            target_id: 0x040506,
            zone_id: 7,
            zone_origin: [1, -2, 3],
            spawner_id: 8,
            spawn_pos: [1.5, 2.5, 3.5],
            pos: [4.5, 5.5, 6.5],
        };
        let mut want = PacketStream::new();
        want.write_bc(0x010203)
            .write_bc(0x040506)
            .write_u32(7)
            .write_i64(1)
            .write_i64(-2)
            .write_i64(3)
            .write_u32(8);
        for v in [1.5f32, 2.5, 3.5, 4.5, 5.5, 6.5] {
            want.write_f32(v);
        }
        assert_eq!(body(&packet), want.into_bytes());
    }

    #[test]
    fn gm_dump_dispatcher_opcodes_match_x2game() {
        use crate::net::packet::PacketDef;
        assert_eq!(<SCGmDumpNpcPacket as PacketDef>::OPCODE, 0x2b6);
        assert_eq!(<SCGmDumpCompletedQuestsPacket as PacketDef>::OPCODE, 0x1e2);
        assert_eq!(<SCGmDumpQuestsPacket as PacketDef>::OPCODE, 0x0fc);
        assert_eq!(<SCGmDumpCharPacket as PacketDef>::OPCODE, 0x2a3);
        assert_eq!(
            <SCGmDumpItemGradeEnchantRatioPacket as PacketDef>::OPCODE,
            0x0f5
        );
    }

    #[test]
    fn gm_dump_doodad_matches_x2game() {
        let item = Item::create(
            0x66,
            &ItemTemplate::plain(700, 1),
            1,
            0,
            1,
            &ItemData::default(),
            1000,
        );
        let packet = SCGmDumpDoodadPacket {
            name: "D".into(),
            entries: vec![GmDoodadEntry {
                type0: 0x0102_0304_0506_0708,
                type1: 0x1112_1314,
                type2: 0x2122_2324,
                id: 0x3132_3334,
                type3: 0x4142_4344,
                sub_type: 0x55,
                sub_id: 0x6162_6364,
                type4: 0x7172_7374_7576_7778,
                x: -2,
                y: 3,
                z: 1.5,
                rot: [1.0, 2.0, 3.0, 4.0],
                type5: 0x8182_8384,
                data: 0x9192_9394,
                type6: 0xa1a2_a3a4_a5a6_a7a8,
                updated: 0xb1b2_b3b4_b5b6_b7b8,
                plant_time: 0xc1c2_c3c4_c5c6_c7c8,
                item: item.clone(),
                owner_house_id: 0xd1d2_d3d4,
                consume_lp_after: 0xe1e2_e3e4,
                type7: 0xf1f2_f3f4,
            }],
        };
        let mut want = PacketStream::new();
        want.write_str("D")
            .write_i32(1)
            .write_u64(0x0102_0304_0506_0708)
            .write_u32(0x1112_1314)
            .write_u32(0x2122_2324)
            .write_u32(0x3132_3334)
            .write_u32(0x4142_4344)
            .write_u8(0x55)
            .write_u32(0x6162_6364)
            .write_u64(0x7172_7374_7576_7778)
            .write_i64(-2)
            .write_i64(3)
            .write_f32(1.5);
        for v in [1.0f32, 2.0, 3.0, 4.0] {
            want.write_f32(v);
        }
        want.write_u32(0x8182_8384)
            .write_u32(0x9192_9394)
            .write_u64(0xa1a2_a3a4_a5a6_a7a8)
            .write_u64(0xb1b2_b3b4_b5b6_b7b8)
            .write_u64(0xc1c2_c3c4_c5c6_c7c8);
        want.write(&item);
        want.write_u32(0xd1d2_d3d4)
            .write_u32(0xe1e2_e3e4)
            .write_u32(0xf1f2_f3f4);
        assert_eq!(body(&packet), want.into_bytes());
    }

    #[test]
    fn gm_dump_equipment_matches_x2game() {
        let packet = SCGmDumpEquipmentPacket {
            unit_id: 0x010203,
            cmd: 4,
            level: 5,
            params: "p".into(),
        };
        assert_eq!(
            <SCGmDumpEquipmentPacket as crate::net::packet::PacketDef>::OPCODE,
            0x154
        );
        assert_eq!(body(&packet), vec![3, 2, 1, 4, 5, 1, 0, b'p']);
    }

    #[test]
    fn gm_dump_guid_action_slot_matches_x2game() {
        let packet = SCGmDumpGuidActionSlotPacket {
            name: "G".into(),
            entries: vec![
                GmGuidActionSlotEntry {
                    type_: 0x1234,
                    flag: 0x1122_3344,
                },
                GmGuidActionSlotEntry {
                    type_: 0xabcd,
                    flag: 7,
                },
            ],
        };
        let mut want = vec![1, 0, b'G'];
        want.extend_from_slice(&2i32.to_le_bytes());
        want.extend_from_slice(&[0x34, 0x12, 0x44, 0x33, 0x22, 0x11]);
        want.extend_from_slice(&[0xcd, 0xab, 7, 0, 0, 0]);
        assert_eq!(body(&packet), want);

        let oversized = SCGmDumpGuidActionSlotPacket {
            name: String::new(),
            entries: vec![GmGuidActionSlotEntry::default(); 1026],
        };
        let bytes = body(&oversized);
        assert_eq!(&bytes[2..6], &1024i32.to_le_bytes());
        assert_eq!(bytes.len(), 2 + 4 + 1024 * 6);
    }

    #[test]
    fn gm_dump_skills_matches_x2game() {
        let packet = SCGmDumpSkillsPacket {
            name: "S".into(),
            skills: vec![0x1122_3344, 7],
        };
        let mut want = vec![1, 0, b'S'];
        want.extend_from_slice(&2i32.to_le_bytes());
        want.extend_from_slice(&0x1122_3344u32.to_le_bytes());
        want.extend_from_slice(&7u32.to_le_bytes());
        assert_eq!(body(&packet), want);

        let oversized = SCGmDumpSkillsPacket {
            name: String::new(),
            skills: (0..130).collect(),
        };
        let bytes = body(&oversized);
        assert_eq!(&bytes[2..6], &128i32.to_le_bytes());
        assert_eq!(bytes.len(), 2 + 4 + 128 * 4);
    }

    #[test]
    fn gm_dump_actability_matches_x2game() {
        let entries = std::array::from_fn(|i| {
            if i == 0 {
                GmActabilityEntry {
                    id: 0x1234,
                    point: 0x12_3456,
                    step: 7,
                }
            } else {
                GmActabilityEntry::default()
            }
        });
        let packet = SCGmDumpActabilityPacket {
            name: "A".into(),
            entries,
        };
        assert_eq!(
            <SCGmDumpActabilityPacket as crate::net::packet::PacketDef>::OPCODE,
            0x1a6
        );
        let mut want = vec![1, 0, b'A'];
        // id=0x1234 -> width 2 (code 1), point=0x123456 -> width 3 (code 2).
        want.extend_from_slice(&[0x09, 0x34, 0x12, 0x56, 0x34, 0x12, 0x07]);
        // 99 default entries: header 0, two 1-byte zeros, step 0.
        for _ in 1..100 {
            want.extend_from_slice(&[0, 0, 0, 0]);
        }
        assert_eq!(body(&packet), want);
    }

    #[test]
    fn gm_dump_inventory_matches_x2game() {
        let mut chunk = GmInventoryChunk::default();
        chunk.items[0] = GmInventoryItem {
            template_id: 0x1122_3344,
            id: 0x0102_0304_0506_0708,
            grade: 2,
            flags: 3,
            count: 5,
            detail: ItemDetail {
                detail_type: 8,
                body: vec![1, 2, 3, 4, 5, 6, 7, 8],
            },
            create_time: 0x10,
            lifespan_mins: 60,
            crafter: 0xAABB_CCDD,
            world_id: 4,
            unsecure_time: 0x20,
            unpack_time: 0x30,
            charge_use_skill_time: 0x40,
        };
        let packet = SCGmDumpInventoryPacket {
            unit_id: 0x010203,
            char_name: "Inv".into(),
            inventory_type: 1,
            start_chunk_idx: 0,
            chunks: vec![chunk],
        };
        let mut want = PacketStream::new();
        want.write_bc(0x010203)
            .write_str("Inv")
            .write_u8(1)
            .write_u8(1)
            .write_u8(0)
            .write_u32(0x1122_3344)
            .write_u64(0x0102_0304_0506_0708)
            .write_u8(2)
            .write_u8(3)
            .write_i32(5)
            .write_u8(8)
            .write_raw(&[1, 2, 3, 4, 5, 6, 7, 8])
            .write_i64(0x10)
            .write_i32(60)
            .write_u32(0xAABB_CCDD)
            .write_u8(4)
            .write_i64(0x20)
            .write_i64(0x30)
            .write_i64(0x40);
        for _ in 0..9 {
            want.write_u32(0);
        }
        assert_eq!(body(&packet), want.into_bytes());

        // The client packet stores only 5 chunks of 10 items.
        let oversized = SCGmDumpInventoryPacket {
            unit_id: 0,
            char_name: String::new(),
            inventory_type: 0,
            start_chunk_idx: 0,
            chunks: vec![GmInventoryChunk::default(); 6],
        };
        let bytes = body(&oversized);
        assert_eq!(bytes[6], 5);
        assert_eq!(bytes.len(), 8 + 5 * 10 * 4);
    }

    #[test]
    fn gm_dump_char_and_pstat_bodies_match_x2game() {
        let mut want = Vec::new();
        for v in [1i32, -2, 3, -4, 5] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        want.extend_from_slice(&[6, 7, 8]);
        assert_eq!(
            body(&SCGmDumpCharPacket {
                ranges: [1, -2, 3, -4, 5],
                types: [6, 7, 8],
            }),
            want
        );

        let mut want = vec![1, 0, b'P'];
        for v in [1i32, -2, 3, -4, 5, -6] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(
            body(&SCGmDumpPStatPacket {
                name: "P".into(),
                pstats: [1, -2, 3, -4, 5, -6],
            }),
            want
        );
    }

    #[test]
    fn gm_dump_completed_quests_matches_x2game() {
        let q = GmCompletedQuestEntry {
            type1: 0x0102_0304_0506_0708,
            type2: -2,
            status: 3,
            flags: [0x123, 0x1234, 0x123456, 0x1234_5678, 0xAB],
            is_checkset: true,
            bc_a: 0x112233,
            type3: 0xAABB_CCDD,
            bc_b: 0x445566,
            bc_c: 0x778899,
            left_time: -10,
            type4: 0x0102_0304,
            doodad_id: 0x1112_1314_1516_1718,
            accept_time: 0x2122_2324_2526_2728,
            type5: 9,
            acceptor_type: 0x3132_3334,
        };
        let mut rec = 0x0102_0304_0506_0708u64.to_le_bytes().to_vec();
        rec.extend_from_slice(&(-2i32).to_le_bytes());
        rec.push(3);
        rec.extend_from_slice(&[0xE5, 0x23, 0x01, 0x34, 0x12, 0x56, 0x34, 0x12]);
        rec.extend_from_slice(&[0x78, 0x56, 0x34, 0x12, 0x00, 0xAB]);
        rec.push(1);
        rec.extend_from_slice(&[0x33, 0x22, 0x11]);
        rec.extend_from_slice(&0xAABB_CCDDu32.to_le_bytes());
        rec.extend_from_slice(&[0x66, 0x55, 0x44, 0x99, 0x88, 0x77]);
        rec.extend_from_slice(&(-10i32).to_le_bytes());
        rec.extend_from_slice(&0x0102_0304u32.to_le_bytes());
        rec.extend_from_slice(&0x1112_1314_1516_1718u64.to_le_bytes());
        rec.extend_from_slice(&0x2122_2324_2526_2728u64.to_le_bytes());
        rec.push(9);
        rec.extend_from_slice(&0x3132_3334u32.to_le_bytes());
        assert_eq!(rec.len(), 70);

        let mut want = vec![3, 2, 1, 1, 0, b'Q'];
        want.extend_from_slice(&2i32.to_le_bytes());
        want.extend_from_slice(&rec);
        want.extend_from_slice(&rec);
        let packet = SCGmDumpCompletedQuestsPacket {
            unit_id: 0x010203,
            char_name: "Q".into(),
            completed_quests: vec![q.clone(), q.clone()],
        };
        assert_eq!(body(&packet), want);

        let capped = body(&SCGmDumpCompletedQuestsPacket {
            unit_id: 0x010203,
            char_name: "Q".into(),
            completed_quests: vec![q; 21],
        });
        assert_eq!(&capped[6..10], &20i32.to_le_bytes());
        assert_eq!(capped.len(), 10 + 20 * 70);
    }

    #[test]
    fn gm_dump_quests_matches_x2game() {
        let mut q = GmQuestEntry {
            type_: 5,
            id: 0x0102_0304_0506_0708,
            byte12: 7,
            byte13: 8,
            stack_size: 9,
            detail: GmQuestDetail::Item {
                field1: 0x11,
                durability: 0x22,
                charge_count: 0x3344,
                field2: 0x5566,
                charge_time: 0x1112_1314_1516_1718,
                field3: 0x778899,
                values9: [1, 0x102, 0x10203, 0x0102_0304, 0x1122_3344, 5, 6, 7, 8],
                scaled_a: 0x99AA,
                scaled_b: 0xBBCC,
                field4: 0xDDEE_FF00,
                values5: [9, 10, 11, 12, 13],
            },
            creation_time: 0x2122_2324_2526_2728,
            lifespan_minutes: -10,
            field_type: 0x1234_5678,
            world_id: 0x42,
            unsecured_at: 0x3132_3334_3536_3738,
            unpack_at: 0x4142_4344_4546_4748,
            charge_use_skill: 0x5152_5354_5556_5758,
        };
        let mut entries: [GmQuestEntry; 29] = std::array::from_fn(|_| GmQuestEntry::default());
        entries[0] = q.clone();
        entries[19].type_ = 0x0102_0304;
        let packet = SCGmDumpQuestsPacket {
            unit_id: 0x0003_0201,
            char_name: "Q".into(),
            quests: entries.clone(),
            flags: -7,
        };

        let mut want = vec![1, 2, 3, 1, 0, b'Q'];
        want.extend_from_slice(&0x0008_0001i32.to_le_bytes());
        want.extend_from_slice(&5i32.to_le_bytes());
        want.extend_from_slice(&q.id.to_le_bytes());
        want.extend_from_slice(&[7, 8]);
        want.extend_from_slice(&9i32.to_le_bytes());
        want.extend_from_slice(&[1, 0x22]);
        want.extend_from_slice(&0x3344u16.to_le_bytes());
        want.extend_from_slice(&q_detail_charge_time());
        want.extend_from_slice(&0x99AAu16.to_le_bytes());
        want.extend_from_slice(&0xBBCCu16.to_le_bytes());
        want.extend_from_slice(&[0xE4, 0x11, 0x66, 0x55, 0x99, 0x88, 0x77]);
        want.extend_from_slice(&[0x00, 0xFF, 0xEE, 0xDD]);
        want.extend_from_slice(&[0xE4, 0x01, 0x02, 0x01, 0x03, 0x02, 0x01]);
        want.extend_from_slice(&[0x04, 0x03, 0x02, 0x01]);
        want.extend_from_slice(&[0x03, 0x44, 0x33, 0x22, 0x11, 5, 6, 7]);
        want.extend_from_slice(&[0, 8, 9, 10, 11]);
        want.extend_from_slice(&[0, 12, 13]);
        want.extend_from_slice(&q.creation_time.to_le_bytes());
        want.extend_from_slice(&(-10i32).to_le_bytes());
        want.extend_from_slice(&0x1234_5678i32.to_le_bytes());
        want.push(0x42);
        want.extend_from_slice(&q.unsecured_at.to_le_bytes());
        want.extend_from_slice(&q.unpack_at.to_le_bytes());
        want.extend_from_slice(&q.charge_use_skill.to_le_bytes());
        want.extend_from_slice(&0x0102_0304i32.to_le_bytes());
        want.extend_from_slice(&(-7i32).to_le_bytes());
        assert_eq!(body(&packet), want);

        q.type_ = 0;
        entries[0] = q;
        entries[19].type_ = 0;
        let empty = body(&SCGmDumpQuestsPacket {
            unit_id: 0x0003_0201,
            char_name: "Q".into(),
            quests: entries,
            flags: 0,
        });
        let mut want_empty = vec![1, 2, 3, 1, 0, b'Q'];
        want_empty.extend_from_slice(&0i32.to_le_bytes());
        want_empty.extend_from_slice(&0i32.to_le_bytes());
        assert_eq!(empty, want_empty);
    }

    fn q_detail_charge_time() -> [u8; 8] {
        0x1112_1314_1516_1718u64.to_le_bytes()
    }

    #[test]
    fn gm_dump_mate_and_slave_match_x2game() {
        let mut entries: [GmQuestEntry; 29] = std::array::from_fn(|_| GmQuestEntry::default());
        entries[19].type_ = 0x0102_0304;
        let mut want = Vec::new();
        want.extend_from_slice(&(-1i32).to_le_bytes());
        want.extend_from_slice(&[1, 0, b'M']);
        want.extend_from_slice(&2i32.to_le_bytes());
        want.extend_from_slice(&3i32.to_le_bytes());
        want.extend_from_slice(&4i32.to_le_bytes());
        want.push(5);
        want.extend_from_slice(&6u64.to_le_bytes());
        want.extend_from_slice(&7.5f64.to_le_bytes());
        want.extend_from_slice(&(-8.5f64).to_le_bytes());
        want.extend_from_slice(&9.5f32.to_le_bytes());
        want.extend_from_slice(&(-10.5f32).to_le_bytes());
        want.extend_from_slice(&11i32.to_le_bytes());
        want.extend_from_slice(&12i32.to_le_bytes());
        want.extend_from_slice(&13u64.to_le_bytes());
        for t in 14..24i32 {
            want.extend_from_slice(&t.to_le_bytes());
        }
        want.extend_from_slice(&0x0008_0000i32.to_le_bytes());
        want.extend_from_slice(&0x0102_0304i32.to_le_bytes());
        let mate = SCGmDumpMatePacket {
            type_: -1,
            name: "M".into(),
            type2: 2,
            exp: 3,
            mileage: 4,
            user_state: 5,
            item_id: 6,
            x: 7.5,
            y: -8.5,
            z: 9.5,
            rot: -10.5,
            hp: 11,
            mp: 12,
            dead_time: 13,
            types: std::array::from_fn(|i| 14 + i as i32),
            quests: entries.clone(),
        };
        assert_eq!(body(&mate), want);

        let q = GmQuestEntry {
            type_: 1,
            id: 2,
            byte12: 3,
            byte13: 4,
            stack_size: 5,
            detail: GmQuestDetail::Fixed {
                kind: 9,
                data: vec![0xDE, 0xAD, 0xBE, 0xEF],
            },
            creation_time: 6,
            lifespan_minutes: -7,
            field_type: 8,
            world_id: 9,
            unsecured_at: 10,
            unpack_at: 11,
            charge_use_skill: 12,
        };
        let mut slave_entries: [GmQuestEntry; 29] =
            std::array::from_fn(|_| GmQuestEntry::default());
        slave_entries[0] = q;
        let mut want = Vec::new();
        want.extend_from_slice(&(-2i32).to_le_bytes());
        want.extend_from_slice(&[1, 0, b'S']);
        for t in 1..=3i32 {
            want.extend_from_slice(&t.to_le_bytes());
        }
        want.extend_from_slice(&4u64.to_le_bytes());
        want.extend_from_slice(&[5, 6]);
        want.extend_from_slice(&7.25f64.to_le_bytes());
        want.extend_from_slice(&(-8.25f64).to_le_bytes());
        want.extend_from_slice(&9.5f32.to_le_bytes());
        want.extend_from_slice(&(-10.5f32).to_le_bytes());
        want.extend_from_slice(&11i32.to_le_bytes());
        want.extend_from_slice(&12u64.to_le_bytes());
        want.push(1);
        want.extend_from_slice(&13u64.to_le_bytes());
        want.extend_from_slice(&1i32.to_le_bytes());
        want.extend_from_slice(&1i32.to_le_bytes());
        want.extend_from_slice(&2u64.to_le_bytes());
        want.extend_from_slice(&[3, 4]);
        want.extend_from_slice(&5i32.to_le_bytes());
        want.extend_from_slice(&[9, 0xDE, 0xAD, 0xBE, 0xEF]);
        want.extend_from_slice(&6u64.to_le_bytes());
        want.extend_from_slice(&(-7i32).to_le_bytes());
        want.extend_from_slice(&8i32.to_le_bytes());
        want.push(9);
        want.extend_from_slice(&10u64.to_le_bytes());
        want.extend_from_slice(&11u64.to_le_bytes());
        want.extend_from_slice(&12u64.to_le_bytes());
        let slave = SCGmDumpSlavePacket {
            dbid: -2,
            name: "S".into(),
            type1: 1,
            type2: 2,
            type3: 3,
            item_id: 4,
            byte1: 5,
            byte2: 6,
            x: 7.25,
            y: -8.25,
            z: 9.5,
            rot: -10.5,
            hp: 11,
            dead_time: 12,
            hide_spawn_effect: true,
            field168: 13,
            quests: slave_entries,
        };
        assert_eq!(body(&slave), want);
    }

    fn char_custom_packet(ext: GmCharCustomExt) -> SCGmDumpCharCustomPacket {
        SCGmDumpCharCustomPacket {
            type_: -1,
            name: "N".into(),
            char_race: 2,
            char_gender: 3,
            level: 4,
            heir_exp: 5,
            health: 6,
            mana: 7,
            zid: 8,
            type2: 9,
            faction_name: "F".into(),
            type3: 10,
            family: 11,
            quests: std::array::from_fn(|_| GmQuestEntry::default()),
            flags: 12,
            abilities: [13, 14, 15],
            x: 16.5,
            y: -17.25,
            z: 18.5,
            ext,
            labor_power: 0x4546,
            last_labor_power: 47,
            local_labor_power: 48,
            dead_count: 49,
            dead_time: 50,
            rez_wait_duration: 51,
            rez_time: 52,
            rez_penalty_duration: 53,
            last_world_leave: 54,
            money_amount: 55,
            money_amount2: 56,
            crime_point: 57,
            crime_record: 58,
            crime_score: 59,
            delete_requested: 60,
            transfer_requested: 61,
            delete_delay: 62,
            consumed_lp: 63,
            bm_point: 64,
            money_amount3: 65,
            money_amount4: 66,
            auto_use_aa_point: 67,
            prev_point: 68,
            point: 69,
            gift: 70,
            updated: 71,
            force_name_change: 72,
            high_ability_rsc: 73,
        }
    }

    fn char_custom_prefix() -> Vec<u8> {
        let mut want = Vec::new();
        want.extend_from_slice(&(-1i32).to_le_bytes());
        want.extend_from_slice(&[1, 0, b'N']);
        want.extend_from_slice(&[2, 3, 4]);
        for v in 5..=9i32 {
            want.extend_from_slice(&v.to_le_bytes());
        }
        want.extend_from_slice(&[1, 0, b'F']);
        want.extend_from_slice(&10i32.to_le_bytes());
        want.extend_from_slice(&11i32.to_le_bytes());
        want.extend_from_slice(&0i32.to_le_bytes());
        want.extend_from_slice(&12i32.to_le_bytes());
        want.extend_from_slice(&[13, 14, 15]);
        want.extend_from_slice(&16.5f64.to_le_bytes());
        want.extend_from_slice(&(-17.25f64).to_le_bytes());
        want.extend_from_slice(&18.5f32.to_le_bytes());
        want
    }

    fn char_custom_tail(want: &mut Vec<u8>) {
        want.extend_from_slice(&0x4546u16.to_le_bytes());
        want.extend_from_slice(&47i64.to_le_bytes());
        want.extend_from_slice(&48u16.to_le_bytes());
        want.extend_from_slice(&49u16.to_le_bytes());
        want.extend_from_slice(&50i64.to_le_bytes());
        want.extend_from_slice(&51i32.to_le_bytes());
        want.extend_from_slice(&52i64.to_le_bytes());
        want.extend_from_slice(&53i32.to_le_bytes());
        want.extend_from_slice(&54i64.to_le_bytes());
        want.extend_from_slice(&55i64.to_le_bytes());
        want.extend_from_slice(&56i64.to_le_bytes());
        want.extend_from_slice(&57u16.to_le_bytes());
        want.extend_from_slice(&58i32.to_le_bytes());
        want.extend_from_slice(&59u16.to_le_bytes());
        want.extend_from_slice(&60i64.to_le_bytes());
        want.extend_from_slice(&61i64.to_le_bytes());
        want.extend_from_slice(&62i64.to_le_bytes());
        want.extend_from_slice(&63i32.to_le_bytes());
        want.extend_from_slice(&64i64.to_le_bytes());
        want.extend_from_slice(&65i64.to_le_bytes());
        want.extend_from_slice(&66i64.to_le_bytes());
        want.push(67);
        want.extend_from_slice(&68i32.to_le_bytes());
        want.extend_from_slice(&69i32.to_le_bytes());
        want.extend_from_slice(&70i32.to_le_bytes());
        want.extend_from_slice(&71i64.to_le_bytes());
        want.push(72);
        want.extend_from_slice(&73i32.to_le_bytes());
    }

    #[test]
    fn gm_dump_char_custom_matches_x2game() {
        // Full ext branch (ext != 0/1/2): sub_3C48E020.
        let ext = GmCharCustomExt {
            ext: 3,
            type1: 19,
            type2: 20,
            default_hair_color: 21,
            two_tone_hair: 22,
            two_tone_first_weight: 23.5,
            two_tone_second_weight: -24.5,
            type3: 25,
            type4: 26,
            type5: 27,
            weight: 28.5,
            part: GmCharCustomPart {
                type_: 29,
                weight: 30.5,
                scale: 31.5,
                rotate: -32.5,
                move_x: 0x3334,
                move_y: 0x3536,
            },
            packed_a: [0x05, 0x0106, 0x010203, 0x0405_0607, 0x08, 0x0109],
            packed_b: [1, 0x0102, 0x010203],
            weights: [33.0, 34.0, 35.0, 36.0, 37.0, 38.0],
            extra_weight: 39.5,
            lip: 40,
            left_pupil: 41,
            right_pupil: 42,
            eyebrow: 43,
            deco: 44,
            modifiers: "M".into(),
        };
        let mut want = char_custom_prefix();
        want.push(3);
        want.extend_from_slice(&19i32.to_le_bytes());
        want.extend_from_slice(&20i32.to_le_bytes());
        want.extend_from_slice(&21i32.to_le_bytes());
        want.extend_from_slice(&22i32.to_le_bytes());
        want.extend_from_slice(&23.5f32.to_le_bytes());
        want.extend_from_slice(&(-24.5f32).to_le_bytes());
        want.extend_from_slice(&25i32.to_le_bytes());
        want.extend_from_slice(&26i32.to_le_bytes());
        want.extend_from_slice(&27i32.to_le_bytes());
        want.extend_from_slice(&28.5f32.to_le_bytes());
        want.extend_from_slice(&29i32.to_le_bytes());
        want.extend_from_slice(&30.5f32.to_le_bytes());
        want.extend_from_slice(&31.5f32.to_le_bytes());
        want.extend_from_slice(&(-32.5f32).to_le_bytes());
        want.extend_from_slice(&0x3334u16.to_le_bytes());
        want.extend_from_slice(&0x3536u16.to_le_bytes());
        // packed_a[0..4] header 0b11_10_01_00 = 0xE4, then packed_a[4..6] (0x04).
        want.extend_from_slice(&[
            0xE4, 0x05, 0x06, 0x01, 0x03, 0x02, 0x01, 0x07, 0x06, 0x05, 0x04,
        ]);
        want.extend_from_slice(&[0x04, 0x08, 0x09, 0x01]);
        // packed_b[3]: header 0b00_10_01_00 = 0x24.
        want.extend_from_slice(&[0x24, 0x01, 0x02, 0x01, 0x03, 0x02, 0x01]);
        for w in [33.0f32, 34.0, 35.0, 36.0, 37.0, 38.0, 39.5] {
            want.extend_from_slice(&w.to_le_bytes());
        }
        for v in 40..=44i32 {
            want.extend_from_slice(&v.to_le_bytes());
        }
        want.extend_from_slice(&[1, 0, b'M']);
        char_custom_tail(&mut want);
        assert_eq!(body(&char_custom_packet(ext.clone())), want);

        // ext == 0: only the tag byte before the tail.
        let mut want0 = char_custom_prefix();
        want0.push(0);
        char_custom_tail(&mut want0);
        let mut ext0 = ext.clone();
        ext0.ext = 0;
        assert_eq!(body(&char_custom_packet(ext0)), want0);

        // ext == 1: first group only (no type3..weight, no part).
        let mut want1 = char_custom_prefix();
        want1.push(1);
        want1.extend_from_slice(&19i32.to_le_bytes());
        want1.extend_from_slice(&20i32.to_le_bytes());
        want1.extend_from_slice(&21i32.to_le_bytes());
        want1.extend_from_slice(&22i32.to_le_bytes());
        want1.extend_from_slice(&23.5f32.to_le_bytes());
        want1.extend_from_slice(&(-24.5f32).to_le_bytes());
        char_custom_tail(&mut want1);
        let mut ext1 = ext.clone();
        ext1.ext = 1;
        assert_eq!(body(&char_custom_packet(ext1)), want1);
    }

    #[test]
    fn gm_dump_substat_matches_x2game() {
        let values = GmSubStatValues {
            melee_dps: 1.0,
            ranged_dps: 2.0,
            spell_dps: 3.0,
            heal_dps: 4.0,
            armor: 5.0,
            armor_percent: 6.0,
            magic_resist: 7.0,
            magic_resist_percent: 8.0,
            move_speed: 9.0,
            casting_time: 10.0,
            main_hand_melee_speed: 11.0,
            off_hand_melee_speed: 12.0,
            melee_success_rate: 13.0,
            melee_critical_rate: 14.0,
            ranged_speed: 15.0,
            ranged_success_rate: 16.0,
            ranged_critical_rate: 17.0,
            bullseye: 18.0,
            spell_success_rate: 19.0,
            spell_critical_rate: 20.0,
            heal_critical_rate: 21.0,
            melee_parry_rate: 22.0,
            ranged_parry_rate: 23.0,
            block_rate: 24.0,
            dodge_rate: 25.0,
            flexibility: 26.0,
            battle_resist: 27.0,
            health_regen: 28.0,
            persistent_heal: 29.0,
            mana_regen: 30.0,
            persistent_mana: 31.0,
            string1: 32.0,
            dexterity: 33.0,
            stamina: 34.0,
            intelligence: 35.0,
            spirit: 36.0,
            melee_min_dps: 37.0,
            melee_max_dps: 38.0,
            ranged_min_dps: 39.0,
            ranged_max_dps: 40.0,
            casting_time_mul: 41.0,
            magic_effect_resist: 42.0,
            max_health: 43,
            max_mana: 44,
            global_cooldown: 45.0,
            attack_anim_speed: 46.0,
            gear_score: 47.0,
            bare_gear_score: 48.0,
            max_ability_resource: 49,
            ability_resource: 50.0,
            field348: 51.0,
        };
        let packet = SCGmDumpSubStatPacket {
            name: "H".into(),
            values,
        };
        assert_eq!(
            <SCGmDumpSubStatPacket as crate::net::packet::PacketDef>::OPCODE,
            0x2b1
        );
        let mut want = vec![1, 0, b'H'];
        for n in 1..=51 {
            if matches!(n, 43 | 44 | 49) {
                want.extend_from_slice(&(n as i32).to_le_bytes());
            } else {
                want.extend_from_slice(&(n as f32).to_le_bytes());
            }
        }
        assert_eq!(body(&packet), want);
    }
}
