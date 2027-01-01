//! The look-ahead, the refused pictures and the hand-back of everything a [`Run`] still holds
//! when it ends.

use super::{
    super::{
        credits::{lookahead_allowed, lookahead_step_claim, whole_designs_within},
        dispose_unrendered, is_over, serve_item,
    },
    Run, Sendable,
    handback::{Route, drain_unanswered, route_refused},
};
use crate::gui::batch::{
    preview::engine::{PreviewItem, update_remote},
    remote_dispatch::RemoteStatus,
};

impl Run<'_, '_> {
    /// The next request of about `want` pictures: the look-ahead's leading designs when it
    /// holds any, topped up with a fresh claim of what it lacks, resolved and size-checked.
    /// `None` when nothing is left to claim; `Some` of an empty list when every claimed picture
    /// was disposed of.
    pub(super) fn take_request(&mut self, want: usize) -> Option<Vec<Sendable>> {
        // The look-ahead is built a design per pass; what it still lacks of this request is
        // claimed and resolved now, since the request goes out at once.
        let claimed = self.extend_ready(want.saturating_sub(self.ready.len()));
        if self.ready.is_empty() {
            return claimed.then(Vec::new);
        }
        let designs: Vec<i64> = self.ready.iter().map(|s| s.0.entry_id).collect();
        let keep = whole_designs_within(&designs, want);
        let rest = self.ready.split_off(keep);
        Some(std::mem::replace(&mut self.ready, rest))
    }

    /// Claims `missing` more pictures (whole designs), resolves and size-checks them and appends
    /// them to the look-ahead. `true` when anything was claimed (even if every claimed picture was
    /// then disposed of).
    fn extend_ready(&mut self, missing: usize) -> bool {
        if missing == 0 {
            return false;
        }
        let claimed = self.claim_request(missing);
        if claimed.is_empty() {
            return false;
        }
        let built = self.build_sendable(claimed);
        self.ready.extend(built);
        let mut ready = std::mem::take(&mut self.ready);
        self.trim_to_request_cap(&mut ready);
        self.ready = ready;
        true
    }

    /// One step of building the look-ahead request (one design: resolve, wire items, size check)
    /// on this thread. Only on a live credits connection, only while the pool holds more than
    /// twice the credits, and never while a cancel is pending or the back-off asks for a rest.
    pub(super) fn lookahead_step(&mut self) {
        let Some(credits) = self.connection.as_ref().map(|c| c.credits) else {
            return;
        };
        if !credits.active()
            || is_over(self.shared)
            || self.unsupported
            || self.rest().is_some()
            || !lookahead_allowed(self.shared.queue.shared_len(), credits.total())
        {
            return;
        }
        let cap = credits.request_cap(self.shared.remote_batch_size);
        self.extend_ready(lookahead_step_claim(self.ready.len(), cap));
    }

    /// Routes a picture the batch request cannot carry: to the local pile under `Both`, to the
    /// single-picture remote path under `RemoteOnly`.
    pub(super) fn refuse_for_batch(&mut self, item: PreviewItem) {
        match route_refused(self.fallback_to_local) {
            Route::LocalPile => {
                dispose_unrendered(self.shared, self.ui_weak, item, self.fallback_to_local);
            }
            Route::SingleRemote => self.singles.push_back(item),
        }
    }

    /// Serves the refused pictures one request each, the way a server without batches is served.
    /// Called only while no flight is outstanding. It stops once the remote is done with
    /// (`is_over`) and while the back-off asks for a rest; what is left stays held.
    pub(super) fn serve_singles(&mut self) {
        while !is_over(self.shared) && self.rest().is_none() {
            let Some(item) = self.singles.pop_front() else {
                break;
            };
            serve_item(
                self.shared,
                self.ui_weak,
                self.worker,
                self.fallback_to_local,
                self.health,
                item,
                self.io,
            );
        }
    }

    /// Hands back everything the run still holds: the unanswered pictures of the flights in the air
    /// (their batches cancelled) are disposed of, the unsent ones go back to the pool
    /// ([`Self::settle_unsent`]). Idempotent.
    pub(super) fn release_all(&mut self) {
        let unanswered = self
            .connection
            .as_mut()
            .map_or_else(Vec::new, |connection| {
                connection.cancel_all();
                drain_unanswered(&mut connection.flights)
            });
        for item in unanswered {
            update_remote(self.shared.progress, RemoteStatus::item_ended);
            dispose_unrendered(self.shared, self.ui_weak, item, self.fallback_to_local);
        }
        self.settle_unsent();
    }

    /// Puts the look-ahead back at the front of the shared pool (the connection is lost or the
    /// server takes no batches: someone else may take them).
    pub(super) fn return_ready_to_queue(&mut self) {
        if self.ready.is_empty() {
            return;
        }
        let items: Vec<PreviewItem> = std::mem::take(&mut self.ready)
            .into_iter()
            .map(|(item, ..)| item)
            .collect();
        self.shared.queue.return_to_shared_front(items);
    }

    /// Puts the refused pictures and the look-ahead back at the front of the shared pool,
    /// however the run ends: the single-picture loop or the local lanes take them, and after the
    /// end of the remote nobody does, so they count as not reached.
    pub(super) fn settle_unsent(&mut self) {
        self.return_ready_to_queue();
        let refused: Vec<PreviewItem> = std::mem::take(&mut self.singles).into();
        self.shared.queue.return_to_shared_front(refused);
    }
}
