//! What became of a display cycle, told to the render loop exactly once.

use crate::bridge::render_thread::{context::wake::LoopWake, trace_state::TraceStamp};
use std::sync::{Arc, mpsc::Sender};

/// What became of a display cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::bridge::render_thread) enum Delivery {
    /// The window shows the picture.
    Shown,
    /// It was obsolete or a newer picture took its place.
    Withdrawn,
    /// It was lost: the cycle panicked, or the window took no picture.
    Failed,
}

/// The answer a display cycle owes; dropped without one it says [`Delivery::Failed`], so a
/// panic or a forgotten path cannot swallow it.
pub(in crate::bridge::render_thread) struct Receipt {
    /// The stamp of the cycle's picture.
    stamp: TraceStamp,
    /// The way back to the render loop; `None` once the answer is sent.
    told: Option<Sender<(TraceStamp, Delivery)>>,
    /// The wake of the render loop.
    wake: Arc<LoopWake>,
}

impl Receipt {
    /// The answer owed for the picture stamped `stamp`.
    pub(in crate::bridge::render_thread) const fn new(
        stamp: TraceStamp,
        told: Sender<(TraceStamp, Delivery)>,
        wake: Arc<LoopWake>,
    ) -> Self {
        Self {
            stamp,
            told: Some(told),
            wake,
        }
    }

    /// Answers. The display thread wakes the render loop itself once it is free again.
    pub(in crate::bridge::render_thread) fn settle(mut self, delivery: Delivery) {
        self.tell(delivery);
    }

    /// Answers and wakes the render loop: nothing else does after the window's closure.
    pub(in crate::bridge::render_thread) fn settle_from_window(mut self, delivery: Delivery) {
        self.tell(delivery);
        self.wake.notify();
    }

    fn tell(&mut self, delivery: Delivery) {
        if let Some(told) = self.told.take() {
            // A render loop that has ended listens no more.
            let _ = told.send((self.stamp, delivery));
        }
    }
}

impl Drop for Receipt {
    fn drop(&mut self) {
        self.tell(Delivery::Failed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        panic::{AssertUnwindSafe, catch_unwind},
        sync::mpsc::{Receiver, channel},
    };

    fn answers(told: &Receiver<(TraceStamp, Delivery)>) -> Vec<(TraceStamp, Delivery)> {
        told.try_iter().collect()
    }

    #[test]
    fn a_dropped_receipt_says_failed_and_a_settled_one_speaks_once() {
        let (sender, told) = channel();
        let wake: Arc<LoopWake> = Arc::default();
        let stamp = TraceStamp::next();
        let receipt = || Receipt::new(stamp, sender.clone(), Arc::clone(&wake));
        let start = wake.epoch();

        drop(receipt());
        assert_eq!(answers(&told), [(stamp, Delivery::Failed)]);
        assert_eq!(wake.epoch(), start);

        let held = receipt();
        let outcome = catch_unwind(AssertUnwindSafe(move || {
            let _held = held;
            panic!("filter");
        }));
        assert!(outcome.is_err());
        assert_eq!(answers(&told), [(stamp, Delivery::Failed)]);
        assert_eq!(wake.epoch(), start);

        receipt().settle(Delivery::Withdrawn);
        assert_eq!(answers(&told), [(stamp, Delivery::Withdrawn)]);
        assert_eq!(wake.epoch(), start);

        receipt().settle_from_window(Delivery::Shown);
        assert_eq!(answers(&told), [(stamp, Delivery::Shown)]);
        assert_eq!(wake.epoch(), start + 1);

        let last = receipt();
        drop(told);
        last.settle(Delivery::Shown);
        assert_eq!(wake.epoch(), start + 1);
    }
}
