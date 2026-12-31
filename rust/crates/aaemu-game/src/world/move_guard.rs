//! Server-side movement guard: the server transform is the baseline of every client-reported
//! unit position, and a move may only cost what the unit's speed budget has accumulated.
//!
//! * [`MoveGuard`] holds one token bucket per moved object (the player on foot, an owned mate, a
//!   client-driven land vehicle): a horizontal budget and an upward budget in metres, refilled
//!   at the configured speed of *server* time and capped at `speed * burst`. The arithmetic
//!   lives in the pure [`MoveGuard::check`], which takes `now`, so it is tested without
//!   sleeping. Falling costs nothing.
//! * [`guard_unit_move`] / [`guard_vehicle_move`] measure the move a packet asks for (before any
//!   side effect of the move) and, on a violation, apply nothing, log (rate limited) and
//!   correct the client.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

use dashmap::DashMap;

mod envelope;
#[cfg(test)]
mod envelope_tests;

use crate::models::movement::{MoveType, MoveTypeActorFlags, UnitMove, VehicleMove};
use crate::models::transform::PositionAndRotation;
use crate::server::GameServer;
use crate::systems::skills::packets_special::SCTeleportUnitPacket;
use crate::systems::vehicles::slaves::attach_reason;
use crate::world::{PlayerRef, WorldInstance, WorldObject};

/// How far (m) a unit may be from an object it newly claims to stand on (ships and airships are
/// large).
pub const NEW_SUPPORT_MAX_DISTANCE: f32 = 150.0;

fn support_max_offset() -> f32 {
    static MAX_OFFSET: OnceLock<f32> = OnceLock::new();
    *MAX_OFFSET.get_or_init(|| {
        std::env::var("AAEMU_MOVE_GUARD_SUPPORT_MAX_OFFSET")
            .ok()
            .and_then(|value| value.parse::<f32>().ok())
            .filter(|value| value.is_finite() && *value > 0.0)
            .unwrap_or(80.0)
    })
}

const PACKET_BURST: f64 = 120.0;

#[derive(Debug)]
struct PacketBudget {
    tokens: f64,
    updated_at: Instant,
}

impl PacketBudget {
    fn allow(&mut self, now: Instant) -> bool {
        const RATE: f64 = 60.0;
        self.tokens = (self.tokens
            + now.saturating_duration_since(self.updated_at).as_secs_f64() * RATE)
            .min(PACKET_BURST);
        self.updated_at = now;
        if self.tokens < 1.0 {
            return false;
        }
        self.tokens -= 1.0;
        true
    }
}
/// At most one warning / audit line per unit within this many milliseconds.
const REPORT_INTERVAL_MS: i64 = 10_000;
/// At most one correction packet per unit within this many milliseconds.
const CORRECTION_INTERVAL_MS: i64 = 1_000;
/// An entry idle for this long (ms) is dropped by the lazy prune.
const IDLE_PRUNE_MS: i64 = 600_000;
/// The prune runs only above this many entries, at most once per [`PRUNE_INTERVAL_MS`].
const PRUNE_MIN_ENTRIES: usize = 256;
const PRUNE_INTERVAL_MS: i64 = 60_000;

/// The speed limits one check is judged against.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Sustained horizontal speed, m/s.
    pub max_speed: f32,
    /// Sustained upward speed, m/s.
    pub max_up_speed: f32,
    /// Seconds of speed the budgets can hold.
    pub burst_seconds: f32,
}

/// What a move costs: its horizontal distance and its positive height gain, in metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cost {
    pub horizontal: f32,
    pub up: f32,
}

/// What a budget was seeded for: a different value starts a fresh (full) budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seed {
    /// `Character::teleport_seq` (bumped by every server teleport).
    pub teleport_seq: u32,
    pub instance_id: u32,
}

/// The kick settings of one check.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KickPolicy {
    /// Refused moves within the window that disconnect the player; `0` = never.
    pub after: u32,
    pub window_ms: i64,
}

#[derive(Debug)]
struct State {
    horizontal: f32,
    up: f32,
    last_ms: i64,
    seed: Seed,
    violations: VecDeque<i64>,
    last_report_ms: i64,
    suppressed: u32,
    last_correction_ms: i64,
    envelope: envelope::Budget,
    last_envelope_report_ms: i64,
    last_world_position: Option<PositionAndRotation>,
    launch: Option<NativeLaunch>,
    /// One-shot server-authorized `SCBlinkUnitPacket` landing allowance (Teleportation,
    /// Mirror Warp, Shadowstep, MoveToGround) so high-ping blinks never trigger rubberbanding.
    blink: Option<BlinkGrant>,
    /// Short-lived server-authorized impulse / knockback allowance (`SCUnitImpulsePacket`,
    /// `KnockBack`) so combat displacements never false-positive under 150-200 ms RTT.
    impulse: Option<ImpulseGrant>,
}

#[derive(Debug)]
struct NativeLaunch {
    origin: PositionAndRotation,
    expires_ms: i64,
    remaining_up: f32,
    envelope_up: f32,
}

#[derive(Debug, Clone, Copy)]
struct BlinkGrant {
    target: (f32, f32, f32),
    expires_ms: i64,
}

#[derive(Debug, Clone, Copy)]
struct ImpulseGrant {
    expires_ms: i64,
    remaining_h: f32,
    remaining_up: f32,
    envelope_h: f32,
    envelope_up: f32,
}

impl State {
    fn new(seed: Seed, now_ms: i64, limits: Limits) -> Self {
        Self {
            horizontal: limits.max_speed * limits.burst_seconds,
            up: limits.max_up_speed * limits.burst_seconds,
            last_ms: now_ms,
            seed,
            violations: VecDeque::new(),
            last_report_ms: i64::MIN / 2,
            suppressed: 0,
            last_correction_ms: i64::MIN / 2,
            envelope: envelope::Budget::default(),
            last_envelope_report_ms: i64::MIN / 2,
            last_world_position: None,
            launch: None,
            blink: None,
            impulse: None,
        }
    }

    fn reset_position(&mut self, seed: Seed, now_ms: i64, limits: Limits) {
        self.seed = seed;
        self.last_ms = now_ms;
        self.horizontal = limits.max_speed * limits.burst_seconds;
        self.up = limits.max_up_speed * limits.burst_seconds;
        self.envelope = envelope::Budget::default();
        self.last_world_position = None;
        self.launch = None;
        self.blink = None;
        self.impulse = None;
    }
}

/// The outcome of [`MoveGuard::check`].
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Ok,
    Reject(Rejection),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rejection {
    pub cost: Cost,
    /// The budgets (after the refill) the move did not fit in.
    pub budget: Cost,
    /// `Some(n)`: emit the warning / audit line now; `n` similar ones were suppressed since the
    /// last. `None`: stay quiet (rate limit).
    pub report: Option<u32>,
    /// Send the client its server position (rate limited).
    pub correct: bool,
    /// The violation count within the window reached the kick threshold.
    pub kick: bool,
}

/// One token bucket per moved object (`obj_id`).
#[derive(Debug, Default)]
pub struct MoveGuard {
    states: DashMap<u32, State>,
    connection_packets: DashMap<u32, PacketBudget>,
    last_prune_ms: AtomicI64,
}

impl MoveGuard {
    pub(crate) fn admit_packet(&self, connection_id: u32, now: Instant) -> bool {
        self.connection_packets
            .entry(connection_id)
            .or_insert(PacketBudget {
                tokens: PACKET_BURST,
                updated_at: now,
            })
            .allow(now)
    }

    pub(crate) fn forget_connection(&self, connection_id: u32) {
        self.connection_packets.remove(&connection_id);
    }

    /// Judges one move of object `key` at server time `now_ms`. A move that fits is charged; a
    /// move that does not is refused without being charged. A new entry or a changed `seed`
    /// starts with full budgets. A non-finite cost is a violation.
    pub fn check(
        &self,
        key: u32,
        seed: Seed,
        now_ms: i64,
        cost: Cost,
        limits: Limits,
        kick: KickPolicy,
    ) -> Verdict {
        self.check_at(key, seed, now_ms, cost, limits, kick, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn check_at(
        &self,
        key: u32,
        seed: Seed,
        now_ms: i64,
        cost: Cost,
        limits: Limits,
        kick: KickPolicy,
        destination: Option<(f32, f32, f32)>,
    ) -> Verdict {
        self.check_with_envelope(key, seed, now_ms, cost, limits, kick, destination, None)
            .0
    }

    #[allow(clippy::too_many_arguments)]
    fn check_with_envelope(
        &self,
        key: u32,
        seed: Seed,
        now_ms: i64,
        cost: Cost,
        limits: Limits,
        kick: KickPolicy,
        destination: Option<(f32, f32, f32)>,
        sample: Option<envelope::Sample>,
    ) -> (Verdict, Option<envelope::Report>) {
        self.prune(now_ms);
        let cap_h = limits.max_speed * limits.burst_seconds;
        let cap_u = limits.max_up_speed * limits.burst_seconds;
        let mut st = self
            .states
            .entry(key)
            .or_insert_with(|| State::new(seed, now_ms, limits));
        let mut dt = 0.0;
        if st.seed != seed {
            st.reset_position(seed, now_ms, limits);
        } else {
            dt = (now_ms - st.last_ms).max(0) as f32 / 1000.0;
            st.horizontal = (st.horizontal + dt * limits.max_speed).min(cap_h);
            st.up = (st.up + dt * limits.max_up_speed).min(cap_u);
        }
        st.last_ms = now_ms;
        if cost.horizontal.is_finite() && cost.up.is_finite() {
            if let (Some(blink), Some(to)) = (st.blink, destination) {
                if now_ms > blink.expires_ms {
                    st.blink = None;
                } else if (to.0 - blink.target.0).hypot(to.1 - blink.target.1) <= 6.0
                    && (to.2 - blink.target.2).abs() <= 6.0
                {
                    st.blink = None;
                    return (Verdict::Ok, None);
                }
            }
        }
        let extra_h = (cost.horizontal - st.horizontal).max(0.0);
        let extra_up = (cost.up - st.up).max(0.0);
        let in_launch = st
            .launch
            .as_ref()
            .zip(destination)
            .is_some_and(|(launch, to)| {
                now_ms <= launch.expires_ms
                    && cost.up <= 32.0
                    && (to.0 - launch.origin.x).hypot(to.1 - launch.origin.y) <= 145.0
                    && (launch.origin.z..=launch.origin.z + 220.0).contains(&to.2)
            });
        let launch_can_pay = in_launch
            && st
                .launch
                .as_ref()
                .is_some_and(|launch| extra_up <= launch.remaining_up);
        let impulse_can_pay = st.impulse.is_some_and(|imp| {
            now_ms <= imp.expires_ms
                && extra_h <= imp.remaining_h
                && (extra_up == 0.0 || launch_can_pay || extra_up <= imp.remaining_up)
        });
        let fits = cost.horizontal.is_finite()
            && cost.up.is_finite()
            && (extra_h == 0.0 || impulse_can_pay)
            && (extra_up == 0.0 || launch_can_pay || impulse_can_pay);
        let mut envelope_report = None;
        let mut tight_rejection = None;
        if let Some(sample) = sample.filter(|_| fits) {
            // Evaluate against the same packet timestamp and grant windows as the global
            // check. Separate balances preserve the global guard's existing decisions.
            st.envelope.refill(sample, dt);
            let excess = st.envelope.excess(sample, cost);
            let launch_covers_up = in_launch
                && st
                    .launch
                    .as_ref()
                    .is_some_and(|launch| excess.up <= launch.envelope_up);
            let impulse = st.impulse.filter(|imp| now_ms <= imp.expires_ms);
            let up_to_impulse = if launch_covers_up { 0.0 } else { excess.up };
            let impulse_covers = impulse.is_some_and(|imp| {
                excess.horizontal <= imp.envelope_h && up_to_impulse <= imp.envelope_up
            });
            let floor_fails = envelope::Report::below_floor(sample);
            let outside =
                floor_fails || (excess.horizontal > 0.0 || up_to_impulse > 0.0) && !impulse_covers;
            if outside && now_ms - st.last_envelope_report_ms >= REPORT_INTERVAL_MS {
                st.last_envelope_report_ms = now_ms;
                envelope_report = Some(envelope::Report {
                    cost,
                    allowance: st.envelope,
                    sample,
                });
            }
            if outside && sample.enforce {
                tight_rejection = Some(Cost {
                    horizontal: st.envelope.horizontal,
                    up: st.envelope.up,
                });
            } else {
                st.envelope.charge(sample, cost);
                if launch_covers_up {
                    if let Some(launch) = st.launch.as_mut() {
                        launch.envelope_up -= excess.up;
                    }
                }
                // Partial grant coverage is still spent on moves admitted in audit mode.
                if let Some(imp) = st.impulse.as_mut().filter(|imp| now_ms <= imp.expires_ms) {
                    imp.envelope_h = (imp.envelope_h - excess.horizontal).max(0.0);
                    imp.envelope_up = (imp.envelope_up - up_to_impulse).max(0.0);
                }
            }
        }
        if fits && tight_rejection.is_none() {
            st.horizontal = (st.horizontal - cost.horizontal).max(0.0);
            st.up = (st.up - cost.up).max(0.0);
            if extra_h > 0.0 {
                if let Some(imp) = st.impulse.as_mut() {
                    imp.remaining_h = (imp.remaining_h - extra_h).max(0.0);
                }
            }
            if extra_up > 0.0 {
                if launch_can_pay {
                    if let Some(launch) = st.launch.as_mut() {
                        launch.remaining_up -= extra_up;
                    }
                } else if let Some(imp) = st.impulse.as_mut() {
                    imp.remaining_up = (imp.remaining_up - extra_up).max(0.0);
                }
            }
            return (Verdict::Ok, envelope_report);
        }
        let budget = tight_rejection.unwrap_or(Cost {
            horizontal: st.horizontal,
            up: st.up,
        });
        st.violations.push_back(now_ms);
        while st
            .violations
            .front()
            .is_some_and(|&t| now_ms - t > kick.window_ms)
        {
            st.violations.pop_front();
        }
        let kick_now = kick.after > 0 && st.violations.len() >= kick.after as usize;
        let report = if tight_rejection.is_some() {
            None
        } else if now_ms - st.last_report_ms >= REPORT_INTERVAL_MS {
            st.last_report_ms = now_ms;
            Some(std::mem::take(&mut st.suppressed))
        } else {
            st.suppressed = st.suppressed.saturating_add(1);
            None
        };
        let correct = now_ms - st.last_correction_ms >= CORRECTION_INTERVAL_MS;
        if correct {
            st.last_correction_ms = now_ms;
        }
        (
            Verdict::Reject(Rejection {
                cost,
                budget,
                report,
                correct,
                kick: kick_now,
            }),
            envelope_report,
        )
    }

    /// Drops entries idle for [`IDLE_PRUNE_MS`] once the map is large (lazy cleanup: a unit
    /// that left the world simply stops checking in).
    fn prune(&self, now_ms: i64) {
        if self.states.len() < PRUNE_MIN_ENTRIES {
            return;
        }
        let last = self.last_prune_ms.load(Ordering::Relaxed);
        if now_ms - last < PRUNE_INTERVAL_MS
            || self
                .last_prune_ms
                .compare_exchange(last, now_ms, Ordering::Relaxed, Ordering::Relaxed)
                .is_err()
        {
            return;
        }
        self.states
            .retain(|_, s| now_ms - s.last_ms < IDLE_PRUNE_MS);
    }

    /// Re-bases an entry on `seed` without refilling it: used after the guard's own correction
    /// teleport, which bumps `teleport_seq` and must not hand the cheater a full budget.
    pub fn rebase(&self, key: u32, seed: Seed) {
        if let Some(mut st) = self.states.get_mut(&key) {
            st.seed = seed;
            st.launch = None;
            st.blink = None;
            st.impulse = None;
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.states.len()
    }

    #[cfg(test)]
    pub(crate) fn test_grant_blink(
        &self,
        key: u32,
        seed: Seed,
        now_ms: i64,
        limits: Limits,
        target: (f32, f32, f32),
    ) {
        let mut st = self
            .states
            .entry(key)
            .or_insert_with(|| State::new(seed, now_ms, limits));
        st.blink = Some(BlinkGrant {
            target,
            expires_ms: now_ms + 2_500,
        });
    }

    #[cfg(test)]
    pub(crate) fn test_grant_impulse(
        &self,
        key: u32,
        seed: Seed,
        now_ms: i64,
        limits: Limits,
        horizontal_m: f32,
        up_m: f32,
    ) {
        let mut st = self
            .states
            .entry(key)
            .or_insert_with(|| State::new(seed, now_ms, limits));
        st.impulse = Some(ImpulseGrant {
            expires_ms: now_ms + 2_000,
            remaining_h: horizontal_m.clamp(0.0, 35.0),
            remaining_up: up_m.clamp(0.0, 25.0),
            envelope_h: horizontal_m.clamp(0.0, 35.0),
            envelope_up: up_m.clamp(0.0, 25.0),
        });
    }
}

/// Grants a short-lived one-shot blink landing allowance at `target` for server-authorized
/// `SCBlinkUnitPacket` displacements (Teleportation, Mirror Warp, Shadowstep, MoveToGround).
pub(crate) fn grant_blink(server: &GameServer, player: &PlayerRef, target: (f32, f32, f32)) {
    if !target.0.is_finite() || !target.1.is_finite() || !target.2.is_finite() {
        return;
    }
    let obj = WorldObject::from(player);
    let now = crate::world::now_ms();
    let seed = seed_of(player, &obj);
    let limits = limits_of(server, server.config.world.move_guard_max_speed);
    let mut state = server
        .systems
        .services
        .move_guard
        .states
        .entry(player.obj_id)
        .or_insert_with(|| State::new(seed, now, limits));
    if state.seed != seed {
        state.reset_position(seed, now, limits);
    }
    state.blink = Some(BlinkGrant {
        target,
        expires_ms: now + 2_500,
    });
}

/// Grants a bounded, short-lived displacement allowance for server-issued impulses / knockbacks
/// (`SCUnitImpulsePacket`, `KnockBack`) so combat physics pushes never rubberband high-ping players.
pub(crate) fn grant_impulse(server: &GameServer, player: &PlayerRef, horizontal_m: f32, up_m: f32) {
    let add_h = if horizontal_m.is_finite() {
        horizontal_m.clamp(0.0, 35.0)
    } else {
        0.0
    };
    let add_up = if up_m.is_finite() {
        up_m.clamp(0.0, 25.0)
    } else {
        0.0
    };
    if add_h <= 0.0 && add_up <= 0.0 {
        return;
    }
    let obj = WorldObject::from(player);
    let now = crate::world::now_ms();
    let seed = seed_of(player, &obj);
    let limits = limits_of(server, server.config.world.move_guard_max_speed);
    let mut state = server
        .systems
        .services
        .move_guard
        .states
        .entry(player.obj_id)
        .or_insert_with(|| State::new(seed, now, limits));
    if state.seed != seed {
        state.reset_position(seed, now, limits);
    }
    let (cur_h, cur_up, env_h, env_up) = state
        .impulse
        .filter(|i| now <= i.expires_ms)
        .map_or((0.0, 0.0, 0.0, 0.0), |i| {
            (i.remaining_h, i.remaining_up, i.envelope_h, i.envelope_up)
        });
    state.impulse = Some(ImpulseGrant {
        expires_ms: now + 2_000,
        remaining_h: (cur_h + add_h).min(35.0),
        remaining_up: (cur_up + add_up).min(25.0),
        envelope_h: (env_h + add_h).min(35.0),
        envelope_up: (env_up + add_up).min(25.0),
    });
}

/// The client simulates these quest launches. A successful server cast grants a small,
/// local budget for the upward part of the arc while ordinary movement checks still run.
pub(crate) fn grant_quest_launch(server: &GameServer, player: &PlayerRef) {
    let target = WorldObject::from(player);
    if target.transform().parent_obj_id != 0 || player.data().unit.is_dead() {
        return;
    }
    let Some(world) = server.world.world(target.transform().instance_id) else {
        return;
    };
    let now = crate::world::now_ms();
    let origin = world.world_pos_rot(&target);
    let seed = seed_of(player, &target);
    let limits = limits_of(server, server.config.world.move_guard_max_speed);
    let mut state = server
        .systems
        .services
        .move_guard
        .states
        .entry(player.obj_id)
        .or_insert_with(|| State::new(seed, now, limits));
    if state.seed != seed {
        state.reset_position(seed, now, limits);
    }
    if state
        .launch
        .as_ref()
        .is_some_and(|launch| launch.expires_ms >= now)
    {
        return;
    }
    state.launch = Some(NativeLaunch {
        origin,
        expires_ms: now + 5_500,
        remaining_up: 155.0,
        envelope_up: 155.0,
    });
}

/// The cost of moving from `from` to `to` (world, or one shared local frame).
pub fn cost_between(from: (f32, f32, f32), to: (f32, f32, f32)) -> Cost {
    if ![from.0, from.1, from.2, to.0, to.1, to.2]
        .into_iter()
        .all(f32::is_finite)
    {
        return Cost {
            horizontal: f32::INFINITY,
            up: f32::INFINITY,
        };
    }
    Cost {
        horizontal: (to.0 - from.0).hypot(to.1 - from.1),
        up: (to.2 - from.2).max(0.0),
    }
}

fn limits_of(server: &GameServer, max_speed: f32) -> Limits {
    let w = &server.config.world;
    Limits {
        max_speed,
        max_up_speed: w.move_guard_max_up_speed,
        burst_seconds: w.move_guard_burst_seconds,
    }
}

fn kick_policy(server: &GameServer) -> KickPolicy {
    let w = &server.config.world;
    KickPolicy {
        after: w.move_guard_kick_after_violations,
        window_ms: (w.move_guard_violation_window_seconds * 1000.0) as i64,
    }
}

/// Whether `me` is checked at all (guard enabled, access level below the exemption).
fn applies_to(server: &GameServer, me: &PlayerRef) -> bool {
    let w = &server.config.world;
    w.move_guard_enabled && me.data().access_level < w.move_guard_exempt_access_level
}

fn seed_of(me: &PlayerRef, target: &WorldObject) -> Seed {
    // Two statements: when `target` is `me`, both lock the same character.
    let teleport_seq = me.data().teleport_seq;
    let instance_id = target.transform().instance_id;
    Seed {
        teleport_seq,
        instance_id,
    }
}

/// Saves the applied world transform for the rare case where its parent can no longer be resolved.
pub(crate) fn record_world_position(server: &GameServer, me: &PlayerRef, target: &WorldObject) {
    if !applies_to(server, me) {
        return;
    }
    let Some(world) = server.world.world_of(target) else {
        return;
    };
    let position = world.world_pos_rot(target);
    let parent = target.transform().parent_obj_id;
    if parent != 0 && world.object(parent).is_none() {
        return;
    }
    let seed = seed_of(me, target);
    let now = crate::world::now_ms();
    let limits = limits_of(server, server.config.world.move_guard_max_speed);
    let mut state = server
        .systems
        .services
        .move_guard
        .states
        .entry(target.obj_id())
        .or_insert_with(|| State::new(seed, now, limits));
    if state.seed != seed {
        state.reset_position(seed, now, limits);
    }
    state.last_world_position = Some(position);
}

fn xyz(p: &PositionAndRotation) -> (f32, f32, f32) {
    (p.x, p.y, p.z)
}

struct UnitMeasurement {
    cost: Cost,
    from: (f32, f32, f32),
    to: (f32, f32, f32),
    pace: Option<envelope::Pace>,
    supported: bool,
}

/// The cost of the unit move and the server state the envelope needs.
fn measure_unit_move(
    server: &GameServer,
    world: &WorldInstance,
    target: &WorldObject,
    mt: &MoveType,
    u: &UnitMove,
    before_world: PositionAndRotation,
    now: i64,
) -> UnitMeasurement {
    let (current_parent, support) =
        crate::systems::vehicles::movement::resolve_support(world, target, mt, u);
    let (before_local, pace) = target
        .with_unit(|data| {
            let unit = data.unit();
            (
                (unit.transform.x, unit.transform.y, unit.transform.z),
                Some(envelope::Pace::unit(
                    server,
                    unit,
                    target.as_mate().is_some(),
                    u,
                    now,
                )),
            )
        })
        .unwrap_or_else(|| {
            let t = target.transform();
            ((t.x, t.y, t.z), None)
        });
    let local = (u.x, u.y, u.z);
    let offset = u.x.hypot(u.y).hypot(u.z);
    let invalid_offset = !offset.is_finite() || offset > support_max_offset();
    let supported = support.is_some();
    let (cost, from, to) = match support {
        // Same supporting object: the delta in its frame (a moving deck is not the player's
        // speed).
        Some(parent) if parent.obj_id() == current_parent => {
            let scale = parent.scale();
            let mut cost = cost_between(
                (0.0, 0.0, 0.0),
                (
                    (local.0 - before_local.0) * scale,
                    (local.1 - before_local.1) * scale,
                    (local.2 - before_local.2) * scale,
                ),
            );
            if invalid_offset {
                cost.horizontal = f32::INFINITY;
            }
            (cost, before_local, local)
        }
        // A new supporting object: it has to be close, and the move is measured in the world.
        Some(parent) => {
            let parent_world = world.world_pos_rot(&parent);
            let gap = (parent_world.x - before_world.x)
                .hypot(parent_world.y - before_world.y)
                .hypot(parent_world.z - before_world.z);
            let candidate = PositionAndRotation::compose(
                &parent_world,
                parent.scale(),
                &PositionAndRotation::new(u.x, u.y, u.z, 0.0, 0.0, 0.0),
            );
            let mut cost = cost_between(xyz(&before_world), xyz(&candidate));
            if invalid_offset || !gap.is_finite() || gap > NEW_SUPPORT_MAX_DISTANCE {
                cost.horizontal = f32::INFINITY;
            }
            (cost, xyz(&before_world), xyz(&candidate))
        }
        None => {
            // The `missing_parent` fallback of `move_unit`: the world backup position.
            let to = if u
                .actor_flags
                .contains(MoveTypeActorFlags::STANDING_ON_OBJECT)
            {
                (u.x2, u.y2, u.z2)
            } else {
                (u.x, u.y, u.z)
            };
            (cost_between(xyz(&before_world), to), xyz(&before_world), to)
        }
    };
    UnitMeasurement {
        cost,
        from,
        to,
        pace,
        supported,
    }
}

/// Checks a `UnitMoveType` of the player `me` (or its owned mate) `target` before the move has
/// any side effect. `false` = the move was refused and the client corrected; the caller drops
/// the packet.
pub fn guard_unit_move(
    server: &GameServer,
    world: &WorldInstance,
    me: &PlayerRef,
    target: &WorldObject,
    mt: &MoveType,
    u: &UnitMove,
) -> bool {
    if !applies_to(server, me) {
        return true;
    }
    let guard = &server.systems.services.move_guard;
    let seed = seed_of(me, target);
    let parent = target.transform().parent_obj_id;
    let before = if parent != 0 && world.object(parent).is_none() {
        let Some(position) = guard
            .states
            .get(&target.obj_id())
            .filter(|state| state.seed == seed)
            .and_then(|state| state.last_world_position)
        else {
            tracing::debug!(
                obj_id = target.obj_id(),
                parent,
                "Missing movement parent and world position"
            );
            return false;
        };
        position
    } else {
        world.world_pos_rot(target)
    };
    let now = crate::world::now_ms();
    let UnitMeasurement {
        cost,
        from,
        to,
        pace,
        supported,
    } = measure_unit_move(server, world, target, mt, u, before, now);
    let launch_destination = (target.as_player().is_some()
        && parent == 0
        && !u
            .actor_flags
            .contains(MoveTypeActorFlags::STANDING_ON_OBJECT))
    .then_some(to);
    let config = &server.config.world;
    let limits = limits_of(server, config.move_guard_max_speed);
    let sample = pace.map(|pace| {
        envelope::Sample::measure(
            server,
            world,
            pace,
            before,
            to,
            supported,
            (limits.max_speed, config.move_guard_enforce_envelope),
        )
    });
    let (verdict, audit) = guard.check_with_envelope(
        target.obj_id(),
        seed,
        now,
        cost,
        limits,
        kick_policy(server),
        launch_destination,
        sample,
    );
    if let Some(audit) = audit {
        audit.log(me, target.obj_id());
    }
    let Verdict::Reject(r) = verdict else {
        return true;
    };
    let what = if target.as_mate().is_some() {
        "mate"
    } else {
        "player"
    };
    report(server, me, what, from, to, &r);
    if r.correct {
        if target.as_mate().is_some() {
            // Take the owner off the mount and put it at the mate's server position.
            crate::systems::vehicles::force_dismount(server, me, attach_reason::PREFAB_CHANGED);
        }
        teleport_back(server, me, &before);
        server
            .systems
            .services
            .move_guard
            .rebase(target.obj_id(), seed_of(me, target));
    }
    kick_if_due(me, &r);
    false
}

/// Checks a client-driven land vehicle move (`VehicleMoveType`) of the verified `driver`.
pub fn guard_vehicle_move(
    server: &GameServer,
    world: &WorldInstance,
    driver: &PlayerRef,
    car: &WorldObject,
    v: &VehicleMove,
) -> bool {
    if !applies_to(server, driver) {
        return true;
    }
    let before = world.world_pos_rot(car);
    let to = (v.x, v.y, v.z);
    let cost = cost_between(xyz(&before), to);
    let now = crate::world::now_ms();
    let teleport_seq = driver.data().teleport_seq;
    let (instance_id, pace) = car
        .with_unit(|data| {
            let unit = data.unit();
            (
                unit.transform.instance_id,
                envelope::Pace::vehicle(server, unit, now),
            )
        })
        .unwrap_or((world.id, None));
    let seed = Seed {
        teleport_seq,
        instance_id,
    };
    let config = &server.config.world;
    let limits = limits_of(server, config.move_guard_vehicle_max_speed);
    let sample = pace.map(|pace| {
        envelope::Sample::measure(
            server,
            world,
            pace,
            before,
            to,
            false,
            (limits.max_speed, config.move_guard_enforce_envelope),
        )
    });
    let (verdict, audit) = server.systems.services.move_guard.check_with_envelope(
        car.obj_id(),
        seed,
        now,
        cost,
        limits,
        kick_policy(server),
        None,
        sample,
    );
    if let Some(audit) = audit {
        audit.log(driver, car.obj_id());
    }
    let Verdict::Reject(r) = verdict else {
        return true;
    };
    report(server, driver, "vehicle", xyz(&before), to, &r);
    if r.correct {
        // The move is dropped; the driver is taken off the vehicle and put next to it (the
        // vehicle itself is not rebroadcast: there is no packet for it outside a movement).
        crate::systems::vehicles::force_dismount(server, driver, attach_reason::PREFAB_CHANGED);
        teleport_back(server, driver, &before);
        server
            .systems
            .services
            .move_guard
            .rebase(car.obj_id(), seed_of(driver, car));
    }
    kick_if_due(driver, &r);
    false
}

fn teleport_back(server: &GameServer, me: &PlayerRef, at: &PositionAndRotation) {
    crate::world::session::send_teleport_unit_ending_trade(
        server,
        me,
        SCTeleportUnitPacket {
            reason: 0,
            error_message: 0,
            x: at.x,
            y: at.y,
            z: at.z,
            z2: at.rot_z,
        },
    );
}

fn kick_if_due(me: &PlayerRef, r: &Rejection) {
    if r.kick {
        tracing::warn!(
            "Disconnecting '{}': too many refused moves",
            me.data().unit.name
        );
        me.conn.close();
    }
}

/// The rate-limited `tracing::warn!` + `SusManager` audit entry of a refused move.
fn report(
    server: &GameServer,
    me: &PlayerRef,
    what: &str,
    from: (f32, f32, f32),
    to: (f32, f32, f32),
    r: &Rejection,
) {
    let Some(suppressed) = r.report else {
        return;
    };
    let name = me.data().unit.name.clone();
    let text = format!(
        "Refused {what} move of {name}: from {from:?} to {to:?}, {:.1} m horizontal / {:.1} m up, budget {:.1} m / {:.1} m ({suppressed} similar suppressed)",
        r.cost.horizontal, r.cost.up, r.budget.horizontal, r.budget.up
    );
    tracing::warn!("{text}");
    server.systems.services.sus.log_activity_player_deferred(
        server,
        crate::systems::services::sus::CATEGORY_CHEATING,
        Some(me),
        &text,
    );
}

#[cfg(test)]
mod quest_launch_tests {
    use super::*;

    #[test]
    fn only_the_local_launch_spends_the_extra_upward_budget() {
        let guard = MoveGuard::default();
        let limits = Limits {
            max_speed: 30.0,
            max_up_speed: 30.0,
            burst_seconds: 3.0,
        };
        let seed = Seed {
            teleport_seq: 0,
            instance_id: 0,
        };
        let mut state = State::new(seed, 0, limits);
        state.up = 0.0;
        state.launch = Some(NativeLaunch {
            origin: PositionAndRotation::new(24948.19, 10596.52, 689.5, 0.0, 0.0, 0.0),
            expires_ms: 5500,
            remaining_up: 8.3,
            envelope_up: 8.3,
        });
        guard.states.insert(1, state);
        let kick = KickPolicy {
            after: 0,
            window_ms: 60_000,
        };
        let cost = Cost {
            horizontal: 2.5,
            up: 8.2,
        };
        let inside = Some((24948.19, 10624.68, 812.43));
        assert_ne!(
            guard.check_at(
                1,
                seed,
                0,
                cost,
                limits,
                kick,
                Some((25200.0, 10624.68, 812.43))
            ),
            Verdict::Ok
        );
        assert_ne!(guard.check(1, seed, 0, cost, limits, kick), Verdict::Ok);
        assert_eq!(
            guard.check_at(1, seed, 0, cost, limits, kick, inside),
            Verdict::Ok
        );
        assert_ne!(
            guard.check_at(1, seed, 0, cost, limits, kick, inside),
            Verdict::Ok
        );
    }
}
