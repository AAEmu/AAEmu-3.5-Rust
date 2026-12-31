use rand::Rng;

use crate::systems::skills::controllers::{calculate_distance, Vec3};
use crate::world::now_ms;

use super::super::framework::{AiCtx, BehaviorKind};

use super::chase::moves_freely;
use super::npc;
use super::perception::{check_aggression, check_alert};
use super::support::{
    base_move_speed, broadcast_posture, delta_seconds, npc_move_towards, owner_pos,
};

use BehaviorKind as B;

/// 3.5 `RoamLeashRules.ReturnHomeBeyondMetres` (`FarFromHome`).
pub const RETURN_HOME_BEYOND_METRES: f32 = 10.0;
/// 3.5 `RoamTargetRules.ClientRoamingRange(null, null).Max` (the 3.5 compact DB rows have no
/// authored roaming range, so this default applies).
pub const DEFAULT_ROAMING_MAX_DIST: f32 = 6.0;
/// 3.5 `RoamLeashRules.Enabled` (`AAEMU_ZONE_ROAM_LEASH`).
fn roam_leash_enabled() -> bool {
    std::env::var("AAEMU_ZONE_ROAM_LEASH").as_deref() != Ok("0")
}

/// 3.5 `RoamTargetRules.ClientRoamingRange`: `(max(1, min ?? 1), max(lo + 1, max ?? 6))`.
pub fn client_roaming_range(min: Option<f32>, max: Option<f32>) -> (f32, f32) {
    let lo = 1.0f32.max(min.unwrap_or(1.0));
    let hi = (lo + 1.0f32).max(max.unwrap_or(6.0));
    (lo, hi)
}

/// 3.5 `RoamTargetRules.ClientRoamingOffset` (one horizontal axis).
pub fn client_roaming_offset(rng: &mut impl Rng, min: f32, max: f32) -> f32 {
    let d = (rng.gen::<f32>() - 0.5) * (max - min);
    if d < 0.0 {
        d - min
    } else {
        d + min
    }
}

/// 3.5 `RoamPipeRules.RoamPreDelay` (ms).
pub fn roam_pre_delay(rng: &mut impl Rng) -> i64 {
    if rng.gen::<f64>() <= 0.70 {
        rng.gen_range(500..2_000)
    } else {
        rng.gen_range(5_000..6_000)
    }
}

/// 3.5 `RoamPipeRules.AiTickMs(nearestPlayerMetres)`.
pub fn ai_tick_ms(nearest_player_metres: f32) -> i64 {
    match nearest_player_metres {
        d if d < 30.0 => 100,
        d if d < 50.0 => 200,
        d if d < 75.0 => 300,
        d if d < 90.0 => 500,
        _ => 900,
    }
}

/// 3.5 `RoamPipeRules.RoamTimeoutMs`.
pub fn roam_timeout_ms(rng: &mut impl Rng, client_min_dist: f32) -> i64 {
    let min = 2_000i64.max((client_min_dist / 2.0 * 1_000.0) as i64);
    if min >= 6_000 {
        6_000
    } else {
        rng.gen_range(min..6_000)
    }
}

/// 3.5 `RoamPipeRules.TimeoutTicks`.
pub fn timeout_ticks(ms: i64, tick_ms: i64) -> i64 {
    ((ms + tick_ms - 1) / tick_ms).max(1)
}

/// 3.5 `RoamPipeRules.RoamPipeTiming` (`(CutMs, NextLegMs)`).
pub fn roam_pipe_timing(
    rng: &mut impl Rng,
    nearest_player_metres: f32,
    client_min_dist: f32,
) -> (i64, i64) {
    const ROAM_PIPE_INSTANT_GOALS: i64 = 7;
    let tick_ms = ai_tick_ms(nearest_player_metres);
    let timeout = timeout_ticks(roam_timeout_ms(rng, client_min_dist), tick_ms);
    let pre_delay = timeout_ticks(roam_pre_delay(rng), tick_ms);
    (
        (timeout + 1) * tick_ms,
        (ROAM_PIPE_INSTANT_GOALS + timeout + pre_delay) * tick_ms,
    )
}

/// Nearest living player's horizontal distance to the NPC (∞ when none), as in
/// `RoamPipeRules.AiTickMsForNpc`.
fn nearest_player_metres(c: &AiCtx<'_>) -> f32 {
    let pos = owner_pos(c);
    c.server
        .world
        .world_of(&c.obj)
        .map(|w| {
            w.players_around(c.obj.clone())
                .into_iter()
                .filter(|p| {
                    let d = p.data();
                    d.is_online && d.unit.hp > 0 && !d.unit.is_dead()
                })
                .map(|p| {
                    let t = p.data().unit.transform;
                    (t.x - pos.x).hypot(t.y - pos.y)
                })
                .fold(f32::INFINITY, f32::min)
        })
        .unwrap_or(f32::INFINITY)
}

fn client_roam_targets_enabled() -> bool {
    std::env::var("AAEMU_ZONE_CLIENT_ROAM_TARGETS").as_deref() != Ok("0")
}

/// 3.5 `RoamEligibilityRules.ShouldRoam` (rooted / stunned / sleeping / fastened roaming NPCs
/// stay put when `AAEMU_ZONE_IMMOBILE_IDLE != "0"`).
pub(super) fn should_roam(c: &AiCtx<'_>) -> bool {
    if std::env::var("AAEMU_ZONE_IMMOBILE_IDLE").as_deref() == Ok("0") {
        return true;
    }
    !c.ai.kind.is_roaming_family() || !npc::is_rooted(c.server, &c.obj)
}

/// 3.5 `RoamLeashRules.IsBeyondLeash` + `ShouldReturnHome`: horizontal distance from the NPC's
/// home beyond `ResolveRange.Max + ReturnHomeBeyondMetres` switches the NPC to ReturnState.
pub(super) fn should_return_home(c: &AiCtx<'_>) -> bool {
    roam_leash_enabled()
        && c.ai.kind.is_roaming_family()
        && is_beyond_leash(c.ai.home_position, owner_pos(c), leash_limit())
}

pub(super) fn leash_limit() -> f32 {
    DEFAULT_ROAMING_MAX_DIST + RETURN_HOME_BEYOND_METRES
}

pub(super) fn is_beyond_leash(home: Vec3, pos: Vec3, limit: f32) -> bool {
    let dx = pos.x - home.x;
    let dy = pos.y - home.y;
    dx * dx + dy * dy > limit * limit
}

pub(super) fn roaming_tick(c: &mut AiCtx<'_>, k: BehaviorKind, delta_ms: i64) {
    if !c.st(k).enter {
        return;
    }
    if should_return_home(c) {
        c.go_to_return();
        return;
    }
    if !should_roam(c) {
        return;
    }
    if !check_aggression(c, k) {
        check_alert(c, k);
    }
    // A group follower that already left Roaming (combat / alert) must not move here; ordinary
    // NPCs keep the original control flow (no early return outside the feature).
    if crate::systems::npcs::npc::group::is_follower(&c.npc) && c.ai.current_behavior() != Some(k) {
        return;
    }
    // A group follower never roams on its own: it follows its move leader's formation point
    // (1.2 `roaming.UpdateRoaming`).
    if super::group::follower_tick(c, delta_ms) {
        return;
    }
    let zero = |v: Vec3| v.x == 0.0 && v.y == 0.0 && v.z == 0.0;
    if zero(c.st(k).roam_target) && now_ms() > c.st(k).next_roaming {
        match choose_roaming_position(c) {
            Some(next) => {
                c.st(k).roam_target = next;
                broadcast_posture(c, false);
            }
            // Walled in: skip this roam cycle (deviation from the C#, see PORTING.md).
            None => {
                let (_, next) = roam_pipe_timing(
                    &mut rand::thread_rng(),
                    nearest_player_metres(c),
                    client_roaming_range(None, None).0,
                );
                c.st(k).next_roaming = now_ms() + next;
            }
        }
    }
    let target = c.st(k).roam_target;
    if zero(target) {
        return;
    }
    let mut move_speed = npc::real_movement_speed(&c.obj, f64::from(base_move_speed(c)));
    let move_flags = npc::real_movement_flags(move_speed);
    move_speed *= delta_seconds(delta_ms);
    npc_move_towards(c, target, move_speed as f32, move_flags, 1.0);
    let dist = calculate_distance(owner_pos(c), target, false);
    if dist < super::roam_movement::ROAM_GOAL_ARRIVAL_METRES {
        npc::stop_movement(c.server, &c.npc);
        let nearest = nearest_player_metres(c);
        let s = c.st(k);
        s.roam_target = Vec3::default();
        let (_, next) = roam_pipe_timing(
            &mut rand::thread_rng(),
            nearest,
            client_roaming_range(None, None).0,
        );
        s.next_roaming = now_ms() + next;
        broadcast_posture(c, true);
    }
}

/// How far in front of a wall a shortened walk stops (m).
const WALL_MARGIN: f32 = 0.6;
/// A shortened roam walk must still be at least this long (m); roaming ends below 1 m.
const MIN_SHORT_WALK: f32 = 1.5;
/// Roam targets tried before the move is shortened or the cycle skipped
/// (3.5 `RoamMovementRules.RoamTargetAttempts`).
const ROAM_CANDIDATES: usize = super::roam_movement::ROAM_TARGET_ATTEMPTS;

/// The horizontal distance to the first wall on the straight walk from the NPC to `to`, or
/// `None` when the way is clear, the NPC moves freely (flyers, swimmers) or the collision
/// service is off (the C# straight walk). The check runs once per chosen target / route
/// segment, not per movement step.
pub(super) fn wall_ahead(c: &AiCtx<'_>, to: Vec3) -> Option<f32> {
    if moves_freely(c) {
        return None;
    }
    let from = owner_pos(c);
    super::collision::walk::wall_distance(
        c.server,
        c.obj.transform().instance_id,
        [from.x, from.y, from.z],
        [to.x, to.y, to.z],
    )
    .flatten()
}

/// `calc_next_roaming_position` that never picks a target behind a wall: a few random
/// candidates, else the walk to the farthest one cut short before its wall, else `None`
/// (skip this roam cycle). Without the collision service the first candidate is taken, as in
/// the C#.
pub(super) fn choose_roaming_position(c: &AiCtx<'_>) -> Option<Vec3> {
    let mut best: Option<(f32, Vec3)> = None;
    for _ in 0..ROAM_CANDIDATES {
        let cand = calc_next_roaming_position(c);
        let Some(wall) = wall_ahead(c, cand) else {
            return Some(cand);
        };
        if best.is_none_or(|(d, _)| wall > d) {
            best = Some((wall, cand));
        }
    }
    let (wall, cand) = best?;
    let from = owner_pos(c);
    let stop = wall - WALL_MARGIN;
    let total = calculate_distance(from, cand, false);
    if stop < MIN_SHORT_WALK || total <= 0.0 {
        return None;
    }
    let f = stop / total;
    let (x, y) = (
        from.x + (cand.x - from.x) * f,
        from.y + (cand.y - from.y) * f,
    );
    let (can_fly, spawner_z, zone) = {
        let n = c.npc.data();
        (n.can_fly, n.spawner_z, n.unit.transform.zone_id)
    };
    let z = npc::reference_height_in(
        c.server,
        c.obj.transform().instance_id,
        Some(crate::systems::npcs::heightmap::ReferenceHeightAi {
            can_fly,
            hold_or_idle: false,
            spawner_z,
            world_z: from.z,
        }),
        x,
        y,
        from.z,
        zone,
    );
    Some(Vec3::new(x, y, z))
}

/// `AiUtils.CalcNextRoamingPosition(ai)` (taken from x2ai.lua).
pub fn calc_next_roaming_position(c: &AiCtx<'_>) -> Vec3 {
    let (min, max) = client_roaming_range(None, None); // 3.5 compact DB has no authored roaming rows
    let idle = c.ai.idle_position;
    let mut rng = rand::thread_rng();
    let (x, y) = if client_roam_targets_enabled() {
        (
            idle.x + client_roaming_offset(&mut rng, min, max),
            idle.y + client_roaming_offset(&mut rng, min, max),
        )
    } else {
        let angle = rng.gen::<f32>() * std::f32::consts::PI * 2.0;
        let dist = min + rng.gen::<f32>() * (max - min);
        (idle.x + angle.cos() * dist, idle.y + angle.sin() * dist)
    };
    // Get terrain height at new position
    let (can_fly, spawner_z, zone) = {
        let n = c.npc.data();
        (n.can_fly, n.spawner_z, n.unit.transform.zone_id)
    };
    let z = npc::reference_height_in(
        c.server,
        c.obj.transform().instance_id,
        Some(crate::systems::npcs::heightmap::ReferenceHeightAi {
            can_fly,
            hold_or_idle: matches!(c.ai.current_behavior(), Some(B::HoldPosition | B::Idle)),
            spawner_z,
            world_z: owner_pos(c).z,
        }),
        x,
        y,
        idle.z,
        zone,
    );
    Vec3::new(x, y, z)
}

#[cfg(test)]
mod roam_leash_tests {
    use crate::data::GameData;
    use crate::models::npc::Npc;
    use crate::server::GameServer;
    use crate::systems::ai::framework::{AiCtx, AiKind, BehaviorKind, NpcAi};
    use crate::systems::npcs::npc::data::NpcTemplate;
    use crate::systems::skills::controllers::Vec3;
    use crate::test_support::test_server_with;
    use crate::world::{Entity, NpcRef, WorldObject};

    use super::*;

    fn fixture(kind: AiKind, x: f32) -> (GameServer, NpcRef, NpcAi) {
        let mut data = GameData::empty();
        data.systems
            .skills
            .add_buff(crate::systems::skills::data::BuffTemplate {
                id: 900_001,
                root: true,
                ..Default::default()
            });
        data.systems.npcs.npc.templates.insert(
            1,
            NpcTemplate {
                id: 1,
                ..NpcTemplate::default()
            },
        );
        let server = test_server_with(data);
        let mut n = Npc::new(1);
        n.unit.hp = 1000;
        n.unit.max_hp = 1000;
        n.unit.transform.set_xyz(x, 100.0, 100.0);
        let npc = Entity::new(0x300, n);
        server
            .world
            .world(0)
            .unwrap()
            .spawn(&npc, &server.view_ctx());
        let mut ai = NpcAi::new(kind, &npc);
        ai.home_position = Vec3::new(100.0, 100.0, 100.0);
        ai.idle_position = ai.home_position;
        (server, npc, ai)
    }

    #[test]
    fn leash_limit_is_roam_max_plus_return_home_beyond() {
        assert_eq!(leash_limit(), 16.0);
        assert!(!is_beyond_leash(
            Vec3::new(100.0, 100.0, 0.0),
            Vec3::new(116.0, 100.0, 0.0),
            leash_limit()
        ));
        assert!(is_beyond_leash(
            Vec3::new(100.0, 100.0, 0.0),
            Vec3::new(100.0, 117.0, 0.0),
            leash_limit()
        ));
    }

    #[tokio::test]
    async fn roaming_beyond_leash_enters_return_state() {
        assert!(std::env::var("AAEMU_ZONE_ROAM_LEASH").as_deref() != Ok("0"));
        let (server, npc, mut ai) = fixture(AiKind::Roaming, 120.0);
        let mut c = AiCtx {
            server: &server,
            npc: npc.clone(),
            obj: WorldObject::from(&npc),
            ai: &mut ai,
        };
        c.set_current_kind(BehaviorKind::Roaming);
        assert!(should_return_home(&c));
        roaming_tick(&mut c, BehaviorKind::Roaming, 100);
        assert_eq!(c.ai.current_behavior(), Some(BehaviorKind::ReturnState));
        assert_eq!(c.st(BehaviorKind::Roaming).roam_target, Vec3::default());
    }

    #[tokio::test]
    async fn roaming_inside_leash_and_non_roaming_families_stay() {
        let (server, npc, mut ai) = fixture(AiKind::Roaming, 110.0);
        let mut c = AiCtx {
            server: &server,
            npc: npc.clone(),
            obj: WorldObject::from(&npc),
            ai: &mut ai,
        };
        c.set_current_kind(BehaviorKind::Roaming);
        assert!(!should_return_home(&c));
        roaming_tick(&mut c, BehaviorKind::Roaming, 100);
        assert_eq!(c.ai.current_behavior(), Some(BehaviorKind::Roaming));

        let (server2, npc2, mut ai2) = fixture(AiKind::HoldPosition, 130.0);
        let c2 = AiCtx {
            server: &server2,
            npc: npc2.clone(),
            obj: WorldObject::from(&npc2),
            ai: &mut ai2,
        };
        assert!(!should_return_home(&c2));
    }

    #[test]
    fn client_roaming_range_and_offset_match_csharp() {
        use rand::{rngs::StdRng, SeedableRng};

        assert_eq!(client_roaming_range(None, None), (1.0, 6.0));
        assert_eq!(client_roaming_range(None, Some(3.0)), (1.0, 3.0));
        assert_eq!(client_roaming_range(Some(4.0), Some(2.0)), (4.0, 5.0));
        assert_eq!(client_roaming_range(Some(-2.0), Some(0.0)), (1.0, 2.0));

        let mut rng = StdRng::seed_from_u64(42);
        let (min, max) = client_roaming_range(None, None);
        let mut neg = false;
        let mut pos = false;
        for _ in 0..10_000 {
            let d = client_roaming_offset(&mut rng, min, max);
            let mag = d.abs();
            assert!((1.0..=6.0).contains(&mag), "offset out of range: {d}");
            neg |= d < 0.0;
            pos |= d > 0.0;
        }
        assert!(neg && pos);
    }

    #[test]
    fn roam_pre_delay_and_ai_tick_ms_match_csharp() {
        use rand::{rngs::StdRng, SeedableRng};

        let mut rng = StdRng::seed_from_u64(7);
        for _ in 0..10_000 {
            let d = roam_pre_delay(&mut rng);
            assert!(
                (500..2_000).contains(&d) || (5_000..6_000).contains(&d),
                "{d}"
            );
        }
        assert_eq!(ai_tick_ms(29.9), 100);
        assert_eq!(ai_tick_ms(30.0), 200);
        assert_eq!(ai_tick_ms(49.9), 200);
        assert_eq!(ai_tick_ms(50.0), 300);
        assert_eq!(ai_tick_ms(74.9), 300);
        assert_eq!(ai_tick_ms(75.0), 500);
        assert_eq!(ai_tick_ms(90.0), 900);
        assert_eq!(ai_tick_ms(500.0), 900);
    }

    #[test]
    fn roam_pipe_timing_matches_csharp_formula() {
        use rand::{rngs::StdRng, SeedableRng};

        assert_eq!(timeout_ticks(1, 100), 1);
        assert_eq!(timeout_ticks(100, 100), 1);
        assert_eq!(timeout_ticks(101, 100), 2);
        let mut rng = StdRng::seed_from_u64(99);
        for nearest in [10.0, 40.0, 60.0, 80.0, 200.0] {
            let tick = ai_tick_ms(nearest);
            let (cut, next) = roam_pipe_timing(&mut rng, nearest, 1.0);
            assert_eq!(cut % tick, 0);
            assert_eq!(next % tick, 0);
            assert!(next > cut, "nearest={nearest}, cut={cut}, next={next}");
            assert!(cut >= 2 * tick && next >= 8 * tick);
        }
    }

    #[tokio::test]
    async fn calc_next_roaming_position_stays_in_the_authored_per_axis_range() {
        assert!(std::env::var("AAEMU_ZONE_CLIENT_ROAM_TARGETS").as_deref() != Ok("0"));
        let (server, npc, mut ai) = fixture(AiKind::Roaming, 100.0);
        ai.idle_position = Vec3::new(200.0, 300.0, 100.0);
        let c = AiCtx {
            server: &server,
            npc: npc.clone(),
            obj: WorldObject::from(&npc),
            ai: &mut ai,
        };
        for _ in 0..200 {
            let p = calc_next_roaming_position(&c);
            let dx = (p.x - 200.0).abs();
            let dy = (p.y - 300.0).abs();
            assert!((1.0..=6.0).contains(&dx), "dx {dx}");
            assert!((1.0..=6.0).contains(&dy), "dy {dy}");
        }
    }

    #[tokio::test]
    async fn rooted_roaming_npc_does_not_pick_a_roam_target() {
        use crate::data::skills::{BuffKind, BuffTemplate as DataBuffTemplate};
        use crate::models::buff::Buff;
        use crate::models::buff::SkillCaster;
        use crate::world::now_ms;

        assert!(std::env::var("AAEMU_ZONE_IMMOBILE_IDLE").as_deref() != Ok("0"));
        let (server, npc, mut ai) = fixture(AiKind::Roaming, 100.0);
        npc.data().unit.buffs.effects.push(Buff::new(
            DataBuffTemplate::simple(900_001, BuffKind::Good),
            SkillCaster::default(),
            None,
            now_ms(),
        ));
        let mut c = AiCtx {
            server: &server,
            npc: npc.clone(),
            obj: WorldObject::from(&npc),
            ai: &mut ai,
        };
        c.set_current_kind(BehaviorKind::Roaming);
        assert!(!should_roam(&c));
        roaming_tick(&mut c, BehaviorKind::Roaming, 100);
        assert_eq!(c.st(BehaviorKind::Roaming).roam_target, Vec3::default());
        assert_eq!(c.ai.current_behavior(), Some(BehaviorKind::Roaming));
    }

    #[test]
    fn roaming_families_match_csharp_enum_set() {
        assert!(AiKind::Roaming.is_roaming_family());
        assert!(AiKind::ArcherRoaming.is_roaming_family());
        assert!(AiKind::BigMonsterRoaming.is_roaming_family());
        assert!(AiKind::WildBoarRoaming.is_roaming_family());
        assert!(!AiKind::HoldPosition.is_roaming_family());
        assert!(!AiKind::AlmightyNpc.is_roaming_family());
    }
}
