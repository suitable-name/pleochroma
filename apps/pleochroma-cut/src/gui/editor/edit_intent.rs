//! Coalescing UI edit queue: applies UI edits once per frame instead of once per raw event.
//!
//! Cut-slider drags, Retarget crown-slider drags and handle drags each post an [`EditIntent`].
//! Undo steps already merge in `History::apply_coalescing`. This queue also batches the
//! UI-thread work (cloning `Design`, rebuilding models, replanning the preview), which would
//! otherwise run at the widget's `changed` rate.
//!
//! [`EditIntentQueue::post`] merges each [`EditIntent`] into the pending one when
//! [`EditIntent::merge`] allows; otherwise the older one is applied at once, so no edit is lost and
//! the order holds. A slider keeps only its newest position. A post starts a 16 ms `slint::Timer`,
//! one frame at 60 Hz, when it does not run. Each tick drains the pending intent to `on_drain` once,
//! and the timer stops at the first tick with nothing pending.
//!
//! Three controls post here, each into a queue of its own: the Cut slider (`setup.rs`, which
//! also sends the Diagram's panel choice through it), the crown slider of Retarget
//! (`callbacks/retarget_actions/proposal.rs`) and the drag of a handle (`manipulate/mod.rs`).
//! Angle nudges keep their own ordered groups of stable identities and drain before edits and
//! replay.

use slint::{Timer, TimerMode};
#[cfg(test)]
use std::cell::Cell;
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

// The intent enum and its merge rule live in `pleochroma_editor::edit_intent`, shared with the
// web app. `DRAIN_INTERVAL` is one frame at 60 Hz, the budget `stall_guard::STALL_THRESHOLD` uses.
use pleochroma_editor::edit_intent::{DRAIN_INTERVAL, EditIntentQueue as PendingIntent};
pub(super) use pleochroma_editor::edit_intent::EditIntent;

/// The editor crate's single-slot queue, drained by a timer tick. The tick runs `on_drain` at
/// most once per [`DRAIN_INTERVAL`], and only when something is pending. A post that cannot merge
/// runs it at once for the older intent.
pub(super) struct EditIntentQueue {
    pending: RefCell<PendingIntent>,
    on_drain: Box<dyn Fn(EditIntent)>,
    timer: Timer,
    /// A `Weak` handle to this queue, set by [`Rc::new_cyclic`]. The timer's tick closure
    /// needs it; see [`Self::start_timer`].
    self_weak: Weak<Self>,
    /// How often the drain timer was started.
    #[cfg(test)]
    starts: Cell<u32>,
}

impl EditIntentQueue {
    /// Builds an empty queue. The drain timer starts on the first [`Self::post`].
    pub(super) fn new(on_drain: impl Fn(EditIntent) + 'static) -> Rc<Self> {
        Rc::new_cyclic(|weak_self| Self {
            pending: RefCell::new(PendingIntent::default()),
            on_drain: Box::new(on_drain),
            timer: Timer::default(),
            self_weak: weak_self.clone(),
            #[cfg(test)]
            starts: Cell::new(0),
        })
    }

    /// Drops the pending intent and stops the drain timer, so a value queued for an earlier
    /// gesture can never reach the next one.
    pub(super) fn discard_pending(&self) {
        drop(self.pending.borrow_mut().drain());
        self.timer.stop();
    }

    /// Whether an intent waits for the next tick.
    #[cfg(test)]
    pub(super) fn has_pending(&self) -> bool {
        !self.pending.borrow().is_empty()
    }

    /// Coalesces `intent` into the pending one (see [`EditIntent::merge`]). A pending intent that
    /// cannot merge is applied at once, before this returns, and `intent` waits in its place.
    /// End every borrow of the state before posting.
    ///
    /// Starts the drain timer when it does not run. A running timer is left alone, so a steady
    /// drag drains once per interval.
    pub(super) fn post(&self, intent: EditIntent) {
        let displaced = self.pending.borrow_mut().post(intent);
        if let Some(older) = displaced {
            (self.on_drain)(older);
        }
        if !self.timer.running() {
            self.start_timer();
        }
    }

    /// Starts the repeating drain timer.
    ///
    /// # Why the tick closure holds a `Weak`
    ///
    /// The timer is a field of this queue, so a strong `Rc` back to the queue in the closure
    /// would be a reference cycle that keeps the queue, timer included, alive forever. With a
    /// `Weak`, the upgrade fails once the owning `Rc` (held by the `on_*` callback) is gone.
    fn start_timer(&self) {
        #[cfg(test)]
        self.starts.set(self.starts.get() + 1);
        let queue = self.self_weak.clone();
        self.timer
            .start(TimerMode::Repeated, DRAIN_INTERVAL, move || {
                if let Some(queue) = queue.upgrade() {
                    queue.tick();
                }
            });
    }

    /// Applies the pending intent, or stops the timer when there is none.
    fn tick(&self) {
        let pending = self.pending.borrow_mut().drain();
        match pending {
            Some(intent) => (self.on_drain)(intent),
            None => self.timer.stop(),
        }
    }
}

#[cfg(test)]
mod tests;
