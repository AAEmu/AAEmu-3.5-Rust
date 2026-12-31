//! `Services/WebApi`: the HTTP API of the game server (`WebApiService`, `WebApiServer`,
//! `WebApiSession`, `RouteMapper`, the controllers and their JSON models).
//!
//! The transport is axum (HTTP/1.1); every request goes through [`WebApiSession`]
//! (`OnReceivedRequest`), which keeps the C# routing (regex routes on the raw URL), status
//! codes and bodies.

mod auth;
pub mod controllers;
pub mod hooks;
pub mod http;
pub mod json;
pub mod route_mapper;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::response::Response;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use self::http::{error_model, json_response, HttpRequest, HttpResponse};
use self::route_mapper::{ControllerCtx, Method, RouteMapper};
use crate::config::WebApiConfig;
use crate::server::GameServer;

/// Authentication mode of the WebApi listener.
enum AuthMode {
    /// Legacy 1.2 Bearer `ApiKey` (used when 3.5 `AdminPin` is absent from the config).
    LegacyBearer,
    /// 3.5 `X-Admin-Pin`; `None` = empty `AdminPin` (administrative routes disabled).
    AdminPin(Option<Arc<auth::AdminAuthorizer>>),
}

/// `WebApiServer`: the routes plus the server the controllers reach.
pub struct WebApiServer {
    pub route_mapper: RouteMapper,
    server: Weak<GameServer>,
    /// Snapshot at listener creation; rotating the key requires a WebAPI restart.
    api_key: Option<String>,
    auth: AuthMode,
}

impl WebApiServer {
    /// `new WebApiServer(address, port)`: discovers every controller route.
    pub fn new(server: Weak<GameServer>) -> Result<Self, route_mapper::RouteError> {
        let mut route_mapper = RouteMapper::new();
        route_mapper.discover_routes()?;
        Ok(Self::with_routes(route_mapper, server))
    }

    /// `new WebApiServer(address, port, routeMapper)`.
    pub fn with_routes(route_mapper: RouteMapper, server: Weak<GameServer>) -> Self {
        let config = server.upgrade().and_then(|s| {
            s.config
                .web_api_network
                .as_ref()
                .filter(|c| c.enabled)
                .cloned()
        });
        let api_key = config.as_ref().and_then(|c| c.api_key.clone());
        let auth_mode = match config.as_ref().and_then(|c| c.admin_pin.as_deref()) {
            Some(pin) if !pin.is_empty() => {
                AuthMode::AdminPin(Some(Arc::new(auth::AdminAuthorizer::new(pin))))
            }
            Some(_) => AuthMode::AdminPin(None),
            None => AuthMode::LegacyBearer,
        };
        Self {
            route_mapper,
            server,
            api_key,
            auth: auth_mode,
        }
    }
}

/// Largest request body read (Rust addition; the C# reads whatever arrives). The biggest
/// legitimate request is a mail with attachment items or an auction/command JSON document, a few
/// KiB at most; 1 MiB leaves ample room.
const MAX_BODY_BYTES: usize = 1024 * 1024;
const HEADER_AND_IDLE_TIMEOUT: Duration = Duration::from_secs(10);
const BODY_TIMEOUT: Duration = Duration::from_secs(10);

/// What to do with a request's body before the controller runs.
enum Preflight {
    /// Answer right away without reading the body (unauthorized).
    Answer(HttpResponse),
    /// The route needs no body (public status, or no such route: the dispatcher answers 404).
    NoBody,
    /// An authorized request: read the body (up to [`MAX_BODY_BYTES`]).
    ReadBody,
}

fn unauthorized_response() -> HttpResponse {
    let mut response = json_response(401, &error_model("Unauthorized"));
    response.set_header("WWW-Authenticate", "Bearer realm=\"AAEmu Web API\"");
    response
}

/// Whether the selected route is public under the active auth mode: 3.5 `[WebApiPublic]` adds
/// `/online` to `/status`, while the legacy Bearer mode keeps only `/status` public.
fn is_public_for(server: &WebApiServer, route: &route_mapper::RouteDefinition) -> bool {
    match &server.auth {
        AuthMode::LegacyBearer => route.method == Method::Get && route.path == "/status",
        AuthMode::AdminPin(_) => route.is_public,
    }
}

/// Authorizes a non-public route under the active auth mode.
fn authorize_route(
    server: &WebApiServer,
    route: &route_mapper::RouteDefinition,
    headers: &axum::http::HeaderMap,
    client_key: &str,
) -> Result<(), HttpResponse> {
    if is_public_for(server, route) {
        return Ok(());
    }
    match &server.auth {
        AuthMode::LegacyBearer => {
            if auth::authorized(server.api_key.as_deref(), headers) {
                Ok(())
            } else {
                Err(unauthorized_response())
            }
        }
        AuthMode::AdminPin(Some(authorizer)) => authorizer.try_authorize(headers, client_key),
        AuthMode::AdminPin(None) => Err(auth::admin_pin_not_configured_response()),
    }
}

/// Authorizes a request from its URL, method and headers alone, so an unauthenticated peer never
/// gets its body read.
fn preflight(
    server: &WebApiServer,
    url: &str,
    method: &str,
    headers: &axum::http::HeaderMap,
    client_key: &str,
) -> Preflight {
    match server.route_mapper.get_route(url, method) {
        Ok(Some((route, _))) => match authorize_route(server, route, headers, client_key) {
            Ok(()) if is_public_for(server, route) => Preflight::NoBody,
            Ok(()) => Preflight::ReadBody,
            Err(response) => Preflight::Answer(response),
        },
        // Not found (404) or ambiguous (500): `on_received_request` answers, no body is needed.
        _ => Preflight::NoBody,
    }
}

/// `WebApiSession.OnReceivedRequest(request)`: routes the request and returns the response
/// (`InternalSendResponseAsync` sends it).
pub async fn on_received_request(server: &WebApiServer, request: HttpRequest) -> HttpResponse {
    on_received_request_with_client(server, request, "unknown").await
}

/// Same as [`on_received_request`], with the 3.5 `GetClientKey()` used for rate limiting.
pub async fn on_received_request_with_client(
    server: &WebApiServer,
    request: HttpRequest,
    client_key: &str,
) -> HttpResponse {
    let result = async {
        let found = server
            .route_mapper
            .get_route(&request.url, &request.method)?;
        let Some((route, matches)) = found else {
            let mut response = HttpResponse::new(404);
            response.set_body("Not found");
            return Ok(response);
        };
        // Check the selected route, not a URL prefix: legacy regexes also match inside
        // query strings and prefixed paths. Only `[WebApiPublic]` routes are public.
        if let Err(response) = authorize_route(server, route, &request.headers, client_key) {
            return Ok(response);
        }
        let target = route.target.clone();
        let ctx = ControllerCtx {
            server: server.server.upgrade(),
            request: request.clone(),
            matches,
        };
        target(ctx).await
    }
    .await;
    match result {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("{e:?}");
            internal_server_error(&e)
        }
    }
}

/// The 500 page of `OnReceivedRequest`'s `catch` (the stack trace is the error chain).
pub fn internal_server_error(e: &anyhow::Error) -> HttpResponse {
    let mut response = HttpResponse::new(500);
    response.set_content_type("text/html");
    let trace: Vec<String> = e.chain().skip(1).map(|c| format!("   at {c}")).collect();
    let html = format!(
        "<h1>Internal server error</h1>\n                   <h3>Error:{}</h3>\n                   <h2>Stack trace:</h3>\n                   <pre>{}</pre>",
        e,
        trace.join("\n")
    );
    response.set_body(html);
    response
}

/// Converts a response for axum (status, headers, body; `Content-Length` is added by hyper).
fn to_axum(r: HttpResponse) -> Response {
    let mut builder = Response::builder().status(r.status);
    for (k, v) in &r.headers {
        builder = builder.header(k.as_str(), v.as_str());
    }
    builder
        .body(Body::from(r.body))
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

/// Peer address carried from the TCP acceptor to [`dispatch`] via request extensions
/// (`WebApiSession.GetClientKey()`).
#[derive(Clone)]
struct ClientKey(String);

async fn dispatch(
    State(server): State<Arc<WebApiServer>>,
    req: axum::extract::Request,
) -> Response {
    let (mut parts, body) = req.into_parts();
    let client_key = parts
        .extensions
        .remove::<ClientKey>()
        .map_or_else(|| "unknown".to_owned(), |k| k.0);
    let url = parts
        .uri
        .path_and_query()
        .map_or_else(|| parts.uri.path().to_string(), |p| p.as_str().to_string());
    let method = parts.method.as_str().to_string();
    // Authorize from the request line and headers before reading any body.
    use hyper::body::Body as _;
    let has_body = !body.is_end_stream();
    let (bytes, unread_body) = match preflight(&server, &url, &method, &parts.headers, &client_key)
    {
        Preflight::Answer(response) => return close_if_unread(response, has_body),
        Preflight::NoBody => (Bytes::new(), has_body),
        Preflight::ReadBody => {
            match tokio::time::timeout(BODY_TIMEOUT, axum::body::to_bytes(body, MAX_BODY_BYTES))
                .await
            {
                Ok(Ok(bytes)) => (bytes, false),
                Ok(Err(_)) => return body_error(413, "Payload too large"),
                Err(_) => return body_error(408, "Request body timed out"),
            }
        }
    };
    let request = HttpRequest {
        method,
        url,
        protocol: format!("{:?}", parts.version),
        headers: parts.headers,
        body: String::from_utf8_lossy(&bytes).into_owned(),
    };
    close_if_unread(
        on_received_request_with_client(&server, request, &client_key).await,
        unread_body,
    )
}

fn close_if_unread(mut response: HttpResponse, unread: bool) -> Response {
    if unread {
        response.set_header("Connection", "close");
    }
    to_axum(response)
}

fn body_error(status: u16, message: &str) -> Response {
    let mut response = HttpResponse::new(status);
    response.set_body(message);
    close_if_unread(response, true)
}

async fn serve_listener(
    listener: TcpListener,
    api: Arc<WebApiServer>,
    stop: CancellationToken,
    cap: usize,
    header_timeout: Duration,
) {
    let permits = Arc::new(Semaphore::new(cap));
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            () = stop.cancelled() => break,
            Some(_) = tasks.join_next(), if !tasks.is_empty() => {},
            accepted = listener.accept() => match accepted {
                Ok((socket, peer)) => {
                    let Ok(permit) = permits.clone().try_acquire_owned() else {
                        continue;
                    };
                    let client_key = peer.to_string();
                    let stop = stop.clone();
                    let api = api.clone();
                    tasks.spawn(async move {
                        let _permit = permit;
                        let service = service_fn(move |req: hyper::Request<hyper::body::Incoming>| {
                            let api = api.clone();
                            let client_key = client_key.clone();
                            async move {
                                let mut req = req.map(Body::new);
                                req.extensions_mut().insert(ClientKey(client_key));
                                Ok::<_, std::convert::Infallible>(dispatch(State(api), req).await)
                            }
                        });
                        // Hyper restarts the header timer when the connection returns to idle.
                        let connection = http1::Builder::new()
                            .timer(TokioTimer::new())
                            .header_read_timeout(header_timeout)
                            .serve_connection(TokioIo::new(socket), service);
                        tokio::pin!(connection);
                        let result = tokio::select! {
                            result = &mut connection => result,
                            () = stop.cancelled() => {
                                connection.as_mut().graceful_shutdown();
                                connection.await
                            }
                        };
                        if let Err(e) = result {
                            tracing::debug!("WebApi connection ended: {e}");
                        }
                    });
                }
                Err(e) => {
                    tracing::debug!("WebApi accept error: {e}");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
        }
    }
    drop(listener);
    while tasks.join_next().await.is_some() {}
}

/// `WebApiService` (`IHostedService`): starts / stops the HTTP listener.
#[derive(Default)]
pub struct WebApiService {
    running: Mutex<Option<(CancellationToken, tokio::task::JoinHandle<()>)>>,
}

impl std::fmt::Debug for WebApiService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebApiService")
            .field("started", &self.is_started())
            .finish()
    }
}

/// `config.Host.Equals("*") ? IPAddress.Any : IPAddress.Parse(config.Host)`.
pub fn bind_address(config: &WebApiConfig) -> anyhow::Result<SocketAddr> {
    let ip: IpAddr = if config.host == "*" {
        IpAddr::V4(Ipv4Addr::UNSPECIFIED)
    } else {
        config
            .host
            .parse()
            .map_err(|_| anyhow::anyhow!("An invalid IP address was specified."))?
    };
    auth::validate_key(config.api_key.as_deref(), ip.is_loopback())?;
    Ok(SocketAddr::new(ip, config.port))
}

impl WebApiService {
    /// `StartAsync`: nothing without a `WebApiNetwork` section.
    pub async fn start(&self, server: &Arc<GameServer>) -> anyhow::Result<()> {
        let Some(config) = server.config.web_api_network.clone() else {
            tracing::warn!("WebApi server configuration not found. WebApi will not start");
            return Ok(());
        };
        if !config.enabled {
            tracing::info!("WebApi server disabled by configuration");
            return Ok(());
        }
        let addr = bind_address(&config)?;
        if let Some(pin) = config.admin_pin.as_deref() {
            if pin.is_empty() {
                tracing::warn!("WebApi AdminPin is not configured; administrative routes are disabled (public /status and /online remain available)");
            } else {
                tracing::info!("WebApi administrative routes are protected by X-Admin-Pin");
            }
        }
        let mut api = WebApiServer::new(Arc::downgrade(server))?;
        // Use the same snapshot that passed the bind check even during a config reload.
        api.api_key = config.api_key.clone();
        let api = Arc::new(api);
        let listener = match TcpListener::bind(addr).await {
            Ok(l) => l,
            Err(e) => {
                // NetCoreServer reports socket errors through OnError and keeps running.
                tracing::warn!("WebApi server caught an error with code {e}");
                return Ok(());
            }
        };
        let token = CancellationToken::new();
        let task = tokio::spawn(serve_listener(
            listener,
            api,
            token.clone(),
            usize::from(config.max_total_connections.max(1)),
            HEADER_AND_IDLE_TIMEOUT,
        ));
        *self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((token, task));
        tracing::info!("WebApi server started on {}:{}", config.host, config.port);
        Ok(())
    }

    /// `StopAsync`.
    pub async fn stop(&self) {
        let running = self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some((token, task)) = running {
            token.cancel();
            let _ = task.await;
        }
        tracing::info!("WebApi server stopped");
    }

    /// `_server?.IsStarted`.
    pub fn is_started(&self) -> bool {
        self.running.lock().map(|r| r.is_some()).unwrap_or(false)
    }
}

#[cfg(test)]
mod admin_pin_tests;
#[cfg(test)]
mod auth_tests;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod transport_tests;
