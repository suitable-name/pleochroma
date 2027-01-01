//! Scoped fork and join with the caller working alongside any available helpers.

use super::guarded;
use crate::gui::thread_start::{refusal_sentence, start_scoped};
use std::{
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
};

/// Runs each part once and returns the results in part-number order. If a helper cannot start,
/// the caller and any helpers already started finish the remaining parts.
///
/// # Errors
///
/// If a part panics, stops taking new parts and returns the text of the first panic.
pub fn run_parts<T: Send>(
    name: &'static str,
    parts: usize,
    work: impl Fn(usize) -> T + Sync,
) -> Result<Vec<T>, String> {
    run_parts_reporting(name, parts, parts, work, &mut |_| {})
}

/// [`run_parts`] on at most `threads` threads, the calling one included, that says after each
/// finished part how many are done, 1 to `parts`, on the calling thread. For many small parts and
/// a reporter that is not `Send`.
///
/// # Errors
///
/// The text of the first panic of a part.
pub fn run_parts_reporting<T: Send>(
    name: &'static str,
    parts: usize,
    threads: usize,
    work: impl Fn(usize) -> T + Sync,
    finished: &mut dyn FnMut(usize),
) -> Result<Vec<T>, String> {
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let values: Mutex<Vec<(usize, T)>> = Mutex::new(Vec::with_capacity(parts));
    let first_panic: Mutex<Option<String>> = Mutex::new(None);
    // Runs the next part: `None` when there is none left, `Some(false)` for one that panicked.
    let run_next = || {
        if stop.load(Ordering::Acquire) {
            return None;
        }
        let n = next.fetch_add(1, Ordering::Relaxed);
        if n >= parts {
            return None;
        }
        match guarded(name, || work(n)) {
            Ok(value) => {
                values
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((n, value));
                Some(true)
            }
            Err(text) => {
                stop.store(true, Ordering::Release);
                first_panic
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .get_or_insert(text);
                Some(false)
            }
        }
    };
    let (told, heard) = mpsc::channel::<()>();
    thread::scope(|scope| {
        for _ in 1..threads.clamp(1, parts.max(1)) {
            let told = told.clone();
            let run_next = &run_next;
            let helper = start_scoped(name, scope, move || {
                while let Some(ran) = run_next() {
                    if ran {
                        let _ = told.send(());
                    }
                }
            });
            if let Err(error) = helper {
                tracing::warn!("{}", refusal_sentence(name, &error));
                break;
            }
        }
        drop(told);
        let mut count = 0;
        let mut count_one = || {
            count += 1;
            finished(count);
        };
        while let Some(ran) = run_next() {
            if ran {
                count_one();
            }
            while heard.try_recv().is_ok() {
                count_one();
            }
        }
        while heard.recv().is_ok() {
            count_one();
        }
    });
    if let Some(text) = first_panic
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner)
    {
        return Err(text);
    }
    let mut values = values.into_inner().unwrap_or_else(PoisonError::into_inner);
    values.sort_unstable_by_key(|&(n, _)| n);
    Ok(values.into_iter().map(|(_, value)| value).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness_support::{refuse_next_thread, take_thread_refusal};
    use std::collections::HashSet;

    #[test]
    fn every_finished_part_is_reported_once_on_the_calling_thread() {
        let me = thread::current().id();
        let run = |parts: usize, threads: usize| {
            let ids = Mutex::new(HashSet::new());
            let mut reports = Vec::new();
            let values = run_parts_reporting(
                "t",
                parts,
                threads,
                |n| {
                    ids.lock().expect("thread ids").insert(thread::current().id());
                    n
                },
                &mut |count| reports.push((count, thread::current().id())),
            );
            (values, reports, ids.into_inner().expect("thread ids"))
        };
        let all: Vec<_> = (1..=7).map(|count| (count, me)).collect();

        let (values, reports, ids) = run(7, 3);
        assert_eq!(values, Ok((0..7).collect::<Vec<_>>()));
        assert_eq!(reports, all);
        assert!(ids.len() <= 3, "{ids:?}");

        let fault = refuse_next_thread("t");
        let (values, reports, ids) = run(7, 3);
        assert!(fault.reached());
        assert_eq!(values, Ok((0..7).collect::<Vec<_>>()));
        assert_eq!(reports, all);
        assert_eq!(ids, HashSet::from([me]));

        let (values, reports, ids) = run(7, 0);
        assert_eq!(values, Ok((0..7).collect::<Vec<_>>()));
        assert_eq!(reports, all);
        assert_eq!(ids, HashSet::from([me]));

        let (values, reports, _) = run(1, 8);
        assert_eq!(values, Ok(vec![0]));
        assert_eq!(reports, [(1, me)]);

        let (values, reports, _) = run(0, 4);
        assert_eq!(values, Ok(Vec::new()));
        assert_eq!(reports, [] as [(usize, thread::ThreadId); 0]);

        let mut counted = Vec::new();
        let broken = run_parts_reporting(
            "t",
            7,
            1,
            |n| assert_ne!(n, 2, "boom"),
            &mut |count| counted.push(count),
        );
        assert!(broken.is_err_and(|text| text.contains("boom")));
        assert_eq!(counted, [1, 2]);
    }

    #[test]
    fn every_part_runs_once_also_when_every_helper_is_refused() {
        let caller = thread::current().id();
        for refuse in [false, true] {
            let counts = std::array::from_fn::<_, 7, _>(|_| AtomicUsize::new(0));
            let fault = refuse.then(|| refuse_next_thread("t"));
            let observed = run_parts("t", 7, |n| {
                counts[n].fetch_add(1, Ordering::Relaxed);
                (n, thread::current().id())
            })
            .expect("all seven parts ran");
            assert!(observed.iter().map(|&(n, _)| n).eq(0..7));
            assert_eq!(counts.map(AtomicUsize::into_inner), [1; 7]);
            if let Some(fault) = fault {
                assert!(fault.reached());
                assert!(observed.iter().all(|&(_, thread)| thread == caller));
            }
        }

        for parts in [0, 1] {
            let fault = refuse_next_thread("t");
            assert_eq!(run_parts("t", parts, |n| n), Ok((0..parts).collect()));
            assert!(!fault.reached());
            assert!(take_thread_refusal("t"));
        }
    }

    #[test]
    fn a_panicking_part_stops_the_rest_and_is_reported() {
        let seen = Mutex::new(Vec::new());
        let fault = refuse_next_thread("t");
        let answer = run_parts("t", 5, |n| {
            assert!(n != 1, "part {n}");
            seen.lock().expect("parts seen").push(n);
            n
        });
        assert!(fault.reached());
        assert_eq!(answer, Err("part 1".to_owned()));
        assert_eq!(seen.into_inner().expect("parts seen"), [0]);

        let answer = run_parts("t", 5, |n| -> usize { panic!("part {n}") });
        let text = answer.expect_err("the first panic is returned");
        assert!((0..5).any(|n| text == format!("part {n}")), "{text}");
    }
}
