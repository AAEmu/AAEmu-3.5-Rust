//! Abuse limits of the public login listener (Rust only): a failed-password limiter keyed by
//! client IP or account name, and a per-IP account creation limit. Both are pure over a caller
//! supplied clock and keep their maps bounded.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::hash::Hash;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Most keys each limiter tracks.
const MAX_TRACKED: usize = 65_536;
/// Longest account name key (names beyond the valid length are truncated, not stored whole).
const MAX_KEY_CHARS: usize = 64;

#[derive(Debug, Clone, Copy)]
struct Entry {
    failures: u32,
    expiry: Instant,
}

#[derive(Debug)]
struct Tracked<K, V> {
    values: HashMap<K, (Instant, V)>,
    expiries: BTreeSet<(Instant, K)>,
}

impl<K: Clone + Eq + Hash + Ord, V> Tracked<K, V> {
    fn new() -> Self {
        Self {
            values: HashMap::new(),
            expiries: BTreeSet::new(),
        }
    }

    fn remove(&mut self, key: &K) -> Option<V> {
        let (expiry, value) = self.values.remove(key)?;
        self.expiries.remove(&(expiry, key.clone()));
        Some(value)
    }

    fn prune_expired(&mut self, now: Instant) {
        while self
            .expiries
            .first()
            .is_some_and(|(expiry, _)| *expiry <= now)
        {
            if let Some((_, expired)) = self.expiries.pop_first() {
                self.values.remove(&expired);
            }
        }
    }

    fn insert(&mut self, key: K, expiry: Instant, value: V, now: Instant, cap: usize) {
        self.prune_expired(now);
        if self.values.len() >= cap {
            if let Some((_, oldest)) = self.expiries.pop_first() {
                self.values.remove(&oldest);
            }
        }
        self.expiries.insert((expiry, key.clone()));
        self.values.insert(key, (expiry, value));
    }
}

/// The configured number of failures within the window blocks the key for the block duration.
#[derive(Debug)]
pub struct FailureLimiter<K> {
    limit: u32,
    window: Duration,
    block: Duration,
    keys: Mutex<Tracked<K, Entry>>,
}

impl<K: Clone + Eq + Hash + Ord> FailureLimiter<K> {
    pub fn new(limit: u32, window: Duration, block: Duration) -> Self {
        Self {
            limit,
            window,
            block,
            keys: Mutex::new(Tracked::new()),
        }
    }

    pub fn is_blocked(&self, key: &K, now: Instant) -> bool {
        let keys = self.keys.lock().unwrap_or_else(|p| p.into_inner());
        keys.values
            .get(key)
            .is_some_and(|(_, entry)| now < entry.expiry && entry.failures >= self.limit)
    }

    /// Returns true when this failure started a block.
    pub fn record_failure(&self, key: K, now: Instant) -> bool {
        if self.limit == 0 {
            return false;
        }
        let mut keys = self.keys.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((_, entry)) = keys.values.get(&key) {
            if now < entry.expiry && entry.failures >= self.limit {
                return false;
            }
        }
        let mut entry = keys
            .remove(&key)
            .filter(|entry| now < entry.expiry)
            .unwrap_or(Entry {
                failures: 0,
                expiry: now + self.window,
            });
        entry.failures += 1;
        let blocked = entry.failures >= self.limit;
        if blocked {
            entry.expiry = now + self.block;
        }
        keys.insert(key, entry.expiry, entry, now, MAX_TRACKED);
        blocked
    }

    pub fn clear(&self, key: &K) {
        self.keys
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(key);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.keys
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values
            .len()
    }
}

/// IPv4 peers use their full address. IPv6 peers share a limiter within a /64.
pub(crate) fn ip_key(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(ip) if !ip.is_loopback() => {
            IpAddr::V6((u128::from(ip) & (u128::MAX << 64)).into())
        }
        ip => ip,
    }
}

/// The account-name key of the failure limiter: case-folded (MySQL compares names
/// case-insensitively) and bounded in length.
pub fn account_key(username: &str) -> String {
    username
        .chars()
        .take(MAX_KEY_CHARS)
        .flat_map(char::to_lowercase)
        .collect()
}

/// The failed-password limiters of [`crate::controllers::login::LoginController`].
#[derive(Debug)]
pub struct PasswordLimits {
    by_ip: FailureLimiter<IpAddr>,
    by_pair: FailureLimiter<(String, IpAddr)>,
    by_account: FailureLimiter<String>,
}

/// Which key of [`PasswordLimits::record_failure`] started a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NewBlocks {
    pub ip: bool,
    pub pair: bool,
    pub account: bool,
}

impl PasswordLimits {
    pub fn new(limit: u32, window: Duration, block: Duration) -> Self {
        Self {
            by_ip: FailureLimiter::new(limit, window, block),
            by_pair: FailureLimiter::new(limit, window, block),
            by_account: FailureLimiter::new(limit.saturating_mul(10), window, block),
        }
    }

    pub fn is_blocked(&self, ip: IpAddr, username: &str, now: Instant) -> bool {
        let ip = ip_key(ip);
        self.by_ip.is_blocked(&ip, now)
            || (!ip.is_loopback() && self.by_pair.is_blocked(&(account_key(username), ip), now))
    }

    pub fn is_account_blocked(
        &self,
        ip: IpAddr,
        username: &str,
        last_ip: Option<IpAddr>,
        now: Instant,
    ) -> bool {
        let ip = ip.to_canonical();
        !ip.is_loopback()
            && last_ip.map(|ip| ip.to_canonical()) != Some(ip)
            && self.by_account.is_blocked(&account_key(username), now)
    }

    pub fn record_failure(&self, ip: IpAddr, username: &str, now: Instant) -> NewBlocks {
        let ip = ip_key(ip);
        let name = account_key(username);
        NewBlocks {
            ip: self.by_ip.record_failure(ip, now),
            pair: !ip.is_loopback() && self.by_pair.record_failure((name.clone(), ip), now),
            account: !ip.is_loopback() && self.by_account.record_failure(name, now),
        }
    }

    /// Clears the account and pair counters. The IP counter keeps counting.
    pub fn record_success(&self, username: &str, ip: IpAddr) {
        let name = account_key(username);
        self.by_account.clear(&name);
        self.by_pair.clear(&(name, ip_key(ip)));
    }
}

/// New accounts per IP per hour (`0` = unlimited); loopback addresses are exempt.
#[derive(Debug)]
pub struct CreationLimit {
    per_window: u32,
    window: Duration,
    created: Mutex<Tracked<IpAddr, VecDeque<Instant>>>,
}

impl CreationLimit {
    pub fn new(per_window: u32, window: Duration) -> Self {
        Self {
            per_window,
            window,
            created: Mutex::new(Tracked::new()),
        }
    }

    /// Reserves one creation for `ip`; `false` when `ip` already created its share within the
    /// window. A refused request does not consume anything.
    pub fn try_acquire(&self, ip: IpAddr, now: Instant) -> bool {
        self.check(ip, now, true)
    }

    pub fn can_create(&self, ip: IpAddr, now: Instant) -> bool {
        self.check(ip, now, false)
    }

    fn check(&self, ip: IpAddr, now: Instant, reserve: bool) -> bool {
        let ip = ip_key(ip);
        if self.per_window == 0 || ip.is_loopback() {
            return true;
        }
        let mut created = self.created.lock().unwrap_or_else(|p| p.into_inner());
        created.prune_expired(now);
        if created.values.len() >= MAX_TRACKED && !created.values.contains_key(&ip) {
            return false;
        }
        let mut times = created.remove(&ip).unwrap_or_default();
        while times
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) >= self.window)
        {
            times.pop_front();
        }
        let allowed = times.len() < self.per_window as usize;
        if allowed && reserve {
            times.push_back(now);
        }
        if let Some(last) = times.back() {
            created.insert(ip, *last + self.window, times, now, MAX_TRACKED);
        }
        allowed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(last: u8) -> IpAddr {
        IpAddr::from([10, 0, 0, last])
    }

    const WINDOW: Duration = Duration::from_secs(300);

    #[test]
    fn blocks_after_the_limit_and_recovers() {
        let l = FailureLimiter::new(3, WINDOW, WINDOW);
        let t0 = Instant::now();
        assert!(!l.record_failure(ip(1), t0));
        assert!(!l.record_failure(ip(1), t0 + Duration::from_secs(1)));
        assert!(!l.is_blocked(&ip(1), t0 + Duration::from_secs(1)));
        assert!(l.record_failure(ip(1), t0 + Duration::from_secs(2)));
        assert!(l.is_blocked(&ip(1), t0 + Duration::from_secs(3)));
        assert!(!l.is_blocked(&ip(2), t0 + Duration::from_secs(3)));
        // The block expires after `block`, and counting starts afresh.
        let later = t0 + Duration::from_secs(2) + WINDOW;
        assert!(!l.is_blocked(&ip(1), later));
        assert!(!l.record_failure(ip(1), later));
    }

    #[test]
    fn failures_outside_the_window_do_not_add_up() {
        let l = FailureLimiter::new(2, WINDOW, WINDOW);
        let t0 = Instant::now();
        assert!(!l.record_failure(ip(1), t0));
        assert!(!l.record_failure(ip(1), t0 + WINDOW));
        assert!(!l.is_blocked(&ip(1), t0 + WINDOW));
    }

    #[test]
    fn zero_limit_is_off() {
        let l = FailureLimiter::new(0, WINDOW, WINDOW);
        let t0 = Instant::now();
        for _ in 0..50 {
            assert!(!l.record_failure(ip(1), t0));
        }
        assert!(!l.is_blocked(&ip(1), t0));
        assert_eq!(l.len(), 0);
    }

    #[test]
    fn the_table_stays_bounded() {
        let l = FailureLimiter::new(5, WINDOW, WINDOW);
        let t0 = Instant::now();
        // Many one-off keys: old entries are pruned once the window has passed.
        for i in 0..3000u32 {
            let ip = IpAddr::from([10, (i >> 16) as u8, (i >> 8) as u8, i as u8]);
            l.record_failure(ip, t0 + Duration::from_secs(u64::from(i)));
        }
        assert!(l.len() < 3000);
        // Names are bounded in length.
        assert_eq!(account_key(&"A".repeat(500)).len(), MAX_KEY_CHARS);
        assert_eq!(account_key("Nick"), "nick");
    }

    #[test]
    fn password_limits_isolate_ips_and_exempt_the_last_ip_from_name_blocks() {
        let limits = PasswordLimits::new(2, WINDOW, WINDOW);
        let now = Instant::now();
        assert_eq!(
            limits.record_failure(ip(1), "Alice", now),
            NewBlocks::default()
        );
        let blocks = limits.record_failure(ip(1), "alice", now);
        assert!(blocks.ip && blocks.pair && !blocks.account);
        assert!(limits.is_blocked(ip(1), "alice", now));
        assert!(!limits.is_blocked(ip(2), "alice", now));
        assert!(!limits.is_account_blocked(ip(2), "alice", None, now));
        for last in 2..19 {
            assert!(!limits.record_failure(ip(last), "alice", now).account);
        }
        assert!(limits.record_failure(ip(19), "alice", now).account);
        assert!(limits.is_account_blocked(ip(20), "ALICE", None, now));
        assert!(!limits.is_account_blocked(ip(20), "alice", Some(ip(20)), now));
        limits.record_success("Alice", ip(20));
        assert!(!limits.is_account_blocked(ip(21), "alice", None, now));
    }

    #[test]
    fn ipv6_limits_share_a_prefix() {
        let limits = PasswordLimits::new(1, WINDOW, WINDOW);
        let now = Instant::now();
        limits.record_failure("2001:db8:1:2::11".parse().unwrap(), "alice", now);
        assert!(limits.is_blocked("2001:db8:1:2::22".parse().unwrap(), "alice", now));
        assert!(!limits.is_blocked("2001:db8:1:3::11".parse().unwrap(), "alice", now));
    }

    #[test]
    fn full_tracking_evicts_the_oldest_expiry() {
        let now = Instant::now();
        let mut tracked = Tracked::new();
        tracked.insert(ip(1), now + WINDOW, 1, now, 2);
        tracked.insert(ip(2), now + 2 * WINDOW, 2, now, 2);
        tracked.insert(ip(3), now + 3 * WINDOW, 3, now, 2);
        assert!(!tracked.values.contains_key(&ip(1)));
        assert!(tracked.values.contains_key(&ip(2)));
        assert!(tracked.values.contains_key(&ip(3)));
    }

    #[test]
    fn creation_limit_is_per_ip_per_window_and_exempts_loopback() {
        let hour = Duration::from_secs(3600);
        let l = CreationLimit::new(2, hour);
        let t0 = Instant::now();
        assert!(l.can_create(ip(1), t0));
        assert!(l.try_acquire(ip(1), t0));
        assert!(l.try_acquire(ip(1), t0 + Duration::from_secs(10)));
        assert!(!l.can_create(ip(1), t0 + Duration::from_secs(20)));
        assert!(!l.try_acquire(ip(1), t0 + Duration::from_secs(20)));
        assert!(l.try_acquire(ip(2), t0 + Duration::from_secs(20)));
        // The oldest creation ages out of the window.
        assert!(l.try_acquire(ip(1), t0 + hour));
        assert!(!l.try_acquire(ip(1), t0 + hour + Duration::from_secs(1)));
        // Loopback (local dev, bot farms) and 0 (unlimited) never refuse.
        for _ in 0..20 {
            assert!(l.try_acquire(IpAddr::from([127, 0, 0, 1]), t0));
            assert!(l.try_acquire(IpAddr::V6(std::net::Ipv6Addr::LOCALHOST), t0));
        }
        let off = CreationLimit::new(0, hour);
        for _ in 0..20 {
            assert!(off.try_acquire(ip(1), t0));
        }
    }
}
