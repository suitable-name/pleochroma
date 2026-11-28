//! A record of what the end of a search did with each state it wanted to keep.
//!
//! The last step of the search (`search::result::build_result` and the scoring it calls) and the
//! stamping of its candidates (`provenance::stamp_result_since`) write one line per decision, in
//! test builds only. A test clears the record before its run and prints it when the run found
//! nothing, so the failure output says at which step each state was lost.
//!
//! The record lives in a thread-local: it sees the thread that runs the end of the search, which
//! is the calling thread of the run (the lanes of a multi-start run only search).

use core::fmt::{Debug, Write as _};
use std::cell::RefCell;

thread_local! {
    /// The lines of this thread's record, oldest first.
    static LINES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Empties this thread's record.
pub(in crate::optimize) fn clear() {
    LINES.with_borrow_mut(Vec::clear);
}

/// Appends one line to this thread's record.
pub(in crate::optimize) fn note(line: &str) {
    LINES.with_borrow_mut(|lines| lines.push(line.to_owned()));
}

/// Records that scoring a state at the end of the search refused it, and why.
pub(in crate::optimize) fn refusal(reason: &str, detail: &dyn Debug) {
    note(&format!(
        "score_state refused the state: {reason}: {detail:?}"
    ));
}

/// Records that scoring a state at the end of the search measured it.
pub(in crate::optimize) fn scored(
    score: f32,
    yield_loss_pct: f32,
    tone: &dyn Debug,
    after: &dyn Debug,
) {
    note(&format!(
        "score_state measured the state at Full: score {score:.9}, yield loss {yield_loss_pct:.6} %, \
         tone {tone:?}, components {after:?}"
    ));
}

/// This thread's record, one numbered line per entry, or a sentence saying it is empty.
pub(in crate::optimize) fn render() -> String {
    LINES.with_borrow(|lines| {
        if lines.is_empty() {
            return "trace of the end of the search: no entry (the end of the search never ran, \
                    or ran on another thread)"
                .to_owned();
        }
        let mut text = format!("trace of the end of the search ({} entries):", lines.len());
        for (number, line) in lines.iter().enumerate() {
            let _ = write!(text, "\n  {number:>3}: {line}");
        }
        text
    })
}
