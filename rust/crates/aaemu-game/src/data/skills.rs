//! The part of `SkillManager.Load` the character lifecycle needs: `skills` (learning fields),
//! `default_skills`, `passive_buffs`, `buffs` (wire/duration/persistence fields) and the
//! derived `_startAbilitySkills` / `_commonSkills` lists. Effects, plots, modifiers, tags and
//! combat buffs are later phases.

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;

use super::sqlite::for_each_row;

/// `AbilityType.None` (3.5: General=0 .. Trooper=12, None=13).
pub const ABILITY_NONE: u8 = 13;

/// `Skill(template, owner)` level: `(abLevel - AbilityLevel) / LevelStep + 1`, truncated to a
/// byte like the C# cast (`(byte)`). This is the level of a runtime `SkillRun`, NPCs included:
/// their skill levels are deliberately unchanged (an NPC below a skill's `ability_level` still
/// wraps, exactly as in the C#).
pub fn skill_level(ability_level: i32, level_step: i32, ab_level: i32) -> u8 {
    if level_step > 0 {
        ((ab_level - ability_level) / level_step + 1) as u8
    } else {
        1
    }
}

/// [`skill_level`] saturated to `1..=127`, for the level a *character* stores and saves.
///
/// `skills.level` is a signed `TINYINT` and the ability-level 99 skills of the 1.2 data (the
/// retired / login-stage rows, e.g. 10385) are above the level cap 55: the raw formula goes
/// negative and `as u8` turned it into 243, which made every character save fail with MySQL
/// `1264 Out of range value for column 'level'`.
pub fn stored_skill_level(ability_level: i32, level_step: i32, ab_level: i32) -> u8 {
    if level_step > 0 {
        ((ab_level - ability_level) / level_step + 1).clamp(1, i32::from(i8::MAX)) as u8
    } else {
        1
    }
}

/// `SkillTemplate` (subset).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SkillTemplate {
    pub id: u32,
    pub show: bool,
    pub ability_id: u8,
    pub ability_level: i32,
    pub level_step: i32,
    pub skill_points: i32,
    pub auto_learn: bool,
    pub need_learn: bool,
}

impl SkillTemplate {
    /// The level of a skill a character learns and saves (see [`stored_skill_level`]).
    pub fn level_for(&self, ab_level: i32) -> u8 {
        stored_skill_level(self.ability_level, self.level_step, ab_level)
    }
}

/// `DefaultSkill` (3.5 `default_skills` row + the `character_specific` join flag).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DefaultSkill {
    pub id: i32,
    pub skill_id: u32,
    pub slot: u8,
    pub add_to_slot: bool,
    pub skill_active_type_id: i32,
    pub skill_book_category_id: i32,
    /// `EXISTS (SELECT 1 FROM character_default_skills cds WHERE cds.default_skill_id = ds.id)`.
    pub character_specific: bool,
}

/// `PassiveBuffTemplate` (3.5 includes `high_ability_id` and `skill_points`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PassiveBuffTemplate {
    pub id: u32,
    pub ability_id: u8,
    pub level: u8,
    pub buff_id: u32,
    pub high_ability_id: i32,
    pub req_points: i32,
    pub active: bool,
    pub skill_points: i32,
}

/// `SkillManager.HighAbilityData` (`high_abilities` row keyed by `(ability_id, high_ability_id)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HighAbilityData {
    pub id: u32,
    pub capacity: i32,
    pub or_unit_reqs: bool,
}

/// `SkillAuthorityGameData.BuffSwap` (`buff_swap_skills`, keyed by `new_skill_id`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuffSwap {
    pub buff_id: u32,
    pub origin_skill_id: u32,
}

/// `DynamicEffects.AttributeWeight` (`str/dex/sta/int/spi` weights).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SkillAttributeWeight {
    pub str_weight: i32,
    pub dex: i32,
    pub sta: i32,
    pub int_weight: i32,
    pub spi: i32,
}

/// `DynamicEffects.BlessUthstin` (`skill_dynamic_effects` JSON with effect `bless_uthstin`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlessUthstinDynamic {
    pub effect: String,
    pub item_function: String,
    pub rise: i32,
    pub drop: i32,
    pub rise_weight: SkillAttributeWeight,
    pub drop_weight: SkillAttributeWeight,
}

/// `DynamicEffects.ItemSelection` inside a `selective_item` dynamic effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemSelection {
    pub item: u64,
    pub count: i32,
}

/// `DynamicEffects.SelectiveItem` (`skill_dynamic_effects` effect `selective_item`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectiveItemDynamic {
    pub effect: String,
    pub select: i32,
    pub consume_item_count: i32,
    pub item_selections: Vec<ItemSelection>,
}

/// `SkillManager._dynamicEffects` (3.5 `skill_dynamic_effects`).
#[derive(Debug, Clone, Default)]
pub struct DynamicSkillEffects {
    pub selective_items: HashMap<u32, SelectiveItemDynamic>,
    pub bless_uthstins: HashMap<u32, BlessUthstinDynamic>,
}

/// `BuffKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuffKind {
    Good,
    Bad,
    Hidden,
    /// Any other `kind_id` (C# `GetAllBuffs` throws `NotSupportedException` on it).
    Other(i32),
}

impl From<i32> for BuffKind {
    fn from(v: i32) -> Self {
        match v {
            1 => Self::Good,
            2 => Self::Bad,
            3 => Self::Hidden,
            o => Self::Other(o),
        }
    }
}

/// `BuffSaveRuleType`.
pub mod save_rule {
    pub const DONT_SAVE: u32 = 0;
    pub const NORMAL: u32 = 1;
    pub const CHARACTER_PERSISTENT: u32 = 2;
}

/// `BuffStackRule`.
pub mod stack_rule {
    pub const REFRESH: u32 = 1;
    pub const CHARGE_REFRESH: u32 = 2;
    pub const CHARGE_EXTEND: u32 = 3;
    pub const MULTIPLE: u32 = 4;
    pub const EXTEND: u32 = 5;
    pub const INDEPENDENT: u32 = 6;
}

/// `BuffTemplate` (subset).
#[derive(Debug, Clone, PartialEq)]
pub struct BuffTemplate {
    pub id: u32,
    pub kind: BuffKind,
    pub duration: i32,
    pub level_duration: i32,
    pub tick: f64,
    pub stack_rule: u32,
    pub max_stack: i32,
    pub init_min_charge: i32,
    pub save_rule_id: u32,
    pub real_time: bool,
    pub cooldown_skill_id: u32,
    pub fix_ability_level_to_one: bool,
    /// `MaxLifeTime` (0 = unlimited).
    pub max_life_time: u32,
    pub remove_on_source_dead: bool,
    pub init_max_charge: i32,
    pub max_charge: i32,
    /// 3.5 target selection restrictions (`buffs.impossible_*_targeting` / `targeting_*`).
    pub impossible_targeting: bool,
    pub impossible_change_targeting: bool,
    pub targeting_relation_id: u32,
    pub targeting_use_origin_source: bool,
    /// 3.5 `buffs.group_id` / `group_rank` (buff group priority / replacement).
    pub group_id: u32,
    pub group_rank: i32,
}

impl BuffTemplate {
    /// `GetDuration(abLevel)`.
    pub fn get_duration(&self, ab_level: u32) -> i32 {
        (self.level_duration.wrapping_mul(ab_level as i32))
            .wrapping_add(self.duration)
            .max(0)
    }

    /// `ClampDuration(duration)`: clamps to `[0, MaxLifeTime == 0 ? int.MaxValue : Min(MaxLifeTime, int.MaxValue)]`.
    pub fn clamp_duration(&self, duration: i64) -> i32 {
        let limit = if self.max_life_time == 0 {
            i64::from(i32::MAX)
        } else {
            i64::from(self.max_life_time.min(i32::MAX as u32))
        };
        duration.clamp(0, limit) as i32
    }

    /// A template for tests.
    pub fn simple(id: u32, kind: BuffKind) -> Self {
        Self {
            id,
            kind,
            duration: 0,
            level_duration: 0,
            tick: 0.0,
            stack_rule: 0,
            max_stack: 0,
            init_min_charge: 0,
            save_rule_id: 0,
            real_time: false,
            cooldown_skill_id: 0,
            fix_ability_level_to_one: false,
            max_life_time: 0,
            remove_on_source_dead: false,
            init_max_charge: 0,
            max_charge: 0,
            impossible_targeting: false,
            impossible_change_targeting: false,
            targeting_relation_id: 0,
            targeting_use_origin_source: false,
            group_id: 0,
            group_rank: 0,
        }
    }
}

/// `SkillAuthorityGameData.HeirSkill` (3.5): one authored heir-skill successor row joined with
/// its skill template (`heir_skill_details` + `heir_skills` + `skills`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeirSkill {
    pub group_id: u16,
    pub origin_id: u16,
    pub successor_id: u16,
    pub step: u8,
    pub points: u8,
    pub ability: u8,
    pub high_ability: u8,
    pub required_ability_level: u8,
    pub level_step: u8,
}

#[derive(Debug, Clone, Default)]
pub struct SkillData {
    skills: Vec<SkillTemplate>,
    skill_index: HashMap<u32, usize>,
    /// `_defaultSkills.Values` in insertion order.
    pub default_skills: Vec<DefaultSkill>,
    pub passive_buffs: HashMap<u32, PassiveBuffTemplate>,
    pub buffs: HashMap<u32, BuffTemplate>,
    /// `_highAbilityCapacities` keyed by `(ability_id, high_ability_id)`.
    pub high_ability_capacities: HashMap<(u8, u8), HighAbilityData>,
    /// `_dynamicEffects` (`skill_dynamic_effects` JSON: selective items, Bless Uthstin).
    pub dynamic_effects: DynamicSkillEffects,
    /// `buff_swap_skills` keyed by `new_skill_id` (buff / origin skill rows in data order).
    pub buff_swaps: HashMap<u32, Vec<BuffSwap>>,
    /// `SkillAuthorityGameData.ComboTargets`: `special.value1` of `Combo` (48) effects.
    pub combo_targets: std::collections::HashSet<u32>,
    /// 3.5 `FormPassiveGameData`: `buff_passive_buffs` (`buff_id` -> passive buff ids).
    pub buff_passives: HashMap<u32, Vec<u32>>,
    /// `slave_interaction_skills` `(slave_id, skill_id)` set.
    pub slave_interactions: HashSet<(u32, u32)>,
    /// `housing_rebuildings.skill_id` set.
    pub housing_rebuild_skills: HashSet<u32>,
    /// `_characterStartingActionSkills`: `(race, gender)` -> `default_skills.id` rows (in
    /// `default_skill_id` order) from `character_default_skills` joined to `characters`.
    pub character_action_skill_ids: HashMap<(u8, u8), Vec<i32>>,
    /// Authored upper flight pace of each gliding buff, in m/s.
    pub(crate) gliding_fast_speeds: HashMap<u32, f32>,
    /// `_startAbilitySkills` (skill ids, in `_skills` order).
    pub start_ability_skills: HashMap<u8, Vec<u32>>,
    /// `SkillAuthorityGameData.HeirSkills` keyed by successor skill id.
    pub heir_skills: HashMap<u32, HeirSkill>,
    /// `_commonSkills`.
    pub common_skills: Vec<u32>,
    /// Skills with a legitimate client-driven source (see [`CLIENT_SKILL_SOURCES`]).
    client_sourced: HashSet<u32>,
    /// Skills reachable only through an item (`ITEM_SKILL_SOURCES` and no other client source).
    item_only: HashSet<u32>,
    client_contexts: HashMap<u32, ClientSkillSources>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ClientSkillSources {
    pub buffs: Vec<u32>,
    pub items: Vec<u32>,
    pub quest_components: Vec<u32>,
    pub quest: bool,
    pub doodad: bool,
    pub craft: bool,
    pub other_context: bool,
    pub context_free: bool,
}

/// `(table, column)` pairs of the static data that name skills a client may cast without owning
/// them through an ability: doodad interactions, crafts, NPC interactions, slash commands,
/// buff-granted skills, quest-driven skills, item use skills and the housing / shipyard build
/// steps. Mount skills and mount-attached (rider) skills are left out on purpose: they only run
/// through the `Mount` caster path. NPC AI skills (`np_skills`) are not listed either.
pub const CLIENT_SKILL_SOURCES: &[(&str, &str)] = &[
    ("doodad_funcs", "func_skill_id"),
    ("doodad_func_uses", "skill_id"),
    ("doodad_func_fake_uses", "skill_id"),
    ("doodad_func_fake_uses", "fake_skill_id"),
    ("doodad_func_conditional_uses", "skill_id"),
    ("doodad_func_conditional_uses", "fake_skill_id"),
    ("doodad_func_renew_items", "skill_id"),
    ("doodad_func_evidence_item_loots", "skill_id"),
    ("doodad_func_skill_hits", "skill_id"),
    ("sphere_doodad_interacts", "skill_id"),
    ("crafts", "skill_id"),
    ("npc_interactions", "skill_id"),
    ("slash_commands", "skill_id"),
    ("buff_skills", "skill_id"),
    ("quest_act_con_accept_skills", "skill_id"),
    ("quest_act_supply_skills", "skill_id"),
    ("quest_components", "skill_id"),
    ("quest_act_check_timers", "skill_id"),
    ("items", "use_skill_id"),
    ("item_grade_skills", "skill_id"),
    ("housing_build_steps", "skill_id"),
    ("shipyard_steps", "skill_id"),
];

/// The [`CLIENT_SKILL_SOURCES`] entries that reach a skill only through an item use (the
/// `SkillCaster::Item` path, which validates and consumes the item). A skill named here and by
/// no other source must never run as a plain unit cast.
pub const ITEM_SKILL_SOURCES: &[(&str, &str)] =
    &[("items", "use_skill_id"), ("item_grade_skills", "skill_id")];

/// `SpecialEffect` types the 1.2 client casts from its own UI although no source table names
/// them: type 30 `SavePortal`, the Teleport Book's record / rename (skills 11215 / 16841), and
/// type 53 `AttachTo`, the slave action bar's "Take the Passenger Seat" (skill 13863). The
/// portal window (`edit_dialog_handler.alb`) sends a plain `CSStartSkill` with a
/// `SavePortalInfo` object and there is no CS save-portal opcode; the slave action bar
/// (`FUN_393bbb80`) adds 13863 and `FUN_39362f50` sends it as a plain `CSStartSkill`. The
/// effects still enforce their own rules: SavePortal needs the Memory Ink reagent
/// (`skill_reagents`) and only renames the caster's own portal; AttachTo only binds the caster
/// to the target slave. Other special effects (Return, SpawnDoodad, ...) would reopen NPC /
/// event skills and stay out.
pub const CLIENT_SKILL_SPECIAL_EFFECT_SOURCES: &[i32] = &[30, 53];

/// Effect classes whose skills the client casts from its own UI even though no source table
/// names them: the priest's lost-experience prayer (skill 17063 "Offer Prayer",
/// `recover_exp_effects` 1, `need_priest`) is a plain `CSStartSkill` sent by the 1.2 client's
/// priest interaction window (`scriptsbin/x2ui/messageboximpl/message_box_from_npc_interaction.alb`
/// -> `X2Priest:RecoverExp`). 26611 "Full XP Restoration" (`recover_exp_effects` 5) is not cast
/// there: it is the skill of the XP Restoration Scrolls (items 33965 / 33966 / 34024-34029,
/// `items.use_skill_id`), effect 5 has no priest and no labor and a 300 s cooldown, and it was
/// already client-sourced through `items`. The C# `CSStartSkillPacket` ran every template skill
/// here, so the prayer worked there; the effect itself still checks the priest distance and the
/// labor cost.
///
/// `(actual_type, table, column)` selects only the effect rows the client's own UI names: only
/// `recover_exp_effects.need_priest` rows are priest-window casts, while the other rows are item
/// skills already named by `items.use_skill_id`.
pub const CLIENT_SKILL_EFFECT_SOURCES: &[(&str, &str, &str)] =
    &[("RecoverExpEffect", "recover_exp_effects", "need_priest")];

/// Skill ids named by one effect source table: `skill_effects` -> `effects` -> the source table.
///
/// The effect source tables are keyed by `effects.actual_id` (the effect template id, the C#
/// `SkillEffect.Template` key), not by `effects.id`: in the real data `recover_exp_effects` 1 / 5
/// are the `actual_id`s of `effects` 18268 / 39213. Only rows whose `column` flag is `'t'` are
/// casts of the client's own UI.
pub(crate) fn effect_sourced_skills(
    conn: &Connection,
    actual_type: &str,
    table: &str,
    column: &str,
) -> rusqlite::Result<Vec<u32>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT se.skill_id FROM skill_effects se \
         JOIN effects e ON e.id = se.effect_id \
         JOIN {table} ef ON ef.id = e.actual_id \
         WHERE e.actual_type = ?1 AND ef.{column} = 't' AND se.skill_id > 0"
    ))?;
    let mut ids = Vec::new();
    for id in stmt.query_map([actual_type], |r| r.get::<_, i64>(0))? {
        if let Ok(id) = u32::try_from(id?) {
            ids.push(id);
        }
    }
    Ok(ids)
}

impl SkillData {
    /// Whether `id` is named by a client-driven source ([`CLIENT_SKILL_SOURCES`]).
    pub fn is_client_sourced_skill(&self, id: u32) -> bool {
        self.client_sourced.contains(&id)
    }

    pub(crate) fn client_context(&self, id: u32) -> Option<&ClientSkillSources> {
        self.client_contexts.get(&id)
    }

    #[cfg(test)]
    pub(crate) fn set_client_context(&mut self, id: u32, sources: ClientSkillSources) {
        self.add_client_sourced_skill(id);
        self.client_contexts.insert(id, sources);
    }

    /// Whether `id` is reachable only through an item use ([`ITEM_SKILL_SOURCES`]) and no
    /// other client source. Such a skill is only accepted on the `SkillCaster::Item` path.
    pub fn is_item_only_skill(&self, id: u32) -> bool {
        self.item_only.contains(&id)
    }

    /// Marks `id` as client-sourced (tests and fixtures).
    pub fn add_client_sourced_skill(&mut self, id: u32) {
        self.client_sourced.insert(id);
    }

    /// `SkillAuthorityGameData.TryGetHeirSkill(successorId, out skill)`.
    pub fn heir_skill(&self, successor_id: u32) -> Option<&HeirSkill> {
        self.heir_skills.get(&successor_id)
    }

    pub fn skill(&self, id: u32) -> Option<&SkillTemplate> {
        self.skill_index.get(&id).map(|&i| &self.skills[i])
    }

    pub fn buff(&self, id: u32) -> Option<&BuffTemplate> {
        self.buffs.get(&id)
    }

    pub fn passive_buff(&self, id: u32) -> Option<&PassiveBuffTemplate> {
        self.passive_buffs.get(&id)
    }

    /// `SkillManager.TryGetHighAbility(ability, kind, out data)`.
    pub fn try_get_high_ability(&self, ability: u8, kind: u8) -> Option<HighAbilityData> {
        self.high_ability_capacities.get(&(ability, kind)).copied()
    }

    /// `SkillManager.TryGetHighAbilityCapacity(first, second, third, out capacity)`:
    /// `None` when no high-ability capacities were loaded; otherwise the sum of the
    /// distinct non-`None` abilities' kind-1 capacities.
    pub fn try_get_high_ability_capacity(&self, first: u8, second: u8, third: u8) -> Option<i32> {
        if self.high_ability_capacities.is_empty() {
            return None;
        }
        let mut capacity = 0;
        if first != ABILITY_NONE {
            if let Some(d) = self.try_get_high_ability(first, 1) {
                capacity += d.capacity;
            }
        }
        if second != ABILITY_NONE && second != first {
            if let Some(d) = self.try_get_high_ability(second, 1) {
                capacity += d.capacity;
            }
        }
        if third != ABILITY_NONE && third != first && third != second {
            if let Some(d) = self.try_get_high_ability(third, 1) {
                capacity += d.capacity;
            }
        }
        Some(capacity)
    }

    /// `SkillAuthorityGameData.GetBuffSwaps(newSkillId)`.
    pub fn buff_swaps(&self, new_skill_id: u32) -> &[BuffSwap] {
        self.buff_swaps
            .get(&new_skill_id)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// `SkillAuthorityGameData.IsComboTarget(skillId)`.
    pub fn is_combo_target(&self, skill_id: u32) -> bool {
        self.combo_targets.contains(&skill_id)
    }

    /// `FormPassiveGameData.GetGrantedPassives(formBuffId)`.
    pub fn granted_passives(&self, form_buff_id: u32) -> Option<&[u32]> {
        self.buff_passives.get(&form_buff_id).map(Vec::as_slice)
    }

    /// `SkillAuthorityGameData.IsSlaveInteraction(templateId, skillId)`.
    pub fn is_slave_interaction(&self, template_id: u32, skill_id: u32) -> bool {
        self.slave_interactions.contains(&(template_id, skill_id))
    }

    /// `SkillAuthorityGameData.IsHousingRebuildSkill(skillId)`.
    pub fn is_housing_rebuild_skill(&self, skill_id: u32) -> bool {
        self.housing_rebuild_skills.contains(&skill_id)
    }

    /// `SkillManager.GetStartingActionSkills(race, gender)`: shared default action skills
    /// first (data order), then the race/gender-specific ones in `default_skill_id` order.
    pub fn starting_action_defaults(&self, race: u8, gender: u8) -> Vec<DefaultSkill> {
        let mut out: Vec<DefaultSkill> = self
            .default_skills
            .iter()
            .filter(|d| d.add_to_slot && !d.character_specific)
            .copied()
            .collect();
        if let Some(ids) = self.character_action_skill_ids.get(&(race, gender)) {
            for id in ids {
                if let Some(d) = self.default_skills.iter().find(|x| x.id == *id) {
                    out.push(*d);
                }
            }
        }
        out
    }

    /// `GetDefaultSkill(id)`.
    pub fn default_skill(&self, id: u32) -> Option<&DefaultSkill> {
        self.default_skills.iter().find(|d| d.skill_id == id)
    }

    /// `IsDefaultSkill(id)`.
    pub fn is_default_skill(&self, id: u32) -> bool {
        self.default_skill(id).is_some()
    }

    /// `IsCommonSkill(id)`.
    pub fn is_common_skill(&self, id: u32) -> bool {
        self.common_skills.contains(&id)
    }

    /// `GetStartAbilitySkills` (C# indexer: missing ability -> `KeyNotFoundException`).
    pub fn start_ability_skills(&self, ability: u8) -> Option<&[u32]> {
        self.start_ability_skills.get(&ability).map(Vec::as_slice)
    }

    pub fn add_skill(&mut self, t: SkillTemplate) {
        self.skill_index.insert(t.id, self.skills.len());
        self.skills.push(t);
    }

    /// Builds the derived lists (end of `SkillManager.Load`; 3.5 has no `need_learn` column and
    /// derives the groups from `ability_id`).
    pub fn finish(&mut self) {
        self.start_ability_skills.clear();
        self.common_skills.clear();
        for t in self.skills.iter().filter(|t| t.auto_learn) {
            if t.ability_id == 0 {
                if !self.default_skills.iter().any(|d| d.skill_id == t.id) {
                    self.common_skills.push(t.id);
                }
                continue;
            }
            if t.ability_id == ABILITY_NONE || t.ability_level > 1 || !t.show {
                continue;
            }
            self.start_ability_skills
                .entry(t.ability_id)
                .or_default()
                .push(t.id);
        }
    }

    pub fn load(conn: &Connection) -> rusqlite::Result<Self> {
        let mut d = SkillData::default();
        let need_learn_column = conn
            .prepare("SELECT 1 FROM pragma_table_info('skills') WHERE name = 'need_learn'")?
            .exists([])?;
        let mut skills = Vec::new();
        for_each_row(conn, "SELECT * FROM skills", [], |r| {
            let ability_id = r.u8("ability_id")?;
            // 3.5 dropped `need_learn`; the learnable class-tree skills are still the
            // ability-tree ones (kept for the 3.5 authority rules ported in M5).
            let need_learn = if need_learn_column {
                r.bool_str("need_learn")?
            } else {
                ability_id != 0 && ability_id != ABILITY_NONE
            };
            skills.push(SkillTemplate {
                id: r.u32("id")?,
                show: r.bool_str("show")?,
                ability_id,
                ability_level: r.i32("ability_level")?,
                level_step: r.i32("level_step")?,
                skill_points: r.i32("skill_points")?,
                auto_learn: r.bool_str("auto_learn")?,
                need_learn,
            });
            Ok(())
        })?;
        for s in skills {
            if d.skill_index.contains_key(&s.id) {
                return Err(rusqlite::Error::InvalidParameterName(format!(
                    "duplicate skill {} (Dictionary.Add)",
                    s.id
                )));
            }
            d.add_skill(s);
        }
        let mut defaults = Vec::new();
        for_each_row(
            conn,
            "SELECT ds.*, EXISTS (SELECT 1 FROM character_default_skills cds \
             WHERE cds.default_skill_id = ds.id) AS character_specific \
             FROM default_skills ds ORDER BY ds.id",
            [],
            |r| {
                defaults.push(DefaultSkill {
                    id: r.i32("id")?,
                    skill_id: r.u32("skill_id")?,
                    slot: r.u8("slot_index")?,
                    add_to_slot: r.bool_str("add_to_slot")?,
                    skill_active_type_id: r.i32("skill_active_type_id")?,
                    skill_book_category_id: r.i32("skill_book_category_id")?,
                    character_specific: r.bool_str("character_specific")?,
                });
                Ok(())
            },
        )?;
        for ds in defaults {
            if d.skill(ds.skill_id).is_none() {
                tracing::warn!(
                    "Default skill {} references unknown skill id {}; skipping.",
                    ds.id,
                    ds.skill_id
                );
                continue;
            }
            // C# `_defaultSkills.TryAdd(skill.Template.Id, skill)`: first row wins.
            if d.default_skills.iter().any(|x| x.skill_id == ds.skill_id) {
                continue;
            }
            d.default_skills.push(ds);
        }
        // `character_default_skills` joined to `characters`: race/gender-specific starting
        // action skills (only rows whose `default_skills.add_to_slot` is true).
        for_each_row(
            conn,
            "SELECT DISTINCT c.char_race_id, c.char_gender_id, cds.default_skill_id \
             FROM character_default_skills cds \
             JOIN characters c ON c.id = cds.character_id \
             ORDER BY cds.default_skill_id",
            [],
            |r| {
                let race = r.u8("char_race_id")?;
                let gender = r.u8("char_gender_id")?;
                let def_id = r.i32("default_skill_id")?;
                if d.default_skills
                    .iter()
                    .any(|x| x.id == def_id && x.add_to_slot)
                {
                    d.character_action_skill_ids
                        .entry((race, gender))
                        .or_default()
                        .push(def_id);
                }
                Ok(())
            },
        )?;
        for_each_row(conn, "SELECT * FROM passive_buffs", [], |r| {
            let t = PassiveBuffTemplate {
                id: r.u32("id")?,
                ability_id: r.u8("ability_id")?,
                level: r.u8("level")?,
                buff_id: r.u32("buff_id")?,
                high_ability_id: r.i32_or("high_ability_id", 0)?,
                req_points: r.i32("req_points")?,
                active: if r.is_null("active")? {
                    true
                } else {
                    r.bool_str("active")?
                },
                skill_points: r.i32_or("skill_points", 0)?,
            };
            d.passive_buffs.insert(t.id, t);
            Ok(())
        })?;
        // 3.5 `SkillManager.LoadHighAbilityResources`.
        for_each_row(
            conn,
            "SELECT id, ability_id, high_ability_id, max_high_ability_resource, or_unit_reqs \
             FROM high_abilities",
            [],
            |r| {
                let key = (r.u8("ability_id")?, r.u8("high_ability_id")?);
                d.high_ability_capacities.insert(
                    key,
                    HighAbilityData {
                        id: r.u32("id")?,
                        capacity: r.i32("max_high_ability_resource")?,
                        or_unit_reqs: r.bool_str("or_unit_reqs")?,
                    },
                );
                Ok(())
            },
        )?;
        // 3.5 `SkillAuthorityGameData.HeirSkills`: `heir_skill_details` joined to `heir_skills`
        // and `skills`, keyed by successor skill id (`detail.skill_id`). Minimal 1.2 fixtures do
        // not carry the heir tables, so they are optional.
        let heir_tables: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('heir_skills','heir_skill_details')",
            [],
            |r| r.get(0),
        )?;
        if heir_tables == 2 {
            let mut rows = Vec::new();
            for_each_row(
                conn,
                "SELECT heir.id AS group_id, heir.skill_id AS origin_id, detail.skill_id AS successor_id, \
                 heir.step AS step, detail.point AS points, skill.ability_id AS ability, \
                 skill.high_ability_id AS high_ability, skill.ability_level AS required_ability_level, \
                 skill.level_step AS level_step \
                 FROM heir_skill_details detail JOIN heir_skills heir ON heir.id = detail.heir_skill_id \
                 JOIN skills skill ON skill.id = detail.skill_id \
                 WHERE detail.skill_id BETWEEN 1 AND 65535 AND heir.id BETWEEN 1 AND 65535 \
                   AND heir.skill_id BETWEEN 1 AND 65535",
                [],
                |r| {
                    let group_id = r.i32("group_id")?;
                    let origin_id = r.i32("origin_id")?;
                    let successor_id = r.i32("successor_id")?;
                    let to_u16 = |v: i32, column: &'static str| {
                        u16::try_from(v).map_err(|_| {
                            rusqlite::Error::InvalidParameterName(format!(
                                "{column} {v} out of u16 range"
                            ))
                        })
                    };
                    rows.push(HeirSkill {
                        group_id: to_u16(group_id, "group_id")?,
                        origin_id: to_u16(origin_id, "origin_id")?,
                        successor_id: to_u16(successor_id, "successor_id")?,
                        step: r.u8("step")?,
                        points: r.u8("points")?,
                        ability: r.u8("ability")?,
                        high_ability: r.u8("high_ability")?,
                        required_ability_level: r.u8("required_ability_level")?,
                        level_step: r.u8("level_step")?,
                    });
                    Ok(())
                },
            )?;
            for heir in rows {
                if d.heir_skills
                    .insert(u32::from(heir.successor_id), heir)
                    .is_some()
                {
                    return Err(rusqlite::Error::InvalidParameterName(format!(
                        "duplicate heir skill {} (Dictionary.Add)",
                        heir.successor_id
                    )));
                }
            }
        }
        // 3.5 `SkillAuthorityGameData`: `buff_swap_skills` keyed by `new_skill_id`.
        for_each_row(
            conn,
            "SELECT new_skill_id, buff_id, origin_skill_id FROM buff_swap_skills \
             WHERE new_skill_id > 0 AND buff_id > 0 AND origin_skill_id > 0",
            [],
            |r| {
                let new_skill_id = r.u32("new_skill_id")?;
                d.buff_swaps
                    .entry(new_skill_id)
                    .or_default()
                    .push(BuffSwap {
                        buff_id: r.u32("buff_id")?,
                        origin_skill_id: r.u32("origin_skill_id")?,
                    });
                Ok(())
            },
        )?;
        // 3.5 `SkillAuthorityGameData.ComboTargets`: `special.value1` of active Combo effects.
        // Older/test fixtures may omit some of these tables or columns; an absent source simply
        // leaves the set empty.
        let _ = for_each_row(
            conn,
            "SELECT DISTINCT special.value1 \
             FROM special_effects special \
             JOIN effects effect ON effect.actual_type = 'SpecialEffect' AND effect.actual_id = special.id \
             JOIN skill_effects mapping ON mapping.effect_id = effect.id \
             WHERE special.special_effect_type_id = 48 AND special.value1 > 0",
            [],
            |r| {
                let value = r.i64("value1")?;
                if value > 0 {
                    d.combo_targets.insert(value as u32);
                }
                Ok(())
            },
        );
        // 3.5 `FormPassiveGameData`: `buff_passive_buffs` (`buff_id` -> passive buff ids).
        // Older/test fixtures may omit the table; an absent source leaves the map empty.
        let _ = for_each_row(
            conn,
            "SELECT buff_id, passive_buff_id FROM buff_passive_buffs \
             WHERE buff_id > 0 AND passive_buff_id > 0",
            [],
            |r| {
                let form = r.u32("buff_id")?;
                let passive = r.u32("passive_buff_id")?;
                let list = d.buff_passives.entry(form).or_default();
                if !list.contains(&passive) {
                    list.push(passive);
                }
                Ok(())
            },
        );
        // 3.5 `SkillAuthorityGameData`: slave interaction skills / housing rebuild skills.
        // Older/test fixtures may omit these tables; leave the sets empty there.
        let _ = for_each_row(
            conn,
            "SELECT slave_id, skill_id FROM slave_interaction_skills WHERE skill_id > 0",
            [],
            |r| {
                d.slave_interactions
                    .insert((r.u32("slave_id")?, r.u32("skill_id")?));
                Ok(())
            },
        );
        let _ = for_each_row(
            conn,
            "SELECT skill_id FROM housing_rebuildings WHERE skill_id > 0",
            [],
            |r| {
                d.housing_rebuild_skills.insert(r.u32("skill_id")?);
                Ok(())
            },
        );
        // 3.5 `SkillManager` `skill_dynamic_effects` JSON (`selective_item`, `bless_uthstin`).
        for_each_row(
            conn,
            "SELECT effect, skill_id FROM skill_dynamic_effects",
            [],
            |r| {
                let json = r.string("effect")?;
                let skill_id = r.u32("skill_id")?;
                let value: serde_json::Value = serde_json::from_str(&json).map_err(|e| {
                    rusqlite::Error::InvalidParameterName(format!(
                        "skill_dynamic_effects skill {skill_id}: {e}"
                    ))
                })?;
                let effect = value
                    .get("effect")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default();
                match effect {
                    "selective_item" => {
                        let int = |key: &str| {
                            value
                                .get(key)
                                .and_then(serde_json::Value::as_i64)
                                .unwrap_or(0) as i32
                        };
                        let mut item_selections = Vec::new();
                        if let Some(list) = value.get("list").and_then(serde_json::Value::as_array)
                        {
                            for item in list {
                                let item_id = item
                                    .get("item")
                                    .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
                                    .unwrap_or(0);
                                let count =
                                    item.get("count")
                                        .and_then(serde_json::Value::as_i64)
                                        .unwrap_or(0) as i32;
                                item_selections.push(ItemSelection {
                                    item: item_id,
                                    count,
                                });
                            }
                        }
                        d.dynamic_effects.selective_items.insert(
                            skill_id,
                            SelectiveItemDynamic {
                                effect: effect.to_string(),
                                select: int("select"),
                                consume_item_count: int("consume_item_count"),
                                item_selections,
                            },
                        );
                    }
                    "bless_uthstin" => {
                        let parse_weight = |key: &str| {
                            let w = value.get(key);
                            let field = |name: &str| {
                                w.and_then(|v| v.get(name))
                                    .and_then(serde_json::Value::as_i64)
                                    .unwrap_or(0) as i32
                            };
                            SkillAttributeWeight {
                                str_weight: field("str"),
                                dex: field("dex"),
                                sta: field("sta"),
                                int_weight: field("int"),
                                spi: field("spi"),
                            }
                        };
                        d.dynamic_effects
                            .bless_uthstins
                            .entry(skill_id)
                            .or_insert_with(|| BlessUthstinDynamic {
                                effect: effect.to_string(),
                                item_function: value
                                    .get("item_function")
                                    .and_then(serde_json::Value::as_str)
                                    .unwrap_or_default()
                                    .to_string(),
                                rise: value
                                    .get("rise")
                                    .and_then(serde_json::Value::as_i64)
                                    .unwrap_or(0) as i32,
                                drop: value
                                    .get("drop")
                                    .and_then(serde_json::Value::as_i64)
                                    .unwrap_or(0) as i32,
                                rise_weight: parse_weight("riseweight"),
                                drop_weight: parse_weight("dropweight"),
                            });
                    }
                    _ => {}
                }
                Ok(())
            },
        )?;
        for_each_row(conn, "SELECT * FROM buffs", [], |r| {
            let t = BuffTemplate {
                id: r.u32("id")?,
                kind: BuffKind::from(r.i32("kind_id")?),
                duration: r.i32("duration")?,
                level_duration: r.i32("level_duration")?,
                tick: r.f64("tick")?,
                stack_rule: r.u32("stack_rule_id")?,
                max_stack: r.i32("max_stack")?,
                init_min_charge: r.i32("init_min_charge")?,
                save_rule_id: if r.has("save_rule_id") {
                    r.u32("save_rule_id")?
                } else {
                    0
                },
                real_time: if r.has("real_time") {
                    r.bool_str("real_time")?
                } else {
                    false
                },
                cooldown_skill_id: r.u32_or("cooldown_skill_id", 0)?,
                fix_ability_level_to_one: if r.has("fix_ability_level_to_one") {
                    r.bool_str("fix_ability_level_to_one")?
                } else {
                    false
                },
                max_life_time: r.u32_or("max_life_time", 0)?,
                remove_on_source_dead: r.bool_str("remove_on_source_dead")?,
                init_max_charge: r.i32_or("init_max_charge", 0)?,
                max_charge: r.i32_or("max_charge", 0)?,
                impossible_targeting: r.bool_str_or("impossible_targeting", false)?,
                impossible_change_targeting: r.bool_str_or("impossible_change_targeting", false)?,
                targeting_relation_id: r.u32_or("targeting_relation_id", 0)?,
                targeting_use_origin_source: r.bool_str_or("targeting_use_origin_source", false)?,
                group_id: r.u32_or("group_id", 0)?,
                group_rank: r.i32_or("group_rank", 0)?,
            };
            if r.has("gliding") && r.bool_str("gliding")? {
                let speed = r.f32_or("gliding_move_speed_fast", 0.0)?;
                if speed.is_finite() && speed > 0.0 {
                    d.gliding_fast_speeds.insert(t.id, speed);
                }
            }
            d.buffs.insert(t.id, t);
            Ok(())
        })?;
        let mut item_sourced = HashSet::new();
        let mut non_item_sourced = HashSet::new();
        for (table, column) in CLIENT_SKILL_SOURCES {
            // A source table missing from an older compact database only narrows the set.
            let key = match *table {
                "buff_skills" => "buff_id",
                "items" => "id",
                "quest_components" => "CASE WHEN skill_self = 't' THEN id ELSE 0 END",
                _ => "0",
            };
            let sql = format!("SELECT {column}, {key} FROM {table} WHERE {column} > 0");
            let loaded = conn.prepare(&sql).and_then(|mut stmt| {
                let ids = stmt.query_map([], |r| Ok((r.get::<_, u32>(0)?, r.get::<_, u32>(1)?)))?;
                for row in ids {
                    let (id, key) = row?;
                    let context = d.client_contexts.entry(id).or_default();
                    match *table {
                        "buff_skills" => context.buffs.push(key),
                        "items" => context.items.push(key),
                        "crafts" => context.craft = true,
                        "quest_components" => {
                            context.quest = true;
                            if key != 0 {
                                context.quest_components.push(key);
                            }
                        }
                        "quest_act_con_accept_skills"
                        | "quest_act_supply_skills"
                        | "quest_act_check_timers" => context.quest = true,
                        "doodad_func_fake_uses" if *column == "skill_id" => {
                            context.other_context = true;
                        }
                        "doodad_func_skill_hits"
                        | "sphere_doodad_interacts"
                        | "housing_build_steps"
                        | "shipyard_steps"
                        | "npc_interactions"
                        | "item_grade_skills" => context.other_context = true,
                        "slash_commands" => context.context_free = true,
                        _ if table.starts_with("doodad_") => context.doodad = true,
                        _ => context.other_context = true,
                    }
                    d.client_sourced.insert(id);
                    if ITEM_SKILL_SOURCES.contains(&(table, column)) {
                        item_sourced.insert(id);
                    } else {
                        non_item_sourced.insert(id);
                    }
                }
                Ok(())
            });
            if let Err(e) = loaded {
                tracing::warn!("client skill source {table}.{column} not loaded: {e}");
            }
        }
        for special_effect_type_id in CLIENT_SKILL_SPECIAL_EFFECT_SOURCES {
            let loaded = conn
                .prepare(
                    "SELECT DISTINCT se.skill_id FROM skill_effects se \
                     JOIN effects e ON e.id = se.effect_id \
                     JOIN special_effects s ON s.id = e.actual_id AND e.actual_type = 'SpecialEffect' \
                     WHERE s.special_effect_type_id = ?1 AND se.skill_id > 0",
                )
                .and_then(|mut stmt| {
                    let ids = stmt.query_map([special_effect_type_id], |r| r.get::<_, i64>(0))?;
                    for id in ids {
                        if let Ok(id) = u32::try_from(id?) {
                            d.client_sourced.insert(id);
                            non_item_sourced.insert(id);
                            d.client_contexts.entry(id).or_default().context_free = true;
                        }
                    }
                    Ok(())
                });
            if let Err(e) = loaded {
                tracing::warn!(
                    "client skill special effect source {special_effect_type_id} not loaded: {e}"
                );
            }
        }
        for &(actual_type, table, column) in CLIENT_SKILL_EFFECT_SOURCES {
            // The effect table is the C# `SkillManager._effects` key: player recovery skills
            // (the priest's prayer) are reached through the client's own interaction UI.
            match effect_sourced_skills(conn, actual_type, table, column) {
                Ok(ids) => {
                    non_item_sourced.extend(ids.iter().copied());
                    for id in ids {
                        d.client_sourced.insert(id);
                        d.client_contexts.entry(id).or_default().context_free = true;
                    }
                }
                Err(e) => {
                    tracing::warn!("client skill effect source {actual_type} not loaded: {e}")
                }
            }
        }
        let contextual_quest_acts = conn
            .prepare(
                "SELECT c.id, a.skill_id FROM quest_acts qa
             JOIN quest_components c ON c.id = qa.quest_component_id
             JOIN (
                 SELECT id, skill_id, 'QuestActSupplySkill' AS kind FROM quest_act_supply_skills
                 UNION ALL SELECT id, skill_id, 'QuestActCheckTimer' FROM quest_act_check_timers
                     WHERE play_skill = 't' AND is_skill_player = 't'
             ) a ON a.id = qa.act_detail_id AND a.kind = qa.act_detail_type
             WHERE a.skill_id > 0",
            )
            .and_then(|mut stmt| {
                let rows =
                    stmt.query_map([], |r| Ok((r.get::<_, u32>(0)?, r.get::<_, u32>(1)?)))?;
                for row in rows {
                    let (component_id, skill_id) = row?;
                    d.client_contexts
                        .entry(skill_id)
                        .or_default()
                        .quest_components
                        .push(component_id);
                }
                Ok(())
            });
        if let Err(e) = contextual_quest_acts {
            tracing::debug!("client quest skill contexts not loaded: {e}");
        }
        // An item skill that another source also hands to players (doodad / NPC interaction,
        // craft, quest, ...) keeps its plain cast; only the item-exclusive ids are gated.
        d.item_only = item_sourced
            .into_iter()
            .filter(|id| !non_item_sourced.contains(id))
            .collect();
        d.finish();
        Ok(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_skill_level_keeps_the_csharp_byte_and_stored_level_saturates() {
        // NPC / runtime skills: the C# `(byte)` result, unchanged (255 for -1).
        assert_eq!(skill_level(10, 3, 10 - 6), 255);
        assert_eq!(skill_level(1, 3, 55), 19);
        assert_eq!(skill_level(5, 0, 1), 1);
        // Stored character skills (the retired ability_level 99 rows) saturate to a savable level.
        assert_eq!(stored_skill_level(99, 3, 55), 1);
        assert_eq!(stored_skill_level(10, 3, 10 - 6), 1);
        assert_eq!(stored_skill_level(1, 3, 55), 19);
        assert_eq!(stored_skill_level(1, 1, 1000), 127);
        assert_eq!(stored_skill_level(5, 0, 1), 1);
    }

    /// `AAEMU_COMPACT_DB=... cargo test -p aaemu-game item_only_and_save_portal_sources \
    /// -- --ignored`
    #[test]
    #[ignore = "needs AAEMU_COMPACT_DB (read-only)"]
    fn item_only_and_save_portal_sources_real_compact_db() {
        let Ok(path) = std::env::var("AAEMU_COMPACT_DB") else {
            return;
        };
        let conn =
            Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let d = SkillData::load(&conn).unwrap();
        // 26611 "Full XP Restoration" belongs to the XP Restoration Scrolls only.
        assert!(d.is_client_sourced_skill(26611));
        assert!(d.is_item_only_skill(26611));
        // The priest prayer (PR #21's effect source) stays a plain cast, never item-only.
        assert!(d.is_client_sourced_skill(17063));
        assert!(!d.is_item_only_skill(17063));
        // The Teleport Book's record / rename are SavePortal special-effect casts.
        assert!(d.is_client_sourced_skill(11215));
        assert!(d.is_client_sourced_skill(16841));
        assert!(!d.is_item_only_skill(11215));
        assert!(!d.is_item_only_skill(16841));
        // 16387 "Save Location" is also a doodad interaction: still a plain cast.
        assert!(d.is_client_sourced_skill(16387));
        assert!(!d.is_item_only_skill(16387));
        // The slave action bar's passenger seat (AttachTo, special type 53) is a plain cast.
        assert!(d.is_client_sourced_skill(13863));
        assert!(!d.is_item_only_skill(13863));
    }
}
