//! The token-bucket arithmetic of `world::move_guard`, with an explicit clock.

use super::move_guard::*;

#[test]
fn packet_budget_refills_per_connection_without_refilling_distance() {
    use std::time::{Duration, Instant};

    let guard = MoveGuard::default();
    let start = Instant::now();
    assert!(ok(&guard, 0, flat(90.0)));
    for _ in 0..120 {
        assert!(guard.admit_packet(1, start));
    }
    assert!(!guard.admit_packet(1, start));
    assert!(guard.admit_packet(2, start));
    let later = start + Duration::from_secs(1);
    for _ in 0..60 {
        assert!(guard.admit_packet(1, later));
    }
    assert!(!guard.admit_packet(1, later));
    assert!(!ok(&guard, 0, flat(1.0)));
    guard.forget_connection(1);
    assert!(guard.admit_packet(1, later));
}

#[tokio::test]
async fn removing_a_support_keeps_its_children_at_their_world_position() {
    use crate::models::movement::{MoveKind, MoveType, UnitMove};
    use crate::models::slave::Slave;
    use crate::test_support::{spawn_player, test_character, test_server, TestClient};
    use crate::world::{session, Entity, WorldObject};

    let server = test_server();
    let mut client = TestClient::new(&server, 1, 1);
    let player = spawn_player(
        &server,
        &client,
        test_character(1, "Sailor", 103.0, 100.0),
        10,
    );
    let child = WorldObject::from(&player);
    client.conn.active_char = Some(player.clone());
    let world = server.world.world(0).unwrap();
    let hull = Entity::new(20, Slave::new(1, 1));
    hull.data().unit.transform.set_xyz(100.0, 100.0, 100.0);
    world.spawn(&hull, &server.view_ctx());
    world.set_sticky_parent(&child, Some(&WorldObject::from(&hull)));

    let before = world.world_pos_rot(&child);
    assert_eq!(child.transform().parent_obj_id, 20);
    assert!(world.remove_object(20));
    assert_eq!(child.transform().parent_obj_id, 0);
    assert_eq!(child.core().sticky_parent(), 0);
    assert_eq!(world.world_pos_rot(&child), before);
    session::move_unit(
        &server,
        &mut client.conn,
        child.obj_id(),
        MoveType::new(MoveKind::Unit(UnitMove {
            x: 104.0,
            y: 100.0,
            z: 100.0,
            ..Default::default()
        })),
    )
    .await;
    assert_eq!(child.transform().x, 104.0);
}

#[tokio::test]
async fn stale_parent_movement_uses_its_last_world_position() {
    use crate::models::movement::{MoveKind, MoveType, MoveTypeActorFlags, UnitMove};
    use crate::test_support::{spawn_player, test_character, test_server, TestClient};
    use crate::world::{session, WorldObject};

    for (reported_x, accepted) in [(501.0, true), (1000.0, false)] {
        let server = test_server();
        let mut client = TestClient::new(&server, 1, 1);
        let player = spawn_player(
            &server,
            &client,
            test_character(1, "Sailor", 500.0, 100.0),
            10,
        );
        let child = WorldObject::from(&player);
        client.conn.active_char = Some(player.clone());
        let world = server.world.world(0).unwrap();
        record_world_position(&server, &player, &child);
        child.with_transform(|t| {
            t.parent_obj_id = 20;
            t.set_xyz(1.0, 0.0, 1.0);
        });
        session::move_unit(
            &server,
            &mut client.conn,
            child.obj_id(),
            MoveType::new(MoveKind::Unit(UnitMove {
                x: 2.0,
                z: 1.0,
                x2: reported_x,
                y2: 100.0,
                z2: 100.0,
                actor_flags: MoveTypeActorFlags::STANDING_ON_OBJECT,
                gc_id: 20,
                ..Default::default()
            })),
        )
        .await;
        if accepted {
            assert_eq!(child.transform().parent_obj_id, 0);
            assert_eq!(world.world_pos_rot(&child).x, reported_x);
        } else {
            assert_eq!(player.data().pending_teleport, Some((500.0, 100.0, 100.0)));
            assert_ne!(child.transform().x, reported_x);
        }
    }
}

#[tokio::test]
async fn deck_move_checks_the_offset_and_charges_the_scaled_delta() {
    use crate::models::movement::{MoveKind, MoveType, MoveTypeActorFlags, UnitMove};
    use crate::models::slave::Slave;
    use crate::test_support::{spawn_player, test_character, test_server, TestClient};
    use crate::world::{Entity, WorldObject};

    for (before, after, accepted) in [(1.0, 2.0, true), (1.0, 41.0, false), (79.0, 81.0, false)] {
        let server = test_server();
        let client = TestClient::new(&server, 1, 1);
        let player = spawn_player(
            &server,
            &client,
            test_character(1, "Sailor", 103.0, 100.0),
            10,
        );
        let child = WorldObject::from(&player);
        let world = server.world.world(0).unwrap();
        let hull = Entity::new(20, Slave::new(1, 1));
        {
            let mut d = hull.data();
            d.unit.transform.set_xyz(100.0, 100.0, 100.0);
            d.unit.scale = 3.0;
        }
        world.spawn(&hull, &server.view_ctx());
        world.attach_child(&WorldObject::from(&hull), &child);
        child.with_transform(|t| t.set_xyz(before, 0.0, 0.0));
        let move_data = UnitMove {
            x: after,
            actor_flags: MoveTypeActorFlags::STANDING_ON_OBJECT,
            gc_id: 1,
            ..Default::default()
        };
        let movement = MoveType::new(MoveKind::Unit(move_data));
        assert_eq!(
            guard_unit_move(&server, &world, &player, &child, &movement, &move_data),
            accepted
        );
    }
}

const LIMITS: Limits = Limits {
    max_speed: 30.0,
    max_up_speed: 20.0,
    burst_seconds: 3.0,
};
const NO_KICK: KickPolicy = KickPolicy {
    after: 0,
    window_ms: 60_000,
};
const SEED: Seed = Seed {
    teleport_seq: 0,
    instance_id: 0,
};

fn flat(m: f32) -> Cost {
    Cost {
        horizontal: m,
        up: 0.0,
    }
}

fn ok(g: &MoveGuard, now: i64, cost: Cost) -> bool {
    g.check(1, SEED, now, cost, LIMITS, NO_KICK) == Verdict::Ok
}

#[test]
fn a_new_entry_holds_the_full_burst() {
    let g = MoveGuard::default();
    assert!(ok(&g, 0, flat(90.0)));
    let g = MoveGuard::default();
    assert!(!ok(&g, 0, flat(90.5)));
}

#[test]
fn the_budget_refills_with_server_time_and_is_capped() {
    let g = MoveGuard::default();
    assert!(ok(&g, 0, flat(90.0)));
    // Empty: nothing fits.
    assert!(!ok(&g, 0, flat(1.0)));
    // One second later 30 m are back.
    assert!(ok(&g, 1_000, flat(30.0)));
    assert!(!ok(&g, 1_000, flat(1.0)));
    // A long pause does not bank more than the burst.
    assert!(!ok(&g, 1_000_000, flat(90.5)));
    assert!(ok(&g, 2_000_000, flat(90.0)));
}

#[test]
fn burst_then_sustained_speed() {
    let g = MoveGuard::default();
    // 100 ms ticks at 60 m/s (twice the limit): the 90 m burst lasts 3 s, then the speed
    // settles at the limit and the rest is refused.
    let mut accepted = 0.0;
    for tick in 0..100 {
        if ok(&g, tick * 100, flat(6.0)) {
            accepted += 6.0;
        }
    }
    // 10 s of server time: at most burst + 10 s * 30 m/s.
    assert!(accepted <= 90.0 + 300.0 + 6.0, "{accepted}");
    assert!(accepted >= 300.0, "{accepted}");
    // At exactly the limit nothing is ever refused.
    let g = MoveGuard::default();
    for tick in 0..200 {
        assert!(ok(&g, tick * 100, flat(3.0)), "tick {tick}");
    }
}

#[test]
fn the_upward_budget_is_separate_and_falling_is_free() {
    let g = MoveGuard::default();
    let up = |m: f32| Cost {
        horizontal: 0.0,
        up: m,
    };
    // 20 m/s * 3 s.
    assert!(ok(&g, 0, up(60.0)));
    assert!(!ok(&g, 0, up(1.0)));
    // Horizontal movement is unaffected by the empty upward budget.
    assert!(ok(&g, 0, flat(90.0)));
    // Falling never costs: cost_between clamps the height gain at zero.
    let fall = cost_between((0.0, 0.0, 500.0), (0.0, 0.0, 0.0));
    assert_eq!(fall.up, 0.0);
    assert!(ok(&g, 0, fall));
    let climb = cost_between((0.0, 0.0, 0.0), (3.0, 4.0, 2.0));
    assert_eq!((climb.horizontal, climb.up), (5.0, 2.0));
}

#[test]
fn a_refused_move_is_not_charged() {
    let g = MoveGuard::default();
    assert!(!ok(&g, 0, flat(500.0)));
    assert!(ok(&g, 0, flat(90.0)));
}

#[test]
fn a_changed_seed_starts_a_full_budget() {
    let g = MoveGuard::default();
    assert!(ok(&g, 0, flat(90.0)));
    assert!(!ok(&g, 0, flat(30.0)));
    let tp = Seed {
        teleport_seq: 1,
        ..SEED
    };
    assert_eq!(g.check(1, tp, 0, flat(90.0), LIMITS, NO_KICK), Verdict::Ok);
    let moved = Seed {
        instance_id: 5,
        ..tp
    };
    assert_eq!(
        g.check(1, moved, 0, flat(90.0), LIMITS, NO_KICK),
        Verdict::Ok
    );
    // Re-basing (the guard's own correction teleport) keeps the budget.
    let g = MoveGuard::default();
    assert!(ok(&g, 0, flat(90.0)));
    g.rebase(1, tp);
    assert!(matches!(
        g.check(1, tp, 0, flat(30.0), LIMITS, NO_KICK),
        Verdict::Reject(_)
    ));
}

#[test]
fn non_finite_costs_are_violations() {
    let g = MoveGuard::default();
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(!ok(&g, 0, flat(bad)));
        let c = Cost {
            horizontal: 0.0,
            up: bad,
        };
        assert!(!ok(&g, 0, c));
    }
}

#[test]
fn reports_and_corrections_are_rate_limited() {
    let g = MoveGuard::default();
    let reject = |now: i64| match g.check(1, SEED, now, flat(1e6), LIMITS, NO_KICK) {
        Verdict::Reject(r) => r,
        Verdict::Ok => panic!("accepted"),
    };
    let first = reject(0);
    assert_eq!((first.report, first.correct), (Some(0), true));
    let second = reject(500);
    assert_eq!((second.report, second.correct), (None, false));
    let third = reject(1_500);
    assert_eq!((third.report, third.correct), (None, true));
    let later = reject(10_000);
    assert_eq!(later.report, Some(2));
}

#[test]
fn the_kick_threshold_counts_violations_inside_the_window() {
    let g = MoveGuard::default();
    let kick = KickPolicy {
        after: 3,
        window_ms: 10_000,
    };
    let reject = |now: i64| match g.check(1, SEED, now, flat(1e6), LIMITS, kick) {
        Verdict::Reject(r) => r,
        Verdict::Ok => panic!("accepted"),
    };
    assert!(!reject(0).kick);
    assert!(!reject(1_000).kick);
    assert!(reject(2_000).kick);
    // Spread out over more than the window: never reaches the threshold.
    let g2 = MoveGuard::default();
    for i in 0..10 {
        match g2.check(2, SEED, i * 11_000, flat(1e6), LIMITS, kick) {
            Verdict::Reject(r) => assert!(!r.kick),
            Verdict::Ok => panic!("accepted"),
        }
    }
}

#[test]
fn idle_entries_are_pruned() {
    let g = MoveGuard::default();
    for key in 0..300 {
        let _ = g.check(key, SEED, 0, flat(1.0), LIMITS, NO_KICK);
    }
    assert_eq!(g.len(), 300);
    // Much later, a check of one unit drops the idle ones.
    let _ = g.check(0, SEED, 2_000_000, flat(1.0), LIMITS, NO_KICK);
    assert_eq!(g.len(), 1);
}

/// A Tiger Strike leap (20 m over the 400 ms of `skill_controllers` 2278) is a normal move:
/// from the full 90 m burst it passes, and even a bucket drained to 25 m still carries it.
/// Only a budget already spent below the leap's reach refuses it, which is the guard's general
/// rule for any move, so the leap gets no special credit.
#[test]
fn a_tiger_strike_leap_fits_a_normal_budget() {
    let g = MoveGuard::default();
    // 4 accepted steps of 5 m in 400 ms, the way the client moves itself.
    for step in 0..4 {
        assert!(ok(&g, i64::from(step) * 100, flat(5.0)), "step {step}");
    }
    // A 65 m sprint before the leap leaves 25 m of the 3 s burst: the 20 m leap still fits.
    assert!(ok(&g, 2_000, flat(65.0)));
    for step in 0..4 {
        assert!(
            ok(&g, 2_100 + i64::from(step) * 100, flat(5.0)),
            "leap step {step}"
        );
    }
    // At 20 m left a 40 m dash is refused.
    let g = MoveGuard::default();
    assert!(ok(&g, 0, flat(70.0)));
    assert!(!ok(&g, 100, flat(40.0)));
}

#[test]
fn blink_grant_allows_authorized_destination_once_and_rejects_arbitrary_teleport() {
    let g = MoveGuard::default();
    // Drain the normal horizontal budget completely first.
    assert!(ok(&g, 0, flat(90.0)));
    assert!(!ok(&g, 0, flat(15.0)));

    // Grant a server-authorized 15 m blink to (115, 100, 105).
    g.test_grant_blink(1, SEED, 0, LIMITS, (115.0, 100.0, 105.0));

    // A cheater trying to teleport somewhere unrelated is still rejected.
    assert!(matches!(
        g.check_at(
            1,
            SEED,
            180,
            Cost {
                horizontal: 200.0,
                up: 5.0
            },
            LIMITS,
            NO_KICK,
            Some((300.0, 100.0, 105.0)),
        ),
        Verdict::Reject(_)
    ));

    // Landing near the authorized blink target at 180 ms RTT passes once ...
    assert_eq!(
        g.check_at(
            1,
            SEED,
            180,
            Cost {
                horizontal: 15.0,
                up: 5.0
            },
            LIMITS,
            NO_KICK,
            Some((115.2, 100.1, 105.0)),
        ),
        Verdict::Ok
    );
    // ... and the one-shot grant is now consumed, so a second instant jump is refused.
    assert!(matches!(
        g.check_at(
            1,
            SEED,
            180,
            Cost {
                horizontal: 15.0,
                up: 5.0
            },
            LIMITS,
            NO_KICK,
            Some((115.2, 100.1, 105.0)),
        ),
        Verdict::Reject(_)
    ));
}

#[test]
fn impulse_grant_covers_combat_knockback_without_weakening_speed_limit() {
    let g = MoveGuard::default();
    assert!(ok(&g, 0, flat(90.0)));
    assert!(!ok(&g, 0, flat(12.0)));

    // Server issues a 14 m horizontal + 6 m upward knockback impulse.
    g.test_grant_impulse(1, SEED, 0, LIMITS, 14.0, 6.0);
    assert_eq!(
        g.check(
            1,
            SEED,
            150,
            Cost {
                horizontal: 14.0,
                up: 6.0
            },
            LIMITS,
            NO_KICK,
        ),
        Verdict::Ok
    );
    // Once consumed, another unauthorized 20 m burst is still rejected.
    assert!(matches!(
        g.check(1, SEED, 150, flat(20.0), LIMITS, NO_KICK),
        Verdict::Reject(_)
    ));
}
