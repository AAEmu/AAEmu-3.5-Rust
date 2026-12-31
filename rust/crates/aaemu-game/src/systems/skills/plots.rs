//! Plots: `Plot.RunAsync`, `PlotTree.ExecuteAsync` (event queue with delays, tickets,
//! conditions, channeling finish, cancellation), `PlotNode.Execute` (`SCPlotEventPacket`),
//! `PlotEventEffect.ApplyEffect`, `PlotEventCondition` / `PlotCondition.Check`,
//! `PlotTargetInfo` (source / target update methods incl. area / random unit / random area) and
//! `PlotNextEvent.GetDelay`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rand::Rng;

use crate::models::unit::SkillAttribute;
use crate::server::GameServer;
use crate::systems::instances::encounters::registry::{self as encounters, PlotGround};
use crate::world::{now_ms, WorldObject};

use super::broadcast;
use super::data::{EffectKind, EffectTemplate, PlotEventTemplate, PlotTree};
use super::effects::{self, EffectArgs, EffectSource};
use super::geometry::{around_shape, pos_unit_from, world_pos, PosUnit, Target};
use super::packets::{
    SCPlotCastingStoppedPacket, SCPlotChannelingStoppedPacket, SCPlotEndedPacket, SCPlotEventPacket,
};
use super::relation::{filter_with_relation, is_relation_valid, relation_to};
use super::skill::{apply_skill_modifiers, CastCtx};
use super::state::{DirectCastEnd, PlotStateRef, SkillRef};
use super::stats::{stat, StatKind};
use super::types::{CastAction, PlotObject, RelationState, SkillTargetRelation};

#[cfg(test)]
#[path = "plot_aoe_tests.rs"]
mod aoe_tests;

#[cfg(test)]
#[path = "plot_cast_tests.rs"]
pub(crate) mod cast_tests;

#[cfg(test)]
#[path = "tiger_strike_tests.rs"]
mod tiger_strike_tests;

const MISSILE_RAIN: u32 = 13_281;
const MISSILE_RAIN_IMPACT_RADIUS: f32 = 1.5;

/// The mutable part of `PlotState`.
#[derive(Debug, Default)]
pub struct PlotStateInner {
    pub tickets: HashMap<u32, i32>,
    pub variables: [i32; 12],
    pub combat_dice_roll: u8,
    pub is_casting: bool,
    /// A damage or other non-special, non-buff effect already landed (a cancel after that keeps
    /// the skill's cooldown).
    pub effect_landed: bool,
    pub is_channeling: bool,
    /// `ChanneledBuffs` (unit, buff id).
    pub channeled_buffs: Vec<(WorldObject, u32)>,
    /// `HitObjects` (event id -> obj ids).
    pub hit_objects: HashMap<u32, Vec<u32>>,
    /// Compatibility policy: first-seen distinct targets in this plot's current AoE wave.
    /// Retain only the first authored maximum rank; later targets all use the final rate.
    aoe_diminishing_ranks: HashMap<u32, u32>,
    /// `PlotState.CastingUsePercent`: percent of the cast wait that was released / completed
    /// for the currently executing node, read by `PlotCondition` kind 18.
    pub casting_use_percent: Option<i32>,
    /// `PlotState.ArmCastingUse` (`_castingExit`, `_castingStartedAt`, `_castingDurationMs`,
    /// `_releasedCastingPercent`): the one armed `casting` + `casting_useable` next event.
    casting_use_exit: Option<usize>,
    casting_use_started_at_ms: i64,
    casting_use_duration_ms: i32,
    released_casting_percent: Option<i32>,
}

/// `PlotState`.
#[derive(Debug)]
pub struct PlotState {
    pub skill: SkillRef,
    pub ctx: CastCtx,
    triggered: bool,
    cancellation: AtomicBool,
    finish_channeling: AtomicBool,
    // Negative while the plot is running its setup events, positive once a timed edge is queued.
    cast_deadline_ms: AtomicI64,
    // Pending cast pushback delay (ms) applied to queued delayable cast waits (`#140`).
    cast_delay_ms: AtomicI64,
    // True while any queued / pending cast wait on this plot is delayable (`#140`).
    has_delayable_cast: AtomicBool,
    // True while any queued / pending cast or channel wait on this plot is active (`#140`).
    has_cancelable_cast: AtomicBool,
    wake: tokio::sync::Notify,
    inner: Mutex<PlotStateInner>,
}

impl PlotState {
    pub fn new(skill: SkillRef, ctx: CastCtx) -> Arc<Self> {
        let triggered = skill.state().triggered;
        Arc::new(Self {
            skill,
            ctx,
            triggered,
            cancellation: AtomicBool::new(false),
            finish_channeling: AtomicBool::new(false),
            cast_deadline_ms: AtomicI64::new(0),
            cast_delay_ms: AtomicI64::new(0),
            has_delayable_cast: AtomicBool::new(false),
            has_cancelable_cast: AtomicBool::new(false),
            wake: tokio::sync::Notify::new(),
            inner: Mutex::new(PlotStateInner::default()),
        })
    }

    /// Delays any active delayable cast waits on this plot by `delay_ms` (`#140`).
    pub(crate) fn delay_cast_waits(&self, delay_ms: i64) -> bool {
        if delay_ms <= 0
            || self.cancellation_requested()
            || !self.has_delayable_cast.load(Ordering::SeqCst)
        {
            return false;
        }
        self.cast_delay_ms.fetch_add(delay_ms, Ordering::SeqCst);
        self.wake.notify_one();
        true
    }

    /// Cancels active cast/channel waits on this plot when the caster moves (`#140`).
    pub(crate) fn cancel_cast_waits(&self) -> bool {
        if self.cancellation_requested() || !self.has_cancelable_cast.load(Ordering::SeqCst) {
            return false;
        }
        self.request_cancellation();
        true
    }

    /// True while this plot has an active cast wait (`#166`).
    pub(crate) fn has_active_cast_wait(&self) -> bool {
        !self.cancellation_requested() && self.cast_deadline_ms.load(Ordering::Relaxed) != 0
    }

    pub fn inner(&self) -> MutexGuard<'_, PlotStateInner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn cast_wait_ms(&self, now: i64) -> Option<i64> {
        let deadline = self.cast_deadline_ms.load(Ordering::Relaxed);
        (deadline != 0).then(|| {
            if self.cancellation_requested() {
                1 // Keep the slot until cancellation has refunded cooldowns.
            } else {
                deadline.saturating_abs().saturating_sub(now).max(1)
            }
        })
    }

    pub fn cancellation_requested(&self) -> bool {
        self.cancellation.load(Ordering::SeqCst)
    }

    pub fn request_cancellation(&self) {
        self.cancellation.store(true, Ordering::SeqCst);
        self.wake.notify_one();
    }

    pub fn channeling_finish_requested(&self) -> bool {
        self.finish_channeling.load(Ordering::SeqCst)
    }

    /// `FinishChanneling()`.
    pub fn finish_channeling(&self) {
        self.finish_channeling.store(true, Ordering::SeqCst);
        self.wake.notify_one();
    }

    /// `PermitChanneling()`.
    pub fn permit_channeling(&self) {
        self.finish_channeling.store(false, Ordering::SeqCst);
    }

    pub fn caster(&self) -> &WorldObject {
        &self.ctx.caster
    }

    /// Server compatibility policy, not a recovered retail counter (see PORTING.md).
    /// Called before damage hit resolution, including miss/immunity checks. Sibling
    /// projectiles share this plot instance; repeat hits reuse their target's wave rank.
    pub(super) fn aoe_damage_multiplier(&self, rates: &HashMap<u32, f32>, target_id: u32) -> f32 {
        let Some(last_rank) = rates.keys().copied().max().filter(|&rank| rank > 0) else {
            return 1.0;
        };
        let mut inner = self.inner();
        let ranks = &mut inner.aoe_diminishing_ranks;
        let rank = if let Some(&rank) = ranks.get(&target_id) {
            rank
        } else if ranks.len() < last_rank as usize {
            let rank = ranks.len() as u32 + 1;
            ranks.insert(target_id, rank);
            rank
        } else {
            // No need to retain more identities: every subsequent target, including
            // repeat hits on one of those targets, receives the same final rate.
            last_rank
        };
        rates.get(&rank).copied().unwrap_or(100.0).max(0.0) / 100.0
    }

    pub(super) fn reset_aoe_diminishing(&self) {
        self.inner().aoe_diminishing_ranks.clear();
    }

    /// `PlotState.ArmCastingUse(exit, durationMs, startedAtMs)`: arms the cast wait for a node
    /// reached through a `casting && casting_useable` next event of a `CastingUseable` skill.
    /// Only the first armed exit is kept.
    pub(crate) fn arm_casting_use(
        &self,
        exit: usize,
        next: &super::data::plots::PlotNextEvent,
        duration_ms: i32,
        started_at_ms: i64,
    ) {
        if duration_ms <= 0
            || !next.casting
            || !next.casting_useable
            || !self.skill.template.casting_useable
        {
            return;
        }
        let mut inner = self.inner();
        if inner.casting_use_exit.is_some() {
            return;
        }
        inner.casting_use_exit = Some(exit);
        inner.casting_use_started_at_ms = started_at_ms;
        inner.casting_use_duration_ms = duration_ms;
        inner.released_casting_percent = None;
    }

    /// `PlotState.TryRequestCastingUse(plotTlId, nowMs)`: the client asks to release the
    /// armed plot cast wait at the current progress percent. The released percent is kept and
    /// returned when the exit node runs (`TryCompleteCasting`).
    pub fn try_request_casting_use(&self, plot_tl_id: u16, now_ms: i64) -> bool {
        if self.cancellation_requested() || plot_tl_id == 0 || self.skill.tl_id() != plot_tl_id {
            return false;
        }
        let mut inner = self.inner();
        if inner.casting_use_exit.is_none()
            || inner.released_casting_percent.is_some()
            || inner.casting_use_duration_ms <= 0
        {
            return false;
        }
        let elapsed = now_ms
            .saturating_sub(inner.casting_use_started_at_ms)
            .max(0);
        if elapsed >= i64::from(inner.casting_use_duration_ms) {
            return false;
        }
        let percent = (elapsed * 100 / i64::from(inner.casting_use_duration_ms)) as i32;
        inner.released_casting_percent = Some(percent);
        // The tree loop sleeps until the next queue deadline (or cancellation/channel finish);
        // a release makes the armed cast node due now, so wake it to run `TryCompleteCasting`.
        self.wake.notify_one();
        true
    }

    /// `PlotState.TryCompleteCasting(exit, due, out percent)`: a cast node with an armed
    /// `casting` next event becomes due when its delay elapsed (`100` percent) or when
    /// `CSFireCastingSkillPacket` released it early. `percent` is the released / completed
    /// `CastingUsePercent` carried to the node's condition and effects.
    fn try_complete_casting(&self, exit: usize, due: bool) -> (bool, i32) {
        let mut inner = self.inner();
        let is_active_exit = inner.casting_use_exit == Some(exit);
        let release = if is_active_exit {
            inner.released_casting_percent
        } else {
            None
        };
        let percent = release.unwrap_or(100);
        if self.cancellation_requested() || (!due && release.is_none()) {
            return (false, percent);
        }
        if is_active_exit {
            inner.casting_use_exit = None;
            inner.released_casting_percent = None;
        }
        (true, percent)
    }

    /// `PlotState.ClearCastingUse()`.
    fn clear_casting_use(&self) {
        let mut inner = self.inner();
        inner.casting_use_exit = None;
        inner.released_casting_percent = None;
    }
}

/// `PlotTargetInfo`.
#[derive(Debug, Clone)]
pub struct PlotTargetInfo {
    pub source: Option<Target>,
    previous_source: Option<Target>,
    pub target: Option<Target>,
    previous_target: Option<Target>,
    pub effected: Vec<Target>,
}

impl PlotTargetInfo {
    /// `new PlotTargetInfo(state)`.
    pub fn from_state(state: &PlotState) -> Self {
        Self {
            source: None,
            previous_source: Some(Target::Obj(state.ctx.caster.clone())),
            target: None,
            previous_target: Some(state.ctx.target.clone()),
            effected: Vec::new(),
        }
    }

    /// `new PlotTargetInfo(source, target)`.
    pub fn new(source: Option<Target>, target: Option<Target>) -> Self {
        Self {
            source: source.clone(),
            previous_source: source,
            target: target.clone(),
            previous_target: target,
            effected: Vec::new(),
        }
    }
}

/// `Plot.RunAsync`: starts the plot tree of `plot_id` on its own task. A plot that cannot run
/// (runtime refusal, no scheduler) is ended through [`do_plot_end`], which releases its timeline
/// id instead of leaking it (the C# only had the tree path).
pub fn run_plot(server: &GameServer, plot_id: u32, ctx: CastCtx, skill: SkillRef) {
    let state = PlotState::new(skill.clone(), ctx);
    let caster = state.ctx.caster.clone();
    let is_player = caster.as_player().is_some();
    if is_player {
        // Reserve the cast phase before the plot task gets its first poll.
        let data = &server.game_data.systems.skills;
        if let Some(tree) = data.plots.tree(plot_id) {
            let targets = PlotTargetInfo::new(
                Some(Target::Obj(caster.clone())),
                Some(state.ctx.target.clone()),
            );
            let mut cast_ms = 0;
            let mut pending = vec![0];
            let mut visited = HashSet::new();
            while let Some(node) = pending.pop() {
                if !visited.insert(node) {
                    continue;
                }
                for &child in &tree.nodes[node].children {
                    let Some(next) = data.plots.parent_next_event(tree, child) else {
                        continue;
                    };
                    if next.casting || next.channeling {
                        cast_ms = cast_ms.max(compute_delay(server, tree, child, &state, &targets));
                    } else if next.delay == 0 && next.speed == 0 && !next.add_anim_cs_time {
                        pending.push(child);
                    }
                }
            }
            if cast_ms > 0 {
                state.cast_deadline_ms.store(
                    -now_ms().saturating_add(i64::from(cast_ms)),
                    Ordering::Relaxed,
                );
            }
        }
    }
    let mut reels = None;
    let publish_plot = || {
        reels = caster.with_unit(|u| {
            let run = &mut u.unit_mut().skill_state;
            let reels = if is_player && is_sport_reel(state.skill.id) {
                run.player_plots
                    .iter()
                    .filter(|old| is_sport_reel(old.0.skill.id))
                    .cloned()
                    .collect()
            } else {
                Vec::new()
            };
            let plot = PlotStateRef(state.clone());
            run.active_plot = Some(plot.clone());
            if is_player {
                run.player_plots.push(plot);
            }
            reels
        });
        skill.state().active_plot = Some(state.clone());
    };
    if !crate::systems::housing::dominion::runtime::begin_plot(server, &state, publish_plot) {
        skill.state().active_plot = Some(state.clone());
        state.request_cancellation();
        do_plot_end(server, &state);
        return;
    }
    for old in reels.into_iter().flatten() {
        // A handoff must keep the cooldowns the replacement just committed.
        old.0.skill.state().plot_cooldown_snapshot = None;
        old.0.request_cancellation();
    }
    let Some(srv) = server.systems.skills.server() else {
        tracing::debug!("skills: no bound server, plot {plot_id} not run");
        do_plot_end(server, &state);
        return;
    };
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        tracing::debug!("skills: no Tokio runtime, plot {plot_id} not run");
        do_plot_end(server, &state);
        return;
    };
    handle.spawn(async move {
        execute_tree(&srv, plot_id, &state).await;
        finish_item_plot(&srv, plot_id, &state);
    });
}

/// The player sport-fishing reel response skills (r208022 `tagged_skills` tag 1024 also holds
/// the initial cast 21578, the landing 21322 and the fish AI skills 21608 / 21616, which must
/// never supersede or be superseded, so the tag is not used).
const SPORT_REEL_RESPONSE_SKILLS: [u32; 5] = [21135, 21194, 21195, 21196, 21290];
/// The r208022 fishing cast (21578, plot 821) keeps a 220 s channel edge open
/// while the player uses the reel responses. A reel never cancels that plot.
const SPORT_FISHING_CAST: u32 = 21578;

fn is_sport_reel(skill_id: u32) -> bool {
    SPORT_REEL_RESPONSE_SKILLS.contains(&skill_id)
}

/// Remaining time in the current phase, including a phase whose completion is due but
/// whose effects have yet to run. Native sport-fishing reel responses can replace one another.
pub(super) fn player_plot_cast_wait_ms(
    state: &super::state::UnitSkillState,
    next_skill_id: u32,
    now: i64,
) -> Option<i64> {
    state
        .player_plots
        .iter()
        .filter(|p| {
            let id = p.0.skill.id;
            let fishing_response =
                is_sport_reel(next_skill_id) && (id == SPORT_FISHING_CAST || is_sport_reel(id));
            !p.0.triggered && !fishing_response
        })
        .filter_map(|p| p.0.cast_wait_ms(now))
        .max()
}

fn refresh_cast_deadline(
    server: &GameServer,
    tree: &PlotTree,
    state: &PlotState,
    queue: &VecDeque<QueueItem>,
    execute_queue: &VecDeque<ExecuteItem>,
) {
    let data = &server.game_data.systems.skills.plots;
    let delayable = queue.iter().any(|(node, _, _, _)| {
        data.parent_next_event(tree, *node)
            .is_some_and(|next| next.casting && next.casting_delayable)
    });
    let cancelable = queue.iter().any(|(node, _, _, _)| {
        data.parent_next_event(tree, *node)
            .is_some_and(|next| (next.casting || next.channeling) && next.casting_cancelable)
    });
    state.has_delayable_cast.store(delayable, Ordering::SeqCst);
    state
        .has_cancelable_cast
        .store(cancelable, Ordering::SeqCst);
    if state.caster().as_player().is_none() {
        return;
    }
    let timed = |node| {
        data.parent_next_event(tree, node)
            .is_some_and(|next| next.casting || next.channeling)
    };
    let deadline = queue
        .iter()
        .filter(|(node, _, _, _)| timed(*node))
        .map(|(_, due, _, _)| *due)
        .max();
    let pending_completion = execute_queue.iter().any(|(node, _, _, _)| timed(*node));
    let old = state.cast_deadline_ms.load(Ordering::Relaxed);
    let now = now_ms();
    // The initial reservation also covers zero-delay setup events before the first phase.
    let next = deadline.unwrap_or_else(|| {
        if pending_completion {
            now
        } else if old < 0
            && (!execute_queue.is_empty() || queue.iter().any(|(_, due, _, _)| *due <= now))
        {
            old
        } else {
            0
        }
    });
    state.cast_deadline_ms.store(next, Ordering::Relaxed);
}

/// The item part of `Plot.RunAsync` after the tree has run: for an item-cast plot of a
/// character, `Character.ItemUse` (unless cancelled) and the `ItemUnlock` of the source item.
///
/// The C# holds the `SkillSourceItem` reference resolved when the cast started and sends the
/// unlock for it even when the item is gone by now. Here the item is looked up again, and a
/// source item the plot itself used up (a stackable `use_skill_as_reagent` item, e.g. the
/// stones of the stone-throwing plot, is consumed by the effects while the plot runs) no longer
/// exists: nothing is left to unlock then, so the unlock is skipped. `Character.ItemUse(item)`
/// does not need the item: the quest event uses the template id captured when the cast started
/// (`SkillCaster::Item::item_template_id`), so it still fires for a consumed source item (quests
/// 1315 and 3541 use the source item as their own reagent).
pub(crate) fn finish_item_plot(server: &GameServer, plot_id: u32, state: &Arc<PlotState>) {
    let (
        super::types::SkillCaster::Item {
            item_id,
            item_template_id,
            ..
        },
        Some(p),
    ) = (state.ctx.caster_caster, state.ctx.caster.as_player())
    else {
        return;
    };
    if item_id == 0 {
        return;
    }
    if !state.cancellation_requested() && item_template_id > 0 {
        server
            .systems
            .skills
            .ext
            .quests()
            .item_use_template(server, p, item_template_id);
    }
    if !server
        .systems
        .skills
        .ext
        .items()
        .unlock_item(server, p, item_id)
    {
        tracing::debug!(
            "plot {plot_id} (skill {}): source item {item_id} was consumed, no ItemUnlock sent",
            state.skill.template.id
        );
    }
}

/// Queued plot node: `(node, due unix ms, target info, inherited casting use percent)`.
type QueueItem = (usize, i64, PlotTargetInfo, Option<i32>);

/// A due node whose effects and packet are still pending:
/// `(node, target info, condition, casting use percent)`.
type ExecuteItem = (usize, PlotTargetInfo, bool, Option<i32>);

/// Test-only one-shot flush stall: `(plot id, event id, ms)`. The next flush that carries
/// `event id` sleeps before it applies the event's effects, standing in for a stalled runtime.
/// Keyed by plot and event so parallel plot tests are not affected.
#[cfg(test)]
static TEST_FLUSH_STALL: Mutex<Option<(u32, u32, u64)>> = Mutex::new(None);

#[cfg(test)]
pub(crate) fn stall_next_flush_with(plot_id: u32, event_id: u32, ms: u64) {
    *TEST_FLUSH_STALL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((plot_id, event_id, ms));
}

#[cfg(test)]
fn apply_test_flush_stall(tree: &PlotTree, q: &VecDeque<ExecuteItem>) {
    // Take the matching stall out under the lock, release it, then sleep: every plot flush in
    // a test takes this lock, so holding it across the sleep would pause non-matching flushes
    // in parallel tests too.
    let ms = {
        let mut stall = TEST_FLUSH_STALL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some((plot_id, event_id, ms)) = *stall else {
            return;
        };
        if tree.plot_id != plot_id
            || !q
                .iter()
                .any(|(node, _, _, _)| tree.nodes[*node].event_id == event_id)
        {
            return;
        }
        *stall = None;
        ms
    };
    std::thread::sleep(Duration::from_millis(ms));
}

/// Whether any event of the plot tree selects another target (`Area`, `RandomUnit` or
/// `RandomArea`): chain and area plots must continue after their primary target dies.
fn tree_has_alternate_target_selection(data: &super::data::Data, tree: &PlotTree) -> bool {
    let mut stack = vec![0usize];
    let mut visited = HashSet::new();
    while let Some(index) = stack.pop() {
        let Some(node) = tree.nodes.get(index) else {
            continue;
        };
        if !visited.insert(node.event_id) {
            continue;
        }
        if let Some(event) = data.plots.event(node.event_id) {
            if (5..=7).contains(&event.target_update_method_id) {
                return true;
            }
        }
        stack.extend(node.children.iter().copied());
    }
    false
}

/// `PlotTree.ExecuteAsync`.
pub async fn execute_tree(server: &GameServer, plot_id: u32, state: &Arc<PlotState>) {
    let data = &server.game_data.systems.skills;
    let Some(tree) = data.plots.tree(plot_id).cloned() else {
        tracing::error!("Plot {plot_id} has no tree");
        do_plot_end(server, state);
        return;
    };
    let alternate_targets = tree_has_alternate_target_selection(data, &tree);
    let mut queue: VecDeque<QueueItem> = VecDeque::new();
    let mut execute_queue: VecDeque<ExecuteItem> = VecDeque::new();
    queue.push_back((0, now_ms(), PlotTargetInfo::from_state(state), None));
    let mut last_event = 1u8;
    while !queue.is_empty() || !execute_queue.is_empty() {
        // Checked before the flush so a cancel drops pending effects like the C# (which returns
        // before its final `FlushExecutionQueue`).
        if state.cancellation_requested() {
            let phase = state.cast_deadline_ms.load(Ordering::Relaxed);
            let (casting, landed) = {
                let inner = state.inner();
                let casting = if state.caster().as_player().is_some() {
                    phase != 0
                } else {
                    inner.is_casting
                };
                (casting, inner.effect_landed)
            };
            if casting && !landed {
                super::skill::refund_cancelled_plot_cooldown(server, &state.skill, state.caster());
            }
            let preserves_line = state.caster().as_player().is_some_and(|p| {
                crate::systems::economy::fishing::has_hooked_fish(
                    server,
                    p,
                    state.skill.active_fishing_cast_id(),
                )
            });
            if casting && !preserves_line {
                let tl = state.skill.tl_id();
                broadcast(
                    server,
                    state.caster(),
                    &SCPlotCastingStoppedPacket {
                        tl,
                        duration: 0,
                        last_event,
                    },
                    true,
                );
                broadcast(
                    server,
                    state.caster(),
                    &SCPlotChannelingStoppedPacket {
                        tl,
                        duration: 0,
                        last_event: 1,
                    },
                    true,
                );
            }
            do_plot_end(server, state);
            return;
        }
        // Single-target plot skills end when the original target dies (prevents a loop or an
        // animation waiting forever); plots with alternate target selection (chain / area) keep
        // running after the primary target dies.
        if !alternate_targets {
            if let Target::Obj(target) = &state.ctx.target {
                if target.obj_id() != state.ctx.caster.obj_id()
                    && target.with_unit(|u| u.unit().hp) == Some(0)
                {
                    state.request_cancellation();
                    do_plot_end(server, state);
                    return;
                }
            }
        }
        // The queue can run dry while due nodes still wait for their flush (their children are
        // only enqueued by the flush, see `flush_execution_queue`).
        if queue.is_empty() {
            flush_execution_queue(server, &tree, &mut execute_queue, state, &mut queue);
            refresh_cast_deadline(server, &tree, state, &queue, &execute_queue);
            continue;
        }
        let extra_delay = state.cast_delay_ms.swap(0, Ordering::SeqCst);
        if extra_delay > 0 {
            for (q_node, due, _, _) in &mut queue {
                if data
                    .plots
                    .parent_next_event(&tree, *q_node)
                    .is_some_and(|next| next.casting && next.casting_delayable)
                {
                    *due = due.saturating_add(extra_delay);
                }
            }
            refresh_cast_deadline(server, &tree, state, &queue, &execute_queue);
        }
        let mut item = queue.pop_front().expect("queue was checked non-empty");
        let now = now_ms();
        let node = item.0;
        let parent_percent = item.3;
        let mut casting_percent = parent_percent;
        let is_channeling = state.inner().is_channeling;
        if is_channeling && state.channeling_finish_requested() {
            state.inner().casting_use_percent = parent_percent;
            handle_channeling_finish(server, &tree, node, state, &mut queue, &item);
            refresh_cast_deadline(server, &tree, state, &queue, &execute_queue);
            last_event = 0;
            continue;
        }
        let event_id = tree.nodes[node].event_id;
        let Some(event) = data.plots.event(event_id) else {
            continue;
        };
        let mut due = now >= item.1;
        if data
            .plots
            .parent_next_event(&tree, node)
            .is_some_and(|next| next.casting)
        {
            let (complete, percent) = state.try_complete_casting(node, due);
            due = complete;
            if due {
                casting_percent = Some(percent);
            }
        }
        if due {
            let count = {
                let mut inner = state.inner();
                let c = inner.tickets.entry(event_id).or_insert(0);
                *c += 1;
                *c
            };
            if count > event.tickets && event.tickets > 1 {
                continue;
            }
            state.inner().casting_use_percent = casting_percent;
            update_target_info(server, &mut item.2, event, state);
            if item.2.target.is_none() {
                continue;
            }
            let condition = check_conditions(server, event, state, &item.2);
            // The effects (and the packet) are applied at the flush; the children are
            // scheduled from the time that flush reaches the client, not from this pop.
            execute_queue.push_back((node, item.2.clone(), condition, casting_percent));
        } else {
            queue.push_back(item);
            flush_execution_queue(server, &tree, &mut execute_queue, state, &mut queue);
        }
        refresh_cast_deadline(server, &tree, state, &queue, &execute_queue);
        if !queue.is_empty() {
            let now = now_ms();
            let delay = queue.iter().map(|q| q.1 - now).min().unwrap_or(0).max(0);
            if delay > 0 {
                // Sleep directly until the next node is due instead of polling every 15 ms,
                // while still waking immediately on cancellation or channel finish.
                tokio::select! {
                    () = tokio::time::sleep(Duration::from_millis(delay as u64)) => {}
                    () = state.wake.notified() => {}
                }
            }
        }
    }
    flush_execution_queue(server, &tree, &mut execute_queue, state, &mut queue);
    do_plot_end(server, state);
}

fn handle_channeling_finish(
    server: &GameServer,
    tree: &PlotTree,
    node: usize,
    state: &Arc<PlotState>,
    queue: &mut VecDeque<QueueItem>,
    item: &QueueItem,
) {
    let data = &server.game_data.systems.skills;
    end_plot_channel(server, state);
    let Some(parent_next) = data.plots.parent_next_event(tree, node) else {
        return;
    };
    if !parent_next.channeling {
        return;
    }
    state.permit_channeling();
    execute_node(server, tree, node, state, &item.2);
    let mut queued: HashSet<u32> = queue.iter().map(|q| tree.nodes[q.0].event_id).collect();
    for &child in &tree.nodes[node].children {
        let child_event = tree.nodes[child].event_id;
        if queued.contains(&child_event) {
            continue;
        }
        let per_target = data
            .plots
            .parent_next_event(tree, child)
            .is_some_and(|n| n.per_target);
        let now = now_ms();
        if per_target {
            for t in &item.2.effected {
                let ti = PlotTargetInfo::new(item.2.source.clone(), Some(t.clone()));
                queue.push_back((child, now, ti, item.3));
                queued.insert(child_event);
            }
        } else {
            let ti = PlotTargetInfo::new(item.2.source.clone(), item.2.target.clone());
            queue.push_back((child, now, ti, item.3));
            queued.insert(child_event);
        }
    }
}

fn flush_execution_queue(
    server: &GameServer,
    tree: &PlotTree,
    q: &mut VecDeque<ExecuteItem>,
    state: &Arc<PlotState>,
    queue: &mut VecDeque<QueueItem>,
) {
    #[cfg(test)]
    apply_test_flush_stall(tree, q);
    let data = &server.game_data.systems.skills;
    let mut packets = super::packets::CompressedGamePackets::new();
    let mut executed: Vec<(usize, PlotTargetInfo, bool, Option<i32>)> = Vec::new();
    while let Some((node, ti, condition, casting_percent)) = q.pop_front() {
        if condition {
            state.inner().casting_use_percent = casting_percent;
            if let Some(p) = node_execute_packet(server, tree, node, state, &ti) {
                packets.add(&p);
            }
        }
        executed.push((node, ti, condition, casting_percent));
    }
    // The authored `plot_next_events.delay` counts from the moment the parent event reaches the
    // client, which is this broadcast, not the earlier moment the tree dequeued it. Basing the
    // children on the dequeue time let a deferred flush (the 15 ms between passes, a busy
    // runtime) eat into the delay the client observes: Tiger Strike's leap (plot 17 event 118,
    // 400 ms) could arrive together with, or after, the damage event (121). The C# has the same
    // dequeue-time base.
    let sent_at = now_ms();
    if !packets.is_empty() {
        broadcast(server, state.caster(), &packets, true);
    }
    for (node, ti, condition, casting_percent) in executed {
        for &child in &tree.nodes[node].children {
            let Some(next) = data.plots.parent_next_event(tree, child) else {
                continue;
            };
            // An event that repeats itself is bounded by its tickets. The C# ticket check only
            // limits events with more than one ticket, so the six authored self-loops with a
            // single ticket (Musperosa's Hellfire Breath 5793 among them) repeated until the
            // plot was cancelled and kept their caster busy (deviation, see `PORTING.md`).
            let event_id = tree.nodes[node].event_id;
            if tree.nodes[child].event_id == event_id
                && data.plots.event(event_id).is_some_and(|e| e.tickets <= 1)
            {
                continue;
            }
            if condition != next.fail {
                if next.per_target {
                    for t in &ti.effected {
                        let child_ti = PlotTargetInfo::new(ti.source.clone(), Some(t.clone()));
                        let d = compute_delay(server, tree, child, state, &child_ti);
                        state.arm_casting_use(child, next, d, sent_at);
                        queue.push_back((child, sent_at + i64::from(d), child_ti, casting_percent));
                    }
                } else {
                    let child_ti = PlotTargetInfo::new(ti.source.clone(), ti.target.clone());
                    let d = compute_delay(server, tree, child, state, &child_ti);
                    state.arm_casting_use(child, next, d, sent_at);
                    queue.push_back((child, sent_at + i64::from(d), child_ti, casting_percent));
                }
            }
        }
    }
}

fn end_plot_channel(server: &GameServer, state: &PlotState) {
    let buffs: Vec<(WorldObject, u32)> = state.inner().channeled_buffs.clone();
    for (unit, buff_id) in buffs {
        if !crate::systems::housing::dominion::runtime::cleanup_plot_buff(
            server, state, &unit, buff_id,
        ) {
            super::buffs::remove_buff(server, &unit, buff_id);
        }
    }
}

/// `PlotTree.DoPlotEnd`.
fn do_plot_end(server: &GameServer, state: &Arc<PlotState>) {
    state.clear_casting_use();
    let caster = state.caster().clone();
    let skill = &state.skill;
    let tl = {
        let run = skill.state();
        run.active_plot
            .as_ref()
            .filter(|p| Arc::ptr_eq(p, state))
            .map_or(0, |_| run.tl_id)
    };
    if tl != 0 {
        broadcast(server, &caster, &SCPlotEndedPacket { tl }, true);
    }
    end_plot_channel(server, state);
    // Cooldowns are committed at accepted plot-only use or successful cast, once.
    // Plot completion must not reapply raw durations, extend the tag, or send a second UI update.
    super::skill::reset_cooldown_if_ignored(server, skill, &caster);
    let released = {
        let mut run = skill.state();
        let active = run.active_plot.as_ref();
        let matches = active.is_some_and(|p| Arc::ptr_eq(p, state));
        // A plot-only skill owes no direct cast end. A combined cast keeps the id
        // until both end packets have gone out. An older plot cannot clear a new one.
        if matches {
            run.active_plot = None;
            if skill.template.plot_only || run.direct_cast_end == DirectCastEnd::Sent {
                std::mem::take(&mut run.tl_id)
            } else {
                0
            }
        } else {
            0
        }
    };
    if released != 0 {
        skill.invoke_callback();
        server.systems.skills.tl_ids.release(released);
    }
    caster.with_unit(|u| {
        let s = &mut u.unit_mut().skill_state;
        s.player_plots.retain(|p| !Arc::ptr_eq(&p.0, state));
        if s.active_plot
            .as_ref()
            .is_some_and(|p| Arc::ptr_eq(&p.0, state))
        {
            s.active_plot = None;
        }
    });
}

/// `PlotNode.ComputeDelayMs` = `ParentNextEvent.GetDelay(state, targetInfo, Parent)`.
fn compute_delay(
    server: &GameServer,
    tree: &PlotTree,
    node: usize,
    state: &PlotState,
    ti: &PlotTargetInfo,
) -> i32 {
    let data = &server.game_data.systems.skills;
    let Some(next) = data.plots.parent_next_event(tree, node) else {
        return 0;
    };
    let Some(parent) = tree.nodes[node].parent else {
        return 0;
    };
    let Some(parent_event) = data.plots.event(tree.nodes[parent].event_id) else {
        return 0;
    };
    let caster = state.caster();
    // GetAnimDelay
    let mut anim = 0i32;
    if next.add_anim_cs_time {
        for e in &parent_event.effects {
            if let Some(EffectTemplate::Special(s)) =
                data.effect_by_name(e.actual_id, &e.actual_type)
            {
                if s.special_effect_type_id == 34 {
                    anim = data
                        .anims
                        .get(s.value1 as u32)
                        .map_or(0, |a| a.combat_sync_time);
                    break;
                }
            }
        }
    }
    let anim_time = super::skill::scale_animation_time(caster, anim);
    // GetProjectileDelay
    let mut projectile = 0;
    if next.speed > 0 {
        if let (Some(s), Some(t)) = (&ti.source, &ti.target) {
            let d =
                super::geometry::raw_distance(&world_pos(server, s), &world_pos(server, t), true);
            projectile = (d / next.speed as f32 * 1000.0).round_ties_even() as i32;
        }
    }
    // GetSkillControllerDelay
    let sc = parent_event
        .effects
        .iter()
        .filter(|e| e.actual_type == "SkillController")
        .filter_map(|e| data.skill_controller(e.actual_id))
        .filter(|t| t.value[4] == 1)
        .map(|t| t.value[2])
        .max()
        .unwrap_or(0);
    let mut delay = anim_time + projectile + sc;
    if next.casting {
        let cast_mul = stat(server, caster, StatKind::CastTimeMul);
        delay += (apply_skill_modifiers(
            server,
            &state.skill,
            caster,
            SkillAttribute::CastTime,
            f64::from(next.delay),
        ) * cast_mul) as i32;
    } else {
        delay += next.delay;
    }
    delay.max(0)
}

/// `PlotNode.CheckConditions`.
fn check_conditions(
    server: &GameServer,
    event: &PlotEventTemplate,
    state: &PlotState,
    ti: &PlotTargetInfo,
) -> bool {
    event
        .conditions
        .iter()
        .all(|c| event_condition(server, c, state, ti))
}

fn plot_source(id: i32, state: &PlotState, ti: &PlotTargetInfo) -> Option<Target> {
    match id {
        1 => Some(Target::Obj(state.ctx.caster.clone())),
        2 => Some(state.ctx.target.clone()),
        3 => ti.source.clone(),
        4 => ti.target.clone(),
        _ => None,
    }
}

fn plot_target(
    id: i32,
    state: &PlotState,
    ti: &PlotTargetInfo,
    new_target: &Target,
) -> Option<Target> {
    match id {
        1 => Some(Target::Obj(state.ctx.caster.clone())),
        2 => Some(state.ctx.target.clone()),
        3 => ti.source.clone(),
        4 => Some(new_target.clone()),
        5 => ti.target.clone(),
        _ => None,
    }
}

/// `PlotEventCondition.CheckCondition`.
fn event_condition(
    server: &GameServer,
    c: &super::data::plots::PlotEventCondition,
    state: &PlotState,
    ti: &PlotTargetInfo,
) -> bool {
    let Some(source) = plot_source(c.source_id, state, ti) else {
        tracing::error!("PlotEventCondition: invalid source {}", c.source_id);
        return false;
    };
    if !source.is_unit() {
        return false;
    }
    // A step with no affected unit (aimed at its own caster and filtered out by the skill's target relation) is still
    // checked once, against its target. Looping over the empty list passed every condition, so both branches of a weapon
    // split went out (Sunder Earth 5310 one-hand and 5313 two-hand) and the 1.2 client, which does not check conditions
    // itself, played both.
    if ti.effected.is_empty() {
        let Some(t) = ti.target.as_ref() else {
            return false;
        };
        let Some(target) = plot_target(c.target_id, state, ti, t) else {
            tracing::error!("PlotEventCondition: invalid target {}", c.target_id);
            return false;
        };
        return condition_check(server, &c.condition, &source, &target, state);
    }
    for t in &ti.effected {
        let Some(target) = plot_target(c.target_id, state, ti, t) else {
            tracing::error!("PlotEventCondition: invalid target {}", c.target_id);
            return false;
        };
        if !condition_check(server, &c.condition, &source, &target, state) {
            return false;
        }
    }
    true
}

fn compare_with_operator(value: i32, op: i32, compare: i32) -> bool {
    match op {
        1 => value == compare,
        2 => value > compare,
        3 => value >= compare,
        4 => value < compare,
        5 => value <= compare,
        _ => {
            tracing::error!("CompareWithOperator: Unknown Comparison Operation {op}");
            false
        }
    }
}

/// `PlotCondition.Check`.
pub fn condition_check(
    server: &GameServer,
    cond: &super::data::plots::PlotCondition,
    caster: &Target,
    target: &Target,
    state: &PlotState,
) -> bool {
    let (p1, p2, p3) = (cond.param1, cond.param2, cond.param3);
    let caster_unit = caster.as_obj().filter(|o| o.is_unit());
    let res = match cond.kind {
        1 => match caster_unit {
            Some(u) => {
                let l = i32::from(u.with_unit(|x| x.unit().level).unwrap_or(0));
                l >= p1 && l <= p2
            }
            None => {
                tracing::warn!("PlotCondition Level check without caster being a Unit");
                false
            }
        },
        2 => match p1 {
            1 => relation_to(server, caster, target) == RelationState::Friendly,
            4 => relation_to(server, caster, target) == RelationState::Hostile,
            _ => true,
        },
        3 => super::geometry::is_front(&world_pos(server, caster), &world_pos(server, target)),
        5 => target
            .as_obj()
            .is_some_and(|t| super::buffs::check_buffs_by_tag(server, t, p1 as u32)),
        6 => caster
            .as_obj()
            .and_then(|c| c.as_player())
            .is_some_and(|_| weapon_wield_kind(server, caster.as_obj().expect("player")) == p1),
        7 => match caster_unit {
            Some(u) => {
                let ok = super::effects::chance_succeeds(p1);
                u.with_unit(|x| x.unit_mut().skill_state.condition_chance = ok);
                ok
            }
            None => {
                tracing::warn!("PlotCondition Chance check without caster being a Unit");
                false
            }
        },
        8 => target
            .as_obj()
            .and_then(|t| t.with_unit(|u| u.unit().hp == 0))
            .unwrap_or(false),
        9 => match (caster.as_obj(), target.as_obj().filter(|t| t.is_unit())) {
            (Some(c), Some(t)) => {
                let hit = super::skill::roll_combat_dice(server, &state.skill, c, t);
                state.skill.state().hit_types.insert(t.obj_id(), hit);
                hit.is_miss()
            }
            _ => true,
        },
        10 => {
            // InstrumentType: the musical slot weapon's holdable slot type
            caster
                .as_obj()
                .and_then(|c| c.as_player())
                .is_some_and(|_| {
                    server
                        .systems
                        .skills
                        .ext
                        .items()
                        .weapon_holdable(
                            server,
                            caster.as_obj().expect("player"),
                            super::stats::equip_slot::MUSICAL,
                        )
                        .is_some_and(|h| h.slot_type_id as i32 == p1)
                })
        }
        11 => {
            let range = super::geometry::distance_to(server, caster, target, false);
            range >= p1 as f32 && range <= p2 as f32
        }
        12 => match caster_unit {
            Some(u) => {
                let plot = u
                    .with_unit(|x| x.unit().skill_state.active_plot.clone())
                    .flatten();
                let value = plot
                    .map(|p| p.0.inner().variables.get(p1 as usize).copied().unwrap_or(0))
                    .unwrap_or(0);
                compare_with_operator(value, p2, p3)
            }
            None => {
                tracing::warn!("PlotCondition Variable check without caster being a Unit");
                false
            }
        },
        13 => match caster_unit {
            Some(u) => {
                let value = crate::models::unit::UnitAttribute::from_u8(p1 as u8)
                    .and_then(StatKind::from_unit_attribute)
                    .map_or(0, |k| stat(server, u, k) as i32);
                compare_with_operator(value, p2, p3)
            }
            None => false,
        },
        14 => caster
            .as_obj()
            .and_then(|c| c.as_player())
            .is_some_and(|p| {
                let points = p
                    .data()
                    .actability
                    .actabilities
                    .iter()
                    .find(|a| a.id == p1 as u32)
                    .map_or(0, |a| a.point);
                compare_with_operator(points, p2, p3)
            }),
        15 => target
            .as_obj()
            .is_some_and(|t| super::buffs::has_stealth(server, t)),
        16 => target
            .as_obj()
            .is_some_and(|t| !super::buffs::has_stealth(server, t) && t.is_visible()),
        17 => caster
            .as_obj()
            .and_then(|c| c.as_player())
            .is_some_and(|p| {
                let c = p.data();
                let l = crate::db_character::ab_level(server, &c, p1 as u8);
                l >= p2 && l <= p3
            }),
        18 => state
            .inner()
            .casting_use_percent
            .is_some_and(|progress| progress >= p1 && progress <= p2),
        19 => caster_unit.is_some_and(|u| {
            let resource = u.with_unit(|x| x.unit().high_ability_rsc).unwrap_or(0);
            super::ability_resource::in_range(resource, p1, p2)
        }),
        20 => match caster.as_obj().filter(|o| o.is_unit()) {
            None => false,
            Some(owner) => {
                let reqs: Vec<&super::data::misc::UnitReq> = server
                    .game_data
                    .systems
                    .skills
                    .unit_reqs
                    .get("PlotCondition")
                    .map(|rows| rows.iter().filter(|r| r.owner_id == cond.id).collect())
                    .unwrap_or_default();
                if reqs.is_empty() {
                    true
                } else {
                    let target_obj = target.as_obj().filter(|o| o.is_unit());
                    if cond.or_unit_reqs {
                        reqs.iter().any(|r| {
                            super::unit_reqs::validate(server, r, owner, target_obj).is_ok()
                        })
                    } else {
                        reqs.iter().all(|r| {
                            super::unit_reqs::validate(server, r, owner, target_obj).is_ok()
                        })
                    }
                }
            }
        },
        _ => true,
    };
    if cond.not_condition {
        !res
    } else {
        res
    }
}

/// `Unit.GetWeaponWieldKind()` (`WeaponWieldKind`: 0 None, 1 OneHanded, 2 TwoHanded, 3 Duel).
pub fn weapon_wield_kind(server: &GameServer, unit: &WorldObject) -> i32 {
    use super::stats::{equip_slot, slot_type};
    let items = server.systems.skills.ext.items();
    match items.weapon_holdable(server, unit, equip_slot::MAINHAND) {
        Some(h) if h.slot_type_id == slot_type::TWO_HANDED => 2,
        Some(h)
            if h.slot_type_id == slot_type::ONE_HANDED || h.slot_type_id == slot_type::MAINHAND =>
        {
            match items.weapon_holdable(server, unit, equip_slot::OFFHAND) {
                Some(o)
                    if o.slot_type_id == slot_type::ONE_HANDED
                        || o.slot_type_id == slot_type::OFFHAND =>
                {
                    3
                }
                _ => 1,
            }
        }
        _ => 0,
    }
}

/// `PlotTargetInfo.UpdateTargetInfo` (source then targets).
fn update_target_info(
    server: &GameServer,
    ti: &mut PlotTargetInfo,
    event: &PlotEventTemplate,
    state: &PlotState,
) {
    match event.source_update_method_id {
        1 => ti.source = Some(Target::Obj(state.ctx.caster.clone())),
        2 => ti.source = Some(state.ctx.target.clone()),
        3 => ti.source = ti.previous_source.clone(),
        4 => ti.source = ti.previous_target.clone(),
        _ => {}
    }
    let template_relation =
        SkillTargetRelation::from_raw(i64::from(state.skill.template.target_relation))
            .unwrap_or(SkillTargetRelation::Any);
    let caster_t = Target::Obj(state.ctx.caster.clone());
    if encounters::plot_targets_caster(state.skill.template.id, event.id) {
        // Tushan's reward is tied to his death. Require neither another unit within
        // the 2 m plot shape nor a height lookup that can place it beneath the floor.
        ti.target = Some(caster_t.clone());
        ti.effected.push(caster_t);
        return;
    }
    let add_if_allowed = |ti: &mut PlotTargetInfo, t: Option<Target>| {
        if let Some(t) = t {
            if is_relation_valid(server, template_relation, &caster_t, &t) {
                ti.effected.push(t);
            }
        }
    };
    let p = &event.target_update_method_params;
    match event.target_update_method_id {
        1 => {
            ti.target = Some(caster_t.clone());
            ti.effected.push(caster_t.clone());
        }
        2 => {
            ti.target = Some(state.ctx.target.clone());
            add_if_allowed(ti, ti.target.clone());
        }
        3 => {
            ti.target = ti.previous_source.clone();
            if let Some(t) = ti.target.clone() {
                ti.effected.push(t);
            }
        }
        4 => {
            ti.target = ti.previous_target.clone();
            add_if_allowed(ti, ti.target.clone());
        }
        5 => {
            let args = AreaArgs {
                shape: p[0] as u32,
                max_targets: p[1],
                distance: p[2],
                angle: p[3],
                height_offset: p[4],
                hit_once: p[6] == 1,
                relation: p[7],
                type_flag: p[8] as u8,
            };
            ti.target = update_area_target(server, ti, state, event, &args, false);
        }
        6 => {
            let args = AreaArgs {
                shape: p[0] as u32,
                max_targets: 0,
                distance: 0,
                angle: 0,
                height_offset: 0,
                hit_once: p[1] == 1,
                relation: p[2],
                type_flag: p[3] as u8,
            };
            ti.target = update_random_unit_target(server, ti, state, event, &args);
        }
        7 => {
            let args = AreaArgs {
                shape: p[0] as u32,
                max_targets: p[1],
                distance: p[2],
                angle: 0,
                height_offset: p[3],
                hit_once: p[5] == 1,
                relation: p[6],
                type_flag: p[7] as u8,
            };
            ti.target = update_area_target(server, ti, state, event, &args, true);
        }
        _ => {}
    }
}

/// `PlotTargetAreaParams` / `PlotTargetRandomAreaParams` / `PlotTargetRandomUnitParams`.
struct AreaArgs {
    shape: u32,
    max_targets: i32,
    distance: i32,
    angle: i32,
    height_offset: i32,
    hit_once: bool,
    relation: i32,
    type_flag: u8,
}

/// `PlotTargetInfo.FilterTargets`.
/// 3.5 `PlotTargetInfo.IsOwnedByCaster` + `ResolveOwnerCharacter`: resolves ownership across
/// `Mate` / `Slave` `OwnerObjId` and `SummonerObjId` chains with a depth guard.
fn is_owned_by_caster(
    server: &GameServer,
    target: &WorldObject,
    caster: &WorldObject,
    depth: u32,
) -> bool {
    if target.obj_id() == caster.obj_id() || depth > 4 {
        return false;
    }
    let mate_owner = target.as_mate().map(|m| m.data().owner_obj_id);
    let slave_owner = target.as_slave().map(|s| {
        let d = s.data();
        (d.summoner_obj_id, d.owner_obj_id)
    });
    let caster_id = caster.obj_id();
    match (mate_owner, slave_owner) {
        (Some(o), _) if o != 0 && o == caster_id => return true,
        (_, Some((summoner, o))) if summoner == caster_id || (o != 0 && o == caster_id) => {
            return true;
        }
        (None, None) => return false,
        _ => {}
    }
    let Some(caster_owner) = resolve_owner_character(server, caster, 0) else {
        return false;
    };
    let owner_id = caster_owner.obj_id();
    match (mate_owner, slave_owner) {
        (_, Some((summoner, o))) if summoner == owner_id || (owner_id != 0 && o == owner_id) => {
            return true;
        }
        (Some(o), _) if owner_id != 0 && o == owner_id => return true,
        _ => {}
    }
    resolve_owner_character(server, target, 0).is_some_and(|o| o.obj_id() == owner_id)
}

fn resolve_owner_character(
    server: &GameServer,
    unit: &WorldObject,
    depth: u32,
) -> Option<WorldObject> {
    if depth > 4 {
        return None;
    }
    if unit.as_player().is_some() {
        return Some(unit.clone());
    }
    let next_id = if let Some(s) = unit.as_slave() {
        let d = s.data();
        if d.summoner_obj_id != 0 {
            d.summoner_obj_id
        } else {
            d.owner_obj_id
        }
    } else {
        unit.as_mate().map(|m| m.data().owner_obj_id).unwrap_or(0)
    };
    if next_id == 0 {
        return None;
    }
    let next = server.world.object(next_id)?;
    if next.as_player().is_some() {
        Some(next)
    } else {
        resolve_owner_character(server, &next, depth + 1)
    }
}

fn filter_targets(
    server: &GameServer,
    units: Vec<WorldObject>,
    state: &PlotState,
    args: &AreaArgs,
    event_id: u32,
) -> Vec<WorldObject> {
    let t = &state.skill.template;
    let hit = state
        .inner()
        .hit_objects
        .get(&event_id)
        .cloned()
        .unwrap_or_default();
    let caster_t = Target::Obj(state.ctx.caster.clone());
    let caster_obj = caster_t.as_obj().cloned();
    let ev = server
        .game_data
        .systems
        .skills
        .plots
        .events
        .get(&event_id)
        .cloned();
    let only_my_pet = ev.as_ref().is_some_and(|e| e.only_my_pet);
    let only_my_slave = ev.as_ref().is_some_and(|e| e.only_my_slave);
    let filtered: Vec<WorldObject> = units
        .into_iter()
        .filter(|o| o.is_unit())
        .filter(|o| {
            let hp = o.with_unit(|u| u.unit().hp).unwrap_or(0);
            super::geometry::alive_dead_allows(t.target_alive, t.target_dead, hp)
        })
        .filter(|o| !args.hit_once || !hit.contains(&o.obj_id()))
        // 3.5 `PlotTargetInfo.FilterTargets`: OnlyMyPet / OnlyMySlave ownership gates.
        .filter(|o| {
            if !only_my_pet && !only_my_slave {
                return true;
            }
            let Some(caster) = caster_obj.as_ref() else {
                return false;
            };
            let mut ok = true;
            if only_my_pet {
                ok &= o.as_mate().is_some() && is_owned_by_caster(server, o, caster, 0);
            }
            if only_my_slave {
                ok &= o.as_slave().is_some() && is_owned_by_caster(server, o, caster, 0);
            }
            ok
        })
        .filter(|o| {
            relation_to(server, &caster_t, &Target::Obj(o.clone())) != RelationState::Neutral
        })
        .collect();
    let rel = SkillTargetRelation::from_raw(i64::from(t.target_relation))
        .unwrap_or(SkillTargetRelation::Any);
    let filtered = filter_with_relation(server, rel, &caster_t, filtered);
    let rel2 =
        SkillTargetRelation::from_raw(i64::from(args.relation)).unwrap_or(SkillTargetRelation::Any);
    let filtered = filter_with_relation(server, rel2, &caster_t, filtered);
    filtered
        .into_iter()
        .filter(|o| {
            o.with_unit(|u| u.type_flag() as u8 & args.type_flag != 0)
                .unwrap_or(false)
        })
        .collect()
}

fn missile_rain_impact(
    mut center: PosUnit,
    selected_radius: f32,
    configured_distance: f32,
    angle: f32,
    sample: f32,
) -> PosUnit {
    let spread = configured_distance
        .max(0.0)
        .min((selected_radius - MISSILE_RAIN_IMPACT_RADIUS).max(0.0));
    center.pos.rot_z = angle;
    center.add_distance_to_front(spread * sample.clamp(0.0, 1.0));
    center
}

/// Winters' meteor plots are self-targeted in the data; their `RandomArea` impacts belong to
/// the boss's current combat target, not to the caster itself.
fn meteor_random_area_center(server: &GameServer, state: &PlotState) -> Option<Target> {
    if !matches!(state.skill.template.plot_id, Some(162 | 1533 | 1868)) {
        return None;
    }
    let caster = &state.ctx.caster;
    let npc = caster.as_npc()?;
    let target_id = npc.data().unit.current_target;
    if target_id == 0 || target_id == caster.obj_id() {
        return None;
    }
    let world = server.world.world_of(caster)?;
    let target = world.unit(target_id)?;
    let hp = target.with_unit(|u| u.unit().hp).unwrap_or(0);
    (hp > 0).then_some(Target::Obj(target))
}

fn update_area_target(
    server: &GameServer,
    ti: &mut PlotTargetInfo,
    state: &PlotState,
    event: &PlotEventTemplate,
    args: &AreaArgs,
    random: bool,
) -> Option<Target> {
    let previous = ti.previous_target.clone()?;
    let prev = if random {
        meteor_random_area_center(server, state).unwrap_or(previous)
    } else {
        previous
    };
    let missile_rain = state.skill.id == MISSILE_RAIN;
    let missile_radius = state.skill.template.target_area_radius.max(0) as f32;
    let encounter_ground = encounters::plot_ground(state.skill.template.id, event.id, || {
        state.ctx.caster.transform().zone_id
    });
    let colossus = matches!(encounter_ground, Some(PlotGround::ColossusFist { .. }));
    let meteor_impact = encounter_ground == Some(PlotGround::MeteorImpact);
    let prev_z = world_pos(server, &prev).z;
    let pos: PosUnit = if missile_rain && random {
        let mut rng = rand::thread_rng();
        let angle = (rng.gen_range(-180..180) as f32).to_radians();
        missile_rain_impact(
            pos_unit_from(server, &state.ctx.target),
            missile_radius,
            args.distance as f32 / 1000.0,
            angle,
            rng.gen::<f32>(),
        )
    } else {
        let mut pos: PosUnit = pos_unit_from(server, &prev);
        // The near hand-smash circle covers the fist in front of the body. The
        // second circle and outer impact remain distinct parts of the wind-up.
        let distance = if encounter_ground == Some(PlotGround::ColossusFist { near: true }) {
            3500
        } else {
            args.distance
        };
        if random {
            let mut rng = rand::thread_rng();
            let deg: i32 = rng.gen_range(-180..180);
            pos.pos.rot_z = (deg as f32).to_radians();
            // Sample uniformly across the disk (0..=distance) instead of placing every point on the
            // outer perimeter (e.g. Musperosa's Petrifying Orbs have a 2 m clout radius on a 4–8 m
            // RandomArea, so perimeter-only placement missed standing players).
            let radius = args.distance as f32 / 1000.0;
            pos.add_distance_to_front(rng.gen::<f32>().sqrt() * radius);
        } else {
            pos.rotate_z(-(args.angle as f32).to_radians());
            if distance != 0 {
                pos.add_distance_to_front(distance as f32 / 1000.0 - 0.01);
            }
        }
        if encounter_ground == Some(PlotGround::MeteorLaunch) {
            use crate::systems::ai::collision;
            let arena_z = world_pos(server, &Target::Obj(state.ctx.caster.clone())).z;
            let [x, y] = [pos.pos.x, pos.pos.y];
            let floor =
                collision::ground_height_probe(server, pos.instance_id, x, y, arena_z, 1.0, 4.0)
                    .flatten()
                    .unwrap_or(arena_z);
            pos.pos.z = floor;
            let mut launch = pos;
            let launch_z = floor + args.height_offset as f32 / 1000.0;
            // The fire circle and damage share the ground target. The projectile
            // inherits a separate launch point below the room's solid ceiling.
            launch.pos.z = collision::raycast(
                server,
                pos.instance_id,
                [x, y, floor + 0.5],
                [x, y, launch_z],
                collision::query::mask::STATIC_TERRAIN,
                collision::query::ray_flags::WITH_BACK_FACES,
            )
            .flatten()
            .map_or(launch_z, |hit| (hit.pos.z - 0.5).max(floor));
            ti.source = Some(Target::Pos(launch));
        } else if encounter_ground == Some(PlotGround::CalleilFireball) {
            // Calleil's projectile effects use the raised location for the falling
            // fireball. The damage cue that follows needs the floor under that marker.
            let ground = crate::systems::ai::collision::ground_height_probe(
                server,
                pos.instance_id,
                pos.pos.x,
                pos.pos.y,
                prev_z,
                1.0,
                3.0,
            )
            .flatten()
            .unwrap_or(prev_z);
            pos.pos.z = ground;
            let mut launch = pos;
            launch.pos.z += args.height_offset as f32 / 1000.0;
            ti.source = Some(Target::Pos(launch));
        } else if colossus {
            pos.pos.z = crate::systems::ai::collision::ground_height_probe(
                server,
                pos.instance_id,
                pos.pos.x,
                pos.pos.y,
                prev_z,
                1.0,
                1.5,
            )
            .flatten()
            .unwrap_or(prev_z)
                + args.height_offset as f32 / 1000.0;
        } else if !meteor_impact && encounter_ground != Some(PlotGround::CalleilImpact) {
            // Retail rift skyfall plots use `height_offset == 500_000` (500 m) on the downward
            // projectile impact node and 0 on the aerial launch node (`#93`/`#125`). Ground the
            // impact directly to terrain/collision without flattening normal launch nodes.
            if args.height_offset == 500_000 {
                let ground = crate::systems::ai::collision::ground_height_probe(
                    server,
                    pos.instance_id,
                    pos.pos.x,
                    pos.pos.y,
                    prev_z,
                    500.0,
                    500.0,
                )
                .flatten()
                .or_else(|| {
                    let h = crate::systems::npcs::heightmap::get_height(
                        server,
                        pos.zone_id,
                        pos.pos.x,
                        pos.pos.y,
                        prev_z,
                    );
                    (h.is_finite() && h != 0.0).then_some(h)
                });
                let Some(ground) = ground.filter(|g| g.is_finite()) else {
                    tracing::warn!(
                        event_id = event.id,
                        x = pos.pos.x,
                        y = pos.pos.y,
                        "Cannot resolve terrain for rift plot impact (height_offset=500000); refusing airborne summon"
                    );
                    return None;
                };
                pos.pos.z = ground;
            } else {
                // Max(previous Z + offset, WorldManager.GetHeight(posUnit.Transform)).
                // Prefer collision geometry and fall back to the authored heightmap.
                let ground = crate::systems::ai::collision::ground_height_or(
                    server,
                    pos.instance_id,
                    pos.pos.x,
                    pos.pos.y,
                    pos.pos.z,
                    || {
                        crate::systems::npcs::heightmap::get_height(
                            server,
                            pos.zone_id,
                            pos.pos.x,
                            pos.pos.y,
                            pos.pos.z,
                        )
                    },
                );
                pos.pos.z = (prev_z + args.height_offset as f32 / 1000.0).max(ground);
            }
        }
        pos
    };
    let pos_t = Target::Pos(pos);
    if args.max_targets == 0 {
        ti.effected.push(pos_t.clone());
        return Some(pos_t);
    }
    let shape = server
        .game_data
        .systems
        .skills
        .area_shapes
        .get(&args.shape)
        .copied();
    let Some(shape) = shape else {
        tracing::error!(
            "Plot event {}: unknown area shape {} (NullReferenceException)",
            event.id,
            args.shape
        );
        return Some(pos_t);
    };
    let around = around_shape(server, &pos_t, &shape).unwrap_or_default();
    let missile_center = (missile_rain && !random).then(|| world_pos(server, &state.ctx.target));
    let units: Vec<WorldObject> = filter_targets(server, around, state, args, event.id)
        .into_iter()
        .filter(|unit| {
            let pos = world_pos(server, &Target::Obj(unit.clone()));
            let in_missile_circle = missile_center.is_none_or(|center| {
                let dx = pos.x - center.x;
                let dy = pos.y - center.y;
                dx * dx + dy * dy <= missile_radius * missile_radius
            });
            in_missile_circle
                && (!meteor_impact || (pos.z - prev_z).abs() <= shape.value1)
                && (!colossus || (pos.z - prev_z).abs() <= 3.0)
        })
        .take(args.max_targets.max(0) as usize)
        .collect();
    state
        .inner()
        .hit_objects
        .entry(event.id)
        .or_default()
        .extend(units.iter().map(WorldObject::obj_id));
    ti.effected.extend(units.into_iter().map(Target::Obj));
    Some(pos_t)
}

fn update_random_unit_target(
    server: &GameServer,
    ti: &mut PlotTargetInfo,
    state: &PlotState,
    event: &PlotEventTemplate,
    args: &AreaArgs,
) -> Option<Target> {
    let source = ti.source.clone()?;
    let shape = server
        .game_data
        .systems
        .skills
        .area_shapes
        .get(&args.shape)
        .copied();
    let Some(shape) = shape else {
        tracing::error!(
            "Plot event {}: unknown area shape {} (NullReferenceException)",
            event.id,
            args.shape
        );
        return None;
    };
    let around = around_shape(server, &source, &shape).unwrap_or_default();
    let mut filtered = filter_targets(server, around, state, args, event.id);
    // Hell Lightning's initial target has only aimed the spell. Its placement step can
    // pick that player, then the event's hit history excludes them on later ticks.
    if args.hit_once && !encounters::keeps_first_random_target(event.id) {
        let prev = ti.previous_target.as_ref().map_or(0, Target::obj_id);
        filtered.retain(|o| o.obj_id() != prev);
    }
    if filtered.is_empty() {
        return None;
    }
    let idx = rand::thread_rng().gen_range(0..filtered.len());
    let pick = filtered.swap_remove(idx);
    ti.effected.push(Target::Obj(pick.clone()));
    state
        .inner()
        .hit_objects
        .entry(event.id)
        .or_default()
        .push(pick.obj_id());
    Some(Target::Obj(pick))
}

/// `PlotObject` for a source / target.
fn plot_object(server: &GameServer, t: &Target) -> PlotObject {
    match t {
        Target::Obj(o) => PlotObject::Unit(o.obj_id()),
        Target::Pos(_) => {
            let p = world_pos(server, t);
            let (roll, pitch, yaw) = p.roll_pitch_yaw_sbytes();
            PlotObject::Position {
                x: p.x,
                y: p.y,
                z: p.z,
                roll,
                pitch,
                yaw,
                x2: p.x,
                y2: p.y,
                z2: p.z,
                roll2: roll,
                pitch2: pitch,
                yaw2: yaw,
            }
        }
    }
}

/// `PlotNode.Execute(state, targetInfo, packets)` (the effects run immediately; the
/// `SCPlotEventPacket` is returned for the caller to batch).
fn node_execute_packet(
    server: &GameServer,
    tree: &PlotTree,
    node: usize,
    state: &Arc<PlotState>,
    ti: &PlotTargetInfo,
) -> Option<SCPlotEventPacket> {
    let data = &server.game_data.systems.skills;
    let event = data.plots.event(tree.nodes[node].event_id)?;
    let channel_start = tree.nodes[node].children.iter().any(|&c| {
        data.plots
            .parent_next_event(tree, c)
            .is_some_and(|n| n.channeling)
    });
    let mut flag = 2u8;
    for eff in &event.effects {
        apply_plot_effect(server, eff, state, ti, event, &mut flag, channel_start);
    }
    let cast_time = event
        .next_events
        .iter()
        .filter(|n| n.casting || n.channeling)
        .map(|n| n.delay / 10)
        .max()
        .unwrap_or(0);
    let caster = state.caster();
    let cast_mul = stat(server, caster, StatKind::CastTimeMul);
    let cast_time = (apply_skill_modifiers(
        server,
        &state.skill,
        caster,
        SkillAttribute::CastTime,
        f64::from(cast_time),
    ) * cast_mul)
        .max(0.0);
    let parent_next = data.plots.parent_next_event(tree, node);
    {
        let mut inner = state.inner();
        if cast_time > 0.0 {
            inner.is_casting = true;
        }
        if parent_next.is_some_and(|n| n.casting) {
            inner.is_casting = false;
        }
        inner.is_channeling = if parent_next.is_some_and(|n| n.channeling) {
            false
        } else {
            event.next_events.iter().any(|n| n.channeling)
        };
    }
    let has_special = event.effects.iter().any(|e| {
        matches!(
            data.effect_by_name(e.actual_id, &e.actual_type),
            Some(EffectTemplate::Special(_) | EffectTemplate::SkillController(_))
        )
    });
    if has_special || cast_time > 0.0 || !event.conditions.is_empty() {
        let unk_id = if parent_next.is_some_and(|n| n.casting || n.channeling) {
            caster.obj_id()
        } else {
            0
        };
        let source = ti
            .source
            .as_ref()
            .map_or(PlotObject::Unit(caster.obj_id()), |source| {
                plot_object(server, source)
            });
        let target = ti.target.as_ref().unwrap_or(&state.ctx.target);
        return Some(SCPlotEventPacket {
            tl: state.skill.tl_id(),
            event_id: event.id,
            skill_id: state.skill.template.id,
            caster: source,
            target: plot_object(server, target),
            obj_id: unk_id,
            casting_time: cast_time as u16,
            flag,
            item_id: 0,
            target_unit_count: ti.effected.len() as u8,
        });
    }
    None
}

/// `PlotNode.Execute` without a packet builder (broadcasts the plot event itself).
fn execute_node(
    server: &GameServer,
    tree: &PlotTree,
    node: usize,
    state: &Arc<PlotState>,
    ti: &PlotTargetInfo,
) {
    if let Some(p) = node_execute_packet(server, tree, node, state, ti) {
        broadcast(server, state.caster(), &p, true);
    }
}

/// `PlotEventEffect.ApplyEffect`.
fn apply_plot_effect(
    server: &GameServer,
    eff: &super::data::plots::PlotEventEffect,
    state: &Arc<PlotState>,
    ti: &PlotTargetInfo,
    event: &PlotEventTemplate,
    flag: &mut u8,
    channeled: bool,
) {
    // `#125`: cancelled plots and despawned/cancelled Tower Defense controllers must not
    // execute deferred plot effects (prevents late rift wave summons leaking after cleanup).
    if state.cancellation_requested()
        || state
            .ctx
            .caster
            .as_npc()
            .is_some_and(crate::systems::instances::tower_def::is_npc_cancelled)
    {
        return;
    }
    let data = &server.game_data.systems.skills;
    let kind = EffectKind::from_name(&eff.actual_type);
    let template = kind.and_then(|k| data.effect(k, eff.actual_id));
    let buff_effect_id = match template {
        Some(EffectTemplate::Buff(b)) => {
            *flag = 2;
            b.buff_id
        }
        _ => None,
    };
    // Effect source 4 is the unit affected by this iteration of the plot area.
    let shared_source = match eff.source_id {
        4 => None,
        id => {
            let Some(source) = plot_source(id, state, ti) else {
                tracing::error!("PlotEventEffect: invalid source {id}");
                return;
            };
            Some(source)
        }
    };
    let place_at_event_target = eff.target_id == 5
        && matches!(
            template,
            Some(
                EffectTemplate::Spawn(_)
                    | EffectTemplate::Interaction {
                        world_interaction: 31,
                        ..
                    }
            )
        );
    // Meteor tracks place one hazard or summon at the chosen impact point. Victims in
    // the damage radius neither gate the placement nor multiply it.
    let targets = if place_at_event_target {
        ti.target.as_slice()
    } else {
        &ti.effected
    };
    for new_target in targets {
        let Some(target) = plot_target(eff.target_id, state, ti, new_target) else {
            tracing::error!("PlotEventEffect: invalid target {}", eff.target_id);
            return;
        };
        if channeled {
            if let (Some(id), Some(o)) = (buff_effect_id, target.as_obj()) {
                state.inner().channeled_buffs.push((o.clone(), id));
            }
        }
        let (Some(kind), Some(template)) = (kind, template) else {
            return;
        };
        if !matches!(
            template,
            EffectTemplate::Special(_)
                | EffectTemplate::SkillController(_)
                | EffectTemplate::Buff(_)
        ) {
            state.inner().effect_landed = true;
        }
        let args = EffectArgs {
            caster: shared_source
                .as_ref()
                .unwrap_or(new_target)
                .as_obj()
                .cloned(),
            caster_caster: state.ctx.caster_caster,
            target: target.clone(),
            target_caster: state.ctx.target_caster,
            cast: CastAction::Plot {
                plot_id: event.plot_id,
                tl_id: state.skill.tl_id(),
                event_id: event.id,
                skill_id: state.skill.template.id,
            },
            source: EffectSource::from_skill(state.skill.clone()),
            skill_object: &state.ctx.skill_object,
        };
        effects::apply_plot(server, kind, template, &args, state, event.aoe_diminishing);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::GameData;
    use crate::systems::skills::cast_validation_tests::fixture;
    use crate::systems::skills::state::SkillRun;
    use crate::systems::skills::types::{SkillCastTarget, SkillCaster, SkillObject};

    fn plot_state(
        server: &GameServer,
        caster: &WorldObject,
        target: &WorldObject,
    ) -> (Arc<PlotState>, SkillRef) {
        let skill = SkillRun::new(Arc::new(super::super::tests::skill_template(1)), 1);
        skill.state().tl_id = server
            .systems
            .skills
            .tl_ids
            .next_id(caster.obj_id(), skill.template.id);
        let ctx = CastCtx {
            caster: caster.clone(),
            caster_caster: SkillCaster::Unit(caster.obj_id()),
            target: Target::Obj(target.clone()),
            target_caster: SkillCastTarget::Unit(target.obj_id()),
            skill_object: SkillObject::None,
        };
        let plot = PlotState::new(skill.clone(), ctx);
        skill.state().active_plot = Some(plot.clone());
        (plot, skill)
    }

    /// A step whose affected list is empty still checks its conditions (once, against its target): an NPC caster
    /// wields no two-handed weapon, so the two-hand branch fails and its negation passes.
    #[tokio::test]
    async fn conditions_of_a_step_without_affected_units_are_checked() {
        let (server, _client, player, npc) = fixture(GameData::empty());
        let (caster, target) = (WorldObject::from(&npc), WorldObject::from(&player));
        let (state, _skill) = plot_state(&server, &caster, &target);
        let ti = PlotTargetInfo::new(
            Some(Target::Obj(caster.clone())),
            Some(Target::Obj(caster.clone())),
        );
        assert!(ti.effected.is_empty());
        let two_handed = |not_condition| super::super::data::plots::PlotEventCondition {
            condition: super::super::data::plots::PlotCondition {
                id: 723,
                not_condition,
                or_unit_reqs: false,
                kind: 6,
                param1: 2,
                param2: 0,
                param3: 0,
            },
            position: 1,
            source_id: 1,
            target_id: 4,
        };
        assert!(!event_condition(&server, &two_handed(false), &state, &ti));
        assert!(event_condition(&server, &two_handed(true), &state, &ti));
    }

    /// Wild Lightning's direct cast ends before its final sequence of strikes.
    #[tokio::test]
    async fn cast_end_preserves_the_timeline_until_the_plot_ends() {
        let (server, _client, player, npc) = fixture(GameData::empty());
        let (caster, target) = (WorldObject::from(&npc), WorldObject::from(&player));
        let (state, skill) = plot_state(&server, &caster, &target);
        let tl = skill.tl_id();
        assert!(server.systems.skills.tl_ids.is_assigned(tl));
        super::super::skill::end_skill(&server, &skill, &caster);
        assert_eq!(skill.tl_id(), tl);
        assert!(server.systems.skills.tl_ids.is_assigned(tl));
        do_plot_end(&server, &state);
        assert_eq!(skill.tl_id(), 0);
        assert!(!server.systems.skills.tl_ids.is_assigned(tl));
        assert_eq!(server.systems.skills.tl_ids.unused_releases(), 0);
    }

    /// An early plot end leaves the timeline to the direct cast.
    #[tokio::test]
    async fn plot_end_preserves_the_timeline_until_the_cast_ends() {
        let (server, _client, player, npc) = fixture(GameData::empty());
        let (caster, target) = (WorldObject::from(&npc), WorldObject::from(&player));
        let (state, skill) = plot_state(&server, &caster, &target);
        let tl = skill.tl_id();
        do_plot_end(&server, &state);
        assert_eq!(skill.tl_id(), tl);
        assert!(server.systems.skills.tl_ids.is_assigned(tl));
        super::super::skill::end_skill(&server, &skill, &caster);
        assert_eq!(skill.tl_id(), 0);
        assert!(!server.systems.skills.tl_ids.is_assigned(tl));
        assert_eq!(server.systems.skills.tl_ids.unused_releases(), 0);
    }

    /// `stop_skill` takes the id too: a later plot end or skill end releases nothing.
    #[tokio::test]
    async fn stop_skill_takes_the_id_once() {
        let (server, _client, player, npc) = fixture(GameData::empty());
        let (caster, target) = (WorldObject::from(&npc), WorldObject::from(&player));
        let (state, skill) = plot_state(&server, &caster, &target);
        super::super::skill::stop_skill(&server, &skill, &caster);
        assert_eq!(skill.tl_id(), 0);
        do_plot_end(&server, &state);
        super::super::skill::end_skill(&server, &skill, &caster);
        assert_eq!(server.systems.skills.tl_ids.unused_releases(), 0);
    }

    /// Plot end and skill end racing on one skill (an interrupt against a plot that finishes)
    /// release its id exactly once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn racing_plot_end_and_end_skill_release_once() {
        let (server, _client, player, npc) = fixture(GameData::empty());
        let (caster, target) = (WorldObject::from(&npc), WorldObject::from(&player));
        for _ in 0..300 {
            let (state, skill) = plot_state(&server, &caster, &target);
            let barrier = std::sync::Barrier::new(2);
            std::thread::scope(|s| {
                s.spawn(|| {
                    barrier.wait();
                    do_plot_end(&server, &state);
                });
                s.spawn(|| {
                    barrier.wait();
                    super::super::skill::end_skill(&server, &skill, &caster);
                });
            });
            assert_eq!(skill.tl_id(), 0);
        }
        assert_eq!(server.systems.skills.tl_ids.unused_releases(), 0);
    }

    /// `PlotNode.Execute`: `IsChanneling` must only turn on when the node's own next events
    /// include a channeling transition, not for every ordinary node. A node entered through a
    /// channeling edge always clears it.
    #[tokio::test]
    async fn is_channeling_requires_a_channeling_next_event() {
        use super::super::data::plots::{PlotNextEvent, PlotNode, PlotTree};

        let next = |id: u32, event_id: u32, channeling: bool| PlotNextEvent {
            id,
            event_id,
            position: 1,
            per_target: false,
            casting: false,
            casting_useable: false,
            delay: 0,
            speed: 0,
            channeling,
            casting_inc: 0,
            add_anim_cs_time: false,
            casting_delayable: false,
            casting_cancelable: false,
            cancel_on_big_hit: false,
            use_exe_time: false,
            fail: false,
        };
        let mut data = GameData::empty();
        let plots = &mut data.systems.skills.plots;
        plots.events.insert(
            1,
            PlotEventTemplate {
                id: 1,
                next_events: vec![next(10, 2, false)],
                ..Default::default()
            },
        );
        plots.events.insert(
            2,
            PlotEventTemplate {
                id: 2,
                next_events: vec![next(20, 3, true)],
                ..Default::default()
            },
        );
        plots.events.insert(
            3,
            PlotEventTemplate {
                id: 3,
                ..Default::default()
            },
        );
        let tree = PlotTree {
            plot_id: 1,
            nodes: vec![
                PlotNode {
                    event_id: 1,
                    parent: None,
                    parent_next_event: None,
                    children: vec![1],
                },
                PlotNode {
                    event_id: 2,
                    parent: Some(0),
                    parent_next_event: Some((1, 0)),
                    children: vec![2],
                },
                PlotNode {
                    event_id: 3,
                    parent: Some(1),
                    parent_next_event: Some((2, 0)),
                    children: Vec::new(),
                },
            ],
        };
        let (server, _client, player, npc) = fixture(data);
        let (caster, target) = (WorldObject::from(&npc), WorldObject::from(&player));
        let (state, _skill) = plot_state(&server, &caster, &target);
        let ti = PlotTargetInfo::new(
            Some(Target::Obj(caster.clone())),
            Some(Target::Obj(target.clone())),
        );

        // Root event's only next event is not channeling: remain non-channeling.
        node_execute_packet(&server, &tree, 0, &state, &ti);
        assert!(!state.inner().is_channeling);
        // This node's own next event is channeling, and its parent edge is not.
        node_execute_packet(&server, &tree, 1, &state, &ti);
        assert!(state.inner().is_channeling);
        // Entered through a channeling edge: always cleared, even though node 2 has no
        // channeling next events of its own.
        node_execute_packet(&server, &tree, 2, &state, &ti);
        assert!(!state.inner().is_channeling);
    }

    #[test]
    fn missile_rain_spread_reserves_splash_radius_and_anchors_z() {
        let center = PosUnit {
            instance_id: 31,
            zone_id: crate::test_support::TEST_ZONE,
            pos: crate::models::transform::PositionAndRotation::new(
                130.0, 100.0, 97.25, 0.0, 0.0, 0.0,
            ),
        };
        for (distance, maximum) in [(5.0, 5.0), (6.0, 5.5), (7.0, 5.5)] {
            for step in 0..12 {
                let angle = (step as f32 * 30.0).to_radians();
                for sample in [0.0, 0.5, 1.0] {
                    let hit = missile_rain_impact(center, 7.0, distance, angle, sample);
                    let radius = super::super::geometry::raw_distance(&center.pos, &hit.pos, false);
                    assert!((radius - maximum * sample).abs() < 0.0001);
                    assert!(radius + MISSILE_RAIN_IMPACT_RADIUS <= 7.0001);
                    assert_eq!(
                        (hit.instance_id, hit.zone_id, hit.pos.z),
                        (31, crate::test_support::TEST_ZONE, 97.25)
                    );
                }
            }
        }
        assert_eq!(
            missile_rain_impact(center, 1.0, 7.0, 2.0, 1.0).pos.x,
            center.pos.x
        );
    }

    #[tokio::test]
    #[ignore = "needs AAEMU_COMPACT_DB"]
    async fn real_compact_comets_boon_additive_inspired_and_full_dispel() {
        use crate::data::world_data::Localization;
        use crate::data::{FactionData, FormulaManager, ItemData, SkillData};
        use crate::models::npc::Npc;
        use crate::opcodes::sc;
        use crate::systems::skills::buffs;
        use crate::systems::{npcs, skills, DataLoadCtx};
        use crate::test_support::{spawn_player, test_character, test_server_with, TestClient};
        use crate::world::Entity;

        const COMETS_BOON: u32 = 18_222;
        const INSPIRED: u32 = 127;
        let path = std::env::var("AAEMU_COMPACT_DB").expect("AAEMU_COMPACT_DB");
        let conn =
            rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("app");
        let files = crate::data::client_files::ClientFileManager::from_sources(&[], &app);
        let ctx = DataLoadCtx {
            conn: &conn,
            app_path: &app,
            files: &files,
            language: "en_us",
        };
        let mut data = GameData::empty();
        let loc = Localization::load(&conn, "en_us").unwrap();
        data.factions = FactionData::load(&conn, &loc).unwrap();
        data.formulas = FormulaManager::load(&conn).unwrap();
        data.skills = SkillData::load(&conn).unwrap();
        data.items = ItemData::load(&conn).unwrap();
        data.systems.skills = skills::Data::load(&ctx).unwrap();
        data.systems.npcs = npcs::Data::load(&ctx).unwrap();
        let server = Arc::new(test_server_with(data));
        server.set_self();
        skills::bind(&server);

        let skill_data = &server.game_data.systems.skills;
        let template = skill_data.skill(COMETS_BOON).unwrap();
        let damage = skill_data.plots.event(2903).unwrap();
        let consume = skill_data.plots.event(4629).unwrap();
        assert_eq!(damage.effects[0].actual_id, 3237);
        assert_eq!(consume.effects[0].actual_id, 594);

        let mut observer = TestClient::new(&server, 1, 1);
        spawn_player(
            &server,
            &observer,
            test_character(1, "Observer", 95.0, 100.0),
            1,
        );
        let spawn_npc = |obj_id, faction, x| {
            let mut npc = Npc::new(7818);
            npc.unit.level = 50;
            npc.unit.faction_id = faction;
            npc.unit.hp = 100_000;
            npc.unit.max_hp = 100_000;
            npc.unit.transform.set_xyz(x, 100.0, 100.0);
            npc.unit.transform.zone_id = crate::test_support::TEST_ZONE;
            let actor = Entity::new(obj_id, npc);
            server
                .world
                .world(0)
                .unwrap()
                .spawn(&actor, &server.view_ctx());
            actor
        };
        let caster = WorldObject::from(&spawn_npc(201, 115, 100.0));
        let victim = spawn_npc(202, 101, 104.0);
        let origin = Target::Obj(caster.clone());
        let target = Target::Obj(WorldObject::from(&victim));
        let mut selection = PlotTargetInfo::new(Some(origin), Some(target.clone()));
        selection.effected.push(target.clone());

        for stacks in 0..=3 {
            observer.drain();
            for _ in 0..stacks {
                buffs::add_buff_by_id(&server, &caster, INSPIRED, &caster, 0);
            }
            let scaled = caster
                .with_unit(|unit| {
                    unit.unit().skill_modifiers.apply(
                        COMETS_BOON,
                        skill_data.skill_tags(COMETS_BOON),
                        SkillAttribute::Damage,
                        100.0,
                    )
                })
                .unwrap();
            assert!((scaled - f64::from(100 + 47 * stacks)).abs() < 0.001);

            let skill = SkillRun::new(template.clone(), 10);
            skill.state().tl_id = 42 + stacks as u16;
            let plot = PlotState::new(
                skill,
                CastCtx {
                    caster: caster.clone(),
                    caster_caster: SkillCaster::Unit(caster.obj_id()),
                    target: target.clone(),
                    target_caster: SkillCastTarget::Unit(victim.obj_id),
                    skill_object: SkillObject::None,
                },
            );
            let before_hp = victim.data().unit.hp;
            let mut flags = 2;
            apply_plot_effect(
                &server,
                &damage.effects[0],
                &plot,
                &selection,
                damage,
                &mut flags,
                false,
            );
            assert!(victim.data().unit.hp < before_hp);
            assert!(observer.drain_ops().contains(&sc::SCUnitDamagedPacket));
            apply_plot_effect(
                &server,
                &consume.effects[0],
                &plot,
                &selection,
                consume,
                &mut flags,
                false,
            );
            assert!(!caster.with_base_unit(|unit| unit.buffs().check_buff(INSPIRED)));
        }

        // Verify periodic RestoreManaEffect division on Play Dead (649), Savory Soup (702),
        // and Meditate (455) directly from retail 1.2 compact.sqlite3.
        for (buff_id, expected_duration, expected_tick) in [
            (649u32, 60_000, 1000.0),
            (702, 30_000, 2000.0),
            (455, 9_000, 1000.0),
        ] {
            let bt = skill_data.buff(buff_id).expect("retail 1.2 mana buff");
            assert_eq!(bt.duration, expected_duration, "buff {buff_id}");
            assert!((bt.tick - expected_tick).abs() < 0.01, "buff {buff_id}");
            assert!(!bt.tick_effects.is_empty(), "buff {buff_id}");
        }
        // Verify Courageous Action (499) cleanses Sleep/Fear tag 106.
        let courageous = skill_data.buff(499).expect("Courageous Action 499");
        assert_eq!(courageous.immune_buff_tag_id, 106);
        // Verify retail 1.2 Yata/Greenman costume equipment-buff shortcuts & dance follow-up.
        assert!(skill_data.skill(24_459).is_some());
        assert!(skill_data.buff(7_271).is_some());
    }
}

#[cfg(test)]
mod owner_filter_tests {
    use super::*;
    use crate::data::GameData;
    use crate::models::mate::Mate;
    use crate::models::slave::Slave;
    use crate::test_support::{spawn_player, test_character, test_server_with, TestClient};
    use crate::world::Entity;

    #[tokio::test]
    async fn only_my_pet_and_slave_ownership_resolves_owner_chains_with_cycle_guard() {
        let server = test_server_with(GameData::empty());
        let client = TestClient::new(&server, 1, 1001);
        let p = spawn_player(
            &server,
            &client,
            test_character(1, "Al", 100.0, 100.0),
            0x100,
        );
        let other_client = TestClient::new(&server, 2, 1002);
        let other = spawn_player(
            &server,
            &other_client,
            test_character(2, "Bob", 105.0, 100.0),
            0x101,
        );
        let caster = WorldObject::from(&p);
        let world = server.world.world(0).unwrap();

        let mut mate = Mate::new(10, 1);
        mate.owner_obj_id = p.obj_id;
        let mate = Entity::new(0x200, mate);
        let mut foreign = Mate::new(11, 1);
        foreign.owner_obj_id = other.obj_id;
        let foreign = Entity::new(0x201, foreign);
        let mut slave = Slave::new(12, 1);
        slave.owner_obj_id = p.obj_id;
        slave.summoner_obj_id = p.obj_id;
        let slave = Entity::new(0x202, slave);
        let mut child = Slave::new(13, 1);
        child.owner_obj_id = 0x202;
        let child = Entity::new(0x203, child);
        let mut cycle = Slave::new(14, 1);
        cycle.owner_obj_id = 0x204;
        cycle.summoner_obj_id = 0x204;
        let cycle = Entity::new(0x204, cycle);
        world.spawn(&mate, &server.view_ctx());
        world.spawn(&foreign, &server.view_ctx());
        world.spawn(&slave, &server.view_ctx());
        world.spawn(&child, &server.view_ctx());
        world.spawn(&cycle, &server.view_ctx());
        let _ = slave.data().summoner_obj_id;
        let mate_t = WorldObject::from(&mate);
        let foreign_t = WorldObject::from(&foreign);
        let slave_t = WorldObject::from(&slave);
        let child_t = WorldObject::from(&child);
        let cycle_t = WorldObject::from(&cycle);

        assert!(is_owned_by_caster(&server, &mate_t, &caster, 0));
        assert!(!is_owned_by_caster(&server, &foreign_t, &caster, 0));
        assert!(is_owned_by_caster(&server, &slave_t, &caster, 0));
        assert!(is_owned_by_caster(&server, &child_t, &caster, 0));
        assert!(!is_owned_by_caster(&server, &cycle_t, &caster, 0));
        assert!(!is_owned_by_caster(&server, &caster, &caster, 0));
        assert_eq!(
            resolve_owner_character(&server, &child_t, 0).map(|o| o.obj_id()),
            Some(caster.obj_id())
        );
    }
}
