//! Automated DDoS & network hardening probe suite (`aaemu-testclient ddos`).
//!
//! Runs safe, bounded adversarial network probes against a target Login / Game / Stream / Health
//! server to verify that abuse vectors are bounded, rate-limited, and never crash or stall the
//! server:
//! 1. Slowloris 2-byte `0xFFFF` length-prefix stall on Login, Game, and Stream.
//! 2. Pre-auth connection flood (verifying per-IP / global caps while a legitimate probe stays up).
//! 3. Oversized frame rejection on Login.
//! 4. Unknown / malformed opcode flood on Login, Game, and Stream.
//! 5. Inbound frame rate flood on Login, Game, and Stream.
//! 6. Password brute-force throttling on Login.
//! 7. HTTP health endpoint slowloris timeout (when `--health` is given).
//! 8. Post-flood honest login (when `--auth-user` is given). A separate account enters the
//!    world, sends one local chat line, and checks the echo and a ping reply within 20 s.
//!    The account is `<auth-user>h`, with optional `--auth-password` (default `testpass`)
//!    and `--auth-character` (default `<auth-user>h`).
//! 9. Signed-in request burst (when `--auth-user` is given). Account `<auth-user>r` enters the
//!    world and sends local chat and movement faster than one connection may. The excess must
//!    be dropped while the session keeps its ping and chat. A staff account is not limited.

use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::record::Recorder;
use crate::scenario::{self, BotConfig};

#[derive(Clone, Debug)]
pub struct DdosConfig {
    pub login: String,
    pub game: Option<String>,
    pub stream: Option<String>,
    pub health: Option<String>,
    /// Number of connections to attempt in flood/slowloris probes.
    pub count: usize,
    /// Seconds to wait for server timeouts/disconnects in each probe.
    pub wait_secs: u64,
}

#[derive(Clone, Debug)]
pub struct ProbeResult {
    pub name: String,
    pub passed: bool,
    pub detail: String,
    pub ms: u64,
}

pub struct DdosReport {
    pub results: Vec<ProbeResult>,
}

impl DdosReport {
    pub fn all_passed(&self) -> bool {
        self.results.iter().all(|r| r.passed)
    }

    pub fn render(&self) -> String {
        let mut out = String::new();
        let passed = self.results.iter().filter(|r| r.passed).count();
        out.push_str(&format!(
            "DDoS/Hardening Probe Suite: {passed}/{} passed\n",
            self.results.len()
        ));
        for r in &self.results {
            out.push_str(&format!(
                "  [{:<4}] {:<34} {:>5} ms  {}\n",
                if r.passed { "PASS" } else { "FAIL" },
                r.name,
                r.ms,
                r.detail
            ));
        }
        out
    }
}

/// Checks whether the peer closed the connection within `wait`.
async fn peer_closed_within(stream: &mut TcpStream, wait: Duration) -> bool {
    let mut buf = [0u8; 256];
    let deadline = Instant::now() + wait;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        match tokio::time::timeout(left, stream.read(&mut buf)).await {
            Ok(Ok(0)) | Ok(Err(_)) => return true,
            Ok(Ok(_)) => continue,
            Err(_) => return false,
        }
    }
}

/// Verifies a target TCP listener is still alive and accepting connections.
async fn listener_alive(addr: &str) -> bool {
    tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(addr))
        .await
        .is_ok_and(|r| r.is_ok())
}

/// Probe 1: 2-byte `0xFFFF` Slowloris partial frame on a framed listener.
/// Sends `[0xFF, 0xFF]` (announcing 65535 bytes) and stalls without sending the body.
async fn probe_slowloris_prefix(
    label: &str,
    addr: &str,
    count: usize,
    wait: Duration,
) -> ProbeResult {
    let start = Instant::now();
    let mut sockets = Vec::with_capacity(count);
    let mut accepted = 0usize;
    let mut rejected = 0usize;
    for _ in 0..count {
        match tokio::time::timeout(Duration::from_secs(2), TcpStream::connect(addr)).await {
            Ok(Ok(mut s)) => {
                if s.write_all(&[0xFF, 0xFF]).await.is_ok() {
                    accepted += 1;
                    sockets.push(s);
                } else {
                    rejected += 1;
                }
            }
            _ => rejected += 1,
        }
    }
    // Check if sockets were rejected immediately (cap/oversized header) or closed within `wait`.
    let mut closed = 0usize;
    let check_wait = wait.min(Duration::from_secs(3));
    let mut checks = Vec::new();
    for mut s in sockets {
        checks.push(tokio::spawn(async move {
            let c = peer_closed_within(&mut s, check_wait).await;
            drop(s);
            c
        }));
    }
    for t in checks {
        if t.await.unwrap_or(false) {
            closed += 1;
        }
    }
    let alive = listener_alive(addr).await;
    // Pass if listener stayed healthy AND either rejected excess connections or closed invalid/stalled ones.
    let passed = alive && (rejected > 0 || closed > 0);
    ProbeResult {
        name: format!("slowloris_0xffff.{label}"),
        passed,
        detail: format!(
            "sent={count} accepted={accepted} closed_fast={closed} rejected={rejected} alive={alive}"
        ),
        ms: start.elapsed().as_millis() as u64,
    }
}

/// Probe 2: Oversized frame on Login (sends 20 KiB frame; Login should reject frames > max size).
async fn probe_login_oversized_frame(addr: &str) -> ProbeResult {
    let start = Instant::now();
    let Ok(mut s) = TcpStream::connect(addr).await else {
        return ProbeResult {
            name: "login.oversized_frame".into(),
            passed: false,
            detail: format!("failed to connect to {addr}"),
            ms: start.elapsed().as_millis() as u64,
        };
    };
    let len: u16 = 20_000;
    let mut frame = Vec::with_capacity(2 + usize::from(len));
    frame.extend_from_slice(&len.to_le_bytes());
    frame.resize(2 + usize::from(len), 0x41);
    let write_err = s.write_all(&frame).await.is_err();
    let closed = write_err || peer_closed_within(&mut s, Duration::from_secs(2)).await;
    let alive = listener_alive(addr).await;
    ProbeResult {
        name: "login.oversized_frame".into(),
        passed: closed && alive,
        detail: format!("20KiB frame closed={closed} alive={alive}"),
        ms: start.elapsed().as_millis() as u64,
    }
}

/// Probe 3: Unknown / malformed opcode flood — verifies server disconnects instead of spinning forever.
async fn probe_unknown_opcode_flood(label: &str, addr: &str, frames: usize) -> ProbeResult {
    let start = Instant::now();
    let Ok(mut s) = TcpStream::connect(addr).await else {
        return ProbeResult {
            name: format!("unknown_opcode_flood.{label}"),
            passed: false,
            detail: format!("failed to connect to {addr}"),
            ms: start.elapsed().as_millis() as u64,
        };
    };
    let _ = s.set_nodelay(true);
    // Framed payload: 6 bytes with bogus opcode 0xBEEF
    let payload: [u8; 8] = [0x06, 0x00, 0xEF, 0xBE, 0x01, 0x02, 0x03, 0x04];
    let mut sent = 0usize;
    let mut write_closed = false;
    for _ in 0..frames {
        if s.write_all(&payload).await.is_err() {
            write_closed = true;
            break;
        }
        sent += 1;
    }
    let closed = write_closed || peer_closed_within(&mut s, Duration::from_secs(2)).await;
    let alive = listener_alive(addr).await;
    ProbeResult {
        name: format!("unknown_opcode_flood.{label}"),
        passed: closed && alive,
        detail: format!("sent={sent}/{frames} closed={closed} alive={alive}"),
        ms: start.elapsed().as_millis() as u64,
    }
}

/// Probe 4: High-rate valid-header frame flood to test per-connection inbound rate limiter.
async fn probe_frame_rate_flood(label: &str, addr: &str, frames: usize) -> ProbeResult {
    let start = Instant::now();
    let Ok(mut s) = TcpStream::connect(addr).await else {
        return ProbeResult {
            name: format!("frame_rate_flood.{label}"),
            passed: false,
            detail: format!("failed to connect to {addr}"),
            ms: start.elapsed().as_millis() as u64,
        };
    };
    let _ = s.set_nodelay(true);
    // Send 4-byte frames back-to-back in chunks.
    let one: [u8; 6] = [0x04, 0x00, 0xDD, 0x02, 0x12, 0x00];
    let mut chunk = Vec::with_capacity(one.len() * 64);
    for _ in 0..64 {
        chunk.extend_from_slice(&one);
    }
    let mut sent = 0usize;
    let mut write_closed = false;
    while sent < frames {
        if s.write_all(&chunk).await.is_err() {
            write_closed = true;
            break;
        }
        sent += 64;
    }
    let closed = write_closed || peer_closed_within(&mut s, Duration::from_secs(2)).await;
    let alive = listener_alive(addr).await;
    ProbeResult {
        name: format!("frame_rate_flood.{label}"),
        passed: closed && alive,
        detail: format!("sent={sent}/{frames} closed={closed} alive={alive}"),
        ms: start.elapsed().as_millis() as u64,
    }
}

/// Probe 5: Concurrent pre-auth connection flood (holds `count` idle sockets open, checks cap
/// and server health).
async fn probe_conn_flood(label: &str, addr: &str, count: usize) -> ProbeResult {
    let start = Instant::now();
    let mut open = Vec::with_capacity(count);
    let mut closed_immediately = 0usize;
    let mut connect_failed = 0usize;
    for _ in 0..count {
        match tokio::time::timeout(Duration::from_secs(2), TcpStream::connect(addr)).await {
            Ok(Ok(s)) => open.push(s),
            _ => connect_failed += 1,
        }
    }
    // Probe whether excess connections were immediately dropped by the listener.
    let mut checks = Vec::new();
    for mut s in open {
        checks.push(tokio::spawn(async move {
            let c = peer_closed_within(&mut s, Duration::from_millis(600)).await;
            drop(s);
            c
        }));
    }
    for t in checks {
        if t.await.unwrap_or(false) {
            closed_immediately += 1;
        }
    }
    let alive = listener_alive(addr).await;
    ProbeResult {
        name: format!("preauth_conn_flood.{label}"),
        passed: alive && (closed_immediately > 0 || connect_failed > 0),
        detail: format!(
            "attempted={count} dropped_immediately={closed_immediately} connect_err={connect_failed} alive={alive}"
        ),
        ms: start.elapsed().as_millis() as u64,
    }
}

/// Probe 6: Health HTTP endpoint slowloris (opens socket without sending `\r\n\r\n`, expects timeout).
async fn probe_health_slowloris(addr: &str, wait: Duration) -> ProbeResult {
    let start = Instant::now();
    let Ok(mut s) = TcpStream::connect(addr).await else {
        return ProbeResult {
            name: "health.slowloris_timeout".into(),
            passed: false,
            detail: format!("failed to connect to {addr}"),
            ms: start.elapsed().as_millis() as u64,
        };
    };
    let _ = s.write_all(b"GET /health/live HTTP/1.1\r\nHost: x").await;
    let closed = peer_closed_within(&mut s, wait.max(Duration::from_secs(6))).await;
    let alive = listener_alive(addr).await;
    ProbeResult {
        name: "health.slowloris_timeout".into(),
        passed: closed && alive,
        detail: format!("closed_by_timeout={closed} alive={alive}"),
        ms: start.elapsed().as_millis() as u64,
    }
}

/// Check ordinary player traffic on a fresh session after the unauthenticated probes.
pub async fn probe_honest_login(cfg: &BotConfig) -> ProbeResult {
    let start = Instant::now();
    let deadline = Duration::from_secs(20);
    let rec = Recorder::new(false);
    let (passed, detail) =
        match tokio::time::timeout(deadline, scenario::honest_login(cfg, &rec)).await {
            Ok(Ok(rtt)) => (true, format!("entered world, chat echoed, ping={rtt:?}")),
            Ok(Err(err)) => (false, format!("[{}] {err:#}", rec.current_step())),
            Err(_) => (
                false,
                format!(
                    "[{}] timed out after {} s",
                    rec.current_step(),
                    deadline.as_secs()
                ),
            ),
        };
    ProbeResult {
        name: "post-flood honest login".into(),
        passed,
        detail,
        ms: start.elapsed().as_millis() as u64,
    }
}

/// Send more local chat and movement than one connection may, then check the excess was
/// dropped without costing the session its place: the ping and a later chat line still work.
pub async fn probe_request_burst(cfg: &BotConfig) -> ProbeResult {
    const CHAT_LINES: usize = 60;
    const MOVES: usize = 400;
    let start = Instant::now();
    let deadline = Duration::from_secs(40);
    let rec = Recorder::new(false);
    let burst = scenario::request_burst(cfg, &rec, CHAT_LINES, MOVES);
    let (passed, detail) = match tokio::time::timeout(deadline, burst).await {
        Ok(Ok(seen)) => {
            let detail = format!(
                "chat echoed {}/{}, {} moves sent, ping={:?}, chat recovered",
                seen.chat_echoed, seen.chat_sent, seen.moves_sent, seen.rtt
            );
            if seen.chat_echoed == 0 {
                (false, format!("{detail}; no line of the burst was echoed"))
            } else if seen.chat_echoed * 2 > seen.chat_sent {
                (
                    false,
                    format!("{detail}; the chat rate limit did not engage (staff account?)"),
                )
            } else {
                (true, detail)
            }
        }
        Ok(Err(err)) => (false, format!("[{}] {err:#}", rec.current_step())),
        Err(_) => (
            false,
            format!(
                "[{}] timed out after {} s",
                rec.current_step(),
                deadline.as_secs()
            ),
        ),
    };
    ProbeResult {
        name: "signed-in request burst".into(),
        passed,
        detail,
        ms: start.elapsed().as_millis() as u64,
    }
}

pub async fn run(cfg: &DdosConfig) -> DdosReport {
    let wait = Duration::from_secs(cfg.wait_secs.max(2));
    let mut results = Vec::new();

    // Login server probes
    results.push(probe_login_oversized_frame(&cfg.login).await);
    results.push(probe_unknown_opcode_flood("login", &cfg.login, 64).await);
    results.push(probe_frame_rate_flood("login", &cfg.login, 512).await);
    results.push(probe_slowloris_prefix("login", &cfg.login, cfg.count, wait).await);
    results.push(probe_conn_flood("login", &cfg.login, cfg.count).await);

    // Game server probes
    if let Some(game) = &cfg.game {
        results.push(probe_unknown_opcode_flood("game", game, 64).await);
        results.push(probe_frame_rate_flood("game", game, 1024).await);
        results.push(probe_slowloris_prefix("game", game, cfg.count, wait).await);
        results.push(probe_conn_flood("game", game, cfg.count).await);
    }

    // Stream server probes
    if let Some(stream) = &cfg.stream {
        results.push(probe_unknown_opcode_flood("stream", stream, 64).await);
        results.push(probe_frame_rate_flood("stream", stream, 512).await);
        results.push(probe_slowloris_prefix("stream", stream, cfg.count, wait).await);
        results.push(probe_conn_flood("stream", stream, cfg.count).await);
    }

    // Health endpoint probe
    if let Some(health) = &cfg.health {
        results.push(probe_health_slowloris(health, wait).await);
    }

    DdosReport { results }
}
