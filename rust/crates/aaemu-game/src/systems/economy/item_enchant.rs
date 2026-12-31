//! `ItemGameData.LoadEnchantRatios` (`ItemGameData.cs`): regrade ratio groups
//! (`item_enchant_ratio_groups`), per-item overrides (`item_enchant_ratio_items`) and
//! per-group/grade ratios (`item_enchant_ratios`). The regrade rolls themselves
//! (`GradeEnchant.RollRegrade` reading `GetItemEnchantRatio*`) are ported with M5.2.

use std::collections::{BTreeMap, HashMap};

use rusqlite::Connection;

use crate::data::items::ItemData;
use crate::data::sqlite::for_each_row;

/// `ItemEnchantRatioGroup` (`item_enchant_ratio_groups`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ItemEnchantRatioGroup {
    pub id: i32,
    pub item_impl_id: i32,
    pub item_enchant_ratio_kind_id: i32,
}

/// `ItemEnchantRatio` (`item_enchant_ratios`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ItemEnchantRatio {
    /// `ItemImplEnum` of the ratio group (`0` when the group is missing).
    pub impl_id: i32,
    pub item_enchant_ratio_group_id: i32,
    pub grade: i32,
    pub grade_enchant_success_ratio: i32,
    pub grade_enchant_great_success_ratio: i32,
    pub grade_enchant_break_ratio: i32,
    pub grade_enchant_downgrade_ratio: i32,
    pub grade_enchant_downgrade_min: i32,
    pub grade_enchant_downgrade_max: i32,
    pub grade_enchant_cost: i32,
    pub currency_id: i32,
    /// `groupId == _defaultItemEnchantRatioGroupId` (or the synthetic empty ratio).
    pub is_default: bool,
}

/// `ItemGameData` regrade ratio tables (`_itemEnchantRatios`, `_itemEnchantRatioByItem`,
/// `_itemEnchantRatioByImpl`, `_defaultItemEnchantRatioGroupId`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemEnchantRatioData {
    /// `item_enchant_ratio_groups` by id (last row wins, like the C# dictionary indexers).
    pub groups: BTreeMap<i32, ItemEnchantRatioGroup>,
    /// `_itemEnchantRatioByItem` (`item_id -> group_id`).
    pub by_item: HashMap<u32, i32>,
    /// `_itemEnchantRatioByImpl` (`item_impl_id -> group_id`).
    pub by_impl: HashMap<i32, i32>,
    /// `_defaultItemEnchantRatioGroupId`: the first group whose `item_impl_id` is `0`.
    pub default_group_id: i32,
    /// `_itemEnchantRatios` keyed by `(group_id, grade)`.
    pub ratios: BTreeMap<(i32, i32), ItemEnchantRatio>,
}

fn table_exists(conn: &Connection, name: &str) -> rusqlite::Result<bool> {
    conn.prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1")?
        .exists([name])
}

impl ItemEnchantRatioData {
    /// `ItemGameData.LoadEnchantRatios`. Returns empty data when the three tables are absent
    /// (older/synthetic databases; the 3.5 compact always has them).
    pub fn load(conn: &Connection) -> rusqlite::Result<Self> {
        if !table_exists(conn, "item_enchant_ratio_groups")?
            || !table_exists(conn, "item_enchant_ratio_items")?
            || !table_exists(conn, "item_enchant_ratios")?
        {
            return Ok(Self::default());
        }
        let mut d = Self::default();
        let mut group_impl: HashMap<i32, i32> = HashMap::new();
        for_each_row(conn, "SELECT * FROM item_enchant_ratio_groups", [], |r| {
            let id = r.i32("id")?;
            let impl_id = r.i32("item_impl_id")?;
            let group = ItemEnchantRatioGroup {
                id,
                item_impl_id: impl_id,
                item_enchant_ratio_kind_id: r.i32("item_enchant_ratio_kind_id")?,
            };
            d.groups.insert(id, group);
            group_impl.insert(id, impl_id);
            if impl_id == 0 {
                if d.default_group_id == 0 {
                    d.default_group_id = id;
                }
            } else {
                d.by_impl.insert(impl_id, id);
            }
            Ok(())
        })?;
        for_each_row(conn, "SELECT * FROM item_enchant_ratio_items", [], |r| {
            d.by_item
                .insert(r.u32("item_id")?, r.i32("item_enchant_ratio_group_id")?);
            Ok(())
        })?;
        for_each_row(conn, "SELECT * FROM item_enchant_ratios", [], |r| {
            let group_id = r.i32("item_enchant_ratio_group_id")?;
            let grade = r.i32("grade")?;
            let ratio = ItemEnchantRatio {
                impl_id: group_impl.get(&group_id).copied().unwrap_or(0),
                item_enchant_ratio_group_id: group_id,
                grade,
                grade_enchant_success_ratio: r.i32("grade_enchant_success_ratio")?,
                grade_enchant_great_success_ratio: r.i32("grade_enchant_great_success_ratio")?,
                grade_enchant_break_ratio: r.i32("grade_enchant_break_ratio")?,
                grade_enchant_downgrade_ratio: r.i32("grade_enchant_downgrade_ratio")?,
                grade_enchant_downgrade_min: r.i32("grade_enchant_downgrade_min")?,
                grade_enchant_downgrade_max: r.i32("grade_enchant_downgrade_max")?,
                grade_enchant_cost: r.i32("grade_enchant_cost")?,
                currency_id: r.i32("currency_id")?,
                is_default: group_id == d.default_group_id,
            };
            d.ratios.insert((group_id, grade), ratio);
            Ok(())
        })?;
        Ok(d)
    }

    /// `ItemGameData.GetItemEnchantRatio(itemGrade, itemEnchantRatioGroupId)`: the group's
    /// grade row, then the default group's, else a zero ratio flagged `is_default`.
    pub fn ratio(&self, item_grade: u8, item_enchant_ratio_group_id: i32) -> ItemEnchantRatio {
        let grade = i32::from(item_grade);
        if let Some(&ratio) = self.ratios.get(&(item_enchant_ratio_group_id, grade)) {
            return ratio;
        }
        if self.default_group_id != 0 {
            if let Some(&ratio) = self.ratios.get(&(self.default_group_id, grade)) {
                return ratio;
            }
        }
        ItemEnchantRatio {
            item_enchant_ratio_group_id,
            grade,
            is_default: true,
            ..Default::default()
        }
    }

    /// `ItemGameData.GetItemEnchantRatioGroupId(item)`: the item id override, then the
    /// item template implementation, else the default group.
    pub fn group_id_for(&self, template_id: u32, items: &ItemData) -> i32 {
        if let Some(&group_id) = self.by_item.get(&template_id) {
            return group_id;
        }
        if let Some(template) = items.template(template_id) {
            if let Some(&group_id) = self.by_impl.get(&template.impl_id) {
                return group_id;
            }
        }
        self.default_group_id
    }
}
