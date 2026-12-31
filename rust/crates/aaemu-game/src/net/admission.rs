//! Admission limits shared by the game and stream TCP listeners.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aaemu_commons::proxy_protocol::ClientPeer;
use tokio::net::TcpStream;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::listener::{PreAuthGuard, PreAuthLimiter, TokenBucket};
use crate::config::NetworkConfig;

pub(crate) struct ClientAdmission {
    accept_rate: Mutex<AcceptRate>,
    pre_auth: PreAuthLimiter,
    budget: PreAuthBudget,
    total: Option<Arc<Semaphore>>,
}

pub(crate) struct AdmittedClient {
    pub(crate) peer: ClientPeer,
    pub(crate) ip_permit: Option<PreAuthGuard>,
    pub(crate) pre_auth_slot: PreAuthSlot,
    pub(crate) total_permit: Option<OwnedSemaphorePermit>,
}

impl ClientAdmission {
    pub(crate) fn new(total_cap: u32) -> Self {
        Self {
            accept_rate: Mutex::default(),
            pre_auth: PreAuthLimiter::default(),
            budget: PreAuthBudget::default(),
            total: (total_cap > 0).then(|| Arc::new(Semaphore::new(total_cap as usize))),
        }
    }

    fn admit_ip(&self, ip: IpAddr, config: &NetworkConfig, ip_cap: u32) -> Option<PreAuthGuard> {
        if !self
            .accept_rate
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .allow(ip, config.max_connections_per_ip_per_10s, Instant::now())
        {
            return None;
        }
        let cap = if config.proxy_protocol.is_some() && ip.to_canonical().is_loopback() {
            0
        } else {
            ip_cap
        };
        let guard = self.pre_auth.acquire(peer_ip(ip), cap);
        if guard.is_none() {
            tracing::debug!("Dropping connection from {ip}: too many unauthenticated connections");
        }
        guard
    }

    pub(crate) fn accept(
        &self,
        peer: ClientPeer,
        config: &NetworkConfig,
        ip_cap: u32,
    ) -> Option<AdmittedClient> {
        let ip = peer.addr.ip();
        let needs_header = config
            .proxy_protocol
            .as_ref()
            .is_some_and(|proxy| proxy.trusts(ip));
        let ip_permit = if needs_header {
            None
        } else {
            Some(self.admit_ip(ip, config, ip_cap)?)
        };
        let total_permit = match &self.total {
            Some(permits) => match permits.clone().try_acquire_owned() {
                Ok(permit) => Some(permit),
                Err(_) => {
                    tracing::debug!("Dropping connection from {ip}: global connection cap reached");
                    return None;
                }
            },
            None => None,
        };
        let pre_auth_slot = self
            .budget
            .acquire(config.max_unauthenticated_total, peer.accepted_at)?;
        Some(AdmittedClient {
            peer,
            ip_permit,
            pre_auth_slot,
            total_permit,
        })
    }

    pub(crate) async fn resolve(
        &self,
        socket: &mut TcpStream,
        config: &NetworkConfig,
        ip_cap: u32,
        mut client: AdmittedClient,
        timeout: Option<Duration>,
    ) -> Option<AdmittedClient> {
        if let Some(proxy) = &config.proxy_protocol {
            let addr = client.peer.addr;
            let peer = tokio::select! {
                biased;
                () = PreAuthSlot::evicted(Some(&client.pre_auth_slot)) => return None,
                result = proxy.resolve(socket, client.peer, timeout) => match result {
                    Ok(peer) => peer?,
                    Err(e) => {
                        tracing::debug!("Closing connection from {addr}: {e}");
                        return None;
                    }
                }
            };
            if client.ip_permit.is_none() {
                client.ip_permit = Some(self.admit_ip(peer.addr.ip(), config, ip_cap)?);
            }
            client.peer = peer;
        }
        Some(client)
    }
}

const EVICTION_AGE: Duration = Duration::from_secs(2);
const ACCEPT_WINDOW: Duration = Duration::from_secs(10);
const MAX_TRACKED_PEERS: usize = 65_536;

/// The address per-IP limits are keyed by: IPv4-mapped addresses as IPv4, and an IPv6 /64 as
/// one peer (a single host normally controls its whole /64).
pub(crate) fn peer_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None if v6.is_loopback() => IpAddr::V6(v6),
            None => IpAddr::V6((u128::from(v6) & (u128::MAX << 64)).into()),
        },
        ip => ip,
    }
}

pub(crate) fn pre_auth_frame_limit(configured: u16) -> usize {
    usize::from(if configured == 0 {
        u16::MAX
    } else {
        configured
    })
}

/// A budget for just the unauthenticated sockets. Pending slots are ordered by acceptance.
#[derive(Default)]
pub(crate) struct PreAuthBudget(Arc<Mutex<Pending>>);

#[derive(Default)]
struct Pending {
    next_id: u64,
    waiting: BTreeMap<u64, (Instant, CancellationToken)>,
    processing: usize,
}

pub(crate) struct PreAuthSlot {
    state: Arc<Mutex<Pending>>,
    id: u64,
    cancel: CancellationToken,
    processing: bool,
}

tokio::task_local! {
    pub(crate) static GAME_AUTH_SLOT: RefCell<Option<PreAuthSlot>>;
}

/// The world cookie was accepted. Account setup can perform database work, so release this
/// slot immediately instead of waiting for the enter-world handler to return.
pub(crate) fn world_cookie_accepted() {
    let _ = GAME_AUTH_SLOT.try_with(|slot| slot.borrow_mut().take());
}

impl PreAuthBudget {
    pub(crate) fn acquire(&self, limit: u32, now: Instant) -> Option<PreAuthSlot> {
        let mut state = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if limit > 0 && state.waiting.len() + state.processing >= limit as usize {
            let (_, (started, _)) = state.waiting.first_key_value()?;
            if now.saturating_duration_since(*started) <= EVICTION_AGE {
                return None;
            }
            let (_, (_, cancel)) = state.waiting.pop_first().expect("oldest slot exists");
            cancel.cancel();
        }
        let id = state.next_id;
        state.next_id += 1;
        let cancel = CancellationToken::new();
        state.waiting.insert(id, (now, cancel.clone()));
        Some(PreAuthSlot {
            state: self.0.clone(),
            id,
            cancel,
            processing: false,
        })
    }
}

impl PreAuthSlot {
    pub(crate) async fn evicted(slot: Option<&Self>) {
        match slot {
            Some(slot) => slot.cancel.cancelled().await,
            None => std::future::pending().await,
        }
    }

    /// Atomically claim the first frame for authentication or lose to eviction. The in-flight
    /// check retains its budget slot. Eviction only targets sockets still waiting for input.
    pub(crate) fn begin_authentication(&mut self) -> bool {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.waiting.remove(&self.id).is_none() {
            return false;
        }
        state.processing += 1;
        self.processing = true;
        true
    }
}

impl Drop for PreAuthSlot {
    fn drop(&mut self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.processing {
            state.processing -= 1;
        } else {
            state.waiting.remove(&self.id);
        }
    }
}

#[derive(Default)]
pub(crate) struct AcceptRate {
    buckets: HashMap<IpAddr, (Instant, TokenBucket)>,
    expiry: BTreeSet<(Instant, IpAddr)>,
}

impl AcceptRate {
    pub(crate) fn allow(&mut self, ip: IpAddr, limit: u32, now: Instant) -> bool {
        let ip = peer_ip(ip);
        if limit == 0 || ip.is_loopback() {
            return true;
        }
        if let Some(&(expires, expired_ip)) = self.expiry.first() {
            if expires <= now {
                self.expiry.pop_first();
                self.buckets.remove(&expired_ip);
            }
        }
        let capacity = f64::from(limit);
        if self.buckets.len() >= MAX_TRACKED_PEERS && !self.buckets.contains_key(&ip) {
            // A full table gives up its least recently admitted peer rather than refusing
            // peers it has not seen yet.
            if let Some((_, oldest)) = self.expiry.pop_first() {
                self.buckets.remove(&oldest);
            }
        }
        let (expires, bucket) = self.buckets.entry(ip).or_insert_with(|| {
            (
                now,
                TokenBucket::new(capacity / ACCEPT_WINDOW.as_secs_f64(), capacity, now),
            )
        });
        if !bucket.try_take(now) {
            return false;
        }
        self.expiry.remove(&(*expires, ip));
        *expires = now + ACCEPT_WINDOW;
        self.expiry.insert((*expires, ip));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn proxied_clients_hold_global_slots_and_are_limited_by_source_ip() {
        use tokio::io::AsyncWriteExt;
        use tokio::net::TcpListener;

        let config: NetworkConfig = serde_json::from_str(
            r#"{"proxyprotocol":{"trustedproxies":["127.0.0.1"]},"maxunauthenticatedtotal":2}"#,
        )
        .unwrap();
        let admission = ClientAdmission::new(3);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let accepted_at = Instant::now();
        let proxy = ClientPeer::direct("127.0.0.1:1234".parse().unwrap(), accepted_at);
        let stalled = admission.accept(proxy, &config, 1).unwrap();

        let mut first = TcpStream::connect(addr).await.unwrap();
        let (mut socket, proxy) = listener.accept().await.unwrap();
        let client = admission
            .accept(ClientPeer::direct(proxy, accepted_at), &config, 1)
            .unwrap();
        let header = b"PROXY TCP4 203.0.113.5 192.0.2.8 12345 1239\r\n";
        first.write_all(header).await.unwrap();
        let first_client = admission
            .resolve(&mut socket, &config, 1, client, None)
            .await
            .unwrap();
        assert_eq!(first_client.peer.addr, "203.0.113.5:12345".parse().unwrap());
        assert_eq!(first_client.peer.accepted_at, accepted_at);
        assert!(admission
            .accept(ClientPeer::direct(proxy, accepted_at), &config, 1)
            .is_none());
        drop(stalled);

        let mut second = TcpStream::connect(addr).await.unwrap();
        let (mut socket, proxy) = listener.accept().await.unwrap();
        let client = admission
            .accept(ClientPeer::direct(proxy, accepted_at), &config, 1)
            .unwrap();
        second.write_all(header).await.unwrap();
        assert!(admission
            .resolve(&mut socket, &config, 1, client, None)
            .await
            .is_none());
        drop(first_client);
    }

    #[test]
    fn admission_evicts_only_the_oldest_waiting_slot_after_two_seconds() {
        let budget = PreAuthBudget::default();
        let start = Instant::now();
        let mut authenticated = budget.acquire(2, start).unwrap();
        assert!(authenticated.begin_authentication());
        drop(authenticated);
        let mut oldest = budget.acquire(2, start).unwrap();
        let newer = budget.acquire(2, start + Duration::from_secs(1)).unwrap();
        assert!(budget.acquire(2, start + EVICTION_AGE).is_none());

        let replacement = budget
            .acquire(2, start + EVICTION_AGE + Duration::from_millis(1))
            .unwrap();
        assert!(oldest.cancel.is_cancelled());
        assert!(!oldest.begin_authentication());
        assert!(!newer.cancel.is_cancelled());
        assert!(!replacement.cancel.is_cancelled());
    }

    #[tokio::test]
    async fn cookie_acceptance_releases_the_slot_before_the_handler_returns() {
        let budget = PreAuthBudget::default();
        let now = Instant::now();
        let mut slot = budget.acquire(1, now).unwrap();
        assert!(slot.begin_authentication());
        GAME_AUTH_SLOT
            .scope(RefCell::new(Some(slot)), async {
                assert!(budget.acquire(1, now + Duration::from_secs(3)).is_none());
                world_cookie_accepted();
                assert!(budget.acquire(1, now).is_some());
            })
            .await;
    }

    #[test]
    fn accept_rate_refills_and_exempts_loopback() {
        let mut rate = AcceptRate::default();
        let now = Instant::now();
        let ip = IpAddr::from([192, 0, 2, 1]);
        assert!(rate.allow(ip, 2, now));
        assert!(rate.allow(ip, 2, now));
        assert!(!rate.allow(ip, 2, now));
        assert!(rate.allow(ip, 2, now + Duration::from_secs(5)));
        for addr in ["127.0.0.1", "::1", "::ffff:127.0.0.1"] {
            let loopback = addr.parse().unwrap();
            assert!(rate.allow(loopback, 1, now));
            assert!(rate.allow(loopback, 1, now));
        }
        assert_eq!(rate.buckets.len(), 1);
    }

    #[test]
    fn full_rate_table_admits_unseen_peers_and_keeps_live_limits() {
        let mut rate = AcceptRate::default();
        let now = Instant::now();
        // Distinct IPv4 peers, the first one admitted a moment before the rest.
        let peer = |id: usize| IpAddr::from((0x0A00_0000 + id as u32).to_be_bytes());
        assert!(rate.allow(peer(0), 1, now));
        let later = now + Duration::from_millis(1);
        for id in 1..MAX_TRACKED_PEERS {
            assert!(rate.allow(peer(id), 1, later));
        }
        assert_eq!(rate.buckets.len(), MAX_TRACKED_PEERS);
        // A full table never turns an unseen peer away: the least recently admitted one goes.
        let new_ip = IpAddr::from([192, 0, 2, 1]);
        assert!(rate.allow(new_ip, 1, later));
        assert!(!rate.buckets.contains_key(&peer(0)));
        assert_eq!(rate.buckets.len(), MAX_TRACKED_PEERS);
        assert_eq!(rate.expiry.len(), MAX_TRACKED_PEERS);
        // Peers still in the table keep their limit.
        assert!(!rate.allow(peer(5), 1, later));
        assert!(!rate.allow(new_ip, 1, later));
    }

    #[test]
    fn ipv6_peers_share_a_limit_within_a_slash_64() {
        let a: IpAddr = "2001:db8:1:2::11".parse().unwrap();
        let b: IpAddr = "2001:db8:1:2:ffff::22".parse().unwrap();
        let other: IpAddr = "2001:db8:1:3::11".parse().unwrap();
        assert_eq!(peer_ip(a), peer_ip(b));
        assert_ne!(peer_ip(a), peer_ip(other));
        assert!(peer_ip("::1".parse().unwrap()).is_loopback());
        assert_eq!(
            peer_ip("::ffff:192.0.2.7".parse().unwrap()),
            IpAddr::from([192, 0, 2, 7])
        );
    }
}
