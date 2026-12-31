//! Grimghast Rift Nightmare Grinder (`21028`), Fading Nightmare (`5394`), and
//! Time of Oblivion (`21045`, 15 stacks `5305` -> `5307`) harpoon mechanics.

use std::collections::HashSet;
use std::sync::Arc;

use crate::models::buff::{Buff, BuffCasterRef, Buffs};
use crate::server::GameServer;
use crate::world::{now_ms, WorldObject};

use super::geometry::{self, Target};
use super::skill::CastCtx;
use super::state::{SkillRef, SkillTaskKind};
use super::{buffs, combat};

pub(super) const NIGHTMARE_GRINDER: u32 = 21028;
pub(super) const TIME_OF_OBLIVION: u32 = 21045;
pub(super) const FADING_NIGHTMARE: u32 = 5394;
pub(crate) const NIGHTMARE_TIME: u32 = 21071;
pub(crate) const NIGHTMARE_TIME_ROOT: u32 = 5341;
const OBLIVION: u32 = 5305;
const NIGHTMARISH_OBLIVION: u32 = 5307;
const REQUIRED_STACKS: usize = 15;

pub(super) fn fading_caster(
    server: &GameServer,
    owner: &WorldObject,
    buff: &Buff,
) -> Option<WorldObject> {
    let original = buff.unit_origin.as_ref()?;
    let current = geometry::world_of(server, owner)?.unit(buff.caster_obj_id)?;
    (BuffCasterRef::of(&current).as_ref() == Some(original)).then_some(current)
}

pub(super) fn is_harpoon(skill_id: u32) -> bool {
    matches!(skill_id, NIGHTMARE_GRINDER | TIME_OF_OBLIVION)
}

pub(super) fn is_nightmare_infantry(template_id: u32) -> bool {
    matches!(
        template_id,
        12717 | 12718 | 12719 | 12728 | 12729 | 12901 | 12902 | 12903
    )
}

pub(crate) fn is_nightmare_boss(template_id: u32) -> bool {
    matches!(template_id, 12723 | 12883)
}

pub(super) fn rejects_target(target: &Target) -> bool {
    target
        .as_obj()
        .and_then(WorldObject::as_npc)
        .is_some_and(|npc| is_nightmare_boss(npc.data().unit.template_id))
}

pub(super) fn claim_channel_completion(skill: &SkillRef, caster: &WorldObject) -> bool {
    caster
        .with_unit(|unit| {
            let slot = &mut unit.unit_mut().skill_state.skill_task;
            if slot.as_ref().is_some_and(|task| {
                matches!(task.kind, SkillTaskKind::EndChanneling { .. })
                    && Arc::ptr_eq(&task.skill, skill)
                    && !task.cancel.is_cancelled()
            }) {
                slot.take();
                true
            } else {
                false
            }
        })
        .unwrap_or(false)
}

pub(super) fn execute_completed_grinder(
    server: &GameServer,
    caster: &WorldObject,
    target: &WorldObject,
) {
    let Some(npc) = target.as_npc() else {
        return;
    };
    let template_id = npc.data().unit.template_id;
    if !is_nightmare_infantry(template_id)
        || !geometry::world_of(server, caster)
            .and_then(|world| world.unit(target.obj_id()))
            .is_some_and(|current| std::ptr::eq(current.core(), target.core()))
    {
        return;
    }
    let fading =
        target.with_base_unit(|unit| unit.buffs().effect_from_buff_id(FADING_NIGHTMARE).cloned());
    let source = fading
        .as_ref()
        .and_then(|buff| fading_caster(server, target, buff));
    combat::execute_fading_nightmare(
        server,
        target,
        Some(source.as_ref().unwrap_or(caster)),
        template_id,
    );
}

pub(super) fn is_oblivion_conversion(buff: &Buff) -> bool {
    buff.template.id == NIGHTMARISH_OBLIVION && buff.skill_id == TIME_OF_OBLIVION
}

fn ready_to_transform(effects: &Buffs, now: i64) -> bool {
    !effects.check_buff(NIGHTMARISH_OBLIVION)
        && effects
            .effects
            .iter()
            .filter(|buff| {
                buff.template.id == OBLIVION
                    && buff.in_use
                    && !buff.is_ended()
                    && buff.time_left(now) != 0.0
            })
            .nth(REQUIRED_STACKS - 1)
            .is_some()
}

/// Runs under the same unit lock that installs the transformed buff.
pub(super) fn take_oblivion_stacks(effects: &mut Buffs, now: i64) -> bool {
    if !ready_to_transform(effects, now) {
        return false;
    }
    while effects.check_buff(OBLIVION) {
        effects.remove_buff(OBLIVION);
    }
    true
}

pub(super) fn complete_effects<'a>(
    server: &GameServer,
    skill: &SkillRef,
    ctx: &CastCtx,
    affected: impl IntoIterator<Item = &'a Target>,
) {
    let mut seen = HashSet::new();
    for target in affected.into_iter().filter_map(Target::as_obj) {
        let Some(npc) = target.as_npc() else {
            continue;
        };
        if !seen.insert(npc.obj_id) || !geometry::is_live_object(server, target) {
            continue;
        }
        let should_apply = {
            let npc = npc.data();
            let unit = &npc.unit;
            is_nightmare_infantry(unit.template_id)
                && unit.hp > 0
                && match skill.id {
                    NIGHTMARE_GRINDER => !unit.buffs.check_buff(FADING_NIGHTMARE),
                    TIME_OF_OBLIVION => ready_to_transform(&unit.buffs, now_ms()),
                    _ => false,
                }
        };
        if !should_apply {
            continue;
        }
        let buff_id = if skill.id == NIGHTMARE_GRINDER {
            FADING_NIGHTMARE
        } else {
            NIGHTMARISH_OBLIVION
        };
        if let Some(template) = server.game_data.systems.skills.buff(buff_id) {
            let buff = buffs::new_buff(
                server,
                template,
                Some(&ctx.caster),
                &ctx.caster_caster,
                Some(skill),
                now_ms(),
            );
            buffs::add_buff(server, target, buff, 0, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::skills::BuffTemplate;
    use crate::models::buff::SkillCaster as BuffSkillCaster;
    use crate::models::npc::Npc;
    use crate::world::Entity;

    #[test]
    fn harpoon_rejects_nightmare_bosses_and_accepts_infantry() {
        assert!(is_harpoon(NIGHTMARE_GRINDER));
        assert!(is_harpoon(TIME_OF_OBLIVION));
        assert!(!is_harpoon(2));

        let boss = Entity::new(0x7001, Npc::new(12723));
        let boss2 = Entity::new(0x7002, Npc::new(12883));
        let infantry = Entity::new(0x7003, Npc::new(12717));
        assert!(rejects_target(&Target::Obj(WorldObject::from(&boss))));
        assert!(rejects_target(&Target::Obj(WorldObject::from(&boss2))));
        assert!(!rejects_target(&Target::Obj(WorldObject::from(&infantry))));
    }

    #[test]
    fn oblivion_conversion_requires_fifteen_active_stacks_and_consumes_them() {
        let mut effects = Buffs::default();
        let mut oblivion_tpl = BuffTemplate::simple(OBLIVION, crate::data::skills::BuffKind::Bad);
        oblivion_tpl.duration = 30_000;
        let now = 10_000;
        for i in 0..14 {
            let mut b = Buff::new(oblivion_tpl.clone(), BuffSkillCaster::default(), None, now);
            b.index = i;
            b.in_use = true;
            effects.effects.push(b);
        }
        assert!(!take_oblivion_stacks(&mut effects, now));
        assert_eq!(effects.effects.len(), 14);

        let mut b15 = Buff::new(oblivion_tpl, BuffSkillCaster::default(), None, now);
        b15.index = 14;
        b15.in_use = true;
        effects.effects.push(b15);

        assert!(take_oblivion_stacks(&mut effects, now));
        assert!(!effects.check_buff(OBLIVION));
        assert!(
            !take_oblivion_stacks(&mut effects, now),
            "second conversion must not succeed after stacks were consumed"
        );
    }
}
