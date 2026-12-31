//! `LoginController`: account lookup/creation, password checks, reconnection tokens.

use std::net::IpAddr;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use anyhow::Context;
use dashmap::{DashMap, DashSet};
use regex::Regex;
use sqlx::MySqlPool;
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore};

use super::game::GameController;
use crate::config::{KoreaAuthOptions, ReconnectOptions, SecurityOptions};
use crate::models::{
    AccountId, GameServerId, KoreaAuthInfo, LoginDeniedReason, LoginResult, PasswordUpgrade,
    ReconnectFailure, ReconnectResult, TwoFactorRequirements,
};
use crate::network::internal::InternalConnection;
use crate::packets::l2g::LgPlayerReconnect;
use crate::services::abuse::{CreationLimit, PasswordLimits};
use crate::services::password::{
    Password, PasswordError, PasswordKind, PasswordService, PasswordVerificationResult,
};
use crate::services::two_factor::TwoFactorService;
use crate::services::{korea, sha256_crypt};

/// New accounts use ASCII letters and digits plus `_ . - @`, with the existing 32-character
/// limit. ASCII keeps two names from comparing equal under the database collation.
static USERNAME_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[A-Za-z0-9_.\-@]{1,32}\z").expect("valid regex"));

pub fn is_valid_username(username: &str) -> bool {
    USERNAME_REGEX.is_match(username)
}

fn unix_now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// `string.ReplaceLineEndings(" ")` for log output.
fn log_safe(s: &str) -> String {
    s.replace("\r\n", " ").replace(
        ['\r', '\n', '\u{0085}', '\u{2028}', '\u{2029}', '\u{000C}'],
        " ",
    )
}

/// The columns of `users` the login path uses.
type UserRow = (u64, Option<String>, Option<String>, i64, i64, String);

/// One issued reconnect token. The token itself is the map key.
struct ReconnectToken {
    account_id: AccountId,
    /// The client IP of the fully authenticated login that the token was issued for.
    client_ip: IpAddr,
    expires_at: Instant,
    created_at: Instant,
}

struct HashWork {
    workers: Arc<Semaphore>,
    waiters: Semaphore,
    active_ips: Arc<DashSet<IpAddr>>,
    limit_per_ip: bool,
}

struct HashIpGuard {
    active_ips: Arc<DashSet<IpAddr>>,
    ip: IpAddr,
}

impl Drop for HashIpGuard {
    fn drop(&mut self) {
        self.active_ips.remove(&self.ip);
    }
}

impl HashWork {
    fn new(workers: usize, waiters: usize, limit_per_ip: bool) -> Self {
        Self {
            workers: Arc::new(Semaphore::new(workers)),
            waiters: Semaphore::new(waiters),
            active_ips: Arc::new(DashSet::new()),
            limit_per_ip,
        }
    }

    async fn acquire_worker(&self, wait: bool) -> Option<OwnedSemaphorePermit> {
        if let Ok(permit) = self.workers.clone().try_acquire_owned() {
            return Some(permit);
        }
        if !wait {
            return None;
        }
        let _waiting = self.waiters.try_acquire().ok()?;
        self.workers.clone().acquire_owned().await.ok()
    }

    async fn run<T: Send + 'static>(
        &self,
        ip: IpAddr,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> anyhow::Result<Option<T>> {
        self.run_with_wait(ip, true, work).await
    }

    async fn run_with_wait<T: Send + 'static>(
        &self,
        ip: IpAddr,
        wait: bool,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> anyhow::Result<Option<T>> {
        let ip = ip.to_canonical();
        let ip_guard = if self.limit_per_ip && !ip.is_loopback() {
            if !self.active_ips.insert(ip) {
                return Ok(None);
            }
            Some(HashIpGuard {
                active_ips: self.active_ips.clone(),
                ip,
            })
        } else {
            None
        };
        let Some(permit) = self.acquire_worker(wait).await else {
            return Ok(None);
        };
        Ok(Some(
            tokio::task::spawn_blocking(move || {
                // The task can outlive the connection that submitted it.
                let _guards = (permit, ip_guard);
                work()
            })
            .await?,
        ))
    }
}

pub struct LoginController {
    pool: MySqlPool,
    passwords: PasswordService,
    auto_account: bool,
    upgrade_password_hashes: bool,
    korea: KoreaAuthOptions,
    two_factor: TwoFactorService,
    reconnect: ReconnectOptions,
    /// (game server, token) -> token binding. Tokens are single-use and expire.
    tokens: DashMap<(GameServerId, u32), ReconnectToken>,
    /// Client IP of the last fully authenticated login, for token binding.
    last_login_ip: DashMap<AccountId, IpAddr>,
    /// Failed-password limits per client IP and per account name (`Security:PasswordFailure*`).
    password_limits: PasswordLimits,
    /// Accounts one IP may create per hour (`Security:AccountCreationsPerIpHour`).
    creation_limit: CreationLimit,
    /// Caps concurrent CPU-heavy PBKDF2 / sha256_crypt `spawn_blocking` tasks so a login flood
    /// cannot spawn hundreds of OS threads and thrash CPU cores.
    hashes: HashWork,
    auto_create_lock: Arc<Mutex<()>>,
}

impl LoginController {
    pub fn new(
        pool: MySqlPool,
        passwords: PasswordService,
        auto_account: bool,
        korea: KoreaAuthOptions,
        two_factor: TwoFactorService,
        reconnect: ReconnectOptions,
        security: &SecurityOptions,
    ) -> Self {
        let max_hash_workers = if security.max_concurrent_password_hashes == 0 {
            (std::thread::available_parallelism()
                .map(usize::from)
                .unwrap_or(1)
                / 2)
            .max(1)
        } else {
            security.max_concurrent_password_hashes as usize
        };
        Self {
            pool,
            passwords,
            auto_account,
            upgrade_password_hashes: security.upgrade_password_hashes,
            korea,
            two_factor,
            reconnect,
            tokens: DashMap::new(),
            last_login_ip: DashMap::new(),
            password_limits: PasswordLimits::new(
                security.password_failure_limit,
                Duration::from_secs(security.password_failure_window_seconds.into()),
                Duration::from_secs(security.password_block_seconds.into()),
            ),
            creation_limit: CreationLimit::new(
                security.account_creations_per_ip_hour,
                Duration::from_secs(3600),
            ),
            hashes: HashWork::new(
                max_hash_workers,
                security.max_waiting_password_hashes as usize,
                security.limit_password_hashes_per_ip,
            ),
            auto_create_lock: Arc::new(Mutex::new(())),
        }
    }

    /// A refused password attempt, answered exactly like a wrong password.
    fn bad_password() -> LoginResult {
        LoginResult::denied(LoginDeniedReason::BAD_ACCOUNT)
    }

    /// Counts a failed password attempt and logs each new block at debug.
    fn record_password_failure(&self, username: &str, ip: IpAddr) {
        let blocks = self
            .password_limits
            .record_failure(ip, username, Instant::now());
        if blocks.ip || blocks.pair {
            tracing::debug!("Too many failed password attempts from {ip}: blocked");
        }
        if blocks.account {
            tracing::debug!(
                "Too many failed password attempts for account '{}' (last from {ip}): blocked",
                log_safe(username)
            );
        }
    }

    fn hash_busy() -> LoginResult {
        tracing::debug!("Password hashing is busy; login may be retried");
        LoginResult::busy()
    }

    async fn hash_for_storage(
        &self,
        password: &Password,
        ip: IpAddr,
    ) -> anyhow::Result<Option<String>> {
        let svc = self.passwords.clone();
        let pw = password.clone();
        Ok(self
            .hashes
            .run(ip, move || svc.hash_for_storage(&pw))
            .await?
            .transpose()?)
    }

    async fn korea_hash(&self, plaintext: &str, ip: IpAddr) -> anyhow::Result<Option<String>> {
        let pw = plaintext.to_string();
        let rounds = self.korea.rounds;
        self.hashes
            .run(ip, move || korea::compute(&pw, rounds))
            .await
    }

    async fn find_user(&self, username: &str) -> anyhow::Result<Option<UserRow>> {
        Ok(sqlx::query_as(
            "SELECT CAST(id AS UNSIGNED), password, korea_challenge_hash, CAST(banned AS SIGNED), CAST(ban_reason AS SIGNED), last_ip \
             FROM users WHERE username = ?",
        )
        .bind(username)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// EU method auth.
    pub async fn login(
        &self,
        username: &str,
        password: &Password,
        ip: IpAddr,
    ) -> anyhow::Result<LoginResult> {
        if self
            .password_limits
            .is_blocked(ip, username, Instant::now())
        {
            return Ok(Self::bad_password());
        }
        if let Some(row) = self.find_user(username).await? {
            return self.login_existing(username, password, ip, row).await;
        }
        if self
            .password_limits
            .is_account_blocked(ip, username, None, Instant::now())
        {
            return Ok(Self::bad_password());
        }
        if self.auto_account {
            return self.create_and_login_invalid(username, password, ip).await;
        }
        self.record_password_failure(username, ip);
        Ok(Self::bad_password())
    }

    async fn login_existing(
        &self,
        username: &str,
        password: &Password,
        ip: IpAddr,
        (id, stored_password, stored_korea_hash, banned, ban_reason, last_ip): UserRow,
    ) -> anyhow::Result<LoginResult> {
        if self.password_limits.is_account_blocked(
            ip,
            username,
            last_ip.parse().ok(),
            Instant::now(),
        ) {
            return Ok(Self::bad_password());
        }
        // C#: reader.GetString("password") throws on NULL.
        let stored_password = stored_password.context("users.password is NULL")?;
        let svc = self.passwords.clone();
        let pw = password.clone();
        let Some((verification, stored_password)) = self
            .hashes
            .run(ip, move || {
                (svc.verify_password(&stored_password, &pw), stored_password)
            })
            .await?
        else {
            return Ok(Self::hash_busy());
        };
        if verification == PasswordVerificationResult::Failed {
            self.record_password_failure(username, ip);
            return Ok(Self::bad_password());
        }
        self.password_limits.record_success(username, ip);

        let account_id = AccountId(id as u32);
        // The account's verified factors are always enforced by the authentication flow. The ban
        // check then happens after them, like the Korea flow, so a password holder who lacks a
        // factor learns nothing about the account.
        let two_factor = self.two_factor.get_requirements(account_id).await?;
        if banned != 0 && !two_factor.any_required() {
            return Ok(LoginResult::denied(LoginDeniedReason(ban_reason as u8)));
        }

        let plaintext = password.kind == PasswordKind::Plaintext;
        let korea_rehash_needed = self.korea.enabled
            && plaintext
            && match &stored_korea_hash {
                None => true,
                Some(h) => sha256_crypt::parse_rounds(h)? != self.korea.rounds,
            };

        let now = unix_now();
        let result = if korea_rehash_needed {
            let Some(korea_hash) = self.korea_hash(&password.value, ip).await? else {
                return Ok(Self::hash_busy());
            };
            sqlx::query("UPDATE `users` SET korea_challenge_hash = ?, updated_at = ? WHERE id = ?")
                .bind(korea_hash)
                .bind(now)
                .bind(account_id.0)
                .execute(&self.pool)
                .await?
        } else {
            // `last_ip` / `last_login` are written by `record_login` once every factor passed.
            sqlx::query("UPDATE `users` SET updated_at = ? WHERE id = ?")
                .bind(now)
                .bind(account_id.0)
                .execute(&self.pool)
                .await?
        };
        if result.rows_affected() != 1 {
            tracing::warn!("Database update failed, error occurred while updating the account");
        }

        let mut login = LoginResult::ok_with_two_factor(account_id, two_factor);
        if self.upgrade_password_hashes
            && verification == PasswordVerificationResult::SuccessRehashNeeded
        {
            let svc = self.passwords.clone();
            let pw = password.clone();
            // An optional rehash can use a free worker but never joins the login wait queue.
            match self
                .hashes
                .run_with_wait(ip, false, move || {
                    let replacement = svc.rehash_verified(&stored_password, &pw)?;
                    Some(PasswordUpgrade {
                        previous: stored_password,
                        replacement,
                    })
                })
                .await
            {
                Ok(Some(Some(upgrade))) if two_factor.any_required() => {
                    login.password_upgrade = Some(upgrade);
                }
                Ok(Some(Some(upgrade))) => self.finish_password_upgrade(account_id, upgrade).await,
                Err(_) => tracing::debug!("Could not prepare password upgrade"),
                _ => {}
            }
        }
        Ok(login)
    }

    pub(crate) async fn finish_password_upgrade(
        &self,
        account_id: AccountId,
        upgrade: PasswordUpgrade,
    ) {
        // Exact comparison prevents a login racing with a password reset from overwriting it.
        let update = sqlx::query(
            "UPDATE `users` SET password = ?, updated_at = ? WHERE id = ? AND CAST(password AS BINARY) = ?",
        )
        .bind(upgrade.replacement)
        .bind(unix_now())
        .bind(account_id.0)
        .bind(upgrade.previous)
        .execute(&self.pool);
        if !matches!(
            tokio::time::timeout(Duration::from_secs(1), update).await,
            Ok(Ok(_))
        ) {
            tracing::debug!("Could not persist password upgrade");
        }
    }

    /// Records a fully authenticated login after every required factor passed: the account's
    /// `last_ip` / `last_login` / `updated_at` and the "connected" log line.
    pub async fn record_login(
        &self,
        account_id: AccountId,
        username: &str,
        ip: IpAddr,
    ) -> anyhow::Result<()> {
        let now = unix_now();
        let ip_s = ip.to_string();
        let result = sqlx::query(
            "UPDATE `users` SET last_ip = ?, last_login = ?, updated_at = ? WHERE id = ?",
        )
        .bind(&ip_s)
        .bind(now)
        .bind(now)
        .bind(account_id.0)
        .execute(&self.pool)
        .await?;
        if result.rows_affected() != 1 {
            tracing::warn!(
                "Database update failed, error occurred while updating account login IP and time"
            );
        }
        self.last_login_ip.insert(account_id, ip);
        tracing::info!("{} connected.", log_safe(username));
        Ok(())
    }

    /// The Korea challenge-response material for `username`, or `None` if the account does not
    /// exist or has no `korea_challenge_hash` yet (the user must log in via EU auth first to seed
    /// it while `KoreaAuth:Enabled=true`).
    pub async fn get_korea_auth_info(
        &self,
        username: &str,
    ) -> anyhow::Result<Option<KoreaAuthInfo>> {
        let row: Option<(u64, Option<String>)> = sqlx::query_as(
            "SELECT CAST(id AS UNSIGNED), korea_challenge_hash FROM users WHERE username = ?",
        )
        .bind(username)
        .fetch_optional(&self.pool)
        .await?;
        let Some((id, Some(stored))) = row else {
            return Ok(None);
        };
        let (rounds, salt, raw) = sha256_crypt::parse(&stored)?;
        Ok(Some(KoreaAuthInfo {
            account_id: AccountId(id as u32),
            challenge_key_hash: raw,
            challenge_salt: salt,
            challenge_rounds: rounds,
        }))
    }

    /// Ban status of an account; called after successful challenge verification so account status
    /// is not leaked before authentication.
    pub async fn check_ban_status(
        &self,
        account_id: AccountId,
    ) -> anyhow::Result<(bool, LoginDeniedReason)> {
        let row: Option<(i64, i64)> = sqlx::query_as(
            "SELECT CAST(banned AS SIGNED), CAST(ban_reason AS SIGNED) FROM users WHERE id = ?",
        )
        .bind(account_id.0)
        .fetch_optional(&self.pool)
        .await?;
        Ok(match row {
            None => (false, LoginDeniedReason::default()),
            Some((banned, reason)) => {
                let banned = banned != 0;
                (
                    banned,
                    if banned {
                        LoginDeniedReason(reason as u8)
                    } else {
                        LoginDeniedReason::default()
                    },
                )
            }
        })
    }

    fn creation_refused(&self, username: &str, ip: IpAddr) -> LoginResult {
        self.record_password_failure(username, ip);
        tracing::debug!(
            "Account creation limit reached for {ip}: refusing to create '{}'",
            log_safe(username)
        );
        Self::bad_password()
    }

    async fn create_and_login_invalid(
        &self,
        username: &str,
        password: &Password,
        ip: IpAddr,
    ) -> anyhow::Result<LoginResult> {
        if !is_valid_username(username) {
            self.record_password_failure(username, ip);
            tracing::debug!(
                "Invalid username for account creation from {ip}: '{}'",
                log_safe(username)
            );
            return Ok(Self::bad_password());
        }
        if !self.creation_limit.can_create(ip, Instant::now()) {
            return Ok(self.creation_refused(username, ip));
        }
        let password_hash = match self.hash_for_storage(password, ip).await {
            Ok(Some(hash)) => hash,
            Ok(None) => return Ok(Self::hash_busy()),
            Err(err) if err.is::<PasswordError>() => {
                self.record_password_failure(username, ip);
                return Ok(Self::bad_password());
            }
            Err(err) => return Err(err),
        };
        let korea_hash = if self.korea.enabled && password.kind == PasswordKind::Plaintext {
            let Some(hash) = self.korea_hash(&password.value, ip).await? else {
                return Ok(Self::hash_busy());
            };
            Some(hash)
        } else {
            None
        };

        // The initial lookup is outside the lock. Recheck with the database's username
        // collation before inserting, then serialize the insert with every other creation.
        let create_guard = self.auto_create_lock.clone().lock_owned().await;
        if let Some(row) = self.find_user(username).await? {
            drop(create_guard);
            return self.login_existing(username, password, ip, row).await;
        }
        if !self.creation_limit.try_acquire(ip, Instant::now()) {
            return Ok(self.creation_refused(username, ip));
        }
        let now = unix_now();
        let ip_s = ip.to_string();
        let insert_username = username.to_owned();
        let pool = self.pool.clone();
        // Once sent, MySQL can commit the insert even if the socket is evicted. Hold the
        // lock until the database has answered independently of the socket task.
        let inserted = tokio::spawn(async move {
            let _create_guard = create_guard;
            if let Some(korea_hash) = korea_hash {
            sqlx::query(
                "INSERT into users (username, password, korea_challenge_hash, email, last_ip, last_login, created_at, updated_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&insert_username)
            .bind(&password_hash)
            .bind(korea_hash)
            .bind("")
            .bind(&ip_s)
            .bind(now)
            .bind(now)
            .bind(now)
            .execute(&pool)
            .await
        } else {
            sqlx::query(
                "INSERT into users (username, password, email, last_ip, last_login, created_at, updated_at) \
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&insert_username)
            .bind(&password_hash)
            .bind("")
            .bind(&ip_s)
            .bind(now)
            .bind(now)
            .bind(now)
            .execute(&pool)
            .await
            }
        }).await??;
        if inserted.rows_affected() != 1 {
            return Ok(LoginResult::denied(LoginDeniedReason::LOGIN_UNKNOWN));
        }
        tracing::debug!(
            "Created account from invalid username login with value {}",
            username
        );
        // Fast path: we just hashed and inserted this account with zero 2FA factors and
        // `banned = 0`. Returning directly avoids a second 600k-iteration PBKDF2 verify and
        // two redundant SQL round-trips on every AutoAccount creation.
        let new_id = inserted.last_insert_id();
        if new_id > 0 && new_id <= u64::from(u32::MAX) {
            self.password_limits.record_success(username, ip);
            return Ok(LoginResult::ok_with_two_factor(
                AccountId(new_id as u32),
                TwoFactorRequirements::default(),
            ));
        }
        let row = self
            .find_user(username)
            .await?
            .context("created user not found")?;
        self.login_existing(username, password, ip, row).await
    }

    /// Stores a reconnection token for `account_id` on `gs_id`, bound to the client IP of the
    /// last fully authenticated login, and acknowledges it to the game server.
    pub async fn add_reconnection_token(
        &self,
        connection: &InternalConnection,
        gs_id: GameServerId,
        account_id: AccountId,
        token: u32,
    ) -> anyhow::Result<()> {
        let Some(client_ip) = self.lookup_last_login_ip(account_id).await? else {
            tracing::warn!(
                "No completed login from account {}; not issuing a reconnect token",
                account_id
            );
            return Ok(());
        };
        let now = Instant::now();
        self.tokens.retain(|_, t| t.expires_at > now);
        let cap = self.reconnect.max_tokens_per_account as usize;
        while self
            .tokens
            .iter()
            .filter(|e| e.value().account_id == account_id)
            .count()
            >= cap
        {
            let oldest = self
                .tokens
                .iter()
                .filter(|e| e.value().account_id == account_id)
                .min_by_key(|e| e.value().created_at)
                .map(|e| *e.key());
            let Some(oldest) = oldest else { break };
            self.tokens.remove(&oldest);
        }
        self.tokens.insert(
            (gs_id, token),
            ReconnectToken {
                account_id,
                client_ip,
                expires_at: now + self.reconnect.token_ttl,
                created_at: now,
            },
        );
        connection.send_packet(&LgPlayerReconnect { token });
        Ok(())
    }

    /// The client IP of the account's last fully authenticated login. Falls back to
    /// `users.last_ip` (written by [`Self::record_login`]) after a login-server restart.
    async fn lookup_last_login_ip(&self, account_id: AccountId) -> anyhow::Result<Option<IpAddr>> {
        if let Some(ip) = self.last_login_ip.get(&account_id) {
            return Ok(Some(*ip));
        }
        let row: Option<(String,)> = sqlx::query_as("SELECT last_ip FROM users WHERE id = ?")
            .bind(account_id.0)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.and_then(|(ip,)| ip.parse().ok()))
    }

    /// Validates and consumes a reconnection token. A token is single-use: it is removed before
    /// any check, so a failed attempt (wrong account/IP, expired) cannot be retried. An `Err`
    /// mirrors a database failure; ordinary denials are `ReconnectFailure` values.
    pub fn reconnect(
        &self,
        games: &GameController,
        gs_id: GameServerId,
        account_id: AccountId,
        token: u32,
        client_ip: IpAddr,
    ) -> anyhow::Result<ReconnectResult> {
        let mut gs_id = gs_id;
        if !self.tokens.iter().any(|e| e.key().0 == gs_id) {
            match games.try_get_parent_id(gs_id) {
                Some(parent) => gs_id = parent,
                None => {
                    return Ok(ReconnectResult::failed(
                        ReconnectFailure::GameServerUnavailable,
                    ))
                }
            }
        }
        let Some((_, entry)) = self.tokens.remove(&(gs_id, token)) else {
            return Ok(ReconnectResult::failed(ReconnectFailure::InvalidToken));
        };
        if entry.expires_at <= Instant::now() {
            return Ok(ReconnectResult::failed(ReconnectFailure::ExpiredToken));
        }
        if entry.account_id != account_id {
            return Ok(ReconnectResult::failed(ReconnectFailure::AccountMismatch));
        }
        if entry.client_ip != client_ip {
            return Ok(ReconnectResult::failed(ReconnectFailure::IpMismatch));
        }
        Ok(ReconnectResult::success(account_id))
    }

    /// Test hook: pretend `account_id` completed a login from `ip`, so the reconnect binding can
    /// be exercised without a database-backed `record_login`.
    #[doc(hidden)]
    pub fn set_last_login_ip_for_test(&self, account_id: AccountId, ip: IpAddr) {
        self.last_login_ip.insert(account_id, ip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::sync::mpsc;

    use crate::network::internal::InternalConnection;
    use crate::server::LoginServer;
    use crate::test_support::{test_config, test_server, MockBackend};

    const TEST_ACCOUNT: AccountId = AccountId(42);
    const TEST_GS: GameServerId = GameServerId(1);
    const TEST_IP: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
    const OTHER_IP: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(127, 0, 0, 2));

    fn security_server(security: serde_json::Value) -> Arc<LoginServer> {
        test_server(
            test_config(serde_json::json!({ "Security": security })),
            Arc::new(MockBackend::default()),
        )
    }

    /// A blocked IP is denied before the unavailable database is consulted.
    #[tokio::test]
    async fn a_blocked_ip_is_denied_without_touching_the_database() {
        let server = security_server(serde_json::json!({ "PasswordFailureLimit": 2 }));
        let ip = IpAddr::from([192, 0, 2, 1]);
        let other = IpAddr::from([192, 0, 2, 2]);
        let pw = Password::from_plaintext("pw");
        server.logins.record_password_failure("Alice", ip);
        server.logins.record_password_failure("alice", ip);
        for username in ["ALICE", "carol"] {
            let result = server.logins.login(username, &pw, ip).await.unwrap();
            assert!(!result.success);
            assert_eq!(result.denial_reason, LoginDeniedReason::BAD_ACCOUNT);
        }
        let limits = &server.logins.password_limits;
        assert!(!limits.is_blocked(other, "alice", Instant::now()));
    }

    #[tokio::test]
    async fn account_creation_over_the_ip_limit_is_denied_like_a_wrong_password() {
        let server = security_server(serde_json::json!({ "AccountCreationsPerIpHour": 1 }));
        let ip = IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 1));
        // Another creation already used the IP's hourly share.
        assert!(server.logins.creation_limit.try_acquire(ip, Instant::now()));
        let r = server
            .logins
            .create_and_login_invalid("newbie", &Password::from_plaintext("pw"), ip)
            .await
            .unwrap();
        assert!(!r.success);
        assert_eq!(r.denial_reason, LoginDeniedReason::BAD_ACCOUNT);
    }

    fn reconnect_server(ttl: Duration, cap: i32) -> Arc<LoginServer> {
        // `parse_timespan` reads the fraction as a fraction of a second: .020 = 20 ms.
        let ttl = format!("00:00:00.{:03}", ttl.as_millis());
        let server = test_server(
            test_config(serde_json::json!({
                "Reconnect": { "TokenTtl": ttl, "MaxTokensPerAccount": cap }
            })),
            Arc::new(MockBackend::default()),
        );
        server
            .logins
            .set_last_login_ip_for_test(TEST_ACCOUNT, TEST_IP);
        server
    }

    async fn seed(server: &LoginServer, account: AccountId, token: u32) {
        let (tx, _rx) = mpsc::unbounded_channel();
        let conn = InternalConnection::new(TEST_IP, tx);
        server
            .logins
            .add_reconnection_token(&conn, TEST_GS, account, token)
            .await
            .unwrap();
    }

    fn check(
        server: &LoginServer,
        account: AccountId,
        token: u32,
        ip: IpAddr,
    ) -> Option<ReconnectFailure> {
        let r = server
            .logins
            .reconnect(&server.games, TEST_GS, account, token, ip)
            .unwrap();
        assert_eq!(r.success, r.failure.is_none());
        r.failure
    }

    #[tokio::test]
    async fn sequential_reconnect_tokens_are_refused() {
        let server = reconnect_server(Duration::from_secs(60), 5);
        seed(&server, TEST_ACCOUNT, 0xDEAD_BEEF).await;
        for token in 1..=1000 {
            assert_eq!(
                check(&server, TEST_ACCOUNT, token, TEST_IP),
                Some(ReconnectFailure::InvalidToken),
                "sequential token {token} was accepted"
            );
        }
        assert_eq!(check(&server, TEST_ACCOUNT, 0xDEAD_BEEF, TEST_IP), None);
    }

    #[tokio::test]
    async fn reconnect_token_is_single_use() {
        let server = reconnect_server(Duration::from_secs(60), 5);
        seed(&server, TEST_ACCOUNT, 777).await;
        assert_eq!(check(&server, TEST_ACCOUNT, 777, TEST_IP), None);
        // The consumed token left no table for this world, so the retry is the "unavailable"
        // denial; either way the same token is never accepted twice.
        assert_eq!(
            check(&server, TEST_ACCOUNT, 777, TEST_IP),
            Some(ReconnectFailure::GameServerUnavailable)
        );
    }

    #[tokio::test]
    async fn expired_reconnect_token_is_refused() {
        let server = reconnect_server(Duration::from_millis(20), 5);
        seed(&server, TEST_ACCOUNT, 777).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(
            check(&server, TEST_ACCOUNT, 777, TEST_IP),
            Some(ReconnectFailure::ExpiredToken)
        );
    }

    #[tokio::test]
    async fn reconnect_token_is_bound_to_the_account_and_login_ip() {
        let server = reconnect_server(Duration::from_secs(60), 5);
        seed(&server, TEST_ACCOUNT, 777).await;
        assert_eq!(
            check(&server, AccountId(43), 777, TEST_IP),
            Some(ReconnectFailure::AccountMismatch)
        );
        seed(&server, TEST_ACCOUNT, 778).await;
        assert_eq!(
            check(&server, TEST_ACCOUNT, 778, OTHER_IP),
            Some(ReconnectFailure::IpMismatch)
        );
    }

    #[tokio::test]
    async fn reconnect_tokens_are_capped_per_account() {
        let server = reconnect_server(Duration::from_secs(60), 2);
        for token in [11, 12, 13] {
            seed(&server, TEST_ACCOUNT, token).await;
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        // The oldest token was evicted; the two newest still work.
        assert_eq!(
            check(&server, TEST_ACCOUNT, 11, TEST_IP),
            Some(ReconnectFailure::InvalidToken)
        );
        assert_eq!(check(&server, TEST_ACCOUNT, 12, TEST_IP), None);
        assert_eq!(check(&server, TEST_ACCOUNT, 13, TEST_IP), None);
    }

    #[test]
    fn new_usernames_are_ascii() {
        assert!(is_valid_username("Test99"));
        assert!(is_valid_username("old_name.x-y@z"));
        assert!(is_valid_username(&"a".repeat(32)));
        assert!(!is_valid_username(&"a".repeat(33)));
        for invalid in [
            "",
            "bad name",
            "name\n",
            "semi;colon",
            "a\u{00e9}",
            "a\u{10400}",
        ] {
            assert!(!is_valid_username(invalid), "{invalid:?}");
        }
    }

    #[tokio::test]
    async fn hash_workers_limit_waiters() {
        let hashes = HashWork::new(1, 1, true);
        let running = hashes.acquire_worker(true).await.unwrap();
        let pending = hashes.acquire_worker(true);
        tokio::pin!(pending);
        assert!(futures::poll!(&mut pending).is_pending());
        assert!(hashes.acquire_worker(true).await.is_none());
        drop(running);
        let permit = pending.await.expect("waiting request gets the worker");
        drop(permit);
        assert!(hashes.acquire_worker(true).await.is_some());
    }

    #[tokio::test]
    async fn hash_work_serializes_nonlocal_ips_and_exempts_loopback() {
        let hashes = HashWork::new(2, 0, true);
        let remote_ip = IpAddr::from([192, 0, 2, 1]);
        assert!(hashes.active_ips.insert(remote_ip));
        assert_eq!(hashes.run(remote_ip, || 1).await.unwrap(), None);
        let local_ip = IpAddr::from([127, 0, 0, 1]);
        assert!(hashes.active_ips.insert(local_ip));
        assert_eq!(hashes.run(local_ip, || 1).await.unwrap(), Some(1));
        hashes.active_ips.remove(&remote_ip);
        assert_eq!(hashes.run(remote_ip, || 2).await.unwrap(), Some(2));
        assert_eq!(hashes.run(remote_ip, || 3).await.unwrap(), Some(3));
    }
}
