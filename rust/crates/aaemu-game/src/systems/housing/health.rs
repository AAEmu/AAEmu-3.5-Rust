//! 3.5 `HousingHealthRules.RestoreHp`: restoring persistent building health on load.
//!
//! Note: the Rust housing loader (`super::manager::loaded_house_hp`) intentionally keeps a
//! persisted `Some(0)` finished house dead (`finished_house_with_real_damage_keeps_its_hp`),
//! whereas C# `RestoreHp(0, maxHp)` treats 0 as "no health row yet" and restores full HP.
//! This rule is exposed here for parity/diagnostics without changing that tested Rust behavior.

/// `HousingHealthRules.RestoreHp`.
pub fn restore_hp(saved_hp: i32, max_hp: i32) -> i32 {
    let max = max_hp.max(1);
    if saved_hp <= 0 {
        max
    } else {
        saved_hp.clamp(1, max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_hp_follows_csharp_rules() {
        assert_eq!(restore_hp(0, 1500), 1500);
        assert_eq!(restore_hp(-5, 1500), 1500);
        assert_eq!(restore_hp(400, 1500), 400);
        assert_eq!(restore_hp(9_999, 1500), 1500);
        // Non-positive max is clamped to 1, like C# `Math.Max(1, maxHp)`.
        assert_eq!(restore_hp(0, 0), 1);
        assert_eq!(restore_hp(42, -10), 1);
    }
}
