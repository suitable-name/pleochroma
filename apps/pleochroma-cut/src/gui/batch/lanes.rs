//! The start of a batch's lanes one by one, a lane that dies, and the words about both.

use crate::gui::background::{Lost, guarded};
use std::{
    io,
    sync::atomic::{AtomicU32, Ordering},
};

/// Calls `start` up to `count` times and stops at the first refusal, which is logged once with
/// `what`. The lanes that run are returned.
pub(super) fn start_up_to<H>(
    count: u32,
    what: &str,
    mut start: impl FnMut() -> io::Result<H>,
) -> Vec<H> {
    let mut lanes = Vec::new();
    for _ in 0..count {
        match start() {
            Ok(lane) => lanes.push(lane),
            Err(error) => {
                let started = lanes.len();
                tracing::warn!(
                    "{what}: {started} of {count} threads run, the system refused another one: \
                     {error}"
                );
                break;
            }
        }
    }
    lanes
}

/// Runs one lane; a panic is logged and counted in `lost`.
pub(super) fn run_lane(lost: &AtomicU32, what: &str, lane: impl FnOnce()) {
    if guarded(what, lane).is_err() {
        lost.fetch_add(1, Ordering::Relaxed);
    }
}

/// The dialog line of a batch thread that gave no answer.
pub(super) fn lost_batch_sentence(lost: &Lost, not_started: &str, ended: &str) -> String {
    match lost {
        Lost::NotStarted(_) => lost.sentence(not_started),
        Lost::Panicked | Lost::Closed => lost.sentence(ended),
    }
}

/// ", 88 not reached" for the designs no lane finished; empty for none.
pub(super) fn not_reached_clause(count: u32) -> String {
    if count == 0 {
        String::new()
    } else {
        format!(", {count} not reached")
    }
}

/// The sentence after a summary whose batch lost a lane and left designs behind without the
/// user cancelling it; empty otherwise.
pub(super) fn lost_lanes_sentence(lost: u32, not_reached: u32, cancelled: bool) -> String {
    if lost == 0 || not_reached == 0 || cancelled {
        String::new()
    } else {
        " Part of the batch stopped because of an internal error. Run it again for the rest."
            .to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lanes_stop_at_the_first_refusal_and_a_panic_is_counted() {
        for (count, refused_at, expected, calls_expected) in [
            (3, None, vec![1, 2, 3], 3),
            (3, Some(2), vec![1], 2),
            (3, Some(1), vec![], 1),
            (0, None, vec![], 0),
        ] {
            let mut calls = 0;
            let lanes = start_up_to(count, "test lanes", || {
                calls += 1;
                if refused_at.is_some_and(|from| calls >= from) {
                    Err(io::Error::other("no more"))
                } else {
                    Ok(calls)
                }
            });
            assert_eq!(lanes, expected, "count {count}, refused at {refused_at:?}");
            assert_eq!(calls, calls_expected);
        }

        let lost = AtomicU32::new(0);
        run_lane(&lost, "a lane", || {});
        run_lane(&lost, "a lane", || panic!("died"));
        assert_eq!(lost.load(Ordering::Relaxed), 1);

        let sentence = |lost: &Lost| {
            lost_batch_sentence(lost, "No previews were generated", "The preview batch ended early")
        };
        assert_eq!(
            sentence(&Lost::NotStarted("no more".into())),
            "No previews were generated: the worker thread could not be created (no more)."
        );
        assert_eq!(
            sentence(&Lost::Panicked),
            "The preview batch ended early: the work stopped because of an internal error."
        );
        assert_eq!(
            sentence(&Lost::Closed),
            "The preview batch ended early: the work was stopped before it ended."
        );
    }

    #[test]
    fn the_shared_words_of_a_summary() {
        use crate::gui::batch::designs_text;

        assert_eq!(designs_text(0), "0 designs");
        assert_eq!(designs_text(1), "1 design");
        assert_eq!(designs_text(12), "12 designs");
        assert_eq!(not_reached_clause(0), "");
        assert_eq!(not_reached_clause(1), ", 1 not reached");
        assert_eq!(not_reached_clause(88), ", 88 not reached");
        assert_eq!(lost_lanes_sentence(0, 4, false), "");
        assert_eq!(lost_lanes_sentence(1, 0, false), "");
        assert_eq!(lost_lanes_sentence(1, 4, true), "");
        assert_eq!(
            lost_lanes_sentence(1, 4, false),
            " Part of the batch stopped because of an internal error. Run it again for the rest."
        );
    }
}
