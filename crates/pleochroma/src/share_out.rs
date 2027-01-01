//! Splitting a calculation over helper threads that the system may refuse.
//!
//! `Scope::spawn` panics when the system refuses a thread. Here a refused helper is simply
//! missing: the calling thread takes part, and every part of the work is done exactly once. A
//! refusal costs only time, so it is written to the log and told to nobody else.
//!
//! Three shapes of that: [`share_out`] over a list of items, [`beside`] for one piece next to
//! the calling thread's own, and [`claim_parts`] for numbered parts that a cancel can stop.

use std::{
    io,
    panic::resume_unwind,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::{self, Scope, ScopedJoinHandle},
};

#[cfg(any(test, feature = "refuse-helpers"))]
pub use seam::{RefusedHelpers, refuse_helpers};

/// Starts one helper thread, or says that the system refused it. `Scope::spawn` would panic.
///
/// # Errors
///
/// The system's reason. Nothing of `work` has run then.
pub fn start_helper<'scope, T: Send + 'scope>(
    scope: &'scope Scope<'scope, '_>,
    work: impl FnOnce() -> T + Send + 'scope,
) -> io::Result<ScopedJoinHandle<'scope, T>> {
    #[cfg(any(test, feature = "refuse-helpers"))]
    seam::permit().inspect_err(tell_refusal)?;
    thread::Builder::new()
        .spawn_scoped(scope, work)
        .inspect_err(tell_refusal)
}

/// Writes one refused helper to the log.
fn tell_refusal(error: &io::Error) {
    tracing::warn!(%error, "a helper thread was refused");
}

/// Runs `work` once for every item, on up to one thread per item with the calling one among
/// them, and returns the results in the order of the items.
///
/// The caller decides the number of threads by the number of items it makes. A panic of `work`
/// reaches the caller with its own payload.
pub fn share_out<I: Send, T: Send>(items: Vec<I>, work: impl Fn(I) -> T + Sync) -> Vec<T> {
    if items.len() <= 1 {
        return items.into_iter().map(work).collect();
    }
    let helpers = items.len() - 1;
    let waiting = Mutex::new(items.into_iter().enumerate());
    let take = || {
        let mut done = Vec::new();
        loop {
            // A statement of its own, so the lock is free while the item is worked on.
            let next = waiting.lock().unwrap_or_else(PoisonError::into_inner).next();
            let Some((index, item)) = next else {
                break done;
            };
            done.push((index, work(item)));
        }
    };
    let mut done = thread::scope(|scope| {
        // `map_while` stops at the first refusal.
        let handles: Vec<_> = (0..helpers)
            .map_while(|_| start_helper(scope, take).ok())
            .collect();
        let mut done = take();
        for handle in handles {
            done.extend(
                handle
                    .join()
                    .unwrap_or_else(|payload| resume_unwind(payload)),
            );
        }
        done
    });
    done.sort_unstable_by_key(|&(index, _)| index);
    done.into_iter().map(|(_, result)| result).collect()
}

/// Runs `aside` on a helper thread while the calling thread runs `here`.
///
/// When the system refuses the helper, the calling thread runs `here` and then `aside`. A panic
/// of `aside` goes on with its payload. `here` must not wait for something only `aside` does:
/// without a helper it would wait for ever.
pub fn beside<A: Send, B>(aside: impl FnOnce() -> A + Send, here: impl FnOnce() -> B) -> (A, B) {
    let waiting = Mutex::new(Some(aside));
    // Only one side takes the work, the helper or the calling thread.
    let take = || {
        waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    };
    thread::scope(|scope| {
        let helper = start_helper(scope, || take().map(|work| work()));
        let mine = here();
        let done = helper.map_or_else(
            |_| take().map(|work| work()),
            |handle| {
                handle
                    .join()
                    .unwrap_or_else(|payload| resume_unwind(payload))
            },
        );
        let Some(done) = done else {
            unreachable!("one side runs the work")
        };
        (done, mine)
    })
}

/// Works on the parts `0..parts`, claimed one after the other by up to `threads` threads.
///
/// The calling thread is one of them. A lane ends when no part is left or `cancel` is raised.
/// Gives each lane's `state`, and the finished parts in ascending order.
pub fn claim_parts<S: Send, T: Send>(
    parts: usize,
    threads: usize,
    cancel: &AtomicBool,
    state: impl Fn() -> S + Sync,
    work: impl Fn(&mut S, usize) -> T + Sync,
) -> (Vec<S>, Vec<(usize, T)>) {
    let next = AtomicUsize::new(0);
    let lanes = share_out((0..threads.clamp(1, parts.max(1))).collect(), |_: usize| {
        let mut kept = state();
        let mut finished = Vec::new();
        while !cancel.load(Ordering::Relaxed) {
            let number = next.fetch_add(1, Ordering::Relaxed);
            if number >= parts {
                break;
            }
            finished.push((number, work(&mut kept, number)));
        }
        (kept, finished)
    });
    let mut states = Vec::with_capacity(lanes.len());
    let mut all = Vec::new();
    for (kept, finished) in lanes {
        states.push(kept);
        all.extend(finished);
    }
    all.sort_unstable_by_key(|&(number, _)| number);
    (states, all)
}

/// The seam of test builds that refuses helper threads.
#[cfg(any(test, feature = "refuse-helpers"))]
mod seam {
    use std::{cell::Cell, io, marker::PhantomData};

    /// What the seam of one thread still grants and has refused.
    #[derive(Clone, Copy)]
    struct Refusal {
        allowed: usize,
        refused: usize,
    }

    thread_local! {
        static REFUSAL: Cell<Option<Refusal>> = const { Cell::new(None) };
    }

    /// While it lives, the thread that made it has its helpers refused; see [`refuse_helpers`].
    pub struct RefusedHelpers {
        previous: Option<Refusal>,
        /// The guard belongs to the thread that armed it.
        thread_bound: PhantomData<*const ()>,
    }

    impl RefusedHelpers {
        /// How many starts this guard has refused.
        #[must_use]
        pub fn refused(&self) -> usize {
            REFUSAL.get().map_or(0, |refusal| refusal.refused)
        }
    }

    impl Drop for RefusedHelpers {
        fn drop(&mut self) {
            REFUSAL.set(self.previous);
        }
    }

    /// Lets the next `after` helper starts of this thread succeed and refuses the ones behind
    /// them, until the guard is dropped.
    #[must_use = "helpers are refused only while the guard lives"]
    pub fn refuse_helpers(after: usize) -> RefusedHelpers {
        let previous = REFUSAL.replace(Some(Refusal {
            allowed: after,
            refused: 0,
        }));
        RefusedHelpers {
            previous,
            thread_bound: PhantomData,
        }
    }

    /// Whether the seam lets this thread start one more helper.
    pub(super) fn permit() -> io::Result<()> {
        let Some(mut refusal) = REFUSAL.get() else {
            return Ok(());
        };
        let granted = refusal.allowed > 0;
        if granted {
            refusal.allowed -= 1;
        } else {
            refusal.refused += 1;
        }
        REFUSAL.set(Some(refusal));
        if granted {
            Ok(())
        } else {
            Err(io::Error::other("the test seam refused the helper thread"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{beside, claim_parts, refuse_helpers, share_out, start_helper};
    use std::{
        collections::HashSet,
        panic::{AssertUnwindSafe, catch_unwind},
        sync::{
            Mutex, PoisonError,
            atomic::{AtomicBool, AtomicUsize, Ordering},
            mpsc,
        },
        thread::{self, ThreadId},
        time::Duration,
    };

    /// Shares `items` numbers out: the results, the visits of each item and the threads used.
    fn shared(items: usize) -> (Vec<usize>, Vec<usize>, HashSet<ThreadId>) {
        let visits: Vec<AtomicUsize> = (0..items).map(|_| AtomicUsize::new(0)).collect();
        let threads = Mutex::new(HashSet::new());
        let results = share_out((0..items).collect(), |n: usize| {
            visits[n].fetch_add(1, Ordering::Relaxed);
            threads
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(thread::current().id());
            10 * n
        });
        let visits = visits.iter().map(|v| v.load(Ordering::Relaxed)).collect();
        let threads = threads.into_inner().unwrap_or_else(PoisonError::into_inner);
        (results, visits, threads)
    }

    #[test]
    fn every_item_is_done_once_and_in_order_with_any_number_of_helpers() {
        let rows: [(usize, Option<usize>, usize); 5] = [
            (9, None, 0),
            (9, Some(2), 1),
            (9, Some(0), 1),
            (1, Some(0), 0),
            (0, Some(0), 0),
        ];
        for (items, after, refusals) in rows {
            let guard = after.map(refuse_helpers);
            let (results, visits, threads) = shared(items);
            let expected: Vec<usize> = (0..items).map(|n| 10 * n).collect();
            assert_eq!(results, expected, "{items} items, {after:?}");
            assert_eq!(visits, vec![1; items], "{items} items, {after:?}");
            if let Some(guard) = &guard {
                assert_eq!(guard.refused(), refusals, "{items} items, {after:?}");
            }
            if items == 9 && after == Some(0) {
                assert_eq!(threads, HashSet::from([thread::current().id()]));
            }
        }
        thread::scope(|scope| {
            assert!(start_helper(scope, || ()).is_ok(), "no guard lives");
        });
    }

    #[test]
    fn a_piece_beside_the_calling_thread_runs_with_and_without_a_helper() {
        let current = || thread::current().id();
        let here_thread = current();

        let ((aside_thread, one), (mine, two)) = beside(|| (current(), 1), || (current(), 2));
        assert_eq!((one, two), (1, 2));
        assert_eq!(mine, here_thread);
        assert_ne!(aside_thread, here_thread);

        // With a helper each piece waits for the other, so both run at once.
        let (to_here, from_aside) = mpsc::channel();
        let (to_aside, from_here) = mpsc::channel();
        let wait = Duration::from_secs(30);
        let (aside_met, here_met) = beside(
            move || {
                to_here.send(()).is_ok() && from_here.recv_timeout(wait).is_ok()
            },
            move || {
                to_aside.send(()).is_ok() && from_aside.recv_timeout(wait).is_ok()
            },
        );
        assert!(aside_met && here_met);

        let refused = refuse_helpers(0);
        let order = Mutex::new(Vec::new());
        let note = |name: &'static str| {
            order
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(name);
            current()
        };
        let (aside_thread, mine) = beside(|| note("aside"), || note("here"));
        assert_eq!((aside_thread, mine), (here_thread, here_thread));
        assert_eq!(
            order.into_inner().unwrap_or_else(PoisonError::into_inner),
            ["here", "aside"]
        );
        assert_eq!(refused.refused(), 1);
    }

    #[test]
    fn a_panic_beside_the_calling_thread_keeps_its_payload() {
        for after in [None, Some(0)] {
            let _guard = after.map(refuse_helpers);
            let aside = catch_unwind(AssertUnwindSafe(|| {
                beside::<(), ()>(|| panic!("aside"), || ())
            }));
            let here = catch_unwind(AssertUnwindSafe(|| {
                beside::<(), ()>(|| (), || panic!("here"))
            }));
            let payloads = [aside, here].map(|outcome| outcome.expect_err("a piece panics"));
            assert_eq!(
                payloads
                    .each_ref()
                    .map(|payload| payload.downcast_ref::<&str>().copied()),
                [Some("aside"), Some("here")],
                "{after:?}"
            );
        }
    }

    /// One row of the claim test: the parts, the threads, the helpers granted and the lanes.
    struct Claim {
        parts: usize,
        threads: usize,
        granted: Option<usize>,
        lanes: usize,
    }

    #[test]
    fn parts_are_claimed_once_and_come_back_in_order() {
        let claim = |parts, threads, granted, lanes| Claim {
            parts,
            threads,
            granted,
            lanes,
        };
        let rows = [
            claim(50, 4, None, 4),
            claim(50, 4, Some(1), 4),
            claim(50, 4, Some(0), 4),
            claim(3, 8, None, 3),
            claim(1, 1, None, 1),
            claim(0, 4, None, 1),
        ];
        for row in rows {
            let guard = row.granted.map(refuse_helpers);
            let visits: Vec<AtomicUsize> = (0..row.parts).map(|_| AtomicUsize::new(0)).collect();
            let threads = Mutex::new(HashSet::new());
            let (counts, done) = claim_parts(
                row.parts,
                row.threads,
                &AtomicBool::new(false),
                || 0_usize,
                |count, part| {
                    *count += 1;
                    visits[part].fetch_add(1, Ordering::Relaxed);
                    threads
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(thread::current().id());
                    10 * part
                },
            );
            drop(guard);
            let note = format!("{} parts, {:?}", row.parts, row.granted);
            let expected: Vec<(usize, usize)> = (0..row.parts).map(|n| (n, 10 * n)).collect();
            assert_eq!(done, expected, "{note}");
            assert!(
                visits.iter().all(|seen| seen.load(Ordering::Relaxed) == 1),
                "{note}"
            );
            assert_eq!(counts.iter().sum::<usize>(), row.parts, "{note}");
            assert_eq!(counts.len(), row.lanes, "{note}");
            if row.granted == Some(0) {
                let threads = threads.into_inner().unwrap_or_else(PoisonError::into_inner);
                assert_eq!(threads, HashSet::from([thread::current().id()]), "{note}");
            }
        }
    }

    #[test]
    fn a_cancel_ends_the_claiming_at_the_next_part() {
        let _refused = refuse_helpers(0);
        let cancel = AtomicBool::new(false);
        let (_, done) = claim_parts(
            100,
            4,
            &cancel,
            || (),
            |(), part| {
                if part == 4 {
                    cancel.store(true, Ordering::Relaxed);
                }
                part
            },
        );
        assert_eq!(done, [(0, 0), (1, 1), (2, 2), (3, 3), (4, 4)]);

        let (counts, none) = claim_parts(
            100,
            4,
            &cancel,
            || 0_usize,
            |count, part| {
                *count += 1;
                part
            },
        );
        assert_eq!(none, [] as [(usize, usize); 0]);
        assert_eq!(counts, [0, 0, 0, 0]);
    }

    #[test]
    fn a_panic_in_an_item_reaches_the_caller_with_its_payload() {
        for after in [None, Some(0)] {
            let _guard = after.map(refuse_helpers);
            let outcome = catch_unwind(AssertUnwindSafe(|| {
                share_out(vec![0, 1, 2], |n: i32| assert!(n != 1, "item one"))
            }));
            let payload = outcome.expect_err("item one panics");
            assert_eq!(
                payload.downcast_ref::<&str>(),
                Some(&"item one"),
                "{after:?}"
            );
        }
    }
}
