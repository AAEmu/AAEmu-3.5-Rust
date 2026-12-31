//! `Models/Game/AI/v2/Framework/**` (`NpcAi`, `Behavior` bookkeeping, `BehaviorKind`,
//! `Transition`, `TransitionEvent`), `Models/Game/AI/v2/AiCharacters/**` (the per-kind state
//! machines) and `AiUtils.GetAiByType`.
//!
//! An [`NpcAi`] is driven through an [`AiCtx`] (server + owner + the AI state). Behaviors keep
//! their per-instance state in a [`BehaviorSlot`] and never hold a borrow of it across a call
//! back into the AI, so the C# re-entrancy (a behavior's `Tick` / `Exit` calling `Ai.GoToX()`,
//! which exits and enters behaviors before returning) is reproduced exactly: transitions are
//! immediate and nested, like `NpcAi.SetCurrentBehavior`.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Weak};

use crate::models::npc::Npc;
use crate::server::GameServer;
use crate::systems::instances::encounters::registry as encounters;
use crate::systems::skills::controllers::Vec3;
use crate::world::{now_ms, Entity, NpcRef, WorldObject};

use super::behaviors;
use super::evade::CombatEvadeTracker;
use super::geodata::astar::PathNode;
use super::params::{AiCommands, AiParamType, AiParams, AiSkill};
use super::path_handler::{
    resolve_authored_path_actor_flags, AiPathHandler, AiPathPoint, AiPathPointAction,
    RouteSimulationMode,
};

/// `BehaviorKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BehaviorKind {
    Alert,
    AlmightyAttack,
    Attack,
    Dead,
    Despawning,
    DoNothing,
    Dummy,
    FollowPath,
    FollowUnit,
    HoldPosition,
    Idle,
    ReturnState,
    Roaming,
    RunCommandSet,
    Spawning,
    Talk,
    ArcherAttack,
    BigMonsterAttack,
    FlytrapAlert,
    FlytrapAttack,
    WildBoarAttack,
}

impl BehaviorKind {
    /// Every variant, in `as`-cast order (the AI profile keys its arrays by [`Self::index`]).
    pub const ALL: [Self; Self::COUNT] = [
        Self::Alert,
        Self::AlmightyAttack,
        Self::Attack,
        Self::Dead,
        Self::Despawning,
        Self::DoNothing,
        Self::Dummy,
        Self::FollowPath,
        Self::FollowUnit,
        Self::HoldPosition,
        Self::Idle,
        Self::ReturnState,
        Self::Roaming,
        Self::RunCommandSet,
        Self::Spawning,
        Self::Talk,
        Self::ArcherAttack,
        Self::BigMonsterAttack,
        Self::FlytrapAlert,
        Self::FlytrapAttack,
        Self::WildBoarAttack,
    ];
    /// Number of variants (`BehaviorKind::ALL.len()`, usable in const contexts).
    pub const COUNT: usize = 21;

    /// The variant's index (declaration order, the profile array key).
    pub fn index(self) -> usize {
        self as usize
    }

    /// A combat behavior: its tick clears stale targets and `OnNoAggroTarget` returns the NPC
    /// home (the 1.2 Flytrap trap attack clears its stale aggro without a return transition).
    fn is_combat(self) -> bool {
        matches!(
            self,
            Self::AlmightyAttack
                | Self::ArcherAttack
                | Self::Attack
                | Self::BigMonsterAttack
                | Self::FlytrapAttack
                | Self::WildBoarAttack
        )
    }
}

/// `TransitionEvent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransitionEvent {
    OnAggroTargetChanged,
    OnTalk,
    OnReturnToTalkPos,
    OnNoAggroTarget,
    ReturnToIdlePos,
}

/// The `NpcAi` subclasses (`AiCharacters`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AiKind {
    AlmightyNpc,
    ArcherHoldPosition,
    ArcherRoaming,
    BigMonsterHoldPosition,
    BigMonsterRoaming,
    Default,
    Dummy,
    Flytrap,
    HoldPosition,
    Roaming,
    TowerDefenseAttacker,
    WildBoarHoldPosition,
    WildBoarRoaming,
}

impl AiKind {
    /// 3.5 `RoamEligibilityRules.RoamingFamilies`.
    pub fn is_roaming_family(self) -> bool {
        matches!(
            self,
            Self::Roaming | Self::ArcherRoaming | Self::BigMonsterRoaming | Self::WildBoarRoaming
        )
    }

    /// `AiUtils.GetAiByType(type, owner)` (`None` = `null`, no AI).
    ///
    /// AI 11 `siegeweapon_place` and AI 12 `bomb` are no AI by design: the C#
    /// `GetAiByType` / `AiParams.CreateByType` return `null` for both and the 1.2 data has no
    /// `npc_ai_params` row, so the 61 placeholder / test / cutscene NPCs (e.g. NPC 52, the
    /// `mother ...` templates, `QA_TEST_*`) and the 3 bomb / flying-machine pilot NPCs have no
    /// behaviour to port.
    pub fn by_type(t: Option<AiParamType>) -> Option<Self> {
        use AiParamType as T;
        Some(match t? {
            T::AlmightyNpc => Self::AlmightyNpc,
            T::ArcherHoldPosition => Self::ArcherHoldPosition,
            T::ArcherRoaming => Self::ArcherRoaming,
            T::BigMonsterRoaming => Self::BigMonsterRoaming,
            T::BigMonsterHoldPosition => Self::BigMonsterHoldPosition,
            T::Default => Self::Default,
            T::Dummy => Self::Dummy,
            T::Flytrap => Self::Flytrap,
            T::HoldPosition => Self::HoldPosition,
            T::Roaming => Self::Roaming,
            T::TowerDefenseAttacker => Self::TowerDefenseAttacker,
            T::WildBoarHoldPosition => Self::WildBoarHoldPosition,
            T::WildBoarRoaming => Self::WildBoarRoaming,
            _ => return None,
        })
    }

    /// The C# class name (`npc.Ai?.GetType().Name`).
    pub fn class_name(self) -> &'static str {
        match self {
            Self::AlmightyNpc => "AlmightyNpcAiCharacter",
            Self::ArcherHoldPosition => "ArcherHoldPositionAiCharacter",
            Self::ArcherRoaming => "ArcherRoamingAiCharacter",
            Self::BigMonsterHoldPosition => "BigMonsterHoldPositionAiCharacter",
            Self::BigMonsterRoaming => "BigMonsterRoamingAiCharacter",
            Self::Default => "DefaultAiCharacter",
            Self::Dummy => "DummyAiCharacter",
            Self::Flytrap => "FlytrapAiCharacter",
            Self::HoldPosition => "HoldPositionAiCharacter",
            Self::Roaming => "RoamingAiCharacter",
            Self::TowerDefenseAttacker => "TowerDefenseAttackerAiCharacter",
            Self::WildBoarHoldPosition => "WildBoarHoldPositionAiCharacter",
            Self::WildBoarRoaming => "WildBoarRoamingAiCharacter",
        }
    }

    /// The behavior `GoToCombat()` enters (the per-character override).
    fn combat_behavior(self) -> BehaviorKind {
        match self {
            Self::AlmightyNpc => BehaviorKind::AlmightyAttack,
            Self::ArcherHoldPosition | Self::ArcherRoaming => BehaviorKind::ArcherAttack,
            Self::BigMonsterHoldPosition | Self::BigMonsterRoaming => {
                BehaviorKind::BigMonsterAttack
            }
            Self::Flytrap => BehaviorKind::FlytrapAttack,
            Self::WildBoarHoldPosition | Self::WildBoarRoaming => BehaviorKind::WildBoarAttack,
            _ => BehaviorKind::Attack,
        }
    }
}

/// `ArcherAttackBehavior.Phase`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArcherPhase {
    #[default]
    Base,
    TryingMeleeSkill,
    UsedMeleeSkill,
    TryingRangedDefSkill,
    UsedRangedDefSkill,
    TryingMakeAGapSkill,
    NeedMakeAGap,
}

/// The per-instance fields of a behavior object (`Behavior` + `BaseCombatBehavior` + the
/// fields of the concrete class).
#[derive(Debug, Clone, Default)]
pub struct BehaviorSlot {
    pub(super) nazar: Option<Box<super::behaviors::nazar::Rotation>>,
    pub(super) red_dragon: Option<Box<super::behaviors::red_dragon::Encounter>>,
    pub(super) twisted_gate_portal_phases: u8,
    // ---- Behavior ----
    /// `_delayEnd` (unix ms).
    pub delay_end: i64,
    /// `_nextTimeToDelay` (seconds).
    pub next_time_to_delay: f32,
    pub min_weapon_range: f32,
    pub max_weapon_range: f32,
    /// `Throttle()`'s `_lastTick` (unix ms; `i64::MIN` = `DateTime.MinValue`).
    pub last_tick: Option<i64>,
    /// `this.CheckInterval(...)` per call site (next allowed unix ms).
    pub intervals: HashMap<u8, i64>,
    // ---- BaseCombatBehavior ----
    pub strafe_during_delay: bool,
    pub pipe_name: String,
    pub phase_type: u32,
    pub combat_start_time: i64,
    pub skill_queue: VecDeque<AiSkill>,
    /// Per-encounter set of fired Almighty `start_ai_skills` ids (`#290`), cleared on combat enter/exit.
    pub used_start_skills: std::collections::HashSet<u32>,
    pub armory_portal_cleared: bool,
    // ---- concrete classes ----
    pub(super) next_frozen_marauder_aura_ms: i64,
    /// `_enter` (most behaviors).
    pub enter: bool,
    /// `_isInitialized` (Idle, HoldPosition, Talk).
    pub initialized: bool,
    /// `_greeted` (Idle, HoldPosition, Talk): player obj id -> unix ms.
    pub greeted: BTreeMap<u32, i64>,
    /// `HoldPositionBehavior._lastSkillCheck`.
    pub last_skill_check: i64,
    /// `HoldPositionBehavior._isFollowingNpc`.
    pub following_npc: bool,
    /// `AlertBehavior._oldRotation` (radians).
    pub old_rotation: (f32, f32, f32),
    /// `ReturnStateBehavior._timeoutTime`.
    pub timeout_time: i64,
    /// `ReturnStateBehavior._stuckTicks` (consecutive stuck ticks; 2 completes the return).
    pub stuck_ticks: i32,
    /// `RoamingBehavior._targetRoamPosition` / `_nextRoaming`.
    pub roam_target: Vec3,
    pub next_roaming: i64,
    /// `SpawningBehavior._usedSpawnSkills`.
    pub used_spawn_skills: bool,
    /// `ArcherAttackBehavior.Phase` / `MakeAGapCount`.
    pub archer_phase: ArcherPhase,
    pub make_a_gap_count: i32,
    /// `WildBoarAttackBehavior._currHealth` / `_combatStartSkill`.
    pub curr_health: f32,
    pub combat_start_skill: bool,
    /// `FlytrapAttackBehavior._aiParams` / `AlmightyAttackBehavior._aiParams`.
    pub ai_params: Option<Arc<AiParams>>,
}

/// `Npc.CheckInterval` call sites (the NPC object is the caller).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NpcIntervalSite {
    AttackBehavior,
    AlmightyAttackBehavior,
}

/// A chase that stopped at a ledge (`behaviors::chase_move`): when it started and how far the
/// victim was then. Only progress ends it: a step along a planned route, or the chaser getting
/// clearly closer to the victim. A possible step sideways or away does not.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LedgeBlock {
    /// Unix ms of the first blocked step.
    pub since_ms: i64,
    /// Object id of the victim the chaser was blocked chasing.
    pub victim: u32,
    /// 3D distance (m) from the chaser to the victim at the first blocked step.
    pub distance: f32,
}

/// Bookkeeping of the last chase route (`behaviors::move_in_range` / `update_target`); the C#
/// code only compared the victim position with `PathNode.EndPointPos`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChasePath {
    /// Object id of the victim the route was computed for.
    pub target: u32,
    /// Unix ms the route was computed.
    pub at_ms: i64,
    /// The search produced waypoints (an exhausted route is only re-planned in that case, so a
    /// failing lookup does not retry every throttle period).
    pub had_route: bool,
    /// Last NPC position where chase progress was observed along `found_path`.
    pub progress_pos: Vec3,
    /// Unix ms of `progress_pos`.
    pub progress_at_ms: i64,
}

/// Weapon attack cadence tracker for NPC basic attacks (2/3/4) with generation guard (`#166`/`#167`).
#[derive(Debug, Default)]
pub struct NpcWeaponCadence {
    started: HashMap<u32, i64>,
    generation: u64,
}

impl NpcWeaponCadence {
    pub fn is_basic_attack(skill_id: u32) -> bool {
        matches!(skill_id, 2..=4)
    }

    pub fn can_use(
        &self,
        server: &GameServer,
        owner: &WorldObject,
        skill_id: u32,
        now_ms: i64,
    ) -> Option<u64> {
        let gen = self.generation;
        if !Self::is_basic_attack(skill_id) {
            return Some(gen);
        }
        let Some(&started) = self.started.get(&skill_id) else {
            return Some(gen);
        };
        // Native NPC intervals use the common fist spec (holdable 0), even when equipped (`#166`).
        let base_ms = server
            .game_data
            .items
            .holdable(0)
            .filter(|h| h.speed > 0)
            .map_or(1500.0, |h| f64::from(h.speed));
        let attr = if skill_id == 4 {
            crate::models::unit::UnitAttribute::RangedSpeedMul
        } else {
            crate::models::unit::UnitAttribute::MeleeSpeedMul
        };
        let haste = owner
            .with_unit(|u| u.unit().calculate_with_bonuses(0.0, attr, now_ms))
            .unwrap_or(0.0);
        let gcd_mul = crate::systems::skills::stats::stat(
            server,
            owner,
            crate::systems::skills::stats::StatKind::GlobalCooldownMul,
        );
        let interval = (base_ms * (gcd_mul / 100.0) * 1000.0 / (1000.0 + haste.max(-999.0)))
            .clamp(0.0, f64::from(i32::MAX)) as i64;
        (now_ms >= started.saturating_add(interval)).then_some(gen)
    }

    pub fn record_result(&mut self, skill_id: u32, started_ms: i64, result: u8, generation: u64) {
        if Self::is_basic_attack(skill_id) && result == 0 && generation == self.generation {
            self.started.insert(skill_id, started_ms);
        }
    }

    pub fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.started.clear();
    }
}

/// Exclusive quest follow lease held by a player's active quest (`#162`/`#325`).
#[derive(Debug, Clone)]
pub struct QuestFollowLease {
    pub owner_character_id: u32,
    pub quest_id: u32,
    pub target: WorldObject,
    pub saved_idle_position: Vec3,
}

/// One-way + return-retrace path for escorted quest guards (`#325`/`#326`).
#[derive(Debug, Clone)]
pub struct QuestEscortPath {
    pub points: Vec<AiPathPoint>,
    pub handler: AiPathHandler,
    pub return_requested: bool,
    pub returning: bool,
    pub stopped: bool,
}

impl QuestEscortPath {
    pub fn new(points: Vec<AiPathPoint>) -> Self {
        let mut handler = AiPathHandler::default();
        handler.ai_path_looping = false;
        handler
            .ai_path_points_remaining
            .extend(points.iter().cloned());
        Self {
            points,
            handler,
            return_requested: false,
            returning: false,
            stopped: false,
        }
    }
}

/// `NpcAi` (one per NPC with an `AiFileId` the factory knows).
#[derive(Debug)]
pub struct NpcAi {
    pub kind: AiKind,
    /// `Owner` (`null` after `Npc.Delete`, or once the NPC object is gone).
    pub owner: Option<Weak<Entity<Npc>>>,
    pub owner_obj_id: u32,
    pub weapon_cadence: NpcWeaponCadence,
    pub(super) is_kraken: bool,
    /// `ShouldTick` (kept for parity; the C# tick does not read it).
    pub should_tick: bool,
    pub already_targeted: bool,
    pub idle_position: Vec3,
    pub home_position: Vec3,
    /// `Param` (`null` until a behavior assigns `Owner.Template.AiParams`).
    pub param: Option<Arc<AiParams>>,
    /// `PathNode` (A* state for the geodata chase).
    pub path_node: PathNode,
    /// The last chase route (`None` = no route yet / reset on entering or leaving combat).
    pub chase_path: Option<ChasePath>,
    /// The chase is waiting at a ledge (`None` = not blocked), see [`LedgeBlock`].
    pub ledge_block: Option<LedgeBlock>,
    /// Progress of the current chase (`CombatEvade.Tracker`), see [`super::evade`].
    pub combat_evade: CombatEvadeTracker,
    behaviors: BTreeMap<BehaviorKind, BehaviorSlot>,
    transitions: BTreeMap<BehaviorKind, Vec<(TransitionEvent, BehaviorKind)>>,
    current: Option<BehaviorKind>,
    default: Option<BehaviorKind>,
    /// `_nextAlertCheckTime` / `_alertEndTime` (unix ms, 0 = `MinValue`).
    pub next_alert_check_time: i64,
    pub alert_end_time: i64,
    /// `AiCommandsQueue`, `AiCurrentCommand`, `AiCurrentCommandStartTime`,
    /// `AiCurrentCommandRunTime` (ms, may be negative).
    pub commands_queue: VecDeque<AiCommands>,
    pub current_command: Option<AiCommands>,
    pub current_command_start_time: i64,
    pub current_command_run_time_ms: i64,
    pub path_handler: AiPathHandler,
    /// `RouteSimulationMode` (`Full` / `Virtual`), resolved per tick by `FollowPath`.
    pub route_simulation_mode: RouteSimulationMode,
    /// Timestamps in unix ms (`Stopwatch` ticks in the C#).
    pub last_route_simulation_ms: i64,
    pub next_virtual_route_tick_ms: i64,
    pub pending_virtual_route_elapsed_ms: i64,
    pub last_full_route_movement_ms: i64,
    pub pending_full_route_movement_ms: i64,
    /// `AiFollowUnitObj`.
    pub follow_unit: Option<WorldObject>,
    /// Exclusive quest follow lease (`#162`/`#325`).
    pub quest_follow: Option<QuestFollowLease>,
    /// Active one-way + return-retrace quest escort path (`#325`/`#326`).
    pub quest_escort_path: Option<QuestEscortPath>,
    /// The `ai_command_sets` id (whose `can_interact` is `'f'`) that currently makes the NPC
    /// non-interactable; `None` = interactable. See [`super::interaction`].
    pub locked_command_set: Option<u32>,
    /// One-shot encounter intro command sets ([`encounters::is_encounter_intro`]) already
    /// started on this live NPC instance, so re-entering a trigger sphere does not replay them.
    pub started_encounter_intros: Vec<u32>,
    pub ai_file_name: String,
    pub ai_file_name2: String,
    pub ai_skill_id: u32,
    pub ai_time_out: u32,
    /// `Owner.CheckInterval(...)` per call site.
    pub npc_intervals: HashMap<NpcIntervalSite, i64>,
    /// The NPC was spawned by `NpcSpawnerNpc.Spawn` (`npc.Simulation != null`).
    pub has_simulation: bool,
    /// `npc.RegisterNpcEvents()` ran (`NpcSpawnerNpc.Spawn`, before `GoToSpawn`).
    pub events_registered: bool,
    /// The NPC has been in a region at least once (used to detect `Npc.Delete`).
    pub was_in_world: bool,
    /// `_behaviors` insertion order (`Dictionary` enumeration order).
    behavior_order: Vec<BehaviorKind>,
}

/// The context every AI method runs with.
pub struct AiCtx<'a> {
    pub server: &'a GameServer,
    pub npc: NpcRef,
    pub obj: WorldObject,
    pub ai: &'a mut NpcAi,
}

impl NpcAi {
    /// `AiUtils.GetAiByType(type, owner)` + `NpcAi.Start()` (`Build` + `CheckValid`).
    pub fn new(kind: AiKind, owner: &NpcRef) -> Self {
        let is_kraken = owner.data().unit.template_id == crate::world::kraken::TEMPLATE;
        let mut ai = Self {
            kind,
            owner: Some(Arc::downgrade(owner)),
            owner_obj_id: owner.obj_id,
            weapon_cadence: NpcWeaponCadence::default(),
            is_kraken,
            should_tick: false,
            already_targeted: false,
            idle_position: Vec3::default(),
            home_position: Vec3::default(),
            param: None,
            path_node: PathNode::default(),
            chase_path: None,
            ledge_block: None,
            combat_evade: CombatEvadeTracker::default(),
            behaviors: BTreeMap::new(),
            transitions: BTreeMap::new(),
            current: None,
            default: None,
            next_alert_check_time: 0,
            alert_end_time: 0,
            commands_queue: VecDeque::new(),
            current_command: None,
            current_command_start_time: 0,
            current_command_run_time_ms: 0,
            path_handler: AiPathHandler::default(),
            route_simulation_mode: RouteSimulationMode::Full,
            last_route_simulation_ms: 0,
            next_virtual_route_tick_ms: 0,
            pending_virtual_route_elapsed_ms: 0,
            last_full_route_movement_ms: 0,
            pending_full_route_movement_ms: 0,
            follow_unit: None,
            quest_follow: None,
            quest_escort_path: None,
            locked_command_set: None,
            started_encounter_intros: Vec::new(),
            ai_file_name: String::new(),
            ai_file_name2: String::new(),
            ai_skill_id: 0,
            ai_time_out: 0,
            npc_intervals: HashMap::new(),
            has_simulation: false,
            events_registered: false,
            was_in_world: false,
            behavior_order: Vec::new(),
        };
        ai.build();
        ai.check_valid();
        ai
    }

    fn add_behavior(&mut self, kind: BehaviorKind) {
        if self
            .behaviors
            .insert(kind, BehaviorSlot::default())
            .is_none()
        {
            self.behavior_order.push(kind);
        }
    }

    fn add_transition(&mut self, from: BehaviorKind, on: TransitionEvent, to: BehaviorKind) {
        self.transitions.entry(from).or_default().push((on, to));
    }

    /// The `Build()` of every AI character.
    fn build(&mut self) {
        use BehaviorKind as B;
        use TransitionEvent as E;
        let k = self.kind;
        self.add_behavior(B::Spawning);
        if k == AiKind::Dummy {
            self.add_behavior(B::Dummy);
            self.default = Some(B::Dummy);
            self.add_behavior(B::Dead);
            self.add_behavior(B::Despawning);
            return;
        }
        let attack = k.combat_behavior();
        // The default ("idle") behavior of the character.
        let idle_kind = match k {
            AiKind::AlmightyNpc => B::Idle,
            AiKind::Default => B::DoNothing,
            AiKind::ArcherRoaming
            | AiKind::BigMonsterRoaming
            | AiKind::Roaming
            | AiKind::WildBoarRoaming => B::Roaming,
            _ => B::HoldPosition,
        };
        self.add_behavior(idle_kind);
        self.default = Some(idle_kind);
        self.add_transition(idle_kind, E::OnAggroTargetChanged, attack);
        // Roaming / DoNothing defaults have no ReturnToIdlePos transition.
        if !matches!(idle_kind, B::Roaming | B::DoNothing) {
            self.add_transition(idle_kind, E::ReturnToIdlePos, B::ReturnState);
        }
        self.add_transition(idle_kind, E::OnTalk, B::Talk);

        self.add_behavior(B::RunCommandSet);
        self.add_transition(B::RunCommandSet, E::OnAggroTargetChanged, attack);
        self.add_transition(B::RunCommandSet, E::OnTalk, B::Talk);
        self.add_behavior(B::Talk);
        self.add_transition(B::Talk, E::OnReturnToTalkPos, B::ReturnState);
        self.add_transition(B::Talk, E::OnAggroTargetChanged, attack);
        if k == AiKind::Flytrap {
            self.add_behavior(B::FlytrapAlert);
            self.add_transition(B::FlytrapAlert, E::OnAggroTargetChanged, attack);
            // FlytrapAttack has no OnNoAggroTarget transition, and Flytrap has no
            // FollowPath / FollowUnit behaviors.
            self.add_behavior(B::FlytrapAttack);
        } else {
            self.add_behavior(B::Alert);
            self.add_transition(B::Alert, E::OnAggroTargetChanged, attack);
            self.add_behavior(attack);
            self.add_transition(attack, E::OnNoAggroTarget, B::ReturnState);
            self.add_behavior(B::FollowPath);
            if k == AiKind::BigMonsterRoaming {
                self.add_transition(B::FollowPath, E::OnAggroTargetChanged, attack);
            }
            self.add_transition(B::FollowPath, E::OnTalk, B::Talk);
            self.add_behavior(B::FollowUnit);
            self.add_transition(B::FollowUnit, E::OnAggroTargetChanged, attack);
            self.add_transition(B::FollowUnit, E::OnTalk, B::Talk);
        }
        self.add_behavior(B::ReturnState);
        self.add_behavior(B::Dead);
        self.add_behavior(B::Despawning);
        // Every character except Almighty (whose default is Idle) also adds Idle at the end.
        // Idle is entered transiently after RunCommandSet, Alert, FollowPath, and ReturnState:
        // bind OnAggroTargetChanged here too so damage landing during Idle transitions straight
        // into combat instead of dropping the aggro event and returning to passive Roaming.
        if idle_kind != B::Idle {
            self.add_behavior(B::Idle);
            self.add_transition(B::Idle, E::OnAggroTargetChanged, attack);
        }
    }

    /// `CheckValid()`: logs transitions to behaviors the character does not have.
    fn check_valid(&self) {
        for list in self.transitions.values() {
            for (on, kind) in list {
                if !self.behaviors.contains_key(kind) {
                    tracing::error!(
                        "Transition is invalid. Type {kind:?} missing, while used in transition on {on:?}"
                    );
                }
            }
        }
    }

    /// `GetCurrentBehavior()`.
    pub fn current_behavior(&self) -> Option<BehaviorKind> {
        self.current
    }

    /// `GetAiBehaviorList()` keys.
    pub fn behavior_kinds(&self) -> Vec<BehaviorKind> {
        self.behaviors.keys().copied().collect()
    }

    /// `GetAiBehaviorList()` keys in the C# `Dictionary` enumeration order (`AddBehavior` order).
    pub fn behavior_list(&self) -> Vec<BehaviorKind> {
        self.behavior_order.clone()
    }

    /// `_defaultBehavior`.
    pub fn default_behavior(&self) -> Option<BehaviorKind> {
        self.default
    }

    /// The transitions of a behavior (tests / diagnostics).
    pub fn transitions_of(&self, kind: BehaviorKind) -> Vec<(TransitionEvent, BehaviorKind)> {
        self.transitions.get(&kind).cloned().unwrap_or_default()
    }

    pub fn slot(&mut self, kind: BehaviorKind) -> &mut BehaviorSlot {
        self.behaviors.entry(kind).or_default()
    }

    /// Read-only view of a behavior slot (tests / diagnostics).
    pub fn behavior_slot(&self, kind: BehaviorKind) -> Option<&BehaviorSlot> {
        self.behaviors.get(&kind)
    }

    pub fn has_behavior(&self, kind: BehaviorKind) -> bool {
        self.behaviors.contains_key(&kind)
    }

    /// `HasPersistentAi()` widened by the finite ongoing work that must finish even after the
    /// last player leaves the region:
    ///
    /// - an in-progress AI command (`CurrentCommand`: the queue entry was already popped and its
    ///   `Timeout` / cooldown wait is still running),
    /// - the spawn initialization (`Spawning` and the `RunCommandSet` settle step on the way to
    ///   `Idle`), so the manager initialization grace actually runs the state machine,
    /// - `ReturnState` (return home / to the talk position),
    /// - a combat behavior with live aggro entries (the tick clears the stale targets once the
    ///   player is gone and `OnNoAggroTarget` returns the NPC home).
    ///
    /// Settled `Idle` / `Roaming` / `DoNothing` / `Alert` without such work stays dormant. The
    /// manager's wake / maintenance classification and the [`AiCtx::tick`] guard share this one
    /// predicate, so selection and can-tick cannot disagree; the cold-NPC distance reclamation
    /// reads it too and thus never deletes an NPC mid-initialization / mid-return / mid-command.
    pub fn has_persistent_ai(&self) -> bool {
        !self.path_handler.ai_path_points.is_empty()
            || !self.path_handler.ai_path_points_remaining.is_empty()
            || self.follow_unit.is_some()
            || self.quest_escort_path.is_some()
            || !self.commands_queue.is_empty()
            // Flytrap towers pulse their 200 m aggro self-skill from the idle behavior; they
            // must not go dormant before the first wave/mob arrives.
            || (self.kind == AiKind::Flytrap && self.current == Some(BehaviorKind::HoldPosition))
            || self.has_finite_work()
    }

    /// `HasNonPathPersistentAi`: follow target / queued commands keep the route in Full mode.
    pub fn has_non_path_persistent_ai(&self) -> bool {
        self.follow_unit.is_some()
            || self.quest_escort_path.is_some()
            || !self.commands_queue.is_empty()
            || self.current_command.is_some()
    }

    /// The finite ongoing work of [`Self::has_persistent_ai`].
    fn has_finite_work(&self) -> bool {
        self.current_command.is_some()
            || matches!(
                self.current,
                Some(
                    BehaviorKind::Spawning
                        | BehaviorKind::RunCommandSet
                        | BehaviorKind::ReturnState
                )
            )
            || self.has_actual_combat_work()
    }

    /// A combat behavior with opponents still in the aggro table: the tick clears the stale
    /// targets and returns the NPC home. Without opponents the combat behavior is dormant (a
    /// Flytrap trap whose aggro was cleared has no `OnNoAggroTarget` return transition).
    fn has_actual_combat_work(&self) -> bool {
        if !self.current.is_some_and(BehaviorKind::is_combat) {
            return false;
        }
        self.owner()
            .is_some_and(|npc| !npc.data().unit.skill_state.aggro_table.is_empty())
    }

    /// The owner, while it exists.
    /// True when the AI has a quest follow lease for another player/quest, is returning on an
    /// escort path, is patrolling, in combat, or executing a command set (`#325`).
    pub fn is_busy_for_quest_follow(&self, owner_character_id: u32, quest_id: u32) -> bool {
        if let Some(lease) = &self.quest_follow {
            if lease.owner_character_id == owner_character_id && lease.quest_id == quest_id {
                return false;
            }
            return true;
        }
        if self.quest_escort_path.is_some() {
            return true;
        }
        let owner_busy = self.owner().is_some_and(|npc| {
            let n = npc.data();
            n.unit.hp <= 0 || n.unit.is_dead() || n.unit.is_in_patrol
        });
        owner_busy
            || self.current_command.is_some()
            || !self.commands_queue.is_empty()
            || self.current.is_some_and(BehaviorKind::is_combat)
    }

    /// True if the NPC's AI owns a quest follow lease for `(owner_character_id, quest_id)`.
    pub fn owns_quest_follow(&self, owner_character_id: u32, quest_id: u32) -> bool {
        self.quest_follow
            .as_ref()
            .is_some_and(|l| l.owner_character_id == owner_character_id && l.quest_id == quest_id)
    }

    pub fn owner(&self) -> Option<NpcRef> {
        self.owner.as_ref().and_then(Weak::upgrade)
    }
}

impl<'a> AiCtx<'a> {
    /// The state of behavior `kind`.
    pub fn st(&mut self, kind: BehaviorKind) -> &mut BehaviorSlot {
        self.ai.slot(kind)
    }

    /// `SetCurrentBehavior(Behavior behavior)` (`None` = `null`).
    pub fn set_current(&mut self, behavior: Option<BehaviorKind>) {
        if self.ai.current == behavior {
            return;
        }
        tracing::trace!(
            "Npc {}:{} leaving behavior {:?}, Entering behavior {:?}",
            self.npc.data().unit.template_id,
            self.npc.obj_id,
            self.ai.current,
            behavior
        );
        if let Some(cur) = self.ai.current {
            // WP-5b: the command set runs across `RunCommandSet`, `FollowPath` and
            // `FollowUnit`; leaving them for any other behavior abandons the set (the state
            // machine never returns to it), so a `can_interact = 'f'` lock is released here
            // too, not only on the queue-empty path (INFERRED, see PORTING.md).
            let run = |b: BehaviorKind| {
                matches!(
                    b,
                    BehaviorKind::RunCommandSet
                        | BehaviorKind::FollowPath
                        | BehaviorKind::FollowUnit
                )
            };
            if self.ai.locked_command_set.is_some() && run(cur) && !behavior.is_some_and(run) {
                super::interaction::release(self);
            }
            behaviors::exit(self, cur);
        }
        if matches!(
            behavior,
            Some(
                BehaviorKind::Spawning
                    | BehaviorKind::ReturnState
                    | BehaviorKind::Dead
                    | BehaviorKind::Despawning
                    | BehaviorKind::Idle
                    | BehaviorKind::HoldPosition
                    | BehaviorKind::Roaming
                    | BehaviorKind::DoNothing
                    | BehaviorKind::Dummy
            )
        ) {
            self.ai.weapon_cadence.reset();
        }
        self.ai.current = behavior;
        self.npc.data().ai_hold_or_idle = matches!(
            behavior,
            Some(BehaviorKind::HoldPosition | BehaviorKind::Idle)
        );
        if let Some(b) = behavior {
            behaviors::enter(self, b);
        }
    }

    /// `SetCurrentBehavior(BehaviorKind kind)` (ignored when the character lacks it).
    pub fn set_current_kind(&mut self, kind: BehaviorKind) {
        if !self.ai.has_behavior(kind) {
            tracing::trace!(
                "Trying to set Npc {}:{} current behavior, but it is not valid. Missing behavior: {kind:?}",
                self.npc.data().unit.template_id,
                self.npc.obj_id
            );
            return;
        }
        self.set_current(Some(kind));
    }

    /// `Transition(on)`.
    pub fn transition(&mut self, on: TransitionEvent) {
        let Some(cur) = self.ai.current else {
            return;
        };
        let Some(list) = self.ai.transitions.get(&cur) else {
            return;
        };
        let Some(&(_, kind)) = list.iter().find(|(e, _)| *e == on) else {
            return;
        };
        let target = self.ai.has_behavior(kind).then_some(kind);
        self.set_current(target);
    }

    /// `OnNoAggroTarget()`.
    pub fn on_no_aggro_target(&mut self) {
        self.transition(TransitionEvent::OnNoAggroTarget);
    }

    /// `OnAggroTargetChanged()`.
    pub fn on_aggro_target_changed(&mut self) {
        if self.running_encounter_intro() {
            return;
        }
        self.transition(TransitionEvent::OnAggroTargetChanged);
    }

    pub(crate) fn running_encounter_intro(&self) -> bool {
        self.ai
            .current_command
            .as_ref()
            .or_else(|| self.ai.commands_queue.front())
            .is_some_and(|command| encounters::is_encounter_intro(command.cmd_set_id))
    }

    // ---- GoToX (forced state changes; the AI characters override a few) ----

    pub fn go_to_spawn(&mut self) {
        self.set_current_kind(BehaviorKind::Spawning);
    }

    pub fn go_to_idle(&mut self) {
        if self.ai.kind == AiKind::Dummy {
            return self.set_current_kind(BehaviorKind::Dummy);
        }
        self.set_current_kind(BehaviorKind::Idle);
    }

    pub fn go_to_run_command_set(&mut self) {
        if self.ai.kind == AiKind::Dummy {
            return self.set_current_kind(BehaviorKind::Dummy);
        }
        self.set_current_kind(BehaviorKind::RunCommandSet);
    }

    pub fn go_to_talk(&mut self) {
        self.set_current_kind(BehaviorKind::Talk);
    }

    pub fn go_to_alert(&mut self) {
        if self.ai.kind == AiKind::Flytrap {
            return self.set_current_kind(BehaviorKind::FlytrapAlert);
        }
        self.set_current_kind(BehaviorKind::Alert);
    }

    pub fn go_to_combat(&mut self) {
        let k = if self.ai.kind == AiKind::Dummy {
            BehaviorKind::Attack
        } else {
            self.ai.kind.combat_behavior()
        };
        self.set_current_kind(k);
    }

    pub fn go_to_follow_path(&mut self) {
        self.set_current_kind(BehaviorKind::FollowPath);
    }

    pub fn go_to_follow_unit(&mut self) {
        self.set_current_kind(BehaviorKind::FollowUnit);
    }

    /// Updates `npc.walking_quest_escort` (`#326`) and broadcasts `SCUnitModelPostureChangedPacket`
    /// to drop or restore an authored seated/idle `anim_action_id` only at route stops.
    pub fn set_quest_escort_walking(&mut self, walking: bool) {
        let (changed, anim_action_id, alive) = {
            let mut n = self.npc.data();
            let alive = n.unit.hp > 0 && !n.unit.is_dead();
            if n.walking_quest_escort == walking {
                (false, n.anim_action_id, alive)
            } else {
                n.walking_quest_escort = walking;
                (true, n.anim_action_id, alive)
            }
        };
        if changed && alive && anim_action_id != 0 {
            let p = {
                let n = self.npc.data();
                crate::systems::npcs::npc::packets::SCUnitModelPostureChangedPacket {
                    obj_id: self.npc.obj_id,
                    posture: crate::models::unit::UnitData::model_posture_type(&*n),
                    has_loot_left: n.unit.has_loot_left,
                    anim_action_id,
                    activate_animation: !walking,
                    turret_pitch: 0.0,
                    turret_yaw: 0.0,
                }
            };
            super::npc::broadcast_packet(self, &p);
        }
    }

    pub fn clear_quest_escort_path(&mut self) {
        if self.ai.quest_escort_path.is_some() {
            self.set_quest_escort_walking(false);
        }
        self.ai.quest_escort_path = None;
    }

    /// True if this NPC's active quest follow lease belongs to `(owner_character_id, quest_id)`.
    pub fn is_quest_follow_owner(&self, owner_character_id: u32, quest_id: u32) -> bool {
        self.ai
            .quest_follow
            .as_ref()
            .is_some_and(|l| l.owner_character_id == owner_character_id && l.quest_id == quest_id)
    }

    /// Acquires an exclusive quest follow lease (`#162`/`#325`). Returns `false` when the NPC is
    /// dead, patrolling, executing a command set, leased to another player/quest, or returning on
    /// an escort path.
    pub fn try_start_quest_follow(
        &mut self,
        owner_character_id: u32,
        quest_id: u32,
        target: WorldObject,
        escort_path: Option<Vec<AiPathPoint>>,
    ) -> bool {
        if let Some(existing) = &self.ai.quest_follow {
            if existing.owner_character_id == owner_character_id && existing.quest_id == quest_id {
                return true;
            }
            return false;
        }
        if self.ai.quest_escort_path.is_some() {
            return false;
        }
        let (alive, patrolling) = {
            let n = self.npc.data();
            (n.unit.hp > 0 && !n.unit.is_dead(), n.unit.is_in_patrol)
        };
        if !alive
            || patrolling
            || self.ai.current_command.is_some()
            || !self.ai.commands_queue.is_empty()
            || self.ai.current.is_some_and(BehaviorKind::is_combat)
        {
            return false;
        }
        if let Some(points) = escort_path {
            if points.len() < 2 {
                return false;
            }
            let pos = super::npc::world_pos(self.server, &self.obj);
            let scale = super::npc::template(self.server, &self.npc)
                .map_or(1.0, |t| t.scale)
                .max(1.0);
            let start = points[0].position;
            let dist = (pos.x - start.x).hypot(pos.y - start.y);
            // Allow starting when reasonably near the first waypoint (`NpcAiQuestFollow.cs`).
            if dist > scale.max(10.0) {
                return false;
            }
            self.ai.quest_escort_path = Some(QuestEscortPath::new(points));
            self.set_quest_escort_walking(true);
        }
        let saved_idle_position = self.ai.idle_position;
        self.ai.quest_follow = Some(QuestFollowLease {
            owner_character_id,
            quest_id,
            target: target.clone(),
            saved_idle_position,
        });
        self.ai.follow_unit = Some(target);
        self.go_to_follow_unit();
        true
    }

    /// Releases the quest follow lease held by `(owner_character_id, quest_id)` (`#162`/`#325`).
    pub fn stop_quest_follow(
        &mut self,
        owner_character_id: u32,
        quest_id: u32,
        restore_idle: bool,
    ) {
        let Some(lease) = self.ai.quest_follow.as_ref() else {
            return;
        };
        if lease.owner_character_id != owner_character_id || lease.quest_id != quest_id {
            return;
        }
        let lease = self.ai.quest_follow.take().unwrap();
        let owns_target = self
            .ai
            .follow_unit
            .as_ref()
            .is_some_and(|u| u.same(&lease.target));
        if owns_target {
            self.ai.follow_unit = None;
            if restore_idle {
                self.ai.idle_position = lease.saved_idle_position;
            }
        }
        let alive = {
            let n = self.npc.data();
            n.unit.hp > 0 && !n.unit.is_dead()
        };
        if let Some(escort) = self.ai.quest_escort_path.as_mut() {
            if restore_idle && owns_target && alive {
                escort.return_requested = true;
            } else {
                self.clear_quest_escort_path();
            }
        }
        if restore_idle
            && owns_target
            && alive
            && self.ai.quest_escort_path.is_none()
            && self.ai.current == Some(BehaviorKind::FollowUnit)
        {
            self.go_to_idle();
        }
    }

    pub fn go_to_return(&mut self) {
        self.set_current_kind(BehaviorKind::ReturnState);
    }

    /// `NpcAi.EvadeFromUnreachableTarget`: drops combat because the current target cannot be
    /// reached, clears aggro and enters the regular return state (walk/teleport home and
    /// restore).
    pub fn evade_from_unreachable_target(&mut self) {
        let (template_id, obj_id) = {
            let n = self.npc.data();
            (n.unit.template_id, self.npc.obj_id)
        };
        tracing::debug!(
            "Npc {template_id}:{obj_id} evades unreachable target after {} ms without chase progress",
            super::evade::STUCK_WINDOW_MS
        );
        self.ai.combat_evade.reset();
        let has_aggro = !self.npc.data().unit.skill_state.aggro_table.is_empty();
        if has_aggro {
            super::combat::npc_clear_all_aggro(self);
        }
        self.go_to_return();
    }

    pub fn go_to_dead(&mut self) {
        self.set_current_kind(BehaviorKind::Dead);
    }

    pub fn go_to_despawn(&mut self) {
        self.set_current_kind(BehaviorKind::Despawning);
    }

    pub fn go_to_dummy(&mut self) {
        self.set_current_kind(BehaviorKind::Dummy);
    }

    /// `GoToDefaultBehavior()`.
    pub fn go_to_default_behavior(&mut self) {
        if let Some(d) = self.ai.default {
            self.set_current(Some(d));
        }
    }

    /// `EnqueueAiCommands(list, addOnly)`.
    pub fn enqueue_ai_commands(&mut self, commands: &[AiCommands], add_only: bool) {
        self.ai.commands_queue.extend(commands.iter().cloned());
        if add_only {
            return;
        }
        if !self.ai.commands_queue.is_empty() {
            self.go_to_run_command_set();
        }
    }

    /// `LoadAiPathPoints(aiPathFileName, addToQueueOnly)`.
    pub fn load_ai_path_points(&mut self, name: &str, add_to_queue_only: bool) -> bool {
        // Routes shared by several zones are picked by the NPC's position (see `AiPathsManager`).
        let near = super::npc::world_pos(self.server, &self.obj);
        let zone_id = self.npc.data().unit.transform.zone_id;
        let spawn_position = self
            .server
            .systems
            .npcs
            .spawns
            .npc_spawner_of(self.npc.obj_id)
            .map(|s| {
                let p = s.position();
                Vec3::new(p.x, p.y, p.z)
            })
            .unwrap_or_default();
        // C# `NpcAi.TryLoadDesignerPath` lays `editor/npc.xml` routes from the spawner's authored
        // placement anchor, not from the NPC's current or moved home position.
        let anchor = self.designer_path_anchor();
        let manager = &self.server.systems.ai.paths;
        let trim_enabled = super::path_handler::quest_follow_path_enabled();
        let mut path_name = name.to_string();
        let mut loops = true;
        let mut points: Vec<AiPathPoint>;
        if let Some(db_points) = manager.load_database_path_points(name, zone_id) {
            let anchor = manager.resolve_command_path_anchor(name, zone_id, spawn_position);
            let mut pseudo: Vec<AiPathPoint> = Vec::new();
            let mut coordinates: Vec<AiPathPoint> = Vec::new();
            for mut point in db_points.iter().cloned() {
                if point.action == AiPathPointAction::None {
                    if !(anchor.x == 0.0 && anchor.y == 0.0 && anchor.z == 0.0) {
                        point.position.x += anchor.x;
                        point.position.y += anchor.y;
                        point.position.z += anchor.z;
                    }
                    coordinates.push(point);
                } else {
                    pseudo.push(point);
                }
            }
            points = pseudo;
            if trim_enabled {
                points.extend(super::path_handler::trim_look_ahead_for_route(
                    &coordinates,
                    near,
                ));
            } else {
                points.extend(coordinates);
            }
        } else {
            let stem = manager.resolve_stem(name, Some(near));
            if let Some(stem) = &stem {
                path_name = stem.clone();
                let raw = manager.load_ai_path_points(stem);
                points = if trim_enabled {
                    super::path_handler::trim_look_ahead_for_route(raw.as_slice(), near)
                } else {
                    (*raw).clone()
                };
            } else {
                // The C# `TryLoadDesignerPath` is the fallback for every path name, not only
                // `AIPath_*` (zone `editor/npc.xml` also names routes like `AIPath173`).
                let (pts, params) = self.designer_patrol(name, anchor);
                if pts.is_empty() {
                    return false;
                }
                loops = params.loops;
                let mut built = Vec::with_capacity(pts.len() + 2);
                built.push(AiPathPoint {
                    position: Vec3::default(),
                    action: AiPathPointAction::SpeedScale,
                    param: format!("{}", params.speed),
                });
                built.push(AiPathPoint {
                    position: Vec3::default(),
                    action: AiPathPointAction::ActorFlags,
                    param: resolve_authored_path_actor_flags(params.speed).to_string(),
                });
                let coords = if trim_enabled {
                    super::path_handler::trim_look_ahead_for_route(&pts, near)
                } else {
                    pts
                };
                built.extend(coords);
                points = built;
            }
        }
        if points.is_empty() {
            return false;
        }
        let h = &mut self.ai.path_handler;
        h.path_name = path_name;
        if !add_to_queue_only {
            h.ai_path_points = points;
            h.ai_path_looping = loops;
            h.ai_path_points_remaining.clear();
            h.reset_active_path_target();
            h.clear_despawn_requested();
            // `QueueFinitePathPoints`: a finite route is queued up front; a looping route refills
            // the queue on its first tick.
            if !loops {
                h.ai_path_points_remaining
                    .extend(h.ai_path_points.iter().cloned());
            }
            h.mark_authored_path();
            h.ai_path_actor_flags_authored = true;
        } else {
            h.ai_path_points_remaining.extend(points);
            // Dynamic command-set route: no authored actor flags unless the command set
            // overrides them (walks_scene_routes / route_runs_with_flags).
            h.ai_path_actor_flags_authored = false;
        }
        true
    }

    /// C# `NpcAi.TryLoadDesignerPath` + `ZoneDesignerPath.LaidAt`: designer routes are laid out
    /// from the spawner's authored placement anchor, never from the NPC's current/home position
    /// (which stacked-NPC separation can move).
    fn designer_path_anchor(&self) -> Vec3 {
        let Some(spawner) = self
            .server
            .systems
            .npcs
            .spawns
            .npc_spawner_of(self.npc.obj_id)
        else {
            return self.ai.home_position;
        };
        let position = spawner.position();
        let zone_origin = self.server.world.world_of(&self.obj).and_then(|w| {
            w.template
                .xml_world
                .zones
                .get(&position.zone_id)
                .map(|z| (z.origin_x, z.origin_y))
        });
        spawner_designer_anchor(&position, spawner.placement_anchor_local(), zone_origin)
            .unwrap_or(self.ai.home_position)
    }

    /// C# `AiPathsManager.TryLoadDesignerPathPoints` + `ZoneDesignerPath.LaidAt`:
    /// path coordinates are relative to the authored spawn placement, not the NPC's
    /// current position, and every designer point has `Action = None`.
    fn designer_patrol(
        &self,
        name: &str,
        anchor: Vec3,
    ) -> (Vec<AiPathPoint>, super::geodata::DesignerPathParams) {
        let fallback = super::geodata::DesignerPathParams {
            speed: 1.0,
            loops: true,
        };
        let Some(world) = self.server.world.world_of(&self.obj) else {
            return (Vec::new(), fallback);
        };
        let Some(geodata) = self.server.systems.ai.geodata.get(world.template.id) else {
            return (Vec::new(), fallback);
        };
        let params = geodata.designer_path_params(name, anchor);
        let points = geodata
            .designer_path(name, anchor)
            .into_iter()
            .map(|position| AiPathPoint {
                position,
                action: AiPathPointAction::None,
                param: String::new(),
            })
            .collect();
        (points, params)
    }

    /// Queues a path point (`AiPathPointsRemaining.Enqueue`).
    pub fn enqueue_path_point(&mut self, p: AiPathPoint) {
        self.ai.path_handler.ai_path_points_remaining.push_back(p);
    }

    /// `DoFollowDefaultNearestNpc()`.
    pub fn do_follow_default_nearest_npc(&mut self) -> bool {
        let follow = self
            .server
            .systems
            .npcs
            .spawns
            .npc_spawner_of(self.npc.obj_id)
            .map_or(0, |s| s.follow_npc);
        if follow > 0 {
            return self.do_follow_nearest_npc(follow, 100.0);
        }
        false
    }

    /// `DoFollowNearestNpc(followNpc, maxRange)`.
    pub fn do_follow_nearest_npc(&mut self, follow_npc: u32, max_range: f32) -> bool {
        let around = super::npc::around(self.server, &self.obj, max_range, true);
        let mut nearest: Option<WorldObject> = None;
        let mut closest = max_range;
        for n in around {
            let Some(npc) = n.as_npc() else { continue };
            if npc.data().unit.template_id != follow_npc {
                continue;
            }
            let dist = super::npc::distance_to(self.server, &n, &self.obj, false);
            if dist < closest {
                closest = dist;
                nearest = Some(n);
            }
        }
        if let Some(n) = nearest {
            self.ai.follow_unit = Some(n);
            self.go_to_follow_unit();
            return true;
        }
        false
    }

    /// `this.CheckInterval(interval)` of the NPC object at one call site.
    pub fn npc_check_interval(&mut self, site: NpcIntervalSite, interval_ms: i64) -> bool {
        let now = now_ms();
        let next = self.ai.npc_intervals.get(&site).copied().unwrap_or(now);
        if next > now {
            return false;
        }
        self.ai.npc_intervals.insert(site, now + interval_ms);
        true
    }

    /// `NpcAi.Tick(delta)` (`region_activity` = `Owner.Region.HasPlayerActivity()`). The guard
    /// shares [`NpcAi::has_persistent_ai`] with the manager's candidate classification, so an AI
    /// selected for its finite work (or initialization grace) can never be skipped here.
    pub fn tick(&mut self, delta_ms: i64, region_activity: bool) {
        if !(self.ai.has_persistent_ai()
            || region_activity
            || (self.ai.is_kraken && self.obj.is_visible()))
        {
            return;
        }
        if let Some(k) = self.ai.current {
            let _profile = super::profile::step(super::profile::Step::Behavior);
            behaviors::tick(self, k, delta_ms);
        }
        // If aggro table is populated, check if current aggro targets need to be cleared
        let _aggro = super::profile::step(super::profile::Step::AggroCleanup);
        let abusers: Vec<u32> = self
            .npc
            .data()
            .unit
            .skill_state
            .aggro_table
            .keys()
            .copied()
            .collect();
        if abusers.is_empty() {
            if super::npc::is_dead(&self.obj) || self.ai.current == Some(BehaviorKind::Dead) {
                return;
            }
            self.on_no_aggro_target();
            return;
        }
        let mut to_remove = Vec::new();
        for id in abusers {
            // A taunt may come from a unit the NPC cannot attack (3.5 `TryFocusTaunt` does not
            // check `CanAttack`; e.g. the friendly rabbit 7684 taunted by dryads 506 in the
            // 4.0.3.6 elf-start capture chases without attacking). Keep the stamped entry.
            let taunted = self
                .npc
                .data()
                .unit
                .skill_state
                .aggro_table
                .get(&id)
                .is_some_and(|a| a.taunt_time != 0);
            match self.server.world.object(id) {
                Some(abuser) => {
                    if crate::systems::skills::buffs::check_buff_tag(
                        self.server,
                        &abuser,
                        super::npc::tags::NO_FIGHT,
                    ) || crate::systems::skills::buffs::check_buff_tag(
                        self.server,
                        &abuser,
                        super::npc::tags::RETURNING,
                    ) || (!taunted
                        && !super::combat::can_attack(self.server, &self.obj, &abuser))
                    {
                        to_remove.push(Ok(abuser));
                    }
                }
                None => to_remove.push(Err(id)),
            }
        }
        for u in to_remove {
            match u {
                Ok(abuser) => super::combat::clear_aggro_of_unit(self.server, &self.obj, &abuser),
                Err(id) => super::combat::clear_aggro_of_missing(self.server, &self.obj, id),
            }
        }
    }
}

/// Legacy 1.2 test-only heuristic for the Cradle/Howling data assertions; production designer
/// paths follow C# `ZoneDesignerPath` (`Rec._PathType` loop flag) instead.
#[cfg(test)]
pub(crate) const DESIGNER_PATH_OPEN_GAP: f32 = 5.0;

/// World anchor of a designer `editor/npc.xml` route (C# `NpcAi.TryLoadDesignerPath`):
/// client `npc_spawners.g` placements use `zone_origin * 1024 + PlacementAnchorLocal.xy` with
/// the spawner's Z, while spawn-file placements already store world `Position.xy`.
fn spawner_designer_anchor(
    position: &crate::data::world_templates::WorldSpawnPosition,
    placement_anchor_local: Option<Vec3>,
    zone_origin: Option<(i32, i32)>,
) -> Option<Vec3> {
    if let (Some(anchor), Some((ox, oy))) = (placement_anchor_local, zone_origin) {
        return Some(Vec3::new(
            ox as f32 * 1024.0 + anchor.x,
            oy as f32 * 1024.0 + anchor.y,
            position.z,
        ));
    }
    (position.x.is_finite() && position.y.is_finite())
        .then(|| Vec3::new(position.x, position.y, position.z))
}

/// The point cycle a designer patrol loops over. A closed path is its own loop. An open path
/// (ends more than [`DESIGNER_PATH_OPEN_GAP`] apart) is walked out and back along its own
/// points. **Inferred (no 1.2 server evidence):** the looping route handler would otherwise
/// walk straight from the last point to the first, and that line crosses rock for two of the
/// 23 open Cradle routes (`AIPath_264_nopeople_172` and `_210`). Pairs such as `_220` / `_221`
/// run the same corridor in opposite directions, which also reads as out-and-back patrols.
#[cfg(test)]
pub(crate) fn designer_patrol_cycle(mut points: Vec<Vec3>) -> Vec<Vec3> {
    let (Some(first), Some(last)) = (points.first().copied(), points.last().copied()) else {
        return points;
    };
    if points.len() > 2 && (first.x - last.x).hypot(first.y - last.y) > DESIGNER_PATH_OPEN_GAP {
        let back: Vec<Vec3> = points[1..points.len() - 1].iter().rev().copied().collect();
        points.extend(back);
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::npc::Npc;
    use crate::world::Entity;

    fn ai(kind: AiKind) -> NpcAi {
        let npc = Entity::new(0x100, Npc::new(1));
        NpcAi::new(kind, &npc)
    }

    #[test]
    fn characters_build_the_csharp_state_machines() {
        use BehaviorKind as B;
        use TransitionEvent as E;
        let a = ai(AiKind::Roaming);
        assert_eq!(a.default_behavior(), Some(B::Roaming));
        assert_eq!(
            a.transitions_of(B::Roaming),
            vec![(E::OnAggroTargetChanged, B::Attack), (E::OnTalk, B::Talk)]
        );
        assert_eq!(
            a.transitions_of(B::Attack),
            vec![(E::OnNoAggroTarget, B::ReturnState)]
        );
        assert!(a.has_behavior(B::Idle));
        let h = ai(AiKind::HoldPosition);
        assert_eq!(h.default_behavior(), Some(B::HoldPosition));
        assert_eq!(
            h.transitions_of(B::HoldPosition),
            vec![
                (E::OnAggroTargetChanged, B::Attack),
                (E::ReturnToIdlePos, B::ReturnState),
                (E::OnTalk, B::Talk)
            ]
        );
        let d = ai(AiKind::Default);
        assert_eq!(d.default_behavior(), Some(B::DoNothing));
        assert_eq!(
            d.transitions_of(B::DoNothing),
            vec![(E::OnAggroTargetChanged, B::Attack), (E::OnTalk, B::Talk)]
        );
        let f = ai(AiKind::Flytrap);
        assert!(f.has_behavior(B::FlytrapAlert) && f.has_behavior(B::FlytrapAttack));
        assert!(!f.has_behavior(B::Alert) && !f.has_behavior(B::FollowPath));
        assert!(f.transitions_of(B::FlytrapAttack).is_empty());
        let m = ai(AiKind::AlmightyNpc);
        assert_eq!(m.default_behavior(), Some(B::Idle));
        assert!(m.has_behavior(B::AlmightyAttack) && !m.has_behavior(B::Attack));
        let w = ai(AiKind::WildBoarRoaming);
        assert_eq!(
            w.transitions_of(B::WildBoarAttack),
            vec![(E::OnNoAggroTarget, B::ReturnState)]
        );
        let du = ai(AiKind::Dummy);
        assert_eq!(
            du.behavior_kinds(),
            vec![B::Dead, B::Despawning, B::Dummy, B::Spawning]
        );
    }

    #[test]
    fn get_ai_by_type() {
        assert_eq!(
            AiKind::by_type(AiParamType::from_u32(15)),
            Some(AiKind::HoldPosition)
        );
        assert_eq!(AiKind::by_type(AiParamType::from_u32(11)), None);
        assert_eq!(AiKind::by_type(AiParamType::from_u32(12)), None);
        assert_eq!(AiKind::by_type(AiParamType::from_u32(14)), None);
        assert_eq!(
            AiKind::by_type(AiParamType::from_u32(27)),
            Some(AiKind::AlmightyNpc)
        );
    }

    /// The finite ongoing work widens `HasPersistentAi()`: spawn initialization, return, an
    /// in-progress command and combat with live aggro keep the AI awake; the settled states and
    /// combat without opponents sleep, so the manager selection and the tick guard agree.
    #[test]
    fn persistent_ai_includes_finite_ongoing_work() {
        use super::BehaviorKind as B;

        let npc = Entity::new(0x100, Npc::new(1));
        let mut a = NpcAi::new(AiKind::Default, &npc);
        assert!(!a.has_persistent_ai(), "no work at all");

        for settled in [B::Idle, B::Roaming, B::DoNothing, B::Alert, B::Dead] {
            a.current = Some(settled);
            assert!(!a.has_persistent_ai(), "{settled:?} must stay dormant");
        }
        for step in [B::Spawning, B::RunCommandSet, B::ReturnState] {
            a.current = Some(step);
            assert!(a.has_persistent_ai(), "{step:?} must keep ticking");
        }

        a.current = Some(B::DoNothing);
        a.current_command = Some(AiCommands::new(
            0,
            0,
            crate::systems::ai::params::AiCommandCategory::Timeout,
            100,
            "",
        ));
        assert!(a.has_persistent_ai(), "an in-progress command");
        a.current_command = None;

        a.current = Some(B::Attack);
        assert!(!a.has_persistent_ai(), "combat without opponents sleeps");
        npc.data().unit.skill_state.aggro_table.insert(
            0x200,
            crate::systems::skills::state::Aggro {
                damage_aggro: 10,
                ..Default::default()
            },
        );
        assert!(
            a.has_persistent_ai(),
            "live aggro keeps the cleanup running"
        );
        a.current = Some(B::FlytrapAttack);
        assert!(a.has_persistent_ai(), "the trap clears its stale aggro too");
        npc.data().unit.skill_state.aggro_table.clear();
        let flytrap = Entity::new(0x101, Npc::new(1));
        let mut trap = NpcAi::new(AiKind::Flytrap, &flytrap);
        trap.current = Some(B::HoldPosition);
        assert!(
            trap.has_persistent_ai(),
            "an idle Flytrap tower keeps pulsing its aggro skill"
        );
        let mut holder = NpcAi::new(AiKind::HoldPosition, &flytrap);
        holder.current = Some(B::HoldPosition);
        assert!(!holder.has_persistent_ai());
        assert!(
            !a.has_persistent_ai(),
            "opponent-less combat is dormant again"
        );
    }

    /// A closed designer path is its own loop; an open one is walked out and back along its
    /// points, so the return never cuts the straight line from its last point to its first.
    #[test]
    fn designer_patrol_cycle_walks_an_open_route_back_along_its_points() {
        let p = |x: f32, y: f32| Vec3::new(x, y, 0.0);
        let closed = vec![p(0.0, 0.0), p(10.0, 0.0), p(10.0, 10.0), p(1.0, 1.0)];
        assert_eq!(designer_patrol_cycle(closed.clone()), closed);
        let open = vec![p(0.0, 0.0), p(10.0, 0.0), p(20.0, 5.0), p(30.0, 0.0)];
        assert_eq!(
            designer_patrol_cycle(open),
            vec![
                p(0.0, 0.0),
                p(10.0, 0.0),
                p(20.0, 5.0),
                p(30.0, 0.0),
                p(20.0, 5.0),
                p(10.0, 0.0),
            ]
        );
        let short = vec![p(0.0, 0.0), p(30.0, 0.0)];
        assert_eq!(designer_patrol_cycle(short.clone()), short);
    }

    /// C# `NpcAi.TryLoadDesignerPath` anchors `editor/npc.xml` routes to the authored client
    /// placement (`zone_origin * 1024 + PlacementAnchorLocal.xy`, spawner Z), never to the
    /// NPC's live home position (which stacked-NPC separation moves).
    #[test]
    fn spawner_designer_anchor_uses_authored_placement_frame() {
        use crate::data::world_templates::WorldSpawnPosition;

        let pos = WorldSpawnPosition {
            x: 15352.15,
            y: 13826.575,
            z: 173.029,
            zone_id: 178,
            ..Default::default()
        };
        let local = Vec3::new(1016.15, 514.575, 173.029);
        assert_eq!(
            spawner_designer_anchor(&pos, Some(local), Some((14, 13))),
            Some(Vec3::new(14336.0 + 1016.15, 13312.0 + 514.575, 173.029))
        );
        // JSON / non-client spawners have no placement anchor: their world Position is used.
        // A missing zone origin must not add a zone-local anchor directly to world coordinates.
        assert_eq!(
            spawner_designer_anchor(&pos, None, Some((14, 13))),
            Some(Vec3::new(pos.x, pos.y, pos.z))
        );
        assert_eq!(
            spawner_designer_anchor(&pos, Some(local), None),
            Some(Vec3::new(pos.x, pos.y, pos.z))
        );
    }

    /// Moving an NPC's home (stacked-NPC separation) must not shift its designer route.
    #[tokio::test]
    async fn designer_path_stays_anchored_to_spawner_after_home_moved() {
        use std::collections::HashMap;
        use std::sync::Arc;

        use crate::data::world_templates::{WorldSpawnPosition, WorldTemplate};
        use crate::systems::ai::geodata::bai::UsedAreaNames;
        use crate::systems::ai::geodata::manager::tests::MemFiles;
        use crate::systems::ai::geodata::manager::AiGeoData;
        use crate::systems::ai::hooks;
        use crate::systems::ai::manager::run_now;
        use crate::systems::npcs::npc::spawner::{NpcSpawner, NpcSpawnerInit, NpcSpawnerShared};
        use crate::test_support::test_server_with_world;

        let mut template = WorldTemplate::synthetic(0, "main_world", 2, 2, 178);
        let zone = template.xml_world.zones.get_mut(&178).expect("zone 178");
        zone.origin_x = 14;
        zone.origin_y = 13;
        let server = Arc::new(test_server_with_world(
            crate::data::GameData::empty(),
            template,
        ));
        server.set_self();
        let mut files = HashMap::new();
        files.insert(
            "game/worlds/main_world/level_design/zone/178/editor/npc.xml".to_string(),
            br#"<ZoneNPCData><aiPathList>
                <aiPath Type="AIPath" Name="AIPath_178_maid_test" Pos="2,3,0"
                    Rec._Speed="0.4" Rec._PathType="1">
                    <Points><Point Pos="0,0,0"/><Point Pos="5,0,0"/></Points>
                </aiPath>
                </aiPathList></ZoneNPCData>"#
                .to_vec(),
        );
        server.systems.ai.geodata.install(Arc::new(AiGeoData::new(
            &server.world.world(0).expect("world").template,
            false,
            Arc::new(MemFiles(files)),
            Arc::new(UsedAreaNames::default()),
            None,
        )));
        hooks::install(&server);

        let obj_id = 0x701;
        let mut npc = Npc::new(12732);
        npc.unit.transform.set_xyz(15373.4, 13837.3, 163.3);
        npc.unit.transform.zone_id = 178;
        let npc = Entity::new(obj_id, npc);
        server
            .world
            .world(0)
            .expect("world")
            .spawn(&npc, &server.view_ctx());
        server.systems.ai.ais.add_ai(&npc, AiKind::HoldPosition);
        hooks::spawn_positioned(&server, &npc);

        let spawner = NpcSpawner::new(
            NpcSpawnerInit {
                id: 1,
                spawner_id: 14139,
                unit_id: 12732,
                follow_path: String::new(),
                follow_npc: 0,
                respawn_time: 15,
                despawn_time: 20,
                special_link: String::new(),
                count: 1,
                npc_spawner_ids: vec![14139],
                parent_world: Some(0),
                template: None,
                spawnable_npcs: Vec::new(),
            },
            NpcSpawnerShared::new(WorldSpawnPosition {
                x: 15352.15,
                y: 13826.575,
                z: 173.029,
                zone_id: 178,
                ..Default::default()
            }),
        );
        spawner
            .shared()
            .set_placement_anchor_local(Vec3::new(1016.15, 514.575, 173.029));
        server
            .systems
            .npcs
            .spawns
            .set_npc_spawner(obj_id, Arc::new(spawner));

        assert_eq!(
            run_now(&server, obj_id, |c| {
                c.load_ai_path_points("AIPath_178_maid_test", false)
            }),
            Some(true)
        );
        let base = super::super::npc::base_move_speed(&server, &npc, false);
        let (points, speed, looping) = server
            .systems
            .ai
            .ais
            .inspect(obj_id, |c| {
                (
                    c.path_handler.ai_path_points.clone(),
                    c.path_handler.ai_path_speed,
                    c.path_handler.ai_path_looping,
                )
            })
            .expect("AI state");
        assert_eq!(points.len(), 4);
        assert_eq!(points[0].action, AiPathPointAction::SpeedScale);
        assert_eq!(points[0].param, "0.4");
        assert_eq!(points[1].action, AiPathPointAction::ActorFlags);
        assert_eq!(points[1].param, "5");
        assert!((points[2].position.x - (14336.0 + 1016.15 + 2.0)).abs() < 0.01);
        assert!((points[2].position.y - (13312.0 + 514.575 + 3.0)).abs() < 0.01);
        // `PathFollowRules.TrimLookAhead` takes Z from the walker (163.3), while XY stays at
        // the authored placement anchor (not the moved home XY 15373.4 / 13837.3).
        assert!((points[2].position.z - 163.3).abs() < 0.01);
        assert!((points[3].position.x - (points[2].position.x + 5.0)).abs() < 0.01);
        // The `SpeedScale` pseudo-point resolves to the stance speed when the path starts.
        let resolved_speed = run_now(&server, obj_id, |c| {
            let pos = super::super::npc::world_pos(c.server, &c.obj);
            let _ = c.ai.path_handler.run_current_path(pos, 1.0, false);
            c.ai.path_handler.ai_path_speed
        })
        .expect("AI state");
        assert!(
            (resolved_speed - base * 0.4).abs() < 0.01,
            "SpeedScale=0.4 must resolve base walk speed {base}: got {resolved_speed} (initial {speed})"
        );
        assert!(!looping, "Rec._PathType=1 is non-looping");
    }
}
