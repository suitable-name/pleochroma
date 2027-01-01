//! Ordered outcome delivery and transfer of reservation ownership.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::Ordering,
        mpsc::{self, Receiver, RecvError, RecvTimeoutError, Sender, TryRecvError},
    },
    time::Duration,
};

use super::{OutcomeSink, StreamOutcome, StreamShared, reservations::Reservation};
use crate::optics::raytracer::FrameSolveReport;

pub(super) enum Completion {
    Ready(StreamOutcome),
    Zero { id: u64, pixels: usize },
}

impl Completion {
    fn materialize(self, shared: &StreamShared) -> StreamOutcome {
        let outcome = match self {
            Self::Ready(outcome) => outcome,
            Self::Zero { id, pixels } => {
                let mut accum = Vec::new();
                match crate::renderer::gpu_backend::resize_budgeted_sums(&mut accum, pixels) {
                    Ok(()) => StreamOutcome::Done {
                        id,
                        accum,
                        lost: FrameSolveReport::default(),
                    },
                    Err(reason) => StreamOutcome::Declined { id, reason },
                }
            }
        };
        if matches!(outcome, StreamOutcome::Done { .. }) {
            shared.pictures.fetch_add(1, Ordering::Relaxed);
        }
        outcome
    }
}

pub(super) struct ReservedOutcome {
    pub(super) completion: Completion,
    pub(super) reservation: Reservation,
}

impl ReservedOutcome {
    fn into_outcome(self, shared: &StreamShared) -> StreamOutcome {
        let outcome = self.completion.materialize(shared);
        // Keep the reservation through zero frame allocation and release it at transfer.
        drop(self.reservation);
        outcome
    }
}

/// Receives ordered outcomes and releases their stream budget when transferring them to the caller.
#[derive(Default)]
pub struct StreamReceiver {
    channel: Option<(Receiver<ReservedOutcome>, Arc<StreamShared>)>,
}

impl StreamReceiver {
    /// Receives the next outcome, waiting if necessary.
    ///
    /// # Errors
    ///
    /// The stream has ended and every outcome has been received.
    pub fn recv(&self) -> Result<StreamOutcome, RecvError> {
        let (rx, shared) = self.channel.as_ref().ok_or(RecvError)?;
        rx.recv().map(|reserved| reserved.into_outcome(shared))
    }

    /// Receives the next available outcome immediately.
    ///
    /// # Errors
    ///
    /// No outcome is ready or the stream has ended.
    pub fn try_recv(&self) -> Result<StreamOutcome, TryRecvError> {
        let (rx, shared) = self.channel.as_ref().ok_or(TryRecvError::Disconnected)?;
        rx.try_recv().map(|reserved| reserved.into_outcome(shared))
    }

    /// Waits at most `timeout` for the next outcome.
    ///
    /// # Errors
    ///
    /// No outcome arrived within the timeout or the stream has ended.
    pub fn recv_timeout(&self, timeout: Duration) -> Result<StreamOutcome, RecvTimeoutError> {
        let (rx, shared) = self
            .channel
            .as_ref()
            .ok_or(RecvTimeoutError::Disconnected)?;
        rx.recv_timeout(timeout)
            .map(|reserved| reserved.into_outcome(shared))
    }

    /// Receives outcomes until the stream ends.
    pub fn iter(&self) -> impl Iterator<Item = StreamOutcome> + '_ {
        std::iter::from_fn(|| self.recv().ok())
    }

    /// Receives the outcomes currently available without waiting.
    pub fn try_iter(&self) -> impl Iterator<Item = StreamOutcome> + '_ {
        std::iter::from_fn(|| self.try_recv().ok())
    }
}

impl Drop for StreamReceiver {
    fn drop(&mut self) {
        if let Some((_, shared)) = &self.channel {
            shared.budget.close(true);
        }
    }
}

pub(super) enum Delivery {
    Transferred,
    Disconnected,
    SinkPanicked,
}

pub(super) enum OutcomeSender {
    Channel(Sender<ReservedOutcome>),
    Sink(Arc<dyn OutcomeSink>),
}

impl OutcomeSender {
    pub(super) fn new(
        sink: Option<Arc<dyn OutcomeSink>>,
        shared: &Arc<StreamShared>,
    ) -> (Self, StreamReceiver) {
        if let Some(sink) = sink {
            return (Self::Sink(sink), StreamReceiver::default());
        }
        let (tx, rx) = mpsc::channel();
        (
            Self::Channel(tx),
            StreamReceiver {
                channel: Some((rx, Arc::clone(shared))),
            },
        )
    }

    pub(super) const fn is_sink(&self) -> bool {
        matches!(self, Self::Sink(_))
    }

    pub(super) fn send(&self, reserved: ReservedOutcome, shared: &StreamShared) -> Delivery {
        match self {
            Self::Channel(tx) => match tx.send(reserved) {
                Ok(()) => Delivery::Transferred,
                Err(_) => Delivery::Disconnected,
            },
            Self::Sink(sink) => {
                let outcome = reserved.into_outcome(shared);
                match catch_unwind(AssertUnwindSafe(|| sink.post(outcome))) {
                    Ok(()) => Delivery::Transferred,
                    Err(_) => Delivery::SinkPanicked,
                }
            }
        }
    }
}
