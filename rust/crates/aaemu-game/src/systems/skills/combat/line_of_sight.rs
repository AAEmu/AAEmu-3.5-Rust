//! 3.5 combat line of sight (`AAC3500` 5e23fb2): hostile skills and auto-attacks require a clear
//! ray from the caster's chest to the target's chest.
//!
//! The ray is blocked by static geometry (brushes; the Rust collision world already collides
//! doors and houses too, see below) and by the current phase mesh of door/gate doodads. Friendly
//! effects, doodads, ships, pets and other non-character targets keep the old range-only rules.
//! Non-finite coordinates fail closed.

use std::sync::Arc;

use crate::server::GameServer;
use crate::systems::ai::collision::query::{mask, ray_flags};
use crate::systems::ai::collision::world::{ObjKind, Owner};
use crate::systems::skills::geometry::{world_pos, Target};
use crate::systems::skills::relation::relation_to;
use crate::systems::skills::types::RelationState;
use crate::world::WorldObject;

/// Chest height above the unit's foot position used for both ends of the ray.
pub const CHEST_HEIGHT_METRES: f32 = 1.2;
/// The ray starts this far from the caster, so geometry the caster hugs does not block casts.
pub const CASTER_CLEARANCE_METRES: f32 = 0.25;
/// The ray ends this far before the target centre, so a target flush against a wall is reachable.
pub const TARGET_CLEARANCE_METRES: f32 = 0.10;

/// Kill switch `AAEMU_COMBAT_LOS=0`, or `World.CombatLineOfSightEnabled=false`.
pub fn enabled(server: &GameServer) -> bool {
    if std::env::var("AAEMU_COMBAT_LOS").is_ok_and(|v| v == "0") {
        return false;
    }
    server.config.world.combat_line_of_sight_enabled
}

/// A model reference is a door/gate barrier when its file name carries a `door` or `gate` token
/// (case-insensitive), e.g. `door_default.cgf` or `env.water_gate`.
pub fn is_barrier_model(uri: &str) -> bool {
    if uri.trim().is_empty() {
        return false;
    }
    let file = uri.rsplit(['/', '\\']).next().unwrap_or(uri);
    let file = file.to_ascii_lowercase();
    file.contains("door") || file.contains("gate")
}

/// Drops hostile units hidden behind static geometry or a closed door from `targets`
/// (`Skill.FilterTargetsByLineOfSight`). Friendly effects, doodads, ships and other units stay.
pub fn filter_targets_by_line_of_sight(
    server: &GameServer,
    caster: &WorldObject,
    targets: &mut Vec<Target>,
) {
    if !enabled(server) || targets.is_empty() {
        return;
    }
    let caster_target = Target::Obj(caster.clone());
    targets.retain(|target| !blocks(server, caster, &caster_target, target));
}

/// True when `target` must not be hit by `caster`: a wall or a closed door hides it.
pub fn blocks(
    server: &GameServer,
    caster: &WorldObject,
    caster_target: &Target,
    target: &Target,
) -> bool {
    if !enabled(server) {
        return false;
    }
    let Some(obj) = target.as_obj() else {
        return false;
    };
    // Offensive hits on mobs and players only: doodads, ships, pets and other units keep
    // range-only rules.
    if obj.as_npc().is_none() && obj.as_player().is_none() {
        return false;
    }
    if obj.obj_id() == caster.obj_id() {
        return false;
    }
    let (Some(caster_world), Some(target_world)) = (
        super::super::geometry::world_of(server, caster),
        super::super::geometry::world_of(server, obj),
    ) else {
        return false;
    };
    if !Arc::ptr_eq(&caster_world, &target_world) {
        return false;
    }
    if relation_to(server, caster_target, target) == RelationState::Friendly {
        return false;
    }
    let caster_pos = world_pos(server, caster_target);
    let target_pos = world_pos(server, target);
    let from = [
        caster_pos.x,
        caster_pos.y,
        caster_pos.z + CHEST_HEIGHT_METRES,
    ];
    let to = [
        target_pos.x,
        target_pos.y,
        target_pos.z + CHEST_HEIGHT_METRES,
    ];
    is_occluded(server, caster_world.id, from, to)
}

/// Clips the chest ray by the clearances and asks the collision world whether static geometry or
/// a door/gate obstacle blocks it. A segment with non-finite endpoints counts as blocked.
pub fn is_occluded(server: &GameServer, instance_id: u32, from: [f32; 3], to: [f32; 3]) -> bool {
    if !is_finite(from) || !is_finite(to) {
        return true;
    }
    let (dx, dy, dz) = (to[0] - from[0], to[1] - from[1], to[2] - from[2]);
    let length = (dx * dx + dy * dy + dz * dz).sqrt();
    if !length.is_finite() || length <= CASTER_CLEARANCE_METRES + TARGET_CLEARANCE_METRES {
        return false;
    }
    let scale = 1.0 / length;
    let start = [
        from[0] + dx * scale * CASTER_CLEARANCE_METRES,
        from[1] + dy * scale * CASTER_CLEARANCE_METRES,
        from[2] + dz * scale * CASTER_CLEARANCE_METRES,
    ];
    let end = [
        to[0] - dx * scale * TARGET_CLEARANCE_METRES,
        to[1] - dy * scale * TARGET_CLEARANCE_METRES,
        to[2] - dz * scale * TARGET_CLEARANCE_METRES,
    ];
    ray_blocked(server, instance_id, start, end)
}

fn is_finite(p: [f32; 3]) -> bool {
    p.iter().all(|v| v.is_finite())
}

/// The collision ray hits static geometry, or a non-door collider is skipped until the next hit.
/// Only `Owner::Brush`/`Owner::Vegetation` static geometry and a cataloged door/gate doodad phase
/// block combat sight; houses, gimmicks, ships, units and ordinary doodads never do.
fn ray_blocked(server: &GameServer, instance_id: u32, from: [f32; 3], to: [f32; 3]) -> bool {
    let mut ignored: Vec<(ObjKind, u32)> = Vec::new();
    for _ in 0..64 {
        let hit = crate::systems::ai::collision::raycast_ignoring_objects(
            server,
            instance_id,
            from,
            to,
            mask::STATIC,
            ray_flags::DEFAULT,
            &ignored,
        );
        let Some(Some(hit)) = hit else {
            return false;
        };
        match hit.owner {
            Some(Owner::Brush { .. }) | Some(Owner::Vegetation { .. }) => return true,
            Some(Owner::Object {
                kind: ObjKind::Doodad,
                obj_id,
            }) => {
                if door_obstacle(server, instance_id, obj_id) {
                    return true;
                }
                ignored.push((ObjKind::Doodad, obj_id));
            }
            Some(Owner::Object { kind, obj_id }) => ignored.push((kind, obj_id)),
            _ => return false,
        }
    }
    false
}

/// A live door/gate doodad whose current phase model is a barrier (`DoodadObstacleCatalog` and
/// `DoodadObstacleCollision`): the template must be collidable and the phase model a door/gate.
fn door_obstacle(server: &GameServer, instance_id: u32, obj_id: u32) -> bool {
    let Some(world) = server.world.world(instance_id) else {
        return false;
    };
    let Some(doodad) = world.doodad(obj_id) else {
        return false;
    };
    let (template_id, func_group_id) = {
        let d = doodad.data();
        (d.template_id, d.func_group_id)
    };
    let data = &server.game_data.systems.npcs.doodad;
    let Some(template) = data.template(template_id) else {
        return false;
    };
    if template.no_collision {
        return false;
    }
    server
        .game_data
        .systems
        .ai
        .collision
        .func_group_model(func_group_id)
        .is_some_and(is_barrier_model)
}
