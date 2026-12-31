//! Ports of `AAEmu.Commons.Utils.DB.MySQL` (connection settings / factory) and
//! `AAEmu.Commons.Utils.Updater.MySqlDatabaseUpdater` (3.5 journal-based schema migrations:
//! `SQL/updates/*_<module>*.sql`, baseline recognition, replay-safe / transactional directives
//! and unsafe-statement rejection).
//!
//! The C# `MySQL` class kept a global connection string set by `SetConfiguration`; here the
//! options are a value ([`connect_options`]) the caller keeps. `DefaultCommandTimeout = 180`,
//! `AllowZeroDateTime` / `ConvertZeroDateTime` have no sqlx equivalent.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};
use sqlx::mysql::{MySqlConnectOptions, MySqlPoolOptions, MySqlSslMode};
use sqlx::{Connection, Executor, MySql, MySqlConnection, MySqlPool, Transaction};

use crate::file_manager;
use crate::models::MySqlConnectionSettings;

/// `MySQL.SetConfiguration`: connection options from settings (`None` → `root@localhost:3306`,
/// empty password and database), SSL preferred, utf8.
pub fn connect_options(settings: Option<&MySqlConnectionSettings>) -> MySqlConnectOptions {
    let opts = match settings {
        Some(s) => MySqlConnectOptions::new()
            .host(&s.host)
            .port(s.port)
            .username(&s.user)
            .password(&s.password)
            .database(&s.database),
        None => MySqlConnectOptions::new()
            .host("localhost")
            .port(3306)
            .username("root")
            .password(""),
    };
    opts.ssl_mode(MySqlSslMode::Preferred).charset("utf8")
}

/// Connection pool with the C# pooling settings (min 0, max 10, lifetime 600 s). Lazy: no
/// connection is made until first use.
pub fn create_pool(options: MySqlConnectOptions) -> MySqlPool {
    MySqlPoolOptions::new()
        .min_connections(0)
        .max_connections(10)
        .max_lifetime(Duration::from_secs(600))
        .connect_lazy_with(options)
}

/// `MySQL.CreateConnection`: opens a dedicated connection, logging failures.
pub async fn create_connection(
    options: &MySqlConnectOptions,
) -> Result<MySqlConnection, sqlx::Error> {
    MySqlConnection::connect_with(options)
        .await
        .inspect_err(|e| {
            tracing::error!("Error on DB connect: {e}");
        })
}

// ---- MySqlDatabaseUpdater --------------------------------------------------------------------

#[derive(Debug, thiserror::Error)]
pub enum UpdaterError {
    #[error(transparent)]
    Db(#[from] sqlx::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("console input failed: {0}")]
    Input(String),
    #[error("{0}")]
    Rejected(String),
    #[error("{0}")]
    InvalidUpdate(String),
    #[error("{0}")]
    UpdateFailed(String),
}

/// `MySqlDatabaseUpdater.ExecutionStarted`: recorded before a non-transactional,
/// non-replay-safe update runs, so a crash leaves evidence that the schema may be partial.
pub const EXECUTION_STARTED: &str = "Execution started; completion was not confirmed.";
/// `-- AAEmu: replay-safe`: the update can be re-run after a crash.
pub const REPLAY_SAFE_DIRECTIVE: &str = "-- AAEmu: replay-safe";
/// `-- AAEmu: transactional`: the update runs inside a transaction with its journal record.
pub const TRANSACTIONAL_DIRECTIVE: &str = "-- AAEmu: transactional";
/// `MySqlDatabaseUpdater.LegacyBaselineRecord`: the marker old versions wrote for every
/// discovered script on a journal-less import; only baseline files are trusted under it.
pub const LEGACY_BASELINE_RECORD: &str = "Initialized";

/// `MySqlDatabaseUpdater.CreateUpdatesTable` (3.5).
pub const CREATE_UPDATES_TABLE_SQL: &str = "CREATE TABLE IF NOT EXISTS `updates` (\n  \
    `script_name` varchar(255) NOT NULL,\n  \
    `installed` tinyint NOT NULL DEFAULT '0',\n  \
    `install_date` datetime NOT NULL,\n  \
    `last_error` text NOT NULL,\n  \
    PRIMARY KEY (`script_name`)\n\
    ) ENGINE=InnoDB COMMENT='Table containing SQL update script information' COLLATE='utf8mb4_general_ci'";

/// `mysql-bootstrap-baseline.txt` (the scripts already present in an old journal-less schema).
const BOOTSTRAP_BASELINE: &str = include_str!("mysql-bootstrap-baseline.txt");

/// `MySqlDatabaseUpdater.CheckUnversionedBaseline` for `aaemu_login`.
const LOGIN_BASELINE_CHECK_SQL: &str =
    "SELECT COUNT(*) = 4 FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = DATABASE() AND \
    ((TABLE_NAME = 'users' AND COLUMN_NAME IN ('banned', 'ban_reason', 'korea_challenge_hash')) \
     OR (TABLE_NAME = 'user_2fa' AND COLUMN_NAME = 'enabled_methods'))";
/// `MySqlDatabaseUpdater.CheckUnversionedBaseline` for `aaemu_game`.
const GAME_BASELINE_CHECK_SQL: &str = "SELECT COUNT(*) = 11 FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = DATABASE() AND \
    ((TABLE_NAME = 'characters' AND COLUMN_NAME IN ('died_in_pvp', 'died_in_pvp_war_zone', 'penaltied_exp', 'heir_exp')) \
     OR (TABLE_NAME = 'character_active_buffs' AND COLUMN_NAME IN ('caster_kind', 'caster_life')) \
     OR (TABLE_NAME = 'accounts' AND COLUMN_NAME IN ('auction_post_allowed', 'auction_post_changed_at')) \
     OR (TABLE_NAME IN ('character_high_abilities', 'skill_active_types') AND COLUMN_NAME = 'owner') \
     OR (TABLE_NAME = 'character_skill_cooldowns' AND COLUMN_NAME = 'character_id'))";

/// One journal row of the `updates` table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JournalRecord {
    pub installed: bool,
    pub last_error: String,
}

/// One script to run, with the `last_error` of its journal row (`""` if never attempted).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingUpdate {
    pub name: String,
    pub path: PathBuf,
    pub last_error: String,
}

/// `BelongsToModule`: a timestamped `<date>_<module>[_...].sql` or plain `<module>.sql` file.
pub fn belongs_to_module(name: &str, module_name: &str) -> bool {
    let Some(token) = name.find('_') else {
        return false;
    };
    if !name.ends_with(".sql") {
        return false;
    }
    let rest = &name[token + 1..];
    rest.starts_with(&format!("{module_name}_")) || rest == format!("{module_name}.sql")
}

/// The baseline filenames (lower-cased), as `MySqlDatabaseUpdater.ReadBaseline` reads them.
pub fn baseline_names() -> HashSet<String> {
    BOOTSTRAP_BASELINE
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// `MySqlDatabaseUpdater.HasDirective`: the script starts (after leading whitespace) with the
/// directive line (ordinal comparison).
pub fn has_directive(sql: &str, directive: &str) -> bool {
    sql.trim_start().starts_with(directive)
}

/// `MySqlDatabaseUpdater.HasDirective` with `-- AAEmu: replay-safe`.
pub fn is_replay_safe(sql: &str) -> bool {
    has_directive(sql, REPLAY_SAFE_DIRECTIVE)
}

/// `MySqlDatabaseUpdater.HasDirective` with `-- AAEmu: transactional`.
pub fn is_transactional(sql: &str) -> bool {
    has_directive(sql, TRANSACTIONAL_DIRECTIVE)
}

fn starts_ci(bytes: &[u8], at: usize, word: &[u8]) -> bool {
    at + word.len() <= bytes.len() && bytes[at..at + word.len()].eq_ignore_ascii_case(word)
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// `MySqlDatabaseUpdater.UnsafeStatements` regex:
/// `(?:\A|[;\r\n])\s*(?:DROP\s+(?:TABLE|SCHEMA|DATABASE)\b|TRUNCATE\b|USE\s)`.
pub fn has_unsafe_statements(sql: &str) -> bool {
    let b = sql.as_bytes();
    for i in 0..b.len() {
        if i > 0 && !matches!(b[i - 1], b';' | b'\r' | b'\n') {
            continue;
        }
        let j = skip_ws(b, i);
        if starts_ci(b, j, b"DROP") {
            let k = skip_ws(b, j + 4);
            if k > j + 4 {
                for word in [&b"TABLE"[..], b"SCHEMA", b"DATABASE"] {
                    if starts_ci(b, k, word)
                        && (k + word.len() >= b.len() || !is_word_byte(b[k + word.len()]))
                    {
                        return true;
                    }
                }
            }
        }
        if starts_ci(b, j, b"TRUNCATE") && (j + 8 >= b.len() || !is_word_byte(b[j + 8])) {
            return true;
        }
        if starts_ci(b, j, b"USE") && j + 3 < b.len() && b[j + 3].is_ascii_whitespace() {
            return true;
        }
    }
    false
}

/// `MySqlDatabaseUpdater.FindScripts`: local `*.sql` files of `module_name`, their names
/// lower-cased, deduplicated first-wins and sorted ordinally (`SortedDictionary`).
pub fn script_files(updates_dir: &Path, module_name: &str) -> BTreeMap<String, PathBuf> {
    let mut scripts = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(updates_dir) else {
        return scripts;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let name = name.to_lowercase();
        if !name.ends_with(".sql") || !belongs_to_module(&name, module_name) {
            continue;
        }
        scripts.entry(name).or_insert(path);
    }
    scripts
}

/// `MySqlDatabaseUpdater.FindScripts` directory search: the given directory, then
/// `SQL/updates` found walking up from its ancestors.
pub fn find_updates_dir(start: &Path, module_name: &str) -> Option<PathBuf> {
    let direct = start.join("SQL").join("updates");
    if direct.is_dir() && !script_files(&direct, module_name).is_empty() {
        return Some(direct);
    }
    for dir in start.ancestors() {
        let test = dir.join("SQL").join("updates");
        if test.is_dir() && !script_files(&test, module_name).is_empty() {
            return Some(test);
        }
    }
    None
}

/// `MySqlDatabaseUpdater.Run` pending calculation: installed script rows are skipped except
/// `LegacyBaselineRecord` (`Initialized`) rows, which are trusted only for baseline files.
/// Scripts without a journal row (or with `installed = 0`) are pending; their journal
/// `last_error` is kept for the replay-safety check.
pub fn plan_pending(
    scripts: &BTreeMap<String, PathBuf>,
    journal: &HashMap<String, JournalRecord>,
    baseline: &HashSet<String>,
) -> Vec<PendingUpdate> {
    let mut pending = Vec::new();
    for (name, path) in scripts {
        let Some(record) = journal.get(name) else {
            pending.push(PendingUpdate {
                name: name.clone(),
                path: path.clone(),
                last_error: String::new(),
            });
            continue;
        };
        if record.installed {
            if record.last_error != LEGACY_BASELINE_RECORD {
                continue;
            }
            if baseline.contains(name) {
                continue;
            }
        }
        pending.push(PendingUpdate {
            name: name.clone(),
            path: path.clone(),
            last_error: record.last_error.clone(),
        });
    }
    pending
}

fn mysql_error_number(error: &sqlx::Error) -> Option<u16> {
    match error {
        sqlx::Error::Database(db) => db
            .try_downcast_ref::<sqlx::mysql::MySqlDatabaseError>()
            .map(|m| m.number()),
        _ => None,
    }
}

/// `MySqlDatabaseUpdater.ReadJournal`: `script_name, installed, last_error`; a missing
/// `updates` table (MySQL 1146) means a journal-less schema.
async fn read_journal(
    conn: &mut MySqlConnection,
) -> Result<HashMap<String, JournalRecord>, UpdaterError> {
    let result = sqlx::query_as::<_, (String, i64, String)>(
        "SELECT `script_name`, CAST(`installed` AS SIGNED), `last_error` FROM `updates`",
    )
    .fetch_all(&mut *conn)
    .await;
    match result {
        Ok(rows) => Ok(rows
            .into_iter()
            .map(|(name, installed, error)| {
                (
                    name.to_lowercase(),
                    JournalRecord {
                        installed: installed > 0,
                        last_error: error,
                    },
                )
            })
            .collect()),
        Err(e) if mysql_error_number(&e) == Some(1146) => Ok(HashMap::new()),
        Err(e) => Err(e.into()),
    }
}

async fn create_updates_table(conn: &mut MySqlConnection) -> Result<(), UpdaterError> {
    sqlx::raw_sql(CREATE_UPDATES_TABLE_SQL)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// `MySqlDatabaseUpdater.WriteRecord`.
async fn write_record<'e, E>(
    executor: E,
    script: &str,
    installed: bool,
    error: &str,
) -> Result<(), UpdaterError>
where
    E: Executor<'e, Database = MySql>,
{
    sqlx::query(
        "REPLACE INTO `updates` (`script_name`, `installed`, `install_date`, `last_error`) \
         VALUES (?, ?, UTC_TIMESTAMP(), ?)",
    )
    .bind(script)
    .bind(i32::from(installed))
    .bind(error)
    .execute(executor)
    .await?;
    Ok(())
}

/// `MySqlDatabaseUpdater.CheckUnversionedBaseline`: recognizes a journal-less schema only when
/// its columns already match the bundled baseline.
async fn check_unversioned_baseline(
    conn: &mut MySqlConnection,
    module_name: &str,
) -> Result<(), UpdaterError> {
    let sql = if module_name == "aaemu_login" {
        LOGIN_BASELINE_CHECK_SQL
    } else {
        GAME_BASELINE_CHECK_SQL
    };
    let ok: i64 = sqlx::query_scalar(sql).fetch_one(&mut *conn).await?;
    if ok == 0 {
        return Err(UpdaterError::InvalidUpdate(format!(
            "Cannot determine the migration baseline of existing MySQL database '{}'. Restore its \
             updates journal or verify and migrate the schema to the bundled baseline before startup.",
            conn_database(conn).await
        )));
    }
    Ok(())
}

async fn conn_database(conn: &mut MySqlConnection) -> String {
    sqlx::query_scalar::<_, Option<String>>("SELECT DATABASE()")
        .fetch_one(&mut *conn)
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
}

/// `MySqlDatabaseUpdater.RecordBaseline`.
async fn record_baseline(
    tx: &mut Transaction<'_, MySql>,
    module_name: &str,
) -> Result<(), UpdaterError> {
    let mut names: Vec<String> = baseline_names()
        .into_iter()
        .filter(|name| belongs_to_module(name, module_name))
        .collect();
    names.sort();
    for name in names {
        write_record(&mut **tx, &name, true, "").await?;
    }
    Ok(())
}

async fn execute_transactional(
    conn: &mut MySqlConnection,
    name: &str,
    sql: &str,
) -> Result<(), UpdaterError> {
    let mut tx = conn.begin().await?;
    if let Err(error) = sqlx::raw_sql(sql).execute(&mut *tx).await {
        let _ = tx.rollback().await;
        return Err(error.into());
    }
    if let Err(error) = write_record(&mut *tx, name, true, "").await {
        let _ = tx.rollback().await;
        return Err(error);
    }
    tx.commit().await?;
    Ok(())
}

async fn execute_plain(
    conn: &mut MySqlConnection,
    name: &str,
    sql: &str,
) -> Result<(), UpdaterError> {
    sqlx::raw_sql(sql).execute(&mut *conn).await?;
    write_record(&mut *conn, name, true, "").await?;
    Ok(())
}

async fn apply_update(
    conn: &mut MySqlConnection,
    update: &PendingUpdate,
) -> Result<(), UpdaterError> {
    let name = &update.name;
    let sql = std::fs::read_to_string(&update.path)?;
    let transactional = is_transactional(&sql);
    let replay_safe = is_replay_safe(&sql);
    if !transactional && !replay_safe {
        write_record(&mut *conn, name, false, EXECUTION_STARTED).await?;
    }
    let outcome = if transactional {
        execute_transactional(conn, name, &sql).await
    } else {
        execute_plain(conn, name, &sql).await
    };
    match outcome {
        Ok(()) => {
            tracing::info!("Installed MySQL update '{name}'.");
            Ok(())
        }
        Err(error) => {
            let message = match &error {
                UpdaterError::Db(db) => db.to_string(),
                other => other.to_string(),
            };
            let recorded = if !transactional && !replay_safe {
                format!("{EXECUTION_STARTED} {message}")
            } else {
                message.clone()
            };
            if let Err(journal_error) = write_record(&mut *conn, name, false, &recorded).await {
                tracing::error!(
                    "Could not record failure of MySQL update '{name}': {journal_error}"
                );
            }
            Err(UpdaterError::UpdateFailed(format!(
                "MySQL update '{name}' failed in '{}': {message}",
                conn_database(conn).await
            )))
        }
    }
}

/// `MySqlDatabaseUpdater.Run`: updates journal, baseline, pending scripts (with preflight
/// unsafe-statement and ambiguous-partial checks) and installs them. `updates_dir` is the
/// directory containing the module's `*.sql` migrations (normally `SQL/updates`).
pub async fn run_database_updates(
    conn: &mut MySqlConnection,
    module_name: &str,
    updates_dir: &Path,
    auto_apply: bool,
) -> Result<(), UpdaterError> {
    if conn_database(conn).await.is_empty() {
        return Err(UpdaterError::InvalidUpdate(
            "Configure a MySQL database name before starting the server.".into(),
        ));
    }
    let scripts = script_files(updates_dir, module_name);
    let mut journal = read_journal(conn).await?;
    if journal.is_empty() {
        check_unversioned_baseline(conn, module_name).await?;
        create_updates_table(conn).await?;
        let mut tx = conn.begin().await?;
        record_baseline(&mut tx, module_name).await?;
        tx.commit().await?;
        journal = read_journal(conn).await?;
    }

    let baseline = baseline_names();
    let pending = plan_pending(&scripts, &journal, &baseline);
    if pending.is_empty() {
        return Ok(());
    }

    tracing::warn!(
        "Pending updates for '{}': {}",
        conn_database(conn).await,
        pending
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    if !auto_apply {
        print!(
            "Type YES to install pending MySQL updates, SKIP if they were verified and applied \
             manually, or press Enter to quit: "
        );
        let _ = std::io::stdout().flush();
        let answer = tokio::task::spawn_blocking(|| {
            let mut line = String::new();
            std::io::stdin()
                .read_line(&mut line)
                .map(|_| line.trim_end_matches(['\r', '\n']).to_string())
        })
        .await
        .map_err(|e| UpdaterError::Input(e.to_string()))??;
        if answer == "SKIP" {
            let mut tx = conn.begin().await?;
            for update in &pending {
                write_record(&mut *tx, &update.name, true, "Verified manually").await?;
            }
            tx.commit().await?;
            return Ok(());
        }
        if answer != "YES" {
            return Err(UpdaterError::Rejected(format!(
                "Pending MySQL updates for '{}' were not approved.",
                conn_database(conn).await
            )));
        }
    }

    // Check the whole batch before running any migration.
    let mut sources = Vec::with_capacity(pending.len());
    for update in &pending {
        let sql = std::fs::read_to_string(&update.path)?;
        if has_unsafe_statements(&sql) {
            return Err(UpdaterError::InvalidUpdate(format!(
                "MySQL update '{}' for '{}' contains a table or database removal, or switches \
                 schemas. Apply a data-preserving migration manually before recording it in the \
                 journal.",
                update.name,
                conn_database(conn).await
            )));
        }
        if !is_replay_safe(&sql) && !is_transactional(&sql) && !update.last_error.is_empty() {
            return Err(UpdaterError::InvalidUpdate(format!(
                "MySQL update '{}' for '{}' may have been partly applied. Verify or complete it \
                 manually before recording it in the journal. Last attempt: {}",
                update.name,
                conn_database(conn).await,
                update.last_error
            )));
        }
        sources.push(sql);
    }

    for update in &pending {
        apply_update(conn, update).await?;
    }
    Ok(())
}

/// Runs pending 3.5 MySQL updates for `module_name_prefix`, locating `SQL/updates` from
/// [`file_manager::updates_search_roots`]. Returns `Ok(true)` when up to date (including when
/// no `SQL/updates` directory exists, as on a published layout without local migrations).
pub async fn run_updates(
    conn: &mut MySqlConnection,
    module_name_prefix: &str,
    auto_apply: bool,
) -> Result<bool, UpdaterError> {
    let roots = file_manager::updates_search_roots();
    let Some(dir) = roots
        .iter()
        .find_map(|root| find_updates_dir(root, module_name_prefix))
    else {
        tracing::info!("No sql update folder or files found for {module_name_prefix}.");
        return Ok(true);
    };
    run_database_updates(conn, module_name_prefix, &dir, auto_apply).await?;
    Ok(true)
}

// ---- MySqlSchemaBootstrap + MySqlStartupPrivileges -------------------------------------------
// Ports of `AAEmu.Commons.Utils.Updater.MySqlSchemaBootstrap` and
// `AAEmu.Commons.Utils.Updater.MySqlStartupPrivileges` (C# 3.5): a missing database is created,
// the embedded baseline schema (`SQL/aaemu_game.sql` / `SQL/aaemu_login.sql`) and example data
// are installed on an empty or incomplete schema, and the journaled updater runs afterwards.

/// `MySqlSchemaBootstrap.BootstrapRecord`: the journal row confirming the baseline schema.
pub const BOOTSTRAP_RECORD: &str = "aaemu/schema-bootstrap";

const GAME_SCHEMA_SQL: &str = include_str!("../../../../SQL/aaemu_game.sql");
const LOGIN_SCHEMA_SQL: &str = include_str!("../../../../SQL/aaemu_login.sql");
const GAME_EXAMPLE_SQL: &str = include_str!("../../../../SQL/examples/example-ics-default-en.sql");
const LOGIN_EXAMPLE_SQL: &str = include_str!("../../../../SQL/examples/test-user.sql");

/// `SHA256("aaemu-schema:" + database.ToUpperInvariant()).ToHexString()` used as the
/// `GET_LOCK` name for the startup database preparation.
pub fn schema_lock_name(database: &str) -> String {
    let input = format!("aaemu-schema:{}", database.to_uppercase());
    hex::encode(Sha256::digest(input.as_bytes())).to_uppercase()
}

/// `MySqlSchemaBootstrap.NeedsBootstrap` decision from its two information_schema counts, the
/// `aaemu/schema-bootstrap` row state and the `updates` row count.
pub fn needs_bootstrap_decision(
    table_count: i64,
    updates_table_count: i64,
    bootstrap_state: Option<i64>,
    updates_rows: i64,
) -> bool {
    if table_count == 0 {
        return true;
    }
    if updates_table_count == 0 {
        return false;
    }
    if let Some(state) = bootstrap_state {
        return state == 0;
    }
    if table_count != 1 {
        return false;
    }
    updates_rows == 0
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum GrantScope {
    Global,
    Database(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SchemaGrant {
    revoke: bool,
    privileges: Vec<String>,
    scope: GrantScope,
}

/// `MySqlStartupPrivileges.SchemaGrant` regex:
/// `\A(?<verb>GRANT|REVOKE) (?<privileges>.+?) ON (?<database>\*|`(?:[^`]|``)+`)\.\* (?:TO|FROM) `.
fn parse_schema_grant(line: &str) -> Option<SchemaGrant> {
    let (revoke, rest) = if let Some(rest) = line.strip_prefix("GRANT ") {
        (false, rest)
    } else {
        (true, line.strip_prefix("REVOKE ")?)
    };
    let on = rest.find(" ON ")?;
    let privileges: Vec<String> = rest[..on]
        .split(',')
        .map(|p| p.trim().to_uppercase())
        .collect();
    let after_on = &rest[on + 4..];
    let (scope, after) = if let Some(rest) = after_on.strip_prefix('*') {
        (GrantScope::Global, rest)
    } else {
        let rest = after_on.strip_prefix('`')?;
        let mut name = String::new();
        let mut chars = rest.char_indices().peekable();
        let mut end = None;
        while let Some((i, ch)) = chars.next() {
            if ch == '`' {
                if let Some(&(_, '`')) = chars.peek() {
                    chars.next();
                    name.push('`');
                } else {
                    end = Some(i + 1);
                    break;
                }
            } else {
                name.push(ch);
            }
        }
        let end = end?;
        if name.is_empty() {
            return None;
        }
        (GrantScope::Database(name), &rest[end..])
    };
    let after = after.strip_prefix(".* ")?;
    if !after.starts_with("TO ") && !after.starts_with("FROM ") {
        return None;
    }
    Some(SchemaGrant {
        revoke,
        privileges,
        scope,
    })
}

fn char_eq(a: char, b: char, ignore_case: bool) -> bool {
    if ignore_case {
        a.to_lowercase().eq(b.to_lowercase())
    } else {
        a == b
    }
}

/// `MySqlStartupPrivileges.MatchesDatabase`: literal match for `partial_revokes` / `REVOKE`
/// records, otherwise MySQL's `%` (any run) / `_` (one char) grant wildcards; `\` escapes the
/// next pattern character.
pub fn database_matches(grant: &str, database: &str, literal: bool, ignore_case: bool) -> bool {
    let db: Vec<char> = database.chars().collect();
    if literal {
        let pattern: Vec<char> = grant.chars().collect();
        return pattern.len() == db.len()
            && pattern
                .iter()
                .zip(db.iter())
                .all(|(&a, &b)| char_eq(a, b, ignore_case));
    }
    fn matches(
        pat: &[char],
        db: &[char],
        pi: usize,
        di: usize,
        ignore_case: bool,
        memo: &mut HashMap<(usize, usize), bool>,
    ) -> bool {
        if let Some(&v) = memo.get(&(pi, di)) {
            return v;
        }
        let result = if pi == pat.len() {
            di == db.len()
        } else {
            match pat[pi] {
                '%' => {
                    let mut next = pi + 1;
                    while next < pat.len() && pat[next] == '%' {
                        next += 1;
                    }
                    (di..=db.len()).any(|d| matches(pat, db, next, d, ignore_case, memo))
                }
                '_' => di < db.len() && matches(pat, db, pi + 1, di + 1, ignore_case, memo),
                '\\' if pi + 1 < pat.len() => {
                    di < db.len()
                        && char_eq(pat[pi + 1], db[di], ignore_case)
                        && matches(pat, db, pi + 2, di + 1, ignore_case, memo)
                }
                c => {
                    di < db.len()
                        && char_eq(c, db[di], ignore_case)
                        && matches(pat, db, pi + 1, di + 1, ignore_case, memo)
                }
            }
        };
        memo.insert((pi, di), result);
        result
    }
    let pat: Vec<char> = grant.chars().collect();
    let mut memo = HashMap::new();
    matches(&pat, &db, 0, 0, ignore_case, &mut memo)
}

/// `MySqlStartupPrivileges.CheckBootstrap` decision from the `SHOW GRANTS` lines.
pub fn evaluate_bootstrap_privileges(
    partial_revokes: bool,
    lower_case_table_names: i32,
    restricted_trigger_creation: bool,
    database: &str,
    module_name: &str,
    grant_lines: &[String],
) -> Result<(), String> {
    let ignore_case = lower_case_table_names != 0;
    let mut global: HashSet<String> = HashSet::new();
    let mut schema: Option<HashSet<String>> = None;
    let mut revoked: HashSet<String> = HashSet::new();
    for line in grant_lines {
        let Some(grant) = parse_schema_grant(line) else {
            continue;
        };
        let privileges: HashSet<String> = grant.privileges.into_iter().collect();
        match grant.scope {
            GrantScope::Global => global.extend(privileges),
            GrantScope::Database(pattern) => {
                if database_matches(
                    &pattern,
                    database,
                    partial_revokes || grant.revoke,
                    ignore_case,
                ) {
                    if grant.revoke {
                        revoked.extend(privileges);
                    } else if schema.is_none()
                        || schema
                            .as_ref()
                            .is_some_and(|s| s.contains("ALL PRIVILEGES"))
                    {
                        schema = Some(privileges);
                    } else if !privileges.contains("ALL PRIVILEGES") {
                        if let Some(s) = schema.as_mut() {
                            s.retain(|p| privileges.contains(p));
                        }
                    }
                }
            }
        }
    }

    let mut required = vec!["CREATE", "SELECT", "INSERT", "DELETE"];
    if module_name == "aaemu_login" {
        required.push("REFERENCES");
    } else {
        required.push("TRIGGER");
        required.push("ALTER");
    }
    let global_all = global.contains("ALL PRIVILEGES");
    let schema_all = schema
        .as_ref()
        .is_some_and(|s| s.contains("ALL PRIVILEGES"));
    let mut missing: Vec<String> = Vec::new();
    for privilege in required {
        let schema_has = schema_all || schema.as_ref().is_some_and(|s| s.contains(privilege));
        if !schema_has
            && (revoked.contains(privilege) || (!global_all && !global.contains(privilege)))
        {
            missing.push(privilege.to_string());
        }
    }
    if module_name == "aaemu_game"
        && restricted_trigger_creation
        && !global_all
        && !global.contains("SUPER")
    {
        missing.push(
            "SUPER (trigger creation with binary logging and log_bin_trust_function_creators=OFF)"
                .into(),
        );
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Cannot initialize MySQL database '{database}'. The startup account is missing: {}.",
            missing.join(", ")
        ))
    }
}

/// `SHOW GRANTS` statement selecting only the enabled roles.
pub fn show_grants_statement(roles: &str) -> String {
    if roles.eq_ignore_ascii_case("NONE") {
        "SHOW GRANTS".into()
    } else {
        format!("SHOW GRANTS FOR CURRENT_USER USING {roles}")
    }
}

async fn check_bootstrap_privileges(
    conn: &mut MySqlConnection,
    database: &str,
    module_name: &str,
) -> Result<(), UpdaterError> {
    let (roles, partial_revokes, lower_case_table_names, restricted_trigger_creation): (
        Option<String>,
        i64,
        i64,
        i64,
    ) = sqlx::query_as(
        "SELECT CURRENT_ROLE(), CAST(@@global.partial_revokes AS SIGNED), \
         CAST(@@global.lower_case_table_names AS SIGNED), \
         CAST(@@global.log_bin AND NOT @@global.log_bin_trust_function_creators AS SIGNED)",
    )
    .fetch_one(&mut *conn)
    .await?;
    let roles = roles.unwrap_or_else(|| "NONE".into());
    let statement = show_grants_statement(&roles);
    let lines: Vec<String> = sqlx::query_scalar(&statement).fetch_all(&mut *conn).await?;
    evaluate_bootstrap_privileges(
        partial_revokes != 0,
        i32::try_from(lower_case_table_names).unwrap_or(0),
        restricted_trigger_creation != 0,
        database,
        module_name,
        &lines,
    )
    .map_err(UpdaterError::InvalidUpdate)
}

async fn needs_bootstrap(conn: &mut MySqlConnection) -> Result<bool, UpdaterError> {
    let (table_count, updates_table_count): (i64, i64) = sqlx::query_as(
        "SELECT COUNT(*), COUNT(CASE WHEN TABLE_NAME = 'updates' THEN 1 END) \
         FROM INFORMATION_SCHEMA.TABLES WHERE TABLE_SCHEMA = DATABASE()",
    )
    .fetch_one(&mut *conn)
    .await?;
    if table_count == 0 {
        return Ok(needs_bootstrap_decision(0, updates_table_count, None, 0));
    }
    if updates_table_count == 0 {
        return Ok(needs_bootstrap_decision(
            table_count,
            updates_table_count,
            None,
            0,
        ));
    }
    let state: Option<i64> = sqlx::query_scalar(
        "SELECT CAST(`installed` AS SIGNED) FROM `updates` WHERE `script_name` = ?",
    )
    .bind(BOOTSTRAP_RECORD)
    .fetch_optional(&mut *conn)
    .await?;
    let rows = if state.is_none() && table_count == 1 {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM `updates`")
            .fetch_one(&mut *conn)
            .await?
    } else {
        0
    };
    Ok(needs_bootstrap_decision(
        table_count,
        updates_table_count,
        state,
        rows,
    ))
}

async fn install_schema(
    conn: &mut MySqlConnection,
    module_name: &str,
    database: &str,
) -> Result<(), UpdaterError> {
    let (schema, example) = match module_name {
        "aaemu_game" => (GAME_SCHEMA_SQL, GAME_EXAMPLE_SQL),
        "aaemu_login" => (LOGIN_SCHEMA_SQL, LOGIN_EXAMPLE_SQL),
        _ => {
            return Err(UpdaterError::InvalidUpdate(format!(
                "Unknown MySQL module '{module_name}'"
            )))
        }
    };
    tracing::info!("Installing the initial MySQL schema in '{database}'.");
    create_updates_table(conn).await?;
    write_record(&mut *conn, BOOTSTRAP_RECORD, false, "").await?;
    sqlx::raw_sql(schema).execute(&mut *conn).await?;
    if module_name == "aaemu_game" {
        sqlx::raw_sql("SET SESSION foreign_key_checks = DEFAULT")
            .execute(&mut *conn)
            .await?;
    }

    tracing::info!("Installing bundled MySQL example data in '{database}'.");
    sqlx::raw_sql(example).execute(&mut *conn).await?;
    if module_name == "aaemu_game" {
        sqlx::raw_sql("SET SESSION foreign_key_checks = DEFAULT")
            .execute(&mut *conn)
            .await?;
    }

    // DDL commits implicitly. Keep the pending record until both the schema and its journal
    // are ready.
    let mut tx = conn.begin().await?;
    record_baseline(&mut tx, module_name).await?;
    write_record(&mut *tx, BOOTSTRAP_RECORD, true, "").await?;
    tx.commit().await?;
    tracing::info!("Initial MySQL schema installed in '{database}'.");
    Ok(())
}

fn is_access_denied(error: &UpdaterError) -> bool {
    match error {
        UpdaterError::Db(db) => mysql_error_number(db)
            .is_some_and(|n| matches!(n, 1044 | 1045 | 1142 | 1143 | 1227 | 1419)),
        _ => false,
    }
}

async fn initialize_schema_inner(
    options: &MySqlConnectOptions,
    module_name: &str,
    database: &str,
    auto_apply: bool,
) -> Result<(), UpdaterError> {
    let mut conn = MySqlConnection::connect_with(&options.clone().database(""))
        .await
        .map_err(UpdaterError::Db)?;

    // GET_LOCK serializes two servers starting against the same schema.
    let lock_name = schema_lock_name(database);
    let got: Option<i64> = sqlx::query_scalar("SELECT GET_LOCK(?, 60)")
        .bind(&lock_name)
        .fetch_one(&mut conn)
        .await?;
    if got != Some(1) {
        return Err(UpdaterError::InvalidUpdate(format!(
            "Could not acquire the startup lock for MySQL database '{database}'."
        )));
    }

    let escaped = database.replace('`', "``");
    let use_sql = format!("USE `{escaped}`");
    let created = match sqlx::raw_sql(&use_sql).execute(&mut conn).await {
        Ok(_) => false,
        Err(e) if mysql_error_number(&e) == Some(1049) => {
            check_bootstrap_privileges(&mut conn, database, module_name).await?;
            sqlx::raw_sql(&format!("CREATE DATABASE `{escaped}`"))
                .execute(&mut conn)
                .await?;
            sqlx::raw_sql(&use_sql).execute(&mut conn).await?;
            true
        }
        Err(e) => return Err(e.into()),
    };

    let installed_schema = created || needs_bootstrap(&mut conn).await?;
    if installed_schema {
        if !created {
            check_bootstrap_privileges(&mut conn, database, module_name).await?;
        }
        install_schema(&mut conn, module_name, database).await?;
    }

    let updates_dir = file_manager::updates_search_roots()
        .iter()
        .find_map(|root| find_updates_dir(root, module_name))
        .unwrap_or_else(|| PathBuf::from("SQL/updates"));
    run_database_updates(
        &mut conn,
        module_name,
        &updates_dir,
        auto_apply || installed_schema,
    )
    .await?;
    let _ = conn.close().await; // releases GET_LOCK
    Ok(())
}

/// `MySqlSchemaBootstrap.Initialize`: prepares the database for `module_name`
/// (`"aaemu_game"` or `"aaemu_login"`): creates a missing database, installs the baseline
/// schema + example data when needed, then runs the journaled `SQL/updates` migrations
/// (`auto_apply || installed_schema` forces unattended updates after a fresh install).
pub async fn initialize_schema(
    options: &MySqlConnectOptions,
    module_name: &str,
    auto_apply: bool,
) -> Result<(), UpdaterError> {
    if module_name != "aaemu_game" && module_name != "aaemu_login" {
        return Err(UpdaterError::InvalidUpdate(format!(
            "Unknown MySQL module '{module_name}'"
        )));
    }
    let database = options.get_database().unwrap_or("").trim().to_string();
    if database.is_empty() {
        return Err(UpdaterError::InvalidUpdate(
            "Configure a MySQL database name before starting the server.".into(),
        ));
    }
    initialize_schema_inner(options, module_name, &database, auto_apply)
        .await
        .map_err(|e| {
            if is_access_denied(&e) {
                let db = match &e {
                    UpdaterError::Db(db) => db.to_string(),
                    other => other.to_string(),
                };
                UpdaterError::InvalidUpdate(format!(
                    "MySQL denied access while preparing database '{database}'. Check the \
                     startup account's privileges. {db}"
                ))
            } else {
                e
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::TempDir;

    #[test]
    fn options() {
        let o = connect_options(None);
        assert_eq!(o.get_host(), "localhost");
        assert_eq!(o.get_port(), 3306);
        assert_eq!(o.get_username(), "root");
        let s = MySqlConnectionSettings {
            host: "db".into(),
            port: 3307,
            user: "u".into(),
            password: "p".into(),
            database: "aaemu_game".into(),
        };
        let o = connect_options(Some(&s));
        assert_eq!(o.get_host(), "db");
        assert_eq!(o.get_database(), Some("aaemu_game"));
    }

    #[test]
    fn module_baseline_and_scripts() {
        assert!(belongs_to_module(
            "2024-01-01_aaemu_game_a.sql",
            "aaemu_game"
        ));
        // The C# `BelongsToModule` splits at the *first* underscore, so the plain module name
        // matches only when prefixed (e.g. `2024_aaemu_game.sql`), not `aaemu_game.sql`.
        assert!(belongs_to_module("2024_aaemu_game.sql", "aaemu_game"));
        assert!(!belongs_to_module("aaemu_game.sql", "aaemu_game"));
        assert!(!belongs_to_module(
            "2024-01-01_aaemu_login_x.sql",
            "aaemu_game"
        ));
        assert!(!belongs_to_module(
            "2024-01-01_aaemu_games_x.sql",
            "aaemu_game"
        ));
        assert!(!belongs_to_module(
            "2024-01-01_aaemu_game_x.txt",
            "aaemu_game"
        ));
        assert!(!belongs_to_module("AAEMU_GAME.sql", "aaemu_game"));

        let baseline = baseline_names();
        assert_eq!(baseline.len(), 86);
        assert!(baseline.contains("2026-12-09_aaemu_game_nations.sql"));
        assert!(baseline.contains("2026-12-12_aaemu_game_3503_bless_uthstin.sql"));
        assert!(baseline.contains("2026-03-15_aaemu_login_user_2fa.sql"));
        assert!(baseline.contains("2026-01-31_aaemu_login_game_servers.sql"));

        let tmp = TempDir::new("updater_scripts");
        let updates = tmp.path().join("SQL").join("updates");
        std::fs::create_dir_all(&updates).unwrap();
        let start = tmp.path().join("bin").join("Debug");
        std::fs::create_dir_all(&start).unwrap();
        for n in [
            "2024-01-01_aaemu_game_a.sql",
            "2024-02-01_aaemu_game_b.sql",
            "2024-01-01_aaemu_login_x.sql",
            "aaemu_game.txt",
        ] {
            std::fs::write(updates.join(n), "SELECT 1;").unwrap();
        }
        let scripts = script_files(&updates, "aaemu_game");
        assert_eq!(
            scripts.keys().cloned().collect::<Vec<_>>(),
            vec!["2024-01-01_aaemu_game_a.sql", "2024-02-01_aaemu_game_b.sql"]
        );
        assert_eq!(
            find_updates_dir(&start, "aaemu_game"),
            Some(updates.clone())
        );
        assert!(find_updates_dir(&start, "aaemu_nothing").is_none());
    }

    #[test]
    fn plans_pending_with_legacy_baseline_and_journal_state() {
        let tmp = TempDir::new("updater_plan");
        let updates = tmp.path().join("SQL").join("updates");
        std::fs::create_dir_all(&updates).unwrap();
        for n in [
            "2024-01-01_aaemu_game_base.sql",
            "2024-01-02_aaemu_game_old.sql",
            "2024-01-03_aaemu_game_failed.sql",
            "2024-01-04_aaemu_game_new.sql",
        ] {
            std::fs::write(updates.join(n), "-- AAEmu: replay-safe\nSELECT 1;").unwrap();
        }
        let scripts = script_files(&updates, "aaemu_game");
        let baseline = HashSet::from(["2024-01-01_aaemu_game_base.sql".to_string()]);
        let mut journal = HashMap::new();
        journal.insert(
            "2024-01-01_aaemu_game_base.sql".into(),
            JournalRecord {
                installed: true,
                last_error: LEGACY_BASELINE_RECORD.into(),
            },
        );
        journal.insert(
            "2024-01-02_aaemu_game_old.sql".into(),
            JournalRecord {
                installed: true,
                last_error: LEGACY_BASELINE_RECORD.into(),
            },
        );
        journal.insert(
            "2024-01-03_aaemu_game_failed.sql".into(),
            JournalRecord {
                installed: false,
                last_error: EXECUTION_STARTED.into(),
            },
        );
        let pending = plan_pending(&scripts, &journal, &baseline);
        assert_eq!(
            pending.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            vec![
                "2024-01-02_aaemu_game_old.sql",
                "2024-01-03_aaemu_game_failed.sql",
                "2024-01-04_aaemu_game_new.sql",
            ]
        );
        assert_eq!(pending[0].last_error, LEGACY_BASELINE_RECORD);
        assert_eq!(pending[1].last_error, EXECUTION_STARTED);
        assert_eq!(pending[2].last_error, "");

        // An installed ordinary row is skipped; one with an empty journal skips nothing.
        journal.insert(
            "2024-01-04_aaemu_game_new.sql".into(),
            JournalRecord {
                installed: true,
                last_error: String::new(),
            },
        );
        let pending = plan_pending(&scripts, &journal, &baseline);
        assert_eq!(pending.len(), 2);
        let pending = plan_pending(&scripts, &HashMap::new(), &baseline);
        assert_eq!(pending.len(), 4);
        assert!(pending.iter().all(|p| p.last_error.is_empty()));
    }

    #[test]
    fn directives_and_preflight_policies() {
        assert!(has_directive(
            "  \n-- AAEmu: transactional\nCREATE TABLE t (id INT);",
            TRANSACTIONAL_DIRECTIVE
        ));
        assert!(is_replay_safe("\n-- AAEmu: replay-safe\nSELECT 1;"));
        assert!(!is_replay_safe(
            "-- comment\n-- AAEmu: replay-safe\nSELECT 1;"
        ));
        assert!(is_transactional("-- AAEmu: transactional\nSELECT 1;"));
        assert!(!is_transactional("-- AAEmu: replay-safe\nSELECT 1;"));

        // Same shape as the C# UnsafeStatements regex.
        for unsafe_sql in [
            "DROP TABLE t;",
            "drop database db;",
            "DROP SCHEMA s;",
            "SELECT 1;\n  DROP TABLE t;",
            "SELECT 1;\r\n\tTruncate t;",
            "-- comment\nUSE other_db;",
            "TRUNCATE",
            "DROP\nTABLE t;",
        ] {
            assert!(has_unsafe_statements(unsafe_sql), "{unsafe_sql:?}");
        }
        for safe_sql in [
            "SELECT 'DROP TABLE t';",
            "CREATE TABLE t (id INT, note VARCHAR(20) DEFAULT 'use');",
            "DROP TABLEX t;",
            "USE_DB = 1;",
            "SELECT 1; -- TRUNCATE t",
            "TRUNCATE_X(t);",
            "ALTER TABLE t ADD COLUMN used INT;",
        ] {
            assert!(!has_unsafe_statements(safe_sql), "{safe_sql:?}");
        }
    }

    #[test]
    fn bundled_schema_carries_35_persistence_tables() {
        let schema = include_str!("../../../../SQL/aaemu_game.sql");
        for table in [
            "character_high_abilities",
            "character_bless_uthstin",
            "hero_leadership",
            "character_active_buffs",
            "skill_active_types",
            "character_skill_cooldowns",
            "character_arena_visits",
        ] {
            assert!(
                schema.contains(&format!("CREATE TABLE IF NOT EXISTS `{table}`")),
                "aaemu_game.sql must define {table}"
            );
        }
        // Tables introduced by 3.5 update scripts (applied after the baseline schema).
        let updates_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../SQL/updates");
        let all_updates: String = script_files(&updates_dir, "aaemu_game")
            .values()
            .filter_map(|p| std::fs::read_to_string(p).ok())
            .collect::<Vec<_>>()
            .join("\n");
        for table in [
            "character_crafts",
            "account_attributes",
            "character_records",
            "character_achievements",
            "account_attendance",
        ] {
            assert!(
                all_updates.contains(&format!("CREATE TABLE IF NOT EXISTS `{table}`")),
                "SQL/updates must define {table}"
            );
        }
        // The 3.5 update scripts carry their replay/transactional markers.
        let updates = updates_dir;
        let game = script_files(&updates, "aaemu_game");
        assert!(game.contains_key("2026-12-20_aaemu_game_hero_leadership.sql"));
        let sql =
            std::fs::read_to_string(updates.join("2026-12-20_aaemu_game_hero_leadership.sql"))
                .unwrap();
        assert!(is_replay_safe(&sql));
        assert!(!has_unsafe_statements(&sql));
    }

    #[test]
    fn bootstrap_schema_resources_and_decisions() {
        assert!(GAME_SCHEMA_SQL.contains("CREATE TABLE IF NOT EXISTS `characters`"));
        assert!(GAME_SCHEMA_SQL.contains("CREATE TABLE IF NOT EXISTS `accounts`"));
        assert!(LOGIN_SCHEMA_SQL.contains("CREATE TABLE IF NOT EXISTS `users`"));
        assert!(LOGIN_SCHEMA_SQL.contains("CREATE TABLE IF NOT EXISTS `user_2fa`"));
        assert!(GAME_EXAMPLE_SQL.contains("CREATE TABLE IF NOT EXISTS `ics_menu`"));
        assert!(GAME_EXAMPLE_SQL.contains("REPLACE INTO `ics_menu`"));
        assert!(LOGIN_EXAMPLE_SQL.contains("INSERT INTO `users`"));
        assert_eq!(BOOTSTRAP_RECORD, "aaemu/schema-bootstrap");

        assert!(needs_bootstrap_decision(0, 0, None, 0));
        assert!(!needs_bootstrap_decision(3, 0, None, 0));
        assert!(needs_bootstrap_decision(2, 1, Some(0), 0));
        assert!(!needs_bootstrap_decision(2, 1, Some(1), 0));
        // Interrupted bootstrap: only the journal table and the bootstrap row were created.
        assert!(needs_bootstrap_decision(1, 1, None, 0));
        assert!(!needs_bootstrap_decision(1, 1, None, 2));
        assert!(!needs_bootstrap_decision(2, 1, None, 0));

        let lock = schema_lock_name("aaemu_game");
        assert_eq!(lock.len(), 64);
        assert!(lock
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase()));
        assert_eq!(lock, schema_lock_name("AAEMU_GAME"));
        assert_ne!(lock, schema_lock_name("aaemu_login"));
    }

    #[test]
    fn show_grants_parser_and_privilege_policy() {
        let g = parse_schema_grant("GRANT SELECT, INSERT, CREATE ON `aaemu_game`.* TO `u`@`%`")
            .unwrap();
        assert!(!g.revoke);
        assert_eq!(g.privileges, vec!["SELECT", "INSERT", "CREATE"]);
        assert_eq!(g.scope, GrantScope::Database("aaemu_game".into()));

        let g = parse_schema_grant("REVOKE DELETE ON `aa``db`.* FROM `u`@`%`").unwrap();
        assert!(g.revoke);
        assert_eq!(g.scope, GrantScope::Database("aa`db".into()));

        let g = parse_schema_grant(
            "GRANT ALL PRIVILEGES ON *.* TO `root`@`localhost` WITH GRANT OPTION",
        )
        .unwrap();
        assert_eq!(g.scope, GrantScope::Global);
        assert_eq!(g.privileges, vec!["ALL PRIVILEGES"]);

        assert!(parse_schema_grant("GRANT USAGE ON *.* TO `u`@`%`").is_some());
        assert!(parse_schema_grant("GRANT SELECT ON `mysql`.`user` TO `u`@`%`").is_none());
        assert!(parse_schema_grant("REVOKE PROXY ON `u`@`%` FROM `x`@`%`").is_none());
        assert!(parse_schema_grant("grant SELECT ON *.* TO `u`@`%`").is_none());

        assert_eq!(show_grants_statement("NONE"), "SHOW GRANTS");
        assert_eq!(show_grants_statement("none"), "SHOW GRANTS");
        assert_eq!(
            show_grants_statement("`r`@`%`"),
            "SHOW GRANTS FOR CURRENT_USER USING `r`@`%`"
        );

        assert!(database_matches("aaemu%", "aaemu_game", false, false));
        assert!(database_matches("aaemu_game", "aaemuXgame", false, false)); // `_` wildcard
        assert!(!database_matches(
            "aaemu\\_game",
            "aaemuXgame",
            false,
            false
        ));
        assert!(database_matches("aaemu\\_game", "aaemu_game", false, false));
        assert!(database_matches("aaemu_game", "AAEMU_GAME", false, true));
        assert!(!database_matches("aaemu_game", "AAEMU_GAME", false, false));
        assert!(database_matches("aaemu_game", "AAEMU_GAME", true, true));
        assert!(!database_matches("aaemu%", "aaemu_game", true, false));
        assert!(!database_matches("aaemu%", "aaemu_game", true, true));

        let game_grants = vec![
            "GRANT USAGE ON *.* TO `u`@`%`".to_string(),
            "GRANT SELECT, INSERT, UPDATE, DELETE, CREATE, ALTER, TRIGGER ON `aaemu_game`.* TO `u`@`%`".to_string(),
        ];
        assert!(evaluate_bootstrap_privileges(
            false,
            0,
            false,
            "aaemu_game",
            "aaemu_game",
            &game_grants
        )
        .is_ok());
        let missing_ref = evaluate_bootstrap_privileges(
            false,
            0,
            false,
            "aaemu_login",
            "aaemu_login",
            &game_grants,
        )
        .unwrap_err();
        assert!(missing_ref.contains("REFERENCES"), "{missing_ref}");

        let login_grants = vec![
            "GRANT SELECT, INSERT, DELETE, CREATE, REFERENCES ON `aaemu_login`.* TO `u`@`%`"
                .to_string(),
        ];
        assert!(evaluate_bootstrap_privileges(
            false,
            0,
            false,
            "aaemu_login",
            "aaemu_login",
            &login_grants
        )
        .is_ok());
        assert!(evaluate_bootstrap_privileges(
            false,
            0,
            true,
            "aaemu_login",
            "aaemu_login",
            &login_grants
        )
        .is_ok());

        // Global ALL PRIVILEGES accepts both modules, including the restricted trigger rule.
        let root =
            vec!["GRANT ALL PRIVILEGES ON *.* TO `root`@`localhost` WITH GRANT OPTION".to_string()];
        assert!(
            evaluate_bootstrap_privileges(false, 0, false, "aaemu_game", "aaemu_game", &root)
                .is_ok()
        );
        assert!(
            evaluate_bootstrap_privileges(true, 0, true, "aaemu_game", "aaemu_game", &root).is_ok()
        );

        // Binary logging with log_bin_trust_function_creators=OFF requires SUPER for game.
        let restricted =
            evaluate_bootstrap_privileges(false, 0, true, "aaemu_game", "aaemu_game", &game_grants)
                .unwrap_err();
        assert!(
            restricted.contains("SUPER (trigger creation"),
            "{restricted}"
        );
        let with_super = vec![
            game_grants[0].clone(),
            "GRANT SUPER ON *.* TO `u`@`%`".to_string(),
            game_grants[1].clone(),
        ];
        assert!(evaluate_bootstrap_privileges(
            false,
            0,
            true,
            "aaemu_game",
            "aaemu_game",
            &with_super
        )
        .is_ok());

        // Wildcard schema grants apply unless partial_revokes (or a REVOKE) makes them literal.
        let wildcard = vec![
            "GRANT SELECT, INSERT, DELETE, CREATE, ALTER, TRIGGER ON `aaemu%`.* TO `u`@`%`"
                .to_string(),
        ];
        assert!(evaluate_bootstrap_privileges(
            false,
            0,
            false,
            "aaemu_game",
            "aaemu_game",
            &wildcard
        )
        .is_ok());
        assert!(evaluate_bootstrap_privileges(
            true,
            0,
            false,
            "aaemu_game",
            "aaemu_game",
            &wildcard
        )
        .is_err());

        // Several matching wildcard grants contribute their intersection.
        let intersection = vec![
            "GRANT SELECT, INSERT, DELETE, CREATE ON `aaemu%`.* TO `u`@`%`".to_string(),
            "GRANT SELECT, INSERT, DELETE, CREATE, ALTER, TRIGGER ON `%_game`.* TO `u`@`%`"
                .to_string(),
        ];
        let err = evaluate_bootstrap_privileges(
            false,
            0,
            false,
            "aaemu_game",
            "aaemu_game",
            &intersection,
        )
        .unwrap_err();
        assert!(err.contains("ALTER") && err.contains("TRIGGER"), "{err}");

        // REVOKE removes a privilege even when a global ALL PRIVILEGES grant is present.
        let revoked = vec![
            "GRANT ALL PRIVILEGES ON *.* TO `u`@`%`".to_string(),
            "REVOKE ALTER ON `aaemu_game`.* FROM `u`@`%`".to_string(),
        ];
        let err =
            evaluate_bootstrap_privileges(false, 0, false, "aaemu_game", "aaemu_game", &revoked)
                .unwrap_err();
        assert!(err.contains("ALTER") && !err.contains("SELECT"), "{err}");
    }
}
