//! `Models/Game/Units/Mate` (mounts / pets): identity and the state the visibility packets
//! read. Templates, experience, skills, mounting and persistence belong to the mate subsystem.

use crate::impl_unit_data;
use crate::models::item::Item;
use crate::models::npc::UNIT_EQUIPMENT_SLOTS;
use crate::models::unit::{unit_type_flag, BaseUnitType, UnitBase};

/// `MatePassengerInfo`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatePassengerInfo {
    pub obj_id: u32,
    /// `AttachUnitReason`.
    pub reason: u8,
}

/// `RidingMileage` (`#160`): counts whole horizontal metres between continuous eligible riding
/// samples using a shared burst allowance (`MaxHorizontalSpeed = 30 m/s`, `MaxSingleMoveDistance = 100 m`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RidingMileage {
    last_position: [f32; 3],
    last_observed_at_ms: Option<i64>,
    fractional_metres: f64,
    distance_allowance: f64,
}

impl Default for RidingMileage {
    fn default() -> Self {
        Self::new()
    }
}

impl RidingMileage {
    pub const MAX_HORIZONTAL_SPEED: f64 = 30.0;
    pub const MAX_SINGLE_MOVE_DISTANCE: f64 = 100.0;
    const INITIAL_DISTANCE_ALLOWANCE: f64 = Self::MAX_HORIZONTAL_SPEED * 0.1;

    pub fn new() -> Self {
        Self {
            last_position: [0.0; 3],
            last_observed_at_ms: None,
            fractional_metres: 0.0,
            distance_allowance: Self::INITIAL_DISTANCE_ALLOWANCE,
        }
    }

    pub fn reset_movement(&mut self) {
        self.last_observed_at_ms = None;
        self.distance_allowance = Self::INITIAL_DISTANCE_ALLOWANCE;
    }

    pub fn observe(
        &mut self,
        previous_position: [f32; 3],
        current_position: [f32; 3],
        observed_at_ms: i64,
        eligible: bool,
    ) -> i32 {
        let is_finite = |p: [f32; 3]| p[0].is_finite() && p[1].is_finite() && p[2].is_finite();
        if !eligible || !is_finite(previous_position) || !is_finite(current_position) {
            self.reset_movement();
            return 0;
        }
        let previous_sample_at = self.last_observed_at_ms;
        let continuous = previous_sample_at.is_some() && previous_position == self.last_position;
        self.last_position = current_position;
        self.last_observed_at_ms = Some(observed_at_ms);
        if !continuous {
            self.distance_allowance = Self::INITIAL_DISTANCE_ALLOWANCE;
            return 0;
        }
        let elapsed_ms = observed_at_ms - previous_sample_at.unwrap();
        if elapsed_ms <= 0 {
            return 0;
        }
        let elapsed = elapsed_ms as f64 / 1000.0;
        let dx = f64::from(current_position[0]) - f64::from(previous_position[0]);
        let dy = f64::from(current_position[1]) - f64::from(previous_position[1]);
        let distance = (dx * dx + dy * dy).sqrt();
        self.distance_allowance = Self::MAX_SINGLE_MOVE_DISTANCE
            .min(self.distance_allowance + Self::MAX_HORIZONTAL_SPEED * elapsed);
        if distance > Self::MAX_SINGLE_MOVE_DISTANCE || distance > self.distance_allowance {
            return 0;
        }
        self.distance_allowance -= distance;
        let total = self.fractional_metres + distance;
        let whole_metres = total.floor() as i32;
        self.fractional_metres = total - f64::from(whole_metres);
        whole_metres
    }
}

/// `Mate`.
#[derive(Debug, Clone, PartialEq)]
pub struct Mate {
    pub unit: UnitBase,
    /// `Id` (mates table id).
    pub id: u32,
    pub owner_obj_id: u32,
    /// `Passengers` (attach point -> passenger), in insertion order.
    pub passengers: Vec<(u8, MatePassengerInfo)>,
    /// `ItemId` (the summoning item).
    pub item_id: u64,
    /// `MateType` (`mate_equip_slot_packs.mate_type_id` of the template's equip slot pack:
    /// 1 = Ride, 2 = Battle; written in `SCMateSpawnedPacket`).
    pub mate_type: u8,
    pub user_state: u8,
    pub experience: i32,
    pub mileage: i32,
    pub spawn_delay_time: u32,
    /// `Skills` (learned skill ids).
    pub skills: Vec<u32>,
    /// `Equipment` (28 slots).
    pub equipment: Vec<Option<Item>>,
    /// `Template.MateKindId` (the formulas' `mate_kind`).
    pub mate_kind_id: i32,
    /// Distance-based riding mileage accumulator (`#160`).
    pub riding_mileage: RidingMileage,
    /// Retail 1.2 injury state (`#149`, buff 1578): HP is capped at 1 until healed/treated.
    pub is_injured: bool,
    /// Retail 1.2 downed state (`#149`, buff 1579): cleared by `MateMakeGetUp` (13719) or recovery.
    pub is_downed: bool,
    /// Expiry of the current corpse's recovery window, or none while alive.
    pub corpse_deadline: Option<tokio::time::Instant>,
    /// `SusManager` / despawn bookkeeping: the mate was deleted (`Delete()` ran).
    pub deleted: bool,
}

impl Mate {
    pub fn can_revive(&self) -> bool {
        !self.deleted
            && (self.is_injured
                || self.is_downed
                || (self.unit.is_dead()
                    && self
                        .corpse_deadline
                        .is_none_or(|deadline| tokio::time::Instant::now() < deadline)))
    }

    pub fn new(id: u32, template_id: u32) -> Self {
        Self {
            unit: UnitBase {
                template_id,
                ..UnitBase::default()
            },
            id,
            owner_obj_id: 0,
            passengers: Vec::new(),
            item_id: 0,
            mate_type: 0,
            user_state: 0,
            experience: 0,
            mileage: 0,
            spawn_delay_time: 0,
            skills: Vec::new(),
            equipment: vec![None; UNIT_EQUIPMENT_SLOTS],
            mate_kind_id: 0,
            riding_mileage: RidingMileage::new(),
            is_injured: false,
            is_downed: false,
            corpse_deadline: None,
            deleted: false,
        }
    }

    /// `Passengers.TryGetValue(attachPoint)`.
    pub fn passenger(&self, point: u8) -> Option<&MatePassengerInfo> {
        self.passengers
            .iter()
            .find(|(p, _)| *p == point)
            .map(|(_, i)| i)
    }

    /// Mutable `Passengers[attachPoint]`.
    pub fn passenger_mut(&mut self, point: u8) -> Option<&mut MatePassengerInfo> {
        self.passengers
            .iter_mut()
            .find(|(p, _)| *p == point)
            .map(|(_, i)| i)
    }
}

impl_unit_data!(Mate, BaseUnitType::Mate, unit_type_flag::MATE);
