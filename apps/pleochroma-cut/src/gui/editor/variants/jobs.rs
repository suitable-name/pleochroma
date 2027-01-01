//! How the answers of the Variants view's jobs come home.
//!
//! A job runs on the app's own workers (`background::run_in_background` or the vault desk) and
//! answers exactly once while the window lives. [`landing`] turns that answer into the
//! continuation of the view, with the window's own state held weakly, so a released window's
//! state is not kept alive by a waiting job.

use crate::gui::background::{self, Lost};
use std::rc::Rc;

/// A `done` for `run_in_background` and the vault desk: runs `then` with the owner of the
/// answer, if it still lives. A lost job arrives as the sentence that starts with `what`.
/// The window and the owner are parameters so that a test needs neither.
pub(super) fn landing<W: 'static, O: 'static, T: 'static, F>(
    owner: &Rc<O>,
    what: &'static str,
    then: F,
) -> impl FnOnce(&W, Result<Result<T, String>, Lost>) + use<W, O, T, F> + 'static
where
    F: FnOnce(&W, &Rc<O>, Result<T, String>) + 'static,
{
    let owner = Rc::downgrade(owner);
    move |window, answer| {
        if let Some(owner) = owner.upgrade() {
            then(window, &owner, background::settled(answer, what));
        }
    }
}
