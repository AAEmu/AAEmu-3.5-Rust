//! Game data: client `Data/compact.sqlite3`, server `Data/*.json` files and the client files
//! (`ClientData` directories / `game_pak`). Ported loaders:
//!
//! * `levels` -> `ExperienceManager`
//! * item templates (`ItemManager.Load`, template part) -> [`items`]
//! * skills / default skills / passive buffs / buff templates (`SkillManager.Load`, subset) ->
//!   [`skills`]
//! * character templates, starting kits, appellations, actabilities, expert limits
//!   (`CharacterManager.Load`) -> [`character_templates`]
//! * factions + localization, zones, recall portals -> [`world_data`]
//! * unit / wearable formulas (`FormulaManager`) -> [`formulas`]
//! * world templates from `game/worlds/*/world.xml` (`WorldManager.Load`) -> [`world_templates`]
//!   via [`client_files`] / [`pak`]
//!
//! As in the C# server (no tolerant loaders), a failing table aborts startup.

pub mod attribute_limits;
pub mod character_templates;
pub mod chat_commands;
pub mod client_files;
pub mod content_configs;
pub mod experience;
pub mod features;
pub mod formulas;
pub mod items;
pub mod pak;
pub mod skills;
pub mod sqlite;
pub mod world_data;
pub mod world_templates;

use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use crate::models::unit_model::UnitCustomModelParams;
use crate::systems::npcs::npc::data::TotalCharacterCustom;

pub use character_templates::CharacterData;
pub use chat_commands::{ChatCommandDefinition, ChatCommands};
pub use content_configs::ContentConfigs;
pub use experience::{ExperienceError, ExperienceTable, HeirLevelTemplate, LevelTemplate};
pub use features::{Feature, FeatureSet, FeatureSetConfig};
pub use formulas::FormulaManager;
pub use items::{ItemData, ItemTemplate};
pub use skills::SkillData;
pub use world_data::{FactionData, Localization, PortalData, ZoneData};
pub use world_templates::{WorldTemplate, WorldTemplates};

/// Opens `Data/compact.sqlite3` read-only and attaches `Data/compact.server.table.sqlite3`
/// (3.5 server tables) as schema `server` when present. Unqualified table names resolve in
/// `main` first and then in the attached database, so existing `conn` queries reach both.
pub fn open_compact_with_server(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let server_path = path.with_file_name("compact.server.table.sqlite3");
    if server_path.is_file() {
        let raw = server_path.to_string_lossy().replace('\\', "/");
        let encoded = raw
            .replace('%', "%25")
            .replace(' ', "%20")
            .replace('?', "%3F")
            .replace('#', "%23");
        conn.execute(
            "ATTACH DATABASE ?1 AS server",
            [format!("file:{encoded}?mode=ro")],
        )?;
    }
    Ok(conn)
}

/// Failure while loading game data.
#[derive(Debug, thiserror::Error)]
pub enum GameDataError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Experience(#[from] ExperienceError),
    #[error(transparent)]
    World(#[from] world_templates::WorldError),
    #[error(transparent)]
    Formula(#[from] formulas::FormulaLoadError),
    #[error("{0}")]
    File(String),
}

#[derive(Debug, Default)]
pub struct GameData {
    /// `content_configs` by id (the client's key), shared by every subsystem.
    pub content_configs: ContentConfigs,
    /// `ExperienceManager`.
    pub experience: ExperienceTable,
    /// `ItemManager` templates.
    pub items: ItemData,
    /// `FeaturesManager.Fsets`.
    pub features: FeatureSet,
    pub chat_commands: ChatCommands,
    pub skills: SkillData,
    pub characters: CharacterData,
    pub factions: FactionData,
    pub zones: ZoneData,
    pub portals: PortalData,
    pub formulas: FormulaManager,
    pub worlds: WorldTemplates,
    /// The phase-3 subsystems' tables (`systems::SystemsData`).
    pub systems: crate::systems::SystemsData,
}

impl GameData {
    /// `characters.default_custom_id` -> `total_character_customs` for a race/gender.
    pub fn default_character_custom(&self, race: u8, gender: u8) -> Option<&TotalCharacterCustom> {
        let template = self.characters.template(race, gender)?;
        if template.default_custom_id == 0 {
            return None;
        }
        self.systems
            .npcs
            .npc
            .total_character_custom(template.default_custom_id)
    }

    /// Recovers a character's appearance when the client supplied no face block
    /// (`UnitCustomModelParams.kind < Face`, e.g. a headless client or an old DB row with `00`).
    /// Starts from `characters.default_custom_id` and, when an equipped hair body part differs
    /// from the default hair, takes `hair_color_id` from a `total_character_customs` row with
    /// that exact hair so the colour material matches the hair mesh on the client.
    pub fn recover_character_model_params(
        &self,
        race: u8,
        gender: u8,
        equipped_hair: u32,
    ) -> Option<UnitCustomModelParams> {
        let default = self.default_character_custom(race, gender)?;
        let mut params = default.model_params();
        if equipped_hair > 0 && equipped_hair != default.hair_id {
            let model_id = self.characters.template(race, gender)?.model_id;
            if let Some(tc) = self
                .systems
                .npcs
                .npc
                .total_character_customs
                .iter()
                .find(|tc| tc.model_id == model_id && tc.hair_id == equipped_hair)
            {
                params.hair_color_id = tc.hair_color_id;
            }
        }
        Some(params)
    }

    /// Loads everything from `<app_path>/Data/compact.sqlite3` (read-only), the server data files
    /// and the client data sources (`ClientData.Sources`).
    pub fn load(
        app_path: &Path,
        client_sources: &[String],
        language: &str,
        profile: crate::config::ServerProfile,
    ) -> Result<Self, GameDataError> {
        let path = app_path.join("Data").join("compact.sqlite3");
        let conn = open_compact_with_server(&path)?;

        let content_configs = ContentConfigs::load(&conn)?;
        let chat_commands = ChatCommands::load(&conn)?;
        let mut experience = ExperienceTable::from_templates(
            experience::load_level_rows(&conn)?,
            profile.player_level_cap(),
        )?;
        experience.load_heir_levels(experience::load_heir_level_rows(&conn)?);
        let server = {
            let server_path = app_path.join("Data").join("compact.server.table.sqlite3");
            if server_path.is_file() {
                Some(Connection::open_with_flags(
                    &server_path,
                    OpenFlags::SQLITE_OPEN_READ_ONLY,
                )?)
            } else {
                tracing::warn!(
                    "compact.server.table.sqlite3 not found next to compact.sqlite3: server tables not loaded"
                );
                None
            }
        };
        let mut items = ItemData::load(&conn)?;
        if let Some(server) = &server {
            items.load_server_tables(server)?;
        }
        let localization = Localization::load(&conn, language)?;
        let factions = FactionData::load(&conn, &localization)?;
        let zones = ZoneData::load(&conn)?;
        let skills = SkillData::load(&conn)?;
        let formulas = FormulaManager::load(&conn)?;

        let files = client_files::ClientFileManager::from_sources(client_sources, app_path);
        let worlds = WorldTemplates::load(&files, app_path)?;
        let main_world = worlds.get_world_template_by_name("main_world");
        let mut characters = CharacterData::load(
            &conn,
            app_path,
            |x, y| worlds.get_zone_id(main_world, x, y),
            worlds.default_world_template_id(),
        )?;
        if let Some(server) = &server {
            characters.load_server_tables(server)?;
        }
        let portals = PortalData::load(&conn, app_path, &localization)?;
        let systems = crate::systems::SystemsData::load(&crate::systems::DataLoadCtx {
            conn: &conn,
            app_path,
            files: &files,
            language,
        })?;

        let mut features =
            FeatureSet::initialized(experience.max_player_level(), experience.max_mate_level());
        // The client feature bit follows the era profile; `Configurations/FeatureSet.json`
        // (`FeatureSet::apply_config`) can still override it.
        features.set(Feature::Nations, profile.player_nations());
        features.set(Feature::Siege, profile.sieges());
        let data = GameData {
            content_configs,
            features,
            chat_commands,
            experience,
            items,
            skills,
            characters,
            factions,
            zones,
            portals,
            formulas,
            worlds,
            systems,
        };
        tracing::info!(
            "Game data loaded: max level {}/{}, {} item templates, {} worlds, fsets {}",
            data.experience.max_player_level(),
            data.experience.max_mate_level(),
            data.items.templates.len(),
            data.worlds.templates().len(),
            data.features
        );
        Ok(data)
    }

    /// Game data with no tables loaded (unit tests): level caps 0, no templates.
    pub fn empty() -> Self {
        GameData {
            features: FeatureSet::initialized(0, 0),
            ..GameData::default()
        }
    }

    pub fn item_template(&self, id: u32) -> Option<&ItemTemplate> {
        self.items.template(id)
    }
}

#[cfg(test)]
mod real_db_tests {
    //! Loads the real 3.5 `compact.sqlite3` when `AAEMU_COMPACT_DB` points at it
    //! (`cargo test -p aaemu-game real_compact_db -- --ignored`).
    use super::*;

    #[test]
    #[ignore = "needs AAEMU_COMPACT_DB"]
    fn real_compact_db() {
        let Ok(path) = std::env::var("AAEMU_COMPACT_DB") else {
            return;
        };
        let conn = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let mut exp =
            ExperienceTable::from_templates(experience::load_level_rows(&conn).unwrap(), 55)
                .unwrap();
        exp.load_heir_levels(experience::load_heir_level_rows(&conn).unwrap());
        let items = ItemData::load(&conn).unwrap();
        let loc = Localization::load(&conn, "en_us").unwrap();
        let factions = FactionData::load(&conn, &loc).unwrap();
        let zones = ZoneData::load(&conn).unwrap();
        let skills = SkillData::load(&conn).unwrap();
        let formulas = FormulaManager::load(&conn).unwrap();
        let app = Path::new(&path).parent().unwrap().parent().unwrap();
        let chars = CharacterData::load(&conn, app, |_, _| 0, 0).unwrap();
        let portals = PortalData::load(&conn, app, &loc).unwrap();
        // Every phase-3 subsystem's loaders (client files: none here).
        let files = client_files::ClientFileManager::from_sources(&[], app);
        let _systems = crate::systems::SystemsData::load(&crate::systems::DataLoadCtx {
            conn: &conn,
            app_path: app,
            files: &files,
            language: "en_us",
        })
        .unwrap();
        let stats = crate::models::stats::CharacterStats::compute(&formulas, 1);
        let stats50 = crate::models::stats::CharacterStats::compute(&formulas, 50);
        eprintln!(
            "levels {} items {} grades {} factions {} relations {} zones {} groups {} conflicts {} skills default {} passive {} buffs {} templates {} ability kits {} actabilities {} recalls {} stats1 {:?} stats50 {:?}",
            exp.max_player_level(),
            items.templates.len(),
            items.grades.len(),
            factions.factions.len(),
            factions.relations.len(),
            zones.zones.len(),
            zones.groups.len(),
            zones.conflicts.len(),
            skills.default_skills.len(),
            skills.passive_buffs.len(),
            skills.buffs.len(),
            chars.templates.len(),
            chars.ability_items.len(),
            chars.actabilities.len(),
            portals.recalls.len(),
            stats,
            stats50,
        );
        assert!(items.grade(0).is_some());
        assert!(skills.buff(8_000_011).is_some() && skills.buff(8_000_012).is_some());
        assert!(skills.buff(crate::models::buff::BUFF_LOGGED_ON).is_some());
        assert!(stats.max_hp > 0 && stats.max_mp > 0);
    }
}
