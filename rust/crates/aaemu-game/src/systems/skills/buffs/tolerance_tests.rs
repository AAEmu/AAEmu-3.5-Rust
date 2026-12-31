//! 3.5 `Buffs.TryAdvanceTolerance`: positional ladder steps, the immunity final step and its
//! replacement buff, timeout reset and empty ladders.

use std::sync::Arc;

use crate::data::GameData;
use crate::models::buff::Buff;
use crate::server::GameServer;
use crate::systems::skills::buffs::{add_buff_by_id, remove_buff};
use crate::systems::skills::data::{BuffTemplate, BuffTolerance};
use crate::systems::skills::state::ToleranceCounter;
use crate::test_support::{spawn_player, test_character, test_server_with, TestClient};
use crate::world::{now_ms, WorldObject};

const BASE: u32 = 70_100;
const FINAL: u32 = 70_101;
const MISSING: u32 = 70_999;
const TAG: u32 = 77_700;
const TOLERANCE: u32 = 991;

fn data(steps: Vec<(u32, u32, u32)>, final_id: u32) -> GameData {
    let mut d = GameData::empty();
    for id in [BASE, FINAL] {
        d.systems.skills.add_buff(BuffTemplate {
            id,
            kind: 1,
            duration: if id == BASE { 10_000 } else { 0 },
            stack_rule: 1,
            ..Default::default()
        });
    }
    d.systems.skills.buff_tags.insert(BASE, vec![TAG]);
    d.systems.skills.buff_game_data.tolerances.insert(
        TAG,
        BuffTolerance {
            id: TOLERANCE,
            buff_tag_id: TAG,
            step_duration: 60,
            final_step_buff_id: final_id,
            character_time_reduction: 0,
            steps,
        },
    );
    d
}

fn fixture(data: GameData) -> (Arc<GameServer>, TestClient, WorldObject) {
    let server = Arc::new(test_server_with(data));
    server.set_self();
    crate::systems::skills::bind(&server);
    let client = TestClient::new(&server, 1, 1);
    let owner = spawn_player(
        &server,
        &client,
        test_character(1, "Tolerance", 100.0, 100.0),
        0x300,
    );
    owner.data().unit.buffs = crate::models::buff::Buffs::default();
    (server, client, WorldObject::from(&owner))
}

fn add(server: &GameServer, owner: &WorldObject, id: u32) {
    add_buff_by_id(server, owner, id, owner, 0);
}

fn has(owner: &WorldObject, id: u32) -> bool {
    owner.with_base_unit(|u| u.buffs().check_buff(id))
}

fn counter(owner: &WorldObject) -> Option<ToleranceCounter> {
    owner
        .with_unit(|u| {
            u.unit()
                .skill_state
                .tolerance_counters
                .get(&TOLERANCE)
                .copied()
        })
        .flatten()
}

fn duration(owner: &WorldObject, id: u32) -> Option<i32> {
    owner.with_base_unit(|u| {
        u.buffs()
            .effect_from_buff_id(id)
            .map(|buff: &Buff| buff.duration)
    })
}

fn seed(owner: &WorldObject, step: (u32, u32, u32), last_step_ms: i64) {
    owner.with_unit(|u| {
        u.unit_mut().skill_state.tolerance_counters.insert(
            TOLERANCE,
            ToleranceCounter {
                tolerance_id: TOLERANCE,
                current_step: step,
                last_step_ms,
            },
        );
    });
}

#[tokio::test]
async fn single_step_ladder_advances_in_place_without_immunity() {
    let (server, _client, owner) = fixture(data(vec![(1, 100, 10)], FINAL));
    let before = now_ms();
    add(&server, &owner, BASE);
    let first = counter(&owner).expect("counter");
    assert_eq!(first.current_step, (1, 100, 10));
    assert!(first.last_step_ms >= before);
    assert_eq!(duration(&owner, BASE), Some(9_000));
    assert!(!has(&owner, FINAL));

    add(&server, &owner, BASE);
    let second = counter(&owner).expect("counter");
    assert_eq!(second.current_step, (1, 100, 10));
    assert!(second.last_step_ms >= first.last_step_ms);
    assert!(has(&owner, BASE));
    assert!(!has(&owner, FINAL), "one row is never an immunity step");
}

#[tokio::test]
async fn multi_step_ladder_walks_the_rows_before_the_immunity_step() {
    let (server, _client, owner) =
        fixture(data(vec![(1, 100, 10), (2, 80, 20), (3, 50, 40)], FINAL));
    add(&server, &owner, BASE);
    assert_eq!(counter(&owner).unwrap().current_step, (1, 100, 10));
    assert_eq!(duration(&owner, BASE), Some(9_000));
    assert!(!has(&owner, FINAL));

    add(&server, &owner, BASE);
    assert_eq!(counter(&owner).unwrap().current_step, (2, 80, 20));
    // The incoming refresh is shorter than the live buff, so REFRESH keeps the old duration.
    assert_eq!(duration(&owner, BASE), Some(9_000));
    assert!(!has(&owner, FINAL));
}

#[tokio::test]
async fn next_ladder_step_applies_its_own_duration_reduction() {
    let steps = [(1, 100, 10), (2, 80, 20), (3, 50, 40)];
    let (server, _client, owner) = fixture(data(steps.to_vec(), FINAL));
    seed(&owner, steps[0], now_ms());
    add(&server, &owner, BASE);
    assert_eq!(counter(&owner).unwrap().current_step, steps[1]);
    assert_eq!(duration(&owner, BASE), Some(8_000));
    assert!(!has(&owner, FINAL));
}

#[tokio::test]
async fn immunity_step_applies_the_final_buff_and_resets_the_ladder() {
    let steps = [(1, 100, 10), (2, 80, 20), (3, 50, 40)];
    let (server, _client, owner) = fixture(data(steps.to_vec(), FINAL));
    seed(&owner, steps[1], now_ms());
    add(&server, &owner, BASE);
    assert!(
        has(&owner, FINAL),
        "final step buff replaces the incoming buff"
    );
    assert!(!has(&owner, BASE));
    let c = counter(&owner).expect("counter reset");
    assert_eq!(c.current_step, steps[0]);
    assert_eq!(c.last_step_ms, i64::MIN);
}

#[tokio::test]
async fn failed_immunity_replacement_lets_the_incoming_buff_apply_with_the_first_step() {
    let steps = [(1, 100, 10), (2, 50, 50)];
    let (server, _client, owner) = fixture(data(steps.to_vec(), MISSING));
    seed(&owner, steps[0], now_ms());
    add(&server, &owner, BASE);
    assert!(
        has(&owner, BASE),
        "missing final template falls back to the incoming buff"
    );
    assert!(!has(&owner, FINAL));
    assert_eq!(duration(&owner, BASE), Some(9_000), "first step reduction");
    let c = counter(&owner).unwrap();
    assert_eq!(c.current_step, steps[0]);
    assert_eq!(c.last_step_ms, i64::MIN);
}

#[tokio::test]
async fn timed_out_ladder_restarts_at_the_first_step_without_immunity() {
    let steps = [(1, 100, 10), (2, 80, 20), (3, 50, 40)];
    let (server, _client, owner) = fixture(data(steps.to_vec(), FINAL));
    seed(&owner, steps[1], now_ms() - 61_000);
    add(&server, &owner, BASE);
    assert!(has(&owner, BASE));
    assert!(!has(&owner, FINAL));
    assert_eq!(duration(&owner, BASE), Some(9_000));
    let c = counter(&owner).unwrap();
    assert_eq!(c.current_step, steps[0]);
    assert!(c.last_step_ms > i64::MIN);
}

#[tokio::test]
async fn existing_final_step_rejects_incoming_buff_even_without_a_counter() {
    let (server, _client, owner) = fixture(data(vec![(1, 100, 0)], FINAL));
    add(&server, &owner, FINAL);
    assert!(has(&owner, FINAL));
    add(&server, &owner, BASE);
    assert!(!has(&owner, BASE));
    assert!(counter(&owner).is_none());
}

#[tokio::test]
async fn empty_ladder_accepts_the_buff_without_a_counter() {
    let (server, _client, owner) = fixture(data(Vec::new(), FINAL));
    add(&server, &owner, BASE);
    assert!(has(&owner, BASE));
    assert!(counter(&owner).is_none());
    assert_eq!(duration(&owner, BASE), Some(10_000));
    assert!(!has(&owner, FINAL));
    remove_buff(&server, &owner, BASE);
    assert!(!has(&owner, BASE));
}
