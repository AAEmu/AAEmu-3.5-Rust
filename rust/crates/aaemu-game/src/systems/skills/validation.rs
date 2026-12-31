//! Server-side cast restrictions, checked before GCD, buffs, plots or resources change.

use crate::server::GameServer;
use crate::systems::instances::encounters::hooks as encounter_hooks;
use crate::systems::instances::encounters::registry as encounters;
use crate::world::WorldObject;

use super::geometry::{world_pos, Target};
use super::state::SkillRun;
use super::types::skill_result;
use super::unit_reqs::skill_result_for_key;
use crate::systems::economy::inventory::Inv;

/// Additional limit for effects that apply a client-chosen movement destination.
/// In 1.2 compact data, EscapeMySlave has 4 m casts (22130, 22131, 22143), and
/// MoveToGround is attached to a plot-only skill (18103).
pub(crate) fn client_movement_target_in_reach(
    origin: &crate::models::transform::PositionAndRotation,
    x: f32,
    y: f32,
    z: f32,
) -> bool {
    (x - origin.x).hypot(y - origin.y).hypot(z - origin.z) <= 60.0
}

#[cfg(test)]
#[test]
fn movement_effect_targets_are_bounded_in_three_dimensions() {
    let origin =
        crate::models::transform::PositionAndRotation::new(100.0, 200.0, 300.0, 0.0, 0.0, 0.0);
    assert!(client_movement_target_in_reach(
        &origin, 103.0, 204.0, 300.0
    ));
    assert!(!client_movement_target_in_reach(
        &origin, 103.0, 204.0, 360.0
    ));
    assert!(!client_movement_target_in_reach(
        &origin, 200.0, 200.0, 300.0
    ));
    assert!(!client_movement_target_in_reach(
        &origin,
        100.0,
        200.0,
        f32::NAN
    ));
}

/// Extra range for a doodad target, covering the distance from its origin to its edge.
pub(crate) const DOODAD_RANGE_ALLOWANCE: f64 = 15.0;
/// Extra range for a slave target (large ships are centred far from their hull edge).
const SLAVE_RANGE_ALLOWANCE: f64 = 40.0;
#[cfg(test)]
pub(super) use encounters::RED_DRAGON_EGG_SKILL;
pub(super) const PORTABLE_HARPOON_MIN_RANGE: f64 = 4.0;
pub(super) const PORTABLE_HARPOON_MAX_RANGE: f64 = 45.0;

pub(super) fn is_portable_harpoon_shot(skill_id: u32) -> bool {
    matches!(skill_id, 17737 | 17738)
}

/// How far above the source and the destination the obstacle ray is cast. This was the Rust/C#-era
/// height (`+ 1.0` at both ends); 28286101a (2026-10-27) dropped it to feet level to follow the
/// client's "unit position height", and the feet-level ray then refused casts the 1.2 client
/// allowed and sent, because it grazes ground-level terrain and clutter on gentle slopes (65
/// `skill_obstacle` refusals on terrain in one run). The exact height the 1.2 client uses is not
/// verified.
pub(crate) const OBSTACLE_RAY_HEIGHT: f32 = 1.0;

pub(crate) fn fail(key: &str) -> Result<(), (u8, u32)> {
    Err((skill_result_for_key(key), 0))
}

pub(super) const CRADLE_CHEST_SKILL: u32 = encounters::CRADLE_CHEST_SKILL;

/// Oversize Jar ritual guard (`#320`): skill `16855` (`ExamineUselessLargeJar`) consumes the
/// Oversize Jar doodad (`4285`, phase `10535`) before its paired `NpcSpawnerSpawnEffect` (`298`,
/// spawner `61949`) runs. Reject the cast with `NOT_NOW` whenever the jar is gone, changed phase,
/// or its ritual spawner is missing in the caster's world instance.
pub(super) fn is_oversize_jar_unavailable(
    server: &GameServer,
    skill: &SkillRun,
    caster: &WorldObject,
    target: &Target,
) -> bool {
    const EXAMINE_USELESS_LARGE_JAR: u32 = 16_855;
    const OVERSIZE_JAR_TEMPLATE: u32 = 4_285;
    const OVERSIZE_JAR_PHASE: u32 = 10_535;
    const RITUAL_EFFECT_ID: u32 = 298;
    const RITUAL_SPAWNER_ID: u32 = 61_949;

    if skill.id != EXAMINE_USELESS_LARGE_JAR || caster.as_player().is_none() {
        return false;
    }
    let Some(jar) = target.as_obj().and_then(WorldObject::as_doodad) else {
        return false;
    };
    let (template_id, func_group_id) = {
        let d = jar.data();
        (d.template_id, d.func_group_id)
    };
    if template_id != OVERSIZE_JAR_TEMPLATE {
        return false;
    }
    if func_group_id != OVERSIZE_JAR_PHASE {
        return true;
    }
    let Some(world) = super::geometry::world_of(server, caster) else {
        return true;
    };
    if !world
        .doodad(jar.obj_id)
        .is_some_and(|live| std::sync::Arc::ptr_eq(&live, jar))
    {
        return true;
    }
    let Some(spawns) = server.systems.npcs.spawns.get(world.id) else {
        return true;
    };
    let skills = &server.game_data.systems.skills;
    !skill.template.effects.iter().any(|effect| {
        matches!(
            effect.template,
            Some((super::data::EffectKind::NpcSpawnerSpawnEffect, id))
                if id == RITUAL_EFFECT_ID
                    && matches!(
                        skills.effect(super::data::EffectKind::NpcSpawnerSpawnEffect, id),
                        Some(super::data::EffectTemplate::NpcSpawnerSpawn(spawn))
                            if spawn.spawner_id == RITUAL_SPAWNER_ID
                                && !spawns.get_npc_spawner(spawn.spawner_id).is_empty()
                    )
        )
    })
}

/// Item-caster tags belong to the owned item's server-side template, never the wire hint.
pub(super) fn check_item_zone(
    server: &GameServer,
    caster: &WorldObject,
    source: &super::types::SkillCaster,
) -> Result<(), (u8, u32)> {
    if let (Some(player), super::types::SkillCaster::Item { item_id, .. }) =
        (caster.as_player(), source)
    {
        if let Some((template, _)) = server
            .systems
            .skills
            .ext
            .items()
            .owned_item(server, player, *item_id)
        {
            if !crate::systems::economy::inventory::item_use_zone_allowed(server, player, template)
            {
                return fail("SKILL_CANNOT_USE_HERE");
            }
        }
    }
    Ok(())
}

/// The physics collider kind of a world object (matches the keys `ai::collision` registers).
fn collision_kind(obj: &WorldObject) -> crate::systems::ai::collision::world::ObjKind {
    use crate::systems::ai::collision::world::ObjKind;
    match obj {
        WorldObject::Doodad(_) => ObjKind::Doodad,
        WorldObject::House(_) => ObjKind::House,
        WorldObject::Slave(_) | WorldObject::Shipyard(_) => ObjKind::Ship,
        WorldObject::Gimmick(_) => ObjKind::Gimmick,
        _ => ObjKind::Unit,
    }
}

/// The pre-existing `source_not_swim` probe: 0.1 m above the caster. Kept apart from the
/// client-mirrored target rule below; the client's source behaviour for a wading caster is not
/// evidenced, and the target rule (0.1 m below plus a 1 m floor) newly allowed it.
const SOURCE_WATER_PROBE_HEIGHT: f32 = 0.1;

fn source_in_water(server: &GameServer, caster: &WorldObject) -> bool {
    if caster
        .with_unit(|u| u.unit().is_under_water)
        .unwrap_or(false)
    {
        return true;
    }
    let pos = world_pos(server, &Target::Obj(caster.clone()));
    crate::systems::ai::physics::is_water(
        server,
        caster.transform().instance_id,
        super::controllers::Vec3::new(pos.x, pos.y, pos.z + SOURCE_WATER_PROBE_HEIGHT),
    )
    .is_some()
}

/// The 1.2 client's water-only target check (`FUN_390b43b0`, `x2game.dll.c:148796`) probes
/// 0.1 m below the point (`DAT_3999ccf0`), requires water there (`probe.z <= level`) and then
/// queries the floor with I3DEngine vt+0x108 `(Vec3*, float)` - likely `GetBottomLevel`, a
/// downward ray that includes statics and answers -1e9 when nothing is hit, which passes the
/// `floor <= level - 1.0` test (`DAT_3999c488`). The server approximates that floor with the
/// terrain height only, so it is more lenient around static geometry. The client aims these
/// casts at the water surface (`FUN_3942b060` / `FUN_394322f0`, `x2game.dll.c:872033` /
/// `:877530`). Not ported: with `target_fishing` (target+0x194) set, a type-8 water entity
/// with flag bit 1 (`vt+0x150 & 1`, likely a NoFishing volume) is refused with 0x23
/// (`FUN_390b43b0`, `x2game.dll.c:148821-148834`).
const WATER_PROBE_DEPTH: f32 = 0.1;
/// `FUN_390b43b0`: `floor <= waterLevel - 1.0`.
const MIN_WATER_DEPTH: f32 = 1.0;

fn target_in_water(server: &GameServer, target: &Target) -> bool {
    if target
        .as_obj()
        .and_then(|o| o.with_unit(|u| u.unit().is_under_water))
        .unwrap_or(false)
    {
        return true;
    }
    let pos = world_pos(server, target);
    let instance = match target {
        Target::Obj(obj) => obj.transform().instance_id,
        Target::Pos(pos) => pos.instance_id,
    };
    let probe = super::controllers::Vec3::new(pos.x, pos.y, pos.z - WATER_PROBE_DEPTH);
    if crate::systems::ai::physics::is_water(server, instance, probe).is_none() {
        return false;
    }
    let Some(level) =
        crate::systems::ai::collision::water_level(server, instance, probe.x, probe.y, probe.z)
    else {
        return true;
    };
    // The client compares the probe against the water level: a level below the probe is not
    // water at that point, even when `is_water` matched another overlapping volume.
    if probe.z > level {
        return false;
    }
    // The terrain floor is unknown without the collision service; the water probe alone then
    // decides, as before the client check was mirrored.
    crate::systems::ai::collision::terrain_height(server, instance, probe.x, probe.y)
        .is_none_or(|floor| floor <= level - MIN_WATER_DEPTH)
}

pub(super) fn labor_cost(
    server: &GameServer,
    skill: &SkillRun,
    player: &crate::world::PlayerRef,
) -> i32 {
    labor_cost_for_template(server, &skill.template, player)
}

fn labor_cost_for_template(
    server: &GameServer,
    template: &super::data::SkillTemplate,
    player: &crate::world::PlayerRef,
) -> i32 {
    let labor = template.consume_labor_power.max(0);
    let step = player
        .data()
        .actability
        .actabilities
        .iter()
        .find(|ability| i64::from(ability.id) == i64::from(template.actability_group_id))
        .map(|ability| ability.step);
    let cost = step.map_or(labor, |step| {
        (f64::from(labor)
            * f64::from(
                server
                    .game_data
                    .characters
                    .actability_labor_cost_multiplier(step),
            ))
        .round_ties_even() as i32
    });
    if labor > 0 {
        cost.max(1)
    } else {
        0
    }
}

pub(super) fn check_resources(
    server: &GameServer,
    skill: &SkillRun,
    caster: &WorldObject,
    source: &super::types::SkillCaster,
) -> Result<(), (u8, u32)> {
    if super::skill::mana_cost(server, skill, caster, source)
        > caster.with_unit(|u| u.unit().mp).unwrap_or(0)
    {
        return fail("skill_lack_mana");
    }
    let Some(player) = caster.as_player() else {
        return Ok(());
    };
    let cost = labor_cost(server, skill, player);
    if !player.data().can_spend_labor(cost) {
        return fail("skill_need_labor_power");
    }
    check_reagents(server, &skill.template, caster)
}

/// The `skill_reagents` requirement, checked before a cast and again when it ends. A player
/// caster without any one of the required items gets `NEED_REAGENT` with the missing item's
/// template id as the value: the 1.2 client's result handler (`FUN_39390900`, 0x24) puts an
/// item name into the text from that value.
pub(crate) fn check_reagents(
    server: &GameServer,
    template: &super::data::SkillTemplate,
    caster: &WorldObject,
) -> Result<(), (u8, u32)> {
    let Some(player) = caster.as_player() else {
        return Ok(());
    };
    let reagents = server.game_data.systems.skills.reagents_for(template.id);
    if reagents.is_empty() {
        return Ok(());
    }
    let items = server.systems.skills.ext.items();
    let enough = |reagent: &super::data::SkillItemAmount| {
        items.item_count(server, player, reagent.item_id) >= i32::from(reagent.amount)
    };
    let available = if template.first_reagent_only {
        reagents.iter().any(enough)
    } else {
        reagents.iter().all(enough)
    };
    if available {
        return Ok(());
    }
    let missing = reagents
        .iter()
        .find(|r| !enough(r))
        .map_or(0, |r| r.item_id);
    // The reagent exists but every stack of it is locked (`ItemFlag.Secure`): the 1.2 client
    // has a dedicated `SkillResult.ItemLocked` for this, instead of "need reagent".
    let locked_only = reagents
        .iter()
        .any(|r| !enough(r) && Inv::of(player).items_count(r.item_id, -1) >= i32::from(r.amount));
    if locked_only {
        return Err((skill_result::ITEM_LOCKED, missing));
    }
    Err((skill_result_for_key("skill_need_reagent"), missing))
}

/// Parity deviation (`PORTING.md`): the construction step of an unfinished house needs the
/// consume item of its step skill's effects (e.g. 1 Lumber for the Scarecrow Garden). The C#
/// consumed an effect-level item only when present and built for free otherwise; retail refuses
/// the cast with the reagent error. Every other skill keeps the soft behaviour.
pub(super) fn check_build_materials(
    server: &GameServer,
    skill: &SkillRun,
    caster: &WorldObject,
    target: &Target,
) -> Result<(), (u8, u32)> {
    let Some(player) = caster.as_player() else {
        return Ok(());
    };
    let matches_build_step = if let Some(house) = target.as_obj().and_then(WorldObject::as_house) {
        let (finished, step) = {
            let h = house.data();
            (h.current_step < 0, h.current_step)
        };
        !finished
            && crate::systems::housing::manager::template_of(server, house)
                .and_then(|t| t.build_steps.get(&step))
                .is_some_and(|s| s.skill_id == skill.id)
    } else if let Some(shipyard) = target.as_obj().and_then(WorldObject::as_shipyard) {
        crate::systems::vehicles::shipyards::current_step_template(server, shipyard)
            == Some(skill.id)
    } else {
        false
    };
    if !matches_build_step {
        return Ok(());
    }
    let items = server.systems.skills.ext.items();
    let missing = skill.template.effects.iter().any(|e| {
        e.consume_item_id != 0
            && e.consume_item_count > 0
            && items.building_material_count(server, player, e.consume_item_id)
                < e.consume_item_count
    });
    if missing {
        return fail("skill_need_reagent");
    }
    Ok(())
}

/// `ItemCapScale.CheckUse` (3.5): a skill with a `SkillItem` caster and `TargetType.Item`
/// carrying `ItemCapScale` (112) or `ItemRefurbishment` (126) requires an owned EquipItem in the
/// inventory or equipment, not in `item_cap_scale_forbids`, matching `ItemRefurbishment`'s
/// `value1` equipment type (0 any, 1 weapon, 2 armor), a matching `item_cap_scales` row for the
/// skill, and enough labor. The legacy `ItemCapScaleReset` (111) forbidden-target check is kept.
/// Runs before the cast takes resources or the source item, so the temper is kept.
pub(super) fn check_cap_scale_target(
    server: &GameServer,
    caster: &WorldObject,
    skill: &super::data::SkillTemplate,
    caster_caster: &super::types::SkillCaster,
    target_caster: &super::types::SkillCastTarget,
) -> Result<(), (u8, u32)> {
    use super::data::effects::SpecialEffect;
    use super::data::EffectTemplate;
    use super::types::{skill_result, SkillCastTarget, SkillCaster, SkillTargetType};

    if !matches!(caster_caster, SkillCaster::Item { .. }) {
        return Ok(());
    }
    let Some(player) = caster.as_player() else {
        return Ok(());
    };
    let mut cap_scale_effects: Vec<(&SpecialEffect, bool)> = Vec::new();
    let mut reset_forbidden_check = false;
    for effect in &skill.effects {
        let Some(effect_template) = effect
            .template
            .and_then(|(kind, effect_id)| server.game_data.systems.skills.effect(kind, effect_id))
        else {
            continue;
        };
        let EffectTemplate::Special(special) = effect_template else {
            continue;
        };
        match special.special_effect_type_id {
            112 => cap_scale_effects.push((special, false)),
            126 => cap_scale_effects.push((special, true)),
            111 => reset_forbidden_check = true,
            _ => {}
        }
    }
    if cap_scale_effects.is_empty() && !reset_forbidden_check {
        return Ok(());
    }
    if skill.target_type != SkillTargetType::Item as i32 {
        return Ok(());
    }
    let SkillCastTarget::Item { id, .. } = target_caster else {
        return if cap_scale_effects.is_empty() {
            Ok(())
        } else {
            Err((skill_result::INVALID_TARGET, 0))
        };
    };
    let item = Inv::of(player).item_by_id(*id);
    let inventory_or_equipment = item.as_ref().is_some_and(|item| {
        matches!(
            item.slot_type,
            crate::models::container::slot_type::INVENTORY
                | crate::models::container::slot_type::EQUIPMENT
        )
    });
    for (special, refurbishment) in cap_scale_effects {
        if !inventory_or_equipment
            || item.as_ref().is_none_or(|item| {
                !item.class.is_equip()
                    || server.game_data.items.cap_scale_forbidden(item.template_id)
            })
        {
            return Err((skill_result::INVALID_TARGET, 0));
        }
        let equipment_type = if refurbishment { special.value1 } else { 0 };
        let class_matches = match equipment_type {
            0 => true,
            1 => item
                .as_ref()
                .is_some_and(|item| item.class == crate::models::item::ItemClass::Weapon),
            2 => item
                .as_ref()
                .is_some_and(|item| item.class == crate::models::item::ItemClass::Armor),
            _ => false,
        };
        if !class_matches {
            return Err((skill_result::INVALID_TARGET, 0));
        }
        if server.game_data.items.item_cap_scale(skill.id).is_none() {
            return Err((skill_result::INVALID_TARGET, 0));
        }
        let cost = labor_cost_for_template(server, skill, player);
        if !player.data().can_spend_labor(cost) {
            return fail("skill_need_labor_power");
        }
    }
    if reset_forbidden_check
        && inventory_or_equipment
        && item
            .as_ref()
            .is_some_and(|item| server.game_data.items.cap_scale_forbidden(item.template_id))
    {
        return Err((skill_result::INVALID_TARGET, 0));
    }
    Ok(())
}

/// `Skill.Use`'s `ItemSocketing.CheckUse` for the 3.5 deterministic installation: skill
/// `OrdinarySocketingSkillId` (23728) + a Lunascale material + item target. Refuses before the
/// cast takes the source item; `ItemSocketsFull` also sends the client's error message.
pub(super) fn check_item_socketing(
    server: &GameServer,
    caster: &WorldObject,
    skill: &super::data::SkillTemplate,
    caster_caster: &super::types::SkillCaster,
    target_caster: &super::types::SkillCastTarget,
    skill_object: Option<&super::types::SkillObject>,
) -> Result<(), (u8, u32)> {
    use super::types::{skill_result, SkillCastTarget, SkillCaster, SkillObject, SkillTargetType};
    let skill_id = crate::systems::economy::item_effects::ORDINARY_SOCKETING_SKILL_ID;
    if skill.id != skill_id || skill.target_type != SkillTargetType::Item as i32 {
        return Ok(());
    }
    let SkillCaster::Item {
        item_id,
        item_template_id,
        ..
    } = *caster_caster
    else {
        return Ok(());
    };
    let Some(player) = caster.as_player() else {
        return Ok(());
    };
    if !server
        .game_data
        .systems
        .economy
        .items
        .is_deterministic_socketing_material(item_template_id)
    {
        return Ok(());
    }
    let SkillCastTarget::Item { id: target_id, .. } = *target_caster else {
        return Err((skill_result::INVALID_TARGET, 0));
    };
    if !matches!(
        skill_object,
        Some(SkillObject::ItemSocketingSupport {
            auto_use_aa_point: false,
            count: 1,
            continuous: false,
        })
    ) {
        return Err((skill_result::INVALID_TARGET, 0));
    }
    match crate::systems::economy::item_effects::deterministic_socketing_check(
        server, player, item_id, target_id,
    ) {
        Ok(()) => Ok(()),
        Err(crate::systems::economy::item_effects::SocketingCheck::NotEnoughMoney) => {
            Err((skill_result::NEED_MONEY, 0))
        }
        Err(crate::systems::economy::item_effects::SocketingCheck::ItemSocketsFull) => {
            crate::systems::economy::inventory::send_error_message(
                player,
                crate::systems::economy::error_message::ITEM_SOCKETS_FULL,
                0,
                true,
            );
            Err((skill_result::INVALID_TARGET, 0))
        }
        Err(crate::systems::economy::item_effects::SocketingCheck::Invalid) => {
            Err((skill_result::INVALID_TARGET, 0))
        }
    }
}

pub(super) fn check_kraken_combat_range(
    server: &GameServer,
    caster: &WorldObject,
    template: &super::data::SkillTemplate,
) -> Result<(), (u8, u32)> {
    let Some(enemy) = caster
        .with_unit(|u| u.unit().current_target)
        .filter(|id| *id != 0 && *id != caster.obj_id())
        .and_then(|id| super::geometry::world_of(server, caster)?.unit(id))
        .filter(|enemy| enemy.with_unit(|u| u.unit().hp > 0).unwrap_or(false))
    else {
        return fail("skill_no_target");
    };
    let distance =
        super::geometry::distance_to(server, &Target::from(caster), &Target::Obj(enemy), true);
    if distance < template.min_range as f32 {
        return fail("skill_too_close_range");
    }
    if distance > template.max_range as f32 {
        return fail("skill_too_far_range");
    }
    Ok(())
}

pub(super) fn check(
    server: &GameServer,
    skill: &SkillRun,
    caster: &WorldObject,
    target: &Target,
) -> Result<(), (u8, u32)> {
    let template = &skill.template;
    if let Some(target_obj) = target.as_obj().filter(|o| o.is_unit()) {
        // `SkillTargetingUtil.IsTargetRestricted(caster, target)` and the 3.5
        // `HoldsCurrentTarget` pin (Skill.Use: NoTarget before requirements / costs).
        if super::buffs::is_target_restricted(server, caster, target_obj) {
            return Err((skill_result::NO_TARGET, 0));
        }
        if let Some(player) = caster.as_player() {
            let current_target = player.data().unit.current_target;
            if current_target != target_obj.obj_id() && super::buffs::holds_current_target(caster) {
                return Err((skill_result::NO_TARGET, 0));
            }
        }
    }
    if target
        .as_obj()
        .is_some_and(|target| !target.same(caster) && super::buffs::nerta_bomb_drop_active(target))
    {
        return fail("skill_invalid_target");
    }
    if template.id == encounters::POWDER_KEG_SKILL
        && caster.as_player().is_none_or(|player| {
            crate::systems::npcs::doodad::interactions::equipped_powder_keg(player).is_none()
        })
    {
        return fail("skill_need_reagent");
    }
    let egg_cast = encounters::is_red_dragon_egg_skill(template.id);
    if egg_cast {
        encounter_hooks::effects_ready(server, template, caster, target)?;
    }
    // Like the other cast restrictions, this also applies to administrators. A GM's
    // cooldown override does not grant permission to use forbidden tags.
    if caster.as_player().is_some()
        && super::data::zone_rules::current_group(server, caster).is_some_and(|group| {
            let data = &server.game_data.systems.skills;
            data.zone_rules.bans_any(
                group,
                data.skill_tags.get(&skill.id).map_or(&[], Vec::as_slice),
            )
        })
    {
        // Native 1.2 x2game12.c:1983345: SkillResult 58 = ZONE_BANNED.
        return fail("SKILL_CANNOT_USE_HERE");
    }
    if encounters::is_tosare_portal_skill(template.id) {
        encounter_hooks::all()
            .iter()
            .try_for_each(|encounter| encounter.cast_target_ready(template, target))?;
    }
    // Leave Burnt Castle Armory also applies Return directly. It is offered on the
    // entrance exit and on the rear exit only after skill 18024 reveals it.
    if template.id == encounters::ARMORY_EXIT_SKILL
        && !target
            .as_obj()
            .and_then(WorldObject::as_doodad)
            .is_some_and(|doodad| {
                let d = doodad.data();
                encounters::is_armory_exit_doodad(d.template_id, d.func_group_id)
            })
    {
        return fail("skill_invalid_target");
    }
    if !egg_cast {
        encounter_hooks::effects_ready(server, template, caster, target)?;
    }
    if let Some(doodad) = target.as_obj().and_then(WorldObject::as_doodad) {
        if !crate::systems::npcs::doodad::gathering::allows_skill(server, doodad, template, caster)
        {
            return fail("skill_invalid_target");
        }
        // The func's item requirement is enforced at the cast start too, not only when the
        // effect runs: the 1.2 client plays the cast bar and animation for a successful
        // `SCSkillStarted` and stops the cast on a non-zero result.
        if let Some(refusal) = crate::systems::npcs::doodad::item_gate::skill_item_refusal(
            server, doodad, template, caster,
        ) {
            return Err((refusal.result, refusal.value));
        }
    }
    let (hp, buff_ids) = caster
        .with_unit(|u| {
            let unit = u.unit();
            (
                unit.hp,
                unit.buffs
                    .effects
                    .iter()
                    .filter(|b| !b.is_ended())
                    .map(|b| b.template.id)
                    .collect::<Vec<_>>(),
            )
        })
        .ok_or((skill_result_for_key("skill_invalid_source"), 0))?;
    // A gimmick's collision skill (`GimmickTemplate.CollisionSkillId`) is cast by the server
    // when the gimmick touches a unit; the 1.2 client has no packet for it. A gimmick is a
    // physics prop with no health, so the source life flags cannot apply, the touch already is
    // the range, and a line-of-sight ray between touching objects is meaningless.
    let gimmick_source = caster.as_gimmick().is_some();
    if !gimmick_source && hp <= 0 && template.source_alive && !template.source_dead {
        return fail("skill_source_died");
    }
    if !gimmick_source && hp > 0 && template.source_dead && !template.source_alive {
        return fail("skill_source_alive");
    }
    if template.source_not_swim && source_in_water(server, caster) {
        return fail("skill_cannot_cast_in_swimming");
    }
    let mut has_silence = false;
    let mut has_crippled = false;
    let mut has_pacifist = false;
    for id in buff_ids {
        let Some(buff) = server.game_data.systems.skills.buff(id) else {
            continue;
        };
        // The ship's "Anchor Lowered" and "Anchor" statuses use the generic stun
        // flag. Only the anchor and ship utilities can bypass these two statuses.
        let ship_utility = matches!(
            skill.id,
            13608 | 13609 | 17649 | 17949 | 17950 | 17957 | 17958 | 20704
        );
        let anchored_utility = matches!(id, 615 | 1983)
            && caster.as_slave().is_some()
            && (ship_utility || skill.id == 14766);
        // r208022 `source_stun` exempts stun only; sleep and blank-minded remain independent (`#131`).
        // Lady Velarre's tombstone summon (16442) fires from the tombstone's
        // timed buff while Velarre is alive, even if Velarre is stunned.
        let velarre_tombstone = encounters::is_velarre_tombstone_summon(skill.id);
        let permits_stun = (template.source_stun && !ship_utility) || velarre_tombstone;
        const LAUNCHED_TAG: u32 = 10;
        const FEAR_TAG: u32 = 12;
        const FLOAT_BUFF: u32 = 181;
        let tags = server.game_data.systems.skills.buff_tags(id);
        let launched = !buff.gliding && id != FLOAT_BUFF && tags.contains(&LAUNCHED_TAG);
        let feared = tags.contains(&FEAR_TAG);
        let wandering_sc = buff.skill_controller_id > 0
            && server
                .game_data
                .systems
                .skills
                .skill_controller(buff.skill_controller_id)
                .is_some_and(|sct| sct.kind_id == 3);
        if !anchored_utility
            && (buff.sleep
                || (!permits_stun && (buff.stun || buff.knockdown || launched || feared)))
        {
            return fail("skill_cannot_cast_in_stun");
        }
        if (buff.blank_minded || wandering_sc) && !velarre_tombstone {
            return Err((skill_result_for_key("skill_blank_minded"), id));
        }
        has_silence |= buff.silence;
        has_crippled |= buff.crippled;
        has_pacifist |= buff.pacifist;
    }
    // Check an active server-side WanderingSkillController (fear) even if its buff was not listed.
    if !encounters::is_velarre_tombstone_summon(skill.id) {
        if let Some(fear_buff_id) = caster
            .with_unit(|u| {
                u.unit()
                    .skill_state
                    .active_skill_controller
                    .as_ref()
                    .and_then(|sc| {
                        (sc.kind() == super::controllers::SkillControllerKind::Wandering
                            && sc.state() == super::controllers::ScState::Running)
                            .then(|| sc.source_buff_id())
                    })
            })
            .flatten()
        {
            return Err((skill_result_for_key("skill_blank_minded"), fear_buff_id));
        }
    }
    if has_silence && template.damage_type_id == super::types::DamageType::Magic as u32 {
        return fail("skill_silence");
    }
    if has_crippled
        && matches!(
            template.damage_type_id,
            x if x == super::types::DamageType::Melee as u32
                || x == super::types::DamageType::Ranged as u32
        )
    {
        return fail("skill_crippled");
    }
    if has_pacifist && is_hostile_skill(template) {
        return fail("skill_no_perm");
    }
    // A skill cast from a corpse (`source_dead`, e.g. an `OnDeath` np_skill such as Muddy
    // Sarracenia's seed plot 11478) is aimed at the dying caster itself; its `target_alive`
    // flag describes the plot's later targets, so the corpse target is not held to it.
    // Harpoon Bomb and Deadly Toxin Shot start plots 355 and 356 on the living operator.
    // Their corpse-only flag does not describe the initial self target.
    // A self-targeted gimmick skill (the Trieste bolt's detonation 21126) starts on the
    // health-less gimmick. Its `target_alive` flag applies to the units in the area.
    let portable_harpoon = is_portable_harpoon_shot(skill.id);
    let scripted_self_cast = (template.source_dead || portable_harpoon || gimmick_source)
        && target.as_obj().is_some_and(|o| o.same(caster));
    if let Some(target_hp) = target
        .as_obj()
        .filter(|_| !scripted_self_cast)
        .and_then(|o| o.with_unit(|u| u.unit().hp))
    {
        if target_hp <= 0 && template.target_alive && !template.target_dead {
            let can_recover = matches!(
                skill.id,
                super::skill::PET_DUAL_RECOVERY | super::skill::PET_DUAL_RECOVERY_ALT
            ) && target
                .as_obj()
                .and_then(WorldObject::as_mate)
                .is_some_and(|mate| mate.data().can_revive());
            if !can_recover {
                return fail("skill_target_died");
            }
        }
        if target_hp > 0 && template.target_dead && !template.target_alive {
            return fail("skill_target_alive");
        }
    }
    if crate::systems::vehicles::slaves::ship_repair_target_at_full_health(server, skill.id, target)
    {
        return fail("skill_urk_target_health_less_than");
    }
    if template.target_only_water && !target_in_water(server, target) {
        return fail("skill_invalid_location");
    }
    let source = world_pos(server, &Target::Obj(caster.clone()));
    let destination = world_pos(server, target);
    if ![
        source.x,
        source.y,
        source.z,
        destination.x,
        destination.y,
        destination.z,
    ]
    .iter()
    .all(|v| v.is_finite())
    {
        return fail("skill_invalid_target");
    }
    // Moving-target latency leeway: ONLY for player casters targeting another unit (never doodads,
    // ships, position casts, self-casts or NPC casts). Covers ~150-200 ms RTT position divergence
    // against running/strafing targets without weakening static geometry or NPC rules.
    let moving_unit_target = caster.as_player().is_some()
        && target
            .as_obj()
            .is_some_and(|o| o.is_unit() && !o.same(caster));
    let exact_geometry_dist = skill_range_geometry_distance(server, skill.id, caster, target);
    let distance = exact_geometry_dist.unwrap_or_else(|| {
        f64::from(super::geometry::distance_to(
            server,
            &Target::Obj(caster.clone()),
            target,
            true,
        ))
    });
    let range_leeway = if moving_unit_target {
        f64::from(
            server
                .config
                .world
                .skill_range_leeway_meters
                .clamp(0.0, 4.0),
        )
    } else {
        0.0
    };
    let angle_leeway = if moving_unit_target {
        server
            .config
            .world
            .skill_angle_leeway_degrees
            .clamp(0.0, 60.0)
    } else {
        0.0
    };
    if template.target_angle > 0 {
        let effective_angle = (template.target_angle as f32 + angle_leeway).min(360.0);
        // Point-blank strafing overlap (<= 1.25 m edge-to-edge) swaps sides in < 50 ms at 180 ms
        // ping; allow it when angle leeway is enabled.
        let point_blank_overlap = moving_unit_target && angle_leeway > 0.0 && distance <= 1.25;
        if !point_blank_overlap
            && !super::geometry::in_angle(&source, &destination, effective_angle)
        {
            return fail("skill_outof_angle");
        }
    }
    let mut min_range = if super::nazar_pull::handles(template.id, caster)
        && target.as_obj().is_some_and(|obj| obj.same(caster))
    {
        0.0
    } else {
        f64::from(template.min_range)
    };
    let mut max_range = super::skill::apply_skill_modifiers(
        server,
        skill,
        caster,
        crate::models::unit::SkillAttribute::Range,
        f64::from(template.max_range),
    );
    let aimed_harpoon = portable_harpoon && matches!(target, Target::Pos(_));
    if aimed_harpoon {
        // The self-targeted data uses zero for both ranges. A confirmed aim
        // has a real muzzle clearance and the 45 m range from the launch plot.
        let horizontal = (destination.x - source.x).hypot(destination.y - source.y);
        if f64::from(horizontal) < PORTABLE_HARPOON_MIN_RANGE {
            return fail("skill_too_close_range");
        }
        max_range = PORTABLE_HARPOON_MAX_RANGE;
    } else if portable_harpoon {
        min_range = 0.0;
    }
    if template.target_type == super::types::SkillTargetType::Doodad as i32
        && template.min_range >= 100
    {
        min_range /= 100.0;
    }
    // A mate (battle pet) wields no weapon: its skills keep their own range instead of the
    // weaponless 0-3 m fallback.
    if template.weapon_slot_for_range_id > 0 && caster.as_mate().is_none() {
        let ranges = server
            .systems
            .skills
            .ext
            .items()
            .weapon_holdable(server, caster, template.weapon_slot_for_range_id)
            .map_or((0.0, 3.0), |h| (h.min_range, h.max_range));
        min_range = f64::from(ranges.0);
        max_range = f64::from(ranges.1);
    }
    let effective_min_range = if min_range > 0.0 {
        (min_range - range_leeway.min(1.0)).max(0.0)
    } else {
        0.0
    };
    let kraken_self_range = super::skill::uses_kraken_combat_range(caster, template)
        && target.as_obj().is_some_and(|obj| obj.same(caster));
    if !kraken_self_range && distance < effective_min_range {
        return fail("skill_too_close_range");
    }
    // A position-targeted skill is cast at a spot on the ground; its template may carry
    // max_range 0 because the client decides where the placement is legal (10.x
    // `unboundedPlacement`; summon skill 15802 rejected every boat at 3.4 m without it).
    // Movement effects independently bound the positions they apply. 3.5 `75a9d8e`: PlotOnly
    // Pos / BallisticPos / ArtilleryPos skills always validate their authored range before
    // the plot launches, so they never take the unbounded-placement exemption.
    let plot_only_positional = template.plot_only
        && matches!(
            super::types::SkillTargetType::from_raw(i64::from(template.target_type)),
            Some(
                super::types::SkillTargetType::Pos
                    | super::types::SkillTargetType::BallisticPos
                    | super::types::SkillTargetType::ArtilleryPos
            )
        );
    let unbounded_placement = matches!(target, Target::Pos(_))
        && template.max_range <= 0
        && !aimed_harpoon
        && !plot_only_positional;
    // Doodads without attach geometry have no model radius, and ships without loaded ship_models
    // (minimal fixtures) fall back to the hull allowance; ships/attachments with real geometry use
    // exact OBB / attach-point distance (`#140` / `#1099`).
    let extent = if exact_geometry_dist.is_some() {
        0.0
    } else {
        target.as_obj().map_or(0.0, |o| {
            if o.as_doodad().is_some() {
                DOODAD_RANGE_ALLOWANCE
            } else if o.as_slave().is_some() {
                SLAVE_RANGE_ALLOWANCE
            } else {
                range_leeway
            }
        })
    };
    if !gimmick_source
        && !kraken_self_range
        && distance > max_range + extent
        && !unbounded_placement
    {
        return fail("skill_too_far_range");
    }
    // The 1.2 client never runs the obstacle ray for a doodad target: the cast target check for
    // wire type 4 (`FUN_3939E030`, IDA `sub_3939E030`, `x2game12.c:765943`) only looks the doodad
    // up (result 9 when it is gone), while the one producer of skill result 0xC (`FUN_390B5540`)
    // is reached only for unit (`FUN_390B5C60`) and position (`FUN_390B5A30`) targets, and unit
    // ids never resolve to doodads. A doodad's origin also sits on or inside static map
    // geometry (workbench stalls, house fixtures, objects baked into a brush), so the ray
    // always hit that geometry and refused the interaction ("Too far from target"). The
    // retail zone does not check obstacles either and the C# tree had no check at all.
    // A harpoon bomb follows an arc and explodes on the first collision. A
    // straight ray from the operator to the selected surface rejects valid aim.
    if !gimmick_source
        && !aimed_harpoon
        && template.check_obstacle
        && !target
            .as_obj()
            .is_some_and(|o| o.same(caster) || o.as_doodad().is_some())
    {
        // 1.2 client `FUN_390B5650` (x2game.dll.c:149951): shorten the end point by the
        // target radius and cast no ray when `dist <= radius`; `FUN_390B5540`
        // (x2game.dll.c:149877) uses objtypes 7 (0x107 with `check_terrain`), ray flags
        // 0x2048F (collision class 2) and one hit, mapping a hit to skill result 0xC.
        // Unit targets (`FUN_390B5C60` -> `FUN_3989C0D0`) use the target radius at target
        // +0x80 and skip the source and target colliders; position targets
        // (`FUN_390B5A30` -> `FUN_390B5790`) use the constant 0.5 (DAT_3999C47C) and skip
        // only the source.
        let dx = destination.x - source.x;
        let dy = destination.y - source.y;
        let dz = destination.z - source.z;
        let len = (dx * dx + dy * dy + dz * dz).sqrt();
        let (target_radius, skip_target) = match target {
            Target::Pos(_) => (0.5, false),
            Target::Obj(_) => (super::geometry::model_size(server, target), true),
        };
        if len > target_radius {
            let mut to = [destination.x, destination.y, destination.z];
            if target_radius > 0.0 {
                to[0] -= dx / len * target_radius;
                to[1] -= dy / len * target_radius;
                to[2] -= dz / len * target_radius;
            }
            // Raising both ends by the same amount keeps the direction, so the radius gate and
            // the shortening above hold unchanged.
            let from = [source.x, source.y, source.z + OBSTACLE_RAY_HEIGHT];
            to[2] += OBSTACLE_RAY_HEIGHT;
            let mut ignored = vec![(collision_kind(caster), caster.obj_id())];
            if skip_target {
                if let Some(obj) = target.as_obj() {
                    ignored.push((collision_kind(obj), obj.obj_id()));
                }
            }
            let objtypes = if template.check_terrain {
                crate::systems::ai::collision::query::mask::SOLID_TERRAIN
            } else {
                crate::systems::ai::collision::query::mask::SOLID
            };
            if let Some(Some(hit)) = crate::systems::ai::collision::raycast_ignoring_objects(
                server,
                caster.transform().instance_id,
                from,
                to,
                objtypes,
                crate::systems::ai::collision::query::ray_flags::SKILL_OBSTACLE,
                &ignored,
            ) {
                // NPC AI retries blocked casts, so only player rejections are warnings.
                if let Some(player) = caster.as_player() {
                    let character = player.data().unit.name.clone();
                    tracing::warn!(
                        character = %character,
                        skill = template.id,
                        target = target.obj_id(),
                        result_key = "skill_obstacle",
                        check_terrain = template.check_terrain,
                        ?from,
                        ?to,
                        ?hit,
                        "Skill line of sight blocked"
                    );
                } else {
                    tracing::debug!(
                        caster = caster.obj_id(),
                        skill = template.id,
                        target = target.obj_id(),
                        ?from,
                        ?to,
                        ?hit,
                        "Skill line of sight blocked"
                    );
                }
                return fail("skill_obstacle");
            }
        }
    }
    Ok(())
}

/// True when a skill is hostile and must be blocked by `Pacifist` (`#131`).
fn is_hostile_skill(t: &super::data::SkillTemplate) -> bool {
    use super::types::{ApplicationMethod, SkillTargetRelation, SkillTargetType};
    t.target_type == SkillTargetType::Hostile as i32
        || t.target_relation == SkillTargetRelation::Hostile as i32
        || t.effects.iter().any(|e| {
            e.non_friendly
                && !e.friendly
                && matches!(
                    ApplicationMethod::from_raw(i64::from(e.application_method)),
                    Some(ApplicationMethod::Target | ApplicationMethod::SourceToPos)
                )
        })
}

/// Exact geometry distance for ship hulls, slave-attached doodads, and boarding skill `13863`
/// (`#140` `SkillRange` + `#1099` `Passenger0` seat range). Returns `None` when the target has
/// no ship-model / attach-point geometry so callers fall back to standard distance + allowance.
fn skill_range_geometry_distance(
    server: &GameServer,
    skill_id: u32,
    caster: &WorldObject,
    target: &Target,
) -> Option<f64> {
    let target_obj = target.as_obj()?;
    let caster_target = Target::Obj(caster.clone());
    let source = world_pos(server, &caster_target);
    let caster_radius = super::geometry::model_size(server, &caster_target);
    let vehicles = &server.game_data.systems.vehicles;

    let rotate_point = |q: crate::models::transform::Quaternion, v: [f32; 3]| -> [f32; 3] {
        let tx = 2.0 * (q.y * v[2] - q.z * v[1]);
        let ty = 2.0 * (q.z * v[0] - q.x * v[2]);
        let tz = 2.0 * (q.x * v[1] - q.y * v[0]);
        [
            v[0] + q.w * tx + (q.y * tz - q.z * ty),
            v[1] + q.w * ty + (q.z * tx - q.x * tz),
            v[2] + q.w * tz + (q.x * ty - q.y * tx),
        ]
    };

    let world_attach_point = |slave: &crate::world::SlaveRef, ap: u8| -> Option<[f32; 3]> {
        let (model_id, scale) = {
            let s = slave.data();
            (s.unit.model_id, s.unit.scale)
        };
        let pts = vehicles.attach_points_for_slave(model_id)?;
        let (_, pt) = pts.iter().find(|(k, _)| *k == ap)?;
        let sw = world_pos(server, &Target::Obj(WorldObject::from(slave)));
        let q = sw.to_quaternion();
        let norm = (q.w * q.w + q.x * q.x + q.y * q.y + q.z * q.z).sqrt();
        if !norm.is_finite() || norm <= 1e-6 {
            return None;
        }
        let q = crate::models::transform::Quaternion {
            w: q.w / norm,
            x: q.x / norm,
            y: q.y / norm,
            z: q.z / norm,
        };
        let r = rotate_point(q, [pt.x * scale, pt.y * scale, pt.z * scale]);
        Some([sw.x + r[0], sw.y + r[1], sw.z + r[2]])
    };

    let ship_hull_distance = |slave: &crate::world::SlaveRef| -> Option<f64> {
        let (model_id, scale) = {
            let s = slave.data();
            (s.unit.model_id, s.unit.scale)
        };
        let model = vehicles.ship_model(model_id)?;
        if !scale.is_finite() || scale <= 0.0 {
            return Some(f64::INFINITY);
        }
        let box_z = if model.mass_box_size_z > 0.0 {
            model.mass_box_size_z
        } else {
            1.0
        };
        let center_z = if model.mass_center_z != 0.0 {
            model.mass_center_z
        } else {
            box_z * 0.5
        };
        let center = [model.mass_center_x, model.mass_center_y, center_z];
        let half = [
            model.mass_box_size_x * 0.5,
            model.mass_box_size_y * 0.5,
            box_z * 0.5,
        ];
        if !center.iter().all(|v| v.is_finite())
            || !half.iter().all(|v| v.is_finite())
            || half[0] <= 0.0
            || half[1] <= 0.0
            || half[2] < 0.0
        {
            return None;
        }
        let sw = world_pos(server, &Target::Obj(WorldObject::from(slave)));
        let q = sw.to_quaternion();
        let norm = (q.w * q.w + q.x * q.x + q.y * q.y + q.z * q.z).sqrt();
        if !norm.is_finite() || norm <= 1e-6 {
            return None;
        }
        let q_inv = crate::models::transform::Quaternion {
            w: q.w / norm,
            x: -q.x / norm,
            y: -q.y / norm,
            z: -q.z / norm,
        };
        let diff = [source.x - sw.x, source.y - sw.y, source.z - sw.z];
        let rotated = rotate_point(q_inv, diff);
        let local = [rotated[0] / scale, rotated[1] / scale, rotated[2] / scale];
        let nearest = [
            local[0].clamp(center[0] - half[0], center[0] + half[0]),
            local[1].clamp(center[1] - half[1], center[1] + half[1]),
            local[2].clamp(center[2] - half[2], center[2] + half[2]),
        ];
        let dx = local[0] - nearest[0];
        let dy = local[1] - nearest[1];
        let dz = local[2] - nearest[2];
        let dist = (dx * dx + dy * dy + dz * dz).sqrt() * scale - caster_radius;
        Some(f64::from(dist.max(0.0)))
    };

    if let Some(doodad) = target_obj.as_doodad() {
        let (parent_id, attach_point) = {
            let d = doodad.data();
            (d.transform.parent_obj_id, d.attach_point)
        };
        if parent_id != 0 && attach_point != 0 {
            if let Some(parent_slave) = super::geometry::world_of(server, caster)
                .and_then(|w| w.object(parent_id))
                .and_then(|o| o.as_slave().cloned())
            {
                if let Some(pt) = world_attach_point(&parent_slave, attach_point) {
                    let dx = source.x - pt[0];
                    let dy = source.y - pt[1];
                    let dz = source.z - pt[2];
                    let dist = (dx * dx + dy * dy + dz * dz).sqrt() - caster_radius;
                    return Some(f64::from(dist.max(0.0)));
                }
                if let Some(d) = ship_hull_distance(&parent_slave) {
                    return Some(d);
                }
            }
        }
    }

    if let Some(slave) = target_obj.as_slave() {
        // Boarding skill 13863 checks the ship's Passenger0 attach point (`#1099`).
        if skill_id == 13_863 {
            if let Some(pt) =
                world_attach_point(slave, crate::models::unit::attach_point::PASSENGER0)
            {
                let dx = source.x - pt[0];
                let dy = source.y - pt[1];
                let dz = source.z - pt[2];
                let dist = (dx * dx + dy * dy + dz * dz).sqrt() - caster_radius;
                return Some(f64::from(dist.max(0.0)));
            }
        }
        return ship_hull_distance(slave);
    }

    None
}
