//! 3.5 `CSMoveUnitPacket` crowd-control gate: a stunned / rooted / snared unit cannot make
//! voluntary horizontal client moves (the client receives the server's `SCOneUnitMovement`
//! correction), while rotation-in-place, vertical movement, attached (standing-on) movement
//! and server-driven impulse / knockback windows still pass.

use std::net::SocketAddr;
use std::time::Duration;

use aaemu_commons::PacketStream;
use aaemu_game::config::AppConfig;
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::GameData;
use aaemu_game::models::character::{Character, Inventory};
use aaemu_game::models::movement::{
    convert_direction_to_radian, GameStanceType, MoveKind, MoveType, MoveTypeActorFlags,
    MoveTypeAlertness, MoveTypeFlags, UnitMove,
};
use aaemu_game::models::slave::Slave;
use aaemu_game::net::connection::{ConnCommand, GameConnection};
use aaemu_game::net::outbox::{outbox, OutboxReceiver};
use aaemu_game::opcodes::sc;
use aaemu_game::server::GameServer;
use aaemu_game::systems::skills::buffs;
use aaemu_game::systems::skills::data::BuffTemplate;
use aaemu_game::systems::skills::effects::special;
use aaemu_game::systems::skills::effects::{EffectArgs, EffectSource};
use aaemu_game::systems::skills::geometry::Target;
use aaemu_game::systems::skills::types::{CastAction, SkillCastTarget, SkillCaster, SkillObject};
use aaemu_game::world::session::move_unit;
use aaemu_game::world::{Entity, Player, PlayerRef, WorldObject};
use tokio::sync::mpsc;

const ZONE: u32 = 1;
const STUN: u32 = 9001;
const SNARE: u32 = 9002;
const SLOW_SHACKLE: u32 = 9003;
const SHACKLE: u32 = 9004;
const SNARE_TAG: u32 = 27;
const SHACKLE_TAG: u32 = 160;
const DECREASE_MOVE_SPEED_TAG: u32 = 161;

fn test_server() -> GameServer {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, ZONE)],
        Vec::new(),
    )
    .expect("world templates");
    data.systems.skills.add_buff(BuffTemplate {
        id: STUN,
        duration: 600_000,
        stun: true,
        ..BuffTemplate::default()
    });
    data.systems.skills.add_buff(BuffTemplate {
        id: SNARE,
        duration: 600_000,
        ..BuffTemplate::default()
    });
    data.systems.skills.add_buff(BuffTemplate {
        id: SLOW_SHACKLE,
        duration: 600_000,
        ..BuffTemplate::default()
    });
    data.systems.skills.add_buff(BuffTemplate {
        id: SHACKLE,
        duration: 600_000,
        ..BuffTemplate::default()
    });
    data.systems
        .skills
        .tagged_buffs
        .insert(SNARE_TAG, vec![SNARE]);
    data.systems.skills.buff_tags.insert(SNARE, vec![SNARE_TAG]);
    data.systems
        .skills
        .tagged_buffs
        .insert(SHACKLE_TAG, vec![SLOW_SHACKLE, SHACKLE]);
    data.systems
        .skills
        .buff_tags
        .insert(SLOW_SHACKLE, vec![SHACKLE_TAG, DECREASE_MOVE_SPEED_TAG]);
    data.systems
        .skills
        .buff_tags
        .insert(SHACKLE, vec![SHACKLE_TAG]);
    let mut config = AppConfig::default();
    config.world.move_guard_enabled = false;
    config.connections.mysql_provider.host = "127.0.0.1".into();
    config.connections.mysql_provider.port = 1;
    let db = sqlx::mysql::MySqlPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy_with(config.connections.mysql_provider.connect_options());
    let server = GameServer::new(config, db, data);
    aaemu_game::systems::skills::install_hooks(&server);
    aaemu_game::systems::npcs::install_hooks(&server);
    server
}

struct Client {
    conn: GameConnection,
    out: OutboxReceiver,
    _cmd: mpsc::UnboundedReceiver<ConnCommand>,
}

fn client(server: &GameServer, id: u32, account: u32) -> Client {
    let (out_tx, out) = outbox();
    let (cmd_tx, cmd) = mpsc::unbounded_channel();
    let peer: SocketAddr = "127.0.0.1:50000".parse().expect("peer");
    let (mut conn, handle) = GameConnection::new(id, peer, out_tx, cmd_tx);
    conn.set_account_id(account);
    server.connections.add(handle);
    Client {
        conn,
        out,
        _cmd: cmd,
    }
}

fn drain(client: &mut Client) -> Vec<(u16, Vec<u8>)> {
    let mut v = Vec::new();
    while let Ok(f) = client.out.try_recv() {
        if f[1] == 1 {
            v.push((u16::from_le_bytes([f[4], f[5]]), f[6..].to_vec()));
        } else {
            v.push((0x8000 | u16::from_le_bytes([f[2], f[3]]), f[4..].to_vec()));
        }
    }
    v
}

fn spawn_player(
    server: &GameServer,
    client: &mut Client,
    id: u32,
    obj_id: u32,
    x: f32,
    y: f32,
) -> PlayerRef {
    let mut c = Character::new(id, 1000 + id, Default::default());
    c.obj_id = obj_id;
    c.unit.name = format!("P{id}");
    c.unit.level = 10;
    c.unit.faction_id = 101;
    c.unit.hp = 1000;
    c.unit.max_hp = 1000;
    c.unit.mp = 1000;
    c.unit.max_mp = 1000;
    c.inventory = Inventory::standalone(id, 50, 50);
    c.unit.transform.set_xyz(x, y, 100.0);
    c.unit.transform.zone_id = ZONE;
    c.finished_loading = true;
    let p = Player::new(c, client.conn.handle());
    assert!(server.world.try_add_character(&p));
    let world = server.world.world(0).expect("world");
    world.spawn(&p, &server.view_ctx());
    client.conn.active_char = Some(p.clone());
    p
}

fn pos(p: &PlayerRef) -> (f32, f32, f32) {
    let t = p.data().unit.transform;
    (t.x, t.y, t.z)
}

fn unit_move(
    x: f32,
    y: f32,
    z: f32,
    flags: MoveTypeFlags,
    rotation_z: i8,
    actor_flags: MoveTypeActorFlags,
    gc_id: u32,
) -> MoveType {
    let mut mt = MoveType::new(MoveKind::Unit(UnitMove {
        x,
        y,
        z,
        rotation_z,
        actor_flags,
        gc_id,
        ..UnitMove::default()
    }));
    mt.time = 1234;
    mt.flags = flags;
    mt
}

fn add_buff(server: &GameServer, player: &PlayerRef, buff_id: u32) {
    let obj = WorldObject::from(player);
    buffs::add_buff_by_id(server, &obj, buff_id, &obj, 0);
}

fn remove_buff(server: &GameServer, player: &PlayerRef, buff_id: u32) {
    let obj = WorldObject::from(player);
    buffs::remove_buff(server, &obj, buff_id);
}

fn assert_correction(
    body: &[u8],
    obj_id: u32,
    expected: (f32, f32, f32),
    expected_flags: u8,
    stance: GameStanceType,
    alertness: MoveTypeAlertness,
) {
    let mut s = PacketStream::from_bytes(body.to_vec());
    assert_eq!(s.read_bc().expect("obj id"), obj_id);
    assert_eq!(s.read_u8().expect("move type"), 1, "UnitMoveType");
    let _time = s.read_u32().expect("time");
    assert_eq!(s.read_u8().expect("flags"), expected_flags);
    let p = s.read_position().expect("position");
    assert!(
        (p.0 - expected.0).abs() < 0.01
            && (p.1 - expected.1).abs() < 0.01
            && (p.2 - expected.2).abs() < 0.01,
        "correction position {p:?} must be the server position {expected:?}"
    );
    for _ in 0..3 {
        assert_eq!(s.read_i16().expect("velocity"), 0, "zero velocity");
    }
    for _ in 0..3 {
        let _ = s.read_i8().expect("rotation");
    }
    for _ in 0..3 {
        assert_eq!(s.read_i8().expect("delta movement"), 0);
    }
    assert_eq!(s.read_u8().expect("stance"), stance.0);
    assert_eq!(s.read_u8().expect("alertness"), alertness.0);
    assert_eq!(s.read_u16().expect("actor flags"), 0);
    assert_eq!(s.remaining(), 0);
}

#[tokio::test]
async fn stunned_player_is_blocked_horizontally_but_can_turn_and_fall() {
    let server = test_server();
    let mut c = client(&server, 1, 1001);
    let p = spawn_player(&server, &mut c, 1, 0x100, 100.0, 100.0);
    drain(&mut c);
    add_buff(&server, &p, STUN);
    drain(&mut c);

    // A voluntary horizontal move is refused and answered with the server position.
    let mt = unit_move(
        105.0,
        100.0,
        100.0,
        MoveTypeFlags::MOVING | MoveTypeFlags::IN_COMBAT,
        0,
        MoveTypeActorFlags::NONE,
        0,
    );
    move_unit(&server, &mut c.conn, 0x100, mt).await;
    assert_eq!(pos(&p), (100.0, 100.0, 100.0), "a stunned unit stays put");
    let ops = drain(&mut c);
    let corrections: Vec<_> = ops
        .iter()
        .filter(|(op, _)| *op == sc::SCOneUnitMovementPacket)
        .collect();
    assert_eq!(corrections.len(), 1, "one movement correction: {ops:?}");
    assert!(
        !ops.iter().any(|(op, _)| *op == sc::SCTeleportUnitPacket),
        "the CC gate uses a movement correction, not a teleport"
    );
    assert_correction(
        &corrections[0].1,
        0x100,
        (100.0, 100.0, 100.0),
        MoveTypeFlags::STOPPING.0 | MoveTypeFlags::IN_COMBAT.0,
        GameStanceType::default(),
        MoveTypeAlertness::default(),
    );

    // Rotation-in-place (no horizontal delta) is allowed under the stun.
    let mt = unit_move(
        100.0,
        100.0,
        100.0,
        MoveTypeFlags::MOVING,
        32,
        MoveTypeActorFlags::NONE,
        0,
    );
    move_unit(&server, &mut c.conn, 0x100, mt).await;
    let expected_rot = convert_direction_to_radian(32) as f32;
    assert!(
        (p.data().unit.transform.rot_z - expected_rot).abs() < 1e-4,
        "rotation update is accepted under CC"
    );
    let ops = drain(&mut c);
    assert!(
        !ops.iter().any(|(op, _)| *op == sc::SCOneUnitMovementPacket),
        "no correction for rotation-in-place: {ops:?}"
    );

    // Vertical-only movement (falling) is also admitted.
    let mt = unit_move(
        100.0,
        100.0,
        90.0,
        MoveTypeFlags::MOVING,
        32,
        MoveTypeActorFlags::NONE,
        0,
    );
    move_unit(&server, &mut c.conn, 0x100, mt).await;
    assert_eq!(p.data().unit.transform.z, 90.0, "vertical movement passes");
    let ops = drain(&mut c);
    assert!(!ops.iter().any(|(op, _)| *op == sc::SCOneUnitMovementPacket));

    // Death is not movable either.
    p.data().unit.hp = 0;
    let mt = unit_move(
        110.0,
        100.0,
        90.0,
        MoveTypeFlags::MOVING,
        32,
        MoveTypeActorFlags::NONE,
        0,
    );
    move_unit(&server, &mut c.conn, 0x100, mt).await;
    assert_eq!(p.data().unit.transform.x, 100.0, "a dead unit stays put");
    let ops = drain(&mut c);
    assert_eq!(
        ops.iter()
            .filter(|(op, _)| *op == sc::SCOneUnitMovementPacket)
            .count(),
        1
    );
}

#[tokio::test]
async fn snare_and_shackle_tags_gate_movement_but_a_pure_slow_does_not() {
    let server = test_server();
    let mut c = client(&server, 1, 1001);
    let p = spawn_player(&server, &mut c, 1, 0x100, 100.0, 100.0);
    drain(&mut c);

    // Snare tag 27 blocks.
    add_buff(&server, &p, SNARE);
    drain(&mut c);
    let mt = unit_move(
        105.0,
        100.0,
        100.0,
        MoveTypeFlags::MOVING,
        0,
        MoveTypeActorFlags::NONE,
        0,
    );
    move_unit(&server, &mut c.conn, 0x100, mt).await;
    assert_eq!(pos(&p).0, 100.0, "Snare blocks horizontal movement");
    assert_eq!(
        drain(&mut c)
            .iter()
            .filter(|(op, _)| *op == sc::SCOneUnitMovementPacket)
            .count(),
        1
    );
    remove_buff(&server, &p, SNARE);
    drain(&mut c);

    // Shackle + DecreaseMoveSpeed is a slow only: the unit may still move.
    add_buff(&server, &p, SLOW_SHACKLE);
    drain(&mut c);
    let mt = unit_move(
        102.0,
        100.0,
        100.0,
        MoveTypeFlags::MOVING,
        0,
        MoveTypeActorFlags::NONE,
        0,
    );
    move_unit(&server, &mut c.conn, 0x100, mt).await;
    let raw_ops = drain(&mut c);
    assert!(
        (p.data().unit.transform.x - 102.0).abs() < 0.01,
        "a pure Shackle+DecreaseMoveSpeed slow does not root: pos={:?} ops={raw_ops:?}",
        pos(&p)
    );
    remove_buff(&server, &p, SLOW_SHACKLE);
    drain(&mut c);

    // Shackle without a DecreaseMoveSpeed tag blocks.
    add_buff(&server, &p, SHACKLE);
    drain(&mut c);
    let mt = unit_move(
        108.0,
        100.0,
        100.0,
        MoveTypeFlags::MOVING,
        0,
        MoveTypeActorFlags::NONE,
        0,
    );
    move_unit(&server, &mut c.conn, 0x100, mt).await;
    assert!(
        (p.data().unit.transform.x - 102.0).abs() < 0.01,
        "a Shackle without DecreaseMoveSpeed blocks like the C# CanMove"
    );
    assert_eq!(
        drain(&mut c)
            .iter()
            .filter(|(op, _)| *op == sc::SCOneUnitMovementPacket)
            .count(),
        1
    );
}

#[tokio::test]
async fn knockback_forced_movement_window_admits_moves_under_stun_until_it_expires() {
    let server = test_server();
    let mut c = client(&server, 1, 1001);
    let p = spawn_player(&server, &mut c, 1, 0x100, 100.0, 100.0);
    let mut other = client(&server, 2, 1002);
    let caster = spawn_player(&server, &mut other, 2, 0x200, 95.0, 100.0);
    drain(&mut c);
    drain(&mut other);
    add_buff(&server, &p, STUN);
    drain(&mut c);

    let victim_obj = WorldObject::from(&p);
    let caster_obj = WorldObject::from(&caster);
    let skill_object = SkillObject::None;
    let args = EffectArgs {
        caster: Some(caster_obj.clone()),
        caster_caster: SkillCaster::Unit(caster_obj.obj_id()),
        target: Target::Obj(victim_obj.clone()),
        target_caster: SkillCastTarget::Unit(victim_obj.obj_id()),
        cast: CastAction::Skill {
            skill_id: 1,
            tl_id: 0,
        },
        source: EffectSource::default(),
        skill_object: &skill_object,
    };
    // Special effect 13 = KnockBack (3 m away from the caster).
    special::execute(&server, 13, &args, [3000, 3, 0, 0]);
    assert!(
        victim_obj.is_client_forced_movement_active(aaemu_game::world::now_ms()),
        "KnockBack opens the forced client movement window"
    );

    let mt = unit_move(
        110.0,
        100.0,
        100.0,
        MoveTypeFlags::MOVING,
        0,
        MoveTypeActorFlags::NONE,
        0,
    );
    move_unit(&server, &mut c.conn, 0x100, mt).await;
    assert!(
        (p.data().unit.transform.x - 110.0).abs() < 0.01,
        "a forced knockback movement passes while stunned"
    );
    let ops = drain(&mut c);
    assert!(
        !ops.iter().any(|(op, _)| *op == sc::SCOneUnitMovementPacket),
        "no correction during the forced window: {ops:?}"
    );

    // Once the window has expired the same stunned unit is blocked again.
    p.data().unit.client_forced_movement_until_ms = aaemu_game::world::now_ms() - 1;
    let mt = unit_move(
        120.0,
        100.0,
        100.0,
        MoveTypeFlags::MOVING,
        0,
        MoveTypeActorFlags::NONE,
        0,
    );
    move_unit(&server, &mut c.conn, 0x100, mt).await;
    assert!(
        (p.data().unit.transform.x - 110.0).abs() < 0.01,
        "after the forced window expires the stun blocks movement"
    );
    assert_eq!(
        drain(&mut c)
            .iter()
            .filter(|(op, _)| *op == sc::SCOneUnitMovementPacket)
            .count(),
        1
    );
}

#[tokio::test]
async fn attached_parent_movement_passes_the_gate_under_stun() {
    let server = test_server();
    let mut c = client(&server, 1, 1001);
    let p = spawn_player(&server, &mut c, 1, 0x100, 100.0, 100.0);
    add_buff(&server, &p, STUN);
    drain(&mut c);
    let world = server.world.world(0).expect("world");
    let hull = Entity::new(20, Slave::new(20, 1));
    hull.data().unit.transform.set_xyz(100.0, 100.0, 100.0);
    world.spawn(&hull, &server.view_ctx());
    let hull_obj = WorldObject::from(&hull);
    let player_obj = WorldObject::from(&p);
    world.attach_child(&hull_obj, &player_obj);
    p.data().unit.transform.set_xyz(1.0, 0.0, 0.0);

    let mt = unit_move(
        2.0,
        0.0,
        0.0,
        MoveTypeFlags::MOVING | MoveTypeFlags::STANDING_ON_OBJECT,
        0,
        MoveTypeActorFlags::STANDING_ON_OBJECT,
        20,
    );
    move_unit(&server, &mut c.conn, 0x100, mt).await;
    let ops = drain(&mut c);
    assert!(
        !ops.iter().any(|(op, _)| *op == sc::SCOneUnitMovementPacket),
        "attached movement is not corrected: {ops:?}"
    );
    let t = p.data().unit.transform;
    assert_eq!(t.parent_obj_id, 20, "the parent is preserved");
    assert_eq!((t.x, t.y, t.z), (2.0, 0.0, 0.0), "local offset moves");
}
