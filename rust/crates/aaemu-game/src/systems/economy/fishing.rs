//! Fish-stand inventory operations. The 1.2 allowed-item rows and `items.refund` are
//! authoritative here; a retail weight-dependent sale formula has not been established.

use std::sync::{Arc, Weak};
use std::time::Duration;

use crate::data::items::TemplateKind;
use crate::models::container::{equip_slot, slot_type};
use crate::models::item::{Item, ItemClass};
use crate::models::item_task::{task_type, ItemFx, ItemTask};
use crate::models::npc::Npc;
use crate::packets::world_objects::SCTargetChangedPacket;
use crate::server::GameServer;
use crate::systems::ai::physics;
use crate::systems::npcs::doodad::templates::FuncTemplate;
use crate::systems::skills::{
    self,
    controllers::Vec3,
    data::SkillTemplate,
    geometry::{instance_and_zone, world_pos, Target},
    state::{SkillRef, SkillRun, SkillTaskKind},
    types::SkillTargetType,
};
use crate::world::{Entity, NpcRef, PlayerRef, WorldObject};

use super::inventory::{lock_pair, Inv, ItemTxn};
use super::loot::{loot_convert_fish_from_pack, SharedRandom};

pub(crate) const SPORT_FISHING_LINE: u32 = 5728;
const SPORT_FISHING_SKILL_TAG: u32 = 1024;

#[derive(Debug, Clone)]
pub(crate) struct HookedFish {
    fish: Weak<Entity<Npc>>,
    fish_obj_id: u32,
    cast_id: u64,
    cast: Weak<SkillRun>,
}

impl PartialEq for HookedFish {
    fn eq(&self, other: &Self) -> bool {
        self.cast_id == other.cast_id && self.fish.ptr_eq(&other.fish)
    }
}

/// Resolves `(zone_key, freshwater)` for a fishing cast target using the world's zone grid and
/// water bodies. When heightmaps are loaded for the world, casting onto dry land returns `None`.
/// In minimal unit-test worlds without heightmaps, freshwater water bodies are still detected
/// and otherwise fall back to the `z > 101.0` heuristic.
pub(crate) fn fishing_freshwater_and_zone(
    server: &GameServer,
    target: &Target,
) -> Option<(u32, bool)> {
    let (instance_id, fallback_zone) = instance_and_zone(target);
    let pos = world_pos(server, target);
    let Some(world) = server.world.world(instance_id) else {
        return Some((fallback_zone, pos.z > 101.0));
    };
    let grid_zone = world.template.zone_id_at(pos.x, pos.y);
    let zone_key = if grid_zone != 0 && server.game_data.zones.zone_by_key(grid_zone).is_some() {
        grid_zone
    } else {
        fallback_zone
    };
    let point = Vec3::new(pos.x, pos.y, pos.z);
    let water = physics::world_water(server, &world);
    if let Some(terrain) = server.systems.npcs.heightmaps.get().and_then(|maps| {
        maps.template(world.template.id)?
            .get_height(maps.files(), pos.x, pos.y)
            .ok()
    }) {
        let freshwater = water.fishing_water_at(point, terrain)?;
        return Some((zone_key, freshwater));
    }
    if let Some((surface, true)) = water.highest_fishing_surface(point, true) {
        if (point.z - surface).abs() <= 1.0 {
            return Some((zone_key, true));
        }
    }
    Some((zone_key, pos.z > 101.0))
}

fn hook_candidate_live(player: &PlayerRef, cast: &SkillRun) -> bool {
    let run = cast.state();
    let cast_valid = !run.cancelled
        && !run
            .active_plot
            .as_ref()
            .is_some_and(|plot| plot.cancellation_requested());
    drop(run);
    cast_valid && player.is_visible() && !player.data().unit.is_dead()
}

/// Caller must hold `server.systems.npcs.spawns.spawn_lock()`.
pub(crate) fn reserve_fishing_hook(player: &PlayerRef, cast: &SkillRun) -> Option<u64> {
    let id = cast.fishing_cast_id();
    if !hook_candidate_live(player, cast) || has_live_hook(player) {
        return None;
    }
    let mut character = player.data();
    let mut run = cast.state();
    if run.fishing_hook_started || character.skill_char.pending_fishing_hook.is_some() {
        return None;
    }
    run.fishing_hook_started = true;
    character.skill_char.pending_fishing_hook = Some(id);
    Some(id)
}

pub(crate) fn release_fishing_reservation(player: &PlayerRef, cast_id: u64) {
    let mut character = player.data();
    if character.skill_char.pending_fishing_hook == Some(cast_id) {
        character.skill_char.pending_fishing_hook = None;
    }
}

pub(crate) fn register_reserved_hook(
    server: &GameServer,
    player: &PlayerRef,
    fish: &NpcRef,
    cast: &SkillRef,
    cast_id: u64,
) -> bool {
    if !hook_candidate_live(player, cast) || !fish_is_live_for(player, fish) {
        return false;
    }
    let hook = HookedFish {
        fish: Arc::downgrade(fish),
        fish_obj_id: fish.obj_id,
        cast_id,
        cast: Arc::downgrade(cast),
    };
    {
        let mut character = player.data();
        let state = &mut character.skill_char;
        if state.pending_fishing_hook != Some(cast_id) || state.hooked_fish.is_some() {
            return false;
        }
        state.hooked_fish = Some(hook.clone());
    }
    if let (Some(server), Ok(runtime)) = (server.self_arc(), tokio::runtime::Handle::try_current())
    {
        let duration = fish_escape_duration(&server, fish);
        let server = Arc::downgrade(&server);
        let player = Arc::downgrade(player);
        runtime.spawn(async move {
            tokio::time::sleep(duration).await;
            if let (Some(server), Some(player)) = (server.upgrade(), player.upgrade()) {
                expire_hook(&server, &player, &hook);
            }
        });
    }
    true
}

fn fish_escape_duration(server: &GameServer, fish: &NpcRef) -> Duration {
    let fish = fish.data();
    let skills = &server.game_data.systems.skills;
    let duration = server
        .game_data
        .systems
        .npcs
        .npc
        .template(fish.unit.template_id)
        .and_then(|template| {
            template.buffs.iter().find_map(|&id| {
                skills.buff(id).filter(|buff| {
                    buff.immune_except_creator
                        && buff.immune_except_skill_tag_id == SPORT_FISHING_SKILL_TAG
                })
            })
        })
        .map_or(0, |buff| buff.get_duration(1));
    Duration::from_millis(if duration > 0 {
        duration as u64
    } else {
        60_000
    })
}

pub(crate) fn is_fishing_cast(template: &SkillTemplate) -> bool {
    template.target_fishing
        || (template.actability_group_id
            == i32::from(super::item_effects::actability_type::FISHING)
            && template.target_type == SkillTargetType::Pos as i32)
}

pub(crate) fn is_fishing_action(template: &SkillTemplate) -> bool {
    template.target_my_npc || is_fishing_cast(template)
}

/// End fishing when a character dies or leaves the world.
pub(crate) fn stop_fishing(server: &GameServer, player: &PlayerRef) {
    let (hook, plot, task, has_line) = {
        let mut character = player.data();
        character.skill_char.pending_fishing_hook = None;
        let state = &character.unit.skill_state;
        let plot = state
            .active_plot
            .as_ref()
            .filter(|plot| is_fishing_action(&plot.0.skill.template))
            .cloned();
        let task = state
            .skill_task
            .as_ref()
            .filter(|task| is_fishing_action(&task.skill.template))
            .cloned();
        let has_line = character.unit.buffs.check_buff(SPORT_FISHING_LINE);
        (
            character.skill_char.hooked_fish.clone(),
            plot,
            task,
            has_line,
        )
    };
    let owner = WorldObject::from(player);
    if let Some(plot) = plot {
        plot.0.skill.state().cancelled = true;
        plot.0.request_cancellation();
    }
    if let Some(task) = task {
        task.cancel.cancel();
        task.skill.state().cancelled = true;
        let channel = match task.kind {
            SkillTaskKind::Cast => 0,
            SkillTaskKind::EndChanneling { channel_doodad } => channel_doodad,
        };
        skills::skill::stop(server, &task.skill, &owner, channel);
    }
    if let Some(hook) = hook {
        expire_hook(server, player, &hook);
    }
    if has_line && player.data().unit.buffs.check_buff(SPORT_FISHING_LINE) {
        skills::buffs::remove_buff(server, &owner, SPORT_FISHING_LINE);
    }
}

pub(crate) fn has_hooked_fish(server: &GameServer, player: &PlayerRef, cast_id: u64) -> bool {
    if cast_id == 0 {
        return false;
    }
    let hook = player.data().skill_char.hooked_fish.clone();
    let Some(hook) = hook.filter(|hook| hook.cast_id == cast_id) else {
        return false;
    };
    if hook
        .fish
        .upgrade()
        .is_some_and(|fish| fish_is_live_for(player, &fish))
    {
        return true;
    }
    expire_hook(server, player, &hook);
    false
}

pub(crate) fn has_live_hook(player: &PlayerRef) -> bool {
    let hook = player.data().skill_char.hooked_fish.clone();
    hook.and_then(|hook| hook.fish.upgrade())
        .is_some_and(|fish| fish_is_live_for(player, &fish))
}

fn fish_is_live_for(player: &PlayerRef, fish: &NpcRef) -> bool {
    let (hp, location) = {
        let player = player.data();
        (player.unit.hp, player.unit.transform)
    };
    let npc = fish.data();
    player.is_visible()
        && hp > 0
        && fish.is_visible()
        && npc.unit.hp > 0
        && npc.unit.owner_id == player.character_id
        && npc.unit.transform.world_id == location.world_id
        && npc.unit.transform.instance_id == location.instance_id
}

pub(crate) fn owns_hooked_fish(server: &GameServer, player: &PlayerRef, fish: &NpcRef) -> bool {
    if player.character_id == 0 {
        return false;
    }
    let hook = player.data().skill_char.hooked_fish.clone();
    hook.and_then(|hook| hook.fish.upgrade())
        .is_some_and(|hooked| Arc::ptr_eq(&hooked, fish))
        && fish_is_live_for(player, fish)
        && server
            .world
            .world_of(&WorldObject::from(player))
            .and_then(|world| world.npc(fish.obj_id))
            .is_some_and(|current| Arc::ptr_eq(&current, fish))
}

pub(crate) fn release_stale_hook(server: &GameServer, player: &PlayerRef) {
    let hook = player.data().skill_char.hooked_fish.clone();
    if let Some(hook) = hook.filter(|hook| {
        !hook
            .fish
            .upgrade()
            .is_some_and(|fish| fish_is_live_for(player, &fish))
    }) {
        expire_hook(server, player, &hook);
    }
}

pub(crate) fn is_fishing_escape_skill(skill_id: u32) -> bool {
    matches!(skill_id, 21616 | 23558)
}

/// Release the original fish's hook after its timeout, escape, or death.
pub(crate) fn release_npc_hook(server: &GameServer, fish: &NpcRef) {
    let owner_id = fish.data().unit.owner_id;
    let Some(player) = server.world.character_by_id(owner_id) else {
        return;
    };
    let hook = player.data().skill_char.hooked_fish.clone();
    if let Some(hook) = hook.filter(|hook| hook.fish.ptr_eq(&Arc::downgrade(fish))) {
        expire_hook(server, &player, &hook);
    }
}

fn expire_hook(server: &GameServer, player: &PlayerRef, hook: &HookedFish) {
    let fish = hook.fish.upgrade();
    let can_clear_target = server.world.object(hook.fish_obj_id).is_none_or(|live| {
        live.as_npc()
            .zip(fish.as_ref())
            .is_some_and(|(live, fish)| Arc::ptr_eq(live, fish))
    });
    let (target, line) = {
        let mut character = player.data();
        if character.skill_char.hooked_fish.as_ref() != Some(hook) {
            return;
        }
        character.skill_char.hooked_fish = None;
        let clear_target = can_clear_target && character.unit.current_target == hook.fish_obj_id;
        if clear_target {
            character.unit.current_target = 0;
        }
        let line = character
            .unit
            .buffs
            .effects
            .iter()
            .find(|buff| {
                buff.template.id == SPORT_FISHING_LINE
                    && (buff.fishing_cast_id == hook.cast_id || buff.fishing_cast_id == 0)
            })
            .map(|buff| buff.index);
        (clear_target, line)
    };
    if let Some(cast) = hook.cast.upgrade() {
        let plot = cast.state().active_plot.clone();
        if let Some(plot) = plot {
            plot.request_cancellation();
        }
    }
    let owner = WorldObject::from(player);
    if let Some(index) = line {
        skills::buffs::exit(server, &owner, index, false);
    }
    if target {
        skills::broadcast(
            server,
            &owner,
            &SCTargetChangedPacket {
                obj_id: player.obj_id,
                target_obj_id: 0,
            },
            true,
        );
    }
    let Some(fish) = fish else { return };
    let (owner_id, instance, dead) = {
        let npc = fish.data();
        (
            npc.unit.owner_id,
            npc.unit.transform.instance_id,
            npc.unit.is_dead(),
        )
    };
    if owner_id != player.character_id || dead || !fish.is_visible() {
        return;
    }
    if !server
        .world
        .world(instance)
        .and_then(|world| world.npc(fish.obj_id))
        .is_some_and(|live| Arc::ptr_eq(&live, &fish))
    {
        return;
    }
    let fish_obj = WorldObject::from(&fish);
    skills::skill::interrupt_skills(server, &fish_obj);
    skills::combat::clear_aggro_of_unit(server, &fish_obj, &owner);
    skills::combat::clear_all_aggro(server, &fish_obj);
    if player.data().skill_char.is_in_aggro_list_of.is_empty() {
        skills::combat::set_in_battle(server, &owner, false);
    }
    if let Some(spawner) = server.systems.npcs.spawns.npc_spawner_of(fish.obj_id) {
        spawner.despawn(server, &fish);
    } else {
        crate::systems::npcs::spawn_manager::delete_object(server, &fish_obj, Some(instance));
    }
}

/// Conservative fishing safety adaptation: an active FISH status that requests
/// creator immunity permits character damage only from its owner, using a skill
/// in its configured exception tag. The 1.2 FISH description allows fishing only.
/// The creator is the NPC's character owner, not its self-cast buff caster.
/// This does not infer general creator/skill-tag exception rules for other buffs.
///
/// A fish whose template starts it with such a status (see [`owned_sport_fish_owner`]) also
/// refuses every other character's damage after that status was dispelled: the landing plot
/// dispels it before its scripted killing damage, which must credit the owner.
pub(crate) fn blocks_character_fish_damage(
    server: &GameServer,
    target: &WorldObject,
    caster: &WorldObject,
    source_skill_id: Option<u32>,
) -> bool {
    let Some(npc) = target.as_npc() else {
        return false;
    };
    let (owner_id, buff_ids) = {
        let npc = npc.data();
        (
            npc.unit.owner_id,
            npc.unit
                .buffs
                .effects
                .iter()
                .map(|b| b.template.id)
                .collect::<Vec<_>>(),
        )
    };
    if owner_id == 0 {
        return false;
    }
    // The durable gate follows the character the hit is credited to, so a foreign mate, slave
    // or gimmick cannot land the kill either (the same identity the aggro guard uses).
    if crate::systems::skills::combat::tagging_credit(server, caster)
        .is_some_and(|credit| credit.character_id != owner_id)
        && owned_sport_fish_owner(server, npc).is_some()
    {
        return true;
    }
    let Some(player) = caster.as_player() else {
        return false;
    };
    let skills = &server.game_data.systems.skills;
    let fish_buffs = skills
        .buffs_by_tag(crate::systems::ai::npc::tags::FISH)
        .unwrap_or(&[]);
    buff_ids.into_iter().any(|id| {
        fish_buffs.contains(&id)
            && skills.buff(id).is_some_and(|b| {
                b.immune_except_creator
                    && (owner_id != player.character_id
                        || (b.immune_except_skill_tag_id != 0
                            && !source_skill_id.is_some_and(|skill_id| {
                                skills
                                    .skill_tags(skill_id)
                                    .contains(&b.immune_except_skill_tag_id)
                            })))
            })
    })
}

/// The owning character of an owned sport fish: an NPC with a nonzero character owner whose
/// template initial buff is FISH-tagged and requests creator immunity. Independent of whether
/// that status is still live. Takes and releases the NPC lock on its own.
pub(crate) fn owned_sport_fish_owner(
    server: &GameServer,
    npc: &crate::world::NpcRef,
) -> Option<u32> {
    let (owner_id, template_id) = {
        let npc = npc.data();
        (npc.unit.owner_id, npc.unit.template_id)
    };
    if owner_id == 0 {
        return None;
    }
    let skills = &server.game_data.systems.skills;
    let fish_buffs = skills.buffs_by_tag(crate::systems::ai::npc::tags::FISH)?;
    let template = server.game_data.systems.npcs.npc.template(template_id)?;
    template
        .buffs
        .iter()
        .any(|id| {
            fish_buffs.contains(id) && skills.buff(*id).is_some_and(|b| b.immune_except_creator)
        })
        .then_some(owner_id)
}

fn is_equipped_fish(
    server: &GameServer,
    item: &Item,
    owner_id: u32,
    item_id: u64,
    template_id: u32,
) -> bool {
    item.id == item_id
        && item.template_id == template_id
        && item.owner_id == u64::from(owner_id)
        && item.slot_type == slot_type::EQUIPMENT
        && item.slot == equip_slot::BACKPACK
        && item.count == 1
        && item.class == ItemClass::Backpack
        && server
            .game_data
            .items
            .template(template_id)
            .is_some_and(|t| matches!(t.kind, TemplateKind::Backpack { .. }))
}

pub(crate) fn sell_equipped_fish(
    server: &GameServer,
    player: &PlayerRef,
    item_id: u64,
    template_id: u32,
    buy_func_id: u32,
) -> bool {
    let allowed = server
        .game_data
        .systems
        .npcs
        .doodad
        .phase_func_templates
        .get("DoodadFuncBuyFishItem")
        .is_some_and(|rows| {
            rows.values().any(|row| {
                matches!(row, FuncTemplate::BuyFishItem(f)
                    if f.doodad_func_buy_fish_id == buy_func_id && f.item_id == template_id)
            })
        });
    if !allowed {
        return false;
    }
    let Some(refund) = server
        .game_data
        .items
        .template(template_id)
        .map(|t| t.refund)
        .filter(|refund| *refund >= 0)
    else {
        return false;
    };
    let mut txn = ItemTxn::begin(server);
    let inv = Inv::of(player);
    let equipment_ref = inv.equipment();
    // Character before container: container locks are leaves.
    let mut character = player.data();
    let Some(balance) = character.money.checked_add(i64::from(refund)) else {
        return false;
    };
    let mut equipment = equipment_ref
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(item) = equipment.get_item_by_slot(equip_slot::BACKPACK) else {
        return false;
    };
    if !is_equipped_fish(server, item, inv.character_id, item_id, template_id)
        || !txn.env.rules.can_destroy(item)
    {
        return false;
    }
    if equipment
        .remove_item_task(
            task_type::SKILL_EFFECT_CONSUMPTION,
            item_id,
            true,
            &mut txn.env,
        )
        .is_none()
    {
        return false;
    }
    character.money = balance;
    txn.env.fx.tasks(
        inv.character_id,
        task_type::DEPOSIT_MONEY,
        vec![ItemTask::MoneyChange(refund)],
    );
    // The sale credits the carried purse: queue the `MY_GOLD` report behind the item effects,
    // after this operation's character and container locks are released.
    if refund > 0 {
        txn.env.fx.push(ItemFx::Money {
            owner: inv.character_id,
            money: balance,
        });
    }
    true
}

/// Converts the equipped fish into its trophy and, once every container lock is released,
/// offers the catch to the ranking boards (`systems::social::ranking_manager`).
pub(crate) fn convert_equipped_fish(
    server: &GameServer,
    player: &PlayerRef,
    item_id: u64,
    template_id: u32,
    convert_func_id: u32,
    task: u8,
) -> bool {
    let Some((length, weight)) =
        convert_equipped_fish_inner(server, player, item_id, template_id, convert_func_id, task)
    else {
        return false;
    };
    record_catch(server, player, length, weight);
    true
}

/// Offers one landed trophy fish (`BigFish` length / weight) to the fishing ranking boards. The
/// boards are bound to a zone group, so the catch counts where the player stands.
pub(crate) fn record_catch(server: &GameServer, player: &PlayerRef, length: f32, weight: f32) {
    let zone_key = player.data().unit.transform.zone_id;
    let zone_group = super::craft::zone_group_id(server, zone_key);
    server.systems.social.ranking.record(
        server,
        player,
        crate::systems::social::ranking_runtime::RankEvent::Catch { length, weight },
        zone_group,
        chrono::Utc::now(),
    );
}

fn convert_equipped_fish_inner(
    server: &GameServer,
    player: &PlayerRef,
    item_id: u64,
    template_id: u32,
    convert_func_id: u32,
    task: u8,
) -> Option<(f32, f32)> {
    let convert = server
        .game_data
        .items
        .loot_packs_by_fish(template_id)
        .iter()
        .find(|row| row.doodad_func_convert_fish_id == convert_func_id)?;
    let econ = &server.game_data.systems.economy;
    let details = econ.items.fish_details.get(&template_id)?;
    if details.min_length < 0
        || details.max_length <= 0
        || details.max_length < details.min_length
        || details.min_weight < 0
        || details.max_weight < details.min_weight
    {
        return None;
    }
    let mut txn = ItemTxn::begin(server);
    let inv = Inv::of(player);
    let equipment_ref = inv.equipment();
    let bag_ref = inv.bag();
    let (mut equipment, bag) = lock_pair(&equipment_ref, &bag_ref);
    let mut bag = bag?;
    let source = equipment.get_item_by_slot(equip_slot::BACKPACK)?;
    if !is_equipped_fish(server, source, inv.character_id, item_id, template_id)
        || !txn.env.rules.can_destroy(source)
    {
        return None;
    }
    let mut rng = SharedRandom;
    let trophies =
        loot_convert_fish_from_pack(server, template_id, convert.loot_pack_id, &mut rng)?;
    // This lottery allocates only its single selected row (it breaks after selection).
    let trophy = trophies.into_iter().next()?;
    let Some(fish) = econ.items.create_big_fish(
        &server.game_data.items,
        &trophy,
        server.config.id,
        &mut rng,
        txn.env.now,
    ) else {
        txn.env.fx.push(ItemFx::ReleaseId(trophy.id));
        return None;
    };
    let caught = (fish.details.fish_length, fish.details.fish_weight);
    let data = txn.data();
    if bag.place(&fish, -1, data).is_none() {
        txn.env.fx.push(ItemFx::ReleaseId(fish.id));
        return None;
    }
    let before_equipment = equipment.clone();
    let fx_before = txn.env.fx.len();
    if equipment
        .remove_item_task(task, item_id, true, &mut txn.env)
        .is_none()
    {
        txn.env.fx.push(ItemFx::ReleaseId(fish.id));
        return None;
    }
    // Both containers stay locked throughout placement and consumption. Restore the
    // source and discard its queued effects if delivery nonetheless refuses the item.
    if let Err(fish) = bag.add_item(task, fish, -1, data, &mut txn.env.fx) {
        *equipment = before_equipment;
        txn.env.fx.0.truncate(fx_before);
        txn.env.fx.push(ItemFx::ReleaseId(fish.id));
        return None;
    }
    Some(caught)
}

#[cfg(test)]
mod tests;
