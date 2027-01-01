//! The wake-up of the render loop's waits: an edit of the [`RenderContext`] that changes the
//! scene, or what the loop does with it (a pause, the visible tab, the compute choice, the
//! stop), raises a counter and wakes whoever waits, so a loop that cannot run its pass parks
//! until its input changes. A lock that only reads does not. A thread that delivers something
//! to the loop without such an edit (a Stone Shadow build, a metrics evaluation, a finished
//! display cycle, a remote frame) calls [`LoopWake::notify`] itself.

use std::{
    sync::{Condvar, Mutex, PoisonError},
    time::{Duration, Instant},
};

/// A counter of context edits and deliveries with a condition variable to wait on it.
#[derive(Debug, Default)]
pub struct LoopWake {
    /// How many edits were committed so far.
    epoch: Mutex<u64>,
    /// Signalled on every edit.
    changed: Condvar,
    /// Told the deadline each time a waiter parks; see [`Self::probe_parks`].
    #[cfg(test)]
    parks: Mutex<Option<std::sync::mpsc::Sender<Option<Instant>>>>,
}

impl LoopWake {
    /// The number of edits committed so far; read it before reading the inputs, then wait
    /// with [`Self::wait_after`], so an edit in between is never missed.
    pub fn epoch(&self) -> u64 {
        *self.epoch.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records a committed edit or a delivery and wakes every waiter.
    pub fn notify(&self) {
        *self.epoch.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        self.changed.notify_all();
    }

    /// Parks until an edit newer than `seen` was committed; returns at once for one that came
    /// before the call.
    pub fn wait_after(&self, seen: u64) {
        self.wait_until(seen, None);
    }

    /// Parks like [`Self::wait_after`], but no longer than until `until`; `None` sets no
    /// deadline.
    pub fn wait_until(&self, seen: u64, until: Option<Instant>) {
        #[cfg(test)]
        let mut told = false;
        let mut epoch = self.epoch.lock().unwrap_or_else(PoisonError::into_inner);
        while *epoch == seen {
            let left = until.map(|until| until.saturating_duration_since(Instant::now()));
            if left == Some(Duration::ZERO) {
                return;
            }
            // Told once, under the epoch lock, which the wait then releases: whoever hears
            // it and then locks the epoch finds this thread parked.
            #[cfg(test)]
            if !std::mem::replace(&mut told, true) {
                self.tell_parked(until);
            }
            epoch = match left {
                Some(left) => {
                    self.changed
                        .wait_timeout(epoch, left)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
                None => self
                    .changed
                    .wait(epoch)
                    .unwrap_or_else(PoisonError::into_inner),
            };
        }
        drop(epoch);
    }

    #[cfg(test)]
    fn tell_parked(&self, until: Option<Instant>) {
        let parks = self.parks.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(parks) = parks.as_ref() {
            // A probe nobody listens to any more is no fault of the waiter.
            let _ = parks.send(until);
        }
    }

    /// A receiver that gets the deadline of the wait each time a waiter parks from now on.
    #[cfg(test)]
    pub(in crate::bridge::render_thread) fn probe_parks(
        &self,
    ) -> std::sync::mpsc::Receiver<Option<Instant>> {
        let (tx, rx) = std::sync::mpsc::channel();
        *self.parks.lock().unwrap_or_else(PoisonError::into_inner) = Some(tx);
        rx
    }

    /// Wakes every waiter without an edit, as a spurious wake-up would.
    #[cfg(test)]
    pub(in crate::bridge::render_thread) fn wake_without_edit(&self) {
        self.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::{super::RenderContext, *};
    use std::{
        sync::{
            Arc,
            mpsc::{Receiver, channel},
        },
        thread,
    };

    /// Only a guard against a hung test; no assertion depends on how long anything takes.
    const HANG: Duration = Duration::from_secs(120);

    /// Waits for `until` on a thread of its own; the receiver gets one message once the wait
    /// has ended.
    fn waiter(wake: &Arc<LoopWake>, until: Option<Instant>) -> Receiver<()> {
        let wake = Arc::clone(wake);
        let seen = wake.epoch();
        let (ended, end) = channel();
        thread::spawn(move || {
            wake.wait_until(seen, until);
            let _ = ended.send(());
        });
        end
    }

    /// Every way out of `wait_until`: a deadline that has passed, a count that moved before,
    /// a wake with and without a deadline ahead, and the deadline while waiting. A wake-up
    /// without a change ends nothing.
    #[test]
    fn a_wait_ends_at_its_deadline_or_at_a_wake() {
        let wake = Arc::new(LoopWake::default());
        let parks = wake.probe_parks();
        let seen = wake.epoch();

        wake.wait_until(seen, Some(Instant::now()));
        assert_eq!(wake.epoch(), seen, "the wait changes nothing");
        wake.notify();
        wake.wait_until(seen, None);
        assert_eq!(wake.epoch(), seen + 1);
        assert!(parks.try_recv().is_err(), "neither wait parked");

        let later = Instant::now() + Duration::from_secs(3600);
        for until in [None, Some(later)] {
            let end = waiter(&wake, until);
            assert_eq!(parks.recv_timeout(HANG), Ok(until));
            // The waiter told of its park under this lock, so it has released it by waiting.
            let _ = wake.epoch();
            wake.wake_without_edit();
            assert!(end.try_recv().is_err(), "{until:?}: still waiting");
            wake.notify();
            end.recv_timeout(HANG).expect("the wake ends the wait");
        }

        let before = wake.epoch();
        let end = waiter(&wake, Some(Instant::now() + Duration::from_millis(1)));
        end.recv_timeout(HANG).expect("the deadline ends the wait");
        assert_eq!(wake.epoch(), before);
    }

    /// An edit committed before the wait started still ends it at
    /// once, so an edit between reading the inputs and sleeping is not lost.
    #[test]
    fn an_edit_since_the_epoch_was_read_ends_the_wait_at_once() {
        let wake = LoopWake::default();
        let seen = wake.epoch();
        wake.notify();
        // Checked first, so a lost edit fails here instead of parking the test.
        assert_ne!(wake.epoch(), seen, "the edit is recorded");
        wake.wait_after(seen);
    }

    /// A new context owes its first frame, and an edit while a frame is owed always wakes; the
    /// frame is taken off first, so only the stop can wake here.
    #[test]
    fn stopping_the_loop_through_the_context_wakes_the_wait() {
        let ctx = Mutex::new(RenderContext::default());
        RenderContext::lock(&ctx).dirty = false;
        let wake = RenderContext::lock(&ctx).wake.clone();
        let seen = wake.epoch();
        RenderContext::lock(&ctx).running = false;
        assert_ne!(wake.epoch(), seen, "the stop is an edit");
        assert!(
            !RenderContext::lock(&ctx).dirty,
            "only the stop can have woken the wait"
        );
        wake.wait_after(seen);
    }

    /// A lock that changes nothing does not wake the wait.
    ///
    /// A new context starts `dirty` (its first frame is owed), and an edit committed while the
    /// frame is still owed notifies; the frame loop consumes the flag first, as the test does.
    #[test]
    fn a_lock_without_an_edit_does_not_wake_the_wait() {
        let ctx = Mutex::new(RenderContext::default());
        RenderContext::lock(&ctx).dirty = false;
        let wake = RenderContext::lock(&ctx).wake.clone();
        let seen = wake.epoch();
        drop(RenderContext::lock(&ctx));
        assert_eq!(wake.epoch(), seen, "no edit, so a waiter would stay parked");
    }
}
