//! One batch connection with its flights, its deadlines, its Cancel and its credits: they are
//! one value, so they begin and end together.

use super::{super::credits::Credits, BatchLink, Flight, FlightItem};
use crate::bridge::{preview_wait::PREVIEW_CANCEL_ACK_WAIT, remote::remote_render::BatchWatch};
use std::{collections::VecDeque, time::Instant};

/// One connection and everything that lives and dies with it.
pub(super) struct Connection {
    /// The connection itself.
    pub link: Box<dyn BatchLink>,
    /// The requests awaiting their replies, the oldest first.
    pub flights: VecDeque<Flight>,
    /// The deadlines of the oldest request; `None` while nothing is in the air.
    pub watch: Option<BatchWatch>,
    /// When the user's Cancel was passed on to the worker.
    cancel_sent: Option<Instant>,
    /// The connection's outstanding-item ledger.
    pub credits: Credits,
}

impl Connection {
    /// A connection with nothing in the air and the credits `link` was granted.
    pub fn new(link: Box<dyn BatchLink>) -> Self {
        let credits = Credits::new(link.batch_credits());
        Self {
            link,
            flights: VecDeque::new(),
            watch: None,
            cancel_sent: None,
            credits,
        }
    }

    /// Records a sent flight: starts the watch when it is the only one and counts its items
    /// against the credits.
    pub fn push(&mut self, flight: Flight, now: Instant) {
        if self.flights.is_empty() {
            self.watch = Some(BatchWatch::new(now, flight.items.len()));
        }
        self.credits.sent(flight.items.len());
        self.flights.push_back(flight);
    }

    /// Takes `batch_id` out of the flights and returns the credits of the items it never
    /// answered; `None` for a batch that is not in flight.
    pub fn retire(&mut self, batch_id: u32, now: Instant) -> Option<Flight> {
        let position = self.flights.iter().position(|f| f.batch_id == batch_id)?;
        let flight = self.flights.remove(position)?;
        self.credits
            .returned(flight.items.iter().filter(|i| !i.answered).count());
        if position == 0
            && let (Some(watch), Some(front)) = (self.watch.as_mut(), self.flights.front())
        {
            watch.next_front(now, front.items.len());
        }
        if self.flights.is_empty() {
            self.watch = None;
            self.cancel_sent = None;
        }
        Some(flight)
    }

    /// Asks the worker to stop every request in the air.
    pub fn cancel_all(&mut self) {
        for flight in &self.flights {
            // A connection that cannot take the Cancel is ended by its next poll or deadline.
            let _ = self.link.cancel(flight.batch_id);
        }
    }

    /// Passes the user's Cancel on to the worker, once.
    pub fn pass_on_cancel(&mut self, now: Instant) {
        if self.cancel_sent.is_some() {
            return;
        }
        self.cancel_sent = Some(now);
        self.cancel_all();
    }

    /// Whether the worker let [`PREVIEW_CANCEL_ACK_WAIT`] pass without answering the Cancel.
    #[must_use]
    pub fn cancel_unanswered(&self, now: Instant) -> bool {
        self.cancel_sent
            .is_some_and(|sent| now.saturating_duration_since(sent) > PREVIEW_CANCEL_ACK_WAIT)
    }

    /// The picture `item_id` of `batch_id`, while it has no answer.
    pub fn unanswered(&mut self, batch_id: u32, item_id: u32) -> Option<&mut FlightItem> {
        self.flights
            .iter_mut()
            .find(|f| f.batch_id == batch_id)?
            .items
            .iter_mut()
            .find(|i| i.item_id == item_id && !i.answered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        bridge::{
            preview_render::PreviewView,
            remote::remote_render::{BatchEvent, RemoteError},
        },
        gui::batch::preview::engine::{PreviewItem, RecordRevision},
    };
    use pleochroma_net::messages::BatchItem;
    use std::{cell::RefCell, rc::Rc, time::Duration};

    /// A link with eight credits that notes the batches it was asked to stop.
    struct NotingLink(Rc<RefCell<Vec<u32>>>);

    impl BatchLink for NotingLink {
        fn takes_batches(&self) -> bool {
            true
        }

        fn streams_batches(&self) -> bool {
            true
        }

        fn batch_credits(&self) -> u16 {
            8
        }

        fn takes_zoning(&self) -> bool {
            true
        }

        fn send(&mut self, _items: Vec<BatchItem>) -> Result<u32, RemoteError> {
            Ok(1)
        }

        fn cancel(&mut self, batch_id: u32) -> Result<(), RemoteError> {
            self.0.borrow_mut().push(batch_id);
            Ok(())
        }

        fn poll(&mut self, _timeout: Duration) -> Result<Option<BatchEvent>, RemoteError> {
            Ok(None)
        }

        fn outstanding(&self) -> usize {
            0
        }
    }

    fn flight(batch_id: u32) -> Flight {
        Flight {
            batch_id,
            items: [PreviewView::Front, PreviewView::Top]
                .into_iter()
                .zip(0..)
                .map(|(view, item_id)| FlightItem {
                    item: PreviewItem {
                        entry_id: 1,
                        view,
                        second_try: false,
                    },
                    item_id,
                    revision: RecordRevision::Unknown,
                    answered: false,
                })
                .collect(),
        }
    }

    /// The books of one connection: credits, the front of the watch, and the Cancel that waits
    /// for its answer.
    #[test]
    fn a_connection_knows_what_it_still_owes() {
        let cancels = Rc::new(RefCell::new(Vec::new()));
        let mut connection = Connection::new(Box::new(NotingLink(Rc::clone(&cancels))));
        let t0 = Instant::now();
        connection.push(flight(1), t0);
        connection.push(flight(2), t0);

        let picture = connection.unanswered(1, 0).expect("the picture is open");
        picture.answered = true;
        assert!(connection.unanswered(1, 0).is_none());
        assert!(connection.unanswered(9, 0).is_none(), "unknown batch");
        assert!(connection.unanswered(1, 7).is_none(), "unknown item");

        assert!(connection.retire(9, t0).is_none());
        assert_eq!(connection.credits.outstanding(), 4);
        assert!(connection.retire(1, t0).is_some());
        assert_eq!(connection.credits.outstanding(), 3, "only the unanswered one");
        assert!(connection.watch.is_some());

        connection.pass_on_cancel(t0);
        connection.pass_on_cancel(t0);
        assert_eq!(*cancels.borrow(), [2]);
        let window = Duration::from_secs(10);
        assert!(!connection.cancel_unanswered(t0 + window));
        assert!(connection.cancel_unanswered(t0 + window + Duration::from_millis(1)));

        assert!(connection.retire(2, t0).is_some());
        assert!(connection.watch.is_none());
        assert!(!connection.cancel_unanswered(t0 + Duration::from_secs(3600)));
    }
}
