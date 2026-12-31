//! `CharacterManager.Load`: character templates (`characters`, `item_body_parts`,
//! `character_buffs`), starting equipment / supplies (`character_supplies`,
//! `character_equip_packs`, `equip_pack_cloths`, `equip_pack_weapons`), `bag_expands`,
//! `appellations`, `actability_groups`, `actability_categories`, `expert_limits`,
//! `expand_expert_limits` and `Data/CharTemplates.json` (spawn positions, bag sizes).

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use rusqlite::Connection;
use serde::Deserialize;

use super::sqlite::for_each_row;
use super::world_data::parse_lenient_json;
use super::world_templates::WorldSpawnPosition;
use super::GameDataError;

/// `CharacterTemplate`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CharacterTemplate {
    pub race: u8,
    pub gender: u8,
    pub creatable: bool,
    pub model_id: u32,
    pub faction_id: u32,
    pub zone_id: u32,
    pub return_district_id: u32,
    pub resurrection_district_id: u32,
    // 3.5 `characters` preview / voice / face columns.
    pub default_custom_id: u32,
    pub default_fx_voice_sound_pack_id: u32,
    pub default_system_voice_sound_pack_id: u32,
    pub face_item_id: u32,
    pub fight_preview_cloth_pack_id: u32,
    pub fight_preview_weapon_pack_id: u32,
    pub love_preview_cloth_pack_id: u32,
    pub love_preview_weapon_pack_id: u32,
    pub magic_preview_cloth_pack_id: u32,
    pub magic_preview_weapon_pack_id: u32,
    pub preview_cloth_pack_id: u32,
    pub wild_preview_cloth_pack_id: u32,
    pub wild_preview_weapon_pack_id: u32,
    pub spawn_position: WorldSpawnPosition,
    /// Default body parts (`slot_type_id - 23` -> item id), equipment slots 19..=25.
    pub items: [u32; 7],
    pub buffs: Vec<u32>,
    pub num_inventory_slot: u8,
    pub num_bank_slot: i16,
}

/// `EquipItemsTemplate` (item id, grade) per equipment slot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EquipItemsTemplate {
    pub headgear: (u32, u8),
    pub necklace: (u32, u8),
    pub shirt: (u32, u8),
    pub belt: (u32, u8),
    pub pants: (u32, u8),
    pub gloves: (u32, u8),
    pub shoes: (u32, u8),
    pub bracelet: (u32, u8),
    pub back: (u32, u8),
    pub cosplay: (u32, u8),
    pub undershirts: (u32, u8),
    pub underpants: (u32, u8),
    pub mainhand: (u32, u8),
    pub offhand: (u32, u8),
    pub ranged: (u32, u8),
    pub musical: (u32, u8),
}

/// `AbilitySupplyItem`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AbilitySupplyItem {
    pub id: u32,
    pub amount: i32,
    pub grade: u8,
}

/// `AbilityItems`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AbilityItems {
    pub ability: u8,
    pub items: EquipItemsTemplate,
    pub supplies: Vec<AbilitySupplyItem>,
}

/// `ActabilityTemplate`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ActabilityTemplate {
    pub id: u32,
    pub name: String,
    pub unit_attribute_id: i32,
}

/// `ExpertLimit`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExpertLimit {
    pub id: u32,
    pub up_limit: i32,
    pub expert_limit_count: u8,
    pub advantage: i32,
    pub cast_advantage: i32,
    pub exp_multiplier: i32,
    pub show: bool,
}

impl Default for ExpertLimit {
    fn default() -> Self {
        Self {
            id: 0,
            up_limit: 0,
            expert_limit_count: 0,
            advantage: 0,
            cast_advantage: 0,
            exp_multiplier: 0,
            show: true,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct CharacterData {
    /// Shared by every unit belonging to this GameServer, including non-characters.
    pub unit_attribute_limits: Arc<super::attribute_limits::UnitAttributeLimits>,
    /// Permanent pStat contribution ranges; the contribution feature is still unimplemented.
    pub p_stat_limits: super::attribute_limits::CharacterPStatLimits,
    /// keyed by `16 * gender + race`.
    pub templates: HashMap<u8, CharacterTemplate>,
    pub ability_items: HashMap<u8, AbilityItems>,
    /// Ability ids with an authored starting cloth and weapon pack.
    pub starting_abilities: HashSet<u8>,
    /// `default_action_bar_actions` in id order: (item id, action slot). The 1.2 client loads
    /// the table itself; the server uses it to place the starter supplies at the authored slots.
    pub default_action_bar_actions: Vec<(u32, u8)>,
    /// `_appellations` (id -> buff id).
    pub appellations: HashMap<u32, u32>,
    /// `_actabilities` in insertion order.
    pub actabilities: Vec<ActabilityTemplate>,
    /// `_actabilitiesCategories` (id -> group id).
    pub actability_categories: HashMap<u32, u32>,
    /// `_expertLimits` by step.
    pub expert_limits: Vec<ExpertLimit>,
    /// `blocked_texts` rows with `check_name`; independent of the configured name regex.
    pub blocked_names: Vec<BlockedName>,
    /// `allowed_name_chars`: the one-character rows the 1.2 client accepts in a character name
    /// (ASCII letters are always accepted). Empty when the table is missing, which disables the
    /// whitelist.
    pub allowed_name_chars: Vec<char>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockedName {
    pub text: String,
    pub partial_match: bool,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "PascalCase")]
struct JsonPos {
    zone_id: u32,
    x: f32,
    y: f32,
    z: f32,
    yaw: f32,
    pitch: f32,
    roll: f32,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "PascalCase")]
struct CharacterTemplateConfig {
    id: u32,
    name: String,
    pos: Option<JsonPos>,
    num_inventory_slot: u8,
    num_bank_slot: i16,
}

/// `float.DegToRad()`.
/// `NumericExtensions.DegToRad(float)`: `MathF.PI / 180f * val` (that evaluation order: `v * PI
/// / 180` rounds differently and the client sees a different spawn yaw).
fn deg_to_rad(v: f32) -> f32 {
    std::f32::consts::PI / 180.0 * v
}

impl CharacterData {
    /// `GetTemplate(race, gender)`.
    pub fn template(&self, race: u8, gender: u8) -> Option<&CharacterTemplate> {
        self.templates
            .get(&(16u8.wrapping_mul(gender).wrapping_add(race)))
            // The packed key alone aliases malformed race/gender bytes (e.g. gender 17).
            .filter(|t| t.race == race && t.gender == gender)
    }

    pub fn actability(&self, id: u32) -> Option<&ActabilityTemplate> {
        self.actabilities.iter().find(|a| a.id == id)
    }

    /// `GetActabilityIdByCategoryId(id)`: the actability of the category's group (0 when the
    /// category or the actability is unknown).
    pub fn actability_id_by_category_id(&self, id: u32) -> u32 {
        self.actability_categories
            .get(&id)
            .and_then(|&group_id| self.actability(group_id))
            .map_or(0, |a| a.id)
    }

    /// `GetExpertLimit(step)`.
    pub fn expert_limit(&self, step: usize) -> Option<&ExpertLimit> {
        self.expert_limits.get(step)
    }

    /// 3.5 `Actability.GetExpMultiplier()` (`expert_limits.exp_mul` is a percentage bonus;
    /// rank 4 has 60 = +60 %). Falls back to the 1.2 table when no row exists for the step.
    pub fn actability_exp_multiplier(&self, step: u8) -> f32 {
        if let Some(limit) = self.expert_limit(usize::from(step)) {
            return (1.0 + limit.exp_multiplier as f32 / 100.0).max(0.0);
        }
        const FALLBACK: [f32; 8] = [1.0; 8];
        FALLBACK[usize::from(step).min(FALLBACK.len() - 1)]
    }

    /// 3.5 `Actability.GetLaborCostMultiplier()` (`expert_limits.advantage` is a percentage
    /// discount, clamped to 1 %..100 %).
    pub fn actability_labor_cost_multiplier(&self, step: u8) -> f32 {
        if let Some(limit) = self.expert_limit(usize::from(step)) {
            return (1.0 - limit.advantage as f32 / 100.0).clamp(0.01, 1.0);
        }
        const FALLBACK: [f32; 8] = [1.0, 1.0, 0.95, 0.90, 0.85, 0.80, 0.77, 0.77];
        FALLBACK[usize::from(step).min(FALLBACK.len() - 1)]
    }

    /// 3.5 `Actability.GetProductionTimeMultiplier()` (`expert_limits.cast_adv` percentage
    /// reduction, clamped to 1 %..100 %).
    pub fn actability_production_time_multiplier(&self, step: u8) -> f32 {
        if let Some(limit) = self.expert_limit(usize::from(step)) {
            return (1.0 - limit.cast_advantage as f32 / 100.0).clamp(0.01, 1.0);
        }
        const FALLBACK: [f32; 8] = [1.0, 1.0, 0.95, 0.90, 0.85, 0.80, 0.77, 0.77];
        FALLBACK[usize::from(step).min(FALLBACK.len() - 1)]
    }

    /// 3.5 `Actability.GetLootMultiplier()`.
    pub fn actability_loot_multiplier(&self, step: u8) -> f32 {
        self.actability_exp_multiplier(step)
    }

    /// `CharacterManager.Load`. `zone_of` is
    /// `WorldManager.GetZoneId(GetWorldTemplateByName("main_world"), x, y)` and
    /// `default_world_id` `WorldManager.DefaultWorldTemplateId`.
    pub fn load(
        conn: &Connection,
        app_path: &Path,
        zone_of: impl Fn(f32, f32) -> u32,
        default_world_id: u32,
    ) -> Result<Self, GameDataError> {
        let mut d = CharacterData {
            unit_attribute_limits: Arc::new(super::attribute_limits::UnitAttributeLimits::load(
                conn,
            )?),
            p_stat_limits: super::attribute_limits::CharacterPStatLimits::load(conn)?,
            blocked_names: load_blocked_names(conn)?,
            allowed_name_chars: load_allowed_name_chars(conn)?,
            ..CharacterData::default()
        };
        let mut temp: HashMap<u32, u8> = HashMap::new();
        let mut rows = Vec::new();
        for_each_row(conn, "SELECT * FROM characters", [], |r| {
            let opt = |col: &str| -> rusqlite::Result<u32> {
                if r.has(col) {
                    r.u32_or(col, 0)
                } else {
                    Ok(0)
                }
            };
            rows.push((
                r.u32("id")?,
                CharacterTemplate {
                    race: r.u8("char_race_id")?,
                    gender: r.u8("char_gender_id")?,
                    creatable: r.bool_str("creatable")?,
                    model_id: r.u32("model_id")?,
                    faction_id: r.u32("faction_id")?,
                    zone_id: r.u32("starting_zone_id")?,
                    return_district_id: r.u32("default_return_district_id")?,
                    resurrection_district_id: r.u32("default_resurrection_district_id")?,
                    default_custom_id: opt("default_custom_id")?,
                    default_fx_voice_sound_pack_id: opt("default_fx_voice_sound_pack_id")?,
                    default_system_voice_sound_pack_id: opt("default_system_voice_sound_pack_id")?,
                    face_item_id: opt("face_item_id")?,
                    fight_preview_cloth_pack_id: opt("fight_preview_cloth_pack_id")?,
                    fight_preview_weapon_pack_id: opt("fight_preview_weapon_pack_id")?,
                    love_preview_cloth_pack_id: opt("love_preview_cloth_pack_id")?,
                    love_preview_weapon_pack_id: opt("love_preview_weapon_pack_id")?,
                    magic_preview_cloth_pack_id: opt("magic_preview_cloth_pack_id")?,
                    magic_preview_weapon_pack_id: opt("magic_preview_weapon_pack_id")?,
                    preview_cloth_pack_id: opt("preview_cloth_pack_id")?,
                    wild_preview_cloth_pack_id: opt("wild_preview_cloth_pack_id")?,
                    wild_preview_weapon_pack_id: opt("wild_preview_weapon_pack_id")?,
                    ..CharacterTemplate::default()
                },
            ));
            Ok(())
        })?;
        for (id, mut t) in rows {
            for_each_row(
                conn,
                "SELECT * FROM item_body_parts WHERE model_id=?1 AND item_id IS NOT NULL",
                [t.model_id],
                |r| {
                    let item_id = r.u32_or("item_id", 0)?;
                    let slot = r.i32("slot_type_id")? - 23;
                    // 3.5 has slots outside the 7 authored outfit slots (e.g. 34); the C#
                    // logs a warning and ignores them (`if (slot >= 0 && slot < Items.Length)`).
                    match usize::try_from(slot).ok().filter(|&s| s < 7) {
                        Some(slot) => t.items[slot] = item_id,
                        None => tracing::warn!(
                            "item_body_parts invalid slot {} for model_id {}",
                            slot + 23,
                            t.model_id
                        ),
                    }
                    Ok(())
                },
            )?;
            let key = 16u8.wrapping_mul(t.gender).wrapping_add(t.race);
            // 3.5 `characters` has repeated race/gender rows; the C# `TryAdd` keeps the first.
            match d.templates.entry(key) {
                std::collections::hash_map::Entry::Occupied(_) => {
                    tracing::warn!("duplicate character template {key}: keeping the first row");
                }
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(t);
                }
            }
            temp.entry(id).or_insert(key);
        }
        for_each_row(conn, "SELECT * FROM character_buffs", [], |r| {
            let character_id = r.u32("character_id")?;
            let buff_id = r.u32("buff_id")?;
            let key = temp.get(&character_id).ok_or_else(|| {
                rusqlite::Error::InvalidParameterName(format!(
                    "character_buffs: unknown character {character_id}"
                ))
            })?;
            d.templates
                .get_mut(key)
                .expect("template exists")
                .buffs
                .push(buff_id);
            Ok(())
        })?;
        for_each_row(conn, "SELECT * FROM character_supplies", [], |r| {
            let ability = r.u8("ability_id")?;
            d.ability_items
                .entry(ability)
                .or_default()
                .supplies
                .push(AbilitySupplyItem {
                    id: r.u32("item_id")?,
                    amount: r.i32("amount")?,
                    grade: r.u8("grade_id")?,
                });
            Ok(())
        })?;
        // 3.5 moved `default_action_bar_actions` to `compact.server.table.sqlite3` (the C#
        // 3.5 CharacterManager does not read it; the server places starters sequentially).
        // Load it from `compact.sqlite3` when present (1.2 / synthetic dbs); the server-table
        // rows are attached by `load_server_tables`.
        if conn
            .prepare("SELECT 1 FROM default_action_bar_actions LIMIT 0")
            .is_ok()
        {
            load_default_action_bar_actions(&mut d, conn)?;
        }
        let mut packs = Vec::new();
        for_each_row(conn, "SELECT * FROM character_equip_packs", [], |r| {
            packs.push((
                r.u8("ability_id")?,
                r.u32_or("newbie_cloth_pack_id", 0)?,
                r.u32_or("newbie_weapon_pack_id", 0)?,
            ));
            Ok(())
        })?;
        for (ability, cloth, weapon) in packs {
            if cloth != 0 && weapon != 0 {
                d.starting_abilities.insert(ability);
            }
            let mut items = EquipItemsTemplate::default();
            if cloth > 0 {
                for_each_row(
                    conn,
                    "SELECT * FROM equip_pack_cloths WHERE id=?1",
                    [cloth],
                    |r| {
                        let p = |a: &str, b: &str| -> rusqlite::Result<(u32, u8)> {
                            Ok((r.u32(a)?, r.u8(b)?))
                        };
                        items.headgear = p("headgear_id", "headgear_grade_id")?;
                        items.necklace = p("necklace_id", "necklace_grade_id")?;
                        items.shirt = p("shirt_id", "shirt_grade_id")?;
                        items.belt = p("belt_id", "belt_grade_id")?;
                        items.pants = p("pants_id", "pants_grade_id")?;
                        items.gloves = p("glove_id", "glove_grade_id")?;
                        items.shoes = p("shoes_id", "shoes_grade_id")?;
                        items.bracelet = p("bracelet_id", "bracelet_grade_id")?;
                        items.back = p("back_id", "back_grade_id")?;
                        items.cosplay = p("cosplay_id", "cosplay_grade_id")?;
                        items.undershirts = p("undershirt_id", "undershirt_grade_id")?;
                        items.underpants = p("underpants_id", "underpants_grade_id")?;
                        Ok(())
                    },
                )?;
            }
            if weapon > 0 {
                for_each_row(
                    conn,
                    "SELECT * FROM equip_pack_weapons WHERE id=?1",
                    [weapon],
                    |r| {
                        let p = |a: &str, b: &str| -> rusqlite::Result<(u32, u8)> {
                            Ok((r.u32(a)?, r.u8(b)?))
                        };
                        items.mainhand = p("mainhand_id", "mainhand_grade_id")?;
                        items.offhand = p("offhand_id", "offhand_grade_id")?;
                        items.ranged = p("ranged_id", "ranged_grade_id")?;
                        items.musical = p("musical_id", "musical_grade_id")?;
                        Ok(())
                    },
                )?;
            }
            // C#: `_abilityItems.Add(template.Ability, template)` throws when character_supplies
            // already created an entry for the ability.
            if d.ability_items.contains_key(&ability) {
                return Err(GameDataError::File(format!(
                    "CharacterManager: duplicate ability items for ability {ability}"
                )));
            }
            d.ability_items.insert(
                ability,
                AbilityItems {
                    ability,
                    items,
                    supplies: Vec::new(),
                },
            );
        }
        for_each_row(conn, "SELECT id, buff_id FROM appellations", [], |r| {
            d.appellations.insert(r.u32("id")?, r.u32_or("buff_id", 0)?);
            Ok(())
        })?;
        for_each_row(conn, "SELECT * FROM actability_groups", [], |r| {
            d.actabilities.push(ActabilityTemplate {
                id: r.u32("id")?,
                name: r.string("name")?,
                unit_attribute_id: r.i32("unit_attr_id")?,
            });
            Ok(())
        })?;
        for_each_row(conn, "SELECT * FROM actability_categories", [], |r| {
            d.actability_categories
                .insert(r.u32("id")?, r.u32("group_id")?);
            Ok(())
        })?;
        for_each_row(
            conn,
            "SELECT * FROM expert_limits ORDER BY up_limit ASC",
            [],
            |r| {
                d.expert_limits.push(ExpertLimit {
                    id: r.u32("id")?,
                    up_limit: r.i32("up_limit")?,
                    expert_limit_count: r.u8("expert_limit")?,
                    advantage: r.i32_or("advantage", 0)?,
                    cast_advantage: r.i32_or("cast_adv", 0)?,
                    exp_multiplier: r.i32_or("exp_mul", 0)?,
                    show: r.bool_str("show")?,
                });
                Ok(())
            },
        )?;

        let path = app_path.join("Data").join("CharTemplates.json");
        let content = std::fs::read_to_string(&path).unwrap_or_default();
        if content.trim().is_empty() {
            return Err(GameDataError::File(format!(
                "File {} doesn't exists or is empty.",
                path.display()
            )));
        }
        let configs: Vec<CharacterTemplateConfig> = parse_lenient_json(&content).map_err(|e| {
            GameDataError::File(format!(
                "CharacterManager: Error parsing {} file ({e})",
                path.display()
            ))
        })?;
        for cfg in configs {
            let pos = cfg.pos.unwrap_or_default();
            let point = WorldSpawnPosition {
                // Recalculate ZoneId as this isn't included in the config
                zone_id: zone_of(pos.x, pos.y),
                x: pos.x,
                y: pos.y,
                z: pos.z,
                roll: deg_to_rad(pos.roll),
                pitch: deg_to_rad(pos.pitch),
                yaw: deg_to_rad(pos.yaw),
                world_id: default_world_id,
            };
            let _ = pos.zone_id;
            let _ = &cfg.name;
            for gender in [1u8, 2] {
                let key = (16 * gender).wrapping_add(cfg.id as u8);
                let t = d.templates.get_mut(&key).ok_or_else(|| {
                    GameDataError::File(format!("CharTemplates.json: no template {key}"))
                })?;
                t.spawn_position = point;
                t.num_inventory_slot = cfg.num_inventory_slot;
                t.num_bank_slot = cfg.num_bank_slot;
            }
        }
        tracing::info!("Loaded {} character templates", d.templates.len());
        Ok(d)
    }
}

impl CharacterData {
    /// Server-table (`compact.server.table.sqlite3`) rows: 3.5 keeps
    /// `default_action_bar_actions` there. Reloads it when the table exists.
    pub fn load_server_tables(&mut self, conn: &Connection) -> rusqlite::Result<()> {
        if conn
            .prepare("SELECT 1 FROM default_action_bar_actions LIMIT 0")
            .is_ok()
        {
            self.default_action_bar_actions.clear();
            load_default_action_bar_actions(self, conn)?;
        }
        Ok(())
    }
}

fn load_default_action_bar_actions(
    d: &mut CharacterData,
    conn: &Connection,
) -> rusqlite::Result<()> {
    for_each_row(
        conn,
        "SELECT * FROM default_action_bar_actions ORDER BY id",
        [],
        |r| {
            d.default_action_bar_actions
                .push((r.u32("item_id")?, r.u8("slot_index")?));
            Ok(())
        },
    )
}

/// `allowed_name_chars` (native 1.2 `FUN_39572620`): one character per row. A missing table or a
/// malformed / NULL row is skipped instead of failing the catalog; the whitelist then stays off.
fn load_allowed_name_chars(conn: &Connection) -> Result<Vec<char>, GameDataError> {
    let exists: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='allowed_name_chars'",
        [],
        |r| r.get(0),
    )?;
    if exists == 0 {
        return Ok(Vec::new());
    }
    let mut chars = Vec::new();
    for_each_row(conn, "SELECT * FROM allowed_name_chars", [], |r| {
        let text = r.string_or("char", "")?;
        let mut it = text.chars();
        match (it.next(), it.next()) {
            (Some(ch), None) => chars.push(ch),
            _ => tracing::warn!("allowed_name_chars: skipping {text:?} (not one character)"),
        }
        Ok(())
    })?;
    Ok(chars)
}

fn load_blocked_names(conn: &Connection) -> Result<Vec<BlockedName>, GameDataError> {
    let mut names = Vec::new();
    for_each_row(conn, "SELECT * FROM blocked_texts", [], |r| {
        if r.bool_str("check_name")? {
            names.push(BlockedName {
                text: r.string("utf8str")?,
                partial_match: r.bool_str("partial_match")?,
            });
        }
        Ok(())
    })?;
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lobby_blocked_names_load_only_check_name_and_preserve_partial_match() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE blocked_texts (check_name TEXT, check_chat TEXT, partial_match TEXT, utf8str TEXT);
             INSERT INTO blocked_texts VALUES
                ('t', 'f', 't', 'Admin'), ('1', 'f', 'f', 'GM'),
                ('f', 't', 't', 'ChatOnly'), ('f', 'f', 'f', 'Ignored');",
        )
        .unwrap();
        assert_eq!(
            load_blocked_names(&conn).unwrap(),
            vec![
                BlockedName {
                    text: "Admin".into(),
                    partial_match: true
                },
                BlockedName {
                    text: "GM".into(),
                    partial_match: false
                },
            ]
        );
    }

    #[test]
    fn allowed_name_chars_load_one_character_rows_and_skip_malformed_rows() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE allowed_name_chars (id INT, char TEXT, bytes INT);
             INSERT INTO allowed_name_chars VALUES
                (1, 'a', 1), (2, '가', 3), (3, 'ab', 2), (4, '', 0), (5, 'Z', 1),
                (6, NULL, 0);",
        )
        .unwrap();
        assert_eq!(
            load_allowed_name_chars(&conn).unwrap(),
            vec!['a', '가', 'Z']
        );
    }

    #[test]
    fn allowed_name_chars_missing_table_is_not_fatal() {
        let conn = Connection::open_in_memory().unwrap();
        assert!(load_allowed_name_chars(&conn).unwrap().is_empty());
    }

    #[test]
    #[ignore = "needs AAEMU_COMPACT_DB (read-only)"]
    fn lobby_rules_real_compact_db() {
        let Ok(path) = std::env::var("AAEMU_COMPACT_DB") else {
            return;
        };
        let conn =
            Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("app");
        let data = CharacterData::load(&conn, &app, |_, _| 0, 0).unwrap();
        assert_eq!(
            data.starting_abilities,
            [1, 5, 6, 7, 8, 10].into_iter().collect()
        );
        for (race, gender) in [(1, 1), (1, 2), (4, 1), (4, 2), (5, 1), (5, 2)] {
            assert!(data.template(race, gender).unwrap().creatable);
        }
        for (race, gender) in [(2, 2), (3, 1), (3, 2), (7, 1), (8, 1)] {
            assert!(!data.template(race, gender).unwrap().creatable);
        }
        assert!(data
            .blocked_names
            .iter()
            .any(|n| n.text == "Admin" && n.partial_match));
        assert!(data
            .blocked_names
            .iter()
            .any(|n| n.text == "GM" && !n.partial_match));
        // Shipped 1.2 data: the authored starter action bar (services-misc#7).
        assert_eq!(
            data.default_action_bar_actions,
            vec![(18791, 10), (18792, 11), (4045, 12)]
        );
        // Shipped 1.2 data: lowercase Latin and Hangul syllables, no digits.
        assert!(data.allowed_name_chars.contains(&'a'));
        assert!(data.allowed_name_chars.contains(&'가'));
        assert!(!data.allowed_name_chars.contains(&'1'));
        assert!(!data.allowed_name_chars.contains(&'А'));
    }
}

#[cfg(test)]
mod actability_multiplier_tests {
    use super::{CharacterData, ExpertLimit};

    fn limit(exp_mul: i32, advantage: i32, cast_adv: i32) -> ExpertLimit {
        ExpertLimit {
            exp_multiplier: exp_mul,
            advantage,
            cast_advantage: cast_adv,
            ..ExpertLimit::default()
        }
    }

    #[test]
    fn authored_expert_limits_drive_the_3_5_actability_multipliers() {
        let mut data = CharacterData::default();
        data.expert_limits = vec![
            limit(0, 0, 0),
            limit(20, 5, 3),
            limit(60, 15, 6),
            limit(-150, 120, 120),
        ];
        assert_eq!(data.actability_exp_multiplier(0), 1.0);
        assert_eq!(data.actability_exp_multiplier(1), 1.2);
        assert_eq!(data.actability_exp_multiplier(2), 1.6);
        assert_eq!(data.actability_labor_cost_multiplier(1), 0.95);
        assert_eq!(data.actability_labor_cost_multiplier(2), 0.85);
        assert_eq!(data.actability_production_time_multiplier(1), 0.97);
        assert_eq!(data.actability_production_time_multiplier(2), 0.94);
        assert_eq!(data.actability_loot_multiplier(2), 1.6);
        // C# Math.Max(0, ...) and Math.Clamp(..., 0.01, 1).
        assert_eq!(data.actability_exp_multiplier(3), 0.0);
        assert_eq!(data.actability_labor_cost_multiplier(3), 0.01);
        assert_eq!(data.actability_production_time_multiplier(3), 0.01);
    }

    #[test]
    fn missing_expert_limit_rows_keep_the_1_2_fallbacks() {
        let data = CharacterData::default();
        assert_eq!(data.actability_exp_multiplier(4), 1.0);
        assert_eq!(data.actability_labor_cost_multiplier(4), 0.85);
        assert_eq!(data.actability_production_time_multiplier(4), 0.85);
        assert_eq!(data.actability_labor_cost_multiplier(99), 0.77);
    }
}
