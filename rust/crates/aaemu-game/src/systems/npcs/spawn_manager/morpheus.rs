//! Lifecycle of the cannon (`8775`) and artillery (`8776`) spawners on Morpheus's (`8766`) ship.

use std::sync::Arc;

use crate::server::GameServer;
use crate::systems::skills::{combat, skill};
use crate::world::{NpcRef, WorldInstance, WorldObject};

use super::SpawnManager;

const BOSS: u32 = 8766;
const CANNON: u32 = 8775;
const ARTILLERY: u32 = 8776;

pub(in crate::systems::npcs) fn is_cannon(template_id: u32) -> bool {
    matches!(template_id, CANNON | ARTILLERY)
}

pub(super) fn is_boss(npc: &NpcRef) -> bool {
    npc.data().unit.template_id == BOSS
}

pub(in crate::systems::npcs) fn boss_is_alive(server: &GameServer, world_id: Option<u32>) -> bool {
    world_id
        .and_then(|id| server.world.world(id))
        .is_some_and(|world| has_living_boss(server, &world))
}

fn has_living_boss(server: &GameServer, world: &WorldInstance) -> bool {
    let living_boss = |npc: &NpcRef| {
        let unit = &npc.data().unit;
        unit.template_id == BOSS && !unit.is_dead()
    };
    if server
        .systems
        .npcs
        .spawns
        .get(world.id)
        .is_some_and(|manager| {
            manager
                .inner()
                .npc_spawners
                .values()
                .flatten()
                .filter(|s| s.unit_id == BOSS)
                .any(|spawner| {
                    spawner.any_spawned(|npc| {
                        living_boss(npc)
                            && world
                                .npc(npc.obj_id)
                                .is_some_and(|current| Arc::ptr_eq(&current, npc))
                    })
                })
        })
    {
        return true;
    }
    // Manually created bosses can be registered without an authored spawner.
    world.all_npcs().iter().any(living_boss)
}

pub(in crate::systems::npcs) fn on_npc_died(server: &GameServer, boss: &NpcRef) {
    if !is_boss(boss) {
        return;
    }
    let Some(world) = server.world.world_of(&WorldObject::from(boss)) else {
        return;
    };
    let _serial = server.systems.npcs.spawns.spawn_lock();
    if world
        .npc(boss.obj_id)
        .is_some_and(|n| Arc::ptr_eq(&n, boss))
    {
        despawn_cannons(server, &world);
    }
}

pub(in crate::systems::npcs) fn cleanup_if_orphaned(server: &GameServer, world: &WorldInstance) {
    let _serial = server.systems.npcs.spawns.spawn_lock();
    if !has_living_boss(server, world) {
        despawn_cannons(server, world);
    }
}

fn despawn_cannons(server: &GameServer, world: &WorldInstance) {
    let spawns = &server.systems.npcs.spawns;
    let manager = spawns.get(world.id);
    let mut cannons = world.all_npcs();
    cannons.retain(|npc| is_cannon(npc.data().unit.template_id));
    if let Some(manager) = &manager {
        include_pending_cannons(manager, &mut cannons);
    }
    for npc in cannons {
        let Some(spawner) = spawns.npc_spawner_of(npc.obj_id) else {
            continue;
        };
        if let Some(manager) = &manager {
            manager.cancel_npc_timers(&npc);
        }
        if world.npc(npc.obj_id).is_some_and(|n| Arc::ptr_eq(&n, &npc)) {
            let obj = WorldObject::from(&npc);
            skill::interrupt_skills(server, &obj);
            combat::clear_incoming_aggro(server, &obj);
            combat::clear_all_aggro(server, &obj);
            crate::systems::ai::combat::clear_all_aggro_targets_and_check_combat_state(
                server, &obj,
            );
            spawner.despawn(server, &npc);
        } else if server.world.object(npc.obj_id).is_some() {
            continue;
        }
        spawner.reopen_encounter_spawn();
        server.systems.economy.loot.forget(npc.obj_id);
        spawns.forget_object(npc.obj_id);
        server.ids.object.release_id(npc.obj_id);
    }
}

fn include_pending_cannons(manager: &SpawnManager, cannons: &mut Vec<NpcRef>) {
    // A cannon looted before its respawn has left the world, but its timer still owns the ID.
    for queue in [&manager.respawns, &manager.despawns] {
        let pending: Vec<_> = queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .filter_map(|entry| entry.obj.as_npc().cloned())
            .collect();
        for npc in pending {
            if is_cannon(npc.data().unit.template_id)
                && !cannons.iter().any(|known| Arc::ptr_eq(known, &npc))
            {
                cannons.push(npc);
            }
        }
    }
}
