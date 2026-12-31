use std::collections::HashMap;
use std::sync::Arc;

use crate::data::formulas::{FormulaKind, FormulaOwnerType, UnitFormulaKind};
use crate::models::movement::{convert_direction_to_radian, convert_radian_to_direction};
use crate::models::unit::UnitAttribute;
use crate::server::GameServer;
use crate::systems::instances::encounters::{hooks as encounter_hooks, registry as encounters};
use crate::systems::services::sus::CATEGORY_CHEATING;
use crate::world::{now_ms, PlayerRef, WorldObject};

use super::super::data::{EffectTemplate, SkillTemplate};
use super::super::geometry::{distance_to, world_of, world_pos, Target};
use super::super::packets::{SCCastingDelayedPacket, SCSkillFiredPacket, SCSkillStartedPacket};
use super::super::relation::relation_to;
use super::super::state::{CancelToken, SkillRef, SkillRun, SkillTaskKind};
use super::super::stats::equip_slot;
use super::super::types::{skill_result, RelationState, SkillCastTarget, SkillCaster};
use super::super::{broadcast, broadcast_with_subject, buffs};
use super::cooldowns::{on_skill_cooldown, start_global_cooldown, start_skill_cooldown};
use super::{
    apply_effects, consume_mana, end_skill, portal_zone_check, start_channeling, stop, CastCtx,
};

/// `Skill.Cast(caster, casterCaster, target, targetCaster, skillObject)`.
pub fn cast(server: &GameServer, skill: &SkillRef, ctx: &CastCtx) {
    let caster = &ctx.caster;
    if !caster.is_unit() {
        return;
    }
    if skill.cancelled() {
        // A cancellation path that did not run `stop` (the id would otherwise be lost). The
        // task slot of a timed cast is cleared here too (`stop` clears it on its own path).
        caster.with_unit(|u| {
            let slot = &mut u.unit_mut().skill_state.skill_task;
            if slot
                .as_ref()
                .is_some_and(|task| Arc::ptr_eq(&task.skill, skill))
            {
                *slot = None;
            }
        });
        end_skill(server, skill, caster);
        return;
    }
    // Source, target and resources may change while the cast timer is running.
    let ready = caster
        .as_player()
        .and_then(|p| portal_zone_check(server, &skill.template, p, Some(&ctx.skill_object)))
        .map_or(Ok(()), |result| Err((result, 0)))
        .and_then(|()| super::validation::check_item_zone(server, caster, &ctx.caster_caster))
        .and_then(|()| super::validation::check(server, skill, caster, &ctx.target))
        .and_then(|()| {
            if on_skill_cooldown(server, skill, caster, ctx.caster_caster, now_ms()) {
                Err((skill_result::COOLDOWN_TIME, 0))
            } else {
                Ok(())
            }
        })
        .and_then(|()| {
            super::validation::check_resources(server, skill, caster, &ctx.caster_caster)
        })
        .and_then(|()| {
            super::validation::check_build_materials(server, skill, caster, &ctx.target)
        });
    if let Err((result, value)) = ready {
        if let Some(player) = caster.as_player() {
            let mut packet = SCSkillStartedPacket::new(
                skill.id,
                skill.tl_id(),
                ctx.caster_caster,
                ctx.target_caster,
                ctx.skill_object.clone(),
            );
            packet.set_skill_result(result).set_result_uint(value);
            player.send(packet);
            // A craft cast that fails here never reaches `CraftEffect`: end the craft batch.
            server
                .systems
                .skills
                .ext
                .items()
                .craft_cast_failed(server, player, skill.id, result);
        }
        stop(server, skill, caster, 0);
        return;
    }
    let t = &skill.template;
    if super::super::npc_lasso::is_npc_lasso(t.id, caster) {
        super::super::npc_lasso::apply(server, caster, &ctx.target);
    } else if super::super::nazar_pull::handles(t.id, caster) {
        super::super::nazar_pull::apply(server, t, caster);
    } else if t.skill_controller_id != 0
        && (caster.as_npc().is_some()
            || (t.id == super::MOVING_BACKWARDS_SKILL
                && caster.as_player().is_some()
                && caster.transform().parent_obj_id == 0))
    {
        if let Some(sc) = server
            .game_data
            .systems
            .skills
            .skill_controller(t.skill_controller_id)
        {
            let dist = super::geometry::raw_distance(
                &world_pos(server, &Target::Obj(caster.clone())),
                &world_pos(server, &ctx.target),
                true,
            );
            if dist >= t.min_range as f32 && dist <= t.max_range as f32 {
                if let Some(sc) =
                    super::controllers::create(server, sc, caster, &ctx.target, 0.0, 0.0, 0.0, 0.0)
                {
                    super::controllers::activate(server, &sc);
                }
            }
        }
    }
    // Validate the cast item before committing mana or cooldowns.
    if let (
        Some(p),
        SkillCaster::Item {
            item_id,
            item_template_id,
            ..
        },
    ) = (caster.as_player(), ctx.caster_caster)
    {
        let items = server.systems.skills.ext.items();
        if items.use_skill_as_reagent(server, item_template_id) {
            match items.owned_item(server, p, item_id) {
                None => {
                    tracing::warn!(
                        "SkillItem does not exists {item_id} (templateId: {item_template_id})"
                    );
                    // The C# returned here and lost the timeline id (issue #753); stop instead.
                    stop(server, skill, caster, 0);
                    return;
                }
                Some((tid, _)) => {
                    if items.item_count(server, p, tid) < 1 {
                        tracing::warn!("SkillItem, player does not own enough of {item_id}");
                        stop(server, skill, caster, 0);
                        return;
                    }
                }
            }
        }
    }
    let now = now_ms();
    if let Some(player) = caster.as_player() {
        audit_cast_movement(server, skill, player, now);
    }
    // A player's timed cast started the global cooldown at acceptance (see `use_skill`).
    if !std::mem::take(&mut skill.state().gcd_started) {
        start_global_cooldown(server, skill, caster, now);
    }
    // Clear only this skill's task: the timer claims the slot before calling `cast`, and a new
    // cast of another skill (or a reused auto-attack skill) must keep its own slot.
    caster.with_unit(|u| {
        let slot = &mut u.unit_mut().skill_state.skill_task;
        if slot
            .as_ref()
            .is_some_and(|task| Arc::ptr_eq(&task.skill, skill))
        {
            *slot = None;
        }
    });
    consume_mana(server, skill, caster, &ctx.caster_caster);
    start_skill_cooldown(server, skill, caster, ctx.caster_caster, now);
    if t.channeling_time > 0 {
        start_channeling(server, skill, ctx);
    } else {
        schedule_effects(server, skill, ctx);
    }
}

/// Record the furthest accepted move from the cast's origin, including a step back to it.
pub(crate) fn observe_cast_movement(player: &PlayerRef) {
    let c = player.data();
    let Some(task) = c
        .unit
        .skill_state
        .skill_task
        .as_ref()
        .filter(|t| t.kind == SkillTaskKind::Cast)
    else {
        return;
    };
    let mut run = task.skill.state();
    if let Some(movement) = &mut run.cast_movement {
        if !movement.sample(c.unit.transform, c.teleport_seq) {
            run.cast_movement = None;
        }
    }
}

fn audit_cast_movement(server: &GameServer, skill: &SkillRef, player: &PlayerRef, now: i64) {
    const AUDIT_INTERVAL_MS: i64 = 10_000;
    let Some(mut movement) = skill.state().cast_movement.take() else {
        return;
    };
    {
        let mut c = player.data();
        if !movement.sample(c.unit.transform, c.teleport_seq)
            || movement.distance <= 3.0
            || now.saturating_sub(c.skill_char.last_moving_cast_audit_ms) < AUDIT_INTERVAL_MS
        {
            return;
        }
        c.skill_char.last_moving_cast_audit_ms = now;
    }
    server.systems.services.sus.log_activity_player_deferred(
        server,
        CATEGORY_CHEATING,
        Some(player),
        &format!(
            "Moved {:.2} m during cast of skill {}",
            movement.distance, skill.id
        ),
    );
}

/// What the cast timer found under the caster's task lock.
enum CastTimerAction {
    /// The task still owns the slot and owes no further wait: this call completes the cast.
    Complete,
    /// The task owns the slot and a delayed `DisturbCasting` added a wait: wake again then.
    Rearm(i64),
    /// The slot is gone or belongs to another task: a stop, a completion or a newer cast won.
    Stale,
}

/// Arms the completion timer of a direct cast. The timer reads the cast's pending `extend_ms`
/// from the caster's task slot under the slot lock; [`delay_cast`] adds to it, so a timer that
/// wakes while a delay is pending re-arms itself for that wait instead of completing. Both
/// paths act on the same slot under one lock, so a cast completes exactly once and a cancelled
/// cast never does. (A wall-clock deadline would not follow a paused test clock.)
pub(super) fn schedule_cast_completion(
    server: &GameServer,
    skill: SkillRef,
    ctx: CastCtx,
    cancel: CancelToken,
    wait_ms: i64,
) {
    let skill2 = skill.clone();
    let ctx2 = ctx.clone();
    let cancel2 = cancel.clone();
    let scheduled = super::tasks::schedule(server, wait_ms, move |srv| {
        cast_completion_tick(&srv, &skill2, &ctx2, &cancel2);
    });
    if !scheduled {
        // No scheduler (server shutting down): finish the cast right away instead of leaving
        // the task slot - and the timeline id - set forever.
        cast(server, &skill, &ctx);
    }
}

/// `CastTask.Execute`: completes the cast once its (possibly delayed) end time is reached.
fn cast_completion_tick(
    server: &GameServer,
    skill: &SkillRef,
    ctx: &CastCtx,
    cancel: &CancelToken,
) {
    // A cancelled token means `stop` ran: it took the task slot and released the timeline id.
    // A skill flagged `cancelled` by something else (a cancel effect, a failed requirement)
    // still holds its id: `cast` ends it, exactly once (`end_skill` takes the id).
    if cancel.is_cancelled() {
        return;
    }
    let player_cast = ctx.caster.as_player().is_some();
    let action = ctx
        .caster
        .with_unit(|u| {
            let state = &mut u.unit_mut().skill_state;
            let slot = &mut state.skill_task;
            let Some(task) = slot.as_mut() else {
                return CastTimerAction::Stale;
            };
            if task.kind != SkillTaskKind::Cast
                || !Arc::ptr_eq(&task.skill, skill)
                || task.cancel != *cancel
            {
                return CastTimerAction::Stale;
            }
            if task.extend_ms > 0 {
                return CastTimerAction::Rearm(std::mem::take(&mut task.extend_ms));
            }
            // Claim the completion under the same lock `delay_cast` extends under: an extension
            // that runs after this sees no task and does not announce a delay for a cast that
            // is already ending.
            *slot = None;
            state.finishing_casts += u32::from(player_cast);
            CastTimerAction::Complete
        })
        .unwrap_or(CastTimerAction::Stale);
    match action {
        CastTimerAction::Complete => {
            finish_claimed_cast(server, skill, ctx);
        }
        CastTimerAction::Rearm(wait_ms) => {
            schedule_cast_completion(server, skill.clone(), ctx.clone(), cancel.clone(), wait_ms);
        }
        CastTimerAction::Stale => {}
    }
}

/// Runs a direct cast whose task slot was already claimed by the timer or by
/// [`try_fire_early_cast`]. The `finishing_casts` guard is cleared on unwind too, so a failed
/// completion cannot leave the caster marked as still finishing a cast (which would hold every
/// later press in the queue).
fn finish_claimed_cast(server: &GameServer, skill: &SkillRef, ctx: &CastCtx) {
    struct Finishing<'a>(Option<&'a PlayerRef>);
    impl Drop for Finishing<'_> {
        fn drop(&mut self) {
            if let Some(player) = self.0 {
                let mut c = player.data();
                let state = &mut c.unit.skill_state;
                state.finishing_casts = state.finishing_casts.saturating_sub(1);
            }
        }
    }
    let finishing = Finishing(ctx.caster.as_player());
    cast(server, skill, ctx);
    let player_cast = finishing.0.is_some();
    drop(finishing);
    if player_cast {
        super::super::handlers::try_fire_queued_skill(server, &ctx.caster);
    }
}

/// `CastTask.TryFireEarly(unit, timelineId, nowMs)` (`CSFireCastingSkillPacket`): a player's
/// timed cast whose `skills.casting_useable` is set (and which is not plot-driven) can be
/// released before its cast time ends when the released percent falls inside one of its skill
/// effects' `start/end_casting_use_chance` bands. The task slot is claimed under the unit lock,
/// so the scheduled completion, a stop and this early fire resolve the cast exactly once.
pub(crate) fn try_fire_early_cast(
    server: &GameServer,
    unit: &WorldObject,
    skill_tl_id: u16,
    now: i64,
) -> bool {
    if skill_tl_id == 0 || unit.as_player().is_none() {
        return false;
    }
    let claimed = unit
        .with_unit(|u| {
            let state = &mut u.unit_mut().skill_state;
            let task = state.skill_task.as_ref()?;
            if task.kind != SkillTaskKind::Cast {
                return None;
            }
            let skill = task.skill.clone();
            let template = &skill.template;
            if !template.casting_useable || template.plot_only || template.plot_id.is_some() {
                return None;
            }
            let mut st = skill.state();
            if st.cancelled || st.tl_id != skill_tl_id || st.cast_time_ms <= 0 {
                return None;
            }
            let elapsed = now.saturating_sub(st.cast_started_at_ms).max(0);
            if elapsed >= st.cast_time_ms {
                return None;
            }
            let progress = (elapsed * 100 / st.cast_time_ms) as i32;
            if progress < 1 {
                return None;
            }
            if !template.effects.is_empty()
                && !template
                    .effects
                    .iter()
                    .any(|e| e.matches_casting_use_progress(progress))
            {
                return None;
            }
            let ctx = st.cast_ctx.clone()?;
            st.early_casting_progress = Some(progress);
            drop(st);
            state.skill_task = None;
            state.finishing_casts += 1;
            Some((skill, ctx))
        })
        .flatten();
    let Some((skill, ctx)) = claimed else {
        return false;
    };
    finish_claimed_cast(server, &skill, &ctx);
    true
}

/// Special effect types of `PlayUserMusic` / `PauseUserMusic`.
const SPECIAL_PLAY_USER_MUSIC: i32 = 93;
const SPECIAL_PAUSE_USER_MUSIC: i32 = 94;

/// Whether a player's skill carries a play / pause score special effect in the static catalog
/// (`skill_effects` -> `SpecialEffect` -> `special_effects.special_effect_type_id` 93 / 94).
pub(in crate::systems::skills) fn is_player_music_skill(
    server: &GameServer,
    template: &SkillTemplate,
    caster: &WorldObject,
) -> bool {
    if caster.as_player().is_none() {
        return false;
    }
    let data = &server.game_data.systems.skills;
    template.effects.iter().any(|e| {
        e.template.is_some_and(|(kind, id)| {
            matches!(
                data.effect(kind, id),
                Some(EffectTemplate::Special(s))
                    if matches!(
                        s.special_effect_type_id,
                        SPECIAL_PLAY_USER_MUSIC | SPECIAL_PAUSE_USER_MUSIC
                    )
            )
        })
    })
}

/// The Hound of Kyrios's hand cannon (skill 15230, NPC 8850) tracks a unit through its delayed
/// positional impact.
pub(crate) fn tracks_hound_cannon_target(caster: &WorldObject, skill_id: u32) -> bool {
    skill_id == 15_230
        && caster
            .as_npc()
            .is_some_and(|npc| npc.data().unit.template_id == 8_850)
}

fn resolve_hound_cannon_impact(
    server: &GameServer,
    skill_id: u32,
    ctx: &CastCtx,
) -> Option<Target> {
    let SkillCastTarget::Position { obj_id, .. } = ctx.target_caster else {
        return None;
    };
    if obj_id == 0 || !tracks_hound_cannon_target(&ctx.caster, skill_id) {
        return None;
    }
    let world = world_of(server, &ctx.caster)?;
    let target = world.unit(obj_id)?;
    if crate::systems::ai::npc::is_dead(&target) {
        return None;
    }
    let target = Target::Obj(target);
    (relation_to(server, &Target::from(&ctx.caster), &target) == RelationState::Hostile)
        .then_some(target)
}

/// `Skill.ScheduleEffects`.
pub fn schedule_effects(server: &GameServer, skill: &SkillRef, ctx: &CastCtx) {
    let caster = &ctx.caster;
    let t = &skill.template;
    let data = &server.game_data.systems.skills;
    if t.toggle_buff_id != 0 {
        if let (Some(b), Some(target)) = (data.buff(t.toggle_buff_id).cloned(), ctx.target.as_obj())
        {
            buffs::apply_template(
                server,
                &b,
                Some(caster),
                &ctx.caster_caster,
                target,
                Some(skill),
            );
        }
    }
    let mut total_delay = 0i32;
    if t.effect_delay > 0 {
        total_delay += t.effect_delay;
    }
    if t.effect_speed > 0.0 {
        let d = distance_to(server, &Target::Obj(caster.clone()), &ctx.target, false);
        total_delay = total_delay.saturating_add((d / t.effect_speed * 1000.0) as i32);
    }
    // The launch animation event ends the casting FX. Let it play before a Return starts
    // loading the destination (3.5 `Skill.ScheduleEffects`).
    if caster.as_player().is_some()
        && t.casting_time > 0
        && t.fx_group_id > 0
        && super::super::effects::special::movement::can_defer_return_until_skill_ended(server, t)
    {
        if let Some(anim) = data.anims.get(t.fire_anim_id) {
            if anim.combat_sync_time > 0 {
                total_delay = total_delay.max(anim.combat_sync_time);
            }
        }
    }
    let fire_anim_id = fire_anim_for(t, super::plots::weapon_wield_kind(server, caster));
    if fire_anim_id != 0 && t.use_anim_time {
        if let Some(anim) = data.anims.get(fire_anim_id) {
            total_delay =
                total_delay.saturating_add(scale_animation_time(caster, anim.combat_sync_time));
        }
    }
    // The cast slot is already cleared, and the interaction effect of a skill that holds a
    // `once_one_man` doodad still owes the doodad's funnel (after the whole delay, the
    // animation time included, or at once): the hold must survive until `apply_effects` /
    // `end_skill`, so another unit cannot take the doodad in between.
    if skill.state().holds_doodad {
        if let Some(doodad) = ctx.target.as_obj().and_then(WorldObject::as_doodad) {
            crate::systems::npcs::doodad::occupancy::mark_effects_pending(
                server,
                doodad,
                caster,
                i64::from(total_delay),
            );
        }
    }
    if matches!(t.id, 2..=4) {
        buffs::trigger_remove_on(server, caster, super::types::BuffRemoveOn::AutoAttack, 0);
    }
    let weapon_anim = weapon_attack_anim_id(server, skill, caster);
    let mut fired = SCSkillFiredPacket {
        id: skill.id,
        tl: skill.tl_id(),
        caster: ctx.caster_caster,
        target: ctx.target_caster,
        skill_object: ctx.skill_object.clone(),
        computed_delay: total_delay,
        channeling_time: t.channeling_time,
        fire_anim_id,
    };
    if weapon_anim > 0 {
        fired.fire_anim_id = weapon_anim;
    }
    // The 1.2 client reacts to its own `SCSkillStarted` of a play / pause score skill (special
    // effects 93 / 94) by sending the MIDI cache / the end of the music. An instant cast has no
    // cast-time `SCSkillStarted`, so the validated cast announces itself right before its fire.
    if std::mem::take(&mut skill.state().music_started_pending) {
        broadcast_with_subject(
            server,
            caster,
            ctx.target.as_obj(),
            &SCSkillStartedPacket::new(
                skill.id,
                fired.tl,
                ctx.caster_caster,
                ctx.target_caster,
                ctx.skill_object.clone(),
            ),
            true,
        );
    }
    if encounters::is_wind_sealstone_launch_skill(skill.id)
        || encounters::is_musperosa_witness_skill(skill.id)
    {
        for encounter in encounter_hooks::all() {
            encounter.on_skill_fired(server, skill, caster);
        }
    }
    broadcast_with_subject(server, caster, ctx.target.as_obj(), &fired, true);
    if total_delay > 0 {
        let skill2 = skill.clone();
        let ctx2 = ctx.clone();
        let timeline = fired.tl;
        let scheduled = super::tasks::schedule(server, i64::from(total_delay), move |srv| {
            // ApplySkillTask
            if skill2.tl_id() != timeline {
                // A newer use of the same SkillRun took the timeline; it recovered this id.
                return;
            }
            if skill2.cancelled() {
                end_skill(&srv, &skill2, &ctx2.caster);
                return;
            }
            if !ctx2.has_live_handles(&srv) {
                skill2.state().cancelled = true;
                end_skill(&srv, &skill2, &ctx2.caster);
                return;
            }
            let mut ctx2 = ctx2;
            if let Some(target) = resolve_hound_cannon_impact(&srv, skill2.id, &ctx2) {
                ctx2.target = target;
            }
            apply_effects(&srv, &skill2, &ctx2);
            end_skill(&srv, &skill2, &ctx2.caster);
        });
        if !scheduled {
            // No scheduler: apply now and close the timeline instead of leaking it.
            if ctx.has_live_handles(server) {
                apply_effects(server, skill, ctx);
            }
            end_skill(server, skill, caster);
        }
    } else {
        apply_effects(server, skill, ctx);
        end_skill(server, skill, caster);
    }
}

/// `Skill.GetWeaponAttackAnimId(caster)`.
/// The fire clip for a caster whose weapons are of `wield_kind` (`weapon_wield_kind`: 2 two-handed, 3 two weapons): the skill's
/// two-handed or dual wield variant when it has one, else `fire_anim_id`. The 1.2 client plays the clip it is sent and picks no
/// variant itself: sent only `fire_anim_id`, it swung a greatsword with Precision Strike's `onehand_co_sk_weapon_blunt_2`
/// (skill parity trace, 2026-11-03).
pub(super) fn fire_anim_for(t: &SkillTemplate, wield_kind: i32) -> u32 {
    match wield_kind {
        2 if t.twohand_fire_anim_id != 0 => t.twohand_fire_anim_id,
        3 if t.dual_wield_fire_anim_id != 0 => t.dual_wield_fire_anim_id,
        _ => t.fire_anim_id,
    }
}

fn weapon_attack_anim_id(server: &GameServer, skill: &SkillRun, caster: &WorldObject) -> u32 {
    if !matches!(skill.template.id, 2..=4) {
        return 0;
    }
    let idx = {
        let mut s = skill.state();
        let i = s.auto_attack_index;
        s.auto_attack_index += 1;
        i
    };
    if caster.as_npc().is_some() {
        return (idx % 2 + 1) as u32;
    }
    if caster.as_player().is_none() {
        skill.state().auto_attack_index -= 1;
        return 0;
    }
    let slot = match skill.template.id {
        3 => equip_slot::OFFHAND,
        4 => equip_slot::RANGED,
        _ => equip_slot::MAINHAND,
    };
    let items = server.systems.skills.ext.items();
    match items.weapon_holdable(server, caster, slot) {
        Some(h) => items.weapon_attack_anim(server, h.holdable_id, idx, skill.template.id == 3),
        None => {
            if idx % 2 == 0 {
                1
            } else {
                2
            }
        }
    }
}

/// Extends a running direct cast's end by `delay_ms` (`DisturbCasting` with a delay, WP-1:
/// the 1.2 client adds the delay to the cast bar when it receives `SCCastingDelayed`). Returns
/// the active cast timeline, or `None` when there is no extendable direct cast task.
pub fn delay_cast(unit: &WorldObject, delay_ms: i64) -> Option<u16> {
    if delay_ms <= 0 {
        return None;
    }
    unit.with_unit(|u| {
        let task = u.unit_mut().skill_state.skill_task.as_mut()?;
        if task.kind != SkillTaskKind::Cast || !task.skill.template.casting_delayable {
            return None;
        }
        let mut run = task.skill.state();
        if run.cancelled || run.tl_id == 0 {
            return None;
        }
        task.extend_ms = task.extend_ms.saturating_add(delay_ms);
        if run.cast_ends_at_ms > 0 {
            run.cast_ends_at_ms = run.cast_ends_at_ms.saturating_add(delay_ms);
        }
        Some(run.tl_id)
    })
    .flatten()
}

/// Scales animation `combat_sync_time` by `AttackAnimSpeedMul` (`#140`).
pub(crate) fn scale_animation_time(caster: &WorldObject, milliseconds: i32) -> i32 {
    if milliseconds <= 0 {
        return 0;
    }
    let bonus = caster
        .with_unit(|u| {
            u.unit()
                .calculate_with_bonuses(0.0, UnitAttribute::AttackAnimSpeedMul, now_ms())
                .trunc()
        })
        .unwrap_or(0.0);
    let rate = (1.0 + bonus.max(-999.0) / 1000.0).max(0.1);
    (f64::from(milliseconds) / rate)
        .trunc()
        .clamp(0.0, f64::from(i32::MAX)) as i32
}

/// Applies damage-induced cast pushback (`CastingTolerance` + `CastingDelayTime`) to active
/// delayable direct casts and plot cast waits, broadcasting `SCCastingDelayedPacket` (`#140`).
pub(crate) fn on_damage_cast_pushback(server: &GameServer, unit: &WorldObject, damage: i32) {
    if damage <= 0 {
        return;
    }
    let Some((hp, max_hp, level, owner_type, has_direct, plot)) = unit.with_unit(|u| {
        let base = u.unit();
        let has_direct =
            base.skill_state.skill_task.as_ref().is_some_and(|t| {
                t.kind == SkillTaskKind::Cast && t.skill.template.casting_delayable
            });
        let plot = base.skill_state.active_plot.clone();
        (
            base.hp,
            base.max_hp,
            base.level,
            FormulaOwnerType::from_u8(u.base_unit_type() as u8),
            has_direct,
            plot,
        )
    }) else {
        return;
    };
    if hp <= 0 || max_hp <= 0 {
        return;
    }
    let has_plot = plot.as_ref().is_some_and(|p| p.0.has_active_cast_wait());
    if !has_direct && !has_plot {
        return;
    }
    let Some(delay_formula) = server
        .game_data
        .formulas
        .get_formula_by_kind(FormulaKind::CastingDelayTime)
    else {
        return;
    };
    let lv_params: HashMap<&str, f64> = [("level", f64::from(level))].into();
    let base_tol = owner_type
        .and_then(|ot| {
            server
                .game_data
                .formulas
                .get_unit_formula(ot, UnitFormulaKind::CastingTolerance)
        })
        .map(|f| f.evaluate(&lv_params))
        .unwrap_or(100.0);
    let tolerance = unit
        .with_unit(|u| {
            u.unit()
                .calculate_with_bonuses(base_tol, UnitAttribute::CastingTolerance, now_ms())
        })
        .unwrap_or(base_tol);
    if !tolerance.is_finite() || tolerance <= 0.0 {
        return;
    }
    let params: HashMap<&str, f64> = [
        ("casting_tolerance", tolerance),
        (
            "damage_percent",
            f64::from(damage) * 100.0 / f64::from(max_hp),
        ),
    ]
    .into();
    let delay = delay_formula.evaluate(&params);
    if !delay.is_finite() || delay <= 0.0 {
        return;
    }
    let delay_ms = delay.clamp(0.0, f64::from(i32::MAX)) as i64;
    if delay_ms <= 0 {
        return;
    }
    let skill_tl = delay_cast(unit, delay_ms).unwrap_or(0);
    let plot_tl = plot
        .as_ref()
        .filter(|p| p.0.delay_cast_waits(delay_ms))
        .map_or(0, |p| p.0.skill.tl_id());
    if skill_tl != 0 || plot_tl != 0 {
        broadcast(
            server,
            unit,
            &SCCastingDelayedPacket {
                tl: skill_tl,
                plot_tl,
                delay: delay_ms as u32,
            },
            true,
        );
    }
}

/// Cancels active cancelable direct casts, channels, and plot cast waits when accepted local
/// movement occurs (skipping while an active skill controller owns forced motion, `#140`).
pub(crate) fn on_movement_cancel_cast(
    server: &GameServer,
    unit: &WorldObject,
    old_pos: (f32, f32, f32),
    old_rot: (f32, f32, f32),
    old_parent: u32,
) {
    let Some((new_pos, new_rot, new_parent, has_sc, task, plot)) = unit.with_unit(|u| {
        let base = u.unit();
        let t = &base.transform;
        (
            (t.x, t.y, t.z),
            (t.rot_x, t.rot_y, t.rot_z),
            t.parent_obj_id,
            base.skill_state.active_skill_controller.is_some(),
            base.skill_state.skill_task.clone(),
            base.skill_state.active_plot.clone(),
        )
    }) else {
        return;
    };
    if has_sc {
        return;
    }
    let same_parent = old_parent == new_parent;
    let encoded = aaemu_commons::helpers::encode_position(old_pos.0, old_pos.1, old_pos.2);
    let quantized = aaemu_commons::helpers::decode_position(&encoded);
    let moved = !same_parent || (old_pos != new_pos && quantized != new_pos);
    let turned = old_rot != new_rot && {
        let q = (
            convert_direction_to_radian(convert_radian_to_direction(f64::from(old_rot.0))) as f32,
            convert_direction_to_radian(convert_radian_to_direction(f64::from(old_rot.1))) as f32,
            convert_direction_to_radian(convert_radian_to_direction(f64::from(old_rot.2))) as f32,
        );
        q != new_rot
    };
    if !moved && !turned {
        return;
    }
    if let Some(p) = plot {
        if moved || p.0.skill.template.stop_casting_by_turn {
            p.0.cancel_cast_waits();
        }
    }
    if let Some(task) = task {
        let (cancelable, channel_doodad) = match task.kind {
            SkillTaskKind::Cast => (task.skill.template.casting_cancelable, 0),
            SkillTaskKind::EndChanneling { channel_doodad } => {
                (task.skill.template.channeling_cancelable, channel_doodad)
            }
        };
        if cancelable && (moved || task.skill.template.stop_casting_by_turn) {
            stop(server, &task.skill, unit, channel_doodad);
        }
    }
}
