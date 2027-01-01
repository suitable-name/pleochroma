//! The hand-over of one result from a helper thread to the render loop.
//!
//! Each end of the helper wakes the loop, a sent value as much as a panic, so a waiter parks
//! on the [`LoopWake`] instead of asking again and again.

use super::context::wake::LoopWake;
use std::sync::{Arc, mpsc};

/// The helper thread's end. Sending, or being dropped by a panic, wakes the loop.
pub(super) struct HandoverSender<T> {
    sender: Option<mpsc::Sender<T>>,
    wake: Arc<LoopWake>,
}

/// The loop's end.
pub(super) struct Handover<T>(mpsc::Receiver<T>);

/// What the loop finds when it looks for the result.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Arrival<T> {
    /// The helper is at work.
    Pending,
    /// The result, which is handed over once.
    Ready(T),
    /// The helper ended without a result, or the result was taken.
    Lost,
}

/// A new hand-over whose sender wakes `wake`.
pub(super) fn handover<T>(wake: Arc<LoopWake>) -> (HandoverSender<T>, Handover<T>) {
    let (sender, receiver) = mpsc::channel();
    let sender = HandoverSender {
        sender: Some(sender),
        wake,
    };
    (sender, Handover(receiver))
}

impl<T> HandoverSender<T> {
    /// Hands `value` over and wakes the loop.
    pub(super) fn send(mut self, value: T) {
        if let Some(sender) = self.sender.take() {
            // A loop that dropped its end no longer wants the value.
            let _ = sender.send(value);
        }
    }
}

impl<T> Drop for HandoverSender<T> {
    fn drop(&mut self) {
        // Closed first: whoever is woken finds the value or a closed channel.
        drop(self.sender.take());
        self.wake.notify();
    }
}

impl<T> Handover<T> {
    /// The result, if it has arrived. Never waits.
    pub(super) fn poll(&self) -> Arrival<T> {
        match self.0.try_recv() {
            Ok(value) => Arrival::Ready(value),
            Err(mpsc::TryRecvError::Empty) => Arrival::Pending,
            Err(mpsc::TryRecvError::Disconnected) => Arrival::Lost,
        }
    }

    /// Waits for the result; `None` when the helper ended without one.
    #[cfg(feature = "render-bench")]
    pub(super) fn wait(self) -> Option<T> {
        self.0.recv().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hand_over_tells_pending_ready_and_lost_and_wakes_after_each_end() {
        let wake: Arc<LoopWake> = Arc::default();
        let (sender, task) = handover::<i32>(Arc::clone(&wake));
        assert_eq!(task.poll(), Arrival::Pending);
        assert_eq!(wake.epoch(), 0);

        sender.send(7);
        assert_eq!(task.poll(), Arrival::Ready(7));
        assert_eq!(wake.epoch(), 1);
        assert_eq!(task.poll(), Arrival::Lost);

        let (sender, task) = handover::<i32>(Arc::clone(&wake));
        let seen = wake.epoch();
        let helper = std::thread::spawn(move || {
            let _sender = sender;
            std::panic::resume_unwind(Box::new("lost"));
        });
        wake.wait_after(seen);
        assert_eq!(task.poll(), Arrival::Lost);
        assert!(helper.join().is_err());

        let (sender, task) = handover::<i32>(Arc::clone(&wake));
        drop(task);
        let before = wake.epoch();
        sender.send(7);
        assert_ne!(wake.epoch(), before);
    }
}
