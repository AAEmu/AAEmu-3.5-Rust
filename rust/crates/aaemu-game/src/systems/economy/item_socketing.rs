//! `ItemGameData.LoadSocketing` / `IsDeterministicSocketingMaterial` /
//! `GetDeterministicSocketingPlan` (`ItemGameData.Socketing.cs`, 3.5): the ordinary socketing
//! skill's deterministic plan over `item_sockets`, `item_socket_level_limits`,
//! `item_socket_chances`, `equip_slot_group_maps`, `item_socket_num_limits`,
//! `equip_slot_enchanting_costs`, `content_configs` id 62 and `item_enchant_ratios` (ratio
//! group 1 `grade_enchant_cost` values).
//!
//! The execution path that consumes this plan (`ItemSocketing.Execute` value1 == 1,
//! `ItemContainer.SocketEquipment`, `SkillObjectItemSocketingSupport`) is M5.2 behaviour and is
//! wired separately; this module keeps the data and the pure plan calculation testable.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension};

use crate::data::formulas::{FormulaKind, FormulaManager};
use crate::data::items::{ItemData, TemplateKind};
use crate::data::sqlite::for_each_row;
use crate::models::item::Item;

use super::error_message;

/// `ItemGameData.SocketingMaterial`: one deterministic socketing lunagem.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SocketingMaterial {
    pub slot_group: u32,
    pub minimum_level: i32,
    pub cost_ratio: i32,
}

/// `ItemGameData.SocketingSlot`: capacity and equip-slot enchanting cost of a slot type/grade.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SocketingSlot {
    pub capacity: i32,
    pub enchant_cost: i32,
}

/// `ItemGameData` socketing tables (`_deterministicSocketingMaterials`,
/// `_socketingSlotsByGroup`, `_socketingSlots`, `_socketingGradeCosts`,
/// `_socketingMinimumEquipmentLevel`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SocketingData {
    pub minimum_equipment_level: i32,
    /// `item_id -> deterministic material` (`TryAdd`, first row wins).
    pub materials: HashMap<u32, SocketingMaterial>,
    /// `(equip_slot_group_id, equip_slot_type_id)` pairs.
    pub slots_by_group: HashSet<(u32, u32)>,
    /// `(slot_id, grade_id) -> slot info` (`TryAdd`).
    pub slots: HashMap<(u32, u8), SocketingSlot>,
    /// `grade -> grade_enchant_cost` of `item_enchant_ratio_group_id = 1` (`TryAdd`).
    pub grade_costs: HashMap<u8, i32>,
}

impl SocketingData {
    /// `ItemGameData.LoadSocketing`: returns empty data unless all nine tables exist and
    /// `content_configs` id 62 is a positive `int` value.
    pub fn load(conn: &Connection) -> rusqlite::Result<Self> {
        let present: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_schema WHERE type = 'table' AND name IN ( \
             'items', 'item_sockets', 'item_socket_level_limits', 'item_socket_chances', \
             'equip_slot_group_maps', 'item_socket_num_limits', 'equip_slot_enchanting_costs', \
             'item_enchant_ratios', 'content_configs')",
            [],
            |r| r.get(0),
        )?;
        if present != 9 {
            return Ok(Self::default());
        }
        let minimum_level: Option<i64> = conn
            .query_row("SELECT value FROM content_configs WHERE id = 62", [], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(minimum_level) = minimum_level.filter(|v| *v > 0 && *v <= i64::from(i32::MAX))
        else {
            return Ok(Self::default());
        };
        let mut d = Self {
            minimum_equipment_level: minimum_level as i32,
            ..Self::default()
        };

        for_each_row(
            conn,
            "SELECT socket.item_id, socket.equip_slot_group_id, levels.level, chances.cost_ratio \
             FROM item_sockets socket \
             JOIN items item ON item.id = socket.item_id \
             JOIN item_socket_level_limits levels ON levels.item_id = socket.item_id \
             JOIN item_socket_chances chances ON chances.id = socket.item_socket_chance_id \
             WHERE socket.item_socket_chance_id = 3 AND socket.equip_item_tag_id = 0 \
               AND socket.equip_item_id = 0 AND item.use_skill_id = 23728 \
               AND item.use_skill_as_reagent = 1 AND item.impl_id = 21",
            [],
            |r| {
                d.materials
                    .entry(r.u32("item_id")?)
                    .or_insert(SocketingMaterial {
                        slot_group: r.u32("equip_slot_group_id")?,
                        minimum_level: r.i32("level")?,
                        cost_ratio: r.i32("cost_ratio")?,
                    });
                Ok(())
            },
        )?;

        for_each_row(
            conn,
            "SELECT equip_slot_group_id, equip_slot_type_id FROM equip_slot_group_maps",
            [],
            |r| {
                d.slots_by_group
                    .insert((r.u32("equip_slot_group_id")?, r.u32("equip_slot_type_id")?));
                Ok(())
            },
        )?;

        for_each_row(
            conn,
            "SELECT limits.slot_id, limits.grade_id, limits.num_socket, costs.cost \
             FROM item_socket_num_limits limits \
             JOIN equip_slot_enchanting_costs costs ON costs.slot_type_id = limits.slot_id",
            [],
            |r| {
                let grade = u8::try_from(r.i32("grade_id")?).map_err(|_| {
                    rusqlite::Error::InvalidParameterName(format!(
                        "item_socket_num_limits: grade out of range: {}",
                        r.i32("grade_id").unwrap_or(-1)
                    ))
                })?;
                d.slots
                    .entry((r.u32("slot_id")?, grade))
                    .or_insert(SocketingSlot {
                        capacity: r.i32("num_socket")?,
                        enchant_cost: r.i32("cost")?,
                    });
                Ok(())
            },
        )?;

        for_each_row(
            conn,
            "SELECT grade, grade_enchant_cost FROM item_enchant_ratios \
             WHERE item_enchant_ratio_group_id = 1",
            [],
            |r| {
                let grade = u8::try_from(r.i32("grade")?).map_err(|_| {
                    rusqlite::Error::InvalidParameterName(format!(
                        "item_enchant_ratios: grade out of range: {}",
                        r.i32("grade").unwrap_or(-1)
                    ))
                })?;
                d.grade_costs
                    .entry(grade)
                    .or_insert(r.i32("grade_enchant_cost")?);
                Ok(())
            },
        )?;

        Ok(d)
    }

    /// `ItemGameData.GetDeterministicSocketingPlan(target, material, out slot, out copper)`:
    /// `Ok((slot, copper))` or the `ErrorMessageType` (`BagInvalidItem` / `ItemSocketsFull`).
    pub fn plan(
        &self,
        items: &ItemData,
        formulas: &FormulaManager,
        target: &Item,
        material: &Item,
    ) -> Result<(i32, i32), i16> {
        let Some(target_template) = items.template(target.template_id) else {
            return Err(error_message::BAG_INVALID_ITEM);
        };
        let slot_type_id = match &target_template.kind {
            TemplateKind::Armor(e) | TemplateKind::Weapon(e) | TemplateKind::Accessory(e) => {
                e.slot_type_id
            }
            _ => return Err(error_message::BAG_INVALID_ITEM),
        };
        let Some(material_template) = items.template(material.template_id) else {
            return Err(error_message::BAG_INVALID_ITEM);
        };
        let Some(socket) = self.materials.get(&material_template.id) else {
            return Err(error_message::BAG_INVALID_ITEM);
        };
        if target_template.level < self.minimum_equipment_level
            || target_template.level.max(target_template.level_requirement) < socket.minimum_level
        {
            return Err(error_message::BAG_INVALID_ITEM);
        }
        if !self
            .slots_by_group
            .contains(&(socket.slot_group, slot_type_id))
        {
            return Err(error_message::BAG_INVALID_ITEM);
        }
        let Some(slot_info) = self.slots.get(&(slot_type_id, target.grade)) else {
            return Err(error_message::BAG_INVALID_ITEM);
        };
        let Some(&grade_cost) = self.grade_costs.get(&target.grade) else {
            return Err(error_message::BAG_INVALID_ITEM);
        };

        // `EquipItem.SocketGemIds` is `GemIds[4..13]` (nine sockets).
        let sockets = target.details.gem_ids.get(4..13).unwrap_or(&[]);
        let occupied = sockets.iter().filter(|&&gem| gem != 0).count() as i32;
        if occupied >= slot_info.capacity {
            return Err(error_message::ITEM_SOCKETS_FULL);
        }
        let cap = usize::try_from(slot_info.capacity)
            .unwrap_or(0)
            .min(sockets.len());
        let Some(slot) = sockets[..cap].iter().position(|&gem| gem == 0) else {
            return Err(error_message::ITEM_SOCKETS_FULL);
        };

        let Some(formula) = formulas.get_formula_by_kind(FormulaKind::ItemSocketingCost) else {
            return Err(error_message::BAG_INVALID_ITEM);
        };
        let params: HashMap<&str, f64> = [
            ("item_level", f64::from(target_template.level)),
            ("item_grade", f64::from(grade_cost)),
            ("equip_slot_enchant_cost", f64::from(slot_info.enchant_cost)),
            ("item_used_socket", f64::from(occupied)),
            ("socket_item_level", f64::from(material_template.level)),
        ]
        .into_iter()
        .collect();
        let price = formula.evaluate(&params) * f64::from(socket.cost_ratio) / 100.0;
        if !price.is_finite() || !(1.0..=f64::from(i32::MAX)).contains(&price) {
            return Err(error_message::BAG_INVALID_ITEM);
        }
        Ok((slot as i32, price as i32))
    }
}
