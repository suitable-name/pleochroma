//! The coordinator's log: two `tracing` layers, the ring the Log page reads and the daily
//! files.
//!
//! - [`ring_layer`] formats every event once into a [`LogLine`] (one clock read, one scrub),
//!   keeps the last [`RING_CAPACITY`] lines in a process-wide ring and hands each new line to
//!   every receiver made by [`subscribe_with_backlog`] (receivers that were dropped are pruned on the next
//!   line).
//! - [`file_layer`] starts a writer thread that appends the same lines (handed over by the ring
//!   layer, [`RingLayer::with_file`]) to `coordinator-YYYY-MM-DD.log` in a folder, one file per
//!   day (UTC), buffered and flushed per batch, at most [`MAX_FILE_BYTES`] a day, and deletes
//!   files older than [`KEEP_DAYS`] days at start and again each time the day changes. A
//!   logging thread never waits for the disk.
//! - [`scrub`] runs over every message before it is stored. A pairing token, a pairing link
//!   and a private key never reach the ring or a file, even if some code path logged one by
//!   mistake. Fields named like a secret are replaced as well.
//!
//! The hub (ring and receivers) is this file; the layers and the formatting are in `layers`,
//! the dates and file names in `dates` and the scrubber in `scrub`.
//!
//! # Installing the layers
//!
//! The layer works with any subscriber, so it goes on the registry beside the usual output. The
//! file writer is optional; when its folder cannot be written the error is the caller's to log
//! once the subscriber is up:
//!
//! ```text
//! use tracing_subscriber::{EnvFilter, layer::SubscriberExt, util::SubscriberInitExt};
//! // The one layer also prints the scrubbed line to the console (`with_console`), so no `fmt`
//! // layer is added: the text is built and scrubbed once for the console, the ring and the file.
//! let ring = pleochroma_worker::settings::log::ring_layer().with_console(stream);
//! let ring = match pleochroma_worker::settings::log::file_layer(&log_dir) {
//!     Ok(sink) => ring.with_file(sink),
//!     Err(error) => ring, // log `error` as a warning after try_init
//! };
//! tracing_subscriber::registry()
//!     .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
//!     .with(ring)
//!     .try_init()
//!     .ok();
//! ```
//!
//! The `EnvFilter` added first filters for every layer after it, so the ring and the files see
//! what the filter lets through (the default `info` keeps debug lines out).

use pleochroma_net::admin::status::{LogCursor, LogLevel, LogLine};
use std::{
    collections::VecDeque,
    sync::{
        Mutex, MutexGuard, OnceLock,
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    time::{SystemTime, UNIX_EPOCH},
};

/// How many lines the ring keeps.
pub const RING_CAPACITY: usize = 5000;

/// How many unread lines one [`subscribe_with_backlog`] receiver holds before it starts missing lines.
pub const SUBSCRIBER_CAPACITY: usize = 2048;

/// How many whole days of files are kept besides today's.
pub const KEEP_DAYS: i64 = 14;

mod dates;
mod layers;
mod scrub;

pub use dates::clock;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use layers::forget_written_dir;
pub use layers::{
    FileSink, MAX_FILE_BYTES, MAX_MESSAGE_BYTES, RingLayer, WRITER_THREAD, disk_usage, file_layer,
    log_dir, plain_text, ring_layer, written_dir,
};
pub use scrub::scrub;
use scrub::secret_field;

#[cfg(test)]
use dates::{civil_from_days, days_from_civil, file_name, parse_file_day};

/// The ring and the receivers waiting for new lines.
struct Hub {
    ring: VecDeque<LogLine>,
    subscribers: Vec<SyncSender<LogLine>>,
    /// The sequence number the next line gets.
    next_seq: u64,
}

/// The process-wide ring.
static HUB: Mutex<Hub> = Mutex::new(Hub::new());

/// The id of this run of the process (see [`LogLine::run`]): never 0, and different for each
/// start of the process, so a reader can tell that the sequence numbers began again.
#[must_use]
pub fn run_id() -> u64 {
    static RUN: OnceLock<u64> = OnceLock::new();
    *RUN.get_or_init(|| {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        // Fold the process id in, so two coordinators started in the same instant differ too.
        let folded = u64::try_from(nanos & u128::from(u64::MAX)).unwrap_or(0)
            ^ u64::from(std::process::id()).rotate_left(40);
        folded.max(1)
    })
}

/// Locks the hub. A poisoned lock still holds a usable ring.
fn hub() -> MutexGuard<'static, Hub> {
    crate::blocks::lock::lock(&HUB)
}

impl Hub {
    /// An empty hub whose first line gets sequence number 1.
    const fn new() -> Self {
        Self {
            ring: VecDeque::new(),
            subscribers: Vec::new(),
            next_seq: 1,
        }
    }

    /// Numbers `line`, adds it to the ring and sends it to every live receiver.
    fn take_in(&mut self, mut line: LogLine) {
        // Numbered under the lock, so the ring and every receiver see the numbers in order.
        line.run = run_id();
        line.seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        // A full receiver misses this line but stays; only a dropped receiver is pruned.
        self.subscribers.retain(|tx| {
            !matches!(
                tx.try_send(line.clone()),
                Err(TrySendError::Disconnected(_))
            )
        });
        if self.ring.len() >= RING_CAPACITY {
            self.ring.pop_front();
        }
        self.ring.push_back(line);
    }

    /// The last `limit` lines at `min` or more severe, oldest first. With `after`, only the
    /// lines after that cursor, when it is from this run of the process; a cursor of another
    /// run selects the whole ring.
    fn backlog(&self, min: LogLevel, limit: usize, after: Option<LogCursor>) -> Vec<LogLine> {
        let held = after.filter(|cursor| cursor.run == run_id());
        let mut lines: Vec<LogLine> = self
            .ring
            .iter()
            .rev()
            .take_while(|line| held.is_none_or(|cursor| line.seq > cursor.seq))
            .filter(|line| line.level.passes(min))
            .take(limit)
            .cloned()
            .collect();
        lines.reverse();
        lines
    }
}

/// Adds a line to the ring and sends it to every live receiver.
fn publish(line: LogLine) {
    hub().take_in(line);
}

/// The last `limit` lines at `min` or more severe, oldest first.
#[must_use]
pub fn recent(min: tracing::Level, limit: usize) -> Vec<LogLine> {
    hub().backlog(LogLevel::from(min), limit, None)
}

/// A receiver of every line logged from now on. Drop it to stop; the ring forgets it when the
/// next line is logged.
///
/// The receiver holds at most [`SUBSCRIBER_CAPACITY`] unread lines; a receiver that falls
/// further behind misses the lines logged meanwhile (the ring still has them).
#[cfg(test)]
#[must_use]
pub fn subscribe() -> Receiver<LogLine> {
    let (tx, rx) = mpsc::sync_channel(SUBSCRIBER_CAPACITY);
    hub().subscribers.push(tx);
    rx
}

/// [`recent`] and a receiver of every later line in one step: the backlog and a receiver that continues it with
/// no line lost or repeated between the two.
///
/// With `after` (the last line the reader already holds) the backlog is only the lines after
/// it, as long as the cursor is from this run of the process; a cursor of another run (the
/// process restarted) gets the whole backlog.
#[must_use]
pub fn subscribe_with_backlog(
    min: tracing::Level,
    limit: usize,
    after: Option<LogCursor>,
) -> (Vec<LogLine>, Receiver<LogLine>) {
    let (tx, rx) = mpsc::sync_channel(SUBSCRIBER_CAPACITY);
    let mut hub = hub();
    hub.subscribers.push(tx);
    let backlog = hub.backlog(LogLevel::from(min), limit, after);
    drop(hub);
    (backlog, rx)
}

#[cfg(test)]
mod cursor_tests;

#[cfg(test)]
mod scrub_tests;

#[cfg(test)]
mod tests {
    use super::{
        scrub_tests::{sample_link, sample_pem, sample_token},
        *,
    };
    use tracing_subscriber::layer::SubscriberExt;

    #[test]
    fn dates_round_trip() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 11_017);
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        for day in (-800..40_000).step_by(37) {
            let (y, m, d) = civil_from_days(day);
            assert_eq!(days_from_civil(y, m, d), day);
        }
        assert_eq!(
            civil_from_days(days_from_civil(2026, 11, 16)),
            (2026, 11, 16)
        );
    }

    #[test]
    fn file_names_parse_back() {
        let day = days_from_civil(2026, 11, 16);
        assert_eq!(file_name(day), "coordinator-2026-11-16.log");
        assert_eq!(parse_file_day("coordinator-2026-11-16.log"), Some(day));
        assert_eq!(parse_file_day("coordinator-2026-13-16.log"), None);
        assert_eq!(parse_file_day("coordinator-2026-11-16.log.bak"), None);
        assert_eq!(parse_file_day("notes.txt"), None);
    }

    #[test]
    fn clock_is_time_of_day() {
        assert_eq!(clock(14 * 3600 + 2 * 60 + 7), "14:02:07");
        assert_eq!(clock(86_400 + 5), "00:00:05");
    }

    /// Events that carry secrets (as text or as fields) reach neither the ring nor a receiver
    /// with them in it.
    #[test]
    fn events_never_carry_secrets() {
        const MARKER: &str = "s4l-secret-test";
        let rx = subscribe();
        let token = sample_token();
        let link = sample_link();
        let pem = sample_pem();
        let subscriber = tracing_subscriber::registry().with(ring_layer());
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!("{MARKER} token {token}");
            tracing::warn!("{MARKER} link {link}");
            tracing::error!("{MARKER} key {pem}");
            tracing::info!(pairing_token = %token, secret = "hunter2", "{MARKER} fields");
            tracing::info!(device = "S23", "{MARKER} harmless");
        });
        let lines: Vec<LogLine> = rx
            .try_iter()
            .filter(|l| l.message.contains(MARKER))
            .collect();
        assert_eq!(lines.len(), 5);
        for line in &lines {
            for secret in [
                "GW1-ABCDEFGH",
                "WXYZ234567",
                "pleochroma://pair?v",
                "host=192",
                "BEGIN PRIVATE",
                "MIIEvQ",
                "Zm9vYmFy",
                "hunter2",
            ] {
                assert!(
                    !line.message.contains(secret),
                    "{secret} in {}",
                    line.message
                );
            }
        }
        assert!(lines[3].message.contains("pairing_token=<removed>"));
        assert!(lines[4].message.contains("device=\"S23\""));
        assert_eq!(lines[2].level, LogLevel::Error);
        assert_eq!(lines[0].target, module_path!());
    }

    /// The ring keeps the newest lines, a backlog filters by level and returns oldest first, and
    /// a receiver made with a backlog continues it without a gap.
    ///
    /// It runs on a hub of its own: a flood of more than the ring's capacity into the process-wide
    /// hub filled the receivers of the tests that run beside it and evicted their lines (the
    /// secrets test then missed lines). With its own hub the counts are exact and nothing else
    /// can change them.
    #[test]
    fn ring_keeps_the_newest_and_filters_by_level() {
        const MARKER: &str = "s4l-ring-test";
        let mut hub = Hub::new();
        let line = |i: usize, level: LogLevel| LogLine {
            run: 0,
            seq: 0,
            time: 1,
            level,
            target: "t".to_owned(),
            message: format!("{MARKER}-{i}"),
        };
        for i in 0..RING_CAPACITY + 10 {
            let level = if i % 100 == 0 {
                LogLevel::Warn
            } else {
                LogLevel::Info
            };
            hub.take_in(line(i, level));
        }
        let ours = |lines: Vec<LogLine>| -> Vec<usize> {
            lines
                .iter()
                .filter_map(|l| {
                    l.message
                        .strip_prefix(MARKER)?
                        .strip_prefix('-')?
                        .parse()
                        .ok()
                })
                .collect()
        };
        let trace = LogLevel::from(tracing::Level::TRACE);
        let all = ours(hub.backlog(trace, RING_CAPACITY * 2, None));
        assert_eq!(all.len(), RING_CAPACITY, "the ring is full and no fuller");
        assert_eq!(all.first(), Some(&10), "the ten oldest lines were dropped");
        assert_eq!(all.last(), Some(&(RING_CAPACITY + 9)));
        assert!(all.windows(2).all(|w| w[0] < w[1]));
        let warns = ours(hub.backlog(LogLevel::from(tracing::Level::WARN), RING_CAPACITY, None));
        assert!(!warns.is_empty() && warns.iter().all(|i| i % 100 == 0));
        assert_eq!(hub.backlog(trace, 3, None).len(), 3);

        // A receiver made with a backlog continues it with no gap and no repeat.
        let (tx, rx) = mpsc::sync_channel(SUBSCRIBER_CAPACITY);
        hub.subscribers.push(tx);
        let backlog = hub.backlog(LogLevel::from(tracing::Level::INFO), 5, None);
        assert_eq!(backlog.len(), 5);
        hub.take_in(line(999_999, LogLevel::Info));
        let next: Vec<LogLine> = rx.try_iter().collect();
        assert_eq!(next.len(), 1);
        assert!(next[0].message.ends_with("999999"));
        assert_eq!(next[0].seq, backlog.last().map_or(0, |l| l.seq) + 1);
        // A dropped receiver is pruned by the next line.
        drop(rx);
        hub.take_in(line(999_998, LogLevel::Info));
        assert!(hub.subscribers.is_empty());
    }

    /// The file-name dates come from the `time` crate; a date that does not exist is no
    /// log file (it was once read as a day 0 and deleted as ancient).
    #[test]
    fn a_file_name_with_an_impossible_date_is_no_log_file() {
        assert_eq!(parse_file_day("coordinator-2026-02-31.log"), None);
        assert_eq!(
            parse_file_day("coordinator-2024-02-29.log"),
            Some(days_from_civil(2024, 2, 29))
        );
    }
}
