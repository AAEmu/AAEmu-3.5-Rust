//! Port of `ExperienceManager` (+ `SqliteExperienceLevelTemplateLoader` validation) and
//! `Character.ValidateAndFixExpAndLevel`, which `Character.Load` runs before the character list
//! is written (it can change the level that is sent), including 3.5 `heir_levels`.

use std::collections::BTreeMap;

use rusqlite::Connection;

/// `ExperienceManager.HeirUnlockLevel`.
pub const HEIR_UNLOCK_LEVEL: u8 = 55;
/// `ExperienceManager.MaxPlayerHeirLevel`.
pub const MAX_PLAYER_HEIR_LEVEL: u8 = 7;

/// `ExperienceManager.MateLevelCap`.
pub const MATE_LEVEL_CAP: u8 = 50;

/// One `levels` row (`ExperienceLevelTemplate`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelTemplate {
    pub level: u8,
    pub total_exp: i32,
    pub total_mate_exp: i32,
    pub skill_points: i32,
}

/// One `heir_levels` row (`ExperienceHeirLevelTemplate`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeirLevelTemplate {
    pub id: i32,
    pub level: u8,
    pub req_item_count: i32,
    pub req_item_id: i32,
    pub req_total_exp: u32,
    pub step: i32,
}

/// The exceptions thrown by the C# loader / lookups.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExperienceError {
    #[error("Experience data is missing level {0}")]
    MissingLevel(u32),
    #[error("Experience data is not sorted by total_exp")]
    NotSortedByExp,
    #[error("Experience data is not sorted by total_mate_exp")]
    NotSortedByMateExp,
    /// `ArgumentOutOfRangeException.ThrowIfZero(currentLevel)`.
    #[error("currentLevel must not be zero")]
    ZeroLevel,
    /// `ArgumentOutOfRangeException.ThrowIfNegative(exp)`.
    #[error("exp must not be negative ({0})")]
    NegativeExp(i32),
    /// `ArgumentOutOfRangeException.ThrowIfZero(playerLevelCap / mateLevelCap)` in `Load`.
    #[error("level cap must not be zero")]
    ZeroLevelCap,
}

#[derive(Debug, Clone, Default)]
pub struct ExperienceTable {
    /// `_levelTemplatesByLevel` (index = level - 1).
    templates: Vec<LevelTemplate>,
    max_player_level: u8,
    max_mate_level: u8,
    /// `_heirLevels` (heir level -> template; first row wins on duplicate level).
    heir_levels: BTreeMap<u8, HeirLevelTemplate>,
}

impl ExperienceTable {
    /// `ExperienceManager.Load(loader, playerLevelCap, MateLevelCap)`: the 3.5 SQLite loader
    /// only *warns* about gaps / unsorted rows (`Logger.Warn`) and still loads every row.
    /// Only a zero level cap is an error. The player cap comes from the era profile.
    pub fn from_templates(
        templates: Vec<LevelTemplate>,
        player_level_cap: u8,
    ) -> Result<Self, ExperienceError> {
        let (mut last_exp, mut last_mate_exp) = (-1i32, -1i32);
        for (expected, t) in (1u32..).zip(&templates) {
            if u32::from(t.level) != expected {
                tracing::warn!("Experience data is missing level {expected}");
            }
            if t.total_exp <= last_exp {
                tracing::warn!("Experience data is not sorted by total_exp");
            }
            if t.total_mate_exp <= last_mate_exp {
                tracing::warn!("Experience data is not sorted by total_mate_exp");
            }
            last_exp = t.total_exp;
            last_mate_exp = t.total_mate_exp;
        }
        let mut table = Self::default();
        table.load(templates, player_level_cap, MATE_LEVEL_CAP)?;
        Ok(table)
    }

    /// `ExperienceManager.Load(loader, playerLevelCap, mateLevelCap)` with the loader's rows
    /// (no validation: that is the SQLite loader's job, see [`Self::from_templates`]). Replaces
    /// the previous state; the max levels are the lower of the row count and the caps.
    pub fn load(
        &mut self,
        templates: impl IntoIterator<Item = LevelTemplate>,
        player_level_cap: u8,
        mate_level_cap: u8,
    ) -> Result<(), ExperienceError> {
        if player_level_cap == 0 || mate_level_cap == 0 {
            return Err(ExperienceError::ZeroLevelCap);
        }
        self.templates.clear();
        self.templates.extend(templates);
        let count = self.templates.len();
        self.max_player_level = count.min(usize::from(player_level_cap)) as u8;
        self.max_mate_level = count.min(usize::from(mate_level_cap)) as u8;
        Ok(())
    }

    pub fn max_player_level(&self) -> u8 {
        self.max_player_level
    }

    pub fn max_mate_level(&self) -> u8 {
        self.max_mate_level
    }

    fn template(&self, level: u8) -> Option<&LevelTemplate> {
        if level == 0 {
            return None;
        }
        self.templates.get(usize::from(level) - 1)
    }

    /// `GetExpForLevel(level, mate)`: 0 for an invalid level.
    pub fn exp_for_level(&self, level: u8, mate: bool) -> i32 {
        self.template(level)
            .map_or(0, |t| if mate { t.total_mate_exp } else { t.total_exp })
    }

    /// `GetLevelFromExp(exp, currentLevel, out overflow, mate)`. Returns `(level, overflow)`.
    pub fn level_from_exp(
        &self,
        exp: i32,
        current_level: u8,
        mate: bool,
    ) -> Result<(u8, i32), ExperienceError> {
        if current_level == 0 {
            return Err(ExperienceError::ZeroLevel);
        }
        self.level_from_exp_min(exp, mate, current_level)
    }

    /// `GetLevelFromExp(exp, out overflow, mate)` (no minimum level).
    pub fn level_from_exp_any(&self, exp: i32, mate: bool) -> Result<(u8, i32), ExperienceError> {
        self.level_from_exp_min(exp, mate, 0)
    }

    /// `GetExpNeededToGivenLevel(currentExp, targetLevel, mate)`: 0 when the target level is
    /// invalid or already reached.
    pub fn exp_needed_to_given_level(
        &self,
        current_exp: i32,
        target_level: u8,
        mate: bool,
    ) -> Result<i32, ExperienceError> {
        if current_exp < 0 {
            return Err(ExperienceError::NegativeExp(current_exp));
        }
        let target_exp = self.exp_for_level(target_level, mate);
        Ok(0.max(target_exp - current_exp))
    }

    /// `GetSkillPointsForLevel`.
    pub fn skill_points_for_level(&self, level: u8) -> i32 {
        self.template(level).map_or(0, |t| t.skill_points)
    }

    /// `ExperienceManager.LoadHeirLevels`: later duplicate levels are warned and ignored.
    pub fn load_heir_levels(&mut self, rows: impl IntoIterator<Item = HeirLevelTemplate>) {
        self.heir_levels.clear();
        for t in rows {
            if self.heir_levels.contains_key(&t.level) {
                tracing::warn!(
                    "Duplicate heir level {} found, keeping first entry",
                    t.level
                );
                continue;
            }
            self.heir_levels.insert(t.level, t);
        }
    }

    /// `GetHeirLevelTemplate(level)`.
    pub fn heir_level_template(&self, level: i32) -> Option<&HeirLevelTemplate> {
        u8::try_from(level)
            .ok()
            .and_then(|l| self.heir_levels.get(&l))
    }

    /// `GetHeirLevelFromExp(experience)`: each row's `req_total_exp` crosses to the next level.
    pub fn heir_level_from_exp(&self, experience: u32) -> u8 {
        let mut level = 0u8;
        while level < MAX_PLAYER_HEIR_LEVEL
            && self
                .heir_level_template(i32::from(level))
                .is_some_and(|row| row.req_total_exp > 0 && experience >= row.req_total_exp)
        {
            level += 1;
        }
        level
    }

    /// `ApplyHeirExperience(characterLevel, experience, delta)`.
    pub fn apply_heir_experience(&self, character_level: u8, experience: u32, delta: i32) -> u32 {
        if character_level < HEIR_UNLOCK_LEVEL {
            return experience;
        }
        let level = self.heir_level_from_exp(experience);
        let Some(row) = self.heir_level_template(i32::from(level)) else {
            return experience;
        };
        if level >= MAX_PLAYER_HEIR_LEVEL || row.req_total_exp == 0 {
            return experience;
        }
        let upper = i64::from(row.req_total_exp) - 1;
        (i64::from(experience) + i64::from(delta)).clamp(0, upper) as u32
    }

    /// `GetHeirLevelUpRequirement(characterLevel, experience)`.
    pub fn heir_level_up_requirement(
        &self,
        character_level: u8,
        experience: u32,
    ) -> Option<&HeirLevelTemplate> {
        if character_level < HEIR_UNLOCK_LEVEL {
            return None;
        }
        let level = self.heir_level_from_exp(experience);
        if level < MAX_PLAYER_HEIR_LEVEL
            && self
                .heir_level_template(i32::from(level))
                .is_some_and(|row| row.req_total_exp > 0)
            && i64::from(experience)
                == i64::from(self.heir_level_template(i32::from(level))?.req_total_exp) - 1
        {
            self.heir_level_template(i32::from(level))
        } else {
            None
        }
    }

    fn level_from_exp_min(
        &self,
        exp: i32,
        mate: bool,
        min_level: u8,
    ) -> Result<(u8, i32), ExperienceError> {
        if exp < 0 {
            return Err(ExperienceError::NegativeExp(exp));
        }
        let max_level = if mate {
            self.max_mate_level
        } else {
            self.max_player_level
        };
        // No experience data at all (an empty `levels` table): C# turns every level into 0.
        if max_level == 0 {
            return Ok((0, 0.max(exp)));
        }
        // A character above the cap (for example one saved under `Kr12`, then the server
        // switched to a 50-cap profile) keeps its level and gains no further levels. Exp is
        // trimmed against its own level, exactly as a capped character is trimmed at the cap.
        if min_level > max_level {
            let overflow = 0.max(exp - self.exp_for_level(min_level, mate));
            return Ok((min_level, overflow));
        }
        if min_level == max_level {
            let overflow = 0.max(exp - self.exp_for_level(max_level, mate));
            return Ok((max_level, overflow));
        }

        let exp_by_level: Vec<i32> = self
            .templates
            .iter()
            .map(|t| if mate { t.total_mate_exp } else { t.total_exp })
            .collect();
        // `List.BinarySearch(minLevel, count, exp)`. The C# count was `Min(Count - minLevel,
        // maxLevel)`, which searched past the cap when the table had more rows than the cap;
        // with the profile cap the search must never return a level above it.
        let start = usize::from(min_level);
        let count = (exp_by_level.len() - start).min(usize::from(max_level) - start);
        let index = match exp_by_level[start..start + count].binary_search(&exp) {
            Ok(i) => return Ok(((start + i + 1) as u8, 0)),
            Err(i) => start + i,
        };
        if index < exp_by_level.len() {
            let level = index as u8;
            return Ok((level, exp - self.exp_for_level(level, mate)));
        }
        let overflow = 0.max(exp - self.exp_for_level(max_level, mate));
        Ok((max_level, overflow))
    }

    /// `Character.ValidateAndFixExpAndLevel()` on `(level, experience)`; returns the fixed pair.
    /// A level above the cap is kept (never lowered); partial exp beyond that level's total is
    /// trimmed to it. The level-up side effect (`Expedition?.OnCharacterRefresh`) is a later
    /// phase.
    pub fn validate_and_fix(
        &self,
        level: u8,
        experience: i32,
    ) -> Result<(u8, i32), ExperienceError> {
        let need = self.exp_for_level(level, false);
        if experience < need {
            return Ok((level, need));
        }
        let (new_level, overflow) = self.level_from_exp(experience, level, false)?;
        let experience = if new_level >= self.max_player_level {
            experience - overflow
        } else {
            experience
        };
        Ok((new_level, experience))
    }
}

/// `SqliteExperienceLevelTemplateLoader.Load` (`SELECT * FROM levels ORDER BY id ASC`).
pub fn load_level_rows(conn: &Connection) -> Result<Vec<LevelTemplate>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT id, total_exp, total_mate_exp, skill_points FROM levels ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(LevelTemplate {
            level: r.get::<_, i64>(0)? as u8,
            total_exp: r.get::<_, i64>(1)? as i32,
            total_mate_exp: r.get::<_, i64>(2)? as i32,
            skill_points: r.get::<_, i64>(3)? as i32,
        })
    })?;
    rows.collect()
}

/// `ExperienceManager.LoadHeirLevels` (`SELECT * FROM heir_levels ORDER BY level ASC, step ASC`).
pub fn load_heir_level_rows(conn: &Connection) -> Result<Vec<HeirLevelTemplate>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT id, level, req_item_count, req_item_id, req_total_exp, step \
         FROM heir_levels ORDER BY level ASC, step ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(HeirLevelTemplate {
            id: r.get::<_, i64>(0)? as i32,
            level: r.get::<_, i64>(1)? as u8,
            req_item_count: r.get::<_, i64>(2)? as i32,
            req_item_id: r.get::<_, i64>(3)? as i32,
            req_total_exp: r.get::<_, i64>(4)? as u32,
            step: r.get::<_, i64>(5)? as i32,
        })
    })?;
    rows.collect()
}

#[cfg(test)]
mod heir_tests {
    use super::*;

    fn table() -> ExperienceTable {
        let mut t = ExperienceTable::default();
        t.load_heir_levels([
            HeirLevelTemplate {
                id: 1,
                level: 0,
                req_item_count: 8,
                req_item_id: 8001964,
                req_total_exp: 3_777_158,
                step: 0,
            },
            HeirLevelTemplate {
                id: 2,
                level: 1,
                req_item_count: 10,
                req_item_id: 8001964,
                req_total_exp: 5_309_104,
                step: 1,
            },
            // Duplicate level: ignored, first entry kept.
            HeirLevelTemplate {
                id: 99,
                level: 1,
                req_item_count: 99,
                req_item_id: 1,
                req_total_exp: 1,
                step: 9,
            },
        ]);
        t
    }

    #[test]
    fn heir_level_templates_and_experience() {
        let t = table();
        assert_eq!(t.heir_level_template(0).unwrap().req_total_exp, 3_777_158);
        assert_eq!(t.heir_level_template(1).unwrap().id, 2);
        assert!(t.heir_level_template(-1).is_none());
        assert!(t.heir_level_template(2).is_none());
        assert_eq!(t.heir_level_from_exp(0), 0);
        assert_eq!(t.heir_level_from_exp(3_777_157), 0);
        assert_eq!(t.heir_level_from_exp(3_777_158), 1);
        assert_eq!(t.heir_level_from_exp(u32::MAX), 2); // crosses both rows
                                                        // Below level 55 the heir experience is not applied.
        assert_eq!(t.apply_heir_experience(54, 100, 50), 100);
        assert_eq!(t.apply_heir_experience(55, 100, 50), 150);
        assert_eq!(t.apply_heir_experience(55, 100, -500), 0);
        // Clamped to the row's ReqTotalExp - 1.
        assert_eq!(t.apply_heir_experience(55, 5_309_103, 10), 5_309_103);
        // No row for level 2: unchanged.
        assert_eq!(t.apply_heir_experience(55, 9_000_000, 10), 9_000_000);
        assert_eq!(
            t.heir_level_up_requirement(55, 3_777_157).map(|r| r.id),
            Some(1)
        );
        assert!(t.heir_level_up_requirement(55, 3_777_156).is_none());
        assert!(t.heir_level_up_requirement(54, 3_777_157).is_none());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(n: u8, player_level_cap: u8) -> ExperienceTable {
        let t = (1..=n)
            .map(|l| LevelTemplate {
                level: l,
                total_exp: (i32::from(l) - 1) * 100,
                total_mate_exp: (i32::from(l) - 1) * 10,
                skill_points: 0,
            })
            .collect();
        ExperienceTable::from_templates(t, player_level_cap).unwrap()
    }

    #[test]
    fn loader_validation_warns_but_loads() {
        // 3.5 C# `SqliteExperienceLevelTemplateLoader` only logs gaps / unsorted rows and
        // still yields every row (the real 3.5 compact db has 101 levels with a mate reset).
        let bad = vec![LevelTemplate {
            level: 2,
            total_exp: 0,
            total_mate_exp: 0,
            skill_points: 0,
        }];
        let t = ExperienceTable::from_templates(bad, 55).unwrap();
        assert_eq!((t.max_player_level(), t.max_mate_level()), (1, 1));
        let unsorted = vec![
            LevelTemplate {
                level: 1,
                total_exp: 5,
                total_mate_exp: 0,
                skill_points: 0,
            },
            LevelTemplate {
                level: 2,
                total_exp: 5,
                total_mate_exp: 1,
                skill_points: 0,
            },
        ];
        let t = ExperienceTable::from_templates(unsorted, 55).unwrap();
        assert_eq!(t.exp_for_level(2, false), 5);
        let t = table(60, 55);
        assert_eq!((t.max_player_level(), t.max_mate_level()), (55, 50));
    }

    #[test]
    fn level_lookup_matches_csharp() {
        let t = table(55, 55);
        // exact hit on level 10's total exp
        assert_eq!(t.level_from_exp(900, 1, false).unwrap(), (10, 0));
        // between level 10 and 11
        assert_eq!(t.level_from_exp(950, 1, false).unwrap(), (10, 50));
        // beyond the table: max level with overflow
        assert_eq!(t.level_from_exp(9999, 1, false).unwrap(), (55, 9999 - 5400));
        // current level at/over the cap
        assert_eq!(t.level_from_exp(5500, 55, false).unwrap(), (55, 100));
        assert_eq!(
            t.level_from_exp(1, 0, false).unwrap_err(),
            ExperienceError::ZeroLevel
        );
        assert_eq!(
            t.level_from_exp(-1, 1, false).unwrap_err(),
            ExperienceError::NegativeExp(-1)
        );
    }

    #[test]
    fn validate_and_fix() {
        let t = table(55, 55);
        // too little exp for the level: exp raised, level kept
        assert_eq!(t.validate_and_fix(10, 0).unwrap(), (10, 900));
        // enough exp for a higher level: level raised
        assert_eq!(t.validate_and_fix(10, 1234).unwrap(), (13, 1234));
        // capped: exp trimmed to the max level's total
        assert_eq!(t.validate_and_fix(50, 6000).unwrap(), (55, 5400));
        // no experience data (C# with an empty `levels` table): every level becomes 0
        assert_eq!(
            ExperienceTable::default().validate_and_fix(10, 5).unwrap(),
            (0, 0)
        );
        // level 0 throws in C#
        assert!(t.validate_and_fix(0, 5).is_err());
    }

    #[test]
    fn profile_cap_of_50_holds_when_the_table_has_more_rows() {
        let t = table(55, 50);
        assert_eq!((t.max_player_level(), t.max_mate_level()), (50, 50));
        // A huge gain stops at the cap instead of reading the rows above it (the C# search
        // range ran to `start + max_level`, so from level 1 it could return level 51).
        assert_eq!(t.level_from_exp(9999, 1, false).unwrap(), (50, 9999 - 4900));
        assert_eq!(
            t.level_from_exp(9999, 49, false).unwrap(),
            (50, 9999 - 4900)
        );
        assert_eq!(t.validate_and_fix(50, 6000).unwrap(), (50, 4900));
    }

    #[test]
    fn kr12_cap_of_55_holds_with_the_real_101_row_table() {
        let t = table(101, 55);
        assert_eq!((t.max_player_level(), t.max_mate_level()), (55, 50));
        // The requested case: a big gain from level 54 stops at 55, never at a row above it.
        assert_eq!(
            t.level_from_exp(999_999, 54, false).unwrap(),
            (55, 999_999 - 5400)
        );
        // The C# search range also ran past the cap from lower levels. With the real 101-row
        // table the past-the-end guard did not catch it, so the old code returned level 56
        // from level 1; the clamped count is what keeps this at 55.
        assert_eq!(
            t.level_from_exp(999_999, 1, false).unwrap(),
            (55, 999_999 - 5400)
        );
    }

    #[test]
    fn a_character_above_the_cap_keeps_its_level_and_does_not_level_up() {
        let t = table(55, 50);
        // Level 53 (saved under Kr12): exp below the level minimum is raised, level kept.
        assert_eq!(t.validate_and_fix(53, 0).unwrap(), (53, 5200));
        // Exp beyond the level 53 total is trimmed to that total, as at the cap.
        assert_eq!(t.validate_and_fix(53, 6000).unwrap(), (53, 5200));
        // A gain never returns the cap level (which would lower the character).
        assert_eq!(
            t.level_from_exp(9999, 53, false).unwrap(),
            (53, 9999 - 5200)
        );
        assert_eq!(t.level_from_exp(4000, 53, false).unwrap(), (53, 0));
    }
}

#[cfg(test)]
#[path = "experience_tests.rs"]
mod experience_tests;
