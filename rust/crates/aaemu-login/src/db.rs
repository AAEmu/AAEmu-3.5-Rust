//! MySQL access: connection settings (`MySqlConnectionFactory`) and the startup connection
//! test (`MySqlInitializer`). Schema migrations are the shared 3.5 journal-based updater in
//! `aaemu_commons::mysql` (`MySqlDatabaseUpdater`).

use std::time::Duration;

use anyhow::Context;
use sqlx::mysql::{MySqlConnectOptions, MySqlPoolOptions, MySqlSslMode};
use sqlx::{Connection, MySqlConnection, MySqlPool};

use crate::config::AppConfig;

/// Builds the connection options from `ConnectionStrings:MySqlConnection` (if set) or the
/// `Connections:MySQLProvider` section. Mirrors the C# builder: SSL preferred, utf8 charset.
/// (`DefaultCommandTimeout = 180` has no sqlx equivalent.)
pub fn connect_options(config: &AppConfig) -> anyhow::Result<MySqlConnectOptions> {
    let opts = match config.mysql_connection_string() {
        Some(cs) => parse_connection_string(cs)?,
        None => {
            let p = &config.connections.mysql_provider;
            MySqlConnectOptions::new()
                .host(&p.host)
                .port(p.port)
                .username(&p.user)
                .password(&p.password)
                .database(&p.database)
        }
    };
    Ok(opts.ssl_mode(MySqlSslMode::Preferred).charset("utf8"))
}

/// Parses an ADO.NET-style MySQL connection string (`Server=..;Port=..;User ID=..;...`).
pub fn parse_connection_string(cs: &str) -> anyhow::Result<MySqlConnectOptions> {
    let mut opts = MySqlConnectOptions::new();
    for part in cs.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        let (k, v) = part
            .split_once('=')
            .with_context(|| format!("invalid connection string segment '{part}'"))?;
        let v = v.trim();
        match k.trim().to_ascii_lowercase().as_str() {
            "server" | "host" | "data source" | "datasource" | "address" | "addr"
            | "network address" => opts = opts.host(v),
            "port" => opts = opts.port(v.parse().with_context(|| format!("invalid port '{v}'"))?),
            "user id" | "uid" | "username" | "user name" | "user" | "userid" => {
                opts = opts.username(v)
            }
            "password" | "pwd" => opts = opts.password(v),
            "database" | "initial catalog" => opts = opts.database(v),
            _ => {} // pooling/timeouts/etc. are configured on the pool
        }
    }
    Ok(opts)
}

/// Default max MySQL connections for the login pool (sized for concurrent 1,000-player login waves).
pub const DEFAULT_MAX_POOL_CONNECTIONS: u32 = 48;

/// Creates the login MySQL pool with `max_connections` (falling back to
/// [`DEFAULT_MAX_POOL_CONNECTIONS`] when `0`).
pub fn create_pool_with_max(options: MySqlConnectOptions, max_connections: u32) -> MySqlPool {
    let max = if max_connections == 0 {
        DEFAULT_MAX_POOL_CONNECTIONS
    } else {
        max_connections
    };
    MySqlPoolOptions::new()
        .min_connections(0)
        .max_connections(max)
        .max_lifetime(Duration::from_secs(600))
        .connect_lazy_with(options)
}

/// Pool settings for default callers (`max_connections = 48`, lifetime 600 s).
pub fn create_pool(options: MySqlConnectOptions) -> MySqlPool {
    create_pool_with_max(options, DEFAULT_MAX_POOL_CONNECTIONS)
}

/// `MySqlInitializer`: tests the DB connection at startup and returns the server version.
/// Opens a dedicated connection (not through the pool) so a failure reports the real error
/// instead of a pool timeout.
pub async fn test_connection(options: &MySqlConnectOptions) -> anyhow::Result<String> {
    let mut conn = MySqlConnection::connect_with(options).await?;
    let (version,): (String,) = sqlx::query_as("SELECT VERSION()")
        .fetch_one(&mut conn)
        .await?;
    let _ = conn.close().await;
    Ok(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_string() {
        let o = parse_connection_string(
            "Server=db;Port=3307;User ID=root;Password=a=b;Database=aaemu_login;Pooling=true",
        )
        .unwrap();
        assert_eq!(o.get_host(), "db");
        assert_eq!(o.get_port(), 3307);
        assert_eq!(o.get_username(), "root");
        assert_eq!(o.get_database(), Some("aaemu_login"));
    }
}
