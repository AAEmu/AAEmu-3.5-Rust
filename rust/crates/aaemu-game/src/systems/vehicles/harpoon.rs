//! `ShipHarpoonRopeController` (Launch 13749 / Cut 13750, `CSSkillControllerStatePacket`) and
//! `CSUnhangPacket`. The tow forces themselves are physics (`ShipHarpoonTowPhysics`, owned by
//! the physics port). The physics tick also calls [`tick_harpoon_rope_controller_lifetime`].

use crate::models::slave::ShipHarpoonRopeState;
use crate::server::GameServer;
use crate::systems::skills::packets::SCSkillControllerStatePacket;
use crate::systems::skills::types::SkillCastTarget;
use crate::world::{now_ms, PlayerRef, SlaveRef, WorldInstance, WorldObject};

use super::packets::SCUnhungPacket;
use super::{broadcast, world_of};

/// `HarpoonMechanicsDebug.ShipLaunchHarpoonSkillId` / `ShipCutHarpoonRopeSkillId`.
pub const SHIP_LAUNCH_HARPOON_SKILL_ID: u32 = 13749;
pub const SHIP_CUT_HARPOON_ROPE_SKILL_ID: u32 = 13750;

/// `SkillControllerKind.Rope`.
const SKILL_CONTROLLER_KIND_ROPE: u32 = 5;
/// `ShipHarpoonTowPhysics.ServerRopePaidLengthAdditiveMeters` / `SlackMarginMeters`.
pub const SERVER_ROPE_PAID_LENGTH_ADDITIVE_METERS: f32 = 12.5;
pub const SLACK_MARGIN_METERS: f32 = 0.5;

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn world_position(world: &WorldInstance, obj: &WorldObject) -> [f32; 3] {
    let p = world.world_pos_rot(obj);
    [p.x, p.y, p.z]
}

/// `basis.Transform.World` rotation applied to `local * scale` plus the basis position.
fn basis_to_world(world: &WorldInstance, basis: &WorldObject, local: [f32; 3]) -> [f32; 3] {
    let p = world.world_pos_rot(basis);
    let s = basis.scale();
    let r = p
        .to_quaternion()
        .rotate([local[0] * s, local[1] * s, local[2] * s]);
    [r[0] + p.x, r[1] + p.y, r[2] + p.z]
}

/// `TryResolveHookFromSkillTarget(target, caster, ...)`: (hook world, basis obj id, local).
fn resolve_hook(
    world: &WorldInstance,
    target: &SkillCastTarget,
) -> Option<([f32; 3], u32, [f32; 3])> {
    match *target {
        SkillCastTarget::Position {
            obj_id1, x, y, z, ..
        } => {
            if obj_id1 != 0 {
                // WorldObject represents BaseUnit, which also includes doodads.
                let basis = world.object(obj_id1)?;
                let local = [x, y, z];
                return Some((basis_to_world(world, &basis, local), obj_id1, local));
            }
            Some(([x, y, z], 0, [0.0; 3]))
        }
        SkillCastTarget::Position2 { x, y, z, .. } | SkillCastTarget::Position3 { x, y, z, .. } => {
            Some(([x, y, z], 0, [0.0; 3]))
        }
        _ => None,
    }
}

/// `GetHookWorldPosition(harpoonSlave)`.
pub fn get_hook_world_position(world: &WorldInstance, st: &ShipHarpoonRopeState) -> [f32; 3] {
    hook_position_and_basis(world, st).0
}

fn hook_position_and_basis(world: &WorldInstance, st: &ShipHarpoonRopeState) -> ([f32; 3], bool) {
    if !st.is_engaged {
        return ([0.0; 3], false);
    }
    if st.hook_basis_obj_id == 0 {
        return (st.hook_world, false);
    }
    match world.object(st.hook_basis_obj_id) {
        Some(b) => (basis_to_world(world, &b, st.hook_local_in_basis), true),
        None => (st.hook_world, false),
    }
}

/// `ResolveRopeControllerExpireUtc(launchSkill)`.
fn resolve_rope_controller_expire(server: &GameServer) -> Option<i64> {
    let skills = &server.game_data.systems.skills;
    let launch = skills.skill(SHIP_LAUNCH_HARPOON_SKILL_ID)?;
    if launch.skill_controller_id == 0 {
        return None;
    }
    let sc = skills.skill_controller(launch.skill_controller_id)?;
    if sc.kind_id != SKILL_CONTROLLER_KIND_ROPE {
        return None;
    }
    let mut ms = i32::MAX;
    if sc.value[0] > 0 {
        ms = ms.min(sc.value[0]);
    }
    if sc.value[1] > 0 {
        ms = ms.min(sc.value[1]);
    }
    (ms != i32::MAX).then(|| now_ms() + i64::from(ms))
}

/// `BroadcastSkillControllerRopeState(harpoonSlave, len, teared, cutouted, except)`.
fn broadcast_rope_state(
    server: &GameServer,
    slave: &SlaveRef,
    len: f32,
    teared: bool,
    cutouted: bool,
    except: Option<u32>,
) {
    let obj = WorldObject::from(slave);
    let Some(world) = world_of(server, &obj) else {
        return;
    };
    let pkt = SCSkillControllerStatePacket {
        obj_id: slave.obj_id,
        sc_type: 0,
        len,
        teared,
        cutouted,
    };
    for p in world.players_around(&obj) {
        if except == Some(p.obj_id) {
            continue;
        }
        p.send(pkt);
    }
}

/// `OnLaunchSucceeded(harpoonSlave, target, operator)`.
pub fn on_launch_succeeded(
    server: &GameServer,
    slave: &SlaveRef,
    target: &SkillCastTarget,
    operator: Option<&PlayerRef>,
) {
    let obj = WorldObject::from(slave);
    let Some(world) = world_of(server, &obj) else {
        return;
    };
    let Some((hook_world, basis, local)) = resolve_hook(&world, target) else {
        return;
    };
    if slave.data().harpoon_rope.is_engaged {
        break_rope_for_clients(server, slave, false);
    } else {
        slave.data().harpoon_rope.clear();
    }
    let max_range = server
        .game_data
        .systems
        .skills
        .skill(SHIP_LAUNCH_HARPOON_SKILL_ID)
        .map_or(0.0, |t| (t.max_range as f32).max(0.0));
    let origin = world_position(&world, &obj);
    let initial_len = dist(origin, hook_world);
    let basis_is_other_boat = basis != 0
        && world.slave(basis).is_some_and(|b| {
            let tpl = b.data().unit.template_id;
            server
                .game_data
                .systems
                .vehicles
                .slave_template(tpl)
                .is_some_and(super::data::SlaveTemplate::is_a_boat)
        });
    let terrain =
        !super::ship_physics::is_water(server, &world, hook_world) && !basis_is_other_boat;
    let expire = resolve_rope_controller_expire(server);
    {
        let mut d = slave.data();
        let st = &mut d.harpoon_rope;
        st.is_engaged = true;
        st.hook_world = hook_world;
        st.hook_basis_obj_id = basis;
        st.hook_local_in_basis = local;
        st.rope_length = initial_len;
        st.max_launch_range = max_range;
        st.last_teared = false;
        st.last_cutout = false;
        st.hook_attached_to_terrain = terrain;
        st.controller_expire_at_ms = expire;
    }
    broadcast_rope_state(
        server,
        slave,
        initial_len,
        false,
        false,
        operator.map(|p| p.obj_id),
    );
}

/// `OnCutRope(harpoonSlave, operator)`.
pub fn on_cut_rope(server: &GameServer, slave: &SlaveRef) {
    break_rope_for_clients(server, slave, true);
}

/// `OnOperatorLeftSlave(slave, leavingOperator)`.
pub fn on_operator_left_slave(server: &GameServer, slave: &SlaveRef) {
    break_rope_for_clients(server, slave, false);
}

/// `BreakRopeForClients(slave, cutouted)`.
pub fn break_rope_for_clients(server: &GameServer, slave: &SlaveRef, cutouted: bool) {
    let len = {
        let mut d = slave.data();
        if !d.harpoon_rope.is_engaged {
            return;
        }
        let len = d.harpoon_rope.rope_length;
        d.harpoon_rope.clear();
        len
    };
    broadcast(
        server,
        &WorldObject::from(slave),
        &SCSkillControllerStatePacket {
            obj_id: slave.obj_id,
            sc_type: 0,
            len,
            teared: true,
            cutouted,
        },
        false,
    );
}

/// `ClampClientReportedRopeLength(slave, len)`.
fn clamp_len(world: &WorldInstance, slave: &SlaveRef, len: f32) -> f32 {
    let st = slave.data().harpoon_rope;
    if !len.is_finite() {
        return st.rope_length;
    }
    let len = len.max(0.0);
    if st.max_launch_range > 0.0 {
        return len.min(st.max_launch_range + SERVER_ROPE_PAID_LENGTH_ADDITIVE_METERS);
    }
    let pos = world_position(world, &WorldObject::from(slave));
    let chord = dist(pos, get_hook_world_position(world, &st));
    len.min(chord + SERVER_ROPE_PAID_LENGTH_ADDITIVE_METERS + SLACK_MARGIN_METERS + 40.0)
}

/// `TryBreakRopeIfHookOutOfRange(slave)`.
fn try_break_if_out_of_range(server: &GameServer, world: &WorldInstance, slave: &SlaveRef) -> bool {
    let st = slave.data().harpoon_rope;
    if !st.is_engaged || st.max_launch_range <= 0.0 {
        return false;
    }
    let pos = world_position(world, &WorldObject::from(slave));
    let d = dist(pos, get_hook_world_position(world, &st));
    if d <= st.max_launch_range + 1.5 {
        return false;
    }
    break_rope_for_clients(server, slave, false);
    true
}

/// `TryApplySkillControllerState(character, objId, len, teared, cutouted)`
/// (`CSSkillControllerStatePacket` with a rope payload).
pub fn try_apply_skill_controller_state(
    server: &GameServer,
    character: &PlayerRef,
    obj_id: u32,
    len: f32,
    _teared: bool,
    cutouted: bool,
) {
    let Some(world) = world_of(server, &WorldObject::from(character)) else {
        return;
    };
    let Some(slave) = world.slave(obj_id) else {
        return;
    };
    let (attached, engaged) = {
        let d = slave.data();
        (
            d.attached_characters
                .iter()
                .any(|(_, c)| *c == character.obj_id),
            d.harpoon_rope.is_engaged,
        )
    };
    if !attached || !engaged {
        return;
    }
    let clamped = clamp_len(&world, &slave, len);
    {
        let mut d = slave.data();
        d.harpoon_rope.rope_length = clamped;
        // Client-reported "teared" must not drive server break.
        d.harpoon_rope.last_teared = false;
        d.harpoon_rope.last_cutout = cutouted;
    }
    if try_break_if_out_of_range(server, &world, &slave) {
        return;
    }
    if cutouted {
        break_rope_for_clients(server, &slave, cutouted);
        return;
    }
    broadcast_rope_state(
        server,
        &slave,
        clamped,
        false,
        false,
        Some(character.obj_id),
    );
}

/// `EnumerateAttachedSlaveDescendants(root)`.
fn descendants(world: &WorldInstance, root: &SlaveRef, out: &mut Vec<SlaveRef>) {
    let children = root.data().attached_slaves.clone();
    for c in children {
        if let Some(s) = world.slave(c) {
            out.push(s.clone());
            descendants(world, &s, out);
        }
    }
}

/// The harpoon lines of `hull` for the tow physics: every slave below the hull (depth-first
/// over `AttachedSlaves`), its cannon position and hook position (`GetHookWorldPosition`).
pub fn harpoon_lines(
    world: &WorldInstance,
    hull: &SlaveRef,
) -> Vec<crate::systems::ai::physics::harpoon::HarpoonLine> {
    use crate::systems::skills::controllers::Vec3;
    let direct = hull.data().attached_slaves.clone();
    let mut children = Vec::new();
    descendants(world, hull, &mut children);
    children
        .iter()
        .map(|child| {
            let st = child.data().harpoon_rope;
            let c = world_position(world, &WorldObject::from(child));
            let (h, hook_basis_present) = hook_position_and_basis(world, &st);
            crate::systems::ai::physics::harpoon::HarpoonLine {
                child_obj_id: child.obj_id,
                direct: direct.contains(&child.obj_id),
                cannon_pos: Vec3::new(c[0], c[1], c[2]),
                hook_pos: Vec3::new(h[0], h[1], h[2]),
                engaged: st.is_engaged,
                hook_basis_obj_id: st.hook_basis_obj_id,
                hook_basis_present,
                rope_length: st.rope_length,
                hook_attached_to_terrain: st.hook_attached_to_terrain,
            }
        })
        .collect()
}

/// `TickHarpoonRopeControllerLifetime(hull)`: breaks ropes whose skill controller expired.
pub fn tick_harpoon_rope_controller_lifetime(server: &GameServer, hull: &SlaveRef) {
    let Some(world) = world_of(server, &WorldObject::from(hull)) else {
        return;
    };
    let now = now_ms();
    let mut nodes = vec![hull.clone()];
    descendants(&world, hull, &mut nodes);
    for n in nodes {
        let st = n.data().harpoon_rope;
        if st.is_engaged && st.controller_expire_at_ms.is_some_and(|t| now >= t) {
            break_rope_for_clients(server, &n, false);
        }
    }
}

/// The `CSStartSkillPacket` tail for a successful mount / slave skill on a slave caster.
pub fn on_slave_skill_used(
    server: &GameServer,
    slave: &SlaveRef,
    skill_id: u32,
    target: &SkillCastTarget,
    operator: &PlayerRef,
) {
    if skill_id == SHIP_LAUNCH_HARPOON_SKILL_ID {
        on_launch_succeeded(server, slave, target, Some(operator));
    } else if skill_id == SHIP_CUT_HARPOON_ROPE_SKILL_ID {
        on_cut_rope(server, slave);
    }
}

/// `CSUnhangPacket.Read`. 1.2 does not send the target obj id: it is the unit's sticky parent,
/// which is cleared; a ship the unit was hanging on (its harpoon rope) has its rope broken for
/// the clients.
pub fn unhang(server: &GameServer, character: &PlayerRef, unit_obj_id: u32, reason: u32) {
    if unit_obj_id != character.obj_id {
        return;
    }
    let me = WorldObject::from(character);
    let world = world_of(server, &me);
    let mut target_obj_id = 0;
    let mut sticky_slave = None;
    if let Some(world) = &world {
        // Connection.ActiveChar.ParentWorld.GetBaseUnit(unitObjId)
        let unit = world
            .object(unit_obj_id)
            .filter(|o| !matches!(o, WorldObject::Gimmick(_)));
        if let Some(unit) = unit {
            let sticky = world.sticky_parent(&unit);
            sticky_slave = sticky.as_ref().and_then(|s| s.as_slave().cloned());
            target_obj_id = sticky.as_ref().map_or(0, WorldObject::obj_id);
            world.set_sticky_parent(&unit, None);
        }
    }
    tracing::trace!(
        "Unhang, unitObjId: {unit_obj_id}, targetObjId: {target_obj_id}, Reason: {reason}"
    );
    broadcast(
        server,
        &me,
        &SCUnhungPacket {
            unit_obj_id,
            target_obj_id,
            reason,
        },
        false,
    );
    if let Some(slave) = sticky_slave {
        break_rope_for_clients(server, &slave, false);
    }
}

/// How far from the character a `CSHang` target can be (the 5 m doodad interaction distance plus
/// the 15 m allowance the cast target check adds, and the radius of a large target subtracted by
/// `distance_to`, rounded up).
const HANG_REACH: f32 = 30.0;

/// `CSHangPacket.Read`: the unit's sticky parent becomes the target and `SCHungPacket` goes to
/// the other characters in view.
pub fn hang(server: &GameServer, character: &PlayerRef, unit_obj_id: u32, target_obj_id: u32) {
    if unit_obj_id != character.obj_id || target_obj_id == unit_obj_id {
        return;
    }
    tracing::trace!("Hang, unitObjId: {unit_obj_id}, targetObjId: {target_obj_id}");
    let me = WorldObject::from(character);
    let Some(world) = world_of(server, &me) else {
        return;
    };
    let Some(target) = world.object(target_obj_id) else {
        tracing::debug!(target_obj_id, "Hang target is missing");
        return;
    };
    // Preserve NPC anchors used by the existing hang flow fixtures.
    if matches!(target, WorldObject::Player(_) | WorldObject::Mate(_)) {
        tracing::debug!(target_obj_id, "Unsupported hang target");
        return;
    }
    use crate::systems::skills::geometry::{distance_to, Target};
    let reach = distance_to(
        server,
        &Target::Obj(me.clone()),
        &Target::Obj(target.clone()),
        true,
    );
    if !reach.is_finite() || reach > HANG_REACH {
        tracing::debug!(
            character = %character.data().unit.name,
            target_obj_id,
            reach,
            "Hang target out of reach ignored"
        );
        return;
    }
    world.set_sticky_parent(&me, Some(&target));
    crate::world::broadcast(
        &world,
        &me,
        &crate::systems::npcs::doodad::interactions::SCHungPacket {
            unit_obj_id,
            target_obj_id,
        },
        false,
    );
    // The server has no DoodadFuncClimb action. The hang confirms the attachment only.
}

#[cfg(test)]
#[tokio::test]
async fn hanging_on_a_doodad_does_not_run_its_loot_func() {
    use std::sync::Arc;

    use crate::data::{items::ITEM_COINS, GameData};
    use crate::models::doodad::Doodad;
    use crate::systems::npcs::doodad::{
        manager::use_doodad,
        templates::{DoodadFunc, DoodadFuncLootItem, FuncTemplate},
    };
    use crate::systems::npcs::hooks::EconomyBridge;
    use crate::test_support::{spawn_player, test_character, test_server_with, TestClient};
    use crate::world::Entity;

    struct GiveCoins;
    impl EconomyBridge for GiveCoins {
        fn change_money(&self, _: &GameServer, player: &PlayerRef, amount: i64, _: u8) -> bool {
            player.data().money += amount;
            true
        }
    }

    let mut data = GameData::empty();
    let table = &mut data.systems.npcs.doodad;
    table.funcs_by_groups.insert(
        1,
        vec![DoodadFunc {
            group_id: 1,
            func_key: 1,
            func_id: 1,
            func_type: "DoodadFuncLootItem".into(),
            ..Default::default()
        }],
    );
    table
        .func_templates
        .entry("DoodadFuncLootItem")
        .or_default()
        .insert(
            1,
            FuncTemplate::LootItem(DoodadFuncLootItem {
                id: 1,
                item_id: ITEM_COINS,
                count_min: 7,
                count_max: 7,
                percent: 10_000,
                ..Default::default()
            }),
        );
    let server = test_server_with(data);
    server
        .systems
        .npcs
        .hooks
        .economy
        .install(Arc::new(GiveCoins));
    let client = TestClient::new(&server, 1, 1);
    let player = spawn_player(
        &server,
        &client,
        test_character(1, "Climber", 100.0, 100.0),
        10,
    );
    let initial_money = player.data().money;
    let world = server.world.world(0).unwrap();
    let doodad = Entity::new(20, Doodad::new(1));
    {
        let mut d = doodad.data();
        d.func_group_id = 1;
        d.transform.set_xyz(101.0, 100.0, 100.0);
    }
    world.spawn(&doodad, &server.view_ctx());
    hang(&server, &player, player.obj_id, doodad.obj_id);
    assert_eq!(player.core().sticky_parent(), doodad.obj_id);
    assert_eq!(player.data().money, initial_money);

    use_doodad(
        &server,
        &world,
        &doodad,
        Some(&WorldObject::from(&player)),
        0,
        0,
    );
    assert_eq!(player.data().money, initial_money + 7);
}
