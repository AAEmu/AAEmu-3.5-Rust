use super::lenient;
use aaemu_commons::proxy_protocol::ProxyProtocol;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct NetworkConfig {
    #[serde(rename = "host")]
    pub host: String,
    #[serde(rename = "port", deserialize_with = "lenient")]
    pub port: u16,
    #[serde(rename = "numconnections", deserialize_with = "lenient")]
    pub num_connections: i32,
    /// Public Network and StreamNetwork only. Omit to accept ordinary TCP connections.
    #[serde(rename = "proxyprotocol")]
    pub proxy_protocol: Option<ProxyProtocol>,
    /// Failed game authentication or stream joins from one IP within the failure window
    /// before blocking it (0 = throttle off).
    #[serde(rename = "enterworldfailurelimit", deserialize_with = "lenient")]
    pub enter_world_failure_limit: u32,
    /// Rust addition: the window the failures are counted in.
    #[serde(
        rename = "enterworldfailurewindowseconds",
        deserialize_with = "lenient"
    )]
    pub enter_world_failure_window_seconds: u32,
    /// Rust addition: how long an IP stays blocked once it reached the failure limit.
    #[serde(rename = "enterworldblockseconds", deserialize_with = "lenient")]
    pub enter_world_block_seconds: u32,
    /// Rust addition: a connection that has not completed `X2EnterWorld` within this many seconds
    /// is closed (`0` = never).
    #[serde(rename = "preauthtimeoutseconds", deserialize_with = "lenient")]
    pub pre_auth_timeout_seconds: u32,
    /// Rust addition: most simultaneous connections per IP that have not completed
    /// `X2EnterWorld`; further sockets are dropped at accept (`0` = unlimited).
    #[serde(rename = "maxunauthenticatedperip", deserialize_with = "lenient")]
    pub max_unauthenticated_per_ip: u32,
    /// Global pre-authentication slots for this listener (0 = unlimited).
    #[serde(rename = "maxunauthenticatedtotal", deserialize_with = "lenient")]
    pub max_unauthenticated_total: u32,
    /// Accepts per IP per ten seconds, also the burst size (0 = unlimited).
    #[serde(rename = "maxconnectionsperipper10s", deserialize_with = "lenient")]
    pub max_connections_per_ip_per_10s: u32,
    /// Maximum inbound payload before authentication (0 = protocol maximum).
    #[serde(rename = "maxunauthenticatedframelength", deserialize_with = "lenient")]
    pub max_unauthenticated_frame_length: u16,
    /// StreamNetwork only: joined inbound frames per second (0 = unlimited).
    #[serde(rename = "maxjoinedframespersecond", deserialize_with = "lenient")]
    pub max_joined_frames_per_second: u32,
    /// StreamNetwork only: cumulative unknown opcodes after joining (0 = unlimited).
    #[serde(rename = "maxinvalidopcodes", deserialize_with = "lenient")]
    pub max_invalid_opcodes: u32,
    /// LoginNetwork only: concurrent character-list queries (0 = unlimited).
    #[serde(rename = "maxconcurrentrequestinfo", deserialize_with = "lenient")]
    pub max_concurrent_request_info: u32,
    /// LoginNetwork only: total queued and running character-list queries (0 = unlimited).
    #[serde(rename = "maxpendingrequestinfo", deserialize_with = "lenient")]
    pub max_pending_request_info: u32,
    /// Rust addition: sustained inbound frames per second of one connection (`0` = no limit).
    #[serde(rename = "maxframespersecond", deserialize_with = "lenient")]
    pub max_frames_per_second: u32,
    /// Rust addition: seconds of `MaxFramesPerSecond` a connection may burst above the rate.
    #[serde(rename = "frameburstseconds", deserialize_with = "lenient")]
    pub frame_burst_seconds: u32,
    /// Drop interaction requests above their per-opcode rates. By default record them for audit.
    #[serde(
        rename = "enforceinteractionpacketlimits",
        deserialize_with = "lenient"
    )]
    pub enforce_interaction_packet_limits: bool,
    /// Rust addition: global hard cap on simultaneous TCP sockets accepted by the game listener
    /// (`0` = unlimited).
    #[serde(rename = "maxtotalconnections", deserialize_with = "lenient")]
    pub max_total_connections: u32,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: 0,
            num_connections: 0,
            proxy_protocol: None,
            enter_world_failure_limit: 5,
            enter_world_failure_window_seconds: 60,
            enter_world_block_seconds: 300,
            pre_auth_timeout_seconds: 10,
            max_unauthenticated_total: 1024,
            max_connections_per_ip_per_10s: 30,
            max_unauthenticated_frame_length: 512,
            max_joined_frames_per_second: 60,
            max_invalid_opcodes: 8,
            max_concurrent_request_info: 4,
            max_pending_request_info: 256,
            max_unauthenticated_per_ip: 32,
            max_frames_per_second: 500,
            frame_burst_seconds: 5,
            enforce_interaction_packet_limits: false,
            max_total_connections: 4096,
        }
    }
}

/// HTTP listener configuration. An absent key leaves only `/status` accessible.
#[derive(Clone, Deserialize)]
#[serde(default)]
pub struct WebApiConfig {
    #[serde(rename = "host")]
    pub host: String,
    #[serde(rename = "port", deserialize_with = "lenient")]
    pub port: u16,
    #[serde(rename = "enabled", deserialize_with = "lenient")]
    pub enabled: bool,
    #[serde(rename = "apikey")]
    pub api_key: Option<String>,
    /// 3.5 `WebApiNetworkConfig.AdminPin`: PIN required in `X-Admin-Pin` on administrative routes.
    #[serde(rename = "adminpin", default)]
    pub admin_pin: Option<String>,
    /// Maximum simultaneous HTTP connections, including loopback (minimum 1).
    #[serde(rename = "maxtotalconnections", deserialize_with = "lenient")]
    pub max_total_connections: u16,
}

impl Default for WebApiConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".into(),
            port: 1280,
            enabled: true,
            api_key: None,
            admin_pin: None,
            max_total_connections: 64,
        }
    }
}

impl std::fmt::Debug for WebApiConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebApiConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("enabled", &self.enabled)
            .field("max_total_connections", &self.max_total_connections)
            .field("api_key", &self.api_key.as_ref().map(|_| "[redacted]"))
            .field("admin_pin", &self.admin_pin.as_ref().map(|_| "[redacted]"))
            .finish()
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct DbConnections {
    #[serde(rename = "mysqlprovider")]
    pub mysql_provider: MySqlConnectionSettings,
    /// C# `Connections.NpcSpawnMySqlProvider`: optional separate shared NPC spawn database
    /// (`npc_paths`/`npc_path_points`); falls back to `MySQLProvider` when absent.
    #[serde(rename = "npcspawnmysqlprovider")]
    pub npc_spawn_mysql_provider: Option<MySqlConnectionSettings>,
    /// `AutoApplyUpdates` (apply DB schema updates without a prompt).
    #[serde(rename = "autoapplyupdates", deserialize_with = "lenient")]
    pub auto_apply_updates: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct MySqlConnectionSettings {
    #[serde(rename = "host")]
    pub host: String,
    #[serde(rename = "port", deserialize_with = "lenient")]
    pub port: u16,
    #[serde(rename = "user")]
    pub user: String,
    #[serde(rename = "password")]
    pub password: String,
    #[serde(rename = "database")]
    pub database: String,
    /// Maximum MySQL pool connections (`0` uses the default of 64).
    #[serde(rename = "maxconnections", deserialize_with = "lenient")]
    pub max_connections: u32,
}

impl MySqlConnectionSettings {
    pub fn connect_options(&self) -> sqlx::mysql::MySqlConnectOptions {
        sqlx::mysql::MySqlConnectOptions::new()
            .host(&self.host)
            .port(self.port)
            .username(&self.user)
            .password(&self.password)
            .database(&self.database)
    }
}
