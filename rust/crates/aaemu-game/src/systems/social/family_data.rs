//! `FamilyGameData`: `family_levels`, `family_member_limits` and `family_roles`
//! (3.5 family progression tables).

use std::collections::BTreeMap;

use rusqlite::Connection;

use crate::data::sqlite::for_each_row;

/// `FamilyGameData.BaseMemberCapacity`.
pub const BASE_MEMBER_CAPACITY: i32 = 8;

/// `FamilyLevelData` (`family_levels` row).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FamilyLevelData {
    pub level: u8,
    pub exp: i32,
    pub buff_id: u32,
    pub grade_name: String,
}

/// `FamilyMemberLimitData` (`family_member_limits` row, in `count` order).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FamilyMemberLimitData {
    pub count: i32,
    pub item_id: u32,
    pub item_count: i32,
}

/// `FamilyRoleData` (`family_roles` row).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FamilyRoleData {
    pub id: u8,
    pub icon_id: u32,
    pub role_count: i32,
    pub role_name: String,
}

/// `FamilyGameData` (loaded from `compact.sqlite3`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FamilyGameData {
    levels: BTreeMap<u8, FamilyLevelData>,
    member_limits: Vec<FamilyMemberLimitData>,
    roles: BTreeMap<u8, FamilyRoleData>,
}

impl FamilyGameData {
    /// `FamilyGameData.Load`.
    pub fn load(conn: &Connection) -> rusqlite::Result<Self> {
        let mut d = Self::default();
        for_each_row(
            conn,
            "SELECT * FROM family_levels ORDER BY level",
            [],
            |r| {
                let data = FamilyLevelData {
                    level: r.u8("level")?,
                    exp: r.i32("exp")?,
                    buff_id: r.u32("buff_id")?,
                    grade_name: r.string("grade_name")?,
                };
                d.levels.insert(data.level, data);
                Ok(())
            },
        )?;
        for_each_row(
            conn,
            "SELECT * FROM family_member_limits ORDER BY count",
            [],
            |r| {
                d.member_limits.push(FamilyMemberLimitData {
                    count: r.i32("count")?,
                    item_id: r.u32("item_id")?,
                    item_count: r.i32("item_count")?,
                });
                Ok(())
            },
        )?;
        for_each_row(conn, "SELECT * FROM family_roles ORDER BY id", [], |r| {
            let role = FamilyRoleData {
                id: r.u8("id")?,
                icon_id: r.u32("icon_id")?,
                role_count: r.i32("role_count")?,
                role_name: r.string("role_name")?,
            };
            d.roles.insert(role.id, role);
            Ok(())
        })?;
        Ok(d)
    }

    pub fn levels(&self) -> impl Iterator<Item = &FamilyLevelData> {
        self.levels.values()
    }

    pub fn member_limits(&self) -> &[FamilyMemberLimitData] {
        &self.member_limits
    }

    pub fn roles(&self) -> impl Iterator<Item = &FamilyRoleData> {
        self.roles.values()
    }

    /// `FamilyGameData.MaxLevel`: 1 for an empty table, otherwise the highest level key.
    pub fn max_level(&self) -> u8 {
        self.levels.keys().next_back().copied().unwrap_or(1)
    }

    /// `FamilyGameData.GetLevel(level)`: an unknown level falls back to the highest one.
    pub fn get_level(&self, level: u8) -> Option<&FamilyLevelData> {
        self.levels
            .get(&level)
            .or_else(|| self.levels.values().next_back())
    }

    /// `FamilyGameData.GetNextLevelExp(level)`: `(byte)(level + 1)` wraps, missing -> 0.
    pub fn get_next_level_exp(&self, level: u8) -> i32 {
        self.levels.get(&level.wrapping_add(1)).map_or(0, |l| l.exp)
    }

    /// `FamilyGameData.GetMemberCapacity(incMemberCount)`.
    pub fn get_member_capacity(&self, inc_member_count: i32) -> i32 {
        if inc_member_count <= 0 || self.member_limits.is_empty() {
            return BASE_MEMBER_CAPACITY;
        }
        let index = (inc_member_count.min(self.member_limits.len() as i32) - 1) as usize;
        self.member_limits[index].count
    }

    /// `FamilyGameData.GetNextMemberLimit(incMemberCount)`.
    pub fn get_next_member_limit(&self, inc_member_count: i32) -> Option<&FamilyMemberLimitData> {
        usize::try_from(inc_member_count)
            .ok()
            .and_then(|i| self.member_limits.get(i))
    }

    /// `FamilyGameData.GetRole(roleId)`.
    pub fn get_role(&self, role_id: u8) -> Option<&FamilyRoleData> {
        self.roles.get(&role_id)
    }
}
