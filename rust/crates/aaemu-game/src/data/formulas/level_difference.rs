//! `LevelDifferenceRules` (`Models/Game/Formulas/LevelDifferenceRules.cs`): the authored
//! 3.5 formula 53 (`level_diff` = NPC level - player level) and the over-level loot cutoff.

use std::collections::HashMap;

use super::{FormulaKind, FormulaManager};

/// `LevelDifferenceRules.FormulaId` (`formulas.id = 53`).
pub const FORMULA_ID: u32 = FormulaKind::LevelDifference.raw();
/// `LevelDifferenceRules.OverLevelDropCutoff`.
pub const OVER_LEVEL_DROP_CUTOFF: i32 = 10;

/// `NpcGradeType`: BossA 3, BossB 4, BossC 5, BossS 8 (bosses keep their loot when over-levelled).
fn is_boss_grade(npc_grade_id: u8) -> bool {
    matches!(npc_grade_id, 3 | 4 | 5 | 8)
}

/// `LevelDifferenceRules.Evaluate(npcLevel, playerLevel)`: formula 53 clamped to `[0.1, 3.5]`,
/// falling back to the authored linear curve when the formula is absent or fails to evaluate.
pub fn evaluate(formulas: &FormulaManager, npc_level: i32, player_level: i32) -> f64 {
    let level_diff = npc_level.saturating_sub(player_level);
    if let Some(formula) = formulas.get_formula_by_kind(FormulaKind::LevelDifference) {
        if let Some(expression) = formula.expression() {
            let params: HashMap<&str, f64> = [("level_diff", f64::from(level_diff))].into();
            if let Ok(value) = expression.evaluate(&params) {
                return value.clamp(0.1, 3.5);
            }
        }
    }
    let diff = f64::from(level_diff);
    if level_diff > 0 {
        (1.0 + diff * 0.09).min(3.5)
    } else if level_diff < 0 {
        (1.0 + diff * 0.06).max(0.1)
    } else {
        1.0
    }
}

/// `LevelDifferenceRules.IsDropSuppressed`: a normal NPC 10+ levels below the player drops no
/// normal loot; `no_penalty` NPCs and bosses are exempt.
pub fn is_drop_suppressed(
    npc_level: i32,
    no_penalty: bool,
    npc_grade_id: u8,
    player_level: i32,
) -> bool {
    if player_level <= npc_level.saturating_add(OVER_LEVEL_DROP_CUTOFF) {
        return false;
    }
    if no_penalty {
        return false;
    }
    !is_boss_grade(npc_grade_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    #[test]
    fn fallback_curve_clamps_high_mobs_and_low_mobs() {
        let f = FormulaManager::empty();
        close(evaluate(&f, 20, 20), 1.0);
        close(evaluate(&f, 20, 23), 0.82);
        close(evaluate(&f, 20, 17), 1.27);
        close(evaluate(&f, 50, 1), 3.5);
        close(evaluate(&f, 1, 50), 0.1);
    }

    #[test]
    fn formula_53_overrides_the_fallback_and_clamps() {
        let mut f = FormulaManager::empty();
        f.insert_formula(FORMULA_ID, "1 + level_diff * 0.02");
        close(evaluate(&f, 30, 20), 1.2);
        f.insert_formula(FORMULA_ID, "10 + level_diff");
        close(evaluate(&f, 30, 20), 3.5);
        f.insert_formula(FORMULA_ID, "-10 + level_diff");
        close(evaluate(&f, 30, 20), 0.1);
        // A missing variable falls back to the authored linear curve.
        f.insert_formula(FORMULA_ID, "missing_var + 1");
        close(evaluate(&f, 30, 20), 1.9);
    }

    #[test]
    fn drop_suppression_cuts_off_after_ten_levels_but_spares_bosses_and_no_penalty() {
        assert!(!is_drop_suppressed(10, false, 1, 20));
        assert!(is_drop_suppressed(10, false, 1, 21));
        assert!(!is_drop_suppressed(10, true, 1, 21));
        for grade in [3, 4, 5, 8] {
            assert!(!is_drop_suppressed(10, false, grade, 21), "boss {grade}");
        }
        for grade in [1, 2, 6, 7] {
            assert!(is_drop_suppressed(10, false, grade, 21), "grade {grade}");
        }
    }
}
