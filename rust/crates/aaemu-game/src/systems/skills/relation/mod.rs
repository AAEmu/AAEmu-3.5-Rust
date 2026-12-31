//! Faction relations and attack permission: `SystemFaction.GetRelationState`,
//! `BaseUnit.GetRelationStateTo`, `BaseUnit.CanAttack`, `GetOwnerCharacter`,
//! `SkillTargetingUtil.FilterWithRelation` / `IsRelationValid`.

use std::collections::HashSet;

use crate::server::GameServer;
use crate::world::{now_ms, PlayerRef, WorldObject};

use super::geometry::Target;
use super::types::{RelationState, SkillCaster, SkillTargetRelation};
use super::{buffs, geometry};

mod ownership;
mod protection;

pub use self::ownership::{credited_player, owner_character, world_slave_driver};
pub use self::protection::{can_attack, protected_from, ramming_protected};

#[cfg(test)]
use crate::data::world_data::conflict_type;

/// `FactionsEnum` root factions.
const FACTION_NEUTRAL: u32 = 2;

/// `WorldManager.DefaultCombatTimeout` (seconds).
pub const DEFAULT_COMBAT_TIMEOUT_MS: i64 = 15_000;

fn relation_from_raw(v: u8) -> RelationState {
    RelationState::from_raw(i64::from(v)).unwrap_or(RelationState::Neutral)
}

/// `SystemFaction.GetRelationState(other)` for faction ids (0 / unknown ids = null factions).
/// Runtime nations are resolved by the social subsystem's shared implementation.
pub fn faction_relation(server: &GameServer, own: u32, other: u32) -> RelationState {
    relation_from_raw(crate::systems::social::faction::relation_state_live(
        server, own, other,
    ))
}

/// The faction id of a target (0 for position units / no faction).
pub fn faction_of(t: &Target) -> u32 {
    match t {
        Target::Obj(o) => o.with_base_unit(|b| b.faction_id()),
        Target::Pos(_) => 0,
    }
}

/// `BaseUnit.GetRelationStateTo(unit)`.
///
/// Inside the area of a running siege the two siege parties decide first: the attacking and the
/// defending participants are `Hostile` to each other (even two characters of one faction), the
/// participants of one party are `Friendly` (even of hostile factions), and everybody who is no
/// participant, or stands outside the area, keeps the faction relation
/// (`housing::dominion::hostility`). Every reader of the relation sees it: the skill target
/// filters, the hostile-only / friendly-only effect checks, the crime check and the PvP honor.
pub fn relation_to(server: &GameServer, a: &Target, b: &Target) -> RelationState {
    match crate::systems::housing::dominion::hostility::relation(server, a, b) {
        Some(siege) => siege.relation_state(),
        None => faction_relation(server, faction_of(a), faction_of(b)),
    }
}

/// `Character.IsActivelyHostile(target)`.
pub fn is_actively_hostile(me: &PlayerRef, target_obj_id: u32) -> bool {
    let now = now_ms();
    me.data()
        .skill_char
        .hostile_players
        .iter()
        .find(|(id, _)| *id == target_obj_id)
        .is_some_and(|(_, t)| t + DEFAULT_COMBAT_TIMEOUT_MS > now)
}

/// Driver of a mounted slave when a cast comes from `SkillCaster::Mount`, so
/// faction/hostility/crime rules reflect the operator rather than a neutral mount.
pub fn mounted_driver_target(
    server: &GameServer,
    caster: &WorldObject,
    skill_caster: SkillCaster,
) -> Option<Target> {
    if !matches!(skill_caster, SkillCaster::Mount { .. }) {
        return None;
    }
    let slave = caster.as_slave()?;
    let driver_id = slave
        .data()
        .attached_characters
        .iter()
        .find(|(point, _)| *point == crate::models::unit::attach_point::DRIVER)
        .map(|(_, id)| *id)?;
    server
        .world
        .character_by_obj_id(driver_id)
        .map(|driver| Target::Obj(WorldObject::from(driver)))
}

/// Kill switch `AAEMU_TARGETING_RULES=0` (`SkillTargetingUtil.UseRelationRules`).
fn targeting_rules_enabled() -> bool {
    std::env::var("AAEMU_TARGETING_RULES").map_or(true, |v| v != "0")
}

/// `SkillTargetRelationRules.PartyIncludes`: the caster itself (`ObjId`) or a team member.
fn party_includes(caster_obj_id: u32, target_obj_id: u32, is_member: impl Fn(u32) -> bool) -> bool {
    caster_obj_id == target_obj_id || is_member(target_obj_id)
}

/// `SkillTargetRelationRules.RaidIncludes`: the caster, a team member or any active mate.
fn raid_includes(
    caster_obj_id: u32,
    target_obj_id: u32,
    is_member: impl Fn(u32) -> bool,
    mate_obj_ids: &HashSet<u32>,
) -> bool {
    caster_obj_id == target_obj_id
        || is_member(target_obj_id)
        || mate_obj_ids.contains(&target_obj_id)
}

/// All active mates of the caster character (`MateManager.GetActiveMates(caster.Id)`).
fn active_mate_obj_ids(server: &GameServer, caster: &Target) -> HashSet<u32> {
    let Some(player) = caster.as_obj().and_then(WorldObject::as_player) else {
        return HashSet::new();
    };
    let (owner_id, instance_id) = {
        let d = player.data();
        (d.id, d.unit.transform.instance_id)
    };
    server
        .systems
        .vehicles
        .mates
        .get(instance_id)
        .get_active_mates(owner_id)
        .into_iter()
        .map(|m| m.obj_id)
        .collect()
}

/// Grimghast Rift Magic Fire (`21184`) hits Nightmare wave infantry and bosses regardless of
/// ordinary faction relation rules.
pub(super) fn grimghast_magic_fire_target(skill_id: u32, target: &WorldObject) -> bool {
    skill_id == 21184
        && target.as_npc().is_some_and(|npc| {
            matches!(
                npc.data().unit.template_id,
                12718 | 12901 | 12719 | 12902 | 12723 | 12883
            )
        })
}

/// Filter AoE candidates while prioritizing doodads that explicitly accept `skill_id` via
/// `DoodadFuncSkillHit` ahead of ordinary units before `target_area_count` truncation, and
/// retaining an explicit `target_self` doodad (e.g. area interactions like Set Bomb or White
/// Arden Sealstone).
pub(crate) fn filter_aoe_targets(
    server: &GameServer,
    skill_id: u32,
    relation: SkillTargetRelation,
    caster: &Target,
    target_self: &Target,
    units: Vec<WorldObject>,
) -> Vec<WorldObject> {
    let data = &server.game_data.systems.npcs.doodad;
    let mut skill_hit_doodads = Vec::new();
    let mut magic_fire_npcs = Vec::new();
    let mut ordinary = Vec::new();
    for unit in units {
        if let WorldObject::Doodad(doodad) = &unit {
            let (phase, template_id) = {
                let d = doodad.data();
                (d.func_group_id, d.template_id)
            };
            let hit_skill =
                crate::systems::instances::encounters::registry::doodad_hit_skill(skill_id, || {
                    template_id
                })
                .unwrap_or(skill_id);
            if data.accepts_skill_hit(phase, hit_skill) {
                skill_hit_doodads.push(unit);
            } else if target_self.as_obj().is_some_and(|t| t.same(&unit)) {
                ordinary.push(unit);
            }
        } else if grimghast_magic_fire_target(skill_id, &unit) {
            magic_fire_npcs.push(unit);
        } else {
            ordinary.push(unit);
        }
    }
    skill_hit_doodads.extend(magic_fire_npcs);
    skill_hit_doodads.extend(filter_with_relation(server, relation, caster, ordinary));
    skill_hit_doodads
}

/// Hostile skill targeting excludes party/raid teammates unless they are actively dueling.
fn hostile_skill_target(server: &GameServer, caster: &Target, target: &Target) -> bool {
    if !can_attack(server, caster, target) {
        return false;
    }
    let Some(caster_owner) = caster.as_obj().and_then(|o| owner_character(server, o)) else {
        return true;
    };
    let Some(target_owner) = target.as_obj().and_then(|o| owner_character(server, o)) else {
        return true;
    };
    if caster_owner.character_id == target_owner.character_id {
        return true;
    }
    let same_team = server.systems.skills.ext.social().are_team_members(
        server,
        caster_owner.character_id,
        target_owner.character_id,
    );
    !same_team
        || server
            .systems
            .social
            .duels
            .is_dueling_with(caster_owner.character_id, target_owner.character_id)
}

/// `SkillTargetingUtil.FilterWithRelation(relation, caster, units)`.
pub fn filter_with_relation(
    server: &GameServer,
    relation: SkillTargetRelation,
    caster: &Target,
    units: Vec<WorldObject>,
) -> Vec<WorldObject> {
    let rules = targeting_rules_enabled();
    match relation {
        SkillTargetRelation::Any => units,
        SkillTargetRelation::Party => {
            if !rules {
                return units;
            }
            let social = server.systems.skills.ext.social();
            let team = social.team_of(server, caster.obj_id());
            let is_member =
                |obj_id: u32| team != 0 && social.is_team_obj_member(server, team, obj_id);
            units
                .into_iter()
                .filter(|o| party_includes(caster.obj_id(), o.obj_id(), is_member))
                .collect()
        }
        SkillTargetRelation::Friendly => units
            .into_iter()
            .filter(|o| {
                let t = Target::Obj(o.clone());
                relation_to(server, caster, &t) == RelationState::Friendly
                    && !can_attack(server, caster, &t)
            })
            .collect(),
        SkillTargetRelation::Hostile => units
            .into_iter()
            .filter(|o| hostile_skill_target(server, caster, &Target::Obj(o.clone())))
            .collect(),
        SkillTargetRelation::Raid => {
            let social = server.systems.skills.ext.social();
            let team = social.team_of(server, caster.obj_id());
            if !rules {
                let mut out: Vec<WorldObject> = if team == 0 {
                    // units.Where(o => o.ObjId == mate?.ObjId): the first active mate
                    let mate = caster
                        .as_obj()
                        .and_then(WorldObject::as_player)
                        .and_then(|p| crate::systems::vehicles::mates::first_active_mate(server, p))
                        .map(|m| m.obj_id);
                    units
                        .into_iter()
                        .filter(|o| Some(o.obj_id()) == mate)
                        .collect()
                } else {
                    units
                        .into_iter()
                        .filter(|o| social.is_team_obj_member(server, team, o.obj_id()))
                        .collect()
                };
                if let Target::Obj(c) = caster {
                    out.push(c.clone()); // .Append(caster)
                }
                return out;
            }
            let mate_obj_ids = active_mate_obj_ids(server, caster);
            let is_member =
                |obj_id: u32| team != 0 && social.is_team_obj_member(server, team, obj_id);
            let mut out: Vec<WorldObject> = units
                .into_iter()
                .filter(|o| raid_includes(caster.obj_id(), o.obj_id(), is_member, &mate_obj_ids))
                .collect();
            if let Target::Obj(c) = caster {
                out.push(c.clone()); // .Append(caster)
            }
            out
        }
        SkillTargetRelation::Others => units
            .into_iter()
            .filter(|o| {
                relation_to(server, caster, &Target::Obj(o.clone())) == RelationState::Neutral
            })
            .collect(),
    }
}

/// `tick_area_relation_id` 6 (Arc Lightning / Electric Shock 250, 5847, 7465: "Inflicts damage on
/// you and allies within 2m"). It is not a `SkillTargetRelation` of the C# enum (the C# fell
/// through `default => units`, so every unit in the radius, the caster and its mount included,
/// received the spread DoT and the damage). The buff text says the DoT jumps from its holder to
/// the HOLDER's allies, so the relation is read from the holder, not from the buff's caster.
pub const TICK_AREA_HOLDER_ALLIES: u32 = 6;

/// `tick_area_relation_id == TICK_AREA_HOLDER_ALLIES`: the holder itself and the units around it
/// that are friendly to the holder. The caster, its mates / slaves and anything else owned by the
/// caster's character never qualify, and the caster must be allowed to attack the unit (a harmful
/// spread never lands on a unit the caster may not hit, so it cannot raise Retribution).
pub fn filter_holder_allies(
    server: &GameServer,
    holder: &WorldObject,
    caster: &WorldObject,
    units: Vec<WorldObject>,
) -> Vec<WorldObject> {
    let holder_t = Target::Obj(holder.clone());
    let caster_t = Target::Obj(caster.clone());
    let caster_owner = owner_character(server, caster).map(|p| p.obj_id);
    units
        .into_iter()
        .filter(|u| {
            if u.same(holder) {
                return true;
            }
            if u.same(caster)
                || caster_owner.is_some_and(|c| {
                    u.obj_id() == c || owner_character(server, u).is_some_and(|o| o.obj_id == c)
                })
            {
                return false;
            }
            let t = Target::Obj(u.clone());
            relation_to(server, &holder_t, &t) == RelationState::Friendly
                && !can_attack(server, &holder_t, &t)
                && can_attack(server, &caster_t, &t)
        })
        .collect()
}

/// `SkillTargetingUtil.IsRelationValid(relation, caster, target)`.
pub fn is_relation_valid(
    server: &GameServer,
    relation: SkillTargetRelation,
    caster: &Target,
    target: &Target,
) -> bool {
    let rules = targeting_rules_enabled();
    match relation {
        SkillTargetRelation::Any => true,
        SkillTargetRelation::Party => {
            if !rules {
                return true;
            }
            if caster.same(target) {
                return true;
            }
            let social = server.systems.skills.ext.social();
            let team = social.team_of(server, caster.obj_id());
            let is_member =
                |obj_id: u32| team != 0 && social.is_team_obj_member(server, team, obj_id);
            party_includes(caster.obj_id(), target.obj_id(), is_member)
        }
        SkillTargetRelation::Friendly => {
            relation_to(server, caster, target) == RelationState::Friendly
                && !can_attack(server, caster, target)
        }
        SkillTargetRelation::Hostile => hostile_skill_target(server, caster, target),
        SkillTargetRelation::Raid => {
            if caster.same(target) {
                return true;
            }
            let social = server.systems.skills.ext.social();
            let team = social.team_of(server, caster.obj_id());
            let is_member =
                |obj_id: u32| team != 0 && social.is_team_obj_member(server, team, obj_id);
            if !rules {
                return is_member(target.obj_id());
            }
            let mate_obj_ids = active_mate_obj_ids(server, caster);
            raid_includes(caster.obj_id(), target.obj_id(), is_member, &mate_obj_ids)
        }
        SkillTargetRelation::Others => caster.obj_id() != target.obj_id(),
    }
}

#[cfg(test)]
mod tests;
