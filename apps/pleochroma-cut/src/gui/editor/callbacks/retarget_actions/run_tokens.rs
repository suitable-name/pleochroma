//! Who owns the dialog's busy flag, and whether a queued crown rebuild is still wanted
//!
//! The crown slider posts a rebuild intent that drains up to one frame later, so a dialog
//! closed (or reopened) in between must not rebuild a proposal inside a dismissed dialog, and a
//! Search started in between must keep its busy flag through the same drain. These tokens make
//! both decisions explicit and pure, so tests can run them without a window.

/// The tokens [`super::RetargetAsyncRun`] carries.
#[derive(Debug, Default)]
pub(super) struct RunTokens {
    /// Bumped whenever the dialog opens or closes.
    epoch: u64,
    /// The epoch a queued crown rebuild was posted in. The queue coalesces, so one slot is
    /// enough.
    queued_crown: Option<u64>,
    /// The `run_id` of the search that currently owns the busy flag.
    busy_owner: Option<u64>,
}

impl RunTokens {
    /// A crown rebuild was queued in the current dialog session.
    pub(super) const fn post_crown(&mut self) {
        self.queued_crown = Some(self.epoch);
    }

    /// The drain asks whether its rebuild is still wanted. Consumes the token: `false` when
    /// the dialog was closed or reopened since the post, or nothing was posted.
    pub(super) fn take_crown(&mut self) -> bool {
        self.queued_crown.take() == Some(self.epoch)
    }

    /// The dialog opened or closed: every queued rebuild and every busy claim of the old
    /// session is void.
    pub(super) const fn dialog_changed(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.queued_crown = None;
        self.busy_owner = None;
    }

    /// The search `run_id` takes the busy flag, replacing any earlier owner.
    pub(super) const fn claim_busy(&mut self, run_id: u64) {
        self.busy_owner = Some(run_id);
    }

    /// A run finished. Returns whether it still owned the flag, i.e. whether it may clear it.
    pub(super) fn release_busy(&mut self, run_id: u64) -> bool {
        if self.busy_owner == Some(run_id) {
            self.busy_owner = None;
            true
        } else {
            false
        }
    }

    /// A cancel or supersede ended whatever owned the flag.
    pub(super) const fn drop_busy(&mut self) {
        self.busy_owner = None;
    }

    /// What `RetargetModel.is_busy` must read: a search owns it.
    pub(super) const fn is_busy(&self) -> bool {
        self.busy_owner.is_some()
    }
}

#[cfg(test)]
mod tests;
