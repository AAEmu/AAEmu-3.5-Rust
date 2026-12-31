//! `StreamConnection` and `StreamConnectionTable` (`Core/Network/Connections`).
//!
//! Like the game connections, each stream connection is driven by one tokio task that owns its
//! [`StreamConnection`] (doodad request table, game-connection link) plus a writer task fed by
//! an mpsc channel. The table keeps a [`StreamConnectionHandle`] per connection.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use dashmap::DashMap;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::stream::packet::{encode, StreamServerPacket};
use crate::stream::world::StreamDoodad;

/// Queued outbound bytes on one stream connection before closing it as a slow reader (4 MiB).
pub const MAX_STREAM_OUTBOX_BYTES: usize = 4 * 1024 * 1024;

/// Commands other tasks can send to a stream connection task.
#[derive(Debug)]
pub enum StreamCommand {
    Send(Box<dyn StreamServerPacket>),
    Close,
    /// Send the packet, let the writer flush it, then close the socket with a TCP RST
    /// (`Session.Abort`, `SO_LINGER 0`).
    SendAndAbort(Box<dyn StreamServerPacket>),
}

#[derive(Debug, Clone)]
pub struct StreamConnectionHandle {
    pub id: u32,
    pub ip: SocketAddr,
    tx: mpsc::UnboundedSender<StreamCommand>,
    pub(crate) revoked: CancellationToken,
}

impl StreamConnectionHandle {
    pub fn send(&self, packet: impl StreamServerPacket + 'static) {
        let _ = self.tx.send(StreamCommand::Send(Box::new(packet)));
    }

    /// Queues `packet` as the last frame of this stream, then aborts the connection with RST.
    pub fn send_and_abort(&self, packet: impl StreamServerPacket + 'static) {
        let _ = self.tx.send(StreamCommand::SendAndAbort(Box::new(packet)));
    }

    pub fn close(&self) {
        self.revoked.cancel();
    }
}

/// `StreamConnectionTable`.
#[derive(Debug, Default)]
pub struct StreamConnectionTable {
    connections: DashMap<u32, StreamConnectionHandle>,
}

impl StreamConnectionTable {
    pub fn add(&self, handle: StreamConnectionHandle) {
        // ConcurrentDictionary.TryAdd: an existing id is kept.
        self.connections.entry(handle.id).or_insert(handle);
    }

    pub fn get(&self, id: u32) -> Option<StreamConnectionHandle> {
        self.connections.get(&id).map(|h| h.clone())
    }

    pub fn remove(&self, id: u32) -> Option<StreamConnectionHandle> {
        self.connections.remove(&id).map(|(_, h)| h)
    }

    pub fn connections(&self) -> Vec<StreamConnectionHandle> {
        self.connections.iter().map(|h| h.clone()).collect()
    }

    pub fn len(&self) -> usize {
        self.connections.len()
    }

    pub fn is_empty(&self) -> bool {
        self.connections.is_empty()
    }
}

/// Cell requests one stream connection keeps alive at once; the oldest is dropped beyond that
/// (Rust addition, the C# table grew without bound).
pub const MAX_LIVE_CELL_REQUESTS: usize = 32;

/// `StreamConnection`.
pub struct StreamConnection {
    pub id: u32,
    pub ip: SocketAddr,
    /// `GameConnection` (by id), set by a successful `CTJoinPacket`.
    pub game_connection_id: Option<u32>,
    request_id: i32,
    requests: HashMap<i32, Arc<[StreamDoodad]>>,
    pub(crate) join_ticket: Option<u32>,
    bad_packets: u32,
    handle: StreamConnectionHandle,
    writer: mpsc::UnboundedSender<Vec<u8>>,
    outbox_bytes: Arc<AtomicUsize>,
    closing: bool,
}

impl std::fmt::Debug for StreamConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamConnection")
            .field("id", &self.id)
            .field("ip", &self.ip)
            .field("game_connection_id", &self.game_connection_id)
            .field("requests", &self.requests.len())
            .finish_non_exhaustive()
    }
}

impl StreamConnection {
    /// `writer` receives encoded frame payloads (`[u16 opcode][body]`); `commands` is the sender
    /// half of the connection task's command channel.
    pub fn new(
        id: u32,
        ip: SocketAddr,
        writer: mpsc::UnboundedSender<Vec<u8>>,
        commands: mpsc::UnboundedSender<StreamCommand>,
    ) -> (Self, StreamConnectionHandle) {
        let handle = StreamConnectionHandle {
            id,
            ip,
            tx: commands,
            revoked: CancellationToken::new(),
        };
        let conn = Self {
            id,
            ip,
            game_connection_id: None,
            request_id: -1,
            requests: HashMap::new(),
            join_ticket: None,
            bad_packets: 0,
            handle: handle.clone(),
            writer,
            outbox_bytes: Arc::new(AtomicUsize::new(0)),
            closing: false,
        };
        (conn, handle)
    }

    pub(crate) fn handle(&self) -> StreamConnectionHandle {
        self.handle.clone()
    }

    pub(crate) fn note_bad_packet(&mut self, limit: u32) {
        if limit != 0 {
            self.bad_packets += 1;
            if self.bad_packets >= limit {
                self.shutdown();
            }
        }
    }

    /// Shared byte counter for the stream writer task to decrement as frames are flushed.
    pub(crate) fn outbox_bytes(&self) -> Arc<AtomicUsize> {
        self.outbox_bytes.clone()
    }

    /// Whether a `CTJoin` has been accepted on this connection (it is linked to a game
    /// connection).
    pub fn is_joined(&self) -> bool {
        self.game_connection_id.is_some()
    }

    /// `GetNextRequestId(doodads)`: ids start at 0.
    pub fn next_request_id(&mut self, doodads: Vec<StreamDoodad>) -> i32 {
        // Rust addition: the client abandons requests without telling the server
        // (`CTCancelCell` does nothing), so the oldest one makes room.
        if self.requests.len() >= MAX_LIVE_CELL_REQUESTS {
            let latest = self.request_id;
            let oldest = self
                .requests
                .keys()
                .copied()
                .max_by_key(|id| latest.wrapping_sub(*id) as u32);
            if let Some(oldest) = oldest {
                self.requests.remove(&oldest);
            }
        }
        self.request_id = self.request_id.wrapping_add(1);
        self.requests.insert(self.request_id, doodads.into());
        self.request_id
    }

    /// Number of live cell requests.
    pub fn request_count(&self) -> usize {
        self.requests.len()
    }

    pub fn request(&self, request_id: i32) -> Option<&Arc<[StreamDoodad]>> {
        self.requests.get(&request_id)
    }

    pub fn remove_request(&mut self, request_id: i32) -> Option<Arc<[StreamDoodad]>> {
        self.requests.remove(&request_id)
    }

    /// `SendPacket(StreamPacket)`.
    pub fn send(&mut self, packet: &dyn StreamServerPacket) {
        let bytes = encode(packet);
        let len = bytes.len();
        tracing::debug!(
            "StreamPacket: S->C type {:03X} {} ({} bytes)",
            packet.opcode(),
            packet.name(),
            len
        );
        tracing::trace!("{:?}", packet);
        let queued = self.outbox_bytes.fetch_add(len, Ordering::Relaxed) + len;
        if queued > MAX_STREAM_OUTBOX_BYTES {
            self.outbox_bytes.fetch_sub(len, Ordering::Relaxed);
            tracing::warn!(
                "stream session {} from {} exceeded {} MiB outbox limit, closing",
                self.id,
                self.ip,
                MAX_STREAM_OUTBOX_BYTES / (1024 * 1024)
            );
            self.closing = true;
            return;
        }
        if self.writer.send(bytes).is_err() {
            self.outbox_bytes.fetch_sub(len, Ordering::Relaxed);
            self.closing = true;
        }
    }

    /// `Shutdown()`.
    pub fn shutdown(&mut self) {
        self.closing = true;
        let _ = self.handle.tx.send(StreamCommand::Close);
    }

    pub fn is_closing(&self) -> bool {
        self.closing || self.handle.revoked.is_cancelled()
    }
}
