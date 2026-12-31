//! The vehicle branches of `CSMoveUnitPacket.Execute` (`ShipRequestMoveType`,
//! `VehicleMoveType`, the mate / riding / standing-on parts of `UnitMoveType`), called by
//! `world::session::move_unit`.

use crate::models::movement::{
    get_slave_rotation_in_degrees, MoveType, MoveTypeActorFlags, MoveTypeFlags, ShipRequestMove,
    UnitMove, VehicleMove,
};
use crate::packets::world::SCOneUnitMovementPacket;
use crate::server::GameServer;
use crate::world::{MateRef, PlayerRef, WorldInstance, WorldObject};

use super::{broadcast, mates};

/// `ShipRequestMoveType`: the driver's throttle / steering request (the physics moves the ship
/// and sends the movement packets).
pub fn ship_request(
    server: &GameServer,
    character: &PlayerRef,
    target: &WorldObject,
    r: &ShipRequestMove,
) {
    let Some(ship) = target.as_slave() else {
        return;
    };
    if !controls_slave(character, ship) {
        return;
    }
    {
        let mut d = ship.data();
        d.throttle_request = r.throttle;
        d.steering_request = r.steering;
    }
    super::ship_physics::set_request(server, ship, r.throttle, r.steering);
    // Make sure driver is attached to the ship
    attach_if_needed(server, character, target);
}

fn controls_slave(character: &PlayerRef, slave: &crate::world::SlaveRef) -> bool {
    if character.data().attached_point != super::data::attach_point::DRIVER {
        return false;
    }
    slave
        .data()
        .attached_characters
        .iter()
        .any(|(point, id)| *point == super::data::attach_point::DRIVER && *id == character.obj_id)
}

fn attach_if_needed(server: &GameServer, character: &PlayerRef, parent: &WorldObject) {
    let me = WorldObject::from(character);
    if me.transform().parent_obj_id == parent.obj_id() {
        return;
    }
    if let Some(world) = super::world_of(server, &me) {
        crate::systems::npcs::doodad::funcs::world::attach_keeping_world(&world, parent, &me);
    }
}

/// A seated slave passenger follows the server's attachment until the discard packet.
/// A late walking update must not detach the driver before the next steering request.
pub fn player_bound_to_slave(world: &WorldInstance, player: &PlayerRef) -> bool {
    let (parent, point) = {
        let c = player.data();
        (c.unit.transform.parent_obj_id, c.attached_point)
    };
    point != super::data::attach_point::NONE
        && world.slave(parent).is_some_and(|s| {
            s.data()
                .attached_characters
                .iter()
                .any(|(p, id)| *p == point && *id == player.obj_id)
        })
}

/// `#317`: a player bonded to a doodad bench whose parent is a `Transfer` stays locked to that
/// bench while `transform.parent_obj_id == seat.obj_id`; incoming `CSMoveUnitPacket` frames
/// must not overwrite its local offset or detach it.
pub fn player_bound_to_transfer_seat(world: &WorldInstance, player: &PlayerRef) -> bool {
    let (parent, bonding_obj_id) = {
        let c = player.data();
        (
            c.unit.transform.parent_obj_id,
            c.bonding.map_or(0, |b| b.owner_obj_id),
        )
    };
    if bonding_obj_id == 0 || parent != bonding_obj_id {
        return false;
    }
    world
        .doodad(bonding_obj_id)
        .is_some_and(|seat| world.transfer(seat.data().parent_obj_id).is_some())
}

/// `VehicleMoveType`: a land vehicle driven by the client.
pub fn vehicle_move(
    server: &GameServer,
    world: &WorldInstance,
    character: &PlayerRef,
    target: &WorldObject,
    mt: &MoveType,
    v: &VehicleMove,
) {
    let Some(car) = target.as_slave() else {
        return;
    };
    if !controls_slave(character, car) {
        return;
    }
    if server
        .systems
        .ai
        .physics
        .world(world.id)
        .is_some_and(|physics| physics.has_ship(car.obj_id))
    {
        tracing::debug!(
            obj_id = car.obj_id,
            "Ignoring vehicle movement for a physics-driven ship"
        );
        return;
    }
    // `#359`: after Rider's Escape relocates a land vehicle, drop in-flight client `VehicleMove`
    // packets whose coordinates are still closer to the pre-escape departure point than to the
    // new server position so a seated driver cannot snap the vehicle back.
    if let Some(departure) = car.data().driver_escape_departure {
        let cur = world.world_pos_rot(target);
        let dist_old_sq = (v.x - departure[0]).powi(2)
            + (v.y - departure[1]).powi(2)
            + (v.z - departure[2]).powi(2);
        let dist_new_sq = (v.x - cur.x).powi(2) + (v.y - cur.y).powi(2) + (v.z - cur.z).powi(2);
        if dist_old_sq < dist_new_sq {
            tracing::debug!(
                obj_id = car.obj_id,
                "Ignoring pre-escape stale VehicleMove frame"
            );
            return;
        }
        car.data().driver_escape_departure = None;
    }
    if !crate::world::move_guard::guard_vehicle_move(server, world, character, target, v) {
        return;
    }
    let (rx, ry, rz) = get_slave_rotation_in_degrees(v.rotation_x, v.rotation_y, v.rotation_z);
    attach_if_needed(server, character, target);
    {
        let mut s = car.data();
        s.unit.transform.set_position(v.x, v.y, v.z, rx, ry, rz);
        const SCALE: f32 = 30.0 / i16::MAX as f32;
        s.vehicle_velocity = [
            f32::from(v.vel_x) * SCALE,
            f32::from(v.vel_y) * SCALE,
            f32::from(v.vel_z) * SCALE,
        ];
    }
    crate::world::move_guard::record_world_position(server, character, target);
    broadcast(
        server,
        target,
        &SCOneUnitMovementPacket {
            obj_id: car.obj_id,
            move_type: mt.clone(),
        },
        true,
    );
    // FinalizeTransform: propagate position updates to all children
    let changes = world.add_visible_object(target, &server.view_ctx());
    crate::world::session::handle_zone_changes(server, changes);
}

/// The `targetUnit is Mate` part of `UnitMoveType`: buff removal and passengers' buff removal.
/// Distance-based riding mileage (`#160`) is recorded after the transform updates in
/// [`on_mate_unit_moved`].
pub fn on_mate_unit_move(
    server: &GameServer,
    _character: &PlayerRef,
    mate: &MateRef,
    u: &UnitMove,
) {
    let obj = WorldObject::from(mate);
    remove_effects(server, &obj, u);
    let passengers = mate.data().passengers.clone();
    for (_, info) in passengers {
        if let Some(p) = server.world.character_by_obj_id(info.obj_id) {
            remove_effects(server, &WorldObject::from(&p), u);
        }
    }
}

/// Post-transform riding mileage update for an owned mate (`#160`).
pub fn on_mate_unit_moved(
    server: &GameServer,
    character: &PlayerRef,
    mate: &MateRef,
    previous_world_position: [f32; 3],
    same_world_frame: bool,
    is_skill_controller: bool,
    observed_at_ms: i64,
) {
    mates::record_riding_mileage(
        server,
        character,
        mate,
        previous_world_position,
        same_world_frame,
        is_skill_controller,
        observed_at_ms,
    );
}

/// `CSMoveUnitPacket.RemoveEffects(unit, moveType)`.
fn remove_effects(server: &GameServer, obj: &WorldObject, u: &UnitMove) {
    if u.vel_x != 0 || u.vel_y != 0 || u.vel_z != 0 {
        crate::systems::skills::buffs::trigger_remove_on(
            server,
            obj,
            crate::systems::skills::types::BuffRemoveOn::Move,
            0,
        );
        crate::systems::dispatch_buff_events(server, obj);
    }
}

/// The `player.IsRiding` part of `UnitMoveType` for a character target: a riding character
/// without a parent is re-attached to its first active mate; `true` = the movement is ignored.
pub fn player_riding(server: &GameServer, character: &PlayerRef, player: &PlayerRef) -> bool {
    if !player.data().is_riding {
        return false;
    }
    let me = WorldObject::from(player);
    if me.transform().parent_obj_id == 0 {
        let (instance, char_id) = {
            let c = character.data();
            (c.unit.transform.instance_id, c.id)
        };
        let mate = server
            .systems
            .vehicles
            .mates
            .get(instance)
            .get_active_mates(char_id)
            .into_iter()
            .next();
        if let Some(m) = mate {
            if let Some(world) = super::world_of(server, &me) {
                world.attach_child(&WorldObject::from(&m), &me);
                me.with_transform(mates::reset_rider_transform);
            }
        }
    }
    tracing::debug!(
        "{} IsRiding, ignoring movement request",
        player.data().unit.name
    );
    true
}

/// `CSMoveUnitPacket.IsBoardedOnTransfer(unit)`: a character whose sticky parent is a transfer
/// that lists it in `AttachedCharacters`.
pub fn is_boarded_on_transfer(world: &WorldInstance, unit: &WorldObject) -> bool {
    if unit.as_player().is_none() {
        return false;
    }
    world
        .sticky_parent(unit)
        .and_then(|s| s.as_transfer().cloned())
        .is_some_and(|t| {
            t.data()
                .attached_characters
                .iter()
                .any(|(_, id)| *id == unit.obj_id())
        })
}

/// Parents the moving unit to its supporting object, or detaches it. The actor's
/// standing flag carries the GC block independently of the movement header: a
/// controller update can retain that block while clearing the header flag.
pub fn standing_on(world: &WorldInstance, target: &WorldObject, mt: &MoveType, u: &UnitMove) {
    let (current, parent) = resolve_support(world, target, mt, u);
    match (current, parent) {
        (c, None) if c != 0 => {
            // No longer standing on object
            world.detach_child(target);
        }
        (0, Some(p)) => world.attach_child(&p, target),
        (c, Some(p)) if c != p.obj_id() => {
            world.detach_child(target);
            world.attach_child(&p, target);
        }
        _ => {}
    }
}

/// The part of [`standing_on`] that changes nothing: the unit's current parent id and the
/// object the packet claims it stands on (`None` = not standing on anything). `gc_id` is a
/// client-chosen object id, so callers that care must validate the result (the movement guard).
pub fn resolve_support(
    world: &WorldInstance,
    target: &WorldObject,
    mt: &MoveType,
    u: &UnitMove,
) -> (u32, Option<WorldObject>) {
    let standing = mt.flags.contains(MoveTypeFlags::STANDING_ON_OBJECT)
        || u.actor_flags
            .contains(MoveTypeActorFlags::STANDING_ON_OBJECT);
    let current = target.transform().parent_obj_id;
    // GcId 1 means the current parent, not a request to detach from it.
    let parent_id = if u.gc_id == 1 { current } else { u.gc_id };
    let parent = if standing && parent_id != 0 {
        world.object(parent_id).filter(|o| {
            matches!(
                o,
                WorldObject::Slave(_)
                    | WorldObject::Transfer(_)
                    | WorldObject::Doodad(_)
                    | WorldObject::Gimmick(_)
                    | WorldObject::House(_)
                    | WorldObject::Shipyard(_)
            )
        })
    } else {
        None
    };
    (current, parent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::movement::MoveKind;
    use crate::models::slave::Slave;
    use crate::systems::ai::physics::{
        manager::Pending,
        ship::{
            tests::{model, spec},
            PhysShip, ShipGameView,
        },
    };
    use crate::test_support::{spawn_player, test_character, test_server, TestClient};
    use crate::world::Entity;

    #[tokio::test]
    async fn plain_vehicle_movement_only_moves_the_land_vehicle() {
        let server = test_server();
        let client = TestClient::new(&server, 1, 1);
        let driver = spawn_player(
            &server,
            &client,
            test_character(1, "Driver", 100.0, 100.0),
            10,
        );
        driver.data().attached_point = super::super::data::attach_point::DRIVER;
        let world = server.world.world(0).unwrap();
        let physics = server.systems.ai.physics.world_or_create(world.id);
        for (id, has_physics) in [(20, true), (21, false)] {
            let slave = Entity::new(id, Slave::new(id, 1));
            {
                let mut d = slave.data();
                d.attached_characters
                    .push((super::super::data::attach_point::DRIVER, driver.obj_id));
                d.unit.transform.set_xyz(100.0, 100.0, 100.0);
            }
            world.spawn(&slave, &server.view_ctx());
            if has_physics {
                physics.enqueue(Pending::Add(Box::new(PhysShip::new(
                    spec(id, 100.0, 100.0, 100.0, 0.0),
                    model(),
                    ShipGameView::default(),
                ))));
            }
            let data = VehicleMove {
                x: 105.0,
                y: 100.0,
                z: 100.0,
                ..Default::default()
            };
            vehicle_move(
                &server,
                &world,
                &driver,
                &WorldObject::from(&slave),
                &MoveType::new(MoveKind::Vehicle(data.clone())),
                &data,
            );
            assert_eq!(
                slave.data().unit.transform.x,
                if has_physics { 100.0 } else { 105.0 }
            );
        }
    }

    #[tokio::test]
    async fn nearby_players_are_neither_standing_support_nor_hang_anchors() {
        let server = test_server();
        let a = TestClient::new(&server, 1, 1);
        let b = TestClient::new(&server, 2, 2);
        let mover = spawn_player(&server, &a, test_character(1, "Mover", 100.0, 100.0), 10);
        let other = spawn_player(&server, &b, test_character(2, "Other", 101.0, 100.0), 11);
        let world = server.world.world(0).unwrap();

        let data = UnitMove {
            gc_id: other.obj_id,
            actor_flags: MoveTypeActorFlags::STANDING_ON_OBJECT,
            ..Default::default()
        };
        let movement = MoveType::new(MoveKind::Unit(data));
        standing_on(&world, &WorldObject::from(&mover), &movement, &data);
        assert_eq!(mover.data().unit.transform.parent_obj_id, 0);

        super::super::harpoon::hang(&server, &mover, mover.obj_id, other.obj_id);
        assert_eq!(mover.core().sticky_parent(), 0);
        let mut npc = crate::models::npc::Npc::new(1);
        npc.unit.transform.set_xyz(101.0, 100.0, 100.0);
        let npc = Entity::new(12, npc);
        world.spawn(&npc, &server.view_ctx());
        super::super::harpoon::hang(&server, &mover, mover.obj_id, npc.obj_id);
        assert_eq!(mover.core().sticky_parent(), npc.obj_id);
    }
}
