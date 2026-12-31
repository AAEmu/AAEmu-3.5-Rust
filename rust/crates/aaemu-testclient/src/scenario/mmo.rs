//! `mmo`: realistic high-scale player simulation for 1,000+ concurrent bot testing.
//!
//! Designed to run **without GM privileges** by default:
//! 1. Bots pick one of the 4 playable races (`[1, 4, 5, 6]`, assigned automatically by `load`),
//!    spreading naturally across all 4 starter zones (Nuian, Elf, Firran, Harani).
//! 2. When `cfg.mmo_spread_gm` is true (or `cfg.busy_center` is set), bots teleport via `/move`
//!    across 8 world points or a single crowd center.
//! 3. During the sustained `cfg.busy_secs` window, each bot continuously:
//!    - walks short realistic paths (`CSMoveUnitPacket` every `mmo_move_interval_ms`) around its
//!      anchor point, keeping its `z` grounded and staying inside ~35 m;
//!    - periodically attacks a nearby NPC (`CSStartSkillPacket`) when one is in range;
//!    - periodically sends a local Say message (`CSChatMessagePacket`);
//!    - periodically measures live round-trip server responsiveness (`PingPacket` -> `PongPacket`)
//!      and records each sample as a `game.ping_rtt` latency step;
//!    - drains all incoming S->C traffic without collecting packets in a `Vec`.
//! 4. Cleanly leaves the world (`CSLeaveWorldPacket`).

use std::time::{Duration, Instant};

use aaemu_game::opcodes::sc;
use anyhow::bail;

use super::{BotConfig, Runner, StepResult};
use crate::game::GameClient;

/// World spread points (used only when `mmo_spread_gm = true`).
const SPREAD_POINTS: [(f32, f32, f32); 8] = [
    (15562.0, 15354.0, 128.0),
    (11041.0, 15622.0, 246.0),
    (12590.0, 15407.0, 156.0),
    (12718.0, 15999.0, 230.0),
    (11068.0, 13001.0, 165.0),
    (11015.0, 10891.0, 149.0),
    (15458.0, 10366.0, 100.5),
    (15331.0, 10494.0, 100.5),
];

fn bot_index(user: &str) -> u64 {
    let digits: String = user
        .chars()
        .rev()
        .take_while(char::is_ascii_digit)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    digits.parse().unwrap_or_else(|_| {
        user.bytes()
            .fold(7u64, |h, b| h.wrapping_mul(31).wrapping_add(u64::from(b)))
    })
}

fn mix(seed: u64) -> u64 {
    let mut x = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn signed_offset(seed: u64, range: f32) -> f32 {
    ((mix(seed) % 2001) as f32 / 1000.0 - 1.0) * range
}

fn dist2d(a: (f32, f32, f32), b: (f32, f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

pub(super) async fn run(
    game: &mut GameClient,
    cfg: &BotConfig,
    r: &mut Runner<'_>,
) -> anyhow::Result<()> {
    let idx = bot_index(&cfg.user);
    if let Some((x, y, z)) = cfg.busy_center {
        if ![x, y, z].into_iter().all(f32::is_finite) {
            bail!("busy_center must contain finite coordinates");
        }
    }

    // Optional GM teleport spread (skipped by default so no GM privileges are required).
    if cfg.mmo_spread_gm || cfg.busy_center.is_some() {
        let s = r.begin("game.mmo.teleport");
        let point = (idx % SPREAD_POINTS.len() as u64) as usize;
        let (px, py, pz) = cfg.busy_center.unwrap_or(SPREAD_POINTS[point]);
        let (x, y) = (
            px + signed_offset(idx * 2 + 1, 30.0),
            py + signed_offset(idx * 2 + 2, 30.0),
        );
        game.state.last_teleport = None;
        game.chat(0, &format!("/move {x} {y} {pz}")).await?;
        game.wait_for("SCTeleportUnitPacket", |p| {
            p.is_sc(sc::SCTeleportUnitPacket)
        })
        .await?;
        let at = game.state.self_pos;
        game.teleport_ended(at).await?;
        game.move_to(at, 1000).await?;
        let _ = game.drain_for(Duration::from_millis(250)).await?;
        r.end(s, format!("point {point} at {at:?}"));
    }

    // Anchor around the bot's current spawn/teleport position with small per-bot spread.
    let anchor = game.state.self_pos;
    let started = Instant::now();
    let end = started + Duration::from_secs(cfg.busy_secs);
    let move_cadence = Duration::from_millis(cfg.mmo_move_interval_ms.max(200));
    let ping_every = Duration::from_secs(cfg.mmo_ping_every_secs.max(1));
    let chat_every = if cfg.mmo_chat_every_secs > 0 {
        Some(Duration::from_secs(cfg.mmo_chat_every_secs))
    } else {
        None
    };

    // Stagger initial timers deterministically per bot so 1,000 bots don't synchronize spikes.
    let mut next_ping = started + Duration::from_millis(1000 + (mix(idx + 11) % 4000));
    let mut next_chat = chat_every
        .map(|d| started + Duration::from_millis(2000 + (mix(idx + 37) % d.as_millis() as u64)));

    let s = r.begin("game.mmo.loop");
    let mut moves = 0u64;
    let mut casts = 0u64;
    let mut chats = 0u64;
    let mut packets = 0u64;
    let mut pings = 0u64;
    let mut step = 0u64;

    while Instant::now() < end {
        step += 1;
        let clock = 10_000 + started.elapsed().as_millis() as u32;

        // 1. Periodic Ping -> Pong RTT sample
        if Instant::now() >= next_ping {
            let (rtt, seen) = game.ping_rtt().await?;
            packets += seen;
            pings += 1;
            r.out.steps.push(StepResult {
                name: "game.ping_rtt".to_string(),
                ok: true,
                ms: rtt.as_millis() as u64,
                note: String::new(),
            });
            next_ping = Instant::now() + ping_every;
        }

        // 2. Realistic short walk step (or occasional attack on nearby NPC)
        let here = game.state.self_pos;
        if step.is_multiple_of(8) {
            if let Some(npc) = game
                .state
                .units
                .values()
                .filter(|u| u.unit_type == 1 && dist2d(u.pos, here) < 18.0)
                .min_by(|a, b| dist2d(a.pos, here).total_cmp(&dist2d(b.pos, here)))
                .cloned()
            {
                game.change_target(npc.obj_id).await?;
                game.start_skill(cfg.skill_id, npc.obj_id).await?;
                casts += 1;
            }
        } else {
            let angle = ((mix(idx.wrapping_mul(131) + step) % 360) as f32).to_radians();
            let dist = 2.0 + ((mix(idx + step * 7) % 30) as f32) * 0.1;
            let mut nx = here.0 + angle.cos() * dist;
            let mut ny = here.1 + angle.sin() * dist;
            // Keep within 35 m of anchor so bots stay on solid terrain.
            if dist2d((nx, ny, here.2), anchor) > 35.0 {
                nx = anchor.0 + signed_offset(idx + step, 15.0);
                ny = anchor.1 + signed_offset(idx + step + 3, 15.0);
            }
            game.move_to((nx, ny, here.2), clock).await?;
            moves += 1;
        }

        // 3. Occasional local chat
        if let (Some(every), Some(due)) = (chat_every, next_chat) {
            if Instant::now() >= due {
                game.chat(0, &format!("mmo {} step {}", cfg.user, step))
                    .await?;
                chats += 1;
                next_chat = Some(Instant::now() + every);
            }
        }

        // 4. Streaming drain until next cadence tick (no Vec<Packet> retention)
        let jitter_ms = mix(idx + step * 17) % 250;
        let sleep_for = (move_cadence + Duration::from_millis(jitter_ms))
            .min(end.saturating_duration_since(Instant::now()));
        if !sleep_for.is_zero() {
            packets += game.drain_for(sleep_for).await?;
        }
    }

    r.end(
        s,
        format!(
            "{}s: {} moves, {} casts, {} chats, {} pings, {} packets",
            cfg.busy_secs, moves, casts, chats, pings, packets
        ),
    );

    // ---- clean logout ----
    let s = r.begin("game.leave");
    game.leave_world(0).await?;
    let prep = game.wait_sc(sc::SCPrepareLeaveWorldPacket).await?;
    let logout_ms = prep.stream().read_i32().unwrap_or(0);
    if cfg.wait_leave_granted && logout_ms <= 10_000 {
        game.wait_sc(sc::SCLeaveWorldGrantedPacket).await?;
    }
    let _ = game.drain_for(Duration::from_millis(200)).await;
    r.end(s, "left");
    Ok(())
}
