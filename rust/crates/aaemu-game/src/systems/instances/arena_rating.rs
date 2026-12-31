//! 3.5 `ArenaRatingRules` (formula 43 `EloRatingCalculation`, `constants.id=27 = 4000`)
//! and `InstantGameForfeitRules.EmptyOpponent`.

/// `ArenaRatingRules.EnabledEnvVar`.
pub const ENABLED_ENV_VAR: &str = "AAEMU_ARENA_RATING_RULES";
/// `ArenaRatingRules.DefaultRating`.
pub const DEFAULT_RATING: i32 = 4_000;
/// `ArenaRatingRules.Scale`.
pub const SCALE: f64 = 100.0;

/// `InstantCorps.Invalid` / `Corps1` / `Corps2`.
pub const CORPS_INVALID: i32 = -1;
pub const CORPS_1: i32 = 0;
pub const CORPS_2: i32 = 1;

pub fn enabled() -> bool {
    std::env::var(ENABLED_ENV_VAR).as_deref() != Ok("0")
}

/// `ArenaRatingRules.WinnerChange` (game result = 1).
pub fn winner_change(my_rating: i32, enemy_rating: i32, default_rating: i32) -> i32 {
    change(my_rating, enemy_rating, 1.0, default_rating)
}

/// `ArenaRatingRules.LoserChange` (game result = 0).
pub fn loser_change(my_rating: i32, enemy_rating: i32, default_rating: i32) -> i32 {
    change(my_rating, enemy_rating, 0.0, default_rating)
}

fn change(my_rating: i32, enemy_rating: i32, game_result: f64, default_rating: i32) -> i32 {
    if !enabled() || default_rating <= 0 {
        return 0;
    }
    let exponent = (f64::from(enemy_rating) - f64::from(my_rating)) / f64::from(default_rating);
    if !exponent.is_finite() {
        return 0;
    }
    let expected = 1.0 / (1.0 + 10f64.powf(exponent));
    let delta = SCALE * (game_result - expected);
    if !delta.is_finite() {
        return 0;
    }
    if delta >= 0.0 {
        delta.ceil() as i32
    } else {
        delta.floor() as i32
    }
}

/// `InstantGameForfeitRules.EmptyOpponent`: the corps that wins with no opponent left, or
/// [`CORPS_INVALID`] when not running / results already sent / both sides present.
pub fn empty_opponent(corps1: i32, corps2: i32, started: bool, results_sent: bool) -> i32 {
    if !started || results_sent {
        return CORPS_INVALID;
    }
    if corps1 > 0 && corps2 == 0 {
        return CORPS_1;
    }
    if corps2 > 0 && corps1 == 0 {
        return CORPS_2;
    }
    CORPS_INVALID
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arena_rating_matches_csharp_elo_and_rounding() {
        assert!(enabled());
        assert_eq!(DEFAULT_RATING, 4_000);
        assert_eq!(SCALE, 100.0);

        // Equal ratings: expected = 0.5, delta = +-50, rounded away from zero.
        assert_eq!(winner_change(4_000, 4_000, DEFAULT_RATING), 50);
        assert_eq!(loser_change(4_000, 4_000, DEFAULT_RATING), -50);
        // Underdog beats favourite: larger positive gain / smaller loss.
        assert!(winner_change(3_000, 5_000, DEFAULT_RATING) > 50);
        assert!(loser_change(5_000, 3_000, DEFAULT_RATING) < -50);
        // Symmetry: winner's gain equals loser's loss for swapped ratings.
        assert_eq!(
            winner_change(3_800, 4_200, DEFAULT_RATING),
            -loser_change(4_200, 3_800, DEFAULT_RATING)
        );
        // Guards.
        assert_eq!(winner_change(4_000, 4_000, 0), 0);
        assert_eq!(winner_change(i32::MAX, i32::MIN, DEFAULT_RATING), 0);
    }

    #[test]
    fn empty_opponent_follows_instant_game_rules() {
        assert_eq!(empty_opponent(3, 0, true, false), CORPS_1);
        assert_eq!(empty_opponent(0, 2, true, false), CORPS_2);
        assert_eq!(empty_opponent(3, 2, true, false), CORPS_INVALID);
        assert_eq!(empty_opponent(0, 0, true, false), CORPS_INVALID);
        assert_eq!(empty_opponent(3, 0, false, false), CORPS_INVALID);
        assert_eq!(empty_opponent(3, 0, true, true), CORPS_INVALID);
    }
}
