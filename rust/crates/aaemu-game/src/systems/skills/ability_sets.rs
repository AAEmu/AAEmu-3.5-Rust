//! 3.5 ability sets (skillsaver): `CharacterAbilitySets`, `AbilitySetInfo`, the three slots'
//! C->S verbs (`CSRequestExpandAbilitySetSlotPacket` 0x006, `CSSaveAbilitySetPacket` 0x0D7,
//! `CSDeleteAbilitySetPacket` 0x057) and the `ActivateSavedAbilitySet` special effect (135).

use std::collections::HashMap;
use std::sync::PoisonError;

use aaemu_commons::PacketStream;
use futures::future::BoxFuture;

use crate::data::formulas::FormulaKind;
use crate::models::char_data::{AbilitySetInfo, AbilitySetResponseType};
use crate::models::container::slot_type;
use crate::models::item_task::task_type;
use crate::net::connection::GameConnection;
use crate::net::packet::LEVEL_ENCRYPTED;
use crate::net::registry::ClientPacket;
use crate::opcodes::cs;
use crate::packets::world::{
    SCAbilitySetAllInfoPacket, SCAbilitySetSlotCountUpdatedPacket, SCAbilitySetUpdatedPacket,
};
use crate::server::GameServer;
use crate::systems::economy::error_message;
use crate::systems::economy::inventory::{self, Inv, ItemTxn};
use crate::systems::skills::ability_resource;
use crate::systems::skills::broadcast;
use crate::systems::skills::effects::EffectArgs;
use crate::systems::skills::heir_skills::{SCResetHeirSkillPacket, RESET_KIND_ABILITY};
use crate::systems::skills::packets::{SCAbilitySwappedPacket, SCHighAbilityActivedPacket};
use crate::systems::skills::progress;
use crate::systems::skills::types::SkillObject;
use crate::world::{now_ms, PlayerRef, WorldObject};

/// `CharacterAbilitySets` constants.
pub const MAX_SLOTS: u8 = 3;
pub const DEFAULT_USABLE_SLOTS: u8 = 1;
pub const ACTIVATE_SKILL_ID: u32 = 32_189;
pub const EXPAND_ITEM_ID: u32 = 39_559;
pub const EMPTY_ABILITY: u8 = 13;
pub const GENERAL: u8 = 0;

/// `AbilitySetResponseType`.
pub const RESPONSE_FAILED: i8 = AbilitySetResponseType::FAILED;
pub const RESPONSE_SAVED: i8 = AbilitySetResponseType::SAVED;
pub const RESPONSE_CHANGED: i8 = AbilitySetResponseType::CHANGED;
pub const RESPONSE_DELETED: i8 = AbilitySetResponseType::DELETED;

/// Kill switch `AAEMU_3500_ABILITY_SETS=0` (default enabled).
pub fn enabled() -> bool {
    std::env::var("AAEMU_3500_ABILITY_SETS").map_or(true, |v| v != "0")
}

fn passive_level_rules() -> bool {
    std::env::var("AAEMU_PASSIVE_LEVEL_RULES").map_or(true, |v| v != "0")
}

fn send_updated(p: &PlayerRef, response: i8, slot: u8) {
    let used = p.data().ability_set_free_activation_count as i8;
    p.send(SCAbilitySetUpdatedPacket {
        response_type: response,
        slot_index: u32::from(slot),
        used_free_activation_count: used,
    });
}

fn send_all_info(p: &PlayerRef) {
    let (sets, free) = {
        let c = p.data();
        (c.ability_sets.to_vec(), c.ability_set_free_activation_count)
    };
    p.send(SCAbilitySetAllInfoPacket {
        free_activation_count: free,
        sets,
    });
}

fn fail(p: &PlayerRef, slot: u8) -> bool {
    send_updated(p, RESPONSE_FAILED, slot);
    false
}

fn is_active_triad(ability_id: u8, snapshot: &AbilitySetInfo) -> bool {
    snapshot.saved_ability_sets.contains(&ability_id)
}

async fn persist_slot(server: &GameServer, owner: u32, slot: u8, snapshot: &AbilitySetInfo) {
    let result: Result<(), sqlx::Error> = async {
        let mut tx = server.db.begin().await?;
        sqlx::query(
            "REPLACE INTO `ability_sets` (`owner`,`slot`,`ability1`,`ability2`,`ability3`,`high_ability1`,`high_ability2`,`high_ability3`) \
             VALUES (?,?,?,?,?,?,?,?)",
        )
        .bind(owner)
        .bind(slot)
        .bind(snapshot.saved_ability_sets[0])
        .bind(snapshot.saved_ability_sets[1])
        .bind(snapshot.saved_ability_sets[2])
        .bind(snapshot.saved_high_ability_sets[0])
        .bind(snapshot.saved_high_ability_sets[1])
        .bind(snapshot.saved_high_ability_sets[2])
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM `ability_set_skills` WHERE `owner` = ? AND `slot` = ?")
            .bind(owner)
            .bind(slot)
            .execute(&mut *tx)
            .await?;
        for &skill_id in &snapshot.types {
            sqlx::query(
                "INSERT INTO `ability_set_skills` (`owner`,`slot`,`skill_id`,`is_passive`) VALUES (?,?,?,?)",
            )
            .bind(owner)
            .bind(slot)
            .bind(skill_id)
            .bind(false)
            .execute(&mut *tx)
            .await?;
        }
        for &buff_id in &snapshot.extra_types {
            sqlx::query(
                "INSERT INTO `ability_set_skills` (`owner`,`slot`,`skill_id`,`is_passive`) VALUES (?,?,?,?)",
            )
            .bind(owner)
            .bind(slot)
            .bind(buff_id)
            .bind(true)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
    .await;
    if let Err(e) = result {
        tracing::error!("AbilitySet persist failed for {owner} slot {slot}: {e}");
    }
}

async fn persist_usable_slot_count(server: &GameServer, owner: u32, usable: u8) {
    let result =
        sqlx::query("UPDATE `characters` SET `usable_abil_set_slot_count` = ? WHERE `id` = ?")
            .bind(usable)
            .bind(owner)
            .execute(&server.db)
            .await;
    if let Err(e) = result {
        tracing::warn!("AbilitySet column persist failed for {owner}: {e}");
    }
}

/// `CharacterAbilitySets.TrySave(slotIndex)`.
pub async fn try_save(server: &GameServer, p: &PlayerRef, slot_index: i8) -> bool {
    let resolved = {
        let c = p.data();
        let usable = i32::from(c.ability_set_usable_slot_count);
        let idx = i32::from(slot_index);
        if (0..usable).contains(&idx) {
            Some(idx as u8)
        } else {
            (0..c.ability_set_usable_slot_count).find(|&i| {
                c.ability_sets[usize::from(i)]
                    .saved_ability_sets
                    .iter()
                    .all(|&b| b == EMPTY_ABILITY || b == GENERAL)
            })
        }
    };
    let Some(slot) = resolved else {
        return fail(p, 0);
    };
    let snapshot = {
        let c = p.data();
        let actives = [c.ability1, c.ability2, c.ability3];
        if actives.iter().any(|&a| a == EMPTY_ABILITY || a == GENERAL) {
            Err(slot)
        } else {
            let mut snap = AbilitySetInfo {
                saved_ability_sets: actives,
                saved_high_ability_sets: [c.high_ability1, c.high_ability2, c.high_ability3],
                types: Vec::new(),
                extra_types: Vec::new(),
            };
            for skill in &c.skills.skills {
                let ability_id = server
                    .game_data
                    .skills
                    .skill(skill.id)
                    .map_or(GENERAL, |t| t.ability_id);
                if is_active_triad(ability_id, &snap) {
                    snap.types.push(skill.id);
                }
            }
            for &buff_id in &c.skills.passive_buffs {
                let ability_id = server
                    .game_data
                    .skills
                    .passive_buff(buff_id)
                    .map_or(GENERAL, |t| t.ability_id);
                if is_active_triad(ability_id, &snap) {
                    snap.extra_types.push(buff_id);
                }
            }
            Ok(snap)
        }
    };
    let snapshot = match snapshot {
        Ok(snapshot) => snapshot,
        Err(slot) => return fail(p, slot),
    };
    {
        let mut c = p.data();
        c.ability_sets[usize::from(slot)] = snapshot.clone();
        c.ability_set_free_activation_count = 0;
    }
    persist_slot(server, p.character_id, slot, &snapshot).await;
    send_updated(p, RESPONSE_SAVED, slot);
    send_all_info(p);
    true
}

/// `CharacterAbilitySets.TryDelete(slotIndex)`.
pub async fn try_delete(server: &GameServer, p: &PlayerRef, slot_index: i8) -> bool {
    let idx = i32::from(slot_index);
    if !(0..i32::from(MAX_SLOTS)).contains(&idx) {
        return fail(p, 0);
    }
    let slot = idx as u8;
    if slot >= p.data().ability_set_usable_slot_count {
        return fail(p, slot);
    }
    let empty = AbilitySetInfo::default();
    {
        let mut c = p.data();
        c.ability_sets[usize::from(slot)] = empty.clone();
        c.ability_set_free_activation_count = 0;
    }
    persist_slot(server, p.character_id, slot, &empty).await;
    send_updated(p, RESPONSE_DELETED, slot);
    send_all_info(p);
    true
}

/// `CharacterAbilitySets.TryExpand()`: one seal item (39559) per extra usable slot.
pub async fn try_expand(server: &GameServer, p: &PlayerRef) -> bool {
    if p.data().ability_set_usable_slot_count >= MAX_SLOTS {
        return false;
    }
    let inv = Inv::of(p);
    if !inv.check_items(slot_type::INVENTORY, EXPAND_ITEM_ID, 1) {
        inventory::send_error_message(p, error_message::NOT_ENOUGH_EXPAND_ITEM, 0, true);
        return false;
    }
    let used = {
        let mut txn = ItemTxn::begin(server);
        inv.bag()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .consume_item(
                task_type::ABILITY_CHANGE,
                EXPAND_ITEM_ID,
                1,
                None,
                &mut txn.env,
            )
    };
    if used != 1 {
        return false;
    }
    let usable = {
        let mut c = p.data();
        if c.ability_set_usable_slot_count >= MAX_SLOTS {
            return false;
        }
        c.ability_set_usable_slot_count += 1;
        c.ability_set_usable_slot_count
    };
    persist_usable_slot_count(server, p.character_id, usable).await;
    p.send(SCAbilitySetSlotCountUpdatedPacket {
        usable_slot_count: usable,
    });
    true
}

/// Charge `FormulaKind.SwapAbilitySetCost` (42) with the 3.5 client constants
/// `pc_level = Owner.Level`, `config_swap_ability_set_cost = 600`.
fn charge_activation(server: &GameServer, p: &PlayerRef, slot: u8) -> bool {
    let level = p.data().unit.level;
    let Some(formula) = server
        .game_data
        .formulas
        .get_formula_by_kind(FormulaKind::SwapAbilitySetCost)
    else {
        return fail(p, slot);
    };
    let params: HashMap<&str, f64> = [
        ("pc_level", f64::from(level)),
        ("config_swap_ability_set_cost", 600.0),
    ]
    .into_iter()
    .collect();
    let amount = formula.evaluate(&params);
    if !amount.is_finite() || amount < 0.0 || amount > f64::from(i32::MAX) {
        return fail(p, slot);
    }
    let cost = amount.round_ties_even();
    if cost == 0.0 {
        return true;
    }
    let cost = cost as i32;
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
    paid
}

/// `CharacterAbilitySets.TryActivatePending()`: consumes the pending slot set by
/// `CSStartSkillPacket` (or the special effect fallback).
pub fn try_activate_pending(server: &GameServer, p: &PlayerRef) -> bool {
    let pending = {
        let mut c = p.data();
        let pending = c.ability_set_pending_slot;
        c.ability_set_pending_slot = -1;
        pending
    };
    if pending < 0 {
        return false;
    }
    try_activate(server, p, pending as u8)
}

/// `CharacterAbilitySets.TryActivate(slot)`.
pub fn try_activate(server: &GameServer, p: &PlayerRef, slot: u8) -> bool {
    let saved = {
        let c = p.data();
        if slot >= c.ability_set_usable_slot_count {
            Err(slot)
        } else {
            let saved = c.ability_sets[usize::from(slot)].clone();
            if saved
                .saved_ability_sets
                .iter()
                .all(|&b| b == EMPTY_ABILITY || b == GENERAL)
            {
                Err(slot)
            } else {
                Ok(saved)
            }
        }
    };
    let saved = match saved {
        Ok(saved) => saved,
        Err(slot) => return fail(p, slot),
    };
    if !charge_activation(server, p, slot) {
        return false;
    }
    let before = {
        let c = p.data();
        [c.ability1, c.ability2, c.ability3]
    };
    let after = saved.saved_ability_sets;
    let mut old_abilities: Vec<u8> = Vec::new();
    for a in before {
        if a != EMPTY_ABILITY && a != GENERAL && !old_abilities.contains(&a) {
            old_abilities.push(a);
        }
    }
    for old in old_abilities {
        let (removed_buffs, reset_heir) = {
            let mut c = p.data();
            let result = progress::reset_skills_locked(&server.game_data.skills, &mut c, old);
            if let Some(ability) = c.abilities.get_mut(old) {
                ability.order = 255;
            }
            result
        };
        if reset_heir {
            p.send(SCResetHeirSkillPacket {
                reset_kind: RESET_KIND_ABILITY,
                successor_id: 0,
                ability: old,
            });
        }
        for buff_id in removed_buffs {
            progress::remove_passive_buff(server, p, buff_id);
        }
    }
    apply_high_abilities(server, p, &saved);
    {
        let mut c = p.data();
        c.ability1 = after[0];
        c.ability2 = after[1];
        c.ability3 = after[2];
        c.abilities.set_ability(after[0], 0);
        c.abilities.set_ability(after[1], 1);
        c.abilities.set_ability(after[2], 2);
    }
    apply_snapshot_skills(server, p, &saved);
    let obj = WorldObject::from(p);
    if before != after {
        broadcast(
            server,
            &obj,
            &SCAbilitySwappedPacket {
                obj_id: p.obj_id,
                old_abilities: before,
                new_abilities: after,
            },
            true,
        );
    }
    send_updated(p, RESPONSE_CHANGED, slot);
    true
}

fn apply_high_abilities(server: &GameServer, p: &PlayerRef, saved: &AbilitySetInfo) {
    let (current, next) = {
        let mut c = p.data();
        let current = [c.high_ability1, c.high_ability2, c.high_ability3];
        let next = saved.saved_high_ability_sets;
        for i in 0..3 {
            if current[i] == next[i] {
                continue;
            }
            c.abilities.set_ability(next[i], i as u8);
        }
        c.high_ability1 = next[0];
        c.high_ability2 = next[1];
        c.high_ability3 = next[2];
        (current, next)
    };
    let obj = WorldObject::from(p);
    if next.iter().any(|&a| a != EMPTY_ABILITY) {
        let max = ability_resource::max(server, &obj);
        let current_rsc = p.data().unit.high_ability_rsc;
        if current_rsc > max {
            ability_resource::change(server, &obj, max - current_rsc);
        }
    }
    for i in 0..2 {
        broadcast(
            server,
            &obj,
            &SCHighAbilityActivedPacket {
                obj_id: p.obj_id,
                old_kind: 1,
                old_ability: current[i],
                new_kind: 1,
                new_ability: next[i],
                is_swap_ability_set: true,
            },
            true,
        );
    }
}

fn apply_snapshot_skills(server: &GameServer, p: &PlayerRef, saved: &AbilitySetInfo) {
    let now = now_ms();
    let mut c = p.data();
    for &skill_id in &saved.types {
        if c.skills.skills.iter().any(|s| s.id == skill_id) {
            continue;
        }
        let Some(template) = server.game_data.skills.skill(skill_id) else {
            continue;
        };
        let ability_id = template.ability_id;
        // `CharacterAbilities.IsSpecialAbility`: Predator (11), Trooper (12).
        if matches!(ability_id, 11 | 12) {
            continue;
        }
        let ab = crate::db_character::ab_level(server, &c, ability_id);
        c.skills
            .add_skill_template(&server.game_data.skills, skill_id, ab);
    }
    for &buff_id in &saved.extra_types {
        if c.skills.passive_buffs.contains(&buff_id) {
            continue;
        }
        let Some(template) = server.game_data.skills.passive_buff(buff_id).copied() else {
            continue;
        };
        if matches!(template.ability_id, 11 | 12) {
            continue;
        }
        let in_tree = template.ability_id == GENERAL
            || template.ability_id == c.ability1
            || template.ability_id == c.ability2
            || template.ability_id == c.ability3;
        if !in_tree {
            continue;
        }
        if passive_level_rules() && i32::from(template.level) > i32::from(c.unit.level) {
            continue;
        }
        let points = server
            .game_data
            .experience
            .skill_points_for_level(c.unit.level)
            - c.skills.used_skill_points(&server.game_data.skills, 0);
        if points < 1 {
            continue;
        }
        if c.skills
            .used_skill_points(&server.game_data.skills, template.ability_id)
            < template.req_points
        {
            continue;
        }
        c.skills.passive_buffs.push(buff_id);
        crate::db_character::apply_passive_buff(server, &mut c, buff_id, now);
    }
}

/// `ActivateSavedAbilitySet.Execute`: resolves the slot from the pending field or the skill
/// object (`SkillObjectAbilitySet` slot / `Unk5.Step` / `Unk1.Id`) and activates it.
pub fn activate_from_special(server: &GameServer, p: &PlayerRef, skill_object: &SkillObject) {
    if !enabled() {
        return;
    }
    let pending = p.data().ability_set_pending_slot;
    if pending < 0 {
        let derived = match skill_object {
            SkillObject::AbilitySet(slot) => i32::from(*slot),
            SkillObject::Unk5(step) => *step,
            SkillObject::PortalInfo { id, .. } => *id,
            _ => -1,
        };
        if derived >= 0 {
            p.data().ability_set_pending_slot = derived;
        }
    }
    try_activate_pending(server, p);
}

/// `SpecialEffect` entry for type 135 (`ActivateSavedAbilitySet`).
pub fn special_effect(server: &GameServer, args: &EffectArgs<'_>) {
    let Some(p) = args
        .caster
        .as_ref()
        .and_then(|caster| caster.as_player().cloned())
    else {
        return;
    };
    activate_from_special(server, &p, args.skill_object);
}

/// `CSRequestExpandAbilitySetSlotPacket` (0x006, empty body).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CSRequestExpandAbilitySetSlotPacket;

impl ClientPacket for CSRequestExpandAbilitySetSlotPacket {
    const NAME: &'static str = "CSRequestExpandAbilitySetSlotPacket";

    fn read(_s: &mut PacketStream) -> crate::error::Result<Self> {
        Ok(Self)
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, crate::error::Result<()>> {
        Box::pin(async move {
            if enabled() {
                if let Some(p) = conn.active_char.clone() {
                    try_expand(server, &p).await;
                }
            }
            Ok(())
        })
    }
}

/// `CSSaveAbilitySetPacket` (0x0D7): `sbyte slotIndex`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CSSaveAbilitySetPacket {
    pub slot_index: i8,
}

impl ClientPacket for CSSaveAbilitySetPacket {
    const NAME: &'static str = "CSSaveAbilitySetPacket";

    fn read(s: &mut PacketStream) -> crate::error::Result<Self> {
        Ok(Self {
            slot_index: s.read_i8()?,
        })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, crate::error::Result<()>> {
        Box::pin(async move {
            if enabled() {
                if let Some(p) = conn.active_char.clone() {
                    try_save(server, &p, self.slot_index).await;
                }
            }
            Ok(())
        })
    }
}

/// `CSDeleteAbilitySetPacket` (0x057): `sbyte slotIndex`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CSDeleteAbilitySetPacket {
    pub slot_index: i8,
}

impl ClientPacket for CSDeleteAbilitySetPacket {
    const NAME: &'static str = "CSDeleteAbilitySetPacket";

    fn read(s: &mut PacketStream) -> crate::error::Result<Self> {
        Ok(Self {
            slot_index: s.read_i8()?,
        })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, crate::error::Result<()>> {
        Box::pin(async move {
            if enabled() {
                if let Some(p) = conn.active_char.clone() {
                    try_delete(server, &p, self.slot_index).await;
                }
            }
            Ok(())
        })
    }
}

pub fn register(reg: &mut crate::net::registry::PacketRegistry) {
    reg.register::<CSRequestExpandAbilitySetSlotPacket>(
        LEVEL_ENCRYPTED,
        cs::CSRequestExpandAbilitySetSlotPacket,
    );
    reg.register::<CSSaveAbilitySetPacket>(LEVEL_ENCRYPTED, cs::CSSaveAbilitySetPacket);
    reg.register::<CSDeleteAbilitySetPacket>(LEVEL_ENCRYPTED, cs::CSDeleteAbilitySetPacket);
}
