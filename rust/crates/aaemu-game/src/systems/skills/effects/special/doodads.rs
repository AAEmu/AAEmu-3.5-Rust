//! `DoodadRemovalResolver` and the 3.5 special effects that delete doodads in a radius:
//! `RemoveDoodad` (58), `RemoveDoodadGroup` (130) and `RemoveAllDoodad` (140).

use std::sync::Arc;

use crate::models::doodad::doodad_owner_type;
use crate::models::transform::PositionAndRotation;
use crate::server::GameServer;
use crate::systems::npcs::doodad::manager as doodads;
use crate::world::{DoodadRef, WorldInstance, WorldObject};

use super::super::super::geometry;
use super::super::super::types::{CastAction, SkillTargetSelection, SkillTargetType};
use super::{log_values, EffectArgs};

/// `DoodadRemovalResolver.IsStandaloneInWorld(doodad, world)`.
pub(crate) fn is_standalone_in_world(
    _server: &GameServer,
    doodad: &DoodadRef,
    world: &Arc<WorldInstance>,
) -> bool {
    let obj = WorldObject::from(doodad);
    let (owner_type, parent_obj_id, transform_parent) = {
        let d = doodad.data();
        (d.owner_type, d.parent_obj_id, d.transform.parent_obj_id)
    };
    (owner_type == doodad_owner_type::CHARACTER || owner_type == doodad_owner_type::SYSTEM)
        && parent_obj_id == 0
        && transform_parent == 0
        && obj.core().sticky_parent() == 0
        && obj.is_visible()
        && obj.transform().instance_id == world.id
        && world
            .doodad(doodad.obj_id)
            .is_some_and(|live| Arc::ptr_eq(&live, doodad))
}

/// `DoodadRemovalResolver.IsLooseInWorld(doodad, world)`.
pub(crate) fn is_loose_in_world(
    server: &GameServer,
    doodad: &DoodadRef,
    world: &Arc<WorldInstance>,
) -> bool {
    doodad.data().spawner_id == 0 && is_standalone_in_world(server, doodad, world)
}

/// `DoodadRemovalResolver.FindInRange(anchor, world, radiusMillimeters, includeAnchor)`.
fn find_in_range_at_anchor(
    server: &GameServer,
    anchor: &WorldObject,
    world: &Arc<WorldInstance>,
    radius_millimeters: i32,
    include_anchor: bool,
) -> Vec<DoodadRef> {
    if radius_millimeters <= 0
        || anchor.region().is_none()
        || !geometry::world_of(server, anchor).is_some_and(|w| Arc::ptr_eq(&w, world))
    {
        return Vec::new();
    }
    let radius = radius_millimeters as f32 / 1000.0;
    let mut candidates = world.doodads_within_radius(anchor, radius);
    if include_anchor {
        if let Some(anchor_doodad) = anchor.as_doodad() {
            if !candidates.iter().any(|d| Arc::ptr_eq(d, anchor_doodad)) {
                candidates.push(anchor_doodad.clone());
            }
        }
    }
    candidates
}

/// `DoodadRemovalResolver.FindInRange(anchor, world, radiusMillimeters, includeAnchor)` for a
/// `Skill.GetInitialTarget` position unit (its region is derived from the point; no object id).
fn find_in_range_at_position(
    world: &Arc<WorldInstance>,
    pos: &PositionAndRotation,
    radius_millimeters: i32,
) -> Vec<DoodadRef> {
    if radius_millimeters <= 0 || world.region_by_pos(pos.x, pos.y).is_none() {
        return Vec::new();
    }
    world.doodads_within_radius_at(*pos, u32::MAX, radius_millimeters as f32 / 1000.0)
}

/// `DoodadRemovalResolver.FindInRange(caster, target, skill, radiusMillimeters)`.
fn find_in_range(
    server: &GameServer,
    args: &EffectArgs<'_>,
    target: &geometry::Target,
    radius_millimeters: i32,
) -> (Option<Arc<WorldInstance>>, Vec<DoodadRef>) {
    let caster = args.caster.as_ref();
    let Some(world) = caster.and_then(|c| geometry::world_of(server, c)) else {
        return (None, Vec::new());
    };
    let skill = args.source.skill();
    let selection =
        skill.and_then(|s| SkillTargetSelection::from_raw(i64::from(s.template.target_selection)));
    let candidates = match selection {
        Some(SkillTargetSelection::Source) => caster.map_or_else(Vec::new, |anchor| {
            find_in_range_at_anchor(server, anchor, &world, radius_millimeters, false)
        }),
        Some(SkillTargetSelection::Target) => match target {
            geometry::Target::Obj(anchor) => {
                find_in_range_at_anchor(server, anchor, &world, radius_millimeters, true)
            }
            geometry::Target::Pos(pos) => {
                if pos.instance_id == world.id {
                    find_in_range_at_position(&world, &pos.pos, radius_millimeters)
                } else {
                    Vec::new()
                }
            }
        },
        _ => Vec::new(),
    };
    (Some(world), candidates)
}

/// `RemoveDoodad` (special 58): deletes matching standalone doodads in the effect radius.
pub fn remove_doodad(server: &GameServer, args: &EffectArgs<'_>, v: [i32; 4]) {
    log_values(args, "RemoveDoodad", v);
    let doodad_template_id = v[0];
    let radius_millimeters = v[1];
    let Some(caster) = args.caster.as_ref() else {
        return;
    };
    let Some(world) = geometry::world_of(server, caster) else {
        return;
    };
    if doodad_template_id <= 0 {
        return;
    }
    let Some(template_id) = u32::try_from(doodad_template_id).ok() else {
        return;
    };

    let mut target = args.target.clone();
    // SourceToPos can dispatch to individual units while the cast keeps the impact marker
    // (`Skill.InitialTarget` with `ObjId == uint.MaxValue`): replace `target` with the
    // position-unit impact point computed like `Skill.SetInitialTarget`.
    if let CastAction::Skill { .. } = args.cast {
        if let Some(skill) = args.source.skill() {
            if skill.template.target_selection == SkillTargetSelection::Target as i32
                && matches!(
                    SkillTargetType::from_raw(i64::from(skill.template.target_type)),
                    Some(SkillTargetType::BallisticPos | SkillTargetType::ArtilleryPos)
                )
            {
                if skill.state().initial_target == u32::MAX {
                    if !matches!(target, geometry::Target::Pos(_)) {
                        if matches!(
                            args.target_caster,
                            super::super::super::types::SkillCastTarget::Position { .. }
                                | super::super::super::types::SkillCastTarget::Position2 { .. }
                                | super::super::super::types::SkillCastTarget::Position3 { .. }
                        ) {
                            target = super::super::super::skill::set_initial_target(
                                server,
                                caster,
                                &args.target_caster,
                            );
                        } else {
                            return;
                        }
                    }
                } else if target.obj_id() != u32::MAX {
                    return;
                }
            }
        }
    }

    let buff_owner = match args.cast {
        CastAction::Buff { owner_obj_id, .. } => {
            super::super::super::buffs::find_obj(server, owner_obj_id)
        }
        _ => None,
    };
    let candidates = match buff_owner {
        Some(owner) => find_in_range_at_anchor(server, &owner, &world, radius_millimeters, false),
        None => find_in_range(server, args, &target, radius_millimeters).1,
    };
    for doodad in candidates {
        if doodad.data().template_id == template_id
            && is_standalone_in_world(server, &doodad, &world)
        {
            doodads::delete(server, &world, &doodad);
        }
    }
}

/// `RemoveDoodadGroup` (special 130): deletes loose doodads of the template group in radius.
pub fn remove_doodad_group(server: &GameServer, args: &EffectArgs<'_>, v: [i32; 4]) {
    log_values(args, "RemoveDoodadGroup", v);
    let doodad_group_id = v[0];
    let radius_millimeters = v[1];
    if doodad_group_id <= 0 {
        return;
    }
    let Ok(group_id) = u32::try_from(doodad_group_id) else {
        return;
    };
    let (Some(world), candidates) = find_in_range(server, args, &args.target, radius_millimeters)
    else {
        return;
    };
    for doodad in candidates {
        let matches_group = server
            .game_data
            .systems
            .npcs
            .doodad
            .template(doodad.data().template_id)
            .is_some_and(|t| t.group_id == group_id);
        if matches_group && is_loose_in_world(server, &doodad, &world) {
            doodads::delete(server, &world, &doodad);
        }
    }
}

/// `RemoveAllDoodad` (special 140): Leviathan's Jump (`27749`) removes loose despawn-on-collision
/// doodads in the plot effect radius.
pub fn remove_all_doodad(server: &GameServer, args: &EffectArgs<'_>, v: [i32; 4]) {
    log_values(args, "RemoveAllDoodad", v);
    const LEVIATHAN_JUMP_SKILL_ID: u32 = 27_749;
    let Some(caster) = args.caster.as_ref().filter(|c| c.as_npc().is_some()) else {
        return;
    };
    if !matches!(args.cast, CastAction::Plot { .. })
        || !args
            .source
            .skill()
            .is_some_and(|s| s.id == LEVIATHAN_JUMP_SKILL_ID)
        || v[1] != 0
        || v[2] != 0
        || v[3] != 0
    {
        return;
    }
    let radius_millimeters = v[0];
    let Some(world) = geometry::world_of(server, caster) else {
        return;
    };
    let (_, candidates) = find_in_range(server, args, &args.target, radius_millimeters);
    for doodad in candidates {
        let (template_id, owner_obj_id, is_persistent) = {
            let d = doodad.data();
            (d.template_id, d.owner_obj_id, d.is_persistent)
        };
        let despawn_on_collision = server
            .game_data
            .systems
            .npcs
            .doodad
            .template(template_id)
            .is_some_and(|t| t.despawn_on_collision);
        if despawn_on_collision
            && owner_obj_id != 0
            && !is_persistent
            && is_loose_in_world(server, &doodad, &world)
        {
            doodads::delete(server, &world, &doodad);
        }
    }
}
