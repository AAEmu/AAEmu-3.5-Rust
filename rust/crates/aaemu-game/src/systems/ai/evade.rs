//! 3.5 `CombatEvadeRules` / `CombatEvadeTracker` (`AAC3500` 5e23fb2): chase-progress evade.
//!
//! An NPC that stays in combat with a target outside its attack reach while it cannot make
//! progress toward that target is considered blocked (a closed door, a wall, an unreachable
//! ledge). After eight seconds without moving two metres from the anchor position, the NPC
//! evades through the regular return state: aggro is dropped, the NPC walks/teleports home and
//! is restored. A target inside attack reach, a gap in observations (CC, casting, another
//! state) or real movement all restart the window.

use crate::server::GameServer;
use crate::systems::skills::controllers::Vec3;

/// How long a chase may last without progress before it counts as unreachable.
pub const STUCK_WINDOW_MS: i64 = 8_000;

/// Moving this far (planar) from the anchor position counts as progress and restarts the window.
pub const PROGRESS_METRES: f32 = 2.0;

/// No observation for longer than this means the NPC was not chasing (stunned, casting, another
/// state).
pub const OBSERVATION_GAP_MS: i64 = 1_500;

/// Kill switch `AAEMU_AI_EVADE_STUCK=0`, or `World.AiEvadeStuckEnabled=false` in the config.
pub fn enabled(server: &GameServer) -> bool {
    if std::env::var("AAEMU_AI_EVADE_STUCK").is_ok_and(|v| v == "0") {
        return false;
    }
    server.config.world.ai_evade_stuck_enabled
}

/// Per-NPC chase progress tracker used by `BaseCombatBehavior.MoveInRange`.
#[derive(Debug, Default)]
pub struct CombatEvadeTracker {
    tracking: bool,
    anchor_ms: i64,
    last_observe_ms: i64,
    anchor_pos: Vec3,
}

impl CombatEvadeTracker {
    pub fn reset(&mut self) {
        self.tracking = false;
    }

    /// Reports one chase tick. Returns true only once the NPC has spent
    /// [`STUCK_WINDOW_MS`] out of reach without progress; the caller is expected to evade and
    /// [`Self::reset`].
    pub fn observe(&mut self, now_ms: i64, owner_pos: Vec3, target_in_reach: bool) -> bool {
        if target_in_reach {
            self.tracking = false;
            return false;
        }
        if !self.tracking || now_ms.saturating_sub(self.last_observe_ms) > OBSERVATION_GAP_MS {
            self.begin(now_ms, owner_pos);
            return false;
        }
        self.last_observe_ms = now_ms;
        let dx = owner_pos.x - self.anchor_pos.x;
        let dy = owner_pos.y - self.anchor_pos.y;
        let progress_squared = PROGRESS_METRES * PROGRESS_METRES;
        if dx * dx + dy * dy >= progress_squared {
            self.anchor_ms = now_ms;
            self.anchor_pos = owner_pos;
            return false;
        }
        now_ms.saturating_sub(self.anchor_ms) >= STUCK_WINDOW_MS
    }

    fn begin(&mut self, now_ms: i64, owner_pos: Vec3) {
        self.tracking = true;
        self.anchor_ms = now_ms;
        self.last_observe_ms = now_ms;
        self.anchor_pos = owner_pos;
    }

    /// Seeds an expired window for a wiring test without waiting eight real seconds.
    #[cfg(test)]
    pub(crate) fn seed_expired_for_test(&mut self, now_ms: i64, owner_pos: Vec3) {
        self.tracking = true;
        self.anchor_ms = now_ms.saturating_sub(STUCK_WINDOW_MS);
        self.last_observe_ms = now_ms;
        self.anchor_pos = owner_pos;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, y, z)
    }

    /// Observes once per second so no observation gap restarts the window.
    fn feed(tracker: &mut CombatEvadeTracker, from: i64, to: i64, position: Vec3) -> bool {
        let mut last = false;
        for t in (from..to).step_by(1_000) {
            last = tracker.observe(t, position, false);
        }
        last
    }

    #[test]
    fn stuck_window_expires_after_eight_seconds_without_progress() {
        let mut tracker = CombatEvadeTracker::default();
        let p = pos(0.0, 0.0, 100.0);
        assert!(
            !feed(&mut tracker, 0, 8_000, p),
            "seven seconds is not enough"
        );
        assert!(
            tracker.observe(8_000, p, false),
            "eight seconds without progress"
        );
    }

    #[test]
    fn progress_is_planar_and_uses_the_two_metre_threshold() {
        // Moving 1.99 m does not move the anchor, so the window still expires at 8 s.
        let mut tracker = CombatEvadeTracker::default();
        assert!(!feed(&mut tracker, 0, 8_000, pos(0.0, 0.0, 100.0)));
        let mut tracker = CombatEvadeTracker::default();
        assert!(!tracker.observe(0, pos(0.0, 0.0, 100.0), false));
        for t in (1_000..8_000).step_by(1_000) {
            assert!(!tracker.observe(t, pos(1.99, 0.0, 100.0), false));
        }
        assert!(tracker.observe(8_000, pos(1.99, 0.0, 100.0), false));

        // Pure Z movement never counts as progress.
        let mut tracker = CombatEvadeTracker::default();
        assert!(!feed(
            &mut tracker,
            0,
            8_000,
            pos(0.0, 0.0, 100.0 + 5.0 * 8.0)
        ));
        // More precisely: all observations at a high Z still expire.
        let mut tracker = CombatEvadeTracker::default();
        assert!(!tracker.observe(0, pos(0.0, 0.0, 100.0), false));
        for t in (1_000..8_000).step_by(1_000) {
            assert!(!tracker.observe(t, pos(0.0, 0.0, 150.0 + t as f32), false));
        }
        assert!(tracker.observe(8_000, pos(0.0, 0.0, 300.0), false));

        // Exactly two metres of planar movement resets the anchor.
        let mut tracker = CombatEvadeTracker::default();
        assert!(!tracker.observe(0, pos(0.0, 0.0, 100.0), false));
        assert!(!tracker.observe(1_000, pos(2.0, 0.0, 100.0), false));
        for t in (2_000..9_000).step_by(1_000) {
            assert!(!tracker.observe(t, pos(2.0, 0.0, 100.0), false));
        }
        assert!(tracker.observe(9_000, pos(2.0, 0.0, 100.0), false));
    }

    #[test]
    fn reach_gap_and_oscillation_reset_rules() {
        // Target in reach resets tracking (the next chase starts a fresh window).
        let mut tracker = CombatEvadeTracker::default();
        assert!(!tracker.observe(0, pos(0.0, 0.0, 100.0), false));
        assert!(!tracker.observe(4_000, pos(0.0, 0.0, 100.0), true));
        assert!(!tracker.observe(4_100, pos(0.0, 0.0, 100.0), false));
        assert!(!feed(&mut tracker, 4_200, 12_100, pos(0.0, 0.0, 100.0)));
        assert!(tracker.observe(12_100, pos(0.0, 0.0, 100.0), false));

        // A pause longer than 1.5 s (CC/cast/other behaviour) restarts the window; exactly
        // 1.5 s keeps it running.
        let mut tracker = CombatEvadeTracker::default();
        assert!(!tracker.observe(0, pos(0.0, 0.0, 100.0), false));
        assert!(!tracker.observe(1_500, pos(0.0, 0.0, 100.0), false));
        assert!(
            !tracker.observe(3_001, pos(0.0, 0.0, 100.0), false),
            "1501 ms begins again"
        );
        for t in (4_301..11_001).step_by(1_000) {
            assert!(!tracker.observe(t, pos(0.0, 0.0, 100.0), false));
        }
        assert!(tracker.observe(11_001, pos(0.0, 0.0, 100.0), false));

        // Oscillation that never crosses the two-metre radius expires; steady progress that
        // crosses it every two seconds restarts the anchor and never expires.
        let mut tracker = CombatEvadeTracker::default();
        assert!(!tracker.observe(0, pos(0.0, 0.0, 100.0), false));
        for t in (1_000..8_000).step_by(1_000) {
            let x = if (t / 1_000) % 2 == 0 { 0.0 } else { 1.0 };
            assert!(!tracker.observe(t, pos(x, 0.0, 100.0), false));
        }
        assert!(tracker.observe(8_000, pos(0.0, 0.0, 100.0), false));

        let mut tracker = CombatEvadeTracker::default();
        for t in (0..=12_000).step_by(1_000) {
            assert!(
                !tracker.observe(t, pos(t as f32 / 1_000.0, 0.0, 100.0), false),
                "steady progress must not expire at {t}"
            );
        }
    }
}
