//! `StreamNetwork.Start` + the per-session parts of `StreamProtocolHandler`
//! (`OnConnect` / `OnReceive` / `OnDisconnect`).

use std::io::Cursor;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use aaemu_commons::net::{BoundedFrameCodec, FrameCodec};
use aaemu_commons::proxy_protocol::ClientPeer;
use futures::{SinkExt, StreamExt};
use tokio::io::AsyncReadExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_util::codec::{FramedRead, FramedWrite};

use crate::net::admission::{pre_auth_frame_limit, AdmittedClient, ClientAdmission, PreAuthSlot};
use crate::net::listener::{pre_auth_wait, PreAuthGuard, TokenBucket};
use crate::server::GameServer;
use crate::stream::connection::{StreamCommand, StreamConnection};
use crate::stream::protocol::handle_frame;

/// Maximum frames fed into the stream socket buffer before flushing.
const STREAM_WRITE_BATCH: usize = 64;
/// Maximum time a stream socket write may stall before closing the connection.
const STREAM_WRITE_STALL_TIMEOUT: Duration = Duration::from_secs(20);

/// Binds `StreamNetwork.Host:Port` (`"*"` = any) and serves connections until the task is
/// dropped.
pub async fn run(server: Arc<GameServer>) -> std::io::Result<()> {
    let cfg = &server.config.stream_network;
    let host = if cfg.host == "*" {
        "0.0.0.0"
    } else {
        cfg.host.as_str()
    };
    let listener = TcpListener::bind((host, cfg.port)).await?;
    tracing::info!("StreamNetwork started on {}", listener.local_addr()?);
    serve_listener(server, listener).await
}

/// Accept loop on an already bound listener.
pub async fn serve_listener(server: Arc<GameServer>, listener: TcpListener) -> std::io::Result<()> {
    let timeout = configured_join_timeout(&server);
    serve_listener_with_timeout(server, listener, timeout).await
}

/// Accept loop with an explicit join timeout.
#[cfg(test)]
pub async fn serve_listener_with(
    server: Arc<GameServer>,
    listener: TcpListener,
    join_timeout: Duration,
) -> std::io::Result<()> {
    serve_listener_with_timeout(server, listener, Some(join_timeout)).await
}

fn configured_join_timeout(server: &GameServer) -> Option<Duration> {
    let seconds = server.config.stream_network.pre_auth_timeout_seconds;
    (seconds > 0).then(|| Duration::from_secs(seconds.into()))
}

async fn serve_listener_with_timeout(
    server: Arc<GameServer>,
    listener: TcpListener,
    join_timeout: Option<Duration>,
) -> std::io::Result<()> {
    let admission = Arc::new(ClientAdmission::new(
        server.config.network.max_total_connections,
    ));
    loop {
        let (mut socket, addr) = match listener.accept().await {
            Ok(pair) => pair,
            Err(e) => {
                // Transient accept errors must never crash the stream listener.
                if !matches!(
                    e.kind(),
                    std::io::ErrorKind::ConnectionReset
                        | std::io::ErrorKind::ConnectionAborted
                        | std::io::ErrorKind::Interrupted
                ) {
                    tracing::error!("StreamNetwork accept error: {e}");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                continue;
            }
        };
        let peer = ClientPeer::direct(addr, tokio::time::Instant::now());
        let config = server.config.get();
        let ip_cap = config.network.max_unauthenticated_per_ip;
        let cfg = &config.stream_network;
        let Some(client) = admission.accept(peer, cfg, ip_cap) else {
            continue;
        };
        let admission = admission.clone();
        let server = server.clone();
        tokio::spawn(async move {
            let Some(AdmittedClient {
                peer,
                ip_permit,
                pre_auth_slot,
                total_permit: _total_permit,
            }) = admission
                .resolve(&mut socket, cfg, ip_cap, client, join_timeout)
                .await
            else {
                return;
            };
            serve_with(
                server,
                socket,
                peer,
                join_timeout,
                ip_permit,
                Some(pre_auth_slot),
            )
            .await;
        });
    }
}

/// Drives one stream connection: a reader/dispatcher loop owning the [`StreamConnection`] plus
/// a writer task fed by a byte-bounded mpsc channel.
pub async fn serve(server: Arc<GameServer>, socket: TcpStream, peer: SocketAddr) {
    let timeout = configured_join_timeout(&server);
    let peer = ClientPeer::direct(peer, tokio::time::Instant::now());
    serve_with(server, socket, peer, timeout, None, None).await
}

async fn serve_with(
    server: Arc<GameServer>,
    socket: TcpStream,
    client: ClientPeer,
    join_timeout: Option<Duration>,
    mut pre_auth: Option<PreAuthGuard>,
    mut slot: Option<PreAuthSlot>,
) {
    let ClientPeer {
        addr: peer,
        prefix,
        accepted_at,
    } = client;
    let id = server.next_connection_id();
    tracing::debug!(
        "Stream connect from {} established, session id: {id}",
        peer.ip()
    );
    let _ = socket.set_nodelay(true);
    let (rd, wr) = socket.into_split();
    let cfg = &server.config.stream_network;
    let max_frame_len = pre_auth_frame_limit(cfg.max_unauthenticated_frame_length);
    let read = Cursor::new(prefix).chain(rd);
    let mut reader = FramedRead::new(read, BoundedFrameCodec::new(max_frame_len));

    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Vec<u8>>();
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<StreamCommand>();
    let (mut conn, handle) = StreamConnection::new(id, peer, out_tx, cmd_tx.clone());
    let outbox_bytes = conn.outbox_bytes();
    let revoked = handle.revoked.clone();
    // Set by `SendAndAbort`: the writer flushes the queued frames, then drops the socket with
    // `SO_LINGER 0` (TCP RST, `Session.Abort`) instead of the usual FIN.
    let abort_after_flush = Arc::new(AtomicBool::new(false));
    let writer_abort = abort_after_flush.clone();

    let mut writer = tokio::spawn(async move {
        let mut sink = FramedWrite::new(wr, FrameCodec);
        while let Some(first) = out_rx.recv().await {
            let mut batch = Vec::with_capacity(STREAM_WRITE_BATCH.min(16));
            outbox_bytes.fetch_sub(first.len(), Ordering::Relaxed);
            batch.push(first);
            while batch.len() < STREAM_WRITE_BATCH {
                match out_rx.try_recv() {
                    Ok(frame) => {
                        outbox_bytes.fetch_sub(frame.len(), Ordering::Relaxed);
                        batch.push(frame);
                    }
                    Err(_) => break,
                }
            }
            let write_res = tokio::time::timeout(STREAM_WRITE_STALL_TIMEOUT, async {
                for frame in batch {
                    SinkExt::<Vec<u8>>::feed(&mut sink, frame).await?;
                }
                SinkExt::<Vec<u8>>::flush(&mut sink).await
            })
            .await;
            match write_res {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    tracing::debug!("stream write to session {id} failed: {e}");
                    let _ = cmd_tx.send(StreamCommand::Close);
                    break;
                }
                Err(_) => {
                    tracing::warn!(
                        "stream session {id} write stalled for {} s, closing",
                        STREAM_WRITE_STALL_TIMEOUT.as_secs()
                    );
                    let _ = cmd_tx.send(StreamCommand::Close);
                    break;
                }
            }
        }
        if writer_abort.load(Ordering::Acquire) {
            // `set_linger` is deprecated for the blocking drop a non-zero linger can cause;
            // `Some(Duration::ZERO)` closes immediately and turns the final close into RST.
            #[allow(deprecated)]
            if let Err(e) = sink.get_ref().as_ref().set_linger(Some(Duration::ZERO)) {
                tracing::debug!("stream session {id}: set SO_LINGER 0 failed: {e}");
            }
            // `forget` skips the write-half FIN: the last read half owner closes the socket and
            // the zero linger turns that close into RST.
            sink.into_inner().forget();
        }
    });

    server.streams.connections.add(handle);

    let mut join_deadline = join_timeout.map(|timeout| accepted_at + timeout);
    let max_fps = cfg.max_joined_frames_per_second;
    let mut bucket: Option<TokenBucket> = None;

    while !conn.is_closing() {
        tokio::select! {
            () = revoked.cancelled() => break,
            () = PreAuthSlot::evicted(slot.as_ref()) => break,
            () = pre_auth_wait(join_deadline) => {
                tracing::debug!(
                    "stream session {id}: no CTJoin from {} within {} s, closing",
                    peer.ip(),
                    join_timeout.map_or(0, |timeout| timeout.as_secs())
                );
                break;
            }
            frame = reader.next() => match frame {
                Some(Ok(payload)) => {
                    if revoked.is_cancelled()
                        || slot.as_mut().is_some_and(|slot| !slot.begin_authentication())
                    {
                        break;
                    }
                    if let Some(bucket) = bucket.as_mut() {
                        if !bucket.try_take(tokio::time::Instant::now()) {
                            tracing::debug!(
                                "stream session {id}: exceeded {} frames/s from {}, closing",
                                max_fps,
                                peer.ip()
                            );
                            break;
                        }
                    }
                    let was_joined = conn.is_joined();
                    if let Err(e) = handle_frame(&server, &mut conn, &payload).await {
                        // StreamProtocolHandler.OnReceive catch-all: connection?.Shutdown()
                        tracing::debug!("stream session {id} from {}: {e}", peer.ip());
                        break;
                    }
                    if !was_joined && conn.is_joined() {
                        join_deadline = None;
                        pre_auth = None;
                        slot = None;
                        reader.decoder_mut().set_max_frame_len(usize::from(u16::MAX));
                        bucket = joined_bucket(max_fps, tokio::time::Instant::now());
                    }
                }
                Some(Err(e)) => {
                    tracing::debug!("stream session {id}: read error: {e}");
                    break;
                }
                None => break,
            },
            cmd = cmd_rx.recv() => match cmd {
                Some(StreamCommand::Send(packet)) => conn.send(packet.as_ref()),
                Some(StreamCommand::SendAndAbort(packet)) => {
                    conn.send(packet.as_ref());
                    abort_after_flush.store(true, Ordering::Release);
                    break;
                }
                Some(StreamCommand::Close) | None => break,
            },
        }
    }

    drop(slot);
    drop(pre_auth);
    if let Some(ticket) = conn.join_ticket {
        server.streams.stream_disconnected(ticket, id);
    }
    // OnDisconnect: the table entry goes, and so does the connection's pending UCC upload /
    // download state (the C# left it behind for ever).
    server.streams.connections.remove(id);
    server.streams.ucc.drop_connection(id);
    drop(conn); // closes the writer channel; queued frames are flushed first
    if revoked.is_cancelled()
        || tokio::time::timeout(Duration::from_secs(5), &mut writer)
            .await
            .is_err()
    {
        writer.abort();
    }
    tracing::debug!("Stream client from {} disconnected", peer.ip());
}

fn joined_bucket(max_fps: u32, now: tokio::time::Instant) -> Option<TokenBucket> {
    let rate = f64::from(max_fps);
    (max_fps > 0).then(|| TokenBucket::new(rate, rate * 2.0, now))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joined_bucket_allows_double_burst_and_refills() {
        let now = tokio::time::Instant::now();
        let mut bucket = joined_bucket(60, now).unwrap();
        for _ in 0..120 {
            assert!(bucket.try_take(now));
        }
        assert!(!bucket.try_take(now));
        assert!(bucket.try_take(now + Duration::from_millis(17)));
        assert!(joined_bucket(0, now).is_none());
    }
}
