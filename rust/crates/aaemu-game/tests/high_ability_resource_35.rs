//! 3.5 high-ability resource (`Unit.HighAbilityRsc` / `MaxHighAbilityRsc`):
//! `SCUnitPointsPacket` carries the 4th `highAbilityRsc` field, `ChangeHighAbilityResource` /
//! `TrySpendHighAbilityResource` clamp and broadcast, skills check `min_high_ability_resource`
//! and the active high ability, effects filter by `start/end_high_ability_resource`,
//! `HighAbilityResourceEffect` changes the resource, and plot conditions 19/20 evaluate the
//! resource band / `PlotCondition` unit requirements.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use aaemu_commons::PacketStream;
use tokio::sync::mpsc;

use aaemu_game::config::AppConfig;
use aaemu_game::data::skills::HighAbilityData;
use aaemu_game::data::world_templates::{WorldTemplate, WorldTemplates};
use aaemu_game::data::GameData;
use aaemu_game::models::character::{Character, Inventory};
use aaemu_game::models::npc::Npc;
use aaemu_game::net::connection::{ConnCommand, GameConnection};
use aaemu_game::net::outbox::{outbox, OutboxReceiver};
use aaemu_game::net::packet::encode;
use aaemu_game::opcodes::sc;
use aaemu_game::packets::world::SCUnitPointsPacket;
use aaemu_game::server::GameServer;
use aaemu_game::systems::skills::ability_resource;
use aaemu_game::systems::skills::data::effects::{
    EffectKind, EffectTemplate, HighAbilityResourceEffect,
};
use aaemu_game::systems::skills::data::plots::PlotCondition;
use aaemu_game::systems::skills::data::{SkillEffect, SkillTemplate, UnitReq};
use aaemu_game::systems::skills::geometry::Target;
use aaemu_game::systems::skills::plots::{condition_check, PlotState};
use aaemu_game::systems::skills::skill::{use_skill, CastCtx};
use aaemu_game::systems::skills::state::{SkillRef, SkillRun};
use aaemu_game::systems::skills::types::{skill_result, SkillCastTarget, SkillCaster, SkillObject};
use aaemu_game::world::{Entity, NpcRef, Player, PlayerRef, WorldObject};

const ZONE: u32 = 1;
const PLAYER_OBJ: u32 = 0x100;
const NPC_OBJ: u32 = 0x200;
const ABILITY: u8 = 1;
const ABILITY_NONE: u8 = 13;
const EFFECT_ADD_250: u32 = 1;
const EFFECT_ADD_200: u32 = 2;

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
}

fn base_data() -> GameData {
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, ZONE)],
        Vec::new(),
    )
    .expect("world templates");
    data.skills.high_ability_capacities.insert(
        (ABILITY, 1),
        HighAbilityData {
            id: 1,
            capacity: 600,
            or_unit_reqs: false,
        },
    );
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
    server
}

fn spawn_player(server: &GameServer, client: &mut Client) -> PlayerRef {
    let mut c = Character::new(1, 1001, Default::default());
    c.obj_id = PLAYER_OBJ;
    c.race = 1;
    c.unit.name = "Caster".into();
    c.unit.level = 10;
    c.unit.hp = 1000;
    c.unit.max_hp = 1000;
    c.unit.mp = 1000;
    c.unit.max_mp = 1000;
    c.unit.transform.set_xyz(100.0, 100.0, 100.0);
    c.unit.transform.zone_id = ZONE;
    c.inventory = Inventory::standalone(1, 50, 50);
    c.high_ability1 = ABILITY;
    c.high_ability2 = ABILITY_NONE;
    c.high_ability3 = ABILITY_NONE;
    let p = Player::new(c, client.conn.handle());
    assert!(server.world.try_add_character(&p));
    let world = server.world.world(0).expect("world");
    world.spawn(&p, &server.view_ctx());
    client.conn.active_char = Some(p.clone());
    p
}

fn spawn_npc(server: &GameServer) -> NpcRef {
    let npc = Entity::new(NPC_OBJ, Npc::new(1));
    {
        let mut d = npc.data();
        d.unit.hp = 1000;
        d.unit.max_hp = 1000;
        d.unit.mp = 1000;
        d.unit.max_mp = 1000;
        d.unit.transform.set_xyz(105.0, 100.0, 100.0);
        d.unit.transform.zone_id = ZONE;
    }
    let world = server.world.world(0).expect("world");
    world.spawn(&npc, &server.view_ctx());
    npc
}

fn effect_row(effect_id: u32, actual_id: u32, start_band: i32, end_band: i32) -> SkillEffect {
    SkillEffect {
        effect_id,
        template: Some((EffectKind::HighAbilityResourceEffect, actual_id)),
        weight: 0,
        start_level: 0,
        end_level: 255,
        chance: 100,
        application_method: 1,
        start_high_ability_resource: start_band,
        end_high_ability_resource: end_band,
        ..SkillEffect::default()
    }
}

fn self_skill(id: u32) -> SkillTemplate {
    SkillTemplate {
        id,
        target_type: 0,
        ..SkillTemplate::default()
    }
}

fn cast_self(server: &GameServer, player: &PlayerRef, skill_id: u32) -> u8 {
    let template = server
        .game_data
        .systems
        .skills
        .skill(skill_id)
        .expect("skill template")
        .clone();
    let skill: SkillRef = SkillRun::new(template, 1);
    let me = WorldObject::from(player);
    let mut target = SkillCastTarget::Unit(player.obj_id);
    use_skill(
        server,
        &skill,
        &me,
        SkillCaster::Unit(player.obj_id),
        &mut target,
        Some(SkillObject::None),
        true,
    )
    .0
}

fn frame_points(body: &[u8]) -> (u32, i32, i32, i32) {
    let mut s = PacketStream::from_bytes(body.to_vec());
    let obj_id = s.read_bc().expect("obj_id");
    let hp = s.read_i32().expect("hp") / 100;
    let mp = s.read_i32().expect("mp") / 100;
    let high = s.read_i32().expect("high_ability_rsc");
    (obj_id, hp, mp, high)
}

#[test]
fn unit_points_packet_writes_fourth_high_ability_resource_field() {
    let packet = SCUnitPointsPacket {
        obj_id: 0x01_02_03,
        hp: 5,
        mp: 7,
        high_ability_rsc: 1234,
    };
    let frame = encode(&packet);
    assert_eq!(&frame[..2], &[0xDD, 5]);
    assert_eq!(
        u16::from_le_bytes([frame[2], frame[3]]),
        sc::SCUnitPointsPacket
    );
    let mut want = PacketStream::new();
    want.write_bc(0x01_02_03)
        .write_i32(500)
        .write_i32(700)
        .write_i32(1234);
    assert_eq!(&frame[4..], want.as_bytes());
}

#[tokio::test]
async fn change_spend_and_clamp_high_ability_resource() {
    let server = server_with(base_data());
    let mut client = new_client(&server, 1, 1001);
    let player = spawn_player(&server, &mut client);
    let me = WorldObject::from(&player);
    assert_eq!(ability_resource::max(&server, &me), 600);
    assert_eq!(ability_resource::current(&me), 0);

    client.drain();
    ability_resource::change(&server, &me, 250);
    assert_eq!(ability_resource::current(&me), 250);
    let frames = client.drain();
    let points = frames
        .iter()
        .find(|(op, _)| *op == sc::SCUnitPointsPacket)
        .expect("SCUnitPointsPacket after resource change");
    assert_eq!(frame_points(&points.1), (PLAYER_OBJ, 1000, 1000, 250));

    ability_resource::change(&server, &me, 1000);
    assert_eq!(ability_resource::current(&me), 600, "clamped to capacity");
    ability_resource::change(&server, &me, -9999);
    assert_eq!(ability_resource::current(&me), 0, "clamped to zero");
    assert_eq!(ability_resource::current(&me), 0);

    let frames = client.drain();
    assert!(
        frames
            .iter()
            .any(|(op, body)| *op == sc::SCUnitPointsPacket && frame_points(body).3 == 600),
        "over-cap change reports the clamped 600"
    );
    assert!(
        frames
            .iter()
            .any(|(op, body)| *op == sc::SCUnitPointsPacket && frame_points(body).3 == 0),
        "negative change reports the clamped 0"
    );

    ability_resource::change(&server, &me, 150);
    assert_eq!(ability_resource::try_spend(&server, &me, 100), Some(50));
    assert_eq!(ability_resource::current(&me), 50);
    assert_eq!(ability_resource::try_spend(&server, &me, 60), None);
    assert_eq!(ability_resource::current(&me), 50);
    assert_eq!(ability_resource::try_spend(&server, &me, 0), None);

    // Non-player units use the base max (400 unless modified).
    let npc = spawn_npc(&server);
    let npc_obj = WorldObject::from(&npc);
    assert_eq!(ability_resource::max(&server, &npc_obj), 400);
    ability_resource::change(&server, &npc_obj, 450);
    assert_eq!(ability_resource::current(&npc_obj), 400);
    assert_eq!(
        ability_resource::try_spend(&server, &npc_obj, 100),
        Some(300)
    );

    // Pure range arithmetic (`resource / 100` whole charges, 0..0 unrestricted).
    assert!(ability_resource::in_range(-100, 0, 0));
    assert!(ability_resource::in_range(0, 0, 0));
    assert!(!ability_resource::in_range(-100, 1, 2));
    assert!(!ability_resource::in_range(99, 1, 2));
    assert!(ability_resource::in_range(100, 1, 2));
    assert!(ability_resource::in_range(199, 1, 2));
    assert!(ability_resource::in_range(200, 1, 2));
    assert!(ability_resource::in_range(299, 1, 2));
    assert!(!ability_resource::in_range(300, 1, 2));

    assert_eq!(ability_resource::buff_tick_cost(1, 1), 100);
    assert_eq!(ability_resource::buff_tick_cost(2, 2), 200);
    assert_eq!(ability_resource::buff_tick_cost(0, 0), 0);
    assert_eq!(ability_resource::buff_tick_cost(1, 2), 0);
    let too_many = i32::MAX / 100 + 1;
    assert_eq!(ability_resource::buff_tick_cost(too_many, too_many), 0);
}

#[tokio::test]
async fn high_ability_skill_checks_effect_dispatch_and_resource_band() {
    let mut data = base_data();
    let skills = &mut data.systems.skills;
    skills.add_effect(
        EffectKind::HighAbilityResourceEffect,
        EffectTemplate::HighAbilityResource(HighAbilityResourceEffect {
            id: EFFECT_ADD_250,
            max_high_ability_resource: 250,
            min_high_ability_resource: 250,
        }),
        0,
    );
    skills.add_effect(
        EffectKind::HighAbilityResourceEffect,
        EffectTemplate::HighAbilityResource(HighAbilityResourceEffect {
            id: EFFECT_ADD_200,
            max_high_ability_resource: 200,
            min_high_ability_resource: 200,
        }),
        0,
    );
    let mut add = self_skill(21001);
    add.effects = vec![effect_row(1, EFFECT_ADD_250, 0, 0)];
    skills.add_skill(add);

    let mut cost = self_skill(21002);
    cost.min_high_ability_resource = 3;
    skills.add_skill(cost);

    let mut high = self_skill(21003);
    high.high_ability_id = 1;
    high.ability_id = 2;
    skills.add_skill(high);

    let mut band = self_skill(21004);
    band.effects = vec![
        effect_row(1, EFFECT_ADD_250, 1, 1),
        effect_row(2, EFFECT_ADD_200, 2, 2),
    ];
    skills.add_skill(band);

    let server = server_with(data);
    let mut client = new_client(&server, 1, 1001);
    let player = spawn_player(&server, &mut client);

    // `HighAbilityResourceEffect` dispatch adds its amount to the target/caster unit.
    assert_eq!(cast_self(&server, &player, 21001), skill_result::SUCCESS);
    assert_eq!(ability_resource::current(&WorldObject::from(&player)), 250);

    // `Skill.Use`: min_high_ability_resource is a required cost in whole charges.
    player.data().unit.high_ability_rsc = 299;
    assert_eq!(
        cast_self(&server, &player, 21002),
        skill_result::LACK_HIGH_ABILITY_RESOURCE
    );
    player.data().unit.high_ability_rsc = 300;
    assert_eq!(cast_self(&server, &player, 21002), skill_result::SUCCESS);

    // `Skill.Use`: a bound high ability kind must match one of the character's active slots.
    player.data().high_ability1 = 2;
    assert_eq!(cast_self(&server, &player, 21003), skill_result::SUCCESS);
    player.data().high_ability1 = 1;
    assert_eq!(
        cast_self(&server, &player, 21003),
        skill_result::INVALID_SKILL
    );
    player.data().high_ability1 = ABILITY;

    // Effect-level high-ability resource bands: only effects in the current charge band run.
    player.data().unit.high_ability_rsc = 150; // 1 charge
    assert_eq!(cast_self(&server, &player, 21004), skill_result::SUCCESS);
    assert_eq!(
        player.data().unit.high_ability_rsc,
        400,
        "only the [1,1] effect (+250) applied from 150"
    );
    player.data().unit.high_ability_rsc = 250; // 2 charges
    assert_eq!(cast_self(&server, &player, 21004), skill_result::SUCCESS);
    assert_eq!(
        player.data().unit.high_ability_rsc,
        450,
        "only the [2,2] effect (+200) applied from 250"
    );
}

#[tokio::test]
async fn plot_conditions_19_and_20_check_resource_and_unit_reqs() {
    let mut data = base_data();
    data.systems.skills.unit_reqs.insert(
        "PlotCondition".into(),
        vec![
            UnitReq {
                id: 0,
                owner_id: 900,
                owner_type: "PlotCondition".into(),
                kind: 1, // Level >= 50
                value1: 50,
                value2: 0,
            },
            UnitReq {
                id: 0,
                owner_id: 900,
                owner_type: "PlotCondition".into(),
                kind: 3, // Race == 1
                value1: 1,
                value2: 0,
            },
        ],
    );
    let server = server_with(data);
    let mut client = new_client(&server, 1, 1001);
    let player = spawn_player(&server, &mut client);
    let npc = spawn_npc(&server);
    let me = WorldObject::from(&player);
    let npc_obj = WorldObject::from(&npc);
    let skill = SkillRun::new(Arc::new(self_skill(1)), 1);
    let state = PlotState::new(
        skill,
        CastCtx {
            caster: me.clone(),
            caster_caster: SkillCaster::Unit(player.obj_id),
            target: Target::Obj(npc_obj.clone()),
            target_caster: SkillCastTarget::Unit(npc.obj_id),
            skill_object: SkillObject::None,
        },
    );
    let cond = |kind, param1, param2, or_unit_reqs, not_condition| PlotCondition {
        id: 900,
        not_condition,
        or_unit_reqs,
        kind,
        param1,
        param2,
        param3: 0,
    };

    // Kind 19: caster high-ability resource charge band.
    player.data().unit.high_ability_rsc = 250;
    assert!(condition_check(
        &server,
        &cond(19, 2, 3, false, false),
        &Target::Obj(me.clone()),
        &Target::Obj(npc_obj.clone()),
        &state
    ));
    assert!(!condition_check(
        &server,
        &cond(19, 3, 4, false, false),
        &Target::Obj(me.clone()),
        &Target::Obj(npc_obj.clone()),
        &state
    ));
    assert!(condition_check(
        &server,
        &cond(19, 3, 4, false, true),
        &Target::Obj(me.clone()),
        &Target::Obj(npc_obj.clone()),
        &state
    ));

    // Kind 20: plot condition unit requirements (AND fails, OR passes; missing rows pass).
    assert!(!condition_check(
        &server,
        &cond(20, 0, 0, false, false),
        &Target::Obj(me.clone()),
        &Target::Obj(npc_obj.clone()),
        &state
    ));
    assert!(condition_check(
        &server,
        &cond(20, 0, 0, true, false),
        &Target::Obj(me.clone()),
        &Target::Obj(npc_obj.clone()),
        &state
    ));
    let missing = PlotCondition {
        id: 901,
        ..cond(20, 0, 0, false, false)
    };
    assert!(condition_check(
        &server,
        &missing,
        &Target::Obj(me.clone()),
        &Target::Obj(npc_obj.clone()),
        &state
    ));
}
