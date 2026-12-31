//! Grimghast Rift Magic Trebuchet (`107`) construction from completed sites (`6191` / `6317`)
//! via Magic Infusion (`20802`), spawning a public siege vehicle with a 500-second lifetime.

use std::sync::Arc;
use std::time::Duration;

use crate::models::transform::Transform;
use crate::server::GameServer;
use crate::systems::{quests, vehicles};
use crate::world::{SlaveRef, WorldInstance, WorldObject};

use super::runtime::DoodadCtx;

const MAGIC_INFUSION: u32 = 20802;
const MAGIC_TREBUCHET: u32 = 107;
const LIFETIME: Duration = Duration::from_secs(500);

/// Returns the last delivery and completed phases of a Grimghast construction site.
pub(crate) fn construction_phases(template: u32) -> Option<(u32, u32)> {
    match template {
        6191 => Some((16712, 16509)),
        6317 => Some((16706, 16711)),
        _ => None,
    }
}

/// The completed construction site spawns a public siege vehicle on Magic Infusion.
pub(super) fn use_completed_site(
    ctx: &DoodadCtx<'_>,
    caster: &WorldObject,
    fake_skill: u32,
    interaction_skill: u32,
) -> Option<bool> {
    if fake_skill != MAGIC_INFUSION || interaction_skill != MAGIC_INFUSION {
        return None;
    }
    let template = {
        let site = ctx.doodad.data();
        let (_, completed) = construction_phases(site.template_id)?;
        if site.func_group_id != completed {
            return None;
        }
        site.template_id
    };
    let Some(operator) = caster.as_player() else {
        return Some(false);
    };
    if !ctx
        .world
        .doodad(ctx.doodad.obj_id)
        .is_some_and(|site| Arc::ptr_eq(&site, &ctx.doodad))
        || !ctx
            .world
            .character_by_obj_id(operator.obj_id)
            .is_some_and(|player| Arc::ptr_eq(&player, operator))
    {
        return Some(false);
    }

    let position = ctx.world.world_pos_rot(&ctx.obj());
    let mut transform = Transform {
        instance_id: ctx.world.id,
        zone_id: ctx.doodad.data().transform.zone_id,
        ..Default::default()
    };
    transform.set_position(
        position.x,
        position.y,
        position.z,
        position.rot_x,
        position.rot_y,
        position.rot_z,
    );
    let Some(vehicle) = vehicles::slaves::create_core(
        ctx.server,
        &ctx.world,
        None,
        None,
        MAGIC_TREBUCHET,
        None,
        true,
        Some(transform),
        None,
    ) else {
        return Some(false);
    };
    vehicles::force_dismount(
        ctx.server,
        operator,
        vehicles::slaves::attach_reason::PREFAB_CHANGED,
    );
    schedule_expiration(ctx.server, &ctx.world, &vehicle);
    quests::events::on_world_interaction(ctx.server, operator, operator, template, 0, 0);
    Some(true)
}

fn schedule_expiration(server: &GameServer, world: &Arc<WorldInstance>, vehicle: &SlaveRef) {
    let (Some(server), Ok(runtime)) = (server.self_arc(), tokio::runtime::Handle::try_current())
    else {
        return;
    };
    let (server, world, vehicle) = (
        Arc::downgrade(&server),
        Arc::downgrade(world),
        Arc::downgrade(vehicle),
    );
    let expires = tokio::time::Instant::now() + LIFETIME;
    runtime.spawn(async move {
        tokio::time::sleep_until(expires).await;
        if let (Some(server), Some(world), Some(vehicle)) =
            (server.upgrade(), world.upgrade(), vehicle.upgrade())
        {
            expire_trebuchet(&server, &world, &vehicle);
        }
    });
}

fn expire_trebuchet(server: &GameServer, world: &Arc<WorldInstance>, vehicle: &SlaveRef) {
    let _serial = server.systems.npcs.spawns.spawn_lock();
    if !server
        .world
        .world(world.id)
        .is_some_and(|live| Arc::ptr_eq(&live, world))
        || !world
            .slave(vehicle.obj_id)
            .is_some_and(|live| Arc::ptr_eq(&live, vehicle))
    {
        return;
    }
    {
        let data = vehicle.data();
        if data.unit.template_id != MAGIC_TREBUCHET || data.summoner_obj_id != 0 {
            return;
        }
    }
    vehicles::slaves::delete(server, None, world.id, vehicle.obj_id, false);
}
