//! 3.5 `Return` deferral (`Skill.CanDeferReturnUntilSkillEnded`, `ScheduleEffects` launch
//! marker delay) and the `SCTargetChangedPacket` guard while the client loads an instance.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use aaemu_game::config::AppConfig;
use aaemu_game::data::world_data::Portal;
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::GameData;
use aaemu_game::models::character::{Character, Inventory};
use aaemu_game::net::connection::{ConnCommand, GameConnection};
use aaemu_game::net::outbox::{outbox, OutboxReceiver};
use aaemu_game::net::registry::ClientPacket;
use aaemu_game::opcodes::sc;
use aaemu_game::packets::world_objects::SCTargetChangedPacket;
use aaemu_game::server::GameServer;
use aaemu_game::systems::instances::packets::CSInstanceLoadedPacket;
use aaemu_game::systems::npcs::portal::PortalTables;
use aaemu_game::systems::skills::data::effects::{
    BuffEffect, EffectKind, EffectTemplate, SpecialEffect,
};
use aaemu_game::systems::skills::data::misc::Anim;
use aaemu_game::systems::skills::data::{BuffTemplate, SkillEffect, SkillTemplate};
use aaemu_game::systems::skills::geometry::Target;
use aaemu_game::systems::skills::packets_special::SCLoadInstancePacket;
use aaemu_game::systems::skills::skill::{
    apply_effects, end_skill, schedule_effects, stop, CastCtx,
};
use aaemu_game::systems::skills::state::{SkillRef, SkillRun};
use aaemu_game::systems::skills::types::{
    ApplicationMethod, SkillCastTarget, SkillCaster, SkillObject, SkillTargetSelection,
};
use aaemu_game::world::{Player, PlayerRef, WorldObject};
use tokio::sync::mpsc;

const ZONE: u32 = 1;
const BUFF: u32 = 9001;
const GATE_44: u32 = 44;

/// Decodes the 3.5 `SCSkillFiredPacket` body (`sub_3C4CEC90`) and returns its wire delay.
fn fired_delay(body: &[u8]) -> u16 {
    use aaemu_commons::PacketStream;
    let mut s = PacketStream::from_bytes(body.to_vec());
    s.read_u16().expect("timeline id");
    let caster = s.read_u8().expect("caster kind");
    SkillCaster::read(caster, &mut s).expect("caster");
    let target = s.read_u8().expect("target kind");
    SkillCastTarget::read(target, &mut s).expect("target");
    let object = s.read_u8().expect("skill object kind");
    SkillObject::read(object, &mut s).expect("skill object");
    let delay = s.read_u16().expect("delay");
    s.read_u16().expect("channeling time");
    assert_eq!(s.read_u8().expect("extra flags"), 0);
    assert_eq!(s.read_pisc(2).expect("PISC").len(), 2);
    assert_eq!(s.read_u8().expect("flag"), 0);
    assert_eq!(s.remaining(), 0);
    delay
}
const GATE_867: u32 = 867;

struct Client {
    conn: GameConnection,
    out: OutboxReceiver,
    _cmd: mpsc::UnboundedReceiver<ConnCommand>,
}

fn new_client(server: &GameServer, id: u32, account: u32) -> Client {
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

impl Client {
    fn drain(&mut self) -> Vec<(u16, Vec<u8>)> {
        let mut v = Vec::new();
        while let Ok(f) = self.out.try_recv() {
            if f[1] == 1 {
                v.push((u16::from_le_bytes([f[4], f[5]]), f[6..].to_vec()));
            } else {
                v.push((u16::from_le_bytes([f[2], f[3]]), f[4..].to_vec()));
            }
        }
        v
    }

    fn drain_ops(&mut self) -> Vec<u16> {
        self.drain().into_iter().map(|(op, _)| op).collect()
    }
}

fn gate(id: u32, x: f32) -> Portal {
    Portal {
        id,
        zone_id: ZONE,
        x,
        y: 100.0,
        z: 100.0,
        yaw: 0.0,
        ..Portal::default()
    }
}

fn base_data(world_gates: Vec<Portal>) -> GameData {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, ZONE)],
        Vec::new(),
    )
    .expect("world templates");
    data.systems.npcs.portal =
        PortalTables::from_parts(Vec::new(), world_gates, Vec::new(), Vec::new())
            .expect("portal tables");
    data
}

fn server_with(data: GameData) -> Arc<GameServer> {
    let mut config = AppConfig::default();
    config.connections.mysql_provider.host = "127.0.0.1".into();
    config.connections.mysql_provider.port = 1;
    let db = sqlx::mysql::MySqlPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy_with(config.connections.mysql_provider.connect_options());
    let server = Arc::new(GameServer::new(config, db, data));
    aaemu_game::systems::skills::bind(&server);
    aaemu_game::systems::npcs::install_hooks(&server);
    aaemu_game::systems::economy::bridges::install(&server);
    server
}

fn spawn_player(server: &GameServer, client: &mut Client) -> PlayerRef {
    let mut c = Character::new(1, 1001, Default::default());
    c.obj_id = 0x100;
    c.access_level = 100;
    c.unit.name = "Traveler".into();
    c.unit.level = 10;
    c.unit.hp = 1_000;
    c.unit.max_hp = 1_000;
    c.unit.mp = 1_000;
    c.unit.max_mp = 1_000;
    c.inventory = Inventory::standalone(1, 50, 50);
    c.unit.transform.set_xyz(100.0, 100.0, 100.0);
    c.unit.transform.zone_id = ZONE;
    let p = Player::new(c, client.conn.handle());
    assert!(server.world.try_add_character(&p));
    let world = server.world.world(0).expect("world");
    world.spawn(&p, &server.view_ctx());
    client.conn.active_char = Some(p.clone());
    p
}

fn add_special(data: &mut GameData, id: u32, special_effect_type_id: i32, value1: i32) {
    data.systems.skills.add_effect(
        EffectKind::SpecialEffect,
        EffectTemplate::Special(SpecialEffect {
            id,
            special_effect_type_id,
            value1,
            value2: 0,
            value3: 0,
            value4: 0,
        }),
        id,
    );
}

fn effect_row(effect_id: u32, kind: EffectKind, actual_id: u32) -> SkillEffect {
    SkillEffect {
        effect_id,
        template: Some((kind, actual_id)),
        weight: 0,
        start_level: 0,
        end_level: 255,
        friendly: true,
        non_friendly: true,
        chance: 100,
        application_method: ApplicationMethod::Source as u32,
        ..SkillEffect::default()
    }
}

fn return_buff_template(id: u32, with_buff: bool) -> SkillTemplate {
    let mut effects = vec![SkillEffect {
        effect_id: 1,
        template: Some((EffectKind::SpecialEffect, 161)),
        start_level: 0,
        end_level: 255,
        friendly: true,
        non_friendly: true,
        chance: 100,
        application_method: ApplicationMethod::Source as u32,
        ..SkillEffect::default()
    }];
    if with_buff {
        effects.push(SkillEffect {
            effect_id: 2,
            template: Some((EffectKind::BuffEffect, 10982)),
            start_level: 0,
            end_level: 255,
            friendly: true,
            non_friendly: true,
            chance: 100,
            application_method: ApplicationMethod::Source as u32,
            ..SkillEffect::default()
        });
    }
    SkillTemplate {
        id,
        target_type: 0,
        target_selection: SkillTargetSelection::Source as i32,
        effects,
        ..SkillTemplate::default()
    }
}

fn prepare_return_data(gate_id: u32, with_buff: bool, template_id: u32) -> GameData {
    let mut data = base_data(vec![gate(gate_id, 110.0)]);
    add_special(&mut data, 161, 25, gate_id as i32);
    if with_buff {
        data.systems.skills.add_buff(BuffTemplate {
            id: BUFF,
            duration: 60_000,
            ..BuffTemplate::default()
        });
        data.systems.skills.add_effect(
            EffectKind::BuffEffect,
            EffectTemplate::Buff(BuffEffect {
                id: 10982,
                buff_id: Some(BUFF),
                chance: 100,
                stack: 1,
                ab_level: 0,
            }),
            10982,
        );
    }
    let template = return_buff_template(template_id, with_buff);
    data.systems.skills.add_skill(template);
    data
}

fn cast_ctx(player: &PlayerRef) -> CastCtx {
    let caster = WorldObject::from(player);
    CastCtx {
        caster: caster.clone(),
        caster_caster: SkillCaster::Unit(caster.obj_id()),
        target: Target::Obj(caster.clone()),
        target_caster: SkillCastTarget::Unit(caster.obj_id()),
        skill_object: SkillObject::None,
    }
}

fn run_direct_skill(server: &GameServer, player: &PlayerRef, skill: &SkillRef) {
    apply_effects(server, skill, &cast_ctx(player));
}

fn position(player: &PlayerRef) -> (f32, f32, f32) {
    let t = player.data().unit.transform;
    (t.x, t.y, t.z)
}

fn has_teleport(ops: &[u16]) -> bool {
    ops.contains(&sc::SCLoadInstancePacket) || ops.contains(&sc::SCTeleportUnitPacket)
}

#[tokio::test]
async fn return_with_buff_defers_teleport_until_skill_ended_after_skill_ended_packet() {
    for (template_id, with_buff) in [(10_594u32, true), (35_298u32, false)] {
        let server = server_with(prepare_return_data(GATE_44, with_buff, template_id));
        let mut client = new_client(&server, 1, 1001);
        let player = spawn_player(&server, &mut client);
        client.drain();

        let template = server
            .game_data
            .systems
            .skills
            .skill(template_id)
            .expect("skill template")
            .clone();
        let skill = SkillRun::new(template, 1);
        skill.state().tl_id = 42;
        let caster = WorldObject::from(&player);
        run_direct_skill(&server, &player, &skill);

        let ops = client.drain_ops();
        assert!(
            !has_teleport(&ops),
            "Return must wait for SCSkillEnded before loading the destination: {ops:x?}"
        );
        assert_eq!(position(&player), (100.0, 100.0, 100.0));
        if with_buff {
            assert!(
                WorldObject::from(&player).with_base_unit(|b| b.buffs().check_buff(BUFF)),
                "the self buff 9001 is applied with the deferred Return"
            );
        }

        end_skill(&server, &skill, &caster);
        let frames = client.drain();
        let ops: Vec<u16> = frames.iter().map(|(op, _)| *op).collect();
        let ended = ops
            .iter()
            .position(|op| *op == sc::SCSkillEndedPacket)
            .expect("SCSkillEnded");
        let load = ops
            .iter()
            .position(|op| *op == sc::SCLoadInstancePacket)
            .expect("SCLoadInstance");
        let teleport = ops
            .iter()
            .position(|op| *op == sc::SCTeleportUnitPacket)
            .expect("SCTeleportUnit");
        assert!(
            ended < load && load < teleport,
            "packet order must be SkillEnded -> LoadInstance -> TeleportUnit: {ops:x?}"
        );
        let moved = position(&player);
        assert!(
            (moved.0 - 110.0).abs() < 0.01 && (moved.1 - 100.0).abs() < 0.01,
            "the deferred return moved the player to gate 44, got {moved:?}"
        );
    }
}

#[tokio::test]
async fn deferred_return_is_discarded_when_the_cast_is_cancelled() {
    let server = server_with(prepare_return_data(GATE_44, true, 10_594));
    let mut client = new_client(&server, 1, 1001);
    let player = spawn_player(&server, &mut client);
    client.drain();

    let template = server
        .game_data
        .systems
        .skills
        .skill(10_594)
        .expect("skill template")
        .clone();
    let skill = SkillRun::new(template, 1);
    skill.state().tl_id = 42;
    let caster = WorldObject::from(&player);
    run_direct_skill(&server, &player, &skill);
    assert!(!has_teleport(&client.drain_ops()));

    // A client stop cancels the stage; EndSkill must not run the stored destination.
    stop(&server, &skill, &caster, 0);
    let ops = client.drain_ops();
    assert!(ops.contains(&sc::SCCastingStoppedPacket), "{ops:x?}");
    assert!(ops.contains(&sc::SCSkillEndedPacket), "{ops:x?}");
    assert!(
        !has_teleport(&ops),
        "a cancelled cast discards its deferred Return: {ops:x?}"
    );
    assert_eq!(position(&player), (100.0, 100.0, 100.0));
}

#[tokio::test]
async fn non_standalone_return_and_plot_returns_teleport_immediately() {
    // Return + Return (more than one Return) is not deferred.
    let mut data = base_data(vec![gate(GATE_44, 110.0)]);
    add_special(&mut data, 161, 25, GATE_44 as i32);
    add_special(&mut data, 162, 25, GATE_44 as i32);
    let template = SkillTemplate {
        id: 35_294,
        target_type: 0,
        target_selection: SkillTargetSelection::Source as i32,
        effects: vec![
            effect_row(1, EffectKind::SpecialEffect, 161),
            effect_row(2, EffectKind::SpecialEffect, 162),
        ],
        ..SkillTemplate::default()
    };
    data.systems.skills.add_skill(template);
    let server = server_with(data);
    let mut client = new_client(&server, 1, 1001);
    let player = spawn_player(&server, &mut client);
    client.drain();
    let skill = SkillRun::new(
        server
            .game_data
            .systems
            .skills
            .skill(35_294)
            .expect("skill template")
            .clone(),
        1,
    );
    skill.state().tl_id = 42;
    run_direct_skill(&server, &player, &skill);
    let ops = client.drain_ops();
    assert!(
        ops.contains(&sc::SCLoadInstancePacket) && ops.contains(&sc::SCTeleportUnitPacket),
        "Return + another Return must execute immediately: {ops:x?}"
    );
    assert!(!ops.contains(&sc::SCSkillEndedPacket));
    assert!((position(&player).0 - 110.0).abs() < 0.01);

    // A plot skill is never deferred (ShouldDeferEndSkillToPlot).
    let mut data = base_data(vec![gate(GATE_44, 110.0)]);
    add_special(&mut data, 161, 25, GATE_44 as i32);
    let mut template = return_buff_template(35_299, false);
    template.plot_id = Some(1);
    data.systems.skills.add_skill(template);
    let server = server_with(data);
    let mut client = new_client(&server, 1, 1001);
    let player = spawn_player(&server, &mut client);
    client.drain();
    let skill = SkillRun::new(
        server
            .game_data
            .systems
            .skills
            .skill(35_299)
            .expect("skill template")
            .clone(),
        1,
    );
    skill.state().tl_id = 42;
    run_direct_skill(&server, &player, &skill);
    let ops = client.drain_ops();
    assert!(
        ops.contains(&sc::SCLoadInstancePacket),
        "a Return with a plot teleports immediately: {ops:x?}"
    );
    assert!(!ops.contains(&sc::SCSkillEndedPacket));
}

#[tokio::test]
async fn light_of_the_world_return_with_interaction_waits_for_skill_end() {
    let mut data = base_data(vec![gate(GATE_867, 115.0)]);
    add_special(&mut data, 29639, 25, GATE_867 as i32);
    data.systems.skills.add_effect(
        EffectKind::InteractionEffect,
        EffectTemplate::Interaction {
            id: 6706,
            world_interaction: 19,
            doodad_id: 0,
        },
        6706,
    );
    let template = SkillTemplate {
        id: 36_702,
        target_type: 0,
        target_selection: SkillTargetSelection::Source as i32,
        effects: vec![
            effect_row(1, EffectKind::SpecialEffect, 29639),
            effect_row(2, EffectKind::InteractionEffect, 6706),
        ],
        ..SkillTemplate::default()
    };
    data.systems.skills.add_skill(template);
    let server = server_with(data);
    let mut client = new_client(&server, 1, 1001);
    let player = spawn_player(&server, &mut client);
    client.drain();

    let skill = SkillRun::new(
        server
            .game_data
            .systems
            .skills
            .skill(36_702)
            .expect("skill template")
            .clone(),
        1,
    );
    skill.state().tl_id = 42;
    let caster = WorldObject::from(&player);
    run_direct_skill(&server, &player, &skill);
    let ops = client.drain_ops();
    assert!(
        !has_teleport(&ops),
        "36702 must credit its InteractionEffect before loading: {ops:x?}"
    );
    end_skill(&server, &skill, &caster);
    let ops = client.drain_ops();
    let ended = ops
        .iter()
        .position(|op| *op == sc::SCSkillEndedPacket)
        .expect("SCSkillEnded");
    let load = ops
        .iter()
        .position(|op| *op == sc::SCLoadInstancePacket)
        .expect("SCLoadInstance");
    assert!(
        ended < load,
        "36702 SCSkillEnded must precede SCLoadInstance: {ops:x?}"
    );
    assert!((position(&player).0 - 115.0).abs() < 0.01);
}

#[tokio::test(start_paused = true)]
async fn schedule_effects_waits_for_the_return_launch_marker() {
    for (effect_delay, expected_delay) in [(0i32, 254i32), (600, 600)] {
        let mut data = base_data(vec![gate(GATE_44, 110.0)]);
        add_special(&mut data, 161, 25, GATE_44 as i32);
        data.systems.skills.anims.anims.insert(
            203,
            Anim {
                id: 203,
                name: "all_co_sk_spell_launch_bless".into(),
                duration: 600,
                combat_sync_time: 254,
                ..Default::default()
            },
        );
        let mut template = return_buff_template(35_298, false);
        template.casting_time = 500;
        template.fx_group_id = 428;
        template.fire_anim_id = 203;
        template.effect_delay = effect_delay;
        data.systems.skills.add_skill(template);
        let server = server_with(data);
        let mut client = new_client(&server, 1, 1001);
        let player = spawn_player(&server, &mut client);
        client.drain();

        let skill = SkillRun::new(
            server
                .game_data
                .systems
                .skills
                .skill(35_298)
                .expect("skill template")
                .clone(),
            1,
        );
        skill.state().tl_id = 7;
        schedule_effects(&server, &skill, &cast_ctx(&player));
        let frames = client.drain();
        let fired = frames
            .iter()
            .find(|(op, _)| *op == sc::SCSkillFiredPacket)
            .expect("SCSkillFired")
            .1
            .clone();
        let wire_delay = fired_delay(&fired);
        assert_eq!(
            i32::from(wire_delay),
            expected_delay / 10 + 10,
            "effect_delay {effect_delay}: computed Return delay must be {expected_delay} ms"
        );
        assert!(
            !frames.iter().any(|(op, _)| *op == sc::SCSkillEndedPacket),
            "the deferred effect must stay scheduled"
        );

        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_millis((expected_delay - 1) as u64)).await;
        tokio::task::yield_now().await;
        assert!(
            !has_teleport(&client.drain_ops()),
            "Return must not run before its launch-marker delay ({expected_delay} ms)"
        );
        tokio::time::advance(Duration::from_millis(1)).await;
        tokio::task::yield_now().await;
        tokio::task::yield_now().await;
        let ops = client.drain_ops();
        assert!(
            ops.contains(&sc::SCSkillEndedPacket)
                && ops.contains(&sc::SCLoadInstancePacket)
                && ops.contains(&sc::SCTeleportUnitPacket),
            "the scheduled Return ends and teleports at {expected_delay} ms: {ops:x?}"
        );
        assert!((position(&player).0 - 110.0).abs() < 0.01);
    }

    // A Return that cannot be deferred keeps the ordinary (immediate) effect schedule.
    let mut data = base_data(vec![gate(GATE_44, 110.0)]);
    add_special(&mut data, 161, 25, GATE_44 as i32);
    add_special(&mut data, 162, 25, GATE_44 as i32);
    data.systems.skills.anims.anims.insert(
        203,
        Anim {
            id: 203,
            name: "all_co_sk_spell_launch_bless".into(),
            duration: 600,
            combat_sync_time: 254,
            ..Default::default()
        },
    );
    let template = SkillTemplate {
        id: 35_294,
        target_type: 0,
        target_selection: SkillTargetSelection::Source as i32,
        casting_time: 500,
        fx_group_id: 428,
        fire_anim_id: 203,
        effects: vec![
            effect_row(1, EffectKind::SpecialEffect, 161),
            effect_row(2, EffectKind::SpecialEffect, 162),
        ],
        ..SkillTemplate::default()
    };
    data.systems.skills.add_skill(template);
    let server = server_with(data);
    let mut client = new_client(&server, 1, 1001);
    let player = spawn_player(&server, &mut client);
    client.drain();
    let skill = SkillRun::new(
        server
            .game_data
            .systems
            .skills
            .skill(35_294)
            .expect("skill template")
            .clone(),
        1,
    );
    skill.state().tl_id = 8;
    schedule_effects(&server, &skill, &cast_ctx(&player));
    let frames = client.drain();
    let fired = frames
        .iter()
        .find(|(op, _)| *op == sc::SCSkillFiredPacket)
        .expect("SCSkillFired")
        .1
        .clone();
    assert_eq!(i32::from(fired_delay(&fired)), 10);
    let ops: Vec<u16> = frames.iter().map(|(op, _)| *op).collect();
    assert!(
        ops.contains(&sc::SCSkillEndedPacket) && has_teleport(&ops),
        "a non-deferrable Return runs without the launch-marker wait: {ops:x?}"
    );
}

#[tokio::test]
async fn target_changes_are_suppressed_while_the_client_loads_an_instance() {
    let server = server_with(base_data(vec![gate(GATE_44, 110.0)]));
    let mut client = new_client(&server, 1, 1001);
    let player = spawn_player(&server, &mut client);
    client.drain();

    // Before any load, target changes are delivered normally.
    player.send(SCTargetChangedPacket {
        obj_id: player.obj_id,
        target_obj_id: 5,
    });
    assert_eq!(client.drain_ops(), vec![sc::SCTargetChangedPacket]);

    // SCLoadInstance arms the guard.
    player.send(SCLoadInstancePacket {
        instance_id: 0,
        zone_id: ZONE,
        x: 100.0,
        y: 100.0,
        z: 100.0,
        ang_x: 0.0,
        ang_y: 0.0,
        ang_z: 0.0,
    });
    assert_eq!(client.drain_ops(), vec![sc::SCLoadInstancePacket]);

    // Character.SendPacket, a direct connection send and a broadcast around the player are all
    // dropped while the client has no local actor.
    player.send(SCTargetChangedPacket {
        obj_id: player.obj_id,
        target_obj_id: 6,
    });
    client.conn.send(&SCTargetChangedPacket {
        obj_id: player.obj_id,
        target_obj_id: 7,
    });
    let world = server.world.world(0).expect("world");
    aaemu_game::world::broadcast(
        &world,
        &WorldObject::from(&player),
        &SCTargetChangedPacket {
            obj_id: player.obj_id,
            target_obj_id: 8,
        },
        true,
    );
    assert!(
        client.drain_ops().is_empty(),
        "SCTargetChanged must be dropped until the client acknowledges the load"
    );

    // CSInstanceLoaded completes the load; subsequent target changes are delivered again.
    CSInstanceLoadedPacket
        .handle(&server, &mut client.conn)
        .await
        .expect("CSInstanceLoaded");
    client.drain();
    player.send(SCTargetChangedPacket {
        obj_id: player.obj_id,
        target_obj_id: 9,
    });
    assert_eq!(client.drain_ops(), vec![sc::SCTargetChangedPacket]);

    // The guard is armed again by the next load and cleared by CSNotifyInGameCompleted even
    // without an InstanceLoaded acknowledgement.
    player.send(SCLoadInstancePacket {
        instance_id: 0,
        zone_id: ZONE,
        x: 100.0,
        y: 100.0,
        z: 100.0,
        ang_x: 0.0,
        ang_y: 0.0,
        ang_z: 0.0,
    });
    client.drain();
    player.send(SCTargetChangedPacket {
        obj_id: player.obj_id,
        target_obj_id: 10,
    });
    assert!(client.drain_ops().is_empty());
    aaemu_game::world::session::notify_in_game_completed(&server, &mut client.conn);
    client.drain();
    player.send(SCTargetChangedPacket {
        obj_id: player.obj_id,
        target_obj_id: 11,
    });
    assert_eq!(client.drain_ops(), vec![sc::SCTargetChangedPacket]);
}
