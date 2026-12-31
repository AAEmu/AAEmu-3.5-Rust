//! Internal network: game server connections (`InternalNetwork`, `InternalProtocolHandler`,
//! `InternalConnection`, `InternalConnectionTable`).

use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aaemu_commons::net::FrameCodec;
use dashmap::DashMap;
use futures::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Semaphore};
use tokio_util::codec::{FramedRead, FramedWrite};
use tokio_util::sync::CancellationToken;

use crate::handlers;
use crate::models::GameServerId;
use crate::packets::g2l::G2lPacket;
use crate::packets::{dump_unread, split_opcode, OutgoingPacket};
use crate::server::LoginServer;

static NEXT_SESSION_ID: AtomicU32 = AtomicU32::new(1);

/// A connection from a game server.
#[derive(Debug)]
pub struct InternalConnection {
    /// Session id (unique per connection).
    pub id: u32,
    pub ip: IpAddr,
    tx: mpsc::UnboundedSender<Vec<u8>>,
    /// The registered game server (`InternalConnection.GameServer` and the `gsId` session
    /// attribute in C#).
    game_server: Mutex<Option<GameServerId>>,
    /// Never set by the C# code; kept for parity.
    pub block: AtomicBool,
    /// Set by a failed registration: no further packet is handled, only the delayed error
    /// reply is sent, then the connection closes.
    poisoned: AtomicBool,
    closed: CancellationToken,
}

impl InternalConnection {
    pub fn new(ip: IpAddr, tx: mpsc::UnboundedSender<Vec<u8>>) -> Self {
        Self {
            id: NEXT_SESSION_ID.fetch_add(1, Ordering::Relaxed),
            ip,
            tx,
            game_server: Mutex::new(None),
            block: AtomicBool::new(false),
            poisoned: AtomicBool::new(false),
            closed: CancellationToken::new(),
        }
    }

    /// Rejects every later packet on this connection (a wrong registration secret poisons it).
    pub fn poison(&self) {
        self.poisoned.store(true, Ordering::Relaxed);
    }

    pub fn is_poisoned(&self) -> bool {
        self.poisoned.load(Ordering::Relaxed)
    }

    pub fn game_server(&self) -> Option<GameServerId> {
        *self
            .game_server
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn set_game_server(&self, gs_id: GameServerId) {
        *self
            .game_server
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(gs_id);
    }

    pub fn send_packet<P: OutgoingPacket>(&self, packet: &P) {
        if self.block.load(Ordering::Relaxed) {
            return;
        }
        match packet.encode_payload() {
            Ok(payload) => {
                let _ = self.tx.send(payload);
            }
            Err(e) => tracing::error!("Failed to encode internal packet 0x{:x}: {}", P::OPCODE, e),
        }
    }

    pub fn close(&self) {
        self.closed.cancel();
    }
}

/// `InternalConnectionTable`.
#[derive(Debug, Default)]
pub struct InternalConnectionTable {
    connections: DashMap<u32, Arc<InternalConnection>>,
}

impl InternalConnectionTable {
    pub fn add(&self, con: Arc<InternalConnection>) {
        self.connections.entry(con.id).or_insert(con);
    }

    pub fn get(&self, id: u32) -> Option<Arc<InternalConnection>> {
        self.connections.get(&id).map(|c| c.clone())
    }

    pub fn remove(&self, id: u32) -> Option<Arc<InternalConnection>> {
        self.connections.remove(&id).map(|(_, c)| c)
    }
}

/// Binds the internal listener. `*` binds all IPv4 interfaces (the C# server uses a dual-mode
/// IPv6 socket).
pub async fn bind(host: &str, port: u16) -> std::io::Result<TcpListener> {
    let addr: SocketAddr = if host == "*" {
        SocketAddr::from(([0, 0, 0, 0], port))
    } else {
        let ip: IpAddr = host
            .parse()
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
        SocketAddr::new(ip, port)
    };
    TcpListener::bind(addr).await
}

/// Same-machine game servers never compete with remote peers for a connection slot.
fn counts_against_cap(ip: IpAddr) -> bool {
    !ip.to_canonical().is_loopback()
}

/// Accepts game server connections until `shutdown` is cancelled.
pub async fn run(server: Arc<LoginServer>, listener: TcpListener, shutdown: CancellationToken) {
    tracing::info!("InternalNetwork started");
    let cap = server.config.internal_network.max_connections as usize;
    let slots = (cap > 0).then(|| Arc::new(Semaphore::new(cap)));
    loop {
        tokio::select! {
            _ = shutdown.cancelled() => break,
            accepted = listener.accept() => match accepted {
                Ok((stream, addr)) => {
                    let permit = match &slots {
                        Some(slots) if counts_against_cap(addr.ip()) => {
                            let Ok(permit) = slots.clone().try_acquire_owned() else { continue };
                            Some(permit)
                        }
                        _ => None,
                    };
                    let server = server.clone();
                    let shutdown = shutdown.clone();
                    tokio::spawn(async move {
                        let _permit = permit;
                        handle_connection(server, stream, addr, shutdown).await;
                    });
                }
                Err(e) => {
                    tracing::error!("InternalNetwork accept error: {}", e);
                    if !matches!(
                        e.kind(),
                        std::io::ErrorKind::ConnectionReset
                            | std::io::ErrorKind::ConnectionAborted
                            | std::io::ErrorKind::Interrupted
                    ) {
                        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    }
                }
            }
        }
    }
    tracing::info!("InternalNetwork stopped");
}

async fn handle_connection(
    server: Arc<LoginServer>,
    stream: TcpStream,
    addr: SocketAddr,
    shutdown: CancellationToken,
) {
    let _ = stream.set_nodelay(true);
    let (read_half, write_half) = stream.into_split();
    let mut reader = FramedRead::new(read_half, FrameCodec);
    let mut writer = FramedWrite::new(write_half, FrameCodec);
    let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();

    let connection = Arc::new(InternalConnection::new(addr.ip(), tx));
    tracing::debug!(
        "GameServer from {} connected, session id: {}",
        addr.ip(),
        connection.id
    );
    server.internal_connections.add(connection.clone());

    let closed = connection.closed.clone();
    let writer_task = tokio::spawn({
        let closed = closed.clone();
        async move {
            loop {
                tokio::select! {
                    _ = closed.cancelled() => break,
                    msg = rx.recv() => match msg {
                        Some(payload) => {
                            if let Err(e) = writer.send(payload).await {
                                tracing::debug!("internal write error: {}", e);
                                closed.cancel();
                                break;
                            }
                        }
                        None => break,
                    }
                }
            }
        }
    });

    let register_timeout = Duration::from_secs(
        server
            .config
            .internal_network
            .registration_timeout_seconds
            .into(),
    );
    let register_deadline = tokio::time::sleep(register_timeout);
    tokio::pin!(register_deadline);
    loop {
        let frame = tokio::select! {
            biased;
            _ = closed.cancelled() => break,
            _ = shutdown.cancelled() => break,
            () = &mut register_deadline,
                if !register_timeout.is_zero() && connection.game_server().is_none() =>
            {
                tracing::debug!("Game server registration from {} timed out", addr.ip());
                break;
            }
            frame = reader.next() => frame,
        };
        let payload = match frame {
            Some(Ok(p)) => p,
            Some(Err(e)) => {
                tracing::debug!("internal read error from {}: {}", addr.ip(), e);
                break;
            }
            None => break,
        };
        let (opcode, mut stream) = match split_opcode(payload) {
            Ok(v) => v,
            Err(e) => {
                tracing::debug!("Error on packet dispatch from {}: {}", addr.ip(), e);
                continue;
            }
        };
        match G2lPacket::decode(opcode, &mut stream) {
            Ok(Some(packet)) => {
                if let Err(e) = handlers::handle_g2l(&server, &connection, packet).await {
                    tracing::debug!("Error on packet dispatch {}: {:#}", opcode, e);
                }
            }
            Ok(None) => {
                tracing::debug!(
                    "Unknown packet 0x{:02x} from {}:\n{}",
                    opcode,
                    addr.ip(),
                    dump_unread(&stream)
                );
            }
            Err(e) => tracing::debug!("Error on packet dispatch {}: {}", opcode, e),
        }
    }

    closed.cancel();
    let _ = writer_task.await;
    tracing::debug!("GameServer from {} disconnected", addr.ip());
    if let Some(gs_id) = connection.game_server() {
        server.games.remove(gs_id, &connection);
    }
    server.internal_connections.remove(connection.id);
}

#[cfg(test)]
mod cap_tests {
    use super::counts_against_cap;

    #[test]
    fn only_remote_peers_take_a_connection_slot() {
        for local in ["127.0.0.1", "::1", "::ffff:127.0.0.1"] {
            assert!(!counts_against_cap(local.parse().unwrap()), "{local}");
        }
        for remote in ["10.0.0.5", "203.0.113.9", "2001:db8::1"] {
            assert!(counts_against_cap(remote.parse().unwrap()), "{remote}");
        }
    }
}
