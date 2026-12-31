//! `Models/Game/NPChar/Npc` (+ `Models/Game/Units/Portal`, which is an `Npc`): identity and the
//! state the visibility packets read. Templates, spawners, AI, aggro, skills and the formula
//! attributes are ported by the NPC subsystem (`systems::npcs`) on top of this shell.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::impl_unit_data;
use crate::models::item::Item;
use crate::models::movement::{GameStanceType, MoveTypeAlertness};
use crate::models::transform::Transform;
use crate::models::unit::{unit_type_flag, BaseUnitType, ModelPostureType, UnitBase};

/// Shared cancellation lifetime for Tower Defense / Rift wave spawns and their summoned
/// descendants (`#125` `TowerDefenseSpawnLifetime`). Cancelling the lifetime aborts any
/// pending `OnSpawn`, deferred `PlotEventEffect`, `SpawnEffect`, or `NpcSpawnerSpawnEffect`
/// callbacks so late wave mobs never leak after a step advances or the occurrence ends.
#[derive(Debug, Default)]
pub struct TowerDefenseSpawnLifetime {
    cancelled: AtomicBool,
}

impl TowerDefenseSpawnLifetime {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            cancelled: AtomicBool::new(false),
        })
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

/// Identity-compared handle to a shared [`TowerDefenseSpawnLifetime`].
#[derive(Debug, Clone)]
pub struct TowerDefLifetimeHandle(pub Arc<TowerDefenseSpawnLifetime>);

impl PartialEq for TowerDefLifetimeHandle {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// `EquipmentContainer` size (`EquipmentItemSlot.Cosplay + 1`).
pub const UNIT_EQUIPMENT_SLOTS: usize = 28;

/// `Portal` (a summoned portal NPC): `TeleportPosition` + `LinkedPortal`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PortalInfo {
    pub teleport_position: Transform,
    /// `LinkedPortal?.ObjId ?? 0`.
    pub linked_portal_obj_id: u32,
    /// `Portal.FactionPermission`: only characters of the owner's faction (or its mother
    /// faction) may use the portal.
    pub faction_permission: bool,
}

/// `Npc`.
#[derive(Debug, Clone, PartialEq)]
pub struct Npc {
    pub unit: UnitBase,
    /// `Template.Gender` / `Template.Race` (`RaceGender => 16 * Gender + Race`).
    pub template_gender: u8,
    pub template_race: u8,
    /// `AnimActionId`: the idle posture for the current time of day (from
    /// `Template.NpcPostureSets`, computed by the NPC subsystem; 0 = none).
    pub anim_action_id: u32,
    /// `Equipment` (`EquipmentContainer`, 28 slots).
    pub equipment: Vec<Option<Item>>,
    /// `Spawner?.Id` (0 = not spawned by a spawner).
    pub spawner_id: u32,
    /// `DeadTime` (unix ms, 0 = `DateTime.MinValue`).
    pub dead_time_ms: i64,
    /// `CanFly`.
    pub can_fly: bool,
    /// `CurrentAggroTarget?.ObjId ?? 0`.
    pub current_aggro_target: u32,
    /// Set for `Portal` NPCs.
    pub portal: Option<PortalInfo>,
    /// `Ai != null` (the AI itself belongs to the NPC subsystem).
    pub has_ai: bool,
    /// `Ai.ShouldTick`: set / cleared by the visibility code when players come and go
    /// (`Region.AddToCharacters` / `RemoveFromCharacters`).
    pub ai_should_tick: bool,
    /// `CharacterTagging.TagTeam` (0 = no team has tagging rights).
    pub tag_team: u32,
    /// `CharacterTagging.Tagger?.ObjId ?? 0` (the player holding tagging rights).
    pub tagger_obj_id: u32,
    // ---- phase 4 / ai ----
    /// `CurrentGameStance` (the C# field default is `Combat`; set through the AI's
    /// `CurrentGameStance` setter, which applies the fly / swim overrides).
    pub current_game_stance: GameStanceType,
    /// `CurrentAlertness`.
    pub current_alertness: MoveTypeAlertness,
    /// `Ai.GetCurrentBehavior() is HoldPositionBehavior or IdleBehavior` (kept by the AI for
    /// `WorldManager.GetReferenceHeight`).
    pub ai_hold_or_idle: bool,
    /// `Spawner?.Position.Z` (`None` without a spawner), kept for `GetReferenceHeight`.
    pub spawner_z: Option<f32>,
    /// Unix ms of the last `MoveTowards` step (`0` = not moving). The NPC group formation
    /// code reads it to tell a moving move leader from a standing one (1.2
    /// `AI.IsMoving(leader.id, 0)`); `StopMovement` and arriving clear it.
    pub last_move_ms: i64,
    /// `_walkerBlockedSinceUtc`: start of the current run of steps with negligible progress.
    pub walker_blocked_since_ms: Option<i64>,
    /// `LastWalkerStepBlocked`.
    pub last_walker_step_blocked: bool,
    /// `LastWalkerStepMeters`.
    pub last_walker_step_meters: f32,
    // ---- phase 5 / ai interaction ----
    /// Whether the client offers this NPC's interaction (cursor / talk marker). `false` while
    /// the NPC runs an `ai_command_sets` row whose `can_interact` is `'f'`; the AI publishes the
    /// change with `SCNpcInteractionStatusChanged` and the visibility code repeats it to players
    /// that enter sight later (INFERRED, see `PORTING.md` WP-5b).
    pub interactable: bool,
    // ---- phase 6 / npc groups ----
    /// Runtime identity of the spawner `NpcGroup` batch this NPC was spawned in
    /// (`0` = not a `npcs/npc/group.rs` member): a monotonic batch id, so object-id reuse can
    /// never relink a follower to an unrelated NPC.
    pub npc_group_instance: u32,
    /// `npc_groups.id` (`0` = no group).
    pub npc_group_id: u32,
    /// `npc_groups.aggro_rule_id` copied at spawn: `0` = neither, `1` = `aggro_link` (members
    /// answer the link-help call), `2` = `aggro_share` (the aggro table is mirrored).
    pub npc_group_aggro_rule_id: i32,
    /// `npc_group_members.is_move_leader`: this NPC moves the formation.
    pub npc_group_is_move_leader: bool,
    /// Obj id of the batch's move leader (`0` = none).
    pub npc_group_leader_obj_id: u32,
    /// `npc_group_members.formation_offset_*` (world-axis deltas; see `PORTING.md`).
    pub npc_group_formation_offset: (f32, f32, f32),
    /// `npc_group_members.formation_tension` (0 is treated as 1.0).
    pub npc_group_formation_tension: f32,
    /// The follower's formation move is running (used to stop it exactly once).
    pub npc_group_formation_moving: bool,
    /// The abuser last shared with the group (avoids a 200 m member scan on every combat tick;
    /// cleared when the NPC's aggro table is cleared).
    pub npc_group_last_share_abuser: u32,
    /// Object ID of the summoner unit for scripted / boss summons (`0` = none).
    pub summoner_obj_id: u32,
    /// Last broadcast horizontal velocity `[vel_x, vel_y]` for Kraken visibility snapshots.
    pub kraken_velocity: [i16; 2],
    /// Guards a Viboros egg (`12958`) against hatching twice.
    pub viboros_egg_hatched: bool,
    /// Active Frozen Marauder (`12920`) slots owned by Godfrey (`12761`).
    pub godfrey_marauders: Option<Box<[u32; 8]>>,
    /// Shared Tower Defense / Rift occurrence or step lifetime token (`#125`).
    pub tower_def_lifetime: Option<TowerDefLifetimeHandle>,
    /// True while walking a quest escort path (`#326`): suppresses seated `anim_action_id`
    /// posture in `SCUnitStatePacket`.
    pub walking_quest_escort: bool,
}

impl Npc {
    /// A new NPC of `template_id` (`NpcManager.Create` fills the template-derived fields).
    pub fn new(template_id: u32) -> Self {
        Self {
            unit: UnitBase {
                template_id,
                ..UnitBase::default()
            },
            template_gender: 0,
            template_race: 0,
            anim_action_id: 0,
            equipment: vec![None; UNIT_EQUIPMENT_SLOTS],
            spawner_id: 0,
            dead_time_ms: 0,
            can_fly: false,
            current_aggro_target: 0,
            portal: None,
            has_ai: false,
            ai_should_tick: false,
            tag_team: 0,
            tagger_obj_id: 0,
            current_game_stance: GameStanceType::COMBAT,
            current_alertness: MoveTypeAlertness::IDLE,
            ai_hold_or_idle: false,
            spawner_z: None,
            last_move_ms: 0,
            walker_blocked_since_ms: None,
            last_walker_step_blocked: false,
            last_walker_step_meters: 0.0,
            interactable: true,
            npc_group_instance: 0,
            npc_group_id: 0,
            npc_group_aggro_rule_id: 0,
            npc_group_is_move_leader: false,
            npc_group_leader_obj_id: 0,
            npc_group_formation_offset: (0.0, 0.0, 0.0),
            npc_group_formation_tension: 0.0,
            npc_group_formation_moving: false,
            npc_group_last_share_abuser: 0,
            summoner_obj_id: 0,
            kraken_velocity: [0; 2],
            viboros_egg_hatched: false,
            godfrey_marauders: None,
            tower_def_lifetime: None,
            walking_quest_escort: false,
        }
    }

    /// `Equipment.GetItemBySlot(slot)`.
    pub fn equipment_item(&self, slot: usize) -> Option<&Item> {
        self.equipment.get(slot).and_then(Option::as_ref)
    }

    /// `Npc.ResetWalkerProgress()`.
    pub fn reset_walker_progress(&mut self) {
        self.walker_blocked_since_ms = None;
        self.last_walker_step_blocked = false;
        self.last_walker_step_meters = 0.0;
    }

    /// `Npc.RecordWalkerStep(blockedByWall, horizontalMeters, attemptedMeters)`.
    pub fn record_walker_step(
        &mut self,
        blocked_by_wall: bool,
        horizontal_meters: f32,
        attempted_meters: f32,
        now_ms: i64,
    ) {
        self.last_walker_step_blocked = blocked_by_wall;
        self.last_walker_step_meters = horizontal_meters;
        // ~100 ms AI/sim tick; `WalkerCollision.StuckSpeed` (0.15) * 0.1 s.
        let min_progress = if blocked_by_wall { 0.015 } else { 0.02 };
        if horizontal_meters >= min_progress {
            self.walker_blocked_since_ms = None;
            return;
        }
        if !blocked_by_wall && attempted_meters < 0.01 {
            return;
        }
        self.walker_blocked_since_ms.get_or_insert(now_ms);
    }

    /// `Npc.IsWalkerStuck()` (the patrol / planned-return progress rule; Rust has no wall
    /// clipping, so the `AppliesWalkerCollision` branch cannot arise).
    pub fn is_walker_stuck(&self, now_ms: i64) -> bool {
        const STUCK_END_MS: i64 = 1_200;
        const WALKER_PROGRESS_MIN_METRES: f32 = 0.02;
        self.walker_blocked_since_ms
            .is_some_and(|since| now_ms - since >= STUCK_END_MS)
            && self.last_walker_step_meters < WALKER_PROGRESS_MIN_METRES
    }
}

impl_unit_data!(Npc, BaseUnitType::Npc, unit_type_flag::NPC, {
    fn model_posture_type(&self) -> ModelPostureType {
        if self.anim_action_id > 0 {
            ModelPostureType::ActorModelState
        } else {
            ModelPostureType::None
        }
    }
    fn race_gender(&self) -> u8 {
        16u8.wrapping_mul(self.template_gender)
            .wrapping_add(self.template_race)
    }
});
