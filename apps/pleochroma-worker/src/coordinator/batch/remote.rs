//! The batch lane of a joined computer: one thread over one held connection.
//!
//! [`prepare_remote`] checks one idle connection of a machine out of the registry and prepares
//! the lane whose thread owns it (TLS state is never shared). The thread writes the router's lane
//! requests, reads the worker's stream events and forwards each one to the router unchanged.
//!
//! # Deadlines
//!
//! - `first_event`: the first event after a request went to an idle lane.
//! - `liveness`: silence while uncancelled requests are outstanding (the worker heartbeats). It
//!   also bounds one event once its first byte arrived: the event and its payload must be in
//!   within `liveness` plus the time a slow link of `bound::FLOOR_BYTES_PER_SEC` needs for the
//!   bytes, so a worker that drips an event cannot hold the lane thread.
//! - `cancel_wait`: the `BATCH_DONE` of a request that was cancelled.
//! - `PROGRESS_STALL`: no item event, no growing heartbeat total and no growing heartbeat row
//!   count (`Progress::rows_done`, the rows a long CPU item has finished so far), once a
//!   heartbeat was seen. The rule is `StallClock`'s.
//!
//! A missed deadline, an I/O error or a bad event discards the connection and ends the lane with
//! `LaneEvent::Lost`. `Release` cancels what is outstanding, waits for the answers under
//! `cancel_wait` and gives the connection back; `Stop` ends at once and discards the connection.
//! Both end the lane with `LaneEvent::Released`.

mod bound;
mod poll;
mod watch;

use super::lane::{
    Ending, LaneCommand, LaneEvent, LaneKind, LaneRequest, LaneSink, LaneSpec, PendingLane, Work,
    apply_command, try_command,
};
use crate::{
    coordinator::{
        LaneKey, LaneTimeouts, Registry, WorkerHandle,
        lanes::{PROGRESS_STALL, WRITE_TIMEOUT},
    },
    stream_emit::TimeoutCache,
};
use pleochroma_net::messages::{
    BatchRenderRequest, BatchReply, Cancel, ClientMessage, StreamEvent, ZoningPayload,
};
use poll::{ConnIo, Polled, poll_event};
use std::{
    io::Write,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use watch::{Outstanding, Watch};

/// How long one socket poll waits for the first byte of an event.
const POLL_WAIT: Duration = Duration::from_millis(20);

/// Checks out one idle connection of machine `key` (a joined worker with `batch_credits > 0`)
/// and prepares its lane; `None` when no such connection is idle right now. The manager books
/// the lane and then starts the thread (see [`PendingLane`]).
pub(super) fn prepare_remote(
    registry: &Arc<Registry>,
    key: &LaneKey,
    timeouts: LaneTimeouts,
    sink: Arc<dyn LaneSink>,
) -> Option<PendingLane> {
    let handle = Registry::checkout(registry, |w| key.is_worker(w) && w.batch_credits > 0)?;
    let window = handle.info().batch_credits;
    let max_pixels = handle.info().capability.max_pixels;
    let (cmd, commands) = mpsc::channel();
    let now = Instant::now();
    let lane = RemoteLane {
        handle,
        key: key.clone(),
        timeouts,
        sink,
        commands,
        cache: TimeoutCache::default(),
        outstanding: Outstanding::new(),
        watch: Watch::new(timeouts, PROGRESS_STALL, now),
    };
    Some(PendingLane {
        key: key.clone(),
        spec: LaneSpec {
            kind: LaneKind::Remote,
            window,
            max_pixels,
            cmd: cmd.into(),
        },
        body: Box::new(move || lane.run()),
    })
}

/// How a lane that did not break ended: by a `Release` or by a `Stop`.
type Served = Result<Ending, String>;

/// How long one socket poll waits for the first byte of an event while nothing is outstanding:
/// only a command can give the lane work then, so it looks at its channel less often.
const IDLE_POLL_WAIT: Duration = Duration::from_millis(100);

/// The socket poll wait: [`POLL_WAIT`] while requests are outstanding, [`IDLE_POLL_WAIT`] when
/// the lane holds none.
const fn poll_wait(nothing_outstanding: bool) -> Duration {
    if nothing_outstanding {
        IDLE_POLL_WAIT
    } else {
        POLL_WAIT
    }
}

/// The lane thread's state.
struct RemoteLane {
    handle: WorkerHandle,
    key: LaneKey,
    timeouts: LaneTimeouts,
    sink: Arc<dyn LaneSink>,
    commands: mpsc::Receiver<LaneCommand>,
    cache: TimeoutCache,
    /// The lane requests without a `BATCH_DONE` yet, each with the time its `CANCEL` went out.
    outstanding: Outstanding,
    /// Every deadline decision of the lane (see `watch`).
    watch: Watch,
}

impl RemoteLane {
    /// The thread body: serve until `Release`/`Stop` or a break, then report the last event.
    fn run(mut self) {
        let ending = self.serve();
        let Self {
            handle, key, sink, ..
        } = self;
        match ending {
            Ok(Ending::Release) => {
                drop(handle);
                sink.on_lane_event(&key, LaneEvent::Released);
            }
            Ok(Ending::Stop) => {
                // End at once: a connection with requests in flight is not given back.
                handle.discard("the router stopped the lane");
                sink.on_lane_event(&key, LaneEvent::Released);
            }
            Err(why) => {
                handle.discard(&why);
                sink.on_lane_event(&key, LaneEvent::Lost(why));
            }
        }
    }

    fn serve(&mut self) -> Served {
        self.apply_poll_timeout()?;
        loop {
            match self.drain_commands()? {
                Some(Ending::Stop) => return Ok(Ending::Stop),
                Some(Ending::Release) => {
                    self.wind_down()?;
                    return Ok(Ending::Release);
                }
                None => {}
            }
            if let Some(polled) = self.poll()? {
                self.on_polled(polled)?;
            }
            self.check_deadlines(Instant::now())?;
        }
    }

    /// Sets the poll read timeout (and with it the write timeout) before the first write.
    fn apply_poll_timeout(&mut self) -> Result<(), String> {
        let mut io = ConnIo::new(self.handle.stream(), WRITE_TIMEOUT);
        self.cache
            .apply(&mut io, Some(POLL_WAIT))
            .map_err(|e| format!("the socket timeouts could not be set: {e}"))
    }

    fn poll(&mut self) -> Result<Option<Polled>, String> {
        let wait = poll_wait(self.outstanding.is_empty());
        let mut io = ConnIo::new(self.handle.stream(), WRITE_TIMEOUT);
        poll_event(
            &mut io,
            &mut self.cache,
            (wait, self.timeouts.liveness),
            Instant::now,
        )
    }

    /// Runs every waiting command; the ending a `Release`, a `Stop` or a gone router says, if
    /// any.
    fn drain_commands(&mut self) -> Result<Option<Ending>, String> {
        loop {
            let command = match try_command(&self.commands) {
                Ok(command) => command,
                Err(ending) => return Ok(ending),
            };
            let ending = apply_command(command, &mut |work| match work {
                Work::Send(request) => self.send(request),
                Work::Cancel(id) => self.cancel(id),
            })?;
            if ending.is_some() {
                return Ok(ending);
            }
        }
    }

    /// Writes the zones (when any item is zoned) and the batch request.
    fn send(&mut self, request: LaneRequest) -> Result<(), String> {
        let LaneRequest {
            lane_request_id,
            items,
        } = request;
        if let Some(zones) = ZoningPayload::for_batch(lane_request_id, &items) {
            self.write(&ClientMessage::ZoningPayload(Box::new(zones)))?;
        }
        self.write(&ClientMessage::BatchRenderRequest(Box::new(
            BatchRenderRequest {
                request_id: lane_request_id,
                reply: BatchReply::FinalPng,
                items,
            },
        )))?;
        self.watch.sent(self.outstanding.is_empty(), Instant::now());
        self.outstanding.insert(lane_request_id, None);
        Ok(())
    }

    /// Sends `CANCEL` for an outstanding request that has none yet.
    fn cancel(&mut self, id: u32) -> Result<(), String> {
        if self.outstanding.get(&id) != Some(&None) {
            return Ok(());
        }
        self.write(&ClientMessage::Cancel(Cancel { request_id: id }))?;
        self.outstanding.insert(id, Some(Instant::now()));
        Ok(())
    }

    fn write(&mut self, message: &ClientMessage) -> Result<(), String> {
        let mut io = ConnIo::new(self.handle.stream(), WRITE_TIMEOUT);
        pleochroma_net::messages::write_message(&mut io, message)
            .map_err(|e| format!("writing to the worker failed: {e}"))?;
        io.flush()
            .map_err(|e| format!("writing to the worker failed: {e}"))
    }

    /// Cancels everything outstanding and waits (under `cancel_wait`) for its `BATCH_DONE`s.
    fn wind_down(&mut self) -> Result<(), String> {
        let open: Vec<u32> = self.outstanding.keys().copied().collect();
        for id in open {
            self.cancel(id)?;
        }
        while !self.outstanding.is_empty() {
            if let Some(polled) = self.poll()? {
                self.on_polled(polled)?;
            }
            self.check_deadlines(Instant::now())?;
        }
        Ok(())
    }

    /// Forwards one event of the worker to the router.
    fn on_polled(&mut self, (event, payload): Polled) -> Result<(), String> {
        self.watch.on_event(&event, Instant::now());
        match event {
            StreamEvent::Progress(_)
            | StreamEvent::BatchItemProgress(_)
            | StreamEvent::BatchItemDone(_)
            | StreamEvent::BatchItemFailed(_) => {}
            StreamEvent::BatchDone(done) => {
                self.outstanding.remove(&done.request_id);
            }
            StreamEvent::Error(error) => return self.on_error(error),
            // Proof of life only: the worker is alive but has nothing to report.
            StreamEvent::Preparing(_)
            | StreamEvent::Pong { .. }
            | StreamEvent::CapabilityChanged { .. } => return Ok(()),
            _ => return Err("the worker sent an event no batch lane can use".to_owned()),
        }
        self.sink
            .on_lane_event(&self.key, LaneEvent::Item(event, payload));
        Ok(())
    }

    /// An error of one lane request ends that request; one without an id breaks the lane.
    fn on_error(&mut self, error: pleochroma_net::messages::ErrorMsg) -> Result<(), String> {
        let Some(id) = error.request_id else {
            return Err(format!(
                "the worker reported error {}: {}",
                error.code, error.message
            ));
        };
        self.outstanding.remove(&id);
        self.sink
            .on_lane_event(&self.key, LaneEvent::Error(id, error));
        Ok(())
    }

    /// Fails the lane when a cancelled request was not answered in `cancel_wait`, or, while
    /// uncancelled requests are outstanding, when the worker was silent too long or its progress
    /// stood still.
    fn check_deadlines(&self, now: Instant) -> Result<(), String> {
        self.watch.check(&self.outstanding, now)
    }
}

#[cfg(test)]
mod lane_tests;
