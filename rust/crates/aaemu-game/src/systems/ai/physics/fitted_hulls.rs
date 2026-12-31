//! The 3.5 fitted-hull contact solver: `AAEmu.Game/Physics/Hulls/HullContacts.cs`,
//! `HullBody.cs`, `FittedHullPhysics.cs` and `HullCollisionReporter.cs`.
//!
//! Kept separate from the older `ShipShipInteraction` percentage-damage path
//! ([`super::contacts`]) so both engines stay green. This module owns the swept
//! OBB contacts, Coulomb-friction impulses, `SetHeld`, the 500 ms collision
//! report window and delivery of [`super::hull_damage::HullDamageData`] damage.

use std::collections::HashSet;

use super::hull_buoyancy::{Submersion, V3};
use super::hull_damage::{
    reported_impact, HullDamageData, HullShape, MAX_PUSH_PER_STEP, REPORT_INTERVAL_MS,
    SAMPLE_SPACING, TERRAIN_FRICTION, WALL_FRICTION,
};

/// `HullBody.MaxYawRate`.
pub const MAX_HULL_YAW_RATE: f32 = 6.0;
/// `HullBody.MaxSpeed`.
pub const MAX_HULL_SPEED: f32 = 60.0;
/// `FittedHullPhysics.SettledSpeed`.
pub const SETTLED_SPEED: f32 = 0.01;
/// `FittedHullPhysics.StaticSourceMass`.
pub const STATIC_SOURCE_MASS: f32 = 10_000.0;
/// Upper bound on outline samples per axis (prevents unbounded allocation on hostile sizes).
pub const MAX_OUTLINE_SAMPLES_PER_AXIS: usize = 128;

/// `HullContactKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HullContactKind {
    Terrain,
    Brush,
    Doodad,
    Hull,
}

/// `HullContact`: where, push-out normal, penetration and what was struck.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HullContact {
    pub point: (f32, f32),
    pub z: f32,
    pub normal: (f32, f32),
    pub penetration: f32,
    pub kind: HullContactKind,
    pub other_bc_id: u32,
}

fn two_hulls(hulls: &mut [FittedHull], i: usize, j: usize) -> (&mut FittedHull, &mut FittedHull) {
    if i < j {
        let (a, b) = hulls.split_at_mut(j);
        (&mut a[i], &mut b[0])
    } else {
        let (a, b) = hulls.split_at_mut(i);
        (&mut b[0], &mut a[j])
    }
}

fn finite_pair(p: (f32, f32)) -> bool {
    p.0.is_finite() && p.1.is_finite()
}

fn dot(a: (f32, f32), b: (f32, f32)) -> f32 {
    a.0 * b.0 + a.1 * b.1
}

fn cross(a: (f32, f32), b: (f32, f32)) -> f32 {
    a.0 * b.1 - a.1 * b.0
}

fn normalize(v: (f32, f32)) -> Option<(f32, f32)> {
    let len_sq = dot(v, v);
    if len_sq > 1e-6 && len_sq.is_finite() {
        let len = len_sq.sqrt();
        Some((v.0 / len, v.1 / len))
    } else {
        None
    }
}

/// One of the two fitted hull models (`HullModel.cs`): 23 coefficients fitted to
/// native voyages plus the waterline/draft and servo constants.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HullModel {
    pub fitted_ship_model: u32,
    pub mass: f32,
    pub draft: f32,
    pub rise_per_speed: f32,
    pub reverse_speed_limit: f32,
    pub thrust_at_rest: f32,
    pub thrust_fade: f32,
    pub reverse_thrust: f32,
    pub surge_drag: f32,
    pub surge_drag2: f32,
    pub surge_yaw_sway: f32,
    pub sway_drag: f32,
    pub sway_drag2: f32,
    pub sway_yaw_surge: f32,
    pub yaw_steer: f32,
    pub yaw_steer_rpm: f32,
    pub yaw_steer_surge: f32,
    pub yaw_drag: f32,
    pub rpm_up: f32,
    pub rpm_down: f32,
    pub steer_gain: f32,
    pub steer_rate: f32,
    pub steer_accel: f32,
    pub throttle_lag: f32,
    pub yaw_drag2: f32,
    pub sway_steer_surge: f32,
    pub yaw_drag_surge: f32,
    pub yaw_steer_surge2: f32,
    /// `ship_models.water_resistance` (mass-scaled water drag).
    pub water_resistance: f32,
    /// `ship_models.water_damping` (heave/tilt damping).
    pub water_damping: f32,
    /// `ship_models.mass_box_size_x/y/z` (inertia for water torque).
    pub mass_box: (f32, f32, f32),
}

/// The `ship_models` row used to select and parameterise a [`HullModel`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HullShipParams {
    pub model_id: u32,
    pub mass: f32,
    pub reverse_velocity: f32,
    pub water_resistance: f32,
    pub water_damping: f32,
    pub mass_box: (f32, f32, f32),
}

impl HullModel {
    /// Native physics seconds per wall second (`HullModel.PhysicsTimeScale`).
    pub const PHYSICS_TIME_SCALE: f32 = 0.964;
    /// `HullBody.Gravity`.
    pub const GRAVITY: f32 = 9.81;
    /// `HullBody.MaxTilt`.
    pub const MAX_TILT: f32 = 1.2;
    /// `HullModel.HeaveSpring` (1/s²).
    pub const HEAVE_SPRING: f32 = 30.0;
    /// `HullModel.HeaveDamping` (1/s).
    pub const HEAVE_DAMPING: f32 = 3.3;
    /// `HullBody.StepSeconds`.
    pub const STEP_SECONDS: f32 = 1.0 / 30.0;

    const fn from_fit(
        fitted_ship_model: u32,
        mass: f32,
        draft: f32,
        rise_per_speed: f32,
        v: [f32; 23],
    ) -> Self {
        Self {
            fitted_ship_model,
            mass,
            draft,
            rise_per_speed,
            reverse_speed_limit: 5.0,
            thrust_at_rest: v[0],
            thrust_fade: v[1],
            reverse_thrust: v[2],
            surge_drag: v[3],
            surge_drag2: v[4],
            surge_yaw_sway: v[5],
            sway_drag: v[6],
            sway_drag2: v[20],
            sway_yaw_surge: v[7],
            yaw_steer: v[8],
            yaw_steer_rpm: v[9],
            yaw_steer_surge: v[10],
            yaw_drag: v[11],
            rpm_up: v[12],
            rpm_down: v[13],
            steer_gain: v[14],
            steer_rate: v[15],
            steer_accel: v[16],
            throttle_lag: v[17],
            yaw_drag2: v[18],
            sway_steer_surge: v[19],
            yaw_drag_surge: v[21],
            yaw_steer_surge2: v[22],
            water_resistance: 0.0,
            water_damping: 0.0,
            mass_box: (4.0, 8.0, 2.5),
        }
    }

    /// `HullModel.HarpoonClipper` (ship model 3).
    pub const HARPOON_CLIPPER: Self = Self::from_fit(
        3,
        15_000.0,
        0.413,
        0.0045,
        [
            5.7606, 0.1989, 2.563, 0.2244, 0.0, -0.866, 0.7698, 1.1161, 0.152, 0.0, 0.0257, 0.05,
            0.616, 20.0, 0.986, 1.336, 0.956, 0.197, 0.3682, -0.0613, 0.0, 0.0123, -0.0024,
        ],
    );
    /// `HullModel.EznanCutter` (ship model 6).
    pub const EZNAN_CUTTER: Self = Self::from_fit(
        6,
        45_000.0,
        -0.434,
        0.0031,
        [
            5.7379, 0.0, 0.6301, 0.6283, 0.0, -1.0, 0.4123, 1.0, 0.0, 0.0275, -0.0037, 0.122,
            0.515, 5.817, 1.009, 0.78, 0.964, 0.199, 0.0, -0.0343, 0.0072, 0.0282, 0.0003,
        ],
    );

    /// `HullModel.For`: select by `ship_models.id`, else nearest fit in log-mass.
    pub fn for_ship(p: HullShipParams) -> Self {
        let mass = if p.mass.is_finite() && p.mass > 0.0 {
            p.mass
        } else {
            Self::HARPOON_CLIPPER.mass
        };
        let mut fitted = match p.model_id {
            3 => Self::HARPOON_CLIPPER,
            6 => Self::EZNAN_CUTTER,
            _ => Self::HARPOON_CLIPPER,
        };
        if p.model_id != 3 && p.model_id != 6 {
            let mut best = f64::MAX;
            for candidate in [Self::HARPOON_CLIPPER, Self::EZNAN_CUTTER] {
                let d = (f64::from(mass) / f64::from(candidate.mass)).ln().abs();
                if d < best {
                    best = d;
                    fitted = candidate;
                }
            }
        }
        fitted.mass = mass;
        if p.reverse_velocity.is_finite() && p.reverse_velocity >= 0.0 {
            fitted.reverse_speed_limit = p.reverse_velocity;
        }
        fitted.water_resistance = if p.water_resistance.is_finite() {
            p.water_resistance.max(0.0)
        } else {
            0.0
        };
        fitted.water_damping = if p.water_damping.is_finite() {
            p.water_damping.max(0.0)
        } else {
            0.0
        };
        fitted.mass_box = (
            if p.mass_box.0.is_finite() && p.mass_box.0 > 0.0 {
                p.mass_box.0
            } else {
                fitted.mass_box.0
            },
            if p.mass_box.1.is_finite() && p.mass_box.1 > 0.0 {
                p.mass_box.1
            } else {
                fitted.mass_box.1
            },
            if p.mass_box.2.is_finite() && p.mass_box.2 > 0.0 {
                p.mass_box.2
            } else {
                fitted.mass_box.2
            },
        );
        fitted
    }
}

/// `HullBody`: position in continent XZ, yaw (bow `(-sin yaw, cos yaw)`), world velocity,
/// plus the fitted heave/tilt and helm servo state.
#[derive(Debug, Clone, PartialEq)]
pub struct HullBody {
    pub x: f64,
    pub y: f64,
    pub z: f32,
    pub yaw: f32,
    pub vx: f32,
    pub vy: f32,
    pub yaw_rate: f32,
    pub water_level: f32,
    pub heave_rate: f32,
    pub pitch: f32,
    pub roll: f32,
    pub pitch_rate: f32,
    pub roll_rate: f32,
    pub has_water: bool,
    pub ground_height: Option<f32>,
    pub helm_throttle: f32,
    pub helm_steering: f32,
    pub steering: f32,
    pub steering_rate: f32,
    pub throttle: f32,
    pub rpm: f32,
    pub extra_mass: f32,
    pub move_speed_multiplier: f32,
    pub turn_speed_multiplier: f32,
}

impl HullBody {
    pub fn new(x: f64, y: f64, z: f32, yaw: f32, water_level: f32) -> Self {
        Self {
            x: if x.is_finite() { x } else { 0.0 },
            y: if y.is_finite() { y } else { 0.0 },
            z: sanitize_f32(z),
            yaw: sanitize_f32(yaw),
            vx: 0.0,
            vy: 0.0,
            yaw_rate: 0.0,
            water_level: if water_level.is_finite() {
                water_level
            } else {
                100.0
            },
            heave_rate: 0.0,
            pitch: 0.0,
            roll: 0.0,
            pitch_rate: 0.0,
            roll_rate: 0.0,
            has_water: true,
            ground_height: None,
            helm_throttle: 0.0,
            helm_steering: 0.0,
            steering: 0.0,
            steering_rate: 0.0,
            throttle: 0.0,
            rpm: 0.0,
            extra_mass: 0.0,
            move_speed_multiplier: 1.0,
            turn_speed_multiplier: 1.0,
        }
    }

    /// `HullBody.Axes` (bow and starboard).
    pub fn axes(yaw: f32) -> ((f32, f32), (f32, f32)) {
        let (sin, cos) = sanitize_f32(yaw).sin_cos();
        ((-sin, cos), (cos, sin))
    }

    /// `HullContacts.ToWorld`: body-frame (x starboard, y bow) to continent XZ.
    pub fn to_world(&self, bx: f32, by: f32) -> (f32, f32) {
        let (bow, stb) = Self::axes(self.yaw);
        (
            self.x as f32 + stb.0 * bx + bow.0 * by,
            self.y as f32 + stb.1 * bx + bow.1 * by,
        )
    }

    /// `HullBody.SetWorldVelocity`: converts world velocity into body-frame surges.
    pub fn set_world_velocity(&mut self, vx: f32, vy: f32) {
        if !vx.is_finite() || !vy.is_finite() {
            return;
        }
        self.vx = vx.clamp(-MAX_HULL_SPEED, MAX_HULL_SPEED);
        self.vy = vy.clamp(-MAX_HULL_SPEED, MAX_HULL_SPEED);
    }

    pub fn set_yaw_rate(&mut self, w: f32) {
        self.yaw_rate = if w.is_finite() {
            w.clamp(-MAX_HULL_YAW_RATE, MAX_HULL_YAW_RATE)
        } else {
            0.0
        };
    }

    pub fn is_finite(&self) -> bool {
        [
            self.x as f32,
            self.y as f32,
            self.z,
            self.yaw,
            self.vx,
            self.vy,
            self.yaw_rate,
            self.water_level,
            self.heave_rate,
            self.pitch,
            self.roll,
            self.pitch_rate,
            self.roll_rate,
            self.helm_throttle,
            self.helm_steering,
            self.steering,
            self.steering_rate,
            self.throttle,
            self.rpm,
            self.extra_mass,
            self.move_speed_multiplier,
            self.turn_speed_multiplier,
        ]
        .iter()
        .all(|v| v.is_finite())
    }

    /// Body-frame forward (`Surge`) and starboard (`Sway`) velocities.
    fn surge_sway(&self) -> (f32, f32) {
        let (sin, cos) = self.yaw.sin_cos();
        (
            -self.vx * sin + self.vy * cos,
            self.vx * cos + self.vy * sin,
        )
    }

    fn set_body_velocities(&mut self, surge: f32, sway: f32) {
        let (sin, cos) = self.yaw.sin_cos();
        self.set_world_velocity(-surge * sin + sway * cos, surge * cos + sway * sin);
    }

    /// `HullBody.StepSubstep` / `StepFittedDrive` / `AdvanceTilt` for hulls using the
    /// fitted heave and helm servo (without the measured CryPhysics flotation proxy).
    pub fn step_fitted(&mut self, model: &HullModel, keel_depth: f32, dt: f32, dead: bool) {
        if !self.is_finite() || !dt.is_finite() || dt <= 0.0 || !keel_depth.is_finite() {
            return;
        }
        let water_available =
            self.has_water && self.ground_height.is_none_or(|g| g < self.water_level);
        let (mut u, mut v) = self.surge_sway();
        let mut w = self.yaw_rate;
        let afloat = water_available && (self.z - keel_depth <= self.water_level);
        if afloat {
            let waterline = self.water_level - model.draft + model.rise_per_speed * u.abs();
            self.heave_rate += (-HullModel::HEAVE_SPRING * (self.z - waterline)
                - HullModel::HEAVE_DAMPING * self.heave_rate)
                * dt;
        } else {
            self.heave_rate -= HullModel::GRAVITY * dt;
        }
        self.heave_rate = self.heave_rate.clamp(-MAX_HULL_SPEED, MAX_HULL_SPEED);

        // HullBody.StepFittedDrive
        let target_rate = (model.steer_gain * (self.helm_steering - self.steering))
            .clamp(-model.steer_rate, model.steer_rate);
        self.steering_rate += (target_rate - self.steering_rate)
            .clamp(-model.steer_accel * dt, model.steer_accel * dt);
        self.steering = (self.steering + self.steering_rate * dt).clamp(-1.0, 1.0);
        let previous_throttle = self.throttle;
        self.throttle += (self.helm_throttle - self.throttle)
            * (1.0 - (-dt / model.throttle_lag.max(1e-4)).exp());
        let step = (self.throttle * 127.0)
            .round_ties_even()
            .clamp(-127.0, 127.0) as i32;
        if !dead {
            if self.throttle * previous_throttle < 0.0 {
                self.rpm = 0.0;
            } else if step == 0 {
                self.rpm = (self.rpm - model.rpm_down * dt).max(0.0);
            } else {
                self.rpm = (self.rpm + model.rpm_up * dt).min(1.0);
            }
        }
        let speed = (u * u + v * v).sqrt();
        let powered = afloat && !dead;
        let reverse_limit = model.reverse_speed_limit * self.move_speed_multiplier;
        let mut thrust = 0.0;
        if powered && step > 0 {
            thrust = self.rpm
                * (model.thrust_at_rest - model.thrust_fade * u)
                * self.move_speed_multiplier;
        } else if powered && step < 0 && reverse_limit > 0.0 {
            let braking = (u / reverse_limit).clamp(0.0, 1.0);
            let reverse_power = self.rpm + (1.0 - self.rpm) * braking;
            let remaining = (1.0 + u / reverse_limit).clamp(0.0, 1.0);
            thrust = model.reverse_thrust
                * (step as f32 / 127.0)
                * reverse_power
                * remaining
                * self.move_speed_multiplier;
        }
        if self.extra_mass > 0.0 && model.mass > 0.0 {
            thrust *= model.mass / (model.mass + self.extra_mass);
        }
        let du = thrust + model.surge_yaw_sway * w * v
            - model.surge_drag * u
            - model.surge_drag2 * u * speed;
        let dv = model.sway_yaw_surge * w * u
            + if dead {
                0.0
            } else {
                model.sway_steer_surge * self.steering * u
            }
            - model.sway_drag * v
            - model.sway_drag2 * v * speed;
        let yaw_steer = (model.yaw_steer
            + model.yaw_steer_rpm * self.rpm
            + model.yaw_steer_surge * u.abs()
            + model.yaw_steer_surge2 * u * u)
            .max(0.0);
        let turn_direction = if step < 0 || (step == 0 && u < 0.0) {
            1.0
        } else {
            -1.0
        };
        let dw = (if powered {
            turn_direction * yaw_steer * self.steering * self.turn_speed_multiplier
        } else {
            0.0
        }) - (model.yaw_drag + model.yaw_drag_surge * u.abs()) * w
            - model.yaw_drag2 * w * w.abs();
        u = (u + du * dt).clamp(-MAX_HULL_SPEED, MAX_HULL_SPEED);
        v = (v + dv * dt).clamp(-MAX_HULL_SPEED, MAX_HULL_SPEED);
        w = (w + dw * dt).clamp(-MAX_HULL_YAW_RATE, MAX_HULL_YAW_RATE);
        self.set_body_velocities(u, v);
        self.yaw_rate = w;

        // HullBody.StepSubstep integration (PhysicsTimeScale on horizontal motion and yaw).
        let k = HullModel::PHYSICS_TIME_SCALE;
        self.yaw = wrap_angle(self.yaw + k * self.yaw_rate * dt);
        self.x += f64::from(k * self.vx * dt);
        self.y += f64::from(k * self.vy * dt);
        self.z += self.heave_rate * dt;
        advance_tilt(&mut self.pitch, &mut self.pitch_rate, k * dt);
        advance_tilt(&mut self.roll, &mut self.roll_rate, k * dt);
        if let Some(ground) = self.ground_height {
            if self.z < ground + keel_depth {
                self.z = ground + keel_depth;
                if self.heave_rate < 0.0 {
                    self.heave_rate = 0.0;
                }
            }
        }
    }

    /// `HullBody.StepWater`: measured flotation acceleration, righting torque,
    /// water drag and heave/tilt damping (`HullBuoyancy.Volumes.Measure` result).
    #[allow(clippy::too_many_arguments)]
    pub fn step_water(
        &mut self,
        model: &HullModel,
        wet: Submersion,
        capacity: f64,
        density: f64,
        keel_depth: f32,
        dt: f32,
        dead: bool,
    ) {
        if !self.is_finite()
            || !dt.is_finite()
            || dt <= 0.0
            || !keel_depth.is_finite()
            || !density.is_finite()
            || density <= 0.0
        {
            return;
        }
        let total_mass = (f64::from(model.mass) + f64::from(self.extra_mass)).max(1.0);
        let water_available =
            self.has_water && self.ground_height.is_none_or(|g| g < self.water_level);
        if !water_available || wet.volume <= 0.0 || !wet.volume.is_finite() {
            return;
        }
        let acceleration =
            (HullModel::GRAVITY as f64 * (wet.volume * density / total_mass - 1.0)) as f32;
        let (surge, sway) = self.surge_sway();
        let roll = f64::from(self.roll);
        let pitch = f64::from(self.pitch);
        let up = V3::new(
            -roll.sin(),
            roll.cos() * pitch.sin(),
            roll.cos() * pitch.cos(),
        );
        let linear = V3::new(
            f64::from(sway),
            f64::from(surge),
            f64::from(self.heave_rate),
        );
        let angular = V3::new(
            f64::from(self.pitch_rate),
            f64::from(self.roll_rate),
            f64::from(self.yaw_rate),
        );
        let torque = wet
            .first_moment
            .cross(up)
            .scale(HullModel::GRAVITY as f64 * density);
        let mut angular_delta =
            Self::inverse_inertia(model, torque, total_mass).scale(f64::from(dt));
        let mut damp = model.water_damping;
        let mut velocity_delta = V3::ZERO;
        let use_water_forces = model.water_resistance > 0.0 || model.water_damping > 0.0;
        if use_water_forces {
            let drag_scale = 1000.0 * f64::from(model.water_resistance) * f64::from(dt);
            let drag_delta = wet.drag.scale(drag_scale / total_mass);
            let drag_angular_delta =
                Self::inverse_inertia(model, wet.drag_torque, 1.0).scale(drag_scale);
            let power = linear.dot(wet.drag) + angular.dot(wet.drag_torque);
            let slope = drag_delta.dot(wet.drag) + drag_angular_delta.dot(wet.drag_torque);
            let scale = if slope > 0.0 && slope.is_finite() {
                (-power / slope).clamp(0.0, 1.0)
            } else {
                0.0
            };
            velocity_delta = drag_delta.scale(scale);
            angular_delta = angular_delta + drag_angular_delta.scale(scale);
            damp = model.water_damping;
        }
        let _ = (capacity, dead); // drive/damping blend is owned by `step_fitted` in the fallback path
        let damping = (-damp * dt).exp();
        let mut pitch_delta = angular_delta.x / f64::from(self.roll.cos()).max(0.01);
        if !pitch_delta.is_finite() {
            pitch_delta = 0.0;
        }
        self.pitch_rate = finite_rate(self.pitch_rate * damping + pitch_delta as f32);
        self.roll_rate = finite_rate(self.roll_rate * damping + angular_delta.y as f32);
        self.heave_rate = ((self.heave_rate + velocity_delta.z as f32) * damping
            + acceleration * dt)
            .clamp(-MAX_HULL_SPEED, MAX_HULL_SPEED);
        self.z += self.heave_rate * dt;
        advance_tilt(
            &mut self.pitch,
            &mut self.pitch_rate,
            HullModel::PHYSICS_TIME_SCALE * dt,
        );
        advance_tilt(
            &mut self.roll,
            &mut self.roll_rate,
            HullModel::PHYSICS_TIME_SCALE * dt,
        );
        if let Some(ground) = self.ground_height {
            if self.z < ground + keel_depth {
                self.z = ground + keel_depth;
                if self.heave_rate < 0.0 {
                    self.heave_rate = 0.0;
                }
            }
        }
    }

    fn inverse_inertia(model: &HullModel, torque: V3, mass: f64) -> V3 {
        let pitch_i = mass
            * (f64::from(model.mass_box.1).powi(2) + f64::from(model.mass_box.2).powi(2))
            / 3.0
            + 1e-3;
        let roll_i = mass
            * (f64::from(model.mass_box.0).powi(2) + f64::from(model.mass_box.2).powi(2))
            / 3.0
            + 1e-3;
        V3::new(
            torque.x / pitch_i,
            torque.y / roll_i,
            torque.z / (mass * 100.0),
        )
    }
}

fn finite_rate(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(-MAX_HULL_YAW_RATE, MAX_HULL_YAW_RATE)
    } else {
        0.0
    }
}

fn wrap_angle(a: f32) -> f32 {
    const TAU: f32 = std::f32::consts::TAU;
    let mut r = a % TAU;
    if r > std::f32::consts::PI {
        r -= TAU;
    } else if r < -std::f32::consts::PI {
        r += TAU;
    }
    r
}

fn advance_tilt(angle: &mut f32, rate: &mut f32, dt: f32) {
    let target = *angle + *rate * dt;
    if target.abs() <= HullModel::MAX_TILT {
        *angle = target;
    } else {
        *angle = target.clamp(-HullModel::MAX_TILT, HullModel::MAX_TILT);
        *rate = 0.0;
    }
}

fn sanitize_f32(v: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

/// `HullContacts.Outline`: bounded samples along both sides, bow and stern edges.
pub fn outline(shape: HullShape) -> Vec<(f32, f32)> {
    let (bw, bl) = shape_reach(shape);
    if bw <= 0.0 || bl <= 0.0 || !bw.is_finite() || !bl.is_finite() {
        return Vec::new();
    }
    let along = ((bl / SAMPLE_SPACING).ceil() as usize).clamp(1, MAX_OUTLINE_SAMPLES_PER_AXIS);
    let across = ((bw / SAMPLE_SPACING).ceil() as usize).clamp(1, MAX_OUTLINE_SAMPLES_PER_AXIS);
    let mut points = Vec::with_capacity((along + 1) * 3 + across.saturating_sub(1) * 2);
    for i in 0..=along {
        let y = shape.centre_y - shape.half_length + bl * (i as f32) / (along as f32);
        points.push((shape.centre_x - shape.half_width, y));
        points.push((shape.centre_x + shape.half_width, y));
        points.push((shape.centre_x, y));
    }
    for j in 1..across {
        let x = shape.centre_x - shape.half_width + bw * (j as f32) / (across as f32);
        points.push((x, shape.centre_y + shape.half_length));
        points.push((x, shape.centre_y - shape.half_length));
    }
    points
}

fn shape_reach(shape: HullShape) -> (f32, f32) {
    (shape.half_width * 2.0, shape.half_length * 2.0)
}

/// `HullContacts.Inertia`: box moment of inertia about the vertical axis.
pub fn inertia(shape: HullShape, mass: f32) -> f32 {
    if !mass.is_finite() || mass <= 0.0 {
        return 0.0;
    }
    let (beam, length) = shape_reach(shape);
    mass * (length * length + beam * beam) / 12.0
}

/// `HullContacts.Resolve`: inelastic static contact impulse with Coulomb friction
/// (`TerrainFriction` / `WallFriction`) and optional push-out. Returns removed speed.
pub fn resolve_static(
    body: &mut HullBody,
    shape: HullShape,
    mass: f32,
    contact: HullContact,
    push_out: bool,
) -> f32 {
    if !body.is_finite() || !finite_pair(contact.point) || !finite_pair(contact.normal) {
        return 0.0;
    }
    let Some(n) = normalize(contact.normal) else {
        return 0.0;
    };
    let inertia = inertia(shape, mass);
    if inertia <= 1e-6 || mass <= 0.0 {
        return 0.0;
    }
    let r = (
        contact.point.0 - body.x as f32,
        contact.point.1 - body.y as f32,
    );
    let mut v = (body.vx, body.vy);
    let mut w = body.yaw_rate;
    let point_v = (v.0 - w * r.1, v.1 + w * r.0);
    let vn = dot(point_v, n);
    let mut removed = 0.0;
    if vn < 0.0 {
        let rn = cross(r, n);
        let denom = 1.0 / mass + rn * rn / inertia;
        let j = -vn / denom;
        let t = (-n.1, n.0);
        let rt = cross(r, t);
        let vt = dot(point_v, t);
        let friction = if contact.kind == HullContactKind::Terrain {
            TERRAIN_FRICTION
        } else {
            WALL_FRICTION
        };
        let jt = (-vt / (1.0 / mass + rt * rt / inertia)).clamp(-friction * j, friction * j);
        v = (
            (v.0 + (n.0 * j + t.0 * jt) / mass),
            (v.1 + (n.1 * j + t.1 * jt) / mass),
        );
        w += (rn * j + rt * jt) / inertia;
        body.set_world_velocity(v.0, v.1);
        body.set_yaw_rate(w);
        removed = -vn;
    }
    if push_out && contact.penetration.is_finite() && contact.penetration > 0.0 {
        let push = contact.penetration.min(MAX_PUSH_PER_STEP);
        body.x += (n.0 * push) as f64;
        body.y += (n.1 * push) as f64;
    }
    removed
}

/// `HullContacts.TerrainNormal`: downhill on the heightmap, else toward the hull's centre.
fn terrain_normal(
    terrain: &dyn Fn(f32, f32) -> Option<f32>,
    p: (f32, f32),
    body: &HullBody,
    height: f32,
) -> (f32, f32) {
    const D: f32 = 1.0;
    let sample = |x, y| terrain(x, y).filter(|h| h.is_finite()).unwrap_or(height);
    let gx = sample(p.0 + D, p.1) - sample(p.0 - D, p.1);
    let gy = sample(p.0, p.1 + D) - sample(p.0, p.1 - D);
    let down = (-gx, -gy);
    let down_sq = dot(down, down);
    if down_sq.is_finite() && down_sq > 1e-4 {
        if let Some(n) = normalize(down) {
            return n;
        }
    }
    let to_centre = (body.x as f32 - p.0, body.y as f32 - p.1);
    normalize(to_centre).unwrap_or((0.0, 1.0))
}

/// `HullContacts.WallContact`: push-out back along the ray, flipped to face the hull.
fn wall_contact(
    from: HullPoint3,
    to: HullPoint3,
    length: f32,
    fraction: f32,
    normal: HullPoint3,
    kind: HullContactKind,
) -> Option<HullContact> {
    if !fraction.is_finite() || !(0.0..=1.0).contains(&fraction) || !length.is_finite() {
        return None;
    }
    let hit = (
        from.0 + (to.0 - from.0) * fraction,
        from.1 + (to.1 - from.1) * fraction,
        from.2 + (to.2 - from.2) * fraction,
    );
    let inward = (from.0 - to.0, from.1 - to.1);
    let mut n =
        normalize((normal.0, normal.1)).unwrap_or_else(|| normalize(inward).unwrap_or((0.0, 1.0)));
    if dot(n, inward) < 0.0 {
        n = (-n.0, -n.1);
    }
    Some(HullContact {
        point: (hit.0, hit.1),
        z: hit.2,
        normal: n,
        penetration: (1.0 - fraction) * length,
        kind,
        other_bc_id: 0,
    })
}

/// A point in `(x east, y north, z up)` and a static wall raycast callback
/// returning `(fraction, normal)` (`HullContacts.FindStatic`).
pub type HullPoint3 = (f32, f32, f32);
pub type StaticRaycast<'a> = &'a dyn Fn(HullPoint3, HullPoint3) -> Option<(f32, HullPoint3)>;

/// `HullBuoyancy.Volumes.Measure` live bridge over the prefab `buoy*` collision
/// proxies (`PhysShip.buoys`), using `aaemu_physics`'s binary-derived
/// `CalculateBuoyancy` (slot 13) and `CalculateMediumResistance` (slot 14).
/// Returns `(Submersion, capacity)`; zero volume when no buoy proxy is available.
pub fn measure_buoyancy_proxies(
    parts: &[crate::systems::ai::collision::objects::ShapePart],
    body: &HullBody,
    water_density_multiplier: f32,
) -> (Submersion, f64) {
    use crate::systems::ai::collision::models::phys_slot;
    use aaemu_physics::geometry::{primitives::Plane, GeomWorldData};
    use aaemu_physics::math::{Mat33, Quat as PQuat, Vec3 as PVec3};
    if parts.is_empty() || !body.is_finite() {
        return (Submersion::default(), 0.0);
    }
    let roll = f64::from(body.roll);
    let pitch = f64::from(body.pitch);
    let up = V3::new(
        -roll.sin(),
        roll.cos() * pitch.sin(),
        roll.cos() * pitch.cos(),
    );
    let level = body.water_level - body.z;
    let plane = Plane {
        n: PVec3::new(up.x as f32, up.y as f32, up.z as f32),
        origin: PVec3::new(0.0, 0.0, level),
    };
    let mut wet = Submersion::default();
    let mut capacity = 0.0;
    for part in parts {
        let Some(geom) = part.model.slot(phys_slot::DEFAULT) else {
            continue;
        };
        let scale = if part.scale.is_finite() {
            part.scale
        } else {
            1.0
        };
        let q = PQuat::new(part.q.x, part.q.y, part.q.z, part.q.w);
        let gwd = GeomWorldData {
            offset: PVec3::new(part.pos.x * scale, part.pos.y * scale, part.pos.z * scale),
            r: Mat33::from_quat(q),
            scale,
            v: PVec3::new(body.vx, body.vy, body.heave_rate),
            w: PVec3::new(body.pitch_rate, body.roll_rate, body.yaw_rate),
            center_of_mass: PVec3::ZERO,
        };
        let (volume, center) = geom.geom.calculate_buoyancy(&plane, &gwd);
        let (dp, dl) = geom.geom.calculate_medium_resistance(&plane, &gwd);
        if volume.is_finite() && volume > 0.0 {
            let c = V3::new(
                f64::from(center.x),
                f64::from(center.y),
                f64::from(center.z),
            );
            wet.volume += f64::from(volume);
            wet.first_moment = wet.first_moment + c.scale(f64::from(volume));
        }
        wet.drag = wet.drag + V3::new(f64::from(dp.x), f64::from(dp.y), f64::from(dp.z));
        wet.drag_torque =
            wet.drag_torque + V3::new(f64::from(dl.x), f64::from(dl.y), f64::from(dl.z));
        capacity += f64::from(geom.geom.volume()) * f64::from(scale).powi(3);
    }
    let _ = water_density_multiplier;
    (wet, capacity)
}

/// `HullContacts.FindStatic`: keel terrain contacts and three-height side/end
/// static wall rays. `raycast` receives `(from, to)` in `(x, y_north, z_up)` and
/// returns `(fraction, normal)`; `None` skips wall rays.
#[allow(clippy::too_many_arguments)]
pub fn find_static(
    body: &HullBody,
    shape: HullShape,
    outline: &[(f32, f32)],
    terrain: Option<&dyn Fn(f32, f32) -> Option<f32>>,
    raycast: Option<StaticRaycast<'_>>,
    kind: HullContactKind,
    into: &mut Vec<HullContact>,
) {
    if !body.is_finite() {
        return;
    }
    let water = body.water_level;
    let keel = body.z - shape.keel_depth;
    if let Some(terrain) = terrain {
        for &local in outline {
            let p = body.to_world(local.0, local.1);
            if !finite_pair(p) {
                continue;
            }
            let Some(h) = terrain(p.0, p.1).filter(|h| h.is_finite() && *h > keel) else {
                continue;
            };
            into.push(HullContact {
                point: p,
                z: h,
                normal: terrain_normal(terrain, p, body, h),
                penetration: h - keel,
                kind: HullContactKind::Terrain,
                other_bc_id: 0,
            });
        }
    }
    let Some(raycast) = raycast else {
        return;
    };
    let heights = [
        water + 0.2,
        water + shape.freeboard * 0.5,
        water + shape.freeboard,
    ];
    for &local in outline {
        let end_delta = (local.1 - shape.centre_y).abs() - shape.half_length;
        let on_end = end_delta.abs() < 0.01;
        let on_side = local.0 != shape.centre_x;
        if on_end {
            rays(
                body,
                (local.0, shape.centre_y),
                local,
                &heights,
                raycast,
                kind,
                into,
            );
        }
        if on_side {
            rays(
                body,
                (shape.centre_x, local.1),
                local,
                &heights,
                raycast,
                kind,
                into,
            );
        }
    }
}

fn rays(
    body: &HullBody,
    from_local: (f32, f32),
    to_local: (f32, f32),
    heights: &[f32; 3],
    raycast: StaticRaycast<'_>,
    kind: HullContactKind,
    into: &mut Vec<HullContact>,
) {
    let from2 = body.to_world(from_local.0, from_local.1);
    let to2 = body.to_world(to_local.0, to_local.1);
    let length = ((to2.0 - from2.0).powi(2) + (to2.1 - from2.1).powi(2)).sqrt();
    if length < 0.01 || !length.is_finite() || !finite_pair(from2) || !finite_pair(to2) {
        return;
    }
    for &z in heights {
        if !z.is_finite() {
            continue;
        }
        if let Some((fraction, normal)) = raycast((from2.0, from2.1, z), (to2.0, to2.1, z)) {
            if let Some(contact) = wall_contact(
                (from2.0, from2.1, z),
                (to2.0, to2.1, z),
                length,
                fraction,
                normal,
                kind,
            ) {
                into.push(contact);
            }
        }
    }
}

/// `HullContacts.FindPair`: deepest point of `a`'s outline inside `b`'s footprint.
pub fn find_pair(
    a: &HullBody,
    shape_a: HullShape,
    outline_a: &[(f32, f32)],
    b: &HullBody,
    shape_b: HullShape,
    b_bc_id: u32,
) -> Option<HullContact> {
    if !a.is_finite() || !b.is_finite() {
        return None;
    }
    let (bow_b, stb_b) = HullBody::axes(b.yaw);
    let centre_b = b.to_world(shape_b.centre_x, shape_b.centre_y);
    let reach = shape_a.half_length + shape_b.half_length + shape_a.half_width + shape_b.half_width;
    let centre_a = a.to_world(shape_a.centre_x, shape_a.centre_y);
    let (dx, dz) = (centre_a.0 - centre_b.0, centre_a.1 - centre_b.1);
    if dx * dx + dz * dz > reach * reach {
        return None;
    }
    let mut best: Option<HullContact> = None;
    for &local in outline_a {
        let p = a.to_world(local.0, local.1);
        let d = (p.0 - centre_b.0, p.1 - centre_b.1);
        let along = dot(d, bow_b);
        let across = dot(d, stb_b);
        let in_along = shape_b.half_length - along.abs();
        let in_across = shape_b.half_width - across.abs();
        if in_along <= 0.0 || in_across <= 0.0 {
            continue;
        }
        let (depth, normal) = if in_across < in_along {
            let sign = if across == 0.0 { 1.0 } else { across.signum() };
            (in_across, (stb_b.0 * sign, stb_b.1 * sign))
        } else {
            let sign = if along == 0.0 { 1.0 } else { along.signum() };
            (in_along, (bow_b.0 * sign, bow_b.1 * sign))
        };
        if depth.is_finite() && best.is_none_or(|cur| depth > cur.penetration) {
            best = Some(HullContact {
                point: p,
                z: b.water_level,
                normal,
                penetration: depth,
                kind: HullContactKind::Hull,
                other_bc_id: b_bc_id,
            });
        }
    }
    best
}

/// `HullContacts.Centre`.
pub fn centre(body: &HullBody, shape: HullShape) -> (f32, f32, f32) {
    let p = body.to_world(shape.centre_x, shape.centre_y);
    (p.0, p.1, body.z)
}

fn clip_travel(start: f32, travel: f32, min: f32, max: f32) -> Option<(f32, f32)> {
    if travel.abs() < 1e-5 {
        return (start >= min && start <= max).then_some((f32::NEG_INFINITY, f32::INFINITY));
    }
    let first = (min - start) / travel;
    let last = (max - start) / travel;
    let (entry, exit) = (first.min(last), first.max(last));
    (entry <= 1.0 && exit >= 0.0).then_some((entry, exit))
}

fn obb_radius(shape: HullShape, bow: (f32, f32), side: (f32, f32), axis: (f32, f32)) -> f32 {
    shape.half_length * dot(bow, axis).abs() + shape.half_width * dot(side, axis).abs()
}

/// `HullContacts.SweepPair`: swept OBB + vertical-interval intersection between two substeps.
#[allow(clippy::too_many_arguments)]
pub fn sweep_pair(
    a: &HullBody,
    shape_a: HullShape,
    start_a: (f32, f32, f32),
    b: &HullBody,
    shape_b: HullShape,
    start_b: (f32, f32, f32),
    b_bc_id: u32,
) -> Option<(HullContact, f32)> {
    if !a.is_finite()
        || !b.is_finite()
        || !finite_pair((start_a.0, start_a.1))
        || !finite_pair((start_b.0, start_b.1))
        || !start_a.2.is_finite()
        || !start_b.2.is_finite()
    {
        return None;
    }
    let (height_entry, mut exit) = clip_travel(
        start_a.2 - start_b.2,
        a.z - b.z - (start_a.2 - start_b.2),
        -shape_a.freeboard - shape_b.keel_depth,
        shape_a.keel_depth + shape_b.freeboard,
    )?;
    exit = exit.min(1.0);

    let to_a = a.to_world(shape_a.centre_x, shape_a.centre_y);
    let to_b = b.to_world(shape_b.centre_x, shape_b.centre_y);
    let start = (start_a.0 - start_b.0, start_a.1 - start_b.1);
    let end = (to_a.0 - to_b.0, to_a.1 - to_b.1);
    let travel = (end.0 - start.0, end.1 - start.1);
    let reach = shape_a.half_length
        + shape_a.half_width
        + shape_b.half_length
        + shape_b.half_width
        + (travel.0 * travel.0 + travel.1 * travel.1).sqrt();
    if start.0 * start.0 + start.1 * start.1 > reach * reach {
        return None;
    }

    let (bow_a, side_a) = HullBody::axes(a.yaw);
    let (bow_b, side_b) = HullBody::axes(b.yaw);
    let axes = [bow_a, side_a, bow_b, side_b];
    let mut planar_entry = f32::NEG_INFINITY;
    let mut entry_normal = (0.0f32, 0.0f32);
    for &axis in &axes {
        let radius =
            obb_radius(shape_a, bow_a, side_a, axis) + obb_radius(shape_b, bow_b, side_b, axis);
        let start_distance = dot(start, axis);
        let shift = dot(travel, axis);
        let (enters, leaves) = clip_travel(start_distance, shift, -radius, radius)?;
        if enters > planar_entry {
            planar_entry = enters;
            entry_normal = if shift > 0.0 {
                (-axis.0, -axis.1)
            } else {
                axis
            };
        }
        exit = exit.min(leaves);
        if planar_entry.max(height_entry) > exit || exit < 0.0 {
            return None;
        }
    }

    let entry = planar_entry.max(height_entry);
    if entry < 0.0 && exit < 1.0 {
        return None;
    }
    let fraction = if entry >= 0.0 { entry } else { 1.0 };
    let mut normal = entry_normal;
    let mut penetration = 0.0;
    let hit_a = (
        start_a.0 + (to_a.0 - start_a.0) * fraction,
        start_a.1 + (to_a.1 - start_a.1) * fraction,
    );
    let hit_b = (
        start_b.0 + (to_b.0 - start_b.0) * fraction,
        start_b.1 + (to_b.1 - start_b.1) * fraction,
    );
    if planar_entry < 0.0 || height_entry > planar_entry {
        penetration = f32::INFINITY;
        for &axis in &axes {
            let radius =
                obb_radius(shape_a, bow_a, side_a, axis) + obb_radius(shape_b, bow_b, side_b, axis);
            let d = (hit_a.0 - hit_b.0, hit_a.1 - hit_b.1);
            let distance = dot(d, axis);
            let depth = radius - distance.abs();
            if depth < penetration {
                penetration = depth;
                let forward = distance < 0.0 || (distance == 0.0 && dot(travel, axis) > 0.0);
                normal = if forward { (-axis.0, -axis.1) } else { axis };
            }
        }
        if penetration <= 0.0 || !penetration.is_finite() {
            return None;
        }
    }
    let tangent = (-normal.1, normal.0);
    let u_a = dot(hit_a, tangent);
    let u_b = dot(hit_b, tangent);
    let r_a = obb_radius(shape_a, bow_a, side_a, tangent);
    let r_b = obb_radius(shape_b, bow_b, side_b, tangent);
    let tangent_midpoint = ((u_a - r_a).max(u_b - r_b) + (u_a + r_a).min(u_b + r_b)) * 0.5;
    let plane = dot(hit_b, normal) + obb_radius(shape_b, bow_b, side_b, normal);
    let point = (
        normal.0 * plane + tangent.0 * tangent_midpoint,
        normal.1 * plane + tangent.1 * tangent_midpoint,
    );
    let z_a = start_a.2 + (a.z - start_a.2) * fraction;
    let z_b = start_b.2 + (b.z - start_b.2) * fraction;
    let floor = (z_a - shape_a.keel_depth).max(z_b - shape_b.keel_depth);
    let ceiling = (z_a + shape_a.freeboard).min(z_b + shape_b.freeboard);
    let contact_z = b.water_level.clamp(floor, floor.max(ceiling));
    Some((
        HullContact {
            point,
            z: contact_z,
            normal,
            penetration,
            kind: HullContactKind::Hull,
            other_bc_id: b_bc_id,
        },
        fraction,
    ))
}

/// `FittedHullPhysics.MoveBackToContact`: rewinds a hull to the swept contact fraction.
fn move_back_to_contact(
    body: &mut HullBody,
    shape: HullShape,
    start: (f32, f32, f32),
    fraction: f32,
) {
    if !fraction.is_finite() || !(0.0..=1.0).contains(&fraction) || !body.is_finite() {
        return;
    }
    let cur = centre(body, shape);
    let k = 1.0 - fraction;
    body.x += ((start.0 - cur.0) * k) as f64;
    body.y += ((start.1 - cur.1) * k) as f64;
}

/// `HullContacts.ClosingSpeed` (m/s, positive when closing).
pub fn closing_speed(a: &HullBody, b: &HullBody, contact: &HullContact) -> f32 {
    if !a.is_finite()
        || !b.is_finite()
        || !finite_pair(contact.normal)
        || !finite_pair(contact.point)
    {
        return 0.0;
    }
    let ra = (contact.point.0 - a.x as f32, contact.point.1 - a.y as f32);
    let rb = (contact.point.0 - b.x as f32, contact.point.1 - b.y as f32);
    let va = (a.vx - a.yaw_rate * ra.1, a.vy + a.yaw_rate * ra.0);
    let vb = (b.vx - b.yaw_rate * rb.1, b.vy + b.yaw_rate * rb.0);
    -dot((va.0 - vb.0, va.1 - vb.1), contact.normal)
}

/// `HullContacts.ResolvePair`: inelastic two-body (or immovable `b`) impulse, then push-out.
#[allow(clippy::too_many_arguments)]
pub fn resolve_pair(
    a: &mut HullBody,
    shape_a: HullShape,
    mass_a: f32,
    b: &mut HullBody,
    shape_b: HullShape,
    mass_b: f32,
    b_moves: bool,
    contact: &HullContact,
) -> f32 {
    if !a.is_finite() || !b.is_finite() || !finite_pair(contact.normal) {
        return 0.0;
    }
    let Some(n) = normalize(contact.normal) else {
        return 0.0;
    };
    let ia = inertia(shape_a, mass_a);
    if ia <= 1e-6 || mass_a <= 0.0 {
        return 0.0;
    }
    let ib = if b_moves {
        inertia(shape_b, mass_b)
    } else {
        0.0
    };
    if b_moves && (ib <= 1e-6 || mass_b <= 0.0) {
        return 0.0;
    }
    let ra = (contact.point.0 - a.x as f32, contact.point.1 - a.y as f32);
    let rb = (contact.point.0 - b.x as f32, contact.point.1 - b.y as f32);
    let va = (a.vx - a.yaw_rate * ra.1, a.vy + a.yaw_rate * ra.0);
    let vb = if b_moves {
        (b.vx - b.yaw_rate * rb.1, b.vy + b.yaw_rate * rb.0)
    } else {
        (0.0, 0.0)
    };
    let vn = dot((va.0 - vb.0, va.1 - vb.1), n);
    let mut removed = 0.0;
    if vn < 0.0 {
        let rna = cross(ra, n);
        let rnb = cross(rb, n);
        let denom = 1.0 / mass_a
            + rna * rna / ia
            + if b_moves {
                1.0 / mass_b + rnb * rnb / ib
            } else {
                0.0
            };
        let j = -vn / denom;
        a.set_world_velocity(a.vx + n.0 * j / mass_a, a.vy + n.1 * j / mass_a);
        a.set_yaw_rate(a.yaw_rate + rna * j / ia);
        if b_moves {
            b.set_world_velocity(b.vx - n.0 * j / mass_b, b.vy - n.1 * j / mass_b);
            b.set_yaw_rate(b.yaw_rate - rnb * j / ib);
        }
        removed = -vn;
    }
    if contact.penetration.is_finite() && contact.penetration > 0.0 {
        let push = contact.penetration.min(MAX_PUSH_PER_STEP);
        let share = if b_moves { 0.5 } else { 1.0 };
        a.x += (n.0 * push * share) as f64;
        a.y += (n.1 * push * share) as f64;
        if b_moves {
            b.x -= (n.0 * push * share) as f64;
            b.y -= (n.1 * push * share) as f64;
        }
    }
    removed
}

/// `HullCollisionWindow`: the hardest contact of a hull in the current report window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HullCollisionWindow {
    pub point: (f32, f32),
    pub z: f32,
    pub own_part: u8,
    pub source_bc_id: u32,
    pub source_part: u8,
    pub source_mass: f32,
    pub impact: f32,
    pub kind: HullContactKind,
    pub other_bc_id: u32,
}

/// `FittedHullPhysics.Note`: keeps only the hardest contact of the window.
pub fn note(
    window: &mut Option<HullCollisionWindow>,
    contact: HullContact,
    impact: f32,
    own_part: u8,
    source_bc_id: u32,
    source_part: u8,
    source_mass: f32,
) {
    if !impact.is_finite() || impact <= 0.0 {
        return;
    }
    if window.is_some_and(|cur| impact <= cur.impact) {
        return;
    }
    *window = Some(HullCollisionWindow {
        point: contact.point,
        z: contact.z,
        own_part,
        source_bc_id,
        source_part,
        source_mass,
        impact,
        kind: contact.kind,
        other_bc_id: contact.other_bc_id,
    });
}

/// One simulated fitted hull (`FittedHullPhysics.Hull`).
#[derive(Debug, Clone)]
pub struct FittedHull {
    pub bc_id: u32,
    pub body: HullBody,
    pub shape: HullShape,
    pub mass: f32,
    /// `SlaveTemplate.SlaveCollisionDamageId` (3.5 `slave_collision_damages`).
    pub desc_id: Option<u32>,
    pub active: bool,
    pub held: bool,
    pub resting: bool,
    pub simulated_to_ms: i64,
    /// `Hull.SubstepStart`: position at the start of the current swept substep.
    pub substep_start: Option<(f32, f32, f32)>,
    pub window: Option<HullCollisionWindow>,
}

/// `FittedHullPhysics`: hold/pause, pair contact detection and impulse resolution,
/// `SetHeld`, and delivery of authoritative Formula 28 damage via `HullDamageData`.
#[derive(Debug, Default)]
pub struct FittedHullPhysics {
    hulls: Vec<FittedHull>,
    contact_steps: u64,
    next_flush_ms: Option<i64>,
}

impl FittedHullPhysics {
    pub fn add(&mut self, bc_id: u32, body: HullBody, shape: HullShape, mass: f32, now_ms: i64) {
        if !body.is_finite() || !mass.is_finite() || mass <= 0.0 {
            return;
        }
        self.hulls.retain(|h| h.bc_id != bc_id);
        self.hulls.push(FittedHull {
            bc_id,
            body,
            shape,
            mass,
            desc_id: None,
            active: true,
            held: false,
            resting: false,
            simulated_to_ms: now_ms,
            substep_start: None,
            window: None,
        });
    }

    /// Replaces a hull's body/shape/mass for the next tick without discarding its
    /// contact window, `desc_id` or hold state (`PhysicsManager` calls `AddShip` once
    /// per hull, then refreshes state in place).
    pub fn update_or_add(
        &mut self,
        bc_id: u32,
        body: HullBody,
        shape: HullShape,
        mass: f32,
        now_ms: i64,
    ) {
        if !body.is_finite() || !mass.is_finite() || mass <= 0.0 {
            return;
        }
        if let Some(hull) = self.get_mut(bc_id) {
            hull.body = body;
            hull.shape = shape;
            hull.mass = mass;
            hull.simulated_to_ms = now_ms;
        } else {
            self.add(bc_id, body, shape, mass, now_ms);
        }
    }

    pub fn remove(&mut self, bc_id: u32) {
        self.hulls.retain(|h| h.bc_id != bc_id);
    }

    pub fn set_desc_id(&mut self, bc_id: u32, desc_id: Option<u32>) {
        if let Some(hull) = self.get_mut(bc_id) {
            hull.desc_id = desc_id;
        }
    }

    pub fn get(&self, bc_id: u32) -> Option<&FittedHull> {
        self.hulls.iter().find(|h| h.bc_id == bc_id)
    }

    pub fn get_mut(&mut self, bc_id: u32) -> Option<&mut FittedHull> {
        self.hulls.iter_mut().find(|h| h.bc_id == bc_id)
    }

    pub fn contact_steps(&self) -> u64 {
        self.contact_steps
    }

    /// `FittedHullPhysics.SetHeld`: idempotent hold that pauses simulation and
    /// clears the contact window.
    pub fn set_held(&mut self, bc_id: u32, held: bool, now_ms: i64) {
        if let Some(hull) = self.get_mut(bc_id) {
            if hull.held == held {
                return;
            }
            hull.held = held;
            // C# `SetHeld(true)` deactivates; releasing after geometry is ready resumes
            // (`PhysicsManager` pairs `SetHeld(false)` with `Activate`).
            hull.active = !held;
            hull.simulated_to_ms = now_ms;
            hull.window = None;
        }
    }

    /// Releases hulls waiting for geometry once their collision geometry is ready
    /// (`PhysicsManager._waitingForGeometry`).
    pub fn release_waiting_for_geometry(
        &mut self,
        waiting: &mut HashSet<u32>,
        now_ms: i64,
        ready: impl Fn(u32) -> bool,
    ) {
        waiting.retain(|&id| {
            if !ready(id) {
                return true;
            }
            self.set_held(id, false, now_ms);
            false
        });
    }

    /// `FittedHullPhysics.CollidePairs` + `TakeCollisionWindow`: sweep/overlap
    /// all eligible pairs, resolve impulses and record the hardest contact per hull.
    pub fn collide_pairs(&mut self, frame: Option<i64>) {
        let outline: Vec<Vec<(f32, f32)>> = self.hulls.iter().map(|h| outline(h.shape)).collect();
        for i in 0..self.hulls.len() {
            for j in (i + 1)..self.hulls.len() {
                if self.hulls[i].held || self.hulls[j].held {
                    continue;
                }
                let (ia, ib) = if !self.hulls[i].active {
                    (j, i)
                } else {
                    (i, j)
                };
                if !self.hulls[ia].active {
                    continue;
                }
                let shape_a = self.hulls[ia].shape;
                let shape_b = self.hulls[ib].shape;
                let (ha, hb) = two_hulls(&mut self.hulls, ia, ib);
                let start_a = ha
                    .substep_start
                    .unwrap_or_else(|| centre(&ha.body, shape_a));
                let start_b = hb
                    .substep_start
                    .unwrap_or_else(|| centre(&hb.body, shape_b));
                let hit = if frame.is_some() {
                    sweep_pair(
                        &ha.body, shape_a, start_a, &hb.body, shape_b, start_b, hb.bc_id,
                    )
                } else {
                    find_pair(&ha.body, shape_a, &outline[ia], &hb.body, shape_b, hb.bc_id)
                        .map(|c| (c, 1.0))
                };
                let Some((contact, fraction)) = hit else {
                    continue;
                };
                if fraction < 1.0 {
                    move_back_to_contact(&mut ha.body, shape_a, start_a, fraction);
                    move_back_to_contact(&mut hb.body, shape_b, start_b, fraction);
                }
                let b_moves = hb.active;
                if hb.resting && closing_speed(&ha.body, &hb.body, &contact) > SETTLED_SPEED {
                    hb.resting = false;
                }
                self.contact_steps += 1;
                let mass_b = if b_moves { hb.mass } else { STATIC_SOURCE_MASS };
                let removed = resolve_pair(
                    &mut ha.body,
                    shape_a,
                    ha.mass,
                    &mut hb.body,
                    shape_b,
                    hb.mass,
                    b_moves,
                    &contact,
                );
                let part_a = shape_a.part(
                    ha.body.yaw,
                    ha.body.x as f32,
                    ha.body.y as f32,
                    contact.point.0,
                    contact.point.1,
                    false,
                );
                let source_bc_id = hb.bc_id;
                note(
                    &mut ha.window,
                    contact,
                    removed,
                    part_a,
                    source_bc_id,
                    0,
                    mass_b,
                );
            }
        }
    }

    /// `FittedHullPhysics.Collide`: one hull's static contacts (keel terrain + side
    /// wall rays), impulses for every contact and push-out from the deepest wall.
    #[allow(clippy::too_many_arguments)]
    pub fn collide_static(
        &mut self,
        bc_id: u32,
        terrain: Option<&dyn Fn(f32, f32) -> Option<f32>>,
        raycast: Option<StaticRaycast<'_>>,
        kind: HullContactKind,
    ) {
        let Some(mut hull) = self.get(bc_id).cloned() else {
            return;
        };
        let pts = outline(hull.shape);
        let mut contacts = Vec::new();
        find_static(
            &hull.body,
            hull.shape,
            &pts,
            terrain,
            raycast,
            kind,
            &mut contacts,
        );
        if contacts.is_empty() {
            return;
        }
        self.contact_steps += 1;
        contacts.sort_by(|a, b| {
            b.penetration
                .partial_cmp(&a.penetration)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut deepest_wall: Option<HullContact> = None;
        for contact in &contacts {
            if contact.kind != HullContactKind::Terrain && deepest_wall.is_none() {
                deepest_wall = Some(*contact);
            }
            let removed = resolve_static(&mut hull.body, hull.shape, hull.mass, *contact, false);
            let part = hull.shape.part(
                hull.body.yaw,
                hull.body.x as f32,
                hull.body.y as f32,
                contact.point.0,
                contact.point.1,
                contact.kind == HullContactKind::Terrain,
            );
            note(
                &mut hull.window,
                *contact,
                removed,
                part,
                0,
                0,
                STATIC_SOURCE_MASS,
            );
        }
        if let Some(wall) = deepest_wall {
            let push = wall.penetration.min(MAX_PUSH_PER_STEP);
            hull.body.x += f64::from(wall.normal.0 * push);
            hull.body.y += f64::from(wall.normal.1 * push);
        }
        if let Some(target) = self.get_mut(bc_id) {
            target.body = hull.body;
            target.window = hull.window;
        }
    }

    /// `FittedHullPhysics.TakeCollisionWindow`.
    pub fn take_collision_window(&mut self, bc_id: u32) -> Option<HullCollisionWindow> {
        self.get_mut(bc_id).and_then(|h| h.window.take())
    }

    pub fn ids(&self) -> Vec<u32> {
        self.hulls.iter().map(|h| h.bc_id).collect()
    }

    /// `HullCollisionReporter.Flush` + `PhysicsManager.ReportCollision`:
    /// on the 500 ms grid, deliver rounded formula-28 HP damage for the hardest
    /// contact of each hull. `zone_enabled` mirrors `ZoneGroup.EnablePhysicsCollisionDamage`
    /// (returning `None` for an unknown zone means damage is allowed).
    pub fn flush_damage(
        &mut self,
        now_ms: i64,
        damage_data: &HullDamageData,
        zone_enabled: impl Fn(u32) -> Option<bool>,
        was_in_contact: &mut HashSet<u32>,
        out: &mut Vec<(u32, i32)>,
    ) {
        let next = self
            .next_flush_ms
            .get_or_insert(now_ms - now_ms.rem_euclid(REPORT_INTERVAL_MS) + REPORT_INTERVAL_MS);
        if now_ms < *next {
            return;
        }
        *next += REPORT_INTERVAL_MS;
        if *next <= now_ms {
            *next = now_ms - now_ms.rem_euclid(REPORT_INTERVAL_MS) + REPORT_INTERVAL_MS;
        }
        for hull in self.hulls.iter_mut() {
            let Some(window) = hull.window.take() else {
                was_in_contact.remove(&hull.bc_id);
                continue;
            };
            let continued = was_in_contact.contains(&hull.bc_id);
            let impact = reported_impact(continued, true, window.impact);
            if impact.is_finite() && impact > 0.0 {
                let dmg = damage_data.impact_damage(
                    zone_enabled(hull.bc_id),
                    hull.desc_id,
                    window.own_part,
                    impact,
                    hull.mass,
                    None,
                    100.0,
                    100.0,
                );
                if dmg > 0 {
                    out.push((hull.bc_id, dmg));
                }
            }
            was_in_contact.insert(hull.bc_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::hull_damage::{
        PART_BOTTOM, PART_FRONT, PART_REAR, PART_SIDE, REFERENCE_SIZE,
    };
    use super::*;

    fn shape() -> HullShape {
        HullShape::from_authored_size(REFERENCE_SIZE.0, REFERENCE_SIZE.1)
    }

    fn data() -> HullDamageData {
        HullDamageData::default()
    }

    #[test]
    fn outline_is_bounded_and_inertia_rejects_invalid_mass() {
        let s = shape();
        let pts = outline(s);
        assert_eq!(pts.len(), 44);
        assert!(pts.iter().all(|p| finite_pair(*p)));
        // Hostile authored size cannot trigger unbounded allocation.
        let huge = HullShape::from_authored_size(f32::MAX, f32::MAX);
        assert!(
            outline(huge).len()
                <= (MAX_OUTLINE_SAMPLES_PER_AXIS + 1) * 3 + (MAX_OUTLINE_SAMPLES_PER_AXIS - 1) * 2
        );
        assert!(outline(HullShape {
            half_width: f32::NAN,
            ..s
        })
        .is_empty());
        assert_eq!(inertia(s, 0.0), 0.0);
        assert_eq!(inertia(s, f32::NAN), 0.0);
        assert!(inertia(s, 10_000.0) > 0.0);
    }

    #[test]
    fn sweep_pair_finds_bow_into_broadside_and_resolves_two_sided() {
        let s = shape();
        let pts = outline(s);
        // A (bow +Z at yaw 0) advances into B (side-on at yaw PI/2).
        let mut a = HullBody::new(0.0, -40.0, 100.0, 0.0, 100.0);
        let mut b = HullBody::new(0.0, 0.0, 100.0, std::f32::consts::FRAC_PI_2, 100.0);
        a.set_world_velocity(0.0, 6.0);
        let start_a = centre(&a, s);
        let start_b = centre(&b, s);
        a.y = -10.0;
        let (contact, fraction) =
            sweep_pair(&a, s, start_a, &b, s, start_b, 42).expect("swept OBB contact");
        assert!((0.0..=1.0).contains(&fraction));
        assert_eq!(contact.kind, HullContactKind::Hull);
        assert_eq!(contact.other_bc_id, 42);
        assert!(closing_speed(&a, &b, &contact) > 0.0);
        let part_a = s.part(
            a.yaw,
            a.x as f32,
            a.y as f32,
            contact.point.0,
            contact.point.1,
            false,
        );
        let part_b = s.part(
            b.yaw,
            b.x as f32,
            b.y as f32,
            contact.point.0,
            contact.point.1,
            false,
        );
        assert_eq!(part_a, PART_FRONT);
        assert_eq!(part_b, PART_SIDE);
        let removed = resolve_pair(&mut a, s, 10_000.0, &mut b, s, 10_000.0, true, &contact);
        assert!(removed > 0.0);
        assert!(a.vy < 6.0, "rammer slowed");
        assert!(
            b.vx != 0.0 || b.yaw_rate != 0.0,
            "struck hull received impulse"
        );
        assert!(a.is_finite() && b.is_finite());
        // Overlap fallback agrees when the hulls are already intersecting.
        assert!(find_pair(&a, s, &pts, &b, s, 42).is_some());
    }

    #[test]
    fn resolve_static_uses_wall_and_terrain_friction_and_caps_push() {
        let s = shape();
        let mut body = HullBody::new(0.0, 0.0, 100.0, 0.0, 100.0);
        body.set_world_velocity(-3.0, 20.0);
        let wall = HullContact {
            point: (4.0, 0.0),
            z: 100.0,
            normal: (1.0, 0.0),
            penetration: 5.0,
            kind: HullContactKind::Brush,
            other_bc_id: 0,
        };
        let removed = resolve_static(&mut body, s, 10_000.0, wall, true);
        assert!(removed > 0.0);
        assert!(body.vx >= 0.0, "wall removes inward velocity");
        assert!((body.x - 0.5).abs() < 1e-5, "MaxPushPerStep caps push-out");
        assert!(
            body.vy.abs() > 0.0 && body.vy < 20.0,
            "WallFriction=0.6 damps sliding"
        );
        // Terrain friction (1.0) damps sliding more strongly than wall friction.
        let mut body_t = HullBody::new(0.0, 0.0, 100.0, 0.0, 100.0);
        body_t.set_world_velocity(-3.0, 20.0);
        let ground = HullContact {
            kind: HullContactKind::Terrain,
            ..wall
        };
        resolve_static(&mut body_t, s, 10_000.0, ground, false);
        assert!(body_t.vy.abs() < body.vy.abs());
        // Degenerate contacts fail closed.
        let mut bad = HullBody::new(f64::NAN, 0.0, 100.0, 0.0, 100.0);
        assert_eq!(resolve_static(&mut bad, s, 10_000.0, wall, true), 0.0);
    }

    #[test]
    fn set_held_is_idempotent_and_blocks_collisions_until_geometry_is_ready() {
        let s = shape();
        let mut engine = FittedHullPhysics::default();
        engine.add(
            1,
            HullBody::new(0.0, 0.0, 100.0, 0.0, 100.0),
            s,
            10_000.0,
            0,
        );
        engine.add(
            2,
            HullBody::new(0.0, 0.0, 100.0, 0.0, 100.0),
            s,
            10_000.0,
            0,
        );
        let mut waiting = HashSet::from([1]);
        engine.set_held(1, true, 100);
        assert!(engine.get(1).unwrap().held);
        assert_eq!(engine.get(1).unwrap().simulated_to_ms, 100);
        engine.set_held(1, true, 200);
        assert_eq!(engine.get(1).unwrap().simulated_to_ms, 100, "idempotent");
        engine.collide_pairs(None);
        assert_eq!(engine.contact_steps(), 0, "held hull does not collide");
        engine.release_waiting_for_geometry(&mut waiting, 300, |id| id == 1);
        assert!(waiting.is_empty());
        assert!(!engine.get(1).unwrap().held);
        engine.collide_pairs(None);
        assert!(engine.contact_steps() > 0);
    }

    #[test]
    fn collision_reporter_flushes_on_500ms_grid_with_kernel_damage_and_peace_gate() {
        let s = shape();
        let mut engine = FittedHullPhysics::default();
        let mut a = HullBody::new(0.0, -40.0, 100.0, 0.0, 100.0);
        a.set_world_velocity(0.0, 6.0);
        engine.add(1, a, s, 10_000.0, 0);
        engine.add(
            2,
            HullBody::new(0.0, 0.0, 100.0, 0.0, 100.0),
            s,
            10_000.0,
            0,
        );
        assert!(engine.get(1).unwrap().window.is_none());
        // Swept contact: A advanced from -40 to -12 this substep.
        engine.get_mut(1).unwrap().substep_start = Some(centre(&engine.get(1).unwrap().body, s));
        engine.get_mut(1).unwrap().body.y = -12.0;
        engine.collide_pairs(Some(1));
        let window = engine.take_collision_window(1).expect("collision window");
        assert_eq!(window.own_part, PART_FRONT);
        assert!(window.impact > 0.0);
        // Restore the window to exercise flush_damage.
        engine.get_mut(1).unwrap().window = Some(window);
        let mut in_contact = HashSet::new();
        let mut out = Vec::new();
        engine.flush_damage(100, &data(), |_| None, &mut in_contact, &mut out);
        assert!(out.is_empty(), "before the 500 ms grid boundary");
        engine.flush_damage(500, &data(), |_| None, &mut in_contact, &mut out);
        assert_eq!(out.len(), 1);
        assert!(out[0].1 > 0);
        let damage = out[0].1;
        // Peaceful zone group suppresses hull collision damage.
        let mut out_peace = Vec::new();
        engine.get_mut(1).unwrap().window = Some(HullCollisionWindow {
            point: (0.0, -4.0),
            z: 100.0,
            own_part: PART_FRONT,
            source_bc_id: 2,
            source_part: PART_SIDE,
            source_mass: 10_000.0,
            impact: 6.0,
            kind: HullContactKind::Hull,
            other_bc_id: 2,
        });
        engine.flush_damage(
            1000,
            &data(),
            |_| Some(false),
            &mut in_contact,
            &mut out_peace,
        );
        assert!(out_peace.is_empty());
        assert!(in_contact.contains(&1));
        // Without authored descriptors all parts use gain 1.0 (authored part gains are
        // verified in the compact-data integration test).
        let d = data();
        let front = d.impact_damage(None, None, PART_FRONT, 6.0, 10_000.0, None, 100.0, 100.0);
        let rear = d.impact_damage(None, None, PART_REAR, 6.0, 10_000.0, None, 100.0, 100.0);
        let bottom = d.impact_damage(None, None, PART_BOTTOM, 6.0, 10_000.0, None, 100.0, 100.0);
        assert!(damage > 0);
        assert_eq!(front, rear);
        assert_eq!(rear, bottom);
    }

    #[test]
    fn hull_model_selection_and_fitted_drive_heave_and_tilt() {
        let params = |model_id, mass, reverse| HullShipParams {
            model_id,
            mass,
            reverse_velocity: reverse,
            water_resistance: 0.5,
            water_damping: 2.0,
            mass_box: (4.0, 8.0, 2.5),
        };
        let m3 = HullModel::for_ship(params(3, 15_000.0, 5.0));
        assert_eq!(m3.fitted_ship_model, 3);
        assert_eq!(m3.thrust_at_rest, 5.7606);
        assert_eq!(m3.draft, 0.413);
        let m6 = HullModel::for_ship(params(6, 45_000.0, 3.0));
        assert_eq!(m6.fitted_ship_model, 6);
        assert_eq!(m6.draft, -0.434);
        assert_eq!(m6.reverse_speed_limit, 3.0);
        assert_eq!(
            HullModel::for_ship(params(999, 44_000.0, -1.0)).fitted_ship_model,
            6
        );
        assert_eq!(
            HullModel::for_ship(params(999, f32::NAN, -1.0)).fitted_ship_model,
            3
        );

        let s = shape();
        let mut body = HullBody::new(0.0, 0.0, 100.0 - m3.draft, 0.0, 100.0);
        body.helm_throttle = 1.0;
        for _ in 0..300 {
            body.step_fitted(&m3, s.keel_depth, HullModel::STEP_SECONDS, false);
        }
        let (surge, _) = body.surge_sway();
        assert!(
            surge > 8.0 && surge <= MAX_HULL_SPEED,
            "fitted drive accelerates"
        );
        assert!(body.rpm > 0.0 && body.is_finite());
        assert!(body.y > 0.0, "bow +Z advanced north");
        assert!(body.pitch.abs() <= HullModel::MAX_TILT && body.roll.abs() <= HullModel::MAX_TILT);
        body.helm_throttle = -1.0;
        for _ in 0..600 {
            body.step_fitted(&m3, s.keel_depth, HullModel::STEP_SECONDS, false);
        }
        assert!(body.surge_sway().0 < 0.0, "astern thrust reverses surge");
        let before = body.clone();
        body.step_fitted(&m3, s.keel_depth, f32::NAN, false);
        assert_eq!(body, before);

        let mut heave = HullBody::new(0.0, 0.0, 90.0, 0.0, 100.0);
        for _ in 0..300 {
            heave.step_fitted(&m3, s.keel_depth, HullModel::STEP_SECONDS, false);
        }
        assert!(
            (heave.z - (100.0 - m3.draft)).abs() < 0.15,
            "heave settles at waterline"
        );
        heave.ground_height = Some(98.0);
        heave.z = 95.0;
        heave.step_fitted(&m3, s.keel_depth, HullModel::STEP_SECONDS, false);
        assert!(heave.z >= 98.0 + s.keel_depth);
    }

    #[test]
    fn step_water_applies_measured_buoyancy_and_fails_closed_on_invalid_input() {
        let params = HullShipParams {
            model_id: 3,
            mass: 15_000.0,
            reverse_velocity: 5.0,
            water_resistance: 0.5,
            water_damping: 2.0,
            mass_box: (4.0, 8.0, 2.5),
        };
        let model = HullModel::for_ship(params);
        let mut body = HullBody::new(0.0, 0.0, 99.0, 0.0, 100.0);
        let dry = Submersion::default();
        body.step_water(&model, dry, 64.0, 1000.0, 0.78, 1.0 / 30.0, false);
        assert_eq!(body.heave_rate, 0.0);

        // Neutral buoyancy: displaced mass equals hull mass -> no vertical acceleration.
        let neutral = Submersion {
            volume: 15.0,
            ..Submersion::default()
        };
        body.step_water(&model, neutral, 15.0, 1000.0, 0.78, 1.0 / 30.0, false);
        assert!(body.heave_rate.abs() < 1e-4);

        // Positive excess buoyancy lifts the hull with finite clamped rates.
        let buoyant = Submersion {
            volume: 30.0,
            first_moment: V3::new(0.0, 0.0, 10.0),
            drag: V3::new(0.0, 0.0, -100.0),
            drag_torque: V3::new(1.0, 0.0, 0.0),
        };
        let before = body.clone();
        body.step_water(&model, buoyant, 30.0, 1000.0, 0.78, 1.0 / 30.0, false);
        assert!(body.heave_rate > 0.0 && body.z > before.z);
        assert!(body.is_finite() && body.pitch.abs() <= HullModel::MAX_TILT);
        let z = body.z;
        body.step_water(&model, buoyant, 30.0, f64::NAN, 0.78, 1.0 / 30.0, false);
        assert_eq!(body.z, z, "NaN density must not advance state");
        assert_eq!(
            measure_buoyancy_proxies(&[], &body, 1.0),
            (Submersion::default(), 0.0)
        );
    }

    #[test]
    fn find_static_and_collide_static_resolve_keel_and_wall_rays() {
        let s = shape();
        let mut body = HullBody::new(0.0, 0.0, 100.0, 0.0, 100.0);
        let pts = outline(s);
        let terrain = |x: f32, _y: f32| -> Option<f32> { Some(99.5 + x.max(0.0) * 0.2) };
        let mut contacts = Vec::new();
        find_static(
            &body,
            s,
            &pts,
            Some(&terrain),
            None,
            HullContactKind::Terrain,
            &mut contacts,
        );
        assert!(!contacts.is_empty());
        assert!(contacts.iter().all(|c| c.kind == HullContactKind::Terrain));
        let rising = contacts
            .iter()
            .find(|c| c.point.0 > 0.0)
            .expect("rising shore contact");
        assert_eq!(rising.normal.0.signum(), -1.0, "downhill normal");
        let flat = |_x: f32, _y: f32| -> Option<f32> { Some(99.5) };
        let mut flat_contacts = Vec::new();
        find_static(
            &body,
            s,
            &pts,
            Some(&flat),
            None,
            HullContactKind::Terrain,
            &mut flat_contacts,
        );
        assert!(!flat_contacts.is_empty());
        assert!(flat_contacts
            .iter()
            .all(|c| c.normal.0.is_finite() && c.normal.1.is_finite()));

        let wall = |from: HullPoint3, to: HullPoint3| -> Option<(f32, HullPoint3)> {
            if !from.0.is_finite() || !to.0.is_finite() {
                return None;
            }
            (from.0 >= 0.0 && to.0 > from.0).then_some((0.5, (-1.0, 0.0, 0.0)))
        };
        body.set_world_velocity(-4.0, 2.0);
        let mut wall_contacts = Vec::new();
        find_static(
            &body,
            s,
            &pts,
            None,
            Some(&wall),
            HullContactKind::Brush,
            &mut wall_contacts,
        );
        assert!(!wall_contacts.is_empty());
        assert!(wall_contacts
            .iter()
            .all(|c| c.kind == HullContactKind::Brush && c.penetration > 0.0));

        let mut engine = FittedHullPhysics::default();
        engine.add(1, body, s, 10_000.0, 0);
        engine.collide_static(1, Some(&terrain), Some(&wall), HullContactKind::Brush);
        assert!(engine.contact_steps() > 0);
        let window = engine
            .take_collision_window(1)
            .expect("static contact window");
        assert_eq!(window.source_mass, STATIC_SOURCE_MASS);
        assert!(window.impact > 0.0);
    }

    #[test]
    fn degenerate_inputs_do_not_panic() {
        let s = shape();
        let mut engine = FittedHullPhysics::default();
        engine.add(
            1,
            HullBody::new(f64::NAN, 0.0, 0.0, f32::NAN, 100.0),
            s,
            0.0,
            0,
        );
        assert!(engine.get(1).is_none(), "invalid hull rejected");
        let mut engine = FittedHullPhysics::default();
        engine.add(1, HullBody::new(0.0, 0.0, 100.0, 0.0, 100.0), s, -1.0, 0);
        assert!(engine.get(1).is_none(), "invalid mass rejected");
        let bad_contact = HullContact {
            point: (f32::NAN, 0.0),
            z: 100.0,
            normal: (0.0, 0.0),
            penetration: f32::INFINITY,
            kind: HullContactKind::Hull,
            other_bc_id: 0,
        };
        let mut a = HullBody::new(0.0, 0.0, 100.0, 0.0, 100.0);
        let mut b = HullBody::new(0.0, 0.0, 100.0, 0.0, 100.0);
        assert_eq!(
            resolve_pair(&mut a, s, 10_000.0, &mut b, s, 10_000.0, true, &bad_contact),
            0.0
        );
        assert_eq!(closing_speed(&a, &b, &bad_contact), 0.0);
        assert!(sweep_pair(&a, s, (f32::NAN, 0.0, 100.0), &b, s, (0.0, 0.0, 100.0), 0).is_none());
    }
}
