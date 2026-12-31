//! Runtime state the skill code keeps per unit / per character (the C# `Unit.SkillTask`,
//! `AutoAttackTask`, `ActivePlotState`, `AggroTable`, `ConditionChance`, tolerance counters,
//! `Character.SkillCancelled` / `LastCast` / `IsInPostCast` / `IsInAggroListOf` ...), and the
//! `Skill` instance shared between a cast and its timers.
//!
//! These structs are embedded in `UnitBase` / `Character` (under the `skills` markers), so they
//! are `Clone + PartialEq`; shared handles compare by pointer.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::models::transform::Transform;
use crate::world::WorldObject;

use super::data::SkillTemplate;
use super::plots::PlotState;
use super::skill::CastCtx;
use super::types::{SkillCaster, SkillHitType};

/// A cancellation flag shared by a scheduled task and its owner (`Task.Cancel()`).
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

impl PartialEq for CancelToken {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// The mutable part of a `Skill` instance.
#[derive(Debug, Default)]
pub struct SkillRunState {
    pub tl_id: u16,
    /// Accepted casts of a reused SkillRun, independent of timeline ID release.
    pub generation: u64,
    pub direct_cast_end: DirectCastEnd,
    pub cancelled: bool,
    /// An effect cancelled the cast itself (as opposed to a client / channel stop): its source
    /// item debit is refunded.
    pub effect_cancelled: bool,
    /// `HitTypes` (target obj id -> hit type, `TryAdd` semantics where the C# uses it).
    pub hit_types: HashMap<u32, SkillHitType>,
    /// `InitialTarget?.ObjId` (`u32::MAX` = a position unit).
    pub initial_target: u32,
    /// The channel target's object ID and retained handle identity, for buff cleanup.
    pub channel_target: Option<(u32, usize)>,
    pub bypass_gcd: bool,
    pub(super) triggered: bool,
    /// `CastTimeMultiplier`.
    pub cast_time_multiplier: f32,
    /// `CastTimePercentBonus`: additional additive cast-time percent (craft production bonus).
    pub cast_time_percent_bonus: f64,
    /// `AutoAttackIndex`.
    pub auto_attack_index: i32,
    /// `ActivePlotState`.
    pub active_plot: Option<Arc<PlotState>>,
    /// An instant player music skill (special effect 93 / 94) still owes its `SCSkillStarted`,
    /// sent right before its `SCSkillFired` (see `skill::schedule_effects`).
    pub music_started_pending: bool,
    /// A player's timed cast already started the global cooldown when it was accepted (the 1.2
    /// client counts it from the cast start), so `skill::cast` must not restart it at cast end.
    pub gcd_started: bool,
    /// This use took a `once_one_man` doodad hold when it was accepted
    /// (`npcs::doodad::occupancy::begin_skill`), so `end_skill` releases it and the delayed
    /// effect marks it pending. Every other skill never touches the occupancy map.
    pub holds_doodad: bool,
    /// The caster's cooldown state from just before a `plot_only` skill committed its GCD and
    /// cooldown at acceptance; restored when the plot is cancelled during its casting phase.
    pub plot_cooldown_snapshot: Option<PlotCooldownSnapshot>,
    /// Wall-clock unix ms at which a timed direct cast (`SkillTaskKind::Cast`) is scheduled to
    /// finish (updated when `delay_cast` extends the cast). `0` for instant casts / channels.
    pub cast_ends_at_ms: i64,
    /// Wall-clock unix ms at which the timed direct cast started (fixed for `CastTask`
    /// progress; `delay_cast` does not move it).
    pub cast_started_at_ms: i64,
    /// Original effective cast time in ms of this timed direct cast (`CastTask.castTimeMs`).
    pub cast_time_ms: i64,
    /// The context of this timed direct cast, kept so `CSFireCastingSkillPacket` can fire it
    /// before the scheduled completion (`CastTask.caster/target/...`).
    pub cast_ctx: Option<CastCtx>,
    /// `Skill.EarlyCastingProgress` (percent) when the cast was fired early through a
    /// `CastingUseable` effect band; `apply_effects` skips effects outside the band.
    pub early_casting_progress: Option<i32>,
    pub(super) cast_movement: Option<CastMovement>,
    /// Per-cast sport-fishing hook identifier (lazily assigned on first fishing cast step).
    pub(crate) fishing_cast_id: u64,
    pub(crate) fishing_hook_started: bool,
    /// Effect IDs already applied once on this cast (deduplicates repeated plot hits).
    pub(crate) applied_once_effects: Vec<u32>,
    /// The authorized rider / gunner who fired a `SkillCaster::Mount` skill on a `Slave`,
    /// kept until delayed damage / projectile effects resolve (`#175`).
    pub(crate) vehicle_operator: Option<crate::world::PlayerRef>,
    /// Optional `result_ushort` detail carried by a failed requirement (`#159`, e.g. `0x308`).
    pub(crate) result_ushort: u16,
    /// `Skill._returnAfterSkillEnded`: a `Return` special effect waits for `SCSkillEnded` before
    /// loading the destination (`CanDeferReturnUntilSkillEnded`); cleared on cancellation.
    pub(crate) deferred_return: Option<i32>,
}

#[derive(Debug)]
pub(super) struct CastMovement {
    origin: Transform,
    teleport_seq: u32,
    pub(super) distance: f32,
}

impl CastMovement {
    pub(super) fn new(origin: Transform, teleport_seq: u32) -> Self {
        Self {
            origin,
            teleport_seq,
            distance: 0.0,
        }
    }

    /// The two positions must use the same reference frame.
    pub(super) fn sample(&mut self, position: Transform, teleport_seq: u32) -> bool {
        if self.teleport_seq != teleport_seq
            || self.origin.instance_id != position.instance_id
            || self.origin.parent_obj_id != position.parent_obj_id
        {
            return false;
        }
        let dx = position.x - self.origin.x;
        let dy = position.y - self.origin.y;
        let dz = position.z - self.origin.z;
        self.distance = self.distance.max((dx * dx + dy * dy + dz * dz).sqrt());
        true
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub enum DirectCastEnd {
    #[default]
    Pending,
    Sending,
    Sent,
}

/// See [`SkillRunState::plot_cooldown_snapshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlotCooldownSnapshot {
    pub skill_cooldown_end: Option<i64>,
    pub tag_ids: Vec<u32>,
    pub tag_cooldown_ends: Vec<Option<i64>>,
    pub global_cooldown_ms: i64,
}

/// `Skill`: a template + level and the per-use state, shared by the cast and its tasks.
pub struct SkillRun {
    pub id: u32,
    pub template: Arc<SkillTemplate>,
    pub level: u8,
    /// Selected by an AI behavior. Authored events and triggered follow-up casts use `new`.
    pub(crate) ai_chosen: bool,
    state: Mutex<SkillRunState>,
    /// `Callback` (an arbitrary action run at the end of the skill).
    pub callback: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

pub type SkillRef = Arc<SkillRun>;

impl std::fmt::Debug for SkillRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SkillRun")
            .field("id", &self.id)
            .field("level", &self.level)
            .field("state", &self.state)
            .finish()
    }
}

impl SkillRun {
    /// `new Skill(template)` (level 1) or `new Skill(template, owner)` (`level` computed by the
    /// caller from the owner's ability level).
    pub fn new(template: Arc<SkillTemplate>, level: u8) -> SkillRef {
        Self::with_origin(template, level, false)
    }

    pub(crate) fn new_ai_chosen(template: Arc<SkillTemplate>) -> SkillRef {
        Self::with_origin(template, 1, true)
    }

    fn with_origin(template: Arc<SkillTemplate>, level: u8, ai_chosen: bool) -> SkillRef {
        Arc::new(Self {
            id: template.id,
            template,
            level,
            ai_chosen,
            state: Mutex::new(SkillRunState {
                cast_time_multiplier: 1.0,
                cast_time_percent_bonus: 0.0,
                ..SkillRunState::default()
            }),
            callback: Mutex::new(None),
        })
    }

    /// `Skill(template, owner)` level: `(abLevel - AbilityLevel) / LevelStep + 1` as the C#
    /// byte (see `data::skills::skill_level`; NPC skill levels are unchanged, only the stored
    /// character skills are saturated).
    pub fn level_for(template: &SkillTemplate, ab_level: i32) -> u8 {
        crate::data::skills::skill_level(template.ability_level, template.level_step, ab_level)
    }

    pub fn state(&self) -> MutexGuard<'_, SkillRunState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn tl_id(&self) -> u16 {
        self.state().tl_id
    }

    /// 3.5 `Skill.ShouldUsePlayerCooldown(Unit, SkillCaster)`: whether cooldown admission
    /// and recording use the player's skill+tag store. `SkillCasterUnit` skills with
    /// `AbilityId` General (0) or None (13) qualify when they author a cooldown time or any
    /// of the three cooldown tags; auto-attacks 2/3/4 and bypassed casts stay on the
    /// individual `AddCooldown` path, as do `SkillItem` casts without an authored cooldown.
    /// Only a Character without `IgnoreSkillCooldowns` uses the player store.
    pub fn should_use_player_cooldown(&self, unit: &WorldObject, caster: SkillCaster) -> bool {
        let Some(character) = unit.as_player() else {
            return false;
        };
        if character.data().skill_char.ignore_skill_cooldowns {
            return false;
        }
        if self.state().bypass_gcd {
            return false;
        }
        let t = &self.template;
        let has_cooldown = t.cooldown_time > 0
            || t.cooldown_tag_id > 0
            || t.second_cooldown_tag_id > 0
            || t.third_cooldown_tag_id > 0;
        match caster {
            SkillCaster::Unit(_) => {
                !matches!(t.id, 2..=4)
                    && ((t.ability_id != 0 && t.ability_id != 13) || has_cooldown)
            }
            SkillCaster::Item { .. } => has_cooldown,
            _ => false,
        }
    }

    /// Claims one execution of `effect_id` for this cast; returns `false` if already claimed.
    pub(crate) fn mark_cast_effect_once(&self, effect_id: u32) -> bool {
        let mut st = self.state();
        if st.applied_once_effects.contains(&effect_id) {
            return false;
        }
        st.applied_once_effects.push(effect_id);
        true
    }

    /// Takes and clears the timeline id under one lock (`0` when already taken).
    pub fn take_tl_id(&self) -> u16 {
        std::mem::take(&mut self.state().tl_id)
    }

    pub fn cancelled(&self) -> bool {
        self.state().cancelled
    }

    pub(crate) fn fishing_cast_id(&self) -> u64 {
        let mut s = self.state();
        if s.fishing_cast_id == 0 {
            s.fishing_cast_id = FISHING_CAST_ID.fetch_add(1, Ordering::Relaxed);
        }
        s.fishing_cast_id
    }

    pub(crate) fn active_fishing_cast_id(&self) -> u64 {
        self.state().fishing_cast_id
    }

    /// `SkillMissed(objId)` (an unknown target counts as missed, with an error log).
    pub fn skill_missed(&self, obj_id: u32) -> bool {
        match self.state().hit_types.get(&obj_id) {
            Some(h) => h.is_miss(),
            None => {
                tracing::error!("Unit[{obj_id}] was not found in the CbtDiceRolls.");
                true
            }
        }
    }

    /// `HitTypes.TryGetValue(objId)`.
    pub fn hit_type(&self, obj_id: u32) -> Option<SkillHitType> {
        self.state().hit_types.get(&obj_id).copied()
    }

    /// Runs and clears `Callback`.
    pub fn invoke_callback(&self) {
        let cb = self
            .callback
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(cb) = cb {
            cb();
        }
    }
}

/// `SkillTask` kinds a unit can hold (`Unit.SkillTask`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillTaskKind {
    /// `CastTask`.
    Cast,
    /// `EndChannelingTask` (with the channeling doodad obj id, 0 = none).
    EndChanneling { channel_doodad: u32 },
}

/// `Unit.SkillTask`.
#[derive(Debug, Clone)]
pub struct SkillTaskSlot {
    pub kind: SkillTaskKind,
    pub skill: SkillRef,
    pub cancel: CancelToken,
    /// Extra wait a `Cast` task still owes: a delayed `DisturbCasting` adds to it
    /// (`skill::delay_cast`). The armed completion timer takes it under the slot lock and
    /// re-arms for that long, so an extension and the cast's own completion are serialised
    /// (WP-1). Kept as a wait, not a wall-clock deadline, so it follows the timer clock.
    pub extend_ms: i64,
}

impl PartialEq for SkillTaskSlot {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind
            && Arc::ptr_eq(&self.skill, &other.skill)
            && self.cancel == other.cancel
    }
}

/// `Unit.AutoAttackTask` (`UseAutoAttackSkillTask`).
#[derive(Debug, Clone)]
pub struct AutoAttackSlot {
    pub skill: SkillRef,
    pub cancel: CancelToken,
}

impl PartialEq for AutoAttackSlot {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.skill, &other.skill) && self.cancel == other.cancel
    }
}

/// `AggroKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum AggroKind {
    Damage = 0,
    Heal = 1,
    Etc = 2,
}

/// `Aggro` (one entry of `Unit.AggroTable`, keyed by the abuser's obj id).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Aggro {
    pub damage_aggro: i32,
    pub heal_aggro: i32,
    pub etc_aggro: i32,
    /// Taunt stamp (unix ms as `u64`, 0 = not taunted; never wraps). A stamped entry sorts
    /// above every unstamped entry and the latest stamp wins
    /// (`systems::ai::behaviors::sorted_abusers`). 10.x-only (`NpcAggroTable` entry `+24`):
    /// the 1.2 client and the C# have no taunt logic.
    pub taunt_time: u64,
    /// Threat recorded before a combat-engaging action. AI skips it when choosing opponents.
    pub(crate) combat_notice_pending: bool,
}

impl Aggro {
    /// `TotalAggro`.
    pub fn total(&self) -> i32 {
        self.damage_aggro
            .wrapping_add(self.heal_aggro)
            .wrapping_add(self.etc_aggro)
    }

    /// `AddAggro(kind, amount)` (heal aggro counts 60 %).
    pub fn add(&mut self, kind: AggroKind, amount: i32) {
        match kind {
            AggroKind::Damage => self.damage_aggro = self.damage_aggro.wrapping_add(amount),
            AggroKind::Heal => {
                self.heal_aggro = self
                    .heal_aggro
                    .wrapping_add((amount as f32 * 0.6f32) as i32)
            }
            AggroKind::Etc => self.etc_aggro = self.etc_aggro.wrapping_add(amount),
        }
    }
}

/// `Tagging` (`CharacterTagging`): who earned the kill credit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tagging {
    /// `Tagger` (character obj id, 0 = none).
    pub tagger: u32,
    /// `TagTeam` (team id, 0 = none).
    pub tag_team: u32,
    /// `_taggers`: damage per character obj id, in first-hit order.
    pub taggers: Vec<(u32, i32)>,
    /// `_hasMajorityTag`: once a player/party crosses >50% of max HP, a finishing blow
    /// still contributes to tag-share without stealing loot/XP tag rights (`#175`/`#139`).
    pub has_majority_tag: bool,
}

/// `BuffToleranceCounter`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToleranceCounter {
    pub tolerance_id: u32,
    /// (step id, hit chance, time reduction).
    pub current_step: (u32, u32, u32),
    pub last_step_ms: i64,
}

/// Per-unit skill / combat state (`UnitBase.skill_state`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UnitSkillState {
    /// Last authenticated movement reported a jump or an airborne actor.
    pub airborne: bool,
    /// `SkillTask`.
    pub skill_task: Option<SkillTaskSlot>,
    /// Player cast completions publishing their cooldowns after claiming their task slot.
    pub(super) finishing_casts: u32,
    /// `AutoAttackTask`.
    pub auto_attack: Option<AutoAttackSlot>,
    /// `ActivePlotState`.
    pub active_plot: Option<PlotStateRef>,
    /// Player plot timelines, including tails superseded in `active_plot`.
    pub(super) player_plots: Vec<PlotStateRef>,
    /// `ConditionChance`.
    pub condition_chance: bool,
    /// `AggroTable` (insertion ordered by obj id of the abuser).
    pub aggro_table: BTreeMap<u32, Aggro>,
    /// `CharacterTagging`.
    pub tagging: Tagging,
    /// Buff instances this unit sourced that expire when it dies, by instance id.
    pub(super) source_death_buffs: BTreeMap<u64, u32>,
    /// `Buffs._toleranceCounters` (by tolerance id).
    pub tolerance_counters: HashMap<u32, ToleranceCounter>,
    /// `ActiveSkillController` (the running controller; compares by pointer).
    pub active_skill_controller: Option<super::controllers::SkillControllerRef>,
    /// `GetAbLevel` override for units whose ability levels are not the unit level (set by the
    /// owner of the unit kind; characters compute it from their abilities).
    pub ab_level_override: Option<u8>,
    /// `Unit.DisplacedUntil` (unix ms, 0 = `null`): set by knock back / impulse / blink effects
    /// so the NPC AI does not walk the unit back while the client plays the displacement.
    pub displaced_until_ms: i64,
}

impl UnitSkillState {
    pub(crate) fn has_engaged_aggro(&self) -> bool {
        self.aggro_table
            .values()
            .any(|entry| !entry.combat_notice_pending)
    }

    pub(crate) fn has_engaged_aggro_on(&self, obj_id: u32) -> bool {
        self.aggro_table
            .get(&obj_id)
            .is_some_and(|entry| !entry.combat_notice_pending)
    }

    pub(crate) fn has_pending_aggro_on(&self, obj_id: u32) -> bool {
        self.aggro_table
            .get(&obj_id)
            .is_some_and(|entry| entry.combat_notice_pending)
    }
}

/// `ActivePlotState` handle (compares by pointer).
#[derive(Debug, Clone)]
pub struct PlotStateRef(pub Arc<PlotState>);

impl PartialEq for PlotStateRef {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Per-character skill / combat state (`Character.skill_char`).
#[derive(Debug, Clone, PartialEq)]
pub struct CharacterSkillState {
    /// `SkillCancelled`.
    pub skill_cancelled: bool,
    /// `LastCast` (unix ms).
    pub last_cast_ms: i64,
    /// `IsInPostCast`.
    pub is_in_post_cast: bool,
    /// `IgnoreSkillCooldowns` (GM flag).
    pub ignore_skill_cooldowns: bool,
    /// `IsInAggroListOf` (npc obj ids).
    pub is_in_aggro_list_of: Vec<u32>,
    /// `AssaultedBy` / `AssaultOn` (character ids).
    pub assaulted_by: Vec<u32>,
    pub assault_on: Vec<u32>,
    /// `_hostilePlayers` (attacker obj id -> last hostile action, unix ms).
    pub hostile_players: Vec<(u32, i64)>,
    /// `ResurrectHpPercent` / `ResurrectMpPercent` (set by the `Resurrection` special effect).
    pub resurrect_hp_percent: u32,
    pub resurrect_mp_percent: u32,
    /// Rust only: a pending in-place resurrection offer (`SCNotifyResurrectionPacket` from the
    /// `Resurrection` special effect or the free resurrection below
    /// `minimum_exp_loss_level`). `CSResurrectCharacterPacket(in_place = true)` consumes it.
    pub resurrect_offer: bool,
    /// `_pvpDamageHistory` (character id -> last damage, unix ms). Cleared on death.
    pub pvp_damage_history: Vec<(u32, i64)>,
    /// `_pvpHealHistory` (character id -> last heal, unix ms). Kept on death.
    pub pvp_heal_history: Vec<(u32, i64)>,
    /// `_consecutiveDeathCount` / `_lastDeathTime` (unix ms, 0 = `DateTime.MinValue`) of the
    /// escalating respawn timer.
    pub consecutive_death_count: usize,
    pub last_death_time_ms: i64,
    pub(super) last_moving_cast_audit_ms: i64,
    /// Rust only: `(victim obj id, unix ms)` of the kills the NPC death handed this character
    /// directly (`Npc.DoDie` -> `DoOnMonsterHuntEvents`). A team-shared `QuestActObjZoneKill`
    /// for such a victim is ignored: the direct event already counts it.
    pub direct_kill_credits: Vec<(u32, i64)>,
    /// Rust only: `(victim obj id, quest handle, act, unix ms)` of the team-shared zone kills
    /// this character already counted, so the share of every eligible member counts once.
    pub shared_kill_credits: Vec<(u32, u64, usize, i64)>,
    /// Live sport-fishing hooked fish owned by this character, if any.
    pub(crate) hooked_fish: Option<crate::systems::economy::fishing::HookedFish>,
    /// In-flight sport-fishing hook reservation cast id (`None` when idle).
    pub(crate) pending_fishing_hook: Option<u64>,
    /// Client-reported swim/surface movement confirmed above underwater threshold.
    pub water_surface_confirmed: bool,
    /// Unix ms until which Godfrey's Frozen Marauder cold-breath freeze cannot re-apply.
    pub frozen_marauder_immunity_until_ms: i64,
}

/// How long [`CharacterSkillState`] remembers a kill for the quest kill credit (object ids are
/// reused, so the memory must not outlive the victim by much).
const KILL_CREDIT_MEMORY_MS: i64 = 30_000;

impl CharacterSkillState {
    /// Remembers that the death of `victim` hands this character a direct quest kill event.
    pub fn note_direct_kill_credit(&mut self, victim: u32, now_ms: i64) {
        self.direct_kill_credits
            .retain(|&(v, t)| v != victim && now_ms - t < KILL_CREDIT_MEMORY_MS);
        self.direct_kill_credits.push((victim, now_ms));
    }

    /// Claims a team-shared zone kill of `victim` for one act: false when the character
    /// already has a direct event for the victim or counted the share before.
    pub fn claim_shared_kill_credit(
        &mut self,
        victim: u32,
        quest: u64,
        act: usize,
        now_ms: i64,
    ) -> bool {
        if self
            .direct_kill_credits
            .iter()
            .any(|&(v, t)| v == victim && now_ms - t < KILL_CREDIT_MEMORY_MS)
        {
            return false;
        }
        self.shared_kill_credits
            .retain(|&(.., t)| now_ms - t < KILL_CREDIT_MEMORY_MS);
        if self
            .shared_kill_credits
            .iter()
            .any(|&(v, q, a, _)| (v, q, a) == (victim, quest, act))
        {
            return false;
        }
        self.shared_kill_credits.push((victim, quest, act, now_ms));
        true
    }
}

impl Default for CharacterSkillState {
    fn default() -> Self {
        Self {
            skill_cancelled: false,
            last_cast_ms: 0,
            is_in_post_cast: false,
            ignore_skill_cooldowns: false,
            is_in_aggro_list_of: Vec::new(),
            assaulted_by: Vec::new(),
            assault_on: Vec::new(),
            hostile_players: Vec::new(),
            // `ResurrectHpPercent { get; set; } = 1`
            resurrect_hp_percent: 1,
            resurrect_mp_percent: 1,
            resurrect_offer: false,
            pvp_damage_history: Vec::new(),
            pvp_heal_history: Vec::new(),
            consecutive_death_count: 0,
            last_death_time_ms: 0,
            last_moving_cast_audit_ms: 0,
            direct_kill_credits: Vec::new(),
            shared_kill_credits: Vec::new(),
            hooked_fish: None,
            pending_fishing_hook: None,
            water_surface_confirmed: false,
            frozen_marauder_immunity_until_ms: 0,
        }
    }
}

/// A process-wide counter for task generations (dispel tasks of refreshed buffs become no-ops).
static TASK_GEN: AtomicU64 = AtomicU64::new(1);
static FISHING_CAST_ID: AtomicU64 = AtomicU64::new(1);

/// Next task generation.
pub fn next_task_gen() -> u64 {
    TASK_GEN.fetch_add(1, Ordering::Relaxed)
}
