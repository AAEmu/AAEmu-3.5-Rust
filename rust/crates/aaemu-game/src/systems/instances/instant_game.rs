//! `Core/Managers/InstantGameManager.cs` and `Models/Game/InstantGame/*`: battlefield
//! matchmaking queues, the instant game (arena) instances, teams, kills, scores and results.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::Duration;

use crate::data::world_templates::WorldSpawnPosition;
use crate::packets::world::{
    SCDailyResetInstanceVisitsPacket, SCInstanceVisitCountChangePacket, SCUnitPointsPacket,
    VisitCountItem,
};
use crate::server::GameServer;
use crate::systems::npcs::portal::packets::SCLoadInstancePacket;
use crate::systems::skills::packets::CompressedGamePackets;
use crate::systems::skills::packets_special::{SCCharacterResurrectedPacket, SCTeleportUnitPacket};
use crate::systems::skills::types::SkillCaster;
use crate::systems::social::crime::buff as crime_buff;
use crate::world::{Player, PlayerRef, WorldObject};

use super::data::{
    game_score_event, BattleFieldBuff, Battlefield, GameRuleEvent, GameRuleSet, GameScoreRule,
    Point,
};
use super::events::{CharEvent, Handler};
use super::packets::{
    SCAppliedToInstantGamePacket, SCCancelInstantGamePacket, SCInstantGameAddPointPacket,
    SCInstantGameEndPacket, SCInstantGameInviteTimeoutPacket, SCInstantGameJoinedPacket,
    SCInstantGameKillPacket, SCInstantGameKillstreakPacket, SCInstantGameKillstreakResetPacket,
    SCInstantGameReadyPacket, SCInstantGameRemainTimePacket, SCInstantGameRoundResultPacket,
    SCInstantGameStartPacket, SCInstantGameStatePacket, SCInstantGameUpdateTimePacket,
    SCInviteToInstantGamePacket, SCSkillCooldownResetPacket, TeamMemberWire, TeamResultWire,
    ZoneInstanceId,
};
use super::worlds::{self, send_error};
use crate::systems::skills::packets::SCUnitDeathPacket;

/// `InstantCorps` (as the byte written to the wire).
pub mod corps {
    /// `Invalid = -1` (`(byte)-1`).
    pub const INVALID: u8 = 0xFF;
    pub const CORPS1: u8 = 0;
    pub const CORPS2: u8 = 1;
    pub const ANY: u8 = 2;
}

/// `InstantGameType`.
pub mod game_type {
    pub const DRILL_CAMP: u32 = 7;
    pub const GLADIATOR: u32 = 11;
}

/// `VictoryState`.
pub mod victory_state {
    pub const INVALID: u8 = 0;
    pub const LOSE: u8 = 1;
    pub const WIN: u8 = 2;
    pub const DRAW: u8 = 3;
}

/// `BattlefieldEndingReason.AchievementScore`.
pub const ENDING_ACHIEVEMENT_SCORE: u8 = 8;
pub const ENDING_ACHIEVEMENT_ROUND_WIN_COUNT: u8 = 6;
pub const ENDING_ACHIEVEMENT_ALL_KILL_CORPS: u8 = 9;
/// `BattlefieldEndingReason.AchievementKillCount`.
pub const ENDING_ACHIEVEMENT_KILL_COUNT: u8 = 5;
/// `BattlefieldEndingReason.AchievementKillCorpsHead`.
pub const ENDING_ACHIEVEMENT_KILL_CORPS_HEAD: u8 = 7;
/// `BattlefieldEndingReason.UnearnedWin`.
pub const ENDING_UNEARNED_WIN: u8 = 10;

/// Killstreak choice buffs granted by arena killstreak reward skills (`22331`/`21538`/`22340`).
const KILLSTREAK_CHOICE_BUFFS: [u32; 3] = [6066, 6070, 6075];
/// `BuffConstants.BattlefieldParticipant`.
const BATTLEFIELD_PARTICIPANT: u32 = 6_295;

/// Bits of `InstantGameTeamMember.BonusSet` (the scoreboard medal icons, in the order the
/// 1.2 scoreboard Lua lists them: victory, bravery, destroyer, immortality).
pub mod bonus_set {
    // Bit order from the 1.2 client's bonus-condition mapper: 0 "winner", 1 "no_death",
    // 2 "top_enemy_pc_kill", 3 "top_enemy_non_pc_kill", 4 "loser".
    pub const VICTORY: u32 = 1 << 0;
    pub const NO_DEATH: u32 = 1 << 1;
    pub const TOP_PC_KILL: u32 = 1 << 2;
    pub const TOP_NON_PC_KILL: u32 = 1 << 3;
    pub const LOSER: u32 = 1 << 4;
}

/// `ui_texts` 336: "Failed the level requirements for this arena."
pub const ERROR_LEVEL_REQUIREMENTS: u16 = 336;
/// Retail `ErrorMessageType` constants for arena eligibility (`#141`, `#301`, `#309`).
const ERR_PRISONER_CANNOT_JOIN_BATTLE_FIELD: i16 = 474;
const ERR_CANNOT_USE_PORTAL_IN_TRIAL: i16 = 611;
const ERR_RUNAWAY_CANT_APPLY_BATTLE_FIELD: i16 = 675;
const ERR_INSTANT_GAME_CANNOT_JOIN_BY_BUFF: i16 = 678;
const ERR_INSTANT_GAME_CANNOT_JOIN_BY_NO_SEAMLESS: i16 = 680;
/// Retail `BuffConstants` for arena eligibility (`#301`).
const BUFF_ARENA_DESERTER: u32 = 5529;
const BUFF_IN_BEAUTY_SALON: u32 = 6117;
const TAG_CANNOT_ENTER_ARENA: u32 = 1253;
/// Pre-match countdown advertised in `SCInstantGameStartPacket` (20 s).
const START_COUNTDOWN_MS: i64 = 20_000;

/// Seconds an invitation may go unanswered before it expires. No 1.2 value survives in any
/// source; 60 matches the C# "game expire after 60 seconds" TODO and the Gladiator rule
/// set's `time_unearned_win`.
pub const INVITE_TIMEOUT_SECS: u64 = 60;
/// `BattlefieldEndingReason.TimeoverCompareKillCount` (the only time-over reason the 1.2
/// battlefield Lua names: `BFER_TIMEOVER_COMPARE_KILL_COUNT`).
pub const ENDING_TIMEOVER_COMPARE_KILL_COUNT: u8 = 1;
/// `BattlefieldEndingReason.TimeoverCompareRoundWinCount` (3.5 solo-round timeout).
pub const ENDING_TIMEOVER_COMPARE_ROUND_WIN_COUNT: u8 = 2;
/// `BattlefieldEndingReason.TimeoverDraw` (3.5 solo-round timeout with equal round wins).
pub const ENDING_TIMEOVER_DRAW: u8 = 4;

/// The C# hard-coded 6 s wait before `OnKill` resurrects the victim. Kept as the fallback for
/// a rule set that authors no `time_resurrection_delay` (the 1.2 rows author 15 s, or 5 s for
/// the Gladiator).
const LEGACY_RESURRECTION_DELAY_SECS: u64 = 6;

/// `Character.ResetAllSkillCooldowns`: `playerSkillsTag`.
const PLAYER_SKILLS_TAG: u32 = 378;

/// `Environment.TickCount & int.MaxValue` (milliseconds of a monotonic clock; the C# counts from
/// the machine's boot, here from the first use).
pub fn tick_count() -> u32 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    let start = START.get_or_init(std::time::Instant::now);
    (start.elapsed().as_millis() as u64 & u64::from(i32::MAX as u32)) as u32
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// `Environment.TickCount64`: monotonic milliseconds from process start (no 32-bit wrap).
fn tick_count64() -> i64 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis() as i64
}

/// `PickBuff`'s opening selection gate (C# `_round == 1 && now < _roundOpensAt && !_resultsSent`).
fn pick_buff_window_open(st: &GameState, opening_selection: bool, tick_now: i64) -> bool {
    opening_selection && !st.results_sent && st.round == 1 && tick_now < st.round_opens_at_tick_ms
}

/// `ProcessKill`'s solo-round gate: round active, results not sent, and the round is open
/// (not restoring / still in the opening countdown).
fn solo_round_is_open(st: &GameState, tick_now: i64) -> bool {
    st.round != 0
        && !st.results_sent
        && !st.restoring_round
        && tick_now >= st.round_opens_at_tick_ms
}

/// `ProcessKill`'s solo-round preconditions (without mutating state): used by the death
/// pipeline to skip the normal death wait / penalties for an arena round death.
fn solo_death_allowed(
    st: &GameState,
    solo: bool,
    killer_index: Option<usize>,
    victim_index: Option<usize>,
    same_corps: bool,
    tick_now: i64,
) -> bool {
    solo && killer_index.is_some()
        && victim_index.is_some()
        && !same_corps
        && solo_round_is_open(st, tick_now)
}

/// Solo-round bookkeeping of `ProcessKill`: `++memberKiller.Corps.RoundWins`,
/// `rules.EndsSoloMatch` and the winner state. Returns
/// `(corps1_wins, corps2_wins, round, ends_match)`.
fn record_solo_round_win(
    st: &mut GameState,
    killer_corps: u8,
    rules: &GameRuleSet,
) -> (i32, i32, i32, bool) {
    let won = if killer_corps == corps::CORPS1 {
        st.corps1.round_wins += 1;
        st.corps1.round_wins
    } else {
        st.corps2.round_wins += 1;
        st.corps2.round_wins
    };
    let round = st.round;
    let ends = rules.ends_solo_match(round, won);
    if ends {
        if killer_corps == corps::CORPS1 {
            st.corps1.state = victory_state::WIN;
            st.corps2.state = victory_state::LOSE;
        } else {
            st.corps2.state = victory_state::WIN;
            st.corps1.state = victory_state::LOSE;
        }
    }
    (st.corps1.round_wins, st.corps2.round_wins, round, ends)
}

// ---------------------------------------------------------------------------------------------
// InstantGame
// ---------------------------------------------------------------------------------------------

/// `InstantGameTeamMember`.
#[derive(Debug, Clone)]
pub struct TeamMember {
    pub player: PlayerRef,
    pub score: i32,
    pub bonus: i32,
    pub bonus_set: u32,
    pub killstreak: u16,
    /// Bitmask of enabled `rule_set.killstreak_skills` slots for this life.
    pub killstreak_slots: u32,
    pub kills: u16,
    pub assists: u16,
    pub deaths: u16,
    /// Non-PC kills (server-side only; the wire carries no such count, it only decides the
    /// `bonus_top_enemy_non_pc_kill` medal).
    pub npc_kills: u16,
    /// `Corps` (which result: [`corps::CORPS1`] / [`corps::CORPS2`]).
    pub result: u8,
    /// `HasPickedBuff` (opening buff selection of a solo-round battlefield).
    pub has_picked_buff: bool,
    /// `OpeningSkillOffered` (3.5 opening killstreak skill toggle).
    pub opening_skill_offered: bool,
    /// `OpeningSkillUsedRound`.
    pub opening_skill_used_round: i32,
}

/// `InstantGameTeamResult` (members are indices into the game's member list).
#[derive(Debug, Clone, Default)]
pub struct TeamResult {
    pub state: u8,
    pub faction_id: u32,
    pub round_wins: i32,
    pub members: Vec<usize>,
}

/// The mutable members of an [`InstantGame`].
#[derive(Debug, Default)]
pub struct GameState {
    /// `_players`.
    pub players: Vec<PlayerRef>,
    /// `_corps` (faction id -> players).
    pub corps: Vec<(u32, Vec<PlayerRef>)>,
    /// `_characterCorps`.
    pub character_corps: Vec<(PlayerRef, u8)>,
    /// `_members` (insertion order).
    pub members: Vec<TeamMember>,
    pub corps1: TeamResult,
    pub corps2: TeamResult,
    /// The result (bonuses, honor, rank points) has been awarded; a second `send_result`
    /// re-sends the packet but never pays twice.
    pub results_awarded: bool,
    /// Set once `start_game` has started the match.
    pub started: bool,
    /// `InstantGame._round`: `0` before `Start`, `1` while the opening countdown is running
    /// (solo-round round transitions are not ported yet, see BACKLOG M5.8).
    pub round: i32,
    /// `InstantGame._roundOpensAt` (monotonic ms from [`tick_count`]): the opening countdown
    /// end; the C# compares `Environment.TickCount64` against it.
    pub round_opens_at_tick_ms: i64,
    /// `InstantGame._lastRoundCompletedAt` (monotonic ms from [`tick_count`]).
    pub last_round_completed_at_tick_ms: i64,
    /// `InstantGame._restoringRound`.
    pub restoring_round: bool,
    /// `_openingVisitsRecorded`.
    pub opening_visits_recorded: bool,
    /// `InstantGame._resultsSent`: `Finish` has set the final result latches.
    pub results_sent: bool,
    /// Arena round death packet produced by `on_kill` for the next `do_die_base` broadcast.
    pub pending_arena_death: Option<SCUnitDeathPacket>,
    /// Unix ms at which the 20 s start countdown completes and scoring opens (`#272`).
    pub play_start_ms: i64,
    /// Idempotent completion latch so `finish_game` / `SCInstantGameEndPacket` runs once (`#272`).
    pub finished: bool,
    /// The `qualified_id` of each player's live invitation (a re-invite replaces the value, a
    /// removal drops it). The client echoes it in `CSJoinInstantGame` /
    /// `CSEnteredInstantGameWorld`.
    pub qualified: Vec<(PlayerRef, u64)>,
    /// Per-game invitation counter (see [`InstantGame::next_qualified_id`]).
    pub qualified_counter: u64,
}

impl GameState {
    /// The live invitation's `qualified_id` of a player, if one was sent.
    fn qualified_of(&self, p: &PlayerRef) -> Option<u64> {
        self.qualified
            .iter()
            .find(|(x, _)| Arc::ptr_eq(x, p))
            .map(|(_, id)| *id)
    }

    /// Stores the `qualified_id` of a player's new invitation, replacing an older one.
    fn set_qualified(&mut self, p: &PlayerRef, id: u64) {
        self.qualified.retain(|(x, _)| !Arc::ptr_eq(x, p));
        self.qualified.push((p.clone(), id));
    }

    fn corps_of(&self, p: &PlayerRef) -> Option<u8> {
        self.character_corps
            .iter()
            .find(|(x, _)| Arc::ptr_eq(x, p))
            .map(|(_, c)| *c)
    }

    fn member_index(&self, p: &PlayerRef) -> Option<usize> {
        self.members.iter().position(|m| Arc::ptr_eq(&m.player, p))
    }

    fn result(&self, which: u8) -> &TeamResult {
        if which == corps::CORPS1 {
            &self.corps1
        } else {
            &self.corps2
        }
    }

    fn result_score(&self, which: u8) -> i32 {
        self.result(which)
            .members
            .iter()
            .fold(0i32, |a, i| a.wrapping_add(self.members[*i].score))
    }

    fn result_kills(&self, which: u8) -> i16 {
        self.result(which)
            .members
            .iter()
            .map(|i| i32::from(self.members[*i].kills))
            .sum::<i32>() as i16
    }

    fn result_deaths(&self, which: u8) -> i16 {
        self.result(which)
            .members
            .iter()
            .map(|i| i32::from(self.members[*i].deaths))
            .sum::<i32>() as i16
    }

    /// Removes a player from `members` and both corps lists when departing before match start
    /// (`#276`, `#302`), rebuilding corps member indices safely.
    fn remove_member_before_start(&mut self, p: &PlayerRef) {
        if self.started || self.finished {
            return;
        }
        let Some(idx) = self.member_index(p) else {
            return;
        };
        self.members.remove(idx);
        self.corps1.members.clear();
        self.corps2.members.clear();
        for (i, m) in self.members.iter().enumerate() {
            if m.result == corps::CORPS1 {
                self.corps1.members.push(i);
            } else {
                self.corps2.members.push(i);
            }
        }
    }

    /// The wire form of a team result (`InstantGameTeamResult.Write`).
    pub fn result_wire(&self, which: u8) -> TeamResultWire {
        let r = self.result(which);
        TeamResultWire {
            state: r.state,
            faction_id: r.faction_id,
            members: r
                .members
                .iter()
                .map(|i| {
                    let m = &self.members[*i];
                    let (id, name) = {
                        let c = m.player.data();
                        (c.id, c.unit.name.clone())
                    };
                    TeamMemberWire {
                        character_id: id,
                        name,
                        score: m.score,
                        bonus: m.bonus,
                        bonus_set: m.bonus_set,
                        killstreak: m.killstreak,
                        kills: m.kills,
                        assists: m.assists,
                        deaths: m.deaths,
                    }
                })
                .collect(),
        }
    }
}

#[allow(clippy::too_many_arguments)]
/// `CheckOpeningSkill`: 0 = invalid, 1 = cooldown/used, 2 = success.
fn opening_skill_check(
    st: &GameState,
    player: &PlayerRef,
    solo: bool,
    skill_id: u32,
    tick_now: i64,
    online: bool,
    dead: bool,
    member_index: Option<usize>,
) -> u8 {
    if !solo
        || skill_id == 0
        || st.round == 0
        || st.restoring_round
        || st.results_sent
        || tick_now < st.round_opens_at_tick_ms
        || !online
        || dead
        || st.corps_of(player).is_none()
    {
        return 0;
    }
    let Some(index) = member_index else {
        return 0;
    };
    let used = st.members[index].opening_skill_used_round == st.round;
    let cooled = player
        .data()
        .unit
        .cooldowns
        .cooldowns
        .get(&skill_id)
        .is_some_and(|exp| *exp > now_ms());
    if used || cooled {
        1
    } else {
        2
    }
}

/// `Character.RecordArenaVisit(zone, field, utcNow)`: increments today's `character_arena_visits`
/// row atomically, updates the in-memory visit counts and sends the change / day-reset packets.
pub async fn record_arena_visit(
    server: &GameServer,
    p: &PlayerRef,
    zone: i32,
    field: u32,
    now: chrono::DateTime<chrono::Utc>,
) {
    let day = now.date_naive();
    let day_str = day.format("%Y-%m-%d").to_string();
    let previous = p.data().arena_visit_day;
    if previous.is_some_and(|d| day < d) {
        return;
    }
    let count: i64 = match sqlx::query(
        "INSERT INTO character_arena_visits (character_id, zone_id, battlefield_id, visit_day, visit_count) \
         VALUES (?, ?, ?, ?, 1) \
         ON DUPLICATE KEY UPDATE \
           visit_count = CASE WHEN visit_day < ? THEN 1 WHEN visit_day = ? THEN visit_count + 1 ELSE visit_count END, \
           visit_day = GREATEST(visit_day, ?)",
    )
    .bind(p.character_id)
    .bind(zone)
    .bind(field)
    .bind(&day_str)
    .bind(&day_str)
    .bind(&day_str)
    .bind(&day_str)
    .execute(&server.db)
    .await
    {
        Ok(_) => match sqlx::query_scalar::<_, i64>(
            "SELECT CAST(visit_count AS SIGNED) FROM character_arena_visits \
             WHERE character_id = ? AND zone_id = ? AND battlefield_id = ? AND visit_day = ?",
        )
        .bind(p.character_id)
        .bind(zone)
        .bind(field)
        .bind(&day_str)
        .fetch_one(&server.db)
        .await
        {
            Ok(count) => count,
            Err(e) => {
                tracing::error!(
                    "Cannot record a visit to battlefield {field} for character {}: {e}",
                    p.character_id
                );
                return;
            }
        },
        Err(e) => {
            tracing::error!(
                "Cannot record a visit to battlefield {field} for character {}: {e}",
                p.character_id
            );
            return;
        }
    };
    if count == 0 {
        return;
    }
    let (reset, change) = {
        let mut c = p.data();
        let mut reset = false;
        if c.arena_visit_day.is_none_or(|d| day > d) {
            reset = !c.arena_visits.is_empty();
            c.arena_visits.clear();
            c.arena_visit_day = Some(day);
        }
        if let Some(v) = c
            .arena_visits
            .iter_mut()
            .find(|v| v.zone_id == zone && v.data == field)
        {
            v.count = count as i32;
        } else {
            c.arena_visits.push(crate::models::char_data::ArenaVisit {
                zone_id: zone,
                data: field,
                count: count as i32,
            });
        }
        (
            reset,
            VisitCountItem {
                zone_id: zone,
                data: field,
                count: count as i32,
            },
        )
    };
    if reset {
        p.send(SCDailyResetInstanceVisitsPacket);
    }
    p.send(SCInstanceVisitCountChangePacket { item: change });
}

/// `InstantGame`.
#[derive(Debug)]
pub struct InstantGame {
    pub uid: u64,
    /// `_battlefield`.
    pub battlefield: Battlefield,
    /// `_battlefield.RuleSet`.
    pub rule_set: GameRuleSet,
    /// `_world.Id`.
    pub world_id: u32,
    /// `_zoneInstanceId`.
    pub zone_instance_id: ZoneInstanceId,
    /// The rule set's `game_score_rules` rows (kill / assist score).
    pub score_rules: Vec<GameScoreRule>,
    /// The rule set's `game_rule_events` rows (loaded; no 1.2 server consumer defines them).
    pub rule_events: Vec<GameRuleEvent>,
    /// The battlefield's `battle_field_buffs` rows (granted at match start).
    pub battlefield_buffs: Vec<BattleFieldBuff>,
    st: Mutex<GameState>,
    /// The timed `EndGame` task (`_endGameTokenSource`).
    end_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// Scheduled unearned-win forfeit task when one corps empties out.
    unearned_win_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl InstantGame {
    pub fn st(&self) -> MutexGuard<'_, GameState> {
        self.st
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `BattlefieldId`.
    pub fn battlefield_id(&self) -> u32 {
        self.battlefield.id
    }

    /// `InstantGame.PickBuff(character, buffId, qualifiedId)`: opening buff selection of a
    /// solo-round battlefield, allowed only during the start countdown.
    pub fn pick_buff(
        &self,
        server: &GameServer,
        character: &PlayerRef,
        buff_id: u32,
        qualified_id: u64,
    ) {
        let opening_selection =
            self.rule_set.uses_solo_rounds() && !self.battlefield.pick_buff_ids.is_empty();
        if !opening_selection {
            return;
        }
        let tick_now = tick_count64();
        {
            let st = self.st();
            if st.finished
                || st.results_awarded
                || !st.started
                || !pick_buff_window_open(&st, opening_selection, tick_now)
                || st.qualified_of(character) != Some(qualified_id)
                || st.corps_of(character).is_none()
            {
                return;
            }
            let Some(index) = st.member_index(character) else {
                return;
            };
            if st.members[index].has_picked_buff
                || !self.battlefield.pick_buff_ids.contains(&buff_id)
            {
                return;
            }
        }
        {
            let c = character.data();
            if !c.is_online || c.unit.hp <= 0 {
                return;
            }
        }
        let Some(template) = server.game_data.systems.skills.buff(buff_id).cloned() else {
            return;
        };
        let obj = WorldObject::from(character);
        let mut buff = crate::systems::skills::buffs::new_buff(
            server,
            &template,
            Some(&obj),
            &SkillCaster::Unit(character.obj_id),
            None,
            now_ms(),
        );
        // Removed at match end / leave like every member-scoped match buff.
        buff.session_only = true;
        crate::systems::skills::buffs::add_buff(server, &obj, buff, 0, 0);
        let mut st = self.st();
        if let Some(index) = st.member_index(character) {
            st.members[index].has_picked_buff = true;
        }
    }

    /// Whether `TryHandleRoundDeath` will process this kill as a solo-round death.
    pub fn would_handle_solo_death(&self, killer: &PlayerRef, victim: &PlayerRef) -> bool {
        let st = self.st();
        let kc = st.corps_of(killer);
        let vc = st.corps_of(victim);
        let same = match (kc, vc) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
        solo_death_allowed(
            &st,
            self.rule_set.uses_solo_rounds(),
            st.member_index(killer),
            st.member_index(victim),
            same,
            tick_count64(),
        )
    }

    /// Takes the arena round death packet `on_kill` produced for `victim_obj_id`.
    pub fn take_pending_arena_death(&self, victim_obj_id: u32) -> Option<SCUnitDeathPacket> {
        let mut st = self.st();
        if st
            .pending_arena_death
            .as_ref()
            .is_some_and(|packet| packet.obj_id == victim_obj_id)
        {
            st.pending_arena_death.take()
        } else {
            None
        }
    }

    /// `OpeningSkillId` (`game_rule_sets.killstreak0_id` on solo-round rule sets).
    pub fn opening_skill_id(&self) -> u32 {
        if self.rule_set.uses_solo_rounds() {
            self.rule_set.opening_killstreak_skill_id
        } else {
            0
        }
    }

    /// `CheckOpeningSkill(character)`.
    pub fn check_opening_skill(&self, server: &GameServer, p: &PlayerRef) -> u8 {
        let _ = server;
        let st = self.st();
        let (online, dead) = {
            let c = p.data();
            (c.is_online, c.unit.hp <= 0)
        };
        let index = st.member_index(p);
        opening_skill_check(
            &st,
            p,
            self.rule_set.uses_solo_rounds(),
            self.opening_skill_id(),
            tick_count64(),
            online,
            dead,
            index,
        )
    }

    /// `UseOpeningSkill` gate + mark used: returns false for `InvalidSkill`/`CooldownTime`, marks
    /// `OpeningSkillUsedRound = round`, refreshes the offer and schedules the cooldown refresh.
    pub fn begin_opening_skill(&self, server: &GameServer, p: &PlayerRef) -> bool {
        if self.check_opening_skill(server, p) != 2 {
            return false;
        }
        let skill_id = self.opening_skill_id();
        let marked = {
            let mut st = self.st();
            let Some(index) = st.member_index(p) else {
                return false;
            };
            let round = st.round;
            st.members[index].opening_skill_used_round = round;
            true
        };
        if !marked {
            return false;
        }
        self.update_opening_skill_offer(server, p);
        self.refresh_opening_skill_after_cooldown(server, p, skill_id);
        true
    }

    /// `UpdateOpeningSkillOffer(member)`: sends `SCInstantGameKillstreakPacket(zone, 0, skill, enabled)`
    /// only when the offered state changes.
    pub fn update_opening_skill_offer(&self, server: &GameServer, p: &PlayerRef) {
        let skill_id = self.opening_skill_id();
        if skill_id == 0 {
            return;
        }
        let result = self.check_opening_skill(server, p);
        if result == 0 {
            return;
        }
        let enabled = result == 2;
        let changed = {
            let mut st = self.st();
            let Some(index) = st.member_index(p) else {
                return;
            };
            if st.members[index].opening_skill_offered == enabled {
                false
            } else {
                st.members[index].opening_skill_offered = enabled;
                true
            }
        };
        if changed {
            p.send(SCInstantGameKillstreakPacket {
                zone_instance_id: self.zone_instance_id,
                killstreak: 0,
                skill_id,
                enabled,
            });
        }
    }

    /// `RefreshOpeningSkillAfterCooldown(member)`: re-offers the skill when its cooldown ends.
    fn refresh_opening_skill_after_cooldown(
        &self,
        server: &GameServer,
        p: &PlayerRef,
        skill_id: u32,
    ) {
        let Some(expires_at) = p.data().unit.cooldowns.cooldowns.get(&skill_id).copied() else {
            return;
        };
        let delay = expires_at - now_ms();
        if delay <= 0 {
            return;
        }
        let (Some(arc), Ok(handle)) = (server.self_arc(), tokio::runtime::Handle::try_current())
        else {
            return;
        };
        let p = p.clone();
        handle.spawn(async move {
            tokio::time::sleep(Duration::from_millis(delay as u64)).await;
            if let Some(game) = arc.systems.instances.instant_games.current(&p) {
                game.update_opening_skill_offer(&arc, &p);
            }
        });
    }

    /// `OpenFirstRound`: opening visits for battlefields 7/13 and the opening skill offers.
    pub fn open_first_round(&self, server: &GameServer) {
        let visit_players = {
            let mut st = self.st();
            if st.results_sent {
                return;
            }
            let tracks = self.rule_set.uses_solo_rounds() && matches!(self.battlefield.id, 7 | 13);
            if tracks && !st.opening_visits_recorded && tick_count64() >= st.round_opens_at_tick_ms
            {
                st.opening_visits_recorded = true;
                let online: Vec<PlayerRef> = st
                    .players
                    .iter()
                    .filter(|p| p.data().is_online && st.member_index(p).is_some())
                    .cloned()
                    .collect();
                online
            } else {
                Vec::new()
            }
        };
        if !visit_players.is_empty() {
            if let (Some(arc), Ok(handle)) =
                (server.self_arc(), tokio::runtime::Handle::try_current())
            {
                let zone = self.battlefield.zone_key as i32;
                let field = self.battlefield.id;
                let now = chrono::Utc::now();
                for p in visit_players {
                    let (s, p) = (arc.clone(), p.clone());
                    handle.spawn(async move {
                        record_arena_visit(&s, &p, zone, field, now).await;
                    });
                }
            }
        }
        // Opening doodad phases (`Battlefield.RuleSet.OpeningDoodadPhases`): every doodad of the
        // arena world whose template is listed is moved to the authored phase.
        let phases = server
            .game_data
            .systems
            .instances
            .battlefields
            .opening_doodad_phases(self.rule_set.id)
            .clone();
        if !phases.is_empty() {
            if let Some(world) = server.world.world(self.world_id) {
                for doodad in world.all_doodads() {
                    let (template_id, current) = {
                        let d = doodad.data();
                        (d.template_id, d.func_group_id)
                    };
                    if let Some(&phase) = phases.get(&template_id) {
                        if current != phase as u32 {
                            let _ = crate::systems::npcs::doodad::manager::do_change_phase(
                                server, &world, &doodad, None, phase,
                            );
                        }
                    }
                }
            }
        }
        let skill_id = self.opening_skill_id();
        if skill_id == 0 {
            return;
        }
        let players: Vec<PlayerRef> = self.st().players.clone();
        for p in players {
            self.update_opening_skill_offer(server, &p);
            self.refresh_opening_skill_after_cooldown(server, &p, skill_id);
        }
    }

    /// `IsFull`.
    pub fn is_full(&self) -> bool {
        self.st().players.len() as u64 == u64::from(self.rule_set.corps_size) * 2
    }

    /// `_players.Contains(character)`.
    pub fn has_player(&self, p: &PlayerRef) -> bool {
        self.st().players.iter().any(|x| Arc::ptr_eq(x, p))
    }

    /// `GetCorps()`.
    pub fn get_corps(&self) -> u8 {
        let st = self.st();
        if self.battlefield.id == game_type::GLADIATOR {
            if !st.character_corps.iter().any(|(_, c)| *c == corps::CORPS1) {
                return corps::CORPS1;
            }
            if !st.character_corps.iter().any(|(_, c)| *c == corps::CORPS2) {
                return corps::CORPS2;
            }
            return corps::INVALID;
        }
        let a = st
            .character_corps
            .iter()
            .filter(|(_, c)| *c == corps::CORPS1)
            .count();
        let b = st
            .character_corps
            .iter()
            .filter(|(_, c)| *c == corps::CORPS2)
            .count();
        if b > a {
            corps::CORPS1
        } else {
            corps::CORPS2
        }
    }

    fn spawn_of(&self, which: u8) -> Option<Point> {
        let s = self.battlefield.spawns?;
        if which == corps::CORPS1 {
            s.corps1_spawn
        } else {
            s.corps2_spawn
        }
    }

    /// `BroadcastPacket(packet)` (every player of the game).
    fn broadcast(&self, packet: &dyn crate::net::packet::ServerPacket) {
        let players = self.st().players.clone();
        let mut out = crate::net::connection::Fanout::new(packet);
        for p in players {
            out.send(&p.conn);
        }
    }

    /// The `qualified_id` of one invitation: the game's zone instance, monotonic game uid,
    /// and a per-game counter, so a re-invite (even across a recycled world id) never reuses
    /// a previous value. What the 1.2 client echoes is the value from the invite; no other
    /// meaning is evidenced.
    fn next_qualified_id(&self, st: &mut GameState) -> u64 {
        st.qualified_counter = st.qualified_counter.wrapping_add(1);
        let base = (u64::from(self.zone_instance_id.zone_id) << 32)
            | u64::from(self.zone_instance_id.instance_id);
        base.wrapping_add(self.uid << 16)
            .wrapping_add(st.qualified_counter)
    }
}

/// Validates that a battlefield has a playable rule set and both team spawn points (`#291`).
fn battlefield_is_playable(bf: &Battlefield) -> bool {
    let Some(rs) = bf.rule_set else {
        return false;
    };
    if rs.corps_size == 0 || rs.corps1_faction_id == rs.corps2_faction_id {
        return false;
    }
    bf.spawns
        .is_some_and(|s| s.corps1_spawn.is_some() && s.corps2_spawn.is_some())
}

/// `new InstantGame(battlefield)`: creates the battlefield's world instance (its spawn files
/// load in the background). `None` where the C# constructor throws (no rule set, no world for
/// the zone key, both corps the same faction).
pub fn create_game(server: &GameServer, battlefield: &Battlefield) -> Option<Arc<InstantGame>> {
    let Some(rule_set) = battlefield.rule_set else {
        tracing::error!(
            "InstantGame: battlefield {} has no rule set",
            battlefield.id
        );
        return None;
    };
    if !battlefield_is_playable(battlefield) {
        tracing::error!(
            "InstantGame: battlefield {} has invalid rule set or missing team spawns",
            battlefield.id
        );
        return None;
    }
    let Some(template) = server
        .game_data
        .worlds
        .get_world_template_by_zone_key(battlefield.zone_key)
    else {
        tracing::error!(
            "GetWorldByZone(): No world template defined for ZoneId {}",
            battlefield.zone_key
        );
        return None;
    };
    let world = match worlds::create_world_instance(server, template, 0, false, 0, None) {
        Ok(w) => w,
        Err(e) => {
            tracing::error!("InstantGame: CreateWorldInstance failed: {e}");
            return None;
        }
    };
    if let Some(s) = server.self_arc() {
        let w = world.clone();
        tokio::spawn(async move { worlds::load_spawns(&s, &w).await });
    }
    let battlefields = &server.game_data.systems.instances.battlefields;
    let rule_set_id = rule_set.id;
    let game = Arc::new(InstantGame {
        uid: server.systems.instances.next_uid(),
        battlefield: battlefield.clone(),
        rule_set,
        world_id: world.id,
        zone_instance_id: ZoneInstanceId {
            zone_id: battlefield.zone_key,
            instance_id: world.id,
        },
        score_rules: battlefields.score_rules(rule_set_id).to_vec(),
        rule_events: battlefields.rule_events(rule_set_id).to_vec(),
        battlefield_buffs: battlefields.battlefield_buffs(battlefield.id).to_vec(),
        st: Mutex::new(GameState {
            corps: vec![
                (rule_set.corps1_faction_id, Vec::new()),
                (rule_set.corps2_faction_id, Vec::new()),
            ],
            corps1: TeamResult {
                state: victory_state::LOSE,
                faction_id: rule_set.corps1_faction_id,
                round_wins: 0,
                members: Vec::new(),
            },
            corps2: TeamResult {
                state: victory_state::LOSE,
                faction_id: rule_set.corps2_faction_id,
                round_wins: 0,
                members: Vec::new(),
            },
            ..GameState::default()
        }),
        end_task: Mutex::new(None),
        unearned_win_task: Mutex::new(None),
    });
    Some(game)
}

/// `AddPlayer(character, corps)`: the player joins a corps and is invited.
pub fn add_player(server: &GameServer, game: &Arc<InstantGame>, p: &PlayerRef, corps: u8) {
    if game.has_player(p) {
        // Player already exists in game, remove for correction
        remove_player(server, game, p);
    }
    let qualified_id;
    {
        let mut st = game.st();
        st.players.push(p.clone());
        let faction = if corps == corps::CORPS1 {
            game.rule_set.corps1_faction_id
        } else {
            game.rule_set.corps2_faction_id
        };
        if let Some((_, list)) = st.corps.iter_mut().find(|(f, _)| *f == faction) {
            list.push(p.clone());
        }
        st.character_corps.push((p.clone(), corps));
        qualified_id = game.next_qualified_id(&mut st);
        st.set_qualified(p, qualified_id);
    }
    p.send(SCInviteToInstantGamePacket {
        zone_instance_id: game.zone_instance_id,
        ruleset_id: game.rule_set.id,
        corps,
        qualified_id,
    });
    server
        .systems
        .instances
        .instant_games
        .set_current(p, Some(game.clone()));
    // An unanswered invitation expires (previously the player stayed invited forever and
    // the game could never fill its roster).
    if let Some(s) = server.self_arc() {
        let g = game.clone();
        let pl = p.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(INVITE_TIMEOUT_SECS)).await;
            expire_invite(&s, &g, &pl, qualified_id);
        });
    }
}

/// Drops a still-unanswered invitation: the timeout packet first, then the normal
/// withdrawal (which clears the queue UI and requeues the game).
fn expire_invite(server: &GameServer, game: &Arc<InstantGame>, p: &PlayerRef, qualified_id: u64) {
    let mgr = &server.systems.instances.instant_games;
    match mgr.current(p) {
        Some(cur) if Arc::ptr_eq(&cur, game) => {}
        _ => return,
    }
    // An older invitation's timer must not withdraw a newer invitation of the same game.
    let invited = game.st().qualified_of(p);
    if invited != Some(qualified_id) {
        return;
    }
    if !game.has_player(p) || game.st().member_index(p).is_some() {
        return;
    }
    let Some(assigned) = game.st().corps_of(p) else {
        return;
    };
    p.send(SCInstantGameInviteTimeoutPacket {
        zone_instance_id: game.zone_instance_id,
        ruleset_id: game.rule_set.id,
        corps: assigned,
    });
    // Mirror a decline without the Cancel clear: the 1.2 client's timeout handler returns
    // it to applied/queued (state 2), so the player goes straight back into the queue.
    withdraw_inner(server, p, false);
    apply_to_battlefield(server, game.battlefield.id, corps::ANY, p);
}

/// `RemovePlayer(character)`.
pub fn remove_player(server: &GameServer, game: &Arc<InstantGame>, p: &PlayerRef) -> bool {
    {
        let mut st = game.st();
        let Some(i) = st.players.iter().position(|x| Arc::ptr_eq(x, p)) else {
            return false;
        };
        st.players.remove(i);
        for (_, list) in &mut st.corps {
            list.retain(|x| !Arc::ptr_eq(x, p));
        }
        st.character_corps.retain(|(x, _)| !Arc::ptr_eq(x, p));
        st.qualified.retain(|(x, _)| !Arc::ptr_eq(x, p));
    }
    server.systems.instances.instant_games.set_current(p, None);
    // `character.Events.OnKill -= handler`: every removal path unbinds here (leave, decline
    // and the re-invite inside `add_player`), so a game never leaves a subscription behind.
    server
        .systems
        .instances
        .events
        .characters
        .unsubscribe(p, CharEvent::Kill, game.uid);
    true
}

/// `PlayerInviteResponse(character, joins, qualifierId)`.
pub fn player_invite_response(server: &GameServer, p: &PlayerRef, join: bool, qualified_id: u64) {
    let Some(game) = server.systems.instances.instant_games.current(p) else {
        return;
    };
    // The client echoes the invitation's id: a different value is a stale response (the
    // invitation was replaced by a re-invite or expired) and must not move the player.
    let invited = game.st().qualified_of(p);
    if invited != Some(qualified_id) {
        tracing::debug!(
            "InstantGame: ignoring a stale qualified id {qualified_id} from {} (game {})",
            p.data().unit.name,
            game.uid
        );
        return;
    }
    if !join {
        // Next room: leave this invitation and re-queue with declined room excluded (`#342`).
        withdraw_inner(server, p, false);
        apply_to_battlefield_inner(server, game.battlefield.id, corps::ANY, p, Some(game.uid));
        return;
    }
    // Re-validate full retail eligibility and court/trial ownership on accept (`#301`, `#309`).
    if !player_can_enter_inner(server, p, true)
        || (game.rule_set.level_min > 0 && u32::from(p.data().unit.level) < game.rule_set.level_min)
    {
        cancel_admissions(server, p);
        return;
    }
    let Some(c) = game.st().corps_of(p) else {
        // `_characterCorps[character]`: KeyNotFoundException in C#.
        return;
    };
    let Some(spawn) = game.spawn_of(c) else {
        tracing::error!(
            "InstantGame: battlefield {} has no spawns",
            game.battlefield.id
        );
        return;
    };
    move_character_to_world(
        server,
        &game,
        p,
        game.battlefield.zone_key,
        spawn.x,
        spawn.y,
        spawn.z,
    );
}

/// `MoveCharacterToWorld(character, zoneId, x, y, z)`.
fn move_character_to_world(
    server: &GameServer,
    game: &InstantGame,
    p: &PlayerRef,
    zone_id: u32,
    x: f32,
    y: f32,
    z: f32,
) {
    crate::systems::skills::glider::end_flight(server, &WorldObject::from(p));
    p.data().set_disabled_set_position(true);
    // Always refresh `main_world_position` when leaving the default world (`#307`).
    worlds::ensure_main_world_position(server, p);
    let wsp = WorldSpawnPosition {
        world_id: 0,
        zone_id,
        x,
        y,
        z,
        ..WorldSpawnPosition::default()
    };
    worlds::apply_world_spawn_position(server, p, &wsp, game.world_id);
    p.send(SCLoadInstancePacket {
        instance_id: game.world_id,
        zone_id,
        x,
        y,
        z,
        ang_x: 0.0,
        ang_y: 0.0,
        ang_z: 0.0,
    });
}

/// `OnEnterWorld(character, qualifierId)` (`CSEnteredInstantGameWorldPacket`).
pub fn on_enter_world(server: &GameServer, p: &PlayerRef, qualified_id: u64) {
    let Some(game) = server.systems.instances.instant_games.current(p) else {
        return;
    };
    let invited = game.st().qualified_of(p);
    if invited != Some(qualified_id) {
        tracing::debug!(
            "InstantGame: ignoring a stale qualified id {qualified_id} from {} (game {})",
            p.data().unit.name,
            game.uid
        );
        return;
    }
    if p.data().unit.transform.instance_id != game.world_id {
        return;
    }
    if game.st().member_index(p).is_some() {
        return;
    }
    let Some(c) = game.st().corps_of(p) else {
        return;
    };
    p.send(SCInstantGameJoinedPacket {
        zone_instance_id: game.zone_instance_id,
        corps: c,
        rule_set: game.rule_set,
    });
    let faction = if c == corps::CORPS1 {
        game.rule_set.corps1_faction_id
    } else {
        game.rule_set.corps2_faction_id
    };
    set_character_faction(server, p, faction);
    let start = {
        let mut st = game.st();
        if st.member_index(p).is_some() {
            // `_members.Add`: ArgumentException in C# (entered twice).
            return;
        }
        let which = if c == corps::CORPS1 {
            corps::CORPS1
        } else {
            corps::CORPS2
        };
        st.members.push(TeamMember {
            player: p.clone(),
            score: 0,
            bonus: 0,
            bonus_set: 0,
            killstreak: 0,
            killstreak_slots: 0,
            kills: 0,
            assists: 0,
            deaths: 0,
            npc_kills: 0,
            result: which,
            has_picked_buff: false,
            opening_skill_offered: false,
            opening_skill_used_round: 0,
        });
        let idx = st.members.len() - 1;
        if which == corps::CORPS1 {
            st.corps1.members.push(idx);
        } else {
            st.corps2.members.push(idx);
        }
        // The C# TODO asked for a game expiry when too few players are present. No shipped
        // rule set carries a start timeout (`game_rule_sets` has no such column), so none is
        // invented: only the per-invite `INVITE_TIMEOUT_SECS` expires anything (PORTING.md).
        st.members.len() as u64 == u64::from(game.rule_set.corps_size) * 2
    };
    server.systems.instances.events.characters.subscribe(
        p,
        CharEvent::Kill,
        Handler::Game(game.clone()),
    );
    if start {
        start_game(server, &game);
    }
}

/// `Start()`: the start packet, the 3 s player reset and the timed `EndGame`.
pub fn start_game(server: &GameServer, game: &Arc<InstantGame>) {
    {
        let mut st = game.st();
        if st.started || st.finished {
            return;
        }
        st.started = true;
        st.round = 1;
        st.play_start_ms = now_ms() + START_COUNTDOWN_MS;
        st.round_opens_at_tick_ms = tick_count64().wrapping_add(START_COUNTDOWN_MS);
    }
    let now = tick_count();
    let start = now.wrapping_add(START_COUNTDOWN_MS as u32);
    game.broadcast(&SCInstantGameReadyPacket {
        zone_instance_id: game.zone_instance_id,
    });
    if game.opening_skill_id() != 0
        || (game.rule_set.uses_solo_rounds() && matches!(game.battlefield.id, 7 | 13))
        || !server
            .game_data
            .systems
            .instances
            .battlefields
            .opening_doodad_phases(game.rule_set.id)
            .is_empty()
    {
        let Some(open_server) = server.self_arc() else {
            return;
        };
        let (s, g) = (open_server, game.clone());
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(START_COUNTDOWN_MS as u64)).await;
            if g.st().finished {
                return;
            }
            g.open_first_round(&s);
        });
    }
    let Some(s) = server.self_arc() else {
        return;
    };
    let opening_selection =
        game.rule_set.uses_solo_rounds() && !game.battlefield.pick_buff_ids.is_empty();
    if opening_selection {
        // `Start` with `HasOpeningBuffSelection`: reset immediately and grant the participant buff;
        // the opening pick buffs are then chosen during the countdown.
        let players: Vec<PlayerRef> = game
            .st()
            .character_corps
            .iter()
            .map(|(p, _)| p.clone())
            .collect();
        for p in players {
            if !p.data().is_online {
                continue;
            }
            reset_player(server, game, &p);
            if game.st().member_index(&p).is_some() {
                apply_participant_buff(server, &p);
            }
        }
    }
    game.broadcast(&SCInstantGameStartPacket {
        zone_instance_id: game.zone_instance_id,
        start,
        now,
    });
    if !opening_selection {
        let (s, g) = (s.clone(), game.clone());
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(3)).await;
            if g.st().finished {
                return;
            }
            let players: Vec<PlayerRef> = g
                .st()
                .character_corps
                .iter()
                .map(|(p, _)| p.clone())
                .collect();
            for p in players {
                reset_player(&s, &g, &p);
            }
        });
    }
    let g = game.clone();
    let playing = Duration::from_millis(
        u64::try_from(
            i64::from(game.rule_set.time_playing)
                .saturating_mul(60 * 1000)
                .saturating_add(START_COUNTDOWN_MS),
        )
        .unwrap_or(0),
    );
    let handle = tokio::spawn(async move {
        tokio::time::sleep(playing).await;
        end_game(&s, &g).await;
    });
    *game
        .end_task
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(handle);
}

/// Full HP / MP (broadcast), `Buffs.RemoveAllEffects()`, the battlefield's authored buffs,
/// `ResetAllSkillCooldowns(false)`.
pub(crate) fn reset_player(server: &GameServer, game: &InstantGame, p: &PlayerRef) {
    let (hp, mp, high_ability_rsc) = {
        let mut c = p.data();
        c.unit.hp = c.unit.max_hp;
        c.unit.mp = c.unit.max_mp;
        (c.unit.hp, c.unit.mp, c.unit.high_ability_rsc)
    };
    let obj = WorldObject::from(p);
    crate::systems::skills::broadcast(
        server,
        &obj,
        &SCUnitPointsPacket {
            obj_id: p.obj_id,
            hp,
            mp,
            high_ability_rsc,
        },
        true,
    );
    crate::systems::skills::buffs::remove_all_effects(server, &obj);
    crate::systems::dispatch_buff_events(server, &obj);
    apply_battlefield_buffs(server, game, p);
    reset_all_skill_cooldowns(server, p, false);
}

/// Grants the battlefield's `battle_field_buffs` rows at match start (after the reset, which
/// removes every buff). The row's `value` is the buff's initial charge (the 3.0 successor
/// `battle_field_honor_buffs.basic_value` carries the same figures).
fn apply_battlefield_buffs(server: &GameServer, game: &InstantGame, p: &PlayerRef) {
    if game.battlefield_buffs.is_empty() {
        return;
    }
    let obj = WorldObject::from(p);
    for row in &game.battlefield_buffs {
        let Some(template) = server.game_data.systems.skills.buff(row.buff_id).cloned() else {
            tracing::error!("AddBuff: unknown buff {}", row.buff_id);
            continue;
        };
        let mut buff = crate::systems::skills::buffs::new_buff(
            server,
            &template,
            Some(&obj),
            &SkillCaster::Unit(obj.obj_id()),
            None,
            now_ms(),
        );
        buff.charge = row.value;
        // Granted for the match only: the autosave and a logout to the character select must
        // never persist it (buffs 6266 / 8000007 have save rule 1 and a duration).
        buff.session_only = true;
        crate::systems::skills::buffs::add_buff(server, &obj, buff, 0, 0);
    }
}

/// `BuffConstants.BattlefieldParticipant` (6295): granted by `ResetPlayersForStart` on a
/// solo-round battlefield with opening buff selection.
fn apply_participant_buff(server: &GameServer, p: &PlayerRef) {
    let Some(template) = server
        .game_data
        .systems
        .skills
        .buff(BATTLEFIELD_PARTICIPANT)
        .cloned()
    else {
        return;
    };
    let obj = WorldObject::from(p);
    let mut buff = crate::systems::skills::buffs::new_buff(
        server,
        &template,
        Some(&obj),
        &SkillCaster::Unit(obj.obj_id()),
        None,
        now_ms(),
    );
    buff.session_only = true;
    crate::systems::skills::buffs::add_buff(server, &obj, buff, 0, 0);
}

/// Removes the buffs this battlefield granted (leave / disconnect), so they are never saved
/// with the character (`save_rule_id` of buffs 7006-7062 is 1 and their duration is 0).
fn remove_battlefield_buffs(server: &GameServer, game: &InstantGame, p: &PlayerRef) {
    let obj = WorldObject::from(p);
    for row in &game.battlefield_buffs {
        crate::systems::skills::buffs::remove_buff(server, &obj, row.buff_id);
    }
    for buff_id in KILLSTREAK_CHOICE_BUFFS {
        crate::systems::skills::buffs::remove_buff(server, &obj, buff_id);
    }
    for &buff_id in &game.battlefield.pick_buff_ids {
        crate::systems::skills::buffs::remove_buff(server, &obj, buff_id);
    }
    crate::systems::skills::buffs::remove_buff(server, &obj, BATTLEFIELD_PARTICIPANT);
}

/// Clears a member's active killstreak skill slots and choice buffs (on death / leave / disconnect).
fn clear_killstreak_rewards(server: &GameServer, game: &InstantGame, p: &PlayerRef) {
    let mut slots = {
        let mut st = game.st();
        let Some(idx) = st.member_index(p) else {
            return;
        };
        std::mem::take(&mut st.members[idx].killstreak_slots)
    };
    while slots != 0 {
        let slot = slots.trailing_zeros() as usize;
        slots &= !(1 << slot);
        if let Some(&skill_id) = game.rule_set.killstreak_skills.get(slot) {
            if skill_id != 0 {
                p.send(SCInstantGameKillstreakPacket {
                    zone_instance_id: game.zone_instance_id,
                    killstreak: slot as i8,
                    skill_id,
                    enabled: false,
                });
            }
        }
    }
    let obj = WorldObject::from(p);
    for buff_id in KILLSTREAK_CHOICE_BUFFS {
        crate::systems::skills::buffs::remove_buff(server, &obj, buff_id);
    }
}

/// Suppresses open-world temple / grace resurrection while inside a running arena instance:
/// dead arena participants respawn via the battlefield resurrection timer.
pub fn handle_resurrection_request(server: &GameServer, p: &PlayerRef) -> bool {
    let Some(game) = server.systems.instances.instant_games.current(p) else {
        return false;
    };
    p.data().unit.transform.instance_id == game.world_id && game.st().member_index(p).is_some()
}

/// Resolves the player owner of a kill inside an instance (character, pet/mate, summon, or slave).
pub(super) fn combat_owner_player(
    server: &GameServer,
    killer: &WorldObject,
    instance_id: u32,
) -> Option<PlayerRef> {
    if let WorldObject::Player(p) = killer {
        return Some(p.clone());
    }
    let player = match killer {
        WorldObject::Mate(m) => {
            let owner = m.data().owner_obj_id;
            server.world.character_by_obj_id(owner)
        }
        WorldObject::Npc(n) => {
            let (summoner, owner_char) = {
                let d = n.data();
                (d.summoner_obj_id, d.unit.owner_id)
            };
            (summoner != 0)
                .then(|| server.world.character_by_obj_id(summoner))
                .flatten()
                .or_else(|| {
                    (owner_char != 0)
                        .then(|| server.world.character_by_id(owner_char))
                        .flatten()
                })
        }
        WorldObject::Slave(_) | WorldObject::Gimmick(_) => {
            crate::systems::skills::relation::owner_character(server, killer)
        }
        _ => None,
    }?;
    let in_instance = player.data().unit.transform.instance_id == instance_id;
    in_instance.then_some(player)
}

/// Abandons an emptied arena room or returns a pre-start room with a vacancy to `queue_list`
/// (`#270`, `#276`, `#302`).
fn refill_or_abandon_game(server: &GameServer, game: &Arc<InstantGame>) {
    let (started, finished, empty) = {
        let st = game.st();
        (st.started, st.finished, st.players.is_empty())
    };
    if empty && !finished {
        destroy_game(server, game);
        return;
    }
    if !started && !finished {
        let mgr = &server.systems.instances.instant_games;
        let mut st = mgr.lock();
        if st.games.iter().any(|g| Arc::ptr_eq(g, game))
            && !st.queue_list.iter().any(|g| Arc::ptr_eq(g, game))
        {
            st.queue_list.push(game.clone());
        }
    }
}

/// Cancels every pending queue application or pre-start/invited arena admission for `p`
/// (`#141`, `#301`, `#309`).
pub fn cancel_admissions(server: &GameServer, p: &PlayerRef) {
    let mut affected_battlefields = Vec::new();
    {
        let mgr = &server.systems.instances.instant_games;
        let mut st = mgr.lock();
        for (bf_id, applicants) in st.queue.iter_mut() {
            let before = applicants.len();
            applicants.retain(|a| !Arc::ptr_eq(&a.player, p));
            if applicants.len() != before {
                affected_battlefields.push(*bf_id);
            }
        }
    }
    for bf_id in affected_battlefields {
        broadcast_battlefield_state(server, bf_id);
    }
    if let Some(game) = server.systems.instances.instant_games.current(p) {
        remove_battlefield_buffs(server, &game, p);
        clear_killstreak_rewards(server, &game, p);
        let started = game.st().started;
        if !started {
            game.st().remove_member_before_start(p);
        }
        remove_player(server, &game, p);
        if started {
            check_unearned_win(server, &game);
        }
        refill_or_abandon_game(server, &game);
    }
}

/// A disconnect while queued or in an instant game: drop battlefield buffs, clear queue/game
/// membership so lobbies and active matches do not stall, and trigger unearned win if a corps
/// empties out. The faction is restored by `world::session::save_and_remove_from_world`.
pub fn on_disconnect(server: &GameServer, p: &PlayerRef) {
    if let Some(game) = server.systems.instances.instant_games.current(p) {
        remove_battlefield_buffs(server, &game, p);
        clear_killstreak_rewards(server, &game, p);
        let started = game.st().started;
        if started {
            remove_player(server, &game, p);
            check_unearned_win(server, &game);
            refill_or_abandon_game(server, &game);
        } else {
            game.st().remove_member_before_start(p);
            withdraw_inner(server, p, false);
        }
    } else {
        withdraw_inner(server, p, false);
    }
}

fn cancel_unearned_win(game: &InstantGame) {
    if let Some(task) = game
        .unearned_win_task
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
    {
        task.abort();
    }
}

/// Schedules or cancels an unearned-win forfeit when one corps has no remaining participants.
fn check_unearned_win(server: &GameServer, game: &Arc<InstantGame>) {
    let secs = game.rule_set.time_unearned_win;
    if secs <= 0 {
        return;
    }
    let winning_corps = {
        let st = game.st();
        if !st.started || st.results_awarded {
            None
        } else {
            let c1 = st
                .character_corps
                .iter()
                .filter(|(_, c)| *c == corps::CORPS1)
                .count();
            let c2 = st
                .character_corps
                .iter()
                .filter(|(_, c)| *c == corps::CORPS2)
                .count();
            match (c1 > 0, c2 > 0) {
                (true, false) => Some(corps::CORPS1),
                (false, true) => Some(corps::CORPS2),
                _ => None,
            }
        }
    };
    let Some(winner) = winning_corps else {
        cancel_unearned_win(game);
        return;
    };
    let Some(s) = server.self_arc() else {
        return;
    };
    let mut slot = game
        .unearned_win_task
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if slot.is_some() {
        return;
    }
    let remain_ms = u32::try_from(secs).unwrap_or(0).saturating_mul(1000);
    // Notify remaining participants of the active default-win forfeit countdown (`#292`).
    game.broadcast(&SCInstantGameRemainTimePacket {
        remain_time: remain_ms,
    });
    let g = game.clone();
    let delay = Duration::from_secs(u64::try_from(secs).unwrap_or(0));
    *slot = Some(tokio::spawn(async move {
        tokio::time::sleep(delay).await;
        let should_finish = {
            let mut st = g.st();
            if !st.started || st.results_awarded {
                false
            } else {
                let c1 = st
                    .character_corps
                    .iter()
                    .filter(|(_, c)| *c == corps::CORPS1)
                    .count();
                let c2 = st
                    .character_corps
                    .iter()
                    .filter(|(_, c)| *c == corps::CORPS2)
                    .count();
                let still_unearned = match winner {
                    corps::CORPS1 => c1 > 0 && c2 == 0,
                    _ => c2 > 0 && c1 == 0,
                };
                if still_unearned {
                    if winner == corps::CORPS1 {
                        st.corps1.state = victory_state::WIN;
                        st.corps2.state = victory_state::LOSE;
                    } else {
                        st.corps1.state = victory_state::LOSE;
                        st.corps2.state = victory_state::WIN;
                    }
                    true
                } else {
                    false
                }
            }
        };
        if should_finish {
            finish_game(&s, &g, ENDING_UNEARNED_WIN);
        }
    }));
}

/// `Character.ResetAllSkillCooldowns(triggerGcd)`: one `SCSkillCooldownResetPacket` per skill
/// tagged `playerSkillsTag` (378), compressed.
pub fn reset_all_skill_cooldowns(server: &GameServer, p: &PlayerRef, trigger_gcd: bool) {
    let mut packets = CompressedGamePackets::new();
    {
        // The C# kept cooldowns in memory only, so its reset could rely on the client packet.
        // The port persists them, so the server records must be cleared too or a relog would
        // restore a cooldown the battlefield reset removed. A skill's shared cooldown tag is
        // persisted as well, so it is cleared with the skill (it would otherwise keep refusing
        // the tagged skills the reset packet showed as ready).
        let skills = &server.game_data.systems.skills;
        let mut c = p.data();
        for skill_id in skills.skills_by_tag(PLAYER_SKILLS_TAG) {
            let tag = skills
                .skill(*skill_id)
                .map_or(0, |s| s.cooldown_tag_id.max(0) as u32);
            c.unit.cooldowns.remove_skill_cooldown(*skill_id, tag);
            packets.add(&SCSkillCooldownResetPacket {
                obj_id: p.obj_id,
                skill_id: *skill_id,
                tag_id: 0,
                gcd: trigger_gcd,
                rstc: false,
                rtsc: false,
                rtstc: false,
            });
        }
    }
    p.send(packets);
}

/// `EndGame()`: the result, then after `TimeEnding` minutes the game is destroyed.
///
/// Deviation: the C# timed path sent both corps as `Lose` with reason `AchievementScore`
/// even when nobody reached the victory score (every Drill Camp game, whose rule set has
/// `victory_score = 0`). The timed result now decides win / lose / draw by kill count
/// (score breaks a kill tie) with `TimeoverCompareKillCount`.
pub async fn end_game(server: &Arc<GameServer>, game: &Arc<InstantGame>) {
    finish_timeover(server, game);
    let ending = Duration::from_millis(
        u64::try_from(i64::from(game.rule_set.time_ending) * 60 * 1000).unwrap_or(0),
    );
    tokio::time::sleep(ending).await;
    destroy_game(server, game);
}

/// The timed end of a game: on a 3.5 solo-round battlefield the round-win counts decide the
/// winner (`TimeoverCompareRoundWinCount`, or `TimeoverDraw` when tied); otherwise the winner is
/// decided by kill count (score breaks a kill tie, equal score is a draw —
/// `TimeoverCompareKillCount`). Then the result is sent.
pub fn finish_timeover(server: &GameServer, game: &Arc<InstantGame>) {
    let reason = {
        let mut st = game.st();
        if game.rule_set.uses_solo_rounds() {
            let (r1, r2) = (st.corps1.round_wins, st.corps2.round_wins);
            if r1 == r2 {
                st.corps1.state = victory_state::DRAW;
                st.corps2.state = victory_state::DRAW;
                ENDING_TIMEOVER_DRAW
            } else {
                if r1 > r2 {
                    st.corps1.state = victory_state::WIN;
                } else {
                    st.corps2.state = victory_state::WIN;
                }
                ENDING_TIMEOVER_COMPARE_ROUND_WIN_COUNT
            }
        } else {
            if st.corps1.state != victory_state::WIN && st.corps2.state != victory_state::WIN {
                let k1 = st.result_kills(corps::CORPS1);
                let k2 = st.result_kills(corps::CORPS2);
                let s1 = st.result_score(corps::CORPS1);
                let s2 = st.result_score(corps::CORPS2);
                let (c1, c2) = if (k1, s1) > (k2, s2) {
                    (victory_state::WIN, victory_state::LOSE)
                } else if (k2, s2) > (k1, s1) {
                    (victory_state::LOSE, victory_state::WIN)
                } else {
                    (victory_state::DRAW, victory_state::DRAW)
                };
                st.corps1.state = c1;
                st.corps2.state = c2;
            }
            ENDING_TIMEOVER_COMPARE_KILL_COUNT
        }
    };
    send_result(server, game, reason);
}
/// One member's end-of-match award, computed under the game lock by [`award_results`] and
/// paid out by [`send_result`] after the lock is released.
struct MemberAward {
    player: PlayerRef,
    honor: i32,
    rank_points: i32,
    rank_wins: i32,
}

/// Fills every member's `bonus` / `bonus_set` from the rule set's `bonus_*` columns and
/// returns what each member is owed (honor + arena ranking). Runs once per game.
///
/// Bonuses (all C# versions left them at zero, so the scoreboard medal column was always
/// empty): the winning corps gets `bonus_winner`, the losing one `bonus_loser`, a member
/// with no deaths gets `bonus_no_death`, and the top PC / non-PC killers (ties share) get
/// `bonus_top_enemy_pc_kill` / `bonus_top_enemy_non_pc_kill`. The sum is the honor credited.
fn award_results(game: &InstantGame) -> Vec<MemberAward> {
    let mut st = game.st();
    if st.results_awarded {
        return Vec::new();
    }
    st.results_awarded = true;
    let r = &game.rule_set;
    let state1 = st.corps1.state;
    let state2 = st.corps2.state;
    let max_kills = st.members.iter().map(|m| m.kills).max().unwrap_or(0);
    let max_npc_kills = st.members.iter().map(|m| m.npc_kills).max().unwrap_or(0);
    let mut awards = Vec::with_capacity(st.members.len());
    for m in &mut st.members {
        let state = if m.result == corps::CORPS1 {
            state1
        } else {
            state2
        };
        let (mut bonus, mut set, rank_points, rank_wins) = match state {
            victory_state::WIN => (r.bonus_winner, bonus_set::VICTORY, r.rank_win_point, 1),
            victory_state::LOSE => (r.bonus_loser, bonus_set::LOSER, r.rank_lose_point, 0),
            victory_state::DRAW => (r.bonus_loser, 0, r.rank_draw_point, 0),
            _ => (0, 0, r.rank_invalid_point, 0),
        };
        if m.deaths == 0 {
            bonus = bonus.wrapping_add(r.bonus_no_death);
            set |= bonus_set::NO_DEATH;
        }
        if max_kills > 0 && m.kills == max_kills {
            bonus = bonus.wrapping_add(r.bonus_top_enemy_pc_kill);
            set |= bonus_set::TOP_PC_KILL;
        }
        if max_npc_kills > 0 && m.npc_kills == max_npc_kills {
            bonus = bonus.wrapping_add(r.bonus_top_enemy_non_pc_kill);
            set |= bonus_set::TOP_NON_PC_KILL;
        }
        m.bonus = bonus;
        m.bonus_set = set;
        awards.push(MemberAward {
            player: m.player.clone(),
            honor: bonus,
            rank_points,
            rank_wins,
        });
    }
    awards
}

/// `SendResult()`: award the bonuses / honor / rank points, then broadcast the result.
pub fn send_result(server: &GameServer, game: &Arc<InstantGame>, reason: u8) {
    let awards = award_results(game);
    let packet = {
        let st = game.st();
        SCInstantGameEndPacket {
            zone_instance_id: game.zone_instance_id,
            reason,
            corps1: st.result_wire(corps::CORPS1),
            corps2: st.result_wire(corps::CORPS2),
        }
    };
    pay_awards(server, game, &awards);
    game.broadcast(&packet);
}

/// Credits the honor of every award and records the result on the arena ranking board
/// (`RankingManager::record` with a [`RankEvent::Arena`](crate::systems::social::ranking_runtime::RankEvent::Arena);
/// the board's own zone-group check keeps non-Gladiator battlefields off it).
///
/// Deviation (ranking is not in the C# 1.2 server): the points are the ones of the corps' final
/// state as sent by `SendResult`, so a game that runs out of time is ranked by its kill-count
/// verdict (see [`finish_timeover`]), and a game is paid once ([`award_results`]).
fn pay_awards(server: &GameServer, game: &InstantGame, awards: &[MemberAward]) {
    use crate::systems::skills::progress::{grant_honor, HonorSource};
    use crate::systems::social::ranking_runtime::RankEvent;

    let zone_group_id =
        crate::systems::economy::craft::zone_group_id(server, game.battlefield.zone_key);
    let now = chrono::Utc::now();
    for award in awards {
        if award.honor != 0 {
            grant_honor(server, &award.player, HonorSource::BattleField, award.honor);
        }
        if award.rank_points != 0 || award.rank_wins != 0 {
            server.systems.social.ranking.record(
                server,
                &award.player,
                RankEvent::Arena {
                    points: award.rank_points,
                    wins: award.rank_wins,
                },
                zone_group_id,
                now,
            );
        }
    }
}

/// `Finish`: mails the battlefield's `ParticipationRewardItemId` to every member whose corps
/// finished with `Win` or `Lose` (`MailType.BattlefieldReward` 45, sender `.battlefieldreward`,
/// title `title`, body `body`).
fn send_participation_rewards(server: &GameServer, game: &InstantGame) {
    let reward_id = game.battlefield.participation_reward_item_id;
    if reward_id == 0 {
        return;
    }
    let recipients: Vec<u32> = {
        let st = game.st();
        st.members
            .iter()
            .filter(|m| {
                matches!(
                    st.result(m.result).state,
                    victory_state::WIN | victory_state::LOSE
                )
            })
            .map(|m| m.player.character_id)
            .collect()
    };
    if recipients.is_empty() {
        return;
    }
    let mut txn = crate::systems::economy::inventory::ItemTxn::begin(server);
    for character_id in recipients {
        let Some(receiver_name) = server.names.get_character_name(character_id) else {
            tracing::warn!(
                "Could not send battlefield reward {reward_id} to character {character_id}: no name"
            );
            continue;
        };
        let Some(mut item) = server.items.create(
            reward_id,
            1,
            0,
            server.config.id,
            &server.game_data.items,
            &server.ids.item,
            chrono::Utc::now().timestamp(),
        ) else {
            tracing::warn!(
                "Could not send battlefield reward {reward_id} to character {character_id}: no item template"
            );
            continue;
        };
        item.owner_id = u64::from(character_id);
        item.slot_type = crate::models::container::slot_type::MAIL;
        item.dirty = true;
        let item_id = item.id;
        server.items.add_loose(item);
        let mut letter = crate::systems::economy::mail::BaseMail {
            mail_type: crate::systems::economy::mail::mail_type::BATTLEFIELD_REWARD,
            title: "title".to_string(),
            receiver_name,
            ..Default::default()
        };
        letter.header.sender_id = 0;
        letter.header.sender_name = ".battlefieldreward".to_string();
        letter.header.receiver_id = character_id;
        letter.body.text = "body".to_string();
        let now = crate::systems::economy::mail::now();
        letter.body.send_date = now;
        letter.body.recv_date = now;
        letter.body.attachments.push(item_id);
        let sent = crate::systems::economy::mail::send(&mut txn, letter);
        if !sent {
            tracing::warn!(
                "Could not send battlefield reward {reward_id} to character {character_id}"
            );
        }
    }
    drop(txn);
}

/// `DestroyInstantGame()`: every player leaves, the instance is removed.
///
/// Deviation: the C# only removes the instance from the world list (its finalizer cleans the
/// spawns up and releases the id later); here that happens right away.
pub fn destroy_game(server: &GameServer, game: &Arc<InstantGame>) {
    cancel_unearned_win(game);
    if let Some(t) = game
        .end_task
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
    {
        t.abort();
    }
    let players = game.st().players.clone();
    for p in &players {
        // `leave_instant_game` removes the player, which also unbinds its `OnKill` handler
        // (`remove_player`), even when the leave stops early (no origin faction).
        leave_instant_game(server, game, p);
    }
    worlds::cleanup_instance(server, game.world_id);
    worlds::remove_world(server, game.world_id);
    worlds::release_world_id(server, game.world_id);
    server.systems.instances.instant_games.remove_game(game);
}

/// `CSLeaveInstantGamePacket`: `CurrentInstantGame?.LeaveInstantGame(character)`.
pub fn leave_current_game(server: &GameServer, p: &PlayerRef) {
    if let Some(game) = server.systems.instances.instant_games.current(p) {
        leave_instant_game(server, &game, p);
    }
}

/// `LeaveInstantGame(character)`.
pub fn leave_instant_game(server: &GameServer, game: &Arc<InstantGame>, p: &PlayerRef) {
    remove_battlefield_buffs(server, game, p);
    clear_killstreak_rewards(server, game, p);
    let (started, was_member) = {
        let mut st = game.st();
        let was_member = st.member_index(p).is_some();
        if !st.started && !st.finished {
            st.remove_member_before_start(p);
        }
        (st.started, was_member)
    };
    remove_player(server, game, p);
    if started {
        check_unearned_win(server, game);
    }
    let destroy_after_return = {
        let st = game.st();
        !st.finished && st.players.is_empty()
    };
    if !destroy_after_return && !started {
        refill_or_abandon_game(server, game);
    }
    let origin = p.data().unit.origin_faction_id;
    if origin == 0 {
        // `character.OriginFaction.Id` on a character whose faction was never changed
        // (NullReferenceException in C#).
        tracing::error!(
            "LeaveInstantGame: {} has no origin faction",
            p.data().unit.name
        );
        if destroy_after_return {
            destroy_game(server, game);
        }
        return;
    }
    crate::systems::social::faction::restore_temporary_faction(server, p);
    crate::systems::skills::glider::end_flight(server, &WorldObject::from(p));
    // Revive dead arena participants before returning to the main world so defeat inside an arena
    // never strands the player dead in the open world (`#376`).
    let revived = {
        let mut c = p.data();
        c.set_disabled_set_position(true);
        if was_member
            && c.unit.hp == 0
            && c.unit.transform.instance_id == game.world_id
            && c.main_world_position.is_some()
        {
            c.skill_char.resurrect_offer = false;
            c.unit.hp = c.unit.max_hp.max(1);
            c.unit.mp = c.unit.max_mp;
            Some((c.unit.transform, c.unit.hp, c.unit.mp))
        } else {
            None
        }
    };
    if p.data().main_world_position.is_none() {
        tracing::warn!(
            "Character {} ({}) does not have MainWorldPosition when leaving instant game!",
            p.data().unit.name,
            p.character_id
        );
        if destroy_after_return {
            destroy_game(server, game);
        }
        return;
    }
    if let Some((pose, hp, mp)) = revived {
        p.send(SCCharacterResurrectedPacket {
            unit_id: p.obj_id,
            x: pose.x,
            y: pose.y,
            z: pose.z,
            z_rot: pose.rot_z,
        });
        p.send(SCUnitPointsPacket {
            obj_id: p.obj_id,
            hp,
            mp,
            high_ability_rsc: p.data().unit.high_ability_rsc,
        });
    }
    let _ = worlds::return_to_main_world(server, p);
    if destroy_after_return {
        destroy_game(server, game);
    }
}

/// The corps faction of an instant game is a **temporary** faction change.
///
/// Deviation from the 1.2 C# (RPA-09): the C# called `Character.SetFaction`, so entering a
/// battlefield changed the saved faction, rewrote the owned houses' faction and could expel a
/// guild member whose guild mother faction differs (and drop them from their party; the
/// `Dungeons.KickOnBattlefieldFactionChange` switch only gated the kick). The corps faction is
/// now never persisted and leaves houses, guild membership and party membership untouched; it
/// is restored on leave and on disconnect (`social::faction::restore_temporary_faction`).
pub fn set_character_faction(server: &GameServer, p: &PlayerRef, faction_id: u32) {
    crate::systems::social::faction::set_temporary_faction(server, p, faction_id);
}

/// `OnKill(sender, args)` (instant game kill scoring; `killer` is the subscribed player).
pub fn on_kill(
    server: &GameServer,
    game: &Arc<InstantGame>,
    killer: &PlayerRef,
    victim: &WorldObject,
) {
    // Reject kills before match start, during the 20 s start countdown, or after completion (`#272`).
    let solo_rounds = game.rule_set.uses_solo_rounds();
    {
        let st = game.st();
        if solo_rounds {
            if st.finished || !solo_round_is_open(&st, tick_count64()) {
                return;
            }
        } else if !st.started || st.finished || st.results_awarded || now_ms() < st.play_start_ms {
            return;
        }
    }
    // Non-PC victim: count it for the top-non-PC-kill bonus (hostile NPCs only, `#341`), and
    // killing this corps' target Polestar (`victory_kill_corps*_head`) wins the game outright.
    if let Some(npc) = victim.as_npc().cloned() {
        let hostile = crate::systems::skills::relation::relation_to(
            server,
            &crate::systems::skills::geometry::Target::Obj(WorldObject::from(killer)),
            &crate::systems::skills::geometry::Target::Obj(victim.clone()),
        ) == crate::systems::skills::types::RelationState::Hostile;
        let template_id = npc.data().unit.template_id;
        let won = {
            let mut st = game.st();
            let Some(ki) = st.member_index(killer) else {
                return;
            };
            let Some(kc) = st.corps_of(killer) else {
                return;
            };
            let target = game.rule_set.corps_head_target(kc);
            let is_target_head = target != 0 && template_id == target;
            if !hostile && !is_target_head {
                return;
            }
            st.members[ki].npc_kills = st.members[ki].npc_kills.wrapping_add(1);
            if is_target_head {
                if kc == corps::CORPS1 {
                    st.corps1.state = victory_state::WIN;
                } else {
                    st.corps2.state = victory_state::WIN;
                }
                true
            } else {
                false
            }
        };
        if won {
            finish_game(server, game, ENDING_ACHIEVEMENT_KILL_CORPS_HEAD);
        }
        return;
    }
    let Some(victim) = victim.as_player().cloned() else {
        return;
    };
    if Arc::ptr_eq(killer, &victim) {
        on_environmental_death(server, &victim);
        return;
    }
    // `_members[killer]` / `_members[victim]` / `_characterCorps[..]` throw KeyNotFound in C#;
    // the updates done before the throw are kept.
    let packet = {
        let mut st = game.st();
        let Some(ki) = st.member_index(killer) else {
            return;
        };
        let Some(vi) = st.member_index(&victim) else {
            return;
        };
        let (Some(kc), Some(vc)) = (st.corps_of(killer), st.corps_of(&victim)) else {
            return;
        };
        if kc == vc {
            drop(st);
            on_environmental_death(server, &victim);
            return;
        }
        st.members[ki].kills = st.members[ki].kills.wrapping_add(1);
        st.members[ki].killstreak = st.members[ki].killstreak.wrapping_add(1);
        let streak_idx = usize::from(st.members[ki].killstreak).checked_sub(1);
        let streak_skill_id = streak_idx
            .and_then(|slot| game.rule_set.killstreak_skills.get(slot))
            .copied()
            .unwrap_or(0);
        if streak_skill_id != 0 {
            if let Some(slot) = streak_idx.filter(|slot| *slot < 32) {
                st.members[ki].killstreak_slots |= 1 << slot;
            }
        }
        let victim_deaths_before = st.members[vi].deaths;
        st.members[vi].deaths = st.members[vi].deaths.wrapping_add(1);
        st.members[vi].killstreak = 0;
        let (kr, vr) = (st.members[ki].result, st.members[vi].result);
        let killstreak = st.members[ki].killstreak as i8;
        let solo = if solo_rounds {
            let now_tick = tick_count64();
            let elapsed = if victim_deaths_before == 0 {
                0
            } else {
                now_tick - st.last_round_completed_at_tick_ms
            };
            let wait = game.rule_set.solo_death_wait_milliseconds(elapsed);
            let first_round = st.round == 1;
            st.restoring_round = true;
            st.last_round_completed_at_tick_ms = now_tick;
            let (c1, c2, round, ends) = record_solo_round_win(&mut st, kc, &game.rule_set);
            Some((c1, c2, round, ends, wait, first_round))
        } else {
            None
        };
        let (killer_id, killer_name) = {
            let c = killer.data();
            (c.id, c.unit.name.clone())
        };
        let (victim_id, victim_name) = {
            let c = victim.data();
            (c.id, c.unit.name.clone())
        };
        (
            SCInstantGameKillPacket {
                zone_instance_id: game.zone_instance_id,
                killer_id,
                victim_id,
                killer_corps: kc,
                victim_corps: vc,
                killer_killstreak: killstreak,
                killer_name,
                victim_name,
                killer_corps_kills: i32::from(st.result_kills(kr)),
                victim_corps_deaths: i32::from(st.result_deaths(vr)),
                solo_rounds,
            },
            killstreak,
            streak_skill_id,
            kc,
            vc,
            ki,
            solo,
        )
    };
    let (kill, killstreak, streak_skill_id, killer_corps, victim_corps, ki, solo) = packet;
    clear_killstreak_rewards(server, game, &victim);
    game.broadcast(&kill);
    if let Some((corps1_wins, corps2_wins, round, ends, wait_ms, first_round)) = solo {
        let killer_obj_id = killer.obj_id;
        let victim_obj_id = victim.obj_id;
        let killer_name = kill.killer_name.clone();
        game.broadcast(&SCInstantGameRoundResultPacket {
            zone_instance_id: game.zone_instance_id,
            reason: ENDING_ACHIEVEMENT_ALL_KILL_CORPS,
            winner: killer_corps,
            corps1_wins,
            corps2_wins,
            round,
        });
        if ends {
            finish_game(server, game, ENDING_ACHIEVEMENT_ROUND_WIN_COUNT);
        } else {
            let next_round = round + 1;
            game.st().round = next_round;
            game.broadcast(&SCInstantGameUpdateTimePacket {
                zone_instance_id: game.zone_instance_id,
                time: tick_count(),
                round: next_round,
            });
        }
        game.st().pending_arena_death = Some(SCUnitDeathPacket::for_arena_round(
            victim_obj_id,
            Some((killer_obj_id, killer_name)),
            wait_ms,
            first_round,
            killer_corps,
        ));
        let victim_spawn = game.spawn_of(victim_corps);
        let killer_spawn = game.spawn_of(if victim_corps == corps::CORPS1 {
            corps::CORPS2
        } else {
            corps::CORPS1
        });
        let Some(s) = server.self_arc() else {
            return;
        };
        let delay_secs = u64::try_from(game.rule_set.time_resurrection_delay)
            .unwrap_or(LEGACY_RESURRECTION_DELAY_SECS);
        let (g, killer) = (game.clone(), killer.clone());
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(delay_secs)).await;
            respawn_after_kill(&s, &g, &killer, &victim, victim_spawn, killer_spawn);
        });
        return;
    }
    killer.send(SCInstantGameKillstreakPacket {
        zone_instance_id: game.zone_instance_id,
        killstreak: if streak_skill_id != 0 {
            killstreak.saturating_sub(1)
        } else {
            killstreak
        },
        skill_id: streak_skill_id,
        enabled: true,
    });
    // The final-hitter kill score comes from the rule set's `game_score_rules` row (1.2:
    // rule set 28 = 30 per kill, id 93; rule sets 8/17/22/26/27 = 3 per kill, ids 26/53/68/
    // 73/76). A rule set without that row awards nothing (C#: a hard-coded 30).
    let kill_score = GameScoreRule::resolve(
        &game.score_rules,
        game_score_event::KILL_ENEMY_UNIT_FINAL_HITTER,
        0,
        killer_corps,
    )
    // Rule set 24 (battlefield 10) authors only the generic "kill unit" row (event 201 = 5).
    .or_else(|| {
        GameScoreRule::resolve(
            &game.score_rules,
            game_score_event::KILL_UNIT,
            0,
            killer_corps,
        )
    })
    .unwrap_or_else(|| {
        tracing::warn!(
            "[InstantGame] rule set {} has no game_score_rules row for event 200; the kill awards no score",
            game.rule_set.id
        );
        0
    });
    if add_score(server, game, killer_corps, ki, kill_score) {
        // C#: `EndGame().Start()` throws InvalidOperationException after starting the end of
        // the game, so the rest of OnKill (the respawn) does not run.
        return;
    }
    // Assists: the 1.2 assist rows (202/203/204) all award 2 points in rule sets 8/17/22/26/27
    // and the data does not distinguish healer / dealer assists here, so one 204 row is paid
    // per assist; rule set 28 (Gladiator) authors no assist row.
    if let Some(assist_score) = GameScoreRule::resolve(
        &game.score_rules,
        game_score_event::KILL_ENEMY_UNIT_ASSIST_DEALER1,
        0,
        killer_corps,
    ) {
        let mut seen = Vec::new();
        for id in crate::systems::skills::combat::collect_assists(server, &victim, killer, now_ms())
        {
            if id == killer.character_id || seen.contains(&id) {
                continue;
            }
            seen.push(id);
            let Some(assist) = server.world.character_by_id(id) else {
                continue;
            };
            let scorer = {
                let mut st = game.st();
                let Some(ai) = st.member_index(&assist) else {
                    continue;
                };
                if st.corps_of(&assist) != Some(killer_corps) {
                    continue;
                }
                st.members[ai].assists = st.members[ai].assists.wrapping_add(1);
                ai
            };
            if add_score(server, game, killer_corps, scorer, assist_score) {
                return;
            }
        }
    }
    let victim_spawn = game.spawn_of(victim_corps);
    let killer_spawn = game.spawn_of(if victim_corps == corps::CORPS1 {
        corps::CORPS2
    } else {
        corps::CORPS1
    });
    let Some(s) = server.self_arc() else {
        return;
    };
    // The rule set of the running instance decides the wait (1.2: 15 s, Gladiator 5 s); a
    // rule set without one keeps the C# 6 s.
    let delay_secs = if game.rule_set.time_resurrection_delay > 0 {
        u64::try_from(game.rule_set.time_resurrection_delay)
            .unwrap_or(LEGACY_RESURRECTION_DELAY_SECS)
    } else {
        LEGACY_RESURRECTION_DELAY_SECS
    };
    let (g, killer) = (game.clone(), killer.clone());
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(delay_secs)).await;
        respawn_after_kill(&s, &g, &killer, &victim, victim_spawn, killer_spawn);
    });
}

const TELEPORT_PROTECTION: u32 = 6_237;
const TELEPORT_REASON_PORTAL: u8 = 0;
const TELEPORT_REASON_BATTLEFIELD: u8 = 10;

/// `GetSpawnRotation(spawn).Z.DegToRad()`: the spawn `rotation_z` is a sbyte direction.
fn arena_spawn_heading(spawn: &Point) -> f32 {
    crate::utils::math::convert_sbyte_direction_to_degree(spawn.rotation_z).to_radians() as f32
}

/// Every member-scoped buff granted by an instant game (battlefield rows, opening pick buffs,
/// killstreak choices and `BattlefieldParticipant`).
fn match_buff_ids(game: &InstantGame) -> Vec<u32> {
    let mut ids: Vec<u32> = game.battlefield_buffs.iter().map(|r| r.buff_id).collect();
    ids.extend_from_slice(&KILLSTREAK_CHOICE_BUFFS);
    ids.extend_from_slice(&game.battlefield.pick_buff_ids);
    ids.push(BATTLEFIELD_PARTICIPANT);
    ids
}

/// `ResetCharacter(character, preserveEffectsOf, protectResurrection)` for an arena restart.
fn arena_reset_character(
    server: &GameServer,
    game: &InstantGame,
    p: &PlayerRef,
    preserve_match: bool,
    protect_resurrection: bool,
) {
    let (hp, mp, high_ability_rsc) = {
        let mut c = p.data();
        c.unit.hp = c.unit.max_hp;
        c.unit.mp = c.unit.max_mp;
        (c.unit.hp, c.unit.mp, c.unit.high_ability_rsc)
    };
    let obj = WorldObject::from(p);
    let points = SCUnitPointsPacket {
        obj_id: p.obj_id,
        hp,
        mp,
        high_ability_rsc,
    };
    if !protect_resurrection {
        crate::systems::skills::broadcast(server, &obj, &points, true);
    }
    if preserve_match {
        let keep = match_buff_ids(game);
        crate::systems::skills::buffs::remove_effects_except(server, &obj, &keep);
    } else {
        crate::systems::skills::buffs::remove_all_effects(server, &obj);
    }
    // `exit` leaves a still-CREATED effect in FINISHING for its Started hook; finish those
    // removals now so the reset is synchronous like C#'s `RemoveAllEffects`.
    let pending: Vec<u32> = obj.with_base_unit(|b| {
        b.buffs()
            .effects
            .iter()
            .filter(|e| e.state == crate::models::buff::effect_state::FINISHING)
            .map(|e| e.index)
            .collect()
    });
    for index in pending {
        crate::systems::skills::buffs::schedule_effect(server, &obj, index, false);
    }
    crate::systems::dispatch_buff_events(server, &obj);
    if protect_resurrection {
        if let Some(template) = server
            .game_data
            .systems
            .skills
            .buff(TELEPORT_PROTECTION)
            .cloned()
        {
            let mut buff = crate::systems::skills::buffs::new_buff(
                server,
                &template,
                Some(&obj),
                &SkillCaster::Unit(obj.obj_id()),
                None,
                now_ms(),
            );
            buff.session_only = true;
            crate::systems::skills::buffs::add_buff(server, &obj, buff, 0, 0);
        }
        crate::systems::skills::broadcast(server, &obj, &points, true);
    }
    reset_all_skill_cooldowns(server, p, false);
}

/// The delayed part of `OnKill` (`RestoreAfterKill`/`RestoreAtSpawn`): the victim is
/// resurrected at its corps spawn; the gladiator's killer is reset at the other spawn, and a
/// solo round restores both fighters for the next round.
fn respawn_after_kill(
    server: &GameServer,
    game: &InstantGame,
    killer: &PlayerRef,
    victim: &PlayerRef,
    victim_spawn: Option<Point>,
    killer_spawn: Option<Point>,
) {
    let solo_rounds = game.rule_set.uses_solo_rounds();
    if game.st().finished && !solo_rounds {
        return;
    }
    let results_sent = game.st().results_sent;
    let start_next_round = solo_rounds && !results_sent;
    let restore_both = solo_rounds || game.battlefield.id == game_type::GLADIATOR;
    let opening_selection = solo_rounds && !game.battlefield.pick_buff_ids.is_empty();
    let solo_member = |p: &PlayerRef| solo_rounds && game.st().member_index(p).is_some();

    let restore_killer = |spawn: Option<Point>| {
        let Some(spawn) = spawn else {
            return;
        };
        if killer.data().unit.transform.instance_id != game.world_id || !game.has_player(killer) {
            return;
        }
        // Same for the Gladiator's killer teleport / resurrection.
        server
            .systems
            .ai
            .collision
            .fall
            .reset_at(killer.obj_id, spawn.z, crate::world::now_ms());
        let kobj = WorldObject::from(killer);
        let heading = arena_spawn_heading(&spawn);
        let dead = killer.data().unit.hp == 0;
        let teleport = solo_rounds || !dead;
        if teleport {
            let reason = if solo_rounds {
                TELEPORT_REASON_BATTLEFIELD
            } else {
                TELEPORT_REASON_PORTAL
            };
            crate::world::session::send_teleport_unit_ending_trade(
                server,
                killer,
                SCTeleportUnitPacket {
                    reason,
                    error_message: 0,
                    x: spawn.x,
                    y: spawn.y,
                    z: spawn.z,
                    z2: heading,
                },
            );
        }
        if dead {
            // Killer somehow died
            crate::systems::skills::broadcast(
                server,
                &kobj,
                &SCCharacterResurrectedPacket {
                    unit_id: killer.obj_id,
                    x: spawn.x,
                    y: spawn.y,
                    z: spawn.z,
                    z_rot: heading,
                },
                true,
            );
        }
        // Sync server-side transform and visibility region grid (`#369`).
        crate::world::session::resurrect_at(
            server,
            killer,
            crate::models::transform::Transform {
                instance_id: game.world_id,
                zone_id: game.battlefield.zone_key,
                x: spawn.x,
                y: spawn.y,
                z: spawn.z,
                rot_z: heading,
                ..Default::default()
            },
        );
        let protect = dead && solo_member(killer);
        arena_reset_character(server, game, killer, opening_selection || protect, protect);
        if solo_rounds && game.rule_set.reset_killstreak_after_round {
            let mut st = game.st();
            if let Some(index) = st.member_index(killer) {
                st.members[index].killstreak = 0;
            }
            drop(st);
            killer.send(SCInstantGameKillstreakResetPacket {
                zone_instance_id: game.zone_instance_id,
            });
        }
    };

    if start_next_round {
        restore_killer(killer_spawn);
    }
    if let Some(spawn) = victim_spawn {
        let victim_in_game =
            victim.data().unit.transform.instance_id == game.world_id && game.has_player(victim);
        if victim_in_game {
            // The kill teleport must not be read as a fall (C# TODO: "Prevent fall damage for both
            // killer and victim on teleport"): restart the ZWUnitFell tracker at the spawn.
            server.systems.ai.collision.fall.reset_at(
                victim.obj_id,
                spawn.z,
                crate::world::now_ms(),
            );
            let vobj = WorldObject::from(victim);
            let heading = arena_spawn_heading(&spawn);
            // Solo round: the victim is teleported back to its spawn with BattleField reason
            // before the resurrected broadcast (C# `RestoreAtSpawn`: teleport = solo ? !resultsSent
            // : !resurrect).
            if solo_rounds && !results_sent {
                crate::world::session::send_teleport_unit_ending_trade(
                    server,
                    victim,
                    SCTeleportUnitPacket {
                        reason: TELEPORT_REASON_BATTLEFIELD,
                        error_message: 0,
                        x: spawn.x,
                        y: spawn.y,
                        z: spawn.z,
                        z2: heading,
                    },
                );
            }
            crate::systems::skills::broadcast(
                server,
                &vobj,
                &SCCharacterResurrectedPacket {
                    unit_id: victim.obj_id,
                    x: spawn.x,
                    y: spawn.y,
                    z: spawn.z,
                    z_rot: heading,
                },
                true,
            );
            // Sync server-side transform and visibility region grid (`#369`).
            crate::world::session::resurrect_at(
                server,
                victim,
                crate::models::transform::Transform {
                    instance_id: game.world_id,
                    zone_id: game.battlefield.zone_key,
                    x: spawn.x,
                    y: spawn.y,
                    z: spawn.z,
                    rot_z: heading,
                    ..Default::default()
                },
            );
            let protect = solo_member(victim);
            arena_reset_character(server, game, victim, opening_selection || protect, protect);
            if solo_rounds && game.rule_set.reset_killstreak_after_round {
                let mut st = game.st();
                if let Some(index) = st.member_index(victim) {
                    st.members[index].killstreak = 0;
                }
                drop(st);
                victim.send(SCInstantGameKillstreakResetPacket {
                    zone_instance_id: game.zone_instance_id,
                });
            }
        }
    }
    if restore_both && !start_next_round {
        restore_killer(killer_spawn);
    }
    let offers: Vec<PlayerRef> = {
        let mut st = game.st();
        st.restoring_round = false;
        if game.opening_skill_id() != 0 && start_next_round {
            st.members.iter().map(|m| m.player.clone()).collect()
        } else {
            Vec::new()
        }
    };
    for p in offers {
        game.update_opening_skill_offer(server, &p);
    }
}

fn full_points(server: &GameServer, p: &PlayerRef) {
    let (hp, mp, high_ability_rsc) = {
        let mut c = p.data();
        c.unit.hp = c.unit.max_hp;
        c.unit.mp = c.unit.max_mp;
        (c.unit.hp, c.unit.mp, c.unit.high_ability_rsc)
    };
    crate::systems::skills::broadcast(
        server,
        &WorldObject::from(p),
        &SCUnitPointsPacket {
            obj_id: p.obj_id,
            hp,
            mp,
            high_ability_rsc,
        },
        true,
    );
}

/// `AddScore(corps, scorer, score)`. Returns `true` when the corps reached a victory
/// condition (the game ends).
///
/// Deviations from the C#, all client-visible on 1.2: the point packet named `Corps1` with
/// `score2 = 0` whoever scored (the mini scoreboard could never show corps 2's score);
/// `result.Score >= VictoryScore` with the Drill Camp rule set's `victory_score = 0` ended
/// the game on the first kill; and `victory_kill_count` was never checked. The packet now
/// names the scoring corps with both corps' totals, a zero victory score / kill count
/// disables that condition, and the kill-count condition ends with
/// `AchievementKillCount`.
fn add_score(
    server: &GameServer,
    game: &Arc<InstantGame>,
    which: u8,
    scorer: usize,
    score: i32,
) -> bool {
    let which = if which == corps::CORPS1 {
        corps::CORPS1
    } else {
        corps::CORPS2
    };
    let (packet, reason) = {
        let mut st = game.st();
        st.members[scorer].score = st.members[scorer].score.wrapping_add(score);
        let total = st.result_score(which);
        let kills = st.result_kills(which);
        let name = st.members[scorer].player.data().unit.name.clone();
        let reason = if game.rule_set.victory_score > 0 && total >= game.rule_set.victory_score {
            Some(ENDING_ACHIEVEMENT_SCORE)
        } else if game.rule_set.victory_kill_count > 0
            && u32::try_from(kills).unwrap_or(0) >= game.rule_set.victory_kill_count
        {
            Some(ENDING_ACHIEVEMENT_KILL_COUNT)
        } else {
            None
        };
        if reason.is_some() {
            if which == corps::CORPS1 {
                st.corps1.state = victory_state::WIN;
            } else {
                st.corps2.state = victory_state::WIN;
            }
        }
        let score1 = st.result_score(corps::CORPS1);
        let score2 = st.result_score(corps::CORPS2);
        (
            SCInstantGameAddPointPacket {
                zone_instance_id: game.zone_instance_id,
                corps: which,
                points: score,
                score1,
                score2,
                char_name: name,
            },
            reason,
        )
    };
    game.broadcast(&packet);
    if let Some(reason) = reason {
        finish_game(server, game, reason);
    }
    reason.is_some()
}

/// Handles a player death in an active instant game with no enemy player killer (Polestar NPC,
/// fall/drowning, or self-kill): increments deaths, clears killstreak rewards, and schedules the
/// battlefield respawn at the victim's corps spawn.
pub(super) fn on_environmental_death(server: &GameServer, victim: &PlayerRef) {
    let Some(game) = server.systems.instances.instant_games.current(victim) else {
        return;
    };
    if victim.data().unit.transform.instance_id != game.world_id {
        return;
    }
    let victim_corps = {
        let mut st = game.st();
        let Some(vi) = st.member_index(victim) else {
            return;
        };
        st.members[vi].deaths = st.members[vi].deaths.wrapping_add(1);
        st.members[vi].killstreak = 0;
        let Some(vc) = st.corps_of(victim) else {
            return;
        };
        vc
    };
    clear_killstreak_rewards(server, &game, victim);
    let Some(victim_spawn) = game.spawn_of(victim_corps) else {
        return;
    };
    let Some(s) = server.self_arc() else {
        return;
    };
    let delay_secs = if game.rule_set.time_resurrection_delay > 0 {
        u64::try_from(game.rule_set.time_resurrection_delay)
            .unwrap_or(LEGACY_RESURRECTION_DELAY_SECS)
    } else {
        LEGACY_RESURRECTION_DELAY_SECS
    };
    let g = game.clone();
    let v = victim.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(delay_secs)).await;
        if !g.st().finished && g.has_player(&v) && v.data().unit.transform.instance_id == g.world_id
        {
            respawn_victim_at(&s, &g, &v, victim_spawn);
        }
    });
}

fn respawn_victim_at(server: &GameServer, game: &InstantGame, victim: &PlayerRef, spawn: Point) {
    server
        .systems
        .ai
        .collision
        .fall
        .reset_at(victim.obj_id, spawn.z, crate::world::now_ms());
    let vobj = WorldObject::from(victim);
    crate::systems::skills::broadcast(
        server,
        &vobj,
        &SCCharacterResurrectedPacket {
            unit_id: victim.obj_id,
            x: spawn.x,
            y: spawn.y,
            z: spawn.z,
            z_rot: f32::from(spawn.rotation_z),
        },
        true,
    );
    crate::world::session::resurrect_at(
        server,
        victim,
        crate::models::transform::Transform {
            instance_id: game.world_id,
            zone_id: game.battlefield.zone_key,
            x: spawn.x,
            y: spawn.y,
            z: spawn.z,
            rot_z: f32::from(spawn.rotation_z),
            ..Default::default()
        },
    );
    reset_all_skill_cooldowns(server, victim, false);
    crate::systems::skills::buffs::remove_all_effects(server, &vobj);
    crate::systems::dispatch_buff_events(server, &vobj);
    full_points(server, victim);
}

/// Ends a game right now with `reason`: cancels the timed end, sends the result (which pays
/// the awards) and schedules the teardown after `TimeEnding`.
fn finish_game(server: &GameServer, game: &Arc<InstantGame>, reason: u8) {
    {
        let mut st = game.st();
        if st.finished {
            return;
        }
        st.finished = true;
        st.results_sent = true;
    }
    cancel_unearned_win(game);
    if let Some(t) = game
        .end_task
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
    {
        t.abort();
    }
    // `EndGame()` runs synchronously up to its first await: the result is sent now.
    send_result(server, game, reason);
    // `Finish`: remove the match-scoped buffs (battlefield rows, opening pick buffs and the
    // participant buff) right after the end packet.
    let players: Vec<PlayerRef> = game.st().players.clone();
    for p in &players {
        remove_battlefield_buffs(server, game, p);
    }
    send_participation_rewards(server, game);
    if let Some(s) = server.self_arc() {
        let g = game.clone();
        let ending = Duration::from_millis(
            u64::try_from(i64::from(game.rule_set.time_ending) * 60 * 1000).unwrap_or(0),
        );
        tokio::spawn(async move {
            tokio::time::sleep(ending).await;
            destroy_game(&s, &g);
        });
    }
}

// ---------------------------------------------------------------------------------------------
// InstantGameManager
// ---------------------------------------------------------------------------------------------

/// `MatchmakingApplicant`.
#[derive(Debug, Clone)]
pub struct Applicant {
    pub time_applied_ms: i64,
    pub player: PlayerRef,
    /// The corps requested on apply (`InstantCorps` byte) — the State packet counts the
    /// queue by this preference (corps 1 / corps 2 / any).
    pub corps: u8,
    /// Game `uid` declined via "Next Room", so matchmaking skips re-inviting into it (`#342`).
    pub declined_game_uid: Option<u64>,
}

#[derive(Debug, Default)]
struct ManagerState {
    /// `_matchmakingQueue` (battlefield id -> applicants; insertion order).
    queue: Vec<(u32, Vec<Applicant>)>,
    /// `_instantGames`.
    games: Vec<Arc<InstantGame>>,
    /// `_queueList` (games waiting for more players).
    queue_list: Vec<Arc<InstantGame>>,
}

/// `InstantGameManager` (`server.systems.instances.instant_games`).
#[derive(Debug, Default)]
pub struct InstantGameManager {
    st: Mutex<ManagerState>,
    /// `Character.CurrentInstantGame`.
    current: Mutex<Vec<(Weak<Player>, Arc<InstantGame>)>>,
}

impl InstantGameManager {
    fn lock(&self) -> MutexGuard<'_, ManagerState> {
        self.st
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `character.CurrentInstantGame`.
    pub fn current(&self, p: &PlayerRef) -> Option<Arc<InstantGame>> {
        self.current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .find(|(w, _)| w.upgrade().is_some_and(|x| Arc::ptr_eq(&x, p)))
            .map(|(_, g)| g.clone())
    }

    /// `character.CurrentInstantGame = game`.
    pub fn set_current(&self, p: &PlayerRef, game: Option<Arc<InstantGame>>) {
        let mut cur = self
            .current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        cur.retain(|(w, _)| w.upgrade().is_some_and(|x| !Arc::ptr_eq(&x, p)));
        if let Some(g) = game {
            cur.push((Arc::downgrade(p), g));
        }
    }

    /// The applicants of a battlefield queue (character ids, queue order).
    pub fn queued(&self, battlefield_id: u32) -> Option<Vec<u32>> {
        self.lock()
            .queue
            .iter()
            .find(|(id, _)| *id == battlefield_id)
            .map(|(_, a)| a.iter().map(|x| x.player.character_id).collect())
    }

    /// `_instantGames`.
    pub fn games(&self) -> Vec<Arc<InstantGame>> {
        self.lock().games.clone()
    }

    /// `_queueList`.
    pub fn queue_list(&self) -> Vec<Arc<InstantGame>> {
        self.lock().queue_list.clone()
    }

    /// `RemoveGame(game)`: removes the destroyed arena from both active games and `queue_list`
    /// so matchmaking never invites into a destroyed instance (`#270`).
    pub fn remove_game(&self, game: &Arc<InstantGame>) {
        let mut st = self.lock();
        st.games.retain(|g| !Arc::ptr_eq(g, game));
        st.queue_list.retain(|g| !Arc::ptr_eq(g, game));
    }
}

/// `ApplyToBattlefield(battlefieldId, corps, character)`.
pub fn apply_to_battlefield(server: &GameServer, battlefield_id: u32, corps: u8, p: &PlayerRef) {
    apply_to_battlefield_inner(server, battlefield_id, corps, p, None);
}

fn apply_to_battlefield_inner(
    server: &GameServer,
    battlefield_id: u32,
    corps: u8,
    p: &PlayerRef,
    declined_game_uid: Option<u64>,
) {
    if !player_can_enter_inner(server, p, true) {
        tracing::debug!(
            "[Matchmaking] {} cannot apply to battlefield {battlefield_id} in its current state",
            p.data().unit.name
        );
        return;
    }
    let Some(bf) = server
        .game_data
        .systems
        .instances
        .battlefields
        .battlefield(battlefield_id)
    else {
        tracing::warn!(
            "[Matchmaking] Failed to add player {} to matchmaking queue for battlefield {battlefield_id}; battlefield does not exist",
            p.data().unit.name
        );
        return;
    };
    if !battlefield_is_playable(bf) {
        tracing::warn!(
            "[Matchmaking] Refusing application for misconfigured battlefield {battlefield_id}"
        );
        return;
    }
    if let Some(rs) = bf.rule_set {
        if rs.level_min > 0 && u32::from(p.data().unit.level) < rs.level_min {
            tracing::trace!(
                "[Matchmaking] {} is below level {} for battlefield {battlefield_id}",
                p.data().unit.name,
                rs.level_min
            );
            p.send(SCAppliedToInstantGamePacket {
                battlefield_id,
                corps,
                error_message_id: ERROR_LEVEL_REQUIREMENTS,
            });
            return;
        }
    }
    let mgr = &server.systems.instances.instant_games;
    // Enforce at most one arena queue application or active admission per character (`#294`).
    if mgr.current(p).is_some() {
        return;
    }
    {
        let mut st = mgr.lock();
        if st
            .queue
            .iter()
            .any(|(_, apps)| apps.iter().any(|a| Arc::ptr_eq(&a.player, p)))
        {
            return;
        }
        let pos = match st.queue.iter().position(|(id, _)| *id == battlefield_id) {
            Some(i) => i,
            None => {
                st.queue.push((battlefield_id, Vec::new()));
                st.queue.len() - 1
            }
        };
        st.queue[pos].1.push(Applicant {
            time_applied_ms: now_ms(),
            player: p.clone(),
            corps,
            declined_game_uid,
        });
    }
    tracing::trace!(
        "[Matchmaking] Added player {} to matchmaking queue for battlefield {battlefield_id}",
        p.data().unit.name
    );
    p.send(SCAppliedToInstantGamePacket {
        battlefield_id,
        corps,
        error_message_id: 0,
    });
    broadcast_battlefield_state(server, battlefield_id);
}

/// Sends `SCInstantGameStatePacket` to everyone queued for this battlefield: the per-corps
/// size plus how many applicants requested corps 1 / corps 2 / any. The client only applies
/// it while applied (state 2) for the same battlefield and refreshes its joined counts.
pub fn broadcast_battlefield_state(server: &GameServer, battlefield_id: u32) {
    let Some(rs) = server
        .game_data
        .systems
        .instances
        .battlefields
        .battlefield(battlefield_id)
        .and_then(|bf| bf.rule_set)
    else {
        return;
    };
    let mgr = &server.systems.instances.instant_games;
    let (mut recipients, mut counts) = (Vec::new(), [0u16; 3]);
    {
        let st = mgr.lock();
        if let Some((_, applicants)) = st.queue.iter().find(|(id, _)| *id == battlefield_id) {
            for a in applicants {
                let i = match a.corps {
                    corps::CORPS1 => 0,
                    corps::CORPS2 => 1,
                    _ => 2,
                };
                counts[i] = counts[i].saturating_add(1);
                recipients.push(a.player.clone());
            }
        }
    }
    let packet = SCInstantGameStatePacket {
        battlefield_id,
        corps_size: u8::try_from(rs.corps_size).unwrap_or(u8::MAX),
        corps1_count: counts[0],
        corps2_count: counts[1],
        any_count: counts[2],
    };
    let mut seen: Vec<u32> = Vec::new();
    for p in recipients {
        if seen.contains(&p.character_id) {
            continue;
        }
        seen.push(p.character_id);
        p.send(packet);
    }
}

/// `WithdrawFromBattlefield(character)`: leaves the queue, or declines an invitation (the game
/// goes back to the queue list).
pub fn withdraw_from_battlefield(server: &GameServer, p: &PlayerRef) {
    withdraw_inner(server, p, true);
}

/// As above; with `notify_cancel = false` for decline/invite-timeout, where the player is
/// re-queued right away: retail sent no Cancel there, and the 1.2 client's cancel handler
/// would reset it to not-applied (state 0).
fn withdraw_inner(server: &GameServer, p: &PlayerRef, notify_cancel: bool) {
    let mgr = &server.systems.instances.instant_games;
    let mut st = mgr.lock();
    for (battlefield_id, applicants) in st.queue.iter_mut() {
        if let Some(i) = applicants.iter().position(|a| Arc::ptr_eq(&a.player, p)) {
            applicants.remove(i);
            tracing::trace!(
                "[Matchmaking] Removing {} from matchmaking.",
                p.data().unit.name
            );
            // The entrance UI waits for `INSTANT_GAME_JOIN_CANCEL`; without this packet it
            // stayed in the applied/waiting state after a cancel.
            let battlefield_id = *battlefield_id;
            drop(st);
            if notify_cancel {
                p.send(SCCancelInstantGamePacket::clear_queue());
            }
            broadcast_battlefield_state(server, battlefield_id);
            return;
        }
    }
    let games = st.games.clone();
    for game in games {
        let was_unstarted = !game.st().started && !game.st().finished;
        if was_unstarted {
            game.st().remove_member_before_start(p);
        }
        if remove_player(server, &game, p) {
            tracing::trace!(
                "[Matchmaking] {} declined arena invitation.",
                p.data().unit.name
            );
            let battlefield_id = game.battlefield_id();
            let empty_unstarted = was_unstarted && game.st().players.is_empty();
            if !empty_unstarted && !st.queue_list.iter().any(|g| Arc::ptr_eq(g, &game)) {
                st.queue_list.push(game.clone());
                tracing::trace!("[Matchmaking] Adding game to queue list.");
            }
            drop(st);
            if empty_unstarted {
                destroy_game(server, &game);
            }
            if notify_cancel {
                p.send(SCCancelInstantGamePacket::clear_queue());
            }
            broadcast_battlefield_state(server, battlefield_id);
            return;
        }
    }
}

/// `CheckMatchmakingQueue(bfId)` (under the manager lock).
fn check_matchmaking_queue(server: &GameServer, st: &mut ManagerState, battlefield_id: u32) {
    let Some(bf) = server
        .game_data
        .systems
        .instances
        .battlefields
        .battlefield(battlefield_id)
        .cloned()
    else {
        return;
    };
    if !battlefield_is_playable(&bf) {
        return;
    }
    let Some(rs) = bf.rule_set else {
        return;
    };
    let Some(pos) = st.queue.iter().position(|(id, _)| *id == battlefield_id) else {
        return;
    };
    // Prune offline, disconnected, under-level, or otherwise ineligible applicants (`#270`, `#301`).
    st.queue[pos].1.retain(|a| {
        let live = server
            .world
            .character_by_obj_id(a.player.obj_id)
            .is_some_and(|c| Arc::ptr_eq(&c, &a.player) && c.data().is_online);
        let level_ok = rs.level_min == 0 || u32::from(a.player.data().unit.level) >= rs.level_min;
        live && level_ok && player_can_enter_inner(server, &a.player, false)
    });
    // Drop any destroyed/finished rooms lingering in `queue_list`.
    st.queue_list.retain(|g| !g.st().finished && !g.is_full());
    tracing::trace!(
        "[Matchmaking] Running matchmaking for battlefield {battlefield_id}... Queue: {}",
        st.queue[pos].1.len()
    );
    // Give each vacancy to the first waiting room that at least one applicant did not decline (`#342`).
    let existing = st
        .queue_list
        .iter()
        .find(|room| {
            room.battlefield_id() == battlefield_id
                && st.queue[pos]
                    .1
                    .iter()
                    .any(|a| a.declined_game_uid != Some(room.uid))
        })
        .cloned();
    let game = if let Some(g) = existing {
        tracing::trace!("[Matchmaking] Game found without full players.");
        g
    } else {
        let players_needed = u64::from(rs.corps_size) * 2;
        if (st.queue[pos].1.len() as u64) < players_needed {
            tracing::trace!(
                "[Matchmaking] {} player(s) are missing to allow matchmaking for battlefield {battlefield_id}",
                players_needed - st.queue[pos].1.len() as u64
            );
            return;
        }
        let Some(g) = create_game(server, &bf) else {
            return;
        };
        tracing::trace!("[Matchmaking] Instant game created.");
        st.games.push(g.clone());
        g
    };
    let mut idx = 0;
    while idx < st.queue[pos].1.len() {
        if game.is_full() {
            break;
        }
        if st.queue[pos].1[idx].declined_game_uid == Some(game.uid) {
            idx += 1;
            continue;
        }
        let applicant = st.queue[pos].1.remove(idx);
        if let Some(p) = server.world.character_by_id(applicant.player.character_id) {
            let c = game.get_corps();
            add_player(server, &game, &p, c);
            tracing::trace!(
                "[Matchmaking] Adding player to game: {}",
                p.data().unit.name
            );
        }
    }
    if game.is_full() {
        tracing::trace!("[Matchmaking] Game is full.");
        if let Some(i) = st.queue_list.iter().position(|g| Arc::ptr_eq(g, &game)) {
            st.queue_list.remove(i);
            tracing::trace!("[Matchmaking] Removing queued game from queueList.");
        }
    } else if !st.queue_list.iter().any(|g| Arc::ptr_eq(g, &game)) {
        tracing::trace!("[Matchmaking] Adding game to queue list as it is not full.");
        st.queue_list.push(game);
    }
}

/// `BattlefieldTick` (15 s): matchmaking for every queue.
pub fn battlefield_tick(server: &GameServer) {
    let mgr = &server.systems.instances.instant_games;
    let mut st = mgr.lock();
    let ids: Vec<u32> = st.queue.iter().map(|(id, _)| *id).collect();
    for id in ids {
        check_matchmaking_queue(server, &mut st, id);
    }
}

/// `PlayerCanEnter(character)`: side-effect-free retail 1.2 arena eligibility check
/// (`#141`, `#301`, `#309`). Active apply/accept paths call `player_can_enter_inner(..., true)`
/// to notify the client with the exact retail error code.
pub fn player_can_enter(server: &GameServer, p: &PlayerRef) -> bool {
    player_can_enter_inner(server, p, false)
}

fn player_can_enter_inner(server: &GameServer, p: &PlayerRef, send_errors: bool) -> bool {
    if crate::systems::social::trial::is_prisoner(server, p) {
        if send_errors {
            send_error(p, ERR_PRISONER_CANNOT_JOIN_BATTLE_FIELD, 0);
        }
        return false;
    }
    if server
        .systems
        .social
        .trials
        .is_player_in_court(p.character_id)
    {
        if send_errors {
            send_error(p, ERR_CANNOT_USE_PORTAL_IN_TRIAL, 0);
        }
        return false;
    }
    let (instance, deserter, blocked_buff, non_seamless, other_block) = {
        let c = p.data();
        let deserter = c.unit.buffs.check_buff(BUFF_ARENA_DESERTER);
        let beauty = c.unit.buffs.check_buff(BUFF_IN_BEAUTY_SALON);
        let non_seamless =
            c.unit.transform.instance_id != crate::models::character::DEFAULT_INSTANCE_ID;
        let other_block = c.unit.is_in_battle
            || c.unit.hp == 0
            || c.inventory
                .equipment_slots()
                .get(26)
                .is_some_and(Option::is_some)
            || c.unit.buffs.check_buff(2385)
            || c.unit.buffs.check_buffs(&[
                crime_buff::JURY,
                crime_buff::FORCIBLY_AWAITING_TRIAL,
                crime_buff::TRIAL_DEFENDANT,
                crime_buff::PRISONER_NUIAN,
                crime_buff::PRISONER_HARANYAN,
            ]);
        (
            c.unit.transform.instance_id,
            deserter,
            beauty,
            non_seamless,
            other_block,
        )
    };
    if deserter {
        if send_errors {
            send_error(p, ERR_RUNAWAY_CANT_APPLY_BATTLE_FIELD, 0);
        }
        return false;
    }
    let has_no_arena_tag =
        server
            .systems
            .social
            .hooks
            .get()
            .check_buff_tag(server, p, TAG_CANNOT_ENTER_ARENA);
    if blocked_buff || has_no_arena_tag {
        if send_errors {
            send_error(p, ERR_INSTANT_GAME_CANNOT_JOIN_BY_BUFF, 0);
        }
        return false;
    }
    if non_seamless {
        if send_errors {
            send_error(p, ERR_INSTANT_GAME_CANNOT_JOIN_BY_NO_SEAMLESS, 0);
        }
        return false;
    }
    if other_block {
        return false;
    }
    // Not in a duel (the C# TODO).
    if server.systems.social.duels.get(p.character_id).is_some() {
        return false;
    }
    // Vehicle or boat is summoned
    let summoned = server.world.world(instance).is_some_and(|w| {
        crate::systems::vehicles::slaves::get_active_slave_by_owner_obj_id(&w, p.obj_id).is_some()
    });
    !summoned
}

#[cfg(test)]
mod round_state_tests {
    use super::*;

    #[test]
    fn pick_buff_window_requires_round_one_before_the_round_opens() {
        let mut st = GameState {
            started: true,
            round: 1,
            round_opens_at_tick_ms: 1_000,
            ..GameState::default()
        };
        assert!(pick_buff_window_open(&st, true, 999));
        assert!(
            !pick_buff_window_open(&st, true, 1_000),
            "window closes at opens-at"
        );
        assert!(
            !pick_buff_window_open(&st, false, 999),
            "no pick buffs authored"
        );
        st.results_sent = true;
        assert!(!pick_buff_window_open(&st, true, 999));
        st.results_sent = false;
        st.round = 2;
        assert!(!pick_buff_window_open(&st, true, 999), "only round 1");
        st.round = 0;
        assert!(!pick_buff_window_open(&st, true, 999));
    }

    #[test]
    fn solo_death_requires_open_round_two_members_and_different_corps() {
        let st = GameState {
            started: true,
            round: 1,
            round_opens_at_tick_ms: 1_000,
            ..GameState::default()
        };
        assert!(solo_death_allowed(
            &st,
            true,
            Some(0),
            Some(1),
            false,
            1_000
        ));
        assert!(!solo_death_allowed(
            &st,
            false,
            Some(0),
            Some(1),
            false,
            1_000
        ));
        assert!(!solo_death_allowed(&st, true, None, Some(1), false, 1_000));
        assert!(!solo_death_allowed(
            &st,
            true,
            Some(0),
            Some(1),
            true,
            1_000
        ));
        assert!(!solo_death_allowed(&st, true, Some(0), Some(1), false, 999));
        let mut restoring = st;
        restoring.restoring_round = true;
        assert!(!solo_death_allowed(
            &restoring,
            true,
            Some(0),
            Some(1),
            false,
            1_000
        ));
    }

    #[test]
    fn solo_round_win_updates_round_wins_and_finishes_on_ends_solo_match() {
        let mut rules = GameRuleSet::default();
        rules.mode = 1;
        rules.corps_size = 1;
        rules.round_win_all_kill_corps = true;
        rules.play_round_count = 3;
        rules.victory_round_win_count = 2;
        let mut st = GameState {
            round: 1,
            started: true,
            ..GameState::default()
        };
        assert_eq!(
            record_solo_round_win(&mut st, corps::CORPS1, &rules),
            (1, 0, 1, false)
        );
        assert_eq!(st.corps1.state, 0);
        st.round = 2;
        assert_eq!(
            record_solo_round_win(&mut st, corps::CORPS2, &rules),
            (1, 1, 2, false)
        );
        st.round = 3;
        assert_eq!(
            record_solo_round_win(&mut st, corps::CORPS1, &rules),
            (2, 1, 3, true)
        );
        assert_eq!(st.corps1.state, victory_state::WIN);
        assert_eq!(st.corps2.state, victory_state::LOSE);
    }

    #[test]
    fn solo_round_gate_blocks_countdown_restore_and_results() {
        let mut st = GameState {
            round: 1,
            round_opens_at_tick_ms: 1_000,
            ..GameState::default()
        };
        assert!(!solo_round_is_open(&st, 999));
        assert!(solo_round_is_open(&st, 1_000));
        st.restoring_round = true;
        assert!(!solo_round_is_open(&st, 1_500));
        st.restoring_round = false;
        st.results_sent = true;
        assert!(!solo_round_is_open(&st, 1_500));
        st.results_sent = false;
        st.round = 0;
        assert!(!solo_round_is_open(&st, 1_500));
    }
}
