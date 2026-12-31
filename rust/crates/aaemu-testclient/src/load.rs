//! Concurrent bots: N accounts running a scenario at the same time, with live progress and
//! per-step latency percentiles (p50, p95, p99, max, mean).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::record::Recorder;
use crate::scenario::{self, BotConfig, Kind, Outcome};

#[derive(Debug, Default)]
pub struct LoadReport {
    pub bots: usize,
    pub ok: usize,
    pub errors: Vec<String>,
    pub wall: Duration,
    /// step -> latencies (ms) of the bots that completed it.
    pub latencies: BTreeMap<String, Vec<u64>>,
}

fn pct(v: &[u64], p: f64) -> u64 {
    if v.is_empty() {
        return 0;
    }
    let i = ((v.len() as f64 - 1.0) * p).round() as usize;
    v[i.min(v.len() - 1)]
}

impl LoadReport {
    pub fn render(&self) -> String {
        let mut s = format!(
            "{} bots, {} ok, {} failed, wall {:.1}s\n",
            self.bots,
            self.ok,
            self.bots - self.ok,
            self.wall.as_secs_f64()
        );
        s.push_str(&format!(
            "{:<22} {:>6} {:>8} {:>8} {:>8} {:>8} {:>8}\n",
            "step", "n", "p50 ms", "p95 ms", "p99 ms", "max ms", "mean ms"
        ));
        for (step, v) in &self.latencies {
            let mut v = v.clone();
            v.sort_unstable();
            let mean = v.iter().sum::<u64>() as f64 / v.len().max(1) as f64;
            s.push_str(&format!(
                "{:<22} {:>6} {:>8} {:>8} {:>8} {:>8} {:>8.0}\n",
                step,
                v.len(),
                pct(&v, 0.5),
                pct(&v, 0.95),
                pct(&v, 0.99),
                v.last().copied().unwrap_or(0),
                mean
            ));
        }
        // Identical errors (the text after "user: ") are grouped with the bots they hit.
        let mut groups: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for e in &self.errors {
            let (user, msg) = e.split_once(": ").unwrap_or(("", e));
            groups.entry(msg).or_default().push(user);
        }
        let mut groups: Vec<_> = groups.into_iter().collect();
        groups.sort_by_key(|(_, users)| std::cmp::Reverse(users.len()));
        for (msg, users) in groups.iter().take(20) {
            let who = users.iter().take(5).copied().collect::<Vec<_>>().join(", ");
            let more = if users.len() > 5 { ", ..." } else { "" };
            s.push_str(&format!("error x{} ({who}{more}): {msg}\n", users.len()));
        }
        s
    }
}

/// Runs `n` bots (`{prefix}{i}` accounts and characters) concurrently, starting one every
/// `ramp`. Prints live progress to stderr every 5 s when `n >= 20`.
pub async fn run(
    kind: Kind,
    base: &BotConfig,
    prefix: &str,
    n: usize,
    ramp: Duration,
) -> LoadReport {
    let start = Instant::now();
    let started = Arc::new(AtomicUsize::new(0));
    let active = Arc::new(AtomicUsize::new(0));
    let peak_active = Arc::new(AtomicUsize::new(0));
    let done_ok = Arc::new(AtomicUsize::new(0));
    let done_err = Arc::new(AtomicUsize::new(0));

    let reporter = if n >= 20 {
        let s = started.clone();
        let a = active.clone();
        let p = peak_active.clone();
        let ok = done_ok.clone();
        let err = done_err.clone();
        Some(tokio::spawn(async move {
            let mut iv = tokio::time::interval(Duration::from_secs(5));
            iv.tick().await;
            loop {
                iv.tick().await;
                eprintln!(
                    "[load +{:>4}s] started={}/{} active={} (peak={}) ok={} fail={}",
                    start.elapsed().as_secs(),
                    s.load(Ordering::Relaxed),
                    n,
                    a.load(Ordering::Relaxed),
                    p.load(Ordering::Relaxed),
                    ok.load(Ordering::Relaxed),
                    err.load(Ordering::Relaxed),
                );
            }
        }))
    } else {
        None
    };

    let mut tasks = Vec::with_capacity(n);
    for i in 0..n {
        let mut cfg = base.clone();
        cfg.user = format!("{prefix}{i}");
        cfg.character = format!("{prefix}{i}");
        if cfg.character_race.is_none()
            && (kind == Kind::Mmo || (kind == Kind::Busy && cfg.busy_center.is_some()))
        {
            // Spread across all 4 playable races / starter zones in r208022 CharTemplates.json.
            cfg.character_race = Some([1, 4, 5, 6][i % 4]);
        }
        let s_cnt = started.clone();
        let a_cnt = active.clone();
        let p_cnt = peak_active.clone();
        let ok_cnt = done_ok.clone();
        let err_cnt = done_err.clone();
        tasks.push(tokio::spawn(async move {
            s_cnt.fetch_add(1, Ordering::Relaxed);
            let cur = a_cnt.fetch_add(1, Ordering::Relaxed) + 1;
            p_cnt.fetch_max(cur, Ordering::Relaxed);
            let rec = Recorder::new(false);
            let o: Outcome = scenario::run(kind, &cfg, &rec).await;
            a_cnt.fetch_sub(1, Ordering::Relaxed);
            if o.ok() {
                ok_cnt.fetch_add(1, Ordering::Relaxed);
            } else {
                err_cnt.fetch_add(1, Ordering::Relaxed);
            }
            if kind == Kind::Busy && cfg.busy_center.is_some() {
                println!("busy finished {}", cfg.user);
            }
            (cfg.user, o)
        }));
        if !ramp.is_zero() {
            tokio::time::sleep(ramp).await;
        }
    }
    let mut report = LoadReport {
        bots: n,
        ..Default::default()
    };
    for t in tasks {
        match t.await {
            Ok((user, o)) => {
                if o.ok() {
                    report.ok += 1;
                } else if let Some(e) = &o.error {
                    report.errors.push(format!("{user}: {e}"));
                }
                for s in o.steps.iter().filter(|s| s.ok) {
                    report
                        .latencies
                        .entry(s.name.clone())
                        .or_default()
                        .push(s.ms);
                }
            }
            Err(e) => report.errors.push(format!("bot task panicked: {e}")),
        }
    }
    if let Some(r) = reporter {
        r.abort();
    }
    report.wall = start.elapsed();
    if n >= 20 {
        eprintln!(
            "[load done  {:>4.1}s] peak_active={} ok={}/{} fail={}",
            report.wall.as_secs_f64(),
            peak_active.load(Ordering::Relaxed),
            report.ok,
            n,
            n - report.ok
        );
    }
    report
}
