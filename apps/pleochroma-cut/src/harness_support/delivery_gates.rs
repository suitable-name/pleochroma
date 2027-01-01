//! Harness seams of the worker results the scenarios hold back at the door of the UI thread
//! (the Optimize pattern figures, the Retarget check, the verdict and its planned fixes, the open design's tilt curves), and
//! the counters of the Retarget
//! estimate probe.
//!
//! A scenario arms a gate, lets the worker finish, changes what the answer was made for and
//! then releases it: the order is fixed, not timed.

use super::{
    delivery_desk::Desk,
    fault_guard::{ArmedFault, OneShot},
};
use crate::MainWindow;
use slint::ComponentHandle as _;
use std::{
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

/// How often a held answer looks whether it may go on.
const RETRY: Duration = Duration::from_millis(20);

/// One gate. Answers are numbered by the request that made them (ids start at 1).
#[derive(Debug)]
pub struct DeliveryGate {
    desk: Mutex<Desk>,
}

/// The outcome of an Optimize search, one id per run.
pub static OPTIMIZE_LANDINGS: DeliveryGate = DeliveryGate::new();

/// The pattern figures of Optimize results, one id per run.
pub static PATTERN_LANDINGS: DeliveryGate = DeliveryGate::new();

/// The Retarget validity check, one id per request.
pub static RETARGET_CHECKS: DeliveryGate = DeliveryGate::new();

/// The report of a Deep Solve run, one id per run.
pub static DEEP_SOLVE_LANDINGS: DeliveryGate = DeliveryGate::new();

/// Progress already posted to the window by a Deep Solve run, one id per run.
pub static DEEP_SOLVE_PROGRESS: DeliveryGate = DeliveryGate::new();

/// The verdict worker's answers, one id per request (the verdict's serial).
pub static VERDICT_LANDINGS: DeliveryGate = DeliveryGate::new();

/// The tilt curves of the open design, one id per run.
pub static TILT_LANDINGS: DeliveryGate = DeliveryGate::new();

/// The Rough Planner's formatted rows, one id per request (the run's generation).
pub static PLANNER_ROWS: DeliveryGate = DeliveryGate::new();

/// The reads of a saved plan's rough color for the planner, one id per read.
pub static PLANNER_COLOR: DeliveryGate = DeliveryGate::new();

/// The color reads started so far.
static COLOR_READ_REQUESTS: AtomicU64 = AtomicU64::new(0);

/// Opens the next color read at [`PLANNER_COLOR`] and returns its id.
pub fn open_color_read() -> u64 {
    let id = COLOR_READ_REQUESTS.fetch_add(1, Ordering::SeqCst) + 1;
    PLANNER_COLOR.opened(id);
    id
}

/// The cutting sheet's own RI range traces, one id per export that had to trace.
pub static SHEET_TRACES: DeliveryGate = DeliveryGate::new();

/// The RI range traces of the open design, one id per request.
pub static RANGE_TRACES: DeliveryGate = DeliveryGate::new();

/// The sheet traces started so far.
static SHEET_TRACE_REQUESTS: AtomicU64 = AtomicU64::new(0);

/// Opens the next sheet trace at [`SHEET_TRACES`] and returns its id.
pub fn open_sheet_trace() -> u64 {
    let id = SHEET_TRACE_REQUESTS.fetch_add(1, Ordering::SeqCst) + 1;
    SHEET_TRACES.opened(id);
    id
}

/// The start-up loads of the local library, one id per load.
pub static LIBRARY_LOADS: DeliveryGate = DeliveryGate::new();

/// The refreshes of the library list after a write, one id per refresh.
pub static LIBRARY_REFRESHES: DeliveryGate = DeliveryGate::new();

/// The start-up loads started so far.
static LIBRARY_LOAD_REQUESTS: AtomicU64 = AtomicU64::new(0);

/// The refreshes started so far.
static LIBRARY_REFRESH_REQUESTS: AtomicU64 = AtomicU64::new(0);

/// Opens the next start-up load at [`LIBRARY_LOADS`] and returns its id.
pub fn open_library_load() -> u64 {
    let id = LIBRARY_LOAD_REQUESTS.fetch_add(1, Ordering::SeqCst) + 1;
    LIBRARY_LOADS.opened(id);
    id
}

/// Opens the next refresh at [`LIBRARY_REFRESHES`] and returns its id.
pub fn open_library_refresh() -> u64 {
    let id = LIBRARY_REFRESH_REQUESTS.fetch_add(1, Ordering::SeqCst) + 1;
    LIBRARY_REFRESHES.opened(id);
    id
}

/// The planned verdict fixes, one id per plan.
pub static VERDICT_FIX_PLANS: DeliveryGate = DeliveryGate::new();

/// HDR maps decoded for a manual Load, a saved lighting or the saved map of the start, one id
/// per map choice.
pub static HDR_ANSWERS: DeliveryGate = DeliveryGate::new();

/// The HDR map of a job whose view was loaded, one id per load.
pub static JOB_HDR_ANSWERS: DeliveryGate = DeliveryGate::new();

/// A design's saved lighting read on a thread, one id per design opening.
pub static DESIGN_LOOKUPS: DeliveryGate = DeliveryGate::new();

/// The matched colors of a typical zoning, one id per matching.
pub static STONE_ZONING_LANDINGS: DeliveryGate = DeliveryGate::new();

/// What a held answer does once it lands; returns whether the app kept it.
type Land = Box<dyn FnOnce(&MainWindow) -> bool>;

impl DeliveryGate {
    const fn new() -> Self {
        Self {
            desk: Mutex::new(Desk::new()),
        }
    }

    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Holds every answer that arrives from now on, up to the next request's, until the guard is
    /// released.
    pub fn hold_next(&'static self) -> DeliveryHold {
        let mut desk = self.desk();
        desk.hold_next();
        DeliveryHold {
            gate: self,
            generation: desk.generation(),
        }
    }

    /// Request `id` has started.
    pub(crate) fn opened(&self, id: u64) {
        self.desk().open(id);
    }

    /// Lands the answer of request `id` now, or once the gate is released.
    pub(crate) fn deliver(
        &'static self,
        id: u64,
        ui: &MainWindow,
        land: impl FnOnce(&MainWindow) -> bool + 'static,
    ) {
        let generation = {
            let mut desk = self.desk();
            desk.arrive(id).then(|| desk.generation())
        };
        if let Some(generation) = generation {
            self.wait(generation, id, ui.as_weak(), Box::new(land));
        } else {
            land(ui);
        }
    }

    fn wait(
        &'static self,
        generation: u64,
        id: u64,
        ui: slint::Weak<MainWindow>,
        land: Land,
    ) {
        slint::Timer::single_shot(RETRY, move || {
            let Some(window) = ui.upgrade() else {
                self.desk().finish(generation, id, None);
                return;
            };
            let still_held = self.desk().waits_in(generation, id);
            if still_held {
                self.wait(generation, id, ui, land);
                return;
            }
            // A landing can take a new hold on this gate.
            let kept = land(&window);
            self.desk().finish(generation, id, Some(kept));
        });
    }
}

/// Keeps deliveries held until release or drop and observes the held request's answers.
#[must_use]
pub struct DeliveryHold {
    gate: &'static DeliveryGate,
    generation: u64,
}

impl DeliveryHold {
    /// The request this hold captured, once the request has opened.
    #[must_use]
    pub fn request(&self) -> Option<u64> {
        self.read(Desk::request)
    }

    /// The answers of the held request that wait now.
    #[must_use]
    pub fn parked(&self) -> usize {
        self.read(Desk::parked)
    }

    /// Whether the app kept each of the held request's answers that landed.
    #[must_use]
    pub fn kept(&self) -> Vec<bool> {
        self.read(Desk::kept)
    }

    /// Lets the held answers land.
    pub fn release(&self) {
        self.gate.desk().release_for(self.generation);
    }

    fn read<T: Default>(&self, read: impl FnOnce(&Desk) -> T) -> T {
        let desk = self.gate.desk();
        if self.generation == desk.generation() {
            read(&desk)
        } else {
            T::default()
        }
    }
}

impl Drop for DeliveryHold {
    fn drop(&mut self) {
        self.release();
    }
}

/// Warm-up evaluations the Retarget estimate probe has started.
static PROBE_WARM_UPS: AtomicUsize = AtomicUsize::new(0);
/// Probe workers spawned.
static PROBES_STARTED: AtomicUsize = AtomicUsize::new(0);
/// Probe workers that have ended.
static PROBES_ENDED: AtomicUsize = AtomicUsize::new(0);

/// How many warm-up evaluations the estimate probe has started since the process began.
#[must_use]
pub fn probe_warm_ups() -> usize {
    PROBE_WARM_UPS.load(Ordering::SeqCst)
}

/// Whether every probe worker spawned so far has ended (its answer is then posted).
#[must_use]
pub fn probes_idle() -> bool {
    PROBES_STARTED.load(Ordering::SeqCst) == PROBES_ENDED.load(Ordering::SeqCst)
}

pub fn note_probe_warm_up() {
    PROBE_WARM_UPS.fetch_add(1, Ordering::SeqCst);
}

/// Counts one probe worker from its spawn until this is dropped.
pub struct ProbeWorker;

impl ProbeWorker {
    pub(crate) fn start() -> Self {
        PROBES_STARTED.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for ProbeWorker {
    fn drop(&mut self) {
        PROBES_ENDED.fetch_add(1, Ordering::SeqCst);
    }
}

/// Whether the next search's first option fails its edit validation.
static FAIL_NEXT_OPTION: OneShot<()> = OneShot::new();

/// Makes the first option of the next Retarget search fail its edit validation.
///
/// The list then holds an excluded option. The guard disarms a fault that no search reached and
/// reports it.
pub fn fail_next_option_validation() -> ArmedFault {
    FAIL_NEXT_OPTION.arm((), "the failed validation of the next search's first option")
}

/// Whether [`fail_next_option_validation`] is armed, without consuming it.
pub fn option_validation_fault_armed() -> bool {
    FAIL_NEXT_OPTION.waits(|()| true)
}

/// Consumes the fault armed by [`fail_next_option_validation`].
pub fn take_option_validation_fault() -> bool {
    FAIL_NEXT_OPTION.take_if(|()| true).is_some()
}

/// The options the next search is to report, each as a percent of the Shift change and whether
/// it is valid.
static CONTROLLED_OPTIONS: OneShot<Vec<(u32, bool)>> = OneShot::new();

/// Makes the next Retarget search report `options` in place of its own, each a copy of the first
/// valid one it found.
///
/// Each entry is named by its percent of the Shift change and is valid or refused as said, so a
/// scenario knows the whole list before the dialog shows it.
pub fn control_next_options(options: Vec<(u32, bool)>) -> ArmedFault {
    CONTROLLED_OPTIONS.arm(options, "the controlled options of the next search")
}

/// Consumes the list armed by [`control_next_options`].
pub fn take_controlled_options() -> Option<Vec<(u32, bool)>> {
    CONTROLLED_OPTIONS.take_if(|_| true)
}

#[cfg(test)]
mod tests {
    use super::DeliveryGate;

    #[test]
    fn an_old_delivery_hold_cannot_observe_or_release_the_next_hold() {
        static GATE: DeliveryGate = DeliveryGate::new();

        let first = GATE.hold_next();
        GATE.opened(1);
        assert_eq!(first.request(), Some(1));
        first.release();

        let second = GATE.hold_next();
        GATE.opened(2);
        assert!(GATE.desk().arrive(2));
        assert_eq!(second.request(), Some(2));
        assert_eq!(second.parked(), 1);
        assert_eq!(first.request(), None);
        assert_eq!(first.parked(), 0);
        assert_eq!(first.kept(), [] as [bool; 0]);
        first.release();
        drop(first);

        assert!(GATE.desk().waits(2));
        second.release();
        assert!(!GATE.desk().waits(2));
    }
}
