//! 3.5 heir progression: `CSHeirLevelUpPacket`, `Character.TryLevelUpHeir`, the heir
//! experience applied with regular exp, and `heir_level` restored on character load.

use aaemu_commons::{Marshal, PacketStream};

use crate::data::items::ItemTemplate;
use crate::data::{GameData, HeirLevelTemplate};
use crate::models::item::Item;
use crate::models::item_task::{task_type, ItemFxList};
use crate::opcodes::{cs, sc};
use crate::server::GameServer;
use crate::systems::economy::inventory::{Inv, ItemTxn};
use crate::systems::skills::heir::{try_level_up_heir, SCHeirLevelUpPacket};
use crate::systems::skills::progress::add_exp;
use crate::test_support::{
    spawn_player, test_character, test_experience, test_server_with, TestClient,
};

const HEIR_ITEM: u32 = 8_001_964;
const FIRST_REQ_EXP: u32 = 1_000;
const SECOND_REQ_EXP: u32 = 2_000;

fn data() -> GameData {
    let mut data = GameData::empty();
    data.experience = test_experience(55);
    data.experience.load_heir_levels([
        HeirLevelTemplate {
            id: 1,
            level: 0,
            req_item_count: 2,
            req_item_id: HEIR_ITEM as i32,
            req_total_exp: FIRST_REQ_EXP,
            step: 0,
        },
        HeirLevelTemplate {
            id: 2,
            level: 1,
            req_item_count: 0,
            req_item_id: 0,
            req_total_exp: SECOND_REQ_EXP,
            step: 1,
        },
    ]);
    data.items.templates.insert(
        HEIR_ITEM,
        ItemTemplate {
            id: HEIR_ITEM,
            ..ItemTemplate::plain(HEIR_ITEM, 10)
        },
    );
    data
}

fn add_bag_items(server: &GameServer, p: &crate::world::PlayerRef, count: i32) {
    let template = server
        .game_data
        .items
        .template(HEIR_ITEM)
        .expect("heir item template");
    let item = Item::create(0x9001, template, count, 0, 0, &server.game_data.items, 0);
    let _txn = ItemTxn::begin(server);
    let bag = Inv::of(p).bag();
    let mut guard = bag
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut fx = ItemFxList::default();
    guard
        .add_item(
            task_type::INVALID,
            item,
            -1,
            &server.game_data.items,
            &mut fx,
        )
        .expect("bag add");
    drop(guard);
}

fn packet_body(packet: &SCHeirLevelUpPacket) -> Vec<u8> {
    let mut s = PacketStream::new();
    packet.write(&mut s);
    s.into_bytes()
}

fn heir_exp(p: &crate::world::PlayerRef) -> (u32, u8, i32) {
    let (heir_exp, heir_level) = {
        let c = p.data();
        (c.heir_exp, c.unit.heir_level)
    };
    (heir_exp, heir_level, Inv::of(p).items_count(HEIR_ITEM, -1))
}

async fn send_level_up(server: &GameServer, client: &mut TestClient) {
    server
        .handle_plain_35(&mut client.conn, cs::CSHeirLevelUpPacket, &[])
        .await
        .expect("handler");
}

#[tokio::test]
async fn heir_level_up_consumes_the_reagent_and_broadcasts_to_nearby_players() {
    let server = test_server_with(data());
    let mut owner_client = TestClient::new(&server, 1, 1001);
    let mut witness_client = TestClient::new(&server, 2, 1002);
    let mut c = test_character(1, "Owner", 100.0, 100.0);
    c.unit.level = 55;
    c.heir_exp = FIRST_REQ_EXP - 1;
    let owner = spawn_player(&server, &owner_client, c, 0x100);
    spawn_player(
        &server,
        &witness_client,
        test_character(2, "Witness", 101.0, 100.0),
        0x101,
    );
    owner_client.conn.active_char = Some(owner.clone());
    add_bag_items(&server, &owner, 3);
    owner_client.drain_untagged();
    witness_client.drain_untagged();

    send_level_up(&server, &mut owner_client).await;

    assert_eq!(heir_exp(&owner), (FIRST_REQ_EXP, 1, 1));
    let expected = vec![0x00, 0x01, 0x00]; // bc 0x100
    assert_eq!(
        packet_body(&SCHeirLevelUpPacket { obj_id: 0x100 }),
        expected
    );
    for client in [&mut owner_client, &mut witness_client] {
        let frames = client.drain_untagged();
        let got: Vec<_> = frames
            .into_iter()
            .filter(|(op, _)| *op == sc::SCHeirLevelUpPacket)
            .collect();
        assert_eq!(got, vec![(sc::SCHeirLevelUpPacket, expected.clone())]);
    }

    // The second requirement needs no item (ReqItemCount 0).
    owner.data().heir_exp = SECOND_REQ_EXP - 1;
    send_level_up(&server, &mut owner_client).await;
    assert_eq!(heir_exp(&owner), (SECOND_REQ_EXP, 2, 1));
}

#[tokio::test]
async fn heir_level_up_refuses_missing_requirement_or_partial_reagent() {
    let server = test_server_with(data());
    let mut client = TestClient::new(&server, 1, 1001);
    let mut c = test_character(1, "Owner", 100.0, 100.0);
    c.unit.level = 55;
    c.heir_exp = FIRST_REQ_EXP - 2; // not at the requirement bound
    let owner = spawn_player(&server, &client, c, 0x100);
    client.conn.active_char = Some(owner.clone());
    add_bag_items(&server, &owner, 3);
    client.drain_untagged();

    send_level_up(&server, &mut client).await;
    assert_eq!(heir_exp(&owner), (FIRST_REQ_EXP - 2, 0, 3));
    assert!(client.drain_untagged().is_empty());

    // At the bound but only one of the two required items: nothing is consumed.
    owner.data().heir_exp = FIRST_REQ_EXP - 1;
    let bag = Inv::of(&owner).bag();
    let mut txn = ItemTxn::begin(&server);
    bag.lock()
        .unwrap()
        .consume_item(task_type::INVALID, HEIR_ITEM, 2, None, &mut txn.env);
    drop(txn);
    assert_eq!(heir_exp(&owner), (FIRST_REQ_EXP - 1, 0, 1));
    client.drain_untagged();

    assert!(!try_level_up_heir(&server, &owner).await);
    assert_eq!(heir_exp(&owner), (FIRST_REQ_EXP - 1, 0, 1));
    assert!(client.drain_untagged().is_empty());

    // Below the unlock level the requirement is never available.
    owner.data().unit.level = 54;
    assert!(!try_level_up_heir(&server, &owner).await);
    assert_eq!(owner.data().heir_exp, FIRST_REQ_EXP - 1);
}

#[tokio::test]
async fn regular_exp_moves_heir_experience_from_level_55() {
    let server = test_server_with(data());
    let client = TestClient::new(&server, 1, 1001);
    let mut c = test_character(1, "Owner", 100.0, 100.0);
    c.unit.level = 54;
    c.heir_exp = 100;
    let owner = spawn_player(&server, &client, c, 0x100);

    // Level 54: the heir experience is left alone, including on the gain that reaches 55
    // (the C# checks the pre-level-up `Level >= 55`).
    owner.data().experience = server.game_data.experience.exp_for_level(55, false) - 10;
    add_exp(&server, &owner, 20, false);
    assert_eq!(owner.data().unit.level, 55);
    assert_eq!(owner.data().heir_exp, 100);
    assert_eq!(owner.data().unit.heir_level, 0);

    // Now at 55: each exp delta is applied to Heir with the same rule as the client.
    owner.data().experience = server.game_data.experience.exp_for_level(55, false);
    owner.data().unit.level = 55;
    add_exp(&server, &owner, 500, false);
    assert_eq!(owner.data().heir_exp, 600);
    assert_eq!(owner.data().unit.heir_level, 0);
    // Clamped to ReqTotalExp - 1 of the current heir level.
    add_exp(&server, &owner, 10_000, false);
    assert_eq!(owner.data().heir_exp, FIRST_REQ_EXP - 1);
    assert_eq!(owner.data().unit.heir_level, 0);
}

#[test]
fn sc_heir_level_up_packet_is_byte_exact() {
    assert_eq!(
        packet_body(&SCHeirLevelUpPacket { obj_id: 0x010203 }),
        vec![0x03, 0x02, 0x01]
    );
}
