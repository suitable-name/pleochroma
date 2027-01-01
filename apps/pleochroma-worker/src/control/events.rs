//! The coordinator's event fan-out.
//!
//! Every [`EventHub::subscribe`] call gets its own [`EventReceiver`], [`EventHub::publish`] sends
//! one event to all of them, and a receiver that was dropped is forgotten the next time
//! something is published.
//!
//! A subscriber that falls behind (a stalled window or remote session) misses the events
//! published while its queue is full. The hub counts them per subscriber and, before the next
//! event it can deliver to that subscriber, sends one [`HubItem::Lagged`] with the count. The
//! wire type [`CoordinatorEvent`] stays as it is: [`EventReceiver`] hands out the events only
//! and reports the gap through [`EventReceiver::take_lagged`], so a consumer re-reads the
//! status and re-checks its pending code instead of waiting for an event that never comes.

use pleochroma_net::admin::status::CoordinatorEvent;
use std::{
    sync::{
        Arc, Mutex, MutexGuard,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError},
    },
    time::Duration,
};

/// How many items a subscriber may have waiting.
///
/// A subscriber that falls this far behind misses the events published while its queue is full;
/// the hub never grows without bound and never blocks the publisher. The standard receiver
/// cannot be emptied from the sending side, so it is the newest events that are skipped, and
/// the subscriber is told how many it missed.
pub const SUBSCRIBER_QUEUE: usize = 1024;

/// What the hub puts into a subscriber's queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HubItem {
    /// An event.
    Event(CoordinatorEvent),
    /// `missed` events were not delivered because the queue was full; the next item follows
    /// the gap.
    Lagged {
        /// How many events were skipped since the last item this subscriber got.
        missed: u64,
    },
}

/// One subscriber: its queue and the events skipped since it last had room.
#[derive(Debug)]
struct Subscriber {
    tx: SyncSender<HubItem>,
    missed: u64,
}

impl Subscriber {
    /// Delivers `event`, preceded by the gap notice when events were missed. `false` when the
    /// receiver is gone.
    fn deliver(&mut self, event: &CoordinatorEvent) -> bool {
        if self.missed > 0 {
            match self.tx.try_send(HubItem::Lagged {
                missed: self.missed,
            }) {
                Ok(()) => self.missed = 0,
                Err(TrySendError::Full(_)) => {
                    self.missed = self.missed.saturating_add(1);
                    return true;
                }
                Err(TrySendError::Disconnected(_)) => return false,
            }
        }
        match self.tx.try_send(HubItem::Event(event.clone())) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                self.missed = self.missed.saturating_add(1);
                true
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }
}

/// Sends [`CoordinatorEvent`]s to any number of receivers. Clones share the subscriber list.
#[derive(Debug, Clone, Default)]
pub struct EventHub {
    subscribers: Arc<Mutex<Vec<Subscriber>>>,
}

impl EventHub {
    /// A hub with no subscribers.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Subscriber>> {
        crate::blocks::lock::lock(&self.subscribers)
    }

    /// A new, independent receiver that gets every event published from now on (up to
    /// [`SUBSCRIBER_QUEUE`] waiting). Dropping the receiver unsubscribes it.
    #[must_use]
    pub fn subscribe(&self) -> EventReceiver {
        let (tx, rx) = mpsc::sync_channel(SUBSCRIBER_QUEUE);
        self.lock().push(Subscriber { tx, missed: 0 });
        EventReceiver::new(rx)
    }

    /// Sends `event` to every live subscriber and forgets the ones that went away. A
    /// subscriber whose queue is full skips the event and is told at its next delivery.
    pub fn publish(&self, event: &CoordinatorEvent) {
        self.lock()
            .retain_mut(|subscriber| subscriber.deliver(event));
    }

    /// Counts `missed` events, lost before they reached this hub, against every subscriber:
    /// each is told at its next delivery, like one that fell behind here.
    pub fn note_missed(&self, missed: u64) {
        for subscriber in self.lock().iter_mut() {
            subscriber.missed = subscriber.missed.saturating_add(missed);
        }
    }

    /// How many receivers are still subscribed (as far as the last publish knows).
    #[cfg(test)]
    #[must_use]
    pub fn subscriber_count(&self) -> usize {
        self.lock().len()
    }
}

/// The receiving end of an [`EventHub`] subscription, or of a channel a remote backend feeds.
///
/// [`Self::try_recv`] and [`Self::recv_timeout`] return events only. A gap the hub reported
/// is kept: [`Self::take_lagged`] says how many events were missed since it was last asked,
/// and the consumer then re-reads the status and re-checks its pending code.
#[derive(Debug)]
pub struct EventReceiver {
    rx: Receiver<HubItem>,
    lagged: Mutex<u64>,
}

/// The feeding end of an [`EventReceiver`] made by [`event_channel`].
#[derive(Debug, Clone)]
pub struct EventSender {
    tx: mpsc::Sender<HubItem>,
}

impl EventSender {
    /// Sends `event`. `false` when the receiver is gone.
    #[must_use]
    pub fn send(&self, event: CoordinatorEvent) -> bool {
        self.tx.send(HubItem::Event(event)).is_ok()
    }

    /// Reports that `missed` events were lost on the way (a remote session that dropped some).
    /// `false` when the receiver is gone.
    #[must_use]
    pub fn send_lagged(&self, missed: u64) -> bool {
        self.tx.send(HubItem::Lagged { missed }).is_ok()
    }
}

/// An unbounded channel that ends in an [`EventReceiver`], for a backend that gets its events
/// from somewhere other than an [`EventHub`].
#[must_use]
pub fn event_channel() -> (EventSender, EventReceiver) {
    let (tx, rx) = mpsc::channel();
    (EventSender { tx }, EventReceiver::new(rx))
}

impl EventReceiver {
    const fn new(rx: Receiver<HubItem>) -> Self {
        Self {
            rx,
            lagged: Mutex::new(0),
        }
    }

    fn note(&self, item: HubItem) -> Option<CoordinatorEvent> {
        match item {
            HubItem::Event(event) => Some(event),
            HubItem::Lagged { missed } => {
                let mut lagged = crate::blocks::lock::lock(&self.lagged);
                *lagged = lagged.saturating_add(missed);
                None
            }
        }
    }

    /// The next event, if one is waiting. A gap notice in front of it is taken into
    /// [`Self::take_lagged`] first.
    ///
    /// # Errors
    ///
    /// [`TryRecvError::Empty`] when nothing is waiting, [`TryRecvError::Disconnected`] when the
    /// sending side is gone.
    pub fn try_recv(&self) -> Result<CoordinatorEvent, TryRecvError> {
        loop {
            let item = self.rx.try_recv()?;
            if let Some(event) = self.note(item) {
                return Ok(event);
            }
        }
    }

    /// The next event, waiting at most `timeout` for it. Gap notices are taken into
    /// [`Self::take_lagged`] on the way.
    ///
    /// # Errors
    ///
    /// [`RecvTimeoutError::Timeout`] when no event came in time,
    /// [`RecvTimeoutError::Disconnected`] when the sending side is gone.
    pub fn recv_timeout(&self, timeout: Duration) -> Result<CoordinatorEvent, RecvTimeoutError> {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let item = self.rx.recv_timeout(left)?;
            if let Some(event) = self.note(item) {
                return Ok(event);
            }
        }
    }

    /// Every event waiting now (gap notices go into [`Self::take_lagged`]).
    pub fn try_iter(&self) -> impl Iterator<Item = CoordinatorEvent> + '_ {
        std::iter::from_fn(|| self.try_recv().ok())
    }

    /// How many events were missed since the last call (`None` when none were): the
    /// consumer's cue to re-read the status and re-check its pending code. Look after
    /// draining, because the notice comes in front of the event that follows the gap.
    #[must_use]
    pub fn take_lagged(&self) -> Option<u64> {
        let missed = std::mem::take(&mut *crate::blocks::lock::lock(&self.lagged));
        (missed > 0).then_some(missed)
    }
}

#[cfg(test)]
mod tests {
    use super::{EventHub, SUBSCRIBER_QUEUE, event_channel};
    use pleochroma_net::admin::status::{CoordinatorEvent, TokenId};

    fn expired(n: u64) -> CoordinatorEvent {
        CoordinatorEvent::TokenExpired { id: TokenId(n) }
    }

    #[test]
    fn every_subscriber_gets_every_event_and_dropped_ones_are_pruned() {
        let hub = EventHub::new();
        let first = hub.subscribe();
        let second = hub.subscribe();
        let gone = hub.subscribe();
        assert_eq!(hub.subscriber_count(), 3);
        drop(gone);

        let event = CoordinatorEvent::TokenCancelled { id: TokenId(7) };
        hub.publish(&event);
        assert_eq!(hub.subscriber_count(), 2, "the dropped receiver is pruned");
        assert_eq!(first.try_recv().unwrap(), event);
        assert_eq!(second.try_recv().unwrap(), event);
        assert!(first.try_recv().is_err(), "each event arrives once");

        let later = hub.subscribe();
        hub.publish(&expired(8));
        assert_eq!(later.try_recv().unwrap(), expired(8));
        assert_eq!(first.try_recv().unwrap(), expired(8));
    }

    #[test]
    fn a_stalled_subscriber_is_bounded_and_keeps_its_place() {
        let hub = EventHub::new();
        let stalled = hub.subscribe();
        for n in 0..(SUBSCRIBER_QUEUE as u64 + 50) {
            hub.publish(&expired(n));
        }
        assert_eq!(hub.subscriber_count(), 1, "a full queue is not a gone one");
        assert_eq!(stalled.try_iter().count(), SUBSCRIBER_QUEUE);
    }

    /// A subscriber that fell behind is told how many events it missed, before the
    /// next event it gets, and not again after that.
    #[test]
    fn a_subscriber_that_fell_behind_is_told_how_many_events_it_missed() {
        let hub = EventHub::new();
        let slow = hub.subscribe();
        let quick = hub.subscribe();
        let extra = 5_u64;
        for n in 0..(SUBSCRIBER_QUEUE as u64 + extra) {
            hub.publish(&expired(n));
            // The quick subscriber keeps up and never lags.
            assert!(quick.try_recv().is_ok());
        }
        assert_eq!(
            quick.take_lagged(),
            None,
            "a subscriber that keeps up is not told"
        );

        // The slow one drains its full queue: the first events, no gap notice yet.
        assert_eq!(slow.try_iter().count(), SUBSCRIBER_QUEUE);
        assert_eq!(
            slow.take_lagged(),
            None,
            "the gap is announced with the next event"
        );

        hub.publish(&expired(9_999));
        assert_eq!(slow.try_recv().unwrap(), expired(9_999));
        assert_eq!(
            slow.take_lagged(),
            Some(extra),
            "exactly the events that were skipped"
        );
        assert_eq!(slow.take_lagged(), None, "the gap is announced once");
        assert!(slow.try_recv().is_err());

        hub.publish(&expired(10_000));
        assert_eq!(slow.try_recv().unwrap(), expired(10_000));
        assert_eq!(slow.take_lagged(), None);
    }

    /// A gap notice that arrives while the consumer waits is kept for `take_lagged`
    /// and does not end the wait.
    #[test]
    fn a_gap_notice_does_not_end_the_wait_for_the_next_event() {
        let (sender, receiver) = event_channel();
        assert!(sender.send_lagged(3));
        assert!(sender.send(expired(1)));
        let event = receiver
            .recv_timeout(std::time::Duration::from_secs(30))
            .expect("the event behind the notice");
        assert_eq!(event, expired(1));
        assert_eq!(receiver.take_lagged(), Some(3));
    }
}
