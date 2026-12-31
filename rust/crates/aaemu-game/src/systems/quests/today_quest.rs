//! `TodayQuestGameData`: 3.5 TodayAssignment / Merit Quest definitions from
//! `today_quest_steps`, `today_quest_groups`, `today_quest_group_quests`,
//! `today_quest_goals` and `today_quest_goal_items`.

use std::collections::HashMap;

use rusqlite::Connection;

use crate::data::sqlite::for_each_row;

/// `TodayQuestStepData` (`today_quest_steps`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TodayQuestStepData {
    pub id: u32,
    pub real_step: u32,
    pub name: String,
    pub description: String,
    pub icon_id: u32,
    pub expedition_only: bool,
    pub family_only: bool,
    pub expedition_level_min: i32,
    pub expedition_level_max: i32,
    pub family_level_min: i32,
    pub family_level_max: i32,
    pub item_id: u32,
    pub item_num: i32,
    pub or_unit_reqs: bool,
}

/// `TodayQuestGroupData` (`today_quest_groups` + `today_quest_group_quests`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TodayQuestGroupData {
    pub id: u32,
    pub step_id: u32,
    pub name: String,
    pub description: String,
    pub automatic_restart: bool,
    pub expedition_level_min: i32,
    pub expedition_level_max: i32,
    pub or_unit_reqs: bool,
    pub quest_ids: Vec<u32>,
}

/// `TodayQuestGoalItemData` (`today_quest_goal_items`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TodayQuestGoalItemData {
    pub id: u32,
    pub goal: i32,
    pub item_id: u32,
    pub item_num: i32,
}

/// `TodayQuestGoalData` (`today_quest_goals` + its goal items).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TodayQuestGoalData {
    pub id: u32,
    pub level: i32,
    pub comment: String,
    pub items: Vec<TodayQuestGoalItemData>,
}

/// `TodayQuestGameData` (loaded from `compact.sqlite3`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TodayQuestGameData {
    steps: Vec<TodayQuestStepData>,
    groups: Vec<TodayQuestGroupData>,
    goals: Vec<TodayQuestGoalData>,
}

impl TodayQuestGameData {
    /// `TodayQuestGameData.Load`: booleans are read as `GetInt32(col) != 0` in the C#.
    pub fn load(conn: &Connection) -> rusqlite::Result<Self> {
        let mut d = Self::default();

        for_each_row(
            conn,
            "SELECT * FROM today_quest_steps ORDER BY real_step",
            [],
            |r| {
                let step = TodayQuestStepData {
                    id: r.u32("id")?,
                    real_step: r.u32("real_step")?,
                    name: r.string("name")?,
                    description: r.string("description")?,
                    icon_id: r.u32("icon_id")?,
                    expedition_only: r.i32("expedition_only")? != 0,
                    family_only: r.i32("family_only")? != 0,
                    expedition_level_min: r.i32("expedition_level_min")?,
                    expedition_level_max: r.i32("expedition_level_max")?,
                    family_level_min: r.i32("family_level_min")?,
                    family_level_max: r.i32("family_level_max")?,
                    item_id: r.u32("item_id")?,
                    item_num: r.i32("item_num")?,
                    or_unit_reqs: r.i32("or_unit_reqs")? != 0,
                };
                if let Some(slot) = d.steps.iter_mut().find(|s| s.id == step.id) {
                    *slot = step;
                } else {
                    d.steps.push(step);
                }
                Ok(())
            },
        )?;

        let mut group_quests: HashMap<u32, Vec<u32>> = HashMap::new();
        for_each_row(
            conn,
            "SELECT * FROM today_quest_group_quests ORDER BY today_quest_group_id",
            [],
            |r| {
                group_quests
                    .entry(r.u32("today_quest_group_id")?)
                    .or_default()
                    .push(r.u32("quest_context_id")?);
                Ok(())
            },
        )?;
        for_each_row(
            conn,
            "SELECT * FROM today_quest_groups ORDER BY id",
            [],
            |r| {
                let id = r.u32("id")?;
                let group = TodayQuestGroupData {
                    id,
                    step_id: r.u32("step_id")?,
                    name: r.string("name")?,
                    description: r.string("description")?,
                    automatic_restart: r.i32("automatic_restart")? != 0,
                    expedition_level_min: r.i32("expedition_level_min")?,
                    expedition_level_max: r.i32("expedition_level_max")?,
                    or_unit_reqs: r.i32("or_unit_reqs")? != 0,
                    quest_ids: group_quests.get(&id).cloned().unwrap_or_default(),
                };
                if let Some(slot) = d.groups.iter_mut().find(|g| g.id == group.id) {
                    *slot = group;
                } else {
                    d.groups.push(group);
                }
                Ok(())
            },
        )?;

        let mut goal_items: HashMap<u32, Vec<TodayQuestGoalItemData>> = HashMap::new();
        for_each_row(
            conn,
            "SELECT * FROM today_quest_goal_items ORDER BY today_quest_goal_id, goal, id",
            [],
            |r| {
                goal_items
                    .entry(r.u32("today_quest_goal_id")?)
                    .or_default()
                    .push(TodayQuestGoalItemData {
                        id: r.u32("id")?,
                        goal: r.i32("goal")?,
                        item_id: r.u32("item_id")?,
                        item_num: r.i32("item_num")?,
                    });
                Ok(())
            },
        )?;
        for_each_row(
            conn,
            "SELECT * FROM today_quest_goals ORDER BY level",
            [],
            |r| {
                let id = r.u32("id")?;
                d.goals.push(TodayQuestGoalData {
                    id,
                    level: r.i32("level")?,
                    comment: r.string("comment")?,
                    items: goal_items.get(&id).cloned().unwrap_or_default(),
                });
                Ok(())
            },
        )?;
        Ok(d)
    }

    pub fn steps(&self) -> &[TodayQuestStepData] {
        &self.steps
    }

    pub fn groups(&self) -> &[TodayQuestGroupData] {
        &self.groups
    }

    pub fn goals(&self) -> &[TodayQuestGoalData] {
        &self.goals
    }

    /// `GetStep(stepId)`.
    pub fn get_step(&self, step_id: u32) -> Option<&TodayQuestStepData> {
        self.steps.iter().find(|s| s.id == step_id)
    }

    /// `GetStepByRealStep(realStep)`: first row in `ORDER BY real_step` order.
    pub fn get_step_by_real_step(&self, real_step: u32) -> Option<&TodayQuestStepData> {
        self.steps.iter().find(|s| s.real_step == real_step)
    }

    /// `GetGroup(groupId)`.
    pub fn get_group(&self, group_id: u32) -> Option<&TodayQuestGroupData> {
        self.groups.iter().find(|g| g.id == group_id)
    }

    /// `GetGroups(stepId)`: groups of a step in `ORDER BY id` order.
    pub fn get_groups(&self, step_id: u32) -> Vec<&TodayQuestGroupData> {
        self.groups
            .iter()
            .filter(|g| g.step_id == step_id)
            .collect()
    }

    /// `GetGoalForLevel(characterLevel)`: first goal whose upper level bracket contains the
    /// level, else the last authored bracket.
    pub fn get_goal_for_level(&self, character_level: i32) -> Option<&TodayQuestGoalData> {
        self.goals
            .iter()
            .find(|g| character_level <= g.level)
            .or_else(|| self.goals.last())
    }

    /// `GetGoal(goalId)`: first authored goal with this id.
    pub fn get_goal(&self, goal_id: u32) -> Option<&TodayQuestGoalData> {
        self.goals.iter().find(|g| g.id == goal_id)
    }
}
