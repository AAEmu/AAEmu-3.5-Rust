//! `ItemContainer.EvolveEquipment` (3.5 synthesis / evolving): consumes two synthesis materials
//! from the bag, advances the equipment's grade / synthesis experience, rolls new evolved
//! attributes (`ItemGameData.TryPlanSynthesis` / `TryPickSynthesisAttributes`) and sends
//! `SCItemTaskSuccessPacket(Evolving)` + `SCItemSmeltingResultPacket`.
//!
//! Runs under one [`ItemTxn`] (the economy operation lock); every failure leaves the target,
//! bag and money unchanged.

use std::sync::MutexGuard;

use crate::models::container::{slot_type, ContainerRef, ItemContainer, ItemRules};
use crate::models::item::{Item, ITEM_FLAG_SECURE};
use crate::models::item_task::{task_type, ItemTask};
use crate::server::GameServer;
use crate::systems::economy::error_message;
use crate::systems::economy::inventory::{Inv, ItemTxn};
use crate::systems::economy::item_effects::{is_current_bag_slot, owned_equipment_target};
use crate::systems::economy::item_packets::SCItemTaskSuccessPacket;
use crate::systems::economy::item_packets::{SCItemSmeltingResultPacket, SmeltingAttribute};
use crate::systems::economy::item_rnd::{SynthesisAttribute, SynthesisPlan};
use crate::systems::economy::loot::LootRng;
use crate::world::{PlayerRef, WorldObject};

fn lock(c: &ContainerRef) -> MutexGuard<'_, ItemContainer> {
    c.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// `IsSynthesisMaterial(item)` on a bag item: count 1, current bag slot, not secure and
/// destroyable.
fn synthesis_material(
    server: &GameServer,
    bag: &ItemContainer,
    item: &Item,
    owner_id: u64,
) -> bool {
    item.owner_id == owner_id
        && item.count == 1
        && is_current_bag_slot(bag, item)
        && !item.has_flag(ITEM_FLAG_SECURE)
        && server.can_destroy(item)
}

/// `ItemContainer.EvolveEquipment(owner, targetId, firstId, secondId)`: `0`
/// (`NoErrorMessage`) on success, otherwise the `ErrorMessageType` to send the player.
pub fn evolve_equipment(
    server: &GameServer,
    player: &PlayerRef,
    target_id: u64,
    first_id: u64,
    second_id: u64,
    rng: &mut dyn LootRng,
) -> i16 {
    if target_id == first_id || target_id == second_id || first_id == second_id {
        return error_message::BAG_INVALID_ITEM;
    }
    let mut txn = ItemTxn::begin(server);
    let inv = Inv::of(player);
    let owner_id = u64::from(player.character_id);
    let data = &server.game_data.items;
    let synthesis = &server.game_data.systems.economy.items.synthesis;

    type Evolved = (
        Item,
        u8,
        SynthesisPlan,
        Vec<(usize, SynthesisAttribute)>,
        Item,
        Item,
    );
    let outcome: Result<Evolved, i16> = (|| {
        let bag = inv.bag();
        let read_material = |id: u64| -> Result<Item, i16> {
            let g = lock(&bag);
            let item = g
                .get_item_by_id(id)
                .cloned()
                .ok_or(error_message::BAG_INVALID_ITEM)?;
            if !synthesis_material(server, &g, &item, owner_id) {
                return Err(error_message::BAG_INVALID_ITEM);
            }
            Ok(item)
        };
        let first = read_material(first_id)?;
        let second = read_material(second_id)?;
        let Some((holder, target)) = owned_equipment_target(&inv, player, target_id) else {
            return Err(error_message::BAG_INVALID_ITEM);
        };
        let Some(plan) = synthesis.plan_synthesis(data, &target, &first, &second) else {
            return Err(error_message::BAG_INVALID_ITEM);
        };
        if player.data().money < i64::from(plan.copper) {
            return Err(error_message::NOT_ENOUGH_MONEY);
        }
        let Some(added) = synthesis.pick_synthesis_attributes(data, &target, plan, rng) else {
            return Err(error_message::BAG_INVALID_ITEM);
        };

        // Re-check the live target (the plan/roll used snapshots) before charging.
        {
            let g = lock(&holder);
            let Some(live) = g.get_item_by_id(target_id) else {
                return Err(error_message::BAG_INVALID_ITEM);
            };
            if live.id != target.id
                || live.template_id != target.template_id
                || live.count != 1
                || live.grade != target.grade
                || live.details.remaining_experience != target.details.remaining_experience
                || live.details.gem_ids[13..18] != target.details.gem_ids[13..18]
            {
                return Err(error_message::BAG_INVALID_ITEM);
            }
        }

        // Charge the synthesis fee (only when positive, as `plan.Copper > 0 && TryChangeMoney`).
        let charged = plan.copper > 0;
        if charged {
            let mut c = player.data();
            if c.money < i64::from(plan.copper) {
                return Err(error_message::NOT_ENOUGH_MONEY);
            }
            c.money -= i64::from(plan.copper);
        }

        // Apply grade / experience / evolved attribute slots to the live target.
        let before_grade = target.grade;
        let after = {
            let mut g = lock(&holder);
            let Some(live) = g.get_item_by_id_mut(target_id) else {
                // Unreachable under the economy operation lock after the re-check above.
                drop(g);
                if charged {
                    player.data().money += i64::from(plan.copper);
                }
                return Err(error_message::BAG_INVALID_ITEM);
            };
            live.grade = plan.grade;
            live.details.remaining_experience = plan.experience;
            live.details.gem_ids[3] = plan.experience;
            for (slot, attribute) in &added {
                if let Some(group_slot) = live.details.gem_ids.get_mut(13 + *slot) {
                    *group_slot = attribute.group_id;
                }
            }
            live.dirty = true;
            live.clone()
        };

        // Consume both materials from the bag. Validate both under the bag lock right before
        // removing so `remove_item_task` cannot fail after the first removal; on a failure the
        // target update and fee are rolled back.
        let removed_ok = {
            let mut g = lock(&bag);
            let valid = [first.id, second.id].into_iter().all(|id| {
                g.get_item_by_id(id)
                    .is_some_and(|it| synthesis_material(server, &g, it, owner_id))
            });
            if !valid {
                false
            } else {
                let a = g.remove_item_task(task_type::INVALID, first.id, true, &mut txn.env);
                let b = g.remove_item_task(task_type::INVALID, second.id, true, &mut txn.env);
                debug_assert!(a.is_some() && b.is_some(), "validated synthesis materials");
                true
            }
        };
        if !removed_ok {
            {
                let mut g = lock(&holder);
                if let Some(live) = g.get_item_by_id_mut(target_id) {
                    live.grade = target.grade;
                    live.details.remaining_experience = target.details.remaining_experience;
                    live.details.gem_ids[3] = target.details.gem_ids[3];
                    live.details.gem_ids[13..18].copy_from_slice(&target.details.gem_ids[13..18]);
                    live.dirty = true;
                }
            }
            if charged {
                player.data().money += i64::from(plan.copper);
            }
            return Err(error_message::BAG_INVALID_ITEM);
        }
        Ok((after, before_grade, plan, added, first, second))
    })();

    let (after, before_grade, plan, added, first, second) = match outcome {
        Ok(evolved) => evolved,
        Err(error) => return error,
    };

    let mut tasks = Vec::new();
    if after.grade != before_grade {
        tasks.push(ItemTask::grade_change(&after, after.grade));
    }
    tasks.push(ItemTask::update(&after));
    tasks.push(ItemTask::remove(&first));
    tasks.push(ItemTask::remove(&second));
    if plan.copper > 0 {
        tasks.push(ItemTask::MoneyChange(-plan.copper));
    }
    txn.out().send(
        player,
        SCItemTaskSuccessPacket {
            action: task_type::EVOLVING,
            tasks,
            force_remove: Vec::new(),
        },
    );
    const NO_ATTRIBUTE: SmeltingAttribute = SmeltingAttribute {
        attr: 219,
        modifier_type: 0,
        value: 0,
    };
    txn.out().send(
        player,
        SCItemSmeltingResultPacket {
            is_evolving: true,
            item_id: after.id,
            item_type: plan.grade,
            attr1: NO_ATTRIBUTE,
            attr2: NO_ATTRIBUTE,
            evolving_type: before_grade,
            change_attr: false,
            added: added
                .into_iter()
                .map(|(_, attribute)| SmeltingAttribute {
                    attr: attribute.unit_attribute_id as u16,
                    modifier_type: attribute.unit_modifier_type_id as u8,
                    value: attribute.value,
                })
                .collect(),
        },
    );
    drop(txn);

    // Gear bonuses of an equipped target: a grade change updates them like the C#
    // `UpdateGearBonuses(target, null)`; an attribute-only change rebuilds only the bonuses.
    if after.slot_type == slot_type::EQUIPMENT {
        if let Some(hooks) = server.systems.economy.hooks.gear.get() {
            if plan.grade != before_grade {
                hooks.update_gear_bonuses(server, &WorldObject::from(player), Some(&after), None);
            } else if after
                .details
                .gem_ids
                .get(13..18)
                .is_some_and(|slots| slots.iter().any(|&id| id != 0))
            {
                hooks.rebuild_gear_bonuses(server, &WorldObject::from(player));
            }
        }
    }
    error_message::NO_ERROR_MESSAGE
}
