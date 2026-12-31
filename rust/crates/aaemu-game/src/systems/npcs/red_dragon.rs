//! Red Dragon (`12411`) authored event spawn, terrain support, and ground summons cleanup.

use crate::server::GameServer;
use crate::systems::ai::{collision, npc};
use crate::world::{WorldInstance, WorldObject};

pub(crate) const BOSS: u32 = 12411;
pub(crate) const EVENT_SPAWNER: u32 = 120194;
pub(crate) const EGG: u32 = 7056;
pub(crate) const CHALLENGE_EGG: u32 = 23150;
pub(crate) const CHAIN_SCALE: u32 = 7066;
pub(crate) const SCALE_GIMMICK: u32 = 73;

pub(crate) fn is_boss(obj: &WorldObject) -> bool {
    obj.as_npc()
        .is_some_and(|n| n.data().unit.template_id == BOSS)
}

pub(crate) fn uses_event_spawner(world: &WorldInstance, template_id: u32, ids: &[u32]) -> bool {
    world.template.name == "main_world" && template_id == BOSS && (ids.is_empty() || ids == [0])
}

pub(crate) fn is_ground_summon(template_id: u32) -> bool {
    matches!(template_id, 13584 | 13612 | 13613 | 13614)
}

pub(crate) fn surface_height(
    server: &GameServer,
    world: &WorldInstance,
    x: f32,
    y: f32,
    reference_z: f32,
) -> Option<f32> {
    collision::ground_height(server, world.id, x, y, reference_z)
        .filter(|z| z.is_finite() && *z != 0.0)
        .or_else(|| {
            let heights = server.systems.npcs.heightmaps.get()?;
            heights
                .template(world.template.id)?
                .loaded_height(heights.files(), x, y)
        })
}

/// `Npc.KeepRedDragonAboveTerrain`: keep at least 3 m of clearance over the terrain.
pub(crate) fn keep_above_terrain(
    server: &GameServer,
    obj: &WorldObject,
    position: crate::systems::skills::controllers::Vec3,
) -> crate::systems::skills::controllers::Vec3 {
    if obj
        .as_npc()
        .is_none_or(|n| n.data().unit.template_id != BOSS)
    {
        return position;
    }
    let Some(world) = server.world.world_of(obj) else {
        return position;
    };
    const MINIMUM_FLIGHT_CLEARANCE: f32 = 3.0;
    let Some(terrain_z) = surface_height(server, &world, position.x, position.y, position.z) else {
        return position;
    };
    if !terrain_z.is_finite() {
        return position;
    }
    let mut result = position;
    result.z = result.z.max(terrain_z + MINIMUM_FLIGHT_CLEARANCE);
    result
}

pub(crate) fn supported_height(
    server: &GameServer,
    obj: &WorldObject,
    x: f32,
    y: f32,
    reference_z: f32,
) -> Option<f32> {
    const DIAGONAL: f32 = std::f32::consts::FRAC_1_SQRT_2;
    const FOOTPRINT: [(f32, f32); 9] = [
        (0.0, 0.0),
        (1.0, 0.0),
        (-1.0, 0.0),
        (0.0, 1.0),
        (0.0, -1.0),
        (DIAGONAL, DIAGONAL),
        (-DIAGONAL, DIAGONAL),
        (DIAGONAL, -DIAGONAL),
        (-DIAGONAL, -DIAGONAL),
    ];
    let world = server.world.world_of(obj)?;
    let radius = npc::model_size(server, obj);
    FOOTPRINT
        .into_iter()
        .filter_map(|(dx, dy)| {
            surface_height(
                server,
                &world,
                x + dx * radius,
                y + dy * radius,
                reference_z,
            )
        })
        .filter(|height| height.is_finite())
        .max_by(f32::total_cmp)
        .map(|height| height + 0.25)
}

pub(crate) fn despawn_summons(server: &GameServer, boss: &WorldObject) {
    let Some(world) = server.world.world_of(boss) else {
        return;
    };
    let _serial = server.systems.npcs.spawns.spawn_lock();
    let summons = world
        .all_npcs()
        .into_iter()
        .filter(|child| {
            let n = child.data();
            n.summoner_obj_id == boss.obj_id() && is_ground_summon(n.unit.template_id)
        })
        .collect();
    super::spawn_manager::cleanup_event_npcs(server, world.id, summons, false);
}
