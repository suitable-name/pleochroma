//! The connection a batched run talks to, behind a trait so a test can script it: a stalled
//! send, a trickle of heartbeats, a Cancel in each phase.

use crate::{
    bridge::remote::remote_render::{BatchClient, BatchEvent, RemoteError},
    gui::batch::remote_phases::{self, raised, watched},
    settings::WorkerSettings,
};
use pleochroma_net::messages::BatchItem;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

/// The longest one dial may take, over every address of the worker.
const DIAL_LIMIT: Duration = Duration::from_secs(60);

/// What a [`super::Run`] needs of its connection.
pub(super) trait BatchLink {
    /// Whether the server takes preview batches (its `WELCOME` granted credits).
    fn takes_batches(&self) -> bool;
    /// Whether one connection keeps the server busy.
    fn streams_batches(&self) -> bool;
    /// The outstanding items the server accepts across the connection's batches.
    fn batch_credits(&self) -> u16;
    /// Whether the server accepts zoned materials.
    fn takes_zoning(&self) -> bool;
    /// Sends `items` as one batch and returns its id. An error for which
    /// `connection_is_intact()` is true has written nothing; after any other the connection is
    /// lost.
    fn send(&mut self, items: Vec<BatchItem>) -> Result<u32, RemoteError>;
    /// Asks the worker to stop `batch_id`.
    fn cancel(&mut self, batch_id: u32) -> Result<(), RemoteError>;
    /// Waits up to `timeout` for the next event.
    fn poll(&mut self, timeout: Duration) -> Result<Option<BatchEvent>, RemoteError>;
    /// Batches sent and not yet ended.
    fn outstanding(&self) -> usize;
}

impl BatchLink for BatchClient {
    fn takes_batches(&self) -> bool {
        Self::takes_batches(self)
    }

    fn streams_batches(&self) -> bool {
        Self::streams_batches(self)
    }

    fn batch_credits(&self) -> u16 {
        Self::batch_credits(self)
    }

    fn takes_zoning(&self) -> bool {
        Self::takes_zoning(self)
    }

    fn send(&mut self, items: Vec<BatchItem>) -> Result<u32, RemoteError> {
        Self::send(self, items)
    }

    fn cancel(&mut self, batch_id: u32) -> Result<(), RemoteError> {
        Self::cancel(self, batch_id)
    }

    fn poll(&mut self, timeout: Duration) -> Result<Option<BatchEvent>, RemoteError> {
        Self::poll(self, timeout)
    }

    fn outstanding(&self) -> usize {
        Self::outstanding(self)
    }
}

/// Connects to `worker` with a real [`BatchClient`]; the dial ends when `cancel` is raised or
/// after [`DIAL_LIMIT`].
///
/// # Errors
///
/// Any [`RemoteError`] from the connection, the handshake or the client, and
/// [`RemoteError::Io`] when the thread that watches the dial could not start.
pub(super) fn connect_client(
    worker: &WorkerSettings,
    cancel: &AtomicBool,
) -> Result<Box<dyn BatchLink>, RemoteError> {
    watched(&raised(cancel), Instant::now() + DIAL_LIMIT, |phases| {
        let (stream, welcome) = remote_phases::connect(worker, phases)?;
        BatchClient::over(stream, welcome).map(|client| Box::new(client) as Box<dyn BatchLink>)
    })?
}

#[cfg(test)]
mod tests;
