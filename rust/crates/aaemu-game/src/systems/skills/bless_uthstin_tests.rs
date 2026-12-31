//! 3.5 Bless Uthstin: rules, packets, apply/confirm/extend/init/apply-item flows.

use std::sync::PoisonError;

use aaemu_commons::{Marshal, PacketStream};

use crate::data::items::ItemTemplate;
use crate::data::skills::{BlessUthstinDynamic, SkillAttributeWeight};
use crate::data::GameData;
use crate::models::char_data::{BlessUthstin, BLESS_UTHSTIN_NONE};
use crate::models::container::slot_type;
use crate::models::item::Item;
use crate::models::item_task::{task_type, ItemFxList};
use crate::net::packet::PacketDef;
use crate::net::registry::ClientPacket;
use crate::opcodes::{cs, sc};
use crate::packets::world::{
    SCBlessUthstinApplyStatsPacket, SCBlessUthstinConsumeApplyStatsPacket,
    SCBlessUthstinExtendMaxStatsPacket, SCBlessUthstinInitStatsPacket,
};
use crate::systems::economy::inventory::Inv;
use crate::systems::skills::bless_uthstin::{
    apply_cost, cap_allows, distinct_stats, extend_cost, extend_max_stats, floor_allows,
    pick_attribute, try_apply, try_confirm, try_offer, try_use_apply_item, try_use_extend,
    try_use_init, BlessUthstinConfirm, CSBlessUthstinApplyStatsPacket,
    CSBlessUthstinUseApplyStatsItemPacket, CSUseBlessUthstinExtendMaxStatsPacket,
    CSUseBlessUthstinInitStatsPacket, APPLY_ITEM_ID, EXTEND_ITEM_ID, INIT_ITEM_ID,
};
use crate::systems::skills::stats::{self, StatKind};
use crate::test_support::{spawn_player, test_character, test_server_with, TestClient};
use crate::world::{PlayerRef, WorldObject};

const APPLY_SKILL: u32 = 800_0860;
const OTHER_ITEM: u32 = 7_000;

fn confirm(
    apply: bool,
    skill_type: i32,
    inc_stats_kind: i32,
    dec_stats_kind: i32,
    inc_stats_point: i32,
    dec_stats_point: i32,
) -> BlessUthstinConfirm {
    BlessUthstinConfirm {
        apply,
        skill_type,
        inc_stats_kind,
        dec_stats_kind,
        inc_stats_point,
        dec_stats_point,
    }
}

fn body(packet: &impl Marshal) -> Vec<u8> {
    let mut s = PacketStream::new();
    packet.write(&mut s);
    s.into_bytes()
}

fn descriptor() -> BlessUthstinDynamic {
    BlessUthstinDynamic {
        effect: "bless_uthstin".into(),
        item_function: "special".into(),
        rise: 5,
        drop: 5,
        rise_weight: SkillAttributeWeight {
            dex: 1,
            ..Default::default()
        },
        drop_weight: SkillAttributeWeight {
            int_weight: 1,
            ..Default::default()
        },
    }
}

fn data() -> GameData {
    let mut data = GameData::empty();
    data.items.templates.insert(
        APPLY_ITEM_ID,
        ItemTemplate {
            id: APPLY_ITEM_ID,
            use_skill_id: APPLY_SKILL,
            ..ItemTemplate::plain(APPLY_ITEM_ID, 10)
        },
    );
    data.items
        .templates
        .insert(EXTEND_ITEM_ID, ItemTemplate::plain(EXTEND_ITEM_ID, 10));
    data.items
        .templates
        .insert(INIT_ITEM_ID, ItemTemplate::plain(INIT_ITEM_ID, 10));
    data.items
        .templates
        .insert(OTHER_ITEM, ItemTemplate::plain(OTHER_ITEM, 10));
    data.skills
        .dynamic_effects
        .bless_uthstins
        .insert(APPLY_SKILL, descriptor());
    data
}

fn add_bag_item(server: &crate::server::GameServer, player: &PlayerRef, id: u64, template_id: u32) {
    let template = server
        .game_data
        .items
        .template(template_id)
        .expect("item template");
    let item = Item::create(id, template, 1, 0, 0, &server.game_data.items, 0);
    let bag = Inv::of(player).bag();
    let mut fx = ItemFxList::default();
    bag.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .add_item(
            task_type::INVALID,
            item,
            -1,
            &server.game_data.items,
            &mut fx,
        )
        .expect("bag add");
}

fn register_containers(server: &crate::server::GameServer, player: &PlayerRef) {
    let inv = Inv::of(player);
    server.items.add_container(inv.bag());
    if let Some(mail) = inv.get(slot_type::MAIL) {
        server.items.add_container(mail);
    }
}

#[test]
fn rules_cover_costs_caps_and_weighted_pick() {
    assert_eq!(apply_cost(0), 1);
    assert_eq!(apply_cost(1), 2);
    assert_eq!(apply_cost(2), 5);
    assert_eq!(apply_cost(10), 101);
    assert_eq!(extend_cost(0), 0);
    assert_eq!(extend_cost(1), 1);
    assert_eq!(extend_cost(5), 1);
    assert_eq!(extend_max_stats(0, 1), 20);
    assert_eq!(extend_max_stats(80, 1), 100);
    assert_eq!(extend_max_stats(100, 1), 100);
    assert!(distinct_stats(0, 1));
    assert!(!distinct_stats(0, 0));
    assert!(!distinct_stats(5, 1));
    assert!(!distinct_stats(0, 5));
    assert!(floor_allows(0, 0, 0));
    assert!(floor_allows(0, 5, 5));
    assert!(!floor_allows(0, 4, 5));
    assert!(!floor_allows(0, -5, 5));
    assert!(cap_allows(100, 0, 100));
    assert!(!cap_allows(100, 1, 100));
    assert!(cap_allows(95, 5, 100));

    let weight = SkillAttributeWeight {
        str_weight: 0,
        dex: 2,
        sta: 1,
        int_weight: 0,
        spi: 0,
    };
    // total 3: rolls 0,1 -> Dex (acc 2), roll 2 -> Sta.
    for (roll, expected) in [(0, 1), (1, 1), (2, 2)] {
        let mut next = |total: i32| {
            assert_eq!(total, 3);
            roll
        };
        assert_eq!(pick_attribute(&weight, &mut next), expected);
    }
    // No positive weight -> Fai and the roll callback is never called.
    let empty = SkillAttributeWeight::default();
    let mut called = false;
    let mut next = |_total: i32| {
        called = true;
        0
    };
    assert_eq!(pick_attribute(&empty, &mut next), BLESS_UTHSTIN_NONE);
    assert!(!called);
}

#[test]
fn bless_uthstin_packets_are_byte_exact_and_read_c2s_layouts() {
    let init = SCBlessUthstinInitStatsPacket {
        obj_id: 0x100,
        result: true,
    };
    assert_eq!(<SCBlessUthstinInitStatsPacket as PacketDef>::LEVEL, 5);
    assert_eq!(
        <SCBlessUthstinInitStatsPacket as PacketDef>::OPCODE,
        sc::SCBlessUthstinInitStatsPacket
    );
    assert_eq!(body(&init), vec![0x00, 0x01, 0x00, 1]);

    let extend = SCBlessUthstinExtendMaxStatsPacket {
        obj_id: 0x100,
        result: true,
        extend_max_stats: 20,
        apply_extend_count: 2,
    };
    let mut expected = vec![0x00, 0x01, 0x00, 1];
    expected.extend_from_slice(&20i32.to_le_bytes());
    expected.extend_from_slice(&2i32.to_le_bytes());
    assert_eq!(body(&extend), expected);
    assert_eq!(
        <SCBlessUthstinExtendMaxStatsPacket as PacketDef>::OPCODE,
        sc::SCBlessUthstinExtendMaxStatsPacket
    );

    let consume = SCBlessUthstinConsumeApplyStatsPacket {
        obj_id: 0x100,
        result: true,
        skill_type: 77,
        inc_stats_kind: 1,
        dec_stats_kind: 3,
        inc_stats_points: 5,
        dec_stats_points: 6,
    };
    let mut expected = vec![0x00, 0x01, 0x00, 1];
    for v in [77i32, 1, 3, 5, 6] {
        expected.extend_from_slice(&v.to_le_bytes());
    }
    assert_eq!(body(&consume), expected);
    assert_eq!(
        <SCBlessUthstinConsumeApplyStatsPacket as PacketDef>::OPCODE,
        sc::SCBlessUthstinConsumeApplyStatsPacket
    );

    // CSBlessUthstinApplyStatsPacket: bool + 6 i32 + two ignored i32.
    let mut bytes = vec![1u8];
    for v in [77i32, 1, 3, 5, 6] {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    let read = CSBlessUthstinApplyStatsPacket::read(&mut PacketStream::from_bytes(bytes.clone()))
        .expect("CSBlessUthstinApplyStatsPacket");
    assert_eq!(
        read,
        CSBlessUthstinApplyStatsPacket {
            apply: true,
            skill_type: 77,
            inc_stats_kind: 1,
            dec_stats_kind: 3,
            inc_stats_point: 5,
            dec_stats_point: 6,
        }
    );
    assert!(
        CSBlessUthstinApplyStatsPacket::read(&mut PacketStream::from_bytes(
            bytes[..bytes.len() - 1].to_vec()
        ))
        .is_err()
    );

    // CSBlessUthstinUseApplyStatsItemPacket: u64 + five ignored bytes.
    let mut bytes = 0x0102_0304_0506_0708u64.to_le_bytes().to_vec();
    bytes.extend_from_slice(&[9, 8, 7, 6, 5]);
    let read =
        CSBlessUthstinUseApplyStatsItemPacket::read(&mut PacketStream::from_bytes(bytes.clone()))
            .expect("CSBlessUthstinUseApplyStatsItemPacket");
    assert_eq!(
        read,
        CSBlessUthstinUseApplyStatsItemPacket {
            item_instance_id: 0x0102_0304_0506_0708,
        }
    );
    assert!(
        CSBlessUthstinUseApplyStatsItemPacket::read(&mut PacketStream::from_bytes(
            bytes[..12].to_vec()
        ))
        .is_err()
    );
    assert!(CSUseBlessUthstinInitStatsPacket::read(&mut PacketStream::from_bytes(vec![])).is_ok());
    assert!(
        CSUseBlessUthstinExtendMaxStatsPacket::read(&mut PacketStream::from_bytes(vec![])).is_ok()
    );
    assert_eq!(cs::CSUseBlessUthstinInitStatsPacket, 0x07f);
    assert_eq!(cs::CSBlessUthstinApplyStatsPacket, 0x0e1);
    assert_eq!(cs::CSUseBlessUthstinExtendMaxStatsPacket, 0x17d);
    assert_eq!(cs::CSBlessUthstinUseApplyStatsItemPacket, 0x1a0);
}

#[tokio::test]
async fn confirm_applies_the_stats_and_broadcasts_the_apply_packet() {
    let server = test_server_with(data());
    let mut client = TestClient::new(&server, 1, 1001);
    let player = spawn_player(
        &server,
        &client,
        test_character(1, "Ustin", 100.0, 100.0),
        0x100,
    );
    client.drain_untagged();
    let obj = WorldObject::from(&player);
    let before = stats::stat(&server, &obj, StatKind::Str);
    // The drop stat already carries a +5 applied delta: 0 + 5 - 5 >= 0.
    player.data().bless_uthstin.applied[1] = 5;
    assert!(try_confirm(&server, &player, confirm(true, 0, 0, 1, 5, 5)));
    {
        let c = player.data();
        let b = &c.bless_uthstin;
        assert_eq!(b.applied, [5, 0, 0, 0, 0]);
        assert_eq!(b.normal_apply_count, 1);
        assert_eq!(b.pending_rise, BLESS_UTHSTIN_NONE);
        assert_eq!(b.pending_drop, BLESS_UTHSTIN_NONE);
        assert_eq!(b.pending_rise_points, 0);
        assert_eq!(b.pending_drop_points, 0);
    }
    assert_eq!(stats::stat(&server, &obj, StatKind::Str), before + 5.0);
    let frames = client.drain_untagged();
    assert!(frames.contains(&(
        sc::SCBlessUthstinApplyStatsPacket,
        body(&SCBlessUthstinApplyStatsPacket {
            obj_id: 0x100,
            result: true,
            stats: [5, 0, 0, 0, 0],
            normal_apply_count: 1,
            special_apply_count: 0,
            login: false,
        })
    )));
}

#[tokio::test]
async fn pending_offer_mismatch_floor_and_cap_rules() {
    let server = test_server_with(data());
    let mut client = TestClient::new(&server, 1, 1001);
    let player = spawn_player(
        &server,
        &client,
        test_character(1, "Ustin", 100.0, 100.0),
        0x100,
    );
    client.drain_untagged();
    {
        let mut c = player.data();
        let b = &mut c.bless_uthstin;
        b.pending_rise = 0;
        b.pending_drop = 1;
        b.pending_rise_points = 5;
        b.pending_drop_points = 5;
        b.pending_skill_type = 77;
    }
    // Mismatched skill type is refused while the offer is pending.
    assert!(!try_confirm(
        &server,
        &player,
        confirm(true, 78, 0, 1, 5, 5)
    ));
    assert!(try_confirm(
        &server,
        &player,
        confirm(false, 78, 0, 1, 5, 5)
    ));
    {
        let c = player.data();
        let b = &c.bless_uthstin;
        assert_eq!(b.pending_rise, BLESS_UTHSTIN_NONE);
        assert_eq!(b.pending_drop, BLESS_UTHSTIN_NONE);
        assert_eq!(b.pending_rise_points, 0);
        assert_eq!(b.pending_drop_points, 0);
        // C# does not clear PendingSkillType on cancel.
        assert_eq!(b.pending_skill_type, 77);
        assert_eq!(b.applied, [0; 5]);
    }
    assert!(client.drain_untagged().is_empty());

    // With no pending offer, the client's own numbers are validated and applied.
    player.data().bless_uthstin.applied[1] = 5;
    assert!(try_confirm(&server, &player, confirm(true, 0, 0, 1, 5, 5)));
    assert_eq!(player.data().bless_uthstin.applied, [5, 0, 0, 0, 0]);
    client.drain_untagged();
    // Dex would go to -5: floor rule refuses.
    assert!(!try_confirm(&server, &player, confirm(true, 0, 0, 1, 5, 5)));
    assert_eq!(player.data().bless_uthstin.applied, [5, 0, 0, 0, 0]);
    // Invalid attribute kinds and same rise/drop are refused.
    assert!(!try_confirm(&server, &player, confirm(true, 0, 0, 0, 1, 0)));
    assert!(!try_confirm(
        &server,
        &player,
        confirm(true, 0, 99, 0, 1, 0)
    ));
    // Cap: 100 positive applied + 1 > BaseMaxStats 100.
    {
        let mut c = player.data();
        c.bless_uthstin.applied = [100, 0, 0, 0, 0];
        c.bless_uthstin.extend_max_stats = 0;
    }
    assert!(!try_confirm(&server, &player, confirm(true, 0, 0, 1, 1, 0)));
    // Extension raises the cap to 120 and allows it.
    {
        let mut c = player.data();
        c.bless_uthstin.extend_max_stats = 20;
    }
    assert!(try_confirm(&server, &player, confirm(true, 0, 0, 1, 10, 0)));
    assert_eq!(player.data().bless_uthstin.applied, [110, 0, 0, 0, 0]);
    client.drain_untagged();

    // `TryApply`: pending-only application; cancel clears pending without applying.
    let mut state = BlessUthstin {
        applied: [0, 0, 0, 5, 0],
        normal_apply_count: 0,
        ..BlessUthstin::default()
    };
    assert!(try_offer(&mut state, &descriptor(), 9, &mut |_| 0));
    assert_eq!(
        (
            state.pending_rise,
            state.pending_drop,
            state.pending_skill_type
        ),
        (1, 3, 9)
    );
    assert_eq!(
        (state.pending_rise_points, state.pending_drop_points),
        (5, 5)
    );
    {
        let mut c = player.data();
        c.bless_uthstin = state;
    }
    assert!(!try_apply(&server, &player, false));
    assert_eq!(player.data().bless_uthstin.applied, [0, 0, 0, 5, 0]);
    assert_eq!(player.data().bless_uthstin.pending_rise, BLESS_UTHSTIN_NONE);
    let mut state = player.data().bless_uthstin;
    assert!(try_offer(&mut state, &descriptor(), 9, &mut |_| 0));
    player.data().bless_uthstin = state;
    assert!(try_apply(&server, &player, true));
    assert_eq!(player.data().bless_uthstin.applied, [0, 5, 0, 0, 0]);
    assert_eq!(player.data().bless_uthstin.normal_apply_count, 1);
    let frames = client.drain_untagged();
    assert!(frames
        .iter()
        .any(|(op, _)| *op == sc::SCBlessUthstinApplyStatsPacket));
}

#[tokio::test]
async fn extend_and_init_consume_bag_items_and_emit_packets() {
    let server = test_server_with(data());
    let mut client = TestClient::new(&server, 1, 1001);
    let player = spawn_player(
        &server,
        &client,
        test_character(1, "Ustin", 100.0, 100.0),
        0x100,
    );
    register_containers(&server, &player);
    add_bag_item(&server, &player, 0x9001, EXTEND_ITEM_ID);
    add_bag_item(&server, &player, 0x9002, EXTEND_ITEM_ID);
    add_bag_item(&server, &player, 0x9003, INIT_ITEM_ID);
    client.drain_untagged();

    // First extend: ExtendCost(0) = 0 -> Consume refuses and nothing is spent.
    assert!(!try_use_extend(&server, &player));
    assert_eq!(Inv::of(&player).items_count(EXTEND_ITEM_ID, -1), 2);
    assert!(client.drain_untagged().is_empty());

    player.data().bless_uthstin.apply_extend_count = 1;
    assert!(try_use_extend(&server, &player));
    {
        let b = player.data().bless_uthstin;
        assert_eq!(b.extend_max_stats, 20);
        assert_eq!(b.apply_extend_count, 2);
    }
    assert_eq!(Inv::of(&player).items_count(EXTEND_ITEM_ID, -1), 1);
    let frames = client.drain_untagged();
    assert!(frames.contains(&(
        sc::SCBlessUthstinExtendMaxStatsPacket,
        body(&SCBlessUthstinExtendMaxStatsPacket {
            obj_id: 0x100,
            result: true,
            extend_max_stats: 20,
            apply_extend_count: 2,
        })
    )));

    // Init item resets everything and sends init + apply stats.
    {
        let mut c = player.data();
        c.bless_uthstin.applied = [5, -5, 1, 2, 3];
        c.bless_uthstin.normal_apply_count = 4;
        c.bless_uthstin.special_apply_count = 2;
        c.bless_uthstin.pending_rise = 0;
        c.bless_uthstin.pending_drop = 1;
        c.bless_uthstin.pending_rise_points = 5;
        c.bless_uthstin.pending_drop_points = 5;
    }
    client.drain_untagged();
    assert!(try_use_init(&server, &player));
    {
        let b = player.data().bless_uthstin;
        assert_eq!(b.applied, [0; 5]);
        assert_eq!(b.normal_apply_count, 0);
        assert_eq!(b.special_apply_count, 0);
        assert_eq!(b.extend_max_stats, 0);
        assert_eq!(b.apply_extend_count, 0);
        assert_eq!(b.pending_rise, BLESS_UTHSTIN_NONE);
        assert_eq!(b.pending_drop, BLESS_UTHSTIN_NONE);
        assert_eq!(b.pending_rise_points, 0);
        assert_eq!(b.pending_drop_points, 0);
    }
    assert_eq!(Inv::of(&player).items_count(INIT_ITEM_ID, -1), 0);
    let frames = client.drain_untagged();
    assert!(frames.contains(&(
        sc::SCBlessUthstinInitStatsPacket,
        body(&SCBlessUthstinInitStatsPacket {
            obj_id: 0x100,
            result: true,
        })
    )));
    assert!(frames.contains(&(
        sc::SCBlessUthstinApplyStatsPacket,
        body(&SCBlessUthstinApplyStatsPacket {
            obj_id: 0x100,
            result: true,
            stats: [0; 5],
            normal_apply_count: 0,
            special_apply_count: 0,
            login: false,
        })
    )));
    // No init item left: refused, nothing sent.
    assert!(!try_use_init(&server, &player));
    assert!(client.drain_untagged().is_empty());
}

#[tokio::test]
async fn apply_item_consumes_and_charges_before_offering_and_sends_the_consume_packet() {
    let server = test_server_with(data());
    let mut client = TestClient::new(&server, 1, 1001);
    let mut c = test_character(1, "Ustin", 100.0, 100.0);
    c.money = 1_000;
    let player = spawn_player(&server, &client, c, 0x100);
    register_containers(&server, &player);
    // The drop stat carries a +5 applied delta so the weighted drop (Int) passes the floor.
    player.data().bless_uthstin.applied[3] = 5;
    add_bag_item(&server, &player, 0x9001, APPLY_ITEM_ID);
    add_bag_item(&server, &player, 0x9002, OTHER_ITEM);
    client.drain_untagged();

    // Unknown instance / wrong template are refused without spending.
    assert!(!try_use_apply_item(&server, &player, 0x9999));
    assert!(!try_use_apply_item(&server, &player, 0x9002));
    assert_eq!(player.data().money, 1_000);
    assert_eq!(Inv::of(&player).items_count(APPLY_ITEM_ID, -1), 1);

    // normal_apply_count = 0 -> cost 1; weighted pick gives Dex (rise) and Int (drop).
    assert!(try_use_apply_item(&server, &player, 0x9001));
    {
        let b = player.data().bless_uthstin;
        assert_eq!(b.pending_rise, 1);
        assert_eq!(b.pending_drop, 3);
        assert_eq!(b.pending_rise_points, 5);
        assert_eq!(b.pending_drop_points, 5);
        assert_eq!(b.pending_skill_type, APPLY_SKILL as i32);
        assert_eq!(b.normal_apply_count, 0);
    }
    assert_eq!(player.data().money, 999);
    assert_eq!(Inv::of(&player).items_count(APPLY_ITEM_ID, -1), 0);
    let frames = client.drain_untagged();
    assert!(frames.contains(&(
        sc::SCBlessUthstinConsumeApplyStatsPacket,
        body(&SCBlessUthstinConsumeApplyStatsPacket {
            obj_id: 0x100,
            result: true,
            skill_type: APPLY_SKILL as i32,
            inc_stats_kind: 1,
            dec_stats_kind: 3,
            inc_stats_points: 5,
            dec_stats_points: 5,
        })
    )));

    // The confirmed offer applies and clears the pending fields.
    assert!(try_confirm(
        &server,
        &player,
        confirm(true, APPLY_SKILL as i32, 1, 3, 5, 5)
    ));
    assert_eq!(player.data().bless_uthstin.applied, [0, 5, 0, 0, 0]);
    assert_eq!(player.data().bless_uthstin.normal_apply_count, 1);
    client.drain_untagged();

    // A re-used instance id is refused (the item was consumed).
    assert!(!try_use_apply_item(&server, &player, 0x9001));
    assert!(!client
        .drain_untagged()
        .iter()
        .any(|(op, _)| *op == sc::SCBlessUthstinConsumeApplyStatsPacket));

    // Second item with normal_apply_count = 1: cost 2 is charged, the item is consumed, then
    // TryOffer refuses because dropping Int again would go below zero (C# spends before TryOffer).
    add_bag_item(&server, &player, 0x9003, APPLY_ITEM_ID);
    assert!(!try_use_apply_item(&server, &player, 0x9003));
    assert_eq!(player.data().money, 997);
    assert_eq!(Inv::of(&player).items_count(APPLY_ITEM_ID, -1), 0);
    let frames = client.drain_untagged();
    assert!(!frames
        .iter()
        .any(|(op, _)| *op == sc::SCBlessUthstinConsumeApplyStatsPacket));
    assert!(frames
        .iter()
        .any(|(op, _)| *op == sc::SCItemTaskSuccessPacket));
    {
        let b = player.data().bless_uthstin;
        assert_eq!(b.applied, [0, 5, 0, 0, 0]);
        assert_eq!(b.normal_apply_count, 1);
        assert_eq!(b.pending_rise, BLESS_UTHSTIN_NONE);
    }

    // With the drop stat carrying +5 again the offer succeeds; cost is now 5 (2*2+1).
    {
        let mut c = player.data();
        c.bless_uthstin.applied = [0, 0, 0, 5, 0];
        c.bless_uthstin.normal_apply_count = 2;
    }
    add_bag_item(&server, &player, 0x9004, APPLY_ITEM_ID);
    assert!(try_use_apply_item(&server, &player, 0x9004));
    assert_eq!(player.data().money, 992);
    let b = player.data().bless_uthstin;
    assert_eq!((b.pending_rise, b.pending_drop), (1, 3));
    assert_eq!(b.normal_apply_count, 2);
}

#[tokio::test]
async fn bless_uthstin_handlers_are_registered_and_enabled_by_default() {
    let server = test_server_with(data());
    let mut client = TestClient::new(&server, 1, 1001);
    let player = spawn_player(
        &server,
        &client,
        test_character(1, "Ustin", 100.0, 100.0),
        0x100,
    );
    register_containers(&server, &player);
    add_bag_item(&server, &player, 0x9001, INIT_ITEM_ID);
    client.conn.active_char = Some(player.clone());
    client.drain_untagged();
    server
        .handle_plain_35(&mut client.conn, cs::CSUseBlessUthstinInitStatsPacket, &[])
        .await
        .expect("handler");
    let frames = client.drain_untagged();
    assert!(frames
        .iter()
        .any(|(op, _)| *op == sc::SCBlessUthstinInitStatsPacket));
    assert!(frames
        .iter()
        .any(|(op, _)| *op == sc::SCBlessUthstinApplyStatsPacket));

    // Confirmation through the wire handler.
    player.data().bless_uthstin.applied[1] = 5;
    let mut s = PacketStream::new();
    s.write_bool(true)
        .write_i32(0)
        .write_i32(0)
        .write_i32(1)
        .write_i32(5)
        .write_i32(5)
        .write_i32(0)
        .write_i32(0);
    server
        .handle_plain_35(
            &mut client.conn,
            cs::CSBlessUthstinApplyStatsPacket,
            s.as_bytes(),
        )
        .await
        .expect("handler");
    assert_eq!(player.data().bless_uthstin.applied, [5, 0, 0, 0, 0]);
}
