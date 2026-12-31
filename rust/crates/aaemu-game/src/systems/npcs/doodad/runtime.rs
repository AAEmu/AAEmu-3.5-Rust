//! Shared context of the doodad behaviour code (phase machine, phase funcs, funcs,
//! interactions). Owned by the phase-machine helper; funcs/interactions build on it.

use std::sync::Arc;

use super::data::DoodadData;
use crate::net::packet::ServerPacket;
use crate::server::GameServer;
use crate::world::{DoodadRef, PlayerRef, WorldInstance, WorldObject};

/// Everything a func / phase func `Use` needs: the server, the doodad's world and the doodad.
/// Hold the doodad's lock only briefly (`ctx.doodad.data()`), never across world calls.
pub struct DoodadCtx<'a> {
    pub server: &'a GameServer,
    pub world: Arc<WorldInstance>,
    pub doodad: DoodadRef,
    pub(super) carries_phase_requester: bool,
    pub(super) interaction_group: Option<u32>,
}

impl<'a> DoodadCtx<'a> {
    pub fn new(server: &'a GameServer, world: Arc<WorldInstance>, doodad: DoodadRef) -> Self {
        Self {
            server,
            world,
            doodad,
            carries_phase_requester: true,
            interaction_group: None,
        }
    }

    /// A context for `doodad` in its own world (`ParentWorld`: region, else
    /// `Transform.InstanceId`). `None` when that instance does not exist.
    pub fn of(server: &'a GameServer, doodad: &DoodadRef) -> Option<Self> {
        let world = server.world.world_of(&WorldObject::from(doodad))?;
        Some(Self::new(server, world, doodad.clone()))
    }

    /// The doodad as a `WorldObject`.
    pub fn obj(&self) -> WorldObject {
        WorldObject::from(&self.doodad)
    }

    /// `DoodadManager` game data.
    pub fn data(&self) -> &'a DoodadData {
        &self.server.game_data.systems.npcs.doodad
    }

    /// Validates that both endpoints (and any parent slave owning the doodad) are live and
    /// visible in `self.world`, and if `range` is `Some(r)`, within `r` metres (3D).
    pub(crate) fn can_interact_at(&self, player: &PlayerRef, range: Option<f32>) -> bool {
        if !self
            .server
            .world
            .world(self.world.id)
            .is_some_and(|world| Arc::ptr_eq(&world, &self.world))
        {
            return false;
        }
        can_interact_at(&self.world, player, &self.doodad, range)
    }

    /// `Doodad.BroadcastPacket(packet, self)` (doodads never include themselves).
    pub fn broadcast(&self, packet: &dyn ServerPacket) {
        crate::world::broadcast(&self.world, self.obj(), packet, false);
    }

    /// `caster as Character`.
    pub fn as_player(caster: Option<&WorldObject>) -> Option<&PlayerRef> {
        caster.and_then(WorldObject::as_player)
    }

    /// The character asking for the phase, if the 1.2 timer retained that requester.
    pub(super) fn phase_requester<'b>(
        &self,
        caster: Option<&'b WorldObject>,
    ) -> Option<&'b PlayerRef> {
        Self::as_player(caster).filter(|_| self.carries_phase_requester)
    }
}

/// Validates the live endpoints (and parent slave, for vehicle racks) when a valuable pack or
/// fish changes hands; mounted doodads and players may have moved or despawned since the cast
/// started.
pub(crate) fn can_interact_at(
    world: &WorldInstance,
    player: &PlayerRef,
    doodad: &DoodadRef,
    range: Option<f32>,
) -> bool {
    let player_dead = {
        let u = &player.data().unit;
        u.max_hp > 0 && u.hp <= 0
    };
    if !player.is_visible() || player_dead || !doodad.is_visible() {
        return false;
    }
    let (deleted, owner_type, parent_obj_id) = {
        let d = doodad.data();
        (d.phase.deleted, d.owner_type, d.parent_obj_id)
    };
    if deleted {
        return false;
    }
    if owner_type == crate::models::doodad::doodad_owner_type::SLAVE
        && parent_obj_id != 0
        && !world.slave(parent_obj_id).is_some_and(|s| {
            let dead = {
                let u = &s.data().unit;
                u.max_hp > 0 && u.hp <= 0
            };
            s.is_visible() && !dead
        })
    {
        return false;
    }
    if !world
        .character_by_obj_id(player.obj_id)
        .is_some_and(|p| Arc::ptr_eq(&p, player))
        || !world
            .doodad(doodad.obj_id)
            .is_some_and(|d| Arc::ptr_eq(&d, doodad))
    {
        return false;
    }
    if let Some(range) = range {
        if !range.is_finite() || range <= 0.0 {
            return false;
        }
        let dist = world
            .world_pos_rot(&WorldObject::from(player))
            .distance_to(&world.world_pos_rot(&WorldObject::from(doodad)), true);
        if !dist.is_finite() || dist > range {
            return false;
        }
    }
    true
}
