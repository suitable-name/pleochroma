//! The command queues of the two connection lifecycles, and the wake-up their owners sleep on.
//!
//! The UI side pushes; the one thread that owns a connection takes. No call here waits for a
//! command: the owner sleeps on the queue's [`Wake`], which data on its socket raises too.

use super::types::{RemoteRenderRequest, RemoteUpdate};
use glam::Vec3;
use pleochroma_net::client::Accumulator;
use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::Instant,
};

/// What the owner of a connection sleeps on. A raise before the wait is not lost.
#[derive(Default)]
pub(super) struct Wake {
    raised: Mutex<bool>,
    changed: Condvar,
}

impl Wake {
    /// Ends the wait of the owner, or the next one when it does not wait now.
    pub(super) fn raise(&self) {
        *self.raised.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.changed.notify_all();
    }

    /// Returns when [`Self::raise`] was called since the last wait or `limit` has passed
    /// (`None`: no limit), and clears the mark.
    pub(super) fn wait_until(&self, limit: Option<Instant>) {
        let mut raised = self.raised.lock().unwrap_or_else(PoisonError::into_inner);
        while !*raised {
            raised = match limit {
                None => self
                    .changed
                    .wait(raised)
                    .unwrap_or_else(PoisonError::into_inner),
                Some(limit) => {
                    let left = limit.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    self.changed
                        .wait_timeout(raised, left)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
            };
        }
        *raised = false;
    }
}

/// A command the UI/orchestrator side sends to the thread of a one-shot request -- see the
/// parent module's docs on why it is queued instead of a second thread touching the socket.
pub(super) enum RemoteCommand {
    Cancel,
    /// The viewer's own float-XYZ sum for a `FinalImageRequest`'s reserved tail, uploaded as
    /// one `CONTRIBUTION`. See [`super::types::RemoteRenderHandle::contribute`].
    Contribute(Vec<Vec3>),
}

#[derive(Default)]
struct OneShotState {
    queue: VecDeque<RemoteCommand>,
    /// A `Cancel` was pushed, taken or not.
    cancelled: bool,
    closed: bool,
}

/// The queue of one one-shot request, which the dial can ask without taking anything out.
#[derive(Default)]
pub(super) struct OneShotCommands {
    state: Mutex<OneShotState>,
    wake: Arc<Wake>,
}

impl OneShotCommands {
    fn state(&self) -> MutexGuard<'_, OneShotState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Queues `command`; `false` once the queue is closed.
    pub(super) fn push(&self, command: RemoteCommand) -> bool {
        {
            let mut state = self.state();
            if state.closed {
                return false;
            }
            state.cancelled |= matches!(command, RemoteCommand::Cancel);
            state.queue.push_back(command);
        }
        self.wake.raise();
        true
    }

    /// The oldest waiting command. What was queued before [`Self::close`] is still given out.
    pub(super) fn next(&self) -> Option<RemoteCommand> {
        self.state().queue.pop_front()
    }

    /// Whether a `Cancel` was pushed, taken or not.
    pub(super) fn cancelled(&self) -> bool {
        self.state().cancelled
    }

    pub(super) fn closed(&self) -> bool {
        self.state().closed
    }

    pub(super) fn close(&self) {
        self.state().closed = true;
        self.wake.raise();
    }

    /// Whether nobody wants the request any more: cancelled or closed.
    pub(super) fn stopped(&self) -> bool {
        let state = self.state();
        state.cancelled || state.closed
    }

    pub(super) const fn wake(&self) -> &Arc<Wake> {
        &self.wake
    }
}

/// One end of the queue; dropping it closes the queue.
pub(super) struct OneShotEnd(pub(super) Arc<OneShotCommands>);

impl Drop for OneShotEnd {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// Holds one replaceable render and the controls on either side of it in FIFO order.
#[derive(Default)]
struct PendingCommands {
    render: Option<(usize, Box<RenderCommand>)>,
    cancels: VecDeque<u32>,
}

impl PendingCommands {
    fn push(&mut self, command: ConnectionCommand) -> Option<Box<RenderCommand>> {
        match command {
            ConnectionCommand::Render(render) => self
                .render
                .replace((self.cancels.len(), render))
                .map(|(_, previous)| previous),
            ConnectionCommand::Cancel { request_id } => {
                self.cancels.push_back(request_id);
                None
            }
        }
    }

    /// The next command in order. A render stays queued while `render_allowed` is `false`,
    /// and so does every cancel behind it.
    fn pop(&mut self, render_allowed: bool) -> Option<ConnectionCommand> {
        if self.render.as_ref().is_some_and(|(before, _)| *before == 0) {
            if !render_allowed {
                return None;
            }
            return self
                .render
                .take()
                .map(|(_, render)| ConnectionCommand::Render(render));
        }
        let request_id = self.cancels.pop_front()?;
        if let Some((before, _)) = &mut self.render {
            *before -= 1;
        }
        Some(ConnectionCommand::Cancel { request_id })
    }
}

/// The queue of the live connection.
pub(super) struct ConnectionCommands {
    /// Whether the caller still wants this connection. Called without the queue lock: it may
    /// take locks of its own.
    is_current: Box<dyn Fn() -> bool + Send + Sync>,
    pending: Mutex<Option<PendingCommands>>,
    wake: Arc<Wake>,
}

impl ConnectionCommands {
    pub(super) fn new(is_current: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        Self {
            is_current: Box::new(is_current),
            pending: Mutex::new(Some(PendingCommands::default())),
            wake: Arc::default(),
        }
    }

    pub(super) const fn wake(&self) -> &Arc<Wake> {
        &self.wake
    }

    pub(super) fn push(&self, command: ConnectionCommand) -> bool {
        let abandoned = {
            let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
            match pending.as_mut() {
                Some(queue) => queue.push(command),
                None => return false,
            }
        };
        self.wake.raise();
        drop(abandoned);
        true
    }

    pub(super) fn close(&self) {
        let abandoned = self
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        self.wake.raise();
        drop(abandoned);
    }

    /// The next command, without waiting; `Err` once the queue is closed. See
    /// [`PendingCommands::pop`] for `render_allowed`.
    pub(super) fn next(&self, render_allowed: bool) -> Result<Option<ConnectionCommand>, ()> {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(pending.as_mut().ok_or(())?.pop(render_allowed))
    }

    pub(super) fn is_current(&self) -> bool {
        (self.is_current)()
    }

    /// Whether the queue still takes commands.
    pub(super) fn is_open(&self) -> bool {
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    pub(super) fn is_open_and_current(&self) -> bool {
        self.is_current() && self.is_open()
    }

    /// The dial can block while a newer pose or a cancellation comes in.
    pub(super) fn superseded_while_dialing(&self, request_id: u32) -> bool {
        if !self.is_current() {
            return true;
        }
        let pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        pending
            .as_ref()
            .is_none_or(|queue| queue.render.is_some() || queue.cancels.contains(&request_id))
    }
}

/// One command sent to a [`super::connection::spawn_remote_connection`] background
/// thread over its `commands` queue.
pub(super) enum ConnectionCommand {
    /// Dispatch a new [`RemoteRenderRequest`], superseding whatever was in flight; see
    /// [`super::types::RemoteConnectionHandle::render`]. Boxed so the enum stays small: the
    /// request carries a large `SceneState`, which `Cancel` should not pay for.
    Render(Box<RenderCommand>),
    /// Cancel `request_id` specifically -- a no-op if the connection's current request
    /// is no longer `request_id` (already superseded or finished), which is exactly
    /// what makes it safe for [`super::types::RemoteRenderHandle::cancel`] to call this even
    /// long after its own request could plausibly have already ended.
    Cancel { request_id: u32 },
}

/// The payload of [`ConnectionCommand::Render`] -- see that variant's own doc comment
/// for why it travels boxed.
pub(super) struct RenderCommand {
    pub(super) request: RemoteRenderRequest,
    pub(super) accumulator: Arc<Mutex<Accumulator>>,
    pub(super) on_update: Box<dyn FnMut(RemoteUpdate) + Send>,
}

#[cfg(test)]
mod tests;
