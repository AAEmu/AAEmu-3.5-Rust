//! Red Dragon (`12411`) six health phases, flight, landing, and attempt reset.

use rand::Rng;

use crate::systems::npcs::red_dragon as encounter;
use crate::systems::skills::buffs;
use crate::systems::skills::controllers::Vec3;
use crate::systems::skills::packets::SCUnitFlyingStateChangedPacket;
use crate::systems::skills::types::{skill_result, SkillCastTarget, SkillCaster};
use crate::systems::skills::unit_reqs::can_use_skill_on_target;
use crate::world::{now_ms, WorldObject};

use super::super::combat::set_in_battle;
use super::super::framework::{AiCtx, BehaviorKind};
use super::super::params::{AiParamsKind, AiSkill, AiSkillList, SkillList};
use super::super::skills as ai_skills;
use super::chase::move_in_range;
use super::npc;
use super::paths::run_current_path;
use super::skill_use::{
    can_strafe, can_use_skill, can_use_skill_ignoring_behavior_delay, is_using_skill,
    set_weapon_range, use_skill,
};
use super::support::owner_pos;
use super::targeting::current_target;

const FLYING: u32 = 6582;
const LANDING_COMPLETION: u32 = 23437;
const FLIGHT_CLEARANCE: f32 = 60.0;
const ENCOUNTER_BUFFS: [u32; 9] = [6416, 6582, 6586, 6622, 6623, 6624, 6628, 6714, 6876];

#[derive(Clone, Copy, Debug)]
enum Sequence {
    Phase(usize),
    Path(usize),
}

#[derive(Clone, Copy, Debug, Default)]
struct Rotation {
    phase: Option<usize>,
    opening: usize,
    sequence: Option<Sequence>,
    next: usize,
    path_pending: bool,
}

fn in_window(min: i32, max: i32, health: i32) -> bool {
    (min == 0 && max == 0) || (min < health && health <= max)
}

fn phase_index(phases: &[AiSkillList], health: i32) -> Option<usize> {
    if health == 0 {
        return None;
    }
    phases
        .iter()
        .position(|p| in_window(p.health_range_min, p.health_range_max, health))
}

fn weighted<T>(
    entries: impl Iterator<Item = (T, i32)> + Clone,
    roll: impl FnOnce(i64) -> i64,
) -> Option<T> {
    let total: i64 = entries.clone().map(|(_, w)| i64::from(w.max(1))).sum();
    if total == 0 {
        return None;
    }
    let mut ticket = roll(total);
    for (entry, weight) in entries {
        ticket -= i64::from(weight.max(1));
        if ticket < 0 {
            return Some(entry);
        }
    }
    None
}

impl Rotation {
    fn next(
        &mut self,
        phase: &AiSkillList,
        paths: &[AiSkillList],
        health: i32,
        available: impl Fn(u32) -> bool,
        roll: impl Fn(i64) -> i64,
    ) -> Option<AiSkill> {
        if let Some(skill) = phase.start_ai_skills.get(self.opening) {
            return available(skill.skill_id).then_some(*skill);
        }
        if let Some(sequence) = self.sequence {
            let skills = match sequence {
                Sequence::Phase(i) => &phase.skill_lists[i].skills,
                Sequence::Path(i) => &paths[i].skill_lists[0].skills,
            };
            if let Some(skill) = skills.get(self.next).filter(|s| available(s.skill_id)) {
                return Some(*skill);
            }
            self.sequence = None;
        }
        let can_start = |s: &SkillList| {
            in_window(s.health_range_min, s.health_range_max, health)
                && s.skills.first().is_some_and(|s| available(s.skill_id))
        };
        self.next = 0;
        if self.path_pending && phase.pipe_name == "phase_dragon_fly_path" {
            self.path_pending = false;
            let eligible = paths.iter().enumerate().filter_map(|(i, path)| {
                (in_window(path.health_range_min, path.health_range_max, health)
                    && path.skill_lists.first().is_some_and(can_start))
                .then_some((i, path.dice))
            });
            if let Some(i) = weighted(eligible, &roll) {
                self.sequence = Some(Sequence::Path(i));
                return paths[i].skill_lists[0].skills.first().copied();
            }
        }
        let eligible = phase
            .skill_lists
            .iter()
            .enumerate()
            .filter_map(|(i, s)| can_start(s).then_some((i, s.dice)));
        let i = weighted(eligible, roll)?;
        self.path_pending = true;
        self.sequence = Some(Sequence::Phase(i));
        phase.skill_lists[i].skills.first().copied()
    }

    fn accept(&mut self, phase: &AiSkillList) {
        if self.opening < phase.start_ai_skills.len() {
            self.opening += 1;
        } else {
            self.next += 1;
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::systems::ai) struct Encounter {
    rotation: Rotation,
    original_can_fly: bool,
    flight_height: f32,
    landing_pending: bool,
    landing_from_air: bool,
    landing_entry_accepted: bool,
}

pub(super) fn enter(c: &mut AiCtx<'_>, k: BehaviorKind) {
    let original_can_fly = c.npc.data().can_fly;
    c.st(k).red_dragon = Some(Box::new(Encounter {
        rotation: Rotation::default(),
        original_can_fly,
        flight_height: c.ai.home_position.z,
        landing_pending: false,
        landing_from_air: false,
        landing_entry_accepted: false,
    }));
    let slot = c.st(k);
    slot.delay_end = 0;
    slot.next_time_to_delay = 0.0;
    c.ai.path_handler.target_position = Vec3::default();
    c.ai.path_handler.ai_path_points_remaining.clear();
    c.ai.path_handler.ai_path_looping = true;
    set_in_battle(c.server, &c.obj, true);
    if let Some(skill) = npc::template(c.server, &c.npc)
        .and_then(|t| ai_skills::new_skill(c, t.base_skill_id as u32))
    {
        set_weapon_range(c, k, &skill);
    }
}

fn set_flying(c: &AiCtx<'_>, is_flying: bool) {
    crate::systems::skills::broadcast(
        c.server,
        &c.obj,
        &SCUnitFlyingStateChangedPacket {
            obj_id: c.npc.obj_id,
            flying: is_flying,
        },
        true,
    );
}

fn set_height(c: &AiCtx<'_>, z: f32) {
    let changed = c.obj.with_transform(|t| {
        if (t.z - z).abs() <= 0.01 {
            return false;
        }
        t.z = z;
        true
    });
    if changed {
        npc::stop_movement(c.server, &c.npc);
    }
}

fn support(c: &AiCtx<'_>) -> f32 {
    let p = owner_pos(c);
    let home = c.ai.home_position;
    encounter::supported_height(c.server, &c.obj, p.x, p.y, home.z).unwrap_or(home.z)
}

fn skill_available(c: &AiCtx<'_>, id: u32, enemy: &WorldObject) -> bool {
    let Some(skill) = c.server.game_data.systems.skills.skill(id) else {
        return false;
    };
    if ai_skills::on_cooldown(c, id) {
        return false;
    }
    let self_cast = ai_skills::is_self_target(skill);
    let target = if self_cast { &c.obj } else { enemy };
    if !self_cast || skill.min_range > 0 {
        let distance = npc::distance_to(c.server, &c.obj, enemy, true);
        if distance < skill.min_range as f32 || distance > skill.max_range as f32 {
            return false;
        }
    }
    let caster = SkillCaster::Unit(c.npc.obj_id);
    can_use_skill_on_target(c.server, skill, &c.obj, &caster, Some(target)).is_ok()
}

pub(super) fn tick(
    c: &mut AiCtx<'_>,
    k: BehaviorKind,
    delta_ms: i64,
    phases: &[AiSkillList],
    paths: &[AiSkillList],
) {
    let health = {
        let n = c.npc.data();
        if n.unit.is_dead() || n.unit.max_hp <= 0 {
            return;
        }
        ((100 * i64::from(n.unit.hp) / i64::from(n.unit.max_hp)).clamp(1, 100)) as i32
    };
    let Some(i) = phase_index(phases, health) else {
        return;
    };
    let Some(enemy) = current_target(c) else {
        return;
    };
    let Some(mut state) = c.st(k).red_dragon.as_deref().copied() else {
        return;
    };
    let phase = &phases[i];
    let follows_path = phase.pipe_name == "phase_dragon_fly_path";
    let airborne = follows_path || phase.pipe_name == "phase_dragon_fly_hovering";
    if state.rotation.phase != Some(i) {
        state.rotation = Rotation {
            phase: Some(i),
            ..Rotation::default()
        };
        ai_skills::interrupt_skills(c);
        let slot = c.st(k);
        slot.delay_end = 0;
        slot.next_time_to_delay = 0.0;
        let ground = support(c);
        state.flight_height = ground + FLIGHT_CLEARANCE;
        c.npc.data().can_fly = airborne;
        let flying_buff = c.npc.data().unit.buffs.check_buff(FLYING);
        state.landing_pending = !airborne;
        state.landing_from_air = flying_buff;
        state.landing_entry_accepted = false;
        c.ai.path_node.found_path.clear();
        if airborne && !flying_buff {
            buffs::add_buff_by_id(c.server, &c.obj, FLYING, &c.obj, 0);
            set_flying(c, true);
        } else if !airborne {
            set_height(c, ground);
        }
        tracing::debug!(npc = c.npc.obj_id, health, phase = %phase.pipe_name, "Red Dragon changes phase");
    }

    if airborne {
        if follows_path && !c.ai.path_handler.ai_path_points.is_empty() && !is_using_skill(c) {
            // Allow an approved path to drive movement while preserving the encounter leash.
            **c.st(k).red_dragon.as_mut().unwrap() = state;
            run_current_path(c, delta_ms);
            c.ai.idle_position = c.ai.home_position;
            if c.ai.current_behavior() != Some(k) {
                return;
            }
        } else {
            set_height(c, state.flight_height);
        }
    } else if can_strafe(c, k) && !is_using_skill(c) {
        move_in_range(c, k, Some(&enemy), delta_ms);
    }

    if state.landing_pending && state.landing_entry_accepted {
        if state.landing_from_air && !c.npc.data().unit.buffs.check_buff(FLYING) {
            // The landing controller already completed this airborne transition.
            state.landing_pending = false;
        } else if can_use_skill_ignoring_behavior_delay(c) {
            if let Some(skill) = ai_skills::new_skill(c, LANDING_COMPLETION) {
                let me = SkillCaster::Unit(c.npc.obj_id);
                let result = ai_skills::use_skill(
                    c,
                    &skill,
                    me,
                    &mut SkillCastTarget::Unit(c.npc.obj_id),
                    false,
                );
                state.landing_pending = result != skill_result::SUCCESS;
            }
        }
        **c.st(k).red_dragon.as_mut().unwrap() = state;
        return;
    }

    if can_use_skill(c, k) {
        let choice = state.rotation.next(
            phase,
            paths,
            health,
            |id| skill_available(c, id, &enemy),
            |limit| rand::thread_rng().gen_range(0..limit),
        );
        if let Some((choice, skill)) =
            choice.and_then(|s| ai_skills::new_skill(c, s.skill_id).map(|skill| (s, skill)))
        {
            let target = if ai_skills::is_self_target(&skill.template) {
                c.obj.clone()
            } else {
                enemy
            };
            if use_skill(c, k, skill, Some(&target), choice.delay) == skill_result::SUCCESS {
                state.rotation.accept(phase);
                state.landing_entry_accepted = true;
            } else {
                c.st(k).delay_end = now_ms() + 250;
            }
            c.st(k).strafe_during_delay = choice.strafe;
        }
    }
    **c.st(k).red_dragon.as_mut().unwrap() = state;
}

pub(super) fn exit(c: &mut AiCtx<'_>, k: BehaviorKind, state: Encounter) {
    ai_skills::interrupt_skills(c);
    for id in ENCOUNTER_BUFFS {
        buffs::remove_buff(c.server, &c.obj, id);
    }
    let z = support(c);
    {
        let mut npc = c.npc.data();
        if let Some(AiParamsKind::Almighty {
            ai_skill_lists,
            ai_path_skill_lists,
            ..
        }) = c.ai.param.as_ref().map(|p| &p.kind)
        {
            for list in ai_skill_lists.iter().chain(ai_path_skill_lists) {
                for skill in list
                    .start_ai_skills
                    .iter()
                    .chain(list.skill_lists.iter().flat_map(|s| &s.skills))
                {
                    npc.unit.cooldowns.remove_cooldown(skill.skill_id);
                }
            }
        }
        npc.unit.cooldowns.remove_cooldown(LANDING_COMPLETION);
        npc.can_fly = state.original_can_fly;
    }
    set_flying(c, false);
    set_height(c, z);
    c.ai.idle_position = c.ai.home_position;
    c.ai.path_node.found_path.clear();
    c.st(k).delay_end = 0;
    set_in_battle(c.server, &c.obj, false);
    encounter::despawn_summons(c.server, &c.obj);
}
