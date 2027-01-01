//! The finite-difference probes of one projection correction, shared between threads.
//!
//! A correction needs one solve per variable (the columns of its Jacobian), and no probe reads
//! another's result. The thread that runs the projection computes the first column itself; when
//! that took long enough to be worth a thread, the remaining columns are shared with helper
//! threads, and the run remembers it ([`ProbeCost`]): every later Jacobian of the run shares
//! all of its columns, the first included. A column is the same function of the same inputs
//! whichever thread computes it, so the Jacobian is the same bit for bit for any number of
//! helpers.
//!
//! Helpers are borrowed from one count of the whole process ([`Working`]): the threads inside a
//! projection and the helpers they hold never exceed the machine's threads. The two candidates
//! of a tier decision, the decisions a sweep makes ahead and the lanes of a multi-start run
//! therefore share the machine instead of each taking all of it.
//!
//! A Jacobian does not keep the helpers it found when it began. Every helper gives its count
//! back when no column is left for it, and the projecting thread asks for more after each
//! column of its own. The threads one projection lets go therefore join a Jacobian that is
//! still at work, instead of standing idle until it is done: on a design of a hundred tiers
//! one Jacobian is a minute of solves, and a projection that began while another held every
//! thread would otherwise compute all of it alone.
//!
//! `wasm32` has no threads and takes no helper.

use super::{ANGLE_DIFFERENCE_STEP_DEG, FeasibleSpace, MAST_DIFFERENCE_STEP};
use crate::{
    design::Design, meet_preservation::telemetry::Telemetry, optimize::space::SearchSpace,
};
use pleochroma::{geometry::meet_solver::SolveControl, share_out::start_helper};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// A first column at least this long makes the others worth sharing.
///
/// Starting and joining a helper costs a small part of it; below it (a design of a few tiers)
/// the columns are computed one after the other as before.
#[cfg(not(target_arch = "wasm32"))]
const WORTH_A_THREAD: std::time::Duration = std::time::Duration::from_millis(1);

/// Whether one probe of a run is known to be worth a thread.
///
/// A Jacobian that does not know computes its first column on the projecting thread and times
/// it. Once a column took `WORTH_A_THREAD`, every later Jacobian of the run shares all of its
/// columns, so no column waits for a timing that is already known. A quick column proves
/// nothing (a variable that no probe can move returns at once) and is timed again next time.
#[derive(Debug, Default)]
pub(in crate::optimize) struct ProbeCost(AtomicBool);

impl ProbeCost {
    /// Whether a column of this run took long enough to be worth a thread.
    fn is_slow(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// A column of this run took long enough to be worth a thread.
    #[cfg(not(target_arch = "wasm32"))]
    fn note_slow(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Nothing is known about this run's columns any more: a test's way back to the start.
    #[cfg(test)]
    fn forget(&self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

/// A count of threads at work, from which helpers are borrowed up to a limit.
struct Gauge(AtomicUsize);

impl Gauge {
    const fn new() -> Self {
        Self(AtomicUsize::new(0))
    }

    fn add(&self, count: usize) {
        self.0.fetch_add(count, Ordering::Relaxed);
    }

    fn release(&self, count: usize) {
        self.0.fetch_sub(count, Ordering::Relaxed);
    }

    /// Takes up to `wanted` of what `limit` leaves free and returns how many it took.
    fn borrow(&self, wanted: usize, limit: usize) -> usize {
        let mut busy = self.0.load(Ordering::Relaxed);
        loop {
            let take = wanted.min(limit.saturating_sub(busy));
            if take == 0 {
                return 0;
            }
            match self.0.compare_exchange_weak(
                busy,
                busy + take,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return take,
                Err(now) => busy = now,
            }
        }
    }
}

/// The threads at work on projections in this process: every thread inside one, and every
/// helper one holds.
static BUSY: Gauge = Gauge::new();

/// The threads of this machine, read once (one where the target has no threads).
fn machine_threads() -> usize {
    static THREADS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *THREADS.get_or_init(|| std::thread::available_parallelism().map_or(1, usize::from))
}

/// Where the helpers of a Jacobian are borrowed from: a count of threads at work and the
/// most it may reach.
#[derive(Clone, Copy)]
pub(super) struct Pool<'a> {
    gauge: &'a Gauge,
    limit: usize,
}

impl Pool<'static> {
    /// The one count of the whole process, up to the machine's threads.
    pub(super) fn process() -> Self {
        Self {
            gauge: &BUSY,
            limit: machine_threads(),
        }
    }
}

/// Threads counted as at work on projections until this drops.
pub(super) struct Working<'a> {
    /// The count they are part of.
    of: &'a Gauge,
    /// How many threads.
    count: usize,
}

impl<'a> Working<'a> {
    /// The calling thread enters a projection.
    pub(super) fn enter() -> Self {
        BUSY.add(1);
        Self {
            of: &BUSY,
            count: 1,
        }
    }

    /// Up to `wanted` helpers of what `limit` leaves free in `of`: none when nothing is free.
    fn borrow_from(of: &'a Gauge, wanted: usize, limit: usize) -> Self {
        Self {
            of,
            count: of.borrow(wanted, limit),
        }
    }

    /// Exactly `count` helpers, whatever else is at work: a test's own choice.
    #[cfg(test)]
    fn exactly(count: usize) -> Self {
        BUSY.add(count);
        Self { of: &BUSY, count }
    }

    /// One count per helper, so that each helper gives its own back when it is done.
    fn each(mut self) -> Vec<Self> {
        let (of, count) = (self.of, std::mem::take(&mut self.count));
        (0..count).map(|_| Self { of, count: 1 }).collect()
    }
}

impl Drop for Working<'_> {
    fn drop(&mut self) {
        self.of.release(self.count);
    }
}

/// The helpers the shared columns of a Jacobian begin with, of up to `wanted`: `None` when
/// the columns are not shared at all.
///
/// They are shared when a column is `worth_a_thread` (it took `WORTH_A_THREAD` or more). The
/// helpers may then be none at first (every thread of the machine is at work): the Jacobian
/// takes them as they come free ([`Probes::more_helpers`]). This crate's own tests borrow
/// nothing of the process's count unless a test asks for helpers (the `seam` module below),
/// and then take exactly the number asked for, whatever a column costs; a count of a test's
/// own follows the rule above.
fn helpers_for(pool: Pool<'_>, wanted: usize, worth_a_thread: bool) -> Option<Working<'_>> {
    #[cfg(test)]
    {
        if let Some(forced) = seam::forced() {
            let helpers = forced.min(wanted);
            return (helpers > 0).then(|| Working::exactly(helpers));
        }
        if !seam::as_released() && std::ptr::eq(pool.gauge, &raw const BUSY) {
            return None;
        }
    }
    (wanted > 0 && worth_a_thread).then(|| Working::borrow_from(pool.gauge, wanted, pool.limit))
}

/// One column a thread took: its variable, and the column (`None`: its residual count differs).
type Taken = (usize, Option<Vec<f64>>);

/// What every finite-difference probe of one correction shares.
pub(super) struct Probes<'a> {
    /// The space the projection runs in.
    pub(super) feasible: &'a FeasibleSpace,
    /// The seeded proposal every probe is materialized from.
    pub(super) proposed: &'a Design,
    /// The projection variables at the current iterate: the angles, then the depths.
    pub(super) x: &'a [f64],
    /// The junction residuals at `x`.
    pub(super) current: &'a [f64],
    /// The angle bounds and hinges of the run.
    pub(super) space: &'a SearchSpace,
    /// Where helper threads are borrowed from.
    pub(super) pool: Pool<'a>,
    /// A test's view of the columns as they are computed.
    #[cfg(test)]
    pub(super) watch: Option<Watch<'a>>,
}

/// A step of a watched Jacobian, told on the thread that takes it.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seen {
    /// The column of this variable is about to be computed.
    Starting(usize),
    /// The column of this variable is computed; answering `false` fails it.
    Computed(usize),
    /// The projecting thread is about to take its next shared column.
    OwnTake,
}

/// A test's view of one Jacobian.
#[cfg(test)]
#[derive(Clone, Copy)]
pub(super) struct Watch<'a> {
    /// What the first column is said to have cost, in place of the clock.
    first_is_slow: Option<bool>,
    /// Told every step; it may block to order the threads.
    see: &'a (dyn Fn(Seen) -> bool + Sync),
}

impl Probes<'_> {
    /// One finite-difference Jacobian column of the junction residuals per variable.
    ///
    /// `None` when cancelled or when a probe's residual count differs from `current`.
    pub(super) fn columns(&self, control: &SolveControl<'_>) -> Option<Vec<Vec<f64>>> {
        let count = self.x.len();
        let mut columns = Vec::with_capacity(count);
        if count == 0 {
            return Some(columns);
        }
        if control.is_cancelled() {
            return None;
        }
        // The run already knows that a column is worth a thread: none waits to be timed.
        if self.space.probe_cost().is_slow()
            && let Some(helpers) = helpers_for(self.pool, count - 1, true)
        {
            return self.shared(0, helpers, control);
        }
        let (first, helpers) = self.first_column(control);
        columns.push(first?);
        if let Some(helpers) = helpers {
            columns.extend(self.shared(1, helpers, control)?);
            return Some(columns);
        }
        for variable in 1..count {
            if control.is_cancelled() {
                return None;
            }
            columns.push(self.column(variable, control)?);
        }
        Some(columns)
    }

    /// Column 0 on this thread, and the helpers the remaining columns begin with (`None`: they
    /// are computed on this thread, one after the other). A column that was worth a thread is
    /// remembered for the run's later Jacobians ([`ProbeCost`]).
    fn first_column(&self, control: &SolveControl<'_>) -> (Option<Vec<f64>>, Option<Working<'_>>) {
        #[cfg(not(target_arch = "wasm32"))]
        let started = std::time::Instant::now();
        let column = self.column(0, control);
        #[cfg(not(target_arch = "wasm32"))]
        let helpers = if column.is_some() {
            let worth_a_thread = started.elapsed() >= WORTH_A_THREAD;
            #[cfg(test)]
            let worth_a_thread = self
                .watch
                .and_then(|watch| watch.first_is_slow)
                .unwrap_or(worth_a_thread);
            if worth_a_thread {
                self.space.probe_cost().note_slow();
            }
            // This thread takes part, so the rest needs one helper fewer than it has columns.
            helpers_for(self.pool, self.x.len().saturating_sub(2), worth_a_thread)
        } else {
            None
        };
        #[cfg(target_arch = "wasm32")]
        let helpers = None;
        (column, helpers)
    }

    /// The column of `variable`: the change of the residuals per unit of that variable.
    ///
    /// All zero for a variable no probe can move: a zero-width bound is a fixed variable, not a
    /// failed projection. `None` when a probe's residual count differs from `current`, or the
    /// projection was stopped while a probe was solved.
    fn column(&self, variable: usize, control: &SolveControl<'_>) -> Option<Vec<f64>> {
        #[cfg(test)]
        if let Some(watch) = self.watch {
            (watch.see)(Seen::Starting(variable));
            return self
                .difference(variable, control)
                .filter(|_| (watch.see)(Seen::Computed(variable)));
        }
        self.difference(variable, control)
    }

    /// The one-sided finite difference of [`Self::column`].
    fn difference(&self, variable: usize, control: &SolveControl<'_>) -> Option<Vec<f64>> {
        // Production normals pass through f32; smaller differences lose rank.
        let h = if variable < self.feasible.free.len() {
            ANGLE_DIFFERENCE_STEP_DEG
        } else {
            MAST_DIFFERENCE_STEP
        };
        // At an upper bound the forward probe is invalid. Use an inward probe
        // instead of rejecting an otherwise feasible coupled direction.
        for step in [h, -h] {
            let mut next = self.x.to_vec();
            next[variable] += step;
            let Some(probe) = self.feasible.materialize(self.proposed, &next, self.space) else {
                continue;
            };
            let Some(r) = self.feasible.baseline.residuals(&probe, control) else {
                // A stopped solve is not a blocked direction: no column is made up for it.
                if control.is_cancelled() {
                    return None;
                }
                continue;
            };
            if r.len() != self.current.len() {
                return None;
            }
            return Some(
                r.iter()
                    .zip(self.current)
                    .map(|(a, b)| (a - b) / step)
                    .collect(),
            );
        }
        Some(vec![0.0; self.current.len()])
    }

    /// The columns from `from` on, in variable order, shared with helper threads: `helpers` to
    /// begin with, and more as the machine's threads come free ([`Self::more_helpers`]).
    ///
    /// Every thread takes the next column nobody has taken. The helpers cannot share `control`
    /// (its callbacks are not `Sync`): they poll `stop`, which this thread sets when `control`
    /// is cancelled. A probe whose residual count differs sets it too. `None` in both cases, as
    /// for the columns computed one after the other. After the system refused a thread it asks
    /// for no more.
    fn shared<'s>(
        &'s self,
        from: usize,
        helpers: Working<'s>,
        control: &SolveControl<'_>,
    ) -> Option<Vec<Vec<f64>>> {
        #[cfg(test)]
        seam::note_shared(from);
        let next = AtomicUsize::new(from);
        let stop = AtomicBool::new(false);
        // A helper counts where this thread counts (see `meet_preservation::telemetry`).
        let sink = Telemetry::sink();
        let mut taken = std::thread::scope(|scope| {
            let start = |slot: Working<'s>| {
                let (next, stop, sink) = (&next, &stop, sink.clone());
                // A refused start drops the closure, and with it the borrowed count.
                start_helper(scope, move || {
                    let taken = Telemetry::counting_into(sink, || {
                        let control = SolveControl::with_cancel(stop);
                        std::iter::from_fn(|| self.take(next, stop, &control)).collect::<Vec<_>>()
                    });
                    // No column is left for this helper: its count goes back now, for a
                    // Jacobian that still has some, not when this whole Jacobian is done.
                    drop(slot);
                    taken
                })
            };
            let mut handles = Vec::new();
            let mut refused = false;
            for slot in helpers.each() {
                let Ok(handle) = start(slot) else {
                    refused = true;
                    break;
                };
                handles.push(handle);
            }
            let mut taken = Vec::new();
            loop {
                if control.is_cancelled() {
                    stop.store(true, Ordering::Relaxed);
                }
                #[cfg(test)]
                if let Some(watch) = self.watch {
                    (watch.see)(Seen::OwnTake);
                }
                let Some(column) = self.take(&next, &stop, control) else {
                    break;
                };
                taken.push(column);
                if !refused {
                    for slot in self.more_helpers(&next, handles.len()).each() {
                        let Ok(handle) = start(slot) else {
                            refused = true;
                            break;
                        };
                        handles.push(handle);
                    }
                }
            }
            for handle in handles {
                taken.extend(
                    handle
                        .join()
                        .expect("a projection probe thread must not panic"),
                );
            }
            taken
        });
        if stop.load(Ordering::Relaxed) || control.is_cancelled() {
            return None;
        }
        taken.sort_unstable_by_key(|&(variable, _)| variable);
        taken.into_iter().map(|(_, column)| column).collect()
    }

    /// Takes the next column nobody has taken and computes it.
    ///
    /// `None` when no column is left or the Jacobian was stopped. A column whose residual count
    /// differs stops the Jacobian for every thread.
    fn take(
        &self,
        next: &AtomicUsize,
        stop: &AtomicBool,
        control: &SolveControl<'_>,
    ) -> Option<Taken> {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let variable = next.fetch_add(1, Ordering::Relaxed);
        if variable >= self.x.len() {
            return None;
        }
        let column = self.column(variable, control);
        if column.is_none() {
            stop.store(true, Ordering::Relaxed);
        }
        Some((variable, column))
    }

    /// Helpers for a Jacobian under way, from the threads that came free since it last asked.
    ///
    /// At most one per column nobody has taken (`next` is the first of them), less the
    /// `running` helpers and this thread, which take one each. None for a Jacobian whose
    /// helpers a test fixed.
    fn more_helpers(&self, next: &AtomicUsize, running: usize) -> Working<'_> {
        #[cfg(test)]
        if seam::forced().is_some() {
            return Working::borrow_from(self.pool.gauge, 0, self.pool.limit);
        }
        let left = self.x.len().saturating_sub(next.load(Ordering::Relaxed));
        Working::borrow_from(
            self.pool.gauge,
            left.saturating_sub(running + 1),
            self.pool.limit,
        )
    }
}

/// Test switches for the helper threads.
///
/// Without one, a Jacobian of this crate's own tests takes no helper: the tests read
/// per-thread witnesses (the solves made, the solids built) that a helper thread would not
/// feed.
#[cfg(test)]
pub(in crate::optimize) mod seam {
    use std::{
        cell::Cell,
        sync::atomic::{AtomicBool, Ordering},
    };

    thread_local! {
        /// The helpers every Jacobian of this thread takes, when a test chose a number.
        static FORCED: Cell<Option<usize>> = const { Cell::new(None) };
        /// How many Jacobians of this thread shared their columns with helpers.
        static SHARED: Cell<usize> = const { Cell::new(0) };
        /// The first column the last such Jacobian of this thread shared.
        static SHARED_FROM: Cell<Option<usize>> = const { Cell::new(None) };
    }

    /// Whether every thread's helpers follow the rule of a release build.
    static AS_RELEASED: AtomicBool = AtomicBool::new(false);

    /// Makes every Jacobian of this thread take `helpers` helpers (`None`: the tests' default,
    /// no helper).
    pub(in crate::optimize) fn force(helpers: Option<usize>) {
        FORCED.with(|forced| forced.set(helpers));
    }

    pub(super) fn forced() -> Option<usize> {
        FORCED.with(Cell::get)
    }

    /// Makes the helpers of every thread follow the rule of a release build (`true`) or the
    /// tests' default (`false`). For the timing tools, which run alone: the switch is one for
    /// the whole process.
    pub(in crate::optimize) fn set_as_released(on: bool) {
        AS_RELEASED.store(on, Ordering::Relaxed);
    }

    /// Whether the timing tools asked for the rule of a release build.
    pub(in crate::optimize) fn as_released() -> bool {
        AS_RELEASED.load(Ordering::Relaxed)
    }

    /// A Jacobian of this thread shares its columns from column `from` on.
    pub(super) fn note_shared(from: usize) {
        SHARED.with(|shared| shared.set(shared.get() + 1));
        SHARED_FROM.with(|first| first.set(Some(from)));
    }

    /// How many Jacobians of this thread shared their columns with helpers so far.
    pub(in crate::optimize) fn shared_runs() -> usize {
        SHARED.with(Cell::get)
    }

    /// The first column the last Jacobian of this thread shared: 1 when it timed column 0 on
    /// the projecting thread first, 0 when the run already knew what a column costs.
    pub(super) fn last_shared_from() -> Option<usize> {
        SHARED_FROM.with(Cell::get)
    }
}

#[cfg(test)]
mod column_tests;
#[cfg(test)]
mod gate_tests;

#[cfg(test)]
mod tests {
    use super::{super::movable_masts, FeasibleSpace, Gauge, Working, seam};
    use crate::{
        Design, OptimizeOptions,
        meet_preservation::{MeetPreservationBaseline, solve_checked_controlled},
        optimize::{
            candidate::free_tier_indices_with,
            space::{SearchSpace, measure_anchors},
            tests::{
                fixtures::{column_bits, rbc_445},
                stand_ins::{meet_derived, on_each},
            },
        },
    };
    use pleochroma::geometry::meet_solver::SolveControl;
    use std::{
        cell::Cell,
        sync::{Arc, atomic::Ordering},
    };

    /// Makes every Jacobian of this thread take a fixed number of helpers until it drops.
    struct Helpers;

    impl Helpers {
        fn exactly(count: usize) -> Self {
            seam::force(Some(count));
            Self
        }
    }

    impl Drop for Helpers {
        fn drop(&mut self) {
            seam::force(None);
        }
    }

    /// The feasible space and the search space of `original`, built as a projection builds
    /// them.
    fn spaces(original: &Design, options: &OptimizeOptions) -> (FeasibleSpace, SearchSpace) {
        let control = SolveControl::default();
        let baseline = Arc::new(
            MeetPreservationBaseline::capture_controlled(original, &control)
                .expect("the baseline captures"),
        );
        let solved = solve_checked_controlled(original, &control).expect("the design solves");
        let planes = original.planes_from_solved(&solved);
        let free = free_tier_indices_with(original, options);
        let anchors = measure_anchors(original, options, &free, &solved, &planes);
        let feasible = FeasibleSpace {
            baseline,
            free,
            masts: movable_masts(original, options),
            policy: options.preservation_policy,
            turn_request: options.turn_request.clone(),
        };
        (feasible, SearchSpace::new(options, anchors))
    }

    #[test]
    fn the_columns_are_the_same_bit_for_bit_with_and_without_helpers() {
        on_each(meet_derived(), rbc_445(), check_the_same_columns);
    }

    fn check_the_same_columns(original: &Design) {
        let options = OptimizeOptions::default();
        let (feasible, space) = spaces(original, &options);
        let control = SolveControl::default();
        let seed = feasible.seeded(original).expect("the seed settles");
        let x = feasible.parameters(&seed).expect("the variables");
        assert!(x.len() >= 3, "premise: enough variables to share");
        let current = feasible
            .baseline
            .residuals(&seed, &control)
            .expect("the residuals of the design itself");
        let probes = feasible.probes(&seed, &x, &current, &space);

        let alone = {
            let _helpers = Helpers::exactly(0);
            let before = seam::shared_runs();
            let columns = probes.columns(&control).expect("the columns");
            assert_eq!(seam::shared_runs(), before, "no helper, nothing shared");
            columns
        };
        assert_eq!(alone.len(), x.len(), "one column per variable");
        assert!(
            alone.iter().flatten().any(|value| value.abs() > 0.0),
            "premise: some probe moves a junction"
        );
        for helpers in [1, 3, 8] {
            let _helpers = Helpers::exactly(helpers);
            // First as a run that does not know what a column costs (column 0 is computed on
            // this thread and the rest shared), then as one that knows (all are shared).
            for (known, from) in [(false, 1), (true, 0)] {
                if known {
                    space.probe_cost().note_slow();
                } else {
                    space.probe_cost().forget();
                }
                let before = seam::shared_runs();
                let shared = probes.columns(&control).expect("the columns");
                assert_eq!(
                    seam::shared_runs(),
                    before + 1,
                    "premise: {helpers} helpers shared the columns"
                );
                assert_eq!(
                    seam::last_shared_from(),
                    Some(from),
                    "{helpers} helpers, cost known: {known}"
                );
                assert_eq!(
                    column_bits(&shared),
                    column_bits(&alone),
                    "{helpers} helpers, cost known: {known}"
                );
            }
        }
        // A run that knows, with no helper to take, computes them one after the other as ever.
        space.probe_cost().note_slow();
        let _helpers = Helpers::exactly(0);
        let before = seam::shared_runs();
        let again = probes.columns(&control).expect("the columns");
        assert_eq!(seam::shared_runs(), before, "no helper, nothing shared");
        assert_eq!(
            column_bits(&again),
            column_bits(&alone),
            "cost known, no helper"
        );
    }

    #[test]
    fn a_stop_during_the_probes_gives_no_columns_with_or_without_helpers() {
        on_each(meet_derived(), rbc_445(), check_a_stop);
    }

    fn check_a_stop(original: &Design) {
        let options = OptimizeOptions::default();
        let (feasible, space) = spaces(original, &options);
        let seed = feasible.seeded(original).expect("the seed settles");
        let x = feasible.parameters(&seed).expect("the variables");
        let current = feasible
            .baseline
            .residuals(&seed, &SolveControl::default())
            .expect("the residuals of the design itself");
        let probes = feasible.probes(&seed, &x, &current, &space);
        for helpers in [0, 3] {
            let _helpers = Helpers::exactly(helpers);
            // Stops for good from its fourth poll on: after the first look, inside the probes.
            let polls = Cell::new(0_usize);
            let stop = || {
                polls.set(polls.get() + 1);
                polls.get() > 3
            };
            let control = SolveControl::with_stop(&stop);
            assert!(
                probes.columns(&control).is_none(),
                "{helpers} helpers: a stopped Jacobian is no Jacobian"
            );
            assert!(polls.get() > 3, "premise: the stop arrived");
        }
    }

    #[test]
    fn a_borrow_takes_what_the_limit_leaves_and_no_more() {
        let gauge = Gauge::new();
        gauge.add(2);
        assert_eq!(gauge.borrow(20, 16), 14, "sixteen threads, two at work");
        assert_eq!(gauge.borrow(5, 16), 0, "nothing is left");
        gauge.release(14);
        assert_eq!(gauge.borrow(3, 16), 3, "fewer wanted than free");
        assert_eq!(gauge.0.load(Ordering::Relaxed), 5);
    }

    #[test]
    fn every_helper_gives_its_own_count_back_for_a_later_borrow() {
        // A count of this test's own: the process-wide one moves with every other test.
        static GAUGE: Gauge = Gauge::new();
        // The projecting thread.
        GAUGE.add(1);
        let mut helpers = Working::borrow_from(&GAUGE, 5, 4).each();
        assert_eq!(helpers.len(), 3, "four threads, one at work");
        assert!(
            Working::borrow_from(&GAUGE, 2, 4).each().is_empty(),
            "nothing is left while every helper works"
        );
        // One helper found no column left.
        drop(helpers.pop());
        let late = Working::borrow_from(&GAUGE, 2, 4);
        assert_eq!(late.count, 1, "a Jacobian under way takes what came free");
        drop(late);
        drop(helpers);
        assert_eq!(
            GAUGE.0.load(Ordering::Relaxed),
            1,
            "only the projecting thread is still counted"
        );
    }

    #[test]
    fn a_full_or_overfull_gauge_lends_nothing() {
        let gauge = Gauge::new();
        gauge.add(40);
        assert_eq!(gauge.borrow(4, 16), 0, "more at work than the machine has");
        assert_eq!(gauge.borrow(0, 64), 0, "nothing wanted");
        assert_eq!(gauge.0.load(Ordering::Relaxed), 40);
    }
}
