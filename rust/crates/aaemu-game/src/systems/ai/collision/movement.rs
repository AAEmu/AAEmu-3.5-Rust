//! The zone's handling of a unit movement (`WZUnitMovement`, op 9, handler 0x39362E80): the
//! fall tracker (ZWUnitFell, [`super::fall`]) and the movement verifier (ZWReportMoveHack,
//! [`super::move_verify`]), fed from `world::session` for every client move.

use crate::models::movement::{MoveTypeActorFlags, UnitMove};
use crate::server::GameServer;
use crate::world::{WorldInstance, WorldObject};

use super::fall::zone_fall_vel;
use super::move_verify::MoveSample;

/// Called after a unit's client move was applied; returns the `fallVel` the world should use
/// for `DoFallDamage` (0 = no fall damage). Without the collision service the client value is
/// returned unchanged (C#).
pub fn on_unit_moved(
    server: &GameServer,
    world: &WorldInstance,
    unit: &WorldObject,
    time_ms: u32,
    u: &UnitMove,
) -> u16 {
    if let Some(player) = unit.as_player() {
        crate::systems::skills::skill::observe_cast_movement(player);
    }
    let cfg = &server.config.physics;
    let Some(pw) = super::phys_world(server, world.id) else {
        return u.fall_vel;
    };
    let sys = &server.systems.ai.collision;
    let obj_id = unit.obj_id();
    // A standing-on-object update (any gcFlags kind) carries primary coordinates
    // in the supporting object's frame. Session already applied that local
    // transform: compose it here instead of placing the physics proxy near the
    // world origin.
    let parented = unit.transform().parent_obj_id != 0;
    let (x, y, z) = if parented {
        let pos = world.world_pos_rot(unit);
        (pos.x, pos.y, pos.z)
    } else if u
        .actor_flags
        .contains(MoveTypeActorFlags::STANDING_ON_OBJECT)
    {
        // A late frame after the supporting object vanished still has a world
        // backup; its primary deck offset is no longer a world position.
        (u.x2, u.y2, u.z2)
    } else {
        (u.x, u.y, u.z)
    };
    let on_object = parented
        || unit.core().sticky_parent() != 0
        || u.actor_flags
            .contains(MoveTypeActorFlags::STANDING_ON_OBJECT)
        || u.actor_flags
            .contains(MoveTypeActorFlags::HANGING_FROM_OBJECT);
    let now = crate::world::now_ms();
    if cfg.movement_verify_enable {
        let terrain_z = pw
            .terrain
            .as_ref()
            .map_or(0.0, |t| super::terrain::terrain_elevation(t.as_ref(), x, y));
        sys.move_verify.verify(
            obj_id,
            MoveSample {
                x,
                y,
                z,
                client_ms: i64::from(time_ms),
                server_ms: now,
                terrain_z,
                exempt: on_object,
            },
        );
    }
    let living_params = unit
        .with_unit(|u| u.unit().model_id)
        .map(|model_id| super::living::unit_params(server, model_id));
    let tracked_unit =
        unit.as_player().is_some() || unit.as_npc().is_some() || unit.as_mate().is_some();
    if !tracked_unit {
        if let Some(params) = living_params {
            pw.lock()
                .sync_living(obj_id, &params, aaemu_physics::math::Vec3::new(x, y, z));
        }
        return u.fall_vel;
    }
    if super::is_water(server, world.id, x, y, z) {
        if let Some(params) = living_params {
            pw.lock()
                .sync_living(obj_id, &params, aaemu_physics::math::Vec3::new(x, y, z));
        }
        sys.fall.reset(obj_id);
        // Landing in water breaks the fall with zero damage and no FallStun (`#40`/`#140`).
        return 0;
    }
    if on_object {
        if let Some(params) = living_params {
            pw.lock()
                .sync_living(obj_id, &params, aaemu_physics::math::Vec3::new(x, y, z));
        }
        sys.fall.reset(obj_id);
        // the tracker (path a) does not run there; path b forwards the client value
        return u.fall_vel;
    }
    let start_z = sys.fall.start_z(obj_id).unwrap_or(z);
    // Avoid blocking Tokio async worker threads on a multi-second synchronous CGF cell load during
    // `CSMoveUnitPacket`: if the cell is not yet loaded in production, fall back to lock-free
    // terrain height while `residency::tick` loads the cell on a blocking thread. Unit tests
    // (`test_files` set) keep synchronous on-query loading.
    let cell_ready = match pw.cell_of(x, y) {
        Some(cell) => {
            if pw.touch_cell(cell) {
                true
            } else if server.systems.ai.collision.test_files.get().is_some() {
                super::load_cell(server, &pw, cell);
                true
            } else {
                false
            }
        }
        None => true,
    };
    let ground = if cell_ready {
        // Coalesce `sync_living`, optional animated-house update, and the ground raycast into a
        // SINGLE `pw.lock()` acquisition instead of 4 separate locks per movement packet.
        let mut st = pw.lock();
        if let Some(params) = living_params {
            st.sync_living(obj_id, &params, aaemu_physics::math::Vec3::new(x, y, z));
        }
        if pw.has_animated_houses() {
            st.update_animated_houses_at(std::time::Instant::now());
            pw.sync_animated_houses_flag(&st);
        }
        let hit = st.raycast(
            aaemu_physics::math::Vec3::new(x, y, z + super::GROUND_PROBE_UP),
            aaemu_physics::math::Vec3::new(x, y, z - super::GROUND_PROBE_DOWN),
            super::query::mask::STATIC_TERRAIN,
            super::query::ray_flags::DEFAULT,
            &[],
        );
        drop(st);
        match hit {
            Some(h) => Some(h.pos.z),
            None => pw
                .terrain
                .as_ref()
                .map(|t| super::terrain::terrain_elevation(t.as_ref(), x, y)),
        }
    } else {
        if let Some(params) = living_params {
            pw.lock()
                .sync_living(obj_id, &params, aaemu_physics::math::Vec3::new(x, y, z));
        }
        pw.terrain
            .as_ref()
            .map(|t| super::terrain::terrain_elevation(t.as_ref(), x, y))
    };
    let landing = sys.fall.sample(obj_id, z, ground, now);
    // A landing on known ground whose reported speed is far below what the accepted positions
    // measured (the tracker's own speed and height estimate, whichever is lower).
    if let Some(estimated) = landing
        .filter(|_| ground.is_some())
        .and_then(|impact| super::fall::underreported_fall_vel(u.fall_vel, impact))
    {
        tracing::debug!(target: "sus", obj_id, reported = u.fall_vel, estimated,
            "Reported fall velocity is far below the measured landing");
        if cfg.fall_damage_enforce_server_estimate {
            return estimated;
        }
    }
    if u.fall_vel == 0 || !cfg.fall_damage_zone_cap {
        return u.fall_vel;
    }
    let land_z = ground.unwrap_or(z).min(z);
    zone_fall_vel(u.fall_vel, start_z.max(z), land_z).unwrap_or(0)
}
