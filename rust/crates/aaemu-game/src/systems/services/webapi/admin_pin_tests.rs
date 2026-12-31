//! 3.5 `WebApiAdminAuthorizer` (`4af9625`): `X-Admin-Pin` header, constant-time SHA-256 PIN
//! comparison, `[WebApiPublic]` routes and per-client failure rate limiting.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::{header::AUTHORIZATION, HeaderValue};

use super::auth::{AdminAuthorizer, ADMIN_PIN_HEADER, FAILURE_WINDOW, MAX_FAILED_ATTEMPTS};
use super::http::{HttpRequest, HttpResponse};
use super::{on_received_request_with_client, preflight, AuthMode, Preflight, WebApiServer};
use crate::config::WebApiConfig;
use crate::test_support::test_server;

const PIN: &str = "synthetic-admin-pin-1234";

fn api(admin_pin: Option<&str>, api_key: Option<&str>) -> (WebApiServer, Arc<crate::GameServer>) {
    let server = Arc::new(test_server());
    server.set_self();
    server.config.update(|c| {
        c.web_api_network = Some(WebApiConfig {
            admin_pin: admin_pin.map(str::to_owned),
            api_key: api_key.map(str::to_owned),
            ..Default::default()
        });
    });
    (WebApiServer::new(Arc::downgrade(&server)).unwrap(), server)
}

fn with_pin(request: HttpRequest, pin: &str) -> HttpRequest {
    let mut r = request;
    r.headers.insert(
        ADMIN_PIN_HEADER,
        HeaderValue::from_str(pin).expect("valid header"),
    );
    r
}

fn with_bearer(request: HttpRequest, key: &str) -> HttpRequest {
    let mut r = request;
    r.headers.insert(
        AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {key}")).expect("valid header"),
    );
    r
}

fn assert_denial(response: &HttpResponse, status: u16, error: &str) {
    assert_eq!(response.status, status);
    assert_eq!(response.body, format!("{{\"error\":\"{error}\"}}"));
    assert_eq!(
        response.content_type(),
        Some("application/json; charset=utf-8")
    );
}

#[tokio::test]
async fn admin_pin_mode_protects_administrative_routes_and_keeps_public_routes_open() {
    let (api, _server) = api(Some(PIN), Some("legacy-bearer-key"));
    assert!(matches!(api.auth, AuthMode::AdminPin(Some(_))));

    // [WebApiPublic] routes need no credentials.
    for url in ["/status", "/online"] {
        let r = on_received_request_with_client(
            &api,
            HttpRequest::new("GET", url, "HTTP/1.1"),
            "127.0.0.1:1001",
        )
        .await;
        assert_eq!(r.status, 200, "{url}: {r:?}");
    }

    let admin = || HttpRequest::new("GET", "/api/world/logged-characters", "HTTP/1.1");
    let r = on_received_request_with_client(&api, admin(), "127.0.0.1:1001").await;
    assert_denial(&r, 403, "Forbidden");

    let r =
        on_received_request_with_client(&api, with_pin(admin(), "wrong"), "127.0.0.1:1001").await;
    assert_denial(&r, 403, "Forbidden");

    // Legacy Bearer credentials are not accepted in 3.5 X-Admin-Pin mode.
    let r = on_received_request_with_client(
        &api,
        with_bearer(admin(), "legacy-bearer-key"),
        "127.0.0.1:1001",
    )
    .await;
    assert_denial(&r, 403, "Forbidden");

    // Correct PIN clears accumulated failures and reaches the handler (not a 403/429).
    let r = on_received_request_with_client(&api, with_pin(admin(), PIN), "127.0.0.1:1001").await;
    assert_ne!(r.status, 403);
    assert_ne!(r.status, 429);
}

#[tokio::test]
async fn empty_admin_pin_disables_administrative_routes() {
    let (api, _server) = api(Some(""), Some("legacy-bearer-key"));
    assert!(matches!(api.auth, AuthMode::AdminPin(None)));

    let r = on_received_request_with_client(
        &api,
        HttpRequest::new("GET", "/status", "HTTP/1.1"),
        "127.0.0.1:1001",
    )
    .await;
    assert_eq!(r.status, 200);

    for request in [
        HttpRequest::new("GET", "/api/world/logged-characters", "HTTP/1.1"),
        with_pin(
            HttpRequest::new("GET", "/api/world/logged-characters", "HTTP/1.1"),
            PIN,
        ),
        with_bearer(
            HttpRequest::new("GET", "/api/world/logged-characters", "HTTP/1.1"),
            "legacy-bearer-key",
        ),
    ] {
        let r = on_received_request_with_client(&api, request, "127.0.0.1:1001").await;
        assert_denial(&r, 403, "Admin PIN is not configured");
    }
}

#[tokio::test]
async fn duplicate_pin_headers_are_rejected() {
    let (api, _server) = api(Some(PIN), None);
    let mut request = with_pin(
        HttpRequest::new("GET", "/api/world/logged-characters", "HTTP/1.1"),
        PIN,
    );
    request
        .headers
        .append(ADMIN_PIN_HEADER, HeaderValue::from_static("second-pin"));
    let r = on_received_request_with_client(&api, request, "127.0.0.1:1001").await;
    assert_denial(&r, 403, "Forbidden");
}

#[tokio::test]
async fn failures_are_rate_limited_per_client_key() {
    let (api, _server) = api(Some(PIN), None);
    let admin = || HttpRequest::new("GET", "/api/world/logged-characters", "HTTP/1.1");
    let first_client = "127.0.0.1:1111";

    for _ in 0..MAX_FAILED_ATTEMPTS {
        let r =
            on_received_request_with_client(&api, with_pin(admin(), "wrong"), first_client).await;
        assert_denial(&r, 403, "Forbidden");
    }
    // Even the correct PIN is refused while rate-limited, with Retry-After.
    let r = on_received_request_with_client(&api, with_pin(admin(), PIN), first_client).await;
    assert_denial(&r, 429, "Too many failed attempts");
    assert!(r
        .headers
        .iter()
        .any(|(k, v)| k == "Retry-After" && *v == FAILURE_WINDOW.as_secs().to_string()));

    // Another client address is unaffected.
    let r = on_received_request_with_client(&api, with_pin(admin(), PIN), "127.0.0.1:2222").await;
    assert_ne!(r.status, 403);
    assert_ne!(r.status, 429);
}

#[tokio::test]
async fn successful_authorization_clears_previous_failures() {
    let (api, _server) = api(Some(PIN), None);
    let admin = || HttpRequest::new("GET", "/api/world/logged-characters", "HTTP/1.1");
    let client = "127.0.0.1:3333";

    for _ in 0..(MAX_FAILED_ATTEMPTS - 1) {
        let r = on_received_request_with_client(&api, with_pin(admin(), "wrong"), client).await;
        assert_denial(&r, 403, "Forbidden");
    }
    let r = on_received_request_with_client(&api, with_pin(admin(), PIN), client).await;
    assert_ne!(r.status, 403);
    assert_ne!(r.status, 429);

    for _ in 0..(MAX_FAILED_ATTEMPTS - 1) {
        let r = on_received_request_with_client(&api, with_pin(admin(), "wrong"), client).await;
        assert_denial(&r, 403, "Forbidden");
    }
    let r = on_received_request_with_client(&api, with_pin(admin(), PIN), client).await;
    assert_ne!(r.status, 403);
    assert_ne!(r.status, 429);
}

#[tokio::test]
async fn preflight_answers_denied_admin_request_without_reading_body() {
    let (api, _server) = api(Some(PIN), None);
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(ADMIN_PIN_HEADER, HeaderValue::from_static("wrong"));
    match preflight(
        &api,
        "/api/world/logged-characters",
        "GET",
        &headers,
        "127.0.0.1:4444",
    ) {
        Preflight::Answer(r) => assert_denial(&r, 403, "Forbidden"),
        _ => panic!("denied request must be answered in preflight"),
    }
    match preflight(&api, "/status", "GET", &headers, "127.0.0.1:4444") {
        Preflight::NoBody => {}
        _ => panic!("public status must not read a body"),
    }
}

#[test]
fn failure_window_expires_old_attempts() {
    let authorizer = AdminAuthorizer::new(PIN);
    let client = "127.0.0.1:5555";
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(
        ADMIN_PIN_HEADER,
        HeaderValue::from_static("wrong-pin-value"),
    );
    for _ in 0..MAX_FAILED_ATTEMPTS {
        assert_eq!(
            authorizer
                .try_authorize(&headers, client)
                .unwrap_err()
                .status,
            403
        );
    }
    assert_eq!(
        authorizer
            .try_authorize(&headers, client)
            .unwrap_err()
            .status,
        429
    );

    // Age out the recorded failures using the private failure map.
    {
        let mut failures = authorizer.failures.lock().unwrap();
        let attempts = failures.get_mut(client).unwrap();
        let expired = Instant::now() - FAILURE_WINDOW - Duration::from_secs(1);
        for t in attempts.iter_mut() {
            *t = expired;
        }
    }
    let mut good = axum::http::HeaderMap::new();
    good.insert(ADMIN_PIN_HEADER, HeaderValue::from_str(PIN).unwrap());
    assert!(authorizer.try_authorize(&good, client).is_ok());
}

#[test]
fn failure_map_prunes_expired_client_keys_when_bounded() {
    let authorizer = AdminAuthorizer::new(PIN);
    let expired = Instant::now() - FAILURE_WINDOW - Duration::from_secs(1);
    {
        let mut failures = authorizer.failures.lock().unwrap();
        for i in 0..(super::auth::MAX_TRACKED_CLIENTS + 10) {
            failures
                .entry(format!("127.0.0.1:{}", 10_000 + i))
                .or_default()
                .push_back(expired);
        }
    }
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(ADMIN_PIN_HEADER, HeaderValue::from_static("wrong"));
    assert_eq!(
        authorizer
            .try_authorize(&headers, "127.0.0.1:1")
            .unwrap_err()
            .status,
        403
    );
    assert_eq!(authorizer.failures.lock().unwrap().len(), 1);
}
