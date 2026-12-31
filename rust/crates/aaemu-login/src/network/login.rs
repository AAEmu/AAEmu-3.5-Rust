//! Client network: `LoginConnection`, `LoginSession` (the login state machine), `LoginClient`,
//! `LoginConnectionTable` and the listener (`LoginConnectionHandler`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Cursor;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aaemu_commons::net::{BoundedFrameCodec, FrameCodec};
use aaemu_commons::proxy_protocol::ClientPeer;
use dashmap::DashMap;
use futures::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot, Notify, Semaphore};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_util::codec::{FramedRead, FramedWrite};
use tokio_util::sync::CancellationToken;

use crate::auth::{AuthFlow, AuthFlowResult, KoreaStep, LoginClient};
use crate::config::{LoginConfig, SecurityOptions, DEFAULT_MAX_TRACKED_ACCEPT_IPS};
use crate::controllers::game::{GameController, GameServer};
use crate::controllers::queue::Admission;
use crate::handlers;
use crate::id_manager::{ConnectionIdLease, IdError, SimpleIdManager};
use crate::models::{AccountId, ConnectionId, GameServerId, LoginCharacterInfo, LoginDeniedReason};
use crate::packets::c2l::C2lPacket;
use crate::packets::l2c::{
    AcAuthResponse, AcChallenge, AcChallenge2, AcEnterOtp, AcEnterPcCert, AcEnterWorldDenied,
    AcJoinResponse, AcLoginDenied, AcShowArs, AcWorldCookie, AcWorldList, AfsValue,
    JoinResponseReason, WorldInfo,
};
use crate::packets::{dump_unread, split_opcode, OutgoingPacket, PacketError};
use crate::server::LoginServer;
use crate::services::abuse::ip_key;

/// The state of a login session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginState {
    Connected,
    Authenticating,
    Authenticated,
    /// Waiting in the world login queue (`ACWorldQueuePacket`), not yet asked to enter.
    Queued,
    EnteringWorld,
    Disconnected,
}

/// How long an admitted request keeps its world-queue slot reservation when the game server never
/// answers (`EnterWorldTimeout` normally ends the wait much earlier; the timer is for a lost
/// response). Normal responses release the reservation immediately.
const RESERVATION_TIMEOUT: Duration = Duration::from_secs(30);

/// `EnterWorldResult`.
#[derive(Clone, Debug)]
pub struct EnterWorldResult {
    pub success: bool,
    pub server: Option<GameServer>,
    pub denial_reason: u8,
    /// The game server's world cookie; 0 means the handoff cannot complete.
    pub cookie: u32,
}

struct PendingEnterWorld {
    gs_id: GameServerId,
    cancel: CancellationToken,
    result_tx: Option<oneshot::Sender<EnterWorldResult>>,
}

struct SessionState {
    state: LoginState,
    current_flow: Option<AuthFlow>,
    enter_world: Option<PendingEnterWorld>,
    background: Option<JoinHandle<()>>,
    last_enter_world: Option<Instant>,
}

#[derive(Debug, Default)]
struct AccountData {
    account_id: AccountId,
    account_name: Option<String>,
    last_login: Option<chrono::DateTime<chrono::Utc>>,
    last_ip: Option<IpAddr>,
    /// Characters per game server, in insertion order.
    characters: Vec<(GameServerId, Vec<LoginCharacterInfo>)>,
}

/// Maximum queued outbound bytes per login connection before treating the peer as a slow reader.
const MAX_LOGIN_OUTBOX_BYTES: usize = 256 * 1024;
/// Maximum time a login socket write may stall before closing the connection.
const LOGIN_WRITE_STALL_TIMEOUT: Duration = Duration::from_secs(15);

static NEXT_CONNECTION_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// A client connection plus its login session (`LoginConnection` + `LoginSession`, which are
/// 1:1 in the C# code). The session members are thread-safe.
pub struct LoginConnection {
    lease: ConnectionIdLease,
    sequence: u64,
    pre_auth_slot: Mutex<Option<PreAuthSlot>>,
    ip: IpAddr,
    is_locally_connected: bool,
    tx: mpsc::UnboundedSender<Vec<u8>>,
    outbox_bytes: Arc<AtomicUsize>,
    closed: CancellationToken,
    idle_resumed: Notify,
    world_list: Mutex<Option<(Instant, AcWorldList)>>,
    data: Mutex<AccountData>,
    session: Mutex<SessionState>,
    /// The character-slot and pre-select values `send_auth_success` advertises.
    limits: LoginConfig,
}

impl std::fmt::Debug for LoginConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoginConnection")
            .field("id", &self.id())
            .field("ip", &self.ip)
            .finish_non_exhaustive()
    }
}

impl LoginConnection {
    pub fn new(
        lease: ConnectionIdLease,
        ip: IpAddr,
        is_locally_connected: bool,
        tx: mpsc::UnboundedSender<Vec<u8>>,
        limits: LoginConfig,
    ) -> Self {
        Self {
            lease,
            sequence: NEXT_CONNECTION_SEQUENCE.fetch_add(1, Ordering::Relaxed),
            pre_auth_slot: Mutex::new(None),
            ip,
            is_locally_connected,
            tx,
            outbox_bytes: Arc::new(AtomicUsize::new(0)),
            closed: CancellationToken::new(),
            idle_resumed: Notify::new(),
            world_list: Mutex::new(None),
            data: Mutex::new(AccountData::default()),
            session: Mutex::new(SessionState {
                state: LoginState::Connected,
                current_flow: None,
                enter_world: None,
                background: None,
                last_enter_world: None,
            }),
            limits,
        }
    }

    /// `LoginConnectionFactory.Create`: rents a connection id and creates the connection for a
    /// client that connected from `remote_ip` to the local address `local_ip` (if known). The
    /// connection is local when both addresses are equal.
    pub fn create(
        ids: &Arc<SimpleIdManager>,
        local_ip: Option<IpAddr>,
        remote_ip: IpAddr,
        tx: mpsc::UnboundedSender<Vec<u8>>,
        limits: LoginConfig,
    ) -> Result<Self, IdError> {
        let lease = ConnectionIdLease::rent(ids)?;
        let is_local = local_ip == Some(remote_ip);
        Ok(Self::new(lease, remote_ip, is_local, tx, limits))
    }

    pub fn id(&self) -> ConnectionId {
        self.lease.id()
    }

    pub fn ip(&self) -> IpAddr {
        self.ip
    }

    /// Whether the client connected from the same machine (local address == remote address).
    pub fn is_locally_connected(&self) -> bool {
        self.is_locally_connected
    }

    /// Triggered when the client connection is closed.
    pub fn connection_closed(&self) -> &CancellationToken {
        &self.closed
    }

    pub fn account_id(&self) -> AccountId {
        self.data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .account_id
    }

    pub fn account_name(&self) -> Option<String> {
        self.data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .account_name
            .clone()
    }

    pub fn last_ip(&self) -> Option<IpAddr> {
        self.data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_ip
    }

    pub fn last_login(&self) -> Option<chrono::DateTime<chrono::Utc>> {
        self.data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_login
    }

    pub fn state(&self) -> LoginState {
        self.session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .state
    }

    pub(crate) fn cached_world_list(&self, ttl: Duration) -> Option<AcWorldList> {
        let cache = self
            .world_list
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (created, packet) = cache.as_ref()?;
        (created.elapsed() < ttl).then(|| packet.clone())
    }

    pub(crate) fn cache_world_list(&self, packet: AcWorldList) {
        *self
            .world_list
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((Instant::now(), packet));
    }

    fn pre_auth_packet_rejected(&self, packet: &C2lPacket) -> bool {
        let session = self
            .session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match session.state {
            LoginState::Connected => !matches!(
                packet,
                C2lPacket::RequestAuth(_)
                    | C2lPacket::RequestWebAuth(_)
                    | C2lPacket::RequestAuthGameOn(_)
                    | C2lPacket::RequestAuthTencent(_)
                    | C2lPacket::RequestAuthMailRu(_)
                    | C2lPacket::RequestAuthTrion(_)
                    | C2lPacket::RequestAuthPlaywith(_)
                    | C2lPacket::RequestReconnect(_)
            ),
            LoginState::Authenticating => !session
                .current_flow
                .as_ref()
                .is_some_and(|flow| flow.accepts_continuation(packet)),
            _ => false,
        }
    }

    fn awaits_second_factor(&self) -> bool {
        self.session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .current_flow
            .as_ref()
            .is_some_and(AuthFlow::awaits_second_factor)
    }

    /// Queues a packet for the writer task.
    pub fn send_packet<P: OutgoingPacket>(&self, packet: &P) -> Result<(), PacketError> {
        let payload = packet.encode_payload()?;
        let len = payload.len();
        let queued = self.outbox_bytes.fetch_add(len, Ordering::Relaxed) + len;
        if queued > MAX_LOGIN_OUTBOX_BYTES {
            self.outbox_bytes.fetch_sub(len, Ordering::Relaxed);
            tracing::debug!(
                "LoginConnection {} from {} exceeded {} KiB outbox limit, closing",
                self.id(),
                self.ip,
                MAX_LOGIN_OUTBOX_BYTES / 1024
            );
            self.closed.cancel();
            return Ok(());
        }
        if self.tx.send(payload).is_err() {
            self.outbox_bytes.fetch_sub(len, Ordering::Relaxed);
            tracing::debug!(
                "LoginConnection {}: dropping packet 0x{:x}, connection closed",
                self.id(),
                P::OPCODE
            );
        }
        Ok(())
    }

    /// Aborts the connection.
    pub fn shutdown(&self) {
        self.closed.cancel();
    }

    pub fn has_characters(&self, gs_id: GameServerId) -> bool {
        self.data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .characters
            .iter()
            .any(|(id, _)| *id == gs_id)
    }

    pub fn get_characters(&self) -> Vec<LoginCharacterInfo> {
        self.data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .characters
            .iter()
            .flat_map(|(_, c)| c.iter().cloned())
            .collect()
    }

    /// Adds the known characters of the account on a game server. Like the C#
    /// `Dictionary.Add`, adding a game server twice is an error.
    pub fn add_characters(
        &self,
        gs_id: GameServerId,
        mut characters: Vec<LoginCharacterInfo>,
    ) -> anyhow::Result<()> {
        for c in &mut characters {
            c.gs_id = gs_id.0;
        }
        let mut data = self
            .data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if data.characters.iter().any(|(id, _)| *id == gs_id) {
            anyhow::bail!("An item with the same key has already been added. Key: {gs_id}");
        }
        data.characters.push((gs_id, characters));
        Ok(())
    }

    // ---- LoginSession ------------------------------------------------------------------------

    /// Starts a new authentication flow: validates the session is `Connected`, moves to
    /// `Authenticating`, runs the flow and sends the success/denied packet.
    ///
    /// If the flow fails with an error (C#: an exception), the session stays in
    /// `Authenticating`, as in the C# implementation.
    pub async fn authenticate(
        &self,
        server: &LoginServer,
        mut flow: AuthFlow,
    ) -> anyhow::Result<()> {
        let can_proceed = {
            let mut s = self
                .session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if s.state != LoginState::Connected {
                tracing::debug!(
                    "Cannot authenticate: invalid state {:?} for connection {}",
                    s.state,
                    self.id()
                );
                false
            } else {
                s.state = LoginState::Authenticating;
                true
            }
        };
        if !can_proceed {
            self.send_auth_result(&AuthFlowResult::Denied(LoginDeniedReason::BAD_RESPONSE))?;
            return Ok(());
        }
        let closes_on_denial = flow.denial_closes_connection();
        let result = match flow.start(server, self).await {
            Ok(result) => result,
            Err(e) => {
                if closes_on_denial {
                    self.session
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .state = LoginState::Disconnected;
                    self.shutdown();
                }
                return Err(e);
            }
        };
        if self.process_auth_result(server, &result, flow) {
            self.send_auth_result(&result)?;
        }
        if closes_on_denial && matches!(result, AuthFlowResult::Denied(_)) {
            // Queue the denial (the writer flushes it), then close: a reconnect token is
            // single-use, so the same socket must not retry.
            self.session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .state = LoginState::Disconnected;
            self.shutdown();
        }
        Ok(())
    }

    /// Continues the in-progress (Korea) flow: validates the session is `Authenticating` and that
    /// the current flow supports `step`; a mismatch disconnects the client.
    pub async fn continue_auth(&self, server: &LoginServer, step: KoreaStep) -> anyhow::Result<()> {
        let flow = {
            let mut s = self
                .session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if s.state != LoginState::Authenticating {
                tracing::debug!(
                    "Cannot continue auth: invalid state {:?} for connection {}",
                    s.state,
                    self.id()
                );
                None
            } else {
                match s.current_flow.take() {
                    Some(flow) if flow.awaits_continuation() => Some(flow),
                    other => {
                        tracing::debug!(
                            "Auth flow type mismatch: expected {}, got {} for connection {}",
                            step.interface_name(),
                            other.as_ref().map_or("null", AuthFlow::name),
                            self.id()
                        );
                        s.current_flow = None;
                        s.state = LoginState::Disconnected;
                        self.shutdown();
                        None
                    }
                }
            }
        };
        let Some(mut flow) = flow else {
            self.send_auth_result(&AuthFlowResult::Denied(LoginDeniedReason::BAD_RESPONSE))?;
            return Ok(());
        };
        let result = match flow.step(server, self, step).await {
            Ok(r) => r,
            Err(e) => {
                // C#: the exception leaves the flow in place and the state unchanged.
                self.session
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .current_flow = Some(flow);
                return Err(e);
            }
        };
        if self.process_auth_result(server, &result, flow) {
            self.send_auth_result(&result)?;
        }
        Ok(())
    }

    fn send_auth_result(&self, result: &AuthFlowResult) -> Result<(), PacketError> {
        match result {
            AuthFlowResult::Success { account_id, .. } => self.send_auth_success(*account_id),
            AuthFlowResult::Denied(reason) => self.send_auth_denied(*reason),
            AuthFlowResult::Busy => self.send_packet(&AcLoginDenied {
                message: "Login is busy. Please try again.",
                ..AcLoginDenied::new(LoginDeniedReason::LOGIN_UNKNOWN)
            }),
            // Pending: flow is managing itself, nothing to send
            AuthFlowResult::Pending => Ok(()),
        }
    }

    fn process_auth_result(
        &self,
        server: &LoginServer,
        result: &AuthFlowResult,
        flow: AuthFlow,
    ) -> bool {
        let mut s = self
            .session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match result {
            AuthFlowResult::Success {
                account_id,
                username,
            } => {
                // Eviction cancels the connection under the same lock that removes the slot.
                self.pre_auth_slot
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take();
                if self.closed.is_cancelled()
                    || !server
                        .connections
                        .claim_account(*account_id, self, &server.games)
                {
                    self.shutdown();
                    return false;
                }
                {
                    let mut d = self
                        .data
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    d.account_id = *account_id;
                    if let Some(name) = username {
                        d.account_name = Some(name.clone());
                    }
                    d.last_login = Some(chrono::Utc::now());
                    d.last_ip = Some(self.ip);
                }
                s.current_flow = None;
                s.state = LoginState::Authenticated;
            }
            AuthFlowResult::Denied(_) | AuthFlowResult::Busy => {
                s.current_flow = None;
                s.state = LoginState::Connected;
            }
            AuthFlowResult::Pending => {
                s.current_flow = Some(flow);
                // Stay in Authenticating
            }
        }
        true
    }

    /// Initiates entering the world on `gs_id`: either queues the client (`ACWorldQueuePacket`)
    /// when the world is at its configured capacity, refuses it when the queue is full, or
    /// requests the player slot from the game server and waits for its answer in the background,
    /// which then sends the world cookie or a denial.
    ///
    /// The queue decision and the session transition happen under the session lock; the queue
    /// controller's lock is only ever taken inside it here, and the controller never calls back
    /// into the session while holding its own lock (see `GameController::drain_queues`).
    pub async fn initiate_enter_world(
        self: &Arc<Self>,
        server: &Arc<LoginServer>,
        gs_id: GameServerId,
    ) -> anyhow::Result<()> {
        let (decision, pending) = {
            let mut s = self
                .session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if s.state != LoginState::Authenticated {
                tracing::debug!(
                    "Cannot enter world: invalid state {:?} for connection {}",
                    s.state,
                    self.id()
                );
                return Ok(());
            }
            let now = Instant::now();
            let cooldown =
                Duration::from_secs(server.config.security.enter_world_cooldown_seconds.into());
            if s.last_enter_world.is_some_and(|last| now - last < cooldown) {
                let _ = self.send_enter_world_denied(0);
                return Ok(());
            }
            s.last_enter_world = Some(now);
            if !server
                .games
                .get_game_server(gs_id)
                .is_some_and(|g| g.active())
            {
                tracing::warn!(
                    "Cannot enter world: game server {} not available for connection {}",
                    gs_id,
                    self.id()
                );
                return Ok(());
            }
            let Some(decision) = server
                .connections
                .while_account_active(self, || server.games.try_enter_world(gs_id, self.id()))
            else {
                return Ok(());
            };
            let pending = match decision {
                Admission::Direct { .. } => {
                    s.state = LoginState::EnteringWorld;
                    let cancel = self.closed.child_token();
                    let (tx, rx) = oneshot::channel();
                    s.enter_world = Some(PendingEnterWorld {
                        gs_id,
                        cancel: cancel.clone(),
                        result_tx: Some(tx),
                    });
                    Some((rx, cancel))
                }
                Admission::Queued => {
                    s.state = LoginState::Queued;
                    None
                }
                Admission::Full => None,
            };
            (decision, pending)
        };

        match (decision, pending) {
            (Admission::Direct { reservation }, Some((rx, cancel))) => {
                self.start_enter_world_request(server, gs_id, rx, cancel, reservation);
            }
            (Admission::Queued, _) => {
                tracing::debug!("World {} is full: connection {} queued", gs_id, self.id());
                server.games.notify_queue(gs_id);
            }
            (Admission::Full, _) => {
                // The client's ACEnterWorldDenied handler (FUN_393d51d0, 1.2 evidence) ignores the reason
                // byte and shows "error_failed_to_connect_to_server"; the packet is the evidenced
                // refusal.
                tracing::info!(
                    "World {} queue is full: connection {} refused",
                    gs_id,
                    self.id()
                );
                self.send_enter_world_denied(0)?;
            }
            (Admission::Direct { .. }, None) => unreachable!("direct admission has a pending flow"),
        }
        Ok(())
    }

    /// Continues a queued client into the normal enter-world flow after a slot freed.
    /// Returns false when the client left the queue (cancel, disconnect, or it was never queued).
    pub async fn admit_from_queue(
        self: &Arc<Self>,
        server: &Arc<LoginServer>,
        gs_id: GameServerId,
        generation: u64,
    ) -> bool {
        let (rx, cancel) = {
            let mut s = self
                .session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if s.state != LoginState::Queued || self.closed.is_cancelled() {
                return false;
            }
            s.state = LoginState::EnteringWorld;
            let cancel = self.closed.child_token();
            let (tx, rx) = oneshot::channel();
            s.enter_world = Some(PendingEnterWorld {
                gs_id,
                cancel: cancel.clone(),
                result_tx: Some(tx),
            });
            (rx, cancel)
        };
        tracing::debug!(
            "World {} admitted connection {} from the queue",
            gs_id,
            self.id()
        );
        self.start_enter_world_request(server, gs_id, rx, cancel, Some(generation));
        true
    }

    fn start_enter_world_request(
        self: &Arc<Self>,
        server: &Arc<LoginServer>,
        gs_id: GameServerId,
        rx: oneshot::Receiver<EnterWorldResult>,
        cancel: CancellationToken,
        reservation: Option<u64>,
    ) {
        if server
            .connections
            .while_account_active(self, || {
                server
                    .games
                    .request_enter_world(self.account_id(), self.id(), gs_id);
            })
            .is_none()
        {
            if let Some(generation) = reservation {
                server
                    .games
                    .release_reservation(gs_id, self.id(), generation);
            }
            return;
        }

        let handle = tokio::spawn(run_enter_world_background(
            self.clone(),
            server.config.enter_world_timeout,
            rx,
            cancel,
        ));
        self.session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .background = Some(handle);

        if let Some(generation) = reservation {
            // A game response normally releases this reservation (with the occupancy that
            // includes the pending cookie); this is the fallback for a lost response. Only this
            // generation is released: the connection id may be reused for a newer admission.
            let server = server.clone();
            let connection_id = self.id();
            let timeout = server.config.enter_world_timeout.max(RESERVATION_TIMEOUT);
            tokio::spawn(async move {
                tokio::time::sleep(timeout).await;
                server
                    .games
                    .release_reservation(gs_id, connection_id, generation);
                server.games.drain_queues(&server).await;
            });
        }
    }

    /// Cancels an in-progress enter world request or leaves the world queue.
    pub async fn cancel_enter_world(self: &Arc<Self>, server: &Arc<LoginServer>) {
        let was_queued = {
            let mut s = self
                .session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match s.state {
                LoginState::Queued => {
                    s.state = LoginState::Authenticated;
                    true
                }
                LoginState::EnteringWorld => {
                    tracing::debug!("Cancelling EnterWorld for connection {}", self.id());
                    if let Some(p) = &s.enter_world {
                        p.cancel.cancel();
                    }
                    false
                }
                _ => {
                    tracing::debug!(
                        "CancelEnterWorld ignored: {:?} state for connection {}",
                        s.state,
                        self.id()
                    );
                    return;
                }
            }
        };
        if was_queued {
            tracing::debug!("Connection {} left the world queue", self.id());
            server.games.cancel_queued(self.id());
            server.games.drain_queues(server).await;
        }
    }

    /// The queued client's world went away (game server unregistered): answer the pending
    /// enter-world request with the refusal packet and return the session to character select.
    pub fn world_unavailable(&self) {
        let mut s = self
            .session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if s.state == LoginState::Queued {
            s.state = LoginState::Authenticated;
            self.idle_resumed.notify_one();
            let _ = self.send_enter_world_denied(0);
        }
    }

    /// Completes a pending enter world request with the game server's result (0 = success).
    pub fn complete_enter_world_request(
        &self,
        games: &GameController,
        gs_id: GameServerId,
        result: u8,
        cookie: u32,
    ) {
        let mut s = self
            .session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if s.state != LoginState::EnteringWorld {
            tracing::warn!(
                "CompleteEnterWorldRequest ignored: not in EnteringWorld state for connection {}",
                self.id()
            );
            return;
        }
        let pending_gs = s.enter_world.as_ref().map(|p| p.gs_id);
        // The game link answers with the game server's own id. A client that selected a mirror
        // gets the mirror's id back from here, so accept the parent id for a mirror request.
        let is_mirror_response = pending_gs.is_some_and(|pending| {
            pending != gs_id && games.try_get_parent_id(pending) == Some(gs_id)
        });
        if pending_gs != Some(gs_id) && !is_mirror_response {
            tracing::warn!(
                "CompleteEnterWorldRequest ignored: gsId mismatch (expected {:?}, got {}) for connection {}",
                pending_gs,
                gs_id,
                self.id()
            );
            return;
        }
        let success = result == 0;
        // The world cookie must point at the world the client selected (the mirror's configured
        // address), not at the id the game happens to answer with.
        let server = if success {
            pending_gs
                .and_then(|pending| games.get_game_server(pending))
                .or_else(|| games.get_game_server(gs_id))
        } else {
            None
        };
        if let Some(tx) = s.enter_world.as_mut().and_then(|p| p.result_tx.take()) {
            let _ = tx.send(EnterWorldResult {
                success,
                server,
                denial_reason: result,
                cookie,
            });
        }
    }

    /// Takes the handle of the background task started by [`Self::initiate_enter_world`]
    /// (`LoginSession.EnterWorldBackgroundTask` in C#), for tests to await it.
    #[cfg(test)]
    pub(crate) fn take_enter_world_task(&self) -> Option<JoinHandle<()>> {
        self.session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .background
            .take()
    }

    /// Marks the session as disconnected and cancels any pending operations.
    pub async fn disconnect(&self) {
        let background = {
            let mut s = self
                .session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if s.state == LoginState::Disconnected {
                return;
            }
            tracing::debug!("Session disconnected for connection {}", self.id());
            // Cancel any pending enter world operation
            if let Some(p) = &s.enter_world {
                p.cancel.cancel();
            }
            s.enter_world = None;
            s.state = LoginState::Disconnected;
            s.background.take()
        };
        if let Some(handle) = background {
            // Ignore errors during cleanup
            let _ = handle.await;
        }
    }
}

async fn run_enter_world_background(
    conn: Arc<LoginConnection>,
    timeout: Duration,
    rx: oneshot::Receiver<EnterWorldResult>,
    cancel: CancellationToken,
) {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => {
            tracing::debug!("EnterWorld cancelled for connection {}", conn.id());
        }
        r = tokio::time::timeout(timeout, rx) => match r {
            Ok(Ok(result)) => {
                let sent = match (&result.success, &result.server) {
                    (true, Some(gs)) if result.cookie != 0 => {
                        conn.send_world_cookie(result.cookie, &gs.host, gs.port)
                    }
                    _ => conn.send_enter_world_denied(result.denial_reason),
                };
                if let Err(e) = sent {
                    tracing::error!("EnterWorld result for connection {} could not be sent: {}", conn.id(), e);
                }
            }
            // The pending state was cleaned up (disconnect) before a result arrived.
            Ok(Err(_)) => tracing::debug!("EnterWorld cancelled for connection {}", conn.id()),
            Err(_) => {
                tracing::warn!("EnterWorld timed out for connection {}", conn.id());
                // Connection may be closed
                let _ = conn.send_enter_world_denied(0);
            }
        }
    }
    let mut s = conn
        .session
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    s.enter_world = None;
    if s.state == LoginState::EnteringWorld {
        s.state = LoginState::Authenticated;
        conn.idle_resumed.notify_one();
    }
}

impl LoginClient for LoginConnection {
    fn send_auth_success(&self, account_id: AccountId) -> Result<(), PacketError> {
        self.send_packet(&AcJoinResponse::new(
            1, // authId used by the C# 3.5 LoginClient
            JoinResponseReason::Success,
            AfsValue {
                max_characters_per_account: self.limits.max_characters_per_account,
                additional_characters_per_server: self.limits.additional_characters_per_server,
                additional_data: 22, // C# 3.5 LoginClient default
                is_pre_select_character_period: self.limits.pre_select_character_period,
            },
        ))?;
        self.send_packet(&AcAuthResponse {
            account_id,
            slot_count: self.limits.max_characters_per_account,
        })
    }

    fn send_auth_denied(&self, reason: LoginDeniedReason) -> Result<(), PacketError> {
        self.send_packet(&AcLoginDenied::new(reason))
    }

    fn send_world_list(
        &self,
        worlds: Vec<WorldInfo>,
        characters: Vec<LoginCharacterInfo>,
    ) -> Result<(), PacketError> {
        self.send_packet(&AcWorldList { worlds, characters })
    }

    fn send_challenge(&self, salt: u32, hc: &[u32]) -> Result<(), PacketError> {
        self.send_packet(&AcChallenge {
            salt,
            hc: hc.to_vec(),
        })
    }

    fn send_challenge2(&self, round: i32, salt: &str, hc: &[u32]) -> Result<(), PacketError> {
        self.send_packet(&AcChallenge2 {
            round,
            salt: salt.to_string(),
            hc: hc.to_vec(),
        })
    }

    fn send_otp_prompt(&self, maximum_tries: i32, current_try: i32) -> Result<(), PacketError> {
        let p = if current_try == 0 {
            AcEnterOtp::initial()
        } else {
            AcEnterOtp::failure(maximum_tries, current_try)
        };
        self.send_packet(&p)
    }

    fn send_cert_prompt(&self, maximum_tries: i32, current_try: i32) -> Result<(), PacketError> {
        let p = if current_try == 0 {
            AcEnterPcCert::initial()
        } else {
            AcEnterPcCert::failure(maximum_tries, current_try)
        };
        self.send_packet(&p)
    }

    fn send_ars_prompt(&self, session_code: &str, timeout: Duration) -> Result<(), PacketError> {
        self.send_packet(&AcShowArs {
            number: session_code.to_string(),
            timeout,
        })
    }

    fn send_world_cookie(&self, cookie: u32, host: &str, port: u16) -> Result<(), PacketError> {
        self.send_packet(&AcWorldCookie::new(
            cookie,
            self.ip,
            self.is_locally_connected,
            host,
            port,
        ))
    }

    fn send_enter_world_denied(&self, reason: u8) -> Result<(), PacketError> {
        self.send_packet(&AcEnterWorldDenied { reason })
    }
}

/// `LoginConnectionTable`.
#[derive(Debug, Default)]
pub struct LoginConnectionTable {
    connections: DashMap<ConnectionId, Arc<LoginConnection>>,
    accounts: DashMap<AccountId, AccountSession>,
}

#[derive(Debug)]
struct AccountSession {
    sequence: u64,
    connection_id: ConnectionId,
    closed: CancellationToken,
}

impl LoginConnectionTable {
    pub fn add(&self, con: Arc<LoginConnection>) -> anyhow::Result<()> {
        match self.connections.entry(con.id()) {
            dashmap::Entry::Occupied(_) => {
                anyhow::bail!("Connection with the same ID already exists.")
            }
            dashmap::Entry::Vacant(v) => {
                v.insert(con);
                Ok(())
            }
        }
    }

    pub fn get(&self, id: ConnectionId) -> Option<Arc<LoginConnection>> {
        self.connections.get(&id).map(|c| c.clone())
    }

    pub fn remove(&self, id: ConnectionId) -> Option<Arc<LoginConnection>> {
        let (_, conn) = self.connections.remove(&id)?;
        self.accounts.remove_if(&conn.account_id(), |_, current| {
            current.sequence == conn.sequence
        });
        Some(conn)
    }

    fn claim_account(
        &self,
        account_id: AccountId,
        conn: &LoginConnection,
        games: &GameController,
    ) -> bool {
        let next = AccountSession {
            sequence: conn.sequence,
            connection_id: conn.id(),
            closed: conn.closed.clone(),
        };
        match self.accounts.entry(account_id) {
            dashmap::Entry::Vacant(slot) => {
                slot.insert(next);
            }
            dashmap::Entry::Occupied(mut slot) => {
                let current = slot.get();
                if current.sequence > conn.sequence {
                    return false;
                }
                current.closed.cancel();
                // Remove the previous queue entry before the new owner can queue. A reservation
                // for a request already on the game link remains counted until its reply or timeout.
                games.connection_closed(current.connection_id);
                slot.insert(next);
            }
        }
        true
    }

    /// Serialize selecting a queue or asking the game for admission against account replacement.
    fn while_account_active<T>(
        &self,
        conn: &LoginConnection,
        action: impl FnOnce() -> T,
    ) -> Option<T> {
        let owner = self.accounts.get(&conn.account_id());
        if conn.closed.is_cancelled()
            || owner
                .as_ref()
                .is_some_and(|owner| owner.sequence != conn.sequence)
        {
            return None;
        }
        Some(action())
    }

    pub fn all(&self) -> Vec<Arc<LoginConnection>> {
        self.connections.iter().map(|c| c.clone()).collect()
    }
}

/// Binds the client listener (`*` = all IPv4 interfaces, like `IPAddress.Any`).
pub async fn bind(host: &str, port: u16) -> std::io::Result<TcpListener> {
    let ip: IpAddr = if host == "*" {
        IpAddr::from([0, 0, 0, 0])
    } else {
        host.parse()
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?
    };
    TcpListener::bind(SocketAddr::new(ip, port)).await
}

/// Counts login connections per IP until their guard is dropped.
#[derive(Debug, Default, Clone)]
struct ConnectionIpLimiter {
    counts: Arc<Mutex<HashMap<IpAddr, u32>>>,
}

struct ConnectionIpGuard {
    counts: Arc<Mutex<HashMap<IpAddr, u32>>>,
    ip: IpAddr,
}

impl ConnectionIpLimiter {
    fn acquire(&self, ip: IpAddr, cap: u32) -> Option<ConnectionIpGuard> {
        let mut counts = self.counts.lock().unwrap_or_else(|p| p.into_inner());
        let entry = counts.entry(ip).or_insert(0);
        if cap > 0 && *entry >= cap {
            return None;
        }
        *entry += 1;
        Some(ConnectionIpGuard {
            counts: self.counts.clone(),
            ip,
        })
    }
}

impl Drop for ConnectionIpGuard {
    fn drop(&mut self) {
        let mut counts = self.counts.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(count) = counts.get_mut(&self.ip) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                counts.remove(&self.ip);
            }
        }
    }
}

#[derive(Debug, Default)]
struct PreAuthBudget {
    pending: Mutex<BTreeMap<u64, (Instant, CancellationToken)>>,
}

struct PreAuthSlot {
    budget: Arc<PreAuthBudget>,
    sequence: u64,
}

impl PreAuthBudget {
    fn acquire(
        self: &Arc<Self>,
        conn: &LoginConnection,
        cap: usize,
        grace: Duration,
        now: Instant,
    ) -> Option<PreAuthSlot> {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pending.len() >= cap {
            let (_, (accepted, _)) = pending.first_key_value()?;
            if now.saturating_duration_since(*accepted) <= grace {
                return None;
            }
            if let Some((_, (_, closed))) = pending.pop_first() {
                closed.cancel();
            }
        }
        pending.insert(conn.sequence, (now, conn.closed.clone()));
        Some(PreAuthSlot {
            budget: self.clone(),
            sequence: conn.sequence,
        })
    }
}

impl Drop for PreAuthSlot {
    fn drop(&mut self) {
        self.budget
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.sequence);
    }
}

const ACCEPT_RATE_PERIOD: Duration = Duration::from_secs(10);

/// At capacity the least recently seen IP gives up its bucket, so a full table never refuses
/// peers it has not seen yet.
#[derive(Default)]
struct AcceptRateLimiter {
    by_ip: HashMap<IpAddr, LoginTokenBucket>,
    oldest: BTreeSet<(Instant, IpAddr)>,
}

impl AcceptRateLimiter {
    fn try_accept(&mut self, ip: IpAddr, burst: u32, now: Instant, max_tracked: usize) -> bool {
        if burst == 0 || ip.is_loopback() {
            return true;
        }
        if let Some(bucket) = self.by_ip.get_mut(&ip) {
            self.oldest.remove(&(bucket.last, ip));
            let accepted = bucket.try_take(now);
            self.oldest.insert((now, ip));
            return accepted;
        }
        while self.by_ip.len() >= max_tracked.max(1) {
            let Some((_, oldest_ip)) = self.oldest.pop_first() else {
                self.by_ip.clear();
                break;
            };
            self.by_ip.remove(&oldest_ip);
        }
        let capacity = f64::from(burst);
        let mut bucket =
            LoginTokenBucket::new(capacity / ACCEPT_RATE_PERIOD.as_secs_f64(), capacity, now);
        let accepted = bucket.try_take(now);
        self.by_ip.insert(ip, bucket);
        self.oldest.insert((now, ip));
        accepted
    }
}

/// Simple token bucket for per-connection inbound login frame rate limiting.
struct LoginTokenBucket {
    rate: f64,
    capacity: f64,
    tokens: f64,
    last: tokio::time::Instant,
}

impl LoginTokenBucket {
    fn new(rate: f64, capacity: f64, now: tokio::time::Instant) -> Self {
        Self {
            rate,
            capacity,
            tokens: capacity,
            last: now,
        }
    }

    fn try_take(&mut self, now: tokio::time::Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.last).as_secs_f64();
        self.last = now;
        self.tokens = (self.tokens + elapsed * self.rate).min(self.capacity);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

fn should_warn_about_cap(last: &mut Option<Instant>, interval: Duration, now: Instant) -> bool {
    if interval.is_zero() || last.is_some_and(|last| now - last < interval) {
        return false;
    }
    *last = Some(now);
    true
}

#[derive(Default)]
struct LoginAdmission {
    pre_auth: ConnectionIpLimiter,
    total_ip: ConnectionIpLimiter,
    budget: Arc<PreAuthBudget>,
    accept_rate: Mutex<AcceptRateLimiter>,
}

struct IpPermits {
    pre_auth: ConnectionIpGuard,
    total_ip: Option<ConnectionIpGuard>,
}

impl LoginAdmission {
    fn admit_ip(
        &self,
        addr: SocketAddr,
        security: &SecurityOptions,
        proxy_enabled: bool,
    ) -> Option<IpPermits> {
        let ip = addr.ip().to_canonical();
        let limit_ip = ip_key(ip);
        let max_buckets = match security.max_tracked_accept_ips {
            0 => DEFAULT_MAX_TRACKED_ACCEPT_IPS,
            configured => configured,
        } as usize;
        if !self
            .accept_rate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .try_accept(
                limit_ip,
                security.max_connections_per_ip_per_10s,
                Instant::now(),
                max_buckets,
            )
        {
            return None;
        }
        let total_ip = if ip.is_loopback() || security.max_connections_per_ip == 0 {
            None
        } else {
            Some(
                self.total_ip
                    .acquire(limit_ip, security.max_connections_per_ip)?,
            )
        };
        let ip_cap = if proxy_enabled && ip.is_loopback() {
            0
        } else {
            security.max_unauthenticated_per_ip
        };
        let Some(pre_auth) = self.pre_auth.acquire(limit_ip, ip_cap) else {
            tracing::debug!(
                "Dropping login connection from {ip}: too many unauthenticated connections (cap {ip_cap})"
            );
            return None;
        };
        Some(IpPermits { pre_auth, total_ip })
    }

    fn reserve(
        &self,
        conn: &LoginConnection,
        security: &SecurityOptions,
        accepted_at: Instant,
    ) -> bool {
        let limit = security.max_unauthenticated_total as usize;
        if limit == 0 {
            return true;
        }
        let grace = Duration::from_secs(security.unauthenticated_eviction_grace_seconds.into());
        let Some(slot) = self.budget.acquire(conn, limit, grace, accepted_at) else {
            return false;
        };
        *conn
            .pre_auth_slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(slot);
        true
    }
}

/// Accepts client connections until `shutdown` is cancelled.
pub async fn run(server: Arc<LoginServer>, listener: TcpListener, shutdown: CancellationToken) {
    let admission = Arc::new(LoginAdmission::default());
    let mut last_cap_warning: Option<Instant> = None;
    let security = &server.config.security;
    let proxy = server.config.network.proxy_protocol.as_ref();
    let warning_interval = Duration::from_secs(security.global_cap_warning_interval_seconds.into());
    let total_cap = security.max_total_connections as usize;
    let total_permits = (total_cap > 0).then(|| Arc::new(Semaphore::new(total_cap)));
    loop {
        tokio::select! {
            _ = shutdown.cancelled() => break,
            accepted = listener.accept() => match accepted {
                Ok((mut stream, addr)) => {
                    let peer = ClientPeer::direct(addr, Instant::now());
                    let mut ip_permits = if proxy.is_some_and(|p| p.trusts(addr.ip())) {
                        None
                    } else {
                        let Some(permits) = admission.admit_ip(addr, security, proxy.is_some()) else {
                            continue;
                        };
                        Some(permits)
                    };
                    let total_permit = match &total_permits {
                        Some(sem) => match sem.clone().try_acquire_owned() {
                            Ok(permit) => Some(permit),
                            Err(_) => {
                                if should_warn_about_cap(&mut last_cap_warning, warning_interval, peer.accepted_at) {
                                    tracing::warn!("Global login connection cap ({total_cap}) reached");
                                }
                                continue;
                            }
                        },
                        None => None,
                    };
                    let (tx, rx) = mpsc::unbounded_channel();
                    let local_ip = stream.local_addr().ok().map(|l| l.ip().to_canonical());
                    let mut conn = match LoginConnection::create(
                        &server.connection_ids, local_ip, addr.ip().to_canonical(), tx, server.config.login,
                    ) {
                        Ok(conn) => conn,
                        Err(e) => {
                            tracing::debug!("Error on connection from {addr}: {e}");
                            continue;
                        }
                    };
                    if !admission.reserve(&conn, security, peer.accepted_at) {
                        continue;
                    }
                    let admission = admission.clone();
                    let server = server.clone();
                    let shutdown = shutdown.clone();
                    tokio::spawn(async move {
                        let _total_permit = total_permit;
                        let mut peer = peer;
                        if let Some(proxy) = &server.config.network.proxy_protocol {
                            let security = &server.config.security;
                            let timeout = (security.pre_auth_timeout_seconds > 0)
                                .then(|| Duration::from_secs(security.pre_auth_timeout_seconds.into()));
                            peer = tokio::select! {
                                biased;
                                () = shutdown.cancelled() => return,
                                () = conn.closed.cancelled() => return,
                                result = proxy.resolve(&mut stream, peer, timeout) => match result {
                                    Ok(Some(peer)) => peer,
                                    Ok(None) => return,
                                    Err(e) => {
                                        tracing::debug!("Closing login connection from {addr}: {e}");
                                        return;
                                    }
                                }
                            };
                            if ip_permits.is_none() {
                                ip_permits = admission.admit_ip(peer.addr, security, true);
                            }
                            conn.ip = peer.addr.ip().to_canonical();
                            conn.is_locally_connected = local_ip == Some(conn.ip);
                        }
                        if let Some(IpPermits { pre_auth, total_ip: _total_ip }) = ip_permits {
                            handle_connection(server, stream, Arc::new(conn), rx, shutdown, pre_auth, peer).await;
                        }
                    });
                }
                Err(e) => {
                    tracing::error!("Login listener accept error: {}", e);
                    if !matches!(
                        e.kind(),
                        std::io::ErrorKind::ConnectionReset
                            | std::io::ErrorKind::ConnectionAborted
                            | std::io::ErrorKind::Interrupted
                    ) {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                }
            }
        }
    }
}

async fn handle_connection(
    server: Arc<LoginServer>,
    stream: TcpStream,
    conn: Arc<LoginConnection>,
    mut rx: mpsc::UnboundedReceiver<Vec<u8>>,
    shutdown: CancellationToken,
    pre_auth_guard: ConnectionIpGuard,
    peer: ClientPeer,
) {
    let _ = stream.set_nodelay(true);
    tracing::debug!(
        "Connection from {} established, connection ID: {}",
        conn.ip(),
        conn.id()
    );

    let max_frame = match server.config.security.max_frame_bytes {
        0 => usize::from(u16::MAX),
        n => usize::from(n),
    };
    let (read_half, write_half) = stream.into_split();
    let read = Cursor::new(peer.prefix).chain(read_half);
    let mut reader = FramedRead::new(read, BoundedFrameCodec::new(max_frame));
    let mut writer = FramedWrite::new(write_half, FrameCodec);

    let closed = conn.closed.clone();
    let outbox_bytes = conn.outbox_bytes.clone();
    let mut writer_task = tokio::spawn({
        let closed = closed.clone();
        async move {
            loop {
                tokio::select! {
                    msg = rx.recv() => match msg {
                        Some(payload) => {
                            outbox_bytes.fetch_sub(payload.len(), Ordering::Relaxed);
                            match tokio::time::timeout(LOGIN_WRITE_STALL_TIMEOUT, writer.send(payload)).await {
                                Ok(Ok(())) => {}
                                Ok(Err(e)) => {
                                    tracing::debug!("login write error: {}", e);
                                    closed.cancel();
                                    break;
                                }
                                Err(_) => {
                                    tracing::debug!("login write stalled past {}s, closing", LOGIN_WRITE_STALL_TIMEOUT.as_secs());
                                    closed.cancel();
                                    break;
                                }
                            }
                        }
                        None => break,
                    },
                    _ = closed.cancelled() => {
                        // Flush whatever was queued before the close (e.g. a final denial), bounded by timeout.
                        let _ = tokio::time::timeout(Duration::from_secs(3), async {
                            while let Ok(payload) = rx.try_recv() {
                                outbox_bytes.fetch_sub(payload.len(), Ordering::Relaxed);
                                if writer.send(payload).await.is_err() {
                                    break;
                                }
                            }
                        }).await;
                        break;
                    }
                }
            }
        }
    });

    match server.connections.add(conn.clone()) {
        Ok(()) => {
            dispatch_messages(
                &server,
                &conn,
                &mut reader,
                &shutdown,
                Some(pre_auth_guard),
                peer.accepted_at,
            )
            .await
        }
        Err(e) => tracing::debug!("Error on connection from {}: {}", conn.ip(), e),
    }

    // Shutdown
    conn.shutdown();
    conn.pre_auth_slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    tracing::debug!(
        "LoginConnection {} from {} disconnected",
        conn.id(),
        conn.ip()
    );
    server.connections.remove(conn.id());
    // Entries die with their connection (the queue position updates reach the others).
    server.games.connection_closed(conn.id());
    if tokio::time::timeout(Duration::from_secs(5), &mut writer_task)
        .await
        .is_err()
    {
        writer_task.abort();
    }
    // DisposeAsync: notify the session; the id lease is returned when the last Arc drops.
    conn.disconnect().await;
}

async fn dispatch_messages(
    server: &Arc<LoginServer>,
    conn: &Arc<LoginConnection>,
    reader: &mut FramedRead<impl AsyncRead + Unpin, BoundedFrameCodec>,
    shutdown: &CancellationToken,
    mut pre_auth_guard: Option<ConnectionIpGuard>,
    accepted_at: Instant,
) {
    // The pre-auth deadline is independent of inbound activity. Only fully authenticated
    // sessions outside a world admission are subject to the idle timer.
    let pre_auth_timeout =
        Duration::from_secs(server.config.security.pre_auth_timeout_seconds.into());
    let mut pre_auth_pending = !pre_auth_timeout.is_zero();
    let factor_timeout =
        Duration::from_secs(server.config.security.second_factor_timeout_seconds.into());
    let mut factor_deadline_started = false;
    let pre_auth_deadline = tokio::time::sleep_until(accepted_at + pre_auth_timeout);
    tokio::pin!(pre_auth_deadline);
    let idle_timeout = Duration::from_secs(
        server
            .config
            .security
            .authenticated_idle_timeout_seconds
            .into(),
    );
    let mut last_frame = Instant::now();

    let max_fps = server.config.security.max_frames_per_second;
    let mut bucket = (max_fps > 0).then(|| {
        let rate = f64::from(max_fps);
        LoginTokenBucket::new(rate, (rate * 2.0).max(16.0), tokio::time::Instant::now())
    });
    let max_unknown = server.config.security.max_unknown_packets;
    let mut bad_packets = 0u32;

    loop {
        if pre_auth_guard.is_some()
            && !matches!(
                conn.state(),
                LoginState::Connected | LoginState::Authenticating
            )
        {
            pre_auth_guard = None;
            pre_auth_pending = false;
        }
        let frame = tokio::select! {
            biased;
            _ = conn.closed.cancelled() => break,
            _ = shutdown.cancelled() => break,
            () = conn.idle_resumed.notified() => {
                last_frame = Instant::now();
                continue;
            }
            () = &mut pre_auth_deadline, if pre_auth_pending => {
                if matches!(conn.state(), LoginState::Connected | LoginState::Authenticating) {
                    tracing::debug!(
                        "LoginConnection {} from {} did not authenticate within {} s, closing",
                        conn.id(),
                        conn.ip(),
                        pre_auth_timeout.as_secs()
                    );
                    break;
                }
                pre_auth_guard = None;
                pre_auth_pending = false;
                continue;
            }
            () = tokio::time::sleep_until(last_frame + idle_timeout),
                if !idle_timeout.is_zero() && conn.state() == LoginState::Authenticated =>
            {
                tracing::debug!("LoginConnection {} reached its authenticated idle timeout", conn.id());
                break;
            }
            frame = reader.next() => frame,
        };
        let payload = match frame {
            Some(Ok(p)) => p,
            // Client disconnected or sent oversized frame - log at debug, not error.
            Some(Err(e)) => {
                tracing::debug!("LoginConnection {} read error: {}", conn.id(), e);
                break;
            }
            None => break,
        };
        last_frame = Instant::now();
        if let Some(bucket) = bucket.as_mut() {
            if !bucket.try_take(tokio::time::Instant::now()) {
                tracing::debug!(
                    "LoginConnection {} from {} exceeded {} frames/s, closing",
                    conn.id(),
                    conn.ip(),
                    max_fps
                );
                break;
            }
        }
        let (opcode, mut stream) = match split_opcode(payload) {
            Ok(v) => v,
            Err(e) => {
                // C#: slicing a negative data length throws and ends the connection.
                tracing::debug!(
                    "Message dispatch error on login connection {} from {}: {}",
                    conn.id(),
                    conn.ip(),
                    e
                );
                break;
            }
        };
        match C2lPacket::decode(opcode, &mut stream) {
            Ok(Some(packet)) if conn.pre_auth_packet_rejected(&packet) => {
                bad_packets = bad_packets.saturating_add(1);
                tracing::debug!(
                    "Packet 0x{opcode:02x} in {:?} before login ({bad_packets}/{max_unknown})",
                    conn.state()
                );
                if max_unknown > 0 && bad_packets >= max_unknown {
                    break;
                }
            }
            Ok(Some(packet)) => {
                // Dispatch the packet sequentially
                let dispatch = handlers::handle_c2l(server, conn, packet);
                let result = if pre_auth_guard.is_some() {
                    tokio::select! {
                        biased;
                        _ = conn.closed.cancelled() => break,
                        _ = shutdown.cancelled() => break,
                        () = &mut pre_auth_deadline, if pre_auth_pending => {
                            tracing::debug!("LoginConnection {} reached its pre-auth deadline", conn.id());
                            break;
                        }
                        result = dispatch => result,
                    }
                } else {
                    dispatch.await
                };
                if let Err(e) = result {
                    tracing::debug!("Error on packet dispatch {}: {:#}", opcode, e);
                }
                if pre_auth_pending && !factor_deadline_started && conn.awaits_second_factor() {
                    factor_deadline_started = true;
                    let deadline = pre_auth_deadline
                        .deadline()
                        .max(Instant::now() + factor_timeout);
                    pre_auth_deadline.as_mut().reset(deadline);
                }
                if pre_auth_guard.is_some()
                    && !matches!(
                        conn.state(),
                        LoginState::Connected | LoginState::Authenticating
                    )
                {
                    pre_auth_guard = None;
                    pre_auth_pending = false;
                }
            }
            Ok(None) => {
                bad_packets = bad_packets.saturating_add(1);
                tracing::debug!(
                    "Unknown packet 0x{:02x} from {} ({}/{}):\n{}",
                    opcode,
                    conn.ip(),
                    bad_packets,
                    max_unknown,
                    dump_unread(&stream)
                );
                if max_unknown > 0 && bad_packets >= max_unknown {
                    break;
                }
            }
            Err(e) => {
                bad_packets = bad_packets.saturating_add(1);
                tracing::debug!(
                    "Malformed login packet 0x{:02x} from {} ({}/{}): {}",
                    opcode,
                    conn.ip(),
                    bad_packets,
                    max_unknown,
                    e
                );
                if max_unknown > 0 && bad_packets >= max_unknown {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
