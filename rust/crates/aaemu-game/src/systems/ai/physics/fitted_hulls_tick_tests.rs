//! Integration tests for wiring `FittedHullPhysics` into `PhysState::tick`.

use aaemu_physics::geometry::primitives::BoxPrim;
use aaemu_physics::math::Vec3 as PVec3;

use super::fitted_hulls::HullContactKind;
use super::hull_damage::HullDamageData;
use super::manager::{Pending, PhysConfig, PhysState, TickOutput, WorldPhysics};
use super::ship::tests::{model, spec};
use super::ship::{PhysShip, ShipGameView, HALF_PI};
use super::tests::{cfg, FakeEnv, FakeWorld};
use super::Vec3;

fn ship_with_bounds(obj_id: u32, x: f32, north: f32, up: f32, yaw: f32) -> PhysShip {
    let mut s = PhysShip::new(
        spec(obj_id, x, north, up, yaw),
        model(),
        ShipGameView::default(),
    );
    // Reference Clipper half-extents (beam 8.257, length 21.151).
    s.collision_bounds = Some(BoxPrim {
        size: PVec3::new(8.257 * 0.5, 21.151 * 0.5, 2.0),
        ..BoxPrim::default()
    });
    s.cached_water_surface = 100.0;
    s
}

fn world() -> FakeWorld {
    let mut w = FakeWorld::new(FakeEnv::flat(100.0, 40.0));
    w.hull_damage = Some(HullDamageData::default());
    w.zone_damage_allowed = Some(true);
    w
}

#[test]
fn fitted_hull_tick_converts_phys_ships_and_emits_absolute_damage() {
    let w = world();
    let mut state = PhysState::default();
    let mut a = ship_with_bounds(1, 0.0, -40.0, 99.0, 0.0);
    a.body.velocity = Vec3::new(0.0, 0.0, 6.0);
    let mut b = ship_with_bounds(2, 0.0, 0.0, 99.0, -HALF_PI);
    let mut out = TickOutput::default();

    // First tick seeds `substep_start` at -40; no contact yet.
    {
        let mut ships = vec![&mut a, &mut b];
        state.tick_fitted_hulls(&mut ships, &w, 0.04, 100, 0, &mut out);
    }
    assert!(out.damage.is_empty());

    // Advance A north to -12 in one substep: swept OBB contact resolves two-sided impulses.
    a.pos.y = -12.0;
    {
        let mut ships = vec![&mut a, &mut b];
        state.tick_fitted_hulls(&mut ships, &w, 0.04, 110, 0, &mut out);
    }
    assert!(state.fitted.contact_steps() > 0);
    assert!(
        a.body.velocity.z < 6.0,
        "rammer impulse applied to PhysShip"
    );
    assert!(out.damage.is_empty(), "before the 500 ms report grid");

    // On the 500 ms boundary the Formula 28 kernel emits absolute HP damage.
    {
        let mut ships = vec![&mut a, &mut b];
        state.tick_fitted_hulls(&mut ships, &w, 0.04, 500, 0, &mut out);
    }
    let fitted = out
        .damage
        .iter()
        .find(|d| d.absolute_hp > 0)
        .expect("fitted-hull absolute damage");
    assert_eq!(fitted.percent, 0);
    assert_eq!(fitted.target, 1);
    assert!(state.fitted.get(1).is_some() && state.fitted.get(2).is_some());

    // Peaceful zone group suppresses emission even with a strongest-window contact.
    let mut peace_world = world();
    peace_world.zone_damage_allowed = Some(false);
    state.fitted.get_mut(1).unwrap().window = Some(super::fitted_hulls::HullCollisionWindow {
        point: (0.0, -4.0),
        z: 100.0,
        own_part: 0,
        source_bc_id: 2,
        source_part: 1,
        source_mass: 10_000.0,
        impact: 6.0,
        kind: HullContactKind::Hull,
        other_bc_id: 2,
    });
    let mut peace = TickOutput::default();
    {
        let mut ships = vec![&mut a, &mut b];
        state.tick_fitted_hulls(&mut ships, &peace_world, 0.04, 1000, 0, &mut peace);
    }
    assert!(!peace.damage.iter().any(|d| d.absolute_hp > 0));

    // Removing a ship drops its fitted hull (no stale contacts/damage).
    state.fitted.remove(2);
    let mut after = TickOutput::default();
    {
        let mut ships = vec![&mut a];
        state.tick_fitted_hulls(&mut ships, &w, 0.04, 1500, 0, &mut after);
    }
    assert!(state.fitted.get(2).is_none());
    assert!(!after.damage.iter().any(|d| d.absolute_hp > 0));
}

#[test]
fn summoning_hull_stays_held_and_resumes_after_the_portal_window() {
    let w = world();
    let mut state = PhysState::default();
    let mut spec_b = spec(2, 0.0, 0.0, 99.0, -HALF_PI);
    spec_b.spawn_time_ms = 10_000;
    spec_b.portal_time = 60.0;
    let mut b = PhysShip::new(spec_b, model(), ShipGameView::default());
    b.collision_bounds = Some(BoxPrim {
        size: PVec3::new(8.257 * 0.5, 21.151 * 0.5, 2.0),
        ..BoxPrim::default()
    });
    b.cached_water_surface = 100.0;
    let mut a = ship_with_bounds(1, 0.0, -12.0, 99.0, 0.0);
    a.body.velocity = Vec3::new(0.0, 0.0, 6.0);
    let mut out = TickOutput::default();

    // B is summoning: SetHeld(true) pauses it, so no pair contact is resolved.
    {
        let mut ships = vec![&mut a, &mut b];
        state.tick_fitted_hulls(&mut ships, &w, 0.04, 1_000, 0, &mut out);
    }
    assert!(state.fitted.get(2).unwrap().held, "summoning hull is held");
    assert_eq!(state.fitted.contact_steps(), 0);

    // After the 60 s portal window the hull resumes and collides.
    {
        let mut ships = vec![&mut a, &mut b];
        state.tick_fitted_hulls(&mut ships, &w, 0.04, 75_000, 0, &mut out);
    }
    assert!(!state.fitted.get(2).unwrap().held);
    assert!(state.fitted.contact_steps() > 0);
}

#[test]
fn tick_uses_live_static_raycast_bridge_for_wall_contacts() {
    let mut w = world();
    w.static_raycast = Some(Box::new(|from, to| {
        (from.0 < to.0 && to.0 > 0.0).then_some((0.5, (-1.0, 0.0, 0.0)))
    }));
    let mut state = PhysState::default();
    let mut a = ship_with_bounds(1, 0.0, -40.0, 99.0, 0.0);
    a.body.velocity = Vec3::new(4.0, 0.0, 0.0);
    let mut out = TickOutput::default();
    {
        let mut ships = vec![&mut a];
        state.tick_fitted_hulls(&mut ships, &w, 0.04, 100, 0, &mut out);
    }
    assert!(state.fitted.contact_steps() > 0, "static raycast invoked");
    let window = state.fitted.get(1).unwrap().window.expect("wall window");
    assert_eq!(window.source_mass, super::fitted_hulls::STATIC_SOURCE_MASS);
    assert!(window.impact > 0.0);
    assert_eq!(out.damage.len(), 0, "before the 500 ms grid");
    out = TickOutput::default();
    {
        let mut ships = vec![&mut a];
        state.tick_fitted_hulls(&mut ships, &w, 0.04, 500, 0, &mut out);
    }
    assert!(out.damage.iter().any(|d| d.absolute_hp > 0));
}

#[test]
fn fitted_writeback_harmonizes_game_and_jitter_vertical_axes() {
    let w = world();
    let mut state = PhysState::default();
    let mut a = ship_with_bounds(1, 1000.0, 1000.0, 99.0, 0.0);
    a.body.velocity = Vec3::new(0.0, 0.0, 6.0);
    a.cached_floor_level = 50.0;
    let mut out = TickOutput::default();
    for now in [100, 140, 180] {
        {
            let mut ships = vec![&mut a];
            state.tick_fitted_hulls(&mut ships, &w, 0.04, now, 0, &mut out);
        }
        let body = state.fitted.get(1).unwrap().body.clone();
        assert!(body.is_finite());
        // Game axes (x, y_north, z_up).
        assert_eq!(a.pos, Vec3::new(body.x as f32, body.y as f32, body.z));
        // Jitter axes (x, y_up, z_north).
        assert_eq!(
            a.body.position,
            Vec3::new(body.x as f32, body.z, body.y as f32)
        );
        assert_eq!(
            a.body.velocity,
            Vec3::new(body.vx, body.heave_rate, body.vy)
        );
        assert_eq!(a.rot, (body.roll, body.pitch, body.yaw));
        // The next tick's sync must be a no-op (no vertical/north swap drift).
        let before = a.pos;
        a.sync_transform_with_rigid_body();
        assert_eq!(
            a.pos, before,
            "sync_transform must not swap harmonized axes"
        );
    }
    assert!(a.pos.y > 1000.0, "ship advanced north along bow");
}

#[test]
fn added_hull_stays_held_until_collision_geometry_is_ready() {
    use super::manager::TickWorld;
    use super::tests::{FakeEnv, FakeWorld};
    use super::{PhysEnv, WindModel};
    use crate::systems::ai::geodata::manager::BaiRef;
    use crate::systems::ai::physics::contacts::DoodadObstacle;
    use crate::systems::ai::physics::harpoon::HarpoonLine;
    use crate::systems::ai::physics::jitter::TerrainSamples;
    use crate::systems::ai::physics::ship::ShipGameView;
    use crate::systems::skills::controllers::Vec3;

    struct NoGeometry;
    impl TerrainSamples for NoGeometry {
        fn size(&self) -> (i32, i32) {
            (0, 0)
        }
        fn sample(&self, _sx: i32, _sz: i32) -> f32 {
            0.0
        }
    }
    struct PendingGeometry {
        inner: FakeWorld,
        ready: bool,
    }
    impl PhysEnv for PendingGeometry {
        fn height(&self, x: f32, y: f32) -> f32 {
            self.inner.height(x, y)
        }
        fn try_height(&self, x: f32, y: f32) -> Option<f32> {
            self.ready.then(|| self.inner.height(x, y))
        }
        fn water_surface(&self, p: Vec3) -> (f32, Vec3) {
            self.inner.water_surface(p)
        }
        fn is_water(&self, p: Vec3) -> Option<Vec3> {
            self.inner.is_water(p)
        }
        fn ocean_level(&self) -> f32 {
            self.inner.ocean_level()
        }
    }
    impl TickWorld for PendingGeometry {
        fn ship_view(&self, id: u32) -> Option<ShipGameView> {
            self.inner.ship_view(id)
        }
        fn harpoon_lines(&self, id: u32) -> Vec<HarpoonLine> {
            self.inner.harpoon_lines(id)
        }
        fn harpoon_lifetime(&self, id: u32) {
            self.inner.harpoon_lifetime(id)
        }
        fn doodads_around(&self, id: u32, r: f32) -> Vec<DoodadObstacle> {
            self.inner.doodads_around(id, r)
        }
        fn whirlpools(&self) -> Vec<(f32, f32)> {
            Vec::new()
        }
        fn any_whirlpool_buff(&self) -> bool {
            false
        }
        fn terrain(&self) -> Option<&dyn TerrainSamples> {
            Some(&NoGeometry)
        }
        fn bai_cell(&self, _cx: i32, _cy: i32) -> Option<[[Option<BaiRef>; 4]; 4]> {
            None
        }
        fn static_raycast(
            &self,
            from: (f32, f32, f32),
            to: (f32, f32, f32),
        ) -> Option<(f32, (f32, f32, f32))> {
            self.inner.static_raycast(from, to)
        }
        fn hull_damage_data(&self) -> Option<&HullDamageData> {
            self.inner.hull_damage_data()
        }
        fn hull_collision_damage_allowed(&self, zone_key: u32) -> Option<bool> {
            self.inner.hull_collision_damage_allowed(zone_key)
        }
    }

    let mut w = PendingGeometry {
        inner: FakeWorld::new(FakeEnv::flat(100.0, 40.0)),
        ready: false,
    };
    w.inner.hull_damage = Some(HullDamageData::default());
    let wp = WorldPhysics::new(0);
    let mut a = ship_with_bounds(1, 1000.0, 1000.0, 99.0, 0.0);
    a.body.velocity = Vec3::new(0.0, 0.0, 6.0);
    wp.enqueue(Pending::Add(Box::new(a)));
    let cfg = PhysConfig {
        fitted_hulls: true,
        wind: WindModel::Official,
        realistic_sea_weather: false,
        geo_data_mode: false,
        game_time: 0.0,
        cryphysics: false,
    };
    let now = 100;
    wp.tick(&w, 40, now, cfg);
    assert!(
        wp.fitted_is_held(1),
        "AddShip holds the fitted hull while collision geometry is pending"
    );
    w.ready = true;
    for i in 1..=4 {
        wp.tick(&w, 40, now + i * 40, cfg);
    }
    assert!(
        !wp.fitted_is_held(1),
        "SetHeld(false) releases the hull once geometry is ready"
    );
    assert!(wp.snapshot(1).is_some());
}

#[test]
fn live_tick_runs_fitted_hulls_when_enabled_and_keeps_summoning_hulls_held() {
    let w = world();
    let wp = WorldPhysics::new(0);
    let mut a = ship_with_bounds(1, 0.0, -30.0, 99.0, 0.0);
    a.body.velocity = Vec3::new(0.0, 0.0, 6.0);
    let mut b = ship_with_bounds(2, 0.0, 0.0, 99.0, -HALF_PI);
    wp.enqueue(Pending::Add(Box::new(a)));
    wp.enqueue(Pending::Add(Box::new(b)));
    wp.enqueue(Pending::Driver {
        obj_id: 1,
        has_driver: true,
    });
    wp.enqueue(Pending::Request {
        obj_id: 1,
        throttle: 127,
        steering: 0,
    });
    let cfg = PhysConfig {
        fitted_hulls: true,
        ..cfg()
    };
    let mut now = 100;
    let mut got_absolute_damage = false;
    for _ in 0..120 {
        now += 40;
        let out = wp.tick(&w, 40, now, cfg);
        assert_eq!(out.movements.len(), 2);
        got_absolute_damage |= out.damage.iter().any(|d| d.absolute_hp > 0);
    }
    assert!(
        wp.fitted_contact_steps() > 0,
        "live tick invoked the solver"
    );
    assert!(
        got_absolute_damage,
        "live tick delivered absolute hull damage"
    );
}
