//! `latency`: high-ping (150-200 ms RTT) player feel benchmark (no GM required).
//!
//! Measures the exact pain points experienced by overseas / high-latency players:
//! 1. **Idle vs Combat Ping RTT (`latency.idle_ping_rtt` vs `latency.combat_ping_rtt`)**:
//!    Sends a `PingPacket` 5 ms after `CSStartSkillPacket`. A server that sleeps synchronously
//!    in `CSStartSkillPacket::handle` head-of-line blocks the connection and adds +100 ms to
//!    combat Ping RTT.
//! 2. **Skill Response Time (`latency.skill_response`)**:
//!    Measures wall-clock time from `CSStartSkillPacket` send to `SCSkillStarted`/`SCSkillFired`/
//!    `SCPlotEvent` receipt.
//! 3. **Rapid GCD Chaining / Spell Queue (`latency.gcd_chain`)**:
//!    Presses Triple Slash (`18132`, 500 ms GCD) 10 times in rapid succession, sending each
//!    follow-up 200 ms early (simulating a 180 ms ping player pressing on client GCD unlock).
//!    Reports accepted casts, rejected (`COOLDOWN_TIME` / `skill_on_casting`) casts, and effective
//!    casts/min.
//! 4. **Moving-Target Edge-Range Cast (`latency.moving_range`)**:
//!    Stands 4.8 m from the target (0.8 m past melee 4.0 m max range, representing target motion
//!    during 180 ms RTT) and tests whether the cast lands cleanly instead of failing `TOO_FAR_RANGE`.
//! 5. **Jittery Movement Stability (`latency.jitter_move`)**:
//!    Walks continuously under network jitter and counts any false `SCTeleportUnitPacket`
//!    rubberband corrections.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use aaemu_game::opcodes::{pp, sc};
use anyhow::Context;

use super::{BotConfig, Runner, StepResult};
use crate::game::{
    split_game_batch, GameClient, GameState, Packet, UnitInfo, LEVEL_COMPRESSED, LEVEL_PROXY,
};
use crate::record::Dir;

/// Nuian Battlerage starter skill: Triple Slash (plot-only, 500 ms custom GCD, 4 m melee range).
const TRIPLE_SLASH: u32 = 18_132;

/// `skill_obstacle`: the server found terrain or an object between the caster and the target.
const SKILL_OBSTACLE: u8 = 12;

/// Refusals that say this target cannot be used any more: it died or despawned, or the bot,
/// which has no terrain data, stands where it cannot see it.
fn target_unusable(code: u8) -> bool {
    matches!(code, 4 | 5 | 9 | SKILL_OBSTACLE)
}

fn dist2d(a: (f32, f32, f32), b: (f32, f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// Calls `f` for `p` directly, or for every unpacked inner packet when `p` is a
/// `LEVEL_COMPRESSED` (`DD04`) batch (which is how `SCPlotEventPacket` and combat bursts arrive).
fn for_each_packet(p: &Packet, mut f: impl FnMut(&Packet)) {
    if p.level == LEVEL_COMPRESSED {
        if let Ok(inner) = split_game_batch(Dir::S2C, p.opcode, &p.body) {
            for pkt in &inner {
                f(pkt);
            }
        }
    } else {
        f(p);
    }
}

fn is_own_skill_event(p: &Packet, skill_id: u32, caster: u32) -> Option<u8> {
    let mut found = None;
    for_each_packet(p, |pkt| {
        if found.is_some() {
            return;
        }
        if pkt.is_sc(sc::SCSkillFiredPacket) {
            if super::own_skill_response(pkt, skill_id, caster) {
                found = Some(0);
            }
        } else if pkt.is_sc(sc::SCSkillStartedPacket) {
            let mut s = pkt.stream();
            if s.read_u32().ok() == Some(skill_id)
                && s.read_u16().is_ok()
                && s.read_u8().is_ok()
                && s.read_bc().ok() == Some(caster)
            {
                found = Some(super::skill_response_result(pkt).unwrap_or(0));
            }
        } else if pkt.is_sc(sc::SCPlotEventPacket) {
            // Plot-only skills (like Triple Slash 18132) announce execution via SCPlotEventPacket:
            // tl(u16) + event_id(u32) + skill_id(u32) + PlotObject::Unit(1u8, caster_obj_id:bc).
            let mut s = pkt.stream();
            if s.read_u16().is_ok()
                && s.read_u32().is_ok()
                && s.read_u32().ok() == Some(skill_id)
                && s.read_u8().ok() == Some(1)
                && s.read_bc().ok() == Some(caster)
            {
                found = Some(0);
            }
        }
    });
    found
}

fn note_unit_death(p: &Packet, dead: &mut HashSet<u32>) {
    for_each_packet(p, |pkt| {
        if pkt.is_sc(sc::SCUnitDeathPacket) {
            if let Ok(obj_id) = pkt.stream().read_bc() {
                dead.insert(obj_id);
            }
        }
    });
}

fn pick_alive_npc(
    state: &GameState,
    template_id: u32,
    dead: &HashSet<u32>,
    exclude: Option<u32>,
) -> Option<UnitInfo> {
    let start = state.self_pos;
    state
        .units
        .values()
        .filter(|u| {
            u.unit_type == 1
                && u.id == template_id
                && !dead.contains(&u.obj_id)
                && !state.dead_units.contains(&u.obj_id)
                && state
                    .unit_points
                    .get(&u.obj_id)
                    .is_none_or(|&(hp, _)| hp > 0)
        })
        .min_by(|a, b| {
            (Some(a.obj_id) == exclude)
                .cmp(&(Some(b.obj_id) == exclude))
                .then_with(|| dist2d(start, a.pos).total_cmp(&dist2d(start, b.pos)))
                .then_with(|| a.obj_id.cmp(&b.obj_id))
        })
        .cloned()
}

#[cfg(test)]
#[test]
fn nearest_live_target_wins_and_rotation_prefers_a_fresh_target() {
    let mut state = GameState::default();
    for (id, x) in [(1, 150.0), (2, 10.0), (3, 2.0), (4, 4.0)] {
        state.units.insert(
            id,
            UnitInfo {
                obj_id: id,
                name: String::new(),
                unit_type: 1,
                id: 3492,
                pos: (x, 0.0, 0.0),
                tl_id: 0,
            },
        );
    }
    state.dead_units.insert(3);
    state.unit_points.insert(4, (0, 100));
    let dead = HashSet::new();
    assert_eq!(pick_alive_npc(&state, 3492, &dead, None).unwrap().obj_id, 2);
    assert_eq!(
        pick_alive_npc(&state, 3492, &dead, Some(2)).unwrap().obj_id,
        1
    );
}

const APPROACH_RUN_SPEED: f32 = 4.0;

#[cfg(test)]
#[test]
fn long_approaches_budget_wall_time_at_running_pace() {
    assert_eq!(approach_duration(150.0), Duration::from_millis(37_500));
    assert_eq!(approach_duration(1.0), Duration::from_millis(250));
    let start = (0.0, 0.0, 0.0);
    let target = (150.0, 0.0, 1.0);
    let dest = approach_point(start, target, 1.8);
    assert!(dist2d(start, dest) < dist2d(start, target));
    assert!((dist2d(dest, target) - 1.8).abs() < 0.001);
}

fn approach_duration(distance: f32) -> Duration {
    Duration::from_secs_f32(distance / APPROACH_RUN_SPEED)
}

fn approach_point(
    start: (f32, f32, f32),
    target: (f32, f32, f32),
    distance: f32,
) -> (f32, f32, f32) {
    let gap = dist2d(start, target);
    if gap < f32::EPSILON {
        return (target.0 + distance, target.1, target.2);
    }
    let scale = distance / gap;
    (
        target.0 + (start.0 - target.0) * scale,
        target.1 + (start.1 - target.1) * scale,
        target.2,
    )
}

/// Longest run toward one target before a probe casts from wherever it got to.
const CHASE_LIMIT: Duration = Duration::from_secs(60);
/// How far from the wanted standing point still counts as arrived.
const ARRIVAL_SLACK: f32 = 0.25;

/// Keeps the bot `distance` from `target` and facing it while the target moves, pacing each
/// displacement against the same wall clock the server uses to refill its budget. Returns on
/// arrival, or at `deadline` when `hold` keeps following until then. Yields the target position
/// the bot faced last.
async fn follow_target(
    game: &mut GameClient,
    target: &UnitInfo,
    distance: f32,
    deadline: Instant,
    hold: bool,
    sim_time: &mut u32,
    dead: &mut HashSet<u32>,
) -> anyhow::Result<(f32, f32, f32)> {
    let mut faced: Option<(f32, f32, f32)> = None;
    loop {
        let tpos = game
            .state
            .units
            .get(&target.obj_id)
            .map_or(target.pos, |u| u.pos);
        let here = game.state.self_pos;
        let dest = approach_point(here, tpos, distance);
        let gap = dist2d(here, dest);
        let left = deadline.saturating_duration_since(Instant::now());
        if gap <= ARRIVAL_SLACK || left.is_zero() {
            if faced.is_none_or(|seen| dist2d(seen, tpos) > 0.05) {
                *sim_time += 1;
                game.move_to_facing(here, tpos, *sim_time).await?;
                faced = Some(tpos);
            }
            if !hold || left.is_zero() {
                return Ok(tpos);
            }
            let wait = left.min(Duration::from_millis(100));
            game.drain_with(wait, wait, |p| note_unit_death(p, dead))
                .await?;
            continue;
        }
        let wait = approach_duration(gap.min(1.0)).min(left);
        game.drain_with(wait, wait, |p| note_unit_death(p, dead))
            .await?;
        let t = (APPROACH_RUN_SPEED * wait.as_secs_f32() / gap).min(1.0);
        let pos = (
            here.0 + (dest.0 - here.0) * t,
            here.1 + (dest.1 - here.1) * t,
            here.2 + (dest.2 - here.2) * t,
        );
        *sim_time += (wait.as_millis() as u32).max(1);
        game.move_to_facing(pos, tpos, *sim_time).await?;
        faced = Some(tpos);
    }
}

/// Runs to `distance` from `target` and faces it, however far the target wanders meanwhile.
async fn close_on_target(
    game: &mut GameClient,
    target: &UnitInfo,
    distance: f32,
    sim_time: &mut u32,
    dead: &mut HashSet<u32>,
) -> anyhow::Result<(f32, f32, f32)> {
    let deadline = Instant::now() + CHASE_LIMIT;
    follow_target(game, target, distance, deadline, false, sim_time, dead).await
}

async fn wait_cast_outcome(
    game: &mut GameClient,
    skill_id: u32,
    caster: u32,
    dead: &mut HashSet<u32>,
    budget: Duration,
) -> anyhow::Result<(Duration, Option<u8>)> {
    let t0 = Instant::now();
    let deadline = t0 + budget;
    while Instant::now() < deadline {
        let left = deadline.saturating_duration_since(Instant::now());
        match game.recv_within(left).await? {
            Some(p) => {
                note_unit_death(&p, dead);
                if let Some(res) = is_own_skill_event(&p, skill_id, caster) {
                    return Ok((t0.elapsed(), Some(res)));
                }
            }
            None => break,
        }
    }
    Ok((t0.elapsed(), None))
}

pub(super) async fn run(
    game: &mut GameClient,
    cfg: &BotConfig,
    r: &mut Runner<'_>,
) -> anyhow::Result<()> {
    // Flush any in-flight keepalive PongPacket from game.spawn before measuring idle RTT.
    let _ = game.drain_for(Duration::from_millis(350)).await?;

    // 1. Measure idle Ping RTT baseline (5 samples)
    let mut idle_rtts = Vec::new();
    for _ in 0..5 {
        let (rtt, _) = game.ping_rtt().await?;
        let ms = rtt.as_millis() as u64;
        idle_rtts.push(ms);
        r.out.steps.push(StepResult {
            name: "latency.idle_ping_rtt".to_string(),
            ok: true,
            ms,
            note: String::new(),
        });
        tokio::time::sleep(Duration::from_millis(80)).await;
    }

    // Locate the closest live combat NPC near spawn (Solzreed fox 3492).
    let mut dead = HashSet::new();
    let mut hits_on_target = 0u32;
    if pick_alive_npc(&game.state, cfg.combat_npc_template, &dead, None).is_none() {
        let _ = game.drain_for(Duration::from_millis(1200)).await?;
    }
    let mut target = pick_alive_npc(&game.state, cfg.combat_npc_template, &dead, None)
        .context("no combat NPC in sight for latency probe")?;

    let caster = game.state.self_obj;
    let mut sim_time = 10_000u32;
    game.change_target(target.obj_id).await?;

    // Run within melee reach (1.8 m) facing the target.
    close_on_target(game, &target, 1.8, &mut sim_time, &mut dead).await?;
    let _ = game
        .drain_with(
            Duration::from_millis(400),
            Duration::from_millis(400),
            |p| note_unit_death(p, &mut dead),
        )
        .await?;

    // 2. Combat Ping RTT + Skill Response Time (5 casts, sending Ping 5 ms after CSStartSkill
    //    to measure head-of-line blocking on the player's TCP connection).
    let mut response_samples = Vec::new();
    let mut combat_ping_samples = Vec::new();
    // A target behind terrain is skipped instead of measured, a few times at most.
    let mut blocked_targets = 0u32;
    let mut probes = 0u32;
    while probes < 5 {
        // Rotate to a fresh alive fox before the current one dies (~3 hits for a level-1 fox).
        if dead.contains(&target.obj_id)
            || hits_on_target >= 2
            || !game.state.units.contains_key(&target.obj_id)
        {
            if let Some(next) = pick_alive_npc(
                &game.state,
                cfg.combat_npc_template,
                &dead,
                Some(target.obj_id),
            ) {
                target = next;
                hits_on_target = 0;
                game.change_target(target.obj_id).await?;
            }
        }
        close_on_target(game, &target, 1.8, &mut sim_time, &mut dead).await?;
        // Settle beside the target, still turning with it, before the timed cast.
        let settle = Instant::now() + Duration::from_millis(200);
        follow_target(game, &target, 1.8, settle, true, &mut sim_time, &mut dead).await?;

        let cast_sent = Instant::now();
        game.start_skill(TRIPLE_SLASH, target.obj_id).await?;
        tokio::time::sleep(Duration::from_millis(5)).await;
        let ping_sent = Instant::now();
        game.ping().await?;

        let mut got_skill: Option<(u64, u8)> = None;
        let mut got_pong: Option<u64> = None;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && (got_skill.is_none() || got_pong.is_none()) {
            let left = deadline.saturating_duration_since(Instant::now());
            match game.recv_within(left).await? {
                Some(p) => {
                    note_unit_death(&p, &mut dead);
                    if got_pong.is_none() && p.is(LEVEL_PROXY, pp::PongPacket) {
                        got_pong = Some(ping_sent.elapsed().as_millis() as u64);
                    } else if got_skill.is_none() {
                        if let Some(res) = is_own_skill_event(&p, TRIPLE_SLASH, caster) {
                            got_skill = Some((cast_sent.elapsed().as_millis() as u64, res));
                        }
                    }
                }
                None => break,
            }
        }
        if let Some((ms, res)) = got_skill {
            if res == SKILL_OBSTACLE && blocked_targets < 3 {
                blocked_targets += 1;
                dead.insert(target.obj_id);
                r.out.steps.push(StepResult {
                    name: "latency.target_blocked".to_string(),
                    ok: true,
                    ms,
                    note: format!("obj {} is out of sight, trying another", target.obj_id),
                });
                continue;
            }
            if res == 0 {
                hits_on_target += 1;
                response_samples.push(ms);
            } else if target_unusable(res) {
                dead.insert(target.obj_id);
            }
            r.out.steps.push(StepResult {
                name: "latency.skill_response".to_string(),
                ok: res == 0,
                ms,
                note: format!("result={res}"),
            });
        }
        if let Some(ms) = got_pong {
            combat_ping_samples.push(ms);
            r.out.steps.push(StepResult {
                name: "latency.combat_ping_rtt".to_string(),
                ok: true,
                ms,
                note: String::new(),
            });
        }
        probes += 1;
        // Let Triple Slash's 2,000 ms plot GlobalCooldown fully clear between isolated probes.
        let _ = game
            .drain_with(
                Duration::from_millis(2_150),
                Duration::from_millis(2_150),
                |p| note_unit_death(p, &mut dead),
            )
            .await?;
    }

    // 3. Rapid GCD Chaining / Spell Queue Probe (6 presses): Triple Slash's plot sets a 2,000 ms
    //    GlobalCooldown. After each cast response arrives, press the next skill 1,500 ms later
    //    (at 180 ms RTT this arrives ~1,680 ms into the 2,000 ms GCD — ~320 ms remaining, inside
    //    the 400 ms server spell queue window and outside the legacy 150 ms raw grace).
    //    Rotate targets before a fox dies so rejections strictly measure COOLDOWN_TIME, not corpses.
    if dead.contains(&target.obj_id)
        || hits_on_target >= 1
        || !game.state.units.contains_key(&target.obj_id)
    {
        if let Some(next) = pick_alive_npc(
            &game.state,
            cfg.combat_npc_template,
            &dead,
            Some(target.obj_id),
        ) {
            target = next;
            hits_on_target = 0;
            game.change_target(target.obj_id).await?;
        }
    }
    close_on_target(game, &target, 1.8, &mut sim_time, &mut dead).await?;
    let settle = Instant::now() + Duration::from_millis(250);
    follow_target(game, &target, 1.8, settle, true, &mut sim_time, &mut dead).await?;
    let s_chain = r.begin("latency.gcd_chain");
    let chain_start = Instant::now();
    let mut chain_accepted = 0u32;
    let mut chain_rejected = 0u32;
    let mut chain_timeout = 0u32;
    // Presses sent after a longer run to a replacement target: the cooldown had already
    // cleared, so they do not exercise the spell queue.
    let mut chain_late = 0u32;
    let mut rej_codes = Vec::new();
    const CHAIN_PRESSES: u32 = 6;
    for i in 0..CHAIN_PRESSES {
        game.start_skill(TRIPLE_SLASH, target.obj_id).await?;
        let (_, outcome) = wait_cast_outcome(
            game,
            TRIPLE_SLASH,
            caster,
            &mut dead,
            Duration::from_millis(1500),
        )
        .await?;
        match outcome {
            Some(0) => {
                chain_accepted += 1;
                hits_on_target += 1;
            }
            Some(code) => {
                chain_rejected += 1;
                rej_codes.push(code);
                if target_unusable(code) {
                    dead.insert(target.obj_id);
                }
            }
            None => chain_timeout += 1,
        }
        if i + 1 < CHAIN_PRESSES {
            let pause_start = Instant::now();
            // If this fox has already taken 2 hits or died, reposition to a fresh fox DURING the
            // 1,500 ms inter-press window so total cadence stays exact.
            let pause = Duration::from_millis(1_500);
            let needs_target =
                dead.contains(&target.obj_id) || !game.state.units.contains_key(&target.obj_id);
            if needs_target || hits_on_target >= 2 {
                let start = game.state.self_pos;
                let fresh = pick_alive_npc(
                    &game.state,
                    cfg.combat_npc_template,
                    &dead,
                    Some(target.obj_id),
                )
                .filter(|u| u.obj_id != target.obj_id);
                let in_reach = fresh.as_ref().is_some_and(|u| {
                    approach_duration(dist2d(start, approach_point(start, u.pos, 1.8)))
                        < pause.mul_f32(0.8)
                });
                match fresh {
                    // A live target that is doing fine is only swapped for one within reach.
                    Some(next) if needs_target || in_reach => {
                        target = next;
                        hits_on_target = 0;
                        game.change_target(target.obj_id).await?;
                        if !in_reach {
                            // The run outlasts the pause; the next press is not a queue probe.
                            chain_late += 1;
                            close_on_target(game, &target, 1.8, &mut sim_time, &mut dead).await?;
                        }
                    }
                    None if needs_target => break,
                    _ => {}
                }
            }
            // Stay beside the target and turned toward it until the press is due.
            let due = pause_start + pause;
            follow_target(game, &target, 1.8, due, true, &mut sim_time, &mut dead).await?;
        }
    }
    let chain_elapsed = chain_start.elapsed().as_secs_f64().max(0.001);
    let cpm = (f64::from(chain_accepted) / chain_elapsed) * 60.0;
    r.end(
        s_chain,
        format!(
            "accepted={chain_accepted}/{CHAIN_PRESSES} rejected={chain_rejected}({rej_codes:?}) timeout={chain_timeout} late={chain_late} rate={cpm:.1} casts/min"
        ),
    );

    // Wait for Triple Slash's 2,000 ms GCD to clear before moving-target edge-range test.
    let _ = game
        .drain_with(
            Duration::from_millis(2_150),
            Duration::from_millis(2_150),
            |p| note_unit_death(p, &mut dead),
        )
        .await?;

    // 4. Moving-Target Edge-Range Probe: pick a fresh un-aggro'd target so it doesn't rush into
    //    melee range, stand 6.0 m away (~0.7 m past Triple Slash's strict 4.0 m + hitbox reach —
    //    simulating 180 ms RTT target drift on a running enemy), and cast Triple Slash.
    let mut s_range = r.begin("latency.moving_range");
    let mut range_res = None;
    let mut actual_dist = 0.0f32;
    for _ in 0..3 {
        if let Some(fresh) = pick_alive_npc(
            &game.state,
            cfg.combat_npc_template,
            &dead,
            Some(target.obj_id),
        ) {
            target = fresh;
            game.change_target(target.obj_id).await?;
        }
        let tpos = close_on_target(game, &target, 6.0, &mut sim_time, &mut dead).await?;
        let _ = game
            .drain_with(
                Duration::from_millis(250),
                Duration::from_millis(250),
                |p| note_unit_death(p, &mut dead),
            )
            .await?;
        let tpos_now = game.state.units.get(&target.obj_id).map_or(tpos, |u| u.pos);
        actual_dist = dist2d(game.state.self_pos, tpos_now);
        s_range.1 = Instant::now();
        game.start_skill(TRIPLE_SLASH, target.obj_id).await?;
        let (_, res) = wait_cast_outcome(
            game,
            TRIPLE_SLASH,
            caster,
            &mut dead,
            Duration::from_millis(1200),
        )
        .await?;
        range_res = res;
        if let Some(code) = res {
            if target_unusable(code) {
                // Another bot just killed this fox, or it is out of sight: retry on a fresh fox.
                dead.insert(target.obj_id);
                continue;
            }
        }
        break;
    }
    r.end(
        s_range,
        format!(
            "dist={actual_dist:.2}m vs 5.3m strict reach -> {}",
            match range_res {
                Some(0) => "ACCEPTED (leeway)".to_string(),
                Some(code) => format!("REJECTED (SkillResult {code})"),
                None => "TIMEOUT".to_string(),
            }
        ),
    );

    // 5. Jittery movement stability check: walk 15 steps under latency/jitter and count any
    //    false SCTeleportUnitPacket rubberband corrections.
    let s_move = r.begin("latency.jitter_move");
    let mut rubberbands = 0u32;
    let base = game.state.self_pos;
    for i in 1..=15u32 {
        let angle = (i as f32) * 0.4;
        let next = (
            base.0 + angle.cos() * 2.5,
            base.1 + angle.sin() * 2.5,
            base.2,
        );
        sim_time += 250;
        game.move_to(next, sim_time).await?;
        let seen = game
            .drain_with(
                Duration::from_millis(220),
                Duration::from_millis(220),
                |p: &Packet| {
                    for_each_packet(p, |pkt| {
                        if pkt.is_sc(sc::SCTeleportUnitPacket) {
                            rubberbands += 1;
                        }
                    });
                },
            )
            .await?;
        let _ = seen;
    }
    r.end(s_move, format!("steps=15 rubberbands={rubberbands}"));

    // Summary log line on stderr for easy benchmark capture.
    let avg = |xs: &[u64]| -> f64 {
        if xs.is_empty() {
            0.0
        } else {
            xs.iter().sum::<u64>() as f64 / xs.len() as f64
        }
    };
    eprintln!(
        "[latency rtt={}ms jitter={}ms] idle_ping_avg={:.1}ms combat_ping_avg={:.1}ms skill_resp_avg={:.1}ms (n={}) chain={}/{} (rej={} codes={:?} cpm={:.1}) edge_range({:.2}m)={:?} rubberbands={}",
        cfg.latency_ms,
        cfg.jitter_ms,
        avg(&idle_rtts),
        avg(&combat_ping_samples),
        avg(&response_samples),
        response_samples.len(),
        chain_accepted,
        CHAIN_PRESSES,
        chain_rejected,
        rej_codes,
        cpm,
        actual_dist,
        range_res,
        rubberbands,
    );

    Ok(())
}
