//! Rows the CPU tracer has finished, reported while a sub-batch is still running.
//!
//! A sub-batch or a batch item can take far longer than the coordinator's stall window, and the
//! sample count only moves when one ends. The CPU tracers therefore bump a counter after every
//! image row, and the heartbeat of the request carries it (`Progress::rows_done`), so a tracer
//! that works is told apart from one that is wedged.
//!
//! # How the counter travels
//!
//! The counter is a value the request carries: a [`RowSink`] reference rides in the
//! [`super::CpuKit`] of the request (`with_cpu_kit`, `with_unpooled_kit`), in
//! [`super::hybrid::HybridInput`] and in the arguments of `whitted::trace_frame_counted`. The
//! collector of a pass ([`super::rows::Rows`]) counts each committed row on it ([`note_row`]). There
//! is no thread-local, so a pass on any thread counts into the counter its caller named and
//! never into another request's, and a test names its own counter instead of installing a hook.

use std::sync::atomic::{AtomicU64, Ordering};

/// Where the rows a CPU pass finishes are counted: the request's heartbeat counter.
pub trait RowSink: Send + Sync {
    /// Counts one finished row.
    fn row_done(&self);

    /// How many rows were counted so far.
    fn rows(&self) -> u64;

    /// Counts a sign of life of a pass that is queued for processors, on the same counter: the
    /// heartbeat moves, so neither side reads the wait as a stall. A sink that counts rows only
    /// ignores it.
    fn queued(&self) {}
}

impl RowSink for AtomicU64 {
    fn row_done(&self) {
        self.fetch_add(1, Ordering::Relaxed);
    }

    fn rows(&self) -> u64 {
        self.load(Ordering::Relaxed)
    }

    fn queued(&self) {
        self.fetch_add(1, Ordering::Relaxed);
    }
}

/// The counter a pass carries, or `None` for a pass nobody watches.
pub type RowCount<'a> = Option<&'a dyn RowSink>;

/// Counts one finished row on `sink`, if there is one.
pub fn note_row(sink: RowCount<'_>) {
    if let Some(sink) = sink {
        sink.row_done();
    }
}

/// Counts one sign of life of a queued pass on `sink`, if there is one (see [`RowSink::queued`]).
pub fn note_queued(sink: RowCount<'_>) {
    if let Some(sink) = sink {
        sink.queued();
    }
}

/// A counter that also runs `on_row` after every row, on the thread that counts it. The pool
/// collector counts each row on the dispatching thread, so a test can emit a heartbeat
/// synchronously here, before the next row or the sample can be published.
#[cfg(test)]
pub struct OnRow<F> {
    count: AtomicU64,
    on_row: std::sync::Mutex<F>,
}

#[cfg(test)]
impl<F: FnMut() + Send> OnRow<F> {
    pub fn new(on_row: F) -> Self {
        Self {
            count: AtomicU64::new(0),
            on_row: std::sync::Mutex::new(on_row),
        }
    }
}

#[cfg(test)]
impl<F: FnMut() + Send> RowSink for OnRow<F> {
    fn row_done(&self) {
        self.count.fetch_add(1, Ordering::Relaxed);
        let mut on_row = crate::blocks::lock::lock(&self.on_row);
        (*on_row)();
    }

    fn rows(&self) -> u64 {
        self.count.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A finished row counts on exactly the counter the pass carries: two counters of
    /// two requests never see each other's rows, on one thread or on several, and a pass that
    /// carries none counts nothing. A thread-local would count into whatever the thread had
    /// installed, so a pass on a helper thread would be lost.
    #[test]
    fn a_row_counts_on_the_counter_the_pass_carries_and_on_no_other() {
        let (first, second) = (AtomicU64::new(0), AtomicU64::new(0));
        note_row(Some(&first));
        std::thread::scope(|scope| {
            scope.spawn(|| {
                note_row(Some(&first));
                note_row(Some(&second));
            });
            scope.spawn(|| note_row(None));
        });
        assert_eq!((first.rows(), second.rows()), (2, 1));
    }

    /// The test sink counts like the production one and runs its callback once per row.
    #[test]
    fn the_row_callback_runs_once_per_counted_row() {
        let seen = std::sync::Arc::new(AtomicU64::new(0));
        let sink = OnRow::new({
            let seen = std::sync::Arc::clone(&seen);
            move || {
                seen.fetch_add(10, Ordering::Relaxed);
            }
        });
        note_row(Some(&sink));
        note_row(Some(&sink));
        assert_eq!((sink.rows(), seen.load(Ordering::Relaxed)), (2, 20));
    }
}
