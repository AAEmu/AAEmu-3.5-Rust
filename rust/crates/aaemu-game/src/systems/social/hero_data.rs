//! `HeroGameData`: hero conditions, grades, rewards, bonuses, hero definitions, schedules
//! and reputation reward/reset tables (hero election event data).

use std::collections::HashMap;

use rusqlite::Connection;

use crate::data::sqlite::for_each_row;

/// `HeroCondition` (`hero_conditions`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeroCondition {
    pub id: u32,
    pub candidate_mail_body: String,
    pub election_mail_body: String,
    pub hero_bonus_mail_body: String,
    pub hero_candidate_min_level: i32,
    pub hero_candidate_min_point: i32,
    pub hero_candidate_scope: i32,
    pub hero_new_period_title: String,
    pub leadership_ranking_scope: i32,
    pub votable_leadership_point: i32,
    pub votable_level: i32,
    pub voting_day_title: String,
    pub voting_day_desc: String,
}

/// `HeroGrade` (`hero_grades`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeroGrade {
    pub id: u32,
    pub name: String,
}

/// `HeroReward` (`hero_rewards`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeroReward {
    pub id: u32,
    pub hero_grade_id: u32,
    pub item_count: i32,
    pub item_grade_id: i32,
    pub item_id: u32,
    pub ranking: i32,
    pub top_faction_id: u32,
}

/// `HeroBonus` (`hero_bonuses`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeroBonus {
    pub id: u32,
    pub item_count: i32,
    pub item_grade_id: i32,
    pub item_id: u32,
    pub leadership_point: i32,
    pub mobilization_order_count: i32,
}

/// `HeroDefinition` (`heros`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeroDefinition {
    pub id: u32,
    pub hero_condition_id: u32,
}

/// `HeroSchedule` (`hero_schedules`; `start`/`end` are unix seconds).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeroSchedule {
    pub id: u32,
    pub start: i64,
    pub end: i64,
    pub event_id: u32,
    pub hero_id: u32,
}

/// `ReputationReward` (`reputation_rewards`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ReputationReward {
    pub id: u32,
    pub leadership_point: i32,
    pub percent: f64,
}

/// `ReputationReset` (`reputation_resets`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReputationReset {
    pub id: u32,
    pub time: i32,
}

/// C#-dictionary-like storage: assignment keeps the original insertion position for an
/// existing key and appends new keys (the `Dictionary<TKey,T>` behavior the C# loaders use).
#[derive(Debug, Clone)]
struct InsertionMap<T> {
    order: Vec<u32>,
    values: HashMap<u32, T>,
}

impl<T> Default for InsertionMap<T> {
    fn default() -> Self {
        Self {
            order: Vec::new(),
            values: HashMap::new(),
        }
    }
}

impl<T> InsertionMap<T> {
    fn insert(&mut self, id: u32, value: T) {
        if self.values.insert(id, value).is_none() {
            self.order.push(id);
        }
    }

    fn get(&self, id: u32) -> Option<&T> {
        self.values.get(&id)
    }

    fn iter(&self) -> impl Iterator<Item = &T> {
        self.order.iter().filter_map(|id| self.values.get(id))
    }

    fn len(&self) -> usize {
        self.order.len()
    }
}

/// `HeroGameData` (loaded from `compact.sqlite3`).
#[derive(Debug, Clone, Default)]
pub struct HeroGameData {
    conditions: InsertionMap<HeroCondition>,
    grades: InsertionMap<HeroGrade>,
    rewards: InsertionMap<HeroReward>,
    bonuses: InsertionMap<HeroBonus>,
    heroes: InsertionMap<HeroDefinition>,
    schedules: InsertionMap<HeroSchedule>,
    reputation_rewards: InsertionMap<ReputationReward>,
    reputation_resets: InsertionMap<ReputationReset>,
}

impl HeroGameData {
    /// `HeroGameData.Load`.
    pub fn load(conn: &Connection) -> rusqlite::Result<Self> {
        let mut d = Self::default();
        for_each_row(conn, "SELECT * FROM hero_conditions", [], |r| {
            let v = HeroCondition {
                id: r.u32("id")?,
                candidate_mail_body: r.string("candidate_mail_body")?,
                election_mail_body: r.string("election_mail_body")?,
                hero_bonus_mail_body: r.string("hero_bonus_mail_body")?,
                hero_candidate_min_level: r.i32("hero_candidate_min_level")?,
                hero_candidate_min_point: r.i32("hero_candidate_min_point")?,
                hero_candidate_scope: r.i32("hero_candidate_scope")?,
                hero_new_period_title: r.string("hero_new_period_title")?,
                leadership_ranking_scope: r.i32("leadership_ranking_scope")?,
                votable_leadership_point: r.i32("votable_leadership_point")?,
                votable_level: r.i32("votable_level")?,
                voting_day_title: r.string("voting_day_title")?,
                voting_day_desc: r.string("voting_dey_desc")?,
            };
            d.conditions.insert(v.id, v);
            Ok(())
        })?;
        for_each_row(conn, "SELECT * FROM hero_grades", [], |r| {
            let v = HeroGrade {
                id: r.u32("id")?,
                name: r.string("name")?,
            };
            d.grades.insert(v.id, v);
            Ok(())
        })?;
        for_each_row(conn, "SELECT * FROM hero_rewards", [], |r| {
            let v = HeroReward {
                id: r.u32("id")?,
                hero_grade_id: r.u32("hero_grade_id")?,
                item_count: r.i32("item_count")?,
                item_grade_id: r.i32("item_grade_id")?,
                item_id: r.u32("item_id")?,
                ranking: r.i32("ranking")?,
                top_faction_id: r.u32("top_faction_id")?,
            };
            d.rewards.insert(v.id, v);
            Ok(())
        })?;
        for_each_row(conn, "SELECT * FROM hero_bonuses", [], |r| {
            let v = HeroBonus {
                id: r.u32("id")?,
                item_count: r.i32("item_count")?,
                item_grade_id: r.i32("item_grade_id")?,
                item_id: r.u32("item_id")?,
                leadership_point: r.i32("leadership_point")?,
                mobilization_order_count: r.i32("mobilization_order_count")?,
            };
            d.bonuses.insert(v.id, v);
            Ok(())
        })?;
        for_each_row(conn, "SELECT * FROM heros", [], |r| {
            let v = HeroDefinition {
                id: r.u32("id")?,
                hero_condition_id: r.u32("hero_condition_id")?,
            };
            d.heroes.insert(v.id, v);
            Ok(())
        })?;
        for_each_row(conn, "SELECT * FROM hero_schedules", [], |r| {
            let v = HeroSchedule {
                id: r.u32("id")?,
                start: r.f64("start")? as i64,
                end: r.f64("end")? as i64,
                event_id: r.u32("event_id")?,
                hero_id: r.u32("hero_id")?,
            };
            d.schedules.insert(v.id, v);
            Ok(())
        })?;
        for_each_row(conn, "SELECT * FROM reputation_rewards", [], |r| {
            let v = ReputationReward {
                id: r.u32("id")?,
                leadership_point: r.i32("leadership_point")?,
                percent: r.f64("percent")?,
            };
            d.reputation_rewards.insert(v.id, v);
            Ok(())
        })?;
        for_each_row(conn, "SELECT * FROM reputation_resets", [], |r| {
            let v = ReputationReset {
                id: r.u32("id")?,
                time: r.i32("time")?,
            };
            d.reputation_resets.insert(v.id, v);
            Ok(())
        })?;
        Ok(d)
    }

    pub fn all_schedules(&self) -> impl Iterator<Item = &HeroSchedule> {
        self.schedules.iter()
    }
    pub fn all_heroes(&self) -> impl Iterator<Item = &HeroDefinition> {
        self.heroes.iter()
    }
    pub fn all_grades(&self) -> impl Iterator<Item = &HeroGrade> {
        self.grades.iter()
    }
    pub fn all_conditions(&self) -> impl Iterator<Item = &HeroCondition> {
        self.conditions.iter()
    }
    pub fn all_bonuses(&self) -> impl Iterator<Item = &HeroBonus> {
        self.bonuses.iter()
    }
    pub fn all_rewards(&self) -> impl Iterator<Item = &HeroReward> {
        self.rewards.iter()
    }
    pub fn all_reputation_rewards(&self) -> impl Iterator<Item = &ReputationReward> {
        self.reputation_rewards.iter()
    }
    pub fn all_reputation_resets(&self) -> impl Iterator<Item = &ReputationReset> {
        self.reputation_resets.iter()
    }
    pub fn count_conditions(&self) -> usize {
        self.conditions.len()
    }
    pub fn count_grades(&self) -> usize {
        self.grades.len()
    }
    pub fn count_rewards(&self) -> usize {
        self.rewards.len()
    }
    pub fn count_bonuses(&self) -> usize {
        self.bonuses.len()
    }
    pub fn count_heroes(&self) -> usize {
        self.heroes.len()
    }
    pub fn count_schedules(&self) -> usize {
        self.schedules.len()
    }
    pub fn count_reputation_rewards(&self) -> usize {
        self.reputation_rewards.len()
    }
    pub fn count_reputation_resets(&self) -> usize {
        self.reputation_resets.len()
    }

    pub fn get_condition(&self, id: u32) -> Option<&HeroCondition> {
        self.conditions.get(id)
    }
    pub fn get_grade(&self, id: u32) -> Option<&HeroGrade> {
        self.grades.get(id)
    }
    pub fn get_reward(&self, id: u32) -> Option<&HeroReward> {
        self.rewards.get(id)
    }
    pub fn get_bonus(&self, id: u32) -> Option<&HeroBonus> {
        self.bonuses.get(id)
    }
    pub fn get_hero(&self, id: u32) -> Option<&HeroDefinition> {
        self.heroes.get(id)
    }
    pub fn get_schedule(&self, id: u32) -> Option<&HeroSchedule> {
        self.schedules.get(id)
    }
    pub fn get_reputation_reward(&self, id: u32) -> Option<&ReputationReward> {
        self.reputation_rewards.get(id)
    }
    pub fn get_reputation_reset(&self, id: u32) -> Option<&ReputationReset> {
        self.reputation_resets.get(id)
    }

    /// `GetSchedulesInRange(eventId, fromUnix, toUnix)` (insertion order).
    pub fn get_schedules_in_range(
        &self,
        event_id: u32,
        from_unix: i64,
        to_unix: i64,
    ) -> Vec<&HeroSchedule> {
        self.schedules
            .iter()
            .filter(|s| s.event_id == event_id && s.start <= to_unix && s.end >= from_unix)
            .collect()
    }

    /// `GetActiveSchedules(unixNow, eventId)` ordered by `(EventId, Start)` (stable).
    pub fn get_active_schedules(&self, unix_now: i64, event_id: Option<u32>) -> Vec<&HeroSchedule> {
        let mut out: Vec<&HeroSchedule> = self
            .schedules
            .iter()
            .filter(|s| {
                s.start <= unix_now
                    && s.end >= unix_now
                    && event_id.is_none_or(|id| s.event_id == id)
            })
            .collect();
        out.sort_by_key(|s| (s.event_id, s.start));
        out
    }

    /// `GetCurrentSchedule(eventId, unixNow)`: first matching row in insertion order.
    pub fn get_current_schedule(&self, event_id: u32, unix_now: i64) -> Option<&HeroSchedule> {
        self.schedules
            .iter()
            .find(|s| s.event_id == event_id && s.start <= unix_now && s.end >= unix_now)
    }

    /// `GetNextSchedule(eventId, unixNow)`: earliest `Start > now` (stable).
    pub fn get_next_schedule(&self, event_id: u32, unix_now: i64) -> Option<&HeroSchedule> {
        self.schedules
            .iter()
            .filter(|s| s.event_id == event_id && s.start > unix_now)
            .min_by_key(|s| s.start)
    }

    /// `GetCurrentHero(eventId, unixNow)`.
    pub fn get_current_hero(&self, event_id: u32, unix_now: i64) -> Option<&HeroDefinition> {
        let schedule = self.get_current_schedule(event_id, unix_now)?;
        self.get_hero(schedule.hero_id)
    }

    /// `GetCurrentHeroCondition(eventId, unixNow)`.
    pub fn get_current_hero_condition(
        &self,
        event_id: u32,
        unix_now: i64,
    ) -> Option<&HeroCondition> {
        let hero = self.get_current_hero(event_id, unix_now)?;
        self.get_condition(hero.hero_condition_id)
    }

    /// `GetRewardsForFaction(topFactionId, gradeId)`: player-created nations (ids 1001+)
    /// share faction 166's reward template; ordered by `(HeroGradeId, Ranking)` (stable).
    pub fn get_rewards_for_faction(
        &self,
        top_faction_id: u32,
        grade_id: Option<u32>,
    ) -> Vec<&HeroReward> {
        let lookup_faction = if top_faction_id >= 1001 {
            166
        } else {
            top_faction_id
        };
        let mut out: Vec<&HeroReward> = self
            .rewards
            .iter()
            .filter(|r| {
                (r.top_faction_id == top_faction_id || r.top_faction_id == lookup_faction)
                    && grade_id.is_none_or(|g| r.hero_grade_id == g)
            })
            .collect();
        out.sort_by_key(|r| (r.hero_grade_id, r.ranking));
        out
    }
}
