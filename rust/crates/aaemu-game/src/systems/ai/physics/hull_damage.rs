//! Authoritative 3.5 hull collision damage calculations:
//! `AAEmu.Game/Models/Game/Slaves/SlaveCollisionDamage.cs`,
//! `SlaveCollisionDamageDesc.cs` and the shape/part/friction constants of
//! `AAEmu.Game/Physics/Hulls/HullContacts.cs` / `HullCollisionReporter.cs`.
//!
//! This is the self-contained damage kernel shared by the in-process fitted-hull
//! contact solver and the shore/static contact paths. It intentionally contains no
//! rigid-body stepping: the swept contact engine (`FittedHullPhysics`) is a separate
//! port tracked in the backlog.

use std::collections::HashMap;

use rusqlite::Connection;

use crate::data::formulas::{Formula, FormulaKind, FormulaManager};

/// `SlaveCollisionDamage.DefaultMass`.
pub const DEFAULT_MASS: f64 = 1000.0;
/// `HullContacts.SampleSpacing`.
pub const SAMPLE_SPACING: f32 = 2.0;
/// `HullContacts.MaxPushPerStep`.
pub const MAX_PUSH_PER_STEP: f32 = 0.5;
/// `HullContacts.TerrainFriction`.
pub const TERRAIN_FRICTION: f32 = 1.0;
/// `HullContacts.WallFriction`.
pub const WALL_FRICTION: f32 = 0.6;
/// `HullShape.ReferenceSize` (Harpoon Clipper, slave 14): x = beam, y = length.
pub const REFERENCE_SIZE: (f32, f32) = (8.257, 21.151);
/// `HullShape.ReferenceKeelDepth` (measured from the pivot, not the waterline).
pub const REFERENCE_KEEL_DEPTH: f32 = 0.78;
/// `HullShape.ReferenceFreeboard`.
pub const REFERENCE_FREEBOARD: f32 = 2.4;
/// `HullCollisionReporter.IntervalMs`.
pub const REPORT_INTERVAL_MS: i64 = 500;
/// `HullCollisionReporter.RestingImpact`.
pub const RESTING_IMPACT: f32 = 0.09;

/// `SlaveCollisionPart` / `HullContacts.Part`: front 0, side 1, rear 2, bottom 3.
pub const PART_FRONT: u8 = 0;
pub const PART_SIDE: u8 = 1;
pub const PART_REAR: u8 = 2;
pub const PART_BOTTOM: u8 = 3;

/// `HullShape`: the slave box footprint and its vertical extent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HullShape {
    pub half_width: f32,
    pub half_length: f32,
    pub centre_x: f32,
    pub centre_y: f32,
    pub keel_depth: f32,
    pub freeboard: f32,
}

impl HullShape {
    /// `HullShape.FromAuthoredSize`: fallback to the upstream reference shape on
    /// non-finite or non-positive authored dimensions, keel/freeboard scaled by beam.
    pub fn from_authored_size(size_x: f32, size_y: f32) -> Self {
        let (size_x, size_y) =
            if !size_x.is_finite() || !size_y.is_finite() || size_x <= 0.0 || size_y <= 0.0 {
                REFERENCE_SIZE
            } else {
                (size_x, size_y)
            };
        let scale = size_x / REFERENCE_SIZE.0;
        let (keel_depth, freeboard) = if scale.is_finite() && scale >= 0.0 {
            (REFERENCE_KEEL_DEPTH * scale, REFERENCE_FREEBOARD * scale)
        } else {
            (REFERENCE_KEEL_DEPTH, REFERENCE_FREEBOARD)
        };
        Self {
            half_width: size_x * 0.5,
            half_length: size_y * 0.5,
            centre_x: 0.0,
            centre_y: 0.0,
            keel_depth,
            freeboard,
        }
    }

    /// `HullContacts.Part`: front/rear third of the box, else bottom for terrain
    /// and side for walls. Coordinates are physics XZ (bow = `(-sin yaw, cos yaw)`).
    pub fn part(
        &self,
        yaw: f32,
        body_x: f32,
        body_z: f32,
        contact_x: f32,
        contact_z: f32,
        is_terrain: bool,
    ) -> u8 {
        if !yaw.is_finite()
            || !body_x.is_finite()
            || !body_z.is_finite()
            || !contact_x.is_finite()
            || !contact_z.is_finite()
        {
            return PART_SIDE;
        }
        let (sin, cos) = yaw.sin_cos();
        let (bow_x, bow_z) = (-sin, cos);
        let (stb_x, stb_z) = (cos, sin);
        let cx = body_x + stb_x * self.centre_x + bow_x * self.centre_y;
        let cz = body_z + stb_z * self.centre_x + bow_z * self.centre_y;
        let forward = (contact_x - cx) * bow_x + (contact_z - cz) * bow_z;
        if forward > self.half_length / 3.0 {
            PART_FRONT
        } else if forward < -self.half_length / 3.0 {
            PART_REAR
        } else if is_terrain {
            PART_BOTTOM
        } else {
            PART_SIDE
        }
    }
}

/// `SlaveCollisionDamageDesc.GainFor` from 3.5 `slave_collision_damages`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlaveCollisionDamageDesc {
    pub front_gain: f32,
    pub side_gain: f32,
    pub rear_gain: f32,
    pub bottom_gain: f32,
}

impl SlaveCollisionDamageDesc {
    pub fn gain_for(&self, part: u8) -> f32 {
        match part {
            PART_FRONT => self.front_gain,
            PART_REAR => self.rear_gain,
            PART_BOTTOM => self.bottom_gain,
            _ => self.side_gain,
        }
    }
}

/// `SlaveCollisionDamage.AllowsDamage`: unknown zone groups retain damage,
/// authored groups can disable it.
pub fn allows_damage(zone_group_enabled: Option<bool>) -> bool {
    zone_group_enabled != Some(false)
}

/// `SlaveCollisionDamage.RawDamage`: AAC 3.5 formula 28 fallback.
pub fn raw_damage(impact: f64, mass: f64, part_gain: f64, equip_gain: f64, armor_gain: f64) -> f64 {
    if !impact.is_finite()
        || impact <= 0.0
        || !mass.is_finite()
        || mass <= 0.0
        || !part_gain.is_finite()
        || part_gain <= 0.0
        || !equip_gain.is_finite()
        || equip_gain <= 0.0
        || !armor_gain.is_finite()
        || armor_gain <= 0.0
    {
        return 0.0;
    }
    0.000002 * (impact * mass.powf(1.6)) * part_gain * equip_gain / armor_gain
}

/// `SlaveCollisionDamage.RoundedDamage`: banker's rounding (C# `Math.Round`),
/// minimum 1 HP for a positive glancing contact, clamped to `i32::MAX`.
pub fn rounded_damage(raw: f64) -> i32 {
    if raw.is_nan() || raw <= 0.0 {
        return 0;
    }
    if raw >= i32::MAX as f64 {
        return i32::MAX;
    }
    (raw.round_ties_even() as i32).max(1)
}

/// `HullCollisionReporter` resting impact for a hull already in contact.
pub fn reported_impact(continued: bool, uses_resting: bool, impact: f32) -> f32 {
    if continued && uses_resting {
        impact.max(RESTING_IMPACT)
    } else {
        impact
    }
}

/// Authored 3.5 collision damage descriptors and formula 28.
#[derive(Debug, Default)]
pub struct HullDamageData {
    descs: HashMap<u32, SlaveCollisionDamageDesc>,
    formula: Option<Formula>,
}

impl HullDamageData {
    /// Loads `slave_collision_damages` and `formulas.id = 28` from a 3.5 compact DB.
    pub fn load(conn: &Connection) -> Result<Self, rusqlite::Error> {
        let mut stmt = conn.prepare(
            "SELECT id, front_gain, side_gain, rear_gain, bottom_gain FROM slave_collision_damages",
        )?;
        let descs = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, u32>(0)?,
                    SlaveCollisionDamageDesc {
                        front_gain: r.get(1)?,
                        side_gain: r.get(2)?,
                        rear_gain: r.get(3)?,
                        bottom_gain: r.get(4)?,
                    },
                ))
            })?
            .collect::<Result<HashMap<_, _>, _>>()?;
        let formula = FormulaManager::load(conn).ok().and_then(|m| {
            m.get_formula_by_kind(FormulaKind::PhysicsCollisionDamage)
                .cloned()
        });
        Ok(Self { descs, formula })
    }

    pub fn desc(&self, id: u32) -> Option<SlaveCollisionDamageDesc> {
        self.descs.get(&id).copied()
    }

    pub fn desc_count(&self) -> usize {
        self.descs.len()
    }

    pub fn formula(&self) -> Option<&Formula> {
        self.formula.as_ref()
    }

    /// `SlaveCollisionDamage.ApplyFromImpact` damage calculation (zone gate, mass
    /// sanitization, part/equip/armor gains, formula 28 evaluation, rounding).
    /// Returns the HP to subtract, or `0` when no damage applies.
    #[allow(clippy::too_many_arguments)]
    pub fn impact_damage(
        &self,
        zone_group_enabled: Option<bool>,
        desc_id: Option<u32>,
        part: u8,
        impact: f32,
        own_mass: f32,
        fallback_mass: Option<f32>,
        equip_bonus_percent: f64,
        armor_bonus_percent: f64,
    ) -> i32 {
        if !allows_damage(zone_group_enabled) || !impact.is_finite() || impact <= 0.0 {
            return 0;
        }
        let mass = if own_mass.is_finite() && own_mass >= 1.0 {
            f64::from(own_mass)
        } else {
            fallback_mass
                .filter(|m| m.is_finite() && *m >= 1.0)
                .map(f64::from)
                .unwrap_or(DEFAULT_MASS)
        };
        let part_gain = f64::from(
            desc_id
                .and_then(|id| self.desc(id))
                .map(|d| d.gain_for(part))
                .unwrap_or(1.0),
        );
        let equip_gain = if equip_bonus_percent.is_finite() {
            (equip_bonus_percent / 100.0).max(0.0)
        } else {
            0.0
        };
        let armor_gain = if armor_bonus_percent.is_finite() {
            (armor_bonus_percent / 100.0).max(0.0).max(0.01)
        } else {
            0.01
        };
        if !part_gain.is_finite() || part_gain <= 0.0 || equip_gain <= 0.0 {
            return 0;
        }
        let params: HashMap<&str, f64> = HashMap::from([
            ("impact", f64::from(impact)),
            ("mass", mass),
            ("part_gain", part_gain),
            ("equip_gain", equip_gain),
            ("armor_gain", armor_gain),
        ]);
        let raw = match &self.formula {
            Some(formula) => formula.evaluate(&params),
            None => raw_damage(f64::from(impact), mass, part_gain, equip_gain, armor_gain),
        };
        rounded_damage(raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hull_shape_falls_back_on_invalid_size_and_scales_vertical_extent() {
        let base = HullShape::from_authored_size(REFERENCE_SIZE.0, REFERENCE_SIZE.1);
        assert_eq!(base.half_width, 8.257 * 0.5);
        assert_eq!(base.half_length, 21.151 * 0.5);
        assert_eq!(base.keel_depth, REFERENCE_KEEL_DEPTH);
        assert_eq!(base.freeboard, REFERENCE_FREEBOARD);
        let invalid = [
            (f32::NAN, 21.0),
            (8.0, f32::INFINITY),
            (0.0, 21.0),
            (-1.0, 21.0),
        ];
        for (x, y) in invalid {
            assert_eq!(HullShape::from_authored_size(x, y), base);
        }
        let double = HullShape::from_authored_size(REFERENCE_SIZE.0 * 2.0, 40.0);
        assert!((double.keel_depth - 2.0 * REFERENCE_KEEL_DEPTH).abs() < 1e-5);
        assert!((double.freeboard - 2.0 * REFERENCE_FREEBOARD).abs() < 1e-5);
    }

    #[test]
    fn part_classification_matches_hull_contacts_front_rear_bottom_side() {
        let shape = HullShape::from_authored_size(REFERENCE_SIZE.0, REFERENCE_SIZE.1);
        // yaw = 0: bow along +Z, starboard along +X.
        assert_eq!(shape.part(0.0, 0.0, 0.0, 0.0, 9.0, false), PART_FRONT);
        assert_eq!(shape.part(0.0, 0.0, 0.0, 0.0, -9.0, false), PART_REAR);
        assert_eq!(shape.part(0.0, 0.0, 0.0, 4.0, 0.0, false), PART_SIDE);
        assert_eq!(shape.part(0.0, 0.0, 0.0, 0.0, 0.0, true), PART_BOTTOM);
        // yaw = PI/2: bow along -X.
        assert_eq!(
            shape.part(std::f32::consts::FRAC_PI_2, 0.0, 0.0, -9.0, 0.0, false),
            PART_FRONT
        );
        // Non-finite coordinates fail closed to side.
        assert_eq!(shape.part(f32::NAN, 0.0, 0.0, 0.0, 9.0, true), PART_SIDE);
    }

    #[test]
    fn raw_and_rounded_damage_handle_boundary_and_hostile_values() {
        assert_eq!(
            raw_damage(6.0, 10_000.0, 0.5, 1.3, 1.0),
            0.000002 * 6.0 * 10_000f64.powf(1.6) * 0.65
        );
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(raw_damage(bad, 10_000.0, 1.0, 1.0, 1.0), 0.0);
            assert_eq!(raw_damage(6.0, bad, 1.0, 1.0, 1.0), 0.0);
            assert_eq!(raw_damage(6.0, 10_000.0, bad, 1.0, 1.0), 0.0);
            assert_eq!(raw_damage(6.0, 10_000.0, 1.0, bad, 1.0), 0.0);
            assert_eq!(raw_damage(6.0, 10_000.0, 1.0, 1.0, bad), 0.0);
        }
        assert_eq!(rounded_damage(f64::NAN), 0);
        assert_eq!(rounded_damage(0.0), 0);
        assert_eq!(rounded_damage(-5.0), 0);
        assert_eq!(rounded_damage(0.001), 1);
        assert_eq!(rounded_damage(2.5), 2); // C# Math.Round banker's rounding
        assert_eq!(rounded_damage(3.5), 4);
        assert_eq!(rounded_damage(i32::MAX as f64), i32::MAX);
        assert_eq!(rounded_damage(f64::INFINITY), i32::MAX);
    }

    #[test]
    fn impact_damage_applies_zone_gate_mass_fallback_and_gain_defaults() {
        let data = HullDamageData::default();
        assert!(!allows_damage(Some(false)));
        assert!(allows_damage(Some(true)));
        assert!(allows_damage(None));
        // Peaceful zone group: no damage regardless of impact.
        assert_eq!(
            data.impact_damage(
                Some(false),
                None,
                PART_FRONT,
                10.0,
                10_000.0,
                None,
                100.0,
                100.0
            ),
            0
        );
        // Non-finite / non-positive impact: no damage.
        for impact in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(
                data.impact_damage(None, None, PART_SIDE, impact, 10_000.0, None, 100.0, 100.0),
                0
            );
        }
        // Invalid own_mass falls back to fallback_mass, then DEFAULT_MASS.
        let with_fallback = data.impact_damage(
            None,
            None,
            PART_SIDE,
            6.0,
            f32::NAN,
            Some(10_000.0),
            100.0,
            100.0,
        );
        assert_eq!(
            with_fallback,
            rounded_damage(raw_damage(6.0, 10_000.0, 1.0, 1.0, 1.0))
        );
        assert!(with_fallback > 1);
        let with_default =
            data.impact_damage(None, None, PART_SIDE, 6.0, 0.0, Some(-5.0), 100.0, 100.0);
        assert_eq!(
            with_default,
            rounded_damage(raw_damage(6.0, DEFAULT_MASS, 1.0, 1.0, 1.0))
        );
        // Zero/negative equip percent and NaN armor percent clamp to no-damage / 0.01 floor.
        assert_eq!(
            data.impact_damage(None, None, PART_SIDE, 6.0, 10_000.0, None, 0.0, 100.0),
            0
        );
        assert_eq!(
            data.impact_damage(None, None, PART_SIDE, 6.0, 10_000.0, None, -50.0, 100.0),
            0
        );
        let armored =
            data.impact_damage(None, None, PART_SIDE, 6.0, 10_000.0, None, 100.0, f64::NAN);
        assert_eq!(
            armored,
            rounded_damage(raw_damage(6.0, 10_000.0, 1.0, 1.0, 0.01))
        );
        assert_eq!(reported_impact(true, true, 0.01), RESTING_IMPACT);
        assert_eq!(reported_impact(false, true, 0.01), 0.01);
        assert_eq!(reported_impact(true, false, 0.01), 0.01);
    }

    #[test]
    fn damage_desc_uses_authored_part_gains() {
        let desc = SlaveCollisionDamageDesc {
            front_gain: 0.5,
            side_gain: 1.0,
            rear_gain: 0.8,
            bottom_gain: 260.0,
        };
        assert_eq!(desc.gain_for(PART_FRONT), 0.5);
        assert_eq!(desc.gain_for(PART_SIDE), 1.0);
        assert_eq!(desc.gain_for(PART_REAR), 0.8);
        assert_eq!(desc.gain_for(PART_BOTTOM), 260.0);
        assert_eq!(desc.gain_for(200), 1.0); // unknown part -> side
    }
}
