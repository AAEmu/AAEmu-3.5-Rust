//! 3.5 heir-skill selections (`CharacterSkills.Heir`):
//! `CSActivateHeirSkillPacket` (0x08A), `CSResetHeirSkillPacket` (0x0F3),
//! `SCActivatedHeirSkillPacket` (0x18A), `SCResetHeirSkillPacket` (0x22B) and the heir list of
//! `SCHeirSkillListPacket` (0x0A3).

use std::collections::HashMap;

use aaemu_commons::{Marshal, PacketStream};
use futures::future::BoxFuture;

use crate::data::formulas::FormulaKind;
use crate::data::skills::HeirSkill;
use crate::error::Result;
use crate::models::char_data::ability;
use crate::models::character::Character;
use crate::models::container::slot_type;
use crate::models::item_task::task_type;
use crate::net::connection::GameConnection;
use crate::net::packet::LEVEL_ENCRYPTED;
use crate::net::registry::ClientPacket;
use crate::opcodes::sc;
use crate::packets::packet_def;
use crate::packets::world::{HeirSkillEntry, SCHeirSkillListPacket};
use crate::server::GameServer;
use crate::systems::economy::inventory::{self, ItemTxn};
use crate::world::PlayerRef;

/// `ExperienceManager.HeirUnlockLevel`.
pub const HEIR_UNLOCK_ABILITY_LEVEL: u8 = 55;

/// `CharacterSkills.HeirSkillResetKind`.
pub const RESET_KIND_ALL: u32 = 1;
pub const RESET_KIND_ABILITY: u32 = 2;
pub const RESET_KIND_SUCCESSOR: u32 = 3;

/// `SCActivatedHeirSkillPacket(groupId, successorId, isChange)`: `u16 groupId,
/// u16 successorId, bool isChange`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCActivatedHeirSkillPacket {
    pub group_id: u16,
    pub successor_id: u16,
    pub is_change: bool,
}
packet_def!(
    SCActivatedHeirSkillPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCActivatedHeirSkillPacket
);
impl Marshal for SCActivatedHeirSkillPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u16(self.group_id)
            .write_u16(self.successor_id)
            .write_bool(self.is_change);
    }
}

/// `SCResetHeirSkillPacket(resetKind, successorId, ability)`: the proxy writes
/// `u32 resetKind, u16 successorId, u8 ability` (the C# `_type` is the successor id).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCResetHeirSkillPacket {
    pub reset_kind: u32,
    pub successor_id: u16,
    pub ability: u8,
}
packet_def!(
    SCResetHeirSkillPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCResetHeirSkillPacket
);
impl Marshal for SCResetHeirSkillPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.reset_kind)
            .write_u16(self.successor_id)
            .write_u8(self.ability);
    }
}

/// `CanSelectHeirSkill`.
fn can_select_heir_skill(server: &GameServer, c: &Character, heir: &HeirSkill) -> bool {
    has_unlocked_step(server, c, heir)
        && has_skill(c, heir.origin_id)
        && has_active_ability(c, heir.ability)
        && heir_ability_level(server, c, heir.ability) >= HEIR_UNLOCK_ABILITY_LEVEL
}

/// `HasUnlockedStep`.
fn has_unlocked_step(server: &GameServer, c: &Character, heir: &HeirSkill) -> bool {
    c.unit.heir_level > 0
        && server
            .game_data
            .experience
            .heir_level_template(i32::from(c.unit.heir_level))
            .is_some_and(|t| t.step >= i32::from(heir.step))
}

/// `Skills.ContainsKey(heir.OriginId)`.
fn has_skill(c: &Character, skill_id: u16) -> bool {
    let id = u32::from(skill_id);
    c.skills.skills.iter().any(|s| s.id == id)
}

/// `HasActiveAbility(heir.Ability)`.
fn has_active_ability(c: &Character, ability: u8) -> bool {
    ability != ability::NONE
        && (c.ability1 == ability || c.ability2 == ability || c.ability3 == ability)
}

/// `GetHeirAbilityLevel(ability)`: the ability's experience level (`0` without a saved entry).
fn heir_ability_level(server: &GameServer, c: &Character, ability: u8) -> u8 {
    let Some(entry) = c.abilities.abilities.iter().find(|a| a.id == ability) else {
        return 0;
    };
    server
        .game_data
        .experience
        .level_from_exp_any(entry.exp, false)
        .map_or(0, |(level, _)| level)
}

/// `CanResetHeirSkills`: not in battle, no running skill task, no active skill controller.
fn can_reset_heir_skills(c: &Character) -> bool {
    !c.unit.is_in_battle
        && c.unit.skill_state.skill_task.is_none()
        && c.unit.skill_state.active_skill_controller.is_none()
}

/// `BuildHeirSkillListPacket`: the selections still unlocked, learned, of an active ability.
pub fn build_heir_skill_list(server: &GameServer, c: &Character) -> SCHeirSkillListPacket {
    let entries = c
        .skills
        .heir_selections
        .iter()
        .filter(|selection| {
            has_unlocked_step(server, c, selection)
                && has_skill(c, selection.origin_id)
                && has_active_ability(c, selection.ability)
        })
        .map(|selection| {
            let ability_level = i32::from(heir_ability_level(server, c, selection.ability));
            let required = i32::from(selection.required_ability_level);
            let rank = if ability_level < required {
                0
            } else if selection.level_step == 0 {
                1
            } else {
                ((ability_level - required) / i32::from(selection.level_step) + 1) as u32
            };
            HeirSkillEntry {
                group_id: selection.group_id,
                origin_id: selection.origin_id,
                successor_id: selection.successor_id,
                skill_level: rank,
                ability: selection.ability,
                high_ability: selection.high_ability,
                is_active: true,
            }
        })
        .collect();
    SCHeirSkillListPacket { entries }
}

/// `LoadHeirSkills` row: every stored row marks the selections dirty (even when the row is
/// rejected), and the selection is kept only for an authored heir whose origin is learned and
/// whose ability is active.
pub fn note_loaded_heir_selection(
    server: &GameServer,
    c: &mut Character,
    group_id: u16,
    successor_id: u16,
) {
    c.skills.heir_selections_dirty = true;
    let Some(heir) = server
        .game_data
        .skills
        .heir_skill(u32::from(successor_id))
        .copied()
    else {
        return;
    };
    if heir.group_id != group_id
        || !has_skill(c, heir.origin_id)
        || !has_active_ability(c, heir.ability)
    {
        return;
    }
    if c.skills
        .heir_selections
        .iter()
        .any(|s| s.group_id == group_id)
    {
        return;
    }
    c.skills.heir_selections.push(heir);
}

/// `PayHeirResetCost(selectionCount)`: formula 52 (`ResetHeirSkillCost`) with the 3.5 client's
/// constants `reset_heir_skill_cost = 100` and `reset_heir_skill_count = selectionCount`,
/// `Math.Round` (banker's rounding), `0 < cost <= int.MaxValue` and the inventory gold debit
/// (`ItemTaskType.HeirSkillReset`).
fn reset_cost(server: &GameServer, heir_level: u8, selection_count: usize) -> Option<i32> {
    let formula = server
        .game_data
        .formulas
        .get_formula_by_kind(FormulaKind::ResetHeirSkillCost)?;
    let params: HashMap<&str, f64> = [
        ("heir_level", f64::from(heir_level)),
        ("reset_heir_skill_cost", 100.0),
        ("reset_heir_skill_count", selection_count as f64),
    ]
    .into_iter()
    .collect();
    let cost = formula.evaluate(&params).round_ties_even();
    if cost.is_nan() || cost <= 0.0 || cost > f64::from(i32::MAX) {
        return None;
    }
    Some(cost as i32)
}

fn pay_heir_reset_cost(
    server: &GameServer,
    p: &PlayerRef,
    heir_level: u8,
    selection_count: usize,
) -> bool {
    let Some(cost) = reset_cost(server, heir_level, selection_count) else {
        return false;
    };
    let mut txn = ItemTxn::begin(server);
    let paid = inventory::change_money(
        &mut txn.out(),
        p,
        slot_type::INVENTORY,
        slot_type::NONE,
        cost,
        task_type::HEIR_SKILL_RESET,
    );
    drop(txn);
    paid
}

/// `CharacterSkills.TryActivateHeirSkill(groupId, successorId, isChange)`.
pub fn try_activate_heir_skill(
    server: &GameServer,
    p: &PlayerRef,
    group_id: u16,
    successor_id: u16,
    is_change: bool,
) -> bool {
    let Some(heir) = server
        .game_data
        .skills
        .heir_skill(u32::from(successor_id))
        .copied()
    else {
        return false;
    };
    if heir.group_id != group_id {
        return false;
    }
    let heir_level = {
        let c = p.data();
        if !can_select_heir_skill(server, &c, &heir) {
            return false;
        }
        let previous = c
            .skills
            .heir_selections
            .iter()
            .find(|s| s.group_id == group_id)
            .copied();
        let has_selection = previous.is_some();
        if has_selection != is_change
            || previous.is_some_and(|prev| prev.successor_id == successor_id)
        {
            return false;
        }
        let previous_points = previous.map_or(0, |prev| i32::from(prev.points));
        let mut points = i32::from(heir.points) - previous_points;
        for selection in &c.skills.heir_selections {
            points += i32::from(selection.points);
        }
        if points > i32::from(c.unit.heir_level) {
            return false;
        }
        if is_change && !can_reset_heir_skills(&c) {
            return false;
        }
        c.unit.heir_level
    };
    if is_change && !pay_heir_reset_cost(server, p, heir_level, 1) {
        return false;
    }
    {
        let mut c = p.data();
        if let Some(slot) = c
            .skills
            .heir_selections
            .iter_mut()
            .find(|s| s.group_id == group_id)
        {
            *slot = heir;
        } else {
            c.skills.heir_selections.push(heir);
        }
        c.skills.heir_selections_dirty = true;
    }
    p.send(SCActivatedHeirSkillPacket {
        group_id,
        successor_id,
        is_change,
    });
    true
}

fn matches_reset(selection: &HeirSkill, kind: u32, ability: u8, successor_id: u16) -> bool {
    kind == RESET_KIND_ALL
        || (kind == RESET_KIND_ABILITY && selection.ability == ability)
        || (kind == RESET_KIND_SUCCESSOR && selection.successor_id == successor_id)
}

/// `CharacterSkills.TryResetHeirSkills(resetKind, ability, successorId)`.
pub fn try_reset_heir_skills(
    server: &GameServer,
    p: &PlayerRef,
    reset_kind: u32,
    ability: u8,
    successor_id: u16,
) -> bool {
    if !matches!(
        reset_kind,
        RESET_KIND_ALL | RESET_KIND_ABILITY | RESET_KIND_SUCCESSOR
    ) {
        return false;
    }
    let (removals, heir_level) = {
        let c = p.data();
        if !can_reset_heir_skills(&c) {
            return false;
        }
        let count = c
            .skills
            .heir_selections
            .iter()
            .filter(|s| matches_reset(s, reset_kind, ability, successor_id))
            .count();
        (count, c.unit.heir_level)
    };
    if removals == 0 || !pay_heir_reset_cost(server, p, heir_level, removals) {
        return false;
    }
    {
        let mut c = p.data();
        c.skills
            .heir_selections
            .retain(|s| !matches_reset(s, reset_kind, ability, successor_id));
    }
    p.send(SCResetHeirSkillPacket {
        reset_kind,
        successor_id,
        ability,
    });
    true
}

/// `RemoveHeirSkills(HeirSkillResetKind.Ability, ability, 0)` (no charge), used by
/// `CharacterSkills.Reset(ability)`. Returns whether any selection was removed.
pub fn remove_heir_skills_for_ability(c: &mut Character, ability: u8) -> bool {
    let before = c.skills.heir_selections.len();
    c.skills.heir_selections.retain(|s| s.ability != ability);
    c.skills.heir_selections.len() != before
}

/// `CSActivateHeirSkillPacket` (0x08A): `u16 groupId, u16 successorId, bool isChange`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CSActivateHeirSkillPacket {
    pub group_id: u16,
    pub successor_id: u16,
    pub is_change: bool,
}

impl ClientPacket for CSActivateHeirSkillPacket {
    const NAME: &'static str = "CSActivateHeirSkillPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            group_id: s.read_u16()?,
            successor_id: s.read_u16()?,
            is_change: s.read_bool()?,
        })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            if let Some(p) = conn.active_char.clone() {
                try_activate_heir_skill(
                    server,
                    &p,
                    self.group_id,
                    self.successor_id,
                    self.is_change,
                );
            }
            Ok(())
        })
    }
}

/// `CSResetHeirSkillPacket` (0x0F3): `u32 kind, u8 ability, u16 successorId`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CSResetHeirSkillPacket {
    pub kind: u32,
    pub ability: u8,
    pub successor_id: u16,
}

impl ClientPacket for CSResetHeirSkillPacket {
    const NAME: &'static str = "CSResetHeirSkillPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            kind: s.read_u32()?,
            ability: s.read_u8()?,
            successor_id: s.read_u16()?,
        })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            if let Some(p) = conn.active_char.clone() {
                try_reset_heir_skills(server, &p, self.kind, self.ability, self.successor_id);
            }
            Ok(())
        })
    }
}

pub fn register(reg: &mut crate::net::registry::PacketRegistry) {
    reg.register::<CSActivateHeirSkillPacket>(
        LEVEL_ENCRYPTED,
        crate::opcodes::cs::CSActivateHeirSkillPacket,
    );
    reg.register::<CSResetHeirSkillPacket>(
        LEVEL_ENCRYPTED,
        crate::opcodes::cs::CSResetHeirSkillPacket,
    );
}
