//! Shared columns under ordered threads: order, permits, stops and failures.
//!
//! Every Jacobian here borrows from a count of the test's own, and the threads are ordered by
//! gates, never by time.
use super::{FeasibleSpace, Gauge, Pool, Probes, Seen, Watch};
use crate::{
    Design,
    optimize::{
        constrained::tests::{feasible, octahedron, space},
        space::SearchSpace,
        tests::fixtures::column_bits,
    },
};
use pleochroma::{geometry::meet_solver::SolveControl, share_out::refuse_helpers};
use std::{
    collections::HashSet,
    sync::{
        Barrier, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::{self, ThreadId},
    time::Duration,
};

/// Ten variables (every angle and pin of the octahedron) at a turned facet.
struct Fixture {
    feasible: FeasibleSpace,
    seed: Design,
    x: Vec<f64>,
    current: Vec<f64>,
    space: SearchSpace,
}

const COLUMNS: usize = 10;

impl Fixture {
    fn new() -> Self {
        let original = octahedron();
        let all = vec![0, 1, 2, 3, 4];
        let feasible = feasible(&original, all.clone(), all);
        let mut seed = original;
        seed.tiers[0].angle_deg = 45.2;
        let x = feasible.parameters(&seed).expect("pinned");
        assert_eq!(x.len(), COLUMNS);
        let current = feasible
            .baseline
            .residuals(&seed, &SolveControl::default())
            .expect("residuals");
        Self {
            feasible,
            seed,
            x,
            current,
            space: space(&[]),
        }
    }

    fn probes(&self) -> Probes<'_> {
        self.feasible
            .probes(&self.seed, &self.x, &self.current, &self.space)
    }

    /// The columns computed one after the other: the reference. The run forgets what they
    /// cost, so each test starts cold.
    fn alone(&self) -> Vec<Vec<u64>> {
        let columns = self
            .probes()
            .columns(&SolveControl::default())
            .expect("columns");
        self.space.probe_cost().forget();
        assert_eq!(columns.len(), COLUMNS);
        column_bits(&columns)
    }

    /// The columns of a Jacobian that borrows from `gauge` up to `limit` and tells `see`.
    fn watched(
        &self,
        gauge: &Gauge,
        limit: usize,
        first_is_slow: bool,
        control: &SolveControl<'_>,
        see: &(dyn Fn(Seen) -> bool + Sync),
    ) -> Option<Vec<Vec<u64>>> {
        let mut probes = self.probes();
        probes.pool = Pool { gauge, limit };
        probes.watch = Some(Watch {
            first_is_slow: Some(first_is_slow),
            see,
        });
        probes.columns(control).map(|columns| column_bits(&columns))
    }
}

/// A count with the projecting thread on it, as `Working::enter` leaves it.
fn gauge() -> Gauge {
    let gauge = Gauge::new();
    gauge.add(1);
    gauge
}

fn count(gauge: &Gauge) -> usize {
    gauge.0.load(Ordering::Relaxed)
}

/// Which thread computed which column.
#[derive(Default)]
struct Ledger(Mutex<Vec<(usize, ThreadId)>>);

impl Ledger {
    fn note(&self, seen: Seen) {
        if let Seen::Computed(column) = seen {
            self.0
                .lock()
                .expect("the ledger")
                .push((column, thread::current().id()));
        }
    }

    /// Every column exactly once; the threads that computed them.
    fn complete(&self) -> HashSet<ThreadId> {
        let entries = self.0.lock().expect("the ledger").clone();
        let mut columns: Vec<usize> = entries.iter().map(|&(column, _)| column).collect();
        columns.sort_unstable();
        assert_eq!(
            columns,
            (0..COLUMNS).collect::<Vec<_>>(),
            "no gap, no repeat"
        );
        entries.into_iter().map(|(_, thread)| thread).collect()
    }
}

/// A turn counter threads wait on. The bound only turns a broken gate into a failure.
struct Turn(Mutex<usize>, Condvar);

impl Turn {
    fn new(start: usize) -> Self {
        Self(Mutex::new(start), Condvar::new())
    }

    fn step(&self, change: impl FnOnce(usize) -> usize) {
        let mut value = self.0.lock().expect("the turn");
        *value = change(*value);
        drop(value);
        self.1.notify_all();
    }

    fn wait(&self, mut ready: impl FnMut(usize) -> bool) {
        let (value, timed_out) = self
            .1
            .wait_timeout_while(
                self.0.lock().expect("the turn"),
                Duration::from_secs(120),
                |v| !ready(*v),
            )
            .expect("the turn");
        drop(value);
        assert!(!timed_out.timed_out(), "a gate never opened");
    }
}

/// With no spare thread the shared path runs on the projecting thread alone, and a quick
/// first column shares nothing and teaches the run nothing.
#[test]
fn no_spare_worker_and_a_quick_start_stay_on_the_projecting_thread() {
    let fixture = Fixture::new();
    let reference = fixture.alone();
    for (slow, limit) in [(false, 8), (true, 1)] {
        let (gauge, ledger) = (gauge(), Ledger::default());
        let see = |seen: Seen| {
            ledger.note(seen);
            assert_eq!(count(&gauge), 1, "nothing is borrowed");
            true
        };
        let columns = fixture.watched(&gauge, limit, slow, &SolveControl::default(), &see);
        assert_eq!(columns.as_ref(), Some(&reference), "slow {slow}");
        assert_eq!(ledger.complete(), HashSet::from([thread::current().id()]));
        assert_eq!(count(&gauge), 1);
        assert_eq!(fixture.space.probe_cost().is_slow(), slow);
    }
}

/// With a refused helper the columns are complete, the borrowed count goes back, and the
/// refusal is not repeated for every column.
#[test]
fn a_refused_probe_helper_gives_its_place_back_and_is_not_asked_again() {
    let fixture = Fixture::new();
    let reference = fixture.alone();
    // (helpers granted, slow from the start, the count full at the start)
    let rows = [
        (0, true, false),
        (0, false, false),
        (1, true, false),
        (0, true, true),
    ];
    for (row, (granted, slow, full)) in rows.into_iter().enumerate() {
        fixture.space.probe_cost().forget();
        if slow {
            fixture.space.probe_cost().note_slow();
        }
        let (gauge, ledger) = (gauge(), Ledger::default());
        if full {
            gauge.add(3);
        }
        let takes = AtomicUsize::new(0);
        let highest = AtomicUsize::new(0);
        let see = |seen: Seen| {
            ledger.note(seen);
            if seen == Seen::OwnTake {
                if takes.fetch_add(1, Ordering::Relaxed) == 0 && full {
                    gauge.release(2);
                }
                highest.fetch_max(count(&gauge), Ordering::Relaxed);
            }
            true
        };
        let refused = refuse_helpers(granted);
        let columns = fixture.watched(&gauge, 4, true, &SolveControl::default(), &see);
        assert_eq!(columns.as_ref(), Some(&reference), "row {row}");
        let threads = ledger.complete();
        assert_eq!(refused.refused(), 1, "row {row}");
        assert_eq!(count(&gauge), if full { 2 } else { 1 }, "row {row}");
        if granted == 0 {
            assert_eq!(threads, HashSet::from([thread::current().id()]), "row {row}");
            let expected = if full { 2 } else { 1 };
            assert_eq!(highest.load(Ordering::Relaxed), expected, "row {row}");
        }
    }
}

/// A cold start with a partial grant: column 0 alone, then three threads hold a column
/// each with exactly the limit counted, and every permit comes back. Fails for a leaked
/// permit, a helper over the limit, or a column taken twice or not at all.
#[test]
fn a_partial_grant_holds_exactly_the_limit_and_returns_it() {
    let fixture = Fixture::new();
    let reference = fixture.alone();
    let (gauge, ledger) = (gauge(), Ledger::default());
    let together = Barrier::new(3);
    let caller = thread::current().id();
    let see = |seen: Seen| {
        if seen == Seen::Computed(0) {
            assert_eq!(thread::current().id(), caller, "timed on the caller");
            assert_eq!(count(&gauge), 1);
        }
        if matches!(seen, Seen::Computed(1..=3)) {
            together.wait();
            let counted = count(&gauge);
            together.wait();
            assert_eq!(counted, 3, "the caller and the two it borrowed");
        }
        ledger.note(seen);
        true
    };
    let columns = fixture.watched(&gauge, 3, true, &SolveControl::default(), &see);
    assert_eq!(columns, Some(reference));
    assert_eq!(ledger.complete().len(), 3, "two helpers and the caller");
    assert_eq!(count(&gauge), 1, "every permit came back");
}

/// The projecting thread takes the LAST column after helpers took all the others, so the
/// order the columns arrive in is not the variables' order. Fails when they are assembled as
/// they complete.
#[test]
fn columns_are_assembled_by_variable_not_by_arrival() {
    let fixture = Fixture::new();
    let reference = fixture.alone();
    fixture.space.probe_cost().note_slow();
    let (gauge, ledger) = (gauge(), Ledger::default());
    let caller = thread::current().id();
    // One helper for each column but one: each holds its column until the caller has its own,
    // so none can take the last.
    let (started, released) = (Turn::new(0), Turn::new(0));
    let see = |seen: Seen| {
        match seen {
            Seen::Starting(_) if thread::current().id() == caller => released.step(|_| 1),
            Seen::Starting(_) => {
                started.step(|n| n + 1);
                released.wait(|open| open == 1);
            }
            Seen::OwnTake => started.wait(|n| n >= COLUMNS - 1),
            Seen::Computed(_) => {}
        }
        ledger.note(seen);
        true
    };
    let columns = fixture.watched(&gauge, COLUMNS, true, &SolveControl::default(), &see);
    assert_eq!(columns, Some(reference));
    ledger.complete();
    let entries = ledger.0.lock().expect("the ledger");
    let own: Vec<usize> = entries
        .iter()
        .filter(|(_, thread)| *thread == caller)
        .map(|&(column, _)| column)
        .collect();
    assert_eq!(own, [COLUMNS - 1]);
    drop(entries);
    assert_eq!(count(&gauge), 1);
}

/// One thread per column, finishing in reverse variable order.
#[test]
fn a_reversed_completion_order_gives_the_same_jacobian() {
    let fixture = Fixture::new();
    let reference = fixture.alone();
    fixture.space.probe_cost().note_slow();
    let (gauge, ledger) = (gauge(), Ledger::default());
    let together = Barrier::new(COLUMNS);
    let turn = Turn::new(COLUMNS);
    let see = |seen: Seen| {
        if let Seen::Computed(column) = seen {
            together.wait();
            turn.wait(|left| left == column + 1);
            ledger.note(seen);
            turn.step(|left| left - 1);
        }
        true
    };
    let columns = fixture.watched(&gauge, COLUMNS, true, &SolveControl::default(), &see);
    assert_eq!(columns, Some(reference));
    let order: Vec<usize> = ledger
        .0
        .lock()
        .expect("the ledger")
        .iter()
        .map(|&(column, _)| column)
        .collect();
    assert_eq!(order, (0..COLUMNS).rev().collect::<Vec<_>>());
    assert_eq!(ledger.complete().len(), COLUMNS);
    assert_eq!(count(&gauge), 1);
}

/// A cancel in mid-work and one failed column each give no Jacobian at all, return every
/// permit, and leave a repeat that succeeds. Fails for a partial result or a leaked permit.
#[test]
fn a_cancel_or_a_failed_column_leaves_nothing_behind() {
    let fixture = Fixture::new();
    let reference = fixture.alone();
    fixture.space.probe_cost().note_slow();
    let gauge = gauge();
    for cancelling in [true, false] {
        for limit in [1, 4] {
            let cancel = AtomicBool::new(false);
            let see = |seen: Seen| {
                if cancelling && seen == Seen::Starting(3) {
                    cancel.store(true, Ordering::Relaxed);
                }
                cancelling || seen != Seen::Computed(3)
            };
            let control = SolveControl::with_cancel(&cancel);
            let stopped = fixture.watched(&gauge, limit, true, &control, &see);
            assert_eq!(stopped, None, "cancel {cancelling}, limit {limit}");
            assert_eq!(count(&gauge), 1, "cancel {cancelling}, limit {limit}");

            let all = |_: Seen| true;
            let again = fixture.watched(&gauge, limit, true, &SolveControl::default(), &all);
            assert_eq!(again.as_ref(), Some(&reference));
            assert_eq!(count(&gauge), 1);
        }
    }

    // A residual count that differs, shared between helpers.
    let mut probes = fixture.probes();
    probes.pool = Pool {
        gauge: &gauge,
        limit: 4,
    };
    probes.current = &fixture.current[1..];
    let see = |_: Seen| true;
    probes.watch = Some(Watch {
        first_is_slow: Some(true),
        see: &see,
    });
    assert_eq!(probes.columns(&SolveControl::default()), None);
    assert_eq!(count(&gauge), 1);
}
