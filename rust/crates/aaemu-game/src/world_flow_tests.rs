//! Phase-2 end-to-end flow without MySQL: two connections select characters (the post-load part
//! of `CSSelectCharacterPacket`), spawn, see each other, move (leaving and re-entering each
//! other's neighbourhood), talk, and one leaves the world. Frames are compared byte for byte
//! where the packet is self-contained, and against the shared builders for `SCUnitStatePacket`.

use std::net::SocketAddr;
use std::time::Duration;

use aaemu_commons::{Marshal, PacketStream};
use sqlx::mysql::MySqlPoolOptions;
use tokio::sync::mpsc;

use crate::config::AppConfig;
use crate::data::world_templates::{WorldTemplate, WorldTemplates};
use crate::data::GameData;
use crate::models::character::{Character, Inventory};
use crate::models::container::slot_type;
use crate::net::connection::{ConnCommand, GameConnection, GameState};
use crate::opcodes::{cs, pp, sc};
use crate::world::session::{self, SelectDbData};
use crate::GameServer;

fn server() -> GameServer {
    let mut config = AppConfig {
        id: 1,
        ..AppConfig::default()
    };
    config.connections.mysql_provider.host = "127.0.0.1".into();
    config.connections.mysql_provider.port = 1; // nothing listens here
                                                // Walks across the map in one packet: the movement guard has its own tests.
    config.world.move_guard_enabled = false;
    config.world.motd = "Welcome!".into();
    config.world.logout_message = "Bye".into();
    let db = MySqlPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy_with(config.connections.mysql_provider.connect_options());
    let mut data = GameData::empty();
    data.worlds = WorldTemplates::from_templates(
        vec![WorldTemplate::synthetic(0, "main_world", 2, 2, 100)],
        Vec::new(),
    )
    .unwrap();
    // Production derives the clock from the wall clock; these packet fixtures pin the former
    // C# noon start (as `test_support` does).
    let server = GameServer::new(config, db, data);
    server.time.set(12.0);
    server
}

struct Client {
    conn: GameConnection,
    out: crate::net::outbox::OutboxReceiver,
    _cmd: mpsc::UnboundedReceiver<ConnCommand>,
}

impl Client {
    fn new(server: &GameServer, id: u32, account: u32) -> Self {
        let (out_tx, out) = crate::net::outbox::outbox();
        let (cmd_tx, cmd) = mpsc::unbounded_channel();
        let peer: SocketAddr = "127.0.0.1:50000".parse().unwrap();
        let (mut conn, handle) = GameConnection::new(id, peer, out_tx, cmd_tx);
        conn.set_account_id(account);
        server.connections.add(handle);
        Self {
            conn,
            out,
            _cmd: cmd,
        }
    }

    /// Drained frames as (opcode, body) with the level tag stripped (level-5 bodies start at 4).
    fn drain(&mut self) -> Vec<(u16, Vec<u8>)> {
        let mut v = Vec::new();
        while let Ok(f) = self.out.try_recv() {
            if f[1] == 1 {
                v.push((u16::from_le_bytes([f[4], f[5]]), f[6..].to_vec()));
            } else {
                let op = u16::from_le_bytes([f[2], f[3]]);
                let op = if f[1] == 5 { op } else { 0x8000 | op };
                v.push((op, f[4..].to_vec()));
            }
        }
        v
    }

    async fn frame(&mut self, server: &GameServer, opcode: u16, body: &[u8]) {
        server
            .handle_plain_35(&mut self.conn, opcode, body)
            .await
            .unwrap();
    }
}

fn ops(frames: &[(u16, Vec<u8>)]) -> Vec<u16> {
    frames.iter().map(|f| f.0).collect()
}

fn character(id: u32, name: &str, x: f32, y: f32) -> Character {
    let mut c = Character::new(id, 1000 + id, Default::default());
    c.unit.name = name.into();
    c.race = 1;
    c.gender = 1;
    c.unit.level = 10;
    c.unit.faction_id = 101;
    c.ability1 = 1;
    c.ability2 = 11;
    c.ability3 = 11;
    c.num_inventory_slots = 50;
    c.num_bank_slots = 50;
    c.inventory = Inventory::standalone(id, 50, 50);
    c.unit.transform.x = x;
    c.unit.transform.y = y;
    c.unit.transform.z = 100.0;
    c.unit.transform.zone_id = 100;
    c
}

fn visual_options() -> Vec<u8> {
    vec![0x1F, 1, 2, 3, 4, 5, 6, 1, 0, 0, 0]
}

/// A `CSMoveUnitPacket` body for a `UnitMoveType` and the move-type bytes the server echoes.
fn unit_move(obj_id: u32, x: f32, y: f32) -> (Vec<u8>, Vec<u8>) {
    let mut mt = PacketStream::new();
    mt.write_u32(1234) // time
        .write_u8(0x02) // flags: moving
        .write_position(x, y, 100.0)
        .write_i16(10)
        .write_i16(-5)
        .write_i16(0)
        .write_i8(1)
        .write_i8(2)
        .write_i8(64)
        .write_i8(0)
        .write_i8(127)
        .write_i8(0)
        .write_u8(1) // stance
        .write_u8(0) // alertness
        .write_u16(0); // actor flags (3.5 ushort)
    let mt = mt.into_bytes();
    let mut body = PacketStream::new();
    body.write_bc(obj_id).write_u8(1).write_raw(&mt);
    (body.into_bytes(), mt)
}

fn removed(ids: &[u32]) -> (u16, Vec<u8>) {
    let mut s = PacketStream::new();
    s.write_u16(ids.len() as u16);
    for &i in ids {
        s.write_bc(i);
    }
    (sc::SCUnitsRemovedPacket, s.into_bytes())
}

fn points(obj_id: u32, hp: i32, mp: i32) -> (u16, Vec<u8>) {
    let mut s = PacketStream::new();
    s.write_bc(obj_id)
        .write_i32(hp * 100)
        .write_i32(mp * 100)
        .write_i32(0);
    (sc::SCUnitPointsPacket, s.into_bytes())
}

fn unit_state_of(server: &GameServer, p: &crate::world::PlayerRef) -> (u16, Vec<u8>) {
    // The buffs were already added by the first write, so a rebuild is identical apart from the
    // elapsed time of the buffs (0 here, their start time is "now").
    let c = p.data().clone();
    let body = crate::world::unit_state::unit_state(&c, chrono::Utc::now().timestamp_millis()).body;
    (sc::SCUnitStatePacket, body)
}

/// Compares two `SCUnitStatePacket` bodies, ignoring the 4-byte `elapsedTime` of each buff.
fn same_unit_state(a: &(u16, Vec<u8>), b: &(u16, Vec<u8>)) -> bool {
    a.0 == b.0 && a.1.len() == b.1.len() && {
        let n = a.1.len();
        // two good buffs at the end: each NetBuff is 47 bytes, elapsed at offset 23
        let tail = 3 + 2 * 47;
        let (ha, hb) = (&a.1[..n - tail], &b.1[..n - tail]);
        let mut ta = a.1[n - tail..].to_vec();
        let mut tb = b.1[n - tail..].to_vec();
        for t in [&mut ta, &mut tb] {
            for k in 0..2 {
                let o = 1 + k * 47 + 23;
                t[o..o + 4].fill(0);
            }
        }
        ha == hb && ta == tb
    }
}

#[tokio::test]
async fn two_players_see_each_other_move_talk_and_leave() {
    let server = server();
    let mut a = Client::new(&server, 1, 1001);
    let mut b = Client::new(&server, 2, 1002);
    a.conn.characters = vec![character(1, "Alpha", 100.0, 100.0)];
    b.conn.characters = vec![character(2, "Beta", 120.0, 110.0)];

    // ---- select (post-load part)
    let c = a.conn.characters[0].clone();
    session::select_loaded(&server, &mut a.conn, c, SelectDbData::default()).unwrap();
    let burst = a.drain();
    // C# 3.5 `CSSelectCharacterPacket.Read` order: state, inventory (init + bag/bank chunks),
    // game points, action slots, quests, completed, actability, mail count, add-house,
    // arena visits, factions, relations, expedition policies and the world UI options.
    let mut want = vec![sc::SCCharacterStatePacket, sc::SCCharacterInvenInitPacket];
    want.extend([sc::SCCharacterInvenContentsPacket; 2]); // bag + bank, 5 chunks each
    want.extend([
        sc::SCCharacterGamePointsPacket,
        sc::SCActionSlotsPacket,
        sc::SCQuestsPacket,
        sc::SCCompletedQuestsPacket,
        sc::SCActabilityPacket,
        sc::SCCountTotalMailPacket,
        sc::SCAddHousePacket,
        sc::SCInstanceVisitCountsPacket,
        sc::SCFactionListPacket,         // empty faction list
        sc::SCFactionRelationListPacket, // empty relation list
        sc::SCExpeditionRolePolicyListPacket,
        sc::SCResponseUIDataPacket,
        sc::SCResponseUIDataPacket,
        sc::SCResponseUIDataPacket,
    ]);
    assert_eq!(ops(&burst), want);
    let pa = a.conn.active_char.clone().unwrap();
    assert_eq!(pa.obj_id, 0x100);
    // SCCharacterState starts with instance id, guid and rwd, then Character.Write.
    let state = &burst[0].1;
    assert_eq!(state[..6], [0, 0, 0, 0, 16, 0]);
    let mut char_bytes = PacketStream::new();
    pa.data().write(&mut char_bytes);
    assert_eq!(state[26..26 + char_bytes.len()], *char_bytes.as_bytes());
    // Bag then bank: one packet each, `numChunks = 5` with 50 empty slots.
    let (op, body) = &burst[2];
    assert_eq!(*op, sc::SCCharacterInvenContentsPacket);
    let mut want_body = vec![slot_type::INVENTORY, 5, 0];
    want_body.extend([0u8; 50 * 4]);
    assert_eq!(*body, want_body);
    assert_eq!(burst[3].1[..3], [slot_type::BANK, 5, 0]);
    // SCQuests / SCCompletedQuests with no entries; the UI options are empty strings.
    assert_eq!(burst[6].1, vec![0, 0, 0, 0]);
    assert_eq!(burst[7].1, vec![0, 0, 0, 0]);
    assert_eq!(burst[8].1, vec![1, 0]); // SCActability(last, 0 entries)
    assert_eq!(burst[9].1, vec![0; 32]); // 8 x i32 (3.5 CountUnreadMail)
    assert_eq!(burst[10].1, vec![0]); // SCAddHousePacket(empty)
    assert_eq!(burst[11].1, vec![0, 0, 0, 0]); // SCInstanceVisitCountsPacket(empty)
    assert_eq!(burst[12].1, vec![0]); // empty faction list
    assert_eq!(burst[13].1, vec![0, 0, 0, 0]); // 3.5 relation list: 3 flags + count
    assert_eq!(burst[14].1, vec![0]); // empty expedition policy list
                                      // 3.5 world-entry UI options: UiBound, ChatTab, UiState (3, 4, 5).
    for (i, key) in [3u16, 4, 5].into_iter().enumerate() {
        assert_eq!(
            burst[15 + i].1,
            vec![1, 0, 0, 0, key as u8, (key >> 8) as u8, 0, 0, 1, 0, 0, 0]
        );
    }
    assert!(!pa
        .data()
        .unit
        .buffs
        .check_buff(crate::models::buff::BUFF_LOGGED_ON)); // no template
                                                           // Live pools after the empty-data stat refresh: a 0-HP character trips the 3.5
                                                           // crowd-control movement gate.
    {
        let mut c = pa.data();
        c.unit.hp = 1000;
        c.unit.max_hp = 1000;
        c.unit.mp = 1000;
        c.unit.max_mp = 1000;
    }

    let c = b.conn.characters[0].clone();
    session::select_loaded(&server, &mut b.conn, c, SelectDbData::default()).unwrap();
    b.drain();
    let pb = b.conn.active_char.clone().unwrap();
    assert_eq!(pb.obj_id, 0x101);
    {
        let mut c = pb.data();
        c.unit.hp = 1000;
        c.unit.max_hp = 1000;
        c.unit.mp = 1000;
        c.unit.max_mp = 1000;
    }

    // ---- spawn: SCUnitState(self), heir skill list, ability sets, SCDetailedTimeOfDay (3.5)
    a.frame(&server, cs::CSSpawnCharacterPacket, &visual_options())
        .await;
    let f = a.drain();
    assert_eq!(
        ops(&f),
        vec![
            sc::SCUnitStatePacket,
            sc::SCHeirSkillListPacket,
            sc::SCAbilitySetAllInfoPacket,
            sc::SCDetailedTimeOfDayPacket,
        ]
    );
    assert_eq!(a.conn.state, GameState::World);
    assert!(same_unit_state(&f[0], &unit_state_of(&server, &pa)));
    // NetUnit header: bc objId, name, BaseUnitType.Character, character id.
    assert_eq!(f[0].1[..3], [0, 1, 0]);
    assert_eq!(f[0].1[3..10], [5, 0, b'A', b'l', b'p', b'h', b'a']);
    assert_eq!(f[0].1[10], 0);
    assert_eq!(f[0].1[11..15], 1u32.to_le_bytes());
    let mut tod = PacketStream::new();
    tod.write_f32(12.0)
        .write_f32(0.001_666_6)
        .write_f32(0.0)
        .write_f32(24.0);
    assert_eq!(f[3].1, tod.into_bytes());

    b.frame(&server, cs::CSSpawnCharacterPacket, &visual_options())
        .await;
    b.drain();

    // ---- NotifyInGame: A alone in the world, joins its chat channels.
    a.frame(&server, cs::CSNotifyInGamePacket, &[]).await;
    let joined = |t: i16, sub: i16, f: u32| {
        let mut s = PacketStream::new();
        s.write_i16(t).write_i16(sub).write_u32(f).write_str("");
        (sc::SCJoinedChatChannelPacket, s.into_bytes())
    };
    let mut bless = PacketStream::new();
    bless.write_bc(pa.obj_id).write_bool(true);
    for _ in 0..5 {
        bless.write_i32(0); // applied BlessUthstin stats
    }
    bless
        .write_i32(0) // specialApplyCount
        .write_i32(0) // normalApplyCount
        .write_bool(true); // login
    assert_eq!(
        a.drain(),
        vec![
            joined(1, 0, 0),   // zone (group 0)
            joined(6, 0, 148), // nation (Nuian)
            joined(11, 0, 0),  // 3.5 extra notify-in-game channel
            joined(0, 0, 0),   // faction 101 has no mother id here -> NullChannel
            (sc::SCBlessUthstinApplyStatsPacket, bless.into_bytes()),
        ]
    );
    a.frame(&server, cs::CSNotifyInGameCompletedPacket, &[])
        .await;
    assert_eq!(
        a.drain(),
        vec![
            (sc::SCSnowingEverywherePacket, vec![0]),
            (sc::SCQuestNotifierInitPacket, vec![1]),
            (sc::SCDelayedTaskOnInGameNotifyPacket, vec![]),
        ]
    );

    // ---- B enters next to A: each learns about the other.
    b.frame(&server, cs::CSNotifyInGamePacket, &[]).await;
    let fb = b.drain();
    assert_eq!(fb.len(), 2 + 4 + 1); // visibility + 4 joined channels + BlessUthstin
    assert!(same_unit_state(&fb[0], &unit_state_of(&server, &pa)));
    assert_eq!(fb[1], points(pa.obj_id, 1000, 1000));
    let fa = a.drain();
    assert_eq!(fa.len(), 2);
    assert!(same_unit_state(&fa[0], &unit_state_of(&server, &pb)));
    assert_eq!(fa[1], points(pb.obj_id, 1000, 1000));
    let world = server.world.world(0).unwrap();
    assert_eq!(world.region_object_ids((1, 1)), vec![0x100, 0x101]);

    // ---- A moves inside the neighbourhood: B gets SCOneUnitMovement; A does not get its own
    // movement echoed back (`c702580d`), and first move delivers MOTD.
    let (body, mt) = unit_move(pa.obj_id, 110.0, 105.0);
    a.frame(&server, cs::CSMoveUnitPacket, &body).await;
    let mut one = PacketStream::new();
    one.write_bc(pa.obj_id).write_u8(1).write_raw(&mt);
    let one = (sc::SCOneUnitMovementPacket, one.into_bytes());
    assert_eq!(b.drain(), vec![one.clone()]);
    let fa = a.drain();
    assert_eq!(fa.len(), 1);
    assert_eq!(fa[0].0, sc::SCChatMessagePacket); // MOTD
    assert!((pa.data().unit.transform.x - 110.0).abs() < 0.01);
    assert_eq!(
        pa.data().unit.transform.rot_z,
        crate::models::movement::convert_direction_to_radian(64) as f32
    );

    // ---- A runs far away: both forget each other.
    let (body, mt) = unit_move(pa.obj_id, 1000.0, 1000.0);
    a.frame(&server, cs::CSMoveUnitPacket, &body).await;
    let mut one = PacketStream::new();
    one.write_bc(pa.obj_id).write_u8(1).write_raw(&mt);
    let one = (sc::SCOneUnitMovementPacket, one.into_bytes());
    assert_eq!(b.drain(), vec![one, removed(&[pa.obj_id])]);
    assert_eq!(a.drain(), vec![removed(&[pb.obj_id])]);
    assert_eq!(world.region_object_ids((15, 15)), vec![0x100]);
    assert_eq!(world.region_object_ids((1, 1)), vec![0x101]);

    // ... and back: they see each other again.
    let (body, _) = unit_move(pa.obj_id, 100.0, 100.0);
    a.frame(&server, cs::CSMoveUnitPacket, &body).await;
    let fa = a.drain();
    assert_eq!(fa.len(), 2);
    assert!(same_unit_state(&fa[0], &unit_state_of(&server, &pb)));
    assert_eq!(fa[1], points(pb.obj_id, 1000, 1000));
    let fb = b.drain();
    assert_eq!(fb.len(), 2); // the movement itself was broadcast from the far region
    assert!(same_unit_state(&fb[0], &unit_state_of(&server, &pa)));
    assert_eq!(fb[1], points(pa.obj_id, 1000, 1000));

    // ---- B says something: A (neighbour) and B (self) get it.
    let mut chat = PacketStream::new();
    chat.write_i16(0)
        .write_i16(0)
        .write_i32(0)
        .write_str("")
        .write_str("hello")
        .write_u8(0)
        .write_i32(1);
    b.frame(&server, cs::CSSendChatMessagePacket, chat.as_bytes())
        .await;
    let mut want = PacketStream::new();
    want.write_i16(0)
        .write_i16(0)
        // 3.5 capture: chat factionId carries the sender faction (subType is 0).
        .write_u32(101)
        .write_bc(pb.obj_id)
        .write_u32(2)
        .write_u8(0)
        .write_u8(1)
        .write_u32(101)
        .write_str("Beta")
        .write_str("hello")
        // 3.5: four linkType slots, then ability and one option byte.
        .write_raw(&[0u8; 4])
        .write_i32(1)
        .write_u8(0);
    let msg = (sc::SCChatMessagePacket, want.into_bytes());
    assert_eq!(a.drain(), vec![msg.clone()]);
    assert_eq!(b.drain(), vec![msg]);

    // ---- A goes back to character select: logout timer, then LeaveWorldTask.
    a.frame(&server, cs::CSLeaveWorldPacket, &[1]).await;
    assert_eq!(
        a.drain(),
        vec![(sc::SCPrepareLeaveWorldPacket, vec![0x10, 0x27, 0, 0, 1, 0])]
    );
    assert!(a.conn.leave_task.is_some());
    a.conn.leave_task.take().unwrap().abort();
    let active = a.conn.active_char.clone();
    session::leave_world_task(&server, Some(&mut a.conn), 1, active).await;
    let left = |t: i16, sub: i16, f: u32| {
        let mut s = PacketStream::new();
        s.write_i16(t).write_i16(sub).write_u32(f);
        (sc::SCLeavedChatChannelPacket, s.into_bytes())
    };
    let mut cs_state = PacketStream::new();
    cs_state.write_i32(0);
    assert_eq!(
        a.drain(),
        vec![
            left(6, 0, 148), // nation
            left(1, 0, 0),   // zone
            // RemoveVisibleObject: own region twice (C# quirk), then the other neighbours.
            removed(&[pb.obj_id]),
            removed(&[pb.obj_id]),
            (sc::SCLeaveWorldGrantedPacket, vec![1]),
            (0x8000 | pp::ChangeStatePacket, cs_state.into_bytes()),
        ]
    );
    assert_eq!(
        b.drain(),
        vec![removed(&[pa.obj_id]), removed(&[pa.obj_id])]
    );
    assert_eq!(a.conn.state, GameState::Lobby);
    assert!(server.world.character_by_obj_id(pa.obj_id).is_none());
    assert_eq!(world.region_object_ids((1, 1)), vec![0x101]);
    // The obj id is kept for the next session of the same character.
    assert_eq!(server.world.used_obj_id(1), Some(0x100));

    // B now moves alone: nobody else is told, and B's first move only delivers MOTD (no
    // self-echoed `SCOneUnitMovementPacket` per `c702580d`).
    let (body, _) = unit_move(pb.obj_id, 121.0, 111.0);
    b.frame(&server, cs::CSMoveUnitPacket, &body).await;
    assert_eq!(ops(&b.drain()), vec![sc::SCChatMessagePacket]);
    assert!(a.drain().is_empty());
}

/// A failed slot check must leave the lobby, name and asset IDs available for retry.
#[tokio::test]
async fn create_character_slot_check_failure_leaves_lobby_reusable() {
    use crate::data::character_templates::{AbilityItems, AbilitySupplyItem, CharacterTemplate};
    use crate::data::items::{EquipTemplate, GradeTemplate, ItemTemplate, TemplateKind};
    use crate::data::skills::{DefaultSkill, SkillTemplate};
    use crate::managers::character::CreateCharacterRequest;

    let mut s = server();
    let data = std::sync::Arc::get_mut(&mut s.game_data).unwrap();
    data.characters.templates.insert(
        16 + 1,
        CharacterTemplate {
            race: 1,
            gender: 1,
            creatable: true,
            faction_id: 101,
            num_inventory_slot: 50,
            num_bank_slot: 50,
            items: [7001, 0, 0, 0, 0, 0, 0],
            ..CharacterTemplate::default()
        },
    );
    let mut kit = AbilityItems {
        ability: 1,
        ..AbilityItems::default()
    };
    kit.items.shirt = (6001, 0);
    kit.supplies.push(AbilitySupplyItem {
        id: 8001,
        amount: 25,
        grade: 0,
    });
    data.characters.starting_abilities.insert(1);
    data.characters.ability_items.insert(1, kit);
    data.characters
        .ability_items
        .insert(0, AbilityItems::default());
    data.items.config.durability_const = 1.0;
    data.items.grades.insert(
        0,
        GradeTemplate {
            grade: 0,
            grade_order: 0,
            durability: 1.0,
        },
    );
    data.items.templates.insert(
        6001,
        ItemTemplate {
            kind: TemplateKind::Armor(EquipTemplate {
                slot_type_id: 3, // Chest
                coverage: 10,
                durability_ratio: 1.0,
                durability_multiplier: 100,
                ..EquipTemplate::default()
            }),
            ..ItemTemplate::plain(6001, 1)
        },
    );
    data.items.templates.insert(
        7001,
        ItemTemplate {
            kind: TemplateKind::BodyPart {
                slot_type_id: 23, // Face
                model_id: 1,
            },
            ..ItemTemplate::plain(7001, 1)
        },
    );
    data.items
        .templates
        .insert(8001, ItemTemplate::plain(8001, 10));
    data.skills.add_skill(SkillTemplate {
        id: 100,
        ability_id: 0,
        ..SkillTemplate::default()
    });
    data.skills.add_skill(SkillTemplate {
        id: 200,
        ability_id: 1,
        ability_level: 1,
        auto_learn: true,
        need_learn: true,
        show: true,
        ..SkillTemplate::default()
    });
    data.skills.default_skills.push(DefaultSkill {
        skill_id: 100,
        slot: 1,
        add_to_slot: true,
        skill_active_type_id: 1,
        ..Default::default()
    });
    data.skills.finish();

    let mut a = Client::new(&s, 1, 1001);
    let req = CreateCharacterRequest {
        name: "  nEWbie ".into(),
        race: 1,
        gender: 1,
        body_items: [0; 7],
        model_params: Default::default(),
        ability1: 1,
        ability2: crate::models::char_data::ability::NONE,
        ability3: crate::models::char_data::ability::NONE,
        level: 1,
    };
    let body = |req: &CreateCharacterRequest| {
        let mut body = PacketStream::new();
        body.write_str(&req.name)
            .write_u8(req.race)
            .write_u8(req.gender);
        for item in req.body_items {
            body.write_u32(item);
        }
        req.model_params.write(&mut body);
        body.write_u8(req.ability1)
            .write_u8(req.ability2)
            .write_u8(req.ability3)
            .write_u8(req.level);
        body.into_bytes()
    };
    let assert_released = || {
        assert!(s.names.no_names_registered());
        assert!(!s.names.name_exists("Newbie"));
        assert_eq!(s.names.get_character_id("Newbie"), 0);
        assert_eq!(s.names.get_character_name(1), None);
        assert_eq!(s.names.get_character_account(1), 0);
        // Never look up a missing container with find-or-create: that would register a new
        // empty container and hide a leak. Inspect the global cache and save snapshot instead.
        assert!(s.items.all_containers().is_empty());
        let pending = s.items.prepare_save();
        assert_eq!(pending.container_count(), 0);
        assert!(pending.item_ids().is_empty());
        assert!(pending.removed_ids().is_empty());
        let first_item = crate::managers::id::ITEM_ID.first_id;
        for id in first_item..first_item + 5 {
            assert!(s.items.item_by_id(u64::from(id)).is_none());
        }
        s.ids.item.expire_item_quarantine();
        for (ids, expected) in [
            (&s.ids.character, crate::managers::id::CHARACTER_ID.first_id),
            (&s.ids.item, first_item),
            (&s.ids.container, crate::managers::id::CONTAINER_ID.first_id),
        ] {
            let id = ids.get_next_id().unwrap();
            assert_eq!(id, expected);
            ids.release_id(id);
        }
    };
    a.frame(&s, cs::CSCreateCharacterPacket, &body(&req)).await;
    assert_eq!(
        a.drain(),
        vec![(sc::SCCharacterCreationFailedPacket, vec![2])]
    );
    assert_released();
    assert!(a.conn.characters.is_empty());
    assert_eq!(a.conn.account_id(), 1001); // the lobby session stays available for retry
    assert!(a.conn.active_char.is_none());
    assert!(!a.conn.is_closing());

    // Invalid names are refused before anything is created.
    let bad = CreateCharacterRequest {
        name: "bad name".into(),
        ..req.clone()
    };
    a.frame(&s, cs::CSCreateCharacterPacket, &body(&bad)).await;
    assert_eq!(
        a.drain(),
        vec![(sc::SCCharacterCreationFailedPacket, vec![5])]
    );
    assert_released();

    // Both previous attempts used a burst slot. Wait for one slot before the retry.
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    a.frame(&s, cs::CSCreateCharacterPacket, &body(&req)).await;
    assert_eq!(
        a.drain(),
        vec![(sc::SCCharacterCreationFailedPacket, vec![2])]
    );
    assert_released();
    assert!(a.conn.characters.is_empty());
    assert_eq!(a.conn.account_id(), 1001);
    assert!(!a.conn.is_closing());
}

#[tokio::test]
async fn delete_and_restore_responses() {
    let s = server();
    let mut a = Client::new(&s, 1, 1001);
    // Unknown character: status 4 / 0, no DB access.
    crate::managers::character::set_restore_character(&s, &mut a.conn, 77)
        .await
        .unwrap();
    assert_eq!(
        a.drain(),
        vec![(
            sc::SCCancelCharacterDeleteResponsePacket,
            vec![77, 0, 0, 0, 4]
        )]
    );
    // Known character: the response is sent before the UPDATE (which fails here).
    a.conn.characters = vec![character(5, "Five", 0.0, 0.0)];
    assert!(
        crate::managers::character::set_restore_character(&s, &mut a.conn, 5)
            .await
            .is_err()
    );
    assert_eq!(
        a.drain(),
        vec![(
            sc::SCCancelCharacterDeleteResponsePacket,
            vec![5, 0, 0, 0, 3]
        )]
    );
}

#[tokio::test]
async fn time_of_day_subscription() {
    let s = server();
    let a = Client::new(&s, 1, 1001);
    let mut a = a;
    let id = s.time.subscribe(&a.conn.handle());
    assert_eq!(a.drain()[0].0, sc::SCDetailedTimeOfDayPacket);
    s.time.tick();
    let f = a.drain();
    assert_eq!(f[0].0, sc::SCDetailedTimeOfDayPacket);
    let t = f32::from_le_bytes(f[0].1[..4].try_into().unwrap());
    // The tick pushes the wall-clock-derived game time (the test server pinned to 12:00);
    // the clock no longer advances by a fixed step per tick.
    assert_eq!(t, s.time.get_time());
    s.time.unsubscribe(id);
    s.time.tick();
    assert!(a.drain().is_empty());
}

/// A replayed `CSSpawnCharacter` / `CSNotifyInGame` is ignored: it would subscribe to the time
/// manager again and re-run the join hooks. A new character select re-arms both.
#[tokio::test]
async fn spawn_and_notify_in_game_replays_are_ignored() {
    use crate::test_support::{spawn_player, test_character, test_server, TestClient};
    let server = std::sync::Arc::new(test_server());
    server.set_self();
    let mut a = TestClient::new(&server, 1, 7);
    let p = spawn_player(
        &server,
        &a,
        test_character(1, "Replayer", 1000.0, 1000.0),
        0x100,
    );
    a.conn.active_char = Some(p.clone());

    let subscribers = || p.subscribers().len();
    let before = subscribers();
    session::spawn_character(&server, &mut a.conn, Default::default());
    assert_eq!(subscribers(), before + 1);
    a.drain();
    session::spawn_character(&server, &mut a.conn, Default::default());
    assert_eq!(subscribers(), before + 1);
    assert!(a.drain().is_empty());

    session::notify_in_game(&server, &mut a.conn);
    assert!(a.conn.in_game_notified);
    a.drain();
    session::notify_in_game(&server, &mut a.conn);
    assert!(a.drain().is_empty());
}

/// Quitting the game frees the account at once and closes the connection, so an immediate relog
/// is not refused with "already connected" (enter world denied, reason 1). A stale connection
/// that closes later must not unregister the new login of the same account.
#[tokio::test]
async fn quit_game_frees_the_account_for_an_immediate_relog() {
    use crate::test_support::{spawn_player, test_character, test_server, TestClient};
    let server = std::sync::Arc::new(test_server());
    server.set_self();
    let mut a = TestClient::new(&server, 1, 7);
    let p = spawn_player(
        &server,
        &a,
        test_character(1, "Quitter", 1000.0, 1000.0),
        0x100,
    );
    a.conn.active_char = Some(p.clone());
    assert!(server.accounts.try_add(7, a.conn.id));
    assert!(server.accounts.contains(7));

    session::leave_world_task(&server, Some(&mut a.conn), 0, Some(p)).await;
    assert!(a.conn.is_closing());
    assert!(!server.accounts.contains(7));

    // The player logs in again on a new connection; the old socket closes afterwards.
    assert!(server.accounts.try_add(7, 99));
    crate::net::listener::on_disconnect(&server, &mut a.conn).await;
    assert!(server.accounts.contains(7));
}

/// The socket closing after a quit must not run the departure (and its save) a second time: the
/// character was saved and removed already and may meanwhile be online on a newer connection.
#[tokio::test]
async fn disconnect_after_quit_does_not_save_the_character_again() {
    use crate::test_support::{spawn_player, test_character, test_server, TestClient};
    let server = std::sync::Arc::new(test_server());
    server.set_self();
    let mut a = TestClient::new(&server, 1, 7);
    let p = spawn_player(
        &server,
        &a,
        test_character(1, "Quitter", 1000.0, 1000.0),
        0x100,
    );
    a.conn.active_char = Some(p.clone());
    session::leave_world_task(&server, Some(&mut a.conn), 0, Some(p)).await;
    // The first departure was acknowledged.
    server.save.forget_departing(1);
    assert!(server.save.pending_departure(1).is_none());

    session::on_disconnect(&server, &mut a.conn).await;
    assert!(
        server.save.pending_departure(1).is_none(),
        "the stale connection saved the departed character again"
    );
}

/// Relog (`LeaveWorldTask(CharacterSelect)`): the old stream is told `TCJoinResponsePacket(1)`
/// and aborted before `SCLeaveWorldGranted` + `ChangeState(0)`; the ticket stays valid for the
/// lobby's new stream on the same game connection, and a late old-stream disconnect does not
/// unbind it (AAC3500 `CharacterSelect_ClosesStreamBeforeLobbyAndAcceptsAnotherJoin`).
#[tokio::test(start_paused = true)]
async fn character_select_closes_the_stream_before_the_lobby_and_accepts_the_new_stream() {
    use crate::managers::stream::JoinResult;
    use crate::stream::connection::{StreamCommand, StreamConnection};
    use crate::stream::opcodes::tc;

    let server = server();
    let mut a = Client::new(&server, 5, 1000);
    let ticket = server.streams.add_token(1000, 5).expect("ticket");
    let stream_ip: SocketAddr = "127.0.0.1:50001".parse().unwrap();
    let (old_out, _old_out_rx) = mpsc::unbounded_channel();
    let (old_cmd, mut old_cmd_rx) = mpsc::unbounded_channel();
    let (_old_conn, old_handle) = StreamConnection::new(7, stream_ip, old_out, old_cmd);
    assert_eq!(
        server.streams.login(1000, ticket, old_handle),
        JoinResult::Accepted {
            game_connection_id: 5
        }
    );

    session::leave_world_task(&server, Some(&mut a.conn), 1, None).await;

    match old_cmd_rx.try_recv().expect("stream close command") {
        StreamCommand::SendAndAbort(packet) => {
            assert_eq!(packet.opcode(), tc::TC_JOIN_RESPONSE);
            assert_eq!(packet.name(), "TCJoinResponsePacket");
        }
        other => panic!("unexpected stream command: {other:?}"),
    }
    assert_eq!(
        ops(&a.drain()),
        vec![
            sc::SCLeaveWorldGrantedPacket,
            0x8000 | pp::ChangeStatePacket
        ]
    );
    assert_eq!(a.conn.state, GameState::Lobby);

    // The client opens the lobby stream and joins with the same cookie.
    let (new_out, _new_out_rx) = mpsc::unbounded_channel();
    let (new_cmd, _new_cmd_rx) = mpsc::unbounded_channel();
    let (new_conn, new_handle) = StreamConnection::new(8, stream_ip, new_out, new_cmd);
    assert_eq!(
        server.streams.login(1000, ticket, new_handle),
        JoinResult::Accepted {
            game_connection_id: 5
        }
    );
    // A delayed disconnect cleanup of the old stream must leave the new stream bound.
    server.streams.stream_disconnected(ticket, 7);
    assert!(!new_conn.is_closing());
    server.streams.remove_token(5);
    assert!(new_conn.is_closing());
}
