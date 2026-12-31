//! 3.5 TodayAssignment / Merit Quest board (`TodayAssignmentManager`):
//! `CSRequestTodayAssignmentPacket` (0x061), `SCTodayAssignmentChangedPacket` (0x1A5),
//! `SCTodayAssignmentGoalPacket` (0x1D5) and `SCTodayAssignmentItemSentPacket` (0x00D).
//!
//! State is kept per character in [`TodayAssignmentManager`] (the C# singleton maps) and
//! persisted to `character_today_assignments` / `character_today_goal_rewards`.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

use aaemu_commons::PacketStream;
use chrono::{NaiveDate, Utc};
use futures::future::BoxFuture;
use rand::Rng;

use crate::error::Result;
use crate::models::container::slot_type;
use crate::models::item_task::task_type;
use crate::net::connection::GameConnection;
use crate::net::registry::ClientPacket;
use crate::packets::world::{SCTodayAssignmentChangedPacket, SCTodayAssignmentItemSentPacket};
use crate::server::GameServer;
use crate::systems::economy::inventory::{self, Inv, ItemTxn};
use crate::systems::quests::today_quest::{TodayQuestGroupData, TodayQuestStepData};
use crate::world::PlayerRef;

/// `TodayAssignmentManager.TodayAssignmentState`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TodayAssignmentState {
    pub step_id: u32,
    pub unlocked: bool,
    pub active_group_id: u32,
    pub active_quest_id: u32,
    pub status: u8,
    pub completed_today: i32,
    /// `Day` (`None` = `DateTime.MinValue`).
    pub day: Option<NaiveDate>,
}

#[derive(Debug, Clone)]
pub(crate) enum SaveJob {
    State {
        character_id: u32,
        state: TodayAssignmentState,
    },
    GoalClaim {
        character_id: u32,
        goal_item_id: u32,
    },
}

#[derive(Debug, Default)]
struct Inner {
    states: HashMap<u32, HashMap<u32, TodayAssignmentState>>,
    claimed: HashSet<(u32, u32)>,
    loaded: HashSet<u32>,
}

/// `TodayAssignmentManager`.
#[derive(Debug, Default)]
pub struct TodayAssignmentManager {
    inner: Mutex<Inner>,
}

fn today() -> NaiveDate {
    Utc::now().date_naive()
}

fn lock(inner: &Mutex<Inner>) -> std::sync::MutexGuard<'_, Inner> {
    inner.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Clone, Copy, Default)]
struct Eligibility {
    expedition_id: u32,
    expedition_level: u8,
    family_id: u32,
    family_level: u8,
}

fn eligibility(server: &GameServer, p: &PlayerRef) -> Eligibility {
    let (expedition_id, family_id) = {
        let c = p.data();
        (c.unit.expedition_id, c.family)
    };
    let expedition_level = if expedition_id != 0 && server.expeditions.exists(expedition_id) {
        1
    } else {
        0
    };
    let family_level =
        if family_id != 0 && server.systems.social.families.family(family_id).is_some() {
            1
        } else {
            0
        };
    Eligibility {
        expedition_id,
        expedition_level,
        family_id,
        family_level,
    }
}

/// `TodayAssignmentManager.IsEligible(step, character)`.
fn is_eligible(step: &TodayQuestStepData, e: &Eligibility) -> bool {
    if step.expedition_only {
        return e.expedition_id != 0
            && i32::from(e.expedition_level) >= step.expedition_level_min
            && (step.expedition_level_max == 0
                || i32::from(e.expedition_level) <= step.expedition_level_max);
    }
    if step.family_only {
        return e.family_id != 0
            && i32::from(e.family_level) >= step.family_level_min
            && (step.family_level_max == 0 || i32::from(e.family_level) <= step.family_level_max);
    }
    true
}

/// `ResetDailyLocked`: per-step day rollover for `states`. Returns the states to persist and the
/// stale active quest ids to drop after the manager lock is released.
fn reset_daily(
    states: &mut HashMap<u32, TodayAssignmentState>,
    today: NaiveDate,
) -> (Vec<TodayAssignmentState>, Vec<u32>) {
    let mut changed = Vec::new();
    let mut stale = Vec::new();
    for state in states.values_mut() {
        if state.day == Some(today) {
            continue;
        }
        if state.active_quest_id != 0 {
            stale.push(state.active_quest_id);
        }
        state.active_group_id = 0;
        state.active_quest_id = 0;
        state.status = if state.unlocked { 1 } else { 0 };
        state.completed_today = 0;
        state.day = Some(today);
        changed.push(state.clone());
    }
    (changed, stale)
}

fn is_quest_active(p: &PlayerRef, quest_id: u32) -> bool {
    p.data()
        .quests
        .active
        .iter()
        .any(|q| q.template_id == quest_id)
}

impl TodayAssignmentManager {
    fn is_loaded(&self, character_id: u32) -> bool {
        lock(&self.inner).loaded.contains(&character_id)
    }

    fn install_loaded(
        &self,
        character_id: u32,
        states: HashMap<u32, TodayAssignmentState>,
        claimed: Vec<u32>,
    ) {
        let mut inner = lock(&self.inner);
        if inner.loaded.contains(&character_id) {
            return;
        }
        inner.states.insert(character_id, states);
        for goal_item_id in claimed {
            inner.claimed.insert((character_id, goal_item_id));
        }
        inner.loaded.insert(character_id);
    }

    pub fn state(&self, character_id: u32, step_id: u32) -> Option<TodayAssignmentState> {
        lock(&self.inner)
            .states
            .get(&character_id)
            .and_then(|states| states.get(&step_id))
            .cloned()
    }

    pub fn states_snapshot(&self, character_id: u32) -> Vec<TodayAssignmentState> {
        lock(&self.inner)
            .states
            .get(&character_id)
            .map(|states| {
                let mut list: Vec<_> = states.values().cloned().collect();
                list.sort_by_key(|s| s.step_id);
                list
            })
            .unwrap_or_default()
    }

    pub fn is_goal_claimed(&self, character_id: u32, goal_item_id: u32) -> bool {
        lock(&self.inner)
            .claimed
            .contains(&(character_id, goal_item_id))
    }

    #[cfg(test)]
    pub(crate) fn seed_for_tests(
        &self,
        character_id: u32,
        states: HashMap<u32, TodayAssignmentState>,
        claimed: Vec<u32>,
    ) {
        let mut inner = lock(&self.inner);
        inner.states.insert(character_id, states);
        for goal_item_id in claimed {
            inner.claimed.insert((character_id, goal_item_id));
        }
        inner.loaded.insert(character_id);
    }
}

/// `EnsureLoadedLocked`: reads the rows once per character per process. A database error is
/// logged and leaves the character loaded with the rows read so far (the C# catch-all).
pub async fn preload(server: &GameServer, character_id: u32) {
    let mgr = &server.systems.quests.today_assignment;
    if mgr.is_loaded(character_id) {
        return;
    }
    let mut states: HashMap<u32, TodayAssignmentState> = HashMap::new();
    let mut claimed: Vec<u32> = Vec::new();
    let result: std::result::Result<(), sqlx::Error> = async {
        let rows = sqlx::query(
            "SELECT CAST(step_id AS SIGNED) AS step_id, CAST(unlocked AS SIGNED) AS unlocked, \
             CAST(active_group_id AS SIGNED) AS active_group_id, \
             CAST(active_quest_id AS SIGNED) AS active_quest_id, \
             CAST(status AS SIGNED) AS status, CAST(completed_today AS SIGNED) AS completed_today, \
             DATE_FORMAT(day_key, '%Y-%m-%d') AS day_key \
             FROM character_today_assignments WHERE character_id = ?",
        )
        .bind(character_id)
        .fetch_all(&server.db)
        .await?;
        for r in rows {
            use sqlx::Row;
            let step_id = r.try_get::<i64, _>("step_id")? as u32;
            let day = r
                .try_get::<Option<String>, _>("day_key")?
                .and_then(|s| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok());
            states.insert(
                step_id,
                TodayAssignmentState {
                    step_id,
                    unlocked: r.try_get::<i64, _>("unlocked")? != 0,
                    active_group_id: r.try_get::<i64, _>("active_group_id")? as u32,
                    active_quest_id: r.try_get::<i64, _>("active_quest_id")? as u32,
                    status: r.try_get::<i64, _>("status")? as u8,
                    completed_today: r.try_get::<i64, _>("completed_today")? as i32,
                    day,
                },
            );
        }
        let rows = sqlx::query(
            "SELECT CAST(goal_item_id AS SIGNED) AS goal_item_id \
             FROM character_today_goal_rewards WHERE character_id = ?",
        )
        .bind(character_id)
        .fetch_all(&server.db)
        .await?;
        for r in rows {
            use sqlx::Row;
            claimed.push(r.try_get::<i64, _>("goal_item_id")? as u32);
        }
        Ok(())
    }
    .await;
    if let Err(e) = result {
        tracing::error!("TodayAssignment: failed to load state for character {character_id}: {e}");
    }
    mgr.install_loaded(character_id, states, claimed);
}

/// `EnsureLoadedLocked` for an async caller.
pub async fn ensure_loaded(server: &GameServer, character_id: u32) {
    preload(server, character_id).await;
}

async fn save_state_db(server: &GameServer, character_id: u32, state: &TodayAssignmentState) {
    let day = state.day.unwrap_or_else(today);
    let result = sqlx::query(
        "REPLACE INTO character_today_assignments \
         (character_id, step_id, unlocked, active_group_id, active_quest_id, status, completed_today, day_key) \
         VALUES (?,?,?,?,?,?,?,?)",
    )
    .bind(character_id)
    .bind(state.step_id)
    .bind(state.unlocked)
    .bind(state.active_group_id)
    .bind(state.active_quest_id)
    .bind(state.status)
    .bind(state.completed_today)
    .bind(day.format("%Y-%m-%d").to_string())
    .execute(&server.db)
    .await;
    if let Err(e) = result {
        tracing::error!(
            "TodayAssignment: failed to save step {} for character {character_id}: {e}",
            state.step_id
        );
    }
}

async fn save_goal_claim_db(server: &GameServer, character_id: u32, goal_item_id: u32) {
    let result = sqlx::query(
        "REPLACE INTO character_today_goal_rewards (character_id, goal_item_id, claimed_at) \
         VALUES (?, ?, UTC_TIMESTAMP())",
    )
    .bind(character_id)
    .bind(goal_item_id)
    .execute(&server.db)
    .await;
    if let Err(e) = result {
        tracing::error!(
            "TodayAssignment: failed to save goal item {goal_item_id} for character {character_id}: {e}"
        );
    }
}

/// Persists the queued writes immediately (packet handlers await this).
pub(crate) async fn persist_jobs(server: &GameServer, jobs: &[SaveJob]) {
    for job in jobs {
        match job {
            SaveJob::State {
                character_id,
                state,
            } => save_state_db(server, *character_id, state).await,
            SaveJob::GoalClaim {
                character_id,
                goal_item_id,
            } => save_goal_claim_db(server, *character_id, *goal_item_id).await,
        }
    }
}

/// Best-effort persistence from synchronous callbacks (quest completion / enter world).
fn spawn_persist(server: &GameServer, jobs: Vec<SaveJob>) {
    if jobs.is_empty() {
        return;
    }
    let (Some(arc), Ok(handle)) = (server.self_arc(), tokio::runtime::Handle::try_current()) else {
        return;
    };
    handle.spawn(async move {
        persist_jobs(&arc, &jobs).await;
    });
}

fn save_job(cid: u32, state: &TodayAssignmentState) -> SaveJob {
    SaveJob::State {
        character_id: cid,
        state: state.clone(),
    }
}

fn send_changed(
    p: &PlayerRef,
    step: &TodayQuestStepData,
    group_id: u32,
    quest_id: u32,
    state: u8,
    initial: u8,
) {
    p.send(SCTodayAssignmentChangedPacket {
        step_id: step.id,
        group_id,
        quest_id,
        state,
        initial,
    });
}

/// `TodayAssignmentManager.OnEnterWorld(character)`.
pub fn on_enter_world(server: &GameServer, p: &PlayerRef) {
    let cid = p.character_id;
    let now_date = today();
    let mgr = &server.systems.quests.today_assignment;
    let (changed, stale) = {
        let mut inner = lock(&mgr.inner);
        let states = inner.states.entry(cid).or_default();
        reset_daily(states, now_date)
    };
    for quest_id in stale {
        if is_quest_active(p, quest_id) {
            crate::systems::quests::events::drop_quest(server, p, quest_id, true);
        }
    }
    let jobs: Vec<SaveJob> = changed.iter().map(|s| save_job(cid, s)).collect();
    let elig = eligibility(server, p);
    let steps = server.game_data.systems.quests.today_quest.steps().to_vec();
    let inner = lock(&mgr.inner);
    let states = inner.states.get(&cid);
    for step in &steps {
        let (group_id, quest_id, status) = states
            .and_then(|m| m.get(&step.id))
            .map(|state| {
                (
                    state.active_group_id,
                    state.active_quest_id,
                    if is_eligible(step, &elig) && state.unlocked {
                        state.status
                    } else {
                        0
                    },
                )
            })
            .unwrap_or((0, 0, 0));
        send_changed(p, step, group_id, quest_id, status, 1);
    }
    drop(inner);
    spawn_persist(server, jobs);
}

fn grant_goal_rewards(server: &GameServer, p: &PlayerRef) -> Vec<SaveJob> {
    let cid = p.character_id;
    let level = i32::from(p.data().unit.level);
    let today_quest = &server.game_data.systems.quests.today_quest;
    let Some(goal) = today_quest.get_goal_for_level(level).cloned() else {
        return Vec::new();
    };
    let rewarded = {
        let mgr = &server.systems.quests.today_assignment;
        let mut inner = lock(&mgr.inner);
        let Some(states) = inner.states.get(&cid) else {
            return Vec::new();
        };
        let completed_today: i32 = states.values().map(|s| s.completed_today).sum();
        let rewards: Vec<_> = goal
            .items
            .iter()
            .filter(|item| {
                item.item_id != 0
                    && item.item_num > 0
                    && item.goal > 0
                    && completed_today >= item.goal
                    && !inner.claimed.contains(&(cid, item.id))
            })
            .copied()
            .collect();
        if rewards.is_empty() {
            return Vec::new();
        }
        for reward in &rewards {
            inner.claimed.insert((cid, reward.id));
        }
        rewards
    };
    let mut jobs = Vec::new();
    for reward in &rewarded {
        let delivered = {
            let inv = Inv::of(p);
            let bag = inv.bag();
            let mut txn = ItemTxn::begin(server);
            let ok = bag
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .acquire_default_item(
                    task_type::GIVE_REWARD_ITEM,
                    reward.item_id,
                    reward.item_num,
                    -1,
                    0,
                    &mut txn.env,
                );
            drop(txn);
            ok
        };
        if !delivered {
            tracing::warn!(
                "TodayAssignment: failed to deliver goal reward {} x{} to {}",
                reward.item_id,
                reward.item_num,
                p.data().unit.name
            );
        }
        p.send(SCTodayAssignmentItemSentPacket {
            today_assignment_goal: goal.id,
            by_mail: false,
        });
    }
    for reward in &rewarded {
        jobs.push(SaveJob::GoalClaim {
            character_id: cid,
            goal_item_id: reward.id,
        });
    }
    jobs
}

/// `TodayAssignmentManager.HandleRequest(character, realStep, request)` split out of the async
/// packet handler: returns the result and the writes to persist.
fn handle_request_jobs(
    server: &GameServer,
    p: &PlayerRef,
    real_step: u32,
    request: u8,
) -> (bool, Vec<SaveJob>) {
    let cid = p.character_id;
    let today_quest = &server.game_data.systems.quests.today_quest;
    let Some(step) = today_quest.get_step_by_real_step(real_step).cloned() else {
        return (false, Vec::new());
    };
    let elig = eligibility(server, p);
    if !is_eligible(&step, &elig) {
        return (false, Vec::new());
    }
    let mgr = &server.systems.quests.today_assignment;
    let now_date = today();
    let (changed, stale) = {
        let mut inner = lock(&mgr.inner);
        let states = inner.states.entry(cid).or_default();
        reset_daily(states, now_date)
    };
    for quest_id in stale {
        if is_quest_active(p, quest_id) {
            crate::systems::quests::events::drop_quest(server, p, quest_id, true);
        }
    }
    let mut jobs: Vec<SaveJob> = changed.iter().map(|s| save_job(cid, s)).collect();

    if request == 1 {
        let unlocked = {
            let inner = lock(&mgr.inner);
            inner
                .states
                .get(&cid)
                .and_then(|s| s.get(&step.id))
                .is_some_and(|s| s.unlocked)
        };
        if unlocked {
            return (true, jobs);
        }
        if step.item_id > 0 && step.item_num > 0 {
            let inv = Inv::of(p);
            if inv.items_count(step.item_id, -1) < step.item_num {
                return (false, jobs);
            }
            let consumed = {
                let mut txn = ItemTxn::begin(server);
                inventory::consume_item(
                    &mut txn,
                    &inv,
                    Some(&[slot_type::INVENTORY]),
                    task_type::TODAY_ASSIGNMENT_UNLOCK,
                    step.item_id,
                    step.item_num,
                    None,
                )
            };
            if consumed != step.item_num {
                return (false, jobs);
            }
        }
        let state = {
            let mut inner = lock(&mgr.inner);
            let states = inner.states.entry(cid).or_default();
            let state = states
                .entry(step.id)
                .or_insert_with(|| TodayAssignmentState {
                    step_id: step.id,
                    ..TodayAssignmentState::default()
                });
            state.unlocked = true;
            state.status = 1;
            state.clone()
        };
        jobs.push(save_job(cid, &state));
        send_changed(
            p,
            &step,
            state.active_group_id,
            state.active_quest_id,
            state.status,
            0,
        );
        return (true, jobs);
    }

    if request == 2 {
        let unlocked = {
            let inner = lock(&mgr.inner);
            inner
                .states
                .get(&cid)
                .and_then(|s| s.get(&step.id))
                .is_some_and(|s| s.unlocked)
        };
        if !unlocked {
            return (false, jobs);
        }
        let groups = today_quest.get_groups(step.id);
        if groups.is_empty() {
            return (false, jobs);
        }
        let group: TodayQuestGroupData = {
            let mut rng = rand::thread_rng();
            groups[rng.gen_range(0..groups.len())].clone()
        };
        if group.quest_ids.is_empty() {
            return (false, jobs);
        }
        let chosen_quest = {
            let mut rng = rand::thread_rng();
            group.quest_ids[rng.gen_range(0..group.quest_ids.len())]
        };
        {
            let mut inner = lock(&mgr.inner);
            let states = inner.states.entry(cid).or_default();
            let state = states
                .entry(step.id)
                .or_insert_with(|| TodayAssignmentState {
                    step_id: step.id,
                    ..TodayAssignmentState::default()
                });
            state.active_group_id = group.id;
            state.active_quest_id = chosen_quest;
            state.status = 2;
        }
        // Send InProgress before AddQuest: an instant-completion quest fires OnQuestComplete
        // synchronously and must see the active assignment.
        send_changed(p, &step, group.id, chosen_quest, 2, 0);
        let added =
            crate::systems::quests::events::add_quest(server, p, chosen_quest, false) == Some(true);
        if !added {
            let state = {
                let mut inner = lock(&mgr.inner);
                let states = inner.states.entry(cid).or_default();
                let state = states
                    .entry(step.id)
                    .or_insert_with(|| TodayAssignmentState {
                        step_id: step.id,
                        ..TodayAssignmentState::default()
                    });
                state.active_group_id = 0;
                state.active_quest_id = 0;
                state.status = 1;
                state.clone()
            };
            jobs.push(save_job(cid, &state));
            send_changed(p, &step, 0, 0, state.status, 0);
            return (false, jobs);
        }
        let state = {
            let inner = lock(&mgr.inner);
            inner
                .states
                .get(&cid)
                .and_then(|s| s.get(&step.id))
                .cloned()
                .unwrap_or_default()
        };
        jobs.push(save_job(cid, &state));
        return (true, jobs);
    }
    (false, jobs)
}

/// `TodayAssignmentManager.HandleRequest(character, realStep, request)` (async persistence).
pub async fn handle_request(
    server: &GameServer,
    p: &PlayerRef,
    real_step: u32,
    request: u8,
) -> bool {
    ensure_loaded(server, p.character_id).await;
    let (ok, jobs) = handle_request_jobs(server, p, real_step, request);
    persist_jobs(server, &jobs).await;
    ok
}

/// `TodayAssignmentManager.CheckMidnightReset(utcNow, persist)` for one online character:
/// the day rollover only (no Changed packets), with stale active assignments dropped.
pub fn check_midnight_reset(server: &GameServer, p: &PlayerRef) {
    check_midnight_reset_on(server, p, today());
}

/// [`check_midnight_reset`] for an explicit UTC day (the quest daily task passes the day it
/// woke to, like `daily_reset_on`).
pub fn check_midnight_reset_on(server: &GameServer, p: &PlayerRef, day: NaiveDate) {
    let cid = p.character_id;
    let mgr = &server.systems.quests.today_assignment;
    let (changed, stale) = {
        let mut inner = lock(&mgr.inner);
        let Some(states) = inner.states.get_mut(&cid) else {
            return;
        };
        reset_daily(states, day)
    };
    for quest_id in stale {
        if is_quest_active(p, quest_id) {
            crate::systems::quests::events::drop_quest(server, p, quest_id, true);
        }
    }
    let jobs: Vec<SaveJob> = changed.iter().map(|s| save_job(cid, s)).collect();
    spawn_persist(server, jobs);
}

/// `TodayAssignmentManager.OnQuestComplete(character, questId)`.
pub fn on_quest_complete(server: &GameServer, p: &PlayerRef, quest_id: u32) {
    let cid = p.character_id;
    let mgr = &server.systems.quests.today_assignment;
    let completed = {
        let mut inner = lock(&mgr.inner);
        let Some(states) = inner.states.get_mut(&cid) else {
            return;
        };
        let Some(completed) = states
            .values_mut()
            .find(|state| state.status == 2 && state.active_quest_id == quest_id)
        else {
            return;
        };
        let group_id = completed.active_group_id;
        let step_id = completed.step_id;
        completed.completed_today += 1;
        completed.active_group_id = 0;
        completed.active_quest_id = 0;
        completed.status = 1;
        (completed.clone(), group_id, step_id)
    };
    let (state, group_id, step_id) = completed;
    let mut jobs = vec![save_job(cid, &state)];
    p.send(SCTodayAssignmentChangedPacket {
        step_id,
        group_id: 0,
        quest_id: 0,
        state: state.status,
        initial: 0,
    });
    jobs.extend(grant_goal_rewards(server, p));
    let today_quest = &server.game_data.systems.quests.today_quest;
    if let (Some(group), Some(step)) = (
        today_quest.get_group(group_id).cloned(),
        today_quest.get_step(step_id).cloned(),
    ) {
        if group.automatic_restart
            && !group.quest_ids.is_empty()
            && is_eligible(&step, &eligibility(server, p))
        {
            let (_, more) = handle_request_jobs(server, p, step.real_step, 2);
            jobs.extend(more);
        }
    }
    spawn_persist(server, jobs);
}

fn reset_unlocks(server: &GameServer, p: &PlayerRef, expedition_only: bool) {
    let cid = p.character_id;
    let now_date = today();
    let steps = server.game_data.systems.quests.today_quest.steps().to_vec();
    let mgr = &server.systems.quests.today_assignment;
    let mut changed_steps: Vec<u32> = Vec::new();
    let mut drop_quests: Vec<u32> = Vec::new();
    let mut jobs: Vec<SaveJob> = Vec::new();
    {
        let mut inner = lock(&mgr.inner);
        let Some(states) = inner.states.get_mut(&cid) else {
            return;
        };
        for step in &steps {
            if step.expedition_only != expedition_only
                || (!step.expedition_only && !step.family_only)
            {
                continue;
            }
            let Some(state) = states.get_mut(&step.id) else {
                continue;
            };
            if !state.unlocked
                && state.active_quest_id == 0
                && state.status == 0
                && state.completed_today == 0
            {
                continue;
            }
            if state.active_quest_id != 0 {
                drop_quests.push(state.active_quest_id);
            }
            state.unlocked = false;
            state.active_group_id = 0;
            state.active_quest_id = 0;
            state.status = 0;
            state.completed_today = 0;
            state.day = Some(now_date);
            changed_steps.push(step.id);
            jobs.push(save_job(cid, state));
        }
    }
    for quest_id in drop_quests {
        if is_quest_active(p, quest_id) {
            crate::systems::quests::events::drop_quest(server, p, quest_id, true);
        }
    }
    for step_id in changed_steps {
        p.send(SCTodayAssignmentChangedPacket {
            step_id,
            group_id: 0,
            quest_id: 0,
            state: 0,
            initial: 0,
        });
    }
    spawn_persist(server, jobs);
}

/// `TodayAssignmentManager.ResetExpeditionUnlocks(character)`.
pub fn reset_expedition_unlocks(server: &GameServer, p: &PlayerRef) {
    reset_unlocks(server, p, true);
}

/// `TodayAssignmentManager.ResetFamilyUnlocks(character)`.
pub fn reset_family_unlocks(server: &GameServer, p: &PlayerRef) {
    reset_unlocks(server, p, false);
}

/// `CSRequestTodayAssignmentPacket` (0x061): `u32 realStep, u8 request`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CSRequestTodayAssignmentPacket {
    pub real_step: u32,
    pub request: u8,
}

impl ClientPacket for CSRequestTodayAssignmentPacket {
    const NAME: &'static str = "CSRequestTodayAssignmentPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            real_step: s.read_u32()?,
            request: s.read_u8()?,
        })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            tracing::debug!(
                "TodayAssignment: realStep={}, request={}",
                self.real_step,
                self.request
            );
            if let Some(p) = conn.active_char.clone() {
                handle_request(server, &p, self.real_step, self.request).await;
            }
            Ok(())
        })
    }
}
