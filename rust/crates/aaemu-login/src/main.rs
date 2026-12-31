//! `AAEmu.Login` entry point (`Program.Main`).
//!
//! Configuration is read from `Config.json` / `Config.Local.json` in the application directory,
//! then environment variables and command-line arguments. The application directory is
//! `AAEMU_APP_PATH`, else the executable's directory or the current directory when it holds a
//! `Config.json` (published layout), else this crate's `app/` folder (`cargo run` in a source
//! checkout). Logging is controlled with `RUST_LOG` (default `info`).

use std::path::{Path, PathBuf};
use std::time::Instant;

use aaemu_login::config::AppConfig;
use tokio_util::sync::CancellationToken;

fn config_dir() -> PathBuf {
    aaemu_commons::file_manager::resolve_app_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("app"))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let result = run().await;
    if let Err(e) = &result {
        tracing::error!("Fatal: {e:#}");
    }
    aaemu_commons::logging::flush();
    result
}

async fn run() -> anyhow::Result<()> {
    let dir = config_dir();
    // NLog.config: console, Logs/Server.log and Logs/Error.log under the application directory
    // (the executable's directory in the published layout).
    aaemu_commons::logging::init(&dir);

    let start = Instant::now();
    tracing::info!(
        "{} version {}",
        env!("CARGO_PKG_NAME"),
        env!("CARGO_PKG_VERSION")
    );
    tracing::info!(
        "Running as {}-bits on {} ({})",
        usize::BITS,
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    if usize::BITS < 64 {
        tracing::warn!("Running in 32-bits mode is not recommended due to memory constraints");
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    let config = AppConfig::load(&dir, &args)?;
    tracing::info!("Loaded configuration from {}", dir.display());
    validate_listener_config(&config)?;

    let shutdown = CancellationToken::new();
    tokio::spawn({
        let shutdown = shutdown.clone();
        async move {
            let _ = tokio::signal::ctrl_c().await;
            shutdown.cancel();
        }
    });

    let result = aaemu_login::server::run(config, shutdown).await;
    tracing::info!("Uptime: {} s", start.elapsed().as_secs());
    result
}

fn validate_listener_config(config: &AppConfig) -> anyhow::Result<()> {
    if let Some(warning) = aaemu_commons::secret::weak_secret_warning(
        &config.secret_key,
        &config.internal_network.network.host,
    ) {
        anyhow::ensure!(
            config.internal_network.allow_weak_secret,
            "{warning} For an isolated deployment, InternalNetwork.AllowWeakSecret explicitly permits startup."
        );
        tracing::warn!("{warning}");
    }

    if auto_account_is_public(config) {
        tracing::warn!(
            "AutoAccount is enabled on a public login listener ({})",
            config.network.host
        );
    }
    Ok(())
}

fn auto_account_is_public(config: &AppConfig) -> bool {
    config.auto_account && !aaemu_commons::secret::is_loopback_host(&config.network.host)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config() -> AppConfig {
        AppConfig::from_value(aaemu_login::config::lowercase_keys(
            serde_json::from_str(&include_str!("../app/Config.json").replace("%db_port%", "3306"))
                .unwrap(),
        ))
        .unwrap()
    }

    #[test]
    fn public_auto_account_warning_requires_both_settings() {
        let mut cfg = test_config();
        cfg.auto_account = true;
        cfg.network.host = "*".into();
        assert!(auto_account_is_public(&cfg));
        cfg.auto_account = false;
        assert!(!auto_account_is_public(&cfg));
        cfg.auto_account = true;
        cfg.network.host = "::1".into();
        assert!(!auto_account_is_public(&cfg));
    }

    #[test]
    fn weak_internal_secrets_require_loopback_or_an_override() {
        let mut cfg = test_config();
        cfg.secret_key = "test".into();
        cfg.internal_network.allow_weak_secret = false;
        cfg.internal_network.network.host = "*".into();
        assert!(validate_listener_config(&cfg).is_err());
        cfg.internal_network.allow_weak_secret = true;
        assert!(validate_listener_config(&cfg).is_ok());
        cfg.internal_network.allow_weak_secret = false;
        cfg.secret_key = "test-secret-long-enough".into();
        assert!(validate_listener_config(&cfg).is_ok());
        cfg.secret_key = "test".into();
        cfg.internal_network.network.host = "127.0.0.1".into();
        assert!(validate_listener_config(&cfg).is_ok());
    }
}
