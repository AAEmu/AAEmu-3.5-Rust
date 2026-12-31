//! `Models/Game/World/Interactions` (41 `IWorldInteraction` classes) and the
//! `WorldInteractionType` enum. `InteractionEffect.Apply` (skills) resolves the class by the
//! enum name (`Type.GetType("...Interactions." + WorldInteraction)`); [`execute_interaction`]
//! is that lookup + `Execute`. Values without a class return `false` (the C#
//! "Unknown world interaction" error).

use super::funcs::{economy, error_message as err, send_error, send_error_unit, skills_hook};
use super::phase;
use super::runtime::DoodadCtx;
use super::templates::FuncTemplate;
use super::{coffer, manager};
use crate::net::packet::LEVEL_ENCRYPTED;
use crate::opcodes::sc;
use crate::packets::packet_def;
use crate::server::GameServer;
use crate::systems::instances::encounters::registry as encounters;
use crate::systems::npcs::public_farm;
use crate::systems::skills::controllers::Vec3;
use crate::systems::skills::geometry::{PosUnit, Target};
use crate::world::{now_ms, DoodadRef, WorldObject};
use aaemu_commons::{Marshal, PacketStream};

pub(crate) const GENERIC_INTERACTION_SKILL: u32 = 16828;
pub(crate) const MEMORY_TOME_BINDING_SKILL: u32 = 14602;
pub(in crate::systems::npcs) const TREANT_PLANT_TREE: u32 = 12293;
pub(in crate::systems::npcs) const TREANT_TREE: u32 = 1704;
pub(super) const MEMORY_TOME_BINDING_FUNC: &str = "DoodadFuncBinding";

pub(crate) fn is_memory_tome_binding(
    server: &GameServer,
    caster: &WorldObject,
    target_id: u32,
) -> bool {
    let Some(doodad) = server
        .world
        .world_of(caster)
        .and_then(|world| world.doodad(target_id))
    else {
        return false;
    };
    let group = doodad.data().func_group_id;
    server
        .game_data
        .systems
        .npcs
        .doodad
        .func_for_skill(group, GENERIC_INTERACTION_SKILL)
        .is_some_and(|func| func.func_type == MEMORY_TOME_BINDING_FUNC)
}

/// `WorldInteractionType`.
pub mod world_interaction_type {
    pub const LOOTING: u32 = 0;
    pub const CUTDOWN: u32 = 1;
    pub const SEEDING: u32 = 2;
    pub const WATERING: u32 = 3;
    pub const HARVEST: u32 = 4;
    pub const REMOVE: u32 = 5;
    pub const CANCEL: u32 = 6;
    pub const ERROR: u32 = 7;
    pub const CHECK_WATER: u32 = 8;
    pub const CHECK_GROWTH: u32 = 9;
    pub const DIG_TERRAIN: u32 = 10;
    pub const SPRAY: u32 = 11;
    pub const LINE_SPRAY: u32 = 12;
    pub const WATER_LEVEL: u32 = 13;
    pub const SUMMON_MINE_SPOT: u32 = 14;
    pub const DIG_MINE: u32 = 15;
    pub const SUMMON_CATTLE: u32 = 16;
    pub const SHEARING: u32 = 17;
    pub const FEEDING: u32 = 18;
    pub const USE: u32 = 19;
    pub const BUTCHER: u32 = 20;
    pub const CRAFT_START: u32 = 21;
    pub const CRAFT_ACT: u32 = 22;
    pub const CRAFT_INFO: u32 = 23;
    pub const CRAFT_GET_ITEM: u32 = 24;
    pub const CRAFT_CANCEL: u32 = 25;
    pub const DIRECT_LOOT: u32 = 26;
    pub const HANG: u32 = 27;
    pub const BINDING: u32 = 28;
    pub const SUMMON_BEANSTALK: u32 = 29;
    pub const GIVE_QUEST: u32 = 30;
    pub const SUMMON_DOODAD: u32 = 31;
    pub const CRAFT_DEF_INTERACTION: u32 = 32;
    pub const MOW: u32 = 33;
    pub const COMPLETE_QUEST: u32 = 34;
    pub const BUILDING: u32 = 35;
    pub const DOORING: u32 = 36;
    pub const ALCHEMY: u32 = 51;
    pub const SKIN_OFF: u32 = 67;
    pub const CATCH: u32 = 71;
    pub const FIBER_COLLECT: u32 = 72;
    pub const ORE_MINE: u32 = 73;
    pub const FRUIT_PICK: u32 = 76;
    pub const CROP_HARVEST: u32 = 78;
    pub const PLANT_COLLECT: u32 = 83;
    pub const REPAIR_HOUSE: u32 = 90;
    pub const MAGICAL_ENCHANT: u32 = 92;
    pub const RECOVER_ITEM: u32 = 93;
    pub const DEMOLISH: u32 = 94;
    pub const SUMMON_DOODAD_WITH_UCC: u32 = 97;
    pub const BUY_SIEGE_TICKET: u32 = 104;
    pub const SELL_BACKPACK: u32 = 105;
}

use world_interaction_type as wi;

/// The `IWorldInteraction` class of a `WorldInteractionType` value (`None`: no class, the C#
/// `Type.GetType` returns null).
pub fn interaction_class(wi_type: u32) -> Option<&'static str> {
    Some(match wi_type {
        wi::LOOTING => "Looting",
        wi::CUTDOWN => "Cutdown",
        wi::SEEDING => "Seeding",
        wi::WATERING => "Watering",
        wi::HARVEST => "Harvest",
        wi::REMOVE => "Remove",
        wi::CANCEL => "Cancel",
        wi::ERROR => "Error",
        wi::CHECK_WATER => "CheckWater",
        wi::CHECK_GROWTH => "CheckGrowth",
        wi::SPRAY => "Spray",
        wi::LINE_SPRAY => "LineSpray",
        wi::WATER_LEVEL => "WaterLevel",
        wi::DIG_MINE => "DigMine",
        wi::FEEDING => "Feeding",
        wi::USE => "Use",
        wi::BUTCHER => "Butcher",
        wi::CRAFT_START => "CraftStart",
        wi::CRAFT_ACT => "CraftAct",
        wi::DIRECT_LOOT => "DirectLoot",
        wi::HANG => "Hang",
        wi::BINDING => "Binding",
        wi::GIVE_QUEST => "GiveQuest",
        wi::SUMMON_DOODAD => "SummonDoodad",
        wi::COMPLETE_QUEST => "CompleteQuest",
        wi::DOORING => "Dooring",
        wi::ALCHEMY => "Alchemy",
        wi::SKIN_OFF => "SkinOff",
        wi::CATCH => "Catch",
        wi::FIBER_COLLECT => "FiberCollect",
        wi::ORE_MINE => "OreMine",
        wi::FRUIT_PICK => "FruitPick",
        wi::CROP_HARVEST => "CropHarvest",
        wi::PLANT_COLLECT => "PlantCollect",
        wi::REPAIR_HOUSE => "RepairHouse",
        wi::MAGICAL_ENCHANT => "MagicalEnchant",
        wi::RECOVER_ITEM => "RecoverItem",
        wi::DEMOLISH => "Demolish",
        wi::SUMMON_DOODAD_WITH_UCC => "SummonDoodadWithUcc",
        wi::BUY_SIEGE_TICKET => "BuySiegeTicket",
        wi::SELL_BACKPACK => "SellBackpack",
        _ => return None,
    })
}

/// The `SkillCaster` / `SkillCastTarget` details only `MagicalEnchant` reads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InteractionCasts {
    /// `casterType is SkillItem` -> `ItemTemplateId`.
    pub caster_item_template_id: Option<u32>,
    /// `targetType is SkillCastItemTarget` -> `Id`.
    pub target_item_id: Option<u64>,
}

/// `SCVegetationCutdowningPacket(unitObjId, doodadObjId)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCVegetationCutdowningPacket {
    pub unit_obj_id: u32,
    pub doodad_obj_id: u32,
}
packet_def!(
    SCVegetationCutdowningPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCVegetationCutdowningPacket
);
impl Marshal for SCVegetationCutdowningPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.unit_obj_id).write_bc(self.doodad_obj_id);
    }
}

/// `SCHungPacket(unitObjId, targetObjId)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SCHungPacket {
    pub unit_obj_id: u32,
    pub target_obj_id: u32,
}
packet_def!(
    SCHungPacket,
    level = LEVEL_ENCRYPTED,
    opcode = sc::SCHungPacket
);
impl Marshal for SCHungPacket {
    fn write(&self, s: &mut PacketStream) {
        s.write_bc(self.unit_obj_id).write_bc(self.target_obj_id);
    }
}

/// `InteractionEffect.Apply`'s class lookup + `IWorldInteraction.Execute(caster, casterType,
/// target, targetType, skillId, doodadId, objectFunc)`. Returns `false` when the type has no
/// class (nothing executed).
pub fn execute_interaction(
    server: &GameServer,
    wi_type: u32,
    caster: &WorldObject,
    target: Option<&WorldObject>,
    skill_id: u32,
    doodad_id: u32,
    func: Option<&FuncTemplate>,
) -> bool {
    execute_interaction_with(
        server,
        wi_type,
        caster,
        target,
        skill_id,
        doodad_id,
        func,
        InteractionCasts::default(),
    )
}

/// [`execute_interaction`] with the caster / target cast details (`MagicalEnchant`).
#[allow(clippy::too_many_arguments)]
pub fn execute_interaction_with(
    server: &GameServer,
    wi_type: u32,
    caster: &WorldObject,
    target: Option<&WorldObject>,
    skill_id: u32,
    doodad_id: u32,
    _func: Option<&FuncTemplate>,
    casts: InteractionCasts,
) -> bool {
    let Some(class) = interaction_class(wi_type) else {
        return false;
    };
    // Every direct world-interaction caller (e.g. the CSLootOpenBag recover-item path) goes
    // through here; the shared 334 check keeps the same rule as the skill Interaction effect.
    if crate::systems::skills::glider::refuse_interaction(server, caster) {
        return false;
    }
    let target_doodad = target.and_then(WorldObject::as_doodad);
    if let Some(doodad) = target_doodad {
        if let Some(world) = server.world.world_of(&WorldObject::from(doodad)) {
            if phase::refuse_blocked_child_doodad(server, &world, doodad, Some(caster)) {
                return false;
            }
        }
    }
    match wi_type {
        wi::CHECK_GROWTH => check_growth(server, caster, target_doodad, skill_id),
        wi::CROP_HARVEST => crop_harvest(server, caster, target_doodad, skill_id),
        wi::CUTDOWN => {
            if let Some(d) = target_doodad {
                use_doodad(server, d, caster, skill_id);
                if let Some(world) = server.world.world_of(caster) {
                    let packet = SCVegetationCutdowningPacket {
                        unit_obj_id: caster.obj_id(),
                        doodad_obj_id: d.obj_id,
                    };
                    crate::world::broadcast(&world, caster, &packet, true);
                }
            }
        }
        wi::DEMOLISH => {
            if let (Some(house), Some(player)) =
                (target.and_then(WorldObject::as_house), caster.as_player())
            {
                // Verify the owner session is still live in the world before demolishing (`#191`).
                let session_live = server
                    .world
                    .character_by_obj_id(player.obj_id)
                    .is_some_and(|live| std::sync::Arc::ptr_eq(&live, player));
                if session_live {
                    economy(server).demolish_house(server, player, house);
                }
            }
        }
        wi::HANG => hang(server, caster, target, skill_id),
        wi::MAGICAL_ENCHANT => {
            if let (Some(player), Some(target_item), Some(rune)) = (
                caster.as_player(),
                casts.target_item_id,
                casts.caster_item_template_id,
            ) {
                economy(server).magical_enchant(server, player, target_item, rune);
            }
        }
        wi::RECOVER_ITEM => recover_item(server, caster, target_doodad, skill_id),
        wi::SUMMON_DOODAD => summon_doodad(server, caster, target, doodad_id, skill_id),
        wi::USE => {
            tracing::debug!("World interaction SkillID: {skill_id}");
            if let Some(d) = target_doodad {
                use_doodad(server, d, caster, skill_id);
            }
            // TODO (C#): ID=21902, View Fish Finder (commented out in C#).
        }
        // Every other class: `if (target is Doodad doodad) doodad.Use(caster, skillId);`
        _ => {
            if let Some(d) = target_doodad {
                use_doodad(server, d, caster, skill_id);
            }
        }
    }
    tracing::trace!("World interaction {class} executed");
    true
}

/// `doodad.Use(caster, skillId)`.
fn use_doodad(server: &GameServer, doodad: &DoodadRef, caster: &WorldObject, skill_id: u32) {
    if let Some(ctx) = DoodadCtx::of(server, doodad) {
        phase::use_doodad(&ctx, Some(caster), skill_id, 0);
    }
}

/// `DoodadFunc.Use(caster, owner, skillId)` (`nextPhase` defaults to 0).
fn use_doodad_func(
    ctx: &DoodadCtx<'_>,
    func: &super::templates::DoodadFunc,
    caster: &WorldObject,
    skill_id: u32,
) {
    if let Some(t) = ctx.data().func_template(func.func_id, &func.func_type) {
        super::funcs::use_func(t, ctx, Some(caster), skill_id, 0);
    }
}

/// `CheckGrowth.Execute`.
fn check_growth(
    server: &GameServer,
    caster: &WorldObject,
    doodad: Option<&DoodadRef>,
    skill_id: u32,
) {
    // TODO (C#): Verification Needed
    let Some(doodad) = doodad else {
        return;
    };
    let Some(ctx) = DoodadCtx::of(server, doodad) else {
        return;
    };
    let group = doodad.data().func_group_id;
    let Some(func) = ctx.data().func_for_skill(group, skill_id).cloned() else {
        return;
    };
    // `CheckGrowth` calls the template directly, so it needs the same `perm` gate as
    // `Doodad.Use` (the 1.2 client filters the row in `FUN_393b3300`).
    if let Some(player) = caster.as_player() {
        if phase::refuse_func_permission(&ctx, player, &func) {
            return;
        }
    }
    let grp = func.group_id;
    use_doodad_func(&ctx, &func, caster, skill_id);
    let group = doodad.data().func_group_id;
    let Some(next) = ctx.data().func_for_skill(group, skill_id).cloned() else {
        return;
    };
    if i64::from(next.next_phase) == i64::from(grp) || next.next_phase == -1 {
        return;
    }
    if let Some(player) = caster.as_player() {
        if phase::refuse_func_permission(&ctx, player, &next) {
            return;
        }
    }
    use_doodad_func(&ctx, &next, caster, skill_id);
}

/// `CropHarvest.Execute`.
fn crop_harvest(
    server: &GameServer,
    caster: &WorldObject,
    doodad: Option<&DoodadRef>,
    skill_id: u32,
) {
    let Some(doodad) = doodad else {
        return;
    };
    if let Some(world) = server.world.world_of(&WorldObject::from(doodad)) {
        let pos = world.world_pos_rot(&WorldObject::from(doodad));
        if public_farm::in_public_farm(server, &world, (pos.x, pos.y, pos.z)) {
            let owner_id = doodad.data().owner_id;
            if public_farm::is_protected_by_public_farm(server, doodad, now_ms()) && owner_id != 0 {
                if let Some(character) = caster.as_player() {
                    let (id, name) = {
                        let c = character.data();
                        (c.id, c.unit.name.clone())
                    };
                    if owner_id != id {
                        send_error(character, err::CANNOT_HARVEST_YET);
                        tracing::debug!(
                            "This should never happen character {name} attempted to bypass harvest protection (clienthacks?)"
                        );
                        skills_hook(server).cancel_skill(server, character);
                        return;
                    }
                }
            }
        }
    }
    use_doodad(server, doodad, caster, skill_id);
}

/// `Hang.Execute`.
fn hang(server: &GameServer, caster: &WorldObject, target: Option<&WorldObject>, skill_id: u32) {
    let (Some(target), Some(_)) = (target, caster.as_player()) else {
        return;
    };
    if let Some(world) = server.world.world_of(caster) {
        // character.Transform.StickyParent = target.Transform
        world.set_sticky_parent(caster, Some(target));
        let packet = SCHungPacket {
            unit_obj_id: caster.obj_id(),
            target_obj_id: target.obj_id(),
        };
        crate::world::broadcast(&world, caster, &packet, false);
    }
    if let Some(d) = target.as_doodad() {
        use_doodad(server, d, caster, skill_id);
    }
}

/// `Doodad.AllowRemoval()` (`DoodadCoffer`: the container must be empty too): no persistent
/// doodad is stacked on top of it.
pub fn doodad_allow_removal(server: &GameServer, doodad: &DoodadRef) -> bool {
    if !coffer::coffer_is_empty(server, doodad) {
        return false;
    }
    let instance = doodad.data().transform.instance_id;
    !doodad
        .core()
        .children()
        .iter()
        .filter_map(WorldObject::as_doodad)
        .any(|child| {
            let (persistent, parent, child_instance) = {
                let d = child.data();
                (
                    d.is_persistent && !d.phase.deleted,
                    d.transform.parent_obj_id,
                    d.transform.instance_id,
                )
            };
            persistent
                && parent == doodad.obj_id
                && child_instance == instance
                && server
                    .world
                    .world(instance)
                    .and_then(|world| world.doodad(child.obj_id))
                    .is_some_and(|live| std::sync::Arc::ptr_eq(&live, child))
        })
}

/// `RecoverItem.Execute`.
fn recover_item(
    server: &GameServer,
    caster: &WorldObject,
    doodad: Option<&DoodadRef>,
    skill_id: u32,
) {
    // `((Character)caster)` throws for other units.
    let Some(player) = caster.as_player() else {
        return;
    };
    // check if you are equipped with a backpack or glider
    let has_back_pack = !economy(server).can_replace_glider_in_backpack_slot(server, player);
    if let Some(doodad) = doodad {
        if doodad_allow_removal(server, doodad) && !has_back_pack {
            if let Some(ctx) = DoodadCtx::of(server, doodad) {
                let group = doodad.data().func_group_id;
                // Check if the phase contains a DoodadFuncRecoverItem func
                for func in ctx.data().funcs_for_group(group) {
                    let Some(t) = ctx.data().func_template(func.func_id, &func.func_type) else {
                        continue;
                    };
                    if matches!(t, FuncTemplate::RecoverItem(_)) {
                        // The recover branch (`CSLootOpenBag` / `RecoverItem`) calls the
                        // template directly; apply the row's `perm` like `Doodad.Use` does.
                        if phase::refuse_func_permission(&ctx, player, func) {
                            return;
                        }
                        // Re-verify housing furniture ownership and item metadata after the cast
                        // completes for implicit default furniture recovery (`func.skill_id != 11361`, `#240`).
                        if skill_id == 11361
                            && func.skill_id != 11361
                            && doodad.data().owner_type
                                == crate::models::doodad::doodad_owner_type::HOUSING
                        {
                            let (item_id, item_template_id) = {
                                let d = doodad.data();
                                (d.item_id, d.item_template_id)
                            };
                            let owner_ok =
                                super::permission::owner_character_id(server, &ctx.world, doodad)
                                    == Some(player.character_id);
                            if !owner_ok || item_id == 0 || item_template_id == 0 {
                                send_error_unit(caster, err::FAILED_TO_USE_ITEM);
                                skills_hook(server).interrupt_skills(server, caster);
                                return;
                            }
                        }
                        super::funcs::use_func(t, &ctx, Some(caster), skill_id, 0);
                        // Only a successful recovery clears the source item references.
                        // Keep the furniture when its owner denies access or the bag is full.
                        if doodad.data().phase.to_next_phase {
                            manager::delete(server, &ctx.world, doodad);
                        } else {
                            skills_hook(server).interrupt_skills(server, caster);
                        }
                        return;
                    }
                }
            }
        }
    }
    // Something wasn't found or is invalid, so cancel whatever we're doing
    send_error_unit(caster, err::FAILED_TO_USE_ITEM);
    skills_hook(server).interrupt_skills(server, caster);
}

/// A skill-summoned doodad inherits its summoner's faction (or the template's explicit
/// non-zero faction when `use_creator_faction` is false). Without it, a clout phase that later
/// falls back to the doodad itself has a null faction, which relation checks treat as hostile
/// to every nearby unit (e.g. a tombstone's Chained Souls spawning from friendly NPCs).
fn assign_summoned_faction(server: &GameServer, doodad: &DoodadRef, caster: &WorldObject) {
    let template_id = doodad.data().template_id;
    let Some(template) = server.game_data.systems.npcs.doodad.template(template_id) else {
        return;
    };
    let faction_id = if template.use_creator_faction || template.faction_id == 0 {
        caster.with_base_unit(|unit| unit.faction_id())
    } else {
        server
            .game_data
            .factions
            .get(template.faction_id)
            .map_or(0, |faction| faction.id)
    };
    doodad.data().faction_id = faction_id;
}

/// `SummonDoodad.Execute`.
fn summon_doodad(
    server: &GameServer,
    caster: &WorldObject,
    target: Option<&WorldObject>,
    doodad_id: u32,
    skill_id: u32,
) {
    let Some(world) = server.world.world_of(caster) else {
        return;
    };
    // `target.Transform.CloneDetached(doodad)` (null target: NullReferenceException).
    let Some(target) = target else {
        return;
    };
    if doodad_id == encounters::POWDER_KEG_DOODAD {
        summon_doodad_at_with_skill(
            server,
            caster,
            &crate::systems::skills::geometry::pos_unit_from(
                server,
                &crate::systems::skills::geometry::Target::Obj(target.clone()),
            ),
            doodad_id,
            skill_id,
        );
        return;
    }
    let Some(doodad) = manager::create(server, &world, 0, doodad_id, Some(caster), true) else {
        return;
    };
    assign_summoned_faction(server, &doodad, caster);
    if skill_id != 0 {
        doodad.data().source_skill_id = skill_id;
    }
    let mut t = target.transform();
    let p = world.world_pos_rot(target);
    t.parent_obj_id = 0;
    t.set_position(p.x, p.y, p.z, p.rot_x, p.rot_y, p.rot_z);
    doodad.data().transform = t;
    phase::init_doodad(&DoodadCtx::new(server, world.clone(), doodad.clone()));
    manager::spawn(server, &world, &doodad);
}

/// `SummonDoodad.Execute` for a position target: the C# skill code passes a fake `BaseUnit`
/// carrying the cast position's transform, which is cloned onto the doodad.
pub fn summon_doodad_at(server: &GameServer, caster: &WorldObject, pos: &PosUnit, doodad_id: u32) {
    summon_doodad_at_with_skill(server, caster, pos, doodad_id, 0);
}

/// [`summon_doodad_at`] with the skill that summoned the doodad (`Doodad.SourceSkillId`).
pub(crate) fn summon_doodad_at_with_skill(
    server: &GameServer,
    caster: &WorldObject,
    pos: &PosUnit,
    doodad_id: u32,
    skill_id: u32,
) {
    let Some(world) = server.world.world_of(caster) else {
        return;
    };
    // The powder keg is a worn pack. Its plot's Bag reagent effect cannot take it.
    let _operation = (doodad_id == 5951).then(|| server.systems.economy.operation_scope());
    let keg = if doodad_id == 5951 {
        let Some(player) = caster.as_player() else {
            return;
        };
        let Some(item_id) = equipped_powder_keg(player) else {
            send_error(player, err::BAG_INVALID_ITEM);
            return;
        };
        Some((player, item_id))
    } else {
        None
    };
    let Some(doodad) = manager::create(server, &world, 0, doodad_id, Some(caster), true) else {
        return;
    };
    assign_summoned_faction(server, &doodad, caster);
    if skill_id != 0 {
        doodad.data().source_skill_id = skill_id;
    }
    if let Some((player, item_id)) = keg {
        if !economy(server).remove_equipment_item(
            server,
            player,
            crate::models::item_task::task_type::DROP_BACKPACK,
            item_id,
        ) {
            manager::delete(server, &world, &doodad);
            server.ids.object.release_id(doodad.obj_id);
            return;
        }
    }
    // `target.Transform.CloneDetached(doodad)`: zone / instance of the position, no parent.
    let z = if doodad_id == crate::systems::npcs::red_dragon::CHAIN_SCALE
        && (crate::systems::npcs::red_dragon::is_boss(caster)
            || caster.as_gimmick().is_some_and(|g| {
                g.data().unit.template_id == crate::systems::npcs::red_dragon::SCALE_GIMMICK
            })) {
        crate::systems::npcs::red_dragon::surface_height(
            server, &world, pos.pos.x, pos.pos.y, pos.pos.z,
        )
        .unwrap_or(pos.pos.z)
    } else {
        pos.pos.z
    };
    let mut t = doodad.data().transform;
    t.instance_id = pos.instance_id;
    t.zone_id = pos.zone_id;
    t.parent_obj_id = 0;
    t.set_position(
        pos.pos.x,
        pos.pos.y,
        z,
        pos.pos.rot_x,
        pos.pos.rot_y,
        pos.pos.rot_z,
    );
    doodad.data().transform = t;
    phase::init_doodad(&DoodadCtx::new(server, world.clone(), doodad.clone()));
    manager::spawn(server, &world, &doodad);
}

/// The native Treant plot targets a position generated near the selected enemy; snap the
/// summoned tree doodad onto ground height so it does not float or sink.
pub(in crate::systems::npcs) fn summon_treant_tree(
    server: &GameServer,
    caster: &WorldObject,
    target: &Target,
) {
    let Some(world) = server.world.world_of(caster) else {
        return;
    };
    let pos = crate::systems::skills::geometry::world_pos(server, target);
    let geo = crate::systems::ai::geodata::geo_data_height(
        server,
        caster,
        Vec3::new(pos.x, pos.y, pos.z),
    );
    let ground = if geo != 0.0 && geo.is_finite() {
        geo
    } else {
        server
            .systems
            .npcs
            .heightmaps
            .get()
            .and_then(|heights| heights.world_height(world.template.id, pos.x, pos.y).ok())
            .filter(|height| height.is_finite())
            .unwrap_or(pos.z)
    };
    let Some(doodad) = manager::create(server, &world, 0, TREANT_TREE, Some(caster), true) else {
        return;
    };
    let mut transform = caster.transform();
    transform.parent_obj_id = 0;
    transform.zone_id = server
        .game_data
        .worlds
        .get_zone_id(Some(&world.template), pos.x, pos.y);
    transform.set_position(pos.x, pos.y, ground, pos.rot_x, pos.rot_y, pos.rot_z);
    doodad.data().transform = transform;
    phase::init_doodad(&DoodadCtx::new(server, world.clone(), doodad.clone()));
    manager::spawn(server, &world, &doodad);
}

pub(crate) fn equipped_powder_keg(player: &crate::world::PlayerRef) -> Option<u64> {
    let equipment = player.data().inventory.equipment().clone();
    let equipment = equipment
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    equipment
        .get_item_by_slot(crate::models::container::equip_slot::BACKPACK)
        .filter(|item| item.template_id == encounters::POWDER_KEG_ITEM)
        .map(|item| item.id)
}
