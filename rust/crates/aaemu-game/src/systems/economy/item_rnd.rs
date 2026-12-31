//! `ItemGameData.LoadSynthesis` tables (`item_rnd_attr_*`, 6 tables):
//! categories, allowed synthesis materials, per-grade experience/gold rules, attribute
//! groups and per-grade attribute ranges. The synthesis rolls themselves (`TryPlanSynthesis`,
//! `TryPickSynthesisAttributes`, `TryGetSynthesisAttribute`) are part of M5.2.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use rusqlite::Connection;

use crate::data::items::{item_impl, ItemData};
use crate::data::sqlite::for_each_row;
use crate::models::item::Item;
use crate::systems::economy::loot::LootRng;

/// `ItemGameData.s_gradeOrder` (`Array.IndexOf` over the 13 evolving grades).
const GRADE_ORDER: [u8; 13] = [1, 0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];

/// `ItemGameData.CloakCategoryId`.
pub const CLOAK_CATEGORY_ID: i32 = 13;
/// `ItemGameData.CloakMaterialCategoryId`.
pub const CLOAK_MATERIAL_CATEGORY_ID: i32 = 19;
/// `ItemGameData.HaslaEmeraldCategoryId`.
pub const HASLA_EMERALD_CATEGORY_ID: i32 = 9_000_001;

/// `ItemGameData.Category` (`item_rnd_attr_categories`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SynthesisCategory {
    pub currency_id: i32,
    pub material_grade_limit: i32,
    pub max_evolving_grade: u8,
}

/// `ItemGameData.Grade` (`item_rnd_attr_category_properties`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SynthesisGrade {
    pub experience_threshold: i32,
    pub gain: i32,
    pub gold_multiplier: i32,
    pub attribute_count: i32,
}

/// `ItemGameData.SynthesisPlan`: the result of `TryPlanSynthesis`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SynthesisPlan {
    pub experience: u32,
    pub grade: u8,
    pub copper: i32,
    pub new_attributes: i32,
}

/// `ItemGameData.SynthesisAttribute`: a rolled/derived random attribute of an evolved item
/// (raw ids: 3.5 data contains attribute/modifier values outside the Rust enums).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SynthesisAttribute {
    pub group_id: u32,
    pub unit_attribute_id: i32,
    pub unit_modifier_type_id: i32,
    pub value: i32,
}

/// `ItemGameData.AttributeGroup` (`item_rnd_attr_unit_modifier_groups` joined to its set).
/// The attribute and modifier type ids are kept raw: 3.5 data contains enum values outside
/// the named `UnitAttribute` range (`196..=202`, `204`, `218`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SynthesisAttributeGroup {
    pub id: u32,
    pub category_id: i32,
    pub unit_attribute_id: i32,
    pub unit_modifier_type_id: i32,
    pub weight: i32,
}

/// `ItemGameData` synthesis tables (`_categories`, `_materials`, `_synthesisTargets`,
/// `_grades`, `_groups`, `_groupsByCategory`, `_attributeRanges`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SynthesisData {
    pub categories: BTreeMap<i32, SynthesisCategory>,
    /// `(target_category, material_category, item_impl_id)`.
    pub materials: BTreeSet<(i32, i32, i32)>,
    /// Categories that can be synthesis targets (`_synthesisTargets`).
    pub synthesis_targets: BTreeSet<i32>,
    /// `(category_id, grade) -> rules` (first authored row wins, `TryAdd`).
    pub grades: BTreeMap<(i32, u8), SynthesisGrade>,
    /// `group_id -> group` (ordered by group id).
    pub groups: BTreeMap<u32, SynthesisAttributeGroup>,
    /// `category_id -> group ids` in `groups.id` order.
    pub groups_by_category: BTreeMap<i32, Vec<u32>>,
    /// `(group_id, grade) -> (min, max)` (first authored row wins, `TryAdd`).
    pub attribute_ranges: BTreeMap<(u32, u8), (i32, i32)>,
}

impl SynthesisData {
    /// `ItemGameData.LoadSynthesis`: returns empty data when any of the six tables is
    /// absent (the C# checks `COUNT(*) = 6` in `sqlite_schema`). Duplicate categories and
    /// groups abort like `Dictionary.Add`; duplicate grades/ranges keep the first row.
    pub fn load(conn: &Connection) -> rusqlite::Result<Self> {
        let present: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_schema WHERE type = 'table' AND name IN (
                'item_rnd_attr_categories', 'item_rnd_attr_category_materials',
                'item_rnd_attr_category_properties', 'item_rnd_attr_unit_modifier_group_sets',
                'item_rnd_attr_unit_modifier_groups', 'item_rnd_attr_unit_modifiers')",
            [],
            |r| r.get(0),
        )?;
        if present != 6 {
            return Ok(Self::default());
        }

        let mut d = Self::default();
        for_each_row(
            conn,
            "SELECT id, currency_id, material_grade_limit, max_evolving_grade \
             FROM item_rnd_attr_categories",
            [],
            |r| {
                let id = r.i32("id")?;
                let c = SynthesisCategory {
                    currency_id: r.i32("currency_id")?,
                    material_grade_limit: r.i32("material_grade_limit")?,
                    max_evolving_grade: r.u8("max_evolving_grade")?,
                };
                if d.categories.insert(id, c).is_some() {
                    return Err(rusqlite::Error::InvalidParameterName(format!(
                        "duplicate item_rnd_attr_categories {id} (Dictionary.Add)"
                    )));
                }
                Ok(())
            },
        )?;

        // Stone materials (items.impl_id = Misc) and the cloak/hasla special cases, from
        // `ItemGameData.Synthesis` (constants above match the C# parameters).
        for_each_row(
            conn,
            "SELECT m.item_rnd_attr_category_id, m.material_id, i.impl_id \
             FROM item_rnd_attr_category_materials m \
             JOIN item_armors a ON a.item_rnd_attr_category_id = m.material_id \
             JOIN items i ON i.id = a.item_id \
             WHERE i.impl_id = ?1 \
                OR (i.impl_id = ?2 AND m.item_rnd_attr_category_id = ?3 \
                    AND m.material_id = ?4) \
             UNION \
             SELECT m.item_rnd_attr_category_id, m.material_id, ?5 \
             FROM item_rnd_attr_category_materials m \
             JOIN item_weapons w ON w.item_rnd_attr_category_id = m.material_id \
             JOIN items i ON i.id = w.item_id AND i.impl_id = ?5 \
             WHERE m.item_rnd_attr_category_id = ?6",
            rusqlite::params![
                item_impl::MISC,
                item_impl::ARMOR,
                CLOAK_CATEGORY_ID,
                CLOAK_MATERIAL_CATEGORY_ID,
                item_impl::WEAPON,
                HASLA_EMERALD_CATEGORY_ID,
            ],
            |r| {
                let target = r.i32("item_rnd_attr_category_id")?;
                d.materials
                    .insert((target, r.i32("material_id")?, r.i32("impl_id")?));
                d.synthesis_targets.insert(target);
                Ok(())
            },
        )?;

        for_each_row(
            conn,
            "SELECT item_rnd_attr_category_id, grade_id, req_exp, gain_exp, gold_mul, \
             max_unit_modifier_num FROM item_rnd_attr_category_properties",
            [],
            |r| {
                let key = (r.i32("item_rnd_attr_category_id")?, r.u8("grade_id")?);
                let grade = SynthesisGrade {
                    experience_threshold: r.i32("req_exp")?,
                    gain: r.i32("gain_exp")?,
                    gold_multiplier: r.i32("gold_mul")?,
                    attribute_count: r.i32("max_unit_modifier_num")?,
                };
                d.grades.entry(key).or_insert(grade);
                Ok(())
            },
        )?;

        for_each_row(
            conn,
            "SELECT g.id, s.item_rnd_attr_category_id, g.unit_attribute_id, \
             g.unit_modifier_type_id, g.weight \
             FROM item_rnd_attr_unit_modifier_groups g \
             JOIN item_rnd_attr_unit_modifier_group_sets s \
               ON s.id = g.item_rnd_attr_unit_modifier_group_set_id \
             ORDER BY g.id",
            [],
            |r| {
                let id = r.u32("id")?;
                let group = SynthesisAttributeGroup {
                    id,
                    category_id: r.i32("item_rnd_attr_category_id")?,
                    unit_attribute_id: r.i32("unit_attribute_id")?,
                    unit_modifier_type_id: r.i32("unit_modifier_type_id")?,
                    weight: r.i32("weight")?,
                };
                if d.groups.insert(id, group).is_some() {
                    return Err(rusqlite::Error::InvalidParameterName(format!(
                        "duplicate item_rnd_attr_unit_modifier_groups {id} (Dictionary.Add)"
                    )));
                }
                d.groups_by_category
                    .entry(group.category_id)
                    .or_default()
                    .push(id);
                Ok(())
            },
        )?;

        for_each_row(
            conn,
            "SELECT group_id, grade_id, min, max FROM item_rnd_attr_unit_modifiers",
            [],
            |r| {
                let key = (r.u32("group_id")?, r.u8("grade_id")?);
                let range = (r.i32("min")?, r.i32("max")?);
                d.attribute_ranges.entry(key).or_insert(range);
                Ok(())
            },
        )?;
        Ok(d)
    }

    /// `ItemGameData.TryPlanSynthesis(target, first, second, out plan)`:
    /// `None` = `false` (`BagInvalidItem`). `items` resolves the item templates.
    pub fn plan_synthesis(
        &self,
        items: &ItemData,
        target: &Item,
        first: &Item,
        second: &Item,
    ) -> Option<SynthesisPlan> {
        let target_template = items.template(target.template_id)?;
        let target_equip = target_template.equip()?;
        let category_id = target_equip.item_rnd_attr_category_id;
        let category = self.categories.get(&category_id)?;
        if category.currency_id != 0 {
            return None;
        }
        let current = GRADE_ORDER.iter().position(|&g| g == target.grade)? as i32;
        let max = GRADE_ORDER
            .iter()
            .position(|&g| g == category.max_evolving_grade)? as i32;
        if current > max {
            return None;
        }
        let grade = *self.grades.get(&(category_id, target.grade))?;
        if grade.gold_multiplier < 0 {
            return None;
        }
        let cap = *self
            .grades
            .get(&(category_id, category.max_evolving_grade))?;
        if cap.experience_threshold <= 0 {
            return None;
        }
        let first_gain = self.material_experience(items, category_id, target.grade, first)?;
        let second_gain = self.material_experience(items, category_id, target.grade, second)?;

        let floor = self.experience_floor(category_id, current);
        let mut before = i64::from(target.details.remaining_experience);
        if before < floor {
            before = before.saturating_add(floor);
        }
        let after = before
            .saturating_add(i64::from(first_gain))
            .saturating_add(i64::from(second_gain))
            .min(i64::from(cap.experience_threshold));
        if after <= before {
            return None;
        }
        let copper = (after - before).checked_mul(i64::from(grade.gold_multiplier))? / 1000;
        if copper > i64::from(i32::MAX) {
            return None;
        }

        let mut next = current;
        let mut upgraded = grade;
        while next < max && i64::from(upgraded.experience_threshold) <= after {
            next += 1;
            upgraded = *self
                .grades
                .get(&(category_id, GRADE_ORDER[next as usize]))?;
        }

        Some(SynthesisPlan {
            experience: u32::try_from(after).ok()?,
            grade: GRADE_ORDER[next as usize],
            copper: copper as i32,
            new_attributes: upgraded
                .attribute_count
                .saturating_sub(grade.attribute_count)
                .max(0),
        })
    }

    /// `ItemGameData.TryGetMaterialExperience(targetCategory, targetGrade, item, out exp)`.
    fn material_experience(
        &self,
        items: &ItemData,
        target_category: i32,
        target_grade: u8,
        item: &Item,
    ) -> Option<i32> {
        let template = items.template(item.template_id)?;
        let equip = template.equip()?;
        let material_category = equip.item_rnd_attr_category_id;
        let impl_id = template.impl_id;
        if !self
            .materials
            .contains(&(target_category, material_category, impl_id))
        {
            return None;
        }
        let category = self.categories.get(&material_category)?;
        let grade = self.grades.get(&(material_category, item.grade))?;
        if grade.gain <= 0 {
            return None;
        }
        let limit = category.material_grade_limit;
        let difference = i32::from(target_grade) - i32::from(item.grade);
        if limit != i32::from(u8::MAX) && (difference < 0.min(limit) || difference > 0.max(limit)) {
            return None;
        }
        // Equipment materials contribute half their catalog gain; stones the full gain.
        let experience = if impl_id == item_impl::MISC {
            grade.gain
        } else {
            grade.gain / 2
        };
        (experience > 0).then_some(experience)
    }

    /// `ItemGameData.TryPickSynthesisAttributes(item, plan, out added)`: rolls the new attribute
    /// group for each free evolved slot (5 slots at `GemIds[13..18]`).
    pub fn pick_synthesis_attributes(
        &self,
        items: &ItemData,
        item: &Item,
        plan: SynthesisPlan,
        rng: &mut dyn LootRng,
    ) -> Option<Vec<(usize, SynthesisAttribute)>> {
        let mut added = Vec::new();
        if plan.new_attributes == 0 {
            return Some(added);
        }
        let category_id = items
            .template(item.template_id)?
            .equip()?
            .item_rnd_attr_category_id;
        let groups = self.groups_by_category.get(&category_id)?;
        let slots = item.details.gem_ids.get(13..18)?;
        let mut used = HashSet::new();
        for &id in slots {
            if id != 0 {
                if let Some(group) = self
                    .groups
                    .get(&id)
                    .filter(|g| g.category_id == category_id)
                {
                    used.insert(group.unit_attribute_id);
                }
            }
        }
        let wanted = usize::try_from(plan.new_attributes.max(0)).unwrap_or(0);
        for (index, &slot_group) in slots.iter().enumerate() {
            if added.len() >= wanted {
                break;
            }
            if slot_group != 0 {
                continue;
            }
            let mut candidates: Vec<(SynthesisAttribute, i32)> = Vec::new();
            let mut total: i64 = 0;
            for &group_id in groups {
                let Some(group) = self.groups.get(&group_id) else {
                    continue;
                };
                if group.weight <= 0 || used.contains(&group.unit_attribute_id) {
                    continue;
                }
                let Some(attribute) = self.attribute(group, plan.grade, plan.experience, true)
                else {
                    continue;
                };
                candidates.push((attribute, group.weight));
                total = total.checked_add(i64::from(group.weight))?;
            }
            if total <= 0 {
                return None;
            }
            let mut ticket = rng.next_below_i64(total);
            for (attribute, weight) in candidates {
                if ticket < i64::from(weight) {
                    used.insert(attribute.unit_attribute_id);
                    added.push((index, attribute));
                    break;
                }
                ticket -= i64::from(weight);
            }
        }
        (added.len() == wanted).then_some(added)
    }

    /// `ItemGameData.TryGetSynthesisAttribute(item, groupId, out attribute)`: resolves an
    /// evolved slot's group id against the item's current grade/experience.
    pub fn synthesis_attribute(
        &self,
        items: &ItemData,
        item: &Item,
        group_id: u32,
    ) -> Option<SynthesisAttribute> {
        let category_id = items
            .template(item.template_id)?
            .equip()?
            .item_rnd_attr_category_id;
        if !self.synthesis_targets.contains(&category_id) {
            return None;
        }
        let group = self.groups.get(&group_id)?;
        if group.category_id != category_id {
            return None;
        }
        self.attribute(group, item.grade, item.details.remaining_experience, false)
    }

    /// `ItemGameData.TryGetAttribute(group, grade, experience, out attribute, selecting)`.
    fn attribute(
        &self,
        group: &SynthesisAttributeGroup,
        grade: u8,
        experience: u32,
        selecting: bool,
    ) -> Option<SynthesisAttribute> {
        let &(minimum, maximum) = self.attribute_ranges.get(&(group.id, grade))?;
        if selecting
            && ((minimum == 0 && maximum == 0)
                || i64::from(minimum).abs() > i64::from(maximum).abs())
        {
            return None;
        }
        let mut value = minimum;
        if minimum != maximum {
            if let Some(current) = self.grades.get(&(group.category_id, grade)) {
                let grade_index = GRADE_ORDER
                    .iter()
                    .position(|&g| g == grade)
                    .map_or(-1, |i| i as i32);
                let floor = self.experience_floor(group.category_id, grade_index);
                let width = i64::from(current.experience_threshold) - floor;
                if width > 0 {
                    let progress = (i64::from(experience) - floor) as f32 / width as f32;
                    value = (minimum as f32
                        + (i64::from(maximum) - i64::from(minimum)) as f32 * progress)
                        as i32;
                }
            }
        }
        Some(SynthesisAttribute {
            group_id: group.id,
            unit_attribute_id: group.unit_attribute_id,
            unit_modifier_type_id: group.unit_modifier_type_id,
            value,
        })
    }

    /// `ItemGameData.GetExperienceFloor(categoryId, gradeIndex)`.
    fn experience_floor(&self, category_id: i32, grade_index: i32) -> i64 {
        if grade_index > 0 {
            let Some(&prev) = GRADE_ORDER.get((grade_index - 1) as usize) else {
                return 0;
            };
            self.grades
                .get(&(category_id, prev))
                .map_or(0, |g| i64::from(g.experience_threshold))
        } else {
            0
        }
    }
}

/// `EquipItem.HasActiveRandomAttributes(now)`: whether the item's evolved random attributes
/// apply (`ItemRndAttrCategoryId > 0`; lifetime 0 = forever, otherwise within the lifetime from
/// `ChargeTime` or `ChargeStartTime`).
pub fn has_active_random_attributes(items: &ItemData, item: &Item, now_secs: i64) -> bool {
    let Some(template) = items.template(item.template_id) else {
        return false;
    };
    let Some(equip) = template.equip() else {
        return false;
    };
    if equip.item_rnd_attr_category_id <= 0 {
        return false;
    }
    if equip.rnd_attr_unit_modifier_lifetime == 0 {
        return true;
    }
    let charge_start = if item.details.charge_time > 0 {
        item.details.charge_time
    } else {
        item.charge_start_time
    };
    let elapsed = now_secs.saturating_sub(charge_start);
    elapsed >= 0 && elapsed < i64::from(equip.rnd_attr_unit_modifier_lifetime).saturating_mul(60)
}
