//! The coordinator's own batch lane: an in-process pipeline, with no connection.
//!
//! [`prepare_own`] starts a `Pipeline` on the coordinator's stream hub and prepares the thread
//! that turns the router's [`LaneCommand`]s into submitted batches and forwards every event of the pipeline to
//! the router unchanged. Whenever the pipeline's heartbeat total or row total grows the thread
//! also sends the `Progress` event a joined worker would send, so the router sees both kinds of
//! lane alike.
//!
//! The thread sleeps on one [`Wake`] that the router's commands and the pipeline's events both
//! raise. With nothing outstanding the sleep has no timer; with requests outstanding it ends at
//! the latest after [`HEARTBEAT_INTERVAL`], to look at the two heartbeat totals.
//!
//! The thread ends after `Release` or `Stop` (it cancels what is outstanding and waits a bounded
//! time for the `BATCH_DONE`s) or when the pipeline ends by itself. Deciding when an idle own lane
//! is released belongs to the manager.

use super::lane::{
    Ending, LaneCommand, LaneEvent, LaneKind, LaneRequest, LaneSink, LaneSpec, PendingLane, Work,
    apply_command, try_command,
};
use crate::{
    blocks::wake::{Wake, WakingSender},
    coordinator::LaneKey,
    serve::{BatchPipeline, Pipeline, PipelineEnv, QueuedBatch, stream_hub::BatchSetup},
    stream_emit::HEARTBEAT_INTERVAL,
};
use pleochroma_net::messages::{BatchDone, BatchRenderRequest, BatchReply, Progress, StreamEvent};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// The longest wait for the outstanding `BATCH_DONE`s after `Release` (a `Stop` does not wait).
const CANCEL_BOUND: Duration = Duration::from_secs(10);

/// Prepares the own lane: an in-process `Pipeline` on a copy of `env` and on `setup` (the
/// coordinator's stream hub). Its window is `setup.credits_for_new_connection()` at start. The
/// manager starts the lane's thread, so a refused thread is the manager's to retry; the
/// pipeline of a lane that never ran is dropped with its body.
pub(super) fn prepare_own(
    env: &PipelineEnv,
    setup: &Arc<BatchSetup>,
    max_pixels: u32,
    sink: Arc<dyn LaneSink>,
) -> PendingLane {
    let window = setup.credits_for_new_connection();
    let wake = Arc::new(Wake::default());
    let pipeline = Pipeline::start_waking(
        PipelineEnv {
            gpu: Arc::clone(&env.gpu),
            threads: env.threads,
            compute_mode: env.compute_mode,
        },
        setup,
        window,
        &wake,
    );
    let (cmd, commands) = mpsc::channel();
    let cmd = WakingSender::waking(cmd, Arc::clone(&wake));
    let lane = OwnLane {
        pipeline: Box::new(pipeline),
        key: LaneKey::Own,
        sink,
        commands,
        flags: BTreeMap::new(),
        last_request_id: 0,
        last_total: 0,
        last_rows: 0,
        cancel_bound: CANCEL_BOUND,
        wake,
    };
    PendingLane {
        key: LaneKey::Own,
        spec: LaneSpec {
            kind: LaneKind::Own,
            window,
            max_pixels,
            cmd,
        },
        body: Box::new(move || lane.run()),
    }
}

/// The own lane thread's state.
struct OwnLane {
    /// What the lane drives: the real pipeline, or a probe in a test (the seam that lets a test
    /// count the lane's looks at its pipeline).
    pipeline: Box<dyn BatchPipeline>,
    key: LaneKey,
    sink: Arc<dyn LaneSink>,
    commands: mpsc::Receiver<LaneCommand>,
    /// The cancel flag of every lane request without a `BATCH_DONE` yet.
    flags: BTreeMap<u32, Arc<AtomicBool>>,
    /// The id of the latest lane request, for the heartbeat; 0 before the first.
    last_request_id: u32,
    /// The highest heartbeat sample total reported so far.
    last_total: u32,
    /// The highest heartbeat row total reported so far.
    last_rows: u64,
    /// The longest wait for the outstanding `BATCH_DONE`s after `Release`.
    cancel_bound: Duration,
    /// What the thread sleeps on; raised by the command sender and the pipeline.
    wake: Arc<Wake>,
}

impl OwnLane {
    /// The thread body: serve until `Release`/`Stop` or a broken pipeline, then report the last
    /// event.
    fn run(mut self) {
        let ending = self.serve();
        let Self {
            pipeline,
            key,
            sink,
            ..
        } = self;
        match ending {
            Ok(joinable) => {
                pipeline.shutdown(joinable);
                sink.on_lane_event(&key, LaneEvent::Released);
            }
            Err(why) => {
                pipeline.shutdown(false);
                sink.on_lane_event(&key, LaneEvent::Lost(why));
            }
        }
    }

    /// Runs until told to end; `Ok(true)` when the pipeline is idle and safe to join.
    ///
    /// Each turn runs the waiting commands and forwards one pipeline event, so neither side
    /// can shut the other out; with no event ready the thread sleeps until one of them raises
    /// its wake.
    fn serve(&mut self) -> Result<bool, String> {
        loop {
            // Read before the looks: what arrives after them ends the sleep below.
            let seen = self.wake.generation();
            match self.drain_commands()? {
                Some(Ending::Release) => return self.wind_down(),
                Some(Ending::Stop) => return Ok(self.stop_now()),
                None => {}
            }
            if !self.pump()? {
                let heartbeat = (!self.flags.is_empty()).then_some(HEARTBEAT_INTERVAL);
                self.wake.wait(seen, heartbeat);
            }
        }
    }

    /// Cancels everything outstanding and ends without waiting for the answers; `true` when
    /// nothing was outstanding, so the pipeline's threads can be joined.
    fn stop_now(&self) -> bool {
        for flag in self.flags.values() {
            flag.store(true, Ordering::Relaxed);
        }
        self.pipeline.flags_raised();
        self.flags.is_empty()
    }

    /// Runs every waiting command; the ending a `Release`, a `Stop` or a gone router says, if
    /// any.
    fn drain_commands(&mut self) -> Result<Option<Ending>, String> {
        loop {
            let command = match try_command(&self.commands) {
                Ok(command) => command,
                Err(ending) => return Ok(ending),
            };
            if let Some(ending) = self.apply(command)? {
                return Ok(Some(ending));
            }
        }
    }

    /// Runs one command.
    fn apply(&mut self, command: LaneCommand) -> Result<Option<Ending>, String> {
        apply_command(command, &mut |work| {
            match work {
                Work::Send(request) => self.submit(request),
                Work::Cancel(id) => {
                    if let Some(flag) = self.flags.get(&id) {
                        flag.store(true, Ordering::Relaxed);
                        self.pipeline.flags_raised();
                    }
                }
            }
            Ok(())
        })
    }

    fn submit(&mut self, request: LaneRequest) {
        let LaneRequest {
            lane_request_id,
            items,
        } = request;
        let cancel = Arc::new(AtomicBool::new(false));
        self.flags.insert(lane_request_id, Arc::clone(&cancel));
        self.last_request_id = lane_request_id;
        self.pipeline.submit(QueuedBatch {
            request: BatchRenderRequest {
                request_id: lane_request_id,
                reply: BatchReply::FinalPng,
                items,
            },
            cancel,
        });
    }

    /// Forwards one pipeline event if one is ready (`true`), then reports a grown heartbeat
    /// total of samples or rows. Never waits.
    fn pump(&mut self) -> Result<bool, String> {
        let forwarded = match self.pipeline.recv_timeout(Duration::ZERO) {
            Ok(outgoing) => {
                self.forward(outgoing);
                true
            }
            Err(mpsc::RecvTimeoutError::Timeout) => false,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err("the own lane's pipeline ended unexpectedly".to_owned());
            }
        };
        let total = self.pipeline.heartbeat_total();
        let rows = self.pipeline.heartbeat_rows();
        if total > self.last_total || rows > self.last_rows {
            self.last_total = self.last_total.max(total);
            self.last_rows = self.last_rows.max(rows);
            let heartbeat = StreamEvent::Progress(Progress {
                request_id: self.last_request_id,
                samples_done: self.last_total,
                rows_done: self.last_rows,
            });
            self.sink
                .on_lane_event(&self.key, LaneEvent::Item(heartbeat, None));
        }
        Ok(forwarded)
    }

    /// Passes one pipeline event on; a `BATCH_DONE` also drops its request's cancel flag.
    fn forward(&mut self, (event, payload): (StreamEvent, Option<Vec<u8>>)) {
        if let StreamEvent::BatchDone(BatchDone { request_id, .. }) = &event {
            self.flags.remove(request_id);
        }
        self.sink
            .on_lane_event(&self.key, LaneEvent::Item(event, payload));
    }

    /// Cancels everything outstanding and waits up to [`CANCEL_BOUND`] for the `BATCH_DONE`s;
    /// `Ok(true)` when they all arrived, so the pipeline's threads can be joined. A `Stop` or a
    /// gone router ends the wait at once.
    fn wind_down(&mut self) -> Result<bool, String> {
        for flag in self.flags.values() {
            flag.store(true, Ordering::Relaxed);
        }
        self.pipeline.flags_raised();
        let deadline = Instant::now() + self.cancel_bound;
        while !self.flags.is_empty() {
            let seen = self.wake.generation();
            let left = deadline.saturating_duration_since(Instant::now());
            if self.stop_came() || left.is_zero() {
                return Ok(false);
            }
            if !self.pump()? {
                self.wake.wait(seen, Some(left.min(HEARTBEAT_INTERVAL)));
            }
        }
        Ok(true)
    }

    /// Whether a `Stop` is waiting or the router is gone. Other commands are dropped: all
    /// that is outstanding is cancelled already.
    fn stop_came(&self) -> bool {
        loop {
            match try_command(&self.commands) {
                Ok(LaneCommand::Stop) => return true,
                Ok(_) => {}
                Err(ending) => return ending.is_some(),
            }
        }
    }
}

#[cfg(test)]
mod tests;
