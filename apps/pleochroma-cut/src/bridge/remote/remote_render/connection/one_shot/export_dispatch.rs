//! What an export's observer and its connection thread share about one request.

use pleochroma_net::{client::Accumulator, messages::RenderCapability};
use std::{
    io::{self, Write},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

/// Transports the dispatch clock and seals an export's accumulator when its observer leaves.
/// The producer tests `sealed` while holding the same accumulator lock used by `seal`.
pub(in crate::bridge) struct ExportDispatch {
    pub(super) coordinator: Option<bool>,
    sealed: AtomicBool,
    dispatched_at: Mutex<Option<Instant>>,
    /// The last moment bytes of a picture, a share or an HDR map moved.
    transfer_at: Mutex<Option<Instant>>,
    /// Whether the request failed in a way that asking again cannot change.
    refused: AtomicBool,
    /// The render half and the zoning flag of a greeting that did not match.
    found: Mutex<Option<(RenderCapability, bool)>>,
}

impl ExportDispatch {
    pub(in crate::bridge) const fn new(coordinator: bool) -> Self {
        Self::with_backend(Some(coordinator))
    }

    pub(in crate::bridge) const fn for_final_image() -> Self {
        Self::with_backend(None)
    }

    const fn with_backend(coordinator: Option<bool>) -> Self {
        Self {
            coordinator,
            sealed: AtomicBool::new(false),
            dispatched_at: Mutex::new(None),
            transfer_at: Mutex::new(None),
            refused: AtomicBool::new(false),
            found: Mutex::new(None),
        }
    }

    pub(super) fn note_refused(&self) {
        self.refused.store(true, Ordering::Relaxed);
    }

    /// Whether the failure of this request is known to be final.
    pub(in crate::bridge) fn refused(&self) -> bool {
        self.refused.load(Ordering::Relaxed)
    }

    pub(super) fn note_found(&self, found: (RenderCapability, bool)) {
        *self.found.lock().unwrap_or_else(PoisonError::into_inner) = Some(found);
    }

    /// Takes what a greeting that did not match said.
    pub(in crate::bridge) fn take_found(&self) -> Option<(RenderCapability, bool)> {
        self.found
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    pub(in crate::bridge) fn dispatched_at(&self) -> Option<Instant> {
        *self
            .dispatched_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn set_dispatched_at(&self, at: Option<Instant>) {
        *self
            .dispatched_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = at;
    }

    /// Notes that bytes of a picture, a share or an HDR map moved at `now`.
    pub(super) fn note_transfer(&self, now: Instant) {
        *self
            .transfer_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(now);
    }

    /// The last moment bytes of a picture, a share or an HDR map moved on this connection.
    pub(in crate::bridge) fn last_transfer(&self) -> Option<Instant> {
        *self
            .transfer_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn sealed(&self) -> bool {
        self.sealed.load(Ordering::Relaxed)
    }

    pub(in crate::bridge) fn seal<T>(
        &self,
        accumulator: &Mutex<Accumulator>,
        snapshot: impl FnOnce(&Accumulator) -> T,
    ) -> T {
        let accumulator = accumulator.lock().unwrap_or_else(PoisonError::into_inner);
        self.sealed.store(true, Ordering::Relaxed);
        snapshot(&accumulator)
    }
}

/// Notes every piece of an upload that left.
pub(super) struct TransferWriter<'a, W> {
    pub(super) inner: &'a mut W,
    pub(super) dispatch: Option<&'a ExportDispatch>,
}

impl<W: Write> Write for TransferWriter<'_, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(buf)?;
        if written > 0
            && let Some(dispatch) = self.dispatch
        {
            dispatch.note_transfer(Instant::now());
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
