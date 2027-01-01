//! Credits for accepted pictures, from admission through output ownership transfer.

use std::{
    sync::{Arc, Condvar, Mutex, PoisonError, mpsc::Sender},
    thread::{self, ThreadId},
};

use super::{StreamItem, TrySubmitError};

#[derive(Default)]
struct State {
    closed: bool,
    shutdown: bool,
    feeder: Option<ThreadId>,
    pictures: usize,
    bytes: usize,
}

pub(super) struct Budget {
    state: Mutex<State>,
    available: Condvar,
    max_pictures: usize,
    max_bytes: usize,
}

impl Budget {
    pub(super) fn new(pictures: usize, bytes: usize) -> Self {
        Self {
            state: Mutex::new(State::default()),
            available: Condvar::new(),
            max_pictures: pictures.max(1),
            max_bytes: bytes,
        }
    }

    pub(super) fn set_feeder(&self) {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .feeder = Some(thread::current().id());
    }

    pub(super) fn close(&self, shutdown: bool) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.closed = true;
        state.shutdown |= shutdown;
        drop(state);
        self.available.notify_all();
    }

    pub(super) fn is_shutdown(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .shutdown
    }

    pub(super) fn submit(
        self: &Arc<Self>,
        tx: &Sender<Admitted>,
        item: StreamItem,
        blocking: bool,
        count: impl FnOnce(),
    ) -> Result<(), TrySubmitError> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let bytes = item
            .picture
            .num_pixels()
            .checked_mul(size_of::<glam::Vec3>());
        let Some(bytes) = bytes.filter(|&bytes| bytes <= self.max_bytes) else {
            return if state.closed {
                Err(TrySubmitError::Closed(Box::new(item)))
            } else {
                Err(TrySubmitError::TooLarge(Box::new(item)))
            };
        };
        let can_wait = blocking && state.feeder != Some(thread::current().id());
        loop {
            if state.closed {
                return Err(TrySubmitError::Closed(Box::new(item)));
            }
            if state.pictures < self.max_pictures && bytes <= self.max_bytes - state.bytes {
                break;
            }
            if !can_wait {
                return Err(TrySubmitError::Full(Box::new(item)));
            }
            state = self
                .available
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        state.pictures += 1;
        state.bytes += bytes;
        let admitted = Admitted {
            item,
            reservation: Reservation {
                budget: Arc::clone(self),
                bytes,
            },
        };
        // Closing admission and sweeping the queue cannot interleave with publication.
        // Sending an already reserved envelope has no channel capacity wait.
        let sent = tx.send(admitted);
        if sent.is_ok() {
            count();
        }
        drop(state);
        sent.map_err(|error| TrySubmitError::Closed(Box::new(error.0.item)))
    }

    #[cfg(test)]
    pub(super) fn outstanding(&self) -> (usize, usize) {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        (state.pictures, state.bytes)
    }
}

pub(super) struct Admitted {
    pub(super) item: StreamItem,
    pub(super) reservation: Reservation,
}

pub(super) struct Reservation {
    budget: Arc<Budget>,
    bytes: usize,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let mut state = self
            .budget
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        state.pictures -= 1;
        state.bytes -= self.bytes;
        drop(state);
        self.budget.available.notify_all();
    }
}
