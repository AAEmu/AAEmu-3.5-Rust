//! Skill effects owned by the vehicles subsystem (routed through the `NpcSkillHooks` wrapper):
//! `RepairSlaveEffect`, the shipyard branches of `CraftEffect`, and the backpack drop of a
//! destroyed vehicle (`Slave.DestroyAttachedItems`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use rand::Rng;

use crate::models::item::ItemClass;
use crate::models::unit::BaseUnitType;
use crate::server::GameServer;
use crate::systems::npcs::area_trigger::world_interaction_group;
use crate::systems::skills::data::{EffectKind, EffectTemplate};
use crate::systems::skills::effects::EffectArgs;
use crate::systems::skills::types::{CastAction, SkillCastTarget};
use crate::world::{DoodadRef, WorldInstance, WorldObject};

use super::packets::{item_task_type, SCItemTaskSuccessPacket};
use super::{error, shipyards};

/// One-time reports for the slave `SpawnEffect` fields whose 1.2 meaning is UNKNOWN.
static POS_DIR_LOGGED: AtomicBool = AtomicBool::new(false);
static ORI_DIR_LOGGED: AtomicBool = AtomicBool::new(false);
static MATE_STATE_LOGGED: AtomicBool = AtomicBool::new(false);

/// Handles the effects of this subsystem; `false` = not ours.
pub fn apply_effect(
    server: &GameServer,
    kind: EffectKind,
    template: &EffectTemplate,
    args: &EffectArgs<'_>,
) -> bool {
    match (kind, template) {
        (EffectKind::RepairSlaveEffect, EffectTemplate::RepairSlave { id, health, mana }) => {
            repair_slave(server, *id, *health, *mana, args);
            true
        }
        (
            EffectKind::CraftEffect,
            EffectTemplate::Craft {
                world_interaction, ..
            },
        ) => craft_on_shipyard(server, *world_interaction, args),
        (EffectKind::SpawnEffect, EffectTemplate::Spawn(t))
            if t.owner_type_id == BaseUnitType::Slave as u32 =>
        {
            spawn_effect_slave(server, t, args);
            true
        }
        // `case BaseUnitType.Mate: break;`
        (EffectKind::SpawnEffect, EffectTemplate::Spawn(t))
            if t.owner_type_id == BaseUnitType::Mate as u32 =>
        {
            true
        }
        _ => false,
    }
}

/// The `BaseUnitType.Slave` branch of `SpawnEffect.Apply` (e.g. Mirage test vehicles): a slave
/// without an owner in front of the caster, despawned after 500 s
/// (`ForceDismountAndDespawn(slave, 500000)`).
fn spawn_effect_slave(
    server: &GameServer,
    t: &crate::systems::skills::data::effects::SpawnEffect,
    args: &EffectArgs<'_>,
) {
    tracing::trace!(
        "SpawnEffect: OwnerTypeId={}, SubType={}, UseSummonerFaction={}, LifeTime={}",
        t.owner_type_id,
        t.sub_type,
        t.use_summoner_faction,
        t.life_time
    );
    let Some(player) = args
        .caster
        .as_ref()
        .and_then(WorldObject::as_player)
        .cloned()
    else {
        return;
    };
    let me = WorldObject::from(&player);
    let Some(world) = super::world_of(server, &me) else {
        return;
    };
    if !MATE_STATE_LOGGED.swap(true, Ordering::Relaxed) {
        tracing::debug!(
            "SpawnEffect: MateStateId {} has no evidenced slave meaning; ignored",
            t.mate_state_id
        );
    }
    let caster_pos = world.world_pos_rot(&me);
    let target = args.target.as_obj().cloned();
    let target_pos = target.as_ref().map(|o| world.world_pos_rot(o));
    // dir id 1 = relative to the effect target, 2 = relative to the caster. A position target
    // has no object, so id 1 falls back to the caster as the NPC branch of `SpawnEffect` does.
    // Every 1.2 slave row uses pos dir 1/2 and ori dir 1/2/3; the other dirs keep the C#
    // caster-relative behaviour and are reported once.
    if !matches!(t.pos_dir_id, 1 | 2) && !POS_DIR_LOGGED.swap(true, Ordering::Relaxed) {
        tracing::warn!(
            "SpawnEffect: Unhandled PosDirId {} for a slave; using the caster",
            t.pos_dir_id
        );
    }
    if !matches!(t.ori_dir_id, 1 | 2) && !ORI_DIR_LOGGED.swap(true, Ordering::Relaxed) {
        tracing::warn!(
            "SpawnEffect: Unhandled OriDirId {} for a slave; using the caster",
            t.ori_dir_id
        );
    }
    let rel = |id: u32| match id {
        1 => target_pos.as_ref().unwrap_or(&caster_pos),
        2 => &caster_pos,
        _ => &caster_pos,
    };
    let p = *rel(t.pos_dir_id);
    let o = *rel(t.ori_dir_id);
    let mut transform = crate::models::transform::Transform {
        instance_id: world.id,
        zone_id: player.data().unit.transform.zone_id,
        ..Default::default()
    };
    // `#105`: preserve a zero distance for Mirage/display spawns (`pos_dir_id == 1 &&
    // ori_dir_id == 3`) so display vehicles spawn exactly on their anchor, and keep single
    // roll/pitch. Other spawns use the C# roll (2..3 m fallback when a distance bound is 0).
    let (angle, rolled_distance) = t.roll_placement();
    let is_display_spawn = t.pos_dir_id == 1 && t.ori_dir_id == 3;
    let distance = if is_display_spawn && t.pos_distance_min == 0.0 && t.pos_distance_max == 0.0 {
        0.0
    } else {
        rolled_distance
    };
    if matches!(t.pos_dir_id, 1 | 2) {
        // The position is relative to the relative unit's facing (`rel.rot_z + angle`), as the
        // C# slave branch moved along the caster's rotation; the NPC branch's absolute `PosAngle`
        // does not apply to a slave spawn.
        transform.set_position(
            p.x,
            p.y,
            p.z,
            o.rot_x,
            o.rot_y,
            o.rot_z + crate::systems::skills::effects::special::movement::deg_to_rad(angle),
        );
        super::slaves::add_distance_to_front(&mut transform, distance);
        transform.rot_z =
            o.rot_z + crate::systems::skills::effects::special::movement::deg_to_rad(t.ori_angle);
    } else {
        transform.set_position(p.x, p.y, p.z, o.rot_x, o.rot_y, o.rot_z);
        super::slaves::add_distance_to_front(&mut transform, distance);
        transform.rot_z +=
            crate::systems::skills::effects::special::movement::deg_to_rad(t.ori_angle);
    }
    let slave = super::slaves::create_core(
        server,
        &world,
        None,
        None,
        t.sub_type,
        None,
        true,
        Some(transform),
        None,
    );
    if slave.is_none()
        && server
            .game_data
            .systems
            .vehicles
            .slave_template(t.sub_type)
            .is_none()
    {
        tracing::info!("SpawnEffect: SubType={} not found...", t.sub_type);
    }
    super::force_dismount_and_despawn_test_slave(server, &player, slave.as_ref(), 500_000);
}

/// `RepairSlaveEffect.Apply` (`#144`): requires a destroyed, previously-summoned `SummonSlave`
/// item in the caster's Bag (`INVENTORY`), restores `hp`/`mp` and owner authority in `slaves`,
/// clears `slave_is_destroyed`, and starts the 600-second repair cooldown.
pub fn repair_slave(
    server: &GameServer,
    effect_id: u32,
    health: i32,
    mana: i32,
    args: &EffectArgs<'_>,
) {
    let SkillCastTarget::Item { obj_id, id, .. } = args.target_caster else {
        tracing::debug!("RepairSlaveEffect target is not a SkillCastItemTarget");
        return;
    };
    let Some(target_player) = args.caster.as_ref().and_then(WorldObject::as_player) else {
        return;
    };
    if obj_id != target_player.obj_id {
        error(target_player, error::ITEM_FAILED_REPAIR);
        return;
    }
    use crate::systems::economy::inventory::{Inv, ItemTxn};
    let _txn = ItemTxn::begin(server);
    let bag = Inv::of(target_player).bag();
    let item = bag
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_item_by_id(id)
        .cloned();
    let Some(item) = item.filter(|i| {
        i.class == ItemClass::SummonSlave
            && i.owner_id == u64::from(target_player.character_id)
            && i.details.slave_db_id != 0
            && i.details.slave_is_destroyed != 0
    }) else {
        error(target_player, error::ITEM_FAILED_REPAIR);
        return;
    };
    if health <= 0 || mana < 0 || server.systems.economy.trade.is_item_reserved(item.id) {
        error(target_player, error::ITEM_FAILED_REPAIR);
        return;
    }
    let slave_id = match server
        .game_data
        .items
        .template(item.template_id)
        .map(|t| &t.kind)
    {
        Some(crate::data::items::TemplateKind::SummonSlave { slave_id }) => *slave_id,
        _ => {
            error(target_player, error::ITEM_FAILED_REPAIR);
            return;
        }
    };
    if !server
        .game_data
        .systems
        .vehicles
        .has_repair_effect_id(slave_id, effect_id)
    {
        error(target_player, error::ITEM_FAILED_REPAIR);
        tracing::debug!(
            "{} tried to use the wrong repair item {} (template: {} for slave type {slave_id}",
            target_player.data().unit.name,
            item.id,
            item.template_id
        );
        return;
    }
    let now = chrono::Utc::now().timestamp();
    let task = bag
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_item_by_id_mut(id)
        .map(|i| {
            i.details.slave_is_destroyed = 0;
            // RepairStartTime setter (a set time also clears IsDestroyed)
            i.details.slave_repair_start_time = now;
            i.dirty = true;
            super::packets::item_update(i)
        });
    super::slaves::persist_repaired_slave(
        server,
        item.details.slave_db_id,
        item.id,
        slave_id,
        target_player.character_id,
        health,
        mana,
    );
    if let Some(task) = task {
        target_player.send(SCItemTaskSuccessPacket {
            action: item_task_type::REPAIR_SLAVES,
            tasks: vec![task],
            force_remove: Vec::new(),
        });
    }
    tracing::debug!(
        "{} repaired slave {} on item {}",
        target_player.data().unit.name,
        item.details.slave_db_id,
        item.id
    );
}

/// The shipyard branches of `CraftEffect.Apply` (`WorldInteractionGroup.Craft` on a shipyard
/// target, and the "no wi group" completion). `false` = not a shipyard target (economy).
fn craft_on_shipyard(server: &GameServer, world_interaction: u32, args: &EffectArgs<'_>) -> bool {
    let Some(character) = args
        .caster
        .as_ref()
        .and_then(WorldObject::as_player)
        .cloned()
    else {
        return false;
    };
    let Some(shipyard) = args
        .target
        .as_obj()
        .and_then(WorldObject::as_shipyard)
        .cloned()
    else {
        return false;
    };
    tracing::debug!("CraftEffect, {world_interaction}");
    let wi_group = server
        .game_data
        .systems
        .npcs
        .area_trigger
        .get_world_interaction_group(world_interaction);
    let used_skill = match args.cast {
        CastAction::Skill { skill_id, .. } => skill_id,
        _ => 0,
    };
    match wi_group {
        Some(world_interaction_group::CRAFT) => {
            let _items = server.systems.economy.operation_scope();
            let step = shipyards::current_step_template(server, &shipyard);
            if step == Some(used_skill) {
                shipyards::finish_build_action(server, &character, &shipyard);
            } else {
                tracing::debug!(
                    shipyard = shipyard.obj_id,
                    used_skill,
                    ?step,
                    "Shipyard build step is no longer available"
                );
                if let Some(s) = args.source.skill() {
                    s.state().cancelled = true;
                }
                return true;
            }
        }
        Some(world_interaction_group::COLLECT) => {}
        Some(world_interaction_group::BUILDING) => {
            // `Building when target is House`: not a house -> default branch.
            default_branch(
                server,
                &character,
                &shipyard,
                world_interaction,
                wi_group,
                used_skill,
            );
        }
        _ => default_branch(
            server,
            &character,
            &shipyard,
            world_interaction,
            wi_group,
            used_skill,
        ),
    }
    let tpl = shipyard.data().unit.template_id;
    crate::systems::quests::events::on_world_interaction(
        server,
        &character,
        &character,
        tpl,
        world_interaction as i32,
        0,
    );
    true
}

fn default_branch(
    server: &GameServer,
    character: &crate::world::PlayerRef,
    shipyard: &crate::world::ShipyardRef,
    world_interaction: u32,
    wi_group: Option<u32>,
    used_skill: u32,
) {
    tracing::debug!("Shipyard CraftEffect, {world_interaction}, wi group {wi_group:?}");
    if used_skill != 0 && used_skill != shipyards::LAUNCH_SKILL_ID {
        return;
    }
    let (owner_id, owner_name, caster_name) = {
        let s = shipyard.data();
        (
            s.data.kind2,
            s.data.owner_name.clone(),
            character.data().unit.name.clone(),
        )
    };
    let is_owner = if owner_id != 0 {
        owner_id == character.character_id
    } else {
        owner_name == caster_name
    };
    if is_owner {
        shipyards::shipyard_completed_task(server, shipyard);
    } else {
        error(character, error::NO_PERMISSION_TO_LOOT);
    }
}

/// The backpack part of `Slave.DestroyAttachedItems`: a backpack carried by a vehicle doodad
/// is dropped as its `PutDownBackpackEffect` doodad near the vehicle doodad, and the carrying
/// doodad is reset through its `DoodadFuncRecoverItem` phase.
pub fn drop_carried_backpack(
    server: &GameServer,
    world: &Arc<WorldInstance>,
    doodad: &DoodadRef,
    item_id: u64,
) {
    let Some(item) = server.items.item_by_id(item_id) else {
        return;
    };
    if item.class != ItemClass::Backpack {
        return;
    }
    let Some((use_skill_id, _)) = server
        .systems
        .skills
        .ext
        .items()
        .item_use_skill(server, item.template_id)
    else {
        return;
    };
    let skills = &server.game_data.systems.skills;
    let Some(skill) = skills.skill(use_skill_id).cloned() else {
        tracing::error!("Backpack skill {use_skill_id} missing (NullReferenceException)");
        return;
    };
    for e in &skill.effects {
        let Some((kind, id)) = e.template else {
            continue;
        };
        let Some(EffectTemplate::PutDownBackpack {
            backpack_doodad_id, ..
        }) = skills.effect(kind, id)
        else {
            continue;
        };
        let Some(new_doodad) = crate::systems::npcs::doodad::manager::create(
            server,
            world,
            0,
            *backpack_doodad_id,
            None,
            true,
        ) else {
            tracing::warn!(
                "Dropped Doodad {backpack_doodad_id}, from BackpackDoodadId could not be created"
            );
            break;
        };
        let pos = world.world_pos_rot(&WorldObject::from(doodad));
        let mut rng = rand::thread_rng();
        let (x, y) = (
            pos.x + rng.gen::<f32>() * 2.0 - 1.0,
            pos.y + rng.gen::<f32>() * 2.0 - 1.0,
        );
        // the ground under the drop point (collision service: static + terrain)
        let floor =
            crate::systems::ai::collision::ground_height_or(server, world.id, x, y, pos.z, || {
                crate::systems::npcs::heightmap::world_height(server, world, x, y).unwrap_or(0.0)
            });
        let surface = super::ship_physics::water_surface(server, world, [x, y, pos.z]);
        let depth = surface - floor;
        let z = if depth < 30.0 {
            floor
        } else {
            floor.max(surface)
        };
        {
            let mut d = new_doodad.data();
            d.is_persistent = true;
            d.transform.instance_id = world.id;
            d.transform
                .set_position(x, y, z, pos.rot_x, pos.rot_y, pos.rot_z);
            d.attach_point = 0;
            d.item_id = item.id;
            d.item_template_id = item.template_id;
            d.ucc_id = item.ucc_id;
            d.scale = 1.0;
            d.plant_time = chrono::Utc::now().timestamp();
            d.faction_id = crate::data::world_data::factions::FRIENDLY;
        }
        crate::systems::npcs::doodad::manager::init_doodad(server, world, &new_doodad);
        crate::systems::npcs::doodad::manager::spawn(server, world, &new_doodad);
        crate::systems::npcs::doodad::db::save(server, &new_doodad);
        let func_group = {
            let mut d = doodad.data();
            d.item_template_id = 0;
            d.item_id = 0;
            d.func_group_id
        };
        let next = server
            .game_data
            .systems
            .npcs
            .doodad
            .doodad_funcs(func_group)
            .iter()
            .find(|f| f.func_type == "DoodadFuncRecoverItem")
            .map(|f| f.next_phase);
        if let Some(next) = next {
            crate::systems::npcs::doodad::manager::do_change_phase(
                server, world, doodad, None, next,
            );
        }
        crate::systems::npcs::doodad::db::save(server, doodad);
    }
}
