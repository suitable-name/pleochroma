//! A vault claim is owned by the controller before its reply reaches the window.

use super::{ownership::RunOwner, start::Started};
use pleochroma_render_jobs::{JobOutcome, state::StopReason};
use pleochroma_vault::db::sqlite::Database;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

#[derive(Default)]
pub(super) struct ClaimHandoff(Mutex<Handoff>);

#[derive(Default)]
struct Handoff {
    closed: bool,
    waiting: Option<WaitingClaim>,
}

struct WaitingClaim {
    owner: Arc<RunOwner>,
    start: Option<Box<Started>>,
}

impl ClaimHandoff {
    fn lock(&self) -> MutexGuard<'_, Handoff> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn closed(&self) -> bool {
        self.lock().closed
    }

    pub(super) fn has_waiting(&self) -> bool {
        self.lock().waiting.is_some()
    }

    /// The vault worker calls this before posting the reply. A closed controller cannot take
    /// ownership, so the caller still owns the claim and must retire it on its vault handle.
    pub(super) fn publish(&self, start: Box<Started>) -> Result<(), Box<Started>> {
        let mut handoff = self.lock();
        if handoff.closed || handoff.waiting.is_some() {
            return Err(start);
        }
        handoff.waiting = Some(WaitingClaim {
            owner: Arc::clone(&start.owner),
            start: Some(start),
        });
        Ok(())
    }

    /// The reply itself carries no claim. Keep the owner here during the window's callbacks.
    pub(super) fn take_start(&self) -> Option<Box<Started>> {
        self.lock().waiting.as_mut()?.start.take()
    }

    /// Drop the handoff's copy only once the current run or the pause write owns the answer.
    pub(super) fn clear(&self, owner: &RunOwner) {
        let mut handoff = self.lock();
        if handoff
            .waiting
            .as_ref()
            .is_some_and(|waiting| std::ptr::eq(waiting.owner.as_ref(), owner))
        {
            handoff.waiting = None;
        }
    }

    pub(super) fn waiting(&self) -> Option<Arc<RunOwner>> {
        self.lock().waiting.as_ref().map(|waiting| Arc::clone(&waiting.owner))
    }

    pub(super) fn close(&self) {
        let waiting = {
            let mut handoff = self.lock();
            handoff.closed = true;
            handoff.waiting.as_ref().map(|waiting| Arc::clone(&waiting.owner))
        };
        if let Some(owner) = waiting {
            owner.request_stop(StopReason::AppClosing);
        }
    }

    /// Teardown takes the unlaunched claim before it locks the vault.
    pub(super) fn take_for_close(&self) -> Option<Arc<RunOwner>> {
        self.lock().waiting.take().map(|waiting| waiting.owner)
    }
}

/// The row is retired through its exact revision, state and frame cursor. A concurrent change
/// belongs to the writer that made it.
pub(super) fn retire_unlaunched_on(db: &Database, owner: &RunOwner) {
    owner.request_stop(StopReason::AppClosing);
    if let Err(error) = owner.finish_on(db, &JobOutcome::Stopped { frames_done: None }) {
        tracing::warn!("Render job {} could not be retired on close: {error:#}", owner.id);
    }
}
