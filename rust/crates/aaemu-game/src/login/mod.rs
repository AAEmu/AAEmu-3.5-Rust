//! Login-server link: port of `LoginNetwork`, `LoginProtocolHandler`, `LoginConnection` and the
//! `LoadTask` (game server is the TCP client).

pub mod packets;

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use aaemu_commons::net::FrameCodec;
use futures::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, Semaphore};
use tokio::time::Instant;
use tokio_util::codec::{FramedRead, FramedWrite};

use crate::managers::AddAccountResult;
use crate::packets::g2c::SCReconnectAuthPacket;
use crate::server::GameServer;
use packets::{
    encode, GLGameServerLoadPacket, GLPlayerEnterPacket, GLRegisterGameServerPacket,
    GLRequestInfoPacket, LoginInPacket, LoginOutPacket,
};

/// Delay before reconnecting after the link drops or a connect attempt fails.
/// (C# restarts the client immediately on disconnect and does not retry a failed initial connect.)
pub const RECONNECT_DELAY: Duration = Duration::from_secs(5);
/// `LoadTask` repeat interval.
pub const LOAD_INTERVAL: Duration = Duration::from_secs(60);
const LOAD_REPORT_INTERVAL: Duration = Duration::from_secs(1);
const LINK_DOWN_LOG_INTERVAL: Duration = Duration::from_secs(10);

/// Requests a load report. Send the first update immediately and coalesce subsequent updates
/// within the interval into one trailing report with the latest occupancy.
pub fn report_load(server: &Arc<GameServer>) {
    let mut reports = server
        .login
        .load_reports
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = Instant::now();
    if reports.pending {
        return;
    }
    if let Some(due) = reports
        .last
        .map(|last| last + LOAD_REPORT_INTERVAL)
        .filter(|due| *due > now)
    {
        reports.pending = true;
        let server = server.clone();
        tokio::spawn(async move {
            tokio::time::sleep_until(due).await;
            let mut reports = server
                .login
                .load_reports
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            reports.pending = false;
            reports.last = Some(Instant::now());
            send_load(&server);
        });
    } else {
        reports.last = Some(now);
        send_load(server);
    }
}

fn send_load(server: &GameServer) {
    let (sequence, online) = server.next_occupancy();
    server.login.send(&GLGameServerLoadPacket {
        load: server.load_level(),
        online,
        sequence,
    });
}

#[derive(Debug, Default)]
struct LoadReports {
    pending: bool,
    last: Option<Instant>,
}

/// Sender side of the login link (`LoginNetwork.Instance.GetConnection()`).
#[derive(Debug, Default)]
pub struct LoginLink {
    tx: Mutex<Option<mpsc::UnboundedSender<Vec<u8>>>>,
    load_reports: Mutex<LoadReports>,
    last_down_log: Mutex<Option<Instant>>,
    request_info_running: OnceLock<Arc<Semaphore>>,
    request_info_pending: OnceLock<Arc<Semaphore>>,
}

impl LoginLink {
    /// `LoginConnection.SendPacket`. Returns `false` if the link is down (C# would throw a
    /// NullReferenceException on the null connection).
    pub fn send<P: LoginOutPacket>(&self, packet: &P) -> bool {
        tracing::debug!("LoginPacket: G->L {} {:?}", P::NAME, packet);
        let guard = self
            .tx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match guard.as_ref() {
            Some(tx) => tx.send(encode(packet)).is_ok(),
            None => {
                let now = Instant::now();
                let mut last = self
                    .last_down_log
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if last.is_none_or(|last| {
                    now.saturating_duration_since(last) >= LINK_DOWN_LOG_INTERVAL
                }) {
                    *last = Some(now);
                    tracing::error!("LoginServer link is down; dropping {}", P::NAME);
                }
                false
            }
        }
    }

    fn sender(&self) -> Option<mpsc::UnboundedSender<Vec<u8>>> {
        self.tx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn set(&self, tx: Option<mpsc::UnboundedSender<Vec<u8>>>) {
        *self
            .tx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = tx;
    }

    pub fn is_connected(&self) -> bool {
        self.tx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
    }
}

/// `LoginNetwork.Start` + reconnect loop. Runs forever.
pub async fn run(server: Arc<GameServer>) {
    loop {
        let cfg = &server.config.login_network;
        let addr = format!("{}:{}", cfg.host, cfg.port);
        match TcpStream::connect(&addr).await {
            Ok(stream) => {
                tracing::info!("Connect to {addr} established");
                if let Err(e) = session(&server, stream).await {
                    tracing::error!("LoginServer link error: {e}");
                }
                tracing::info!("Connection to LoginServer has been lost");
            }
            Err(e) => tracing::error!("Failed to connect to LoginServer at {addr}: {e}"),
        }
        server.login.set(None);
        tokio::time::sleep(RECONNECT_DELAY).await;
    }
}

async fn session(server: &Arc<GameServer>, stream: TcpStream) -> std::io::Result<()> {
    let (rd, wr) = stream.into_split();
    let mut reader = FramedRead::new(rd, FrameCodec);
    let mut writer = FramedWrite::new(wr, FrameCodec);
    let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
    server.login.set(Some(tx));

    // LoginConnection.OnConnect
    server.login.send(&GLRegisterGameServerPacket {
        secret_key: server.config.secret_key.clone(),
        gs_id: server.config.id,
        additional_gs_ids: server.config.additionales_id.clone(),
    });

    let mut load_tick = tokio::time::interval(LOAD_INTERVAL);
    loop {
        tokio::select! {
            frame = reader.next() => match frame {
                Some(Ok(payload)) => {
                    if !handle(server, &payload).await {
                        return Ok(()); // registration refused: Connection.Close()
                    }
                }
                Some(Err(e)) => return Err(e),
                None => return Ok(()),
            },
            out = rx.recv() => match out {
                Some(bytes) => writer.send(bytes).await?,
                None => return Ok(()),
            },
            _ = load_tick.tick() => {
                // LoadTask.Execute
                report_load(server);
            }
        }
    }
}

/// Handles one L2G packet. Returns `false` when the link must be closed.
pub(crate) async fn handle(server: &Arc<GameServer>, payload: &[u8]) -> bool {
    let packet = match LoginInPacket::decode(payload) {
        Ok(p) => p,
        Err(e) => {
            tracing::error!("Malformed packet from LoginServer: {e}");
            return true;
        }
    };
    // The reconnect arm logs its outcome without the credential carried by the packet.
    if !matches!(&packet, LoginInPacket::PlayerReconnect { .. }) {
        tracing::debug!("LoginPacket: L->G {:?}", packet);
    }
    match packet {
        LoginInPacket::RegisterGameServer {
            result,
            pre_select_character_period,
        } => {
            if result != 0 {
                tracing::error!("Error registering on LoginServer");
                return false; // TODO (C#): or shutdown?
            }
            // The login advertises the pre-select period to the clients (`ACJoinResponse.afs`),
            // so its value is authoritative here: a mismatch would let the client offer an edit
            // this server refuses (or refuse a world entry the client still tries).
            match pre_select_character_period {
                Some(flag) => {
                    let configured = server.config.characters.pre_select_period;
                    if configured != flag {
                        tracing::warn!(
                            "Characters:PreSelectPeriod is {configured} but the login server advertises {flag}; using the login value"
                        );
                    }
                    server
                        .config
                        .update(|config| config.characters.pre_select_period = flag);
                }
                None => tracing::warn!(
                    "The login server did not report the pre-select period; using Characters:PreSelectPeriod"
                ),
            }
            tracing::info!("Successfully registered on LoginServer");
            // Prime the login server's world-queue occupancy right away (the first periodic
            // tick would also fire immediately, but this is explicit and independent of it).
            report_load(server);
        }
        LoginInPacket::PlayerEnter {
            account_id,
            connection_id,
        } => {
            // EnterWorldManager.AddAccount
            match server
                .enter_world
                .add_account(account_id, connection_id, || {
                    server.accounts.contains(account_id)
                }) {
                AddAccountResult::AlreadyConnected => {
                    // C# `AddAccount`: `GLPlayerEnter(..., 1)` when the account is already
                    // connected; the login server answers the client's pending enter-world
                    // request with `ACEnterWorldDenied(1)`.
                    tracing::debug!(
                        "LGPlayerEnter refused: account {account_id} already entering or connected"
                    );
                    let (sequence, online) = server.next_occupancy();
                    server.login.send(&GLPlayerEnterPacket {
                        connection_id,
                        gs_id: server.config.id,
                        result: 1,
                        online,
                        sequence,
                        cookie: 0,
                    });
                }
                AddAccountResult::Registered { cookie } => {
                    let (sequence, online) = server.next_occupancy();
                    server.login.send(&GLPlayerEnterPacket {
                        connection_id,
                        gs_id: server.config.id,
                        result: 0,
                        online,
                        sequence,
                        cookie,
                    });
                }
                // C#: `_accounts.Add` throws ArgumentException inside LGPlayerEnterPacket.Read
                // (no reply, the login link dies). Found by live testing: a client that takes
                // its world cookie but never connects leaves the entry behind, and the login
                // server hands the same (pooled) connection id to the next client.
                AddAccountResult::ReplacedStale {
                    stale_account,
                    cookie,
                } => {
                    tracing::debug!(
                        "LGPlayerEnter: connection id {connection_id} was still pending for account {stale_account} (never entered); replaced by account {account_id}"
                    );
                    let (sequence, online) = server.next_occupancy();
                    server.login.send(&GLPlayerEnterPacket {
                        connection_id,
                        gs_id: server.config.id,
                        result: 0,
                        online,
                        sequence,
                        cookie,
                    });
                }
            }
        }
        LoginInPacket::PlayerReconnect { token } => {
            if let Some(conn) = server.connections.get_by_reconnect_token(token) {
                tracing::debug!("LGPlayerReconnect: SCReconnectAuth to session {}", conn.id);
                conn.send(SCReconnectAuthPacket { token });
            } else {
                tracing::warn!("LGPlayerReconnect: no matching live session");
            }
        }
        LoginInPacket::RequestInfo {
            connection_id,
            request_id,
            account_id,
        } => {
            request_info(server, connection_id, request_id, account_id);
        }
        LoginInPacket::Unknown { opcode, body } => {
            let dump: String = body.iter().map(|b| format!("{b:02x} ")).collect();
            tracing::error!("Unknown packet 0x{opcode:02x} from LoginServer:\n{dump}");
        }
    }
    true
}

fn request_info_semaphore(limit: u32) -> Arc<Semaphore> {
    let permits = if limit == 0 {
        Semaphore::MAX_PERMITS
    } else {
        (limit as usize).min(Semaphore::MAX_PERMITS)
    };
    Arc::new(Semaphore::new(permits))
}

fn request_info(server: &Arc<GameServer>, connection_id: u32, request_id: u32, account_id: u32) {
    let reply = GLRequestInfoPacket {
        connection_id,
        request_id,
        characters: Vec::new(),
    };
    if account_id == 0 {
        server.login.send(&reply);
        return;
    }
    let Some(tx) = server.login.sender() else {
        return;
    };
    let cfg = &server.config.login_network;
    let pending = server
        .login
        .request_info_pending
        .get_or_init(|| request_info_semaphore(cfg.max_pending_request_info));
    let Ok(pending) = pending.clone().try_acquire_owned() else {
        // The login link must stay responsive. An overloaded query yields an empty reply,
        // like a failed database query.
        tracing::debug!("Login character list queue is full");
        let _ = tx.send(encode(&reply));
        return;
    };
    let running = server
        .login
        .request_info_running
        .get_or_init(|| request_info_semaphore(cfg.max_concurrent_request_info))
        .clone();
    let db = server.db.clone();
    tokio::spawn(async move {
        let _pending = pending;
        // The reply IDs are scoped to this link. Cancel work when that link closes.
        tokio::select! {
            biased;
            () = tx.closed() => {}
            () = async {
                let Ok(_running) = running.acquire_owned().await else { return };
                let mut reply = reply;
                match crate::db::load_login_characters(&db, account_id).await {
                    Ok(characters) => reply.characters = characters,
                    Err(e) => tracing::error!("LoadCharacters({account_id}) failed: {e}"),
                }
                let _ = tx.send(encode(&reply));
            } => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::login::packets::GLPlayerReconnectPacket;
    use crate::opcodes::{lg, sc};
    use crate::test_support::{capture_events, test_server, TestClient};

    #[tokio::test(start_paused = true)]
    async fn load_reports_coalesce_and_send_the_latest_occupancy() {
        let server = Arc::new(test_server());
        let (tx, mut rx) = mpsc::unbounded_channel();
        server.login.set(Some(tx));
        report_load(&server);
        let first = rx.try_recv().unwrap();
        assert_eq!(&first[3..7], &0u32.to_le_bytes());

        assert!(server
            .enter_world
            .add_account(7, 1, || false)
            .cookie()
            .is_some());
        for _ in 0..10 {
            report_load(&server);
        }
        tokio::time::advance(Duration::from_millis(999)).await;
        assert!(rx.try_recv().is_err());
        assert!(server
            .enter_world
            .add_account(8, 2, || false)
            .cookie()
            .is_some());
        tokio::time::advance(Duration::from_millis(1)).await;
        let trailing = rx.recv().await.unwrap();
        assert_eq!(&trailing[3..7], &2u32.to_le_bytes());
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn link_down_logging_is_rate_limited() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()
            .unwrap();
        let (_, events) = capture_events(|| {
            runtime.block_on(async {
                let link = LoginLink::default();
                let packet = GLGameServerLoadPacket {
                    load: 0,
                    online: 0,
                    sequence: 0,
                };
                assert!(!link.send(&packet));
                tokio::time::advance(Duration::from_secs(9)).await;
                assert!(!link.send(&packet));
                tokio::time::advance(Duration::from_secs(1)).await;
                assert!(!link.send(&packet));

                let (tx, mut rx) = mpsc::unbounded_channel();
                link.set(Some(tx));
                assert!(link.send(&packet));
                assert_eq!(rx.try_recv().unwrap(), encode(&packet));
            });
        });
        assert_eq!(
            events
                .iter()
                .filter(|(level, message)| {
                    *level == tracing::Level::ERROR && message.contains("LoginServer link is down")
                })
                .count(),
            2
        );
    }

    #[tokio::test]
    async fn a_queued_character_query_does_not_delay_world_entry() {
        let server = Arc::new(test_server());
        let running = request_info_semaphore(1);
        let _busy = running.clone().try_acquire_owned().unwrap();
        server.login.request_info_running.set(running).unwrap();
        server
            .login
            .request_info_pending
            .set(request_info_semaphore(1))
            .unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        server.login.set(Some(tx));

        let incoming_info = [3, 0, 1, 0, 0, 0, 8, 0, 0, 0, 42, 0, 0, 0];
        assert!(handle(&server, &incoming_info).await);
        assert!(rx.try_recv().is_err());

        assert!(handle(&server, &[1, 0, 43, 0, 0, 0, 7, 0, 0, 0]).await);
        let entry = rx.try_recv().unwrap();
        assert_eq!(&entry[..8], &[1, 0, 7, 0, 0, 0, 1, 0]);

        // The full queue replies immediately with the matching IDs and an empty list.
        let incoming_overflow = [3, 0, 2, 0, 0, 0, 9, 0, 0, 0, 44, 0, 0, 0];
        assert!(handle(&server, &incoming_overflow).await);
        assert_eq!(
            rx.try_recv().unwrap(),
            encode(&GLRequestInfoPacket {
                connection_id: 2,
                request_id: 9,
                characters: Vec::new()
            })
        );
        rx.close();
        tokio::task::yield_now().await;
    }

    #[test]
    fn reconnect_logs_outcomes_without_credentials() {
        // Fixed, synthetic values so both diagnostic paths can be checked without real secrets.
        let matched = 3_141_592_653u32;
        let unmatched = 2_718_281_828u32;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (_, events) = capture_events(|| {
            runtime.block_on(async {
                let server = Arc::new(test_server());
                let mut client = TestClient::new(&server, 123, 1001);
                client.conn.set_reconnect_token(matched);
                let (tx, mut rx) = mpsc::unbounded_channel();
                server.login.set(Some(tx));
                assert!(server.login.send(&GLPlayerReconnectPacket {
                    gs_id: 1,
                    account_id: 1001,
                    token: matched,
                }));
                assert!(rx.try_recv().unwrap().ends_with(&matched.to_le_bytes()));
                let ack = |token: u32| {
                    let mut bytes = lg::LGPlayerReconnectPacket.to_le_bytes().to_vec();
                    bytes.extend_from_slice(&token.to_le_bytes());
                    bytes
                };
                assert!(handle(&server, &ack(matched)).await);
                assert_eq!(
                    client.drain_untagged(),
                    vec![(sc::SCReconnectAuthPacket, matched.to_le_bytes().to_vec())]
                );
                assert!(handle(&server, &ack(unmatched)).await);
                assert!(client.drain_untagged().is_empty());
            });
        });
        assert!(events.iter().any(|(level, message)| {
            *level == tracing::Level::DEBUG && message.contains("SCReconnectAuth to session 123")
        }));
        assert!(events.iter().any(|(level, message)| {
            *level == tracing::Level::WARN && message.contains("no matching live session")
        }));
        for (_, message) in events {
            assert!(!message.contains(&matched.to_string()));
            assert!(!message.contains(&unmatched.to_string()));
        }
    }
}
