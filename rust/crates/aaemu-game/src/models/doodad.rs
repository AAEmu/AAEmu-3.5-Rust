//! `Models/Game/DoodadObj/Doodad`: identity, the persistent / owner fields and the `Write`
//! wire format used by `SCDoodadCreatedPacket` / `SCDoodadsCreatedPacket`. Funcs, phases,
//! timers, `Use`, persistence and spawners belong to the doodad subsystem (`systems::npcs`),
//! which keeps the cached values below up to date (`current_func_types`, `final_phase_end_ms`).

use std::sync::{Arc, Weak};

use aaemu_commons::PacketStream;

use crate::models::buff::Buffs;
use crate::models::item::UnixTime;
use crate::models::transform::{PositionAndRotation, Transform};
use crate::models::unit::{BaseUnitData, GameObjectData};
use crate::world::{Player, PlayerRef};

/// `DoodadOwnerType`.
pub mod doodad_owner_type {
    pub const SLAVE: u8 = 2;
    pub const HOUSING: u8 = 3;
    pub const CHARACTER: u8 = 254;
    pub const SYSTEM: u8 = 255;
}

/// Func types gated on `LootManager` (`hasLootItem` / `SCLootableStatePacket`).
///
/// In r208022 `x2game.dll`, `DoodadInteractionTypeGate` (`0x3c2c40`) checks `Loot_DoodadInReach`
/// (`0x509f20`) only for tag `6` (`DoodadFuncLootItem`) and tag `0x35` (`DoodadFuncLootPack`),
/// and `FUN_393b7eb0` (`0x3c7eb0`) reads `*(doodad + 0x208)` (`hasLootItem`) only in case `6`.
/// `DoodadFuncRecoverItem` (tag `0x2a`: ship pack racks, fishing boat cranes/tanks, dropped trade
/// packs, housing furniture) and `DoodadFuncCutdowning` (tag `0x11`: falling trees) never use
/// `LootManager`; marking them lootable makes `Loot_OnLootable` (`0x50a110`) ->
/// `MakeHighlightFx` (`0x3b17a0`) spawn detached static-world `fx_groups 376` (`e0029_doodad`)
/// blue orbs (which stay floating over the water when a boat sails away) and hijacks `F` into
/// `CSLootOpenBag` instead of `CSStartSkill`.
const FUNC_DRIVEN_LOOT_FUNC_TYPES: [&str; 2] = ["DoodadFuncLootItem", "DoodadFuncLootPack"];

/// `Doodad.IsFuncDrivenLootFunc(funcType)`.
pub fn is_func_driven_loot_func(func_type: &str) -> bool {
    FUNC_DRIVEN_LOOT_FUNC_TYPES.contains(&func_type)
}

/// `Doodad` (a `BaseUnit`, not a `Unit`).
#[derive(Debug, Clone, PartialEq)]
pub struct Doodad {
    // --- GameObject / BaseUnit ---
    pub transform: Transform,
    pub template_id: u32,
    pub name: String,
    pub faction_id: u32,
    /// `Scale` (`_scale`).
    pub scale: f32,
    pub buffs: Buffs,
    // --- Doodad ---
    /// `DbId` (doodads table id; 0 = not persistent).
    pub db_id: u32,
    pub is_persistent: bool,
    /// `FuncGroupId` (current phase).
    pub func_group_id: u32,
    /// `FuncType` of each entry of `CurrentFuncs` (what `Write`'s `hasLootItem` needs).
    pub current_func_types: Vec<String>,
    pub item_id: u64,
    pub ucc_id: u64,
    pub item_template_id: u32,
    /// `GrowthTime` (unix ms, 0 = MinValue).
    pub growth_time_ms: i64,
    /// `PlantTime` (unix seconds as `Helpers.UnixTime`).
    pub plant_time: UnixTime,
    /// `PhaseTime` (unix ms).
    pub phase_time_ms: i64,
    /// End of the current phase's `DoodadFuncFinal { After > 0 }` (`PhaseTime + After`), when
    /// the phase has one; computed by the doodad subsystem from the phase funcs.
    pub final_phase_end_ms: Option<i64>,
    /// `OwnerId` (character id, DB relative).
    pub owner_id: u32,
    pub owner_obj_id: u32,
    /// `SourceSkillId`: the skill that summoned this doodad (`SummonDoodad` /
    /// `SpawnDoodad`). A clout phase of a skill-summoned doodad can resolve its origin unit from
    /// `owner_obj_id` when the phase runs with the doodad as caster.
    pub source_skill_id: u32,
    pub parent_obj_id: u32,
    /// Not persisted. The doodad is a server-side child of a house but not furniture (crop,
    /// dropped backpack): the 1.2 client adds every doodad sent with the house as parent to the
    /// house's decoration map, so `write` sends it unparented with world coordinates.
    pub client_unparented: bool,
    /// `DoodadOwnerType` ([`doodad_owner_type`]).
    pub owner_type: u8,
    /// `AttachPointKind`.
    pub attach_point: u8,
    /// `OwnerDbId` (e.g. the house id).
    pub owner_db_id: u32,
    pub type2: u32,
    pub data: i32,
    /// `FarmGroupKind`.
    pub farm_type: u8,
    pub quest_glow: u32,
    pub puzzle_group: i32,
    /// `Spawner?.Id` (0 = none).
    pub spawner_id: u32,
    /// Level-design logic family id of this placement (the `Family_Id` of the 10.x client level
    /// editor's `doodad.xml`, `ArcheAge Returns` r575; not in r208022 / r223748; e.g.
    /// Sharpwind's 50001-50008; 0 = none). `DoodadFuncPulse` / `DoodadFuncLogic` address other
    /// doodads by it (see `systems::npcs::doodad::logic`).
    pub family_id: u32,
    /// `(world id, spawn key)` of a world-spawned doodad whose growth state is persisted in
    /// `doodad_spawn_states` (`systems::npcs::doodad::natural`); `None` = not tracked.
    pub natural_key: Option<(u32, String)>,
    // ---- phase 3 / npcs (doodad behaviour) ----
    /// The phase-machine members (`ToNextPhase`, `OverridePhase`, `PhaseRatio`, `FuncTask`, ...).
    pub phase: DoodadPhaseState,
    /// The `DoodadCoffer` members (`Some` = the C# object is a `DoodadCoffer`).
    pub coffer: Option<DoodadCofferState>,
    /// `Seat` (`new VehicleSeat(this)`).
    pub seat: VehicleSeat,
}

/// The members of `DoodadCoffer` (a `Doodad` subclass created for `DoodadCofferTemplate`s).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DoodadCofferState {
    /// `Capacity`.
    pub capacity: i32,
    /// `ItemContainer?.ContainerId` (0 = no container, `GetItemContainerId`).
    pub container_id: u64,
    /// `OpenedBy` identifies the live player session that currently has the coffer open.
    pub opened_by: Option<CofferOpener>,
}

impl DoodadCofferState {
    pub fn is_opened_by(&self, player: &PlayerRef) -> bool {
        self.opened_by
            .as_ref()
            .is_some_and(|opener| std::ptr::eq(opener.0.as_ptr(), Arc::as_ptr(player)))
    }
}

/// Weak handle to the specific live player session holding a coffer open, preventing stale-session
/// hijack across reconnects and guaranteeing release when the session drops or changes instance.
#[derive(Debug, Clone)]
pub struct CofferOpener(Weak<Player>);

impl CofferOpener {
    pub fn new(player: &PlayerRef) -> Self {
        Self(Arc::downgrade(player))
    }

    pub fn player(&self) -> Option<PlayerRef> {
        self.0.upgrade()
    }
}

impl PartialEq for CofferOpener {
    fn eq(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for CofferOpener {}

/// `BondDoodad` (`Character.Bonding`): the doodad (obj id) a character sits / lies on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BondDoodad {
    /// `_owner.ObjId` (0 = `SetOwner(null)`).
    pub owner_obj_id: u32,
    /// `_attachPoint` (`(byte)AttachPointKind`).
    pub attach_point: u8,
    /// `_kind` (`(byte)BondKind`).
    pub kind: u8,
    pub space: i32,
    pub spot: i32,
}

impl BondDoodad {
    /// `BondDoodad.Write` — the 3.5 client reader `sub_3C8A3210` expects
    /// `attachPoint: u8, owner: bc, space: i32, spot: i32, kind: u32`.
    pub fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.attach_point)
            .write_bc(self.owner_obj_id)
            .write_i32(self.space)
            .write_i32(self.spot)
            .write_u32(u32::from(self.kind));
    }
}

/// `VehicleSeat` of a doodad (chairs, benches, beds): `_seats` (seat obj id -> character id per
/// spot, 0 = free). The transform side effects of `AddSeat` / `UnLoadPassenger` are applied by
/// the caller (`systems::npcs::doodad::funcs`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VehicleSeat {
    pub seats: std::collections::HashMap<u32, Vec<u32>>,
}

impl VehicleSeat {
    /// `GetFreeSeat(seatObjId)`.
    fn free_seat(&self, seat_obj_id: u32) -> i32 {
        let Some(value) = self.seats.get(&seat_obj_id) else {
            return -1;
        };
        value.iter().position(|&c| c == 0).map_or(-1, |i| i as i32)
    }

    /// `LoadPassenger(character, seatObjId, space)`: the spot taken by `character_id` (`-1` when
    /// no place is free).
    pub fn load_passenger(&mut self, character_id: u32, seat_obj_id: u32, space: i32) -> i32 {
        self.seats
            .entry(seat_obj_id)
            .or_insert_with(|| vec![0; space.max(0) as usize]);
        let mut spot = self.free_seat(seat_obj_id);
        if spot == -1 {
            return spot;
        }
        if spot < space {
            // AddSeat
            if let Some(s) = self.seats.get_mut(&seat_obj_id) {
                s[spot as usize] = character_id;
            }
        } else {
            spot = -1;
        }
        spot
    }

    /// `UnLoadPassenger(character, seatObjId)`: frees every spot of `character_id`; returns the
    /// number of spots freed. Panics like the C# indexer (`KeyNotFoundException`) are avoided:
    /// an unknown seat frees nothing.
    pub fn unload_passenger(&mut self, character_id: u32, seat_obj_id: u32) -> usize {
        let Some(s) = self.seats.get_mut(&seat_obj_id) else {
            return 0;
        };
        let mut n = 0;
        for c in s.iter_mut().filter(|c| **c == character_id) {
            *c = 0;
            n += 1;
        }
        n
    }
}

impl Doodad {
    /// `new Doodad()` for `template_id` (`DoodadManager.Create` fills the rest).
    pub fn new(template_id: u32) -> Self {
        Self {
            transform: Transform::default(),
            template_id,
            name: String::new(),
            faction_id: 0,
            scale: 1.0,
            buffs: Buffs::default(),
            db_id: 0,
            is_persistent: false,
            func_group_id: 0,
            current_func_types: Vec::new(),
            item_id: 0,
            ucc_id: 0,
            item_template_id: 0,
            growth_time_ms: 0,
            plant_time: 0,
            phase_time_ms: 0,
            final_phase_end_ms: None,
            owner_id: 0,
            owner_obj_id: 0,
            source_skill_id: 0,
            parent_obj_id: 0,
            client_unparented: false,
            owner_type: doodad_owner_type::SYSTEM,
            attach_point: crate::models::unit::attach_point::SYSTEM,
            owner_db_id: 0,
            type2: 0,
            data: 0,
            farm_type: 0,
            quest_glow: 0,
            puzzle_group: -1,
            spawner_id: 0,
            family_id: 0,
            natural_key: None,
            phase: DoodadPhaseState::default(),
            coffer: None,
            seat: VehicleSeat::default(),
        }
    }

    /// `TimeLeft` (ms).
    pub fn time_left(&self, now_ms: i64) -> u32 {
        if let Some(end) = self.final_phase_end_ms {
            let left = (end - now_ms) as f64;
            return left.max(1.0).round_ties_even() as u32;
        }
        if self.growth_time_ms > now_ms {
            return (self.growth_time_ms - now_ms) as u32;
        }
        0
    }

    /// r208022 RVA 0x3b4810 uses a nonzero wire delay for scale animation. Inferred from
    /// compact group 9439, which authors both a growth and a separate timer: send the
    /// growth deadline when scale changes. One millisecond bypasses the client's fallback
    /// to the full descriptor delay after the animation deadline has elapsed.
    pub(crate) fn phase_wire_time_left(&self, now_ms: i64) -> u32 {
        self.phase.growth_scale_end_ms.map_or_else(
            || self.time_left(now_ms),
            |end| end.saturating_sub(now_ms).clamp(1, i64::from(u32::MAX)) as u32,
        )
    }

    /// `hasLootItem` of `Write`: the phase is driven exclusively by loot funcs
    /// (`DoodadFuncLootItem` / `DoodadFuncLootPack`).
    pub fn has_loot_item(&self) -> bool {
        !self.current_func_types.is_empty()
            && self
                .current_func_types
                .iter()
                .all(|f| is_func_driven_loot_func(f))
    }

    /// `Doodad.Write(stream)` (3.5 C# `AAEmu.Game/Models/Game/DoodadObj/Doodad.cs`):
    /// object id, PISC-compressed `(TemplateId, FuncGroupId, ItemTemplateId, QuestGlow)`, flag,
    /// owner/parent, attach point, position, rotation, scale, owner, UCC/item, time left,
    /// plant time, family, puzzle group, owner type/db id, data, freshness time and the
    /// crafter-type tail. `world` is `Transform.World` (equal to the local transform for a
    /// doodad without a parent; see `WorldInstance::world_pos_rot`).
    pub fn write(
        &self,
        obj_id: u32,
        world: &PositionAndRotation,
        now_ms: i64,
        s: &mut PacketStream,
    ) {
        // Deviation from C#: see `client_unparented`.
        let parent_obj_id = if self.client_unparented {
            0
        } else {
            self.parent_obj_id
        };
        s.write_bc(obj_id);
        s.write_pisc(&[
            i64::from(self.template_id),
            i64::from(self.func_group_id),
            i64::from(self.item_template_id),
            i64::from(self.quest_glow),
        ]);
        // `Flag` is never set by the 3.5 server (byte 0).
        s.write_u8(0)
            .write_bc(self.owner_obj_id)
            .write_bc(parent_obj_id)
            .write_u8(self.attach_point);
        // Note: AttachPointKind.System (255) is "> 0" too, as in the C# (`AttachPoint > 0`).
        let p = if self.attach_point > 0 || parent_obj_id > 0 {
            self.transform.local()
        } else {
            *world
        };
        let (roll, pitch, yaw) = p.doodad_rotation_shorts();
        s.write_position(p.x, p.y, p.z)
            .write_i16(roll)
            .write_i16(pitch)
            .write_i16(yaw)
            .write_f32(self.scale)
            .write_u32(self.owner_id)
            .write_u64(self.ucc_id)
            .write_u32(self.item_template_id)
            .write_u32(self.phase_wire_time_left(now_ms))
            .write_i64(self.plant_time)
            .write_i32(0) // family (the 3.5 wire always sends 0)
            .write_i32(self.puzzle_group)
            .write_u8(self.owner_type)
            .write_u32(self.owner_db_id)
            .write_i32(self.data)
            // FreshnessTime is never assigned in the 3.5 server (DateTime.MinValue -> 0).
            .write_i64(0)
            // Crafter type: only the trade-pack storage chest tag sends OwnerId; the port's
            // item tag table is not loaded, so the zero every other doodad sends is written.
            .write_u32(0);
    }
}

impl GameObjectData for Doodad {
    fn transform(&self) -> &Transform {
        &self.transform
    }
    fn transform_mut(&mut self) -> &mut Transform {
        &mut self.transform
    }
}

impl BaseUnitData for Doodad {
    fn name(&self) -> &str {
        &self.name
    }
    fn template_id(&self) -> u32 {
        self.template_id
    }
    fn faction_id(&self) -> u32 {
        self.faction_id
    }
    fn scale(&self) -> f32 {
        self.scale
    }
    fn buffs(&self) -> &Buffs {
        &self.buffs
    }
    fn buffs_mut(&mut self) -> &mut Buffs {
        &mut self.buffs
    }
}

/// The `Doodad` members the phase machine (`Use` / `DoFunc` / `DoPhaseFuncs`) and the func
/// timers work with (`systems::npcs::doodad`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DoodadPhaseState {
    /// Active phase operation (nested calls on the same thread are allowed).
    pub operation_thread: Option<std::thread::ThreadId>,
    pub operation_depth: usize,
    /// Completed interactions toward the current phase's authored act_count thresholds.
    pub interaction_counts: std::collections::HashMap<u32, u32>,
    pub logic_links: std::collections::HashMap<u32, usize>,
    /// `DoodadFuncLogic` inputs: by the source doodad's family id when the target has
    /// `DoodadFuncLogicFamilySubscriber` rows (the authored network), else by source handle.
    pub logic_inputs: std::collections::HashMap<usize, bool>,
    /// The last `DoodadFuncLogic` result actually emitted; links and `subscribe` replay it.
    pub logic_output: Option<bool>,
    /// A `DoodadFuncLogic` result still waiting for its authored delay (not yet emitted).
    /// `pending_output_generation` ties it to the scheduled task, so a replaced result's task
    /// cannot emit.
    pub pending_output: Option<bool>,
    pub pending_output_generation: u64,
    /// The flag this doodad's own `DoodadFuncPulse` sent during the current phase entry (`None` =
    /// nothing sent): a `DoodadFuncPulseTrigger` of the same group fires only on a pulse of its
    /// own flag. Reset at the start of every phase entry (`phase::do_phase_funcs`); no shipped
    /// group has two `DoodadFuncPulse` rows. Replaces the C# `PulseTriggered`, which lived on the
    /// shared func list (one doodad's trigger suppressed every instance of the template).
    pub pulsed: Option<bool>,
    /// `ToNextPhase`.
    pub to_next_phase: bool,
    /// A `DoodadFuncLootItem` row missed its percent roll during the current `Use` pass.
    pub loot_missed: bool,
    /// A rolled reward that has not fit in a player's bag yet. It belongs to this phase.
    pub(crate) pending_loot: Option<PendingDoodadLoot>,
    /// `pending_loot` was held while the doodad was opened as a loot bag (`CSLootOpenBag`), so
    /// its claim ends with that open's `DoodadDeleteTask`. A reward held by a gathering skill
    /// or a timer finishes that interaction instead (`manager::loot_open_bag_doodad`).
    pub(crate) pending_loot_from_bag: bool,
    /// Last `has_loot_item()` state known to clients (`None` until first phase change or
    /// broadcast, initialized from the pre-transition state so `SCDoodadSpawned` matches).
    /// Used to send `SCLootableStatePacket` whenever a phase transition changes doodad
    /// lootability (`SCDoodadPhaseChangedPacket` carries no `hasLootItem` flag).
    pub(crate) client_has_loot: Option<bool>,
    /// `OverridePhase`.
    pub override_phase: i32,
    /// `PhaseRatio` (0..10000, rolled once per phase entry when the phase has ratio funcs).
    pub phase_ratio: i32,
    /// `CumulativePhaseRatio` (running upper bound of checked `RatioChange` / `RatioRespawn` rows
    /// within the current phase entry; reset to 0 on each phase entry).
    pub cumulative_phase_ratio: i32,
    /// `OverridePhaseTime` (unix ms, 0 = MinValue).
    pub override_phase_time_ms: i64,
    /// `ListGroupId` (recursion guard of `DoPhaseFuncs`).
    pub list_group_id: Vec<u32>,
    /// `CurrentToDTriggers` (tod hours, next phase) in insertion order.
    pub tod_triggers: Vec<(f32, i32)>,
    /// `FuncTask`: generation of the pending func timer (0 = none). A timer task only fires
    /// when the generation it was created with is still current (`FuncTask.Cancel` bumps it).
    pub func_task: u64,
    /// Puzzle outcomes have their own delay, including phases with an independently timed clout.
    pub(crate) puzzle_task: u64,
    /// `Doodad._crimeReportClaimed`: a report claimed this evidence doodad (3.5). Cleared only
    /// when the report fails; a successful report advances the phase and leaves it claimed.
    pub crime_report_claimed: bool,
    /// `_deleted`.
    pub deleted: bool,
    /// `Despawn` (unix ms, 0 = MinValue) / `Respawn` (GameObject members).
    pub despawn_ms: i64,
    pub respawn_ms: i64,
    /// `DoodadFuncFinal.After` of the first `Final { After > 0 }` phase func of the current
    /// phase (`TimeLeft` cache: `final_phase_end_ms = PhaseTime + After`).
    pub final_after_ms: Option<i32>,
    /// End of the authored scale animation for the active group.
    pub growth_scale_end_ms: Option<i64>,
    /// Set on a `DoodadFuncRatioRespawn` replacement until its entry phase has run: its
    /// `DoodadFuncTod` funcs must not take the `curTime >= Tod` catch-up (see
    /// `phase_funcs::use_phase_func`).
    pub suppress_tod_catch_up: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PendingDoodadLoot {
    Item {
        func_id: u32,
        count: i32,
    },
    Puzzle {
        character_id: u32,
        loot_pack_id: u32,
        next_phase: i32,
        roll: Vec<crate::systems::economy::loot::GeneratedLoot>,
    },
    Pack {
        func_id: u32,
        /// Quest drops and actability rolls are specific to the opener.
        rolls: std::collections::HashMap<u32, Vec<crate::systems::economy::loot::GeneratedLoot>>,
    },
}

impl PendingDoodadLoot {
    pub(crate) fn matches(&self, func_type: &str, id: u32) -> bool {
        match self {
            Self::Item { func_id, .. } => func_type == "DoodadFuncLootItem" && *func_id == id,
            Self::Pack { func_id, .. } => func_type == "DoodadFuncLootPack" && *func_id == id,
            Self::Puzzle { .. } => false,
        }
    }
}

impl Doodad {
    /// Recomputes `final_phase_end_ms` from `PhaseTime` and the cached `Final.After` (call
    /// after changing `phase_time_ms` or the phase).
    pub fn update_final_phase_end(&mut self) {
        self.final_phase_end_ms = self
            .phase
            .final_after_ms
            .map(|after| self.phase_time_ms + i64::from(after));
    }
}

#[cfg(test)]
mod creation_tests {
    use super::*;

    #[test]
    fn doodad_creation_rotation_matches_client_bytes() {
        let mut d = Doodad::new(1);
        d.attach_point = 0;
        for ((roll, pitch, yaw), expected) in [
            ((0.0_f32, 0.0_f32, 0.0_f32), [0_i16, 0, 0]),
            ((0.0, 0.0, 180.0), [0, 0, -32767]),
            ((0.0, 0.0, -180.0), [0, 0, 32767]),
            ((0.0, 0.0, 202.5), [0, 0, -32137]),
            ((0.0, 0.0, 233.4), [0, 0, -29273]),
            ((30.0, -20.0, 60.0), [9981, -584, 16860]),
        ] {
            let pos = PositionAndRotation::new(
                0.0,
                0.0,
                0.0,
                roll.to_radians(),
                pitch.to_radians(),
                yaw.to_radians(),
            );
            let mut packet = PacketStream::new();
            d.write(1, &pos, 0, &mut packet);
            let expected: Vec<_> = expected.into_iter().flat_map(i16::to_le_bytes).collect();
            // 3.5 Doodad.Write: bc objId (3) + PISC[1,0,0,0] (5) + flag (1) + owner bc (3)
            // + parent bc (3) + attach (1) + position (9) = 25.
            assert_eq!(
                &packet.into_bytes()[25..31],
                expected,
                "{roll}, {pitch}, {yaw}"
            );
        }
    }

    #[test]
    fn has_loot_item_matches_r208022_loot_manager_gate() {
        let has_loot = |funcs: &[&str]| {
            let mut d = Doodad::new(3446);
            d.current_func_types = funcs.iter().map(|s| (*s).to_string()).collect();
            d.has_loot_item()
        };

        assert!(has_loot(&["DoodadFuncLootItem"]));
        assert!(has_loot(&["DoodadFuncLootPack"]));
        assert!(has_loot(&["DoodadFuncLootItem", "DoodadFuncLootPack"]));
        // Merchant ship pack racks (3446 -> 8265), fishing boat cranes/tanks (6560/6655),
        // dropped trade packs (5200..), housing furniture, and falling trees must not carry
        // `hasLootItem` (would spawn detached static-world `fx_groups 376` blue orbs).
        assert!(!has_loot(&["DoodadFuncRecoverItem"]));
        assert!(!has_loot(&["DoodadFuncCutdowning"]));
        assert!(!has_loot(&["DoodadFuncConsumeChanger"]));
        assert!(!has_loot(&["DoodadFuncLootItem", "DoodadFuncUse"]));
        assert!(!has_loot(&[]));
    }

    /// Wire layout from the 3.5 C# `Doodad.Write` (PISC header, flag, fields and tail).
    #[test]
    fn doodad_write_matches_3_5_layout() {
        let mut d = Doodad::new(0x12345);
        d.func_group_id = 0x2345;
        d.item_template_id = 0x345;
        d.quest_glow = 7;
        d.attach_point = 0;
        d.scale = 2.0;
        d.owner_id = 0x11;
        d.ucc_id = 0x22;
        d.plant_time = 0x33;
        d.puzzle_group = -1;
        d.owner_type = 254;
        d.owner_db_id = 0x44;
        d.data = 0x55;
        let pos = PositionAndRotation::new(1.0, 2.0, 3.0, 0.0, 0.0, 0.0);
        let mut s = PacketStream::new();
        d.write(0x010203, &pos, 5_000, &mut s);
        let b = s.into_bytes();

        let mut e = vec![0x03, 0x02, 0x01];
        // PISC[0x12345 (bc), 0x2345 (u16), 0x345 (u16), 7 (u8)].
        e.push(0b0001_0110); // template bc (bit 1), func_group u16 (bit 2), item u16 (bit 4)
        e.extend([0x45, 0x23, 0x01]);
        e.extend(0x2345u16.to_le_bytes());
        e.extend(0x345u16.to_le_bytes());
        e.push(7);
        e.push(0); // Flag
        e.extend([0, 0, 0]); // OwnerObjId
        e.extend([0, 0, 0]); // ParentObjId
        e.push(0); // AttachPoint
        e.extend(aaemu_commons::helpers::encode_position(1.0, 2.0, 3.0));
        e.extend([0; 6]); // roll, pitch, yaw
        e.extend(2.0f32.to_le_bytes());
        e.extend(0x11u32.to_le_bytes());
        e.extend(0x22u64.to_le_bytes());
        e.extend(0x345u32.to_le_bytes());
        e.extend(0u32.to_le_bytes()); // TimeLeft
        e.extend(0x33i64.to_le_bytes());
        e.extend(0i32.to_le_bytes()); // family
        e.extend((-1i32).to_le_bytes());
        e.push(254);
        e.extend(0x44u32.to_le_bytes());
        e.extend(0x55i32.to_le_bytes());
        e.extend(0i64.to_le_bytes()); // FreshnessTime
        e.extend(0u32.to_le_bytes()); // crafter type
        assert_eq!(b, e);
    }
}
