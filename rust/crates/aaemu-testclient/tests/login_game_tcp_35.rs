//! End-to-end headless 3.5 client over real TCP sockets and a real `aaemu-login` server:
//! login (Trion ticket) → world list → world cookie → game TCP `X2EnterWorld` →
//! `X2EnterWorldResponse` (StoC-decoded RSA key) → `CSAesXorKey_05` key exchange.
//!
//! No MySQL is used: login auth uses an in-memory `AuthBackend`; the real game server's login
//! link registers with the login server and hands out the world cookie. After key exchange the
//! game server's MySQL-backed lobby burst is not reachable in this fixture.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use aaemu_login::backend::AuthBackend;
use aaemu_login::config::{lowercase_keys, AppConfig};
use aaemu_login::models::{
    AccountId, GameServerId, KoreaAuthInfo, LoginDeniedReason, LoginResult, TwoFactorRequirements,
};
use aaemu_login::network;
use aaemu_login::server::LoginServer;
use aaemu_login::services::password::Password;
use aaemu_login::services::two_factor::{ArsSession, FactorValidation};
use aaemu_testclient::game35::{parse_enter_world_response, GameClient35};
use aaemu_testclient::login::LoginClient;
use aaemu_testclient::record::Recorder;
use futures::future::BoxFuture;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

struct MockAuth;

impl AuthBackend for MockAuth {
    fn login<'a>(
        &'a self,
        _username: &'a str,
        _password: &'a Password,
        _ip: IpAddr,
    ) -> BoxFuture<'a, anyhow::Result<LoginResult>> {
        Box::pin(async { Ok(LoginResult::ok(AccountId(42))) })
    }

    fn get_korea_auth_info<'a>(
        &'a self,
        _username: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<Option<KoreaAuthInfo>>> {
        Box::pin(async { Ok(None) })
    }

    fn check_ban_status(
        &self,
        _account_id: AccountId,
    ) -> BoxFuture<'_, anyhow::Result<(bool, LoginDeniedReason)>> {
        Box::pin(async { Ok((false, LoginDeniedReason::default())) })
    }

    fn get_two_factor_requirements(
        &self,
        _account_id: AccountId,
    ) -> BoxFuture<'_, anyhow::Result<TwoFactorRequirements>> {
        Box::pin(async { Ok(TwoFactorRequirements::NONE) })
    }

    fn validate_otp<'a>(
        &'a self,
        _account_id: AccountId,
        _code: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<FactorValidation>> {
        Box::pin(async { Ok(FactorValidation::Invalid) })
    }

    fn validate_pc_cert<'a>(
        &'a self,
        _account_id: AccountId,
        _pin: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<FactorValidation>> {
        Box::pin(async { Ok(FactorValidation::Invalid) })
    }

    fn record_login<'a>(
        &'a self,
        _account_id: AccountId,
        _username: &'a str,
        _ip: IpAddr,
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn create_ars_session(
        &self,
        _account_id: AccountId,
        _timeout_seconds: i32,
    ) -> BoxFuture<'_, anyhow::Result<ArsSession>> {
        Box::pin(async { anyhow::bail!("no ARS in this test") })
    }
}

async fn start_login_server(
    game_port: u16,
) -> (Arc<LoginServer>, SocketAddr, SocketAddr, CancellationToken) {
    let config = AppConfig::from_value(lowercase_keys(serde_json::json!({
        "Security": { "EnterWorldCooldownSeconds": 0 },
        "SecretKey": "test",
        "SkipHostResolve": true,
        "InternalNetwork": { "Host": "127.0.0.1", "Port": 0 },
        "Network": { "Host": "127.0.0.1", "Port": 0 },
        "Connections": { "MySQLProvider": { "Host": "127.0.0.1", "Port": 1, "User": "x", "Password": "x", "Database": "x" } },
        "GameServers": [ { "Id": 1, "Name": "AAEmu", "Host": "127.0.0.1", "Port": game_port, "MaxConcurrent": 0 } ]
    })))
    .unwrap();
    let pool = aaemu_login::db::create_pool(aaemu_login::db::connect_options(&config).unwrap());
    let server = LoginServer::with_auth_backend(config, pool, Arc::new(MockAuth));
    server.requests.initialize();
    server.games.load(&server.config).await;

    let shutdown = CancellationToken::new();
    let internal = network::internal::bind("127.0.0.1", 0).await.unwrap();
    let internal_addr = internal.local_addr().unwrap();
    tokio::spawn(network::internal::run(
        server.clone(),
        internal,
        shutdown.clone(),
    ));
    let login = network::login::bind("127.0.0.1", 0).await.unwrap();
    let login_addr = login.local_addr().unwrap();
    tokio::spawn(network::login::run(server.clone(), login, shutdown.clone()));
    (server, internal_addr, login_addr, shutdown)
}

#[tokio::test]
async fn headless_35_client_logs_in_lists_worlds_and_enters_game_tcp() {
    // A real game TCP listener on an ephemeral port (the login server points its world cookie here).
    let game_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let game_port = game_listener.local_addr().unwrap().port();

    let (login_server, internal_addr, login_addr, shutdown) = start_login_server(game_port).await;

    // A real game server (login link + game listener), using an unreachable MySQL port.
    let mut game_config = aaemu_game::config::AppConfig::default();
    game_config.id = 1;
    game_config.secret_key = "test".into();
    game_config.stream_network.port = 1250;
    game_config.login_network.host = "127.0.0.1".into();
    game_config.login_network.port = internal_addr.port();
    game_config.connections.mysql_provider.host = "127.0.0.1".into();
    game_config.connections.mysql_provider.port = 1;
    let db = sqlx::mysql::MySqlPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy_with(game_config.connections.mysql_provider.connect_options());
    let game_server = Arc::new(aaemu_game::GameServer::new(
        game_config,
        db,
        aaemu_game::data::GameData::empty(),
    ));
    tokio::spawn(aaemu_game::login::run(game_server.clone()));
    let accept_server = game_server.clone();
    tokio::spawn(async move {
        loop {
            let Ok((socket, peer)) = game_listener.accept().await else {
                break;
            };
            let server = accept_server.clone();
            tokio::spawn(async move {
                aaemu_game::net::listener::serve(server, socket, peer).await;
            });
        }
    });

    // Wait until the real game server's login link is registered on the login server.
    let mut registered = false;
    for _ in 0..100 {
        if login_server
            .games
            .get_game_server(GameServerId(1))
            .is_some()
        {
            registered = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        registered,
        "game server did not register on the login server"
    );

    // 1. Login, world list and world cookie through the real login TCP server.
    let mut login = LoginClient::connect(&login_addr.to_string(), Recorder::new(true))
        .await
        .unwrap();
    let account_id = login.auth_trion("bob", "secret").await.unwrap();
    assert_eq!(account_id, 42);
    let worlds = login.list_worlds().await.unwrap();
    assert_eq!(worlds.worlds.len(), 1);
    assert_eq!(worlds.worlds[0].id, 1);
    assert_eq!(worlds.worlds[0].name, "AAEmu");
    assert!(worlds.worlds[0].active);
    let cookie = login.enter_world(1).await.unwrap();
    assert_eq!(cookie.port, game_port);
    assert_eq!(cookie.ip, IpAddr::V4(std::net::Ipv4Addr::LOCALHOST));

    // 2. Game TCP handshake: X2EnterWorld -> X2EnterWorldResponse + ChangeState.
    let mut game = GameClient35::connect(
        &format!("{}:{}", cookie.ip, cookie.port),
        Recorder::new(true),
    )
    .await
    .unwrap();
    game.enter_world(account_id, cookie.cookie).await.unwrap();
    let mut response = None;
    for _ in 0..8 {
        let packet = game.recv().await.unwrap();
        if packet.level == 5 && packet.opcode == 0 {
            let parsed = parse_enter_world_response(&packet).unwrap();
            assert_ne!(parsed.token, 0);
            assert_eq!(parsed.port, 1250);
            response = Some(parsed);
        } else if packet.level == 2 && packet.opcode == 0 {
            // ChangeState(0)
            assert_eq!(packet.body, 0i32.to_le_bytes());
            if response.is_some() {
                break;
            }
        }
    }
    let response = response.expect("X2EnterWorldResponse over TCP");
    assert_eq!(response.reason, 0);

    // 3. RSA key exchange (CSAesXorKey_05) using the key delivered in the response.
    let (aes, xor_key) = game.exchange_keys(&response.public_key).await.unwrap();
    assert_ne!(aes, [0u8; 16]);
    assert_ne!(xor_key, 0);

    shutdown.cancel();
}
