//! Port of `AAEmu.Login.IntegrationTests/LoginControllerIntegrationTests.cs` (and its
//! `Fixtures/MySqlFixture.cs`): `LoginController` against a real MySQL database.
//!
//! The C# fixture starts a `mysql:8.0` Testcontainer. Here the database is supplied by the
//! environment instead, so these tests are `#[ignore]`d by default. To run them:
//!
//! ```text
//! AAEMU_TEST_MYSQL=mysql://user:pass@127.0.0.1:3306/aaemu_login_test \
//!     cargo test -p aaemu-login --test login_controller_mysql -- --ignored
//! ```
//!
//! The database must exist and be disposable: `SQL/aaemu_login.sql` is applied to it (without
//! its `CREATE DATABASE` / `USE` lines) and `users` / `user_2fa` are truncated before each test.
//! Without `AAEMU_TEST_MYSQL` the tests return immediately.
//!
//! The C# tests mock `IPasswordService` with an identity "hash"; these use a real
//! `PasswordService` (with few PBKDF2 iterations) and store real hashes, which keeps the same
//! inputs and assertions.

use std::net::IpAddr;
use std::str::FromStr;
use std::sync::LazyLock;

use aaemu_login::auth::{AuthFlow, AuthFlowResult, KoreaStep, PasswordAuthFlow};
use aaemu_login::config::{
    lowercase_keys, AppConfig, KoreaAuthOptions, ReconnectOptions, SecurityOptions,
    TwoFactorOptions,
};
use aaemu_login::controllers::login::LoginController;
use aaemu_login::models::{AccountId, LoginDeniedReason};
use aaemu_login::network::login::LoginConnection;
use aaemu_login::server::LoginServer;
use aaemu_login::services::password::{Password, PasswordService};
use aaemu_login::services::two_factor::{
    self, FactorPolicy, FactorValidation, OtpService, TwoFactorRepository, TwoFactorService,
};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use sha2::{Digest, Sha256};
use sqlx::mysql::{MySqlConnectOptions, MySqlPoolOptions};
use sqlx::MySqlPool;

const ENV_VAR: &str = "AAEMU_TEST_MYSQL";

/// The tests share one database, so they run one at a time (xUnit `[Collection("MySql")]`).
static DB_LOCK: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(|| tokio::sync::Mutex::new(()));

fn ip_address() -> IpAddr {
    "127.0.0.1".parse().unwrap()
}

fn passwords() -> PasswordService {
    PasswordService { iterations: 1000 }
}

/// `MySqlFixture.InitializeAsync` + `LoginControllerIntegrationTests.InitializeAsync`: applies
/// the schema and empties the tables. `None` if `AAEMU_TEST_MYSQL` is not set.
async fn setup() -> Option<MySqlPool> {
    let Ok(url) = std::env::var(ENV_VAR) else {
        eprintln!("{ENV_VAR} not set; skipping MySQL integration test");
        return None;
    };
    let options = MySqlConnectOptions::from_str(&url).expect("valid AAEMU_TEST_MYSQL url");
    let pool = MySqlPoolOptions::new()
        .max_connections(2)
        .connect_with(options)
        .await
        .expect("connect to AAEMU_TEST_MYSQL");

    // Strip CREATE DATABASE / USE lines — the target database already exists.
    let schema_path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../SQL/aaemu_login.sql");
    let schema = std::fs::read_to_string(schema_path).expect("SQL/aaemu_login.sql");
    let cleaned: Vec<&str> = schema
        .split('\n')
        .filter(|line| {
            let t = line.trim_start().to_uppercase();
            !t.starts_with("CREATE DATABASE") && !t.starts_with("USE ")
        })
        .collect();
    sqlx::raw_sql(&cleaned.join("\n"))
        .execute(&pool)
        .await
        .expect("apply schema");

    sqlx::raw_sql(
        "SET FOREIGN_KEY_CHECKS = 0; TRUNCATE TABLE user_2fa; TRUNCATE TABLE users; SET FOREIGN_KEY_CHECKS = 1;",
    )
    .execute(&pool)
    .await
    .expect("truncate tables");
    Some(pool)
}

fn create_controller(pool: &MySqlPool, auto_account: bool) -> LoginController {
    controller_with_security(pool, auto_account, &SecurityOptions::default())
}

fn controller_with_security(
    pool: &MySqlPool,
    auto_account: bool,
    security: &SecurityOptions,
) -> LoginController {
    let two_factor = TwoFactorService::new(TwoFactorRepository::new(pool.clone()));
    LoginController::new(
        pool.clone(),
        passwords(),
        auto_account,
        KoreaAuthOptions::default(),
        two_factor,
        ReconnectOptions::default(),
        security,
    )
}

async fn insert_user(
    pool: &MySqlPool,
    username: &str,
    password: &str,
    banned: bool,
    ban_reason: i32,
) -> u64 {
    let hash = passwords()
        .hash_for_storage(&Password::from_plaintext(password))
        .unwrap();
    insert_user_with_hash(pool, username, &hash, banned, ban_reason).await
}

async fn insert_user_with_hash(
    pool: &MySqlPool,
    username: &str,
    hash: &str,
    banned: bool,
    ban_reason: i32,
) -> u64 {
    sqlx::query(
        "INSERT INTO users (username, password, email, last_ip, last_login, created_at, updated_at, banned, ban_reason) \
         VALUES (?, ?, '', '', 0, 0, 0, ?, ?)",
    )
    .bind(username)
    .bind(hash)
    .bind(i32::from(banned))
    .bind(ban_reason)
    .execute(pool)
    .await
    .expect("insert user");
    sqlx::query_scalar("SELECT CAST(id AS UNSIGNED) FROM users WHERE username = ?")
        .bind(username)
        .fetch_one(pool)
        .await
        .expect("user id")
}

fn launcher_password(plaintext: &str) -> Password {
    Password::from_sha256_hex(hex::encode(Sha256::digest(plaintext)))
}

async fn stored_hash(pool: &MySqlPool, username: &str) -> String {
    sqlx::query_scalar("SELECT password FROM users WHERE username = ?")
        .bind(username)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requires a disposable MySQL database (AAEMU_TEST_MYSQL)"]
async fn launcher_login_upgrades_legacy_hash_and_rejects_wrong_password_in_both_formats() {
    let _guard = DB_LOCK.lock().await;
    let Some(pool) = setup().await else { return };
    let controller = create_controller(&pool, false);
    let good = launcher_password("test-password");
    let wrong = launcher_password("incorrect");
    let legacy = B64.encode(Sha256::digest("test-password"));
    let user = "launcher";
    insert_user_with_hash(&pool, user, &legacy, false, 0).await;

    let denied = controller.login(user, &wrong, ip_address()).await.unwrap();
    assert_eq!(denied.denial_reason, LoginDeniedReason::BAD_ACCOUNT);
    assert!(stored_hash(&pool, user).await == legacy);

    assert!(
        controller
            .login(user, &good, ip_address())
            .await
            .unwrap()
            .success
    );
    let upgraded = stored_hash(&pool, user).await;
    assert!(upgraded.starts_with("sha256:"));
    assert!(
        controller
            .login(user, &good, ip_address())
            .await
            .unwrap()
            .success
    );
    assert!(stored_hash(&pool, user).await == upgraded);
    let denied = controller.login(user, &wrong, ip_address()).await.unwrap();
    assert_eq!(denied.denial_reason, LoginDeniedReason::BAD_ACCOUNT);
}

#[tokio::test]
#[ignore = "requires a disposable MySQL database (AAEMU_TEST_MYSQL)"]
async fn upgrade_disabled_verifies_both_launcher_formats_without_rewriting_rows() {
    let _guard = DB_LOCK.lock().await;
    let Some(pool) = setup().await else { return };
    let controller = controller_with_security(
        &pool,
        false,
        &SecurityOptions {
            upgrade_password_hashes: false,
            ..SecurityOptions::default()
        },
    );
    let good = launcher_password("test-password");
    let legacy = B64.encode(Sha256::digest("test-password"));
    let upgraded = passwords().hash_for_storage(&good).unwrap();
    for (user, hash) in [("legacy", legacy), ("upgraded", upgraded)] {
        insert_user_with_hash(&pool, user, &hash, false, 0).await;
        assert!(
            controller
                .login(user, &good, ip_address())
                .await
                .unwrap()
                .success
        );
        assert!(stored_hash(&pool, user).await == hash);
    }
}

#[tokio::test]
#[ignore = "requires a disposable MySQL database (AAEMU_TEST_MYSQL)"]
async fn automatic_launcher_account_uses_upgraded_hash_from_creation() {
    let _guard = DB_LOCK.lock().await;
    let Some(pool) = setup().await else { return };
    let controller = create_controller(&pool, true);
    let good = launcher_password("test-password");
    assert!(
        controller
            .login("newuser", &good, ip_address())
            .await
            .unwrap()
            .success
    );
    assert!(stored_hash(&pool, "newuser").await.starts_with("sha256:"));
    let controller = create_controller(&pool, false);
    assert!(
        controller
            .login("newuser", &good, ip_address())
            .await
            .unwrap()
            .success
    );
}

#[tokio::test]
#[ignore = "requires a disposable MySQL database (AAEMU_TEST_MYSQL)"]
async fn second_factor_must_pass_before_the_legacy_hash_is_upgraded() {
    let _guard = DB_LOCK.lock().await;
    let Some(pool) = setup().await else { return };
    let legacy = B64.encode(Sha256::digest("test-password"));
    let id = insert_user_with_hash(&pool, "pending", &legacy, false, 0).await;
    insert_two_factor(&pool, id, OTP_SECRET).await;
    let config = AppConfig::from_value(lowercase_keys(
        serde_json::from_str(&include_str!("../app/Config.json").replace("%db_port%", "3306"))
            .unwrap(),
    ))
    .unwrap();
    let server = LoginServer::new(config, pool.clone());
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let ip = ip_address();
    let client = LoginConnection::create(
        &server.connection_ids,
        Some(ip),
        ip,
        tx,
        server.config.login,
    )
    .unwrap();
    let mut auth = AuthFlow::Password(PasswordAuthFlow {
        username: Some("pending".into()),
        password: Some(launcher_password("test-password")),
        client_ip: ip,
    });

    assert_eq!(
        auth.start(&server, &client).await.unwrap(),
        AuthFlowResult::Pending
    );
    assert!(stored_hash(&pool, "pending").await == legacy);

    let code = current_code();
    assert_eq!(
        auth.step(&server, &client, KoreaStep::Otp(wrong_code(&code, 0)))
            .await
            .unwrap(),
        AuthFlowResult::Pending
    );
    assert!(stored_hash(&pool, "pending").await == legacy);
    assert!(matches!(
        auth.step(&server, &client, KoreaStep::Otp(current_code()))
            .await
            .unwrap(),
        AuthFlowResult::Success { .. }
    ));
    assert!(stored_hash(&pool, "pending").await.starts_with("sha256:"));
}

#[tokio::test]
#[ignore = "requires MySQL: set AAEMU_TEST_MYSQL=mysql://user:pass@host:port/db"]
async fn login_non_existent_user_auto_account_off_returns_failed() {
    let _guard = DB_LOCK.lock().await;
    let Some(pool) = setup().await else { return };
    let controller = create_controller(&pool, false);

    let result = controller
        .login(
            "no_such_user",
            &Password::from_plaintext("pass"),
            ip_address(),
        )
        .await
        .unwrap();

    assert!(!result.success);
    assert_eq!(result.denial_reason, LoginDeniedReason::BAD_ACCOUNT);
}

#[tokio::test]
#[ignore = "requires MySQL: set AAEMU_TEST_MYSQL=mysql://user:pass@host:port/db"]
async fn login_non_existent_user_auto_account_on_creates_and_succeeds() {
    let _guard = DB_LOCK.lock().await;
    let Some(pool) = setup().await else { return };
    let controller = create_controller(&pool, true);

    let result = controller
        .login(
            "autouser",
            &Password::from_plaintext("newpass"),
            ip_address(),
        )
        .await
        .unwrap();

    assert!(result.success);
    assert_ne!(result.account_id, AccountId::default());
}

#[tokio::test]
#[ignore = "requires MySQL: set AAEMU_TEST_MYSQL=mysql://user:pass@host:port/db"]
async fn login_correct_password_returns_success() {
    let _guard = DB_LOCK.lock().await;
    let Some(pool) = setup().await else { return };
    insert_user(&pool, "alice", "mypassword", false, 0).await;
    let controller = create_controller(&pool, false);

    let result = controller
        .login(
            "alice",
            &Password::from_plaintext("mypassword"),
            ip_address(),
        )
        .await
        .unwrap();

    assert!(result.success);
}

#[tokio::test]
#[ignore = "requires MySQL: set AAEMU_TEST_MYSQL=mysql://user:pass@host:port/db"]
async fn login_wrong_password_returns_failed() {
    let _guard = DB_LOCK.lock().await;
    let Some(pool) = setup().await else { return };
    insert_user(&pool, "bob", "correctpass", false, 0).await;
    let controller = create_controller(&pool, false);

    let result = controller
        .login("bob", &Password::from_plaintext("wrongpass"), ip_address())
        .await
        .unwrap();

    assert!(!result.success);
    assert_eq!(result.denial_reason, LoginDeniedReason::BAD_ACCOUNT);
}

#[tokio::test]
#[ignore = "requires MySQL: set AAEMU_TEST_MYSQL=mysql://user:pass@host:port/db"]
async fn login_banned_user_returns_ban_reason() {
    let _guard = DB_LOCK.lock().await;
    let Some(pool) = setup().await else { return };
    insert_user(&pool, "banned_user", "pass", true, 5).await;
    let controller = create_controller(&pool, false);

    let result = controller
        .login(
            "banned_user",
            &Password::from_plaintext("pass"),
            ip_address(),
        )
        .await
        .unwrap();

    assert!(!result.success);
    assert_eq!(
        result.denial_reason,
        LoginDeniedReason::TRY_TRADE_CASH_TEMPORAL
    );
}

#[tokio::test]
#[ignore = "requires MySQL: set AAEMU_TEST_MYSQL=mysql://user:pass@host:port/db"]
async fn login_updates_last_login_and_ip() {
    let _guard = DB_LOCK.lock().await;
    let Some(pool) = setup().await else { return };
    insert_user(&pool, "tracker", "pass", false, 0).await;
    let controller = create_controller(&pool, false);

    let result = controller
        .login("tracker", &Password::from_plaintext("pass"), ip_address())
        .await
        .unwrap();
    assert!(result.success);
    controller
        .record_login(result.account_id, "tracker", ip_address())
        .await
        .unwrap();

    // Verify the DB was updated
    let (last_ip, last_login, updated_at): (String, i64, i64) = sqlx::query_as(
        "SELECT last_ip, CAST(last_login AS SIGNED), CAST(updated_at AS SIGNED) FROM users WHERE username = ?",
    )
    .bind("tracker")
    .fetch_one(&pool)
    .await
    .unwrap();

    assert_eq!(last_ip.parse::<IpAddr>().unwrap(), ip_address());
    assert!(
        last_login > 0,
        "last_login should be updated to a non-zero timestamp"
    );
    assert!(
        updated_at > 0,
        "updated_at should be updated to a non-zero timestamp"
    );
}

async fn insert_two_factor(pool: &MySqlPool, account_id: u64, otp_secret: &str) {
    sqlx::query(
        "INSERT INTO user_2fa (user_id, enabled_methods, otp_secret, otp_verified, created_at, updated_at) \
         VALUES (?, 1, ?, 1, 0, 0)",
    )
    .bind(account_id)
    .bind(otp_secret)
    .execute(pool)
    .await
    .expect("insert user_2fa");
}

const OTP_SECRET: &str = "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP";

fn now_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn current_code() -> String {
    let secret = two_factor::base32::decode(OTP_SECRET).unwrap();
    two_factor::totp::code_at(&secret, now_seconds())
}

/// A code guaranteed to differ from `valid` (same length, one digit changed).
fn wrong_code(valid: &str, digit: usize) -> String {
    let mut bytes = valid.as_bytes().to_vec();
    let i = digit.min(bytes.len() - 1);
    bytes[i] = if bytes[i] == b'0' { b'1' } else { b'0' };
    String::from_utf8(bytes).unwrap()
}

#[tokio::test]
#[ignore = "requires MySQL: set AAEMU_TEST_MYSQL=mysql://user:pass@host:port/db"]
async fn login_two_factor_account_reports_the_requirements_and_defers_the_ban() {
    let _guard = DB_LOCK.lock().await;
    let Some(pool) = setup().await else { return };
    let id = insert_user(&pool, "otp_banned", "pass", true, 5).await;
    insert_two_factor(&pool, id, OTP_SECRET).await;
    let controller = create_controller(&pool, false);

    let result = controller
        .login(
            "otp_banned",
            &Password::from_plaintext("pass"),
            ip_address(),
        )
        .await
        .unwrap();

    assert!(
        result.success,
        "the ban must not be reported before the 2FA"
    );
    assert!(result.two_factor.requires_otp);
    assert_eq!(result.account_id, AccountId(id as u32));
}

#[tokio::test]
#[ignore = "requires MySQL: set AAEMU_TEST_MYSQL=mysql://user:pass@host:port/db"]
async fn login_without_two_factor_has_no_requirements() {
    let _guard = DB_LOCK.lock().await;
    let Some(pool) = setup().await else { return };
    insert_user(&pool, "no_otp", "pass", false, 0).await;
    let controller = create_controller(&pool, false);

    let result = controller
        .login("no_otp", &Password::from_plaintext("pass"), ip_address())
        .await
        .unwrap();

    assert!(result.success);
    assert!(!result.two_factor.any_required());
}

#[tokio::test]
#[ignore = "requires MySQL: set AAEMU_TEST_MYSQL=mysql://user:pass@host:port/db"]
async fn otp_failures_lock_the_account_and_ignore_a_later_valid_code() {
    let _guard = DB_LOCK.lock().await;
    let Some(pool) = setup().await else { return };
    let id = insert_user(&pool, "otp_limited", "pass", false, 0).await;
    insert_two_factor(&pool, id, OTP_SECRET).await;
    let policy = FactorPolicy::from_options(&TwoFactorOptions {
        max_otp_failures: 3,
        ..TwoFactorOptions::default()
    });
    let sut = OtpService::new(TwoFactorRepository::new(pool.clone()), policy);
    let account = AccountId(id as u32);
    let valid = current_code();

    let first = sut.validate(account, &wrong_code(&valid, 0)).await.unwrap();
    let second = sut.validate(account, &wrong_code(&valid, 1)).await.unwrap();
    let third = sut.validate(account, &wrong_code(&valid, 2)).await.unwrap();
    assert_eq!(first, FactorValidation::Invalid);
    assert_eq!(second, FactorValidation::Invalid);
    assert_eq!(third, FactorValidation::Locked);
    // The valid code is not even checked while the account is locked.
    assert_eq!(
        sut.validate(account, &valid).await.unwrap(),
        FactorValidation::Locked
    );
}

#[tokio::test]
#[ignore = "requires MySQL: set AAEMU_TEST_MYSQL=mysql://user:pass@host:port/db"]
async fn otp_time_step_cannot_be_replayed_against_the_database() {
    let _guard = DB_LOCK.lock().await;
    let Some(pool) = setup().await else { return };
    let id = insert_user(&pool, "otp_replay", "pass", false, 0).await;
    insert_two_factor(&pool, id, OTP_SECRET).await;
    let sut = OtpService::new(
        TwoFactorRepository::new(pool.clone()),
        FactorPolicy::from_options(&TwoFactorOptions::default()),
    );
    let account = AccountId(id as u32);
    let valid = current_code();

    assert_eq!(
        sut.validate(account, &valid).await.unwrap(),
        FactorValidation::Valid
    );
    assert_eq!(
        sut.validate(account, &valid).await.unwrap(),
        FactorValidation::Invalid,
        "a used TOTP time step must not be accepted twice"
    );
}

#[tokio::test]
#[ignore = "requires MySQL: set AAEMU_TEST_MYSQL=mysql://user:pass@host:port/db"]
async fn login_records_last_ip_and_time_only_after_the_factors() {
    let _guard = DB_LOCK.lock().await;
    let Some(pool) = setup().await else { return };
    let id = insert_user(&pool, "otp_record", "pass", false, 0).await;
    insert_two_factor(&pool, id, OTP_SECRET).await;
    let controller = create_controller(&pool, false);

    let result = controller
        .login(
            "otp_record",
            &Password::from_plaintext("pass"),
            ip_address(),
        )
        .await
        .unwrap();
    assert!(result.success && result.two_factor.requires_otp);

    let (last_ip, last_login): (String, i64) =
        sqlx::query_as("SELECT last_ip, CAST(last_login AS SIGNED) FROM users WHERE id = ?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(last_ip, "", "a pending 2FA login updated last_ip");
    assert_eq!(last_login, 0, "a pending 2FA login updated last_login");

    // The flow calls this only after every factor passed.
    controller
        .record_login(result.account_id, "otp_record", ip_address())
        .await
        .unwrap();
    let (last_ip, last_login): (String, i64) =
        sqlx::query_as("SELECT last_ip, CAST(last_login AS SIGNED) FROM users WHERE id = ?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(last_ip.parse::<IpAddr>().unwrap(), ip_address());
    assert!(last_login > 0);
}

#[tokio::test]
#[ignore = "requires a disposable MySQL database (AAEMU_TEST_MYSQL)"]
async fn simultaneous_automatic_logins_create_only_one_account() {
    let _guard = DB_LOCK.lock().await;
    let Some(pool) = setup().await else { return };
    let login = create_controller(&pool, true);
    let password = Password::from_plaintext("test-password");
    let (first, second) = tokio::join!(
        login.login("Concurrent", &password, ip_address()),
        login.login("concurrent", &password, ip_address()),
    );
    let first = first.unwrap();
    let second = second.unwrap();
    assert!(first.success && second.success);
    assert_eq!(first.account_id, second.account_id);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE username = ?")
        .bind("Concurrent")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
#[ignore = "requires a disposable MySQL database (AAEMU_TEST_MYSQL)"]
async fn auto_account_validation_counts_failures_and_allows_existing_names() {
    let _guard = DB_LOCK.lock().await;
    let Some(pool) = setup().await else { return };
    let security = SecurityOptions {
        password_failure_limit: 1,
        account_creations_per_ip_hour: 1,
        ..SecurityOptions::default()
    };
    let login = LoginController::new(
        pool.clone(),
        passwords(),
        true,
        KoreaAuthOptions::default(),
        TwoFactorService::new(TwoFactorRepository::new(pool.clone())),
        ReconnectOptions::default(),
        &security,
    );
    let ip = "10.0.0.1".parse().unwrap();
    let password = Password::from_plaintext("test-password");
    insert_user(&pool, "legacy_name", "test-password", false, 0).await;
    assert!(
        login
            .login("legacy_name", &password, ip)
            .await
            .unwrap()
            .success
    );
    assert!(
        !login
            .login("invalid\n", &password, ip)
            .await
            .unwrap()
            .success
    );
    assert!(
        !login
            .login("legacy_name", &password, ip)
            .await
            .unwrap()
            .success
    );

    let second_ip = "10.0.0.2".parse().unwrap();
    assert!(
        login
            .login("NewUser", &password, second_ip)
            .await
            .unwrap()
            .success
    );
    assert!(
        !login
            .login("SecondUser", &password, second_ip)
            .await
            .unwrap()
            .success
    );
    assert!(
        !login
            .login("NewUser", &password, second_ip)
            .await
            .unwrap()
            .success
    );
}

#[tokio::test]
#[ignore = "requires a disposable MySQL database (AAEMU_TEST_MYSQL)"]
async fn account_name_limit_allows_the_last_completed_login_ip() {
    let _guard = DB_LOCK.lock().await;
    let Some(pool) = setup().await else { return };
    let security = SecurityOptions {
        password_failure_limit: 1,
        ..SecurityOptions::default()
    };
    let make_login = || {
        LoginController::new(
            pool.clone(),
            passwords(),
            false,
            KoreaAuthOptions::default(),
            TwoFactorService::new(TwoFactorRepository::new(pool.clone())),
            ReconnectOptions::default(),
            &security,
        )
    };
    let user_id = insert_user(&pool, "knownuser", "correct-password", false, 0).await;
    let last_ip = IpAddr::from([10, 2, 0, 1]);
    make_login()
        .record_login(AccountId(user_id as u32), "knownuser", last_ip)
        .await
        .unwrap();
    let login = make_login(); // the in-memory last-IP map starts empty
    let wrong = Password::from_plaintext("wrong-password");
    for host in 2..12 {
        let ip = IpAddr::from([10, 2, 0, host]);
        assert!(!login.login("knownuser", &wrong, ip).await.unwrap().success);
    }
    let password = Password::from_plaintext("correct-password");
    assert!(
        !login
            .login("knownuser", &password, IpAddr::from([10, 2, 0, 12]))
            .await
            .unwrap()
            .success
    );
    assert!(
        login
            .login("knownuser", &password, last_ip)
            .await
            .unwrap()
            .success
    );
}
