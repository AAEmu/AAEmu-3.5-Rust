//! `TransferManager` (one per world instance: the active transfers and the 100 ms tick),
//! `TransferSpawner` and the `Transfer` route following (`GoToPath`, `MoveTo`, `NextPoint`).
//!
//! Deviation: the C# makes the carriage motor a transform child of its boarding part
//! (`owner.Transform.Parent = transfer.Transform`) and immediately detaches it again in
//! `TransferSpawner.Spawn` (`ApplyWorldSpawnPosition` -> `DetachAll`); the boarding part keeps a
//! sticky parent link only. Here both parts stay top-level objects and the boarding part is
//! moved explicitly by the motor's `MoveTo` (as the C# does for the packets).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use dashmap::DashMap;

use crate::data::world_templates::WorldSpawnPosition;
use crate::models::movement::{MoveKind, MoveType, TransferMove, WorldPos};
use crate::models::transfer::Transfer;
use crate::packets::world::SCOneUnitMovementPacket;
use crate::packets::world_objects::SCUnitAttachedPacket;
use crate::server::GameServer;
use crate::systems::npcs::doodad::spawner::SimpleSpawnerDef;
use crate::systems::skills::types::KillReason;
use crate::world::{Entity, PlayerRef, TransferRef, WorldInstance, WorldObject};

use super::data::{attach_point, TransferTemplate};
use super::packets::SCUnitDetachedPacket;
use super::slaves::{attach_reason, buff};
use super::stats::{self, VehicleKind};
use super::{broadcast, now_ms};

/// `$trailed0` local bind-pose socket for coupled carriage / gondola cabins (`#227`-`#316`).
fn trailer_socket_offset(
    motor_model_id: u32,
    motor_template_id: u32,
    boarding_template_id: u32,
) -> Option<[f32; 3]> {
    match (motor_model_id, motor_template_id, boarding_template_id) {
        (654, _, 46) | (1463, _, 122) => Some([0.0, -9.24417, 1.2507583]),
        (565, 5, 28) | (565, 26, 42) | (565, 27, 43) => Some([0.0, -7.629541, 0.0]),
        (606, 3, 4) => Some([0.040_919_99, -14.04129, 4.96958]),
        _ => None,
    }
}

/// Public airships (`model_id == 657`) and Beaktalon lifts (`model_id == 548`) that skip initial
/// waypoints within `range_to_check_point` and orient with `angle - PI/2` (`#227`-`#316`).
fn is_airship_or_beaktalon_lift(template_id: u32, model_id: u32) -> bool {
    (model_id == 657
        && matches!(
            template_id,
            51 | 52 | 65 | 110..=114 | 116..=119
        ))
        || (model_id == 548 && matches!(template_id, 68 | 69))
}

/// Whether `template` uses CryEngine route pose (`yaw = angle - PI/2`, `#227`-`#316`).
fn uses_route_pose(template: &TransferTemplate) -> bool {
    let has_socket = template.transfer_bindings.first().is_some_and(|b| {
        trailer_socket_offset(template.model_id, template.id, b.transfer_id).is_some()
    });
    has_socket
        || (template.model_id == 565 && template.id == 25)
        || is_airship_or_beaktalon_lift(template.id, template.model_id)
}

fn route_yaw(template: &TransferTemplate, angle: f64) -> f32 {
    if uses_route_pose(template) {
        (angle - std::f64::consts::FRAC_PI_2) as f32
    } else {
        angle as f32
    }
}

/// `Transfer.BoundedChildAlongFrontOffsetMeters`.
pub const BOUNDED_CHILD_ALONG_FRONT_OFFSET_METERS: f32 = -9.24417;
/// `TransferManager.Delay` (tick period).
pub const TICK_MS: u64 = 100;
/// `FactionsEnum.PcFriendly`.
pub const PC_FRIENDLY: u32 = 165;
/// The template ids `TransferSpawner.Spawn` does not put on a route (trailers).
const NO_ROUTE_TEMPLATES: [u32; 5] = [46, 4, 122, 135, 137];

/// `MathUtil` pi constants of `ConvertRadianToDirectionShort` (the C# literal `3.14159`).
#[allow(clippy::approx_constant)]
const PI: f64 = 3.14159;
#[allow(clippy::approx_constant)]
const PI2: f64 = 3.14159 * 2.0;
#[allow(clippy::approx_constant)]
const PI05: f64 = 3.14159 * 0.5;

/// `MathUtil.CalculateDirection(obj1, obj2)`.
pub fn calculate_direction(a: [f32; 3], b: [f32; 3]) -> f64 {
    f64::from(b[1] - a[1]).atan2(f64::from(b[0] - a[0]))
}

/// `MathUtil.ConvertRadianToDirectionShort(radian)` (a yaw-only `Quaternion.
/// CreateFromYawPitchRoll`), returned as (x, y, z, w).
pub fn convert_radian_to_direction_short(mut radian: f64) -> [f32; 4] {
    if radian < 0.0 {
        radian += PI2;
    }
    radian -= PI05;
    if radian > PI {
        radian -= PI2;
    }
    let half = (radian as f32) * 0.5;
    // CreateFromYawPitchRoll(yaw, 0, 0): x = 0, y = sin(yaw/2), z = 0, w = cos(yaw/2)
    [0.0, half.sin(), 0.0, half.cos()]
}

/// `new Quaternion(rot.X, rot.Z, rot.Y, rot.W)` of a transfer's `Rot`.
fn transfer_rot(angle: f64) -> [f32; 4] {
    let q = convert_radian_to_direction_short(angle);
    [q[0], q[2], q[1], q[3]]
}

fn len3(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn scale(v: [f32; 3], s: f32) -> [f32; 3] {
    [v[0] * s, v[1] * s, v[2] * s]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// `MathUtil.GetDistance(v1, v2)` (2D).
fn distance_2d(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

fn point(p: &WorldSpawnPosition) -> [f32; 3] {
    [p.x, p.y, p.z]
}

/// Milliseconds since UTC midnight (`MoveType.Time` of `UseTransferBase`).
fn time_of_day_ms() -> u32 {
    (now_ms().rem_euclid(86_400_000)) as u32
}

// ---------------------------------------------------------------------------------------------
// TransferManager
// ---------------------------------------------------------------------------------------------

/// `TransferManager` of one instance (`_activeTransfers` in insertion order).
#[derive(Debug, Default)]
pub struct TransferManager {
    active: Mutex<Vec<TransferRef>>,
}

impl TransferManager {
    /// `GetTransfers()`.
    pub fn get_transfers(&self) -> Vec<TransferRef> {
        self.active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn add(&self, t: &TransferRef) {
        let mut a = self
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if a.iter().any(|x| x.obj_id == t.obj_id) {
            // `_activeTransfers.Add` of an existing key throws in C#.
            tracing::error!("TransferManager: transfer {} already active", t.obj_id);
            return;
        }
        a.push(t.clone());
    }

    fn take_motor(&self, motor: &TransferRef) -> Option<(u32, Option<TransferRef>)> {
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let index = active.iter().position(|t| Arc::ptr_eq(t, motor))?;
        let (tl_id, part_id) = {
            let mut t = motor.data();
            if t.bonding_obj_id != 0 {
                return None;
            }
            t.move_to_path_enabled = false;
            t.unit.is_in_patrol = false;
            (
                u32::from(t.unit.tl_id),
                std::mem::take(&mut t.bounded_obj_id),
            )
        };
        active.remove(index);
        let part = active
            .iter()
            .position(|t| t.obj_id == part_id && t.data().bonding_obj_id == motor.obj_id)
            .map(|i| active.remove(i));
        Some((tl_id, part))
    }
}

/// The transfer state of every instance (`world.TransferManager`) and the spawners.
#[derive(Debug, Default)]
pub struct TransferManagers {
    managers: DashMap<u32, Arc<TransferManager>>,
    /// `transfer.Spawner`, keyed by the live object id rather than the map-local spawner id.
    spawner_of: DashMap<u32, Arc<TransferSpawner>>,
}

impl TransferManagers {
    pub fn get(&self, instance_id: u32) -> Arc<TransferManager> {
        self.managers.entry(instance_id).or_default().clone()
    }

    pub fn all(&self) -> Vec<Arc<TransferManager>> {
        self.managers.iter().map(|e| e.value().clone()).collect()
    }

    /// Drops the manager of a removed instance (`false` = it had none).
    pub fn remove_world(&self, instance_id: u32) -> bool {
        self.managers.remove(&instance_id).is_some()
    }

    /// `transfer.Spawner`.
    pub fn spawner_of(&self, obj_id: u32) -> Option<Arc<TransferSpawner>> {
        self.spawner_of.get(&obj_id).map(|s| s.clone())
    }

    /// `transfer.Spawner`, verified against the live transfer in `world`.
    pub(crate) fn spawner_of_live(
        &self,
        world: &WorldInstance,
        transfer: &TransferRef,
    ) -> Option<Arc<TransferSpawner>> {
        let spawner = self.spawner_of.get(&transfer.obj_id)?.clone();
        let current = world.transfer(transfer.obj_id)?;
        (spawner.world_id == world.id && Arc::ptr_eq(&current, transfer)).then_some(spawner)
    }

    /// Release active transfers while their instance is still alive to unboard passengers and
    /// clean up bound parts and bench doodads.
    pub(crate) fn cleanup_world(&self, server: &GameServer, world: &Arc<WorldInstance>) -> usize {
        let Some(manager) = self.managers.get(&world.id).map(|e| e.clone()) else {
            return 0;
        };
        let mut removed = 0;
        for motor in manager.get_transfers() {
            if motor.data().bonding_obj_id != 0 {
                continue;
            }
            if let Some(spawner) = self.spawner_of(motor.obj_id) {
                removed += usize::from(spawner.despawn_in_world(server, world, &motor, false));
            }
        }
        self.managers.remove(&world.id);
        removed
    }
}

/// `TransferTick(delta)`: `MoveTo` of every active transfer of every instance.
pub fn transfer_tick(server: &GameServer) {
    transfer_tick_with_elapsed(server, Duration::from_millis(TICK_MS));
}

/// Elapsed-time transfer tick used by the background ticker.
pub(super) fn transfer_tick_with_elapsed(server: &GameServer, elapsed: Duration) {
    let now = now_ms();
    for m in server.systems.vehicles.transfers.all() {
        let _serial = server.systems.npcs.spawns.spawn_lock();
        for t in m.get_transfers() {
            move_to_with_elapsed(server, &t, elapsed, now);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Passenger boarding (`CSBoardingTransferPacket`)
// ---------------------------------------------------------------------------------------------

/// The 1.2 client's transfer boarding range in metres. The board interaction dispatch
/// `FUN_393bf310` checks `FUN_39093860(player, target, DAT_39ac79fc, 0)`; `FUN_39093860`
/// (`x2game.dll.c:129683`) compares the measured distance with `SQRT(param_3)`, so
/// `DAT_39ac79fc` = 9.0 is the squared 3 m and the use-range variant `DAT_39ac7a00` = 12.25 is
/// 3.5 m. `FUN_3989bf90` measures to the target's bounds. Transfer models are `VehicleModel`s with
/// no `ActorModel` radius, so the server measures to the requested seat's world position
/// (bench doodad / the C# Passenger0/1 local offsets) with a 3 m 2D range; an unresolved seat
/// falls back to 3 m plus the model half extent from `ship_models`, else 9 m. A client that
/// did not pass that check never sends the packet, so the server repeats it for a forged or
/// stale request.
pub const BOARDING_RANGE: f32 = 3.0;

/// The transfers of `world` whose tl id is `tl` (the motor and its boarding part share it).
fn transfers_with_tl(world: &WorldInstance, tl: u16) -> Vec<TransferRef> {
    world
        .all_of_kind(crate::world::ObjectKind::Transfer)
        .iter()
        .filter_map(|o| o.as_transfer().cloned())
        .filter(|t| t.data().unit.tl_id == tl)
        .collect()
}

/// Local offset of the boarding part's bench doodads for the two seats the C# spawns
/// (`TransferManager.Create`: `Passenger0` / `Passenger1`); used when the doodad itself is not
/// in the world (tests, a part spawned without its benches).
fn seat_local_offset(model_id: u32, ap: u8) -> Option<[f32; 3]> {
    match (model_id == 314, ap) {
        (true, attach_point::PASSENGER0) => Some([0.0209154, 5.01311, 1.463596]),
        (true, attach_point::PASSENGER1) => Some([0.0278578, -2.598603, 1.463596]),
        (false, attach_point::PASSENGER0) => Some([0.005_374_76, 5.7852, 1.36648]),
        (false, attach_point::PASSENGER1) => Some([0.005_374_76, 1.63614, 1.36648]),
        _ => None,
    }
}

/// World position of the requested seat: the bench doodad spawned for `ap` when there is one,
/// else the C# local bench offset composed with the transfer's world transform.
fn seat_world_pos(
    world: &WorldInstance,
    transfer: &TransferRef,
    ap: u8,
) -> Option<crate::models::transform::PositionAndRotation> {
    for d in world.all_doodads() {
        // Copy the two fields and release the doodad lock before calling into the world.
        let is_seat = {
            let g = d.data();
            g.parent_obj_id == transfer.obj_id && g.data == i32::from(ap)
        };
        if is_seat {
            return Some(world.world_pos_rot(&WorldObject::from(&d)));
        }
    }
    let model_id = transfer.data().unit.model_id;
    let local = seat_local_offset(model_id, ap)?;
    let obj = WorldObject::from(transfer);
    let tw = world.world_pos_rot(&obj);
    let offset = crate::models::transform::PositionAndRotation::new(
        local[0], local[1], local[2], 0.0, 0.0, 0.0,
    );
    Some(crate::models::transform::PositionAndRotation::compose(
        &tw,
        obj.scale(),
        &offset,
    ))
}

/// Anti-forgery limit when the seat position cannot be resolved: the model's half extent from
/// `ship_models.mass_box_size` (the only model size the 1.2 data carries) plus the 3 m range,
/// else the previous lenient 9 m.
fn unresolved_seat_limit(server: &GameServer, transfer: &TransferRef) -> f32 {
    let model_id = transfer.data().unit.model_id;
    server
        .game_data
        .systems
        .vehicles
        .ship_models
        .get(&model_id)
        .map_or(9.0, |m| {
            3.0 + m
                .mass_box_size_x
                .max(m.mass_box_size_y)
                .max(m.mass_box_size_z)
                * 0.5
        })
}

/// `CSBoardingTransferPacket(tl, ap)`.
///
/// The 1.2 client sends `ap = 0` from `UnBoardingTransfer` (`FUN_39440d30`, opcode 0x67) and
/// otherwise the first free passenger seat 2..7 (`FUN_393546b0`) of the transfer it targets in
/// `FUN_393565c0` (unit type 4 = Transfer, `tl` = target's `+0x418`). A successful board is
/// confirmed to the client with `SCUnitAttachedPacket` (`OnUnitAttached`), which makes the
/// transfer bar show; unboarding clears it with `SCUnitDetachedPacket`.
pub fn board(server: &GameServer, player: &PlayerRef, tl: u16, ap: u8) {
    if ap == 0 {
        unboard(server, player, tl, attach_reason::BOARD_TRANSFER);
        return;
    }
    let me = WorldObject::from(player);
    let Some(world) = super::world_of(server, &me) else {
        return;
    };
    // The 1.2 seat points the client offers start at Passenger0 (2): `FUN_393546b0` scans 2..7.
    if ap < attach_point::PASSENGER0 {
        super::bind_error(
            player,
            crate::systems::economy::error_message::SLAVE_CANNOT_BIND,
        );
        return;
    }
    let (dead, seated_elsewhere) = {
        let c = player.data();
        (
            c.unit.is_dead(),
            c.attached_point != attach_point::NONE || c.is_riding || c.bonding.is_some(),
        )
    };
    if dead {
        super::bind_error(
            player,
            crate::systems::economy::error_message::SLAVE_CANNOT_BIND,
        );
        return;
    }
    // A stale transfer seat (a cleanup that missed the player) counts too. A plain transform
    // parent (standing on a deck / doodad) does not: `set_sticky_parent` below re-parents it.
    let on_transfer = world
        .all_of_kind(crate::world::ObjectKind::Transfer)
        .iter()
        .filter_map(|o| o.as_transfer())
        .any(|t| {
            t.data()
                .attached_characters
                .iter()
                .any(|(_, id)| *id == player.obj_id)
        });
    if seated_elsewhere || on_transfer {
        super::bind_error(
            player,
            crate::systems::economy::error_message::SLAVE_UNBIND_FIRST,
        );
        return;
    }
    // The seat must be one the model declares; that is also how the motor (only point 30) is
    // skipped in favour of its boarding part (653: 2, 3; the floating ship 314: 2..8).
    let transfer = transfers_with_tl(&world, tl).into_iter().find(|t| {
        server
            .game_data
            .systems
            .vehicles
            .model_has_attach_point(t.data().unit.model_id, ap)
    });
    let Some(transfer) = transfer else {
        super::bind_error(
            player,
            crate::systems::economy::error_message::SLAVE_CANNOT_BIND,
        );
        return;
    };
    let player_pos = world.world_pos_rot(&me);
    // `FUN_3989bf90` measures to the target's bounds; the transfer models are VehicleModels
    // with no ActorModel radius, so `skills::geometry::distance_to` would use the origin.
    // Measure to the requested seat itself instead; if it cannot be resolved, use the lenient
    // anti-forgery limit (3 m + the model half extent, else the old 9 m).
    let distance = match seat_world_pos(&world, &transfer, ap) {
        Some(seat) => player_pos.distance_to(&seat, false),
        None => {
            let transfer_pos = world.world_pos_rot(&WorldObject::from(&transfer));
            let gap = player_pos.distance_to(&transfer_pos, false);
            let limit = unresolved_seat_limit(server, &transfer);
            if gap > limit {
                super::bind_error(player, crate::systems::economy::error_message::TOO_FAR_AWAY);
                return;
            }
            gap.min(BOARDING_RANGE)
        }
    };
    // Snapshot, then check the seat and reserve it under the transfer's one lock: two boards
    // racing for the same point cannot both pass.
    let refusal = {
        let mut d = transfer.data();
        if d.unit.is_dead() {
            Some(crate::systems::economy::error_message::SLAVE_CANNOT_BIND)
        } else if distance > BOARDING_RANGE {
            Some(crate::systems::economy::error_message::TOO_FAR_AWAY)
        } else if d.attached_characters.iter().any(|(p, _)| *p == ap) {
            Some(crate::systems::economy::error_message::SLAVE_ALREADY_HAS_MASTER)
        } else {
            d.attached_characters.push((ap, player.obj_id));
            None
        }
    };
    if let Some(code) = refusal {
        tracing::debug!(
            "BoardingTransfer: character {} refused seat {} of transfer {} ({:.3} m): {}",
            player.obj_id,
            ap,
            tl,
            distance,
            code
        );
        super::bind_error(player, code);
        return;
    }
    broadcast(
        server,
        &me,
        &SCUnitAttachedPacket {
            child_obj_id: player.obj_id,
            point: ap,
            reason: attach_reason::BOARD_TRANSFER,
            obj_id: transfer.obj_id,
        },
        true,
    );
    // The broadcast can race an unboard / despawn of the seat: only adopt the attachment
    // state while the seat is still reserved. A detach that ran after the reservation also
    // resets `attached_point` (guarded in `detach_passenger`), so this re-check decides.
    let still_reserved = {
        let d = transfer.data();
        d.attached_characters
            .iter()
            .any(|(point, id)| *point == ap && *id == player.obj_id)
    };
    if still_reserved {
        player.data().attached_point = ap;
        // `Transform.Parent = transfer.Transform` (the doodad BoardTransfer path keeps the
        // world position; the sticky parent marks the seat for `IsBoardedOnTransfer`).
        world.set_sticky_parent(&me, Some(&WorldObject::from(&transfer)));
    } else {
        // The seat was released between the reservation and this re-check (unboard / despawn):
        // undo the attach the broadcast just announced so clients do not show a phantom rider.
        broadcast(
            server,
            &me,
            &SCUnitDetachedPacket {
                obj_id: player.obj_id,
                reason: attach_reason::BOARD_TRANSFER,
            },
            true,
        );
    }
}

/// Whether `player` currently holds a seat in any transfer of its world. Used to refuse a
/// mate mount / slave bind that would replace the transfer attachment.
pub fn is_boarded(server: &GameServer, player: &PlayerRef) -> bool {
    let me = WorldObject::from(player);
    let Some(world) = super::world_of(server, &me) else {
        return false;
    };
    world
        .all_of_kind(crate::world::ObjectKind::Transfer)
        .iter()
        .filter_map(|o| o.as_transfer())
        .any(|t| {
            t.data()
                .attached_characters
                .iter()
                .any(|(_, id)| *id == player.obj_id)
        })
}

/// Leaves the transfer named by `tl` (or any transfer the player is seated on when `tl` is
/// `None` for death / logout). Idempotent: a repeated `ap = 0` request sends nothing.
pub fn unboard(server: &GameServer, player: &PlayerRef, tl: u16, reason: u8) {
    let me = WorldObject::from(player);
    let Some(world) = super::world_of(server, &me) else {
        return;
    };
    let transfers = transfers_with_tl(&world, tl);
    for transfer in transfers {
        if detach_passenger(server, &world, &transfer, player, reason) {
            return;
        }
    }
}

/// Removes the player from every transfer passenger list (death / logout / teleport /
/// despawn cleanup). Returns `true` when a seat was released.
pub fn unboard_all(server: &GameServer, player: &PlayerRef, reason: u8) -> bool {
    let me = WorldObject::from(player);
    let Some(world) = super::world_of(server, &me) else {
        return false;
    };
    let transfers: Vec<TransferRef> = world
        .all_of_kind(crate::world::ObjectKind::Transfer)
        .iter()
        .filter_map(|o| o.as_transfer().cloned())
        .filter(|t| {
            t.data()
                .attached_characters
                .iter()
                .any(|(_, id)| *id == player.obj_id)
        })
        .collect();
    let mut detached = false;
    for transfer in transfers {
        detached |= detach_passenger(server, &world, &transfer, player, reason);
    }
    detached
}

/// Detaches everybody aboard `transfer` (called before the transfer is deleted). Returns true
/// when the player had a seat and was detached.
fn detach_passenger(
    server: &GameServer,
    world: &WorldInstance,
    transfer: &TransferRef,
    player: &PlayerRef,
    reason: u8,
) -> bool {
    let removed = {
        let mut d = transfer.data();
        d.attached_characters
            .iter()
            .position(|(_, id)| *id == player.obj_id)
            .map(|i| d.attached_characters.remove(i))
    };
    let Some((point, _)) = removed else {
        return false;
    };
    let me = WorldObject::from(player);
    // Only release the state that belongs to this seat: a mount / slave that replaced it
    // keeps its own attachment (`attached_point` and parent) intact.
    let sticky_is_transfer = world
        .sticky_parent(&me)
        .is_some_and(|p| p.obj_id() == transfer.obj_id);
    if sticky_is_transfer {
        if me.transform().parent_obj_id == transfer.obj_id {
            world.set_sticky_parent(&me, None);
        } else {
            // A different path (mount / slave) now owns the parent: drop the stale sticky link
            // without detaching that parent.
            me.core().set_sticky_parent_id(0);
        }
    }
    if me.transform().parent_obj_id == transfer.obj_id {
        world.detach_child(&me);
    }
    {
        let mut c = player.data();
        if c.attached_point == point {
            c.attached_point = attach_point::NONE;
        }
    }
    broadcast(
        server,
        &me,
        &SCUnitDetachedPacket {
            obj_id: player.obj_id,
            reason,
        },
        true,
    );
    true
}

/// A transfer is going away: put its passengers back into the world.
pub fn unboard_passengers(server: &GameServer, transfer: &TransferRef) {
    let Some(world) = super::world_of(server, &WorldObject::from(transfer)) else {
        return;
    };
    let riders: Vec<u32> = transfer
        .data()
        .attached_characters
        .iter()
        .map(|(_, id)| *id)
        .collect();
    for id in riders {
        if let Some(p) = world.character_by_obj_id(id) {
            detach_passenger(server, &world, transfer, &p, attach_reason::NONE);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Create
// ---------------------------------------------------------------------------------------------

fn new_transfer(
    server: &GameServer,
    template: &TransferTemplate,
    world: &WorldInstance,
) -> Transfer {
    let mut t = Transfer::new(template.id);
    t.unit.name = template.name.clone();
    t.unit.model_id = template.model_id;
    t.unit.level = 1;
    t.unit.transform.instance_id = world.id;
    stats::refresh_pools(server, VehicleKind::Transfer, &mut t.unit);
    t.unit.hp = t.unit.max_hp;
    t.unit.mp = t.unit.max_mp;
    t.unit.faction_id = PC_FRIENDLY;
    t.unit.is_in_patrol = false;
    t
}

/// `TransferManager.Create(parentWorld, objectId, templateId, spawner)`: the cabin / motor,
/// its bound boarding part and that part's doodads (benches). Returns the motor.
pub fn create(
    server: &GameServer,
    world: &Arc<WorldInstance>,
    obj_id: u32,
    template_id: u32,
    spawner: &Arc<TransferSpawner>,
) -> Option<TransferRef> {
    let data = &server.game_data.systems.vehicles;
    let carriage = data.transfer_template(template_id)?.clone();
    let boarding = carriage.transfer_bindings.first().and_then(|binding| {
        let template = data.transfer_template(binding.transfer_id).cloned();
        if template.is_none() {
            tracing::error!(
                "Transfer {}: bound template {} missing",
                carriage.id,
                binding.transfer_id
            );
        }
        template.map(|t| (binding.clone(), t))
    });
    if obj_id != 0 && world.object(obj_id).is_some() {
        return None;
    }
    let reserved = server
        .ids
        .object
        .get_next_ids(usize::from(obj_id == 0) + usize::from(boarding.is_some()))
        .ok()?;
    let Ok(tl_id) = server.ids.tl.get_next_id() else {
        server.ids.object.release_ids(reserved);
        return None;
    };
    let tl_id = tl_id as u16;
    let mut object_ids = reserved.into_iter();
    let obj_id = if obj_id == 0 {
        object_ids.next().expect("reserved motor id")
    } else {
        obj_id
    };
    let manager = server.systems.vehicles.transfers.get(world.id);
    let pos = spawner.def.base.position;
    let mut owner = new_transfer(server, &carriage, world);
    owner.unit.tl_id = tl_id;
    owner.unit.owner_id = 255;
    owner.attach_point_id = attach_point::SYSTEM;
    owner.bonding_obj_id = 0;
    owner.spawner_id = spawner.id;
    owner.unit.transform.zone_id = pos.zone_id;
    owner
        .unit
        .transform
        .set_position(pos.x, pos.y, pos.z, pos.roll, pos.pitch, pos.yaw);
    let owner = Entity::new(obj_id, owner);
    let owner_obj = WorldObject::from(&owner);
    server
        .systems
        .vehicles
        .transfers
        .spawner_of
        .insert(obj_id, spawner.clone());
    // BUFF: Untouchable (Unable to attack this target)
    crate::systems::skills::buffs::add_buff_by_id(
        server,
        &owner_obj,
        buff::UNTOUCHABLE,
        &owner_obj,
        0,
    );
    let changes = world.spawn(&owner, &server.view_ctx());
    crate::world::session::handle_zone_changes(server, changes);
    manager.add(&owner);

    // Add additional transfer units if defined (like a Carriage/Boarding Part for example)
    if let Some((binding, boarding)) = boarding {
        let part_obj_id = object_ids.next().expect("reserved boarding part id");
        let mut part = new_transfer(server, &boarding, world);
        part.unit.tl_id = tl_id;
        part.unit.owner_id = obj_id;
        part.spawner_id = spawner.id;
        part.attach_point_id = binding.attach_point_id;
        part.bonding_obj_id = obj_id;
        part.unit.transform.zone_id = pos.zone_id;
        part.unit
            .transform
            .set_position(pos.x, pos.y, pos.z, pos.roll, pos.pitch, pos.yaw);
        let gondola = carriage.model_id == 606 && boarding.model_id == 314;
        let socket_offset = trailer_socket_offset(carriage.model_id, carriage.id, boarding.id)
            .or_else(|| gondola.then_some([0.040_919_99, -14.04129, 4.96958]));
        if socket_offset.is_none() {
            super::slaves::add_distance_to_front(
                &mut part.unit.transform,
                BOUNDED_CHILD_ALONG_FRONT_OFFSET_METERS,
            );
            // the ground under the part (zone: transfer path rays 0x101, sub_3973EF70); keep
            // authored `pz` when terrain height is absent (`#288`) instead of snapping to `0.0`.
            let (px, py, pz) = (
                part.unit.transform.x,
                part.unit.transform.y,
                part.unit.transform.z,
            );
            let h = crate::systems::ai::collision::ground_height_or(
                server,
                world.id,
                px,
                py,
                pz,
                || {
                    crate::systems::npcs::heightmap::world_height(server, world, px, py)
                        .unwrap_or(pz)
                },
            );
            part.unit.transform.set_height(h);
        }
        let part = Entity::new(part_obj_id, part);
        let part_obj = WorldObject::from(&part);
        if let Some([sx, sy, sz]) = socket_offset {
            world.set_sticky_parent(&part_obj, Some(&owner_obj));
            part_obj.with_transform(|t| t.set_position(sx, sy, sz, 0.0, 0.0, 0.0));
        }
        server
            .systems
            .vehicles
            .transfers
            .spawner_of
            .insert(part_obj_id, spawner.clone());
        crate::systems::skills::buffs::add_buff_by_id(
            server,
            &part_obj,
            buff::UNTOUCHABLE,
            &part_obj,
            0,
        );
        owner.data().bounded_obj_id = part_obj_id;
        let changes = world.spawn(&part, &server.view_ctx());
        crate::world::session::handle_zone_changes(server, changes);
        manager.add(&part);

        for b in &boarding.transfer_binding_doodads {
            let Some(doodad) = crate::systems::npcs::doodad::manager::create(
                server,
                world,
                0,
                b.doodad_id,
                Some(&part_obj),
                false,
            ) else {
                tracing::error!("Transfer doodad template {} missing", b.doodad_id);
                continue;
            };
            {
                let mut d = doodad.data();
                d.parent_obj_id = part_obj_id;
                d.attach_point = b.attach_point_id;
                match (gondola, b.attach_point_id) {
                    // transfers_floatship02.cgf $passenger helpers, converted to metres.
                    (true, attach_point::PASSENGER0) => d.transform.set_position(
                        0.0209154,
                        5.01311,
                        1.463596,
                        0.0,
                        0.0,
                        std::f32::consts::PI,
                    ),
                    (true, attach_point::PASSENGER1) => d
                        .transform
                        .set_position(0.0278578, -2.598603, 1.463596, 0.0, 0.0, 0.0),
                    (false, attach_point::PASSENGER0) => d.transform.set_position(
                        0.005_374_76,
                        5.7852,
                        1.36648,
                        0.0,
                        0.0,
                        std::f32::consts::PI * 2.0,
                    ),
                    (false, attach_point::PASSENGER1) => {
                        d.transform
                            .set_position(0.005_374_76, 1.63614, 1.36648, 0.0, 0.0, 0.0)
                    }
                    _ => {}
                }
                d.plant_time = chrono::Utc::now().timestamp();
                d.data = i32::from(b.attach_point_id);
                d.scale = 1.0;
                d.owner_type = crate::models::doodad::doodad_owner_type::SYSTEM;
            }
            let start = crate::systems::npcs::doodad::phase::get_func_group_id(
                &server.game_data.systems.npcs.doodad,
                b.doodad_id,
            );
            crate::systems::npcs::doodad::manager::set_func_group_id(server, &doodad, start);
            world.attach_child(&part_obj, &WorldObject::from(&doodad));
            crate::systems::npcs::doodad::manager::spawn(server, world, &doodad);
            part.data().attached_doodads.push(doodad.obj_id);
        }
        let hp = part.data().unit.hp;
        let owner_hp = owner.data().unit.hp;
        crate::systems::skills::combat::post_update_current_hp(
            server,
            &owner_obj,
            Some(&owner_obj),
            0,
            owner_hp,
            KillReason::Unknown,
        );
        crate::systems::skills::combat::post_update_current_hp(
            server,
            &part_obj,
            Some(&part_obj),
            0,
            hp,
            KillReason::Unknown,
        );
    }
    Some(owner)
}

// ---------------------------------------------------------------------------------------------
// TransferSpawner
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Default)]
struct SpawnerState {
    spawned: Vec<u32>,
    last_spawn: Option<u32>,
    scheduled_count: i32,
    spawn_count: i32,
}

/// `TransferSpawner`.
#[derive(Debug)]
pub struct TransferSpawner {
    pub id: u32,
    pub world_id: u32,
    pub def: SimpleSpawnerDef,
    state: Mutex<SpawnerState>,
}

impl TransferSpawner {
    pub fn new(world_id: u32, def: SimpleSpawnerDef) -> Self {
        Self {
            id: def.base.id,
            world_id,
            def,
            state: Mutex::new(SpawnerState::default()),
        }
    }

    /// `SpawnAll()`.
    pub fn spawn_all(self: &Arc<Self>, server: &GameServer) -> Vec<TransferRef> {
        let mut list = Vec::new();
        let (from, count) = {
            let st = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (st.scheduled_count, self.def.count as i32)
        };
        for _ in from..count {
            if let Some(t) = self.spawn(server, 0) {
                list.push(t);
            }
        }
        list
    }

    /// `Spawn(objId)`.
    pub fn spawn(self: &Arc<Self>, server: &GameServer, obj_id: u32) -> Option<TransferRef> {
        let _serial = server.systems.npcs.spawns.spawn_lock();
        let world = server.world.world(self.world_id)?;
        let Some(transfer) = create(server, &world, obj_id, self.def.base.unit_id, self) else {
            tracing::warn!(
                "Transfer {}, from spawn not exist at db",
                self.def.base.unit_id
            );
            return None;
        };
        let pos = self.def.base.position;
        {
            let mut t = transfer.data();
            t.spawner_id = self.id;
            t.unit
                .transform
                .set_position(pos.x, pos.y, pos.z, pos.roll, pos.pitch, pos.yaw);
            t.unit.transform.zone_id = pos.zone_id;
        }
        let template_id = transfer.data().unit.template_id;
        if !NO_ROUTE_TEMPLATES.contains(&template_id) && !transfer.data().unit.is_in_patrol {
            let template = server
                .game_data
                .systems
                .vehicles
                .transfer_template(template_id)
                .cloned()
                .unwrap_or_default();
            let routes: Vec<Vec<WorldSpawnPosition>> = template
                .transfer_roads
                .iter()
                .map(|r| r.pos.clone())
                .collect();
            let path = routes.first().cloned().unwrap_or_default();
            if path.len() >= 2 {
                let (p0, p1) = (path[0], path[1]);
                let angle = calculate_direction(point(&p0), point(&p1));
                let yaw = route_yaw(&template, angle);
                {
                    let mut t = transfer.data();
                    t.routes = routes;
                    t.transfer_path = path;
                    t.unit.is_in_patrol = true;
                    t.steering = 0;
                    t.move_step_index = 0;
                    t.angle = angle;
                    t.rot = transfer_rot(angle);
                    t.unit
                        .transform
                        .set_position(p0.x, p0.y, p0.z, p0.roll, p0.pitch, yaw);
                    t.unit.transform.zone_id = p0.zone_id;
                }
                go_to_path(server, &transfer);
            } else {
                transfer.data().routes = routes;
                match template.transfer_all_paths.first() {
                    Some(p) => tracing::warn!("PathName: {} not found!", p.path_name),
                    None => tracing::error!(
                        "Transfer {template_id} has no paths (ArgumentOutOfRangeException)"
                    ),
                }
            }
        }
        let changes = world.spawn(&transfer, &server.view_ctx());
        crate::world::session::handle_zone_changes(server, changes);
        let mut st = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        st.last_spawn = Some(transfer.obj_id);
        st.spawned.push(transfer.obj_id);
        st.spawn_count += 1;
        Some(transfer)
    }

    /// Keeps the scheduled reservation on allocation failure so the next tick can retry.
    pub(crate) fn respawn(self: &Arc<Self>, server: &GameServer) -> bool {
        if self.spawn(server, 0).is_none() {
            return false;
        }
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.scheduled_count = (state.scheduled_count - 1).max(0);
        true
    }

    /// `Despawn(transfer)`.
    pub fn despawn(&self, server: &GameServer, transfer: &TransferRef) {
        let Some(world) = server.world.world(self.world_id) else {
            return;
        };
        let retain = server
            .systems
            .npcs
            .spawns
            .respawn_field(transfer.obj_id)
            .is_some();
        self.despawn_in_world(server, &world, transfer, retain);
    }

    /// Despawns `transfer` and its bound boarding part / bench doodads from `world`.
    pub(crate) fn despawn_in_world(
        &self,
        server: &GameServer,
        world: &Arc<WorldInstance>,
        transfer: &TransferRef,
        retain_motor_id: bool,
    ) -> bool {
        let _serial = server.systems.npcs.spawns.spawn_lock();
        if self.world_id != world.id {
            return false;
        }
        let managers = &server.systems.vehicles.transfers;
        let Some(manager) = managers.managers.get(&world.id).map(|e| e.clone()) else {
            return false;
        };
        let Some((tl_id, part)) = manager.take_motor(transfer) else {
            return false;
        };
        if let Some(part) = part.filter(|part| delete_transfer_part(server, world, part)) {
            crate::systems::npcs::spawn_manager::forget_object(server, part.obj_id);
            server.ids.object.release_id(part.obj_id);
        }
        let deleted = delete_transfer_part(server, world, transfer);
        {
            let mut st = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(index) = st.spawned.iter().position(|&id| id == transfer.obj_id) {
                st.spawned.remove(index);
                st.spawn_count -= 1;
            }
            if st.last_spawn == Some(transfer.obj_id) {
                st.last_spawn = st.spawned.last().copied();
            }
        }
        server.ids.tl.release_id(tl_id);
        if deleted && !retain_motor_id {
            crate::systems::npcs::spawn_manager::forget_object(server, transfer.obj_id);
            server.ids.object.release_id(transfer.obj_id);
        }
        true
    }

    /// `DecreaseCount(transfer)`.
    pub fn decrease_count(&self, server: &GameServer, transfer: &TransferRef) {
        let spawns = &server.systems.npcs.spawns;
        let _serial = spawns.spawn_lock();
        let Some(sm) = spawns.get(self.world_id) else {
            return;
        };
        let Some(world) = server.world.world(self.world_id) else {
            return;
        };
        if server
            .systems
            .vehicles
            .transfers
            .spawner_of_live(&world, transfer)
            .is_none_or(|spawner| !std::ptr::eq(spawner.as_ref(), self))
        {
            return;
        }
        let now = crate::systems::npcs::spawn_manager::now();
        let respawn = {
            let mut st = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(index) = st.spawned.iter().position(|&id| id == transfer.obj_id) else {
                return;
            };
            st.spawn_count -= 1;
            st.spawned.remove(index);
            let r = self.def.base.respawn_time > 0
                && st.spawn_count + st.scheduled_count < self.def.count as i32;
            if r {
                st.scheduled_count += 1;
            }
            r
        };
        let obj = WorldObject::from(transfer);
        if respawn {
            sm.add_respawn(
                server,
                obj.clone(),
                Some(crate::systems::npcs::spawn_manager::add_secs(
                    now,
                    f64::from(self.def.base.respawn_time),
                )),
            );
        }
        sm.add_despawn(
            server,
            obj,
            Some(crate::systems::npcs::spawn_manager::add_secs(
                now,
                f64::from(self.def.base.despawn_time),
            )),
        );
    }

    /// The spawned motor obj ids.
    pub fn spawned(&self) -> Vec<u32> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .spawned
            .clone()
    }
}

fn delete_transfer_part(
    server: &GameServer,
    world: &Arc<WorldInstance>,
    part: &TransferRef,
) -> bool {
    if world
        .transfer(part.obj_id)
        .is_none_or(|current| !Arc::ptr_eq(&current, part))
    {
        return false;
    }
    unboard_passengers(server, part);
    let doodads = std::mem::take(&mut part.data().attached_doodads);
    let timers = server.systems.npcs.spawns.get(world.id);
    for id in doodads {
        let Some(doodad) = world
            .doodad(id)
            .filter(|d| d.data().parent_obj_id == part.obj_id)
        else {
            continue;
        };
        if let Some(timers) = &timers {
            timers.cancel_transfer_doodad_timers(&doodad);
        }
        let seat = WorldObject::from(&doodad);
        for child in seat.core().children() {
            if child.transform().parent_obj_id != id {
                continue;
            }
            if let Some(passenger) = child.as_player() {
                crate::systems::npcs::doodad::manager::unbond_doodad(
                    server,
                    passenger,
                    passenger.obj_id,
                    id,
                );
            }
            if child.transform().parent_obj_id == id {
                world.detach_child(&child);
            }
        }
        crate::systems::npcs::doodad::manager::delete(server, world, &doodad);
        crate::systems::npcs::spawn_manager::forget_object(server, id);
        server.ids.object.release_id(id);
    }
    server
        .systems
        .vehicles
        .transfers
        .spawner_of
        .remove(&part.obj_id);
    let obj = WorldObject::from(part);
    for child in obj.core().children() {
        world.detach_child(&child);
    }
    world.delete(&obj);
    true
}

/// The transfer part of `SpawnManager.SpawnAll` for one instance (`spawner.SpawnAll()` per
/// spawner). Returns the number of spawners processed.
pub fn spawn_all(
    server: &GameServer,
    world: &Arc<WorldInstance>,
    defs: Vec<SimpleSpawnerDef>,
) -> usize {
    let mut count = 0;
    for def in defs {
        let s = Arc::new(TransferSpawner::new(world.id, def));
        s.spawn_all(server);
        count += 1;
        if count % 25 == 0 {
            tracing::debug!(
                "In world {} Transfers spawned: {count}...",
                world.template.name
            );
        }
    }
    tracing::info!(
        "In world {} Transfers spawned: {count}",
        world.template.name
    );
    count
}

// ---------------------------------------------------------------------------------------------
// Route following
// ---------------------------------------------------------------------------------------------

/// `StopMove(transfer)`.
fn stop_move(t: &mut Transfer) {
    t.throttle = 0;
    t.speed = 0.0;
    t.rot_speed = 0.0;
    t.velocity = [0.0; 3];
    t.v_velocity = [0.0; 3];
    t.ang_vel = [0.0; 3];
}

/// `GoToPath(transfer)`: approach the closest checkpoint within 200 m in the XY plane.
pub fn go_to_path(server: &GameServer, transfer: &TransferRef) {
    let mut t = transfer.data();
    let tr = t.unit.transform;
    let position = [tr.x, tr.y, tr.z];
    let checkpoint = t
        .transfer_path
        .iter()
        .enumerate()
        .map(|(i, p)| (i, point(p), distance_2d(position, point(p))))
        .filter(|(_, _, distance)| *distance <= 200.0)
        .min_by(|a, b| a.2.total_cmp(&b.2));
    let Some((i, target, _)) = checkpoint.filter(|_| t.unit.is_in_patrol) else {
        t.move_to_path_enabled = false;
        stop_move(&mut t);
        return;
    };
    t.move_to_path_enabled = true;
    t.move_step_index = i as i32;
    t.v_target = target;
    stop_move(&mut t);
    let data = &server.game_data.systems.vehicles;
    if let Some(template) = data.transfer_template(t.unit.template_id) {
        // `#227`-`#316`: on airships and Beaktalon lifts, advance past initial waypoints already
        // within arrival tolerance so departure moves cleanly along the route.
        if is_airship_or_beaktalon_lift(template.id, template.model_id) {
            let check_range = template.path_smoothing.max(1.0);
            while (t.move_step_index as usize + 1) < t.transfer_path.len()
                && len3(sub(t.v_target, position)) <= check_range
            {
                t.move_step_index += 1;
                t.v_target = point(&t.transfer_path[t.move_step_index as usize]);
            }
        }
        if i == 0 && t.steering == 0 {
            let departure_wait = path_at(template, 0).map_or(0.0, |path| path.wait_time_start);
            let wait_seconds = departure_wait.max(template.wait_time);
            if wait_seconds > 0.0 {
                t.wait_time_ms = now_ms() + (wait_seconds * 1000.0) as i64;
            }
        }
    }
}

/// `TransferData.UseTransferBase(transfer)` as an `SCOneUnitMovementPacket` move type.
fn transfer_move_type(t: &Transfer) -> MoveType {
    let tr = t.unit.transform;
    let mut mt = MoveType::new(MoveKind::Transfer(TransferMove {
        x: tr.x,
        y: tr.y,
        z: tr.z,
        world_pos: WorldPos::from_xyz(tr.x, tr.y, tr.z),
        velocity: t.velocity,
        rot: t.rot,
        ang_vel: t.ang_vel,
        steering: t.steering,
        path_point_index: t.move_step_index,
        speed: t.speed,
        reverse: t.reverse,
        rotation_degrees: tr.rot_z / std::f32::consts::PI * 180.0,
        rot_speed: t.rot_speed,
        throttle: t.throttle,
    }));
    mt.time = time_of_day_ms();
    mt
}

/// `Transfer.MoveTo(transfer)`: one 100 ms step toward the current checkpoint.
pub fn move_to(server: &GameServer, transfer: &TransferRef) {
    move_to_with_elapsed(server, transfer, Duration::from_millis(TICK_MS), now_ms());
}

/// Advance the motor by `elapsed` and publish the resulting world position and waypoint.
pub(super) fn move_to_with_elapsed(
    server: &GameServer,
    transfer: &TransferRef,
    elapsed: Duration,
    now: i64,
) {
    let obj = WorldObject::from(transfer);
    let Some(world) = server.world.world_of(&obj) else {
        return;
    };
    let (packet, bounded, pos, angle, rot) = {
        let mut t = transfer.data();
        if !t.move_to_path_enabled || !t.unit.is_in_patrol || now < t.wait_time_ms {
            return;
        }
        let data = &server.game_data.systems.vehicles;
        let Some(template) = data.transfer_template(t.unit.template_id) else {
            return;
        };
        let Some(model) = data.vehicle_model(template.model_id) else {
            return;
        };
        if !update_route_movement(&mut t, template, model.velocity, elapsed.as_secs_f32(), now) {
            return;
        }
        let tr = t.unit.transform;
        (
            transfer_move_type(&t),
            t.bounded_obj_id,
            [tr.x, tr.y, tr.z],
            t.angle,
            t.rot,
        )
    };
    let changes = world.add_visible_object(&obj, &server.view_ctx());
    crate::world::session::handle_zone_changes(server, changes);
    broadcast(
        server,
        &obj,
        &SCOneUnitMovementPacket {
            obj_id: transfer.obj_id,
            move_type: packet,
        },
        false,
    );

    // Keep bound carriage parts in sync server-side. Sticky gondola cabins follow the motor's
    // transform directly via their authored bind pose and only refresh visibility.
    if bounded != 0 {
        let Some(child) = world.transfer(bounded) else {
            return;
        };
        let child_obj = WorldObject::from(&child);
        if child.data().unit.transform.parent_obj_id != 0 {
            let changes = world.add_visible_object(&child_obj, &server.view_ctx());
            crate::world::session::handle_zone_changes(server, changes);
            return;
        }
        let a = angle as f32;
        let cx = BOUNDED_CHILD_ALONG_FRONT_OFFSET_METERS * a.cos() + pos[0];
        let cy = BOUNDED_CHILD_ALONG_FRONT_OFFSET_METERS * a.sin() + pos[1];
        let cz = pos[2];
        let child_packet = {
            let mut c = child.data();
            c.unit.transform.set_position(cx, cy, cz, 0.0, 0.0, a);
            c.rot = rot;
            transfer_move_type(&c)
        };
        let changes = world.add_visible_object(&child_obj, &server.view_ctx());
        crate::world::session::handle_zone_changes(server, changes);
        broadcast(
            server,
            &child_obj,
            &SCOneUnitMovementPacket {
                obj_id: child.obj_id,
                move_type: child_packet,
            },
            false,
        );
    }
}

fn update_route_movement(
    t: &mut Transfer,
    template: &TransferTemplate,
    model_speed: f32,
    seconds: f32,
    now: i64,
) -> bool {
    if seconds <= 0.0 || model_speed <= 0.0 {
        return false;
    }
    if t.transfer_path.is_empty() {
        stop_move(t);
        return false;
    }

    let tr = t.unit.transform;
    let position = [tr.x, tr.y, tr.z];
    let delta = sub(t.v_target, position);
    let distance = len3(delta);
    let step = distance.min(model_speed * seconds);
    let direction = if distance > 0.0 {
        scale(delta, 1.0 / distance)
    } else {
        [0.0; 3]
    };
    let arrived = step >= distance;
    let [x, y, z] = if arrived {
        t.v_target
    } else {
        add(position, scale(direction, step))
    };
    if delta[0] != 0.0 || delta[1] != 0.0 {
        t.angle = calculate_direction(position, t.v_target);
        if t.reverse {
            t.angle += f64::from(std::f32::consts::PI);
        }
    }
    t.rot = transfer_rot(t.angle);
    t.unit
        .transform
        .set_position(x, y, z, 0.0, 0.0, route_yaw(template, t.angle));
    t.speed = if arrived { step / seconds } else { model_speed };
    t.velocity = scale(direction, t.speed);
    t.ang_vel = [if t.reverse { t.speed } else { -t.speed }, 0.0, 0.0];
    if arrived {
        advance_route(t, template, now);
    }
    true
}

/// `TransferAllPaths[i]` of a transfer's template (`None` = the C# index throws).
fn path_at(template: &TransferTemplate, i: i32) -> Option<&super::data::TransferPath> {
    usize::try_from(i)
        .ok()
        .and_then(|i| template.transfer_all_paths.get(i))
}

fn endpoint_wait(authored: f64, fallback: f64) -> f64 {
    if authored > 0.0 {
        authored
    } else {
        fallback
    }
}

/// `Transfer.NextPoint(transfer)`.
pub fn next_point(server: &GameServer, transfer: &TransferRef) {
    let template = {
        let id = transfer.data().unit.template_id;
        server
            .game_data
            .systems
            .vehicles
            .transfer_template(id)
            .cloned()
            .unwrap_or_default()
    };
    let mut t = transfer.data();
    if !t.move_to_path_enabled {
        stop_move(&mut t);
        return;
    }
    if t.transfer_path.is_empty() {
        return;
    }
    advance_route(&mut t, &template, now_ms());
}

fn advance_route(t: &mut Transfer, template: &TransferTemplate, now: i64) {
    let last = t.transfer_path.len() as i32 - 1;
    let mut wait_seconds = 0.0;
    if template.cyclic {
        if t.move_step_index < last {
            t.move_step_index += 1;
        } else if !t.routes.is_empty() {
            let arrival_wait = path_at(template, t.steering).map_or(0.0, |p| p.wait_time_end);
            let next_route = (t.steering + 1) as usize % t.routes.len();
            t.steering = next_route as i32;
            t.transfer_path.clone_from(&t.routes[next_route]);
            t.move_step_index = 0;
            let departure_wait = path_at(template, t.steering).map_or(0.0, |p| p.wait_time_start);
            wait_seconds = arrival_wait.max(departure_wait);
        }
    } else if last > 0 {
        let path = path_at(template, t.steering);
        if t.move_step_index >= last {
            t.reverse = true;
            wait_seconds = endpoint_wait(path.map_or(0.0, |p| p.wait_time_end), template.wait_time);
        } else if t.move_step_index == 0 {
            t.reverse = false;
            wait_seconds =
                endpoint_wait(path.map_or(0.0, |p| p.wait_time_start), template.wait_time);
        }
        t.move_step_index += if t.reverse { -1 } else { 1 };
    } else {
        t.move_to_path_enabled = false;
        stop_move(t);
        return;
    }

    let Some(target) = t.transfer_path.get(t.move_step_index as usize) else {
        tracing::error!(
            template_id = template.id,
            "Transfer route waypoint is missing"
        );
        t.move_to_path_enabled = false;
        stop_move(t);
        return;
    };
    t.v_target = point(target);
    if wait_seconds > 0.0 {
        t.wait_time_ms = now + (wait_seconds * 1000.0) as i64;
        stop_move(t);
    }
}

/// `TransferManager.GetTransfers()` of an instance as telescope entries
/// (`Transfer.WriteTelescopeUnit`).
pub fn telescope_units(
    server: &GameServer,
    instance_id: u32,
) -> Vec<super::packets::TelescopeUnit> {
    let Some(world) = server.world.world(instance_id) else {
        return Vec::new();
    };
    server
        .systems
        .vehicles
        .transfers
        .get(instance_id)
        .get_transfers()
        .into_iter()
        .map(|t| {
            let p = world.world_pos_rot(&WorldObject::from(&t));
            let d = t.data();
            super::packets::TelescopeUnit {
                obj_id: t.obj_id,
                template_id: d.unit.template_id,
                pos: (p.x, p.y, p.z),
                name: d.unit.name.clone(),
            }
        })
        .collect()
}
