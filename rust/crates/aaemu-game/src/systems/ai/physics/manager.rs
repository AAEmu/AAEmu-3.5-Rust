//! `Core/Managers/World/PhysicsManager`: one physics world per world instance with its own
//! thread (`TargetPhysicsTps`, default 25) running the ship loop.
//!
//! Locking: the simulation state is only locked by the physics thread (and [`WorldPhysics::tick`]
//! in tests). Everything other code calls goes through the pending queue (add / remove / helm
//! input / driver), processed at the start of the next tick like the C# `_pendingActions`, or
//! reads the per-tick snapshots. The game-side effects of a tick (transforms, movement packets,
//! hull damage, lamp ignition) are applied after the state lock is released.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use dashmap::DashMap;

use crate::systems::ai::geodata::manager::BaiRef;
use crate::systems::ai::numerics::Vec3Ext;
use crate::systems::skills::controllers::Vec3;

use super::barriers::BarrierZones;
use super::contacts::{self, DoodadObstacle, HullDamage};
use super::fitted_hulls::{self, HullBody, HullContactKind, HullModel, HullPoint3};
use super::forces::{self, Storm, Whirlpool};
use super::harpoon::{self, HarpoonLine};
use super::hull_damage::{HullDamageData, HullShape};
use super::jitter::{PhysWorld, TerrainSamples};
use super::replication::{self, MovementUpdate};
use super::ship::{self, PhysShip, ShipGameView, HALF_PI};
use super::shore;
use super::{PhysEnv, WindModel};

/// What a tick reads from the game world besides heights / water ([`PhysEnv`]).
pub trait TickWorld: PhysEnv {
    /// The game-side view of a ship (`None` = its object is gone).
    fn ship_view(&self, obj_id: u32) -> Option<ShipGameView>;
    /// The harpoon lines of the hull's attached slaves.
    fn harpoon_lines(&self, obj_id: u32) -> Vec<HarpoonLine>;
    /// `ShipHarpoonRopeController.TickHarpoonRopeControllerLifetime(slave)`.
    fn harpoon_lifetime(&self, obj_id: u32);
    /// The doodads within `radius` of the ship (`WorldManager.GetAround<Doodad>`).
    fn doodads_around(&self, obj_id: u32, radius: f32) -> Vec<DoodadObstacle>;
    /// The XY of the visible whirlpool doodads (template 3086) of the world.
    fn whirlpools(&self) -> Vec<(f32, f32)>;
    /// Any slave of the world has the whirlpool buff.
    fn any_whirlpool_buff(&self) -> bool;
    /// The terrain collider samples (`None` = no heightmap).
    fn terrain(&self) -> Option<&dyn TerrainSamples>;
    /// Loads a cell of the collision world (CryPhysics ships).
    fn load_collision_cell(&self, _cell: (i32, i32)) {}
    /// Adds the loaded water volumes to the collision world as buoyancy areas.
    fn sync_collision_water(&self) {}
    /// `WorldCell.VerifyCellLoaded()` + the cell's 4x4 `BaiLoader` (`GeoDataMode`).
    fn bai_cell(&self, cell_x: i32, cell_y: i32) -> Option<[[Option<BaiRef>; 4]; 4]>;
    /// The instance's collision world (CryPhysics ships, [`super::cry`]); `None` = Jitter2.
    fn cry_world(&self) -> Option<Arc<crate::systems::ai::collision::world::PhysWorld>> {
        None
    }
    /// Authored `slave_collision_damages` + formula 28 for `FittedHullPhysics`.
    fn hull_damage_data(&self) -> Option<&HullDamageData> {
        None
    }
    /// `ZoneGroup.EnablePhysicsCollisionDamage` for a ship's zone key (`None` = allowed).
    fn hull_collision_damage_allowed(&self, _zone_key: u32) -> Option<bool> {
        None
    }
    /// `StaticCollision.Raycast` bridge: `(fraction, normal)` for a static wall
    /// segment in `(x east, y north, z up)` coordinates (`None` = no hit/service).
    fn static_raycast(&self, _from: HullPoint3, _to: HullPoint3) -> Option<(f32, HullPoint3)> {
        None
    }
}

/// The settings a tick uses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysConfig {
    pub wind: WindModel,
    /// `SeaWeatherModel == Realistic` (`StormShipLogic` on).
    pub realistic_sea_weather: bool,
    /// `GeoDataMode` (static barriers on).
    pub geo_data_mode: bool,
    pub game_time: f32,
    /// `Physics.CryPhysicsShips`: hulls on the CryPhysics port when the collision world exists.
    pub cryphysics: bool,
    /// Rust-only opt-in for the ported 3.5 `FittedHullPhysics` solver.
    pub fitted_hulls: bool,
}

/// A queued call (`_pendingActions`).
#[derive(Debug)]
pub enum Pending {
    Add(Box<PhysShip>),
    Remove(u32),
    Relocate {
        obj_id: u32,
        spawn_time_ms: i64,
        position: Vec3,
        yaw: f32,
        revision: u64,
    },
    /// `ThrottleRequest` / `SteeringRequest` from the helm (`ShipRequestMoveType`).
    Request {
        obj_id: u32,
        throttle: i8,
        steering: i8,
    },
    /// A driver sat down / left (`AttachedCharacters` Driver slot).
    Driver {
        obj_id: u32,
        has_driver: bool,
    },
}

/// What other code can read about a ship (refreshed every tick).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShipSnapshot {
    pub obj_id: u32,
    pub throttle: i8,
    pub steering: i8,
    pub throttle_request: i8,
    pub steering_request: i8,
    pub speed: f32,
    pub rot_speed: f32,
    /// Hull position (game axes) and transform rotation.
    pub position: Vec3,
    pub rotation: (f32, f32, f32),
    /// Rigid body velocity (game axes).
    pub velocity: Vec3,
    pub grounded: bool,
    /// Mass-box centre (game X, Y), bow heading (rad, game XY plane), half length / beam (scaled).
    pub mass_box_center: (f32, f32),
    pub bow: f32,
    pub half_length: f32,
    pub half_beam: f32,
    pub is_boat: bool,
}

/// The game-side effects of a tick.
#[derive(Debug, Default)]
pub struct TickOutput {
    pub damage: Vec<HullDamage>,
    pub movements: Vec<MovementUpdate>,
    pub ignite_lamps: Vec<u32>,
}

/// The simulation (only the physics thread holds it).
#[derive(Debug, Default)]
pub struct PhysState {
    pub world: PhysWorld,
    /// `_bodies` (insertion order).
    pub ships: Vec<PhysShip>,
    whirlpool: Whirlpool,
    storm: Storm,
    pub barriers: BarrierZones,
    loop_index: u64,
    cache_stamp: HashMap<u32, (u64, (f32, f32))>,
    /// The CryPhysics hulls ([`super::cry`]).
    pub cry: super::cry::CryShips,
    /// The ported 3.5 `FittedHullPhysics` solver (opt-in via `PhysConfig::fitted_hulls`).
    pub fitted: fitted_hulls::FittedHullPhysics,
    fitted_waiting: HashSet<u32>,
    fitted_in_contact: HashSet<u32>,
    fitted_prev: HashMap<u32, (f32, f32, f32)>,
}

impl PhysState {
    pub fn apply(&mut self, p: Pending) {
        match p {
            Pending::Add(ship) => {
                let id = ship.spec.obj_id;
                self.ships.retain(|s| s.spec.obj_id != id);
                self.cache_stamp.remove(&id);
                // C# `PhysicsManager.AddShip`: `_waitingForGeometry.Add` + `SetHeld(true)`.
                self.fitted_waiting.insert(id);
                self.ships.push(*ship);
            }
            Pending::Remove(id) => {
                self.ships.retain(|s| s.spec.obj_id != id);
                self.cache_stamp.remove(&id);
                self.fitted_waiting.remove(&id);
                self.fitted_in_contact.remove(&id);
                self.fitted_prev.remove(&id);
            }
            Pending::Relocate {
                obj_id,
                spawn_time_ms,
                position,
                yaw,
                revision,
            } => {
                if let Some(ship) = self.ships.iter_mut().find(|ship| {
                    ship.spec.obj_id == obj_id && ship.spec.spawn_time_ms == spawn_time_ms
                }) {
                    ship.relocate(position, yaw, revision);
                    self.cache_stamp.remove(&obj_id);
                    self.cry.collisions.remove_ship(obj_id);
                    self.cry.clear_wall_contact(obj_id);
                }
            }
            Pending::Request {
                obj_id,
                throttle,
                steering,
            } => {
                if let Some(s) = self.ships.iter_mut().find(|s| s.spec.obj_id == obj_id) {
                    s.throttle_request = throttle;
                    s.steering_request = steering;
                }
            }
            Pending::Driver { obj_id, has_driver } => {
                if let Some(s) = self.ships.iter_mut().find(|s| s.spec.obj_id == obj_id) {
                    s.has_driver = has_driver;
                }
            }
        }
    }

    /// One iteration of `PhysicsThread` after the pending actions.
    pub fn tick(
        &mut self,
        w: &dyn TickWorld,
        instance_id: u32,
        dt_ms: i64,
        now_ms: i64,
        cfg: PhysConfig,
    ) -> TickOutput {
        let mut out = TickOutput::default();
        // The thread survives the last dismissal. Keep one tick to remove CryPhysics
        // entities, then stop querying/stepping an otherwise idle collision world.
        if self.ships.is_empty() && self.cry.ents.is_empty() {
            return out;
        }
        self.loop_index += 1;
        let dt = (dt_ms as f64 / 1000.0) as f32;

        // the game-side state of every ship (the C# reads it live off the Slave)
        let mut exists = Vec::with_capacity(self.ships.len());
        for s in &mut self.ships {
            match w.ship_view(s.spec.obj_id) {
                Some(v) => {
                    s.view = v;
                    s.harpoon_lines = w.harpoon_lines(s.spec.obj_id);
                    exists.push(true);
                }
                None => exists.push(false),
            }
        }

        // CryPhysics hulls: the engine floats, integrates and collides them
        let cry_pw = if cfg.cryphysics { w.cry_world() } else { None };
        let cry = cry_pw.is_some();
        let mut damaging_static_obstacles = HashSet::<u32>::new();

        // 3. Step the physics world (PreStep generators, then integration)
        if dt > 0.0 {
            if !cry {
                for s in &mut self.ships {
                    forces::buoyancy(s, w, now_ms);
                }
            }
            {
                let mut all: Vec<&mut PhysShip> = self.ships.iter_mut().collect();
                let any = w.any_whirlpool_buff();
                let pools = if any { w.whirlpools() } else { Vec::new() };
                self.whirlpool
                    .pre_step(&mut all, &pools, any, dt, &mut out.damage);
                if cfg.realistic_sea_weather {
                    let in_storm: HashSet<u32> = all
                        .iter()
                        .filter(|s| s.view.storm_buff)
                        .map(|s| s.spec.obj_id)
                        .collect();
                    out.ignite_lamps = self.storm.pre_step(&all, &in_storm);
                }
            }
            if let Some(pw) = &cry_pw {
                // load the cells under the ships first (static colliders, terrain)
                for s in &self.ships {
                    let (x, y) = (s.pos.x, s.pos.y);
                    if let Some(c) = pw.cell_of(x, y) {
                        if !pw.touch_cell(c) {
                            w.load_collision_cell(c);
                        }
                    }
                }
                w.sync_collision_water();
                let mut st = pw.lock();
                self.cry.push(&mut st, &self.ships);
                st.world.step(dt);
                self.cry.pull(&st, &mut self.ships);
                out.damage.extend(self.cry.collision_damage(
                    &st,
                    &mut self.ships,
                    now_ms,
                    &mut damaging_static_obstacles,
                ));
            } else {
                let mut bodies: Vec<&mut super::jitter::RigidBody> =
                    self.ships.iter_mut().map(|s| &mut s.body).collect();
                self.world.step(&mut bodies, dt, w.terrain());
            }
        }

        // 4. per-ship sync and helm
        let gravity = self.world.gravity;
        let mut this_tick: Vec<usize> = Vec::new();
        let mut lifetime: Vec<u32> = Vec::new();
        for (i, s) in self.ships.iter_mut().enumerate() {
            if !exists[i] || s.view.world_id != instance_id || s.summoning(now_ms) {
                continue;
            }
            lifetime.push(s.spec.obj_id);
            if !s.body.active {
                continue;
            }
            let xy = (s.pos.x, s.pos.y);
            let refresh = match self.cache_stamp.get(&s.spec.obj_id) {
                Some((lp, sxy)) => {
                    let moved = (xy.0 - sxy.0) * (xy.0 - sxy.0) + (xy.1 - sxy.1) * (xy.1 - sxy.1);
                    self.loop_index - lp >= 2 || moved > 1.0
                }
                None => true,
            };
            if refresh {
                s.create_water_and_land_surface_cache(w);
                self.cache_stamp
                    .insert(s.spec.obj_id, (self.loop_index, xy));
            }
            s.sync_transform_with_rigid_body();
            s.boat_physics_tick();
            let terrain_hits = if cry {
                shore::tick_cry_beached_hull_damage(s, w, dt)
            } else {
                shore::resolve_terrain_contacts(s, w, dt, gravity)
            };
            for _ in 0..terrain_hits {
                out.damage.push(HullDamage {
                    target: s.spec.obj_id,
                    attacker: s.spec.obj_id,
                    percent: 1,
                    absolute_hp: 0,
                });
            }
            // river flow drift (never while grounded)
            let under = Vec3::new(
                s.pos.x,
                s.pos.y,
                s.pos.z + s.model.mass_box_size_z / -2.0 * s.spec.scale,
            );
            if let Some(flow) = w.is_water(under) {
                if flow.length_squared() > 1e-10 && !s.grounded() {
                    s.body.position += Vec3::new(flow.x * dt, flow.z * dt, flow.y * dt);
                }
            }
            this_tick.push(i);
        }
        // rope controller expiry (also for sleeping hulls)
        for id in lifetime {
            w.harpoon_lifetime(id);
        }

        let mut ships: Vec<&mut PhysShip> = {
            let set: HashSet<usize> = this_tick.iter().copied().collect();
            self.ships
                .iter_mut()
                .enumerate()
                .filter(|(i, _)| set.contains(i))
                .map(|(_, s)| s)
                .collect()
        };

        for s in ships.iter_mut() {
            ship::apply_force_and_torque(s, dt, cfg.wind, cfg.game_time);
        }
        if !cry {
            contacts::resolve_all_pairs(&mut ships, dt, &mut out.damage);
        }

        for s in ships.iter_mut() {
            s.static_obstacle_hull_damage_contact_active =
                damaging_static_obstacles.contains(&s.spec.obj_id);
        }
        if !ships.is_empty() && !cry {
            for s in ships.iter_mut() {
                let r = contacts::doodad_query_radius(s);
                let doodads = w.doodads_around(s.spec.obj_id, r);
                contacts::resolve_ship_vs_doodads(s, &doodads);
            }
            for s in ships.iter_mut() {
                s.sync_speed_from_bow_velocity();
            }
        }

        if cfg.geo_data_mode && !cry {
            for s in ships.iter() {
                if s.view.instance_id != instance_id {
                    continue;
                }
                let cell = (
                    (s.pos.x / 1024.0).floor() as i32,
                    (s.pos.y / 1024.0).floor() as i32,
                );
                let grid = w.bai_cell(cell.0, cell.1);
                self.barriers.ensure_cell(w, cell, grid.as_ref());
            }
            if !ships.is_empty() && !self.barriers.barriers.is_empty() {
                self.barriers.resolve_all(w, &mut ships, instance_id);
                for s in ships.iter_mut() {
                    s.sync_speed_from_bow_velocity();
                }
            }
        }

        for s in ships.iter_mut() {
            if s.view.instance_id == instance_id {
                // The rigid-body solver can redirect horizontal helm thrust up a steep
                // shoreline. Apply the cliff guard without changing open-water velocity.
                let before = s.body.position;
                contacts::resolve_ship_vs_steep_terrain(s, w);
                if cry {
                    if s.body.position != before {
                        s.sync_speed_from_bow_velocity();
                    }
                    if !s.static_obstacle_hull_damage_contact_active {
                        s.static_obstacle_hull_damage_contact_active =
                            contacts::has_emerged_cliff_hull_contact(s, w);
                    }
                }
            }
        }
        if !cry {
            for s in ships.iter_mut() {
                s.sync_speed_from_bow_velocity();
            }
        }

        harpoon::apply_ship_pair_tow_impulses(&mut ships, dt);
        if cry {
            for s in ships.iter_mut() {
                self.cry.constrain_wall_motion(s);
            }
        }

        for s in ships.iter_mut() {
            let hits = shore::tick_static_obstacle_hull_damage(s, dt);
            for _ in 0..hits {
                out.damage.push(HullDamage {
                    target: s.spec.obj_id,
                    attacker: s.spec.obj_id,
                    percent: 1,
                    absolute_hp: 0,
                });
            }
        }

        if cfg.fitted_hulls && !cry {
            let loop_index = self.loop_index;
            let Self {
                fitted,
                fitted_waiting,
                fitted_in_contact,
                fitted_prev,
                ..
            } = self;
            tick_fitted_hulls(
                fitted,
                fitted_waiting,
                fitted_in_contact,
                fitted_prev,
                loop_index,
                dt,
                &mut ships,
                w,
                now_ms,
                instance_id,
                &mut out,
            );
        }

        for s in ships.iter_mut() {
            out.movements
                .push(replication::send_updated_movement_data(s, w, dt, now_ms));
        }
        out
    }

    /// `PhysicsManager` integration of the 3.5 `FittedHullPhysics` solver: converts
    /// [`PhysShip`] ↔ [`HullBody`], runs swept pair contacts with `SetHeld`, returns
    /// the resolved impulses to the rigid bodies and emits Formula 28 absolute HP
    /// damage (which [`super::apply_hull_damage`] turns into `SCEnvDamagePacket`).
    pub fn tick_fitted_hulls(
        &mut self,
        ships: &mut [&mut PhysShip],
        w: &dyn TickWorld,
        dt: f32,
        now_ms: i64,
        instance_id: u32,
        out: &mut TickOutput,
    ) {
        let loop_index = self.loop_index;
        tick_fitted_hulls(
            &mut self.fitted,
            &mut self.fitted_waiting,
            &mut self.fitted_in_contact,
            &mut self.fitted_prev,
            loop_index,
            dt,
            ships,
            w,
            now_ms,
            instance_id,
            out,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn tick_fitted_hulls(
    fitted: &mut fitted_hulls::FittedHullPhysics,
    fitted_waiting: &mut HashSet<u32>,
    fitted_in_contact: &mut HashSet<u32>,
    fitted_prev: &mut HashMap<u32, (f32, f32, f32)>,
    loop_index: u64,
    dt: f32,
    ships: &mut [&mut PhysShip],
    w: &dyn TickWorld,
    now_ms: i64,
    instance_id: u32,
    out: &mut TickOutput,
) {
    let Some(data) = w.hull_damage_data() else {
        return;
    };
    let live: HashSet<u32> = ships
        .iter()
        .filter(|s| s.view.instance_id == instance_id)
        .map(|s| s.spec.obj_id)
        .collect();
    for id in fitted.ids() {
        if !live.contains(&id) {
            fitted.remove(id);
            fitted_waiting.remove(&id);
            fitted_in_contact.remove(&id);
            fitted_prev.remove(&id);
        }
    }
    // Collect ships whose collision geometry is ready (`PhysicsManager.CollisionReady`):
    // a height sample exists at the hull, or no heightmap service is installed.
    let geometry_ready: HashSet<u32> = ships
        .iter()
        .filter(|s| {
            live.contains(&s.spec.obj_id)
                && (w.terrain().is_none() || w.try_height(s.pos.x, s.pos.y).is_some())
        })
        .map(|s| s.spec.obj_id)
        .collect();
    let mut waiting = std::mem::take(fitted_waiting);
    fitted.release_waiting_for_geometry(&mut waiting, now_ms, |id| geometry_ready.contains(&id));
    let still_waiting = waiting.clone();
    *fitted_waiting = waiting;

    let mut snapshots: Vec<(u32, HullBody)> = Vec::with_capacity(ships.len());
    for s in ships.iter() {
        let id = s.spec.obj_id;
        let shape = fitted_shape(s);
        // `PhysShip::pos` is game (x east, y north, z up), the same layout as
        // `FittedHullPhysics.HullBody` (x east, y north, z up); `RigidBody` uses
        // Jitter (x east, y up, z north) — see the harmonized write-back below.
        let mut body = HullBody::new(
            f64::from(s.pos.x),
            f64::from(s.pos.y),
            s.pos.z,
            s.bow() - HALF_PI,
            s.cached_water_surface,
        );
        body.set_world_velocity(s.body.velocity.x, s.body.velocity.z);
        body.set_yaw_rate(s.body.angular_velocity.y);
        body.helm_throttle = f32::from(s.throttle_request) / 127.0;
        body.helm_steering = f32::from(s.steering_request) / 127.0;
        body.has_water =
            s.cached_floor_level.is_finite() && s.cached_floor_level < s.cached_water_surface;
        body.ground_height = Some(s.cached_floor_level).filter(|h| h.is_finite());
        body.move_speed_multiplier = s.view.move_speed_mul;
        body.turn_speed_multiplier = s.view.turn_speed;
        // Preserve the helm servo / RPM state across ticks (PhysShip does not store it).
        if let Some(prev) = fitted.get(id) {
            body.steering = prev.body.steering;
            body.steering_rate = prev.body.steering_rate;
            body.throttle = prev.body.throttle;
            body.rpm = prev.body.rpm;
        }
        let model = HullModel::for_ship(fitted_hulls::HullShipParams {
            model_id: s.spec.model_id,
            mass: s.model.mass,
            reverse_velocity: s.model.reverse_velocity,
            water_resistance: s.model.water_resistance,
            water_damping: s.model.water_damping,
            mass_box: (
                s.model.mass_box_size_x,
                s.model.mass_box_size_y,
                s.model.mass_box_size_z,
            ),
        });
        let (wet, capacity) =
            fitted_hulls::measure_buoyancy_proxies(&s.buoys, &body, s.model.water_density);
        if capacity > 0.0 && wet.volume > 0.0 {
            body.step_water(
                &model,
                wet,
                capacity,
                1000.0 * f64::from(s.model.water_density.max(0.01)),
                shape.keel_depth,
                dt,
                false,
            );
        } else {
            body.step_fitted(&model, shape.keel_depth, dt, false);
        }
        fitted.update_or_add(id, body.clone(), shape, s.model.mass, now_ms);
        fitted.set_desc_id(id, s.spec.collision_damage_desc_id);
        let prev = fitted_prev.get(&id).copied();
        if let Some(hull) = fitted.get_mut(id) {
            hull.substep_start = prev;
        }
        let held = still_waiting.contains(&id) || s.summoning(now_ms) || !s.body.active;
        fitted.set_held(id, held, now_ms);
        fitted_prev.insert(id, fitted_hulls::centre(&body, shape));
        snapshots.push((id, body));
    }
    let ray = |from: HullPoint3, to: HullPoint3| w.static_raycast(from, to);
    for (id, _) in &snapshots {
        let terrain = |x, y| w.try_height(x, y);
        fitted.collide_static(*id, Some(&terrain), Some(&ray), HullContactKind::Terrain);
    }
    fitted.collide_pairs(Some(loop_index as i64));
    for entry in &mut snapshots {
        if let Some(hull) = fitted.get(entry.0) {
            entry.1 = hull.body.clone();
        }
    }
    for s in ships.iter_mut() {
        if let Some((_, body)) = snapshots.iter().find(|(id, _)| *id == s.spec.obj_id) {
            if body.is_finite() {
                // Axis harmonization: `PhysShip::pos` is game (x, y_north, z_up),
                // while `RigidBody::position` / `velocity` are Jitter (x, y_up, z_north)
                // as assumed by `sync_transform_with_rigid_body`, `shore` and gravity.
                // Write both in their own layout so the next tick's sync does not
                // swap/erase the fitted heave and tilt.
                s.pos = Vec3::new(body.x as f32, body.y as f32, body.z);
                s.body.position = Vec3::new(body.x as f32, body.z, body.y as f32);
                s.rot = (body.roll, body.pitch, body.yaw);
                s.body.velocity = Vec3::new(body.vx, body.heave_rate, body.vy);
                s.body.angular_velocity.y = body.yaw_rate;
                s.sync_speed_from_bow_velocity();
                fitted_prev.insert(s.spec.obj_id, fitted_hulls::centre(body, fitted_shape(s)));
            }
        }
    }
    let mut emitted = Vec::new();
    fitted.flush_damage(
        now_ms,
        data,
        |id| {
            ships
                .iter()
                .find(|s| s.spec.obj_id == id)
                .and_then(|s| w.hull_collision_damage_allowed(s.view.zone_id))
        },
        fitted_in_contact,
        &mut emitted,
    );
    for (target, hp) in emitted {
        out.damage.push(HullDamage {
            target,
            attacker: target,
            percent: 0,
            absolute_hp: hp,
        });
    }
}

/// `HullShape.For` from the authored `collision_bounds` (`slave.ObbSize` / loaded geometry).
fn fitted_shape(s: &PhysShip) -> HullShape {
    // `BoxPrim.size` holds half-extents in game axes (x beam, y length, z height),
    // while `HullShape.FromAuthoredSize` takes full beam/length.
    s.collision_bounds
        .map(|b| {
            HullShape::from_authored_size(
                b.size.x * 2.0 * s.spec.scale,
                b.size.y * 2.0 * s.spec.scale,
            )
        })
        .unwrap_or_else(|| HullShape::from_authored_size(0.0, 0.0))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Tick starts measured after sleeping. Advancing at the pre-sleep timestamp causes
/// alternating back-to-back ticks and integrates the sleep interval twice.
struct TickClock {
    previous: Duration,
    period: Duration,
}

impl TickClock {
    fn wait(&self, now: Duration) -> Duration {
        self.period
            .saturating_sub(now.saturating_sub(self.previous))
    }

    fn advance(&mut self, now: Duration) -> i64 {
        let elapsed = now.as_millis().saturating_sub(self.previous.as_millis()) as i64;
        self.previous = now;
        elapsed
    }
}

/// `WorldInstance.Physics`.
#[derive(Debug)]
pub struct WorldPhysics {
    pub instance_id: u32,
    state: Mutex<PhysState>,
    pending: Mutex<Vec<Pending>>,
    snapshots: DashMap<u32, ShipSnapshot>,
    running: AtomicBool,
    stop_requested: AtomicBool,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

struct RunningPhysics(Weak<WorldPhysics>);

impl Drop for RunningPhysics {
    fn drop(&mut self) {
        if let Some(physics) = self.0.upgrade() {
            physics.running.store(false, Ordering::SeqCst);
        }
    }
}

impl WorldPhysics {
    pub fn new(instance_id: u32) -> Self {
        Self {
            instance_id,
            state: Mutex::new(PhysState::default()),
            pending: Mutex::new(Vec::new()),
            snapshots: DashMap::new(),
            running: AtomicBool::new(false),
            stop_requested: AtomicBool::new(false),
            thread: Mutex::new(None),
        }
    }

    pub fn enqueue(&self, p: Pending) {
        lock(&self.pending).push(p);
    }

    pub fn snapshot(&self, obj_id: u32) -> Option<ShipSnapshot> {
        self.snapshots.get(&obj_id).map(|s| *s)
    }

    /// Number of fitted-hull contact resolutions (diagnostics / integration tests).
    pub fn fitted_contact_steps(&self) -> u64 {
        lock(&self.state).fitted.contact_steps()
    }

    /// Whether the fitted hull is held pending geometry (`SetHeld`).
    pub fn fitted_is_held(&self, obj_id: u32) -> bool {
        lock(&self.state).fitted.get(obj_id).is_some_and(|h| h.held)
    }

    pub fn has_ship(&self, obj_id: u32) -> bool {
        self.snapshots.contains_key(&obj_id)
            || lock(&self.pending)
                .iter()
                .any(|p| matches!(p, Pending::Add(s) if s.spec.obj_id == obj_id))
    }

    /// Runs `f` on the simulation state under its lock (GM barrier commands; must not be called
    /// from a hook).
    pub fn with_state<R>(&self, f: impl FnOnce(&mut PhysState) -> R) -> R {
        f(&mut lock(&self.state))
    }

    /// Reads the simulation state (tests / diagnostics; must not be called from a hook).
    pub fn inspect<R>(&self, f: impl FnOnce(&PhysState) -> R) -> R {
        f(&lock(&self.state))
    }

    /// One physics loop iteration: the pending actions, the tick, the snapshots. Returns the
    /// effects to apply to the game world.
    pub fn tick(&self, w: &dyn TickWorld, dt_ms: i64, now_ms: i64, cfg: PhysConfig) -> TickOutput {
        let pending: Vec<Pending> = std::mem::take(&mut *lock(&self.pending));
        let mut st = lock(&self.state);
        for p in pending {
            if let Pending::Remove(id) = &p {
                self.snapshots.remove(id);
            }
            st.apply(p);
        }
        let out = st.tick(w, self.instance_id, dt_ms, now_ms, cfg);
        for s in &st.ships {
            self.snapshots.insert(s.spec.obj_id, snapshot_of(s));
        }
        out
    }

    /// True when no ships exist and no pending physics actions are queued.
    pub fn is_idle(&self) -> bool {
        self.snapshots.is_empty()
            && lock(&self.pending).is_empty()
            && lock(&self.state).ships.is_empty()
    }

    /// `StartPhysics()`: the physics thread (until stopped or the server is dropped).
    pub fn start_thread(self: &Arc<Self>, server: Weak<crate::server::GameServer>, tps: f32) {
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }
        self.stop_requested.store(false, Ordering::SeqCst);
        let me = Arc::downgrade(self);
        let running = RunningPhysics(me.clone());
        let name = format!("Physics-{}", self.instance_id);
        let tps = if tps > 0.0 { tps } else { 25.0 };
        let spawned = std::thread::Builder::new().name(name).spawn(move || {
            let _running = running;
            // Use f64 so 1/25s is 40 ms instead of truncated 39 ms (prevents spurious Windows
            // timer-granularity slow-tick log storms).
            let target = Duration::from_secs_f64(1.0 / f64::from(tps));
            let warn_threshold_ms = (target.as_millis() as i64 * 2).max(100);
            let origin = Instant::now();
            let mut clock = TickClock {
                previous: Duration::ZERO,
                period: target,
            };
            // The previous iteration's `run_world_tick` time: a slow period is either that work
            // overrunning or the sleep overshooting (scheduler), which the warning tells apart.
            let mut last_work = Duration::ZERO;
            loop {
                let (Some(server), Some(wp)) = (server.upgrade(), me.upgrade()) else {
                    return;
                };
                if wp.stop_requested.load(Ordering::Acquire) {
                    return;
                }
                if wp.is_idle() {
                    // No ships to simulate: sleep gently instead of spinning 25 Hz and spamming
                    // slow-tick warnings on Windows' 15.6 ms timer granularity.
                    std::thread::sleep(Duration::from_millis(100));
                    clock.previous = origin.elapsed();
                    last_work = Duration::ZERO;
                    continue;
                }
                let wait = clock.wait(origin.elapsed());
                let slept_from = Instant::now();
                if !wait.is_zero() {
                    std::thread::sleep(wait);
                }
                if wp.stop_requested.load(Ordering::Acquire) {
                    return;
                }
                let slept = slept_from.elapsed();
                let total = clock.advance(origin.elapsed());
                if total > warn_threshold_ms && last_work.as_millis() > 0 {
                    tracing::warn!(
                        "Physics thread is running slow at {} / {} ms (previous tick work {} ms, slept {} ms for a {} ms wait)",
                        total,
                        target.as_millis(),
                        last_work.as_millis(),
                        slept.as_millis(),
                        wait.as_millis()
                    );
                }
                let work_started = Instant::now();
                super::run_world_tick(&server, &wp, total);
                last_work = work_started.elapsed();
            }
        });
        match spawned {
            Ok(handle) => {
                *lock(&self.thread) = Some(handle);
            }
            Err(e) => {
                self.running.store(false, Ordering::SeqCst);
                tracing::error!("failed to start the physics thread: {e}");
            }
        }
    }

    /// Signals the physics worker thread to exit and joins it (`#314`).
    pub fn stop_and_join(&self) {
        self.stop_requested.store(true, Ordering::Release);
        let handle = lock(&self.thread).take();
        if let Some(handle) = handle {
            if handle.thread().id() != std::thread::current().id() {
                let _ = handle.join();
            }
        }
    }
}

fn snapshot_of(s: &PhysShip) -> ShipSnapshot {
    let v = s.body.velocity;
    ShipSnapshot {
        obj_id: s.spec.obj_id,
        throttle: s.throttle,
        steering: s.steering,
        throttle_request: s.throttle_request,
        steering_request: s.steering_request,
        speed: s.speed,
        rot_speed: s.rot_speed,
        position: s.pos,
        rotation: s.rot,
        velocity: Vec3::new(v.x, v.z, v.y),
        grounded: s.grounded(),
        mass_box_center: s.mass_box_center_xz(),
        bow: s.bow(),
        half_length: s.model.mass_box_size_y * s.spec.scale * 0.5,
        half_beam: s.model.mass_box_size_x * s.spec.scale * 0.5,
        is_boat: s.spec.kind.is_boat(),
    }
}

#[cfg(test)]
mod clock_tests {
    use super::*;

    #[test]
    fn tick_schedule_counts_sleep_once_and_preserves_wall_time() {
        let mut c = TickClock {
            previous: Duration::ZERO,
            period: Duration::from_millis(40),
        };
        let mut now = Duration::ZERO;
        let mut integrated = 0;
        for _ in 0..25 {
            now += c.wait(now);
            integrated += c.advance(now);
            // Physics work takes 3 ms, leaving 37 ms to the next tick, never 0 ms.
            now += Duration::from_millis(3);
            assert_eq!(c.wait(now), Duration::from_millis(37));
        }
        assert_eq!(integrated, 1000);
        assert_eq!(c.previous, Duration::from_secs(1));
    }

    #[test]
    fn late_ticks_do_not_duplicate_elapsed_time_or_lose_fractional_ms() {
        let mut c = TickClock {
            previous: Duration::ZERO,
            period: Duration::from_millis(40),
        };
        assert_eq!(c.advance(Duration::from_micros(40500)), 40);
        assert_eq!(c.advance(Duration::from_micros(81000)), 41);
        let late = Duration::from_millis(150);
        assert_eq!(c.wait(late), Duration::ZERO);
        assert_eq!(c.advance(late), 69);
        assert_eq!(c.wait(late), Duration::from_millis(40));
    }
}
