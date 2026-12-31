//! `ExpeditionGameData`: `expedition_levels`, `expedition_level_buffs` and
//! `expedition_level_reqs` (3.5 guild progression tables).

use std::collections::BTreeMap;

use rusqlite::Connection;

use crate::data::sqlite::for_each_row;

/// `ExpeditionLevelData` (`expedition_levels` row joined with its buff).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExpeditionLevelData {
    pub level: u8,
    pub total_exp: i32,
    pub daily_exp: i32,
    pub member_limit: i32,
    pub need_money: i32,
    pub similar_buff_tag_id: u32,
    pub summon_limit: i32,
    pub buff_id: u32,
}

/// `ExpeditionLevelReqData` (`expedition_level_reqs` row).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExpeditionLevelReqData {
    pub item_id: u32,
    pub amount: i32,
}

/// `ExpeditionGameData` (loaded from `compact.sqlite3`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExpeditionGameData {
    levels: BTreeMap<u8, ExpeditionLevelData>,
    requirements: BTreeMap<u8, Vec<ExpeditionLevelReqData>>,
}

impl ExpeditionGameData {
    /// `ExpeditionGameData.Load`: levels without a positive `expedition_level_buffs.buff_id`
    /// are skipped (rows past 8 are empty client stubs).
    pub fn load(conn: &Connection) -> rusqlite::Result<Self> {
        let mut d = Self::default();
        let mut buff_by_level: BTreeMap<u8, u32> = BTreeMap::new();
        for_each_row(
            conn,
            "SELECT * FROM expedition_level_buffs ORDER BY expedition_level_id",
            [],
            |r| {
                let level = r.u8("expedition_level_id")?;
                let buff_id = r.u32("buff_id")?;
                if buff_id > 0 {
                    buff_by_level.insert(level, buff_id);
                }
                Ok(())
            },
        )?;
        for_each_row(
            conn,
            "SELECT * FROM expedition_levels ORDER BY id",
            [],
            |r| {
                let id = r.i32("id")?;
                if !(1..=255).contains(&id) {
                    return Ok(());
                }
                let level = id as u8;
                let Some(&buff_id) = buff_by_level.get(&level) else {
                    return Ok(());
                };
                let data = ExpeditionLevelData {
                    level,
                    total_exp: r.i32("total_exp")?,
                    daily_exp: r.i32("daily_exp")?,
                    member_limit: r.i32("member_limit")?,
                    need_money: r.i32("need_money")?,
                    similar_buff_tag_id: r.u32("similar_buff_tag_id")?,
                    summon_limit: r.i32("summon_limit")?,
                    buff_id,
                };
                d.levels.insert(level, data);
                Ok(())
            },
        )?;
        for_each_row(
            conn,
            "SELECT * FROM expedition_level_reqs ORDER BY expedition_level_id, id",
            [],
            |r| {
                let level = r.u8("expedition_level_id")?;
                d.requirements
                    .entry(level)
                    .or_default()
                    .push(ExpeditionLevelReqData {
                        item_id: r.u32("item_id")?,
                        amount: r.i32("amount")?,
                    });
                Ok(())
            },
        )?;
        Ok(d)
    }

    pub fn levels(&self) -> impl Iterator<Item = &ExpeditionLevelData> {
        self.levels.values()
    }

    /// `ExpeditionGameData.MaxLevel`: 1 for an empty table, otherwise the highest key.
    pub fn max_level(&self) -> u8 {
        self.levels.keys().next_back().copied().unwrap_or(1)
    }

    /// `ExpeditionGameData.GetLevel(level)`: an unknown level falls back to the highest one.
    pub fn get_level(&self, level: u8) -> Option<&ExpeditionLevelData> {
        self.levels
            .get(&level)
            .or_else(|| self.levels.values().next_back())
    }

    /// `ExpeditionGameData.GetNextLevel(level)`: `(byte)(level + 1)` wraps.
    pub fn get_next_level(&self, level: u8) -> Option<&ExpeditionLevelData> {
        self.levels.get(&level.wrapping_add(1))
    }

    /// `ExpeditionGameData.GetLevelRequirements(level)`.
    pub fn get_level_requirements(&self, level: u8) -> &[ExpeditionLevelReqData] {
        self.requirements
            .get(&level)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}
