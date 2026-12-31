//! The ranking boards at runtime: the global score store, the client requests, the recording
//! entry point the gameplay hooks call and the reward payout of a closed period.
//!
//! [`ranking_runtime`](super::ranking_runtime) owns the score rules and the pure views,
//! [`ranking_data`](super::ranking_data) the authored boards and
//! [`ranking_persistence`](super::ranking_persistence) the SQL; this module wires them to the
//! server.
//!
//! # Store
//!
//! The standings of a board span every character that ever scored, online or not, so the scores
//! live here, keyed by character, instead of on the (online-only) `Character`. The whole store is
//! loaded once at startup and upserted by every `SaveManager` pass.
//!
//! # Requests
//!
//! * `CSRankCharacterPacket` (0x12f, empty body) -> [`RankingManager::personal_packet`]: the
//!   requester's own row on every supported board (a board without a score still answers a row
//!   of zeros, which is what makes the client ask for its snapshot).
//! * `CSRankSnapshotPacket` (0x130, one `u32` board id) -> [`RankingManager::snapshot_packet`]:
//!   that board's standings. An unknown or racing board is not answered (a non-zero `error`
//!   makes the client drop the packet anyway).
//!
//! # Recording
//!
//! [`RankingManager::record`] is the only door gameplay uses: the arena result (instant game
//! end) and a landed trophy fish (`DoodadFuncConvertFish`, the fishing bridge). Every supported
//! board is offered the event; [`RankingState::record`] decides by kind, zone group and window.
//!
//! # Period close
//!
//! A score's period is closed once its `period_end` has passed. [`RankingManager::pay_closed`]
//! (run once a minute) pays each closed, unpaid period exactly once: the whole standings of the
//! period are walked, the `rank_scope_links` band a place falls into names the `rank_rewards`
//! row, and the reward item is mailed to the character as a `SYS_EXPRESS` system letter (offline
//! characters get it too: the item stays loose until the mailbox is read). An online winner is
//! told with `SCRankRewardMailPacket`. The period is recorded in `rank_period_payouts` before the
//! first letter is built, inside the economy operation gate the save snapshot is also captured
//! under.
//!
//! # Alarms
//!
//! The same once-a-minute task broadcasts `SCRankAlarmPacket` for the boards that author an alarm
//! message: [`RankingManager::send_due_alarms`] compares the tick's interval with the alarm
//! moments of the boards' contest windows and sends each crossing once per period. The client
//! chooses the text from its own `ranks` row, so the packet carries only the board id and the
//! alarm kind (0 start / 1 end, INFERRED).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;

use aaemu_commons::PacketStream;

use super::ranking_data::{RankDefinition, RankReward};
use super::ranking_packets::{
    CSRankSnapshotRequest, HeroRankingRow, SCHeroRankingListPacket, SCRankCharacterPacket,
    SCRankRewardMailPacket, SCRankSnapshotPacket, CS_RANK_SNAPSHOT_PACKET_OPCODE,
    MAX_HERO_RANKING_ROWS,
};
use super::ranking_persistence;
use super::ranking_runtime::{
    alarms_due, build_personal_rows, build_snapshot, ranked_scores, RankAlarmKind, RankEvent,
    RankHolder, RankScore, RankingState, RecordOutcome,
};
use crate::data::Feature;
use crate::error::Result;
use crate::net::connection::GameConnection;
use crate::net::packet::LEVEL_ENCRYPTED;
use crate::net::registry::{ClientPacket, PacketRegistry};
use crate::opcodes::cs;
use crate::packets::g2c_misc::SCRankAlarmPacket;
use crate::server::GameServer;
use crate::systems::economy::inventory::ItemTxn;
use crate::systems::economy::mail::{self, mail_type};
use crate::world::PlayerRef;

/// How often the closed periods are looked for.
const PAYOUT_INTERVAL_SECS: u64 = 60;

/// The reward letter's sender (plain 1.2 text, like the achievement letter: a locale-table
/// sender would show as NIL where the client has no entry).
pub const REWARD_MAIL_SENDER: &str = "Ranking Rewards";

/// The reward letter's title.
pub const REWARD_MAIL_TITLE: &str = "Ranking Reward";

/// The reward letter's body.
pub fn reward_mail_body(board: &RankDefinition, place: usize) -> String {
    format!("Reward for place {place} on the {} ranking.", board.name)
}

#[derive(Debug, Default)]
struct Store {
    /// `character_id -> that character's scores`.
    states: BTreeMap<u32, RankingState>,
    /// `(rank_id, period_start) -> paid_at` of every paid period.
    paid: BTreeMap<(u32, i64), i64>,
    /// `(rank_id, alarm kind) -> the period its alarm was last broadcast in`. In-memory only: a
    /// restart inside the alarm minute may send it once more.
    alarms: BTreeMap<(u32, RankAlarmKind), i64>,
}

/// The global ranking score store (`server.systems.social.ranking`).
#[derive(Debug, Default)]
pub struct RankingManager {
    store: Mutex<Store>,
}

/// One closed, unpaid period handed to the payout.
struct ClosedPeriod {
    rank_id: u32,
    period_start: i64,
    scores: Vec<RankScore>,
}

/// One letter the payout built and sent, for the notification.
struct PaidLetter {
    rank_id: u32,
    character_id: u32,
}

impl RankingManager {
    fn store(&self) -> MutexGuard<'_, Store> {
        self.store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether no character has a score.
    pub fn is_empty(&self) -> bool {
        self.store().states.values().all(RankingState::is_empty)
    }

    /// Loads both tables (startup).
    pub async fn load(&self, pool: &sqlx::MySqlPool) -> Result<()> {
        let loaded = ranking_persistence::load(pool).await?;
        let mut store = self.store();
        store.states = loaded.states;
        store.paid = loaded
            .paid
            .into_iter()
            .map(|(rank_id, period_start, paid_at)| ((rank_id, period_start), paid_at))
            .collect();
        Ok(())
    }

    /// Upserts every score and payout (inside the `SaveManager` transaction). Returns the number
    /// of rows written.
    pub async fn save(&self, tx: &mut sqlx::Transaction<'_, sqlx::MySql>) -> Result<usize> {
        let (scores, paid) = {
            let store = self.store();
            let scores: Vec<RankScore> = store
                .states
                .values()
                .flat_map(|state| state.scores().cloned())
                .collect();
            let paid: Vec<(u32, i64, i64)> = store
                .paid
                .iter()
                .map(|((rank_id, period_start), paid_at)| (*rank_id, *period_start, *paid_at))
                .collect();
            (scores, paid)
        };
        ranking_persistence::write(tx, &scores, &paid).await
    }

    /// Updates the cached character name (`account`) in every stored score of a renamed
    /// character. The caller owns `SaveManager::transaction_lock`, so the periodic save cannot
    /// write the old name back after this swap.
    pub fn rename_character(&self, character_id: u32, new_name: &str) -> usize {
        let mut store = self.store();
        let Some(state) = store.states.get_mut(&character_id) else {
            return 0;
        };
        state.rename_holder(new_name)
    }

    /// The stored score of a character on a board in a period.
    pub fn score_of(
        &self,
        character_id: u32,
        rank_id: u32,
        period_start: i64,
    ) -> Option<RankScore> {
        self.store()
            .states
            .get(&character_id)?
            .score(rank_id, period_start)
            .cloned()
    }

    /// Whether the rewards of a period were already paid.
    pub fn is_paid(&self, rank_id: u32, period_start: i64) -> bool {
        self.store().paid.contains_key(&(rank_id, period_start))
    }

    fn all_scores(&self) -> Vec<RankScore> {
        self.store()
            .states
            .values()
            .flat_map(|state| state.scores().cloned())
            .collect()
    }

    // -----------------------------------------------------------------------------------------
    // Recording
    // -----------------------------------------------------------------------------------------

    /// Offers one event to every supported board and returns how many stored scores moved.
    ///
    /// `zone_group_id` is the zone group the event happened in (boards are bound to one).
    pub fn record(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        event: RankEvent,
        zone_group_id: u32,
        now: DateTime<Utc>,
    ) -> usize {
        let holder = holder_of(server, player);
        let boards = &server.game_data.systems.social.ranking;
        let mut store = self.store();
        let state = store.states.entry(holder.character_id).or_default();
        let mut changed = 0;
        for board in boards.supported_ranks() {
            let outcome = state.record(board, &holder, event, zone_group_id, now);
            if outcome == RecordOutcome::Changed {
                changed += 1;
                tracing::debug!(
                    rank_id = board.id,
                    character_id = holder.character_id,
                    ?event,
                    "ranking score recorded"
                );
            }
        }
        changed
    }

    // -----------------------------------------------------------------------------------------
    // Requests
    // -----------------------------------------------------------------------------------------

    /// The `SCRankCharacterPacket` answering `CSRankCharacterPacket`: the character's own row on
    /// every supported board.
    ///
    /// `type_id` is `0`: the request carries no value to echo and the client keys the rows by
    /// their own `rank_id`.
    pub fn personal_packet(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        now: DateTime<Utc>,
    ) -> SCRankCharacterPacket {
        let holder = holder_of(server, player);
        let state = self
            .store()
            .states
            .get(&holder.character_id)
            .cloned()
            .unwrap_or_default();
        let boards = &server.game_data.systems.social.ranking;
        SCRankCharacterPacket {
            type_id: 0,
            error: 0,
            ack_time: u64::try_from(now.timestamp()).unwrap_or(0),
            rows: build_personal_rows(boards.supported_ranks(), &state, &holder, now),
        }
    }

    /// `RankingManager.GetTop(rankId, count, nowUtc)`: the board's current period standings
    /// (primary figure descending, secondary descending, earliest update first), best `count`.
    pub fn get_top(
        &self,
        server: &GameServer,
        rank_id: u32,
        count: usize,
        now: DateTime<Utc>,
    ) -> Vec<RankScore> {
        if count == 0 {
            return Vec::new();
        }
        let Some(board) = server.game_data.systems.social.ranking.rank(rank_id) else {
            return Vec::new();
        };
        let Some(period) = board.period_at(now) else {
            return Vec::new();
        };
        let store = self.store();
        ranked_scores(
            board,
            period.start.timestamp(),
            store.states.values().flat_map(RankingState::scores),
        )
        .into_iter()
        .take(count)
        .cloned()
        .collect()
    }

    /// `CSHeroRequestRankDataPacket` / `CSHeroRankingListPacket` answer: resolves the requested
    /// `type` as a supported board id or its authored `rank_kind_id`, takes the current period
    /// standings (top 200), applies the `division` scope slice (when `division` names a scope)
    /// and caps at [`MAX_HERO_RANKING_ROWS`]. Each row carries the board id as both its `type`
    /// and its figures in `score` (`Leadership` and `RankType` stay 0, like the C#).
    pub fn hero_ranking_packet(
        &self,
        server: &GameServer,
        req_type: u32,
        division: u32,
        now: DateTime<Utc>,
    ) -> SCHeroRankingListPacket {
        let boards = &server.game_data.systems.social.ranking;
        let board = boards
            .rank(req_type)
            .filter(|board| board.is_supported())
            .or_else(|| {
                boards
                    .supported_ranks()
                    .find(|rank| u32::try_from(rank.rank_kind_id).ok() == Some(req_type))
            });
        let rows = match board {
            Some(board) => {
                let mut entries = self.get_top(server, board.id, 200, now);
                if let Some(scope) = boards.scope(division) {
                    let skip = usize::try_from(scope.scope_from - 1).unwrap_or(0);
                    let take = usize::try_from(scope.scope_to - scope.scope_from + 1).unwrap_or(0);
                    entries = entries.into_iter().skip(skip).take(take).collect();
                }
                entries
                    .into_iter()
                    .take(MAX_HERO_RANKING_ROWS)
                    .map(|entry| HeroRankingRow {
                        kind: board.id,
                        leadership: 0,
                        score: entry.v1,
                        rank_type: 0,
                    })
                    .collect()
            }
            None => Vec::new(),
        };
        SCHeroRankingListPacket {
            kind: req_type,
            leadership: 0,
            score: 0,
            rows,
        }
    }

    /// The `SCRankSnapshotPacket` answering `CSRankSnapshotPacket` for `rank_id`, `None` for a
    /// board this server does not run.
    pub fn snapshot_packet(
        &self,
        server: &GameServer,
        rank_id: u32,
        now: DateTime<Utc>,
    ) -> Option<SCRankSnapshotPacket> {
        let board = server.game_data.systems.social.ranking.rank(rank_id)?;
        build_snapshot(board, self.all_scores().iter(), now)
    }

    // -----------------------------------------------------------------------------------------
    // Period close
    // -----------------------------------------------------------------------------------------

    /// The closed, unpaid periods of the supported boards at `now`, with their scores.
    fn closed_periods(&self, server: &GameServer, now: DateTime<Utc>) -> Vec<ClosedPeriod> {
        let boards = &server.game_data.systems.social.ranking;
        let store = self.store();
        let mut periods: BTreeMap<(u32, i64), Vec<RankScore>> = BTreeMap::new();
        for score in store.states.values().flat_map(RankingState::scores) {
            if score.period_end > now.timestamp()
                || store
                    .paid
                    .contains_key(&(score.rank_id, score.period_start))
                || !boards.rank(score.rank_id).is_some_and(|b| b.is_supported())
            {
                continue;
            }
            periods
                .entry((score.rank_id, score.period_start))
                .or_default()
                .push(score.clone());
        }
        periods
            .into_iter()
            .map(|((rank_id, period_start), scores)| ClosedPeriod {
                rank_id,
                period_start,
                scores,
            })
            .collect()
    }

    /// Pays every closed, unpaid period once and returns how many letters were sent.
    ///
    /// Each period is claimed (recorded as paid) first, so a failing letter is skipped rather
    /// than retried into a duplicate for the winners that already got theirs.
    pub fn pay_closed(&self, server: &GameServer, now: DateTime<Utc>) -> usize {
        let mut letters = Vec::new();
        for period in self.closed_periods(server, now) {
            let Some(board) = server.game_data.systems.social.ranking.rank(period.rank_id) else {
                continue;
            };
            let mut txn = ItemTxn::begin(server);
            self.store()
                .paid
                .insert((period.rank_id, period.period_start), now.timestamp());
            let ranked = ranked_scores(board, period.period_start, period.scores.iter());
            for (index, score) in ranked.into_iter().enumerate() {
                let place = index + 1;
                let Some(reward) = reward_for_place(server, board, place) else {
                    continue;
                };
                if send_reward(&mut txn, board, score.character_id, place, reward) {
                    letters.push(PaidLetter {
                        rank_id: board.id,
                        character_id: score.character_id,
                    });
                }
            }
            drop(txn);
        }
        // The notice goes out after the operation gate is released.
        for letter in &letters {
            if let Some(player) = server.world.character_by_id(letter.character_id) {
                player.send(SCRankRewardMailPacket {
                    rank_id: letter.rank_id,
                });
            }
        }
        letters.len()
    }

    /// Broadcasts the board alarms the tick from `prev_tick` to `now` crossed, once per
    /// `(board, kind, period)`; returns how many were sent.
    ///
    /// The broadcast runs after the store lock is released. Only boards that author a message
    /// for the kind produce an alarm; the shipped data authors one (board 2, the fishing
    /// contest), and its authored lifetime ended in 2014, so it never fires on that data.
    pub fn send_due_alarms(
        &self,
        server: &GameServer,
        prev_tick: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> usize {
        let boards = &server.game_data.systems.social.ranking;
        let mut due: Vec<(u32, RankAlarmKind)> = Vec::new();
        {
            let mut store = self.store();
            for board in boards.supported_ranks() {
                let kinds = alarms_due(board, prev_tick, now);
                if kinds.is_empty() {
                    continue;
                }
                // `is_supported` already excluded the racing board; an alarm outside every
                // authoring period has no period to key the once-per-period guard on.
                let Some(period) = board.period_at(now) else {
                    continue;
                };
                let period_start = period.start.timestamp();
                for kind in kinds {
                    let key = (board.id, kind);
                    if store.alarms.get(&key) == Some(&period_start) {
                        continue;
                    }
                    store.alarms.insert(key, period_start);
                    due.push((board.id, kind));
                }
            }
        }
        for (rank_id, kind) in &due {
            tracing::debug!(rank_id, kind = ?kind, "ranking alarm");
            server.world.broadcast_to_server(&SCRankAlarmPacket {
                kind: *rank_id,
                rank_alarm_kind: kind.wire(),
            });
        }
        due.len()
    }

    /// Spawns the once-a-minute payout check and alarm clock. The first tick fires at once, which
    /// pays the periods that closed while the server was down; alarms only report a crossing
    /// since the previous tick, so the first one starts at start-up.
    pub fn start_tick(server: &Arc<GameServer>) {
        let weak = Arc::downgrade(server);
        tokio::spawn(async move {
            let mut iv =
                tokio::time::interval(std::time::Duration::from_secs(PAYOUT_INTERVAL_SECS));
            let mut prev_tick = Utc::now();
            loop {
                iv.tick().await;
                let Some(server) = weak.upgrade() else {
                    break;
                };
                let now = Utc::now();
                let paid = server.systems.social.ranking.pay_closed(&server, now);
                if paid > 0 {
                    tracing::info!("Ranking: mailed {paid} period rewards");
                }
                let alarms = server
                    .systems
                    .social
                    .ranking
                    .send_due_alarms(&server, prev_tick, now);
                if alarms > 0 {
                    tracing::info!("Ranking: sent {alarms} board alarms");
                }
                prev_tick = now;
            }
        });
    }
}

/// Who a score is stored and reported under. The game database does not know the login account
/// names, so the row carries the character name where the client shows the account.
fn holder_of(server: &GameServer, player: &PlayerRef) -> RankHolder {
    let c = player.data();
    RankHolder {
        account_id: c.account_id,
        account: c.unit.name.clone(),
        character_id: player.character_id,
        world_id: server.config.id,
    }
}

/// The reward the place falls into: the first `rank_scope_links` band holding it that has a
/// reward. Only an item reward is paid (the shipped table authors no appellation).
fn reward_for_place<'a>(
    server: &'a GameServer,
    board: &RankDefinition,
    place: usize,
) -> Option<&'a RankReward> {
    let place = i32::try_from(place).ok()?;
    server
        .game_data
        .systems
        .social
        .ranking
        .scope_rewards_of(board.id)
        .into_iter()
        .find(|(scope, _)| scope.scope_from <= place && place <= scope.scope_to)
        .and_then(|(_, reward)| reward)
}

/// Builds the reward item and mails it to `character_id`. `false` when the item or the letter
/// could not be made (logged).
fn send_reward(
    txn: &mut ItemTxn<'_>,
    board: &RankDefinition,
    character_id: u32,
    place: usize,
    reward: &RankReward,
) -> bool {
    let server = txn.server;
    if reward.appellation_id != 0 {
        tracing::warn!(
            reward_id = reward.id,
            appellation_id = reward.appellation_id,
            "ranking reward appellations are not granted"
        );
    }
    if reward.item_id == 0 || reward.item_count <= 0 {
        return false;
    }
    let grade = u8::try_from(reward.item_grade_id).unwrap_or(0);
    let Some(item) = server.items.create(
        reward.item_id,
        reward.item_count,
        grade,
        server.config.id,
        &server.game_data.items,
        &server.ids.item,
        Utc::now().timestamp(),
    ) else {
        tracing::warn!(
            reward_id = reward.id,
            item_id = reward.item_id,
            "ranking reward item has no template; not mailed"
        );
        return false;
    };
    let sent = mail::send_system_mail(
        txn,
        mail_type::SYS_EXPRESS,
        REWARD_MAIL_SENDER,
        character_id,
        REWARD_MAIL_TITLE,
        &reward_mail_body(board, place),
        0,
        vec![item],
    );
    if !sent {
        tracing::warn!(
            character_id,
            rank_id = board.id,
            "ranking reward letter could not be sent"
        );
    }
    sent
}

// ---------------------------------------------------------------------------------------------
// C->S
// ---------------------------------------------------------------------------------------------

/// `CSRankSnapshotPacket` (0x130): the board the client has open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CSRankSnapshotPacket(pub CSRankSnapshotRequest);

impl ClientPacket for CSRankSnapshotPacket {
    const NAME: &'static str = "CSRankSnapshotPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        Ok(Self(CSRankSnapshotRequest::read(s)?))
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let Some(player) = &conn.active_char else {
                return Ok(());
            };
            match server
                .systems
                .social
                .ranking
                .snapshot_packet(server, self.0.rank_id, Utc::now())
            {
                Some(packet) => player.send(packet),
                None => tracing::debug!(rank_id = self.0.rank_id, "unknown ranking board"),
            }
            Ok(())
        })
    }
}

/// `CSHeroRequestRankDataPacket` (0x0EF) and `CSHeroRankingListPacket` (0x0F1): the 3.5
/// client's hero-ranking requests, same `type u32, division u32` body and the same
/// `SCHeroRankingListPacket` answer. Without the `ranking` feature or an active character the
/// C# returns without answering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CSHeroRequestRankDataPacket {
    pub kind: u32,
    pub division: u32,
}

impl ClientPacket for CSHeroRequestRankDataPacket {
    const NAME: &'static str = "CSHeroRequestRankDataPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            kind: s.read_u32()?,
            division: s.read_u32()?,
        })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        hero_ranking_request(server, conn, self.kind, self.division);
        Box::pin(async { Ok(()) })
    }
}

/// `CSHeroRankingListPacket` (0x0F1): 3.5 client `sub_3C2F1390` serializes one `u32 type`
/// (unlike `CSHeroRequestRankDataPacket`, whose 1.2-era body carried a second `division`
/// word). The scope is always 0 for this request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CSHeroRankingListPacket {
    pub kind: u32,
}

impl ClientPacket for CSHeroRankingListPacket {
    const NAME: &'static str = "CSHeroRankingListPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            kind: s.read_u32()?,
        })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        hero_ranking_request(server, conn, self.kind, 0);
        Box::pin(async { Ok(()) })
    }
}

fn hero_ranking_request(server: &GameServer, conn: &GameConnection, kind: u32, division: u32) {
    tracing::debug!("HeroRequestRankData, Type: {kind}, Division: {division}");
    if !server.game_data.features.check(Feature::Ranking) {
        return;
    }
    let Some(player) = &conn.active_char else {
        return;
    };
    player.send(server.systems.social.ranking.hero_ranking_packet(
        server,
        kind,
        division,
        Utc::now(),
    ));
}

/// Registers the ranking requests (`CSRankSnapshotPacket` plus the 3.5 hero ranking pair).
pub fn register(reg: &mut PacketRegistry) {
    reg.register::<CSRankSnapshotPacket>(LEVEL_ENCRYPTED, CS_RANK_SNAPSHOT_PACKET_OPCODE);
    reg.register::<CSHeroRequestRankDataPacket>(LEVEL_ENCRYPTED, cs::CSHeroRequestRankDataPacket);
    reg.register::<CSHeroRankingListPacket>(LEVEL_ENCRYPTED, cs::CSHeroRankingListPacket);
}

/// `CSRankCharacterPacket` (0x12f, empty body): answers with the requester's own rows.
pub fn handle_rank_character(server: &GameServer, conn: &GameConnection) {
    let Some(player) = &conn.active_char else {
        return;
    };
    player.send(
        server
            .systems
            .social
            .ranking
            .personal_packet(server, player, Utc::now()),
    );
}
