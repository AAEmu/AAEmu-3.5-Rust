//! Account-wide attributes (`AccountAttributeEffect`): auction posting authority (kind 1) and
//! period buffs (kind 2), persisted in `account_attributes` as `(account_id, kind_id, kind_value,
//! granted_at, expires_at)`.
//!
//! Period buff templates come from `compact.sqlite3.period_buffs` (`PeriodBuffGameData`).

use std::collections::HashMap;
use std::sync::Mutex;

use rusqlite::Connection;
use sqlx::{MySqlPool, Row};

use crate::data::sqlite::for_each_row;
use crate::packets::g2c_misc::SCAccountAttributeUpdatedPacket;
use crate::server::GameServer;
use crate::world::PlayerRef;

/// `AccountAttribute.AuctionPostingKind`.
pub const KIND_AUCTION_POST_AUTHORITY: i32 = 1;
/// `AccountAttribute.PeriodBuffKind`.
pub const KIND_PERIOD_BUFF: i32 = 2;
/// `SpecialType.AuctionPostAuthority` (117).
pub const SPECIAL_AUCTION_POST_AUTHORITY: i32 = 117;

/// `PeriodBuffTemplate` (`period_buffs`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PeriodBuffTemplate {
    pub id: u32,
    pub add_max_lp: i32,
    pub add_speciality_ratio: f32,
    pub buff_id: u32,
    pub offline_laborpower: i32,
    pub online_laborpower: i32,
    pub replace_premium_offline_lp: bool,
    pub replace_premium_online_lp: bool,
    pub use_auction_config: bool,
}

/// `PeriodBuffGameData.Load`: the authored period buff rows.
pub fn load_period_buffs(conn: &Connection) -> rusqlite::Result<HashMap<u32, PeriodBuffTemplate>> {
    let mut templates = HashMap::new();
    for_each_row(conn, "SELECT * FROM period_buffs", [], |r| {
        let id = r.u32("id")?;
        templates.insert(
            id,
            PeriodBuffTemplate {
                id,
                add_max_lp: r.i32_or("add_max_lp", 0)?,
                add_speciality_ratio: r.f32_or("add_speciality_ratio", 0.0)?,
                buff_id: r.u32_or("buff_id", 0)?,
                offline_laborpower: r.i32_or("offline_laborpower", 0)?,
                online_laborpower: r.i32_or("online_laborpower", 0)?,
                replace_premium_offline_lp: r.bool_str_or("replace_premium_offline_lp", false)?,
                replace_premium_online_lp: r.bool_str_or("replace_premium_online_lp", false)?,
                use_auction_config: r.bool_str_or("use_auction_config", false)?,
            },
        );
        Ok(())
    })?;
    Ok(templates)
}

/// One `account_attributes` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountAttribute {
    /// `AccountAttributeKind` (`1` auction posting, `2` period buff).
    pub kind_id: i32,
    /// `PeriodBuffId` / `AuctionPostingAccess.Listing` (`0` for auction authority).
    pub kind_value: u32,
    /// Unix seconds UTC.
    pub granted_at: i64,
    /// Unix seconds UTC; `None` = permanent.
    pub expires_at: Option<i64>,
}

impl AccountAttribute {
    /// Still granted at `now` (unix seconds).
    pub fn is_active(&self, now: i64) -> bool {
        self.expires_at.is_none_or(|end| end > now)
    }
}

/// Per-account attribute cache (`connection.AccountAttributes` in C#).
#[derive(Debug, Default)]
pub struct AccountAttributes {
    accounts: Mutex<HashMap<u32, Vec<AccountAttribute>>>,
}

impl AccountAttributes {
    /// The cached rows of `account_id` (empty when not loaded).
    pub fn get(&self, account_id: u32) -> Vec<AccountAttribute> {
        self.accounts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&account_id)
            .cloned()
            .unwrap_or_default()
    }

    /// Replaces the cache of `account_id` (after a load).
    pub fn replace(&self, account_id: u32, attributes: Vec<AccountAttribute>) {
        self.accounts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(account_id, attributes);
    }

    /// Adds / refreshes one `(kind_id, kind_value)` grant.
    pub fn upsert(&self, account_id: u32, attribute: AccountAttribute) {
        let mut map = self.accounts.lock().unwrap_or_else(|e| e.into_inner());
        let rows = map.entry(account_id).or_default();
        rows.retain(|a| a.kind_id != attribute.kind_id || a.kind_value != attribute.kind_value);
        rows.push(attribute);
    }

    /// Deletes every grant of `kind_id` for the account (the `is_add = false` rows).
    pub fn remove_kind(&self, account_id: u32, kind_id: i32) {
        let mut map = self.accounts.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(rows) = map.get_mut(&account_id) {
            rows.retain(|a| a.kind_id != kind_id);
        }
    }

    /// `has_account_attribute(account_id, kind)`: any active (non-expired) grant of `kind_id`.
    pub fn has_account_attribute(&self, account_id: u32, kind_id: i32) -> bool {
        let now = chrono::Utc::now().timestamp();
        self.get(account_id)
            .iter()
            .any(|a| a.kind_id == kind_id && a.is_active(now))
    }
}

/// One `AccountAttributeEffect` template row, as applied to an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountAttributeGrant {
    pub kind_id: i32,
    pub kind_value: u32,
    pub bind_world: bool,
    pub is_add: bool,
    pub count: i32,
    /// `time`: seconds for generic attributes (period buffs use minutes).
    pub time: i32,
}

/// `AccountAttributeEffect.Apply` + `SpecialEffect.AuctionPostAuthority`.
///
/// Generic account-attribute grant/removal (`is_add` upserts `(kind_id, kind_value)`, otherwise
/// every grant of `kind_id` is deleted). Period buffs go through [`grant_period_buff`].
pub fn apply_effect(
    server: &GameServer,
    account_id: u32,
    _world_id: u32,
    grant: AccountAttributeGrant,
) {
    let attributes = &server.systems.economy.account_attributes;
    if grant.is_add {
        let now = chrono::Utc::now().timestamp();
        let expires_at = (grant.time != 0).then(|| now.saturating_add(i64::from(grant.time)));
        attributes.upsert(
            account_id,
            AccountAttribute {
                kind_id: grant.kind_id,
                kind_value: grant.kind_value,
                granted_at: now,
                expires_at,
            },
        );
    } else {
        attributes.remove_kind(account_id, grant.kind_id);
    }
    persist_async(server, account_id);
}

/// 3.5 `AccountManager.HasAuctionPostBuffAuthority(character)`: any active buff (good, bad,
/// hidden, including passives) whose `buff_triggers` fire an `AccountAttributeEffect` granting
/// auction posting authority or the `AuctionPostAuthority` special effect (117).
pub fn has_auction_post_buff_authority(server: &GameServer, player: &PlayerRef) -> bool {
    let c = player.data();
    let Ok((good, bad, hidden)) = c.unit.buffs.all_buffs(true) else {
        return false;
    };
    let data = &server.game_data.systems.skills;
    for buff in good.iter().chain(&bad).chain(&hidden) {
        let buff_id = buff.template.id;
        if buff_id == 0 {
            continue;
        }
        for trigger in data.buff_triggers_for(buff_id) {
            let Some(effect) = data.effect(trigger.effect.0, trigger.effect.1) else {
                continue;
            };
            match effect {
                crate::systems::skills::data::EffectTemplate::AccountAttribute(e) => {
                    if e.is_auction_posting_change() {
                        return true;
                    }
                }
                crate::systems::skills::data::EffectTemplate::Special(s)
                    if s.special_effect_type_id == SPECIAL_AUCTION_POST_AUTHORITY =>
                {
                    return true;
                }
                _ => {}
            }
        }
    }
    false
}

/// `AccountManager.CalculatePeriodBuffExpiry`: a permanent grant stays permanent, otherwise the
/// new duration extends from the current expiry when still active, or from `now`.
pub fn period_buff_expiry(
    existing: Option<&AccountAttribute>,
    duration_minutes: i32,
    now: i64,
) -> Option<i64> {
    if existing.is_some_and(|a| a.kind_id == KIND_PERIOD_BUFF && a.expires_at.is_none()) {
        return None;
    }
    let start = existing
        .and_then(|a| a.expires_at)
        .filter(|&expires| expires > now)
        .unwrap_or(now);
    Some(start.saturating_add(i64::from(duration_minutes.max(1)).saturating_mul(60)))
}

/// `AccountManager.GrantPeriodBuff`: validate the authored template, replace/extend the
/// account's period buff, persist it, update the cache and publish `SCAccountAttributeUpdated`.
pub fn grant_period_buff(
    server: &GameServer,
    player: Option<&PlayerRef>,
    account_id: u32,
    period_buff_id: u32,
    duration_minutes: i32,
    now: i64,
) -> bool {
    if account_id == 0
        || duration_minutes <= 0
        || !server
            .game_data
            .systems
            .economy
            .period_buffs
            .contains_key(&period_buff_id)
    {
        return false;
    }
    let attributes = &server.systems.economy.account_attributes;
    let existing = attributes
        .get(account_id)
        .into_iter()
        .find(|a| a.kind_id == KIND_PERIOD_BUFF && a.kind_value == period_buff_id);
    let expires_at = period_buff_expiry(existing.as_ref(), duration_minutes, now);
    let attribute = AccountAttribute {
        kind_id: KIND_PERIOD_BUFF,
        kind_value: period_buff_id,
        granted_at: now,
        expires_at,
    };
    attributes.upsert(account_id, attribute);
    persist_async(server, account_id);
    if let Some(player) = player {
        player.send(SCAccountAttributeUpdatedPacket {
            account_attribute: KIND_PERIOD_BUFF as u8,
            extra_kind: period_buff_id,
            world_id: 0xFF,
            count: 0,
            start_date: now.max(0) as u64,
            end_date: expires_at.unwrap_or(0).max(0) as u64,
        });
    }
    true
}

/// The active period buff templates of `account_id` at `now`.
pub fn active_period_buffs(
    server: &GameServer,
    account_id: u32,
    now: i64,
) -> Vec<PeriodBuffTemplate> {
    let templates = &server.game_data.systems.economy.period_buffs;
    server
        .systems
        .economy
        .account_attributes
        .get(account_id)
        .into_iter()
        .filter(|a| a.kind_id == KIND_PERIOD_BUFF && a.is_active(now))
        .filter_map(|a| templates.get(&a.kind_value).copied())
        .collect()
}

/// Loads the account's rows into the cache (character select), dropping expired grants.
pub async fn load(server: &GameServer, account_id: u32) {
    let now = chrono::Utc::now().timestamp();
    let _ = sqlx::query(
        "DELETE FROM account_attributes \
         WHERE account_id = ? AND expires_at IS NOT NULL AND expires_at <= FROM_UNIXTIME(?)",
    )
    .bind(account_id)
    .bind(now)
    .execute(&server.db)
    .await;
    match rows(server, account_id).await {
        Ok(attributes) => server.systems.economy.account_attributes.replace(
            account_id,
            attributes
                .into_iter()
                .filter(|a| a.is_active(now))
                .collect(),
        ),
        Err(e) => tracing::error!("account_attributes load({account_id}): {e}"),
    }
}

/// Persists the cached rows of `account_id`, replacing the account's table rows. Saves of one
/// account are serialised by the account lock; the snapshot is taken under it so the last save
/// always writes the newest cache.
pub async fn persist(server: &GameServer, account_id: u32) {
    let attributes = &server.systems.economy.account_attributes;
    let lock = server.accounts.lock_of(account_id);
    let result = persist_locked(attributes, &lock, account_id, |rows| async move {
        write_rows(&server.db, account_id, &rows).await
    })
    .await;
    if let Err(e) = result {
        tracing::error!("account_attributes persist({account_id}): {e}");
    }
}

/// Runs `write` with the newest snapshot of `account_id` while holding its account lock, so
/// overlapping saves cannot interleave their DELETE / INSERT and the last one stores the latest
/// cache.
async fn persist_locked<F, Fut>(
    attributes: &AccountAttributes,
    lock: &tokio::sync::Mutex<()>,
    account_id: u32,
    write: F,
) -> Result<(), sqlx::Error>
where
    F: FnOnce(Vec<AccountAttribute>) -> Fut,
    Fut: std::future::Future<Output = Result<(), sqlx::Error>>,
{
    let _guard = lock.lock().await;
    write(attributes.get(account_id)).await
}

fn naive_utc(t: i64) -> Option<chrono::NaiveDateTime> {
    chrono::DateTime::from_timestamp(t, 0).map(|d| d.naive_utc())
}

async fn write_rows(
    db: &MySqlPool,
    account_id: u32,
    attributes: &[AccountAttribute],
) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    sqlx::query("DELETE FROM account_attributes WHERE account_id = ?")
        .bind(account_id)
        .execute(&mut *tx)
        .await?;
    for a in attributes {
        sqlx::query(
            "INSERT INTO account_attributes \
             (account_id, kind_id, kind_value, granted_at, expires_at) \
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(account_id)
        .bind(a.kind_id)
        .bind(i64::from(a.kind_value))
        .bind(naive_utc(a.granted_at).unwrap_or_default())
        .bind(a.expires_at.and_then(naive_utc))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

async fn rows(server: &GameServer, account_id: u32) -> Result<Vec<AccountAttribute>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT CAST(kind_id AS SIGNED) AS kind_id, \
                CAST(kind_value AS SIGNED) AS kind_value, \
                CAST(UNIX_TIMESTAMP(granted_at) AS SIGNED) AS granted_at, \
                CAST(UNIX_TIMESTAMP(expires_at) AS SIGNED) AS expires_at \
         FROM account_attributes WHERE account_id = ?",
    )
    .bind(account_id)
    .fetch_all(&server.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| AccountAttribute {
            kind_id: r.get::<i64, _>("kind_id") as i32,
            kind_value: r.get::<Option<i64>, _>("kind_value").unwrap_or(0).max(0) as u32,
            granted_at: r.get::<Option<i64>, _>("granted_at").unwrap_or(0),
            expires_at: r.get::<Option<i64>, _>("expires_at"),
        })
        .collect())
}

/// Saves in the background (skill effects are synchronous).
fn persist_async(server: &GameServer, account_id: u32) {
    let (Some(srv), Ok(handle)) = (server.self_arc(), tokio::runtime::Handle::try_current()) else {
        tracing::warn!("account_attributes: no Tokio runtime to persist account {account_id}");
        return;
    };
    handle.spawn(async move { persist(&srv, account_id).await });
}

/// Drops expired rows from the cache (not needed for `has_account_attribute`, which checks the
/// expiry; kept for callers that want the stored set pruned).
pub fn prune_expired(attributes: &mut Vec<AccountAttribute>, now: i64) {
    attributes.retain(|a| a.is_active(now));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attr(kind_id: i32, kind_value: u32, end_time: Option<i64>) -> AccountAttribute {
        AccountAttribute {
            kind_id,
            kind_value,
            granted_at: 0,
            expires_at: end_time,
        }
    }

    #[tokio::test]
    async fn account_attribute_effect_grants_period_buff_only_for_valid_item_cast() {
        use crate::data::items::ItemTemplate;
        use crate::models::container::slot_type;
        use crate::systems::economy::bridges::EconomyForSkills;
        use crate::systems::economy::tests::{give, test_data, world_with};
        use crate::systems::skills::data::effects::AccountAttributeEffect;
        use crate::systems::skills::data::{EffectKind, EffectTemplate};
        use crate::systems::skills::effects::{EffectArgs, EffectSource};
        use crate::systems::skills::ext::ItemSkillHooks;
        use crate::systems::skills::geometry::Target;
        use crate::systems::skills::state::SkillRun;
        use crate::systems::skills::types::{
            CastAction, SkillCastTarget, SkillCaster, SkillObject,
        };
        use crate::world::WorldObject;
        use std::sync::Arc;

        let mut data = test_data();
        let mut item_template = ItemTemplate::plain(7000, 1);
        item_template.use_skill_id = 9000;
        data.items.templates.insert(7000, item_template);
        data.systems.economy.period_buffs.insert(
            3,
            PeriodBuffTemplate {
                id: 3,
                add_max_lp: 1000,
                ..Default::default()
            },
        );
        let mut w = world_with(data);
        w.pa.data().account_id = 77;
        let item_id = give(&w, &w.pa, slot_type::INVENTORY, 7000, 1, 0);
        w.a.drain_untagged();
        let skill = SkillRun::new(
            Arc::new(crate::systems::skills::tests::skill_template(9000)),
            1,
        );
        let args = EffectArgs {
            caster: Some(WorldObject::from(&w.pa)),
            caster_caster: SkillCaster::Item {
                obj_id: w.pa.obj_id,
                item_id,
                item_template_id: 7000,
                type1: 0,
                type2: 0,
            },
            target: Target::Obj(WorldObject::from(&w.pa)),
            target_caster: SkillCastTarget::Unit(w.pa.obj_id),
            cast: CastAction::Skill {
                skill_id: 9000,
                tl_id: 1,
            },
            source: EffectSource::from_skill(skill.clone()),
            skill_object: &SkillObject::None,
        };
        let template = EffectTemplate::AccountAttribute(AccountAttributeEffect {
            id: 1,
            kind_id: KIND_PERIOD_BUFF as u32,
            kind_value: 3,
            bind_world: false,
            is_add: true,
            count: 0,
            time: 5,
        });
        assert!(EconomyForSkills.apply_effect(
            &w.server,
            EffectKind::AccountAttributeEffect,
            &template,
            &args
        ));
        let rows = w.server.systems.economy.account_attributes.get(77);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind_id, KIND_PERIOD_BUFF);
        assert_eq!(rows[0].kind_value, 3);
        assert!(rows[0].expires_at.is_some());
        assert!(w
            .a
            .drain_untagged_ops()
            .contains(&crate::opcodes::sc::SCAccountAttributeUpdatedPacket));

        // Without the matching source item the effect refuses and cancels the skill.
        let bad_skill = SkillRun::new(
            Arc::new(crate::systems::skills::tests::skill_template(9000)),
            1,
        );
        let bad_args = EffectArgs {
            caster_caster: SkillCaster::Item {
                obj_id: w.pa.obj_id,
                item_id: 0xDEAD,
                item_template_id: 7000,
                type1: 0,
                type2: 0,
            },
            source: EffectSource::from_skill(bad_skill.clone()),
            ..args
        };
        assert!(EconomyForSkills.apply_effect(
            &w.server,
            EffectKind::AccountAttributeEffect,
            &template,
            &bad_args
        ));
        assert!(bad_skill.state().cancelled);
        let frames = w.a.drain_untagged();
        assert_eq!(
            frames,
            vec![(
                crate::opcodes::sc::SCErrorMsgPacket,
                crate::net::packet::encode(&crate::packets::world::SCErrorMsgPacket::new(
                    crate::systems::economy::error_message::ITEM_CANNOT_USE,
                    0,
                    true
                ))[4..]
                    .to_vec()
            )]
        );
    }

    #[test]
    fn period_buff_expiry_extends_active_grants_and_keeps_permanent() {
        let now = 1_000;
        assert_eq!(period_buff_expiry(None, 5, now), Some(1_300));
        let active = attr(KIND_PERIOD_BUFF, 3, Some(1_200));
        assert_eq!(period_buff_expiry(Some(&active), 5, now), Some(1_500));
        let expired = attr(KIND_PERIOD_BUFF, 3, Some(900));
        assert_eq!(period_buff_expiry(Some(&expired), 5, now), Some(1_300));
        let permanent = attr(KIND_PERIOD_BUFF, 3, None);
        assert_eq!(period_buff_expiry(Some(&permanent), 5, now), None);
        let different = attr(KIND_AUCTION_POST_AUTHORITY, 3, None);
        assert_eq!(period_buff_expiry(Some(&different), 5, now), Some(1_300));
    }

    #[test]
    fn add_permanent_grants_the_kind() {
        let attributes = AccountAttributes::default();
        attributes.upsert(7, attr(KIND_AUCTION_POST_AUTHORITY, 0, None));
        assert!(attributes.has_account_attribute(7, KIND_AUCTION_POST_AUTHORITY));
        assert!(!attributes.has_account_attribute(7, KIND_PERIOD_BUFF));
        assert!(!attributes.has_account_attribute(8, KIND_AUCTION_POST_AUTHORITY));
        let stored = attributes.get(7);
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].expires_at, None);
    }

    #[test]
    fn remove_deletes_every_grant_of_the_kind() {
        let attributes = AccountAttributes::default();
        attributes.upsert(7, attr(KIND_AUCTION_POST_AUTHORITY, 0, None));
        attributes.upsert(7, attr(KIND_AUCTION_POST_AUTHORITY, 3, None));
        attributes.upsert(7, attr(KIND_PERIOD_BUFF, 0, None));
        attributes.remove_kind(7, KIND_AUCTION_POST_AUTHORITY);
        assert!(!attributes.has_account_attribute(7, KIND_AUCTION_POST_AUTHORITY));
        assert!(attributes.has_account_attribute(7, KIND_PERIOD_BUFF));
    }

    #[test]
    fn expired_grants_are_inactive() {
        let attributes = AccountAttributes::default();
        let now = chrono::Utc::now().timestamp();
        attributes.upsert(7, attr(KIND_PERIOD_BUFF, 3, Some(now - 1)));
        assert!(!attributes.has_account_attribute(7, KIND_PERIOD_BUFF));
        attributes.upsert(7, attr(KIND_PERIOD_BUFF, 3, Some(now + 60)));
        assert!(attributes.has_account_attribute(7, KIND_PERIOD_BUFF));
    }

    #[test]
    fn upsert_replaces_the_same_kind_and_value_only() {
        let attributes = AccountAttributes::default();
        let now = chrono::Utc::now().timestamp();
        attributes.upsert(
            7,
            AccountAttribute {
                granted_at: 1,
                ..attr(KIND_PERIOD_BUFF, 3, Some(now + 60))
            },
        );
        attributes.upsert(7, attr(KIND_PERIOD_BUFF, 4, None));
        attributes.upsert(
            7,
            AccountAttribute {
                granted_at: 9,
                ..attr(KIND_PERIOD_BUFF, 3, None)
            },
        );
        let rows = attributes.get(7);
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows.iter()
                .find(|a| a.kind_value == 3)
                .map(|a| (a.granted_at, a.expires_at)),
            Some((9, None))
        );
    }

    #[test]
    fn prune_drops_only_expired_rows() {
        let now = chrono::Utc::now().timestamp();
        let mut rows = vec![
            attr(KIND_PERIOD_BUFF, 3, Some(now - 1)),
            attr(KIND_PERIOD_BUFF, 4, None),
        ];
        prune_expired(&mut rows, now);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind_value, 4);
    }

    #[tokio::test]
    async fn grant_period_buff_caches_extends_keeps_permanent_and_publishes_update() {
        use crate::data::GameData;
        use crate::net::packet::encode;
        use crate::opcodes::sc;
        use crate::test_support::{spawn_player, test_character, test_server_with, TestClient};

        let mut data = GameData::empty();
        data.systems.economy.period_buffs.insert(
            3,
            PeriodBuffTemplate {
                id: 3,
                ..Default::default()
            },
        );
        let server = test_server_with(data);
        let mut client = TestClient::new(&server, 1, 1);
        let mut c = test_character(1, "Period", 100.0, 100.0);
        c.account_id = 77;
        let p = spawn_player(&server, &client, c, 0x100);
        let now = 1_000_000;
        assert!(grant_period_buff(&server, Some(&p), 77, 3, 5, now));
        assert_eq!(
            client.drain_untagged(),
            vec![(
                sc::SCAccountAttributeUpdatedPacket,
                encode(&SCAccountAttributeUpdatedPacket {
                    account_attribute: KIND_PERIOD_BUFF as u8,
                    extra_kind: 3,
                    world_id: 0xFF,
                    count: 0,
                    start_date: now as u64,
                    end_date: (now + 300) as u64,
                })[4..]
                    .to_vec(),
            )]
        );
        let rows = server.systems.economy.account_attributes.get(77);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].expires_at, Some(now + 300));
        assert_eq!(active_period_buffs(&server, 77, now + 299).len(), 1);
        assert!(active_period_buffs(&server, 77, now + 300).is_empty());

        // Unknown template or non-positive duration is refused, existing row untouched.
        assert!(!grant_period_buff(&server, Some(&p), 77, 999, 5, now));
        assert!(!grant_period_buff(&server, Some(&p), 77, 3, 0, now));
        assert_eq!(
            server.systems.economy.account_attributes.get(77)[0].expires_at,
            Some(now + 300)
        );
        // An active grant extends from its current expiry.
        assert!(grant_period_buff(&server, Some(&p), 77, 3, 10, now + 100));
        assert_eq!(
            server.systems.economy.account_attributes.get(77)[0].expires_at,
            Some(now + 300 + 600)
        );
        // An expired grant restarts from now.
        assert!(grant_period_buff(&server, Some(&p), 77, 3, 1, now + 5_000));
        assert_eq!(
            server.systems.economy.account_attributes.get(77)[0].expires_at,
            Some(now + 5_060)
        );
        // A permanent grant stays permanent.
        server.systems.economy.account_attributes.upsert(
            77,
            AccountAttribute {
                kind_id: KIND_PERIOD_BUFF,
                kind_value: 3,
                granted_at: 0,
                expires_at: None,
            },
        );
        assert!(grant_period_buff(&server, Some(&p), 77, 3, 5, now + 6_000));
        assert_eq!(
            server.systems.economy.account_attributes.get(77)[0].expires_at,
            None
        );
    }

    #[test]
    fn period_buffs_loader_reads_all_columns() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE period_buffs (id INT, add_max_lp INT, add_speciality_ratio REAL,
                buff_id INT, offline_laborpower INT, online_laborpower INT,
                replace_premium_offline_lp INT, replace_premium_online_lp INT,
                use_auction_config INT);
             INSERT INTO period_buffs VALUES (3, 1000, 2.0, 20514, 5, 0, 0, 0, 1);",
        )
        .unwrap();
        let loaded = load_period_buffs(&conn).unwrap();
        let p = loaded[&3];
        assert_eq!(p.add_max_lp, 1000);
        assert_eq!(p.add_speciality_ratio, 2.0);
        assert_eq!(p.buff_id, 20514);
        assert_eq!(p.offline_laborpower, 5);
        assert!(p.use_auction_config);
        assert!(!p.replace_premium_online_lp);
    }

    async fn record_write(
        writing: &std::sync::atomic::AtomicUsize,
        max_writing: &std::sync::atomic::AtomicUsize,
        writes: &Mutex<Vec<Vec<AccountAttribute>>>,
        rows: Vec<AccountAttribute>,
    ) {
        use std::sync::atomic::Ordering;
        let now = writing.fetch_add(1, Ordering::SeqCst) + 1;
        max_writing.fetch_max(now, Ordering::SeqCst);
        writes.lock().unwrap_or_else(|e| e.into_inner()).push(rows);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        writing.fetch_sub(1, Ordering::SeqCst);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn saves_of_one_account_are_serialised_and_write_the_latest_cache() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use std::time::Duration;

        let attributes = Arc::new(AccountAttributes::default());
        attributes.upsert(7, attr(KIND_AUCTION_POST_AUTHORITY, 0, None));
        let lock = Arc::new(tokio::sync::Mutex::new(()));
        let writes = Arc::new(Mutex::new(Vec::<Vec<AccountAttribute>>::new()));
        let writing = Arc::new(AtomicUsize::new(0));
        let max_writing = Arc::new(AtomicUsize::new(0));
        let first_snapshot = Arc::new(tokio::sync::Notify::new());
        let release_first = Arc::new(tokio::sync::Notify::new());

        let first = tokio::spawn({
            let attributes = attributes.clone();
            let lock = lock.clone();
            let writes = writes.clone();
            let writing = writing.clone();
            let max_writing = max_writing.clone();
            let first_snapshot = first_snapshot.clone();
            let release_first = release_first.clone();
            async move {
                persist_locked(&attributes, &lock, 7, |rows| {
                    let writes = writes.clone();
                    let writing = writing.clone();
                    let max_writing = max_writing.clone();
                    let first_snapshot = first_snapshot.clone();
                    let release_first = release_first.clone();
                    async move {
                        first_snapshot.notify_one();
                        release_first.notified().await;
                        record_write(&writing, &max_writing, &writes, rows).await;
                        Ok(())
                    }
                })
                .await
                .unwrap();
            }
        });

        first_snapshot.notified().await;
        attributes.upsert(7, attr(KIND_PERIOD_BUFF, 2, None));
        let second = tokio::spawn({
            let attributes = attributes.clone();
            let lock = lock.clone();
            let writes = writes.clone();
            let writing = writing.clone();
            let max_writing = max_writing.clone();
            async move {
                persist_locked(&attributes, &lock, 7, |rows| async move {
                    record_write(&writing, &max_writing, &writes, rows).await;
                    Ok(())
                })
                .await
                .unwrap();
            }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        release_first.notify_one();
        first.await.unwrap();
        second.await.unwrap();

        let writes = writes.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(max_writing.load(Ordering::SeqCst), 1, "saves overlapped");
        assert_eq!(writes.len(), 2);
        assert_eq!(
            writes[0],
            vec![attr(KIND_AUCTION_POST_AUTHORITY, 0, None)],
            "the first save saw the cache before the second change"
        );
        assert_eq!(
            writes[1],
            vec![
                attr(KIND_AUCTION_POST_AUTHORITY, 0, None),
                attr(KIND_PERIOD_BUFF, 2, None)
            ],
            "the second save must see the newest cache"
        );
        assert_eq!(
            *writes.last().unwrap(),
            attributes.get(7),
            "the last save must store the newest cache"
        );
    }

    #[tokio::test]
    async fn has_auction_post_buff_authority_accepts_account_attribute_and_special_117() {
        use crate::systems::skills::buffs::add_buff_by_id;
        use crate::systems::skills::data::effects::{AccountAttributeEffect, EffectTemplate};
        use crate::systems::skills::data::{BuffTemplate, BuffTriggerTemplate, EffectKind};
        use crate::world::WorldObject;

        let mut d = crate::data::GameData::empty();
        for id in [7100, 7101] {
            d.systems.skills.add_buff(BuffTemplate {
                id,
                kind: 1,
                duration: 60_000,
                stack_rule: 1,
                ..Default::default()
            });
        }
        d.systems.skills.add_effect(
            EffectKind::AccountAttributeEffect,
            EffectTemplate::AccountAttribute(AccountAttributeEffect {
                id: 50,
                kind_id: 1,
                kind_value: 0,
                bind_world: false,
                is_add: true,
                count: 0,
                time: 0,
            }),
            50,
        );
        d.systems.skills.add_effect(
            EffectKind::SpecialEffect,
            EffectTemplate::Special(crate::systems::skills::data::effects::SpecialEffect {
                id: 51,
                special_effect_type_id: SPECIAL_AUCTION_POST_AUTHORITY,
                value1: 0,
                value2: 0,
                value3: 0,
                value4: 0,
            }),
            51,
        );
        d.systems.skills.buff_triggers.insert(
            7100,
            vec![BuffTriggerTemplate {
                id: 1,
                effect: (EffectKind::AccountAttributeEffect, 50),
                ..Default::default()
            }],
        );
        d.systems.skills.buff_triggers.insert(
            7101,
            vec![BuffTriggerTemplate {
                id: 2,
                effect: (EffectKind::SpecialEffect, 51),
                ..Default::default()
            }],
        );
        let server = crate::test_support::test_server_with(d);
        let mut client = crate::test_support::TestClient::new(&server, 1, 2001);
        let p = crate::test_support::spawn_player(
            &server,
            &client,
            crate::test_support::test_character(1, "Al", 100.0, 100.0),
            0x100,
        );
        let obj = WorldObject::from(&p);
        assert!(!has_auction_post_buff_authority(&server, &p));
        add_buff_by_id(&server, &obj, 7100, &obj, 0);
        assert!(has_auction_post_buff_authority(&server, &p));
        add_buff_by_id(&server, &obj, 7101, &obj, 0);
        assert!(has_auction_post_buff_authority(&server, &p));
        let _ = &mut client;
    }

    #[test]
    fn account_attribute_effect_auction_posting_change_shape() {
        use crate::systems::skills::data::effects::AccountAttributeEffect;
        let base = AccountAttributeEffect {
            id: 1,
            kind_id: KIND_AUCTION_POST_AUTHORITY as u32,
            kind_value: 0,
            bind_world: false,
            is_add: true,
            count: 0,
            time: 0,
        };
        assert!(base.is_auction_posting_change());
        assert!(!AccountAttributeEffect {
            is_add: false,
            ..base
        }
        .is_auction_posting_change());
        assert!(!AccountAttributeEffect { kind_id: 2, ..base }.is_auction_posting_change());
        assert!(!AccountAttributeEffect {
            kind_value: 1,
            ..base
        }
        .is_auction_posting_change());
        assert!(!AccountAttributeEffect {
            bind_world: true,
            ..base
        }
        .is_auction_posting_change());
        assert!(!AccountAttributeEffect { count: 1, ..base }.is_auction_posting_change());
        assert!(!AccountAttributeEffect { time: 1, ..base }.is_auction_posting_change());
    }
}
