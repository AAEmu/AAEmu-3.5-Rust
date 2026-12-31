//! Bearer authentication (legacy) and 3.5 `WebApiAdminAuthorizer` (`X-Admin-Pin`).

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::http::{header::AUTHORIZATION, HeaderMap};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use super::http::HttpResponse;

/// 3.5 `WebApiAdminAuthorizer.HeaderName`.
pub(super) const ADMIN_PIN_HEADER: &str = "x-admin-pin";
/// 3.5 `WebApiAdminAuthorizer.MaxFailedAttempts`.
pub(super) const MAX_FAILED_ATTEMPTS: usize = 8;
/// 3.5 `WebApiAdminAuthorizer.FailureWindow`.
pub(super) const FAILURE_WINDOW: Duration = Duration::from_secs(60);
/// Rust addition: bound the failure map against many distinct attacker addresses.
pub(super) const MAX_TRACKED_CLIENTS: usize = 4096;

/// Empty keys disable authenticated routes; malformed keys must never enable a listener.
pub(super) fn validate_key(key: Option<&str>, loopback: bool) -> anyhow::Result<()> {
    if let Some(key) = key.filter(|key| !key.is_empty()) {
        anyhow::ensure!(
            key.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b)),
            "WebApiNetwork.ApiKey must contain only bearer-token characters"
        );
    }
    anyhow::ensure!(
        loopback || key.is_some_and(|key| key.len() >= 32),
        "WebApiNetwork.ApiKey must be at least 32 characters for a non-loopback Host"
    );
    Ok(())
}

pub(super) fn authorized(key: Option<&str>, headers: &HeaderMap) -> bool {
    let Some(key) = key.filter(|key| !key.is_empty()) else {
        return false;
    };
    // Reject duplicate credentials rather than relying on which value a proxy selects.
    let mut values = headers.get_all(AUTHORIZATION).iter();
    let Some(value) = values.next() else {
        return false;
    };
    if values.next().is_some() {
        return false;
    }
    let Some((scheme, token)) = value.to_str().ok().and_then(|s| s.split_once(' ')) else {
        return false;
    };
    scheme.eq_ignore_ascii_case("Bearer") && bool::from(key.as_bytes().ct_eq(token.as_bytes()))
}

/// 3.5 `WebApiAdminAuthorizer`: SHA-256 PIN hash compared in constant time, with per-client
/// failure rate limiting. The PIN is never stored in plaintext after construction or logged.
pub(super) struct AdminAuthorizer {
    pin_hash: [u8; 32],
    pub(super) failures: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl std::fmt::Debug for AdminAuthorizer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AdminAuthorizer")
            .field("pin_hash", &"[redacted]")
            .finish()
    }
}

impl AdminAuthorizer {
    pub fn new(pin: &str) -> Self {
        let hash = Sha256::digest(pin.as_bytes());
        let mut pin_hash = [0u8; 32];
        pin_hash.copy_from_slice(&hash);
        Self {
            pin_hash,
            failures: Mutex::new(HashMap::new()),
        }
    }

    /// `WebApiAdminAuthorizer.TryAuthorize`: `Ok(())` on a valid PIN, or the exact 3.5 denial
    /// response (403 unconfigured / 429 rate-limited / 403 forbidden).
    pub fn try_authorize(&self, headers: &HeaderMap, client_key: &str) -> Result<(), HttpResponse> {
        let now = Instant::now();
        let client_key = if client_key.is_empty() {
            "unknown"
        } else {
            client_key
        };
        if self.is_rate_limited(client_key, now) {
            let mut response = admin_error_response(429, "Too many failed attempts");
            response.set_header("Retry-After", &FAILURE_WINDOW.as_secs().to_string());
            return Err(response);
        }

        // Reject duplicate headers rather than trusting whichever one a proxy picks.
        let mut values = headers.get_all(ADMIN_PIN_HEADER).iter();
        let provided = match (values.next(), values.next()) {
            (Some(value), None) => value.to_str().ok(),
            _ => None,
        };
        let digest = provided.map(|pin| Sha256::digest(pin.as_bytes()));
        let authorized = digest
            .as_ref()
            .is_some_and(|d| bool::from(d.as_slice().ct_eq(&self.pin_hash)));
        if !authorized {
            self.record_failure(client_key, now);
            return Err(admin_error_response(403, "Forbidden"));
        }

        let mut failures = self
            .failures
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        failures.remove(client_key);
        Ok(())
    }

    fn is_rate_limited(&self, client_key: &str, now: Instant) -> bool {
        let mut failures = self
            .failures
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(attempts) = failures.get_mut(client_key) else {
            return false;
        };
        trim_expired(attempts, now);
        attempts.len() >= MAX_FAILED_ATTEMPTS
    }

    fn record_failure(&self, client_key: &str, now: Instant) {
        let mut failures = self
            .failures
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if failures.len() >= MAX_TRACKED_CLIENTS {
            failures.retain(|_, attempts| {
                trim_expired(attempts, now);
                !attempts.is_empty()
            });
        }
        let attempts = failures.entry(client_key.to_owned()).or_default();
        trim_expired(attempts, now);
        attempts.push_back(now);
    }
}

fn trim_expired(attempts: &mut VecDeque<Instant>, now: Instant) {
    while attempts
        .front()
        .is_some_and(|t| now.duration_since(*t) >= FAILURE_WINDOW)
    {
        attempts.pop_front();
    }
}

fn admin_error_response(status: u16, error: &str) -> HttpResponse {
    let mut response = HttpResponse::new(status);
    response.set_content_type("application/json; charset=utf-8");
    response.set_body(format!("{{\"error\":\"{error}\"}}"));
    response
}

/// 3.5 denial when `AdminPin` is empty (`WebApiAdminAuthorizer.IsConfigured == false`).
pub(super) fn admin_pin_not_configured_response() -> HttpResponse {
    admin_error_response(403, "Admin PIN is not configured")
}
