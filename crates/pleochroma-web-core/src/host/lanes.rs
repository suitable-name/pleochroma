//! The page's job lanes: the page-side executor of the lane rules in [`crate::jobs`].
//!
//! One [`Lanes`] belongs to each [`WorkerPool`]: it holds one [`LaneState`] per
//! [`Lane`], each with its queue of [`Pending`] jobs and whether its running job can
//! stop early with a partial answer. Every decision (which job runs, waits, is replaced or
//! refused) is [`crate::jobs`]'s; this module only posts admitted jobs to the lane's
//! Worker and answers each caller's oneshot channel.

use std::{future::Future, rc::Rc};

use futures_channel::oneshot;

use super::{SolveProgress, WorkerPool, port};
use crate::{
    jobs::{Ended, JobKey, Lane, LaneQueue, Push, Start, Ticket},
    solve::{SolveRequest, SolveResponse},
    solve_error::SolveError,
};

/// One job submitted to a job lane ([`Lane`]).
pub struct Job {
    /// The job's key: its lane, its share and its identity.
    pub key: JobKey,
    /// The native-TOML design, or `String::new()` for jobs that carry their own inputs
    /// (metrics, tilt, colors, rough jobs).
    pub design_toml: String,
    /// What the Worker is asked to do.
    pub request: SolveRequest,
    /// Where the job's progress reports go, when it reports them.
    pub progress: Option<Rc<dyn Fn(SolveProgress)>>,
}

/// What a job's caller waits on.
type Reply = Result<SolveResponse, SolveError>;

/// A queued job and the channel its caller waits on.
struct Pending {
    job: Job,
    reply: oneshot::Sender<Reply>,
}

/// One lane's queue and whether its running job can stop early with a partial answer.
#[derive(Default)]
struct LaneState {
    queue: LaneQueue<Pending>,
    graceful: bool,
}

/// The three job lanes of a [`WorkerPool`].
#[derive(Default)]
pub(super) struct Lanes {
    analysis: LaneState,
    figures: LaneState,
    planner: LaneState,
}

impl Lanes {
    /// The state of `lane`.
    const fn state(&mut self, lane: Lane) -> &mut LaneState {
        match lane {
            Lane::Analysis => &mut self.analysis,
            Lane::Figures => &mut self.figures,
            Lane::Planner => &mut self.planner,
        }
    }
}

impl WorkerPool {
    /// Submits `job` to its key's lane and returns the future of its answer.
    ///
    /// The lane rules are in [`crate::jobs`]. A newer job with the same key replaces its
    /// waiting twin (which resolves `Err(SolveError::Superseded)`) and stops its running
    /// twin, whose answer is dropped as `Err(SolveError::Superseded)`. A running job that
    /// can stop early (its request supports a graceful cancel) is asked to stop at once.
    /// A dropped reply channel also reads `Err(SolveError::Superseded)`.
    ///
    /// # Errors
    ///
    /// `Err(holder)` when `job` is a holding job and `holder` runs or waits on the lane;
    /// the job is not queued.
    pub fn submit_job(
        &self,
        job: Job,
    ) -> Result<impl Future<Output = Result<SolveResponse, SolveError>> + use<>, JobKey> {
        let key = job.key;
        let lane = key.lane();
        let (sender, receiver) = oneshot::channel();
        let (push, graceful) = {
            let mut lanes = self.lanes.borrow_mut();
            let state = lanes.state(lane);
            let graceful = state.graceful;
            let push = state.queue.push(key, Pending { job, reply: sender });
            (push, graceful)
        };
        let (replaced, stop_running) = match push {
            Push::Refused { holder, .. } => return Err(holder),
            Push::Admitted {
                replaced,
                stop_running,
                ..
            } => (replaced, stop_running),
        };
        for pending in replaced {
            let _ = pending.reply.send(Err(SolveError::Superseded));
        }
        if stop_running && graceful {
            self.request_stop(lane, true);
        }
        self.pump(lane);
        Ok(async move { receiver.await.unwrap_or(Err(SolveError::Superseded)) })
    }

    /// The user's Cancel for `key`: waiting jobs with this key are dropped with
    /// `Err(SolveError::Cancelled)`. A running job with this key is asked to stop:
    /// gracefully (its own partial or cancelled answer reaches its caller) when its
    /// request supports a graceful cancel, else with a hard cancel that replaces the
    /// Worker and ends it with `Err(SolveError::Cancelled)`.
    pub fn cancel_job(&self, key: JobKey) {
        let lane = key.lane();
        let (cancelled, graceful) = {
            let mut lanes = self.lanes.borrow_mut();
            let state = lanes.state(lane);
            let cancelled = state.queue.cancel(key);
            (cancelled, state.graceful)
        };
        for pending in cancelled.dropped {
            let _ = pending.reply.send(Err(SolveError::Cancelled));
        }
        if cancelled.stop_running {
            self.request_stop(lane, graceful);
        }
    }

    /// The key of the job running on `lane`, if any.
    #[must_use]
    pub fn job_running(&self, lane: Lane) -> Option<JobKey> {
        self.lanes.borrow_mut().state(lane).queue.running()
    }

    /// The key of the holding job running or waiting on `lane`, if any.
    #[must_use]
    pub fn job_holder(&self, lane: Lane) -> Option<JobKey> {
        self.lanes.borrow_mut().state(lane).queue.holder()
    }

    /// Asks the lane's running job to stop: gracefully (an early answer) or hard (the
    /// Worker is replaced and the job's future ends `Cancelled`).
    fn request_stop(&self, lane: Lane, graceful: bool) {
        let Ok(client) = self.lane_client(lane) else {
            return;
        };
        let result = if graceful {
            client.request_cancel()
        } else {
            client.cancel()
        };
        if let Err(error) = result {
            let text = format!("could not stop the running job: {error}");
            port::warn(&text);
        }
    }

    /// Starts the lane's next waiting job when the lane is idle.
    fn pump(&self, lane: Lane) {
        loop {
            let start = self.lanes.borrow_mut().state(lane).queue.start_next();
            let Some(Start {
                ticket,
                job: Pending { job, reply },
                ..
            }) = start
            else {
                return;
            };
            let Job {
                design_toml,
                request,
                progress,
                ..
            } = job;
            let client = match self.lane_client(lane) {
                Ok(client) => client,
                Err(error) => {
                    let ended = self.lanes.borrow_mut().state(lane).queue.finish(ticket);
                    let result = match ended {
                        Ended::Answer => Err(SolveError::Failed(error)),
                        Ended::Dropped => Err(SolveError::Superseded),
                    };
                    let _ = reply.send(result);
                    continue;
                }
            };
            // Remember whether this job can stop early with a partial answer; a newer
            // same-key job or the user's Cancel reads this before asking it to stop.
            let graceful = request.supports_graceful_cancel();
            self.lanes.borrow_mut().state(lane).graceful = graceful;
            if let Some(progress) = progress {
                let call = client.solve_with_progress(design_toml, request, move |p| progress(p));
                self.run_job(lane, ticket, reply, call);
            } else {
                let call = client.solve(design_toml, request);
                self.run_job(lane, ticket, reply, call);
            }
            return;
        }
    }

    /// Spawns the running job's future: awaits the Worker's answer, ends the ticket in
    /// the lane, answers the caller, and pumps the lane again.
    fn run_job<F>(&self, lane: Lane, ticket: Ticket, reply: oneshot::Sender<Reply>, call: F)
    where
        F: Future<Output = Result<SolveResponse, SolveError>> + 'static,
    {
        let pool = self.clone();
        port::spawn_local(async move {
            let answer = call.await;
            let ended = pool.lanes.borrow_mut().state(lane).queue.finish(ticket);
            let result = match ended {
                Ended::Answer => answer,
                Ended::Dropped => Err(SolveError::Superseded),
            };
            let _ = reply.send(result);
            pool.pump(lane);
        });
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
