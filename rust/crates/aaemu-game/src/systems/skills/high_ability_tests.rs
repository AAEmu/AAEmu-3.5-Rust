//! 3.5 high-ability selection: `CSSelectHighAbilityPacket`, `TrySelectHighAbility`,
//! `SCHighAbilityActivedPacket`, the source check and the `HighAbility` unit requirements.

use aaemu_commons::PacketStream;

use super::ability_resource::{try_select_high_ability, valid_high_ability_source};
use super::data::UnitReq;
use super::handlers::CSSelectHighAbilityPacket;
use super::packets::{body_of, SCHighAbilityActivedPacket};
use crate::data::skills::HighAbilityData;
use crate::data::GameData;
use crate::models::char_data::ability;
use crate::models::npc::Npc;
use crate::net::registry::ClientPacket;
use crate::opcodes::{cs, sc};
use crate::server::GameServer;
use crate::systems::npcs::npc::data::NpcTemplate;
use crate::test_support::{spawn_player, test_character, test_server_with, TestClient};
use crate::world::{Entity, PlayerRef};

const CHANGER_TEMPLATE: u32 = 700;
const PLAIN_TEMPLATE: u32 = 701;
const NPC_OBJ_ID: u32 = 0x200;

fn data() -> GameData {
    let mut data = GameData::empty();
    for (ability, id, capacity, or_unit_reqs) in [
        (4u8, 1000u32, 300, false),
        (5, 1001, 200, false),
        (6, 1002, 100, true),
        (7, 1003, 100, false),
    ] {
        data.skills.high_ability_capacities.insert(
            (ability, 1),
            HighAbilityData {
                id,
                capacity,
                or_unit_reqs,
            },
        );
    }
    let req = |owner_id: u32, level: u32| UnitReq {
        id: 0,
        owner_id,
        owner_type: "HighAbility".into(),
        kind: 1, // Level
        value1: level,
        value2: 0,
    };
    data.systems
        .skills
        .unit_reqs
        .insert("HighAbility".into(), vec![req(1002, 5), req(1003, 99)]);
    data.formulas
        .insert_formula(41, "pc_level * config_swap_ability_cost");
    data.systems.npcs.npc.templates.insert(
        CHANGER_TEMPLATE,
        NpcTemplate {
            id: CHANGER_TEMPLATE,
            ability_changer: true,
            ..Default::default()
        },
    );
    data.systems.npcs.npc.templates.insert(
        PLAIN_TEMPLATE,
        NpcTemplate {
            id: PLAIN_TEMPLATE,
            ..Default::default()
        },
    );
    data
}

struct Fixture {
    server: GameServer,
    owner_client: TestClient,
    witness_client: TestClient,
    owner: PlayerRef,
}

fn fixture() -> Fixture {
    let server = test_server_with(data());
    let mut owner_client = TestClient::new(&server, 1, 1001);
    let mut c = test_character(1, "Owner", 100.0, 100.0);
    c.ability1 = 1;
    c.ability2 = 2;
    c.ability3 = 3;
    c.high_ability1 = ability::NONE;
    c.high_ability2 = ability::NONE;
    c.high_ability3 = ability::NONE;
    c.unit.level = 10;
    c.unit.high_ability_rsc = 400;
    c.money = 100_000;
    let owner = spawn_player(&server, &owner_client, c, 0x100);
    let mut witness_client = TestClient::new(&server, 2, 1002);
    spawn_player(
        &server,
        &witness_client,
        test_character(2, "Witness", 101.0, 100.0),
        0x101,
    );
    owner_client.drain_untagged();
    witness_client.drain_untagged();
    Fixture {
        server,
        owner_client,
        witness_client,
        owner,
    }
}

fn frames_with(client: &mut TestClient, opcode: u16) -> Vec<Vec<u8>> {
    client
        .drain_untagged()
        .into_iter()
        .filter(|(op, _)| *op == opcode)
        .map(|(_, body)| body)
        .collect()
}

#[tokio::test]
async fn selecting_high_ability_uses_a_free_slot_clamps_resource_and_broadcasts() {
    let mut f = fixture();
    assert!(try_select_high_ability(&f.server, &f.owner, 0, 0, 1, 4));
    {
        let c = f.owner.data();
        assert_eq!(
            (c.high_ability1, c.high_ability2, c.high_ability3),
            (4, ability::NONE, ability::NONE)
        );
        // The new maximum is 300 (capacity of ability 4, kind 1): 400 clamps to 300.
        assert_eq!(c.unit.high_ability_rsc, 300);
        assert_eq!(c.money, 100_000);
    }
    let packet_bytes = body_of(&SCHighAbilityActivedPacket {
        obj_id: 0x100,
        old_kind: 0,
        old_ability: 0,
        new_kind: 1,
        new_ability: 4,
        is_swap_ability_set: false,
    });
    assert_eq!(packet_bytes, vec![0x00, 0x01, 0x00, 0, 0, 1, 4, 0]);
    let owner_frames = f.owner_client.drain_untagged();
    let witness_frames = f.witness_client.drain_untagged();
    for frames in [&owner_frames, &witness_frames] {
        let got: Vec<Vec<u8>> = frames
            .iter()
            .filter(|(op, _)| *op == sc::SCHighAbilityActivedPacket)
            .map(|(_, body)| body.clone())
            .collect();
        assert_eq!(got, vec![packet_bytes.clone()]);
    }
    // The clamp goes out as SCUnitPointsPacket (hp, mp, high_ability_rsc).
    let points: Vec<Vec<u8>> = owner_frames
        .iter()
        .filter(|(op, _)| *op == sc::SCUnitPointsPacket)
        .map(|(_, body)| body.clone())
        .collect();
    assert_eq!(points.len(), 1);
    let mut s = PacketStream::from_bytes(points[0].clone());
    let _obj = s.read_bc().unwrap();
    let _hp = s.read_i32().unwrap();
    let _mp = s.read_i32().unwrap();
    assert_eq!(s.read_i32().unwrap(), 300);

    // `oldKind == 0` is refused while any high-ability slot is filled (C# loop rule).
    assert!(!try_select_high_ability(&f.server, &f.owner, 0, 0, 1, 5));
    assert_eq!(f.owner.data().high_ability1, 4);
    // `oldKind`/`newKind` outside 0..=1 or both 0 are refused.
    assert!(!try_select_high_ability(&f.server, &f.owner, 2, 4, 1, 5));
    assert!(!try_select_high_ability(&f.server, &f.owner, 0, 0, 0, 0));
    assert!(!try_select_high_ability(&f.server, &f.owner, 1, 5, 0, 0));
}

#[tokio::test]
async fn swapping_high_ability_charges_the_formula_and_checks_requirements() {
    let mut f = fixture();
    assert!(try_select_high_ability(&f.server, &f.owner, 0, 0, 1, 4));
    f.owner.data().money = 50_000;
    f.owner_client.drain_untagged();
    f.witness_client.drain_untagged();

    // 1 -> 1 swap: cost = pc_level(10) * config_swap_ability_cost(600) = 6000.
    assert!(try_select_high_ability(&f.server, &f.owner, 1, 4, 1, 5));
    assert_eq!(f.owner.data().high_ability1, 5);
    assert_eq!(f.owner.data().money, 44_000);
    assert_eq!(
        frames_with(&mut f.owner_client, sc::SCHighAbilityActivedPacket),
        vec![vec![0x00, 0x01, 0x00, 1, 4, 1, 5, 0]]
    );

    // Not enough money: nothing changes.
    f.owner.data().money = 100;
    assert!(!try_select_high_ability(&f.server, &f.owner, 1, 5, 1, 4));
    assert_eq!(f.owner.data().high_ability1, 5);
    assert_eq!(f.owner.data().money, 100);

    // Ability 6 needs `HighAbility` 1002 level >= 5 (the character is level 10): allowed.
    f.owner.data().money = 100_000;
    assert!(try_select_high_ability(&f.server, &f.owner, 1, 5, 1, 6));
    assert_eq!(f.owner.data().high_ability1, 6);
    assert_eq!(f.owner.data().money, 94_000);
    // Ability 7 needs level >= 99: refused without charging.
    assert!(!try_select_high_ability(&f.server, &f.owner, 1, 6, 1, 7));
    assert_eq!(f.owner.data().high_ability1, 6);
    assert_eq!(f.owner.data().money, 94_000);

    // Old ability not active, same ability, unknown high ability and missing data: refused.
    assert!(!try_select_high_ability(&f.server, &f.owner, 1, 4, 1, 5));
    assert!(!try_select_high_ability(&f.server, &f.owner, 1, 6, 1, 6));
    assert!(!try_select_high_ability(&f.server, &f.owner, 1, 6, 1, 8));
    f.owner.data().money = 100_000;

    // Removing a high ability (newKind 0) is free.
    assert!(try_select_high_ability(&f.server, &f.owner, 1, 6, 0, 0));
    assert_eq!(f.owner.data().high_ability1, ability::NONE);
    assert_eq!(f.owner.data().money, 100_000);
}

#[tokio::test]
async fn new_high_ability_requires_three_distinct_class_abilities() {
    let f = fixture();
    // The fixture's triad 1/2/3 is valid; setting a new high ability with kind 0 (all slots empty)
    // works only with a valid triad, so make it invalid first.
    {
        let mut c = f.owner.data();
        c.ability1 = 1;
        c.ability2 = 1;
    }
    assert!(!try_select_high_ability(&f.server, &f.owner, 0, 0, 1, 5));
    {
        let mut c = f.owner.data();
        c.ability2 = 2;
        c.ability3 = ability::NONE;
    }
    assert!(!try_select_high_ability(&f.server, &f.owner, 0, 0, 1, 5));
    f.owner.data().ability3 = 3;
    assert!(try_select_high_ability(&f.server, &f.owner, 0, 0, 1, 5));
}

#[tokio::test]
async fn source_check_accepts_self_or_a_living_ability_changer_within_25m() {
    let f = fixture();
    assert!(valid_high_ability_source(&f.server, &f.owner, false, 0x100));
    assert!(!valid_high_ability_source(&f.server, &f.owner, true, 0x100));
    assert!(!valid_high_ability_source(
        &f.server, &f.owner, false, 0x999
    ));

    let world = f.server.world.world(0).expect("world 0");
    let npc_with = |template_id: u32, x: f32, dead: bool| {
        let mut npc = Npc::new(template_id);
        npc.unit.transform.x = x;
        npc.unit.transform.y = 100.0;
        npc.unit.transform.z = f.owner.data().unit.transform.z;
        npc.unit.hp = if dead { 0 } else { 100 };
        Entity::new(NPC_OBJ_ID, npc)
    };

    // Plain NPC: refused.
    let plain = Entity::new(0x201, Npc::new(PLAIN_TEMPLATE));
    let npc = npc_with(PLAIN_TEMPLATE, 110.0, false);
    world.add_object(plain);
    world.add_object(npc);
    assert!(!valid_high_ability_source(&f.server, &f.owner, true, 0x201));
    assert!(!valid_high_ability_source(
        &f.server, &f.owner, true, NPC_OBJ_ID
    ));

    // Replace the plain NPC at NPC_OBJ_ID with an alive ability changer 20 m away.
    let _ = world.remove_object(NPC_OBJ_ID);
    let changer = npc_with(CHANGER_TEMPLATE, 120.0, false);
    world.add_object(changer);
    assert!(valid_high_ability_source(
        &f.server, &f.owner, true, NPC_OBJ_ID
    ));

    // Dead changer: refused. Far changer (30 m): refused.
    world.npc(NPC_OBJ_ID).unwrap().data().unit.hp = 0;
    assert!(!valid_high_ability_source(
        &f.server, &f.owner, true, NPC_OBJ_ID
    ));
    {
        let npc = world.npc(NPC_OBJ_ID).unwrap();
        let mut d = npc.data();
        d.unit.hp = 100;
        d.unit.transform.x = 130.0;
    }
    assert!(!valid_high_ability_source(
        &f.server, &f.owner, true, NPC_OBJ_ID
    ));
}

#[tokio::test]
async fn cs_select_high_ability_packet_reads_and_dispatches() {
    let mut f = fixture();
    f.owner_client.conn.active_char = Some(f.owner.clone());
    let mut s = PacketStream::new();
    s.write_bool(false)
        .write_bc(f.owner.obj_id)
        .write_u8(0)
        .write_u8(0)
        .write_u8(1)
        .write_u8(4);
    let body = s.into_bytes();
    let packet = CSSelectHighAbilityPacket::read(&mut PacketStream::from_bytes(body.clone()))
        .expect("read CSSelectHighAbilityPacket");
    assert_eq!(
        packet,
        CSSelectHighAbilityPacket {
            is_npc_swap: false,
            obj_id: 0x100,
            old_kind: 0,
            old_ability: 0,
            new_kind: 1,
            new_ability: 4,
        }
    );
    assert!(CSSelectHighAbilityPacket::read(&mut PacketStream::from_bytes(vec![0; 5])).is_err());

    f.server
        .handle_plain_35(
            &mut f.owner_client.conn,
            cs::CSSelectHighAbilityPacket,
            &body,
        )
        .await
        .expect("handler");
    assert_eq!(f.owner.data().high_ability1, 4);
    assert_eq!(
        frames_with(&mut f.owner_client, sc::SCHighAbilityActivedPacket),
        vec![vec![0x00, 0x01, 0x00, 0, 0, 1, 4, 0]]
    );

    // `isNpcSwap = true` with the player's own obj id is refused by the source check.
    let mut s = PacketStream::new();
    s.write_bool(true)
        .write_bc(f.owner.obj_id)
        .write_u8(1)
        .write_u8(4)
        .write_u8(0)
        .write_u8(0);
    f.server
        .handle_plain_35(
            &mut f.owner_client.conn,
            cs::CSSelectHighAbilityPacket,
            s.as_bytes(),
        )
        .await
        .expect("handler");
    assert_eq!(f.owner.data().high_ability1, 4);
    assert!(frames_with(&mut f.owner_client, sc::SCHighAbilityActivedPacket).is_empty());
}
