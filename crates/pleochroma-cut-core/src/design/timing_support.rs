//! Shared pieces of the timing tools: the clock loop, and the test-only counters that three
//! seams feed (`CutWalk::new` and the solid build of `CutWalk::targets` in `cut_meets`, and
//! `Design::tools_for_scoring`).
//!
//! Compiled for this crate's own tests only. The counters do nothing unless a timing tool reads
//! them.

use std::{
    cell::{Cell, RefCell},
    hint::black_box,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::{Duration, Instant},
};

/// The least time a timed loop runs for.
const MIN_TIMED: Duration = Duration::from_millis(200);
/// The most repetitions a timed loop makes.
const MAX_REPS: u32 = 2000;

thread_local! {
    /// How many cut walks (`CutWalk::new`) this thread built since the last reset.
    static WALKS: Cell<usize> = const { Cell::new(0) };
    /// The cutting position of every stone-cut-so-far solid this thread built since the last
    /// reset, in build order.
    static SOLIDS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

/// Whether [`count_tools_call`] counts. A process-wide flag: the optimizer evaluates the two
/// candidates of a tier decision on two threads.
static TOOLS_ARMED: AtomicBool = AtomicBool::new(false);
/// How many `Design::tools_for_scoring` calls were made while [`TOOLS_ARMED`] was set.
static TOOLS_CALLS: AtomicUsize = AtomicUsize::new(0);

/// The mean wall time of one call of `work`, in milliseconds, and the number of calls timed.
///
/// One untimed warm-up call, then calls until at least 200 ms have passed (and at most 2000
/// calls, and at least one).
pub fn mean_ms<R>(mut work: impl FnMut() -> R) -> (f64, u32) {
    let _ = black_box(work());
    let start = Instant::now();
    let mut reps = 0_u32;
    loop {
        let _ = black_box(work());
        reps += 1;
        if reps >= MAX_REPS || start.elapsed() >= MIN_TIMED {
            break;
        }
    }
    (start.elapsed().as_secs_f64() * 1e3 / f64::from(reps), reps)
}

/// Counts one cut walk built on this thread.
pub fn count_walk() {
    WALKS.with(|walks| walks.set(walks.get() + 1));
}

/// Counts one stone-cut-so-far solid built on this thread for the tier at cutting `position`.
///
/// Called only where a solid is really built: a position the shared store already holds builds
/// none and counts none.
pub fn count_solid(position: usize) {
    SOLIDS.with(|solids| solids.borrow_mut().push(position));
}

/// Empties this thread's store of shared stone-cut-so-far solids, so the next call builds every
/// solid it needs again (a cold call).
pub fn clear_solid_store() {
    super::cut_meets::clear_store();
}

/// What the walk counters of this thread hold.
#[derive(Debug, Default, Clone)]
pub struct WalkCounts {
    /// Cut walks built.
    pub walks: usize,
    /// The cutting position of each solid built, in build order.
    pub positions: Vec<usize>,
}

/// Sets the walk counters of this thread to zero.
pub fn reset_walk_counts() {
    WALKS.with(|walks| walks.set(0));
    SOLIDS.with(|solids| solids.borrow_mut().clear());
}

/// The walk counters of this thread, which it sets to zero.
pub fn take_walk_counts() -> WalkCounts {
    let walks = WALKS.with(|walks| walks.replace(0));
    let positions = SOLIDS.with(|solids| std::mem::take(&mut *solids.borrow_mut()));
    WalkCounts { walks, positions }
}

/// Counts one `Design::tools_for_scoring` call, on any thread, while the count is armed.
pub fn count_tools_call() {
    if TOOLS_ARMED.load(Ordering::Relaxed) {
        TOOLS_CALLS.fetch_add(1, Ordering::Relaxed);
    }
}

/// Sets the tool-call count to zero and starts counting.
pub fn arm_tools_count() {
    TOOLS_CALLS.store(0, Ordering::Relaxed);
    TOOLS_ARMED.store(true, Ordering::Relaxed);
}

/// Stops counting and returns how many `Design::tools_for_scoring` calls were made since
/// [`arm_tools_count`].
pub fn disarm_tools_count() -> usize {
    TOOLS_ARMED.store(false, Ordering::Relaxed);
    TOOLS_CALLS.load(Ordering::Relaxed)
}
