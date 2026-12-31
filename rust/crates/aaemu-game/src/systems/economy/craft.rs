//! Port of `Models/Game/Char/CharacterCraft` (`Craft` / `EndCraft` / `CancelCraft`,
//! `FreeRegrade`), `Models/Tasks/Skills/CraftTask`, `CSExecuteCraft`, `CSSetCraftingPayPacket`
//! and `SCCraftFailedPacket`.
//!
//! A craft is a skill cast on the crafting doodad: [`craft`] validates the craft and asks the
//! skills subsystem to cast the craft skill ([`CraftHooks::start_craft_cast`]); when the cast's
//! `CraftEffect` applies, the skills subsystem calls [`end_craft`], which hands out the products,
//! consumes the materials and schedules the next craft of the batch. `Skill.EndSkill` charges
//! the skill's labor cost when the cast completes.
//!
//! `CharacterCraft`'s per-character state lives in [`CraftManager`] (keyed by character id).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use aaemu_commons::{Marshal, PacketStream};

use crate::data::items::{ItemData, ITEM_COINS};
use crate::error::Result;
use crate::models::container::{slot_type, ItemContainer};
use crate::models::item_task::task_type;
use crate::net::connection::GameConnection;
use crate::net::packet::LEVEL_ENCRYPTED;
use crate::net::registry::PacketRegistry;
use crate::opcodes::{cs, sc};
use crate::packets::packet_def;
use crate::packets::world::SCErrorMsgPacket;
use crate::server::GameServer;
use crate::systems::skills::types::skill_result;
use crate::systems::social::achievement::char_record_kind;
use crate::systems::social::achievement_hooks::{AchievementInput, RecordMatch};
use crate::systems::HookSlot;
use crate::world::{DoodadRef, PlayerRef, WorldObject};

use super::craft_data::{Craft, CraftMaterial, CraftProduct};
#[cfg(test)]
#[path = "craft_publication_tests.rs"]
mod publication_tests;
use super::error_message;
use super::inventory::{self, Inv, ItemTxn, Out};
use super::item_handlers::{active, sync_client_packet};

#[cfg(test)]
#[path = "bench_tests.rs"]
mod bench_tests;

/// `DoodadFuncPermission`.
pub mod doodad_func_permission {
    pub const ANY: u8 = 0;
    pub const PERMISSION1: u8 = 1;
    pub const PERMISSION2: u8 = 2;
    pub const OWNER_ONLY: u8 = 3;
    pub const PERMISSION4: u8 = 4;
    pub const OWNER_RAID_MEMBERS: u8 = 5;
    pub const SAME_ACCOUNT: u8 = 6;
    pub const ZONE_RESIDENTS: u8 = 8;
}

/// What crafting needs from other subsystems. Station authorization defaults to the loaded
/// NPC/craft data; the skill, housing bonus and quest hooks are installed at startup.
pub trait CraftHooks: Send + Sync {
    /// skills: `new Skill(SkillManager.GetSkillTemplate(skillId)) { CastTimeMultiplier }
    /// .Use(owner, SkillCasterUnit(owner.ObjId), SkillCastDoodadTarget(doodadObjId), null,
    /// false)`. When the cast's `CraftEffect` applies, the skills subsystem calls
    /// [`end_craft`]. Returns the `Skill.Use` result (`skill_result::SUCCESS` when the cast
    /// started); the C# ignored it, which left the client waiting for a craft that never came.
    /// Default: nothing is cast (the craft never completes), reported as a failure.
    fn start_craft_cast(
        &self,
        _server: &GameServer,
        _player: &PlayerRef,
        _skill_id: u32,
        _doodad_obj_id: u32,
        _cast_time_multiplier: f32,
    ) -> u8 {
        tracing::warn!("CraftHooks::start_craft_cast is not installed (skills subsystem)");
        skill_result::FAILURE
    }

    /// skills: `if (Owner.SkillTask != null) Owner.SkillTask.Skill.Cancelled = true;
    /// Owner.InterruptSkills();`.
    fn cancel_craft_skill(&self, _server: &GameServer, _player: &PlayerRef) {}

    /// npcs: permission of the current crafting function whose authored list contains the
    /// recipe. Missing membership denies access, including at the canonical req_doodad_id.
    fn doodad_craft_permission(
        &self,
        server: &GameServer,
        doodad: &DoodadRef,
        craft_id: u32,
    ) -> Option<u8> {
        crate::systems::npcs::bridges::doodad_craft_permission(server, doodad, craft_id)
    }

    /// housing: `HousingManager.GetByAccountId(accountId)` -> the `Transform.ZoneId` of every
    /// house of the account.
    fn account_house_zone_ids(&self, _server: &GameServer, _account_id: u32) -> Vec<u32> {
        Vec::new()
    }

    /// housing: `HousingManager.GetHouseAtLocation(x, y)` +
    /// `GetActAbilityBonusFromHouse(actabilityGroupId, house)` (0 without a house).
    fn house_actability_bonus(
        &self,
        _server: &GameServer,
        _x: f32,
        _y: f32,
        _actability_group_id: i32,
    ) -> u32 {
        0
    }

    /// Housing bonus scoped to the crafting player's world instance.
    fn house_actability_bonus_in_world(
        &self,
        server: &GameServer,
        _instance_id: u32,
        x: f32,
        y: f32,
        actability_group_id: i32,
    ) -> u32 {
        self.house_actability_bonus(server, x, y, actability_group_id)
    }

    /// quests: `QuestManager.DoOnCraftEvents(owner, craftId)`.
    fn on_craft(&self, _server: &GameServer, _player: &PlayerRef, _craft_id: u32) {}
}

/// `CharacterCraft`'s private state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CraftState {
    pub count: i32,
    /// `CurrentCraft?.Id`.
    pub current_craft: Option<u32>,
    /// Crafter doodad obj id.
    pub doodad_id: u32,
    pub consume_labor_power: i32,
    pub is_crafting: bool,
    pub(super) generation: u64,
}

/// `CharacterCraft` of every character (`server.systems.economy.craft`).
#[derive(Debug, Default)]
pub struct CraftManager {
    states: Mutex<HashMap<u32, CraftState>>,
    next_generation: AtomicU64,
    /// Installed by the skills / npcs / housing / quests owners (see [`CraftHooks`]).
    pub hooks: HookSlot<dyn CraftHooks>,
}

struct NoHooks;
impl CraftHooks for NoHooks {}

impl CraftManager {
    /// A copy of `character_id`'s craft state.
    pub fn state(&self, character_id: u32) -> CraftState {
        self.states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&character_id)
            .copied()
            .unwrap_or_default()
    }

    /// `CharacterCraft.IsCrafting`.
    pub fn is_crafting(&self, character_id: u32) -> bool {
        self.state(character_id).is_crafting
    }

    fn update<R>(&self, character_id: u32, f: impl FnOnce(&mut CraftState) -> R) -> R {
        let mut s = self.states.lock().unwrap_or_else(|e| e.into_inner());
        f(s.entry(character_id).or_default())
    }

    /// Forgets a character's state (the C# object dies with its `Character`).
    pub fn forget(&self, character_id: u32) {
        self.states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&character_id);
    }

    fn hooks(&self) -> Arc<dyn CraftHooks> {
        self.hooks.get().unwrap_or_else(|| Arc::new(NoHooks))
    }
}

/// `SendErrorMessage(errorMsgType1, errorMsgType2, type, isNotify)`.
fn error2(out: &mut Out<'_>, player: &PlayerRef, e1: i16, e2: i16, kind: u32, notify: bool) {
    out.send(
        player,
        SCErrorMsgPacket {
            error1: e1,
            error2: e2,
            kind,
            is_notify: notify,
        },
    );
}

/// `Character.SendDebugMessage(message)`: a system chat line when `DebugInfo` is on and the
/// character's access level reaches `DebugInfoLevel` (the account access level, read from the
/// DB by `GetEffectiveAccessLevel`, is not consulted here).
pub fn send_debug_message(server: &GameServer, out: &mut Out<'_>, player: &PlayerRef, msg: &str) {
    if !server.config.debug_info {
        return;
    }
    let level = player.data().access_level;
    if level < server.config.debug_info_level as i32 {
        return;
    }
    out.send(
        player,
        crate::packets::world::SCChatMessagePacket {
            chat_type: -2, // ChatType.System
            sender: None,
            message: msg.to_string(),
            ability: 0,
            language_type: 0,
            ..Default::default()
        },
    );
}

/// `MathUtil.CalculateDistance(a, b)` (2D, computed in doubles).
pub fn distance_2d(ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = f64::from(ax) - f64::from(bx);
    let dy = f64::from(ay) - f64::from(by);
    (dx * dx + dy * dy).sqrt() as f32
}

/// `ZoneManager.GetZoneByKey(zoneKey)?.GroupId ?? 0`.
pub fn zone_group_id(server: &GameServer, zone_key: u32) -> u32 {
    server
        .game_data
        .zones
        .zone_by_key(zone_key)
        .map_or(0, |z| z.group_id)
}

/// Authorize the recipe against the live station at both cast start and product commit.
fn bench_access(
    server: &GameServer,
    player: &PlayerRef,
    doodad_id: u32,
    craft: &Craft,
    hooks: &dyn CraftHooks,
) -> bool {
    match bench_denial(server, player, doodad_id, craft, hooks) {
        None => true,
        Some(reason) => {
            tracing::warn!(
                craft_id = craft.id,
                skill_id = craft.skill_id,
                "{} may not craft at doodad {doodad_id}: {reason}",
                player.data().unit.name,
            );
            false
        }
    }
}

/// Why [`bench_access`] refuses (`None` = allowed).
fn bench_denial(
    server: &GameServer,
    player: &PlayerRef,
    doodad_id: u32,
    craft: &Craft,
    hooks: &dyn CraftHooks,
) -> Option<&'static str> {
    // Portable skills can name no target or the crafter. Neither form may bypass a
    // station recipe's requirements; every other nonzero target must be a real bench.
    if doodad_id == 0 || doodad_id == player.obj_id {
        return (craft.req_doodad_id != 0 || craft.is_pack)
            .then_some("the recipe requires a crafting station");
    }
    let Some(doodad) = server
        .world
        .object(doodad_id)
        .and_then(|o| o.as_doodad().cloned())
    else {
        return Some("the crafting station does not exist");
    };
    let (owner_type, house_id, owner_id, instance_id, deleted) = {
        let d = doodad.data();
        (
            d.owner_type,
            d.owner_db_id,
            d.owner_id,
            d.transform.instance_id,
            d.phase.deleted,
        )
    };
    if deleted {
        return Some("the bench is deleted");
    }
    if player.data().unit.transform.instance_id != instance_id {
        return Some("player and bench are in different instances");
    }
    let Some(perm) = hooks.doodad_craft_permission(server, &doodad, craft.id) else {
        return Some("the current crafting function does not offer this recipe");
    };
    use crate::models::doodad::doodad_owner_type as owner;
    let house = if owner_type == owner::HOUSING {
        let Some(house) = crate::systems::housing::house_by_id(server, house_id) else {
            return Some("the bench's house does not exist");
        };
        if house.data().unit.transform.instance_id != instance_id {
            return Some("bench and house are in different instances");
        }
        // CraftPack Any explicitly opens the recipe to visitors (including the eight tax
        // plaques). Other functions retain the house's access rules.
        if perm != doodad_func_permission::ANY
            && !crate::systems::housing::allowed_to_interact(server, &house, player)
        {
            let h = house.data();
            tracing::warn!(
                house_id,
                house_owner = h.unit.owner_id,
                house_permission = h.permission,
                craft_id = craft.id,
                "Craft bench house access denied"
            );
            return Some("the house does not allow the player to interact");
        }
        Some(house)
    } else {
        None
    };
    use doodad_func_permission as p;
    match perm {
        p::ANY | p::PERMISSION1 | p::PERMISSION2 | p::PERMISSION4 | p::OWNER_RAID_MEMBERS => {}
        p::OWNER_ONLY => {
            let owner_id = house.as_ref().map_or(owner_id, |h| h.data().unit.owner_id);
            if owner_id == 0 || player.character_id != owner_id {
                return Some("the crafting function requires its owner");
            }
        }
        p::SAME_ACCOUNT => {
            let account = house.as_ref().map(|h| h.data().account_id).or_else(|| {
                (owner_type == owner::CHARACTER)
                    .then(|| server.names.get_character_account(owner_id))
            });
            if account.is_none_or(|a| a == 0 || a != player.data().account_id) {
                return Some("the crafting function requires the owner's account");
            }
        }
        p::ZONE_RESIDENTS => {
            let zone_group = zone_group_id(server, doodad.data().transform.zone_id);
            let account = player.data().account_id;
            if !hooks
                .account_house_zone_ids(server, account)
                .into_iter()
                .any(|zone| zone_group_id(server, zone) == zone_group)
            {
                return Some("the crafting function requires a zone resident");
            }
        }
        _ => return Some("the crafting function has an unknown permission"),
    }
    let Some(template) = server.game_data.systems.skills.skill(craft.skill_id) else {
        return Some("the craft skill does not exist");
    };
    if template.max_range <= 0 {
        return None;
    }
    let source = crate::systems::skills::geometry::Target::Obj(WorldObject::from(player));
    let target = crate::systems::skills::geometry::Target::Obj(WorldObject::from(&doodad));
    let source_pos = crate::systems::skills::geometry::world_pos(server, &source);
    let target_pos = crate::systems::skills::geometry::world_pos(server, &target);
    if ![
        source_pos.x,
        source_pos.y,
        source_pos.z,
        target_pos.x,
        target_pos.y,
        target_pos.z,
    ]
    .into_iter()
    .all(f32::is_finite)
    {
        return Some("a position is not finite");
    }
    (crate::systems::skills::geometry::distance_to(server, &source, &target, true)
        > template.max_range as f32)
        .then_some("the bench is out of the craft skill's range")
}

/// Largest craft batch the server accepts from the client.
pub const MAX_CRAFT_BATCH: i32 = 1000;

/// `CharacterCraft.Craft(craft, count, doodadId)`.
pub fn craft(server: &GameServer, player: &PlayerRef, craft_id: u32, count: i32, doodad_id: u32) {
    // The client's batch size is not validated by the C#: `i32::MIN` underflowed `count -= 1`
    // and a huge count ran a near-endless batch. The 1.2 client's batch maximum is not known,
    // so 1..=`MAX_CRAFT_BATCH` is used (a non-positive count was a single craft before too).
    let count = count.clamp(1, MAX_CRAFT_BATCH);
    let _items = server.systems.economy.operation_scope();
    let Some(craft) = server.game_data.systems.economy.craft.craft(craft_id) else {
        // C#: CraftManager.GetCraftById throws KeyNotFoundException before Craft() runs and the
        // client is left waiting. Deviation: end the (client side) batch with an error.
        tracing::debug!("Craft: unknown craft {craft_id}");
        error2(
            &mut Out::Direct(server),
            player,
            error_message::CRAFT_CANT_ACT_ANY_MORE,
            error_message::CRAFT_INVALID_CRAFT_TYPE,
            0,
            false,
        );
        cancel_craft(server, player);
        return;
    };
    // Recipe learning gate (`Crafting.RequireLearnedRecipes`, default off because retail 1.2
    // enforcement is UNKNOWN): a craft with a learn source must be learned first.
    if !super::craft_learning::craft_allowed(server, player, craft.id) {
        tracing::debug!(
            character = player.character_id,
            craft_id = craft.id,
            "craft refused: craft not learned"
        );
        // `craft_not_learned` (client error id 0x82 = 130, X2G:1136028) under
        // `CraftCantActAnyMore`; the client resets its batch only on that pair.
        error2(
            &mut Out::Direct(server),
            player,
            error_message::CRAFT_CANT_ACT_ANY_MORE,
            error_message::CRAFT_NOT_LEARNED,
            0,
            false,
        );
        cancel_craft(server, player);
        return;
    }
    let mgr = &server.systems.economy.craft;
    let char_id = player.character_id;
    mgr.update(char_id, |s| {
        s.current_craft = Some(craft.id);
        s.generation = mgr.next_generation.fetch_add(1, Ordering::Relaxed);
        s.is_crafting = false;
        s.count = count;
        s.doodad_id = doodad_id;
    });
    let hooks = mgr.hooks();
    let mut out = Out::Direct(server);

    // Only block crafting while wearing a trade pack when this recipe itself produces an
    // auto-equip trade pack (`#158`).
    let inv = Inv::of(player);
    let crafts_trade_pack = craft
        .craft_products
        .iter()
        .any(|p| inventory::is_auto_equip_trade_pack(&server.game_data.items, p.item_id));
    if crafts_trade_pack
        && !inventory::can_replace_glider_in_backpack_slot(&server.game_data.items, &inv)
    {
        // TODO verified
        error2(
            &mut out,
            player,
            error_message::CRAFT_CANT_ACT_ANY_MORE,
            error_message::BACKPACK_OCCUPIED,
            0,
            false,
        );
        cancel_craft(server, player);
        return;
    }

    // `CheckMaterials`: coin pseudo-material rows are paid from the wallet, the other rows
    // are checked in the grade they require (the 1.2 client counts only items of exactly
    // `require_grade`: GetCraftMaterialInfo 0x39462600).
    if !check_craft_materials(server, player, &inv, craft) {
        cancel_craft(server, player);
        return;
    }

    if !bench_access(server, player, doodad_id, craft, hooks.as_ref()) {
        abort_craft_with(server, player, error_message::CRAFT_PERMISSION_DENY);
        return;
    }
    let world = server.world.world_of(&WorldObject::from(player));

    mgr.update(char_id, |s| s.is_crafting = true);

    let Some(skill) = server
        .game_data
        .systems
        .economy
        .craft
        .skills
        .get(&craft.skill_id)
        .copied()
    else {
        // C#: new Skill(null) -> NullReferenceException (IsCrafting stays set, the client stays
        // locked). Deviation: end the batch with an error.
        tracing::error!(
            "Craft: unknown skill {} of craft {}",
            craft.skill_id,
            craft.id
        );
        abort_craft(server, player, skill_result::INVALID_SKILL);
        return;
    };
    // The labor the skill really charges (`Skill.EndSkill` applies the vocation's labor cost
    // multiplier); the raw `ConsumeLaborPower` made `EndCraft` refuse a craft the skill still
    // charged for.
    let labor_step = player
        .data()
        .actability
        .actabilities
        .iter()
        .find(|a| i64::from(a.id) == i64::from(skill.actability_group_id))
        .map(|a| a.step);
    mgr.update(char_id, |s| {
        s.consume_labor_power = effective_labor_cost(
            &server.game_data.characters,
            skill.consume_labor_power,
            labor_step,
        )
    });
    let mut speed_multiplier = 1f32;
    if skill.actability_group_id > 0 {
        let mut current_points = 0u32;
        let found = player
            .data()
            .actability
            .actabilities
            .iter()
            .find(|a| a.id == skill.actability_group_id as u32)
            .map(|a| (a.step, a.point));
        if let Some((step, point)) = found {
            speed_multiplier *= server
                .game_data
                .characters
                .actability_production_time_multiplier(step);
            current_points = point as u32;
        }
        // Check bonus from housing
        if let Some(w) = &world {
            let pos = w.world_pos_rot(&WorldObject::from(player));
            current_points = current_points.wrapping_add(hooks.house_actability_bonus_in_world(
                server,
                w.id,
                pos.x,
                pos.y,
                skill.actability_group_id,
            ));
        }
        // Validate skill level
        if i64::from(craft.actability_limit) > i64::from(current_points) {
            inventory::send_error_message(
                player,
                error_message::ACTABILITY_NOT_ENOUGH_POINT,
                skill.actability_group_id as u32,
                true,
            );
            // The C# stopped here and left the craft panel locked ("This breaks the craft
            // panel"): the client only unlocks on a nonzero, non-notify CraftCantActAnyMore.
            abort_craft_with(server, player, error_message::ACTABILITY_NOT_ENOUGH_POINT);
            return;
        }
    }
    let result =
        hooks.start_craft_cast(server, player, craft.skill_id, doodad_id, speed_multiplier);
    if result != skill_result::SUCCESS {
        // `Skill.Use` refused the cast (labor, reagents, range, cooldown, ...): no skill ever
        // started, so nothing else would tell the client its craft is over.
        tracing::warn!(
            "{} craft {} refused by skill {}: skill result {result}",
            player.data().unit.name,
            craft.id,
            craft.skill_id
        );
        abort_craft(server, player, result);
    }
}

/// `SkillManager`'s labor cost of a craft skill for a character with the given actability step
/// (`validation::labor_cost`: the vocation multiplier, at least 1 when the skill costs labor).
fn effective_labor_cost(
    characters: &crate::data::character_templates::CharacterData,
    raw: i32,
    step: Option<u8>,
) -> i32 {
    let labor = raw.max(0);
    let cost = step.map_or(labor, |step| {
        (f64::from(labor) * f64::from(characters.actability_labor_cost_multiplier(step)))
            .round_ties_even() as i32
    });
    if labor > 0 {
        cost.max(1)
    } else {
        0
    }
}

#[cfg(test)]
pub(crate) fn effective_labor_cost_for_tests(raw: i32, step: Option<u8>) -> i32 {
    effective_labor_cost(
        &crate::data::character_templates::CharacterData::default(),
        raw,
        step,
    )
}

/// The client message for a refused craft cast (`SkillResult` -> `ErrorMessageType`).
fn abort_reason(result: u8) -> i16 {
    match result {
        skill_result::NEED_LABOR_POWER => error_message::NOT_ENOUGH_LABOR_POWER,
        skill_result::NEED_REAGENT => error_message::NOT_ENOUGH_REQUIRED_ITEM,
        skill_result::NO_PERM | skill_result::INVALID_TARGET | skill_result::NO_TARGET => {
            error_message::CRAFT_PERMISSION_DENY
        }
        skill_result::TOO_FAR_RANGE | skill_result::TOO_CLOSE_RANGE | skill_result::OBSTACLE => {
            error_message::NOT_NEAR_TO_TARGET
        }
        skill_result::BAG_FULL => error_message::NOT_ENOUGH_SPACE,
        skill_result::COOLDOWN_TIME | skill_result::ON_CASTING => error_message::CRAFT_COOLDOWN,
        _ => error_message::INTERNAL_ERROR,
    }
}

/// Ends the whole craft batch because the next craft cannot start (or its cast failed): the
/// C# just returned, leaving the client's craft window locked ("greyed out") until relog.
/// Tells the client with the same `CraftCantActAnyMore` error the other stop paths use and
/// clears the server state.
pub fn abort_craft(server: &GameServer, player: &PlayerRef, result: u8) {
    abort_craft_with(server, player, abort_reason(result));
}

/// [`abort_craft`] with the `ErrorMessageType` shown as the reason. The 1.2 client resets its
/// craft batch (`IsWorkingCraft`, `CRAFT_ENDED`) only on `CraftCantActAnyMore` with a nonzero
/// reason and `isNotify == false`, so every stop of a started batch goes through here.
pub fn abort_craft_with(server: &GameServer, player: &PlayerRef, reason: i16) {
    debug_assert_ne!(reason, 0);
    error2(
        &mut Out::Direct(server),
        player,
        error_message::CRAFT_CANT_ACT_ANY_MORE,
        reason,
        0,
        false,
    );
    cancel_craft(server, player);
}

/// The craft skill's cast failed after it started (`Skill.Cast` re-validation): ends the batch
/// when `skill_id` is the skill of the character's running craft.
pub fn cast_failed(server: &GameServer, player: &PlayerRef, skill_id: u32, result: u8) {
    let _items = server.systems.economy.operation_scope();
    let state = server.systems.economy.craft.state(player.character_id);
    let is_current = state.is_crafting
        && state
            .current_craft
            .and_then(|id| server.game_data.systems.economy.craft.craft(id))
            .is_some_and(|c| c.skill_id == skill_id);
    if is_current {
        abort_craft(server, player, result);
    }
}

/// Finishes the active craft for the server-side craft hook.
pub fn end_craft(server: &GameServer, player: &PlayerRef) {
    finish_craft(server, player, None);
}

/// Completes a pending recipe only from the effect of its own skill.
pub(super) fn end_craft_for_skill(server: &GameServer, player: &PlayerRef, skill_id: u32) {
    finish_craft(server, player, Some(skill_id));
}

fn take_craft<'a>(
    state: &mut CraftState,
    data: &'a super::craft_data::CraftData,
    skill_id: Option<u32>,
) -> Option<(CraftState, &'a Craft)> {
    let craft = state.current_craft.and_then(|id| data.craft(id))?;
    if !state.is_crafting || skill_id.is_some_and(|skill_id| skill_id != craft.skill_id) {
        return None;
    }
    state.count -= 1;
    state.is_crafting = false;
    Some((*state, craft))
}

#[test]
fn a_recipe_requires_its_own_active_skill() {
    let mut data = super::craft_data::CraftData::default();
    data.crafts.insert(
        2,
        Craft {
            id: 2,
            skill_id: 3,
            ..Default::default()
        },
    );
    let mut state = CraftState {
        current_craft: Some(2),
        count: 2,
        is_crafting: true,
        ..Default::default()
    };
    assert!(take_craft(&mut state, &data, Some(4)).is_none());
    assert_eq!(state.count, 2);
    assert!(state.is_crafting);
    assert_eq!(take_craft(&mut state, &data, Some(3)).unwrap().1.id, 2);
    assert_eq!(state.count, 1);
    assert!(take_craft(&mut state, &data, Some(3)).is_none());
}

fn finish_craft(server: &GameServer, player: &PlayerRef, skill_id: Option<u32>) {
    let _items = server.systems.economy.operation_scope();
    let mgr = &server.systems.economy.craft;
    let Some((state, craft)) = mgr.update(player.character_id, |state| {
        take_craft(state, &server.game_data.systems.economy.craft, skill_id)
    }) else {
        tracing::debug!(
            character = player.character_id,
            ?skill_id,
            "Craft effect has no matching pending recipe"
        );
        return;
    };
    let inv = Inv::of(player);
    // 3.5 `EndCraft` calls `CheckMaterials(CurrentCraft)` before the labor / space / bench
    // checks: the wallet and the bag must still cover the recipe at the end of the cast.
    if !check_craft_materials(server, player, &inv, craft) {
        cancel_craft(server, player);
        return;
    }
    if !player.data().can_spend_labor(state.consume_labor_power) {
        let mut out = Out::Direct(server);
        send_debug_message(
            server,
            &mut out,
            player,
            "|cFFFFFF00[Craft] Not enough Labor Powers for crafting! Performing a fictitious crafting step...|r",
        );
        // TODO not verified
        // Deviation: the C# went on with the rest of the batch ("fictitious step"), but the
        // client resets its batch on this error, so the remaining crafts would run unseen.
        abort_craft_with(server, player, error_message::NOT_ENOUGH_LABOR_POWER);
        return;
    }

    if !craft_outputs_fit_bag(server, &inv, craft) {
        abort_craft_with(server, player, error_message::NOT_ENOUGH_SPACE);
        return;
    }

    // Keep the permission check and product/material commit together with house transfers
    // and permission changes. The item scope above precedes the housing lock.
    let housing_bench = server
        .world
        .object(state.doodad_id)
        .and_then(|o| o.as_doodad().cloned())
        .is_some_and(|d| d.data().owner_type == crate::models::doodad::doodad_owner_type::HOUSING);
    let operation = housing_bench.then(|| {
        server
            .systems
            .housing
            .operation_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    });
    if !bench_access(server, player, state.doodad_id, craft, mgr.hooks().as_ref()) {
        drop(operation);
        error2(
            &mut Out::Direct(server),
            player,
            error_message::CRAFT_CANT_ACT_ANY_MORE,
            error_message::CRAFT_PERMISSION_DENY,
            0,
            false,
        );
        cancel_craft(server, player);
        return;
    }
    if !hand_out_products(server, player, &inv, craft) {
        drop(operation);
        cancel_craft(server, player);
        return;
    }
    drop(operation);

    if let Some(h) = mgr.hooks.get() {
        h.on_craft(server, player, craft.id);
    }

    if state.count > 0 {
        schedule_craft(server, player);
    } else {
        cancel_craft(server, player);
    }
}

/// What the bag can pay of a craft's material rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MaterialAvailability {
    /// Every row has enough unlocked items of the grade it requires.
    Ok,
    /// The unlocked items are short but the same rows would be paid by secured stacks.
    LockedOnly,
    /// A row is short even counting its secured stacks.
    Missing,
}

/// The grade that pays for `material`: its `require_grade`, or the grade inherited from the
/// flagged main material; `-1` when any grade may pay.
fn material_grade(material: &CraftMaterial, main_grade: Option<u8>) -> i32 {
    if material.require_grade >= 0 {
        material.require_grade
    } else if material.main_grade {
        main_grade.map_or(-1, i32::from)
    } else {
        -1
    }
}

/// The grade of the first (lowest-slot, the order `consume_item` takes) unit that may pay for
/// the craft's `main_grade` material.
fn main_material_grade(bag: &ItemContainer, craft: &Craft) -> Option<u8> {
    let material = craft
        .craft_materials
        .iter()
        .find(|m| m.main_grade && m.item_id != ITEM_COINS)?;
    let (ids, _) = bag.items_by_template_unlocked(material.item_id, material.require_grade);
    ids.iter()
        .filter_map(|id| bag.get_item_by_id(*id))
        .min_by_key(|item| item.slot)
        .map(|item| item.grade)
}

/// The 1.2 C# "improper" grade source: the first equipment material's first unit. Kept for
/// `use_grade` products that name no `main_grade` material (an interim rule; the client's
/// `crafting_renewal.alb` also considers materials of the product's item implementation).
fn first_equipment_material_grade(
    bag: &ItemContainer,
    craft: &Craft,
    items: &ItemData,
) -> Option<u8> {
    craft.craft_materials.iter().find_map(|material| {
        if material.item_id == ITEM_COINS {
            return None;
        }
        let template = items.template(material.item_id)?;
        template.equip()?;
        let (ids, _) = bag.items_by_template_unlocked(material.item_id, material.require_grade);
        ids.iter()
            .filter_map(|id| bag.get_item_by_id(*id))
            .min_by_key(|item| item.slot)
            .map(|item| item.grade)
    })
}

/// One execution's material check plus the grade sources its products inherit from. Everything
/// is read under one bag lock; the caller's `ItemTxn` operation lock keeps the state until the
/// consumption, so a second caller cannot consume the checked items in between.
struct MaterialPayout {
    availability: MaterialAvailability,
    /// Grade of the `main_grade` material's first consumable unit.
    main_grade: Option<u8>,
    /// Grade of the first equipment material's first consumable unit (the heuristic source).
    equipment_grade: Option<u8>,
}

/// Checks every material row in the grade it requires and reads the grade sources under one bag
/// lock. The 1.2 client counts only items of exactly `require_grade` (`GetCraftMaterialInfo`
/// 0x39462600; `GetExecutableCraftCount` 0x394d3cc0 -> `FUN_3961fbc0` `param_3 == grade`), and a
/// material with no requirement (`-1`) accepts any grade.
fn material_payout(inv: &Inv, craft: &Craft, items: &ItemData) -> MaterialPayout {
    let bag = inv.bag();
    let bag = bag
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let main_grade = main_material_grade(&bag, craft);
    // Rows that name the same item and effective grade share the stacks: 9 crafts list one
    // item twice (e.g. craft 370: 8318 x3 + x1), so each row must not be checked against the
    // whole stack separately.
    let mut required: HashMap<(u32, i32), i32> = HashMap::new();
    for m in &craft.craft_materials {
        if m.item_id == ITEM_COINS {
            continue;
        }
        *required
            .entry((m.item_id, material_grade(m, main_grade)))
            .or_default() += m.amount;
    }
    let availability = if required.is_empty()
        || required.iter().all(|(&(item_id, grade), &amount)| {
            bag.items_by_template_unlocked(item_id, grade).1 >= amount
        }) {
        MaterialAvailability::Ok
    } else if required.iter().any(|(&(item_id, grade), &amount)| {
        bag.items_by_template_unlocked(item_id, grade).1 < amount
            && bag.items_by_template(item_id, grade).1 >= amount
    }) {
        MaterialAvailability::LockedOnly
    } else {
        MaterialAvailability::Missing
    };
    let equipment_grade = match main_grade {
        Some(_) => None,
        None => first_equipment_material_grade(&bag, craft, items),
    };
    tracing::debug!(
        craft_id = craft.id,
        materials = ?craft
            .craft_materials
            .iter()
            .map(|m| (m.item_id, m.amount, m.require_grade, m.main_grade))
            .collect::<Vec<_>>(),
        main_grade = ?main_grade,
        availability = ?availability,
        "craft material check"
    );
    MaterialPayout {
        availability,
        main_grade,
        equipment_grade,
    }
}

/// 3.5 `CharacterCraft.CoinCost`: the `ItemConstants.Coins` (500) pseudo-material rows sum to
/// the copper cost paid from the character's wallet instead of the bag.
fn coin_cost(craft: &Craft) -> i64 {
    craft
        .craft_materials
        .iter()
        .filter(|m| m.item_id == ITEM_COINS)
        .fold(0i64, |sum, m| sum.saturating_add(i64::from(m.amount)))
}

/// 3.5 `CharacterCraft.CheckMaterials`: the wallet must cover the summed coin rows first
/// (`NotEnoughMoney`), then every non-coin material row must be covered in its grade.
fn check_craft_materials(
    server: &GameServer,
    player: &PlayerRef,
    inv: &Inv,
    craft: &Craft,
) -> bool {
    if player.data().money < coin_cost(craft) {
        error2(
            &mut Out::Direct(server),
            player,
            error_message::CRAFT_CANT_ACT_ANY_MORE,
            error_message::NOT_ENOUGH_MONEY,
            0,
            false,
        );
        return false;
    }
    let payout = material_payout(inv, craft, &server.game_data.items);
    match payout.availability {
        MaterialAvailability::Ok => true,
        availability => {
            error2(
                &mut Out::Direct(server),
                player,
                error_message::CRAFT_CANT_ACT_ANY_MORE,
                if availability == MaterialAvailability::LockedOnly {
                    error_message::ITEM_SECURE_CONDITION
                } else {
                    error_message::NOT_ENOUGH_REQUIRED_ITEM
                },
                0,
                false,
            );
            false
        }
    }
}

/// The grade a product is handed out with: the flagged main material's grade (`main_grade`), else
/// the 1.2 equipment-material heuristic (any product, as before), else the fixed
/// `item_grade_id`, else the default `-1`. Inherited grades keep the C# free-regrade roll.
fn product_grade(
    server: &GameServer,
    product: &CraftProduct,
    main_grade: Option<u8>,
    equipment_grade: Option<u8>,
) -> i32 {
    if let Some(grade) = main_grade.or(equipment_grade) {
        return free_regrade(server, i32::from(grade));
    }
    if product.item_grade_id > 0 {
        product.item_grade_id as i32
    } else {
        -1
    }
}

/// Simulates removing craft materials and placing non-pack outputs into a scratch clone of the
/// player's bag (`#334`): accounts for stackable headroom AND slots freed by consumed materials.
fn craft_outputs_fit_bag(server: &GameServer, inv: &Inv, craft: &Craft) -> bool {
    let items = &server.game_data.items;
    let bag = inv.bag();
    let mut sim = bag
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let main_grade = main_material_grade(&sim, craft);
    // Simulate consuming materials so slots emptied by inputs are counted toward output capacity.
    for m in &craft.craft_materials {
        if m.item_id == ITEM_COINS {
            continue;
        }
        let grade = material_grade(m, main_grade);
        let mut need = m.amount;
        let (ids, _) = sim.items_by_template_unlocked(m.item_id, grade);
        for id in ids {
            if need <= 0 {
                break;
            }
            if let Some(it) = sim.get_item_by_id_mut(id) {
                let take = need.min(it.count);
                it.count -= take;
                need -= take;
                if it.count <= 0 {
                    sim.remove_item(id);
                }
            }
        }
    }
    let mut free_slots = sim.free_slot_count();
    for product in &craft.craft_products {
        if inventory::is_auto_equip_trade_pack(items, product.item_id) {
            continue;
        }
        let max_count = items
            .template(product.item_id)
            .map_or(1, |t| t.max_count.max(1));
        let mut need = product.amount;
        if max_count > 1 {
            let grade = if product.item_grade_id > 0 {
                product.item_grade_id as i32
            } else {
                items
                    .template(product.item_id)
                    .map_or(-1, |t| t.fixed_grade)
            };
            for existing in sim.items.iter_mut() {
                if need <= 0 {
                    break;
                }
                if existing.template_id == product.item_id
                    && (grade < 0 || i32::from(existing.grade) == grade)
                    && existing.count < max_count
                {
                    let add = need.min(max_count - existing.count);
                    existing.count += add;
                    need -= add;
                }
            }
        }
        if need > 0 {
            let slots_needed = (need + max_count - 1) / max_count;
            if free_slots < slots_needed {
                return false;
            }
            free_slots -= slots_needed;
        }
    }
    true
}

/// The product / material part of `EndCraft`. Atomic across materials, trade-pack equip, and
/// multi-product grants (`#179`, `#334`): rolls back both containers and discards queued effects
/// on any failure.
fn hand_out_products(server: &GameServer, player: &PlayerRef, inv: &Inv, craft: &Craft) -> bool {
    let items = &server.game_data.items;
    let mut txn = ItemTxn::begin(server);
    let bag = inv.bag();

    // The materials are consumed from the bag only (the C# counted bank and equipment too and
    // then crafted without consuming them). Check and read the grade sources under one bag lock;
    // the transaction's operation lock keeps the state until the consumption below.
    let payout = material_payout(inv, craft, items);
    if payout.availability != MaterialAvailability::Ok {
        tracing::debug!(
            "{} crafted {} without the materials in the bag, craft refused.",
            player.data().unit.name,
            craft.id
        );
        error2(
            &mut Out::Direct(server),
            player,
            error_message::CRAFT_CANT_ACT_ANY_MORE,
            if payout.availability == MaterialAvailability::LockedOnly {
                error_message::ITEM_SECURE_CONDITION
            } else {
                error_message::NOT_ENOUGH_REQUIRED_ITEM
            },
            0,
            false,
        );
        return false;
    }

    // Snapshot bag (and equipment when crafting a pack) before mutating so any failure rolls back
    // completely without partial grants or lost materials (`#179`).
    let (packs, bag_products): (Vec<&CraftProduct>, Vec<&CraftProduct>) = craft
        .craft_products
        .iter()
        .partition(|product| inventory::is_auto_equip_trade_pack(items, product.item_id));
    let bag_snapshot = bag
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let equip_snapshot = (!packs.is_empty())
        .then(|| inv.get(slot_type::EQUIPMENT))
        .flatten()
        .map(|eq| {
            let snap = eq
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            (eq, snap)
        });
    let rollback =
        |txn: &mut ItemTxn<'_>,
         bag: &crate::models::container::ContainerRef,
         bag_snap: ItemContainer,
         equip_snap: Option<(crate::models::container::ContainerRef, ItemContainer)>| {
            *bag.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = bag_snap;
            if let Some((eq, snap)) = equip_snap {
                *eq.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = snap;
            }
            txn.env.take_fx();
        };

    // Consume materials FIRST so freed material slots are immediately usable by products (`#334`).
    // The coin pseudo-material is paid from the wallet below, not from the bag.
    for material in &craft.craft_materials {
        if material.item_id == ITEM_COINS {
            continue;
        }
        let consumed = bag
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .consume_item_by_grade(
                task_type::CRAFT_ACT_SAVED,
                material.item_id,
                material_grade(material, payout.main_grade),
                material.amount,
                None,
                &mut txn.env,
            );
        if consumed != material.amount {
            rollback(&mut txn, &bag, bag_snapshot, equip_snapshot);
            error2(
                &mut txn.out(),
                player,
                error_message::CRAFT_CANT_ACT_ANY_MORE,
                error_message::NOT_ENOUGH_REQUIRED_ITEM,
                0,
                false,
            );
            return false;
        }
    }

    let mut produced = Vec::new();
    if let Some(product) = packs.first() {
        let grade = product_grade(server, product, payout.main_grade, payout.equipment_grade);
        if packs.len() > 1
            || !inventory::try_equip_new_backpack(
                &mut txn,
                inv,
                task_type::CRAFT_PICKUP_PRODUCT,
                product.item_id,
                product.amount,
                grade,
                player.character_id,
            )
        {
            rollback(&mut txn, &bag, bag_snapshot, equip_snapshot);
            error2(
                &mut txn.out(),
                player,
                error_message::CRAFT_CANT_ACT_ANY_MORE,
                error_message::BACKPACK_OCCUPIED,
                0,
                false,
            );
            return false;
        }
        produced.push((product.item_id, grade, product.amount));
    }
    for product in bag_products {
        let grade_to_use =
            product_grade(server, product, payout.main_grade, payout.equipment_grade);
        // Check if template allows grade changes
        if let Some(t) = items.template(product.item_id) {
            let msg = format!(
                "Product template {} - FixedGrade: {}, Gradable: {}",
                product.item_id,
                t.fixed_grade,
                if t.gradable { "True" } else { "False" }
            );
            let mut out = txn.out();
            send_debug_message(server, &mut out, player, &msg);
        }
        if !bag
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .acquire_default_item(
                task_type::CRAFT_ACT_SAVED,
                product.item_id,
                product.amount,
                grade_to_use,
                player.character_id,
                &mut txn.env,
            )
        {
            rollback(&mut txn, &bag, bag_snapshot, equip_snapshot);
            error2(
                &mut txn.out(),
                player,
                error_message::CRAFT_CANT_ACT_ANY_MORE,
                error_message::BAG_FULL,
                0,
                false,
            );
            return false;
        }
        produced.push((product.item_id, grade_to_use, product.amount));
    }

    let coin_cost = coin_cost(craft);
    if coin_cost > 0 {
        let Ok(coin_cost) = i32::try_from(coin_cost) else {
            rollback(&mut txn, &bag, bag_snapshot, equip_snapshot);
            error2(
                &mut txn.out(),
                player,
                error_message::CRAFT_CANT_ACT_ANY_MORE,
                error_message::NOT_ENOUGH_MONEY,
                0,
                false,
            );
            return false;
        };
        if !inventory::subtract_money(
            &mut txn.out(),
            player,
            slot_type::INVENTORY,
            coin_cost,
            task_type::CRAFT_ACT_SAVED,
        ) {
            rollback(&mut txn, &bag, bag_snapshot, equip_snapshot);
            error2(
                &mut txn.out(),
                player,
                error_message::CRAFT_CANT_ACT_ANY_MORE,
                error_message::NOT_ENOUGH_MONEY,
                0,
                false,
            );
            return false;
        }
    }

    report_crafted(server, player, &produced);
    true
}

/// MAKE_ITEM_TYPE / MAKE_ITEM_IMPL achievement credit for the products of one craft. Runs inside
/// the craft's item transaction: the achievement hooks defer the report until it is released.
fn report_crafted(server: &GameServer, player: &PlayerRef, produced: &[(u32, i32, i32)]) {
    let items = &server.game_data.items;
    let mut inputs = Vec::new();
    for &(item_id, requested_grade, amount) in produced {
        let Some(template) = items.template(item_id) else {
            continue;
        };
        // The grade the container gives the new item (`AcquireDefaultItem`).
        let mut grade = requested_grade;
        if template.fixed_grade >= 0 && !template.gradable {
            grade = template.fixed_grade;
        }
        if grade == -1 {
            grade = template.fixed_grade;
        }
        let grade = grade.max(0) as u32;
        let amount = i64::from(amount);
        inputs.push(AchievementInput::Increment {
            kind_id: char_record_kind::MAKE_ITEM_TYPE,
            amount,
            matcher: RecordMatch::GradeWildcard {
                value1: item_id,
                grade: Some(grade),
            },
        });
        if template.impl_id > 0 {
            inputs.push(AchievementInput::Increment {
                kind_id: char_record_kind::MAKE_ITEM_IMPL,
                amount,
                matcher: RecordMatch::GradeWildcard {
                    value1: template.impl_id as u32,
                    grade: Some(grade),
                },
            });
        }
    }
    crate::systems::report_achievements(server, player, &inputs);
}

/// The delay `ScheduleCraft` waits before the next craft of the batch: the remaining global
/// cooldown when it is longer than the skill's `CooldownTime`.
pub fn next_craft_delay_ms(server: &GameServer, player: &PlayerRef, skill_id: u32) -> Option<i64> {
    let skill = server
        .game_data
        .systems
        .economy
        .craft
        .skills
        .get(&skill_id)?;
    let gcd = player.data().unit.global_cooldown_ms;
    let to_gcd = gcd - crate::world::now_ms();
    Some(if to_gcd > i64::from(skill.cooldown_time) {
        to_gcd
    } else {
        i64::from(skill.cooldown_time)
    })
}

/// `CharacterCraft.ScheduleCraft()`: a [`CraftTask`] after [`next_craft_delay_ms`].
fn schedule_craft(server: &GameServer, player: &PlayerRef) {
    let state = server.systems.economy.craft.state(player.character_id);
    let Some(craft) = state
        .current_craft
        .and_then(|id| server.game_data.systems.economy.craft.craft(id))
    else {
        // The batch was cancelled meanwhile: nothing to schedule.
        return;
    };
    let Some(delay) = next_craft_delay_ms(server, player, craft.skill_id) else {
        // C#: skillTemplate.CooldownTime on a null template -> NullReferenceException
        tracing::error!("ScheduleCraft: unknown skill {}", craft.skill_id);
        abort_craft(server, player, skill_result::INVALID_SKILL);
        return;
    };
    let task = CraftTask {
        player: player.clone(),
        craft_id: craft.id,
        obj_id: state.doodad_id,
        count: state.count,
        generation: state.generation,
    };
    let (Some(server), Ok(rt)) = (server.self_arc(), tokio::runtime::Handle::try_current()) else {
        tracing::error!("ScheduleCraft: no server handle / runtime");
        abort_craft(server, player, skill_result::FAILURE);
        return;
    };
    rt.spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(delay.max(0) as u64)).await;
        task.execute(&server);
    });
}

/// `CraftTask(character, craftId, objId, count)`.
#[derive(Debug, Clone)]
pub struct CraftTask {
    pub player: PlayerRef,
    pub craft_id: u32,
    pub obj_id: u32,
    pub count: i32,
    generation: u64,
}

impl CraftTask {
    /// `CraftTask.Execute`.
    pub fn execute(&self, server: &GameServer) {
        let _items = server.systems.economy.operation_scope();
        let state = server.systems.economy.craft.state(self.player.character_id);
        if self.count > 0
            && state.current_craft == Some(self.craft_id)
            && state.generation == self.generation
            && !state.is_crafting
        {
            craft(server, &self.player, self.craft_id, self.count, self.obj_id);
        }
    }
}

/// Clears a stopped cast's pending recipe without interrupting the skill again.
pub fn clear_stopped_craft(server: &GameServer, player: &PlayerRef, skill_id: u32) {
    let _items = server.systems.economy.operation_scope();
    server
        .systems
        .economy
        .craft
        .update(player.character_id, |s| {
            let matching = s.is_crafting
                && s.current_craft
                    .and_then(|id| server.game_data.systems.economy.craft.craft(id))
                    .is_some_and(|craft| craft.skill_id == skill_id);
            if matching {
                *s = CraftState::default();
            }
        });
}

/// `CharacterCraft.CancelCraft()`.
pub fn cancel_craft(server: &GameServer, player: &PlayerRef) {
    let _items = server.systems.economy.operation_scope();
    let mgr = &server.systems.economy.craft;
    mgr.update(player.character_id, |s| {
        s.is_crafting = false;
        s.current_craft = None;
        s.generation = 0;
        s.count = 0;
        s.doodad_id = 0;
    });
    // Also cancel the related skill ? I don't think this really does anything for crafts, but
    // can't hurt I guess
    if let Some(h) = mgr.hooks.get() {
        h.cancel_craft_skill(server, player);
    }
    // Might want to send a packet here, I think there is a packet when crafting fails. Not
    // sure yet.
}

/// `CharacterCraft.FreeRegrade(baseGrade)`: 5% chance of one grade more (unless the grade
/// already equals `ItemManager.MaxGradeValue`, the highest `grade_order`).
pub fn free_regrade(server: &GameServer, base_grade: i32) -> i32 {
    free_regrade_with(server, base_grade, rand::random::<u32>() % 20)
}

/// [`free_regrade`] with the roll (`Random.Shared.Next(0, 20)`) given.
pub fn free_regrade_with(server: &GameServer, base_grade: i32, lucky_roll: u32) -> i32 {
    let mut grade = base_grade;
    let max_grade = server
        .game_data
        .items
        .grades
        .values()
        .map(|g| g.grade_order)
        .max()
        .unwrap_or(0);
    // Check grade is not already max
    if grade != max_grade {
        // 5% chance
        if lucky_roll < 1 {
            grade += 1;
        }
    }
    grade
}

// -------------------------------------------------------------------------------------------
// Packets
// -------------------------------------------------------------------------------------------

pub fn register(reg: &mut PacketRegistry) {
    reg.register::<CSExecuteCraft>(LEVEL_ENCRYPTED, cs::CSExecuteCraft);
    // 1.2 Lua `X2Craft.SetCraftingPay` -> `FUN_394d7230` (`local_14 = 0x8d`; the doodad obj
    // id at `+0xc` and the money at `+0x10` via `FUN_397b0ca0`). The client setter resolves a
    // shipyard and sends the per-action wage; the handler stores it on the owner's shipyard
    // and re-sends `SCShipyardState`. Pay rules (who is paid, when) stay UNKNOWN, no payout.
    reg.register::<CSSetCraftingPayPacket>(LEVEL_ENCRYPTED, cs::CSSetCraftingPayPacket);
}

/// `CSExecuteCraft`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSExecuteCraft {
    pub craft_id: u32,
    pub obj_id: u32,
    pub count: i32,
}

impl CSExecuteCraft {
    fn read_body(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            craft_id: s.read_u32()?,
            obj_id: s.read_bc()?,
            count: s.read_i32()?,
        })
    }

    fn run(self, server: &GameServer, conn: &mut GameConnection) {
        tracing::debug!(
            "CSExecuteCraft, craftId : {} , objId : {}, count : {}",
            self.craft_id,
            self.obj_id,
            self.count
        );
        let Some(p) = active(conn) else { return };
        craft(server, &p, self.craft_id, self.count, self.obj_id);
    }
}
sync_client_packet!(CSExecuteCraft);

/// `CSSetCraftingPayPacket`. The 1.2 client writer `FUN_394d7230` sends opcode `0x8d` with the
/// crafting doodad's obj id (`+0xc`) and the money (`+0x10`) through `FUN_397b0ca0`, in that
/// order (bc, i32). The C# only logged it; the 1.2 client setter refuses pay < 1 and caps
/// `pay x actions` at 2,000,000,000 copper, so the handler stores the per-action wage on the
/// player's shipyard (`ShipyardData.money_amount`) and re-sends its state. Pay rules (who is
/// paid, when, whether it is escrowed) stay UNKNOWN: no payout is made (INFERRED, see
/// PORTING.md).
const MAX_CRAFTING_PAY_TOTAL: i64 = 2_000_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSSetCraftingPayPacket {
    pub obj_id: u32,
    pub money_amount: i32,
}

impl CSSetCraftingPayPacket {
    fn read_body(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            obj_id: s.read_bc()?,
            money_amount: s.read_i32()?,
        })
    }

    fn run(self, server: &GameServer, conn: &mut GameConnection) {
        let Some(player) = active(conn) else { return };
        // Pay rules are UNKNOWN (capture-pending). The 1.2 data has no craft-order table, so
        // the only persisted "wage" field is the shipyard's `ShipyardData.money_amount`, which
        // `SCShipyardState` sends back to the client. Store it there for the shipyard owner
        // and make no payout. INFERRED: `crafting_pay` (`ui_texts` 881 "Wage:") is the
        // shipyard craft window's wage and `pay` (1308 "currently set wage") is that field.
        if self.money_amount <= 0 {
            tracing::warn!(
                char_id = player.character_id,
                obj_id = self.obj_id,
                money = self.money_amount,
                "SetCraftingPay: non-positive money, ignored (INFERRED: wage must be at least 1)"
            );
            return;
        }
        let Some(shipyard) = server
            .world
            .object(self.obj_id)
            .and_then(|o| o.as_shipyard().cloned())
        else {
            tracing::debug!(
                char_id = player.character_id,
                obj_id = self.obj_id,
                "SetCraftingPay: object is not a shipyard and 1.2 has no craft-order structure"
            );
            return;
        };
        let data = {
            // Check the owner and the range and write the wage under one shipyard lock, so a
            // concurrent owner change cannot slip between the check and the write.
            let mut s = shipyard.data();
            if s.data.kind2 != player.character_id {
                tracing::warn!(
                    char_id = player.character_id,
                    obj_id = self.obj_id,
                    owner = s.data.kind2,
                    "SetCraftingPay: only the shipyard owner may set the wage"
                );
                return;
            }
            // The client caps `pay x actions` at 2,000,000,000 copper (`FUN_394d7360`); a
            // crafted packet must not store a larger wage.
            let total = i64::from(self.money_amount) * i64::from(s.data.actions.max(0));
            if total > MAX_CRAFTING_PAY_TOTAL {
                tracing::warn!(
                    char_id = player.character_id,
                    obj_id = self.obj_id,
                    money = self.money_amount,
                    actions = s.data.actions,
                    "SetCraftingPay: pay x actions overflows, ignored"
                );
                return;
            }
            s.data.money_amount = self.money_amount;
            s.is_dirty = true;
            s.data.clone()
        };
        crate::systems::vehicles::broadcast(
            server,
            &WorldObject::from(&shipyard),
            &crate::packets::world_objects::SCShipyardStatePacket { data },
            true,
        );
    }
}
sync_client_packet!(CSSetCraftingPayPacket);

/// `SCCraftFailedPacket(id, craftId, count)` (never sent by the 1.2 C#; "TODO needs fixing").
/// The client reads `u32` type, `i32` count and `count` item template ids (not craft ids; client
/// RE), so `item_id` is an item template id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SCCraftFailedPacket {
    pub id: u32,
    pub item_id: u32,
    pub count: i32,
}
impl SCCraftFailedPacket {
    /// Entry cap of the 1.2 client's reader.
    pub const MAX_ENTRIES: i32 = 20;
}
packet_def!(
    SCCraftFailedPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCCraftFailedPacket
);
impl Marshal for SCCraftFailedPacket {
    fn write(&self, s: &mut PacketStream) {
        // The 1.2 client reads at most 20 entries (OnCraftFailed 391e0840 -> 394d2370 clamps the
        // loop to twenty; Bevy RE notes), so the count never exceeds the entries written.
        let count = self.count.clamp(0, Self::MAX_ENTRIES);
        s.write_u32(self.id).write_i32(count);
        for _ in 0..count {
            s.write_u32(self.item_id);
        }
    }
}
