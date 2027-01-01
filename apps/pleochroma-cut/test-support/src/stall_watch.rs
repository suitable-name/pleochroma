//! Waits for long work by standstill, not by duration.
//!
//! A render or a comparison on a slow computer takes long but keeps moving. The wait goes on
//! while its numbers change and gives up when they stand still.

use std::time::Duration;

/// What one look at the work says.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Look {
    /// Not finished yet.
    Wait,
    /// Finished, and it stayed finished.
    Done,
    /// Nothing moved for the whole patience.
    Stalled,
}

/// Watches long work: it is done when it stayed done for `hold`, and stalled when `mark` did not
/// change for `patience`.
pub struct StallWatch {
    hold: Duration,
    patience: Duration,
    held_since: Option<Duration>,
    mark: String,
    moved_at: Duration,
}

impl StallWatch {
    /// A watch that has seen nothing yet.
    #[must_use]
    pub const fn new(hold: Duration, patience: Duration) -> Self {
        Self {
            hold,
            patience,
            held_since: None,
            mark: String::new(),
            moved_at: Duration::ZERO,
        }
    }

    /// Looks at the work `now` after the wait began: whether it is `done`, and the `mark` of how
    /// far it is.
    pub fn look(&mut self, now: Duration, done: bool, mark: &str) -> Look {
        if self.mark != mark {
            mark.clone_into(&mut self.mark);
            self.moved_at = now;
        }
        if done {
            let since = *self.held_since.get_or_insert(now);
            if now.saturating_sub(since) >= self.hold {
                Look::Done
            } else {
                Look::Wait
            }
        } else {
            self.held_since = None;
            if now.saturating_sub(self.moved_at) >= self.patience {
                Look::Stalled
            } else {
                Look::Wait
            }
        }
    }

    /// Reads, looks and steps until the work is done, stands still, or `longest` has passed.
    ///
    /// `elapsed` is the time since the wait began, `step` lets the work go on, and `read` says
    /// whether it is done and gives its mark.
    ///
    /// # Errors
    ///
    /// The work stood still for the patience, or was not finished after `longest`; the message
    /// names `what` and the last mark.
    pub fn run(
        mut self,
        what: &str,
        longest: Duration,
        elapsed: &mut dyn FnMut() -> Duration,
        step: &mut dyn FnMut(),
        read: &mut dyn FnMut() -> (bool, String),
    ) -> Result<(), String> {
        loop {
            let (done, mark) = read();
            let now = elapsed();
            match self.look(now, done, &mark) {
                Look::Done => return Ok(()),
                Look::Stalled => {
                    return Err(format!(
                        "{what}: not finished; nothing moved for {} s (last: {mark})",
                        self.patience.as_secs()
                    ));
                }
                Look::Wait if now >= longest => {
                    return Err(format!(
                        "{what}: not finished after {} s (last: {mark})",
                        longest.as_secs()
                    ));
                }
                Look::Wait => step(),
            }
        }
    }
}
