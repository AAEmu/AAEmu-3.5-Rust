//! `DamageEffect`, `HealEffect`, `BuffEffect`, `DispelEffect`, `RestoreManaEffect`,
//! `ManaBurnEffect`, `AggroEffect`, `FlyingStateChangeEffect`, `SkillControllerTemplate.Apply`
//! and `CombatBuffs.TriggerCombatBuffs`.

use std::collections::HashMap;

use rand::Rng;

use crate::data::formulas::FormulaKind;
use crate::packets::world::SCUnitPointsPacket;
use crate::server::GameServer;
use crate::systems::instances::encounters::hooks as encounter_hooks;
use crate::systems::instances::encounters::registry as encounters;
use crate::world::{now_ms, WorldObject};

use super::super::ability_resource;
use super::super::buffs;
use super::super::combat::{self as unit_combat, durability_targets};
use super::super::controllers::{
    self, SkillControllerKind, STICKY_TONGUE_CONTROLLER, VICIOUS_IMPLOSION_CONTROLLER,
};
use super::super::data::effects::{
    AggroEffect, BuffEffect, DamageEffect, DispelEffect, HealEffect, HighAbilityResourceEffect,
    ManaBurnEffect, RestoreManaEffect,
};
use super::super::data::{EffectKind, EffectTemplate, SkillControllerTemplate};
use super::super::geometry::{self, world_of, Target};
use super::super::packets::{
    CompressedGamePackets, SCAiAggroPacket, SCUnitDamagedPacket, SCUnitHealedPacket,
};
use super::super::relation::{can_attack, mounted_driver_target, owner_character, relation_to};
use super::super::state::AggroKind;
use super::super::stats::{equip_slot, stat, stats, StatKind};
use super::super::types::{
    buff_constants, tags, BuffEventTriggerKind, CastAction, DamageType, HealHitType, HealType,
    KillReason, RelationState, SkillCaster, SkillHitType,
};
use super::super::{broadcast, broadcast_with_subject, send_to_players};
use super::special::movement::{has_knockback_immunity, npc_non_pushable};
use super::{chance_succeeds, rand_float, rand_int, EffectArgs, EffectSource};

/// An effect nobody handles yet.
pub fn unrouted_effect(
    _server: &GameServer,
    kind: EffectKind,
    template: &EffectTemplate,
    args: &EffectArgs<'_>,
) {
    tracing::debug!(
        "{} {} on {} not handled (owning subsystem not ported)",
        kind.name(),
        template.id(),
        args.target.obj_id()
    );
}

/// `CombatBuffs.TriggerCombatBuffs(attacker, receiver, type, isHeal)` of `owner`.
pub fn trigger_combat_buffs(
    server: &GameServer,
    owner: &WorldObject,
    attacker: &WorldObject,
    receiver: &WorldObject,
    hit_type: SkillHitType,
    is_heal: bool,
) {
    let Some(list) = owner.with_unit(|u| {
        u.unit()
            .combat_buffs
            .by_hit_type
            .get(&(hit_type as u8))
            .cloned()
            .unwrap_or_default()
    }) else {
        return;
    };
    for cb in list {
        if cb.is_heal_spell != is_heal {
            continue;
        }
        let owner_is_attacker = owner.same(attacker);
        if cb.buff_to_source && !owner_is_attacker {
            continue;
        }
        if !cb.buff_to_source && owner_is_attacker {
            continue;
        }
        tracing::warn!(
            "[{}, Req:{}] BTS: {} BFS: {} HT: {}",
            cb.buff_id,
            cb.req_buff_id,
            cb.buff_to_source,
            cb.buff_from_source,
            cb.hit_type
        );
        let Some(t) = server.game_data.systems.skills.buff(cb.buff_id).cloned() else {
            tracing::error!("TriggerCombatBuffs: buff {} has no template", cb.buff_id);
            continue;
        };
        if buffs::can_apply_to(server, owner, &t, Some(owner), None) {
            let source = if cb.buff_from_source {
                attacker
            } else {
                receiver
            };
            let b = buffs::new_buff(
                server,
                &t,
                Some(source),
                &SkillCaster::Unit(source.obj_id()),
                None,
                now_ms(),
            );
            buffs::add_buff(server, owner, b, 0, 0);
        }
    }
}

fn level_range(lvl_md: f32, skill_level: i32, va_start: i32, va_end: i32) -> (f32, f32) {
    // Native 1.2 sub_398A7380: float interpolation, not the mirrored C# integer division.
    let level_modifier = ((skill_level as f32 - 1.0) / 49.0 * (va_end as f32 - va_start as f32)
        + va_start as f32)
        * 0.01;
    (
        lvl_md - level_modifier * lvl_md + 0.5,
        (level_modifier + 1.0) * lvl_md + 0.5,
    )
}

/// `NpcKindType.SiegeWeapon` (9): battlefield turrets / cannons and their practice copies.
/// The 22 compact templates (kind 9) sit at levels 20-50; they are destructible structures, not
/// PvE mobs, so a high-level player must not get the PvE level bonus on them.
const SIEGE_WEAPON_NPC_KIND: u8 = 9;

/// Compact `system_factions` 170 "허수아비" (scarecrow): the training dummies and their test
/// variants (8 templates at levels 1-50). Practice targets are structures too.
const TRAINING_DUMMY_FACTION: u32 = 170;

/// `formulas` row 20 `damage_bonus_multiplier_by_level`:
/// `if_negative(pc_level - npc_level, 1, 1 + (pc_level - npc_level) * 0.04)`.
///
/// The variables name the player character (`pc_level`) and the NPC target (`npc_level`), so the
/// bonus applies only to a player character hitting an NPC; mates / slaves / summons and NPCs
/// attacking players keep x1. Row 21 (`damage_penalty_multiplier_by_level`) is the constant 1,
/// so damage is never lowered. The rate comes from the data row; a missing or broken row keeps
/// the hit unchanged (evaluate returns 0 on errors). Research: `research-data-rules.md` §1.
fn level_damage_multiplier(server: &GameServer, caster: &WorldObject, trg: &WorldObject) -> f32 {
    if caster.as_player().is_none() {
        return 1.0;
    }
    let Some(npc) = trg.as_npc() else {
        return 1.0;
    };
    let (npc_level, npc_faction, template_id) = {
        let n = npc.data();
        (n.unit.level, n.unit.faction_id, n.unit.template_id)
    };
    if npc_faction == TRAINING_DUMMY_FACTION {
        return 1.0;
    }
    if server
        .game_data
        .systems
        .npcs
        .npc
        .template(template_id)
        .is_some_and(|t| t.npc_kind_id == SIEGE_WEAPON_NPC_KIND)
    {
        return 1.0;
    }
    let Some(formula) = server
        .game_data
        .formulas
        .get_formula_by_kind(FormulaKind::DamageBonusMultiplierByLevel)
    else {
        return 1.0;
    };
    let Some(pc_level) = caster.with_unit(|u| u.unit().level) else {
        return 1.0;
    };
    let params: HashMap<&str, f64> = [
        ("pc_level", f64::from(pc_level)),
        ("npc_level", f64::from(npc_level)),
    ]
    .into_iter()
    .collect();
    (formula.evaluate(&params) as f32).max(1.0)
}

/// `formulas` row 12 `damage_multiplier_by_range`: `if_negative(range - 8, 0.8, 1)`.
///
/// Only the archery skills whose 1.2 tooltip names the penalty are scaled
/// (`Data::range_penalty_skills`, built from the skill descriptions at load; the 1.2
/// `damage_effects` table has no flag that scopes the row). A direct hit evaluates the row at
/// the hit's distance; a buff tick uses the value its buff captured when it was applied
/// (`EffectSource::range_multiplier`) because the tooltip describes the shot, not the tick.
/// A missing or broken row leaves the hit unchanged (a failed evaluation returns 0).
fn range_damage_multiplier(
    server: &GameServer,
    caster: &WorldObject,
    trg: &WorldObject,
    source: &EffectSource,
) -> f32 {
    if let Some(stored) = source.range_multiplier {
        return stored;
    }
    let Some(skill_id) = source.skill().map(|s| s.template.id) else {
        return 1.0;
    };
    range_multiplier_for_skill(server, caster, trg, skill_id)
}

/// The row-12 factor of `skill_id` at the caster-target distance. Also used when a buff is
/// applied, to store the factor its damage ticks will use.
pub(crate) fn range_multiplier_for_skill(
    server: &GameServer,
    caster: &WorldObject,
    trg: &WorldObject,
    skill_id: u32,
) -> f32 {
    if !server
        .game_data
        .systems
        .skills
        .range_penalty_skills
        .contains(&skill_id)
    {
        return 1.0;
    }
    let Some(formula) = server
        .game_data
        .formulas
        .get_formula_by_kind(FormulaKind::DamageMultiplierByRange)
    else {
        return 1.0;
    };
    // The same measure the server's skill-range check uses (`validation.rs`): 3D, edge to edge,
    // with both actors' model radii subtracted.
    let distance = geometry::distance_to(
        server,
        &Target::Obj(caster.clone()),
        &Target::Obj(trg.clone()),
        true,
    );
    let params: HashMap<&str, f64> = [("range", f64::from(distance))].into_iter().collect();
    let multiplier = formula.evaluate(&params) as f32;
    if multiplier > 0.0 {
        multiplier
    } else {
        1.0
    }
}

/// `formulas` row 11 `damage_multiplier_by_height`:
/// `if_negative(range - 1, 1, 1.05 + min(range, 100) / 100)`.
///
/// Applies only to damage effects whose `damage_effects.adjust_damage_by_height` is set
/// (3642 of the 3676 1.2 rows; the 34 `f` rows are the exception). The `range` variable is
/// the attacker's height above the target in metres: the 10.x evaluator feeds row 11 through
/// the generic `range` slot (variable index 8, offset 80; `sub_39D3B840` case 11 at
/// Z:2895483-2895494) and the row's own name says "by height" (`re-10x-open-items.md` A.3). The direction is
/// **inferred**: the 1.2 client never evaluates the row (no `FormulaManager` accessor for
/// kinds 2, 3, 11, 12, 20, 21, 24-26; `research-data-rules.md` §1) and the world-side input
/// is not in any 10.x binary (`verify-claims-10x.md` 11b). A value of 0 or below keeps x1
/// (the row returns 1 when `range - 1 < 0`), so an attacker at or below the target is never
/// scaled down. Every caster qualifies (players, NPCs, spells): the row names no
/// player / NPC variable. A missing or broken row leaves the hit unchanged.
///
/// A buff tick uses the factor its buff captured when it was applied
/// (`EffectSource::height_multiplier`), like the archery range factor: the height advantage
/// belongs to the moment of the application. A buff restored from the database starts at 1.0.
fn height_damage_multiplier(
    server: &GameServer,
    e: &DamageEffect,
    caster: &WorldObject,
    trg: &WorldObject,
    source: &EffectSource,
) -> f32 {
    if !e.adjust_damage_by_height {
        return 1.0;
    }
    if let Some(stored) = source.height_multiplier {
        return stored;
    }
    height_multiplier_at_application(server, caster, trg)
}

/// The row-11 factor at the caster's current height above the target. Also used when a buff
/// is applied, to store the factor its damage ticks will use.
pub(crate) fn height_multiplier_at_application(
    server: &GameServer,
    caster: &WorldObject,
    trg: &WorldObject,
) -> f32 {
    let Some(formula) = server
        .game_data
        .formulas
        .get_formula_by_kind(FormulaKind::DamageMultiplierByHeight)
    else {
        return 1.0;
    };
    // World positions, so a unit on a ship / mount uses the parent's composed position like the
    // skill-range check does.
    let caster_z = geometry::world_pos(server, &Target::Obj(caster.clone())).z;
    let target_z = geometry::world_pos(server, &Target::Obj(trg.clone())).z;
    let params: HashMap<&str, f64> = [("range", f64::from(caster_z - target_z))]
        .into_iter()
        .collect();
    let multiplier = formula.evaluate(&params) as f32;
    if multiplier > 0.0 {
        multiplier
    } else {
        1.0
    }
}

/// Damage reflection of a landed hit (`buffs.reflection_*`).
///
/// Applied through [`unit_combat::reduce_current_hp`] only: the attacker takes the reflected
/// damage through the ordinary HP/death path (point packet, death, kill credit, durability),
/// but the reflected hit rolls no item procs and no combat buffs, fires no `Damaged` event, and
/// never re-enters the damage effect — so two reflectors cannot ping-pong.
///
/// REFLECT-1 (capture-pending): `reflection_ratio` is not read; the reflector still takes the
/// full hit. REFLECT-2 (capture-pending): matching buffs are not added up; each rolls its own
/// chance in buff order and the first success is applied. REFLECT-3 (capture-pending): the
/// reflected hit is an ordinary `SCUnitDamagedPacket` cast from the reflecting buff, as the 1.2
/// client has no reflect `SkillHitType` (the `REFLECT` combat-text key cannot be selected).
fn apply_reflection(
    server: &GameServer,
    reflector: &WorldObject,
    attacker: &WorldObject,
    damage_type: Option<DamageType>,
    value: i32,
) {
    let Some(damage_type) = damage_type else {
        return;
    };
    // The attacker must still be a living unit in the world. Attackability is the incoming
    // hit's own `can_attack` gate: the reflected damage goes back to the same attacker.
    if !attacker.is_unit() || attacker.same(reflector) {
        return;
    }
    let Some(current) = buffs::find_obj(server, attacker.obj_id()) else {
        return;
    };
    if !current.same(attacker) || !current.with_unit(|u| u.unit().hp > 0).unwrap_or(false) {
        return;
    }
    for r in buffs::reflection_effects(server, reflector, damage_type) {
        if !chance_succeeds(r.chance) {
            continue;
        }
        let reflected = (i64::from(value) * i64::from(r.target_ratio) / 100)
            .clamp(0, i64::from(i32::MAX)) as i32;
        if reflected <= 0 {
            return;
        }
        tracing::debug!(
            reflector = reflector.obj_id(),
            attacker = attacker.obj_id(),
            buff = r.buff_id,
            damage = value,
            reflected,
            "reflection"
        );
        unit_combat::reduce_current_hp_with_credit(
            server,
            attacker,
            Some(reflector),
            reflected,
            KillReason::Damage,
            Some(damage_type),
            None,
        );
        let mut p = SCUnitDamagedPacket::new(
            CastAction::Buff {
                buff_id: r.buff_id,
                owner_obj_id: reflector.obj_id(),
                index: r.index,
            },
            SkillCaster::Unit(reflector.obj_id()),
            reflector.obj_id(),
            attacker.obj_id(),
            reflected,
            0,
        );
        p.hit_type = match damage_type {
            DamageType::Magic => SkillHitType::SpellHit,
            DamageType::Ranged | DamageType::Siege => SkillHitType::RangedHit,
            _ => SkillHitType::MeleeHit,
        };
        broadcast_with_subject(server, reflector, Some(attacker), &p, true);
        return;
    }
}

/// `DamageEffect.Apply`.
pub fn damage(
    server: &GameServer,
    e: &DamageEffect,
    args: &EffectArgs<'_>,
    packets: Option<&mut CompressedGamePackets>,
) {
    damage_with_aoe(server, e, args, packets, None);
}

/// An NPC's damage row that names its NPC targets by `target_npc_tag_id` is a scripted removal:
/// Howling Abyss's Godfrey kills his prisoners and the event trigger, Hieronimus removes his
/// pets. Those targets are often friendly to the caster, so the relation check would leave them
/// standing and the script would run again. Palace Cellar staging actors (`10080`, `10087`)
/// similarly remove themselves via self-targeted fixed-damage buffs (`2900`, `2911`, `2914`).
fn scripted_npc_removal(
    server: &GameServer,
    e: &DamageEffect,
    args: &EffectArgs<'_>,
    caster: &WorldObject,
    target: &WorldObject,
) -> bool {
    let (Some(_), Some(npc)) = (caster.as_npc(), target.as_npc()) else {
        return false;
    };
    if caster.same(target) {
        if let CastAction::Buff { buff_id, .. } = args.cast {
            if encounters::is_scripted_self_damage_buff(buff_id, || npc.data().unit.template_id) {
                return true;
            }
        }
    }
    let Some(skill) = args.source.skill() else {
        return false;
    };
    let template_id = npc.data().unit.template_id;
    let data = &server.game_data.systems.skills;
    skill.template.effects.iter().any(|effect| {
        effect.target_npc_tag_id > 0
            && effect.template == Some((EffectKind::DamageEffect, e.id))
            && data
                .npcs_by_tag(effect.target_npc_tag_id)
                .contains(&template_id)
    })
}

pub(super) fn damage_with_aoe(
    server: &GameServer,
    e: &DamageEffect,
    args: &EffectArgs<'_>,
    packets: Option<&mut CompressedGamePackets>,
    aoe_multiplier: Option<f32>,
) {
    let Some(trg) = args.target.as_obj().filter(|o| o.is_unit()).cloned() else {
        return;
    };
    let (target_hp, target_max_hp) = trg
        .with_unit(|u| (u.unit().hp, u.unit().max_hp))
        .unwrap_or_default();
    if target_hp <= 0 {
        return;
    }
    let Some(caster) = args.caster.clone() else {
        tracing::warn!(
            "No caster defined for DamageEffect {}, with targetObjId {}",
            e.id,
            trg.obj_id()
        );
        return;
    };
    let damage_type = DamageType::from_raw(i64::from(e.damage_type));
    let blocked_fish = crate::systems::economy::fishing::blocks_character_fish_damage(
        server,
        &trg,
        &caster,
        args.source.skill().map(|skill| skill.template.id),
    );
    if e.use_fixed_damage && caster.as_doodad().is_some() {
        environmental_damage(server, e, args, &caster, &trg, blocked_fish, packets);
        return;
    }
    if !blocked_fish {
        buffs::remove_on_attack(server, &trg, args, damage_type, true);
        buffs::remove_on_attack(server, &caster, args, damage_type, false);
    }
    let hound_barrage = args.source.skill().is_some_and(|skill| skill.id == 15_241)
        && caster
            .as_npc()
            .is_some_and(|npc| npc.data().unit.template_id == 8_850);
    let bypass_hound_immunity = hound_barrage
        && trg
            .with_unit(|unit| {
                let unit = unit.unit();
                !unit.god_mode && unit.buffs.check_buff(2_261)
            })
            .unwrap_or(false);
    if blocked_fish
        || (!bypass_hound_immunity && buffs::check_damage_immune(server, &trg, damage_type))
    {
        let mut p = SCUnitDamagedPacket::new(
            args.cast,
            args.caster_caster,
            caster.obj_id(),
            trg.obj_id(),
            0,
            0,
        );
        p.hit_type = SkillHitType::Immune;
        broadcast_with_subject(server, &trg, Some(&caster), &p, false);
        return;
    }
    let items = server.systems.skills.ext.items();
    let holdable = if caster.is_unit() {
        items.weapon_holdable(server, &caster, e.weapon_slot_id)
    } else {
        None
    };
    let skill = args.source.skill();
    if let Some(s) = skill {
        if let Some(hit) = s.hit_type(trg.obj_id()) {
            if !args.source.always_hit && s.skill_missed(trg.obj_id()) {
                let mut p = SCUnitDamagedPacket::new(
                    args.cast,
                    args.caster_caster,
                    caster.obj_id(),
                    trg.obj_id(),
                    0,
                    0,
                );
                p.holdable_id = holdable.map_or(0, |h| h.holdable_id as u8);
                p.hit_type = hit;
                trigger_combat_buffs(server, &trg, &caster, &trg, hit, false);
                trigger_combat_buffs(server, &caster, &caster, &trg, hit, false);
                broadcast_with_subject(server, &caster, Some(&trg), &p, true);
                return;
            }
        }
    }
    use StatKind as S;
    let cs = stats(
        server,
        &caster,
        &[
            S::MeleeCritical,
            S::SpellCritical,
            S::RangedCritical,
            S::LevelDps,
            S::DpsInc,
            S::MDps,
            S::MDpsInc,
            S::RangedDpsInc,
            S::Dps,
            S::OffhandDps,
            S::RangedDps,
            S::MeleeDamageMul,
            S::SpellDamageMul,
            S::RangedDamageMul,
            S::MeleeCriticalBonus,
            S::RangedCriticalBonus,
            S::SpellCriticalBonus,
            S::DefensePenetration,
            S::MagicPenetration,
        ],
    );
    let ts = stats(
        server,
        &trg,
        &[
            S::Flexibility,
            S::BattleResist,
            S::Armor,
            S::MagicResistance,
            S::IncomingMeleeDamageMul,
            S::IncomingRangedDamageMul,
            S::IncomingSpellDamageMul,
            S::IncomingDamageMul,
            S::Facets,
        ],
    );
    let flexibility = ts[0] as i32;
    let target_facets = ts[8] as i32;
    let flex_rate_mod = if flexibility <= 0 {
        0.0
    } else if let Some(formula) = server
        .game_data
        .formulas
        .get_formula_by_kind(FormulaKind::FlexibilityRatio)
    {
        if target_facets > 0 {
            let params: HashMap<&str, f64> = [("flexibility", f64::from(flexibility))].into();
            let raw = formula.evaluate(&params);
            if raw.is_finite() {
                ((raw / f64::from(target_facets)) * 100.0).clamp(0.0, 100.0) as f32
            } else {
                0.0
            }
        } else {
            0.0
        }
    } else {
        (flexibility / 1000 * 3) as f32
    };
    let hit_type = match damage_type {
        Some(DamageType::Melee) => {
            if rand_float(0.0, 100.0) < (cs[0] as f32 - flex_rate_mod).clamp(0.0, 100.0) {
                SkillHitType::MeleeCritical
            } else {
                SkillHitType::MeleeHit
            }
        }
        Some(DamageType::Magic) => {
            if rand_float(0.0, 100.0) < (cs[1] as f32 - flex_rate_mod).clamp(0.0, 100.0) {
                SkillHitType::SpellCritical
            } else {
                SkillHitType::SpellHit
            }
        }
        Some(DamageType::Ranged) => {
            if rand_float(0.0, 100.0) < (cs[2] as f32 - flex_rate_mod).clamp(0.0, 100.0) {
                SkillHitType::RangedCritical
            } else {
                SkillHitType::RangedHit
            }
        }
        Some(DamageType::Siege) => SkillHitType::RangedHit,
        _ => SkillHitType::Invalid,
    };
    let mut min = 0.0f32;
    let mut max = 0.0f32;
    let (mut level_min, mut level_max) = (0.0f32, 0.0f32);
    if e.use_level_damage {
        let lvl_md = cs[3] as f32 * e.level_md;
        let (a, b) = level_range(
            lvl_md,
            args.source.skill_level(),
            e.level_va_start,
            e.level_va_end,
        );
        // sub_398A7380 adds 0.5 then truncates each endpoint before composing the base.
        level_min += a.trunc();
        level_max += b.trunc();
    }
    let dps_inc = match damage_type {
        Some(DamageType::Melee) => cs[4] as i32,
        Some(DamageType::Magic) => (cs[5] as i32).saturating_add(cs[6] as i32),
        Some(DamageType::Ranged) => cs[7] as i32,
        _ => 0,
    };
    max += dps_inc as f32 * 0.001 * e.dps_inc_multiplier;
    let mut weapon_damage = 0.0f32;
    if e.use_mainhand_weapon {
        weapon_damage = cs[8] as i32 as f32 * 0.001;
    }
    if e.use_offhand_weapon {
        weapon_damage += cs[9] as i32 as f32 * 0.001;
    }
    if e.use_ranged_weapon {
        weapon_damage += cs[10] as i32 as f32 * 0.001;
    }
    max += e.dps_multiplier * weapon_damage;
    let cast_time_mod = skill.map_or(0, |s| s.template.casting_time);
    let min_cast_bonus = if cast_time_mod <= 1000 {
        if min > 0.0 {
            min
        } else {
            1000.0
        }
    } else {
        cast_time_mod as f32
    };
    let variable_damage = max * min_cast_bonus * 0.001;
    if e.weapon_slot_id < 0 {
        min = variable_damage + level_min;
        max = variable_damage + level_max;
    } else if let Some(h) = holdable {
        let scaled = h.damage_scale * variable_damage * 0.01;
        min = level_min + (variable_damage - scaled);
        max = level_max + (variable_damage + scaled);
    } else {
        // Unarmed weapon-slot hits (e.g. skill 2 Melee Attack on unarmed bosses like Farkrag 8123
        // with `equip_weapons_id = NULL`) use the Fist holdable (row 0, `damage_scale = 1`, or 0
        // in minimal fixtures) instead of leaving `min = 0.0` and dropping `level_min`/`level_max`.
        let fist_scale = server
            .game_data
            .items
            .holdable(0)
            .map_or(0.0, |h| h.damage_scale as f32);
        let scaled = fist_scale * variable_damage * 0.01;
        min = level_min + (variable_damage - scaled);
        max = level_max + (variable_damage + scaled);
    }
    if e.use_percent_damage {
        // 1.2 descriptors retain whole percentages (e.g. 4754/5162: 99% current HP).
        // The diagnostic sub_39898330 has separate integer fixed/percent/level terms.
        // Server-side percent evaluation is unavailable: /100 and truncation here are
        // the compatibility interpretation of those authored rows, not a 10.x rule.
        let health = if e.use_current_health {
            target_hp
        } else {
            target_max_hp
        }
        .max(0);
        let percent = |ratio: i32| {
            (i64::from(health) * i64::from(ratio) / 100).clamp(0, i64::from(i32::MAX)) as f32
        };
        min += percent(e.percent_min);
        max += percent(e.percent_max);
        if e.use_fixed_damage {
            min += e.fixed_min as f32;
            max += e.fixed_max as f32;
        }
    }
    min *= e.multiplier;
    max *= e.multiplier;
    // sub_3941B030 returns before unit attributes when its unit source is null.
    // Doodad/environment sources have no stats; their neutral multiplier is 1.
    let damage_mul = match damage_type.filter(|_| caster.is_unit()) {
        Some(DamageType::Melee) => cs[11] as f32,
        Some(DamageType::Magic) => cs[12] as f32,
        Some(DamageType::Ranged) => cs[13] as f32,
        _ => 1.0,
    };
    min = (min * damage_mul).floor();
    max = (max * damage_mul).ceil();
    if let Some(s) = skill {
        let tags = server
            .game_data
            .systems
            .skills
            .skill_tags(s.template.id)
            .to_vec();
        caster.with_unit(|u| {
            let m = &u.unit().skill_modifiers;
            min = m.apply(
                s.template.id,
                &tags,
                crate::models::unit::SkillAttribute::Damage,
                f64::from(min),
            ) as f32;
            max = m.apply(
                s.template.id,
                &tags,
                crate::models::unit::SkillAttribute::Damage,
                f64::from(max),
            ) as f32;
        });
    }
    // 1.2 DamageEffect fixed_min/fixed_max are the total over the buff duration, not one
    // tick: the client macro for `total_min_damage`/`total_max_damage` returns the fixed
    // term undivided (10.x sub_398CFD40/sub_398CFE10), and `min_damage`/`max_damage`
    // divide it by duration/tick (sub_398CFFC0/sub_398D00C0). The scale is therefore
    // applied after the standalone fixed override below, exactly like HealEffect above
    // (HealEffect.cs: fixed -> * tick_modifier) and like the pre-bd90e0b73 C# order.
    let tick_modifier = args
        .source
        .buff
        .as_ref()
        .filter(|b| !b.tick_effects.is_empty() && b.duration != 0 && !args.source.buff_permanent)
        .map_or(1.0, |b| (b.tick / f64::from(b.duration)) as f32);
    if let Some(s) = skill {
        let per = |charges: i32, multiplier: f32| {
            charges as f32 * (multiplier + f32::from(s.level) * e.charged_level_mul)
        };
        if e.use_charged_buff {
            let effect = unit_combat::buff_of(&caster, e.charged_buff_id);
            let charges = effect.as_ref().map_or(0, |b| b.charge);
            min += per(charges, e.charged_mul);
            max += per(charges, e.charged_mul);
            if let Some(b) = effect {
                buffs::exit(server, &caster, b.index, false);
            }
        }
        if e.use_target_charged_buff {
            let effect = unit_combat::buff_of(&trg, e.target_charged_buff_id);
            let charges = effect.as_ref().map_or(0, |b| b.charge);
            min += per(charges, e.target_charged_mul);
            max += per(charges, e.target_charged_mul);
            if let Some(b) = effect {
                buffs::exit(server, &trg, b.index, false);
            }
        }
    }
    // Preserve the existing standalone fixed-damage override. Combined fixed/percent
    // descriptors (4821, 4944, 6198, ...) contribute both terms to the base above.
    let standalone_fixed = e.use_fixed_damage && !e.use_percent_damage;
    if standalone_fixed {
        min = e.fixed_min as f32;
        max = e.fixed_max as f32;
    }
    // A buff trigger is a one-shot event, not a periodic tick, so its standalone fixed value
    // stays whole; HealEffect likewise special-cases `IsTrigger` instead of the tick share.
    if !(standalone_fixed && args.source.is_trigger) {
        min *= tick_modifier;
        max *= tick_modifier;
    }
    // Native 1.2 sub_3941B030 / sub_39354450: a buff source
    // uses BuffAttribute::Damage (3), including fixed damage; it is not a skill modifier.
    if let Some(b) = args.source.buff.as_ref().filter(|_| skill.is_none()) {
        let tags = server.game_data.systems.skills.buff_tags(b.id);
        caster.with_unit(|u| {
            let modifiers = &u.unit().buff_modifiers;
            let apply = |value: f32| {
                modifiers
                    .apply(
                        b.id,
                        tags,
                        crate::models::unit::BuffAttribute::Damage,
                        f64::from(value),
                    )
                    .max(0.0)
                    .min(f64::from(i32::MAX)) as f32
            };
            min = apply(min);
            max = apply(max);
        });
    }
    let mut final_damage = rand_float(min, max);
    let target_buff_synergy =
        e.target_buff_tag_id > 0 && buffs::check_buff_tag(server, &trg, e.target_buff_tag_id);
    if target_buff_synergy {
        final_damage *= e.target_buff_bonus_mul;
    }
    let battle_resist = ts[1] as i32;
    if caster.as_player().is_some() && trg.as_player().is_some() {
        final_damage *= 1.0 - battle_resist as f32 / (8000.0 + battle_resist as f32);
    }
    // Player -> NPC level bonus (formulas row 20), the archery close-range penalty
    // (formulas row 12) and the height advantage (formulas row 11), next to the other flat
    // damage multipliers.
    // Authored fixed values and percent-of-HP rows keep their exact value; the bonuses scale
    // only the weapon / level damage base. A non-fixed DoT row gets them like a direct hit;
    // heals use `heal()` and never reach this function (compact `damage_effects` has no `Heal`
    // type, so no damage-type guard is needed).
    if !e.use_fixed_damage && !e.use_percent_damage {
        final_damage *= level_damage_multiplier(server, &caster, &trg);
        final_damage *= range_damage_multiplier(server, &caster, &trg, &args.source);
        final_damage *= height_damage_multiplier(server, e, &caster, &trg, &args.source);
    }
    let flex_bonus = if flexibility <= 0 {
        0.0
    } else if let Some(formula) = server
        .game_data
        .formulas
        .get_formula_by_kind(FormulaKind::FlexibilityBonus)
    {
        let params: HashMap<&str, f64> = [("flexibility", f64::from(flexibility))].into();
        let raw = formula.evaluate(&params);
        if raw.is_finite() {
            (raw / 10.0).max(0.0) as f32
        } else {
            0.0
        }
    } else {
        (flexibility / 100) as f32
    };
    match hit_type {
        SkillHitType::MeleeCritical => {
            final_damage *= 1.0 + (cs[14] as f32 - flex_bonus).max(0.0) / 100.0
        }
        SkillHitType::RangedCritical => {
            final_damage *= 1.0 + (cs[15] as f32 - flex_bonus).max(0.0) / 100.0
        }
        SkillHitType::SpellCritical => {
            final_damage *= 1.0 + (cs[16] as f32 - flex_bonus).max(0.0) / 100.0
        }
        _ => {}
    }
    let mut reduction_mul = 1.0f32;
    match damage_type {
        Some(DamageType::Melee) => {
            let armor = (ts[2] as f32 - cs[17] as f32).max(0.0);
            reduction_mul = 1.0 - armor / (armor + 5300.0);
            final_damage *= ts[4] as f32;
        }
        Some(DamageType::Ranged) => {
            let armor = (ts[2] as f32 - cs[17] as f32).max(0.0);
            reduction_mul = 1.0 - armor / (armor + 5300.0);
            final_damage *= ts[5] as f32;
        }
        Some(DamageType::Magic) => {
            let armor = (ts[3] as f32 - cs[18] as f32).max(0.0);
            reduction_mul = 1.0 - armor / (armor + 5300.0);
            final_damage *= ts[6] as f32;
        }
        _ => final_damage *= ts[7] as f32,
    }
    let value = ((final_damage * reduction_mul) as i32).max(0);
    // Native 1.2 damage diagnostic sub_39898330 (x2game12.c:1984147-1984167)
    // multiplies the already integer damage, truncates, then enforces minimum 1.
    // The final floor is unconditional in this landed-hit diagnostic, including
    // multiplier 1. Misses and immunity returned above; only opted-in plots scale.
    let landed = aoe_multiplier
        .map_or(value, |multiplier| (value as f32 * multiplier) as i32)
        .max(1);
    // Server policy: hits on an abandoned house remove a fixed share of its maximum HP. Applied
    // before the packet, reflection and `reduce_current_hp` so the client sees the real damage.
    // Life/mana steal keep using the unscaled hit, so striking an abandoned house is no heal.
    let value = crate::systems::housing::abandoned_house_hit_damage(server, &trg, &caster, landed);
    let value = crate::systems::instances::encounters::howling_abyss::fire_tornado_damage(
        server,
        skill.map(|s| s.template.id),
        &caster,
        &trg,
        value,
    );
    let absorbed = ((final_damage * (1.0 - reduction_mul)) as i32).max(0);
    let health_stolen = ((landed as f32 * (e.health_steal_ratio as f32 / 100.0)) as i32).max(0);
    let mana_stolen = ((landed as f32 * (e.mana_steal_ratio as f32 / 100.0)) as i32).max(0);
    let caster_t = Target::Obj(caster.clone());
    let driver = mounted_driver_target(server, &caster, args.caster_caster);
    let relation_source = driver.as_ref().unwrap_or(&caster_t);
    let trg_t = Target::Obj(trg.clone());
    let test_drive = matches!(args.cast, CastAction::Buff { buff_id: 6151, .. });
    let house_removal =
        crate::systems::housing::is_abandoned_house_removal_damage(server, e.id, args);
    if !test_drive
        && !house_removal
        && !scripted_npc_removal(server, e, args, &caster, &trg)
        && !skill
            .map(|s| s.template.id)
            .is_some_and(|id| super::super::relation::grimghast_magic_fire_target(id, &trg))
        && !can_attack(server, relation_source, &trg_t)
    {
        return;
    }
    // `buffs.immune_damage` threshold immunity: a flagged buff such as Physical Resist Potion
    // (275, 50) or Perfect Defense (2071, 2000) ignores only hits at or below its value. The
    // comparison uses the final post-mitigation hit that `reduce_current_hp` would apply.
    if !bypass_hound_immunity
        && buffs::damage_immune_threshold(server, &trg, damage_type)
            .is_some_and(|limit| i64::from(value) <= limit)
    {
        let mut p = SCUnitDamagedPacket::new(
            args.cast,
            args.caster_caster,
            caster.obj_id(),
            trg.obj_id(),
            0,
            0,
        );
        p.hit_type = SkillHitType::Immune;
        broadcast_with_subject(server, &trg, Some(&caster), &p, false);
        return;
    }
    // Friendly-fire crime attribution runs before HP changes so a one-shot lethal hit still
    // records the assault initiator before death callbacks run.
    if value > 0
        && e.check_crime
        && !server.systems.skills.config().god_mode
        && trg
            .with_unit(|u| !u.unit().god_mode && !u.unit().is_dead())
            .unwrap_or(false)
        && relation_to(server, relation_source, &trg_t) == RelationState::Friendly
    {
        let owners = unit_combat::unlawful_attack_owners(server, &caster, &trg);
        if let Some((attacker, _)) = &owners {
            let source = WorldObject::from(attacker);
            unit_combat::set_criminal_state(server, &source, true, &trg);
        }
        // 3.5 `NpcGuardRules.NotifyPvpAggression(caster, trg)` on a friendly PvP hit.
        crate::systems::ai::behaviors::notify_pvp_aggression(server, &caster, &trg);
        if let Some((attacker, victim)) = owners {
            let source = WorldObject::from(&attacker);
            let first_assault = {
                let mut victim = victim.data();
                let assaults = &mut victim.skill_char.assaulted_by;
                if assaults.contains(&attacker.character_id) {
                    false
                } else {
                    assaults.push(attacker.character_id);
                    true
                }
            };
            if first_assault {
                attacker
                    .data()
                    .skill_char
                    .assault_on
                    .push(victim.character_id);
                server.systems.skills.ext.social().evidence_from_damage(
                    server,
                    &source,
                    &WorldObject::from(&victim),
                );
            }
        }
    }
    // Reflection is part of the landed hit: it is applied before the victim's own HP change
    // and uses the pre-absorption amount, like the `Damaged` event below. Internal damage modes
    // (test drive, abandoned-house removal) and GM damage (which bypasses this function) never
    // reflect.
    if !test_drive && !house_removal {
        apply_reflection(server, &trg, &caster, damage_type, value);
    }
    let vehicle_operator = skill
        .filter(|_| caster.as_slave().is_some())
        .and_then(|s| s.state().vehicle_operator.clone());
    let now = now_ms();
    let target_hp_now = trg.with_unit(|u| u.unit().hp).unwrap_or(target_hp);
    let will_die = value >= target_hp_now;
    // Enter combat before applying damage (`4af9625`): battle state must exist before the
    // damage/death packets, AI notification and death callbacks run.
    if e.engage_combat && target_hp_now > 0 {
        unit_combat::enter_combat_activity(server, &trg, now);
        unit_combat::enter_combat_activity(server, &caster, now);
    }
    if let (Some(tp), Some(_)) = (trg.as_player(), caster.as_player()) {
        let mut c = tp.data();
        let hp = &mut c.skill_char.hostile_players;
        match hp.iter_mut().find(|(id, _)| *id == caster.obj_id()) {
            Some(e) => e.1 = now,
            None => hp.push((caster.obj_id(), now)),
        }
    }
    caster.with_unit(|u| {
        let u = u.unit_mut();
        u.summarize_damage = u.summarize_damage.saturating_add(value);
    });
    // Register aggro / SCAiAggro before damage; the victim may die in ReduceCurrentHp.
    let npc_ignored_damage =
        trg.as_npc().is_some() && unit_combat::npc_ignores_damage(server, &trg);
    if let Some(n) = trg.as_npc() {
        if e.engage_combat {
            let summarize = caster.with_unit(|u| u.unit().summarize_damage).unwrap_or(0);
            send_to_players(
                server,
                &[trg.clone(), caster.clone()],
                &SCAiAggroPacket::single(trg.obj_id(), caster.obj_id(), summarize),
            );
        }
        // Npc.OnDamageReceived: aggro + AI (npc subsystem). Tagging is credited after
        // ReduceCurrentHp with the accepted HP loss (`#175`). Dead / Returning / NoFight
        // NPCs ignore the event before AddUnitAggro (4af9625).
        if !npc_ignored_damage {
            let threat = ((value as f32 * e.aggro_multiplier) as i32).max(0);
            unit_combat::add_damage_threat_with_combat_and_credit(
                server,
                &trg,
                &caster,
                threat,
                e.engage_combat,
                vehicle_operator.as_ref(),
            );
            // `if (AggroTable.IsEmpty) return;`: a blocked attacker clears its own entry in
            // AddUnitAggro; when nothing remains, do not notify the AI. Zero-threat damage
            // still notifies the AI (C# inserts a zero entry even though Rust's credit-only
            // path leaves the table empty).
            let aggro_empty = trg
                .with_unit(|u| u.unit().skill_state.aggro_table.is_empty())
                .unwrap_or(true);
            let attacker_blocked = buffs::check_buff_tag(server, &caster, tags::NO_FIGHT)
                || buffs::check_buff_tag(server, &caster, tags::RETURNING);
            // The AI damage notification can transition directly into its attack behavior.
            if e.engage_combat && !(aggro_empty && attacker_blocked) {
                server
                    .systems
                    .skills
                    .ext
                    .npcs()
                    .npc_damage_received(server, n, &caster, value);
            }
        }
    }
    let mut p = SCUnitDamagedPacket::new(
        args.cast,
        args.caster_caster,
        caster.obj_id(),
        trg.obj_id(),
        value,
        absorbed,
    );
    p.holdable_id = holdable.map_or(0, |h| h.holdable_id as u8);
    p.hit_type = hit_type;
    p.is_synergy = e.synergy || target_buff_synergy;
    // A lethal damage packet must not be delayed behind SCUnitDeath.
    if will_die {
        broadcast_with_subject(server, &trg, Some(&caster), &p, true);
    }
    let damage_to_health = unit_combat::reduce_current_hp_with_credit(
        server,
        &trg,
        Some(&caster),
        value,
        KillReason::Damage,
        damage_type,
        vehicle_operator.as_ref(),
    );
    // A lethal hit already recorded its accepted damage in PostUpdateCurrentHp before the
    // death callbacks; a surviving NPC gets the same accepted-damage tag here.
    if damage_to_health > 0
        && trg.as_npc().is_some()
        && !npc_ignored_damage
        && trg.with_unit(|u| u.unit().hp > 0).unwrap_or(false)
    {
        unit_combat::add_tagger_for_damage(
            server,
            &trg,
            &caster,
            damage_to_health,
            vehicle_operator.as_ref(),
            false,
        );
    }
    if health_stolen > 0 || mana_stolen > 0 {
        let pts = caster.with_unit(|u| {
            let u = u.unit_mut();
            u.hp = u.max_hp.min(u.hp.saturating_add(health_stolen));
            u.mp = u.max_mp.min(u.mp.saturating_add(mana_stolen));
            (u.hp, u.mp)
        });
        if let Some((hp, mp)) = pts {
            broadcast(
                server,
                &caster,
                &SCUnitPointsPacket {
                    obj_id: caster.obj_id(),
                    hp,
                    mp,
                    high_ability_rsc: ability_resource::current(&caster),
                },
                true,
            );
        }
    }
    // Item procs of the hit (attacker kinds 1-8, victim kinds 9-16), before the combat buffs as
    // in `DamageEffect.Apply`; a proc skill's own damage is guarded by `procs::proc_casting`.
    if e.fire_proc {
        crate::systems::economy::procs::roll_damage(server, &caster, &trg, damage_type, hit_type);
    }
    trigger_combat_buffs(server, &caster, &caster, &trg, hit_type, false);
    trigger_combat_buffs(server, &trg, &caster, &trg, hit_type, false);
    let duel_finishing_victim = trg.as_player().and_then(|tp| {
        let c = tp.data();
        (c.unit.is_in_duel && c.unit.hp == 1).then_some(tp.character_id)
    });
    if !will_die {
        match packets {
            Some(b)
                if duel_finishing_victim.is_none()
                    && !crate::world::visibility::is_gm_invisible(&trg) =>
            {
                b.add(&p)
            }
            _ => broadcast_with_subject(server, &trg, Some(&caster), &p, true),
        }
    }
    // Emit `SCUnitDamagedPacket` above BEFORE stopping the duel so the client always receives the
    // final damage frame before `SCDuelEndedPacket` and `SCCombatClearedPacket` (`#393` `#1100`).
    if let Some(victim_id) = duel_finishing_victim {
        server
            .systems
            .social
            .duels
            .finish_if_decided(server, victim_id);
    }
    // 10.x aggro-link guard help (Z:823528-823950) runs on the victim's hostile-aggro event.
    // An NPC victim reaches it from its own AI (`update_aggro_help`); players, mates and slaves
    // have no victim AI, so the damage applies it here (the caller-side gate re-checks
    // `system_factions.guard_help` before scanning around the victim). Misses, immunity and
    // other no-damage paths returned above, and a zero hit never pulls a guard.
    // Pulling a guard through this path would start combat for the attacker.
    if e.engage_combat && trg.as_npc().is_none() && value > 0 {
        crate::systems::ai::behaviors::update_guard_help(server, &trg, &caster);
    }
    buffs::fire_unit_event_with(
        server,
        caster.obj_id(),
        BuffEventTriggerKind::Attack,
        Some(&caster),
        Some(&trg),
        0,
    );
    buffs::fire_unit_event_with(
        server,
        trg.obj_id(),
        BuffEventTriggerKind::Attacked,
        Some(&caster),
        Some(&trg),
        0,
    );
    if value > 0 {
        buffs::fire_unit_event_with(
            server,
            caster.obj_id(),
            BuffEventTriggerKind::Damage,
            Some(&caster),
            Some(&trg),
            value,
        );
        if let Some(kind) = match damage_type {
            Some(DamageType::Melee) => Some(BuffEventTriggerKind::DamageMelee),
            Some(DamageType::Ranged) => Some(BuffEventTriggerKind::DamageRanged),
            Some(DamageType::Magic) => Some(BuffEventTriggerKind::DamageSpell),
            Some(DamageType::Siege) => Some(BuffEventTriggerKind::DamageSiege),
            _ => None,
        } {
            buffs::fire_unit_event_with(
                server,
                caster.obj_id(),
                kind,
                Some(&caster),
                Some(&trg),
                value,
            );
        }
        buffs::remove_on_damage(server, &caster, args, damage_type, false);
        fire_damaged_events(server, &caster, &trg, damage_type, value);
        buffs::remove_on_damage(server, &trg, args, damage_type, true);
    }
    if let Some(cp) = caster.as_player() {
        let mut target = durability_targets::ALL_WEAPONS;
        if e.use_mainhand_weapon {
            target = durability_targets::PRIMARY_WEAPON;
        }
        if e.use_offhand_weapon {
            target = durability_targets::SECONDARY_WEAPON;
        }
        if e.use_ranged_weapon {
            target = durability_targets::RANGED_WEAPON;
        }
        let cfg = server.systems.skills.config();
        let mut rate = if trg.as_player().is_some() {
            cfg.pvp_durability_loss_rate
        } else {
            cfg.pve_durability_loss_rate
        };
        if rate > 0.0 {
            rate *= items.durability_decrement_chance(server);
            items.durability_loss(server, cp, 1, target, rate);
        }
    }
    let _ = equip_slot::MAINHAND;
}

fn fire_damaged_events(
    server: &GameServer,
    source: &WorldObject,
    target: &WorldObject,
    damage_type: Option<DamageType>,
    value: i32,
) {
    buffs::fire_unit_event_with(
        server,
        target.obj_id(),
        BuffEventTriggerKind::Damaged,
        Some(source),
        Some(target),
        value,
    );
    let typed = match damage_type {
        Some(DamageType::Melee) => Some(BuffEventTriggerKind::DamagedMelee),
        Some(DamageType::Ranged) => Some(BuffEventTriggerKind::DamagedRanged),
        Some(DamageType::Magic) => Some(BuffEventTriggerKind::DamagedSpell),
        Some(DamageType::Siege) => Some(BuffEventTriggerKind::DamagedSiege),
        _ => None,
    };
    if let Some(kind) = typed {
        buffs::fire_unit_event_with(
            server,
            target.obj_id(),
            kind,
            Some(source),
            Some(target),
            value,
        );
    }
}

/// Fixed damage from a doodad (environmental hazard / poison cloud) uses only the target's
/// defensive attributes and combat/buff events.
fn environmental_damage(
    server: &GameServer,
    effect: &DamageEffect,
    args: &EffectArgs<'_>,
    source: &WorldObject,
    target: &WorldObject,
    blocked_fish: bool,
    packets: Option<&mut CompressedGamePackets>,
) {
    let damage_type = DamageType::from_raw(i64::from(effect.damage_type));
    if !blocked_fish {
        buffs::remove_on_attack(server, target, args, damage_type, true);
    }
    let god_mode = target
        .with_unit(|unit| unit.unit().god_mode)
        .unwrap_or(false)
        || (target.as_player().is_some() && server.systems.skills.config().god_mode);
    let immune =
        blocked_fish || god_mode || buffs::check_damage_immune(server, target, damage_type);
    let (hit_type, value, absorbed) = if immune {
        (SkillHitType::Immune, 0, 0)
    } else {
        use StatKind as S;
        let (hit_type, incoming) = match damage_type {
            Some(DamageType::Melee) => (SkillHitType::MeleeHit, S::IncomingMeleeDamageMul),
            Some(DamageType::Magic) => (SkillHitType::SpellHit, S::IncomingSpellDamageMul),
            Some(DamageType::Ranged) => (SkillHitType::RangedHit, S::IncomingRangedDamageMul),
            _ => (SkillHitType::RangedHit, S::IncomingDamageMul),
        };
        let mut damage = rand_float(effect.fixed_min as f32, effect.fixed_max as f32);
        if let Some(buff) = args
            .source
            .buff
            .as_ref()
            .filter(|buff| !buff.tick_effects.is_empty() && !args.source.buff_permanent)
        {
            if buff.duration > 0 {
                damage *= (buff.tick / f64::from(buff.duration)) as f32;
            }
        }
        let (incoming, reduction) = if damage_type == Some(DamageType::Siege) {
            (stat(server, target, incoming), 1.0)
        } else {
            let defense = if damage_type == Some(DamageType::Magic) {
                S::MagicResistance
            } else {
                S::Armor
            };
            let target_stats = stats(server, target, &[incoming, defense]);
            let resistance = (target_stats[1] as f32).max(0.0);
            (target_stats[0], 5300.0 / (5300.0 + resistance))
        };
        damage *= incoming as f32;
        let value = ((damage * reduction) as i32).max(0);
        let absorbed = ((damage * (1.0 - reduction)) as i32).max(0);
        if buffs::damage_immune_threshold(server, target, damage_type)
            .is_some_and(|limit| i64::from(value) <= limit)
        {
            (SkillHitType::Immune, 0, 0)
        } else {
            unit_combat::reduce_current_hp(server, target, Some(source), value, KillReason::Damage);
            if value > 0 {
                buffs::remove_on_damage(server, target, args, damage_type, true);
            }
            if effect.engage_combat {
                let alive = target.with_unit(|unit| unit.unit().hp > 0).unwrap_or(false);
                if alive {
                    unit_combat::enter_combat_activity(server, target, now_ms());
                } else {
                    unit_combat::set_in_battle(server, target, false);
                }
            }
            (hit_type, value, absorbed)
        }
    };
    let mut packet = SCUnitDamagedPacket::new(
        args.cast,
        args.caster_caster,
        source.obj_id(),
        target.obj_id(),
        value,
        absorbed,
    );
    packet.hit_type = hit_type;
    match packets {
        Some(builder) if !crate::world::visibility::is_gm_invisible(target) => builder.add(&packet),
        _ => broadcast_with_subject(server, target, Some(source), &packet, true),
    }
    if hit_type != SkillHitType::Immune {
        buffs::fire_unit_event_with(
            server,
            target.obj_id(),
            BuffEventTriggerKind::Attacked,
            Some(source),
            Some(target),
            0,
        );
        if value > 0 {
            fire_damaged_events(server, source, target, damage_type, value);
        }
    }
}

/// `HighAbilityResourceEffect.Apply`: target unit if it is a unit, else the caster unit;
/// adds a uniform value in `[min(min, max), max(min, max)]` (inclusive).
pub fn high_ability_resource(
    server: &GameServer,
    e: &HighAbilityResourceEffect,
    args: &EffectArgs<'_>,
) {
    let unit = args
        .target
        .as_obj()
        .filter(|o| o.is_unit())
        .or_else(|| args.caster.as_ref().filter(|o| o.is_unit()));
    let Some(unit) = unit else {
        return;
    };
    let minimum = e.min_high_ability_resource.min(e.max_high_ability_resource);
    let maximum = e.min_high_ability_resource.max(e.max_high_ability_resource);
    let amount = if minimum == maximum {
        minimum
    } else {
        rand::thread_rng().gen_range(i64::from(minimum)..=i64::from(maximum)) as i32
    };
    ability_resource::change(server, unit, amount);
}

/// `HealEffect.Apply`.
pub fn heal(
    server: &GameServer,
    e: &HealEffect,
    args: &EffectArgs<'_>,
    packets: Option<&mut CompressedGamePackets>,
) {
    // The second Pet Dual-Recovery Potion (item 27387) is wired to a generic
    // Pet Heal effect in the compact data, but the item describes the same HP/MP recovery.
    if matches!(
        args.caster_caster,
        SkillCaster::Item {
            item_template_id: 27_387,
            ..
        }
    ) && args
        .source
        .skill()
        .is_some_and(|skill| skill.id == super::super::skill::PET_DUAL_RECOVERY_ALT)
    {
        super::special::heal_pet(server, args, [20, 20, 0, 0]);
        return;
    }
    let Some(trg) = args.target.as_obj().filter(|o| o.is_unit()).cloned() else {
        return;
    };
    if trg.as_slave().is_some() && !e.slave_applicable {
        return;
    }
    if trg.with_unit(|u| u.unit().hp).unwrap_or(0) <= 0 {
        return;
    }
    let Some(caster) = args.caster.clone() else {
        tracing::error!(
            "HealEffect {} without a caster (NullReferenceException)",
            e.id
        );
        return;
    };
    use StatKind as S;
    let cs = stats(
        server,
        &caster,
        &[
            S::LevelDps,
            S::HDps,
            S::HDpsInc,
            S::HealCritical,
            S::HealCriticalBonus,
            S::HealMul,
        ],
    );
    let mut min = 0.0f32;
    let mut max = 0.0f32;
    let (mut level_min, mut level_max) = (0.0f32, 0.0f32);
    if e.use_level_heal {
        let lvl_md = cs[0] as f32 * e.level_md;
        let (a, b) = level_range(
            lvl_md,
            args.source.skill_level(),
            e.level_va_start,
            e.level_va_end,
        );
        level_min += a;
        level_max += b;
    }
    max += (cs[1] as i32 as f32 + cs[2] as i32 as f32) * 0.001 * e.dps_multiplier;
    let cast_time_mod = args.source.skill().map_or(0, |s| s.template.casting_time);
    let min_cast_bonus = if cast_time_mod <= 1000 {
        if min > 0.0 {
            min
        } else {
            1000.0
        }
    } else {
        cast_time_mod as f32
    };
    let variable = max * min_cast_bonus * 0.001;
    min = variable + level_min;
    max = variable + level_max;
    let mut tick_modifier = 1.0f32;
    if let Some(b) = &args.source.buff {
        if !b.tick_effects.is_empty() && b.duration != 0 && !args.source.buff_permanent {
            tick_modifier = (b.tick / f64::from(b.duration)) as f32;
        }
    }
    min *= tick_modifier;
    max *= tick_modifier;
    if e.use_charged_buff {
        if let Some(b) = unit_combat::buff_of(&caster, e.charged_buff_id) {
            min += e.charged_mul * b.charge as f32;
            max += e.charged_mul * b.charge as f32;
            buffs::exit(server, &caster, b.index, false);
        }
    }
    let critical = rand_float(0.0, 100.0) < cs[3] as f32;
    let mut value = rand_float(min, max) as i32;
    if critical {
        value = (value as f32 * (1.0 + cs[4] as f32 / 100.0)) as i32;
        trigger_combat_buffs(
            server,
            &caster,
            &caster,
            &trg,
            SkillHitType::SpellCritical,
            true,
        );
    }
    let incoming = stat(server, &trg, S::IncomingHealMul) as f32;
    value = (value as f32 * incoming) as i32;
    if e.use_fixed_heal {
        let Some(v) = rand_int(e.fixed_min, e.fixed_max) else {
            tracing::error!(
                "HealEffect {}: fixed_min > fixed_max (ArgumentOutOfRangeException)",
                e.id
            );
            return;
        };
        value = v;
        if args.source.buff.is_some() && args.source.is_trigger {
            value = (value as f32 / 1000.0 * args.source.amount as f32) as i32;
        } else {
            value = (value as f32 * tick_modifier) as i32;
        }
    }
    if e.percent && !args.source.is_trigger {
        let maximum = trg.with_unit(|u| u.unit().max_hp).unwrap_or(0).max(0);
        value = (i64::from(value) * i64::from(maximum) / 1000).clamp(0, i64::from(i32::MAX)) as i32;
    }
    value = (value as f32 * cs[5] as f32) as i32;
    if let Some(skill) = args.source.skill() {
        // Native 1.2 sub_3941A460: Heal (12) follows HealMul, for fixed and
        // computed healing alike. Reuse the cache's percent/value conventions.
        value = super::super::skill::apply_skill_modifiers(
            server,
            skill,
            &caster,
            crate::models::unit::SkillAttribute::Heal,
            f64::from(value),
        )
        .max(0.0)
        .min(f64::from(i32::MAX)) as i32;
    }
    if let Some(p) = caster.as_player() {
        if e.actability_group_id > 0 {
            let act = p
                .data()
                .actability
                .actabilities
                .iter()
                .find(|a| a.id == e.actability_group_id)
                .copied();
            if let Some(a) = act {
                if e.actability_step != 0 {
                    let steps = a.point / e.actability_step;
                    if e.actability_add != 0.0 {
                        value += (steps as f32 * e.actability_add) as i32;
                    }
                    if e.actability_mul != 0.0 {
                        value += (value as f32 * steps as f32 * e.actability_mul) as i32;
                    }
                } else {
                    tracing::error!(
                        "HealEffect {}: actability_step 0 (DivideByZeroException)",
                        e.id
                    );
                }
            }
        }
    }
    // A heal that computes no positive health restores nothing: send no heal/points packet and
    // leave the HP unchanged. The 2026-11-08 bot run's buff 399 ticks (HealEffect 61, level heal
    // with the native NPC `LevelDps` of -8 at ability level 0) produced `SCUnitHealedPacket`
    // values of -1 and *removed* one HP per tick.
    if value <= 0 {
        tracing::debug!(
            effect = e.id,
            target = trg.obj_id(),
            value,
            "HealEffect: no positive heal"
        );
        return;
    }
    let hit = if critical {
        HealHitType::CriticalHealHit
    } else {
        HealHitType::HealHit
    };
    let packet = SCUnitHealedPacket {
        cast_action: args.cast,
        skill_caster: args.caster_caster,
        target_id: trg.obj_id(),
        heal_type: HealType::Health,
        heal_hit_type: hit,
        value,
    };
    match packets {
        Some(b) if !crate::world::visibility::is_gm_invisible(&trg) => b.add(&packet),
        _ => broadcast_with_subject(server, &trg, Some(&caster), &packet, true),
    }
    let mate_injured = trg.as_mate().is_some_and(|m| m.data().is_injured);
    let Some((old, hp, mp)) = trg.with_unit(|u| {
        let u = u.unit_mut();
        let old = u.hp;
        let max_allowed = if mate_injured { 1 } else { u.max_hp };
        u.hp = u.hp.saturating_add(value).min(max_allowed);
        (old, u.hp, u.mp)
    }) else {
        return;
    };
    broadcast(
        server,
        &trg,
        &SCUnitPointsPacket {
            obj_id: trg.obj_id(),
            hp,
            mp,
            high_ability_rsc: ability_resource::current(&trg),
        },
        true,
    );
    // PvP assist tracking: a healer on the target's side earns assist credit for the target's
    // next PvP kill (within 30s window).
    if let (Some(healer), Some(target)) = (caster.as_player(), trg.as_player()) {
        if healer.character_id != target.character_id && target.data().unit.is_in_battle {
            unit_combat::record_pvp_heal_from(target, healer.character_id);
        }
    }
    if !e.ignore_heal_aggro {
        unit_combat::on_abuser_healed(server, &trg, &caster, value);
    }
    unit_combat::post_update_current_hp(server, &trg, Some(&trg), old, hp, KillReason::Unknown);
}

/// `BuffEffect.Apply`.
pub fn buff_effect(server: &GameServer, e: &BuffEffect, args: &EffectArgs<'_>) {
    let Some(target) = args.target.as_obj().cloned() else {
        return;
    };
    let Some(buff_id) = e.buff_id else {
        tracing::warn!(
            "BuffEffect {} has no buff template (NullReferenceException)",
            e.id
        );
        return;
    };
    let Some(t) = server.game_data.systems.skills.buff(buff_id).cloned() else {
        return;
    };
    if target.with_unit(|u| u.unit().hp <= 0).unwrap_or(false) && !t.dead_applicable {
        return;
    }
    if target.is_unit() {
        if let Some(s) = args.source.skill() {
            if !args.source.always_hit
                && s.hit_type(target.obj_id()).is_some()
                && s.skill_missed(target.obj_id())
            {
                return;
            }
        }
    }
    let ok = super::chance_succeeds(e.chance);
    if let Some(c) = &args.caster {
        c.with_unit(|u| u.unit_mut().skill_state.condition_chance = ok);
    }
    if !ok {
        return;
    }
    if !buffs::can_apply_to(
        server,
        &target,
        &t,
        args.caster.as_ref(),
        args.source.skill(),
    ) {
        return;
    }
    let harmful = t.kind == 2;
    // Block player-applied harmful debuffs against non-attackable players/mates (e.g. peace zones),
    // while allowing legitimate self-applied debuffs (glider redeploy, alcohol, quest items, etc.).
    if harmful
        && matches!(target, WorldObject::Player(_) | WorldObject::Mate(_))
        && args.caster.as_ref().is_some_and(|caster| {
            !caster.same(&target)
                && caster.as_player().is_some()
                && !can_attack(server, &Target::Obj(caster.clone()), &args.target)
        })
    {
        return;
    }
    let ab_level = buffs::buff_ab_level(server, args.caster.as_ref(), args.source.skill());
    let mut b = buffs::new_buff(
        server,
        &t,
        args.caster.as_ref(),
        &args.caster_caster,
        args.source.skill(),
        now_ms(),
    );
    b.ab_level = ab_level;
    // A DoT belongs to the shot that applied it: capture the close-range factor now, so its
    // ticks do not depend on where the target stands when they land.
    if let (Some(caster), Some(skill)) = (args.caster.as_ref(), args.source.skill()) {
        b.range_damage_multiplier =
            range_multiplier_for_skill(server, caster, &target, skill.template.id);
    }
    // The height factor belongs to the application too. It is scoped by the damage effect's own
    // `adjust_damage_by_height` flag, not by the skill, so it is captured for every caster.
    if let Some(caster) = args.caster.as_ref() {
        b.height_damage_multiplier = height_multiplier_at_application(server, caster, &target);
    }
    buffs::add_buff(server, &target, b, 0, 0);
    // 3.5 `BuffEffect`: a bad debuff notifies nearby special guards of the PvP aggression.
    if t.kind == 2 && target.is_unit() {
        if let Some(caster) = args.caster.as_ref() {
            crate::systems::ai::behaviors::notify_pvp_aggression(server, caster, &target);
        }
    }
    let relation = args.caster.as_ref().map_or(RelationState::Neutral, |c| {
        relation_to(server, &Target::Obj(c.clone()), &args.target)
    });
    let owner_pvp_exception = |owner: &crate::world::PlayerRef| {
        owner.data().unit.is_in_duel
            || server
                .systems
                .instances
                .instant_games
                .current(owner)
                .is_some()
    };
    let target_owner = owner_character(server, &target);
    let pvp_exception = args
        .caster
        .as_ref()
        .and_then(|c| owner_character(server, c))
        .as_ref()
        .is_some_and(owner_pvp_exception)
        || target_owner.as_ref().is_some_and(owner_pvp_exception)
        || target.with_base_unit(|b| {
            b.buffs().check_buff(buff_constants::WANTED)
                || b.buffs().check_buff(buff_constants::RETRIBUTION)
        });
    if t.kind == 2
        && args.source.buff.is_none()
        && target.as_npc().is_none()
        && relation == RelationState::Friendly
        && args.caster.as_ref().is_some_and(|c| !c.same(&target))
        && !pvp_exception
    {
        if let Some(c) = args.caster.as_ref().filter(|c| c.is_unit()) {
            unit_combat::set_criminal_state(server, c, true, &target);
        }
    }
}

/// `DispelEffect.Apply`.
pub fn dispel(server: &GameServer, e: &DispelEffect, args: &EffectArgs<'_>) {
    const COMETS_BOON_DISPEL: u32 = 594;
    const INSPIRED_TAG: u32 = 108;
    let Some(target) = args.target.as_obj().cloned() else {
        return;
    };
    if e.buff_tag_id > 0 && !buffs::check_buffs_by_tag(server, &target, e.buff_tag_id) {
        return;
    }
    let Some(caster) = args.caster_target() else {
        tracing::error!(
            "DispelEffect {} without a caster (NullReferenceException)",
            e.id
        );
        return;
    };
    let relation = relation_to(server, &caster, &args.target);
    let attackable = can_attack(server, &caster, &args.target);
    if e.dispel_count > 0 && attackable {
        buffs::remove_buffs_by_kind(server, &target, 1, e.dispel_count, e.buff_tag_id);
    }
    // A cure is a friendly action. A hostile dispel on a target that merely fails the attack
    // gate (Peace, no-PvP instance, zone protection) must do nothing: without the relation
    // check the `cure_count` branch removed the protected player's bad buffs for the attacker.
    if e.cure_count > 0 && !attackable && relation != RelationState::Hostile {
        let count = if e.id == COMETS_BOON_DISPEL && e.buff_tag_id == INSPIRED_TAG {
            i32::MAX
        } else {
            e.cure_count
        };
        buffs::remove_buffs_by_kind(server, &target, 2, count, e.buff_tag_id);
    }
}

/// `RestoreManaEffect.Apply`.
pub fn restore_mana(server: &GameServer, e: &RestoreManaEffect, args: &EffectArgs<'_>) {
    let Some(trg) = args.target.as_obj().filter(|o| o.is_unit()).cloned() else {
        return;
    };
    let mut min = 0i32;
    let mut max = 0i32;
    if e.use_fixed_value {
        min += e.fixed_min;
        max += e.fixed_max;
    }
    let mut unk = 0.0f32;
    let mut skill_level = 1;
    if let Some(s) = args.source.skill() {
        skill_level = (i32::from(s.level) - 1) * s.template.level_step + s.template.ability_level;
        if skill_level >= s.template.ability_level {
            unk = 0.15 * (skill_level - s.template.ability_level + 1) as f32;
        }
    }
    if e.use_level_value {
        let Some(c) = &args.caster else {
            tracing::error!("RestoreManaEffect {} without a caster", e.id);
            return;
        };
        let level_dps = stat(server, c, StatKind::LevelDps) as f32;
        let level_md = (unk + 1.0) * e.level_md;
        min += (level_dps * level_md + 0.5) as i32;
        max += ((((skill_level - 1) as f32
            * 0.020408163
            * (e.level_va_end - e.level_va_start) as f32
            + e.level_va_start as f32)
            * 0.01
            + 1.0)
            * level_dps
            * level_md
            + 0.5) as i32;
    }
    // An authored inversion (`fixed_min > fixed_max` or `level_va_start > level_va_end`) is a
    // data error and must still be reported even when the level term drives `max` to zero or
    // below. Checked before the non-positive no-op, which only covers the mirrored C# NPC
    // LevelDps bug (`ab_level` always 0 => -8, see systems/npcs/npc/stats.rs:167-168).
    let authored_inverted = (e.use_fixed_value && e.fixed_min > e.fixed_max)
        || (e.use_level_value && e.level_va_start > e.level_va_end);
    if min > max && authored_inverted {
        tracing::error!(
            "RestoreManaEffect {}: min > max (ArgumentOutOfRangeException)",
            e.id
        );
        return;
    }
    // A mana restore cannot produce a negative amount. RestoreManaEffect 68's
    // `level_va_start/end` 10 makes the mirrored negative NPC LevelDps produce a "max" smaller
    // than the "min" (2026-11-08 bot run: NPC 21787 casting skill 18501, 32 errors); this caster
    // has no positive range, so the effect is a no-op (logged at debug, not error).
    if max <= 0 {
        tracing::debug!(
            effect = e.id,
            min,
            max,
            "RestoreManaEffect: no positive mana restore"
        );
        return;
    }
    min = min.max(0);
    let Some(roll) = rand_int(min, max) else {
        tracing::error!(
            "RestoreManaEffect {}: min > max (ArgumentOutOfRangeException)",
            e.id
        );
        return;
    };
    let mut amount = f64::from(roll);
    if args.source.use_damage_amount && args.source.is_trigger {
        // `buff_triggers.use_damage_amount`: fixed_min/fixed_max are per-mille of the event's
        // damage amount (1.2 753 "Converts 3% of received damage to mana" = fixed 30). The
        // trigger rows also carry `percent` 't' as the per-mille marker, so the maximum-mana
        // scaling below must not run.
        amount = (amount / 1000.0 * f64::from(args.source.amount)).max(0.0);
    } else if e.percent {
        let maximum = trg.with_unit(|u| u.unit().max_mp).unwrap_or(0).max(0);
        amount = (amount * f64::from(maximum) / 1000.0).max(0.0);
    }
    // Finite periodic buffs store the total over the entire buff duration (e.g. Play Dead 649:
    // 600 permille over 60 s = 1%/s; Savory Soup 702: 600 over 30 s = 40/2 s; Meditate 455:
    // 360 permille over 9 s = 4%/s). Permanent buffs (duration == 0) must not be divided.
    if let Some(buff) = &args.source.buff {
        if !args.source.is_trigger
            && !args.source.buff_permanent
            && buff.duration > 0
            && buff.tick > 0.0
            && !buff.tick_effects.is_empty()
        {
            amount *= buff.tick.min(f64::from(buff.duration)) / f64::from(buff.duration);
        }
    }
    let value = amount.clamp(0.0, f64::from(i32::MAX)) as i32;
    broadcast_with_subject(
        server,
        &trg,
        args.caster.as_ref(),
        &SCUnitHealedPacket {
            cast_action: args.cast,
            skill_caster: args.caster_caster,
            target_id: trg.obj_id(),
            heal_type: HealType::Mana,
            heal_hit_type: HealHitType::HealHit,
            value,
        },
        true,
    );
    let Some((hp, mp)) = trg.with_unit(|u| {
        let u = u.unit_mut();
        u.mp = u.mp.saturating_add(value).min(u.max_mp);
        (u.hp, u.mp)
    }) else {
        return;
    };
    broadcast(
        server,
        &trg,
        &SCUnitPointsPacket {
            obj_id: trg.obj_id(),
            hp,
            mp,
            high_ability_rsc: ability_resource::current(&trg),
        },
        true,
    );
}

/// `ManaBurnEffect.Apply`.
pub fn mana_burn(server: &GameServer, e: &ManaBurnEffect, args: &EffectArgs<'_>) {
    let Some(caster) = &args.caster else {
        tracing::error!("ManaBurnEffect {} without a caster", e.id);
        return;
    };
    let mut min = e.base_min as f32;
    let mut max = e.base_max as f32;
    let lvl_md = stat(server, caster, StatKind::LevelDps) as f32 * e.level_md;
    let (a, b) = level_range(
        lvl_md,
        args.source.skill_level(),
        e.level_va_start,
        e.level_va_end,
    );
    min += a;
    max += b;
    if let Some(bt) = &args.source.buff {
        if !bt.tick_effects.is_empty() && bt.duration != 0 && !args.source.buff_permanent {
            min = (f64::from(min) * (bt.tick / f64::from(bt.duration))) as f32;
            max = (f64::from(max) * (bt.tick / f64::from(bt.duration))) as f32;
        }
    }
    let final_damage = rand_float(min, max);
    if let Some(trg) = args.target.as_obj().filter(|o| o.is_unit()) {
        let data = &server.game_data.systems.skills;
        let immune = trg.with_base_unit(|u| {
            u.buffs().effects.iter().any(|buff| {
                data.buff(buff.template.id)
                    .is_some_and(|template| template.mana_burn_immune)
            })
        });
        if immune {
            return;
        }
        unit_combat::reduce_current_mp(server, trg, final_damage as i32);
        let mut p = SCUnitDamagedPacket::new(
            args.cast,
            args.caster_caster,
            caster.obj_id(),
            trg.obj_id(),
            0,
            0,
        );
        p.mana_burn = final_damage as i32;
        broadcast_with_subject(server, trg, Some(caster), &p, true);
    }
}

/// `AggroEffect.Apply`.
pub fn aggro(server: &GameServer, e: &AggroEffect, args: &EffectArgs<'_>) {
    let Some(caster) = args.caster.as_ref().filter(|c| c.as_player().is_some()) else {
        return;
    };
    let Some(npc) = args.target.as_obj().filter(|t| t.as_npc().is_some()) else {
        return;
    };
    let mut min = 0.0f32;
    let mut max = 0.0f32;
    if e.use_level_aggro {
        let lvl_md = stat(server, caster, StatKind::LevelDps) as f32 * e.level_md;
        let (a, b) = level_range(
            lvl_md,
            args.source.skill_level(),
            e.level_va_start,
            e.level_va_end,
        );
        min += a;
        max += b;
    }
    if e.use_charged_buff {
        if let Some(b) = unit_combat::buff_of(caster, e.charged_buff_id) {
            min += e.charged_mul * b.charge as f32;
            max += e.charged_mul * b.charge as f32;
            buffs::exit(server, caster, b.index, false);
        }
    }
    if e.use_fixed_aggro {
        min += e.fixed_min as f32;
        max += e.fixed_max as f32;
    }
    let value = rand_float(min, max) as i32;
    send_to_players(
        server,
        &[caster.clone(), npc.clone()],
        &SCAiAggroPacket::single(caster.obj_id(), npc.obj_id(), value),
    );
    unit_combat::add_unit_aggro(server, npc, AggroKind::Damage, caster, value);
}

/// `FlyingStateChangeEffect.Apply` (`SCUnitFlyingStateChangedPacket`).
pub fn flying_state_change(server: &GameServer, template: &EffectTemplate, args: &EffectArgs<'_>) {
    let EffectTemplate::FlyingStateChange { flying_state, .. } = template else {
        return;
    };
    let Some(caster) = &args.caster else {
        return;
    };
    broadcast(
        server,
        caster,
        &super::super::packets::SCUnitFlyingStateChangedPacket {
            obj_id: caster.obj_id(),
            flying: *flying_state,
        },
        true,
    );
}

/// `SkillControllerTemplate.Apply`: runs the controller on the moved unit (`caster`, with
/// `target` as the reference point). Sticky Tongue and Vicious Implosion run server-side pulls
/// on affected units including players.
pub fn skill_controller(server: &GameServer, t: &SkillControllerTemplate, args: &EffectArgs<'_>) {
    let Some(caster) = args.caster.as_ref().filter(|c| c.is_unit()) else {
        return;
    };
    if t.id == STICKY_TONGUE_CONTROLLER && t.kind_id == SkillControllerKind::Leap as u32 {
        let Some(anchor) = args.target.as_obj().filter(|target| target.is_unit()) else {
            return;
        };
        if caster.transform().parent_obj_id != 0
            || super::super::npc_lasso::block_reason(server, anchor, caster).is_some()
        {
            return;
        }
    } else if t.id == VICIOUS_IMPLOSION_CONTROLLER && t.kind_id == SkillControllerKind::Leap as u32
    {
        let Some(anchor) = args.target.as_obj().filter(|target| target.is_unit()) else {
            return;
        };
        let Some(world) = world_of(server, caster) else {
            return;
        };
        if caster.same(anchor)
            || caster.with_unit(|unit| unit.unit().is_dead()) != Some(false)
            || caster.transform().has_parent()
            || caster
                .as_player()
                .is_some_and(|player| player.data().disabled_set_position)
            || !world_of(server, anchor).is_some_and(|anchor_world| world.id == anchor_world.id)
            || has_knockback_immunity(server, caster)
            || npc_non_pushable(server, caster)
        {
            return;
        }
    } else if let Some(player) = caster.as_player() {
        if encounters::is_amed_cannon_controller(t.id) {
            for encounter in encounter_hooks::all() {
                encounter.on_player_skill_controller(server, t, caster, player);
            }
        }
        return;
    }
    if args.target.as_obj().is_none() && !matches!(args.target, Target::Pos(_)) {
        tracing::warn!(
            "SkillControllerTemplate.Apply: target is null for sc_id={} kind={}, skipping",
            t.id,
            t.kind_id
        );
        return;
    }
    match controllers::create(server, t, caster, &args.target, 0.0, 0.0, 0.0, 0.0) {
        Some(sc) => controllers::activate(server, &sc),
        // WP-9 (combat-ai analysis, 2026-11-05): Rope (5), Anchor (6) and Flowgraph (8) have
        // no generic controller by design (Rope is handled by the harpoon family, Flowgraph is
        // test skill 23969 only, Anchor two monster skills), so this is an expected debug
        // message. Other unimplemented kinds stay warnings.
        None => {
            if matches!(t.kind_id, 5 | 6 | 8) {
                tracing::debug!(
                    "SkillControllerTemplate.Apply: factory returned null for sc_id={} kind={} — controller class not implemented",
                    t.id,
                    t.kind_id
                );
            } else {
                tracing::warn!(
                    "SkillControllerTemplate.Apply: factory returned null for sc_id={} kind={} — controller class not implemented",
                    t.id,
                    t.kind_id
                );
            }
        }
    }
}

/// Damage effect helper for the tests: the level-damage range of `DamageEffect`.
pub fn level_damage_range(
    level_dps: f32,
    level_md: f32,
    skill_level: i32,
    va_start: i32,
    va_end: i32,
) -> (f32, f32) {
    level_range(level_dps * level_md, skill_level, va_start, va_end)
}

#[cfg(test)]
#[path = "damage_pipeline_tests.rs"]
mod damage_pipeline_tests;
