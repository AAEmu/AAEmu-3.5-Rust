//! Twisted Gate Spawn (`9830`) 70%/30% health phases, native portal (`4587`), and Mistfiends (`9860`).

use std::sync::Arc;

use crate::server::GameServer;
use crate::systems::skills::geometry::{self, Target};
use crate::systems::skills::state::SkillRun;
use crate::world::{NpcRef, WorldInstance, WorldObject};

use super::{doodad::manager as doodads, npc::spawner::SpawnEffectParams, spawn_manager};

pub(crate) const BOSS: u32 = 9830;
pub(crate) const PORTAL_SKILL: u32 = 17450;
pub(crate) const PORTAL_DOODAD: u32 = 4587;
pub(crate) const MISTFIEND: u32 = 9860;
pub(crate) const MISTFIEND_EFFECT: u32 = 1239;

pub(crate) fn portal_phase_due(boss: &NpcRef, phases: u8) -> bool {
    let unit = &boss.data().unit;
    let threshold = match phases {
        0 => 70,
        1 => 30,
        _ => return false,
    };
    unit.hp > 0 && unit.max_hp > 0 && i64::from(unit.hp) * 100 <= i64::from(unit.max_hp) * threshold
}

fn active(boss: &NpcRef) -> bool {
    let unit = &boss.data().unit;
    !unit.is_dead() && unit.is_in_battle
}

pub(crate) fn spawn_portal(
    server: &GameServer,
    caster: &WorldObject,
    boss: &NpcRef,
    target: &Target,
    skill: &SkillRun,
) {
    let Some(world) = server.world.world_of(caster) else {
        return;
    };
    let _serial = server.systems.npcs.spawns.spawn_lock();
    // The plot visits the summon event repeatedly. Zero reserves one portal per cast.
    if !active(boss) || skill.cancelled() || !skill.mark_cast_effect_once(0) {
        return;
    }
    let Some(portal) = doodads::create(server, &world, 0, PORTAL_DOODAD, Some(caster), true) else {
        return;
    };
    let position = geometry::world_pos(server, target);
    let (_, zone_id) = geometry::instance_and_zone(target);
    {
        let mut data = portal.data();
        data.transform.zone_id = zone_id;
        data.transform.set_position(
            position.x,
            position.y,
            position.z,
            position.rot_x,
            position.rot_y,
            position.rot_z,
        );
    }
    doodads::init_doodad(server, &world, &portal);
    doodads::spawn(server, &world, &portal);
}

fn mistfiends(world: &WorldInstance, owner_id: u32) -> impl Iterator<Item = NpcRef> {
    world.all_npcs().into_iter().filter(move |npc| {
        let data = npc.data();
        data.summoner_obj_id == owner_id && data.unit.template_id == MISTFIEND
    })
}

pub(crate) fn spawn_mistfiend(
    server: &GameServer,
    world: &Arc<WorldInstance>,
    caster: &WorldObject,
    boss: &NpcRef,
    skill: &SkillRun,
    lifetime: f32,
) {
    let _serial = server.systems.npcs.spawns.spawn_lock();
    if !active(boss) || skill.cancelled() || !skill.mark_cast_effect_once(MISTFIEND_EFFECT) {
        return;
    }
    let count = mistfiends(world, boss.obj_id)
        .filter(|npc| !npc.data().unit.is_dead())
        .take(2)
        .count();
    if count == 2 {
        return;
    }
    let manager = server.systems.npcs.spawns.get_or_create(world);
    let Some(spawner) = manager.get_npc_spawner_at(server, MISTFIEND, caster) else {
        return;
    };
    let mut position = spawner.position();
    let angle = position.yaw + if count == 0 { -0.65 } else { 0.65 };
    position.x += angle.cos() * 3.5;
    position.y += angle.sin() * 3.5;
    spawner.set_position(position);
    spawner.set_respawn_time(0);
    spawner.do_spawn_effect(
        server,
        spawner.id,
        &SpawnEffectParams {
            use_summoner_faction: true,
            use_summoner_aggro_target: false,
            ..Default::default()
        },
        Some(caster),
        Some(caster),
    );
    let (top_aggro, target_id) = {
        let data = boss.data();
        let top = data
            .unit
            .skill_state
            .aggro_table
            .iter()
            .max_by_key(|(_, aggro)| aggro.total())
            .map(|(&id, _)| id);
        (top, data.unit.current_target)
    };
    let target = top_aggro
        .into_iter()
        .chain([target_id])
        .filter_map(|id| world.object(id))
        .find(|unit| {
            unit.is_unit()
                && !crate::systems::ai::npc::is_dead(unit)
                && crate::systems::ai::combat::can_attack(server, caster, unit)
        });
    for npc in spawner.spawned_npcs().into_values().flatten() {
        npc.data().summoner_obj_id = boss.obj_id;
        let npc_obj = WorldObject::from(&npc);
        if lifetime > 0.0 {
            let deadline = spawn_manager::add_secs(spawn_manager::now(), f64::from(lifetime));
            manager.add_despawn(server, npc_obj, Some(deadline));
        }
        if let (Some(ai), Some(target)) = (server.systems.hooks.ai.get(), target.as_ref()) {
            ai.npc_engage(server, &npc, target);
            let target = target.clone();
            crate::systems::ai::manager::post(server, npc.obj_id, move |ai| {
                crate::systems::ai::behaviors::set_target(ai, Some(&target));
                ai.go_to_combat();
            });
        }
    }
}

pub(crate) fn cleanup(server: &GameServer, boss: &NpcRef) {
    if boss.data().unit.template_id != BOSS {
        return;
    }
    let Some(world) = server.world.world_of(&WorldObject::from(boss)) else {
        return;
    };
    let _serial = server.systems.npcs.spawns.spawn_lock();
    spawn_manager::cleanup_event_npcs(
        server,
        world.id,
        mistfiends(&world, boss.obj_id).collect(),
        false,
    );
    for portal in world.all_doodads() {
        let owned = {
            let data = portal.data();
            data.template_id == PORTAL_DOODAD
                && data.owner_obj_id == boss.obj_id
                && !data.phase.deleted
        };
        if owned {
            super::doodad::manager::delete(server, &world, &portal);
            server.ids.object.release_id(portal.obj_id);
            spawn_manager::forget_object(server, portal.obj_id);
        }
    }
}
