use crate::models::container::{slot_type, ContainerRef};
use crate::models::item::{Item, ITEM_FLAG_SECURE};
use crate::models::item_task::{task_type, ItemFx, ItemTask};
use crate::server::GameServer;
use crate::systems::skills::geometry::Target;
use crate::world::PlayerRef;

use super::super::inventory::{send_error_message_to, Inv, ItemTxn};
use super::super::item_effect_packets::SCItemUccDataChangedPacket;
use super::super::{error_message, inventory, loot};
use super::LootRng;
use super::{actability_type, lock, task_packet, Outcome, SkillItem};

// ---------------------------------------------------------------------------------------------
// Conversion / gain item / loot packs
// ---------------------------------------------------------------------------------------------

/// `ItemConversion.Execute` (disenchanting a bag item into its conversion product).
pub fn item_conversion(
    server: &GameServer,
    player: &PlayerRef,
    target_item_id: Option<u64>,
    values: [i32; 4],
    rng: &mut dyn LootRng,
) -> Outcome {
    let [value1, value2, value3, value4] = values;
    tracing::debug!(
        "Special effects: ItemConversion value1 {value1}, value2 {value2}, value3 {value3}, value4 {value4}"
    );
    let Some(target_id) = target_item_id else {
        return Outcome::Cancelled;
    };
    let data = &server.game_data.items;
    let conv = &server.game_data.systems.economy.items.conversion;
    let mut txn = ItemTxn::begin(server);
    let inv = Inv::of(player);
    let bag = inv.bag();
    let Some(target) = lock(&bag).get_item_by_id(target_id).cloned() else {
        return Outcome::Cancelled;
    };
    let Some(template) = data.template(target.template_id) else {
        return Outcome::Cancelled;
    };
    if super::item_security::refuse_if_locked(player, &target) {
        return Outcome::Cancelled;
    }
    if !template.disenchantable {
        return Outcome::Cancelled;
    }
    let id = target.template_id;
    let Some(reagent) = conv.reagent_for_item(target.grade, template.impl_id, id, template.level)
    else {
        tracing::error!("Couldn't find Reagent for item {id}");
        return Outcome::Cancelled;
    };
    let Some(product) = conv.product_from_reagent(reagent) else {
        tracing::error!("Couldn't find Product from Reagent for item {id}");
        return Outcome::Cancelled;
    };
    let product_roll = rng.next_i32(0, 10000);
    if product_roll < product.chance_rate {
        // give product (TODO in C#: weights)
        let value = rng.next_i32(product.min_output, product.max_output.wrapping_add(1));
        let ok = lock(&bag).acquire_default_item(
            task_type::CONVERSION,
            product.output_item_id,
            value,
            -1,
            0,
            &mut txn.env,
        );
        if !ok {
            send_error_message_to(&mut txn.out(), player, error_message::BAG_FULL);
            return Outcome::Cancelled;
        }
    }
    // consumes target item from stack or if there is only 1, destroy item
    lock(&bag).consume_item(
        task_type::CONVERSION,
        target.template_id,
        1,
        Some(target.id),
        &mut txn.env,
    );
    Outcome::Done
}

/// `GainItem.Execute` (`value1` = item template, `value2` = count).
pub fn gain_item(server: &GameServer, player: &PlayerRef, values: [i32; 4]) {
    let [value1, value2, value3, value4] = values;
    tracing::debug!(
        "Special effects: GainItem value1 {value1}, value2 {value2}, value3 {value3}, value4 {value4}"
    );
    if value1 <= 0 {
        tracing::warn!("Special effects: GainItem ignored invalid item template id {value1}");
        return;
    }
    let item_id = value1 as u32;
    let count = if value2 > 0 { value2 } else { 1 };
    // 3.5 `GainItem.Execute`: a loot-quest item is only granted while that quest is active.
    if let Some(template) = server.game_data.items.template(item_id) {
        if template.loot_quest_id > 0
            && !super::super::looting::has_quest(server, player, template.loot_quest_id)
        {
            tracing::debug!(
                "Special effects: GainItem skipped item {item_id}: quest {} is not active",
                template.loot_quest_id
            );
            return;
        }
    }
    let mut txn = ItemTxn::begin(server);
    let inv = Inv::of(player);
    let acquired = inventory::try_add_new_item(
        &mut txn,
        &inv,
        task_type::SKILL_EFFECT_GAIN_ITEM,
        item_id,
        count,
        0,
        0,
    );
    if !acquired {
        tracing::warn!(
            "Special effects: GainItem failed to give item {item_id} x{count} to character {}",
            player.character_id
        );
        // Deviation from the C# (log only): a valid item that did not fit tells the client.
        if txn.data().template(item_id).is_some() {
            send_error_message_to(&mut txn.out(), player, error_message::BAG_FULL);
        }
    }
}

/// `GainItemWithPosImprint.Execute` (special 32). The C# body is a `// TODO` stub; the data
/// gives the behaviour: `special_effects` 405 (`value1` 5054, template not in 1.2 data), 546
/// (8120 Guide Map), 547 (8122 Guide Gate) and 548 (8124 Guide Compass) each create `value1` x1
/// for the player caster with `ItemTaskType.SkillEffectGainItemWithPos`. The tools that grant
/// them (5053 / 8119 / 8121 / 8123, skills 11402 / 11635 / 11637 / 11638) are consumed as skill
/// reagents. The position imprint has no 1.2 item detail type, so the item is created without
/// one (see `PORTING.md`).
pub fn gain_item_with_pos_imprint(server: &GameServer, player: &PlayerRef, values: [i32; 4]) {
    let [value1, value2, value3, value4] = values;
    tracing::debug!(
        "Special effects: GainItemWithPosImprint value1 {value1}, value2 {value2}, value3 {value3}, value4 {value4}"
    );
    if value1 <= 0 {
        tracing::warn!(
            "Special effects: GainItemWithPosImprint ignored invalid item template id {value1}"
        );
        return;
    }
    let item_id = value1 as u32;
    let mut txn = ItemTxn::begin(server);
    if txn.data().template(item_id).is_none() {
        tracing::warn!(
            "Special effects: GainItemWithPosImprint ignored unknown item template {item_id}"
        );
        return;
    }
    let inv = Inv::of(player);
    let acquired = inventory::try_add_new_item(
        &mut txn,
        &inv,
        task_type::SKILL_EFFECT_GAIN_ITEM_WITH_POS,
        item_id,
        1,
        0,
        0,
    );
    if !acquired {
        tracing::warn!(
            "Special effects: GainItemWithPosImprint failed to give item {item_id} to character {}",
            player.character_id
        );
    }
}

/// `ExpToItem.Execute` (special 96). The C# body is a `// TODO` stub; 1.2 data row 12462 has
/// `value1 = 10000` (experience spent) and `value2 = 28329` ("Timeglass Bottle"), cast from the
/// consumed tool item 28328 ("Empty Timeglass Bottle", skill 22580). The experience is deducted
/// directly (not through `AddExp`, which recomputes the level and could level the character
/// down) and reported with `SCExpChangedPacket`. `Outcome::Cancelled` leaves the reagent
/// unconsumed when the character lacks the experience or the bag cannot hold the product.
pub fn exp_to_item(server: &GameServer, player: &PlayerRef, values: [i32; 4]) -> Outcome {
    let [value1, value2, value3, value4] = values;
    tracing::debug!(
        "Special effects: ExpToItem value1 {value1}, value2 {value2}, value3 {value3}, value4 {value4}"
    );
    if value1 <= 0 || value2 <= 0 {
        tracing::warn!("Special effects: ExpToItem ignored invalid values {value1} / {value2}");
        return Outcome::Cancelled;
    }
    let item_id = value2 as u32;
    if server.game_data.items.template(item_id).is_none() {
        tracing::warn!("Special effects: ExpToItem ignored unknown item template {item_id}");
        return Outcome::Cancelled;
    }
    let inv = Inv::of(player);
    // Check the room before the experience is spent; otherwise the product would be lost.
    if !bag_can_accept_item(&server.game_data.items, &inv, item_id, 1) {
        let mut txn = ItemTxn::begin(server);
        send_error_message_to(&mut txn.out(), player, error_message::BAG_FULL);
        return Outcome::Cancelled;
    }
    let exp_cost = value1;
    if player.data().experience < exp_cost {
        return Outcome::Cancelled;
    }
    player.data().experience -= exp_cost;
    player.send(crate::systems::skills::packets::SCExpChangedPacket {
        obj_id: player.obj_id,
        exp: -exp_cost,
        should_add_ability_exp: false,
    });
    let mut txn = ItemTxn::begin(server);
    let acquired = inventory::try_add_new_item(
        &mut txn,
        &inv,
        task_type::SKILL_EFFECT_EXP_TO_ITEM,
        item_id,
        1,
        0,
        0,
    );
    if !acquired {
        tracing::warn!(
            "Special effects: ExpToItem failed to give item {item_id} to character {}",
            player.character_id
        );
    }
    Outcome::Done
}

/// Whether the bag can take `count` units of `template_id` (`AcquireDefaultItemEx`'s free-space
/// calculation: partial stacks plus free slots).
fn bag_can_accept_item(
    data: &crate::data::items::ItemData,
    inv: &Inv,
    template_id: u32,
    count: i32,
) -> bool {
    let Some(template) = data.template(template_id) else {
        return false;
    };
    if count <= 0 {
        return true;
    }
    let max = template.max_count;
    if max <= 0 {
        return false;
    }
    let bag = inv.bag();
    let guard = bag
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (stacks, units) = guard.items_by_template(template_id, -1);
    let free = stacks.len() as i32 * max - units + guard.free_slot_count() * max;
    count <= free
}

/// `GainItemWithEmblemImprint.Execute`: `UccManager.CreateStamp(target, sourceItem)` where
/// the source is the casting item (`ItemManager.GetItemByItemId`) and `target` must be a
/// character.
pub fn gain_item_with_emblem_imprint(
    server: &GameServer,
    target: Option<&PlayerRef>,
    source: Option<SkillItem>,
    source_item: Option<&Item>,
    values: [i32; 4],
) {
    let [value1, value2, value3, value4] = values;
    tracing::debug!(
        "Special effects: GainItemWithEmblemImprint value1 {value1}, value2 {value2}, value3 {value3}, value4 {value4}"
    );
    let Some(source) = source else {
        tracing::error!("GainItemWithEmblemImprint: casterObj is not a SkillItem"); // InvalidCast
        return;
    };
    let source_item = match source_item {
        Some(item) => item.clone(),
        None => {
            let Some(item) = server.items.item_by_id(source.item_id) else {
                return;
            };
            item
        }
    };
    if let Some(player) = target {
        create_stamp(server, player, &source_item);
    }
}

/// `UccManager.CreateStamp(player, sourceInk)`: a new crest stamp with the ink's UCC.
pub fn create_stamp(server: &GameServer, player: &PlayerRef, source_ink: &Item) {
    let mut txn = ItemTxn::begin(server);
    let Some(mut item) = txn.env.create(crate::data::items::ITEM_CREST_STAMP, 1, 0) else {
        tracing::error!("CreateStamp: could not create a crest stamp"); // NRE in C#
        return;
    };
    item.set_ucc(source_ink.ucc_id);
    let bag = Inv::of(player).bag();
    let data = txn.data();
    let res = lock(&bag).add_item(
        task_type::GAIN_ITEM_WITH_UCC,
        item,
        -1,
        data,
        &mut txn.env.fx,
    );
    if let Err(item) = res {
        // The new item stays in the C# `_allItems`.
        txn.env.fx.push(ItemFx::Orphaned(Box::new(item)));
    }
}

/// `GiveCashPoint` (118): `SkillItem.ResolveSourceItem(character)` and the source debit from
/// its actual bag/equipment container (AAC3500 `013f80b`).
///
/// `None` when the cast item is not the caster's live bag/equipment item (the C# skips the
/// whole effect, including the cash-point reply). `Some((template_id, consumed))` when it
/// resolves: a Secure item or a failed consume returns `false` and still answers with the
/// current credits, while `true` means one unit was taken with the `ConsumeSkillSource` task.
pub fn give_cash_point_source(
    server: &GameServer,
    player: &PlayerRef,
    item_id: u64,
) -> Option<(u32, bool)> {
    if item_id == 0 {
        return None;
    }
    let inv = Inv::of(player);
    let mut txn = ItemTxn::begin(server);
    for st in [slot_type::INVENTORY, slot_type::EQUIPMENT] {
        let Some(container) = inv.get(st) else {
            continue;
        };
        let mut guard = lock(&container);
        let Some(item) = guard.get_item_by_id(item_id).cloned() else {
            continue;
        };
        // `ResolveSourceItem`: owned by the caster and still the item at its recorded slot.
        let at_slot = guard
            .get_item_by_slot(item.slot)
            .is_some_and(|live| live.id == item_id);
        if item.owner_id != u64::from(player.character_id) || !at_slot {
            return None;
        }
        // `HoldingContainer.ConsumeItem`: the preferred-item path refuses a Secure item (0)
        // and emits the count/remove task on success.
        let consumed = guard.consume_item(
            task_type::CONSUME_SKILL_SOURCE,
            item.template_id,
            1,
            Some(item_id),
            &mut txn.env,
        ) > 0;
        return Some((item.template_id, consumed));
    }
    None
}

/// `UccManager.ApplyStamp(stamp, targetItem)`.
pub fn apply_stamp(stamp: &Item, target: &mut Item) {
    target.set_ucc(stamp.ucc_id);
}

/// Resolve both UCC operands, preferring the cast's pre-debit `source_item` snapshot over the
/// live (already debited) source. The caller holds an ItemTxn.
fn ucc_operands(
    player: &PlayerRef,
    source: SkillItem,
    source_item: Option<&Item>,
    target_id: u64,
) -> Option<(Item, ContainerRef)> {
    if let Some(item) = source_item {
        if source.item_id == target_id
            || item.id != source.item_id
            || item.template_id != source.item_template_id
            || item.count <= 0
        {
            return None;
        }
        let inv = Inv::of(player);
        let holder = inv.holder_of(target_id)?;
        let valid_target = lock(&holder)
            .get_item_by_id(target_id)
            .is_some_and(|target| {
                target.owner_id == u64::from(player.character_id) && target.count > 0
            });
        return valid_target.then_some((item.clone(), holder));
    }
    owned_ucc_items(player, source, target_id)
}

/// Resolve both UCC operands in the caster's inventory while the caller holds an ItemTxn.
/// Loose items and other characters' containers cannot be addressed by an item skill.
fn owned_ucc_items(
    player: &PlayerRef,
    source: SkillItem,
    target_id: u64,
) -> Option<(Item, ContainerRef)> {
    if source.item_id == target_id {
        return None;
    }
    let inv = Inv::of(player);
    let source_item = inv.item_by_id(source.item_id)?;
    if source_item.owner_id != u64::from(player.character_id)
        || source_item.template_id != source.item_template_id
        || source_item.count <= 0
    {
        return None;
    }
    let holder = inv.holder_of(target_id)?;
    let valid_target = lock(&holder)
        .get_item_by_id(target_id)
        .is_some_and(|item| item.owner_id == u64::from(player.character_id) && item.count > 0);
    valid_target.then_some((source_item, holder))
}

/// `ImprintUccEffect.Apply` (stamp a UCC onto an item). The caller supplies the caster and
/// cancels rejected effects before the skill's subsequent reagent consumption.
///
/// WP-U2: the target template must be a `ucc_applicables` kind-2 item and the stamp UCC's
/// non-zero patterns must be `emblem_patterns` ids. Both checks are permissive when the table
/// has no rows (the pre-WP-U2 behaviour); a UCC id with no loaded `uccs` row carries no known
/// patterns and is accepted. A refusal is the existing `Outcome::Cancelled` path, so the stamp
/// and the target keep their UCCs and the skill keeps its reagent.
pub fn imprint_ucc(
    server: &GameServer,
    target: Option<&PlayerRef>,
    stamp: Option<SkillItem>,
    stamp_item: Option<&Item>,
    target_item_id: Option<u64>,
) -> Outcome {
    tracing::trace!("ImprintUccEffect");
    let (Some(player), Some(stamp), Some(target_id)) = (target, stamp, target_item_id) else {
        return Outcome::Cancelled;
    };
    let mut txn = ItemTxn::begin(server);
    let Some((stamp_item, holder)) = ucc_operands(player, stamp, stamp_item, target_id) else {
        return Outcome::Cancelled;
    };
    let secure_target = {
        let container = lock(&holder);
        container
            .get_item_by_id(target_id)
            .is_some_and(|target_item| target_item.has_flag(ITEM_FLAG_SECURE))
    };
    if secure_target {
        send_error_message_to(&mut txn.out(), player, error_message::ITEM_SECURE_CONDITION);
        return Outcome::Cancelled;
    }
    if stamp_item.ucc_id == 0 {
        tracing::warn!(
            "ImprintUccEffect: stamp item {} has no UCC id",
            stamp_item.id
        );
        return Outcome::Cancelled;
    }
    let ucc_data = &server.game_data.systems.economy.ucc;
    if let Some(ucc) = server.streams.ucc.get_ucc(stamp_item.ucc_id) {
        for (field, pattern) in [("pattern1", ucc.pattern1), ("pattern2", ucc.pattern2)] {
            if !ucc_data.pattern_exists(pattern) {
                tracing::warn!(
                    "ImprintUccEffect refused: UCC {} {field} {pattern} is not an emblem_patterns id",
                    ucc.id
                );
                return Outcome::Cancelled;
            }
        }
    }
    let target_item = {
        let mut container = lock(&holder);
        let Some(target_item) = container.get_item_by_id_mut(target_id) else {
            return Outcome::Cancelled;
        };
        if !ucc_data.accepts_imprint(target_item.template_id) {
            tracing::warn!(
                "ImprintUccEffect refused: item template {} does not accept a UCC imprint",
                target_item.template_id
            );
            return Outcome::Cancelled;
        }
        apply_stamp(&stamp_item, target_item);
        target_item.clone()
    };
    txn.out().send(
        player,
        SCItemUccDataChangedPacket {
            ucc_id: stamp_item.ucc_id,
            player_id: player.character_id,
            target_item_id: target_item.id,
        },
    );
    txn.out().send(
        player,
        task_packet(
            task_type::GAIN_ITEM_WITH_UCC,
            vec![ItemTask::update_bits(&target_item)],
        ),
    );
    // Retail consumes the stamp with QuestRemoveSupplies; the C# leaves it to the skill.
    Outcome::Done
}

/// `CleanupUccEffect.Apply` (bleach: removes the UCC of an item).
pub fn cleanup_ucc(
    server: &GameServer,
    target: Option<&PlayerRef>,
    bleach: Option<SkillItem>,
    bleach_item: Option<&Item>,
    target_item_id: Option<u64>,
) -> Outcome {
    tracing::trace!("CleanupUccEffect");
    let (Some(player), Some(bleach), Some(target_id)) = (target, bleach, target_item_id) else {
        return Outcome::Cancelled;
    };
    let mut txn = ItemTxn::begin(server);
    let Some((_, holder)) = ucc_operands(player, bleach, bleach_item, target_id) else {
        return Outcome::Cancelled;
    };
    let (secure, unstamped) = {
        let container = lock(&holder);
        let Some(target_item) = container.get_item_by_id(target_id) else {
            return Outcome::Cancelled;
        };
        (
            target_item.has_flag(ITEM_FLAG_SECURE),
            target_item.ucc_id == 0,
        )
    };
    if secure {
        send_error_message_to(&mut txn.out(), player, error_message::ITEM_SECURE_CONDITION);
        return Outcome::Cancelled;
    }
    if unstamped {
        return Outcome::Cancelled;
    }
    let target_item = {
        let mut container = lock(&holder);
        let Some(target_item) = container.get_item_by_id_mut(target_id) else {
            return Outcome::Cancelled;
        };
        target_item.set_ucc(0);
        target_item.clone()
    };
    txn.out().send(
        player,
        SCItemUccDataChangedPacket {
            ucc_id: 0,
            player_id: player.character_id,
            target_item_id: target_item.id,
        },
    );
    txn.out().send(
        player,
        task_packet(
            task_type::GAIN_ITEM_WITH_UCC,
            vec![ItemTask::update_bits(&target_item)],
        ),
    );
    Outcome::Done
}

/// `FishingLoot.Execute`: the fishing loot pack of the target's zone group and water volume.
pub fn fishing_loot(
    server: &GameServer,
    player: &PlayerRef,
    target: &Target,
    values: [i32; 4],
    rng: &mut dyn LootRng,
) {
    let [value1, value2, value3, value4] = values;
    tracing::debug!(
        "Special effects: FishingLoot value1 {value1}, value2 {value2}, value3 {value3}, value4 {value4}"
    );
    let Some((zone_key, freshwater)) =
        super::super::fishing::fishing_freshwater_and_zone(server, target)
    else {
        return;
    };
    let Some(zone) = server.game_data.zones.zone_by_key(zone_key) else {
        tracing::error!("FishingLoot: unknown zone {zone_key}"); // NRE in C#
        return;
    };
    let packs = server
        .game_data
        .systems
        .economy
        .item_effects
        .fishing_loot_packs
        .get(&zone.group_id)
        .copied();
    let Some(packs) = packs else {
        tracing::warn!(
            "{} seems to be trying to fish out of bounds.",
            player.data().unit.name
        );
        return;
    };
    let loot_table_id = if freshwater { packs.land } else { packs.sea };
    let Some(pack) = server.game_data.systems.economy.loot.pack(loot_table_id) else {
        return;
    };
    if pack.loots.is_empty() {
        return;
    }
    let mut txn = ItemTxn::begin(server);
    if !loot::give_loot_pack(
        &mut txn,
        player,
        pack,
        actability_type::FISHING,
        task_type::SKILL_EFFECT_GAIN_ITEM,
        None,
        None,
        rng,
    ) {
        send_error_message_to(&mut txn.out(), player, error_message::BAG_FULL);
    }
}

/// `GainLootPackItemEffect` template fields.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GainLootPackItemEffect {
    pub loot_pack_id: u32,
    pub consume_source_item: bool,
    pub consume_item_id: u32,
    pub consume_count: i32,
    pub inherit_grade: bool,
}

/// `GainLootPackItemEffect.Apply`: returns [`Outcome::Cancelled`] when delivery fails so a
/// pre-debited source item (e.g. coinpurse / sealed box) is refunded instead of destroyed.
pub fn gain_loot_pack_item(
    server: &GameServer,
    player: &PlayerRef,
    effect: &GainLootPackItemEffect,
    source: Option<SkillItem>,
    source_item: Option<&Item>,
    source_debited: bool,
    rng: &mut dyn LootRng,
) -> Outcome {
    let Some(pack) = server
        .game_data
        .systems
        .economy
        .loot
        .pack(effect.loot_pack_id)
    else {
        return Outcome::Cancelled;
    };
    if pack.loots.is_empty() {
        return Outcome::Cancelled;
    }
    tracing::debug!("GainLootPackItemEffect {}", effect.loot_pack_id);
    // TODO (C#): Find the related ActAbility (items-crafting#9). The 1.2 client only parses
    // the `GainLootPackItemEffect` descriptor (`FUN_396e91c0`), so which ActAbility supplies
    // the inherited grade is not derivable from it: capture-pending **ITEM-LOOT-GRADE**. The
    // cast's source item grade stays the only input.
    let mut inherited_grade = None;
    let mut txn = ItemTxn::begin(server);
    let bag = Inv::of(player).bag();
    let source_item = if effect.consume_source_item {
        let Some(source) = source else {
            return Outcome::Cancelled;
        };
        // The skill may have debited the source item before this effect, so only its captured
        // data is available; consuming it again would hit the bag it was already taken out of.
        let Some(source_item) = source_item else {
            tracing::debug!(
                "Invalid loot result items {} in lootpack {}",
                source.item_id,
                effect.loot_pack_id
            );
            return Outcome::Cancelled;
        };
        if effect.inherit_grade {
            inherited_grade = Some(source_item.grade);
        }
        Some(source_item)
    } else {
        None
    };
    // Generate the result and check the whole batch fits before consuming any source/material.
    let generated = match loot::generate_pack_for_player(
        server,
        pack,
        player,
        actability_type::NONE,
        inherited_grade,
        rng,
    ) {
        Ok(list) => loot::retain_known_items(&server.game_data.items, pack.id, list),
        Err(e) => {
            tracing::error!("GiveLootPack {}: {e}", pack.id);
            send_error_message_to(&mut txn.out(), player, error_message::LOOT_ITEM_CREATE);
            return Outcome::Cancelled;
        }
    };
    if !loot::has_sufficient_bag_space(server, player, &generated) {
        send_error_message_to(&mut txn.out(), player, error_message::BAG_FULL);
        return Outcome::Cancelled;
    }
    if let Some(source_item) = source_item {
        if !source_debited
            && lock(&bag)
                .remove_item_task(
                    task_type::CONSUME_SKILL_SOURCE,
                    source_item.id,
                    true,
                    &mut txn.env,
                )
                .is_none()
        {
            return Outcome::Cancelled;
        }
    } else if effect.consume_item_id > 0 && effect.consume_count > 0 {
        // the tractor collects water
        let mut bag = lock(&bag);
        let (_, available) = bag.items_by_template_unlocked(effect.consume_item_id, -1);
        if available < effect.consume_count
            || bag.consume_item(
                task_type::CONSUME_SKILL_SOURCE,
                effect.consume_item_id,
                effect.consume_count,
                None,
                &mut txn.env,
            ) != effect.consume_count
        {
            return Outcome::Cancelled;
        }
    }
    // Give the results
    if !loot::give_loot_pack(
        &mut txn,
        player,
        pack,
        actability_type::NONE,
        task_type::SKILL_EFFECT_GAIN_ITEM,
        Some(generated),
        inherited_grade,
        rng,
    ) {
        send_error_message_to(&mut txn.out(), player, error_message::LOOT_ITEM_CREATE);
        return Outcome::Cancelled;
    }
    Outcome::Done
}

/// `ConversionEffect.Apply` (only traces in C#).
pub fn conversion_effect() {
    tracing::trace!("ConversionEffect");
}

#[cfg(test)]
mod loot_pack_tests {
    use super::*;
    use crate::data::items::ITEM_COINS;
    use crate::data::GameData;
    use crate::models::container::slot_type;
    use crate::net::packet::encode;
    use crate::opcodes::sc;
    use crate::packets::world::SCErrorMsgPacket;
    use crate::systems::economy::loot::{GeneratedLoot, ScriptedRng};
    use crate::systems::economy::loot_data::{Loot, LootPack};
    use crate::systems::economy::tests::{
        give, item_at, test_data, world_with, World, SINGLE, STACK,
    };

    fn pack_data(pack_id: u32, entries: &[(u32, i32)]) -> GameData {
        let mut d = test_data();
        let loots: Vec<Loot> = entries
            .iter()
            .enumerate()
            .map(|(i, &(item_id, count))| Loot {
                id: i as u32 + 1,
                item_id,
                drop_rate: 10_000_000,
                min_amount: count,
                max_amount: count,
                loot_pack_id: pack_id,
                always_drop: true,
                ..Default::default()
            })
            .collect();
        d.systems.economy.loot.packs.insert(
            pack_id,
            LootPack {
                id: pack_id,
                loots_by_group_no: vec![(0, loots.clone())],
                loots,
                ..Default::default()
            },
        );
        d
    }

    fn entry(item_id: u32, count: i32) -> GeneratedLoot {
        GeneratedLoot {
            item_id,
            count,
            grade: 0,
            group: 0,
        }
    }

    fn bag_full_frame() -> (u16, Vec<u8>) {
        (
            sc::SCErrorMsgPacket,
            encode(&SCErrorMsgPacket::new(error_message::BAG_FULL, 0, true))[4..].to_vec(),
        )
    }

    fn bag_items(w: &World) -> Vec<(u32, i32)> {
        Inv::of(&w.pa)
            .bag()
            .lock()
            .unwrap()
            .items
            .iter()
            .map(|i| (i.template_id, i.count))
            .collect()
    }

    #[tokio::test]
    async fn loot_pack_grant_requires_the_full_material_cost() {
        let mut d = test_data();
        let loots = vec![Loot {
            id: 1,
            item_id: SINGLE,
            drop_rate: 10_000_000,
            min_amount: 1,
            max_amount: 1,
            loot_pack_id: 78,
            always_drop: true,
            ..Default::default()
        }];
        d.systems.economy.loot.packs.insert(
            78,
            LootPack {
                id: 78,
                loots_by_group_no: vec![(0, loots.clone())],
                loots,
                ..Default::default()
            },
        );
        let w = world_with(d);
        let effect = GainLootPackItemEffect {
            loot_pack_id: 78,
            consume_item_id: STACK,
            consume_count: 2,
            ..Default::default()
        };
        give(&w, &w.pa, slot_type::INVENTORY, STACK, 1, 0);
        let apply = || {
            gain_loot_pack_item(
                &w.server,
                &w.pa,
                &effect,
                None,
                None,
                false,
                &mut ScriptedRng::new(&[], &[]),
            )
        };
        apply();
        assert_eq!(item_at(&w.pa, slot_type::INVENTORY, 0).unwrap().count, 1);
        assert!(item_at(&w.pa, slot_type::INVENTORY, 1).is_none());
        give(&w, &w.pa, slot_type::INVENTORY, STACK, 1, 1);
        apply();
        assert_eq!(
            item_at(&w.pa, slot_type::INVENTORY, 0).unwrap().template_id,
            SINGLE
        );
        assert!(item_at(&w.pa, slot_type::INVENTORY, 1).is_none());
    }

    #[tokio::test]
    async fn bag_space_check_accumulates_stacks_required_slots_and_ignores_coins() {
        let w = world_with(test_data());
        let bag = Inv::of(&w.pa).bag();
        bag.lock().unwrap().set_container_size(2);
        // No existing stacks: 40 units fit in 2 slots, 41 need 3.
        assert!(loot::has_sufficient_bag_space(
            &w.server,
            &w.pa,
            &[entry(STACK, 40)]
        ));
        assert!(!loot::has_sufficient_bag_space(
            &w.server,
            &w.pa,
            &[entry(STACK, 41)]
        ));
        // Existing stack 19/20 adds one unit of capacity and leaves one free slot.
        give(&w, &w.pa, slot_type::INVENTORY, STACK, 19, 0);
        assert_eq!(bag.lock().unwrap().free_slot_count(), 1);
        assert!(loot::has_sufficient_bag_space(
            &w.server,
            &w.pa,
            &[entry(STACK, 21)]
        ));
        assert!(!loot::has_sufficient_bag_space(
            &w.server,
            &w.pa,
            &[entry(STACK, 22)]
        ));
        // Cumulative rows for one template are summed; coins and count <= 0 need no slot.
        assert!(!loot::has_sufficient_bag_space(
            &w.server,
            &w.pa,
            &[entry(STACK, 11), entry(STACK, 11)]
        ));
        assert!(loot::has_sufficient_bag_space(
            &w.server,
            &w.pa,
            &[
                entry(STACK, 10),
                entry(STACK, 10),
                entry(ITEM_COINS, 999_999),
                entry(STACK, -5),
            ]
        ));
        // Fill the only free slot: coins still fit, but a second unit of STACK beyond its
        // existing capacity does not.
        give(&w, &w.pa, slot_type::INVENTORY, SINGLE, 1, 1);
        assert_eq!(bag.lock().unwrap().free_slot_count(), 0);
        assert!(loot::has_sufficient_bag_space(
            &w.server,
            &w.pa,
            &[entry(ITEM_COINS, 1_000_000)]
        ));
        assert!(!loot::has_sufficient_bag_space(
            &w.server,
            &w.pa,
            &[entry(STACK, 21)]
        ));
        // Unknown templates and non-positive MaxCount are refused.
        assert!(!loot::has_sufficient_bag_space(
            &w.server,
            &w.pa,
            &[entry(777_777, 1)]
        ));
    }

    #[tokio::test]
    async fn bag_space_check_skips_secure_timed_ucc_and_non_stackable_existing_items() {
        let w = world_with(test_data());
        let bag = Inv::of(&w.pa).bag();
        bag.lock().unwrap().set_container_size(1);
        let id = give(&w, &w.pa, slot_type::INVENTORY, STACK, 19, 0);
        assert_eq!(bag.lock().unwrap().free_slot_count(), 0);
        assert!(loot::has_sufficient_bag_space(
            &w.server,
            &w.pa,
            &[entry(STACK, 1)]
        ));
        for mutation in 0..5 {
            {
                let mut guard = bag.lock().unwrap();
                let item = guard.get_item_by_id_mut(id).unwrap();
                item.flags = 0;
                item.expiration_time = 0;
                item.unpack_time = 0;
                item.unsecure_time = 0;
                item.ucc_id = 0;
                match mutation {
                    0 => item.flags |= ITEM_FLAG_SECURE,
                    1 => item.expiration_time = 123,
                    2 => item.unpack_time = 123,
                    3 => item.unsecure_time = 123,
                    _ => item.ucc_id = 7,
                }
            }
            assert!(
                !loot::has_sufficient_bag_space(&w.server, &w.pa, &[entry(STACK, 1)]),
                "mutation {mutation} must not count as merge capacity"
            );
        }
        {
            let mut guard = bag.lock().unwrap();
            let item = guard.get_item_by_id_mut(id).unwrap();
            item.flags = 0;
            item.expiration_time = 0;
            item.unpack_time = 0;
            item.unsecure_time = 0;
            item.ucc_id = 0;
            guard.items.clear();
            guard.update_free_slot_count();
        }
        give(&w, &w.pa, slot_type::INVENTORY, SINGLE, 1, 0);
        assert!(
            !loot::has_sufficient_bag_space(&w.server, &w.pa, &[entry(SINGLE, 1)]),
            "MaxCount <= 1 existing items never provide merge capacity"
        );
    }

    #[tokio::test]
    async fn gain_loot_pack_item_bag_full_rejects_before_consuming_source() {
        let mut w = world_with(pack_data(78, &[(SINGLE, 1)]));
        let bag = Inv::of(&w.pa).bag();
        bag.lock().unwrap().set_container_size(1);
        give(&w, &w.pa, slot_type::INVENTORY, STACK, 1, 0);
        w.a.drain_untagged();
        let effect = GainLootPackItemEffect {
            loot_pack_id: 78,
            consume_item_id: STACK,
            consume_count: 1,
            ..Default::default()
        };
        let out = gain_loot_pack_item(
            &w.server,
            &w.pa,
            &effect,
            None,
            None,
            false,
            &mut ScriptedRng::new(&[], &[]),
        );
        assert_eq!(out, Outcome::Cancelled);
        assert_eq!(bag_items(&w), vec![(STACK, 1)]);
        assert_eq!(w.a.drain_untagged(), vec![bag_full_frame()]);
    }

    #[tokio::test]
    async fn gain_loot_pack_item_source_branch_keeps_held_source_when_bag_is_full() {
        let mut w = world_with(pack_data(78, &[(SINGLE, 1)]));
        let bag = Inv::of(&w.pa).bag();
        bag.lock().unwrap().set_container_size(1);
        let source_id = give(&w, &w.pa, slot_type::INVENTORY, STACK, 1, 0);
        let source = item_at(&w.pa, slot_type::INVENTORY, 0).unwrap();
        w.a.drain_untagged();
        let effect = GainLootPackItemEffect {
            loot_pack_id: 78,
            consume_source_item: true,
            inherit_grade: true,
            ..Default::default()
        };
        let out = gain_loot_pack_item(
            &w.server,
            &w.pa,
            &effect,
            Some(SkillItem {
                item_id: source_id,
                item_template_id: STACK,
            }),
            Some(&source),
            false,
            &mut ScriptedRng::new(&[], &[]),
        );
        assert_eq!(out, Outcome::Cancelled);
        assert_eq!(
            item_at(&w.pa, slot_type::INVENTORY, 0).unwrap().id,
            source_id
        );
        assert_eq!(bag_items(&w), vec![(STACK, 1)]);
        assert_eq!(w.a.drain_untagged(), vec![bag_full_frame()]);
    }

    #[tokio::test]
    async fn gain_loot_pack_item_merges_into_existing_stack_in_full_bag() {
        let mut w = world_with(pack_data(78, &[(STACK, 1)]));
        let bag = Inv::of(&w.pa).bag();
        bag.lock().unwrap().set_container_size(1);
        give(&w, &w.pa, slot_type::INVENTORY, STACK, 19, 0);
        w.a.drain_untagged();
        let effect = GainLootPackItemEffect {
            loot_pack_id: 78,
            consume_item_id: STACK,
            consume_count: 1,
            ..Default::default()
        };
        let out = gain_loot_pack_item(
            &w.server,
            &w.pa,
            &effect,
            None,
            None,
            false,
            &mut ScriptedRng::new(&[], &[]),
        );
        assert_eq!(out, Outcome::Done);
        assert_eq!(bag_items(&w), vec![(STACK, 19)]);
        let frames = w.a.drain_untagged();
        assert!(
            !frames.contains(&bag_full_frame()),
            "the mergeable reward must not report BagFull: {frames:?}"
        );
    }

    #[tokio::test]
    async fn give_loot_pack_full_bag_does_not_grant_partial_items_or_coins() {
        let w = world_with(test_data());
        let bag = Inv::of(&w.pa).bag();
        bag.lock().unwrap().set_container_size(1);
        give(&w, &w.pa, slot_type::INVENTORY, STACK, 19, 0);
        let money_before = w.pa.data().money;
        let mut txn = ItemTxn::begin(&w.server);
        let given = loot::give_loot_pack(
            &mut txn,
            &w.pa,
            &LootPack {
                id: 78,
                ..Default::default()
            },
            0,
            task_type::LOOT,
            Some(vec![entry(STACK, 2), entry(ITEM_COINS, 100)]),
            None,
            &mut ScriptedRng::new(&[], &[]),
        );
        txn.commit();
        assert!(!given);
        assert_eq!(bag_items(&w), vec![(STACK, 19)]);
        assert_eq!(w.pa.data().money, money_before);
    }
}
