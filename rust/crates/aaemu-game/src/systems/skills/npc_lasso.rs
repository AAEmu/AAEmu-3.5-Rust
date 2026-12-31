use crate::server::GameServer;
use crate::world::WorldObject;

use super::controllers::{self, SkillControllerKind};
use super::data::templates::SkillControllerTemplate;
use super::effects::special::movement::{has_knockback_immunity, npc_non_pushable};
use super::geometry::{model_size, world_of, Target};

pub(super) const NPC_LASSO_SKILL: u32 = 15_027;
const NPC_LASSO_BUFF: u32 = 2_138;
const NPC_LASSO_CONTROLLER: u32 = 732;

pub(super) fn is_npc_lasso(skill_id: u32, caster: &WorldObject) -> bool {
    skill_id == NPC_LASSO_SKILL && caster.as_npc().is_some()
}

pub(super) fn replaces_buff_movement(skill_id: u32, buff_id: u32, caster: &WorldObject) -> bool {
    buff_id == NPC_LASSO_BUFF && is_npc_lasso(skill_id, caster)
}

pub(crate) fn block_reason(
    server: &GameServer,
    caster: &WorldObject,
    target: &WorldObject,
) -> Option<&'static str> {
    if caster.same(target)
        || target.with_unit(|unit| unit.unit().is_dead()) != Some(false)
        || target
            .as_player()
            .is_some_and(|player| player.data().disabled_set_position)
        || world_of(server, caster).map(|world| world.id)
            != world_of(server, target).map(|world| world.id)
    {
        return Some("invalid_target_state");
    }
    if target.as_npc().is_some() && npc_non_pushable(server, target) {
        return Some("npc_immune_or_structure");
    }
    has_knockback_immunity(server, target).then_some("buff_immunity")
}

pub(super) fn apply(server: &GameServer, caster: &WorldObject, target: &Target) -> bool {
    let Some(pulled) = target.as_obj() else {
        return false;
    };
    if let Some(reason) = block_reason(server, caster, pulled) {
        tracing::info!(
            caster = caster.obj_id(),
            target = pulled.obj_id(),
            reason,
            "NPC lasso blocked"
        );
        return false;
    }
    let anchor = Target::Obj(caster.clone());
    let clearance =
        (model_size(server, &anchor).max(0.0) + model_size(server, target).max(0.0) + 0.5).max(2.0);
    let mut template = SkillControllerTemplate {
        id: NPC_LASSO_CONTROLLER,
        kind_id: SkillControllerKind::Leap as u32,
        ..Default::default()
    };
    template.value[2] = 500;
    template.value[3] = -(clearance * 1000.0) as i32;
    if let Some(controller) =
        controllers::create(server, &template, pulled, &anchor, 0.0, 0.0, 0.0, 0.0)
    {
        controllers::activate(server, &controller);
        tracing::info!(
            caster = caster.obj_id(),
            target = pulled.obj_id(),
            clearance,
            "NPC lasso started"
        );
        true
    } else {
        false
    }
}
