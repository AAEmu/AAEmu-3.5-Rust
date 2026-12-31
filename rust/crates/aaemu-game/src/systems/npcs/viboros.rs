//! Greater Howling Abyss Viboros (`12762`) egg double-hatch guard, Ice Trap (`6297`),
//! charge retargeting, and death room cleanup (`21227`).

use std::sync::Arc;

use crate::server::GameServer;
use crate::systems::instances::encounters::howling_abyss::GREATER_WORLD;
use crate::systems::skills::geometry::{around_radius, PosUnit, Target};
use crate::systems::skills::{buffs, combat, tasks};
use crate::world::{NpcRef, WorldInstance, WorldObject};

use super::{doodad::manager as doodads, spawn_manager};

pub(crate) const EGG: u32 = 12958;
pub(crate) const HATCHLING: u32 = 12959;
pub(crate) const HATCH_SKILL: u32 = 21230;
pub(crate) const HATCH_EFFECT: u32 = 1651;
pub(crate) const ICE_TRAP: u32 = 6297;
const BOSS: u32 = 12762;
const CHARGE_CONTROLLER: u32 = 7130;
const DEATH_SKILL: u32 = 21227;
const ROOM_RADIUS: f32 = 80.0;

pub(crate) fn spawn_ice_trap(server: &GameServer, caster: &WorldObject, center: &PosUnit) {
    let Some(boss) = caster
        .as_npc()
        .filter(|npc| npc.data().unit.template_id == BOSS)
    else {
        return;
    };
    let Some(world) = server.world.world_of(caster).filter(|world| {
        world.id == center.instance_id
            && world.template.name == GREATER_WORLD
            && world
                .npc(caster.obj_id())
                .is_some_and(|registered| Arc::ptr_eq(&registered, boss))
    }) else {
        return;
    };
    let Some(trap) = doodads::create(server, &world, 0, ICE_TRAP, Some(caster), true) else {
        return;
    };
    let p = center.pos;
    {
        let mut trap = trap.data();
        trap.transform.zone_id = center.zone_id;
        trap.transform
            .set_position(p.x, p.y, p.z, p.rot_x, p.rot_y, p.rot_z);
    }
    doodads::init_doodad(server, &world, &trap);
    doodads::spawn(server, &world, &trap);
}

pub(crate) fn can_hatch(server: &GameServer, world: &WorldInstance, egg: &NpcRef) -> bool {
    world
        .npc(egg.obj_id)
        .is_some_and(|current| Arc::ptr_eq(&current, egg))
        && server
            .systems
            .npcs
            .spawns
            .despawn_field(egg.obj_id)
            .is_none()
        && !egg.data().viboros_egg_hatched
}

pub(crate) fn preserve_in_idle(server: &GameServer, actor: &WorldObject, npc: &NpcRef) -> bool {
    let has_hatchling_aggro = {
        let data = npc.data();
        data.unit.template_id == HATCHLING && !data.unit.skill_state.aggro_table.is_empty()
    };
    has_hatchling_aggro
        && server
            .world
            .world_of(actor)
            .is_some_and(|world| world.template.name == GREATER_WORLD)
}

/// Viboros can select another living threat while its charge dash continues.
pub(crate) fn may_retarget_during_charge(
    server: &GameServer,
    actor: &WorldObject,
    npc: &NpcRef,
) -> bool {
    let using_charge = {
        let data = npc.data();
        data.unit.template_id == BOSS
            && data
                .unit
                .skill_state
                .active_skill_controller
                .as_ref()
                .is_some_and(|controller| {
                    controller
                        .0
                        .template
                        .as_ref()
                        .is_some_and(|template| template.id == CHARGE_CONTROLLER)
                })
    };
    using_charge
        && server
            .world
            .world_of(actor)
            .is_some_and(|world| world.template.name == GREATER_WORLD)
}

pub(crate) fn complete_death_skill(server: &GameServer, skill: u32, caster: &WorldObject) {
    if skill != DEATH_SKILL {
        return;
    }
    if !caster
        .as_npc()
        .is_some_and(|npc| npc.data().unit.template_id == BOSS)
    {
        return;
    }
    let Some(world) = server
        .world
        .world_of(caster)
        .filter(|world| world.template.name == GREATER_WORLD)
    else {
        return;
    };
    let caster = caster.clone();
    tasks::schedule(server, 0, move |server| {
        despawn_room(&server, &world, &caster)
    });
}

fn despawn_room(server: &GameServer, world: &Arc<WorldInstance>, caster: &WorldObject) {
    let spawns = &server.systems.npcs.spawns;
    let _serial = spawns.spawn_lock();
    if !server
        .world
        .world_of(caster)
        .is_some_and(|current| Arc::ptr_eq(&current, world))
        || !world.npc(caster.obj_id()).is_some_and(|current| {
            caster
                .as_npc()
                .is_some_and(|boss| Arc::ptr_eq(&current, boss))
        })
        || !caster
            .as_npc()
            .is_some_and(|boss| boss.data().unit.is_dead())
    {
        return;
    }
    let Some(manager) = spawns.get(world.id) else {
        return;
    };
    let deadline = spawn_manager::now();
    for actor in around_radius(server, &Target::from(caster), ROOM_RADIUS, false) {
        let Some(npc) = actor
            .as_npc()
            .filter(|npc| matches!(npc.data().unit.template_id, EGG | HATCHLING))
        else {
            continue;
        };
        if !world
            .npc(npc.obj_id)
            .is_some_and(|current| Arc::ptr_eq(&current, npc))
        {
            continue;
        }
        let Some(spawner) = spawns.npc_spawner_of(npc.obj_id) else {
            continue;
        };
        spawner.set_respawn_time(0);
        manager.cancel_npc_respawn(npc);
        // Mark removal before clearing the egg buff so its OnRemove hatch sees this deadline.
        manager.add_despawn(server, actor.clone(), Some(deadline));
        buffs::remove_all_effects(server, &actor);
        crate::systems::dispatch_buff_events(server, &actor);
        combat::clear_incoming_aggro(server, &actor);
        combat::clear_all_aggro(server, &actor);
    }
}
