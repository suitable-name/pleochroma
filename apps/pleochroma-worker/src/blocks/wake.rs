//! One sleep that several producers can end.
//!
//! A thread that serves more than one channel cannot block on any single one of them. Its
//! producers send through a [`WakingSender`], which raises the thread's [`Wake`] after each
//! value and when it goes away. The thread reads [`Wake::generation`], empties its channels and
//! then [waits](Wake::wait) on that generation, so nothing that arrives between the look and the
//! sleep is missed.

use super::lock::{lock, wait_timeout_while, wait_while};
use std::{
    sync::{Arc, Condvar, Mutex, mpsc},
    time::Duration,
};

/// A counter of arrivals that a thread can sleep on.
#[derive(Debug, Default)]
pub struct Wake {
    /// Grows with every [`Self::raise`].
    generation: Mutex<u64>,
    /// Signalled by every [`Self::raise`].
    changed: Condvar,
    /// A test's observer: told the limit of each sleep that is about to begin.
    #[cfg(test)]
    sleeps: Mutex<Option<mpsc::Sender<Option<Duration>>>>,
}

impl Wake {
    /// Ends the sleep on every generation read before this call.
    pub fn raise(&self) {
        let mut generation = lock(&self.generation);
        *generation = generation.wrapping_add(1);
        drop(generation);
        self.changed.notify_all();
    }

    /// The generation now; read it before looking for work.
    #[must_use]
    pub fn generation(&self) -> u64 {
        *lock(&self.generation)
    }

    /// Sleeps until [`Self::raise`] has been called since `seen` was read, at most `limit`;
    /// without a limit there is no timer. Returns at once when it already has been.
    pub fn wait(&self, seen: u64, limit: Option<Duration>) {
        let guard = lock(&self.generation);
        if *guard != seen {
            return;
        }
        // The lock is held until the sleep releases it, so a raise that follows this report
        // finds the sleeper waiting.
        #[cfg(test)]
        if let Some(sleeps) = lock(&self.sleeps).as_ref() {
            let _ = sleeps.send(limit);
        }
        match limit {
            None => drop(wait_while(&self.changed, guard, |now| *now == seen)),
            Some(limit) => drop(wait_timeout_while(&self.changed, guard, limit, |now| {
                *now == seen
            })),
        }
    }

    /// The limit of every sleep on this wake from now on, each sent as the sleep begins.
    #[cfg(test)]
    pub(crate) fn watch_sleeps(&self) -> mpsc::Receiver<Option<Duration>> {
        let (tx, rx) = mpsc::channel();
        *lock(&self.sleeps) = Some(tx);
        rx
    }
}

/// Raises its wake, if it has one, when it is dropped.
#[derive(Debug, Clone, Default)]
struct RaiseOnDrop(Option<Arc<Wake>>);

impl RaiseOnDrop {
    fn raise(&self) {
        if let Some(wake) = &self.0 {
            wake.raise();
        }
    }
}

impl Drop for RaiseOnDrop {
    fn drop(&mut self) {
        self.raise();
    }
}

/// An [`mpsc::Sender`] that tells a [`Wake`] about what it did: after each value and after it
/// is gone. Without a wake (from [`From`]) it is a plain sender.
#[derive(Debug)]
pub struct WakingSender<T> {
    // Declared before `wake`: fields are dropped in order, so the channel already counts this
    // sender as gone when the wake is raised.
    sender: mpsc::Sender<T>,
    wake: RaiseOnDrop,
}

impl<T> WakingSender<T> {
    /// `sender`, raising `wake`.
    #[must_use]
    pub const fn waking(sender: mpsc::Sender<T>, wake: Arc<Wake>) -> Self {
        Self {
            sender,
            wake: RaiseOnDrop(Some(wake)),
        }
    }

    /// Queues `value`, then raises the wake.
    ///
    /// # Errors
    ///
    /// The value, when the receiver is gone.
    pub fn send(&self, value: T) -> Result<(), mpsc::SendError<T>> {
        self.sender.send(value)?;
        self.wake.raise();
        Ok(())
    }
}

impl<T> From<mpsc::Sender<T>> for WakingSender<T> {
    fn from(sender: mpsc::Sender<T>) -> Self {
        Self {
            sender,
            wake: RaiseOnDrop(None),
        }
    }
}

// Written out: a derive would ask `T: Clone`.
impl<T> Clone for WakingSender<T> {
    fn clone(&self) -> Self {
        Self {
            sender: self.sender.clone(),
            wake: self.wake.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{blocks::thread_start::spawn_named, test_support::WAIT};

    /// A value sent between the generation read and the sleep ends the sleep, so a
    /// sleep without a timer cannot miss it. Fails when `wait` sleeps although the generation
    /// moved, or `send` does not raise.
    #[test]
    fn a_value_sent_before_the_sleep_begins_is_not_slept_through() {
        let wake = Arc::new(Wake::default());
        let (tx, rx) = mpsc::channel();
        let sender = WakingSender::waking(tx, Arc::clone(&wake));
        let seen = wake.generation();
        sender.send(7).expect("the receiver is alive");
        let (done, ended) = mpsc::channel();
        let sleeper = Arc::clone(&wake);
        spawn_named("wake-test", move || {
            sleeper.wait(seen, None);
            let _ = done.send(());
        })
        .expect("the system starts the test thread");
        ended.recv_timeout(WAIT).expect("the sleep ended at once");
        assert_eq!(rx.try_recv(), Ok(7));
    }

    /// The drop of a sender raises the wake after the sender is gone, so a sleeper
    /// that wakes for the last one finds the channel disconnected. Fails when a drop does not
    /// raise, or raises before the channel lost the sender.
    #[test]
    fn dropping_the_last_sender_wakes_a_sleeper_that_then_sees_the_disconnect() {
        let wake = Arc::new(Wake::default());
        let sleeps = wake.watch_sleeps();
        let (tx, rx) = mpsc::channel::<u8>();
        let first = WakingSender::waking(tx, Arc::clone(&wake));
        let last = first.clone();
        drop(first);
        let seen = wake.generation();
        let (done, ended) = mpsc::channel();
        let sleeper = Arc::clone(&wake);
        spawn_named("wake-drop-test", move || {
            sleeper.wait(seen, None);
            let _ = done.send(rx.try_recv());
        })
        .expect("the system starts the test thread");
        assert_eq!(sleeps.recv_timeout(WAIT), Ok(None), "asleep, no timer");
        drop(last);
        assert_eq!(
            ended.recv_timeout(WAIT),
            Ok(Err(mpsc::TryRecvError::Disconnected))
        );
    }
}
