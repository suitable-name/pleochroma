//! Harness seams of the solver: the injected worker panic, the progress ticks that reached the
//! window, the solves the editor launched, the closing notices, and the two switches that force
//! a path (auto-solve held off, one mast of the next Deep Solve result).

use super::{
    fault_guard::{ArmedFault, OneShot},
    holds::{Switch, SwitchHold},
};
use pleochroma::geometry::meet_solver::SolvedTier;
use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicUsize, Ordering},
};

/// The panic message of the solver fault [`submit_panicking_solve`] injects
/// (`SolveKind::PanicForTest`); no production path panics with it.
const INJECTED_SOLVER_PANIC: &str = "injected solver panic";

/// The expected injected panics the health check may consume.
static EXPECTED_INJECTED_PANICS: OneShot<()> = OneShot::new();

/// Whether this panic matches and consumes an armed expectation.
pub fn take_expected_injected_panic(panic: &str) -> bool {
    panic.contains(INJECTED_SOLVER_PANIC)
        && EXPECTED_INJECTED_PANICS.take_if(|()| true).is_some()
}

/// Submits a save/export-style solve that panics on the worker.
///
/// Calls `done` with the sentence the waiting caller was told. The guard keeps the panic
/// expected through the health check.
/// Returns `None` if the editor has no live design. UI thread only.
pub fn submit_panicking_solve(
    ui: &crate::MainWindow,
    done: impl FnOnce(String) + 'static,
) -> Option<ArmedFault> {
    let fault = EXPECTED_INJECTED_PANICS.arm((), "the expected solver panic");
    if crate::gui::harness_submit_panicking_solve(ui, done) {
        Some(fault)
    } else {
        let _ = fault.withdraw();
        None
    }
}


/// Whether the cached design of the last solve is the one the editor keeps for it, not a
/// second copy. UI thread only.
#[must_use]
pub fn solved_design_is_shared() -> bool {
    crate::gui::harness_solved_design_is_shared()
}

/// Drops the masts the picture and its workers have filed, so that a reader of that cache has
/// to ask for a solve. UI thread only.
pub fn forget_picture_solve() {
    crate::gui::harness_forget_picture_solve();
}

/// Lets the session decide about the anchor explainer card again. UI thread only.
pub fn forget_anchor_card() {
    crate::gui::harness_forget_anchor_card();
}

/// The progress ticks that reached the window, each with whether it still belonged to the
/// newest run.
#[derive(Debug)]
pub struct TickLog(Mutex<Vec<bool>>);

impl TickLog {
    const fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    /// One tick arrived on the UI thread; `current` is the app's own verdict on it.
    pub fn note(&self, current: bool) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(current);
    }

    /// Forgets the ticks so far.
    pub fn clear(&self) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// The verdict on every tick since [`Self::clear`], oldest first.
    #[must_use]
    pub fn seen(&self) -> Vec<bool> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// The "Solving..." banner ticks of the background auto-solve.
pub static SOLVING_TICKS: TickLog = TickLog::new();

/// The elapsed-time ticks of Deep Solve.
pub static DEEP_SOLVE_TICKS: TickLog = TickLog::new();

/// Where the editor launches a solve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SolveEntry {
    /// A background auto-solve or explicit background Solve.
    Background,
    /// A save, export or notice solve on the write-time worker.
    WriteTime,
}

/// How many solves of each kind the editor has launched since the process began.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SolveEntries {
    /// See [`SolveEntry::Background`].
    pub background: usize,
    /// See [`SolveEntry::WriteTime`].
    pub write_time: usize,
}

static BACKGROUND_ENTRIES: AtomicUsize = AtomicUsize::new(0);
static WRITE_TIME_ENTRIES: AtomicUsize = AtomicUsize::new(0);

/// The editor launched a solve (called by the app where it does).
pub fn note_solve_entry(entry: SolveEntry) {
    let counter = match entry {
        SolveEntry::Background => &BACKGROUND_ENTRIES,
        SolveEntry::WriteTime => &WRITE_TIME_ENTRIES,
    };
    counter.fetch_add(1, Ordering::SeqCst);
}

/// The solves launched so far.
#[must_use]
pub fn solve_entries() -> SolveEntries {
    SolveEntries {
        background: BACKGROUND_ENTRIES.load(Ordering::SeqCst),
        write_time: WRITE_TIME_ENTRIES.load(Ordering::SeqCst),
    }
}

/// How many stones were measured on the window thread since the process began.
static STONES_MEASURED_HERE: AtomicUsize = AtomicUsize::new(0);

/// A stone is about to be measured (called by the app); counts only on the window thread.
pub fn note_stone_measured() {
    if crate::gui::window_thread::is_current() {
        STONES_MEASURED_HERE.fetch_add(1, Ordering::SeqCst);
    }
}

/// The stones measured on the window thread so far.
#[must_use]
pub fn stones_measured_here() -> usize {
    STONES_MEASURED_HERE.load(Ordering::SeqCst)
}

/// How many full manufacturability passes the row builder ran on the window thread.
static CHECKS_RUN_HERE: AtomicUsize = AtomicUsize::new(0);

/// A full pass is about to run (called by the app); counts only on the window thread.
pub fn note_check_run() {
    if crate::gui::window_thread::is_current() {
        CHECKS_RUN_HERE.fetch_add(1, Ordering::SeqCst);
    }
}

/// The full manufacturability passes run on the window thread so far.
#[must_use]
pub fn checks_run_here() -> usize {
    CHECKS_RUN_HERE.load(Ordering::SeqCst)
}

/// How many panels were built since the process began, on any thread.
static PANELS_BUILT: AtomicUsize = AtomicUsize::new(0);

/// A panel is about to be built (called by the app).
pub fn note_panel_built() {
    PANELS_BUILT.fetch_add(1, Ordering::SeqCst);
}

/// The panels built so far.
#[must_use]
pub fn panels_built() -> usize {
    PANELS_BUILT.load(Ordering::SeqCst)
}

/// Waiting write-time continuations told that their window closed.
static CLOSING_NOTICES: AtomicUsize = AtomicUsize::new(0);

/// A waiting continuation was told its window closed (called by the app).
pub fn note_closing_notice() {
    CLOSING_NOTICES.fetch_add(1, Ordering::SeqCst);
}

/// How many continuations have been told so since the process began.
#[must_use]
pub fn closing_notices_told() -> usize {
    CLOSING_NOTICES.load(Ordering::SeqCst)
}

/// Answers of the write-time solve worker that reached the window thread.
static WRITE_SOLVE_ANSWERS: AtomicUsize = AtomicUsize::new(0);

/// Called by the app when an answer of the write-time solve worker reached the window thread.
pub fn note_write_solve_answer() {
    WRITE_SOLVE_ANSWERS.fetch_add(1, Ordering::SeqCst);
}

/// How many such answers there have been, also those nobody waited for any more.
#[must_use]
pub fn write_solve_answers() -> usize {
    WRITE_SOLVE_ANSWERS.load(Ordering::SeqCst)
}

/// Whether the auto-solve policy is held ineligible.
static AUTO_SOLVE_HELD_OFF: Switch = Switch::new();

/// Holds the auto-solve policy ineligible until the guard is dropped.
pub fn hold_auto_solve_off() -> SwitchHold {
    AUTO_SOLVE_HELD_OFF.hold()
}

/// Whether [`hold_auto_solve_off`] is on (read by the policy).
#[must_use]
pub fn auto_solve_held_off() -> bool {
    AUTO_SOLVE_HELD_OFF.is_on()
}

/// Whether preview frames are held back from the tier table.
static PREVIEW_ROWS_HELD: Switch = Switch::new();

/// Keeps solid-preview frames from pushing their rows and solved fields until the guard is
/// dropped, so a scenario sees what the other ways of a solve push.
pub fn hold_preview_rows() -> SwitchHold {
    PREVIEW_ROWS_HELD.hold()
}

/// Whether [`hold_preview_rows`] is on (read where a frame lands).
#[must_use]
pub fn preview_rows_held() -> bool {
    PREVIEW_ROWS_HELD.is_on()
}

/// The `(tier index, mast)` the next finished Deep Solve reports for that tier.
static NEXT_DEEP_SOLVE_MAST: OneShot<(usize, f64)> = OneShot::new();

/// Makes the next completed Deep Solve report `mast` for tier `tier`.
///
/// A scenario then knows one disagreement of the verified result beforehand. The guard disarms a
/// mast that no Deep Solve reached and reports it.
pub fn set_next_deep_solve_mast(tier: usize, mast: f64) -> ArmedFault {
    NEXT_DEEP_SOLVE_MAST.arm((tier, mast), "the mast of the next Deep Solve")
}

/// Applies (and consumes) the override of [`set_next_deep_solve_mast`].
pub fn override_deep_solve_mast(solved: &mut [SolvedTier]) {
    let wanted = NEXT_DEEP_SOLVE_MAST.take_if(|_| true);
    if let Some((tier, mast)) = wanted
        && let Some(entry) = solved.get_mut(tier)
    {
        entry.mast = mast;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_nobody_waits_for_is_counted() {
        let before = write_solve_answers();
        note_write_solve_answer();
        note_write_solve_answer();
        assert_eq!(write_solve_answers(), before + 2);
    }

    #[test]
    fn only_an_armed_injected_solver_panic_is_expected_once() {
        let injected = "panicked at solve_service.rs:338:36: injected solver panic";
        assert!(!take_expected_injected_panic(injected));
        let fault = EXPECTED_INJECTED_PANICS.arm((), "the expected solver panic");
        assert!(!take_expected_injected_panic("index out of bounds"));
        assert!(!fault.reached());
        assert!(take_expected_injected_panic(injected));
        assert!(fault.reached());
        assert!(!take_expected_injected_panic(injected));
    }
}
