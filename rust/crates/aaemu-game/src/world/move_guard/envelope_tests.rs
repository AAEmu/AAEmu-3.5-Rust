use super::{envelope, *};
use crate::data::skills::{BuffKind, BuffTemplate};
use crate::data::GameData;
use crate::models::buff::{Buff, SkillCaster};
use crate::models::movement::GameStanceType;
use crate::models::unit::UnitBase;
use crate::systems::ai::data::{ActorModel, GameStance};
use crate::systems::npcs::heightmap::{
    HeightmapConfig, HeightmapWorlds, WorldHeightmap, CELL_HMAP_RESOLUTION,
};
use crate::test_support::{test_server_with, TEST_ZONE};

use std::collections::HashMap;
use std::sync::Arc;

const LIMITS: Limits = Limits {
    max_speed: 30.0,
    max_up_speed: 30.0,
    burst_seconds: 3.0,
};
const KICK: KickPolicy = KickPolicy {
    after: 0,
    window_ms: 60_000,
};
const SEED: Seed = Seed {
    teleport_seq: 0,
    instance_id: 0,
};

fn server() -> GameServer {
    let mut data = GameData::empty();
    data.systems.ai.ai.actor_models.insert(
        42,
        Arc::new(ActorModel {
            stances: vec![(
                GameStanceType::RELAXED,
                GameStance {
                    id: 1,
                    stance_id: GameStanceType::RELAXED,
                    actor_model_id: 42,
                    ai_move_speed_run: 9.0,
                    ai_move_speed_slow: 1.0,
                    ai_move_speed_sprint: 9.0,
                    ai_move_speed_walk: 2.0,
                    height_collider: 1.0,
                    height_pivot: 0.0,
                    normal_speed: 2.0,
                    max_speed: 9.0,
                    size: [0.0; 3],
                    model_offset: [0.0; 3],
                    view_offset: [0.0; 3],
                    use_capsule: false,
                },
            )],
            ..ActorModel::default()
        }),
    );
    data.skills.gliding_fast_speeds.insert(100, 16.0);
    let server = test_server_with(data);
    let map = WorldHeightmap::with_size(0, "main_world", 2, 2, 10.0);
    assert!(map.insert_cell(
        0,
        0,
        vec![1200; (CELL_HMAP_RESOLUTION * CELL_HMAP_RESOLUTION) as usize]
    ));
    server
        .systems
        .npcs
        .heightmaps
        .install(Arc::new(HeightmapWorlds::from_parts(
            Arc::new(crate::data::client_files::ClientFileManager::new()),
            vec![map],
            HashMap::from([(TEST_ZONE, 0)]),
            HeightmapConfig {
                heightmaps_enable: true,
                ..Default::default()
            },
        )));
    server
}

fn step(
    server: &GameServer,
    guard: &MoveGuard,
    pace: envelope::Pace,
    now: i64,
    from: (f32, f32, f32),
    to: (f32, f32, f32),
) -> (Verdict, Option<envelope::Report>) {
    let world = server.world.world(0).unwrap();
    let before = PositionAndRotation::new(from.0, from.1, from.2, 0.0, 0.0, 0.0);
    let sample = envelope::Sample::measure(
        server,
        &world,
        pace,
        before,
        to,
        false,
        (
            LIMITS.max_speed,
            server.config.world.move_guard_enforce_envelope,
        ),
    );
    guard.check_with_envelope(
        1,
        SEED,
        now,
        cost_between(from, to),
        LIMITS,
        KICK,
        Some(to),
        Some(sample),
    )
}

#[tokio::test]
async fn honest_run_mount_glider_and_fall_do_not_report() {
    let server = server();
    let mut unit = UnitBase::default();
    let movement = UnitMove::default();
    let run = envelope::Pace::unit(&server, &unit, false, &movement, 0);
    unit.model_id = 42;
    let mount = envelope::Pace::unit(&server, &unit, true, &movement, 0);
    assert_eq!(mount.speed, 9.0);

    unit.model_id = 0;
    unit.skill_state.airborne = true;
    unit.buffs.effects.push(Buff::new(
        BuffTemplate::simple(100, BuffKind::Good),
        SkillCaster::default(),
        None,
        0,
    ));
    let glide = envelope::Pace::unit(&server, &unit, false, &movement, 0);
    assert_eq!(glide.speed, 16.0);

    for (pace, speed, vertical) in [
        (run, 5.4, 0.0),
        (mount, 9.0, 0.0),
        (glide, 16.0, -4.0),
        (run, 5.4, -9.0),
    ] {
        let guard = MoveGuard::default();
        let mut from = (50.0, 50.0, 300.0);
        let mut now = 0;
        for dt in [20, 250, 40, 90].into_iter().cycle().take(40) {
            // Packets can bunch up even though the client moves a fixed distance per tick.
            let to = (from.0 + speed * 0.1, from.1, from.2 + vertical * 0.1);
            let (verdict, report) = step(&server, &guard, pace, now, from, to);
            assert_eq!(verdict, Verdict::Ok);
            assert!(report.is_none(), "{report:?}");
            from = to;
            now += dt;
        }
    }
}

#[tokio::test]
async fn audit_rate_limits_speed_climb_and_terrain_violations_without_refusing_moves() {
    let server = server();
    let pace = envelope::Pace::unit(
        &server,
        &UnitBase::default(),
        false,
        &UnitMove::default(),
        0,
    );
    for (dx, dz, start_z) in [(1.08, 0.0, 130.0), (0.0, 0.4, 130.0), (0.0, 0.0, 105.0)] {
        let guard = MoveGuard::default();
        let mut from = (50.0, 50.0, start_z);
        let mut reports = 0;
        for now in (0..5_000).step_by(100) {
            let to = (from.0 + dx, from.1, from.2 + dz);
            let (verdict, report) = step(&server, &guard, pace, now, from, to);
            assert_eq!(verdict, Verdict::Ok);
            reports += usize::from(report.is_some());
            from = to;
        }
        assert_eq!(reports, 1, "dx {dx}, dz {dz}, start_z {start_z}");
    }
}

#[tokio::test]
async fn enforcement_refuses_a_tight_violation_and_an_impulse_covers_one_displacement() {
    let server = server();
    let pace = envelope::Pace::unit(
        &server,
        &UnitBase::default(),
        false,
        &UnitMove::default(),
        0,
    );
    server
        .config
        .update(|c| c.world.move_guard_enforce_envelope = true);
    let guard = MoveGuard::default();
    let from = (50.0, 50.0, 125.0);
    let to = (60.0, 50.0, 130.0);
    guard.test_grant_impulse(1, SEED, 0, LIMITS, 8.0, 4.0);
    let (verdict, report) = step(&server, &guard, pace, 0, from, to);
    assert_eq!(verdict, Verdict::Ok);
    assert!(report.is_none());
    let (verdict, report) = step(&server, &guard, pace, 50, to, (70.0, 50.0, 135.0));
    assert!(matches!(
        verdict,
        Verdict::Reject(Rejection { correct: true, .. })
    ));
    assert!(report.is_some());

    let guard = MoveGuard::default();
    let climbed = (50.0, 50.0, 128.8);
    assert_eq!(step(&server, &guard, pace, 0, from, climbed).0, Verdict::Ok);
    assert!(matches!(
        step(&server, &guard, pace, 50, climbed, (50.0, 50.0, 100.0)).0,
        Verdict::Reject(_)
    ));
    assert!(matches!(
        step(&server, &guard, pace, 100, climbed, (50.0, 50.0, 130.0)).0,
        Verdict::Reject(_)
    ));
}
