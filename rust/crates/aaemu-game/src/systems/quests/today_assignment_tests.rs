//! 3.5 TodayAssignment (`CSRequestTodayAssignmentPacket` 0x061, `SCTodayAssignment*`).

use std::sync::PoisonError;

use aaemu_commons::{Marshal, PacketStream};

use super::model::{detail, kind};
use super::templates::{ActKind, QuestComponentTemplate, QuestTemplate};
use super::today_assignment::{
    check_midnight_reset_on, handle_request, on_enter_world, on_quest_complete, preload,
    reset_expedition_unlocks, reset_family_unlocks, CSRequestTodayAssignmentPacket,
    TodayAssignmentState,
};
use super::today_quest::TodayQuestGameData;
use crate::data::items::ItemTemplate;
use crate::data::GameData;
use crate::models::item::Item;
use crate::models::item_task::{task_type, ItemFxList};
use crate::net::packet::PacketDef;
use crate::net::registry::ClientPacket;
use crate::opcodes::{cs, sc};
use crate::packets::world::{
    SCTodayAssignmentChangedPacket, SCTodayAssignmentGoalPacket, SCTodayAssignmentItemSentPacket,
};
use crate::systems::economy::inventory::Inv;
use crate::systems::quests::data::QuestData;
use crate::test_support::{
    spawn_player, test_character, test_experience, test_server_with, TestClient,
};
use crate::world::PlayerRef;

const UNLOCK_ITEM: u32 = 8_329;
const GOAL_ITEM_A: u32 = 36_007;
const GOAL_ITEM_B: u32 = 36_008;

fn today_data() -> TodayQuestGameData {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE today_quest_steps (id INT, real_step INT, name TEXT, description TEXT, \
             icon_id INT, expedition_only INT, family_only INT, expedition_level_min INT, \
             expedition_level_max INT, family_level_min INT, family_level_max INT, item_id INT, \
             item_num INT, or_unit_reqs INT); \
         CREATE TABLE today_quest_groups (id INT, step_id INT, name TEXT, description TEXT, \
             automatic_restart INT, expedition_level_min INT, expedition_level_max INT, or_unit_reqs INT); \
         CREATE TABLE today_quest_group_quests (today_quest_group_id INT, quest_context_id INT); \
         CREATE TABLE today_quest_goals (id INT, level INT, comment TEXT); \
         CREATE TABLE today_quest_goal_items (id INT, today_quest_goal_id INT, goal INT, item_id INT, item_num INT); \
         INSERT INTO today_quest_steps VALUES (1, 1, 's1', '', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0); \
         INSERT INTO today_quest_steps VALUES (2, 2, 's2', '', 0, 0, 0, 0, 0, 0, 0, 8329, 1, 0); \
         INSERT INTO today_quest_steps VALUES (3, 3, 's3', '', 0, 1, 0, 1, 8, 0, 0, 0, 1, 0); \
         INSERT INTO today_quest_steps VALUES (4, 4, 's4', '', 0, 0, 1, 0, 0, 1, 5, 0, 1, 0); \
         INSERT INTO today_quest_steps VALUES (5, 5, 's5', '', 0, 0, 0, 0, 0, 0, 0, 0, 1, 0); \
         INSERT INTO today_quest_groups VALUES (10, 1, 'g1', '', 0, 0, 0, 0); \
         INSERT INTO today_quest_groups VALUES (20, 2, 'g2', '', 0, 0, 0, 0); \
         INSERT INTO today_quest_groups VALUES (30, 3, 'g3', '', 0, 0, 0, 0); \
         INSERT INTO today_quest_groups VALUES (40, 4, 'g4', '', 0, 0, 0, 0); \
         INSERT INTO today_quest_group_quests VALUES (10, 5002), (10, 5001); \
         INSERT INTO today_quest_group_quests VALUES (20, 5003), (30, 5004), (40, 5006); \
         INSERT INTO today_quest_goals VALUES (7, 9, 'g7'), (1, 17, 'g1'); \
         INSERT INTO today_quest_goal_items VALUES (1, 1, 2, 36007, 1), (2, 1, 2, 36008, 1);",
    )
    .unwrap();
    TodayQuestGameData::load(&conn).unwrap()
}

fn data_with(today: TodayQuestGameData) -> GameData {
    let mut data = GameData::empty();
    data.experience = test_experience(55);
    for item in [UNLOCK_ITEM, GOAL_ITEM_A, GOAL_ITEM_B] {
        data.items
            .templates
            .insert(item, ItemTemplate::plain(item, 10));
    }
    let mut qd = QuestData::default();
    for qid in [5001u32, 5002, 5003, 5004, 5005, 5006] {
        qd.add_template(QuestTemplate {
            id: qid,
            detail_id: detail::NORMAL,
            ..QuestTemplate::default()
        });
        let cid = qid * 10 + 1;
        qd.add_component(QuestComponentTemplate {
            id: cid,
            quest_id: qid,
            kind_id: kind::START,
            npc_ai_id: 1,
            ..QuestComponentTemplate::default()
        });
        let pid = qid * 10 + 2;
        qd.add_component(QuestComponentTemplate {
            id: pid,
            quest_id: qid,
            kind_id: kind::PROGRESS,
            npc_ai_id: 1,
            ..QuestComponentTemplate::default()
        });
        qd.add_act(
            pid,
            pid,
            qid,
            1,
            ActKind::ObjMonsterHunt {
                npc_id: 1,
                use_alias: false,
                alias_id: 0,
                highlight_doodad_id: 0,
                highlight_doodad_phase: -1,
            },
        );
    }
    qd.finish();
    qd.today_quest = today;
    data.systems.quests = qd;
    data
}

fn player() -> crate::models::character::Character {
    let mut c = test_character(1, "Today", 100.0, 100.0);
    c.unit.level = 10;
    c.family = 0;
    c.unit.expedition_id = 0;
    c
}

fn add_bag_item(
    server: &crate::server::GameServer,
    p: &PlayerRef,
    id: u64,
    template_id: u32,
    count: i32,
) {
    let template = server.game_data.items.template(template_id).unwrap();
    let item = Item::create(id, template, count, 0, 0, &server.game_data.items, 0);
    let bag = Inv::of(p).bag();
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
        .unwrap();
}

fn body(packet: &impl Marshal) -> Vec<u8> {
    let mut s = PacketStream::new();
    packet.write(&mut s);
    s.into_bytes()
}

fn changed(step_id: u32, group_id: u32, quest_id: u32, state: u8, initial: u8) -> (u16, Vec<u8>) {
    (
        sc::SCTodayAssignmentChangedPacket,
        body(&SCTodayAssignmentChangedPacket {
            step_id,
            group_id,
            quest_id,
            state,
            initial,
        }),
    )
}

#[test]
fn today_assignment_packets_are_byte_exact() {
    let p = SCTodayAssignmentChangedPacket {
        step_id: 1,
        group_id: 10,
        quest_id: 5001,
        state: 2,
        initial: 1,
    };
    assert_eq!(<SCTodayAssignmentChangedPacket as PacketDef>::LEVEL, 5);
    assert_eq!(
        <SCTodayAssignmentChangedPacket as PacketDef>::OPCODE,
        sc::SCTodayAssignmentChangedPacket
    );
    let mut expected = Vec::new();
    for v in [1u32, 10, 5001] {
        expected.extend_from_slice(&v.to_le_bytes());
    }
    expected.extend_from_slice(&[2, 1]);
    assert_eq!(body(&p), expected);

    let goal = SCTodayAssignmentGoalPacket { kind: 7 };
    assert_eq!(
        <SCTodayAssignmentGoalPacket as PacketDef>::OPCODE,
        sc::SCTodayAssignmentGoalPacket
    );
    assert_eq!(body(&goal), 7u32.to_le_bytes());

    let sent = SCTodayAssignmentItemSentPacket {
        today_assignment_goal: 1,
        by_mail: false,
    };
    assert_eq!(
        <SCTodayAssignmentItemSentPacket as PacketDef>::OPCODE,
        sc::SCTodayAssignmentItemSentPacket
    );
    let mut expected = 1u32.to_le_bytes().to_vec();
    expected.push(0);
    assert_eq!(body(&sent), expected);

    let read =
        CSRequestTodayAssignmentPacket::read(&mut PacketStream::from_bytes(vec![2, 0, 0, 0, 1]))
            .expect("CSRequestTodayAssignmentPacket");
    assert_eq!(
        read,
        CSRequestTodayAssignmentPacket {
            real_step: 2,
            request: 1
        }
    );
    assert!(
        CSRequestTodayAssignmentPacket::read(&mut PacketStream::from_bytes(vec![0; 4])).is_err()
    );
    assert_eq!(cs::CSRequestTodayAssignmentPacket, 0x061);
}

#[tokio::test]
async fn midnight_reset_rolls_the_day_without_sending_packets() {
    let server = test_server_with(data_with(today_data()));
    let mut client = TestClient::new(&server, 1, 1001);
    let player = spawn_player(&server, &client, player(), 0x100);
    client.drain_untagged();
    let yesterday = chrono::Utc::now().date_naive() - chrono::Duration::days(1);
    let today = chrono::Utc::now().date_naive();
    let mut states = std::collections::HashMap::new();
    states.insert(
        1,
        TodayAssignmentState {
            step_id: 1,
            unlocked: true,
            active_group_id: 10,
            active_quest_id: 5001,
            status: 2,
            completed_today: 4,
            day: Some(yesterday),
        },
    );
    states.insert(
        2,
        TodayAssignmentState {
            step_id: 2,
            unlocked: true,
            active_group_id: 20,
            active_quest_id: 5003,
            status: 2,
            completed_today: 1,
            day: Some(today),
        },
    );
    server
        .systems
        .quests
        .today_assignment
        .seed_for_tests(1, states, Vec::new());
    check_midnight_reset_on(&server, &player, today);
    let s1 = server.systems.quests.today_assignment.state(1, 1).unwrap();
    assert_eq!(s1.status, 1);
    assert_eq!(s1.active_group_id, 0);
    assert_eq!(s1.active_quest_id, 0);
    assert_eq!(s1.completed_today, 0);
    assert_eq!(s1.day, Some(today));
    // Already on today: left untouched.
    let s2 = server.systems.quests.today_assignment.state(1, 2).unwrap();
    assert_eq!(s2.status, 2);
    assert_eq!(s2.active_quest_id, 5003);
    assert_eq!(s2.completed_today, 1);
    // `CheckMidnightReset` sends no packets.
    assert!(client.drain_untagged().is_empty());
}

#[tokio::test]
async fn request_unlock_consumes_the_item_and_caches_unlocked() {
    let server = test_server_with(data_with(today_data()));
    let mut client = TestClient::new(&server, 1, 1001);
    let player = spawn_player(&server, &client, player(), 0x100);
    client.conn.active_char = Some(player.clone());
    client.drain_untagged();

    // Step 2 needs item 8329: absent -> refused, no state, no packet.
    assert!(!handle_request(&server, &player, 2, 1).await);
    assert!(server.systems.quests.today_assignment.state(1, 2).is_none());
    assert!(client.drain_untagged().is_empty());

    // Handler path with the item: unlocked, item consumed, Changed(initial=0).
    add_bag_item(&server, &player, 0x9001, UNLOCK_ITEM, 1);
    let mut s = PacketStream::new();
    s.write_u32(2).write_u8(1);
    server
        .handle_plain_35(
            &mut client.conn,
            cs::CSRequestTodayAssignmentPacket,
            s.as_bytes(),
        )
        .await
        .expect("handler");
    let state = server.systems.quests.today_assignment.state(1, 2).unwrap();
    assert!(state.unlocked);
    assert_eq!(state.status, 1);
    assert_eq!(Inv::of(&player).items_count(UNLOCK_ITEM, -1), 0);
    let frames = client.drain_untagged();
    assert!(frames.contains(&changed(2, 0, 0, 1, 0)));

    // Unlocked again: true without a packet and without consuming.
    assert!(handle_request(&server, &player, 2, 1).await);
    assert!(client.drain_untagged().is_empty());

    // Step 1 needs no item; unknown step / request values / ineligible gated steps fail.
    assert!(handle_request(&server, &player, 1, 1).await);
    assert!(
        server
            .systems
            .quests
            .today_assignment
            .state(1, 1)
            .unwrap()
            .unlocked
    );
    client.drain_untagged();
    assert!(!handle_request(&server, &player, 999, 1).await);
    assert!(!handle_request(&server, &player, 1, 3).await);
    assert!(!handle_request(&server, &player, 3, 1).await); // guild-only, no guild
    assert!(!handle_request(&server, &player, 4, 1).await); // family-only, no family
                                                            // Request 2 before unlock (step 5 was never unlocked).
    assert!(!handle_request(&server, &player, 5, 2).await);

    // `ResetExpeditionUnlocks` / `ResetFamilyUnlocks` are harmless without those states.
    reset_expedition_unlocks(&server, &player);
    reset_family_unlocks(&server, &player);
    assert!(client.drain_untagged().is_empty());
}

#[tokio::test]
async fn request_in_progress_adds_quest_and_completion_grants_goal_rewards() {
    let server = test_server_with(data_with(today_data()));
    let mut client = TestClient::new(&server, 1, 1001);
    let player = spawn_player(&server, &client, player(), 0x100);
    client.conn.active_char = Some(player.clone());
    client.drain_untagged();
    assert!(handle_request(&server, &player, 1, 1).await);
    // Unlock step 2 with its item too, so two assignments can complete.
    add_bag_item(&server, &player, 0x9001, UNLOCK_ITEM, 1);
    assert!(handle_request(&server, &player, 2, 1).await);
    client.drain_untagged();

    // Step 1: request 2 picks group 10 and one of its quests (5001/5002).
    let mut s = PacketStream::new();
    s.write_u32(1).write_u8(2);
    server
        .handle_plain_35(
            &mut client.conn,
            cs::CSRequestTodayAssignmentPacket,
            s.as_bytes(),
        )
        .await
        .expect("handler");
    let state = server.systems.quests.today_assignment.state(1, 1).unwrap();
    assert_eq!(state.status, 2, "{state:?}");
    assert_eq!(state.active_group_id, 10);
    assert!(state.active_quest_id == 5001 || state.active_quest_id == 5002);
    let chosen1 = state.active_quest_id;
    let frames = client.drain_untagged();
    assert!(frames.contains(&changed(1, 10, chosen1, 2, 0)));
    assert!(player
        .data()
        .quests
        .active
        .iter()
        .any(|q| q.template_id == chosen1));
    assert!(player.data().quest_state.loaded);
    // Request 2 again while in progress picks again (no lockout) — but keep the first quest for
    // the completion assertions below by dropping any second quest is unnecessary; instead
    // assert that the second call returns true too.
    assert!(handle_request(&server, &player, 2, 2).await);
    let state2 = server.systems.quests.today_assignment.state(1, 2).unwrap();
    assert_eq!(state2.status, 2);
    assert_eq!(state2.active_group_id, 20);
    assert_eq!(state2.active_quest_id, 5003);
    client.drain_untagged();

    // Completing the first assignment: completed_today = 1, status back to 1, no goal reward yet.
    on_quest_complete(&server, &player, chosen1);
    let state = server.systems.quests.today_assignment.state(1, 1).unwrap();
    assert_eq!(state.completed_today, 1);
    assert_eq!(state.active_group_id, 0);
    assert_eq!(state.active_quest_id, 0);
    assert_eq!(state.status, 1);
    let frames = client.drain_untagged();
    assert!(frames.contains(&changed(1, 0, 0, 1, 0)));
    assert!(!frames
        .iter()
        .any(|(op, _)| *op == sc::SCTodayAssignmentItemSentPacket));
    assert_eq!(Inv::of(&player).items_count(GOAL_ITEM_A, -1), 0);

    // Completing the second reaches goal 2 -> both goal items are delivered and reported.
    on_quest_complete(&server, &player, 5003);
    let frames = client.drain_untagged();
    assert_eq!(
        frames
            .iter()
            .filter(|(op, _)| *op == sc::SCTodayAssignmentItemSentPacket)
            .cloned()
            .collect::<Vec<_>>(),
        vec![
            (
                sc::SCTodayAssignmentItemSentPacket,
                body(&SCTodayAssignmentItemSentPacket {
                    today_assignment_goal: 1,
                    by_mail: false,
                })
            ),
            (
                sc::SCTodayAssignmentItemSentPacket,
                body(&SCTodayAssignmentItemSentPacket {
                    today_assignment_goal: 1,
                    by_mail: false,
                })
            ),
        ]
    );
    assert_eq!(Inv::of(&player).items_count(GOAL_ITEM_A, -1), 1);
    assert_eq!(Inv::of(&player).items_count(GOAL_ITEM_B, -1), 1);
    assert!(server.systems.quests.today_assignment.is_goal_claimed(1, 1));
    assert!(server.systems.quests.today_assignment.is_goal_claimed(1, 2));

    // Unknown / not-active quest completion is ignored; claims are granted once.
    on_quest_complete(&server, &player, 9999);
    assert!(client.drain_untagged().is_empty());
    assert_eq!(Inv::of(&player).items_count(GOAL_ITEM_A, -1), 1);
}

#[tokio::test]
async fn request2_rolls_back_when_the_quest_cannot_start() {
    let mut data = data_with(today_data());
    for qid in [5001u32, 5002] {
        data.systems.quests.templates.remove(&qid);
    }
    let server = test_server_with(data);
    let mut client = TestClient::new(&server, 1, 1001);
    let player = spawn_player(&server, &client, player(), 0x100);
    client.drain_untagged();
    assert!(handle_request(&server, &player, 1, 1).await);
    client.drain_untagged();
    assert!(!handle_request(&server, &player, 1, 2).await);
    let state = server.systems.quests.today_assignment.state(1, 1).unwrap();
    assert_eq!(state.status, 1);
    assert_eq!(state.active_group_id, 0);
    assert_eq!(state.active_quest_id, 0);
    let frames = client.drain_untagged();
    assert!(
        frames.contains(&changed(1, 10, 5001, 2, 0))
            || frames.contains(&changed(1, 10, 5002, 2, 0))
    );
    assert!(frames.contains(&changed(1, 0, 0, 1, 0)));
}

#[tokio::test]
async fn enter_world_sends_initial_snapshots_and_resets_a_stale_day() {
    let server = test_server_with(data_with(today_data()));
    let mut client = TestClient::new(&server, 1, 1001);
    let player = spawn_player(&server, &client, player(), 0x100);
    client.drain_untagged();
    let yesterday = chrono::Utc::now().date_naive() - chrono::Duration::days(1);
    let mut states = std::collections::HashMap::new();
    states.insert(
        1,
        TodayAssignmentState {
            step_id: 1,
            unlocked: true,
            active_group_id: 10,
            active_quest_id: 5001,
            status: 2,
            completed_today: 3,
            day: Some(yesterday),
        },
    );
    states.insert(
        2,
        TodayAssignmentState {
            step_id: 2,
            unlocked: false,
            status: 0,
            completed_today: 0,
            day: None,
            ..TodayAssignmentState::default()
        },
    );
    server
        .systems
        .quests
        .today_assignment
        .seed_for_tests(1, states, Vec::new());
    on_enter_world(&server, &player);
    let state = server.systems.quests.today_assignment.state(1, 1).unwrap();
    assert_eq!(state.status, 1);
    assert_eq!(state.active_group_id, 0);
    assert_eq!(state.active_quest_id, 0);
    assert_eq!(state.completed_today, 0);
    assert_eq!(state.day, Some(chrono::Utc::now().date_naive()));
    // Empty/not-yet-reset step 2 comes out as the default snapshot.
    let s2 = server.systems.quests.today_assignment.state(1, 2).unwrap();
    assert_eq!(s2.status, 0);
    assert_eq!(s2.day, Some(chrono::Utc::now().date_naive()));
    let frames = client.drain_untagged();
    for step_id in [1u32, 2, 3, 4] {
        let expected = match step_id {
            1 => changed(1, 0, 0, 1, 1),
            2 => changed(2, 0, 0, 0, 1),
            3 => changed(3, 0, 0, 0, 1),
            _ => changed(4, 0, 0, 0, 1),
        };
        assert!(
            frames.contains(&expected),
            "missing initial snapshot for step {step_id}"
        );
    }
    let _ = preload;
}

/// Persistence of `character_today_assignments` (request 1 / request 2) and the `preload`
/// restore into a fresh manager.
#[tokio::test]
#[ignore = "requires private MySQL3317 via AAEMU_TEST_MYSQL; uses only temporary tables"]
async fn private_mysql_today_assignment_persists_and_preloads() {
    use std::str::FromStr;

    use sqlx::mysql::{MySqlConnectOptions, MySqlPoolOptions};

    let Ok(url) = std::env::var("AAEMU_TEST_MYSQL") else {
        return;
    };
    let options = MySqlConnectOptions::from_str(&url).expect("valid private MySQL URL");
    assert_eq!(
        options.get_port(),
        3317,
        "only private MySQL3317 is allowed"
    );
    let pool = MySqlPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .expect("private MySQL");
    for table in [
        "character_today_assignments",
        "character_today_goal_rewards",
    ] {
        let (_, definition): (String, String) =
            sqlx::query_as(&format!("SHOW CREATE TABLE `{table}`"))
                .fetch_one(&pool)
                .await
                .unwrap();
        sqlx::query(
            &crate::systems::social::achievement_persistence::temporary_shadow_definition(
                &definition,
            ),
        )
        .execute(&pool)
        .await
        .unwrap();
    }

    let mut server = test_server_with(data_with(today_data()));
    server.db = pool.clone();
    let server = std::sync::Arc::new(server);
    server.set_self();
    let server_ref: &crate::server::GameServer = &server;
    let mut client = TestClient::new(server_ref, 1, 1001);
    let player = spawn_player(server_ref, &client, player(), 0x100);
    add_bag_item(server_ref, &player, 0x9001, UNLOCK_ITEM, 1);
    assert!(handle_request(server_ref, &player, 2, 1).await);
    let row: (i64, i64, i64, i64, i64, String) = sqlx::query_as(
        "SELECT CAST(unlocked AS SIGNED), CAST(active_group_id AS SIGNED), \
                CAST(active_quest_id AS SIGNED), CAST(status AS SIGNED), \
                CAST(completed_today AS SIGNED), DATE_FORMAT(day_key, '%Y-%m-%d') \
         FROM character_today_assignments WHERE character_id = 1 AND step_id = 2",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let today = chrono::Utc::now()
        .date_naive()
        .format("%Y-%m-%d")
        .to_string();
    assert_eq!(row, (1, 0, 0, 1, 0, today));

    // A fresh manager (another server process) preloads the persisted state.
    let mut fresh = test_server_with(data_with(today_data()));
    fresh.db = pool.clone();
    preload(&fresh, 1).await;
    let state = fresh.systems.quests.today_assignment.state(1, 2).unwrap();
    assert!(state.unlocked);
    assert_eq!(state.status, 1);
    assert_eq!(state.day, Some(chrono::Utc::now().date_naive()));

    // Request 2 persists the active assignment.
    assert!(handle_request(server_ref, &player, 2, 2).await);
    let active: (i64, i64, i64) = sqlx::query_as(
        "SELECT CAST(active_group_id AS SIGNED), CAST(active_quest_id AS SIGNED), \
                CAST(status AS SIGNED) \
         FROM character_today_assignments WHERE character_id = 1 AND step_id = 2",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(active, (20, 5003, 2));
    let _ = client.drain_untagged();
    pool.close().await;
}
