//! 3.5 high-ability resource (`Unit.HighAbilityRsc` / `MaxHighAbilityRsc`):
//! `ChangeHighAbilityResource`, `TrySpendHighAbilityResource`, `BroadcastHighAbilityResource`,
//! `Skill.IsHighAbilityResourceInRange` and `CharacterAbilities.IsHighAbilityActive`.

use std::collections::HashMap;

use crate::data::formulas::FormulaKind;
use crate::models::character::Character;
use crate::models::container::slot_type;
use crate::models::item_task::task_type;
use crate::models::unit::{UnitAttribute, UnitBase};
use crate::packets::world::SCUnitPointsPacket;
use crate::server::GameServer;
use crate::systems::economy::inventory::{self, ItemTxn};
use crate::world::{now_ms, PlayerRef, WorldObject};

use super::broadcast;
use super::geometry::{self, Target};
use super::packets::SCHighAbilityActivedPacket;
use super::unit_reqs;

/// `Buff.HighAbilityPointsPerCharge`.
pub const POINTS_PER_CHARGE: i32 = 100;
/// `Unit._maxHighAbilityRsc` default.
const BASE_MAX_HIGH_ABILITY_RSC: f64 = 400.0;
/// `AbilityType.None`.
const ABILITY_NONE: u8 = crate::data::skills::ABILITY_NONE;
/// `AbilityType.General`.
const ABILITY_GENERAL: i32 = 0;

/// `Skill.IsHighAbilityResourceInRange(resource, minimum, maximum)`: a zero range is
/// unrestricted; otherwise the stored resource is measured in whole hundreds (charges).
pub fn in_range(resource: i32, minimum: i32, maximum: i32) -> bool {
    if minimum == 0 && maximum == 0 {
        return true;
    }
    let level = resource.max(0) / POINTS_PER_CHARGE;
    level >= minimum && level <= maximum
}

/// `CharacterAbilities.IsHighAbilityActive(kind, ability)`.
pub fn is_high_ability_active(character: &Character, kind: i32, ability: i32) -> bool {
    if kind != 1 {
        return false;
    }
    let active = [
        character.high_ability1,
        character.high_ability2,
        character.high_ability3,
    ];
    if ability == ABILITY_GENERAL {
        return active
            .iter()
            .any(|&a| a != ABILITY_NONE && i32::from(a) != ABILITY_GENERAL);
    }
    ability != 0 && active.iter().any(|&a| i32::from(a) == ability)
}

fn clamp_max(value: f64) -> i32 {
    if value.is_nan() {
        return 0;
    }
    value.clamp(0.0, f64::from(i32::MAX)) as i32
}

fn base_max(unit: &UnitBase, now: i64) -> i32 {
    clamp_max(unit.calculate_with_bonuses(
        BASE_MAX_HIGH_ABILITY_RSC,
        UnitAttribute::MaxHighAbilityResource,
        now,
    ))
}

fn character_max(server: &GameServer, character: &Character, now: i64) -> i32 {
    let base = match server.game_data.skills.try_get_high_ability_capacity(
        character.high_ability1,
        character.high_ability2,
        character.high_ability3,
    ) {
        Some(capacity) => f64::from(capacity),
        None => BASE_MAX_HIGH_ABILITY_RSC,
    };
    clamp_max(character.unit.calculate_with_bonuses(
        base,
        UnitAttribute::MaxHighAbilityResource,
        now,
    ))
}

fn next_value(current: i32, change: i32, maximum: i32) -> i32 {
    let maximum = i64::from(maximum.max(0));
    (i64::from(current) + i64::from(change)).clamp(0, maximum) as i32
}

fn points_packet(obj_id: u32, hp: i32, mp: i32, high_ability_rsc: i32) -> SCUnitPointsPacket {
    SCUnitPointsPacket {
        obj_id,
        hp,
        mp,
        high_ability_rsc,
    }
}

/// Current `Unit.HighAbilityRsc` without holding any caller lock.
pub fn current(unit: &WorldObject) -> i32 {
    if !unit.is_unit() {
        return 0;
    }
    match unit {
        WorldObject::Player(p) => p.data().unit.high_ability_rsc,
        _ => unit.with_unit(|u| u.unit().high_ability_rsc).unwrap_or(0),
    }
}

/// `Unit.MaxHighAbilityRsc` (character override uses its three active high abilities).
pub fn max(server: &GameServer, unit: &WorldObject) -> i32 {
    if !unit.is_unit() {
        return 0;
    }
    let now = now_ms();
    match unit {
        WorldObject::Player(p) => character_max(server, &p.data(), now),
        _ => unit
            .with_unit(|u| base_max(u.unit(), now))
            .unwrap_or_else(|| clamp_max(BASE_MAX_HIGH_ABILITY_RSC)),
    }
}

/// `Unit.ChangeHighAbilityResource(change)`: clamps to `0..=MaxHighAbilityRsc` and tells
/// surrounding players (including the owner) with `SCUnitPointsPacket` when the value changed.
pub fn change(server: &GameServer, unit: &WorldObject, change: i32) {
    if change == 0 || !unit.is_unit() {
        return;
    }
    let now = now_ms();
    let packet = match unit {
        WorldObject::Player(p) => {
            let mut c = p.data();
            let maximum = character_max(server, &c, now);
            let current = c.unit.high_ability_rsc;
            let next = next_value(current, change, maximum);
            if next == current {
                return;
            }
            c.unit.high_ability_rsc = next;
            points_packet(p.obj_id, c.unit.hp, c.unit.mp, next)
        }
        _ => {
            let result = unit.with_unit(|d| {
                let maximum = base_max(d.unit(), now);
                let u = d.unit_mut();
                let current = u.high_ability_rsc;
                let next = next_value(current, change, maximum);
                if next == current {
                    return None;
                }
                u.high_ability_rsc = next;
                Some((u.hp, u.mp, next))
            });
            let Some(Some((hp, mp, value))) = result else {
                return;
            };
            points_packet(unit.obj_id(), hp, mp, value)
        }
    };
    broadcast(server, unit, &packet, true);
}

/// `Unit.TrySpendHighAbilityResource(amount, out remaining)`: spending requires at least
/// `amount` points; on success the decremented value is broadcast and returned.
pub fn try_spend(server: &GameServer, unit: &WorldObject, amount: i32) -> Option<i32> {
    if amount <= 0 || !unit.is_unit() {
        return None;
    }
    let packet = match unit {
        WorldObject::Player(p) => {
            let mut c = p.data();
            let current = c.unit.high_ability_rsc;
            if current < amount {
                return None;
            }
            let remaining = current - amount;
            c.unit.high_ability_rsc = remaining;
            points_packet(p.obj_id, c.unit.hp, c.unit.mp, remaining)
        }
        _ => {
            let remaining = unit.with_unit(|d| {
                let u = d.unit_mut();
                let current = u.high_ability_rsc;
                if current < amount {
                    return None;
                }
                let remaining = current - amount;
                u.high_ability_rsc = remaining;
                Some(remaining)
            })??;
            let (hp, mp) = unit
                .with_unit(|d| {
                    let u = d.unit();
                    (u.hp, u.mp)
                })
                .unwrap_or((0, 0));
            points_packet(unit.obj_id(), hp, mp, remaining)
        }
    };
    let remaining = packet.high_ability_rsc;
    broadcast(server, unit, &packet, true);
    Some(remaining)
}

/// `Unit.BroadcastHighAbilityResource()`.
pub fn broadcast_current(server: &GameServer, unit: &WorldObject) {
    if !unit.is_unit() {
        return;
    }
    let Some((hp, mp, value)) = unit.with_unit(|d| {
        let u = d.unit();
        (u.hp, u.mp, u.high_ability_rsc)
    }) else {
        return;
    };
    let packet = points_packet(unit.obj_id(), hp, mp, value);
    broadcast(server, unit, &packet, true);
}

/// `Buff.HighAbilityResourceTickCost`: both template fields equal a positive charge count,
/// multiplied by 100 points per charge (`0` otherwise).
pub fn buff_tick_cost(min_high_ability_resource: i32, max_high_ability_resource: i32) -> i32 {
    let charges = min_high_ability_resource;
    if charges > 0
        && charges == max_high_ability_resource
        && charges <= i32::MAX / POINTS_PER_CHARGE
    {
        charges * POINTS_PER_CHARGE
    } else {
        0
    }
}

/// `CSSelectHighAbilityPacket.IsValidSource`: the character itself (only when the request is
/// not an NPC swap), or a living `Npc` whose template is an ability changer within 25 m.
pub fn valid_high_ability_source(
    server: &GameServer,
    p: &PlayerRef,
    is_npc_swap: bool,
    obj_id: u32,
) -> bool {
    if obj_id == p.obj_id {
        return !is_npc_swap;
    }
    let player_obj = WorldObject::from(p);
    let Some(world) = geometry::world_of(server, &player_obj) else {
        return false;
    };
    let Some(npc) = world.npc(obj_id) else {
        return false;
    };
    let is_changer = {
        let data = npc.data();
        !data.unit.is_dead()
            && server
                .game_data
                .systems
                .npcs
                .npc
                .template(data.unit.template_id)
                .is_some_and(|template| template.ability_changer)
    };
    if !is_changer {
        return false;
    }
    let npc_obj = WorldObject::from(&npc);
    geometry::distance_to(
        server,
        &Target::Obj(player_obj),
        &Target::Obj(npc_obj),
        true,
    ) <= 25.0
}

/// `CharacterAbilities.TrySelectHighAbility(oldKind, oldAbility, newKind, newAbility)`:
/// validates the kinds, the active class triad for a new high ability, the authored
/// `high_abilities` row and its activation requirements, charges the `SwapAbilityCost` formula
/// (banker's rounding, like C# `Math.Round`) on a kind-1 -> kind-1 swap, stores the three high
/// abilities, clamps the high-ability resource to the new maximum and broadcasts
/// `SCHighAbilityActivedPacket` to the nearby players (including the owner).
pub fn try_select_high_ability(
    server: &GameServer,
    p: &PlayerRef,
    old_kind: u8,
    old_ability: u8,
    new_kind: u8,
    new_ability: u8,
) -> bool {
    if old_kind > 1 || new_kind > 1 || (old_kind == 0 && new_kind == 0) {
        return false;
    }
    let skills = &server.game_data.skills;
    if old_kind == 1 && skills.try_get_high_ability(old_ability, old_kind).is_none() {
        return false;
    }
    let inactive = |ability: u8| ability == ABILITY_NONE || i32::from(ability) == ABILITY_GENERAL;
    let (ability1, ability2, ability3, level) = {
        let c = p.data();
        (c.ability1, c.ability2, c.ability3, c.unit.level)
    };
    if new_kind == 1
        && (inactive(ability1)
            || inactive(ability2)
            || inactive(ability3)
            || ability1 == ability2
            || ability1 == ability3
            || ability2 == ability3)
    {
        return false;
    }
    let mut abilities = {
        let c = p.data();
        [c.high_ability1, c.high_ability2, c.high_ability3]
    };
    let mut old_slot = None;
    let mut free_slot = None;
    for (index, &ability) in abilities.iter().enumerate() {
        if inactive(ability) {
            if free_slot.is_none() {
                free_slot = Some(index);
            }
        } else if old_kind == 0 {
            return false;
        }
        if old_kind == 1 && ability == old_ability {
            old_slot = Some(index);
        }
        if new_kind == 1 && ability == new_ability && !(old_kind == 1 && old_ability == new_ability)
        {
            return false;
        }
    }
    if old_kind == 1 && old_slot.is_none() {
        return false;
    }
    if new_kind == 1 {
        let Some(data) = skills.try_get_high_ability(new_ability, new_kind) else {
            return false;
        };
        let owner_obj = WorldObject::from(p);
        if !unit_reqs::can_activate_high_ability(server, data.id, data.or_unit_reqs, &owner_obj) {
            return false;
        }
    }
    let Some(slot) = (if old_kind == 1 { old_slot } else { free_slot }) else {
        return false;
    };
    if old_kind == 1 && new_kind == 1 {
        if old_ability == new_ability {
            return false;
        }
        let Some(formula) = server
            .game_data
            .formulas
            .get_formula_by_kind(FormulaKind::SwapAbilityCost)
        else {
            return false;
        };
        let params: HashMap<&str, f64> = [
            ("pc_level", f64::from(level)),
            ("config_swap_ability_cost", 600.0),
        ]
        .into_iter()
        .collect();
        let amount = formula.evaluate(&params);
        if !amount.is_finite() || amount < 0.0 || amount > f64::from(i32::MAX) {
            return false;
        }
        let cost = amount.round_ties_even() as i32;
        if cost > 0 {
            let mut txn = ItemTxn::begin(server);
            let paid = inventory::change_money(
                &mut txn.out(),
                p,
                slot_type::INVENTORY,
                slot_type::NONE,
                cost,
                task_type::ABILITY_CHANGE,
            );
            drop(txn);
            if !paid {
                return false;
            }
        }
    }
    abilities[slot] = if new_kind == 1 {
        new_ability
    } else {
        ABILITY_NONE
    };
    {
        let mut c = p.data();
        c.high_ability1 = abilities[0];
        c.high_ability2 = abilities[1];
        c.high_ability3 = abilities[2];
    }
    let unit = WorldObject::from(p);
    let current = p.data().unit.high_ability_rsc;
    let maximum = max(server, &unit);
    if current > maximum {
        change(server, &unit, maximum - current);
    }
    broadcast(
        server,
        &unit,
        &SCHighAbilityActivedPacket {
            obj_id: p.obj_id,
            old_kind,
            old_ability,
            new_kind,
            new_ability,
            is_swap_ability_set: false,
        },
        true,
    );
    true
}
