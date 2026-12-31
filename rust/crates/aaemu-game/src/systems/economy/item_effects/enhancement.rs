use crate::data::items::{backpack_type, bind_type, ItemData, ItemTemplate, TemplateKind};
use crate::models::container::{slot_type, ContainerRef, ItemContainer, ItemRules};
use crate::models::item::{
    Item, ItemClass, ITEM_FLAG_HAS_UCC, ITEM_FLAG_SECURE, ITEM_FLAG_SKINIZED, ITEM_FLAG_UNPACKED,
};
use crate::models::item_task::{task_type, ItemTask};
use crate::server::GameServer;
use crate::systems::skills::types::SkillObject;
use crate::world::{PlayerRef, WorldObject};

use super::super::error_message;
use super::super::inventory::{send_error_message_to, Inv, ItemTxn};
use super::super::item_effect_packets::{
    SCItemSocketingLunagemResultPacket, SCItemSocketingLunastoneResultPacket,
    SCItemUccDataChangedPacket, SCSkillEndedPacket,
};
use super::super::item_notify_packets::{ItemDetail, SCItemDetailUpdatedPacket};
use super::super::item_packets::{SCItemTaskSuccessPacket, SCRefurbishmentResultPacket};
use super::LootRng;
use super::{broadcast_with_self, lock, system_message, task_packet, Outcome, SkillItem};

// ---------------------------------------------------------------------------------------------
// Socketing / tempering / looks
// ---------------------------------------------------------------------------------------------

/// The 1.2 client refuses to socket into items below this item level (`content_configs` id 62,
/// kind 24, value 20; checked before the install/remove branch of `FUN_397ceb80`).
const ITEM_SOCKET_MIN_ITEM_LEVEL: i32 = 20;

/// Gate for installing one lunagem, mirroring the client's `FUN_397ceb80`:
/// `item_socket_level_limits` is checked first (`socket_target_level`), then the gem's equip
/// slot group (`item_sockets`) against the target slot type through `equip_slot_group_maps`,
/// and `item_socket_num_limits` for the target's slot type and grade. A missing/zero socket
/// limit is `invalid_target` (`FUN_395aca00` returns 0, the client maps it to 0x12); only an
/// existing limit reached by the current gem count is `item_sockets_full`.
/// Returns the `SCErrorMsg` code the 1.2 client uses for the rejected rule.
fn socket_install_rejection(
    data: &ItemData,
    target: &Item,
    template: &ItemTemplate,
    gem_template_id: u32,
    gem_count: usize,
) -> Result<(), i16> {
    if let Some(required_level) = data.item_socket_level_limit(gem_template_id) {
        if template.level_requirement < required_level {
            return Err(error_message::SOCKET_TARGET_LEVEL);
        }
    }
    let Some(group_id) = data.item_socket_group(gem_template_id) else {
        return Err(error_message::INVALID_TARGET);
    };
    let Some(slot_type_id) = template.gear_slot_type() else {
        return Err(error_message::INVALID_TARGET);
    };
    let limit = data.item_socket_num_limit(slot_type_id, target.grade);
    if limit == 0 || !data.socket_group_allows(group_id, slot_type_id) {
        return Err(error_message::INVALID_TARGET);
    }
    if gem_count >= usize::from(limit) {
        return Err(error_message::ITEM_SOCKETS_FULL);
    }
    Ok(())
}

/// `ItemGameData.OrdinarySocketingSkillId`.
pub const ORDINARY_SOCKETING_SKILL_ID: u32 = 23728;

/// The `ItemSocketing.CheckUse` / `ItemContainer.GetSocketingPlan` failure kinds for the 3.5
/// deterministic Lunascale installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SocketingCheck {
    /// `ErrorMessageType.BagInvalidItem` -> `SkillResult.InvalidTarget`.
    Invalid,
    /// `ErrorMessageType.NotEnoughMoney` -> `SkillResult.NeedMoney`.
    NotEnoughMoney,
    /// `ErrorMessageType.ItemSocketsFull` -> `SendErrorMessage` + `SkillResult.InvalidTarget`.
    ItemSocketsFull,
}

fn socketing_error_code(check: SocketingCheck) -> i16 {
    match check {
        SocketingCheck::Invalid => error_message::BAG_INVALID_ITEM,
        SocketingCheck::NotEnoughMoney => error_message::NOT_ENOUGH_MONEY,
        SocketingCheck::ItemSocketsFull => error_message::ITEM_SOCKETS_FULL,
    }
}

/// `ItemContainer.IsCurrentBagSlot(item)`: a live stack in the bag's own slot.
pub(crate) fn is_current_bag_slot(container: &ItemContainer, item: &Item) -> bool {
    item.slot >= 0
        && item.slot_type == slot_type::INVENTORY
        && item.count > 0
        && container
            .get_item_by_slot(item.slot)
            .is_some_and(|slot_item| slot_item.id == item.id)
}

/// `ItemContainer.IsSkillReagent(item, skillId)`.
fn is_skill_reagent(server: &GameServer, item: &Item, skill_id: u32) -> bool {
    if item.count <= 0 {
        return false;
    }
    let Some(template) = server.game_data.items.template(item.template_id) else {
        return false;
    };
    template.use_skill_id != 0
        && template.use_skill_as_reagent
        && template.use_skill_id == skill_id
        && (item.count != 1 || server.can_destroy(item))
}

/// `ItemContainer.GetOwnedEquipmentTarget(owner, targetId)`: an owned `EquipItem` stack (count 1)
/// either in the bag's current slot or in its equipment slot. Returns the live holding
/// container and the target snapshot.
pub(crate) fn owned_equipment_target(
    inv: &Inv,
    player: &PlayerRef,
    target_id: u64,
) -> Option<(ContainerRef, Item)> {
    let owner_id = u64::from(player.character_id);
    let bag = inv.bag();
    let bag_item = {
        let g = lock(&bag);
        g.get_item_by_id(target_id)
            .filter(|item| item.slot_type == slot_type::INVENTORY && item.owner_id == owner_id)
            .cloned()
    };
    if let Some(item) = bag_item {
        let g = lock(&bag);
        if item.count == 1 && item.is_equip() && is_current_bag_slot(&g, &item) {
            drop(g);
            return Some((bag, item));
        }
        // `GetOwnedBagItem ?? equipment` does not fall through when the bag holds the id.
        return None;
    }
    let equipment = inv.equipment();
    let g = lock(&equipment);
    let item = g.get_item_by_id(target_id)?;
    if item.count != 1
        || !item.is_equip()
        || item.owner_id != owner_id
        || item.slot_type != slot_type::EQUIPMENT
        || g.get_item_by_slot(item.slot)
            .is_none_or(|slot_item| slot_item.id != item.id)
    {
        return None;
    }
    let item = item.clone();
    drop(g);
    Some((equipment, item))
}

/// `ItemContainer.GetSocketingPlan` + `ItemGameData.GetDeterministicSocketingPlan`.
fn deterministic_socketing_plan_checked(
    server: &GameServer,
    player: &PlayerRef,
    target: &Item,
    material: &Item,
) -> Result<(i32, i32), SocketingCheck> {
    if target.id == material.id
        || material.owner_id != u64::from(player.character_id)
        || material.has_flag(ITEM_FLAG_SECURE)
        || !is_skill_reagent(server, material, ORDINARY_SOCKETING_SKILL_ID)
    {
        return Err(SocketingCheck::Invalid);
    }
    let economy_items = &server.game_data.systems.economy.items;
    match economy_items.deterministic_socketing_plan(
        &server.game_data.items,
        &server.game_data.formulas,
        target,
        material,
    ) {
        Ok((slot, copper)) => {
            if player.data().money < i64::from(copper) {
                Err(SocketingCheck::NotEnoughMoney)
            } else {
                Ok((slot, copper))
            }
        }
        Err(error_message::ITEM_SOCKETS_FULL) => Err(SocketingCheck::ItemSocketsFull),
        Err(_) => Err(SocketingCheck::Invalid),
    }
}

/// `ItemSocketing.CheckUse`'s socketing half (via `ItemContainer.CheckSocketing`): validates the
/// live bag material and owned target equipment before the cast takes the source item.
/// The SkillObject/result mapping stays in the skills validation layer.
pub(crate) fn deterministic_socketing_check(
    server: &GameServer,
    player: &PlayerRef,
    material_id: u64,
    target_id: u64,
) -> Result<(), SocketingCheck> {
    let inv = Inv::of(player);
    let bag = inv.bag();
    let material = {
        let g = lock(&bag);
        let item = g
            .get_item_by_id(material_id)
            .cloned()
            .ok_or(SocketingCheck::Invalid)?;
        if !is_current_bag_slot(&g, &item) || item.owner_id != u64::from(player.character_id) {
            return Err(SocketingCheck::Invalid);
        }
        item
    };
    let Some((_holder, target)) = owned_equipment_target(&inv, player, target_id) else {
        return Err(SocketingCheck::Invalid);
    };
    deterministic_socketing_plan_checked(server, player, &target, &material).map(|_| ())
}

/// `ItemContainer.SocketEquipment` for the deterministic 3.5 Lunascale path. The generic cast
/// debit already took/charged the gem (`args.source.source_item` is the pre-debit snapshot), so
/// this only applies the plan: target `GemIds[4..13]`, fee, `Socketing` task packet and
/// `SCItemSocketingLunagemResultPacket`. On failure it sends the error and sets
/// `skill_cancelled`, letting the cast refund its source debit.
fn deterministic_socket_equipment(
    server: &GameServer,
    player: &PlayerRef,
    gem: &SkillItem,
    gem_item: Option<&Item>,
    target_id: u64,
    skill_object: &SkillObject,
) {
    let inv = Inv::of(player);
    let mut txn = ItemTxn::begin(server);
    let outcome: Result<(Item, i32, u32), i16> = (|| {
        if !matches!(
            skill_object,
            SkillObject::ItemSocketingSupport {
                auto_use_aa_point: false,
                count: 1,
                continuous: false,
            }
        ) {
            return Err(error_message::BAG_INVALID_ITEM);
        }
        let material = gem_item
            .cloned()
            .or_else(|| inv.item_by_id(gem.item_id))
            .ok_or(error_message::BAG_INVALID_ITEM)?;
        let owner_id = u64::from(player.character_id);
        if material.owner_id != owner_id
            || material.slot < 0
            || material.slot_type != slot_type::INVENTORY
            || material.count <= 0
        {
            return Err(error_message::BAG_INVALID_ITEM);
        }
        // The cast debit either left the decremented stack in its bag slot or removed a
        // single-unit stack; it must not have been moved elsewhere. Release the bag lock before
        // `holder_of_any` scans every container (it would otherwise relock the same bag).
        let still_in_bag = {
            let bag = inv.bag();
            let g = lock(&bag);
            match g.get_item_by_id(material.id) {
                Some(live) => {
                    if !is_current_bag_slot(&g, live) || live.owner_id != owner_id {
                        return Err(error_message::BAG_INVALID_ITEM);
                    }
                    true
                }
                None => false,
            }
        };
        if !still_in_bag && inv.holder_of_any(material.id).is_some() {
            return Err(error_message::BAG_INVALID_ITEM);
        }
        let Some((holder, target)) = owned_equipment_target(&inv, player, target_id) else {
            return Err(error_message::BAG_INVALID_ITEM);
        };
        let (slot, copper) =
            deterministic_socketing_plan_checked(server, player, &target, &material)
                .map_err(socketing_error_code)?;
        let slot_index = usize::try_from(slot)
            .ok()
            .and_then(|s| s.checked_add(4))
            .filter(|&i| i < target.details.gem_ids.len())
            .ok_or(error_message::BAG_INVALID_ITEM)?;
        // Re-check the live target under its own container lock (the plan used a snapshot).
        {
            let g = lock(&holder);
            if g.get_item_by_id(target_id).is_none_or(|live| {
                live.id != target.id
                    || live.template_id != target.template_id
                    || live.count != 1
                    || live.details.gem_ids[slot_index] != 0
            }) {
                return Err(error_message::BAG_INVALID_ITEM);
            }
        }
        {
            let mut c = player.data();
            if c.money < i64::from(copper) {
                return Err(error_message::NOT_ENOUGH_MONEY);
            }
            c.money -= i64::from(copper);
        }
        let after = {
            let mut g = lock(&holder);
            let Some(live) = g.get_item_by_id_mut(target_id) else {
                // Undo the fee if the target vanished between the checks (cannot happen under
                // the economy operation lock, kept as a guarded fallback).
                player.data().money += i64::from(copper);
                return Err(error_message::BAG_INVALID_ITEM);
            };
            live.details.gem_ids[slot_index] = material.template_id;
            live.dirty = true;
            live.clone()
        };
        Ok((after, copper, material.template_id))
    })();
    match outcome {
        Ok((after, copper, template_id)) => {
            txn.out().send(
                player,
                task_packet(
                    task_type::SOCKETING,
                    vec![ItemTask::update(&after), ItemTask::MoneyChange(-copper)],
                ),
            );
            txn.out().send(
                player,
                SCItemSocketingLunagemResultPacket {
                    result: 1,
                    item_id: after.id,
                    template_id,
                    install: true,
                },
            );
            drop(txn);
            // The gem's unit modifiers are part of the gear bonuses of an equipped item.
            if after.slot_type == slot_type::EQUIPMENT {
                refresh_gear_bonuses(server, player);
            }
        }
        Err(error) => {
            send_error_message_to(&mut txn.out(), player, error);
            drop(txn);
            player.data().skill_char.skill_cancelled = true;
        }
    }
}

/// `ItemSocketing.Execute` with the 3.5 deterministic-installation branch (`value1 == 1`,
/// ordinary socketing skill and a Lunascale material). `skill_id` is `source.Skill.Id`;
/// `skill_object` is the cast's `SkillObject` (the single-installation contract).
#[allow(clippy::too_many_arguments)]
pub fn item_socketing_with_skill(
    server: &GameServer,
    player: &PlayerRef,
    gem: Option<SkillItem>,
    gem_item: Option<&Item>,
    target_item_id: Option<u64>,
    values: [i32; 4],
    skill_tl_id: u16,
    rng: &mut dyn LootRng,
    skill_id: u32,
    skill_object: &SkillObject,
) {
    let [value1, value2, value3, value4] = values;
    tracing::debug!(
        "Special effects: ItemSocketing value1 {value1}, value2 {value2}, value3 {value3}, value4 {value4}"
    );
    let Some(gem) = gem else {
        tracing::error!("Special effects: ItemSocketing casterObj is not a SkillItem");
        return;
    };
    let Some(target_id) = target_item_id else {
        tracing::error!("Special effects: ItemSocketing targetObj is not a SkillCastItemTarget");
        return;
    };
    if value1 == 1
        && skill_id == ORDINARY_SOCKETING_SKILL_ID
        && server
            .game_data
            .systems
            .economy
            .items
            .is_deterministic_socketing_material(gem.item_template_id)
    {
        deterministic_socket_equipment(server, player, &gem, gem_item, target_id, skill_object);
        return;
    }
    let mut txn = ItemTxn::begin(server);
    let inv = Inv::of(player);
    let target_holder = inv.holder_of(target_id);
    let gem_item = gem_item.cloned().or_else(|| inv.item_by_id(gem.item_id));
    let (Some(holder), Some(gem_item)) = (target_holder, gem_item) else {
        tracing::warn!(
            "Special effects: ItemSocketing targetItem {target_id} or gemItem {} not found",
            gem.item_id
        );
        drop(txn);
        player.data().skill_char.skill_cancelled = true;
        return;
    };
    let mut g = lock(&holder);
    let Some(equip) = g.get_item_by_id_mut(target_id) else {
        drop(g);
        player.data().skill_char.skill_cancelled = true;
        return;
    };
    if equip.has_flag(ITEM_FLAG_SECURE) {
        drop(g);
        send_error_message_to(&mut txn.out(), player, error_message::ITEM_SECURE_CONDITION);
        player.data().skill_char.skill_cancelled = true;
        return;
    }
    if !equip.is_equip() {
        tracing::warn!("Special effects: ItemSocketing targetItem {target_id} was not a EquipItem");
        drop(g);
        player.data().skill_char.skill_cancelled = true;
        return;
    }
    let data = &server.game_data.items;
    let mut rejection = None;
    let mut result = 0u8;
    let mut installed = false;
    match data.template(equip.template_id) {
        None => rejection = Some(error_message::INVALID_TARGET),
        Some(template) if template.level < ITEM_SOCKET_MIN_ITEM_LEVEL => {
            rejection = Some(error_message::SOCKET_TARGET_LEVEL);
        }
        Some(template) => {
            let gem_count = equip.details.gem_ids.iter().filter(|&&id| id != 0).count();
            if gem_item.template_id == crate::data::items::ITEM_DAWN_STONE {
                // DawnStone: the 1.2 client rejects a removal with no gems (`item_sockets_empty`).
                if gem_count == 0 {
                    rejection = Some(error_message::ITEM_SOCKETS_EMPTY);
                } else {
                    equip.details.gem_ids.fill(0);
                    result = 1;
                }
            } else if let Err(error) =
                socket_install_rejection(data, equip, template, gem_item.template_id, gem_count)
            {
                rejection = Some(error);
            } else {
                // All rules pass: roll for success. A rejected attempt never reaches this roll.
                let gem_roll = rng.next_i32(0, 10000);
                let gem_chance = data.socket_chance(gem_count as u32);
                if i64::from(gem_roll) < i64::from(gem_chance) {
                    equip.details.gem_ids[gem_count] = gem_item.template_id;
                    result = 1;
                } else {
                    // Failed: a failed socket attempt removes ALL currently socketed gems.
                    equip.details.gem_ids.fill(0);
                }
                installed = true;
            }
        }
    }
    if let Some(error) = rejection {
        drop(g);
        send_error_message_to(&mut txn.out(), player, error);
        drop(txn);
        // The cast already took the gem as its source item; cancelling refunds it and keeps
        // a rejected attempt free of a socket roll.
        player.data().skill_char.skill_cancelled = true;
        return;
    }
    // GemIds is a plain array, so no C# property setter marked the item dirty; without this the
    // next `ItemManager.Save` skips the socketing.
    equip.dirty = true;
    let after = equip.clone();
    drop(g);
    txn.out().send(
        player,
        task_packet(task_type::SOCKETING, vec![ItemTask::update(&after)]),
    );
    txn.out().send(
        player,
        SCItemSocketingLunagemResultPacket {
            result,
            item_id: after.id,
            template_id: gem_item.template_id,
            install: installed,
        },
    );
    drop(txn);
    // The gems' unit modifiers are part of the gear bonuses of an equipped item.
    if after.slot_type == slot_type::EQUIPMENT {
        refresh_gear_bonuses(server, player);
    }
    broadcast_with_self(server, player, &SCSkillEndedPacket { tl: skill_tl_id });
}

/// [`item_socketing_with_skill`] without a skill context (the legacy / direct-call surface).
/// A random lunagem socket attempt can never take the deterministic 3.5 branch.
#[allow(clippy::too_many_arguments)]
pub fn item_socketing(
    server: &GameServer,
    player: &PlayerRef,
    gem: Option<SkillItem>,
    gem_item: Option<&Item>,
    target_item_id: Option<u64>,
    values: [i32; 4],
    skill_tl_id: u16,
    rng: &mut dyn LootRng,
) {
    item_socketing_with_skill(
        server,
        player,
        gem,
        gem_item,
        target_item_id,
        values,
        skill_tl_id,
        rng,
        0,
        &SkillObject::None,
    );
}

/// Recomputes the gear bonuses after an equipped item changed in place (gems, lunastone).
fn refresh_gear_bonuses(server: &GameServer, player: &PlayerRef) {
    if let Some(hooks) = server.systems.economy.hooks.gear.get() {
        hooks.update_gear_bonuses(server, &WorldObject::from(player), None, None);
    }
}

/// `MagicalEnchant.Execute` (world interaction: lunastones). The C# checks `targetType` before
/// `casterType`.
pub fn magical_enchant(
    server: &GameServer,
    player: &PlayerRef,
    skill_item: Option<SkillItem>,
    target_item_id: Option<u64>,
) {
    let Some(target_id) = target_item_id else {
        return;
    };
    let Some(skill_item) = skill_item else { return };
    let mut txn = ItemTxn::begin(server);
    // Deviation: the C# searched the bag only (`Bag.GetItemByItemId`); like the lunagem
    // socketing this also finds the item in the equipment (and bank) container.
    let Some(holder) = Inv::of(player).holder_of(target_id) else {
        return;
    };
    let mut g = lock(&holder);
    let Some(equip) = g.get_item_by_id_mut(target_id) else {
        return;
    };
    if !equip.is_equip() {
        return;
    }
    equip.details.rune_id = skill_item.item_template_id;
    // A plain details field: mark the item so the next save writes the lunastone.
    equip.dirty = true;
    let after = equip.clone();
    drop(g);
    txn.out().send(
        player,
        SCItemSocketingLunastoneResultPacket {
            result: true,
            item_id: after.id,
            template_id: skill_item.item_template_id,
        },
    );
    txn.out().send(
        player,
        task_packet(task_type::ENCHANT_MAGICAL, vec![ItemTask::update(&after)]),
    );
    drop(txn);
    // The lunastone's unit modifiers are part of the gear bonuses of an equipped item.
    if after.slot_type == slot_type::EQUIPMENT {
        refresh_gear_bonuses(server, player);
    }
}

/// `ItemCapScale.Execute` (tempering). `skill_id` = `skill.Id` (`GetItemCapScale(skillId)`).
pub fn item_cap_scale(
    server: &GameServer,
    player: &PlayerRef,
    temper: Option<SkillItem>,
    target_item_id: Option<u64>,
    skill_id: u32,
    values: [i32; 4],
    rng: &mut dyn LootRng,
) {
    item_cap_scale_roll(
        server,
        player,
        temper,
        target_item_id,
        skill_id,
        values,
        rng,
        None,
    );
}

/// `ItemRefurbishment.Execute` (special 126): `ItemCapScale` with `equipmentType = value1`
/// (0 any, 1 weapon, 2 armor) and the `ScaleCap` task + `SCRefurbishmentResultPacket` reply
/// instead of the `EnchantPhysical` task and the temper chat message.
pub fn item_refurbishment(
    server: &GameServer,
    player: &PlayerRef,
    temper: Option<SkillItem>,
    target_item_id: Option<u64>,
    skill_id: u32,
    values: [i32; 4],
    rng: &mut dyn LootRng,
) {
    item_cap_scale_roll(
        server,
        player,
        temper,
        target_item_id,
        skill_id,
        values,
        rng,
        Some(values[0]),
    );
}

#[allow(clippy::too_many_arguments)]
fn item_cap_scale_roll(
    server: &GameServer,
    player: &PlayerRef,
    temper: Option<SkillItem>,
    target_item_id: Option<u64>,
    skill_id: u32,
    values: [i32; 4],
    rng: &mut dyn LootRng,
    refurbishment_equipment_type: Option<i32>,
) {
    let [value1, value2, value3, value4] = values;
    let refurbishment = refurbishment_equipment_type.is_some();
    let equipment_type = refurbishment_equipment_type.unwrap_or(0);
    let action = if refurbishment {
        "ItemRefurbishment"
    } else {
        "ItemCapScale"
    };
    tracing::debug!(
        "Special effects: {action} value1 {value1}, value2 {value2}, value3 {value3}, value4 {value4}"
    );
    // C#: the (SkillItem) / (SkillCastItemTarget) casts throw on other types; the C#
    // `casterObj is not SkillItem source` returns before the item lookup.
    let (Some(source), Some(target_id)) = (temper, target_item_id) else {
        tracing::error!("{action}: caster or target object of the wrong type");
        return;
    };
    let mut txn = ItemTxn::begin(server);
    let inv = Inv::of(player);
    let Some(holder) = inv.holder_of(target_id) else {
        return;
    };
    let mut g = lock(&holder);
    let Some(equip) = g.get_item_by_id_mut(target_id) else {
        return;
    };
    if !equip.is_equip() {
        tracing::error!("{action}: item {target_id} is not an EquipItem"); // InvalidCast
        return;
    }
    // `ItemCapScale.GetTarget`: only inventory / equipment items, not the forbidden set, and
    // `ItemRefurbishment`'s `value1` selects any (0), weapon (1) or armor (2) only.
    let allowed_class = match equipment_type {
        0 => true,
        1 => equip.class == ItemClass::Weapon,
        2 => equip.class == ItemClass::Armor,
        _ => false,
    };
    let allowed_slot = matches!(equip.slot_type, slot_type::INVENTORY | slot_type::EQUIPMENT);
    // `item_cap_scale_forbids` (1.2 client `FUN_395a72d0`, the item's "scalable" property;
    // `FUN_3939dc20` answers the cast with SkillResult INVALID_TARGET 0x22, refused by the cast
    // validation before the source item is taken). This is the last line of defence for direct
    // effect calls: cancel so the source item (the temper) is refunded.
    if server
        .game_data
        .items
        .cap_scale_forbidden(equip.template_id)
        || !allowed_class
        || !allowed_slot
    {
        drop(g);
        drop(txn);
        player.data().skill_char.skill_cancelled = true;
        return;
    }
    let Some(scale) = server.game_data.items.item_cap_scale(skill_id).copied() else {
        tracing::error!("{action}: no item cap scale for skill {skill_id}"); // NRE
        return;
    };
    let old_physical = equip.details.temper_physical;
    let old_magical = equip.details.temper_magical;
    let physical = rng.next_i32(scale.scale_min, scale.scale_max) as u16;
    let magical = rng.next_i32(scale.scale_min, scale.scale_max) as u16;
    equip.details.temper_physical = physical;
    equip.details.temper_magical = magical;
    // Tempering must survive the next save.
    equip.dirty = true;
    let after = equip.clone();
    drop(g);
    if refurbishment {
        // The temper item is consumed as a skill reagent.
        txn.out().send(
            player,
            task_packet(task_type::SCALE_CAP, vec![ItemTask::update(&after)]),
        );
        txn.out().send(
            player,
            SCRefurbishmentResultPacket {
                item_id: after.id,
                material_template_id: source.item_template_id,
                old_physical,
                old_magical,
                physical,
                magical,
            },
        );
        return;
    }
    // The temper item is consumed as a skill reagent.
    txn.out().send(
        player,
        task_packet(task_type::ENCHANT_PHYSICAL, vec![ItemTask::update(&after)]),
    );
    system_message(
        &mut txn,
        player,
        format!("Temper:\n |cFFFFFFFF{physical}%|r Physical\n|cFFFFFFFF{magical}%|r Magical"),
    );
}

/// `ItemCapScaleReset.Execute`.
pub fn item_cap_scale_reset(
    server: &GameServer,
    player: &PlayerRef,
    temper: Option<SkillItem>,
    target_item_id: Option<u64>,
    values: [i32; 4],
) {
    let [value1, value2, value3, value4] = values;
    tracing::debug!(
        "Special effects: ItemCapScaleReset value1 {value1}, value2 {value2}, value3 {value3}, value4 {value4}"
    );
    let (Some(_), Some(target_id)) = (temper, target_item_id) else {
        tracing::error!("ItemCapScaleReset: caster or target object of the wrong type");
        return;
    };
    let mut txn = ItemTxn::begin(server);
    let inv = Inv::of(player);
    let Some(holder) = inv.holder_of(target_id) else {
        return;
    };
    let mut g = lock(&holder);
    let Some(equip) = g.get_item_by_id_mut(target_id) else {
        return;
    };
    if !equip.is_equip() {
        tracing::error!("ItemCapScaleReset: item {target_id} is not an EquipItem");
        return;
    }
    // The reset tool is refused by the same `item_cap_scale_forbids` set as `ItemCapScale`
    // (`FUN_395a72d0`; reset-tool path unverified, see PORTING.md); cancel so its source item is
    // refunded.
    if server
        .game_data
        .items
        .cap_scale_forbidden(equip.template_id)
    {
        drop(g);
        drop(txn);
        player.data().skill_char.skill_cancelled = true;
        return;
    }
    equip.details.temper_physical = 0;
    equip.details.temper_magical = 0;
    // A temper reset is a persisted equipment change too.
    equip.dirty = true;
    let after = equip.clone();
    drop(g);
    txn.out().send(
        player,
        task_packet(task_type::SCALE_CAP_RESET, vec![ItemTask::update(&after)]),
    );
    system_message(&mut txn, player, "Tempering reset".to_string());
    drop(txn);
    // An equipped item's reset refreshes the gear bonuses (C# UpdateGearBonuses(null, null)).
    if after.slot_type == slot_type::EQUIPMENT {
        refresh_gear_bonuses(server, player);
    }
}

/// `ItemContainer.TryRechargeEquipment` + `RechargeItemBuff.Execute` (special 95): restarts
/// the charge window of a bag equip item with `recharge_buff_id`, consuming the skill's
/// catalyst (`SkillReagents`). The target must be an owned bag equip item (an equipped target
/// answers `CannotRechargeWhenEquipped`); a restricted `recharge_restrict_item_id` must match
/// the catalyst template. Sends the detail update and an empty `RechargeBuff` task.
pub fn recharge_item_buff(
    server: &GameServer,
    player: &PlayerRef,
    source: SkillItem,
    target_item_id: u64,
    skill_id: u32,
) -> Outcome {
    let inv = Inv::of(player);
    let bag = inv.bag();
    let owner_id = u64::from(player.character_id);
    let data = &server.game_data.items;
    let now = chrono::Utc::now().timestamp();
    let mut txn = ItemTxn::begin(server);
    let applied = (|| -> Option<(Item, Item)> {
        let (reagent, equipment) = {
            let g = lock(&bag);
            let owned = |id: u64| -> Option<Item> {
                g.get_item_by_id(id)
                    .filter(|i| i.slot_type == slot_type::INVENTORY && i.owner_id == owner_id)
                    .cloned()
            };
            (owned(source.item_id)?, owned(target_item_id)?)
        };
        if !is_skill_reagent(server, &reagent, skill_id) || reagent.id == target_item_id {
            return None;
        }
        if !equipment.is_equip() {
            return None;
        }
        let template = data.template(equipment.template_id)?;
        let equip = template.equip()?;
        if equip.recharge_buff_id == 0 {
            return None;
        }
        if equip.recharge_restrict_item_id != 0
            && i64::from(equip.recharge_restrict_item_id) != i64::from(reagent.template_id)
        {
            return None;
        }
        let charge_count = equip.charge_count;
        let sets_unpack_time = template.bind_type == bind_type::BIND_ON_UNPACK
            || (template.bind_type == bind_type::BIND_ON_PICKUP_PACK
                && equipment.has_flag(ITEM_FLAG_UNPACKED));
        let mut g = lock(&bag);
        let consumed = g.consume_item(
            task_type::SKILL_REAGENTS,
            reagent.template_id,
            1,
            Some(reagent.id),
            &mut txn.env,
        );
        if consumed != 1 {
            return None;
        }
        let it = g.get_item_by_id_mut(target_item_id)?;
        it.charge_start_time = now;
        if sets_unpack_time {
            it.unpack_time = now;
        }
        it.details.charge_time = now;
        it.charge_count = charge_count;
        it.dirty = true;
        let after = it.clone();
        drop(g);
        Some((reagent, after))
    })();
    let (reagent, after) = match applied {
        Some(v) => v,
        None => {
            let equipped = {
                let equipment = inv.equipment();
                let g = lock(&equipment);
                g.get_item_by_id(target_item_id).is_some_and(|it| {
                    it.is_equip() && it.slot_type == slot_type::EQUIPMENT && it.owner_id == owner_id
                })
            };
            let err = if equipped {
                error_message::CANNOT_RECHARGE_WHEN_EQUIPPED
            } else {
                error_message::ITEM_CANNOT_USE
            };
            send_error_message_to(&mut txn.out(), player, err);
            return Outcome::Cancelled;
        }
    };
    drop(txn);
    let chance = player.data().unit.skill_state.condition_chance;
    if chance {
        server
            .systems
            .skills
            .ext
            .quests()
            .item_use_template(server, player, reagent.template_id);
    }
    player.send(SCItemDetailUpdatedPacket {
        item_id: after.id,
        slot_type: after.slot_type,
        slot: after.slot as u8,
        detail: ItemDetail::for_item(data, &after),
    });
    player.send(SCItemTaskSuccessPacket {
        action: task_type::RECHARGE_BUFF,
        tasks: Vec::new(),
        force_remove: Vec::new(),
    });
    Outcome::Done
}

/// `ItemContainer.RevertItemLook` + `RevertItemLook.Execute` (special 119): removes the look
/// image of an equip item (or glider backpack), resets the dye to the template default, clears
/// the UCC flag and consumes the skill's catalyst reagent (`ItemTaskType.SkillReagents`).
///
/// `SCItemTaskSuccessPacket(SkillReagents)` and the consumption hooks flush before the detail
/// packet (the C# order), then the optional UCC reset and the `RevertItemLook` task follow.
pub fn revert_item_look(
    server: &GameServer,
    player: &PlayerRef,
    source: SkillItem,
    target_item_id: u64,
    skill_id: u32,
) -> Outcome {
    let inv = Inv::of(player);
    let bag = inv.bag();
    let owner_id = u64::from(player.character_id);
    let data = &server.game_data.items;
    let mut txn = ItemTxn::begin(server);
    let validated = (|| -> Result<(Item, Item, u8), i16> {
        let (reagent, item) = {
            let g = lock(&bag);
            let owned = |id: u64| -> Option<Item> {
                g.get_item_by_id(id)
                    .filter(|i| i.slot_type == slot_type::INVENTORY && i.owner_id == owner_id)
                    .cloned()
            };
            (owned(source.item_id), owned(target_item_id))
        };
        let reagent = reagent.ok_or(error_message::FAILED_TO_CHANGE_ITEM_LOOK)?;
        if !is_skill_reagent(server, &reagent, skill_id) || reagent.id == target_item_id {
            return Err(error_message::FAILED_TO_CHANGE_ITEM_LOOK);
        }
        let item = item.ok_or(error_message::FAILED_TO_CHANGE_ITEM_LOOK)?;
        let equip = if item.is_equip() {
            data.template(item.template_id).and_then(|t| t.equip())
        } else {
            None
        };
        let is_glider = item.class == ItemClass::Backpack
            && matches!(
                data.template(item.template_id).map(|t| &t.kind),
                Some(TemplateKind::Backpack { backpack_type })
                    if *backpack_type == backpack_type::GLIDER
            );
        if equip.is_none() && !is_glider {
            return Err(error_message::FAILED_TO_CHANGE_ITEM_LOOK);
        }
        let image = item.details.image_item_template_id;
        if image == 0 || image == item.template_id {
            return Err(error_message::FAILED_TO_CHANGE_ITEM_LOOK);
        }
        if item.has_flag(ITEM_FLAG_SECURE) {
            return Err(error_message::ITEM_SECURE_CONDITION);
        }
        let default_dye = equip.map(|e| e.default_dye_item_id);
        let consumed = {
            let mut g = lock(&bag);
            g.consume_item(
                task_type::SKILL_REAGENTS,
                reagent.template_id,
                1,
                Some(reagent.id),
                &mut txn.env,
            )
        };
        if consumed != 1 {
            return Err(error_message::FAILED_TO_USE_ITEM);
        }
        let cleared_ucc = u8::from(item.ucc_id != 0 || item.has_flag(ITEM_FLAG_HAS_UCC));
        let after = {
            let mut g = lock(&bag);
            let Some(it) = g.get_item_by_id_mut(target_item_id) else {
                return Err(error_message::FAILED_TO_CHANGE_ITEM_LOOK);
            };
            it.details.image_item_template_id = 0;
            if let Some(dye) = default_dye {
                it.details.dye_item_id = dye;
            }
            it.ucc_id = 0;
            it.flags &= !ITEM_FLAG_HAS_UCC;
            it.dirty = true;
            it.clone()
        };
        Ok((reagent, after, cleared_ucc))
    })();
    let (reagent, after, cleared_ucc) = match validated {
        Ok(v) => v,
        Err(err) => {
            send_error_message_to(&mut txn.out(), player, err);
            return Outcome::Cancelled;
        }
    };
    // Persistence, the `SkillReagents` task and its consumption hooks flush before the
    // client notifications (the C# `ConsumeItemCore` sends inline inside `RevertItemLook`).
    drop(txn);
    let chance = player.data().unit.skill_state.condition_chance;
    if chance {
        server
            .systems
            .skills
            .ext
            .quests()
            .item_use_template(server, player, reagent.template_id);
    }
    player.send(SCItemDetailUpdatedPacket {
        item_id: after.id,
        slot_type: after.slot_type,
        slot: after.slot as u8,
        detail: ItemDetail::for_item(data, &after),
    });
    let mut tasks = Vec::new();
    if cleared_ucc != 0 {
        tasks.push(ItemTask::update_bits(&after));
        player.send(SCItemUccDataChangedPacket {
            ucc_id: 0,
            player_id: player.character_id,
            target_item_id: after.id,
        });
    }
    player.send(SCItemTaskSuccessPacket {
        action: task_type::REVERT_ITEM_LOOK,
        tasks,
        force_remove: Vec::new(),
    });
    Outcome::Done
}

/// `CleanupLookConvert.Execute` (special 103): clears the target item's look image and consumes
/// one powder from its holding container (`ConvertItemLook`). The target and powder are looked
/// up with `Inventory.GetItemById` (equipment, inventory and bank); the target must carry an
/// image and must not be secured. `SCItemTaskSuccessPacket(ConvertItemLook, [ItemUpdate])` is
/// sent before the powder consumption task, as in the 3.5 C#.
pub fn cleanup_look_convert(
    server: &GameServer,
    player: &PlayerRef,
    source: Option<SkillItem>,
    target_item_id: Option<u64>,
) -> Outcome {
    let Some(target_id) = target_item_id else {
        return Outcome::Cancelled;
    };
    let inv = Inv::of(player);
    let mut txn = ItemTxn::begin(server);
    let Some(target) = inv.item_by_id(target_id) else {
        return Outcome::Cancelled;
    };
    if target.details.image_item_template_id == 0 {
        // Is not an item with an image on it
        send_error_message_to(
            &mut txn.out(),
            player,
            error_message::ITEM_LOOK_CONVERT_AS_INVALID_COMBINATION,
        );
        return Outcome::Cancelled;
    }
    if target.has_flag(ITEM_FLAG_SECURE) {
        send_error_message_to(&mut txn.out(), player, error_message::ITEM_SECURE_CONDITION);
        return Outcome::Cancelled;
    }
    let Some(source) = source else {
        return Outcome::Cancelled;
    };
    let Some(powder) = inv.item_by_id(source.item_id) else {
        return Outcome::Cancelled;
    };
    if powder.count < 1 {
        return Outcome::Cancelled;
    }
    let Some(holder) = inv.holder_of(target_id) else {
        return Outcome::Cancelled;
    };
    let after = {
        let mut g = lock(&holder);
        let Some(it) = g.get_item_by_id_mut(target_id) else {
            return Outcome::Cancelled;
        };
        it.details.image_item_template_id = 0;
        it.dirty = true;
        it.clone()
    };
    txn.out().send(
        player,
        task_packet(task_type::CONVERT_ITEM_LOOK, vec![ItemTask::update(&after)]),
    );
    if let Some(c) = inv.holder_of_any(powder.id) {
        lock(&c).consume_item(
            task_type::CONVERT_ITEM_LOOK,
            powder.template_id,
            1,
            Some(powder.id),
            &mut txn.env,
        );
    }
    Outcome::Done
}

/// `Skinize.Execute` (special 108): marks the target item as skinized and consumes one powder
/// from its holding container (`Skinize`). A target that is already skinized answers
/// `ItemLookConvertAsNotUseAsSkin`, then a secured target answers `ItemSecureCondition`; the
/// `ItemUpdateBits` task is sent before the powder consumption task.
pub fn skinize(
    server: &GameServer,
    player: &PlayerRef,
    source: Option<SkillItem>,
    target_item_id: Option<u64>,
) -> Outcome {
    let Some(target_id) = target_item_id else {
        return Outcome::Cancelled;
    };
    let inv = Inv::of(player);
    let mut txn = ItemTxn::begin(server);
    let Some(target) = inv.item_by_id(target_id) else {
        return Outcome::Cancelled;
    };
    if target.has_flag(ITEM_FLAG_SKINIZED) {
        // Already an image item
        send_error_message_to(
            &mut txn.out(),
            player,
            error_message::ITEM_LOOK_CONVERT_AS_NOT_USE_AS_SKIN,
        );
        return Outcome::Cancelled;
    }
    if target.has_flag(ITEM_FLAG_SECURE) {
        send_error_message_to(&mut txn.out(), player, error_message::ITEM_SECURE_CONDITION);
        return Outcome::Cancelled;
    }
    let Some(source) = source else {
        return Outcome::Cancelled;
    };
    let Some(powder) = inv.item_by_id(source.item_id) else {
        return Outcome::Cancelled;
    };
    if powder.count < 1 {
        return Outcome::Cancelled;
    }
    let Some(holder) = inv.holder_of(target_id) else {
        return Outcome::Cancelled;
    };
    let after = {
        let mut g = lock(&holder);
        let Some(it) = g.get_item_by_id_mut(target_id) else {
            return Outcome::Cancelled;
        };
        it.flags |= ITEM_FLAG_SKINIZED;
        it.dirty = true;
        it.clone()
    };
    txn.out().send(
        player,
        task_packet(task_type::SKINIZE, vec![ItemTask::update_bits(&after)]),
    );
    if let Some(c) = inv.holder_of_any(powder.id) {
        lock(&c).consume_item(
            task_type::SKINIZE,
            powder.template_id,
            1,
            Some(powder.id),
            &mut txn.env,
        );
    }
    Outcome::Done
}
