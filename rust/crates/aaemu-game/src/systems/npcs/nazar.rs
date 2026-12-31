//! Nazar (`13042`) summon (`13060` / `13061`) aggro inheritance and combat-exit cleanup.

use crate::server::GameServer;
use crate::systems::skills::geometry::Target;
use crate::world::{NpcRef, WorldObject};

use super::spawn_manager;

pub(crate) const BOSS: u32 = 13042;
pub(crate) const SUMMON_SKILL: u32 = 21968;

pub(crate) fn is_summon_template(template_id: u32) -> bool {
    matches!(template_id, 13060 | 13061)
}

pub(crate) fn is_summon(npc: &NpcRef) -> bool {
    let npc = npc.data();
    npc.summoner_obj_id != 0 && is_summon_template(npc.unit.template_id)
}

pub(crate) fn summon_aggro_target(
    server: &GameServer,
    summon: &NpcRef,
    owner: &NpcRef,
    fallback: Option<&WorldObject>,
) -> Option<WorldObject> {
    let (top, current) = {
        let data = owner.data();
        let top = data
            .unit
            .skill_state
            .aggro_table
            .iter()
            .max_by_key(|(_, aggro)| aggro.total())
            .map(|(&id, _)| id);
        (top, data.unit.current_target)
    };
    let unit = WorldObject::from(summon);
    let world = server.world.world_of(&unit)?;
    let caster = Target::from(&unit);
    top.into_iter()
        .chain([current])
        .filter_map(|id| world.unit(id))
        .chain(fallback.cloned())
        .find(|target| {
            target.transform().instance_id == world.id
                && target.with_unit(|unit| !unit.unit().is_dead()) == Some(true)
                && crate::systems::skills::relation::can_attack(
                    server,
                    &caster,
                    &Target::from(target),
                )
        })
}

pub(crate) fn cleanup(server: &GameServer, owner: &NpcRef) {
    if owner.data().unit.template_id != BOSS {
        return;
    }
    let Some(world) = server.world.world_of(&WorldObject::from(owner)) else {
        return;
    };
    let _serial = server.systems.npcs.spawns.spawn_lock();
    let mut summons = world.all_npcs();
    summons.retain(|npc| {
        let data = npc.data();
        data.summoner_obj_id == owner.obj_id && is_summon_template(data.unit.template_id)
    });
    for summon in &summons {
        spawn_manager::clear_summon_combat(server, summon);
    }
    spawn_manager::cleanup_event_npcs(server, world.id, summons, false);
}
