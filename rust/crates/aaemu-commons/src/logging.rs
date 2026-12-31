//! Port of the servers' `NLog.config` (AAEmu.Game / AAEmu.Login).
//!
//! * console: `Info` and above, `HH:mm:ss [LEVEL] logger - message`;
//! * `${basedir}/Logs/Server.log`: `Info` through `Warn`;
//! * `${basedir}/Logs/Error.log`: `Error`.
//!
//! Both files rotate daily and at the file size limit. Additional archives on the same day
//! have a numeric suffix. `AAEMU_LOG_MAX_FILE_BYTES` caps each log file (default 64 MiB,
//! minimum 128 bytes). A line larger than the cap is truncated.
//! `AAEMU_LOG_MAX_ARCHIVE_FILES` (default 9) sets retention for daily/size archives and for
//! previous runs, per log target. `RUST_LOG`, when set,
//! replaces the level rules (it filters every target; `Error.log` still only gets errors).
//!
//! Deviation: NLog deletes both files on startup (`deleteOldFileOnStartup`); here the previous
//! run's files move to `Logs/Previous/Server.<last write time>.log`, so the log
//! of a crashed run survives the restart. Panics and native crashes are also reported to
//! `Logs/Crash.log` ([`crate::crash`]).
//!
//! Deviation: NLog logs `Debug` to the console and `Trace` to `Server.log`. Both default to
//! `Info` here, because the game server logs every packet at `Debug` / `Trace` and that
//! formatting and I/O dominate the send path with many players in view
//! (`RUST_LOG=info,aaemu_game::net=trace` brings the packet log back). Console and file
//! targets have independent bounded queues and worker threads. Call [`flush`] before exit.
//!
//! Opt-in: `AAEMU_LOG_MS=1` writes the time as `HH:mm:ss.ffffff` (six fractional digits) instead
//! of `HH:mm:ss`, so a server log can be lined up with another client's trace to a fraction of a
//! frame. The default is unchanged.

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use chrono::{Local, NaiveDate};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::filter::{filter_fn, EnvFilter, LevelFilter};
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields, MakeWriter};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::Layer;

/// Default `maxArchiveFiles`.
pub const MAX_ARCHIVE_FILES: usize = 9;
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MIN_FILE_BYTES: u64 = 128;

#[derive(Clone, Copy)]
struct Rotation {
    max_bytes: u64,
    archives: usize,
}

impl Rotation {
    fn from_env() -> Self {
        Self {
            max_bytes: std::env::var("AAEMU_LOG_MAX_FILE_BYTES")
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok())
                .filter(|&n| n >= MIN_FILE_BYTES)
                .unwrap_or(MAX_FILE_BYTES),
            archives: std::env::var("AAEMU_LOG_MAX_ARCHIVE_FILES")
                .ok()
                .and_then(|s| s.trim().parse::<usize>().ok())
                .filter(|&n| n > 0)
                .unwrap_or(MAX_ARCHIVE_FILES),
        }
    }
}

/// Environment switch for fractional seconds in every log line (`1` or `true`).
pub const LOG_MS_ENV: &str = "AAEMU_LOG_MS";

/// The time format of a log line: NLog's `HH:mm:ss`, or with microseconds when `fractional`.
fn timestamp_format(fractional: bool) -> &'static str {
    if fractional {
        "%H:%M:%S%.6f"
    } else {
        "%H:%M:%S"
    }
}

/// Whether the value of [`LOG_MS_ENV`] asks for fractional seconds.
fn fractional_requested(value: Option<&str>) -> bool {
    value.is_some_and(|v| {
        let v = v.trim();
        v == "1" || v.eq_ignore_ascii_case("true")
    })
}

/// The format in use for this process, read from the environment once.
fn time_format() -> &'static str {
    static FORMAT: OnceLock<&'static str> = OnceLock::new();
    FORMAT.get_or_init(|| {
        timestamp_format(fractional_requested(
            std::env::var(LOG_MS_ENV).ok().as_deref(),
        ))
    })
}

/// NLog layout `${date:format=HH\:mm\:ss} [${level:uppercase=true}] ${logger:shortName=true} - ${message}`.
struct NlogFormat;

impl<S, N> FormatEvent<S, N> for NlogFormat
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let meta = event.metadata();
        // `${logger:shortName=true}`: the last path segment of the logger (module) name.
        let logger = meta.target().rsplit("::").next().unwrap_or(meta.target());
        write!(
            writer,
            "{} [{}] {} - ",
            Local::now().format(time_format()),
            meta.level().as_str(),
            logger
        )?;
        ctx.field_format().format_fields(writer.by_ref(), event)?;
        writeln!(writer)
    }
}

/// The active file and its archives. Only its writer thread accesses it.
struct DailyFile {
    dir: PathBuf,
    name: String,
    file: Option<File>,
    day: NaiveDate,
    size: u64,
    rotation: Rotation,
}

impl DailyFile {
    fn new(dir: &Path, name: &str, rotation: Rotation) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let path = dir.join(format!("{name}.log"));
        if path.exists() {
            keep_previous(dir, name, &path, rotation.archives)?;
        }
        let this = Self {
            dir: dir.to_path_buf(),
            name: name.to_string(),
            file: None,
            day: Local::now().date_naive(),
            size: 0,
            rotation,
        };
        this.trim_archives();
        Ok(this)
    }

    fn current(&self) -> PathBuf {
        self.dir.join(format!("{}.log", self.name))
    }

    fn archives(&self) -> Vec<((NaiveDate, u64), PathBuf)> {
        let prefix = format!("{}.", self.name);
        let mut archives: Vec<_> = fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                let stamp = name.to_str()?.strip_prefix(&prefix)?.strip_suffix(".log")?;
                let (day, suffix) = match stamp.split_once('.') {
                    Some((day, suffix)) => (day, suffix.parse().ok()?),
                    None => (stamp, 0),
                };
                let date = NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
                Some(((date, suffix), entry.path()))
            })
            .collect();
        archives.sort_by_key(|(stamp, _)| *stamp);
        archives
    }

    fn trim_archives(&self) {
        let archives = self.archives();
        let excess = archives.len().saturating_sub(self.rotation.archives);
        for (_, path) in archives.into_iter().take(excess) {
            let _ = fs::remove_file(path);
        }
    }

    fn roll(&mut self) -> io::Result<()> {
        self.file = None;
        let day = self.day.format("%Y-%m-%d");
        let next = self
            .archives()
            .iter()
            .rev()
            .find(|((date, _), _)| *date == self.day)
            .map_or(0, |((_, suffix), _)| suffix + 1);
        let stamp = if next == 0 {
            day.to_string()
        } else {
            format!("{day}.{next}")
        };
        archive_file(
            &self.current(),
            &self.dir.join(format!("{}.{stamp}.log", self.name)),
        )?;
        self.size = 0;
        self.trim_archives();
        Ok(())
    }

    fn open(&mut self) -> io::Result<&mut File> {
        if self.file.is_none() {
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.current())?;
            self.size = file.metadata()?.len();
            self.file = Some(file);
        }
        Ok(self.file.as_mut().expect("opened"))
    }
}

impl Write for DailyFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let today = Local::now().date_naive();
        if self.day != today {
            if self.size > 0 {
                self.roll()?;
            }
            self.day = today;
        }
        let mut remaining = buf;
        while !remaining.is_empty() {
            self.open()?;
            let room = usize::try_from(self.rotation.max_bytes.saturating_sub(self.size))
                .unwrap_or(usize::MAX);
            if remaining.len() <= room {
                self.append(remaining)?;
                break;
            }
            if let Some(last_line) = remaining[..room].iter().rposition(|&b| b == b'\n') {
                let (fitting, rest) = remaining.split_at(last_line + 1);
                self.append(fitting)?;
                remaining = rest;
            }
            if self.size > 0 {
                self.roll()?;
            } else {
                // Keep one oversized line within the cap and retain its log prefix. The
                // formatter emits UTF-8, so avoid cutting through a multibyte code point.
                let suffix = b" [log line truncated]\n";
                let mut end = room - suffix.len();
                while remaining[end] & 0xc0 == 0x80 {
                    end -= 1;
                }
                self.append(&remaining[..end])?;
                self.append(suffix)?;
                remaining = remaining
                    .iter()
                    .position(|&b| b == b'\n')
                    .map_or(&[], |end| &remaining[end + 1..]);
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some(file) = &self.file {
            file.sync_data()?;
        }
        Ok(())
    }
}

impl DailyFile {
    fn append(&mut self, buf: &[u8]) -> io::Result<()> {
        let result = self.open()?.write_all(buf);
        if result.is_ok() {
            self.size += buf.len() as u64;
        } else {
            // Re-read the length after a partial write.
            self.file = None;
        }
        result
    }
}

fn archive_file(path: &Path, target: &Path) -> io::Result<()> {
    if fs::rename(path, target).is_err() {
        // Windows log readers may allow reads and writes while denying renames.
        fs::copy(path, target)?;
        OpenOptions::new().write(true).truncate(true).open(path)?;
    }
    Ok(())
}

/// Moves the previous run's `path` to `dir/Previous/name.<last write time>.log` and keeps the
/// newest [`MAX_ARCHIVE_FILES`] of them.
fn keep_previous(dir: &Path, name: &str, path: &Path, max_archives: usize) -> io::Result<()> {
    let previous = dir.join("Previous");
    fs::create_dir_all(&previous)?;
    let written: chrono::DateTime<Local> = fs::metadata(path)?
        .modified()
        .map(Into::into)
        .unwrap_or_else(|_| Local::now());
    let stamp = written.format("%Y-%m-%d_%H-%M-%S");
    let mut target = previous.join(format!("{name}.{stamp}.log"));
    let mut n = 1;
    while target.exists() {
        target = previous.join(format!("{name}.{stamp}-{n}.log"));
        n += 1;
    }
    archive_file(path, &target)?;
    let prefix = format!("{name}.");
    let mut kept: Vec<PathBuf> = fs::read_dir(&previous)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".log"))
        })
        .collect();
    kept.sort();
    while kept.len() > max_archives {
        let _ = fs::remove_file(kept.remove(0));
    }
    Ok(())
}

/// Lines queued per output before new ones are dropped (and counted) instead of blocking.
const QUEUED_LINES: usize = 65_536;
/// Bytes collected from the queue into one file write.
const WRITE_BATCH_BYTES: usize = 64 * 1024;

enum LogMsg {
    Line(Vec<u8>),
    Flush(SyncSender<()>),
}

#[derive(Clone)]
struct AsyncWriter {
    tx: SyncSender<LogMsg>,
    dropped: Arc<AtomicU64>,
}

static OUTPUTS: OnceLock<Vec<SyncSender<LogMsg>>> = OnceLock::new();

impl AsyncWriter {
    fn new(name: &str, output: impl Write + Send + 'static) -> io::Result<Self> {
        let (tx, rx) = mpsc::sync_channel(QUEUED_LINES);
        let dropped = Arc::new(AtomicU64::new(0));
        let worker_dropped = dropped.clone();
        std::thread::Builder::new()
            .name(format!("log-{name}"))
            .spawn(move || write_loop(output, rx, worker_dropped))?;
        Ok(Self { tx, dropped })
    }
}

fn write_loop(mut output: impl Write, rx: Receiver<LogMsg>, dropped: Arc<AtomicU64>) {
    let mut batch = Vec::with_capacity(WRITE_BATCH_BYTES);
    while let Ok(first) = rx.recv() {
        let mut next = Some(first);
        let mut flush = None;
        while let Some(msg) = next.take() {
            match msg {
                LogMsg::Line(line) => batch.extend_from_slice(&line),
                LogMsg::Flush(ack) => {
                    flush = Some(ack);
                    break;
                }
            }
            if batch.len() < WRITE_BATCH_BYTES {
                next = rx.try_recv().ok();
            }
        }
        let lost = dropped.swap(0, Ordering::Relaxed);
        if lost > 0 {
            let _ = writeln!(
                batch,
                "{} [WARN] logging - {lost} log lines dropped (log queue full)",
                Local::now().format(time_format())
            );
        }
        if !batch.is_empty() {
            let _ = output.write_all(&batch);
            batch.clear();
        }
        if let Some(ack) = flush {
            let _ = output.flush();
            let _ = ack.send(());
        }
    }
}

/// Waits up to two seconds for all outputs to drain lines queued before the flush.
pub fn flush() {
    if let Some(outputs) = OUTPUTS.get() {
        flush_outputs(outputs, Duration::from_secs(2));
    }
}

fn flush_outputs(outputs: &[SyncSender<LogMsg>], timeout: Duration) {
    let deadline = Instant::now() + timeout;
    let mut requests = Vec::new();
    let mut acks = Vec::new();
    for tx in outputs {
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        requests.push((tx, LogMsg::Flush(ack_tx)));
        acks.push(ack_rx);
    }
    // Queue the flush for every sink independently. A stalled console must not keep the
    // file workers from receiving their flush requests.
    while !requests.is_empty() {
        let mut full = Vec::new();
        for (tx, msg) in requests.drain(..) {
            if let Err(TrySendError::Full(msg)) = tx.try_send(msg) {
                full.push((tx, msg));
            }
        }
        if full.is_empty() || Instant::now() >= deadline {
            break;
        }
        requests = full;
        std::thread::sleep(Duration::from_millis(1));
    }
    for ack in acks {
        let _ = ack.recv_timeout(deadline.saturating_duration_since(Instant::now()));
    }
}

impl Write for AsyncWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Err(TrySendError::Full(_)) = self.tx.try_send(LogMsg::Line(buf.to_vec())) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for AsyncWriter {
    type Writer = Self;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// Installs the global subscriber with the NLog targets under `base_dir/Logs`, and the crash
/// reporter ([`crate::crash`]). If the log directory cannot be created, only the console
/// target is installed (and a warning logged).
pub fn init(base_dir: &Path) {
    let env = std::env::var("RUST_LOG").ok().filter(|s| !s.is_empty());
    let filter = |default: LevelFilter| match &env {
        Some(s) => EnvFilter::new(s),
        None => EnvFilter::default().add_directive(default.into()),
    };

    let mut outputs = Vec::new();
    let console = AsyncWriter::new("console", io::stdout())
        .ok()
        .map(|writer| {
            outputs.push(writer.tx.clone());
            tracing_subscriber::fmt::layer()
                .event_format(NlogFormat)
                .with_writer(writer)
                .with_filter(filter(LevelFilter::INFO))
        });

    let logs = base_dir.join("Logs");
    let rotation = Rotation::from_env();
    let file = |name| AsyncWriter::new(name, DailyFile::new(&logs, name, rotation)?);
    match file("Server").and_then(|server| file("Error").map(|error| (server, error))) {
        Ok((server, error)) => {
            outputs.extend([server.tx.clone(), error.tx.clone()]);
            let server_layer = tracing_subscriber::fmt::layer()
                .event_format(NlogFormat)
                .with_ansi(false)
                .with_writer(server)
                .with_filter(filter(LevelFilter::INFO))
                .with_filter(filter_fn(|m| *m.level() != Level::ERROR));
            let error_layer = tracing_subscriber::fmt::layer()
                .event_format(NlogFormat)
                .with_ansi(false)
                .with_writer(error)
                .with_filter(filter(LevelFilter::ERROR))
                .with_filter(LevelFilter::ERROR);
            let _ = tracing_subscriber::registry()
                .with(console)
                .with(server_layer)
                .with(error_layer)
                .try_init();
        }
        Err(e) => {
            let _ = tracing_subscriber::registry().with(console).try_init();
            tracing::warn!("File logging disabled ({}): {e}", logs.display());
        }
    }
    let _ = OUTPUTS.set(outputs);
    crate::crash::install(&logs);
    tracing::info!("Logging to {}", logs.display());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn millisecond_timestamps_are_opt_in() {
        // Default: unchanged.
        assert_eq!(timestamp_format(false), "%H:%M:%S");
        assert!(!fractional_requested(None));
        for off in ["", "0", "false", "no", "2", "on"] {
            assert!(!fractional_requested(Some(off)), "{off:?}");
        }
        for on in ["1", " 1 ", "true", "TRUE", "True"] {
            assert!(fractional_requested(Some(on)), "{on:?}");
        }
        // The two formats on a fixed time of day.
        let t = chrono::NaiveTime::from_hms_micro_opt(1, 2, 3, 456_789).unwrap();
        assert_eq!(t.format(timestamp_format(false)).to_string(), "01:02:03");
        assert_eq!(
            t.format(timestamp_format(true)).to_string(),
            "01:02:03.456789"
        );
        // Whole seconds still print six digits, so every line has the same width.
        let whole = chrono::NaiveTime::from_hms_micro_opt(23, 59, 59, 0).unwrap();
        assert_eq!(
            whole.format(timestamp_format(true)).to_string(),
            "23:59:59.000000"
        );
        // The process-wide choice follows the environment variable as it was at first use.
        let expected = timestamp_format(fractional_requested(
            std::env::var(LOG_MS_ENV).ok().as_deref(),
        ));
        assert_eq!(time_format(), expected);
    }

    fn temp_logs(test: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("aaemu-log-test-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn startup_keeps_previous_and_daily_archives() {
        let dir = temp_logs("daily");
        fs::write(dir.join("Server.log"), "old").unwrap();
        for d in 1..=12 {
            fs::write(dir.join(format!("Server.2026-01-{d:02}.log")), "a").unwrap();
        }
        let mut f = DailyFile::new(
            &dir,
            "Server",
            Rotation {
                max_bytes: MAX_FILE_BYTES,
                archives: MAX_ARCHIVE_FILES,
            },
        )
        .unwrap();
        assert!(!dir.join("Server.log").exists(), "previous run moved away");
        let previous: Vec<_> = fs::read_dir(dir.join("Previous"))
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(previous.len(), 1);
        assert_eq!(fs::read_to_string(previous[0].path()).unwrap(), "old");
        f.write_all(b"line\n").unwrap();
        f.day = NaiveDate::from_ymd_opt(2026, 2, 1).unwrap();
        f.write_all(b"today\n").unwrap();
        let archives = f.archives();
        assert_eq!(archives.len(), MAX_ARCHIVE_FILES);
        assert_eq!(
            archives.last().unwrap().1.file_name().unwrap(),
            "Server.2026-02-01.log"
        );
        assert_eq!(
            fs::read_to_string(&archives.last().unwrap().1).unwrap(),
            "line\n"
        );
        drop(f);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn batched_size_rotation_keeps_newest_archives_and_caps_oversized_lines() {
        let dir = temp_logs("size");
        let mut file = DailyFile::new(
            &dir,
            "Server",
            Rotation {
                max_bytes: 128,
                archives: 2,
            },
        )
        .unwrap();
        let batch: String = (0..5)
            .map(|n| format!("line {n} {}\n", "x".repeat(80)))
            .collect();
        file.write_all(batch.as_bytes()).unwrap();
        let archives = file.archives();
        assert_eq!(archives.len(), 2);
        assert!(fs::read_to_string(&archives[0].1)
            .unwrap()
            .starts_with("line 2"));
        assert!(fs::read_to_string(&archives[1].1)
            .unwrap()
            .starts_with("line 3"));
        assert!(fs::read_to_string(file.current())
            .unwrap()
            .starts_with("line 4"));
        file.write_all(format!("{}\nfinal\n", "\u{20ac}".repeat(70)).as_bytes())
            .unwrap();
        for path in file
            .archives()
            .into_iter()
            .map(|(_, path)| path)
            .chain([file.current()])
        {
            assert!(fs::metadata(&path).unwrap().len() <= 128);
            fs::read_to_string(path).unwrap();
        }
        let last = file.archives().pop().unwrap().1;
        assert!(fs::read_to_string(last)
            .unwrap()
            .ends_with(" [log line truncated]\n"));
        assert_eq!(fs::read_to_string(file.current()).unwrap(), "final\n");
        drop(file);
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn size_rotation_works_while_a_reader_denies_renames() {
        use std::os::windows::fs::OpenOptionsExt;
        const SHARE_READ_WRITE: u32 = 0x1 | 0x2;
        let dir = temp_logs("open-reader");
        let mut file = DailyFile::new(
            &dir,
            "Server",
            Rotation {
                max_bytes: 128,
                archives: 2,
            },
        )
        .unwrap();
        let first = format!("{}\n", "a".repeat(100));
        let second = format!("{}\n", "b".repeat(100));
        file.write_all(first.as_bytes()).unwrap();
        let reader = OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ_WRITE)
            .open(file.current())
            .unwrap();

        file.write_all(second.as_bytes()).unwrap();
        assert_eq!(fs::read_to_string(&file.archives()[0].1).unwrap(), first);
        assert_eq!(fs::read_to_string(file.current()).unwrap(), second);
        drop(reader);
        drop(file);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn full_queue_counts_drops_and_worker_reports_them_on_flush() {
        let (tx, rx) = mpsc::sync_channel(1);
        let dropped = Arc::new(AtomicU64::new(0));
        let mut writer = AsyncWriter {
            tx,
            dropped: dropped.clone(),
        };
        writer.write_all(b"queued\n").unwrap();
        writer.write_all(b"dropped 1\n").unwrap();
        writer.write_all(b"dropped 2\n").unwrap();
        assert_eq!(dropped.load(Ordering::Relaxed), 2);

        let mut output = Vec::new();
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| write_loop(&mut output, rx, dropped.clone()));
            // A full, unserviced sink must not block the worker from flushing.
            let (stalled, _rx) = mpsc::sync_channel(0);
            flush_outputs(&[stalled, writer.tx.clone()], Duration::from_millis(100));
            drop(writer);
            worker.join().unwrap();
        });
        let output = String::from_utf8(output).unwrap();
        assert!(output.starts_with("queued\n"));
        assert!(output.contains("[WARN] logging - 2 log lines dropped (log queue full)"));
        assert!(!output.contains("dropped 1"));
        assert_eq!(dropped.load(Ordering::Relaxed), 0);
    }
}
