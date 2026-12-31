//! The per-character collections loaded by `Character.Load()` and written by the select /
//! spawn packets: `ActionSlot[]`, `CharacterAbilities`, `CharacterActability`,
//! `CharacterSkills`, `CharacterAppellations`, `CharacterPortals`, `CharacterFriends`,
//! `CharacterBlocked`, `CharacterQuests` (rows only), `CharacterVisualOptions`,
//! `CountUnreadMail`, `Friend` / `Blocked` infos.

use aaemu_commons::{Marshal, MarshalError, PacketStream};

use crate::data::skills::HeirSkill;
use crate::data::world_data::Portal;
use crate::data::{CharacterData, SkillData};

/// `Character.MaxActionSlots`: 85 in 1.2, 133 in 3.5 (x2game `SCActionSlotsPacket` serializer
/// `sub_3C41BF00` loops 133 slots).
pub const MAX_ACTION_SLOTS: usize = 133;

/// `ActionSlotType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActionSlotType {
    #[default]
    None,
    ItemType,
    Spell,
    Macro,
    ItemId,
    RidePetSpell,
    BattlePetSpell,
    /// Unknown byte (C# logs "Unknown ActionSlotType!" and writes no id).
    Unknown(u8),
}

impl ActionSlotType {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::None,
            1 => Self::ItemType,
            2 => Self::Spell,
            3 => Self::Macro,
            4 => Self::ItemId,
            5 => Self::RidePetSpell,
            6 => Self::BattlePetSpell,
            o => Self::Unknown(o),
        }
    }
    pub fn as_u8(self) -> u8 {
        match self {
            Self::None => 0,
            Self::ItemType => 1,
            Self::Spell => 2,
            Self::Macro => 3,
            Self::ItemId => 4,
            Self::RidePetSpell => 5,
            Self::BattlePetSpell => 6,
            Self::Unknown(o) => o,
        }
    }
}

/// `ActionSlot`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ActionSlot {
    pub kind: ActionSlotType,
    pub action_id: u64,
}

/// Writes the slot list the way `SCActionSlotsPacket.Write` / `GetActionSlotsAsBlob` do.
pub fn write_action_slots(slots: &[ActionSlot], s: &mut PacketStream, packet: bool) {
    for slot in slots {
        s.write_u8(slot.kind.as_u8());
        match slot.kind {
            ActionSlotType::None => {}
            ActionSlotType::ItemType
            | ActionSlotType::Spell
            | ActionSlotType::RidePetSpell
            | ActionSlotType::BattlePetSpell => {
                s.write_u32(slot.action_id as u32);
            }
            ActionSlotType::ItemId => {
                s.write_u64(slot.action_id);
            }
            ActionSlotType::Macro | ActionSlotType::Unknown(_) => {
                if packet {
                    tracing::error!("SCActionSlotsPacket, Unknown ActionSlotType!");
                } else {
                    tracing::error!("GetActionSlotsAsBlob, Unknown ActionSlotType!");
                }
            }
        }
    }
}

/// `LoadActionSlots(PacketStream slotsBlob)`: reads into existing slots. C# `ReadByte` past the
/// end logs and returns 0, so a short blob leaves the remaining slots `None`.
pub fn read_action_slots(slots: &mut [ActionSlot], blob: &[u8]) {
    let mut s = PacketStream::from_bytes(blob.to_vec());
    for slot in slots.iter_mut() {
        let kind = ActionSlotType::from_u8(s.read_u8().unwrap_or(0));
        slot.kind = kind;
        match kind {
            ActionSlotType::None => {}
            ActionSlotType::ItemType
            | ActionSlotType::Spell
            | ActionSlotType::RidePetSpell
            | ActionSlotType::BattlePetSpell => {
                slot.action_id = u64::from(s.read_u32().unwrap_or(0));
            }
            ActionSlotType::ItemId => slot.action_id = s.read_u64().unwrap_or(0),
            _ => tracing::error!("LoadActionSlots, Unknown ActionSlotType!"),
        }
    }
}

/// `AbilityType`.
pub mod ability {
    pub const GENERAL: u8 = 0;
    pub const DEATH: u8 = 5;
    pub const NONE: u8 = 13;
}

/// `Ability`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ability {
    pub id: u8,
    pub order: u8,
    pub exp: i32,
}

/// `CharacterAbilities`: abilities 1..=12 in dictionary order (3.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterAbilities {
    pub abilities: Vec<Ability>,
}

impl Default for CharacterAbilities {
    fn default() -> Self {
        Self {
            abilities: (1..13)
                .map(|id| Ability {
                    id,
                    order: 255,
                    exp: 0,
                })
                .collect(),
        }
    }
}

impl CharacterAbilities {
    pub fn get_mut(&mut self, id: u8) -> Option<&mut Ability> {
        self.abilities.iter_mut().find(|a| a.id == id)
    }

    /// `SetAbility(id, order)`.
    pub fn set_ability(&mut self, id: u8, order: u8) {
        if let Some(a) = self.get_mut(id) {
            a.order = order;
        }
    }

    /// `Load` row: replaces the entry (orders from the active abilities).
    pub fn load_row(&mut self, id: u8, exp: i32, actives: [u8; 3]) {
        let mut a = Ability {
            id,
            order: 255,
            exp,
        };
        if id == actives[0] {
            a.order = 0;
        }
        if id == actives[1] {
            a.order = 1;
        }
        if id == actives[2] {
            a.order = 2;
        }
        match self.abilities.iter_mut().find(|x| x.id == id) {
            Some(x) => *x = a,
            None => self.abilities.push(a),
        }
    }
}

/// `Actability`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Actability {
    pub id: u32,
    pub point: i32,
    pub step: u8,
}

/// `CharacterActability` (insertion order).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CharacterActability {
    pub actabilities: Vec<Actability>,
}

impl CharacterActability {
    /// New characters: one entry per `actability_groups` row.
    pub fn for_new_character(data: &CharacterData) -> Self {
        Self {
            actabilities: data
                .actabilities
                .iter()
                .map(|t| Actability {
                    id: t.id,
                    point: 0,
                    step: 0,
                })
                .collect(),
        }
    }
}

/// `Skill`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Skill {
    pub id: u32,
    pub level: u8,
}

/// `CharacterSkills` (`Skills` and `PassiveBuffs` in insertion order).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CharacterSkills {
    pub skills: Vec<Skill>,
    pub passive_buffs: Vec<u32>,
    /// `_removed`.
    pub removed: Vec<u32>,
    /// `_heirSelections`: selected heir skills keyed by group id in insertion order.
    pub heir_selections: Vec<HeirSkill>,
    /// `_saveHeirSelections`: whether the selections are written on the next save.
    pub heir_selections_dirty: bool,
    /// `_comboFollowUps` (skill id -> expiry unix ms).
    pub combo_followups: std::collections::HashMap<u32, i64>,
}

impl CharacterSkills {
    /// `CharacterSkills.OpenComboFollowUp(skillId, durationMilliseconds)`.
    pub fn open_combo_followup(&mut self, skill_id: u32, duration_ms: i32, now_ms: i64) {
        if skill_id == 0 || duration_ms <= 0 {
            return;
        }
        let expires = now_ms.saturating_add(i64::from(duration_ms));
        let slot = self.combo_followups.entry(skill_id).or_insert(expires);
        *slot = (*slot).max(expires);
    }

    /// `CharacterSkills.HasComboFollowUp(skillId)`.
    pub fn has_combo_followup(&mut self, skill_id: u32, now_ms: i64) -> bool {
        let Some(expires) = self.combo_followups.get(&skill_id).copied() else {
            return false;
        };
        if expires > now_ms {
            return true;
        }
        self.combo_followups.remove(&skill_id);
        false
    }

    /// `GetUsedSkillPoints(ability)` (`ability == 0` = all).
    pub fn used_skill_points(&self, data: &SkillData, ability: u8) -> i32 {
        let mut points = 0;
        for s in &self.skills {
            if let Some(t) = data.skill(s.id) {
                if ability == 0 || t.ability_id == ability {
                    points += t.skill_points;
                }
            }
        }
        for b in &self.passive_buffs {
            let a = data.passive_buff(*b).map_or(0, |t| t.ability_id);
            if ability == 0 || a == ability {
                points += 1;
            }
        }
        points
    }

    /// `AddSkill(template, level, packet)`: the level is recomputed from the ability level.
    pub fn add_skill_template(&mut self, data: &SkillData, skill_id: u32, ab_level: i32) {
        let Some(t) = data.skill(skill_id) else {
            return;
        };
        let level = t.level_for(ab_level);
        if self.skills.iter().any(|s| s.id == skill_id) {
            // Dictionary.Add throws on duplicates.
            tracing::error!("AddSkill: skill {skill_id} already learned");
            return;
        }
        self.skills.push(Skill { id: t.id, level });
    }
}

/// `CharacterAppellations`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CharacterAppellations {
    pub appellations: Vec<u32>,
    pub active: u32,
}

/// `VisitedDistrict` (`#313`: tracks per-portal omissions so deleting one recall destination
/// does not wipe sibling destinations in the same sub-zone).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisitedDistrict {
    pub id: u32,
    pub sub_zone: u32,
    pub owner: u32,
    pub omitted_portal_ids: Vec<u32>,
}

/// `AbilitySetResponseType` (`sbyte` on the wire).
pub struct AbilitySetResponseType;

impl AbilitySetResponseType {
    pub const FAILED: i8 = 0;
    pub const SAVED: i8 = 1;
    pub const CHANGED: i8 = 2;
    pub const DELETED: i8 = 3;
}

/// `AbilitySetInfo` (3.5 ability set save slot): three normal abilities, three high
/// abilities, saved active skills (`Types`) and passive buffs (`ExtraTypes`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AbilitySetInfo {
    pub saved_ability_sets: [u8; 3],
    pub saved_high_ability_sets: [u8; 3],
    pub types: Vec<u32>,
    pub extra_types: Vec<u32>,
}

/// `CharacterSkillActiveTypes` (3.5): `skill_active_types(owner, skill_id, active_type)`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CharacterSkillActiveTypes {
    pub entries: Vec<(u32, u8)>,
}

impl CharacterSkillActiveTypes {
    /// `TryGet(skillId, out activeType)`.
    pub fn get(&self, skill_id: u32) -> Option<u8> {
        self.entries
            .iter()
            .find(|&&(id, _)| id == skill_id)
            .map(|&(_, ty)| ty)
    }

    /// `Set(skillId, activeType)` (the caller sends `SCSkillActiveTypeChangedPacket`).
    pub fn set(&mut self, skill_id: u32, active_type: u8) {
        if let Some(entry) = self.entries.iter_mut().find(|(id, _)| *id == skill_id) {
            entry.1 = active_type;
        } else {
            self.entries.push((skill_id, active_type));
        }
    }
}

/// One `character_arena_visits` row for today (`VisitCountItem`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ArenaVisit {
    pub zone_id: i32,
    pub data: u32,
    pub count: i32,
}

/// `CharacterPortals`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CharacterPortals {
    pub private_portals: Vec<Portal>,
    pub visited_districts: Vec<VisitedDistrict>,
    /// `DistrictPortals` (populated from the recall data).
    pub district_portals: Vec<Portal>,
    /// Sub-zone guarded once at login so initial `CSNotifySubZonePacket` does not immediately
    /// rediscover omitted portals (`#313`).
    pub login_sub_zone_guard: Option<u32>,
}

impl CharacterPortals {
    /// `PopulateDistrictPortals`.
    pub fn populate_district_portals(&mut self, data: &crate::data::PortalData) {
        self.district_portals.clear();
        for v in &self.visited_districts {
            let Some(portals) = data.recall_by_sub_zone(v.sub_zone) else {
                continue;
            };
            for p in portals {
                if v.omitted_portal_ids.contains(&p.id) {
                    continue;
                }
                if !self.district_portals.iter().any(|x| x.id == p.id) {
                    self.district_portals.push(p.clone());
                }
            }
        }
    }
}

/// `FriendTemplate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FriendEntry {
    pub id: u32,
    pub friend_id: u32,
    pub owner: u32,
}

/// `Friend` (what `SCFriendsPacket` / `SCFriendStatusChangedPacket` write).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FriendInfo {
    pub character_id: u32,
    pub name: String,
    pub race: u8,
    pub level: u8,
    /// 3.5 `Friend.HeirLevel` (`sub_3C48B760`): one byte between level and health.
    pub heir_level: u8,
    pub health: i32,
    pub abilities: [u8; 3],
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub zone_id: u32,
    pub in_party: bool,
    pub is_online: bool,
    pub last_world_leave_time: i64,
}

impl Marshal for FriendInfo {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.character_id)
            .write_str(&self.name)
            .write_u8(self.race)
            .write_u8(self.level)
            .write_u8(self.heir_level)
            .write_i32(self.health)
            .write_u8(self.abilities[0])
            .write_u8(self.abilities[1])
            .write_u8(self.abilities[2])
            .write_i64(crate::models::character::convert_long(self.x))
            .write_i64(crate::models::character::convert_long(self.y))
            .write_f32(self.z)
            .write_u32(self.zone_id)
            .write_u32(0) // type(id)
            .write_bool(self.in_party)
            .write_bool(self.is_online)
            .write_i64(self.last_world_leave_time);
    }
}

/// `Blocked`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BlockedInfo {
    pub character_id: u32,
    pub name: String,
}

impl Marshal for BlockedInfo {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.character_id).write_str(&self.name);
    }
}

/// `CompletedQuest` (`Body` kept as the stored bytes). `Default` is the parameterless C#
/// constructor (`Body` null = empty).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompletedQuest {
    /// Block id (`questId / 64`). The C# `ushort` wrapped for quest ids >= 4194304 (the event
    /// quests 8000001-8000004) and marked another, nonexistent quest; the column is 32 bits
    /// wide, so the full block id is kept. The client wire (`SCCompletedQuests`) is 16 bits.
    pub id: u32,
    pub body: Vec<u8>,
}

impl CompletedQuest {
    /// `new CompletedQuest(id)`: `Body = new BitArray(64)` (8 zero bytes).
    pub fn new(id: u32) -> Self {
        Self {
            id,
            body: vec![0; 8],
        }
    }

    /// `quest.Body.CopyTo(new byte[8])`.
    pub fn body8(&self) -> [u8; 8] {
        let mut b = [0u8; 8];
        let n = self.body.len().min(8);
        b[..n].copy_from_slice(&self.body[..n]);
        b
    }
}

/// An active `Quest` as stored in the `quests` table (`ReadData` / `WriteData`) and written
/// by `Quest.Write`. The live quest objects are `systems::quests::state::Quest`; these rows
/// are re-derived from them after every quest operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveQuest {
    pub id: u32,
    pub template_id: u32,
    pub status: u8,
    pub objectives: [i32; 5],
    pub step: u8,
    pub acceptor_type: u8,
    pub component_id: u32,
    pub acceptor_id: u32,
    /// `Time` (quest time limit end) as unix ms; `DateTime.MinValue` is
    /// `-62_135_596_800_000`, `DateTime.MaxValue` `253_402_300_799_999`.
    pub time_ms: i64,
    /// Per-act `QuestActEtcItemObtain` progress (`#108`), persisted as an optional version-1 tail.
    pub etc_item_obtain_progress: Vec<(u32, i32)>,
}

impl ActiveQuest {
    /// `DateTime.MinValue` / `MaxValue` in unix ms.
    pub const DATETIME_MIN_MS: i64 = -62_135_596_800_000;
    pub const DATETIME_MAX_MS: i64 = 253_402_300_799_999;
    const ETC_ITEM_OBTAIN_VERSION: u8 = 1;

    /// `ReadData` (the step / objectives part; `Quest.ReadData` also runs the step change).
    /// Stored quest deadlines are Unix seconds, independent of the network datetime helper.
    pub fn read_data(&mut self, data: &[u8]) -> Result<(), MarshalError> {
        let mut s = PacketStream::from_bytes(data.to_vec());
        self.etc_item_obtain_progress.clear();
        for o in self.objectives.iter_mut() {
            *o = s.read_i32()?;
        }
        self.step = s.read_u8()?;
        self.acceptor_type = s.read_u8()?;
        self.component_id = s.read_u32()?;
        self.acceptor_id = s.read_u32()?;
        let t = s.read_i64()?;
        self.time_ms = if t < 0 {
            Self::DATETIME_MIN_MS
        } else {
            t.saturating_mul(1000).min(Self::DATETIME_MAX_MS)
        };
        if s.remaining() >= 2 {
            let ver = s.read_u8()?;
            if ver == Self::ETC_ITEM_OBTAIN_VERSION {
                let count = usize::from(s.read_u8()?);
                for _ in 0..count {
                    if s.remaining() < 8 {
                        break;
                    }
                    let act_id = s.read_u32()?;
                    let progress = s.read_i32()?;
                    if progress > 0 {
                        self.etc_item_obtain_progress.push((act_id, progress));
                    }
                }
            }
        }
        Ok(())
    }

    /// `Helpers.UnixTime(Time)` (seconds, 0 before the epoch).
    pub fn time_seconds(&self) -> i64 {
        if self.time_ms <= Self::DATETIME_MIN_MS || self.time_ms < 0 {
            0
        } else {
            self.time_ms / 1000
        }
    }

    /// `WriteData`.
    pub fn write_data(&self) -> Vec<u8> {
        let mut s = PacketStream::new();
        for o in self.objectives {
            s.write_i32(o);
        }
        s.write_u8(self.step)
            .write_u8(self.acceptor_type)
            .write_u32(self.component_id)
            .write_u32(self.acceptor_id)
            .write_i64(self.time_seconds());
        if !self.etc_item_obtain_progress.is_empty() {
            let entries: Vec<(u32, i32)> = self
                .etc_item_obtain_progress
                .iter()
                .copied()
                .filter(|&(_, progress)| progress > 0)
                .take(usize::from(u8::MAX))
                .collect();
            if !entries.is_empty() {
                s.write_u8(Self::ETC_ITEM_OBTAIN_VERSION)
                    .write_u8(entries.len() as u8);
                for (act_id, progress) in entries {
                    s.write_u32(act_id).write_i32(progress);
                }
            }
        }
        s.into_bytes()
    }

    /// `LeftTime` (ms until `Time`, -1 when passed; the double -> int cast saturates).
    pub fn left_time(&self, now_ms: i64) -> i32 {
        if self.time_ms > now_ms {
            (self.time_ms - now_ms).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
        } else {
            -1
        }
    }

    /// `Quest.Write` (`now_ms` = `DateTime.UtcNow` for `LeftTime` and `acceptTime`).
    pub fn write(&self, s: &mut PacketStream, now_ms: i64) {
        let left_time = self.left_time(now_ms);
        s.write_i64(i64::from(self.id)) // Id (long)
            .write_u32(self.template_id)
            .write_u8(self.status);
        for o in self.objectives {
            s.write_i32(o);
        }
        s.write_bool(false) // isCheckSet
            .write_bc(0) // ObjId
            .write_u32(0) // type(id)
            .write_bc(0) // ObjId
            .write_bc(0) // ObjId
            .write_i32(left_time) // quest time limit
            .write_u32(if left_time == -1 {
                0
            } else {
                self.component_id
            })
            .write_i64(0) // DoodadId
            .write_i64(now_ms.div_euclid(1000)) // acceptTime
            .write_u8(self.acceptor_type)
            .write_u32(self.acceptor_id);
    }
}

/// `CharacterQuests` (data only; quest logic is a later phase).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CharacterQuests {
    pub active: Vec<ActiveQuest>,
    pub completed: Vec<CompletedQuest>,
    /// `_removed` (template ids).
    pub removed: Vec<u32>,
}

/// `CharacterVisualOptions`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VisualOptions {
    pub flag: u8,
    pub stp: Option<[u8; 6]>,
    pub helmet: bool,
    pub back_holdable: bool,
    pub cosplay: bool,
    pub cosplay_backpack: bool,
    pub cosplay_visual: bool,
}

impl VisualOptions {
    /// `Read`.
    pub fn read(s: &mut PacketStream) -> Result<Self, MarshalError> {
        let mut v = VisualOptions {
            flag: s.read_u8()?,
            ..Default::default()
        };
        v.read_fields(s, v.flag)?;
        Ok(v)
    }

    fn read_fields(&mut self, s: &mut PacketStream, flag: u8) -> Result<(), MarshalError> {
        if flag & 1 == 1 {
            let b = s.read_bytes(6)?;
            self.stp = Some(b.try_into().expect("6 bytes"));
        }
        if flag & 2 == 2 {
            self.helmet = s.read_bool()?;
        }
        if flag & 4 == 4 {
            self.back_holdable = s.read_bool()?;
        }
        if flag & 8 == 8 {
            self.cosplay = s.read_bool()?;
        }
        if flag & 16 == 16 {
            self.cosplay_backpack = s.read_bool()?;
        }
        if flag & 32 == 32 {
            self.cosplay_visual = s.read_bool()?;
        }
        Ok(())
    }

    /// `Write(stream)` (used by character creation packets): writes the stored flag byte and
    /// then the fields it selects. `None` when `Stp` is null (C# `Write((byte[])null)` throws,
    /// which aborts the enclosing `PacketMarshaler` write and truncates the packet).
    pub fn write_all(&self, s: &mut PacketStream) -> Option<()> {
        s.write_u8(self.flag);
        self.write_with_flag(s, self.flag)
    }

    /// `Write(stream, flag)`: writes only the fields selected by `flag` (no flag byte).
    /// `None` when bit 0 asks for `Stp` and it is null.
    pub fn write_with_flag(&self, s: &mut PacketStream, flag: u8) -> Option<()> {
        if flag & 1 == 1 {
            s.write_raw(self.stp.as_ref()?);
        }
        if flag & 2 == 2 {
            s.write_bool(self.helmet);
        }
        if flag & 4 == 4 {
            s.write_bool(self.back_holdable);
        }
        if flag & 8 == 8 {
            s.write_bool(self.cosplay);
        }
        if flag & 16 == 16 {
            s.write_bool(self.cosplay_backpack);
        }
        if flag & 32 == 32 {
            s.write_bool(self.cosplay_visual);
        }
        Some(())
    }

    /// `WriteOptions` (the 1.2 `SCUnitStatePacket` block): `Stp` + the four option booleans.
    /// `None` when `Stp` is null.
    pub fn write_options(&self, s: &mut PacketStream) -> Option<()> {
        s.write_raw(self.stp.as_ref()?);
        s.write_bool(self.helmet)
            .write_bool(self.back_holdable)
            .write_bool(self.cosplay)
            .write_bool(self.cosplay_backpack);
        Some(())
    }
}

/// `CountUnreadMail`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CountUnreadMail {
    pub total_sent: i32,
    pub total_received: i32,
    pub total_mia_received: i32,
    pub total_commercial_received: i32,
    pub unread_sent: i32,
    pub unread_received: i32,
    pub unread_mia_received: i32,
    pub unread_commercial_received: i32,
}

/// `UnitAttribute.Fai` (5): the "no attribute" sentinel of the pending offer fields.
pub const BLESS_UTHSTIN_NONE: u8 = 5;

/// `CharacterBlessUthstin` (3.5 restorative stat shrine).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlessUthstin {
    /// Applied Str / Dex / Sta / Int / Spi deltas.
    pub applied: [i32; 5],
    pub extend_max_stats: i32,
    pub apply_extend_count: i32,
    pub normal_apply_count: i32,
    pub special_apply_count: i32,
    /// `PendingRise` / `PendingDrop` (UnitAttribute byte, `Fai` = none).
    pub pending_rise: u8,
    pub pending_drop: u8,
    pub pending_rise_points: i32,
    pub pending_drop_points: i32,
    pub pending_skill_type: i32,
}

impl Default for BlessUthstin {
    fn default() -> Self {
        Self {
            applied: [0; 5],
            extend_max_stats: 0,
            apply_extend_count: 0,
            normal_apply_count: 0,
            special_apply_count: 0,
            pending_rise: BLESS_UTHSTIN_NONE,
            pending_drop: BLESS_UTHSTIN_NONE,
            pending_rise_points: 0,
            pending_drop_points: 0,
            pending_skill_type: 0,
        }
    }
}

impl BlessUthstin {
    /// `WriteStats(stream)`: applied[0..5] i32, then extendMaxStats, applyExtendCount,
    /// normalApplyCount, specialApplyCount (3.5 order).
    pub fn write_stats(&self, s: &mut PacketStream) {
        for v in self.applied {
            s.write_i32(v);
        }
        s.write_i32(self.extend_max_stats)
            .write_i32(self.apply_extend_count)
            .write_i32(self.normal_apply_count)
            .write_i32(self.special_apply_count);
    }
}

impl Marshal for CountUnreadMail {
    fn write(&self, s: &mut PacketStream) {
        s.write_i32(self.total_sent)
            .write_i32(self.total_received)
            .write_i32(self.total_mia_received)
            .write_i32(self.total_commercial_received)
            .write_i32(self.unread_sent)
            .write_i32(self.unread_received)
            .write_i32(self.unread_mia_received)
            .write_i32(self.unread_commercial_received);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_slot_blob_roundtrip() {
        let mut slots = [ActionSlot::default(); MAX_ACTION_SLOTS];
        slots[1] = ActionSlot {
            kind: ActionSlotType::Spell,
            action_id: 7,
        };
        slots[2] = ActionSlot {
            kind: ActionSlotType::ItemId,
            action_id: 0x0102_0304_0506,
        };
        let mut s = PacketStream::new();
        write_action_slots(&slots, &mut s, false);
        assert_eq!(s.len(), MAX_ACTION_SLOTS + 4 + 8);
        let mut back = [ActionSlot::default(); MAX_ACTION_SLOTS];
        read_action_slots(&mut back, s.as_bytes());
        assert_eq!(back, slots);
    }

    #[test]
    fn add_skill_template_saturates_a_level_below_the_ability_requirement() {
        // Skill 10385 (the 1.2 data's retired rows): ability_level 99, level_step 3. The level
        // cap is 55, so the C# formula yields (55 - 99) / 3 + 1 = -13; `as u8` wrote 243, which
        // the signed TINYINT `skills.level` rejects (1264) and every character save failed.
        let mut data = SkillData::default();
        data.add_skill(crate::data::skills::SkillTemplate {
            id: 10385,
            ability_id: 1,
            ability_level: 99,
            level_step: 3,
            skill_points: 1,
            ..Default::default()
        });
        let mut skills = CharacterSkills::default();
        skills.add_skill_template(&data, 10385, 55);
        assert_eq!(
            skills.skills,
            [Skill {
                id: 10385,
                level: 1
            }]
        );
        assert!(skills.skills[0].level <= i8::MAX as u8);
    }

    #[test]
    fn add_skill_template_keeps_a_reached_level() {
        let mut data = SkillData::default();
        data.add_skill(crate::data::skills::SkillTemplate {
            id: 5,
            ability_id: 1,
            ability_level: 10,
            level_step: 5,
            ..Default::default()
        });
        let mut skills = CharacterSkills::default();
        skills.add_skill_template(&data, 5, 55);
        assert_eq!(skills.skills, [Skill { id: 5, level: 10 }]);
    }

    #[test]
    fn quest_data_roundtrip_and_write() {
        let mut q = ActiveQuest {
            id: 1,
            template_id: 2,
            status: 3,
            objectives: [1, 2, 3, 4, 5],
            step: 6,
            acceptor_type: 1,
            component_id: 9,
            acceptor_id: 10,
            // DateTime.MinValue is written as 0 and reads back as the epoch
            time_ms: 0,
            etc_item_obtain_progress: Vec::new(),
        };
        let data = q.write_data();
        assert_eq!(data.len(), 20 + 1 + 1 + 4 + 4 + 8);
        let mut r = q.clone();
        r.objectives = [0; 5];
        r.read_data(&data).unwrap();
        assert_eq!(r, q);
        let mut s = PacketStream::new();
        q.write(&mut s, 5_000);
        assert_eq!(
            s.len(),
            8 + 4 + 1 + 20 + 1 + 3 + 4 + 3 + 3 + 4 + 4 + 8 + 8 + 1 + 4
        );
        // LeftTime -1 -> component id written as 0.
        let b = s.as_bytes();
        assert_eq!(b[47..51], (-1i32).to_le_bytes());
        assert_eq!(b[51..55], [0, 0, 0, 0]);
        // A saved deadline survives reload without becoming an unlimited timer.
        q.time_ms = 120_000;
        let mut r = q.clone();
        r.read_data(&q.write_data()).unwrap();
        assert_eq!(r.time_ms, 120_000);
        assert_eq!(r.left_time(5_000), 115_000);
        assert_eq!(r.time_seconds(), 120);
    }

    #[test]
    fn visual_options_read_and_null_stp() {
        let mut s = PacketStream::from_bytes(vec![0x3F, 1, 2, 3, 4, 5, 6, 1, 0, 1, 0, 1, 1]);
        let v = VisualOptions::read(&mut s).unwrap();
        assert!(v.cosplay_visual);
        let mut out = PacketStream::new();
        v.write_all(&mut out).unwrap();
        assert_eq!(out.as_bytes(), &[0x3F, 1, 2, 3, 4, 5, 6, 1, 0, 1, 0, 1]);
        let mut only_20 = PacketStream::new();
        v.write_with_flag(&mut only_20, 0x20).unwrap();
        assert_eq!(only_20.as_bytes(), &[1]);
        let mut s = PacketStream::from_bytes(vec![0x02, 1]);
        let v = VisualOptions::read(&mut s).unwrap();
        assert!(v.write_options(&mut PacketStream::new()).is_none());
        // Flag 0x02 selects only `helmet`; `stp` is not needed for `write_all`.
        assert!(v.write_all(&mut PacketStream::new()).is_some());
        let mut flag_only = PacketStream::new();
        assert!(v.write_with_flag(&mut flag_only, 0x20).is_some());
        assert_eq!(flag_only.as_bytes(), &[0]);
        assert!(v.write_with_flag(&mut PacketStream::new(), 0x01).is_none());
    }
}

#[cfg(test)]
#[path = "completed_quest_tests.rs"]
mod completed_quest_tests;
