//! The pure deadline logic behind `bridge::preview_render::render_view_remote_checked`:
//! how a catalogue-preview batch decides that a remote request has stopped being worth
//! waiting for, and the typed reason it reports when it gives up.
//!
//! The transport's own liveness rule is silence-based (`connection::LIVENESS_TIMEOUT`),
//! and a coordinator emits a `PROGRESS` heartbeat every couple of seconds whether or not
//! its tracer advances -- so a coordinator that wedges or crawls while heartbeating never
//! looks silent. The only signal that separates "slow but working" from "wedged" is a
//! reported number actually moving, finished samples or finished image rows ([`WorkCount`]),
//! which is what [`ProgressWatch`] tracks.
//! No sockets and no UI live here so the rule is testable with a synthetic clock.

use crate::bridge::remote::RemoteRefusal;
use std::{
    fmt,
    time::{Duration, Instant},
};

/// How long the reported samples and image rows may both stay put before a remote preview
/// request is abandoned. A 160x160 preview finishes in about a second, so a minute without a
/// single new sample or row is a wedge, not a slow render; heartbeats alone do not reset it.
pub const PREVIEW_PROGRESS_STALL: Duration = Duration::from_secs(60);

/// Hard cap on one remote preview request, however steadily it reports progress -- the
/// backstop for a remote that advances so slowly it is worse than rendering locally.
pub const PREVIEW_REMOTE_MAX_WALL: Duration = Duration::from_secs(300);

/// How long the caller waits for the remote to acknowledge a `CANCEL` (any terminal
/// update) before it stops waiting and reports the shortfall anyway. A wedged coordinator
/// never answers, and the batch must not hang behind it.
pub const PREVIEW_CANCEL_ACK_WAIT: Duration = Duration::from_secs(10);

/// Why a remote preview render did not produce an image. Carried to the batch's remote
/// lane so its failure policy (backoff, toast, local retry) and the log can say what
/// actually happened instead of collapsing everything into `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteShortfall {
    /// The attempt failed: connection, handshake, a transport error mid-stream, or a
    /// server `ERROR`. Holds the message the transport reported.
    Failed(String),
    /// The server is a plain worker that does not implement what was asked.
    Unsupported(String),
    /// The request ended cancelled -- by the batch's own Cancel, not by a deadline.
    Cancelled,
    /// Neither the reported `samples_done` nor the rows advanced for the stall window.
    Stalled {
        /// The last `samples_done` the remote reported.
        samples_done: u32,
        /// How long that count had been unchanged.
        stalled_for: Duration,
    },
    /// The request outlived the wall-clock cap, even if it kept reporting progress.
    WallClock {
        /// The last `samples_done` the remote reported.
        samples_done: u32,
        /// Time since the request was issued.
        elapsed: Duration,
    },
    /// The remote only ever reported `Preparing`: its graphics card shader build did not
    /// finish within [`PREVIEW_PREPARING_MAX`].
    PreparingStuck {
        /// How long the remote had been preparing.
        preparing_for: Duration,
    },
    /// The request finished, but with fewer samples than the preview asked for.
    ShortSamples {
        /// Samples the accumulator holds.
        done: u32,
        /// Samples the preview asked for.
        wanted: u32,
    },
    /// The update channel closed without a terminal update -- the one-shot thread died.
    Disconnected,
    /// The picture may not be drawn by a remote at all; nothing was sent.
    Refused(RemoteRefusal),
}

impl fmt::Display for RemoteShortfall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Failed(message) => write!(f, "remote render failed: {message}"),
            Self::Unsupported(message) => {
                write!(f, "remote does not support this request: {message}")
            }
            Self::Cancelled => write!(f, "remote render was cancelled"),
            Self::Stalled {
                samples_done,
                stalled_for,
            } => write!(
                f,
                "remote render stalled at {samples_done} sample(s) for {stalled_for:.0?}"
            ),
            Self::WallClock {
                samples_done,
                elapsed,
            } => write!(
                f,
                "remote render exceeded its time limit ({elapsed:.0?}, {samples_done} sample(s) done)"
            ),
            Self::PreparingStuck { preparing_for } => write!(
                f,
                "the remote computer's graphics card shader build did not finish \
                 ({preparing_for:.0?} preparing)"
            ),
            Self::ShortSamples { done, wanted } => {
                write!(f, "remote render returned {done} of {wanted} sample(s)")
            }
            Self::Disconnected => write!(f, "remote render thread ended without a result"),
            Self::Refused(refusal) => {
                write!(f, "not sent to the coordinator: {}", refusal.reason())
            }
        }
    }
}

/// The longest a remote may report only `Preparing` (its graphics card building the shader
/// cache) before it is given up on. Generous: a first build on a coordinator can take
/// minutes, but a remote stuck preparing forever must still end.
pub const PREVIEW_PREPARING_MAX: Duration = Duration::from_mins(20);

/// Time a remote spends in `Preparing`, kept apart from real work: it is credited back to the
/// wall-clock cap (a first shader build must not use up the preview's time) and bounded by
/// [`PREVIEW_PREPARING_MAX`] on its own. Times are passed in, never read.
#[derive(Debug, Clone, Copy)]
pub struct PreparingClock {
    credit: Duration,
    phase: Phase,
}

/// Where the request is: before its first progress, or past it.
#[derive(Debug, Clone, Copy)]
enum Phase {
    /// No progress yet: the time of the last event, and when the first `Preparing` came.
    Preparing {
        last_seen: Instant,
        since: Option<Instant>,
    },
    /// The first progress has arrived.
    Tracing,
}

impl PreparingClock {
    /// Starts at `now` with nothing credited.
    #[must_use]
    pub const fn new(now: Instant) -> Self {
        Self {
            credit: Duration::ZERO,
            phase: Phase::Preparing {
                last_seen: now,
                since: None,
            },
        }
    }

    /// A `Preparing` report arrived. Before the first progress the time since the last event
    /// was spent preparing: it is credited and the answer is `true`. After it the report says
    /// nothing, and the answer is `false`.
    #[must_use]
    pub fn preparing(&mut self, now: Instant) -> bool {
        let Phase::Preparing { last_seen, since } = &mut self.phase else {
            return false;
        };
        self.credit += now.saturating_duration_since(*last_seen);
        *last_seen = now;
        since.get_or_insert(now);
        true
    }

    /// Real progress arrived: the preparing time is over for good.
    pub const fn advanced(&mut self) {
        self.phase = Phase::Tracing;
    }

    /// The time credited back to the wall-clock cap.
    #[must_use]
    pub const fn credit(&self) -> Duration {
        self.credit
    }

    /// How long the preparing time has lasted, once past [`PREVIEW_PREPARING_MAX`]; `None`
    /// after the first progress.
    #[must_use]
    pub fn stuck_for(&self, now: Instant) -> Option<Duration> {
        let Phase::Preparing { since, .. } = self.phase else {
            return None;
        };
        let spell = now.saturating_duration_since(since?);
        (spell > PREVIEW_PREPARING_MAX).then_some(spell)
    }
}

/// The work a remote has reported: finished samples, and image rows finished inside a picture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorkCount {
    samples: u32,
    rows: u64,
}

impl WorkCount {
    /// Takes a report and says whether either number grew. Neither ever falls.
    pub const fn advance(&mut self, samples: u32, rows: u64) -> bool {
        let grew = samples > self.samples || rows > self.rows;
        if samples > self.samples {
            self.samples = samples;
        }
        if rows > self.rows {
            self.rows = rows;
        }
        grew
    }

    /// The finished samples.
    #[must_use]
    pub const fn samples(self) -> u32 {
        self.samples
    }
}

/// Tracks one remote request's progress against a stall window and a wall-clock cap.
/// Times are passed in, never read, so tests drive it with a synthetic clock.
#[derive(Debug, Clone, Copy)]
pub struct ProgressWatch {
    started: Instant,
    last_advance: Instant,
    work: WorkCount,
    preparing: PreparingClock,
}

impl ProgressWatch {
    /// Starts watching a request issued at `now`; both clocks begin here.
    #[must_use]
    pub const fn new(now: Instant) -> Self {
        Self {
            started: now,
            last_advance: now,
            work: WorkCount {
                samples: 0,
                rows: 0,
            },
            preparing: PreparingClock::new(now),
        }
    }

    /// Records a report of samples and rows; only growth of either resets the stall clock. A
    /// repeated report is exactly what a heartbeating-but-wedged remote sends.
    pub const fn observe(&mut self, samples_done: u32, rows_done: u64, now: Instant) {
        if self.work.advance(samples_done, rows_done) {
            self.last_advance = now;
            self.preparing.advanced();
        }
    }

    /// Records a `Preparing` report. Before the first progress the remote builds its shader
    /// cache, and that time is credited. After it a `Preparing` report says nothing about the
    /// trace: it restarts no clock. A remote that only ever prepares ends at
    /// [`PREVIEW_PREPARING_MAX`].
    pub fn preparing(&mut self, now: Instant) {
        if self.preparing.preparing(now) {
            self.last_advance = now;
        }
    }

    /// `Some(shortfall)` once `now` is past the wall deadline or the stall deadline
    /// (the wall cap wins when both apply); `None` while both still have room. The
    /// bounds are strict: exactly at a limit is still within it.
    #[must_use]
    pub fn verdict(
        &self,
        now: Instant,
        stall: Duration,
        wall: Duration,
    ) -> Option<RemoteShortfall> {
        let elapsed = now
            .saturating_duration_since(self.started)
            .saturating_sub(self.preparing.credit());
        if elapsed > wall {
            return Some(RemoteShortfall::WallClock {
                samples_done: self.work.samples(),
                elapsed,
            });
        }
        if let Some(preparing_for) = self.preparing.stuck_for(now) {
            return Some(RemoteShortfall::PreparingStuck { preparing_for });
        }
        let stalled_for = now.saturating_duration_since(self.last_advance);
        (stalled_for > stall).then_some(RemoteShortfall::Stalled {
            samples_done: self.work.samples(),
            stalled_for,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STALL: Duration = Duration::from_secs(60);
    const WALL: Duration = Duration::from_secs(300);

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn a_larger_samples_done_resets_the_stall_clock() {
        let t0 = Instant::now();
        let mut watch = ProgressWatch::new(t0);
        watch.observe(10, 0, t0 + secs(50));
        // 50 s after t0 the count advanced, so 100 s in is only 50 s stalled.
        assert_eq!(watch.verdict(t0 + secs(100), STALL, WALL), None);
    }

    #[test]
    fn an_equal_report_does_not_reset_the_stall_clock() {
        let t0 = Instant::now();
        let mut watch = ProgressWatch::new(t0);
        watch.observe(10, 7, t0 + secs(5));
        // A heartbeat repeating the same counts, or fewer, must not buy more time.
        watch.observe(10, 7, t0 + secs(60));
        watch.observe(3, 3, t0 + secs(64));
        assert_eq!(
            watch.verdict(t0 + secs(66), STALL, WALL),
            Some(RemoteShortfall::Stalled {
                samples_done: 10,
                stalled_for: secs(61),
            })
        );
    }

    #[test]
    fn growing_rows_keep_a_single_preview_alive() {
        let mut work = WorkCount::default();
        let grew: Vec<bool> = [
            (0, 0),
            (1, 0),
            (1, 0),
            (1, 5),
            (0, 5),
            (0, 6),
            (2, 1),
        ]
        .into_iter()
        .map(|(samples, rows)| work.advance(samples, rows))
        .collect();
        assert_eq!(grew, [false, true, false, true, false, true, true]);
        assert_eq!(work.samples(), 2);

        let t0 = Instant::now();
        let mut watch = ProgressWatch::new(t0);
        for n in 1..=100_u64 {
            watch.observe(10, n, t0 + secs(2 * n));
        }
        assert_eq!(watch.verdict(t0 + secs(200), STALL, WALL), None);
    }

    #[test]
    fn no_advance_past_the_stall_window_is_stalled() {
        let t0 = Instant::now();
        let watch = ProgressWatch::new(t0);
        assert_eq!(
            watch.verdict(t0 + secs(61), STALL, WALL),
            Some(RemoteShortfall::Stalled {
                samples_done: 0,
                stalled_for: secs(61),
            })
        );
    }

    #[test]
    fn total_time_past_the_wall_cap_is_wall_clock_even_with_steady_progress() {
        let t0 = Instant::now();
        let mut watch = ProgressWatch::new(t0);
        for step in 1..=31_u32 {
            watch.observe(step, 0, t0 + secs(u64::from(step) * 10));
        }
        assert_eq!(
            watch.verdict(t0 + secs(310), STALL, WALL),
            Some(RemoteShortfall::WallClock {
                samples_done: 31,
                elapsed: secs(310),
            })
        );
    }

    #[test]
    fn verdict_is_none_just_under_either_bound() {
        let t0 = Instant::now();
        let mut watch = ProgressWatch::new(t0);
        assert_eq!(watch.verdict(t0 + secs(60), STALL, WALL), None);
        // Progress at 250 s keeps the stall clock fresh, leaving only the wall bound.
        watch.observe(1, 0, t0 + secs(250));
        assert_eq!(watch.verdict(t0 + secs(300), STALL, WALL), None);
        assert!(watch.verdict(t0 + secs(301), STALL, WALL).is_some());
    }

    #[test]
    fn preparing_time_does_not_use_up_the_wall_cap() {
        let t0 = Instant::now();
        let mut watch = ProgressWatch::new(t0);
        // 400 s of shader build, reported every 2 s, then real samples.
        for tick in 1..=200_u64 {
            watch.preparing(t0 + secs(tick * 2));
        }
        watch.observe(1, 0, t0 + secs(402));
        // 450 s since the request, 400 s of it preparing: 50 s of work against the 300 s cap.
        assert_eq!(watch.verdict(t0 + secs(450), STALL, WALL), None);
        assert!(matches!(
            watch.verdict(t0 + secs(402 + 301), STALL, WALL),
            Some(RemoteShortfall::WallClock { .. })
        ));
    }

    #[test]
    fn a_remote_stuck_preparing_ends_at_the_preparing_cap() {
        let t0 = Instant::now();
        let mut watch = ProgressWatch::new(t0);
        let mut tick = 0;
        while tick < PREVIEW_PREPARING_MAX.as_secs() + 10 {
            tick += 2;
            watch.preparing(t0 + secs(tick));
        }
        assert!(matches!(
            watch.verdict(t0 + secs(tick), STALL, WALL),
            Some(RemoteShortfall::PreparingStuck { .. })
        ));
        // Just under the cap it is still waited for.
        let mut fresh = ProgressWatch::new(t0);
        fresh.preparing(t0 + secs(2));
        fresh.preparing(t0 + secs(1000));
        assert_eq!(fresh.verdict(t0 + secs(1000), STALL, WALL), None);
    }

    #[test]
    fn preparing_after_real_progress_buys_no_time() {
        let t0 = Instant::now();
        for (samples, rows) in [(1, 0), (0, 5)] {
            let mut watch = ProgressWatch::new(t0);
            watch.observe(samples, rows, t0 + secs(10));
            watch.preparing(t0 + secs(60));
            assert_eq!(watch.verdict(t0 + secs(70), STALL, WALL), None);
            assert_eq!(
                watch.verdict(t0 + secs(71), STALL, WALL),
                Some(RemoteShortfall::Stalled {
                    samples_done: samples,
                    stalled_for: secs(61),
                })
            );
            assert_eq!(watch.preparing.credit(), Duration::ZERO);
        }
    }

    #[test]
    fn a_remote_that_mixes_preparing_with_samples_ends_at_the_wall_limit() {
        let t0 = Instant::now();
        let mut watch = ProgressWatch::new(t0);
        for k in 0..6_u32 {
            let at = u64::from(k) * 50;
            watch.observe(k + 1, 0, t0 + secs(1 + at));
            watch.preparing(t0 + secs(50 + at));
        }
        assert_eq!(watch.verdict(t0 + secs(300), STALL, WALL), None);
        assert_eq!(
            watch.verdict(t0 + secs(301), STALL, WALL),
            Some(RemoteShortfall::WallClock {
                samples_done: 6,
                elapsed: secs(301),
            })
        );
    }

    #[test]
    fn the_first_progress_ends_the_preparing_time_for_good() {
        let t0 = Instant::now();
        let mut watch = ProgressWatch::new(t0);
        watch.preparing(t0 + secs(2));
        watch.observe(1, 0, t0 + secs(20));
        watch.preparing(t0 + secs(22));
        assert_eq!(watch.preparing.stuck_for(t0 + secs(22 + 1201)), None);
        assert_eq!(watch.preparing.credit(), secs(2));

        // A heartbeat without growth ends nothing.
        let mut waiting = ProgressWatch::new(t0);
        waiting.preparing(t0 + secs(2));
        waiting.observe(0, 0, t0 + secs(3));
        waiting.preparing(t0 + secs(4));
        assert_eq!(waiting.preparing.credit(), secs(4));
        assert_eq!(
            waiting.preparing.stuck_for(t0 + secs(2 + 1201)),
            Some(secs(1201))
        );
        assert_eq!(waiting.preparing.stuck_for(t0 + secs(2 + 1200)), None);
    }

    #[test]
    fn display_gives_one_human_line_per_variant() {
        let all = [
            RemoteShortfall::Failed("boom".into()),
            RemoteShortfall::Unsupported("nope".into()),
            RemoteShortfall::Cancelled,
            RemoteShortfall::Stalled {
                samples_done: 4,
                stalled_for: secs(61),
            },
            RemoteShortfall::WallClock {
                samples_done: 4,
                elapsed: secs(301),
            },
            RemoteShortfall::PreparingStuck {
                preparing_for: secs(1201),
            },
            RemoteShortfall::ShortSamples { done: 1, wanted: 2 },
            RemoteShortfall::Disconnected,
            RemoteShortfall::Refused(RemoteRefusal::HdrEnvironment),
        ];
        for shortfall in &all {
            let line = shortfall.to_string();
            assert!(!line.is_empty() && !line.contains('\n'), "{line:?}");
        }
        assert_eq!(
            RemoteShortfall::Refused(RemoteRefusal::HdrEnvironment).to_string(),
            "not sent to the coordinator: The coordinator does not support HDR maps."
        );
    }
}
