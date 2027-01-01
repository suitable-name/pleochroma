//! How a flight ends: done, failed, refused as a request the server does not take, or lost with
//! the connection.

use super::{
    super::{dispose_unrendered, note_failure, retry_or_dispose},
    Flight, POLL, Run,
    handback::{drain_unanswered, take_unanswered},
};
use crate::{
    bridge::preview_wait::{PREVIEW_CANCEL_ACK_WAIT, RemoteShortfall},
    gui::batch::{
        preview::engine::{PreviewItem, update_remote},
        remote_dispatch::RemoteStatus,
    },
};
use tracing::{info, warn};

impl Run<'_, '_> {
    /// Applies the stall, wall-clock and cancel-acknowledgement deadlines.
    pub(super) fn check_deadlines(&mut self) {
        let now = self.now();
        let Some(connection) = self.connection.as_ref() else {
            return;
        };
        if connection.cancel_unanswered(now) {
            warn!("preview batch: the remote did not acknowledge the cancel; dropping it");
            self.end_connection(Vec::new(), &RemoteShortfall::Cancelled);
            return;
        }
        let verdict = connection
            .watch
            .as_ref()
            .and_then(|watch| watch.verdict(now));
        if let Some(shortfall) = verdict {
            warn!(%shortfall, "preview batch: the remote missed a deadline; cancelling");
            if let Some(connection) = self.connection.as_mut() {
                connection.cancel_all();
            }
            self.drain_after_cancel();
            self.end_connection(Vec::new(), &shortfall);
        }
    }

    /// After a Cancel: waits up to [`PREVIEW_CANCEL_ACK_WAIT`] for the worker to end its
    /// batches, discarding what arrives -- the caller already knows why it gave up.
    fn drain_after_cancel(&mut self) {
        let deadline = self.now() + PREVIEW_CANCEL_ACK_WAIT;
        while self.now() < deadline {
            let Some(connection) = self.connection.as_mut() else {
                return;
            };
            if connection.link.outstanding() == 0 || connection.link.poll(POLL).is_err() {
                return;
            }
        }
    }

    /// Takes `batch_id` off the connection; `None` for a batch that is not in flight.
    fn retire_flight(&mut self, batch_id: u32) -> Option<Flight> {
        let now = self.now();
        self.connection.as_mut()?.retire(batch_id, now)
    }

    /// Ends `batch_id`: whatever it left unanswered is handed back under `shortfall`.
    pub(super) fn finish_flight(&mut self, batch_id: u32, shortfall: &RemoteShortfall) {
        if let Some(mut flight) = self.retire_flight(batch_id) {
            self.hand_back_unanswered(&mut flight, shortfall);
        }
    }

    /// The server refused `batch_id` as a request it does not take. No picture failed, so the
    /// backoff is left alone; batching is over for this dispatcher, and every unanswered picture
    /// goes where a picture the batch cannot carry goes (`refuse_for_batch`): the local pile
    /// under `Both`, one request of its own under `RemoteOnly`.
    pub(super) fn retire_refused_batch(&mut self, batch_id: u32, message: &str) {
        self.unsupported = true;
        let Some(mut flight) = self.retire_flight(batch_id) else {
            return;
        };
        let pending = take_unanswered(&mut flight);
        info!(
            batch_id,
            pictures = pending.len(),
            %message,
            "preview batch: the remote does not take this request; sending no more batches"
        );
        for item in pending {
            update_remote(self.shared.progress, RemoteStatus::item_ended);
            self.refuse_for_batch(item);
        }
        self.push();
    }

    /// Hands every unanswered picture of `flight` back, noting one failure for the batch
    /// unless it was a cancel.
    fn hand_back_unanswered(&mut self, flight: &mut Flight, shortfall: &RemoteShortfall) {
        let pending = take_unanswered(flight);
        if pending.is_empty() {
            return;
        }
        let now = self.now();
        note_failure(
            self.shared,
            self.health,
            self.ui_weak,
            &pending,
            shortfall,
            self.fallback_to_local,
            now,
        );
        for _ in &pending {
            update_remote(self.shared.progress, RemoteStatus::item_ended);
        }
        for item in pending {
            dispose_unrendered(self.shared, self.ui_weak, item, self.fallback_to_local);
        }
        self.push();
    }

    /// The connection is gone or cannot be trusted. Its unanswered pictures and `also` (pictures
    /// of a request that never left) go back, and the loss is one failure, whatever it carried.
    pub(super) fn end_connection(
        &mut self,
        also: Vec<PreviewItem>,
        shortfall: &RemoteShortfall,
    ) {
        // Dropping the connection closes it.
        let mut lost = self
            .connection
            .take()
            .map_or_else(Vec::new, |mut connection| {
                drain_unanswered(&mut connection.flights)
            });
        for _ in &lost {
            update_remote(self.shared.progress, RemoteStatus::item_ended);
        }
        lost.extend(also);
        if !lost.is_empty() {
            let now = self.now();
            note_failure(
                self.shared,
                self.health,
                self.ui_weak,
                &lost,
                shortfall,
                self.fallback_to_local,
                now,
            );
        }
        // The look-ahead goes back to the pool, so a sit-out never holds it hostage; the lost
        // pictures, claimed before it, then go in front of it.
        self.return_ready_to_queue();
        retry_or_dispose(self.shared, self.ui_weak, lost, self.fallback_to_local);
        self.push();
    }
}
