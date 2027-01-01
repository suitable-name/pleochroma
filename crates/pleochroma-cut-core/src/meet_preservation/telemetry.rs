//! Observational counters only: never participate in candidate acceptance or ordering.
//!
//! # Work that may be thrown away
//!
//! A search that evaluates decisions ahead of time does not know yet which of them it will
//! use. Such a decision counts into a telemetry of its own (`Telemetry::counting_into`, which
//! holds for the calling thread; a thread started inside it takes `Telemetry::sink` along),
//! and only a decision the search uses is added to the run's counters (`Telemetry::absorb`).
//! The counters of a run are therefore those of the work it used, whatever was computed
//! beside it.

use std::{
    cell::RefCell,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

thread_local! {
    /// Where this thread's counts go instead of the telemetry they are reported to.
    static SINK: RefCell<Option<Arc<Telemetry>>> = const { RefCell::new(None) };
}

/// Puts the calling thread's sink back when it drops.
struct SinkGuard(Option<Arc<Telemetry>>);

impl Drop for SinkGuard {
    fn drop(&mut self) {
        SINK.with(|sink| *sink.borrow_mut() = self.0.take());
    }
}

/// Inclusive phase timings; solve and validation time are included in projection time.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SearchDiagnostics {
    /// Nanoseconds by phase: baseline, projection, solves, validation, Fast optics, Full
    /// optics, final checks.
    pub phase_ns: [u64; 7],
    /// Number of calls to each phase in the same order.
    pub phase_calls: [u64; 7],
    /// Projection iterations, including candidates rejected before optics.
    pub iterations: u64,
    /// Proposals rejected by projection.
    pub rejected: u64,
    /// How often a turned tier whose inward reach could not be read was granted the
    /// half-length fallback by a policy that follows the turn (one per such tier per
    /// assessment; see `PreservationPolicy::bounds_follow_turn`). Zero means every turn
    /// allowance came from a reach read in the original geometry.
    #[serde(default)]
    pub turn_reach_fallbacks: u64,
}

impl SearchDiagnostics {
    /// What accumulated after `start` was taken: every counter of `self` less the same
    /// counter of `start`, floored at zero.
    ///
    /// The counters of a baseline are cumulative over every run that shares it; a run that
    /// reports its own figures takes a snapshot when it begins and subtracts it at the end.
    #[must_use]
    pub fn since(&self, start: &Self) -> Self {
        Self {
            phase_ns: std::array::from_fn(|i| self.phase_ns[i].saturating_sub(start.phase_ns[i])),
            phase_calls: std::array::from_fn(|i| {
                self.phase_calls[i].saturating_sub(start.phase_calls[i])
            }),
            iterations: self.iterations.saturating_sub(start.iterations),
            rejected: self.rejected.saturating_sub(start.rejected),
            turn_reach_fallbacks: self
                .turn_reach_fallbacks
                .saturating_sub(start.turn_reach_fallbacks),
        }
    }
}

/// The slots of [`SearchDiagnostics::phase_ns`] and [`SearchDiagnostics::phase_calls`], in
/// their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhaseSlot {
    /// The baseline capture.
    Baseline = 0,
    /// A projection.
    Projection = 1,
    /// An authoring solve.
    Solve = 2,
    /// A geometry validation.
    Validation = 3,
    /// Fast optics.
    FastOptics = 4,
    /// Full optics.
    FullOptics = 5,
    /// Final checks.
    FinalChecks = 6,
}

#[derive(Debug, Default)]
pub struct Telemetry {
    times: [AtomicU64; 7],
    calls: [AtomicU64; 7],
    iterations: AtomicU64,
    rejected: AtomicU64,
    turn_reach_fallbacks: AtomicU64,
    /// Authoring checks made through the baseline (a counter test reads it).
    #[cfg(test)]
    authoring_checks: AtomicU64,
}
// Measurements are not part of the immutable geometry's identity.
impl PartialEq for Telemetry {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Telemetry {
    /// The sink of the calling thread, for a thread it starts to count into as well.
    pub(crate) fn sink() -> Option<Arc<Self>> {
        SINK.with(|sink| sink.borrow().clone())
    }

    /// Runs `work` with every count of the calling thread going to `sink` instead of the
    /// telemetry it is reported to (`None`: to that telemetry, as without this call).
    pub(crate) fn counting_into<T>(sink: Option<Arc<Self>>, work: impl FnOnce() -> T) -> T {
        let _restore = SinkGuard(SINK.with(|current| current.replace(sink)));
        work()
    }

    /// Adds every count and time of `other` to this telemetry.
    pub(crate) fn absorb(&self, other: &Self) {
        for (mine, theirs) in self.times.iter().zip(&other.times) {
            mine.fetch_add(theirs.load(Ordering::Relaxed), Ordering::Relaxed);
        }
        for (mine, theirs) in self.calls.iter().zip(&other.calls) {
            mine.fetch_add(theirs.load(Ordering::Relaxed), Ordering::Relaxed);
        }
        self.iterations
            .fetch_add(other.iterations.load(Ordering::Relaxed), Ordering::Relaxed);
        self.rejected
            .fetch_add(other.rejected.load(Ordering::Relaxed), Ordering::Relaxed);
        self.turn_reach_fallbacks.fetch_add(
            other.turn_reach_fallbacks.load(Ordering::Relaxed),
            Ordering::Relaxed,
        );
    }

    /// Runs `count` on the calling thread's sink when it has one, else on this telemetry.
    fn record(&self, count: impl FnOnce(&Self)) {
        SINK.with(|sink| count(sink.borrow().as_deref().unwrap_or(self)));
    }

    /// Counts a call of the phase in `slot` and times it until the returned guard drops.
    pub(crate) fn phase_slot(&self, slot: PhaseSlot) -> Phase<'_> {
        let phase = slot as usize;
        let redirected = Self::sink();
        redirected.as_deref().unwrap_or(self).calls[phase].fetch_add(1, Ordering::Relaxed);
        #[cfg(not(target_arch = "wasm32"))]
        let start = Some(Instant::now());
        #[cfg(target_arch = "wasm32")]
        let start = None; // std::Instant is unavailable on browser wasm; counts still work.
        Phase {
            telemetry: self,
            redirected,
            slot: phase,
            start,
        }
    }
    pub(crate) fn iteration(&self) {
        self.record(|telemetry| {
            telemetry.iterations.fetch_add(1, Ordering::Relaxed);
        });
    }
    pub(crate) fn rejected(&self) {
        self.record(|telemetry| {
            telemetry.rejected.fetch_add(1, Ordering::Relaxed);
        });
    }
    /// Records `count` turned tiers granted the half-length reach fallback.
    pub(crate) fn turn_reach_fallbacks(&self, count: usize) {
        if count > 0 {
            self.record(|telemetry| {
                telemetry
                    .turn_reach_fallbacks
                    .fetch_add(u64::try_from(count).unwrap_or(u64::MAX), Ordering::Relaxed);
            });
        }
    }
    /// Counts one authoring check (test builds only).
    #[cfg(test)]
    pub(crate) fn authoring_check(&self) {
        self.authoring_checks.fetch_add(1, Ordering::Relaxed);
    }
    /// How many authoring checks were counted (test builds only).
    #[cfg(test)]
    pub(crate) fn authoring_checks(&self) -> u64 {
        self.authoring_checks.load(Ordering::Relaxed)
    }
    pub(crate) fn snapshot(&self) -> SearchDiagnostics {
        SearchDiagnostics {
            phase_ns: std::array::from_fn(|i| self.times[i].load(Ordering::Relaxed)),
            phase_calls: std::array::from_fn(|i| self.calls[i].load(Ordering::Relaxed)),
            iterations: self.iterations.load(Ordering::Relaxed),
            rejected: self.rejected.load(Ordering::Relaxed),
            turn_reach_fallbacks: self.turn_reach_fallbacks.load(Ordering::Relaxed),
        }
    }
}
pub struct Phase<'a> {
    telemetry: &'a Telemetry,
    /// The sink the phase's call was counted into; its time goes there too.
    redirected: Option<Arc<Telemetry>>,
    slot: usize,
    start: Option<Instant>,
}
impl Drop for Phase<'_> {
    fn drop(&mut self) {
        let Some(start) = self.start else {
            return;
        };
        let ns = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.redirected.as_deref().unwrap_or(self.telemetry).times[self.slot]
            .fetch_add(ns, Ordering::Relaxed);
    }
}
