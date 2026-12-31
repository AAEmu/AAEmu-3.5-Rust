//! Kraken (`7607`) 5-region sea visibility, swim stance snapshots, and combat clearance.

use super::{visibility, Grid, PlayerRef, ViewCtx, WorldInstance, WorldObject, ZoneChange};
use crate::data::world_templates::REGION_SIZE;
use crate::models::movement::{
    GameStanceType, MoveKind, MoveType, MoveTypeActorFlags, MoveTypeFlags, UnitMove,
};
use crate::models::npc::Npc;
use crate::packets::world::SCOneUnitMovementPacket;
use crate::systems::skills::controllers::{roll_pitch_yaw_sbytes_movement, Vec3};
use crate::world::NpcRef;

pub(crate) const TEMPLATE: u32 = 7607;
pub(super) const REGIONS: i32 = 5;
pub(crate) const AGGRO_LIMIT: f32 = 225.0;
pub(crate) const MINIMUM_CLEARANCE: f32 = 10.0;
pub(crate) const COMBAT_CLEARANCE: f32 = 12.0;

pub(crate) fn step_seconds(delta_ms: i64) -> f64 {
    delta_ms.clamp(0, 250) as f64 / 1000.0
}

pub(crate) fn swim_height(spawn_height: f32, spawn_surface: f32, surface: f32) -> f32 {
    surface - (spawn_surface - spawn_height).max(0.0)
}

pub(crate) fn combat_destination(owner: Vec3, target: Vec3, radii: f32, clearance: f32) -> Vec3 {
    let separation = radii.max(0.0) + clearance;
    let horizontal = (separation.powi(2) - (target.z - owner.z).powi(2))
        .max(0.0)
        .sqrt();
    let (dx, dy) = (owner.x - target.x, owner.y - target.y);
    let direction = if dx * dx + dy * dy > 0.0001 {
        let length = dx.hypot(dy);
        (dx / length, dy / length)
    } else {
        (1.0, 0.0)
    };
    Vec3::new(
        target.x + direction.0 * horizontal,
        target.y + direction.1 * horizontal,
        owner.z,
    )
}

pub(crate) fn is_kraken(obj: &WorldObject) -> bool {
    obj.as_npc()
        .is_some_and(|npc| npc.data().unit.template_id == TEMPLATE)
}

pub(crate) fn activation_radius(configured: f32) -> f32 {
    configured.max((REGIONS + 1) as f32 * REGION_SIZE as f32 * std::f32::consts::SQRT_2)
}

type Region = (i32, i32);

fn in_range(from: Region, to: Region) -> bool {
    (from.0 - to.0).abs() <= REGIONS && (from.1 - to.1).abs() <= REGIONS
}

impl WorldInstance {
    pub(super) fn move_kraken_visibility(
        &self,
        grid: &mut Grid,
        obj: &WorldObject,
        old: Option<Region>,
        new: Region,
        ctx: &ViewCtx<'_>,
        changes: &mut Vec<ZoneChange>,
    ) {
        if let Some(old) = old {
            self.remove_kraken_observers(grid, obj, old, Some(new));
            Self::region_remove_object(grid, old, obj.obj_id());
        } else if let Some(npc) = obj.as_npc() {
            grid.krakens.insert(obj.obj_id(), npc.clone());
        }
        self.region_add_object(grid, new, obj, changes);
        obj.core().set_region(Some((self.id, new.0, new.1)));
        if obj.is_visible() {
            self.each_neighbor_within(new, REGIONS, |region| {
                if old.is_none_or(|old| !in_range(region, old)) {
                    self.add_to_characters(grid, region, obj, ctx);
                }
            });
        }
    }

    pub(super) fn remove_kraken_observers(
        &self,
        grid: &Grid,
        obj: &WorldObject,
        old: Region,
        new: Option<Region>,
    ) {
        self.each_neighbor_within(old, REGIONS, |region| {
            if new.is_some_and(|new| in_range(region, new)) {
                return;
            }
            for player in grid
                .objects(region)
                .iter()
                .filter_map(WorldObject::as_player)
            {
                visibility::remove_visible_object(self, obj, player);
            }
        });
    }

    pub(super) fn update_player_kraken_visibility(
        &self,
        grid: &Grid,
        player: &PlayerRef,
        old: Option<Region>,
        new: Option<Region>,
        ctx: Option<&ViewCtx<'_>>,
    ) {
        for npc in grid.krakens.values() {
            let Some((_, x, y)) = npc.region() else {
                continue;
            };
            let saw = old.is_some_and(|old| in_range(old, (x, y)));
            let sees = new.is_some_and(|new| in_range(new, (x, y)));
            let obj = WorldObject::from(npc);
            match (saw, sees, ctx) {
                (false, true, Some(ctx)) if obj.is_visible() => {
                    visibility::add_visible_object(self, &obj, player, ctx);
                }
                (true, false, _) => visibility::remove_visible_object(self, &obj, player),
                _ => {}
            }
        }
    }
}

fn stance(npc: &Npc) -> GameStanceType {
    if npc.unit.is_in_battle {
        GameStanceType::CO_SWIM
    } else {
        GameStanceType::SWIM
    }
}

pub(crate) fn track_movement(obj: &WorldObject, movement: &mut MoveType) {
    let (Some(npc), MoveKind::Unit(unit)) = (obj.as_npc(), &mut movement.kind) else {
        return;
    };
    let mut npc = npc.data();
    if npc.unit.template_id != TEMPLATE {
        return;
    }
    npc.kraken_velocity = [unit.vel_x, unit.vel_y];
    unit.stance = stance(&npc);
}

pub(super) fn visibility_movement(npc: &NpcRef, now_ms: i64) -> SCOneUnitMovementPacket {
    let data = npc.data();
    let position = data.unit.transform;
    let (rx, ry, rz) =
        roll_pitch_yaw_sbytes_movement(position.rot_x, position.rot_y, position.rot_z);
    let [vel_x, vel_y] = data.kraken_velocity;
    let moving = vel_x != 0 || vel_y != 0;
    let mut movement = MoveType::new(MoveKind::Unit(UnitMove {
        x: position.x,
        y: position.y,
        z: position.z,
        vel_x,
        vel_y,
        rotation_x: rx,
        rotation_y: ry,
        rotation_z: rz,
        delta_movement: [0, if moving { 127 } else { 0 }, 0],
        stance: stance(&data),
        actor_flags: MoveTypeActorFlags(if moving { 4 } else { 3 }),
        alertness: data.current_alertness,
        ..Default::default()
    }));
    movement.flags = if data.unit.is_in_battle {
        MoveTypeFlags::MOVING | MoveTypeFlags::IN_COMBAT
    } else {
        MoveTypeFlags::MOVING
    };
    movement.time = now_ms.rem_euclid(86_400_000) as u32;
    SCOneUnitMovementPacket {
        obj_id: npc.obj_id,
        move_type: movement,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opcodes::sc;
    use crate::test_support::{spawn_player, test_character, test_server, TestClient};
    use crate::world::Entity;

    #[tokio::test]
    async fn kraken_is_visible_within_five_regions_and_sends_swim_snapshot() {
        let server = test_server();
        let world = server.world.world(0).unwrap();
        let ctx = server.view_ctx();
        // Player at region (0, 0), Kraken at region (4, 0) = 4 regions away (>2 default, <=5 Kraken).
        let mut client = TestClient::new(&server, 1, 1001);
        let _player = spawn_player(
            &server,
            &client,
            test_character(1, "Sailor", 10.0, 10.0),
            100,
        );
        client.drain_untagged();

        let kraken = Entity::new(200, Npc::new(TEMPLATE));
        kraken
            .data()
            .unit
            .transform
            .set_xyz(4.0 * REGION_SIZE as f32 + 10.0, 10.0, 95.0);
        world.spawn(&kraken, &ctx);

        let ops: Vec<u16> = client
            .drain_untagged()
            .into_iter()
            .map(|(op, _)| op)
            .collect();
        assert!(ops.contains(&sc::SCUnitStatePacket));
        assert!(ops.contains(&sc::SCOneUnitMovementPacket));
    }

    #[test]
    fn combat_destination_keeps_clearance_outside_dead_zone() {
        let dest = combat_destination(
            Vec3::new(100.0, 100.0, 90.0),
            Vec3::new(105.0, 100.0, 90.0),
            5.0,
            COMBAT_CLEARANCE,
        );
        let dist = ((dest.x - 105.0).powi(2) + (dest.y - 100.0).powi(2)).sqrt();
        assert!((dist - (5.0 + COMBAT_CLEARANCE)).abs() < 1e-4);
    }
}
