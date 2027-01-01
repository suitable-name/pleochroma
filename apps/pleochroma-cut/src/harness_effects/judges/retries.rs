//! How a refused thread is told, and what the next try must reach.

use crate::SolverState;

/// What every refusal sentence says about its cause (`gui::thread_start::refusal_sentence`).
pub const CAUSE: &str = "the worker thread could not be created";

/// Whether `message` is the refusal of `what`: it starts with it and names the cause.
#[must_use]
pub fn is_refusal(message: &str, what: &str) -> bool {
    message.starts_with(what) && message.contains(CAUSE)
}

/// The same for a line that puts words in front of the sentence.
#[must_use]
pub fn holds_refusal(line: &str, what: &str) -> bool {
    line.contains(what) && line.contains(CAUSE)
}

/// Whether a search without a match was answered: no line, no row, nothing running.
#[must_use]
pub const fn nothing_found(status: &str, rows: usize, searching: bool) -> bool {
    status.is_empty() && rows == 0 && !searching
}

/// Whether a batch over the one stored design did its work: "`what` for 1 design".
#[must_use]
pub fn did_one_design(summary: &str, what: &str) -> bool {
    summary
        .strip_prefix(what)
        .is_some_and(|rest| rest.starts_with(" for 1 design"))
}

/// Whether an action failed for its own reason: a text, and not the refusal's.
#[must_use]
pub fn failed_by_itself(text: &str) -> bool {
    !text.is_empty() && !text.contains(CAUSE)
}

/// Whether the library was read again: its line, and rows in the list that the source switch
/// had emptied.
#[must_use]
pub fn library_loaded(line: &str, rows: usize) -> bool {
    line.starts_with("Library loaded:") && rows > 0
}

/// Whether a solve answered since `before`; the state alone can come from the picture's frame.
#[must_use]
pub const fn solved_since(before: usize, now: usize, state: SolverState) -> bool {
    now > before && matches!(state, SolverState::Solved)
}

/// Whether the search counted evaluations or has a result; a start sets both to nothing.
#[must_use]
pub const fn search_moved(progress: f32, candidates: usize) -> bool {
    progress > 0.0 || candidates > 0
}

/// Whether the Retarget check gave a verdict: 2 valid, 3 not valid
/// (`RetargetModel.validity_state`).
#[must_use]
pub const fn retarget_judged(state: i32) -> bool {
    matches!(state, 2 | 3)
}

#[cfg(test)]
mod tests {
    use super::{
        CAUSE, did_one_design, failed_by_itself, holds_refusal, is_refusal, library_loaded,
        nothing_found, retarget_judged, search_moved, solved_since,
    };
    use crate::{SolverState, gui::thread_start::refusal_sentence};

    #[test]
    fn a_retry_counts_only_with_the_wanted_result() {
        let refused = "x: the worker thread could not be created (y).";
        for (summary, expected) in [
            ("Computed tilt curves for 1 design(s).", true),
            ("Computed tilt curves for 1 design, 1 skipped.", true),
            ("Computed tilt curves for 0 design(s), 1 failed.", false),
            ("Computed tilt curves for 12 designs.", false),
            ("No tilt curves were computed: the library is closed.", false),
            ("", false),
        ] {
            let done = did_one_design(summary, "Computed tilt curves");
            assert_eq!(done, expected, "{summary:?}");
        }
        let solid = "Generated solid previews for 1 design.";
        assert!(did_one_design(solid, "Generated solid previews"));
        assert!(!did_one_design(solid, "Generated previews"));

        for (text, expected) in [("could not connect", true), ("", false), (refused, false)] {
            assert_eq!(failed_by_itself(text), expected, "{text:?}");
        }
        for (line, rows, expected) in [
            ("Library loaded: 1 design.", 1, true),
            ("Library loaded: 1 design.", 0, false),
            ("", 1, false),
            ("Loading library...", 1, false),
            (refused, 0, false),
        ] {
            assert_eq!(library_loaded(line, rows), expected, "{line:?} {rows}");
        }
        for (before, now, state, expected) in [
            (3, 4, SolverState::Solved, true),
            (3, 3, SolverState::Solved, false),
            (3, 4, SolverState::Solving, false),
            (3, 2, SolverState::Solved, false),
        ] {
            let solved = solved_since(before, now, state);
            assert_eq!(solved, expected, "{before} {now} {state:?}");
        }
        for (progress, candidates, expected) in [(0.0, 0, false), (0.01, 0, true), (0.0, 1, true)] {
            let moved = search_moved(progress, candidates);
            assert_eq!(moved, expected, "{progress} {candidates}");
        }
        for (state, expected) in [(0, false), (1, false), (2, true), (3, true), (4, false)] {
            assert_eq!(retarget_judged(state), expected, "{state}");
        }
    }

    #[test]
    fn an_old_list_or_an_old_refusal_is_no_answer() {
        let refused = "Could not search the library: the worker thread could not be created (x).";
        for (status, rows, searching, expected) in [
            ("", 0, false, true),
            (refused, 0, false, false),
            ("", 1, false, false),
            ("", 0, true, false),
            ("Searching...", 0, true, false),
        ] {
            assert_eq!(
                nothing_found(status, rows, searching),
                expected,
                "{status:?} {rows} {searching}"
            );
        }
    }

    #[test]
    fn a_refusal_is_known_by_its_start() {
        let said = refusal_sentence("The sweep could not be saved", &std::io::Error::other("x"));
        assert!(is_refusal(&said, "The sweep could not be saved"));
        assert!(!is_refusal(&said, "The search could not start"));
        assert!(!is_refusal(&said, "could not be saved"));
        assert!(!is_refusal(
            "The sweep could not be saved: the disk is full.",
            "The sweep could not be saved"
        ));
        assert!(!is_refusal("", "The sweep could not be saved"));

        let line = "Deep Solve could not run: The deep solve could not start: \
                    the worker thread could not be created (x).";
        assert!(holds_refusal(line, "The deep solve could not start"));
        assert!(!is_refusal(line, "The deep solve could not start"));
        assert!(!holds_refusal("Deep Solve could not run: x", "The deep solve could not start"));
        assert!(!holds_refusal(&said, "The deep solve could not start"));
    }

    #[test]
    fn the_cause_is_the_words_of_a_refusal() {
        let sentence =
            refusal_sentence("The import could not start", &std::io::Error::other("x"));
        assert_eq!(
            sentence,
            "The import could not start: the worker thread could not be created (x)."
        );
        assert!(sentence.contains(CAUSE));
    }
}
