//! The bookkeeping half of `Models/Game/Units/Buffs` + `Models/Game/Skills/Buff`: indices,
//! durations, stack rules (`Refresh` / `ChargeRefresh` / `MaxStack`), `GetAllBuffs`,
//! `CheckBuff`, persistence rules (`ShouldPersistBuff`) and the `NetBuff` wire format.
//!
//! Behaviour hooks: every effect that enters, is refreshed in or leaves `_effects` queues a
//! [`BuffEvent`]; the owner drains them with `systems::dispatch_buff_events` once its lock is
//! released, which hands them to the skills subsystem (`systems::UnitHooks::on_buff_event`).
//!
//! The buff behaviour (`BuffTemplate.Start` / `Dispel`, effect / dispel tasks, tolerance
//! counters, triggers, `TriggerRemoveOn`, tag checks, modifier-cache updates,
//! `SCBuffCreatedPacket` broadcasts) is `systems::skills::buffs`.

use std::sync::atomic::{AtomicU64, Ordering};

use std::sync::{Arc, Weak};

use aaemu_commons::PacketStream;

use crate::data::skills::{save_rule, stack_rule, BuffKind, BuffTemplate};
use crate::world::{DoodadRef, WorldObject};

/// `Buffs.GearBonusesIndex` / `FirstBuffIndex`.
pub const GEAR_BONUSES_INDEX: u32 = 1;
const FIRST_BUFF_INDEX: u32 = GEAR_BONUSES_INDEX + 1;
/// `Buffs.MinimumBuffDurationToSave`.
const MINIMUM_BUFF_DURATION_TO_SAVE: i32 = 60_000;

/// `BuffConstants.LoggedOn`.
pub const BUFF_LOGGED_ON: u32 = 2423;

static NEXT_BUFF_INSTANCE: AtomicU64 = AtomicU64::new(1);

/// `SkillCaster` as written by `SkillCaster.Write` (type + bc obj id). Only `SkillCasterUnit`
/// is used by this phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SkillCaster {
    pub kind: u8,
    pub obj_id: u32,
}

/// Keeps the original environmental doodad source for periodic ticks after its world object is deleted.
#[derive(Clone)]
pub struct DoodadBuffOrigin(pub DoodadRef);

impl std::fmt::Debug for DoodadBuffOrigin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("DoodadBuffOrigin")
            .field(&self.0.obj_id)
            .finish()
    }
}

impl PartialEq for DoodadBuffOrigin {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Keeps the original source generation after the numeric object ID is recycled.
#[derive(Debug, Clone)]
pub(crate) struct BuffCasterRef(Weak<dyn Send + Sync>);

impl PartialEq for BuffCasterRef {
    fn eq(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.0, &other.0)
    }
}

impl BuffCasterRef {
    pub(crate) fn of(source: &WorldObject) -> Option<Self> {
        let handle: Arc<dyn Send + Sync> = match source {
            WorldObject::Player(unit) => unit.clone(),
            WorldObject::Npc(unit) => unit.clone(),
            WorldObject::Slave(unit) => unit.clone(),
            WorldObject::Mate(unit) => unit.clone(),
            WorldObject::House(unit) => unit.clone(),
            WorldObject::Transfer(unit) => unit.clone(),
            WorldObject::Shipyard(unit) => unit.clone(),
            WorldObject::Gimmick(unit) => unit.clone(),
            WorldObject::Doodad(_) => return None,
        };
        Some(Self(Arc::downgrade(&handle)))
    }
}

/// `Buff`.
#[derive(Debug, Clone, PartialEq)]
pub struct Buff {
    pub index: u32,
    /// Internal lifetime identity. Explicit/wrapped indices can be reused; refreshes keep
    /// this identity. Not serialized or persisted, and assigned only on insertion.
    pub(crate) instance_id: u64,
    pub template: BuffTemplate,
    pub skill_caster: SkillCaster,
    /// `Caster?.Id` / `Caster?.Level` (`None` = no caster unit).
    pub caster: Option<(u32, u8)>,
    pub duration: i32,
    /// `BaseDuration` (the authored duration before restore reconstruction).
    pub base_duration: i32,
    pub tick: f64,
    /// `StartTime` (unix ms).
    pub start_time_ms: i64,
    pub charge: i32,
    /// `_chargeInitialized` (3.5).
    pub charge_initialized: bool,
    pub passive: bool,
    pub ab_level: u32,
    /// `IsRestored` (loaded from `character_active_buffs`).
    pub is_restored: bool,
    /// `RestoredSourceKind` (`persisted_source_kind::*`).
    pub restored_source_kind: u8,
    /// `RestoredCasterId`.
    pub restored_caster_id: u32,
    /// `SourceLife` (`Caster.Events.BuffSourceLife` when the buff was created).
    pub source_life: Option<[u8; 16]>,
    /// `Stack` (3.5 `Multiple` / `Independent` stacks).
    pub stack: i32,
    /// `Count` written by `NetBuff` (`WriteBuff`).
    pub net_count: i32,
    pub in_use: bool,
    /// `Skill?.Template.Id` (0 = not from a skill).
    pub skill_id: u32,
    /// Target object id of the skill that created this buff (0 = none).
    pub skill_target_obj_id: u32,
    // ---- runtime state of the skills subsystem (`systems::skills::buffs`) ----
    /// `State` (`EffectState`: 0 Created, 1 Acting, 2 Finishing, 3 Finished).
    pub state: u8,
    /// `_count` (remaining ticks, -1 = endless).
    pub count: i32,
    /// `Caster?.ObjId` (0 = no caster unit).
    pub caster_obj_id: u32,
    /// `Skill?.Level` (1 when not from a skill).
    pub skill_level: u8,
    /// `SkillCaster.Write` bytes when they differ from `(type, objId)` (item / mount casters).
    pub skill_caster_bytes: Vec<u8>,
    /// Timer generation: a scheduled dispel task only acts while it matches.
    pub task_gen: u64,
    /// 3.5 `BuffTrigger.RearmTimeTrigger` generation: scheduled `Time` trigger tasks only act
    /// while it matches (a refresh re-arms and cancels the previous timers).
    pub trigger_time_gen: u64,
    /// `replace` argument of the pending `Exit` (passed on to `Dispel`).
    pub exit_replace: bool,
    /// Never persisted with the character (battlefield buffs, which are granted for one match
    /// and removed on leave): `should_persist` is false whatever the template's save rule.
    pub session_only: bool,
    /// Runs as an endless ticker (`duration 0`, `count -1`) whatever the template authors:
    /// the lifecycle steps and refreshes keep the duration at 0 and the fixed tick damage is
    /// not divided over the template duration. Set by the abandoned-house burning buff.
    pub permanent: bool,
    /// The archery close-range multiplier (`formulas` row 12) of the skill that applied this
    /// buff, captured at the application distance; its damage ticks use it instead of the
    /// distance at tick time. A refresh by a new application replaces it (the archery DoTs stack
    /// by refresh). Runtime only: a buff restored from the database starts at 1.0.
    pub range_damage_multiplier: f32,
    /// The height multiplier (`formulas` row 11) at the moment this buff was applied, used by
    /// its damage ticks whose damage effect sets `adjust_damage_by_height`. A refresh by a new
    /// application replaces it, like the range factor. Runtime only: a buff restored from the
    /// database starts at 1.0.
    pub height_damage_multiplier: f32,
    /// Sport-fishing cast generation owning this buff (`SPORT_FISHING_LINE` 5728), or `0`.
    pub fishing_cast_id: u64,
    /// Doodad source snapshot if a doodad created this buff.
    pub doodad_origin: Option<DoodadBuffOrigin>,
    /// `Buff.AuraSource` identity: the aura source buff template id that applied this child
    /// (3.5 `ApplyAuraGrant`; 0 = not an aura grant / independent). A different aura source of
    /// the same caster must not release another source's grant.
    pub aura_source: u32,
    /// 3.5 `Buff.IsCrowdGrant`: the permanent crowd grant owned by a crowd source. Cleared by
    /// overwrite/stack/charge changes so a real application keeps control of the buff.
    pub crowd_grant: bool,
    /// Weak identity handle to the casting unit (survives obj_id reuse checks).
    pub(crate) unit_origin: Option<BuffCasterRef>,
    /// 3.5 `FormPassiveSource` identity: `(index, instance_id)` of the form buff that granted
    /// this passive; `None` for ordinary buffs.
    pub form_passive_source: Option<(u32, u64)>,
    /// 3.5 `FormPassiveId`: the `passive_buffs` row this grant represents.
    pub form_passive_id: u32,
}

/// `EffectState`.
pub mod effect_state {
    pub const CREATED: u8 = 0;
    pub const ACTING: u8 = 1;
    pub const FINISHING: u8 = 2;
    pub const FINISHED: u8 = 3;
}

/// `PersistedBuffSourceKind` (raw byte values of the 3.5 active-buff table).
pub mod persisted_source_kind {
    pub const LEGACY: u8 = 0;
    pub const SELF: u8 = 1;
    pub const CHARACTER: u8 = 2;
    pub const UNAVAILABLE: u8 = 3;
}

impl Buff {
    /// `new Buff(owner, caster, skillCaster, template, skill, time)`.
    pub fn new(
        template: BuffTemplate,
        skill_caster: SkillCaster,
        caster: Option<(u32, u8)>,
        now_ms: i64,
    ) -> Self {
        Self {
            index: 0,
            instance_id: 0,
            template,
            skill_caster,
            caster,
            duration: 0,
            base_duration: 0,
            tick: 0.0,
            start_time_ms: now_ms,
            charge: 0,
            charge_initialized: false,
            passive: false,
            ab_level: 1,
            is_restored: false,
            restored_source_kind: persisted_source_kind::LEGACY,
            restored_caster_id: 0,
            source_life: None,
            stack: 1,
            net_count: 1,
            in_use: false,
            skill_id: 0,
            skill_target_obj_id: 0,
            state: effect_state::CREATED,
            count: 0,
            caster_obj_id: skill_caster.obj_id,
            skill_level: 1,
            skill_caster_bytes: Vec::new(),
            task_gen: 0,
            trigger_time_gen: 0,
            exit_replace: false,
            session_only: false,
            range_damage_multiplier: 1.0,
            height_damage_multiplier: 1.0,
            permanent: false,
            fishing_cast_id: 0,
            doodad_origin: None,
            aura_source: 0,
            crowd_grant: false,
            unit_origin: None,
            form_passive_source: None,
            form_passive_id: 0,
        }
    }

    /// Whether a queued event / callback still refers to this inserted effect. A clone
    /// retains its identity, whereas reinserting even that clone starts a new lifetime.
    pub fn same_instance(&self, other: &Buff) -> bool {
        self.instance_id != 0 && self.index == other.index && self.instance_id == other.instance_id
    }

    /// `GetTimeLeft` (-1 for a permanent buff).
    pub fn time_left(&self, now_ms: i64) -> f64 {
        if self.duration == 0 {
            return -1.0;
        }
        let t = self.start_time_ms + i64::from(self.duration) - now_ms;
        t.max(0) as f64
    }

    /// `IsEnded()`: `Finished` or `Finishing`.
    pub fn is_ended(&self) -> bool {
        self.state == effect_state::FINISHED || self.state == effect_state::FINISHING
    }

    /// `AbLevel` getter: `Template.FixAbilityLevelToOne ? 1 : _abLevel`.
    pub fn effective_ab_level(&self) -> u32 {
        if self.template.fix_ability_level_to_one {
            1
        } else {
            self.ab_level
        }
    }

    /// `GetTimeElapsed`.
    pub fn time_elapsed(&self, now_ms: i64) -> u32 {
        // Restored buffs start their lifetime at login, so wall-clock elapsed since
        // StartTime is zero. Reconstruct it from the authored base duration.
        if self.is_restored && self.base_duration >= self.duration {
            return (self.base_duration - self.duration).max(0) as u32;
        }
        let elapsed = now_ms.saturating_sub(self.start_time_ms);
        elapsed.max(0).min(i64::from(u32::MAX)) as u32
    }

    /// `(buff.StartTime + Duration - now)` clamped to `[0, int.MaxValue]`.
    pub fn remaining_ms(&self, now_ms: i64) -> i32 {
        let rem = self
            .start_time_ms
            .saturating_add(i64::from(self.duration))
            .saturating_sub(now_ms);
        rem.clamp(0, i64::from(i32::MAX)) as i32
    }

    /// `SCUnitStatePacket.WriteBuff` / `Buffs.SaveActiveBuffs` source resolution:
    /// `(SourceKind, CasterId)`.
    pub fn persisted_source(&self, owner_character_id: u32) -> (u8, u32) {
        if self.is_restored && self.caster.is_none() {
            return (self.restored_source_kind, self.restored_caster_id);
        }
        if let Some((id, _)) = self.caster {
            if owner_character_id > 0 && id == owner_character_id {
                return (persisted_source_kind::SELF, owner_character_id);
            }
            if id > 0 {
                return (persisted_source_kind::CHARACTER, id);
            }
        }
        (persisted_source_kind::UNAVAILABLE, 0)
    }

    /// `PersistedBuff.Capture` (minus the world-side `RemoveOnSourceDead` caster checks,
    /// which the caller validates when it has the live caster; a missing `SourceLife`
    /// already rejects non-self sources).
    pub fn capture_persisted(
        &self,
        owner_character_id: u32,
        now_ms: i64,
    ) -> Option<PersistedBuffData> {
        if self.state != effect_state::ACTING
            || self.passive
            || self.aura_source != 0
            || self.crowd_grant
            || self.duration <= 0
            || self.session_only
            || self.template.save_rule_id == save_rule::DONT_SAVE
        {
            return None;
        }
        let duration = self.duration.max(self.base_duration);
        if self.template.save_rule_id == save_rule::NORMAL
            && !self.template.real_time
            && (self.template.kind == BuffKind::Bad || duration < MINIMUM_BUFF_DURATION_TO_SAVE)
        {
            return None;
        }
        let remaining = self.remaining_ms(now_ms);
        if remaining <= 0 {
            return None;
        }
        let (source_kind, caster_id) = self.persisted_source(owner_character_id);
        if self.template.remove_on_source_dead
            && source_kind != persisted_source_kind::SELF
            && (source_kind != persisted_source_kind::CHARACTER
                || self.source_life.is_none()
                || self.caster.is_none())
        {
            return None;
        }
        Some(PersistedBuffData {
            buff_id: self.template.id,
            source_kind,
            caster_id,
            caster_life: self.source_life,
            skill_id: self.skill_id,
            ab_level: self.effective_ab_level(),
            duration,
            time_left: remaining,
            charge: self.charge,
            stack: self.stack.max(1),
            real_time: self.template.real_time,
            saved_at_ms: now_ms,
        })
    }

    /// `SCUnitStatePacket.WriteBuff` (3.5 layout: `SkillCaster`, `Caster.Id`, one-byte
    /// `Caster.Level`, `AbLevel`, two PISC groups).
    pub fn write_net(&self, s: &mut PacketStream, now_ms: i64) {
        s.write_u32(self.index);
        // `stream.Write(effect.SkillCaster)`: item / doodad / mount casters carry more fields.
        if self.skill_caster_bytes.is_empty() {
            s.write_u8(self.skill_caster.kind)
                .write_bc(self.skill_caster.obj_id);
        } else {
            s.write_raw(&self.skill_caster_bytes);
        }
        s.write_u32(self.caster.map_or(0, |c| c.0))
            .write_u8(self.caster.map_or(1, |c| c.1))
            .write_u16(self.effective_ab_level() as u16)
            .write_pisc(&[
                i64::from(self.duration),
                i64::from(self.time_elapsed(now_ms)),
                self.tick as i64,
                i64::from(self.net_count),
            ])
            .write_pisc(&[
                i64::from(self.template.id),
                i64::from(self.stack),
                i64::from(self.charge),
                i64::from(self.template.cooldown_skill_id),
            ]);
    }

    /// `Buffs.ShouldPersistBuff` (3.5 `PersistedBuff.Capture` predicate).
    pub fn should_persist(&self, now_ms: i64) -> bool {
        self.capture_persisted(0, now_ms).is_some()
    }
}

/// The `PersistedBuff` 3.5 row (`character_active_buffs`).
#[derive(Debug, Clone, PartialEq)]
pub struct PersistedBuffData {
    pub buff_id: u32,
    pub source_kind: u8,
    pub caster_id: u32,
    pub caster_life: Option<[u8; 16]>,
    pub skill_id: u32,
    pub ab_level: u32,
    pub duration: i32,
    pub time_left: i32,
    pub charge: i32,
    pub stack: i32,
    pub real_time: bool,
    pub saved_at_ms: i64,
}

/// `Buffs.HasSameCaster(live, incoming)`.
pub(crate) fn has_same_caster(live: &Buff, incoming: &Buff) -> bool {
    if live.caster.is_some() && incoming.caster.is_some() {
        return (live.caster_obj_id != 0 && live.caster_obj_id == incoming.caster_obj_id)
            || live.caster.map(|c| c.0) == incoming.caster.map(|c| c.0);
    }
    live.caster.is_none()
        && incoming.caster.is_none()
        && live.skill_caster.kind == incoming.skill_caster.kind
        && live.skill_caster.obj_id == incoming.skill_caster.obj_id
}

/// A change of a unit's effect list, for the behaviour hooks (see the module docs).
#[derive(Debug, Clone, PartialEq)]
pub enum BuffEvent {
    /// A new effect entered `_effects` (C#: `OnBuffStarted`, `SkillModifiersCache` /
    /// `BuffModifiersCache.AddModifiers`, `CombatBuffs.AddCombatBuffs`, stun / silence /
    /// sleep -> `InterruptSkills`, then `SetInUse(true)` or `Template.Start`).
    Started(Buff),
    /// An existing effect was replaced by a stack rule (`last.OverwriteWith(buff)`); carries
    /// the new state (old index kept) and the caster the effect had before the overwrite, so
    /// hooks can release state that belonged to the previous caster.
    Refreshed {
        buff: Buff,
        previous_caster_obj_id: u32,
    },
    /// An effect left `_effects` (C#: `Template.Dispel`, `SetInUse(false)`, `RemoveModifiers`,
    /// `CombatBuffs.RemoveCombatBuff`, gliding -> `TriggerRemoveOn(Land)`).
    Removed(Buff),
}

/// `Buffs` (one per unit).
#[derive(Debug, Clone, PartialEq)]
pub struct Buffs {
    pub effects: Vec<Buff>,
    next_index: u32,
    /// Pending [`BuffEvent`]s (drained by `systems::dispatch_buff_events`).
    events: Vec<BuffEvent>,
}

impl Default for Buffs {
    fn default() -> Self {
        Self {
            effects: Vec::new(),
            next_index: FIRST_BUFF_INDEX,
            events: Vec::new(),
        }
    }
}

impl Buffs {
    /// `CheckBuff(id)`.
    pub fn check_buff(&self, id: u32) -> bool {
        self.effects
            .iter()
            .any(|e| e.template.id > 0 && e.template.id == id)
    }

    /// 3.5 `Buffs.HasHigherRankGroupBuff`: an active buff of the same group with a higher rank
    /// rejects the arriving one.
    pub(crate) fn has_higher_rank_group_buff(&self, arriving: &BuffTemplate) -> bool {
        if arriving.group_id == 0 {
            return false;
        }
        self.effects.iter().any(|e| {
            e.template.group_id == arriving.group_id && e.template.group_rank > arriving.group_rank
        })
    }

    /// 3.5 `Buffs.ReplaceLowerOrEqualGroupBuffs`: before adding a new buff, remove lower-ranked
    /// buffs of the same group regardless of kind and equal-ranked same-kind buffs. Different-kind
    /// equal-rank buffs and pairs of `Independent` buffs are preserved.
    pub(crate) fn replace_lower_or_equal_group_buffs(&mut self, arriving: &BuffTemplate) {
        if arriving.group_id == 0 {
            return;
        }
        while let Some(index) = self.effects.iter().position(|e| {
            e.template.group_id == arriving.group_id
                && e.template.id != arriving.id
                && !(e.template.stack_rule == stack_rule::INDEPENDENT
                    && arriving.stack_rule == stack_rule::INDEPENDENT)
                && (e.template.group_rank < arriving.group_rank
                    || (e.template.group_rank == arriving.group_rank
                        && e.template.kind == arriving.kind))
        }) {
            self.remove_at(index);
        }
    }

    /// Takes the pending [`BuffEvent`]s.
    pub fn take_events(&mut self) -> Vec<BuffEvent> {
        std::mem::take(&mut self.events)
    }

    /// Whether events are waiting to be dispatched.
    pub fn has_events(&self) -> bool {
        !self.events.is_empty()
    }

    fn remove_at(&mut self, i: usize) {
        let mut b = self.effects.remove(i);
        b.in_use = false; // SetInUse(false)
        self.events.push(BuffEvent::Removed(b));
    }

    /// `RemoveBuff(buffId)`: removes the first effect of that buff (the C# `break`s after one).
    pub fn remove_buff(&mut self, id: u32) {
        if let Some(i) = self.effects.iter().position(|e| e.template.id == id) {
            self.remove_at(i);
        }
    }

    /// `RemoveEffect(index)`.
    pub fn remove_effect_by_index(&mut self, index: u32) {
        if let Some(i) = self.effects.iter().position(|e| e.index == index) {
            self.remove_at(i);
        }
    }

    /// `RemoveEffect(templateId, skillId)` (every match).
    pub fn remove_effect_by_skill(&mut self, template_id: u32, skill_id: u32) {
        while let Some(i) = self
            .effects
            .iter()
            .position(|e| e.template.id == template_id && e.skill_id == skill_id)
        {
            self.remove_at(i);
        }
    }

    /// `RemoveAllEffects()` (bookkeeping; C# `Exit()`s each effect, which removes it).
    pub fn remove_all_effects(&mut self) {
        while !self.effects.is_empty() {
            self.remove_at(0);
        }
    }

    /// `GetEffectByIndex(index)`.
    pub fn effect_by_index(&self, index: u32) -> Option<&Buff> {
        self.effects.iter().find(|e| e.index == index)
    }

    /// `GetEffectByIndex(index)` for mutation (runtime state of the skills subsystem).
    pub fn effect_by_index_mut(&mut self, index: u32) -> Option<&mut Buff> {
        self.effects.iter_mut().find(|e| e.index == index)
    }

    /// `GetEffectFromBuffId(id)`.
    pub fn effect_from_buff_id(&self, id: u32) -> Option<&Buff> {
        self.effects.iter().find(|e| e.template.id == id)
    }

    /// `CheckBuffs(ids)`: any of them.
    pub fn check_buffs(&self, ids: &[u32]) -> bool {
        ids.iter().any(|&id| self.check_buff(id))
    }

    /// `CheckBuffsExcludingTags(ids, excludedTagIds)`: whether an effect of one of `ids` is
    /// active whose buff tags (`buff_tags`, `SkillManager.GetBuffTags`) contain none of
    /// `excluded_tag_ids`. `None` / an empty list (C# `null` / `Count == 0`) is false.
    pub fn check_buffs_excluding_tags<'a>(
        &self,
        ids: Option<&[u32]>,
        excluded_tag_ids: &[u32],
        buff_tags: impl Fn(u32) -> &'a [u32],
    ) -> bool {
        let Some(ids) = ids.filter(|l| !l.is_empty()) else {
            return false;
        };
        self.effects.iter().any(|e| {
            let id = e.template.id;
            if id == 0 || !ids.contains(&id) {
                return false;
            }
            let tags = buff_tags(id);
            !excluded_tag_ids.iter().any(|ex| tags.contains(ex))
        })
    }

    /// `GetBuffCountById(buffId)`.
    pub fn buff_count_by_id(&self, id: u32) -> i32 {
        self.count_by_id(id)
    }

    fn count_by_id(&self, id: u32) -> i32 {
        self.effects.iter().filter(|e| e.template.id == id).count() as i32
    }

    /// `AddBuff(Buff buff, index, forcedDuration)` (duration part).
    pub fn add_buff(&mut self, mut buff: Buff, index: u32, forced_duration: i32, now_ms: i64) {
        if !buff.is_restored {
            buff.duration = buff.template.get_duration(buff.effective_ab_level());
            if forced_duration != 0 {
                buff.duration = forced_duration;
            }
        }
        self.add_buff_with_duration(buff, index, now_ms);
    }

    /// `Buff.InitializeCharge`.
    pub fn initialize_charge(buff: &mut Buff) {
        if !buff.charge_initialized && !buff.is_restored && buff.charge == 0 {
            let min = buff.template.init_min_charge;
            let max = min.max(buff.template.init_max_charge);
            buff.charge = if max > min {
                rand::Rng::gen_range(&mut rand::thread_rng(), min..max)
            } else {
                min
            };
        }
        buff.charge_initialized = true;
    }

    /// `Buff.ExtendCharge`.
    pub fn extend_charge(&mut self, index: usize, incoming_charge: i32) {
        let e = &mut self.effects[index];
        let maximum = if e.template.max_charge > 0 {
            e.template.max_charge
        } else {
            i32::MAX
        };
        let charge = (i64::from(e.charge) + i64::from(incoming_charge.max(0)))
            .clamp(0, i64::from(maximum)) as i32;
        if charge == e.charge {
            return;
        }
        e.charge = charge;
        e.aura_source = 0;
        e.crowd_grant = false;
        let previous_caster_obj_id = e.caster_obj_id;
        self.events.push(BuffEvent::Refreshed {
            buff: self.effects[index].clone(),
            previous_caster_obj_id,
        });
    }

    /// `Buff.IncreaseStack`.
    pub fn increase_stack(&mut self, index: usize, stack: i32) {
        let previous_caster_obj_id = self.effects[index].caster_obj_id;
        self.effects[index].stack = stack;
        self.effects[index].aura_source = 0;
        self.effects[index].crowd_grant = false;
        self.events.push(BuffEvent::Refreshed {
            buff: self.effects[index].clone(),
            previous_caster_obj_id,
        });
    }

    /// `FindLiveBuff(incoming, casterScoped)`.
    fn find_live_buff(&self, incoming: &Buff, caster_scoped: bool) -> Option<usize> {
        self.effects.iter().position(|e| {
            e.in_use
                && !e.is_ended()
                && e.template.id == incoming.template.id
                && (!caster_scoped || has_same_caster(e, incoming))
        })
    }

    /// Allocates the next buff index (`_nextIndex++`, wrapping past `GearBonusesIndex`).
    pub fn allocate_index(&mut self) -> u32 {
        let i = self.next_index;
        self.next_index = self.next_index.wrapping_add(1);
        if self.next_index == u32::MAX {
            self.next_index = FIRST_BUFF_INDEX;
        }
        i
    }

    pub(crate) fn refresh_stack_timers(&mut self, id: u32, duration: i32, now_ms: i64) {
        for effect in self.effects.iter_mut().filter(|effect| {
            effect.template.id == id && effect.in_use && effect.time_left(now_ms) > 0.0
        }) {
            effect.start_time_ms = now_ms;
            effect.duration = duration;
            self.events.push(BuffEvent::Refreshed {
                buff: effect.clone(),
                previous_caster_obj_id: effect.caster_obj_id,
            });
        }
    }

    /// The stack-rule part of `AddBuff` for a buff whose `index` (0 = allocate) and `duration`
    /// were already decided by the caller (duration modifiers, tolerance, forced duration).
    pub fn add_buff_with_duration(&mut self, mut buff: Buff, index: u32, now_ms: i64) {
        if buff.is_restored && self.check_buff(buff.template.id) {
            return;
        }
        // 3.5 `AddBuffCore`: a form passive needs its source form still live and no live
        // grant of the same buff already present.
        if let Some((source_index, source_instance)) = buff.form_passive_source {
            let source_live = self.effects.iter().any(|e| {
                e.index == source_index && e.instance_id == source_instance && !e.is_ended()
            });
            if !source_live || self.check_buff(buff.template.id) {
                return;
            }
        }
        if self.has_higher_rank_group_buff(&buff.template) {
            return;
        }
        if index == 0 {
            buff.index = self.allocate_index();
        } else {
            buff.index = index;
        }
        if !buff.is_restored {
            buff.duration = buff.template.clamp_duration(i64::from(buff.duration));
            buff.base_duration = buff.duration;
        }
        let max_stack = buff.template.max_stack.clamp(1, i32::MAX);
        if matches!(
            buff.template.stack_rule,
            stack_rule::MULTIPLE | stack_rule::INDEPENDENT
        ) {
            buff.stack = buff.stack.clamp(1, max_stack);
        }
        // `StartTime == MinValue` never holds for buffs created with a time.
        let last: Option<usize> = match buff.template.stack_rule {
            stack_rule::REFRESH => {
                let last = self.find_live_buff(&buff, false);
                if let Some(i) = last {
                    if buff.time_left(now_ms) < self.effects[i].time_left(now_ms) {
                        return;
                    }
                }
                last
            }
            stack_rule::CHARGE_REFRESH => {
                let last = self.find_live_buff(&buff, false);
                Self::initialize_charge(&mut buff);
                if let Some(i) = last {
                    if buff.charge < self.effects[i].charge {
                        return;
                    }
                }
                last
            }
            stack_rule::CHARGE_EXTEND => {
                let last = self.find_live_buff(&buff, false);
                Self::initialize_charge(&mut buff);
                if let Some(i) = last {
                    self.extend_charge(i, buff.charge);
                    return;
                }
                None
            }
            stack_rule::EXTEND => self.find_live_buff(&buff, false),
            stack_rule::MULTIPLE | stack_rule::INDEPENDENT => {
                let last = self.find_live_buff(&buff, true);
                if let Some(i) = last {
                    if self.effects[i].stack < max_stack {
                        let stack = (i64::from(self.effects[i].stack) + i64::from(buff.stack))
                            .min(i64::from(max_stack)) as i32;
                        self.increase_stack(i, stack);
                        return;
                    }
                }
                // At max stack without a transform `last.OverwriteWith(buff)` applies: keep
                // `last` so the match below refreshes it instead of appending a second effect.
                last
            }
            _ => None,
        };
        match last {
            // `last.OverwriteWith(buff)`: charge, ab level, caster and skill caster are taken
            // over, the timer restarts (Extend adds the remaining time), everything else (index,
            // skill, template, passive flag) stays. The Rust-only damage factors (close-range
            // and height) belong to the latest application, like the caster.
            Some(i) => {
                let e = &mut self.effects[i];
                if e.duration == 0 && buff.duration == 0 {
                    // 3.5 `AddBuffCore`: a zero-duration reapplication takes ownership away
                    // from the crowd source without rewriting the existing effect.
                    e.crowd_grant = false;
                    return;
                }
                let previous_caster_obj_id = e.caster_obj_id;
                let remaining = e.time_left(now_ms);
                e.charge = buff.charge;
                e.charge_initialized = buff.charge_initialized;
                e.ab_level = buff.ab_level;
                e.caster = buff.caster;
                e.caster_obj_id = buff.caster_obj_id;
                e.is_restored = buff.is_restored;
                e.restored_source_kind = buff.restored_source_kind;
                e.restored_caster_id = buff.restored_caster_id;
                e.source_life = buff.source_life;
                e.skill_caster = buff.skill_caster;
                e.skill_caster_bytes = buff.skill_caster_bytes;
                e.aura_source = buff.aura_source;
                e.crowd_grant = buff.crowd_grant;
                e.skill_id = buff.skill_id;
                e.skill_level = buff.skill_level;
                e.skill_target_obj_id = buff.skill_target_obj_id;
                e.doodad_origin = buff.doodad_origin;
                e.session_only |= buff.session_only;
                e.range_damage_multiplier = buff.range_damage_multiplier;
                e.height_damage_multiplier = buff.height_damage_multiplier;
                e.base_duration = buff.base_duration;
                e.start_time_ms = now_ms;
                e.duration = if e.permanent {
                    0
                } else if e.template.stack_rule == stack_rule::EXTEND {
                    e.template
                        .clamp_duration(i64::from(buff.duration) + remaining.max(0.0) as i64)
                } else {
                    buff.duration
                };
                e.tick = e.template.tick;
                e.in_use = true;
                self.events.push(BuffEvent::Refreshed {
                    buff: self.effects[i].clone(),
                    previous_caster_obj_id,
                });
            }
            None => {
                self.replace_lower_or_equal_group_buffs(&buff.template);
                // If an expiring REFRESH/CHARGE_REFRESH slot for the same buff_id is still in
                // `self.effects` with `!in_use` (between `FINISHED` and `stop_effect_task`), flush
                // its removal event before queueing `Started(new_index)`. Otherwise the 1.2 client
                // (`ClientBuffMan::Create`) sees `SCBuffCreatedPacket(new_index, buff_id)` before
                // `SCBuffRemovedPacket(old_index)`, reuses the `(kind, buff_id)` slot without
                // stopping the old FX handle, and permanently leaks the old visual effect.
                if matches!(
                    buff.template.stack_rule,
                    stack_rule::REFRESH | stack_rule::CHARGE_REFRESH
                ) {
                    while let Some(stale) = self
                        .effects
                        .iter()
                        .position(|e| !e.in_use && e.template.id == buff.template.id)
                    {
                        self.remove_at(stale);
                    }
                }
                buff.instance_id = NEXT_BUFF_INSTANCE.fetch_add(1, Ordering::Relaxed);
                buff.tick = buff.template.tick;
                buff.in_use = true;
                self.events.push(BuffEvent::Started(buff.clone()));
                self.effects.push(buff);
            }
        }
    }

    /// `GetAllBuffs(good, bad, hidden, includeAllPassives)`. `Err` for a kind the C# rejects
    /// (`NotSupportedException`).
    #[allow(clippy::type_complexity)]
    pub fn all_buffs(
        &self,
        include_all_passives: bool,
    ) -> Result<(Vec<&Buff>, Vec<&Buff>, Vec<&Buff>), i32> {
        let (mut good, mut bad, mut hidden) = (Vec::new(), Vec::new(), Vec::new());
        for b in &self.effects {
            match b.template.kind {
                BuffKind::Good => {
                    if b.passive && !include_all_passives {
                        continue;
                    }
                    good.push(b);
                }
                BuffKind::Bad => {
                    if b.passive && !include_all_passives {
                        continue;
                    }
                    bad.push(b);
                }
                BuffKind::Hidden => hidden.push(b),
                BuffKind::Other(k) => return Err(k),
            }
        }
        Ok((good, bad, hidden))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_persisted_matches_the_35_rules() {
        let mut t = BuffTemplate::simple(100, BuffKind::Good);
        t.save_rule_id = save_rule::NORMAL;
        let mut buff = Buff::new(t.clone(), SkillCaster::default(), None, 1_000);
        buff.state = effect_state::ACTING;
        buff.duration = 60_000;
        buff.base_duration = 60_000;
        let row = buff.capture_persisted(7, 2_000).expect("saved");
        assert_eq!(
            (row.source_kind, row.caster_id),
            (persisted_source_kind::UNAVAILABLE, 0)
        );
        assert_eq!(
            (row.duration, row.time_left, row.stack),
            (60_000, 59_000, 1)
        );
        // A normal non-real-time buff below 60 s (or bad) is not saved.
        buff.duration = 59_999;
        buff.base_duration = 59_999;
        assert!(buff.capture_persisted(7, 2_000).is_none());
        buff.duration = 5_000;
        buff.template.real_time = true;
        assert!(buff.capture_persisted(7, 2_000).is_some());
        buff.template.real_time = false;
        buff.template.kind = BuffKind::Bad;
        buff.duration = 600_000;
        assert!(buff.capture_persisted(7, 2_000).is_none());
        buff.template.kind = BuffKind::Good;
        // Only Acting buffs are saved.
        buff.state = effect_state::CREATED;
        assert!(buff.capture_persisted(7, 2_000).is_none());
        buff.state = effect_state::ACTING;
        // Passive, expired and DontSave buffs are not saved.
        buff.passive = true;
        assert!(buff.capture_persisted(7, 2_000).is_none());
        buff.passive = false;
        assert!(buff.capture_persisted(7, 1_000 + 600_000).is_none());
        buff.template.save_rule_id = save_rule::DONT_SAVE;
        assert!(buff.capture_persisted(7, 2_000).is_none());
        // BaseDuration can raise the captured duration above the live timer.
        buff.template.save_rule_id = save_rule::CHARACTER_PERSISTENT;
        buff.duration = 500_000;
        buff.base_duration = 600_000;
        let row = buff.capture_persisted(7, 2_000).unwrap();
        assert_eq!(row.duration, 600_000);
        assert_eq!(row.time_left, 499_000);
    }

    #[test]
    fn capture_source_kind_and_remove_on_source_dead() {
        let mut t = BuffTemplate::simple(101, BuffKind::Good);
        t.save_rule_id = save_rule::CHARACTER_PERSISTENT;
        let mut own = Buff::new(t.clone(), SkillCaster::default(), Some((7, 10)), 1_000);
        own.state = effect_state::ACTING;
        own.duration = 10_000;
        let row = own.capture_persisted(7, 2_000).unwrap();
        assert_eq!(
            (row.source_kind, row.caster_id),
            (persisted_source_kind::SELF, 7)
        );
        own.template.remove_on_source_dead = true;
        assert!(own.capture_persisted(7, 2_000).is_some());

        let mut other = Buff::new(t.clone(), SkillCaster::default(), Some((9, 10)), 1_000);
        other.state = effect_state::ACTING;
        other.duration = 10_000;
        let row = other.capture_persisted(7, 2_000).unwrap();
        assert_eq!(
            (row.source_kind, row.caster_id),
            (persisted_source_kind::CHARACTER, 9)
        );
        // RemoveOnSourceDead needs the caster's life token for a non-self source.
        other.template.remove_on_source_dead = true;
        assert!(other.capture_persisted(7, 2_000).is_none());
        other.source_life = Some([1u8; 16]);
        let row = other.capture_persisted(7, 2_000).unwrap();
        assert_eq!(row.caster_life, Some([1u8; 16]));

        let mut restored = Buff::new(t.clone(), SkillCaster::default(), None, 1_000);
        restored.is_restored = true;
        restored.restored_source_kind = persisted_source_kind::CHARACTER;
        restored.restored_caster_id = 42;
        restored.state = effect_state::ACTING;
        restored.duration = 10_000;
        let row = restored.capture_persisted(7, 2_000).unwrap();
        assert_eq!(
            (row.source_kind, row.caster_id),
            (persisted_source_kind::CHARACTER, 42)
        );
    }

    #[test]
    fn crowd_and_aura_grants_are_never_persisted() {
        let mut template = BuffTemplate::simple(6267, BuffKind::Good);
        template.save_rule_id = save_rule::NORMAL;
        template.stack_rule = stack_rule::REFRESH;
        template.duration = 600_000;
        let mut buff = Buff::new(template, SkillCaster::default(), None, 1_000);
        buff.state = effect_state::ACTING;
        buff.duration = 600_000;
        assert!(buff.capture_persisted(7, 2_000).is_some());
        buff.crowd_grant = true;
        assert!(buff.capture_persisted(7, 2_000).is_none());
        buff.crowd_grant = false;
        buff.aura_source = 9001;
        assert!(buff.capture_persisted(7, 2_000).is_none());
        buff.aura_source = 0;
        assert!(buff.capture_persisted(7, 2_000).is_some());
    }

    /// Battlefield buffs (save rule 1 with a duration) are never saved with the character.
    #[test]
    fn session_only_buffs_are_never_persisted() {
        let mut template = BuffTemplate::simple(6266, BuffKind::Good);
        template.save_rule_id = save_rule::NORMAL;
        template.stack_rule = stack_rule::REFRESH;
        template.duration = 600_000;
        let mut buff = Buff::new(template, SkillCaster::default(), None, 1_000);
        buff.state = effect_state::ACTING;
        buff.duration = 600_000;
        assert!(buff.should_persist(2_000));
        buff.session_only = true;
        assert!(!buff.should_persist(2_000));
        // A refresh over a session-only effect keeps it session-only.
        let mut buffs = Buffs::default();
        buffs.add_buff(buff.clone(), 0, 0, 1_000);
        let mut again = buff;
        again.session_only = false;
        buffs.add_buff(again, 0, 0, 1_500);
        assert!(buffs.effects.iter().all(|b| b.session_only));
    }

    #[test]
    fn indices_and_refresh_rule() {
        let mut b = Buffs::default();
        let mut t = BuffTemplate::simple(10, BuffKind::Good);
        t.duration = 1000;
        t.stack_rule = stack_rule::REFRESH;
        b.add_buff(
            Buff::new(t.clone(), SkillCaster::default(), None, 0),
            0,
            0,
            0,
        );
        assert_eq!(b.effects[0].index, 2);
        // A refresh with more time left replaces it and keeps the index.
        b.add_buff(
            Buff::new(t.clone(), SkillCaster::default(), None, 500),
            0,
            0,
            500,
        );
        assert_eq!(b.effects.len(), 1);
        assert_eq!(b.effects[0].index, 2);
        assert_eq!(b.effects[0].start_time_ms, 500);
        assert!(b.check_buff(10));
        let (g, bad, h) = b.all_buffs(false).unwrap();
        assert_eq!((g.len(), bad.len(), h.len()), (1, 0, 0));
        let ev = b.take_events();
        assert!(
            matches!(&ev[..], [BuffEvent::Started(s), BuffEvent::Refreshed { buff: r, .. }]
            if s.index == 2 && r.start_time_ms == 500)
        );
        assert!(!b.has_events());
    }

    /// A refresh by a new application takes over its close-range factor, in both directions: the
    /// DoT's ticks belong to the latest shot (the archery DoTs stack by refresh).
    #[test]
    fn a_refresh_takes_the_new_applications_range_factor() {
        let mut t = BuffTemplate::simple(196, BuffKind::Bad);
        t.duration = 14_000;
        t.stack_rule = stack_rule::REFRESH;
        for (first, second) in [(0.8, 1.0), (1.0, 0.8)] {
            let mut buffs = Buffs::default();
            let mut shot = Buff::new(t.clone(), SkillCaster::default(), None, 0);
            shot.range_damage_multiplier = first;
            buffs.add_buff(shot, 0, 0, 0);
            let mut again = Buff::new(t.clone(), SkillCaster::default(), None, 500);
            again.range_damage_multiplier = second;
            buffs.add_buff(again, 0, 0, 500);
            assert_eq!(buffs.effects.len(), 1, "refreshed, not stacked");
            assert!(
                (buffs.effects[0].range_damage_multiplier - second).abs() < 1e-6,
                "first shot x{first}, second shot x{second}: ticks use x{}",
                buffs.effects[0].range_damage_multiplier
            );
        }
    }

    /// Same for the height factor (`formulas` row 11): the refresh arm must carry every Rust-only
    /// damage factor of the new application, in both directions.
    #[test]
    fn a_refresh_takes_the_new_applications_height_factor() {
        let mut t = BuffTemplate::simple(196, BuffKind::Bad);
        t.duration = 14_000;
        t.stack_rule = stack_rule::REFRESH;
        for (first, second) in [(1.15, 1.0), (1.0, 1.15)] {
            let mut buffs = Buffs::default();
            let mut a = Buff::new(t.clone(), SkillCaster::default(), None, 0);
            a.height_damage_multiplier = first;
            a.range_damage_multiplier = 0.8;
            buffs.add_buff(a, 0, 0, 0);
            let mut b = Buff::new(t.clone(), SkillCaster::default(), None, 500);
            b.height_damage_multiplier = second;
            b.range_damage_multiplier = 1.0;
            buffs.add_buff(b, 0, 0, 500);
            assert_eq!(buffs.effects.len(), 1, "refreshed, not stacked");
            assert!(
                (buffs.effects[0].height_damage_multiplier - second).abs() < 1e-6,
                "first x{first}, second x{second}: ticks use x{}",
                buffs.effects[0].height_damage_multiplier
            );
            assert!(
                (buffs.effects[0].range_damage_multiplier - 1.0).abs() < 1e-6,
                "the range factor is still taken over with it"
            );
        }
    }

    #[test]
    fn removal_is_first_match_and_queues_events() {
        let mut b = Buffs::default();
        let t = BuffTemplate::simple(10, BuffKind::Good);
        for _ in 0..2 {
            b.add_buff(
                Buff::new(t.clone(), SkillCaster::default(), None, 0),
                0,
                0,
                0,
            );
        }
        b.take_events();
        b.remove_buff(10);
        assert_eq!(b.buff_count_by_id(10), 1);
        assert_eq!(b.effects[0].index, 3);
        b.remove_all_effects();
        let ev = b.take_events();
        assert!(
            matches!(&ev[..], [BuffEvent::Removed(x), BuffEvent::Removed(y)]
            if x.index == 2 && y.index == 3 && !y.in_use)
        );
    }

    #[test]
    fn net_buff_layout() {
        let t = BuffTemplate::simple(5, BuffKind::Hidden);
        let mut buff = Buff::new(
            t,
            SkillCaster {
                kind: 0,
                obj_id: 0x123456,
            },
            Some((7, 3)),
            1_000,
        );
        buff.index = 9;
        buff.charge = 4;
        buff.stack = 2;
        buff.net_count = 3;
        let mut s = PacketStream::new();
        buff.write_net(&mut s, 1_500);
        let mut expected = Vec::new();
        expected.extend_from_slice(&9u32.to_le_bytes());
        expected.push(0);
        expected.extend_from_slice(&[0x56, 0x34, 0x12]);
        expected.extend_from_slice(&7u32.to_le_bytes());
        expected.push(3);
        expected.extend_from_slice(&1u16.to_le_bytes());
        // PISC(duration 0, elapsed 500, tick 0, count 3)
        expected.extend_from_slice(&[0x04, 0, 0xF4, 0x01, 0, 3]);
        // PISC(buffId 5, stack 2, charge 4, cooldownSkill 0)
        expected.extend_from_slice(&[0x00, 5, 2, 4, 0]);
        assert_eq!(s.as_bytes(), expected.as_slice());
    }
}
