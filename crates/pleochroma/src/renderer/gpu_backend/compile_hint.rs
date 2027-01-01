//! The one-time line a command-line render says while the graphics card's shaders are compiled.
//!
//! The first GPU render after an install or an update compiles the kernels it needs, which
//! takes 30 to 60 seconds with the graphics card idle and no sample traced yet. The run says so
//! once, so the wait is not mistaken for a hang. This module prints nothing itself: the caller
//! hands in how the line is said.
//!
//! The number of pipelines the process compiled from source instead of loading them from the
//! cache (`GpuBackend::fresh_pipeline_compiles`) is read when the render starts and polled by a
//! small watcher thread while the render runs. The line is said when the number has risen and no
//! sample has been traced yet. A graphics driver that keeps no cache never raises the number
//! (it has no cache to miss), so nothing is said instead of promising a cache it lacks.

use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

use super::GpuBackend;
use crate::share_out::start_helper;

/// The line, ending in an ellipsis.
pub const COMPILE_HINT: &str = "Compiling the graphics card's shaders (the first run after an install or an update; later runs load them from the cache)\u{2026}";

/// How often the watcher reads the counter. The counter is one atomic load, so this is cheap, and
/// it is also how long the end of a render waits for the watcher to notice it is over.
const POLL: Duration = Duration::from_millis(50);

/// Whether this process has said the line already: it is said at most once.
static PRINTED: AtomicBool = AtomicBool::new(false);

/// Whether the line is due: shaders were compiled since the render started (`now` is above
/// `baseline`), no sample has been traced yet, and the line was not said before.
const fn should_print(baseline: u64, now: u64, samples_started: bool, printed: bool) -> bool {
    now > baseline && !samples_started && !printed
}

/// Tells the watcher the render is over when it drops, on every path out of the render,
/// a panic included.
struct FinishOnDrop<'a>(&'a AtomicBool);

impl Drop for FinishOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// What the watcher looks at and speaks through.
struct Watch<'a> {
    /// The number of pipelines compiled from source so far.
    compiles: &'a (dyn Fn() -> u64 + Sync),
    /// Raised once the line has been said.
    printed: &'a AtomicBool,
    /// Says the line.
    say: &'a (dyn Fn(&str) + Sync),
}

/// Reads the counter until the render ends, the first sample is traced or the line is said.
fn watch_counter(
    watch: &Watch<'_>,
    baseline: u64,
    samples_started: &AtomicBool,
    finished: &AtomicBool,
) {
    loop {
        if finished.load(Ordering::Acquire) {
            return;
        }
        let started = samples_started.load(Ordering::Acquire);
        let due = should_print(
            baseline,
            (watch.compiles)(),
            started,
            watch.printed.load(Ordering::Relaxed),
        );
        if due {
            if !watch.printed.swap(true, Ordering::AcqRel) {
                (watch.say)(COMPILE_HINT);
            }
            return;
        }
        if started {
            return;
        }
        thread::sleep(POLL);
    }
}

/// Runs `render` and says [`COMPILE_HINT`] once per process when shaders are compiled before the first sample. A watcher thread the system refuses costs only the line.
///
/// `watching` is `false` for a quiet run and for a run that does not use the graphics card: the
/// render then runs as it is. `samples_started` is raised by the caller at the first traced
/// sample.
pub fn while_rendering<R>(
    watching: bool,
    samples_started: &AtomicBool,
    say: &(dyn Fn(&str) + Sync),
    render: impl FnOnce() -> R,
) -> R {
    if !watching {
        return render();
    }
    let watch = Watch {
        compiles: &GpuBackend::fresh_pipeline_compiles,
        printed: &PRINTED,
        say,
    };
    watched(&watch, samples_started, render)
}

/// Runs `render` with a watcher beside it, if the system grants one.
fn watched<R>(watch: &Watch<'_>, samples_started: &AtomicBool, render: impl FnOnce() -> R) -> R {
    let baseline = (watch.compiles)();
    let finished = AtomicBool::new(false);
    thread::scope(|scope| {
        // Without a watcher there is no line; the render goes on as it is.
        let _ = start_helper(scope, || {
            watch_counter(watch, baseline, samples_started, &finished);
        });
        let _finish = FinishOnDrop(&finished);
        render()
    })
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            Mutex, PoisonError,
            atomic::{AtomicU64, AtomicUsize},
            mpsc,
        },
        time::Instant,
    };

    use super::*;
    use crate::share_out::refuse_helpers;

    /// Waits until the counter was read `wanted` times.
    fn wait_for_reads(reads: &AtomicUsize, wanted: usize) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while reads.load(Ordering::SeqCst) < wanted {
            assert!(Instant::now() < deadline, "the watcher never looked");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_render_goes_on_without_its_watcher() {
        let refused = refuse_helpers(0);
        let calls = AtomicU64::new(3);
        let compiles = || calls.fetch_add(1, Ordering::SeqCst);
        let printed = AtomicBool::new(false);
        let said = Mutex::new(Vec::new());
        let say = |line: &str| {
            said.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(line.to_owned());
        };
        let watch = Watch {
            compiles: &compiles,
            printed: &printed,
            say: &say,
        };
        assert_eq!(watched(&watch, &AtomicBool::new(false), || 7), 7);
        assert_eq!(
            *said.lock().unwrap_or_else(PoisonError::into_inner),
            [] as [String; 0]
        );
        assert!(!printed.load(Ordering::SeqCst));
        assert_eq!(refused.refused(), 1);
    }

    #[test]
    fn the_line_is_said_once_when_the_counter_rises_before_the_first_sample() {
        let counter = AtomicU64::new(3);
        let reads = AtomicUsize::new(0);
        let compiles = || {
            let now = counter.load(Ordering::SeqCst);
            reads.fetch_add(1, Ordering::SeqCst);
            now
        };
        let (sent, heard) = mpsc::channel();
        let said = Mutex::new(Vec::new());
        let say = |line: &str| {
            said.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(line.to_owned());
            // Only the first run waits for the line.
            let _ = sent.send(());
        };
        let printed = AtomicBool::new(false);
        let watch = Watch {
            compiles: &compiles,
            printed: &printed,
            say: &say,
        };
        let waiting = AtomicBool::new(false);

        watched(&watch, &waiting, || {
            counter.store(4, Ordering::SeqCst);
            heard
                .recv_timeout(Duration::from_secs(30))
                .expect("the line is said");
        });
        let lines = || said.lock().unwrap_or_else(PoisonError::into_inner).clone();
        assert_eq!(lines(), [COMPILE_HINT]);

        // From here the counter is higher at every read, so the watcher sees a rise for sure.
        let rising = || {
            reads.fetch_add(1, Ordering::SeqCst);
            counter.fetch_add(1, Ordering::SeqCst)
        };

        // Said before: the watcher keeps looking and keeps quiet.
        let again = Watch {
            compiles: &rising,
            printed: &printed,
            say: &say,
        };
        reads.store(0, Ordering::SeqCst);
        watched(&again, &waiting, || wait_for_reads(&reads, 3));
        assert_eq!(lines(), [COMPILE_HINT]);

        // Samples are being traced: not due, although the line was not said yet.
        let unsaid = AtomicBool::new(false);
        let fresh = Watch {
            compiles: &rising,
            printed: &unsaid,
            say: &say,
        };
        reads.store(0, Ordering::SeqCst);
        watched(&fresh, &AtomicBool::new(true), || wait_for_reads(&reads, 2));
        assert_eq!(lines(), [COMPILE_HINT]);
        assert!(!unsaid.load(Ordering::SeqCst));
    }

    #[test]
    fn the_line_is_due_when_the_counter_rose_before_the_first_sample() {
        assert!(should_print(3, 4, false, false));
        assert!(should_print(0, 40, false, false));
    }

    #[test]
    fn the_line_waits_while_the_counter_is_where_the_render_started() {
        assert!(!should_print(3, 3, false, false));
    }

    #[test]
    fn the_line_is_not_due_once_samples_are_being_traced() {
        assert!(!should_print(3, 9, true, false));
    }

    #[test]
    fn the_line_prints_once_per_process() {
        assert!(!should_print(3, 9, false, true));
    }

    #[test]
    fn a_render_that_is_not_watched_just_runs() {
        let started = AtomicBool::new(false);
        assert_eq!(while_rendering(false, &started, &|_| {}, || 7), 7);
    }

    #[test]
    fn the_watcher_ends_with_the_render() {
        // A render that compiles nothing: the watcher polls, sees the end and returns.
        let started = AtomicBool::new(false);
        assert_eq!(while_rendering(true, &started, &|_| {}, || "done"), "done");
    }

    #[test]
    fn the_line_names_the_cache_and_ends_in_an_ellipsis() {
        assert!(COMPILE_HINT.starts_with("Compiling the graphics card's shaders"));
        assert!(COMPILE_HINT.contains("later runs load them from the cache"));
        assert!(COMPILE_HINT.ends_with('\u{2026}'));
    }
}
