//! What the router and a batch lane thread say to each other.
//!
//! A lane thread receives [`LaneCommand`]s over its channel and reports [`LaneEvent`]s through
//! `Router::on_lane_event(key, event)`. Lane threads are named `batch-lane-<key>`; one ends after
//! `Release` (its connection is checked back in), `Stop` or a lost connection, and the manager
//! joins it. The threads themselves live in the remote and own lane files.

use crate::{
    blocks::{thread_start::ThreadStarter, wake::WakingSender},
    coordinator::LaneKey,
};
use pleochroma_net::messages::{BatchItem, ErrorMsg, StreamEvent};
use std::{io, sync::mpsc, thread::JoinHandle};

/// Which kind of machine a batch lane feeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LaneKind {
    /// A joined computer, over one held connection.
    Remote,
    /// The coordinator's own lane (`serve --render`), in process.
    Own,
}

/// What the router state needs to feed a started lane.
#[derive(Debug)]
pub(super) struct LaneSpec {
    /// Remote or own.
    pub(super) kind: LaneKind,
    /// Items the lane takes in flight: its batch credits.
    pub(super) window: u16,
    /// The largest picture, in pixels, the lane accepts.
    pub(super) max_pixels: u32,
    /// Commands to the lane thread; the own lane's sender also wakes its thread.
    pub(super) cmd: WakingSender<LaneCommand>,
}

/// A lane that is ready to run but whose thread is not started yet: its spec for the router
/// state and its thread body for the manager.
///
/// The manager books the lane in the state first and starts the thread second, so the thread's
/// first event always finds its lane in the books.
pub(super) struct PendingLane {
    /// The machine.
    pub(super) key: LaneKey,
    /// What the router state needs.
    pub(super) spec: LaneSpec,
    /// The lane thread's body; the manager starts it as `batch-lane-<key>` and joins it after
    /// it ends. Dropping it unrun gives a held connection back.
    pub(super) body: Box<dyn FnOnce() + Send + 'static>,
}

/// How the router starts its threads: the object-safe form of [`ThreadStarter`], so a test can
/// hand the router a starter that refuses threads.
pub(super) trait LaneThreads: Send + Sync {
    /// Starts a thread called `name` that runs `body`.
    ///
    /// # Errors
    ///
    /// The error of the system when it refuses the thread; `body` is dropped unrun then.
    fn start(
        &self,
        name: &str,
        body: Box<dyn FnOnce() + Send + 'static>,
    ) -> io::Result<JoinHandle<()>>;
}

impl<S: ThreadStarter + Send + Sync> LaneThreads for S {
    fn start(
        &self,
        name: &str,
        body: Box<dyn FnOnce() + Send + 'static>,
    ) -> io::Result<JoinHandle<()>> {
        ThreadStarter::start(self, name, body)
    }
}

/// Where a lane thread reports: the router (`Router` implements it).
pub(super) trait LaneSink: Send + Sync {
    /// Takes one event of lane `key`. Never blocks on I/O.
    fn on_lane_event(&self, key: &LaneKey, event: LaneEvent);
}

/// A command from the router to a lane thread.
#[derive(Debug)]
pub(super) enum LaneCommand {
    /// Trace this request.
    Send(LaneRequest),
    /// Cancel the lane request with this id.
    Cancel(u32),
    /// Cancel what is outstanding, wait (bounded) for the cancels to be answered, check the
    /// connection back into the pool and end.
    Release,
    /// End at once: cancel what is outstanding without waiting for the answers and discard
    /// the connection (a remote lane) or detach the pipeline (the own lane).
    Stop,
}

/// How a lane thread ends, from the command that ended it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ending {
    /// `Release`: cancel, wait for the answers, give the connection back.
    Release,
    /// `Stop`, or a router that is gone: end at once.
    Stop,
}

impl Ending {
    /// Whether the lane waits for its cancelled requests to be answered before it ends.
    #[cfg(test)]
    pub(super) const fn waits_for_cancels(self) -> bool {
        matches!(self, Self::Release)
    }
}

/// The work a command asks of a lane thread that is not an ending.
#[derive(Debug)]
pub(super) enum Work {
    /// Trace this request.
    Send(LaneRequest),
    /// Cancel the lane request with this id.
    Cancel(u32),
}

/// Runs one command: work goes to `run`, an ending is returned.
///
/// # Errors
///
/// What `run` returns.
pub(super) fn apply_command<E>(
    command: LaneCommand,
    run: &mut impl FnMut(Work) -> Result<(), E>,
) -> Result<Option<Ending>, E> {
    match command {
        LaneCommand::Send(request) => run(Work::Send(request)).map(|()| None),
        LaneCommand::Cancel(id) => run(Work::Cancel(id)).map(|()| None),
        LaneCommand::Release => Ok(Some(Ending::Release)),
        LaneCommand::Stop => Ok(Some(Ending::Stop)),
    }
}

/// The next waiting command, or why there is none: `Err(None)` when the channel is empty and
/// `Err(Some(Ending::Stop))` when the router is gone, which counts as `Stop`.
///
/// # Errors
///
/// As described: no command is waiting, or the router is gone.
pub(super) fn try_command(
    commands: &mpsc::Receiver<LaneCommand>,
) -> Result<LaneCommand, Option<Ending>> {
    commands.try_recv().map_err(|why| match why {
        mpsc::TryRecvError::Empty => None,
        mpsc::TryRecvError::Disconnected => Some(Ending::Stop),
    })
}

/// One batch request to a lane: items of a single viewer batch, at most `MAX_BATCH_ITEMS`.
#[derive(Debug)]
pub(super) struct LaneRequest {
    /// The id the lane uses on its own wire; unique per lane.
    pub(super) lane_request_id: u32,
    /// The pictures, in viewer order.
    pub(super) items: Vec<BatchItem>,
}

/// An event from a lane thread to the router.
#[derive(Debug)]
pub(super) enum LaneEvent {
    /// A reply event for an item, with the PNG payload that goes with a done event.
    Item(StreamEvent, Option<Vec<u8>>),
    /// The lane request with this id was refused or failed as a whole.
    Error(u32, ErrorMsg),
    /// The connection was lost; the text says why.
    Lost(String),
    /// The lane released its connection and its thread is ending.
    Released,
}
