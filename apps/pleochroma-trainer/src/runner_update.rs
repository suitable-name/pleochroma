//! The update thread: imitation updates train while the next rollout collects.
//!
//! A long-lived thread owns the Burn trainer (it builds the trainer itself, so no Burn object
//! ever crosses a thread boundary except the pure-Rust twin it exports). The runner talks to it
//! through two `mpsc` channels: requests go in, replies come out in the order the requests that
//! reply were sent. At most one update is in flight.
//!
//! # The schedule, and why it is deterministic
//!
//! Iteration `i` of an imitation run is: rollout `i`, then the wait point, then the start of
//! update `i`. Update `i` trains on a **snapshot** of the aggregate taken at the end of rollout
//! `i` ([`OwnedImitationBatch`]). Rollout `i + 1` computes with its existing model while the
//! update owns a read lease. Before committing labels, it waits for the lease to be released and
//! parks the result for the original installation boundary.
//!
//! - **Wait point.** At the end of rollout `i` the runner waits for update `i - 1` (which had the
//!   whole rollout to finish), installs its twin as `net`, refreshes the rollout copy of the
//!   model from it and only then starts update `i`.
//! - **Rollout weights.** Rollout `i + 1` therefore acts with the weights of update `i - 1`: one
//!   update stale, which is fine for imitation (`DAgger` trains on labels of states the older
//!   policy visited anyway). It never sees a partly finished update.
//! - **Iteration 0** has nothing to wait for: rollout 0 acts with the initial weights, update 0
//!   starts at its end and trains during rollout 1, which still acts with the initial weights;
//!   update 1 starts at the end of rollout 1, after update 0 was installed.
//! - **Other readers** (validation, checkpoints, setters) call
//!   [`TrainingRunner::sync_update`], which waits for the update in flight and installs it into
//!   `net`. That does **not** touch the rollout copy of the model, which is refreshed only at the
//!   wait point above. So *when* somebody syncs (a GUI click, a validation) changes nothing the
//!   rollouts see: the sequence of weights and rollouts is fixed by the iteration index alone.
//! - **PPO** is on-policy: its rollout must use the freshly updated weights. It sends its update
//!   to the same thread and waits for it at once, so there is one code path and the result is
//!   the serial one.
//!
//! Both threads use one Burn device: the update thread's trainer and the rollout trainer the
//! runner keeps for the batched forward target the same default device. Burn's compute clients
//! are thread-safe handles to one server per device, which the code cannot show by reading alone.

use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use pleochroma_ai::{
    model::{GemstoneSetAttentionNetwork, ModelTier},
    training::{
        BurnTrainer, ImitationConfig, ImitationMetrics, PpoConfig, TrainError, TrainingMetrics,
    },
};

#[cfg(test)]
use super::imitation::LabelledStates;
use super::{DeviceChoice, RunnerError, TrainingRunner, build_trainer};

#[path = "runner_update_snapshot.rs"]
mod snapshot;
pub(super) use snapshot::{OwnedImitationBatch, OwnedPpoBatch};

/// One update to run.
pub(super) enum UpdateJob {
    /// A few epochs over a snapshot of the labelled aggregate.
    Imitation {
        batch: OwnedImitationBatch,
        config: ImitationConfig,
    },
    /// The PPO epochs over one rollout.
    Ppo(OwnedPpoBatch),
}

/// What a finished update hands back.
#[derive(Debug)]
pub(super) struct UpdateDone {
    /// The iteration whose rollout the update trained on.
    pub(super) iteration: usize,
    pub(super) adam_before: u64,
    pub(super) adam_after: u64,
    /// Wall-clock seconds of the update on the update thread (training and export).
    pub(super) secs: f32,
    /// Host time exporting the updated weights to the inference twin.
    pub(super) export_secs: f32,
    /// PPO metrics (default for an imitation update).
    pub(super) train: TrainingMetrics,
    /// Imitation metrics (`None` for a PPO update).
    pub(super) imitation: Option<ImitationMetrics>,
    /// The exported twin; `None` when the update took no optimizer step (an empty aggregate),
    /// so the weights are unchanged.
    pub(super) net: Option<GemstoneSetAttentionNetwork>,
}

/// An installed update whose figures the next [`super::IterationReport`] carries.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct InstalledUpdate {
    pub(super) iteration: usize,
    pub(super) secs: f32,
    pub(super) export_secs: f32,
    pub(super) train: TrainingMetrics,
    pub(super) imitation: Option<ImitationMetrics>,
}

/// Everything the update thread needs to build a trainer.
pub(super) struct BuildArgs {
    pub(super) ppo: PpoConfig,
    pub(super) tier: ModelTier,
    pub(super) max_tiers: usize,
    pub(super) device: DeviceChoice,
    pub(super) seed: u64,
    /// The weights the new trainer starts from.
    pub(super) net: GemstoneSetAttentionNetwork,
}

/// What building a trainer reports.
#[derive(Debug)]
pub(super) struct Built {
    /// Backend label of the trainer (WGPU, CUDA, or CPU).
    pub(super) label: &'static str,
    /// A GPU fallback warning, if any.
    pub(super) warning: Option<String>,
}

enum Request {
    Update {
        iteration: usize,
        job: UpdateJob,
    },
    #[cfg(any(feature = "gui", test))]
    LoadWeights(Box<GemstoneSetAttentionNetwork>),
    #[cfg(any(feature = "gui", test))]
    SetPpoConfig(Box<PpoConfig>),
    SaveTrainingState(PathBuf),
    RestoreTrainingState(PathBuf),
    /// Builds a replacement trainer and holds it until [`Request::Commit`] or
    /// [`Request::Discard`]; the current trainer keeps serving meanwhile.
    #[cfg(any(feature = "gui", test))]
    Stage(Box<BuildArgs>),
    #[cfg(any(feature = "gui", test))]
    Commit,
    #[cfg(any(feature = "gui", test))]
    Discard,
    /// The trainer's optimizer-step counter (tests compare resumed runs with it).
    #[cfg(test)]
    UpdateCount,
    ExportWeights,
    RecoveryConfig,
}

enum Reply {
    Built(Result<Built, TrainError>),
    Done(Box<Result<UpdateDone, TrainError>>),
    Ack(Result<(), TrainError>),
    #[cfg(test)]
    Count(u64),
    Weights(Box<Result<GemstoneSetAttentionNetwork, TrainError>>),
    RecoveryConfig(PpoConfig, bool),
}

const fn stopped() -> RunnerError {
    RunnerError::UpdaterUnavailable("the update thread stopped unexpectedly")
}

const fn out_of_step() -> RunnerError {
    RunnerError::UpdaterUnavailable("the update thread answered out of order")
}

/// `build_trainer` reports only `TrainError`s; anything else is folded into one.
fn into_train_error(error: RunnerError) -> TrainError {
    match error {
        RunnerError::Train(error) => error,
        other => TrainError::InvalidConfig(other.to_string()),
    }
}

/// A trainer on the requested device, loaded with `args.net`.
fn build(args: &BuildArgs) -> Result<(BurnTrainer, Built), TrainError> {
    let (mut trainer, label, warning) =
        build_trainer(&args.ppo, args.tier, args.max_tiers, args.device, args.seed)
            .map_err(into_train_error)?;
    trainer.load_weights(&args.net)?;
    Ok((trainer, Built { label, warning }))
}

/// Runs one update on `trainer` and exports the twin.
fn run_update(
    trainer: &mut BurnTrainer,
    iteration: usize,
    job: UpdateJob,
) -> Result<UpdateDone, TrainError> {
    let started = Instant::now();
    let adam_before = trainer.update_count();
    let (train, imitation) = match job {
        UpdateJob::Imitation { batch, config } => (
            TrainingMetrics::default(),
            Some(trainer.train_imitation_replay(
                &batch.rows,
                batch.selection.as_deref(),
                &config,
            )?),
        ),
        UpdateJob::Ppo(batch) => (trainer.train_rollout_epochs(&batch.as_batch())?, None),
    };
    let adam_after = trainer.update_count();
    let applied = imitation.map_or(train.applied_minibatches, |metrics| metrics.updates);
    let delta = adam_after.checked_sub(adam_before);
    if delta != u64::try_from(applied).ok() {
        return Err(TrainError::InvalidConfig(
            "reported update does not match the Adam counter".into(),
        ));
    }
    let stepped = applied > 0;
    let export_started = Instant::now();
    let net = if stepped {
        Some(trainer.model.export_to_set_attention()?)
    } else {
        None
    };
    let export_secs = if stepped {
        export_started.elapsed().as_secs_f32()
    } else {
        0.0
    };
    Ok(UpdateDone {
        iteration,
        adam_before,
        adam_after,
        secs: started.elapsed().as_secs_f32(),
        export_secs,
        train,
        imitation,
        net,
    })
}

/// The body of the update thread: builds the first trainer, then serves requests until the
/// runner drops its sender (queued requests, an update in flight included, run to the end).
fn serve(requests: &Receiver<Request>, replies: &Sender<Reply>, first: &BuildArgs) {
    let mut trainer = match build(first) {
        Ok((trainer, built)) => {
            if replies.send(Reply::Built(Ok(built))).is_err() {
                return;
            }
            trainer
        }
        Err(error) => {
            let _ = replies.send(Reply::Built(Err(error)));
            return;
        }
    };
    #[cfg(any(feature = "gui", test))]
    let mut staged: Option<BurnTrainer> = None;
    while let Ok(request) = requests.recv() {
        let reply = match request {
            Request::Update { iteration, job } => Some(Reply::Done(Box::new(run_update(
                &mut trainer,
                iteration,
                job,
            )))),
            #[cfg(any(feature = "gui", test))]
            Request::LoadWeights(net) => Some(Reply::Ack(trainer.load_weights(&net))),
            #[cfg(any(feature = "gui", test))]
            Request::SetPpoConfig(config) => Some(Reply::Ack(trainer.set_config(*config))),
            Request::SaveTrainingState(directory) => {
                Some(Reply::Ack(trainer.save_training_state(&directory)))
            }
            Request::RestoreTrainingState(directory) => {
                Some(Reply::Ack(trainer.restore_training_state(&directory)))
            }
            #[cfg(any(feature = "gui", test))]
            Request::Stage(args) => Some(Reply::Built(build(&args).map(|(next, built)| {
                staged = Some(next);
                built
            }))),
            #[cfg(any(feature = "gui", test))]
            Request::Commit => Some(Reply::Ack(staged.take().map_or_else(
                || {
                    Err(TrainError::InvalidConfig(
                        "no staged trainer to install".into(),
                    ))
                },
                |next| {
                    trainer = next;
                    Ok(())
                },
            ))),
            #[cfg(any(feature = "gui", test))]
            Request::Discard => {
                staged = None;
                Some(Reply::Ack(Ok(())))
            }
            #[cfg(test)]
            Request::UpdateCount => Some(Reply::Count(trainer.update_count())),
            Request::ExportWeights => Some(Reply::Weights(Box::new(
                trainer.model.export_to_set_attention(),
            ))),
            Request::RecoveryConfig => Some(Reply::RecoveryConfig(
                trainer.config().clone(),
                trainer.has_ambiguous_decay_history(),
            )),
        };
        if let Some(reply) = reply
            && replies.send(reply).is_err()
        {
            return;
        }
    }
}

/// The runner's handle to the update thread.
pub(super) struct Updater {
    requests: Option<Sender<Request>>,
    replies: Receiver<Reply>,
    handle: Option<JoinHandle<()>>,
    /// The iteration of the update in flight.
    in_flight: Option<usize>,
    parked: Option<Result<UpdateDone, RunnerError>>,
    replay_wait: Duration,
}

impl Updater {
    /// Starts the thread, which builds its trainer from `first`, and waits for it.
    ///
    /// # Errors
    ///
    /// [`RunnerError::Train`] when the trainer cannot be built (for example an explicit GPU that
    /// does not start) or the thread cannot be spawned.
    pub(super) fn spawn(first: BuildArgs) -> Result<(Self, Built), RunnerError> {
        let (request_tx, request_rx) = mpsc::channel();
        let (reply_tx, reply_rx) = mpsc::channel();
        let handle = thread::Builder::new()
            .name("trainer-update".into())
            .spawn(move || serve(&request_rx, &reply_tx, &first))
            .map_err(|e| {
                RunnerError::Train(TrainError::Tensor(format!(
                    "cannot start the update thread: {e}"
                )))
            })?;
        let updater = Self {
            requests: Some(request_tx),
            replies: reply_rx,
            handle: Some(handle),
            in_flight: None,
            parked: None,
            replay_wait: Duration::ZERO,
        };
        let built = updater.recv_built()?;
        Ok((updater, built))
    }

    pub(super) const fn replay_wait(&self) -> Duration {
        self.replay_wait
    }

    /// The iteration of the update in flight, if any.
    pub(super) const fn in_flight(&self) -> Option<usize> {
        self.in_flight
    }

    fn send(&self, request: Request) -> Result<(), RunnerError> {
        self.requests
            .as_ref()
            .ok_or_else(stopped)?
            .send(request)
            .map_err(|_| stopped())
    }

    /// Calls that expect a reply of their own must not run while an update is in flight (its
    /// reply would come first).
    fn idle(&self) -> Result<(), RunnerError> {
        if self.in_flight.is_some() {
            return Err(RunnerError::Config(
                "internal error: the update thread is busy, sync before changing the trainer"
                    .into(),
            ));
        }
        Ok(())
    }

    fn recv_built(&self) -> Result<Built, RunnerError> {
        match self.replies.recv() {
            Ok(Reply::Built(built)) => built.map_err(RunnerError::Train),
            Ok(_) => Err(out_of_step()),
            Err(_) => Err(stopped()),
        }
    }

    /// Starts `job` as the update of `iteration`. Nothing may be in flight.
    ///
    /// # Errors
    ///
    /// [`RunnerError`] when an update is in flight or the thread is gone.
    pub(super) fn start(&mut self, iteration: usize, job: UpdateJob) -> Result<(), RunnerError> {
        self.idle()?;
        self.send(Request::Update { iteration, job })?;
        self.in_flight = Some(iteration);
        Ok(())
    }

    /// Waits for the update in flight; `None` when there is none. The update is consumed either
    /// way. After an error the thread's trainer is **not** rolled back: an imitation update
    /// applies its mini-batches one by one, so steps taken before the failure stay on it (and in
    /// its Adam moments), while the runner's `net` and rollout copy keep the weights before the
    /// update. The runner therefore marks itself failed until a recovery restore or a
    /// re-synchronisation reloads this trainer from `net` (see `TrainingRunner::needs_resync`).
    ///
    /// # Errors
    ///
    /// The update's own [`RunnerError`] (an update whose every labelled mini-batch diverged
    /// included), or one for a dead thread.
    pub(super) fn wait(&mut self) -> Result<Option<UpdateDone>, RunnerError> {
        if self.in_flight.take().is_none() {
            return Ok(None);
        }
        self.replay_wait = Duration::ZERO;
        self.parked
            .take()
            .unwrap_or_else(|| self.recv_update_done())
            .map(Some)
    }

    fn recv_update_done(&self) -> Result<UpdateDone, RunnerError> {
        match self.replies.recv() {
            Ok(Reply::Done(done)) => (*done).map_err(RunnerError::Train),
            Ok(_) => Err(out_of_step()),
            Err(_) => Err(stopped()),
        }
    }

    /// The worker drops the read lease before its reply, including error and unwind paths.
    /// Keep publication and errors at the normal iteration or drain boundary.
    fn finish_replay_read(&mut self, started: Instant) {
        if self.in_flight.is_some() && self.parked.is_none() {
            self.parked = Some(self.recv_update_done());
            self.replay_wait = started.elapsed();
        }
    }

    /// Replaces the weights of the trainer (the Adam moments start over).
    ///
    /// # Errors
    ///
    /// [`RunnerError::Train`] when the network does not fit the model; nothing changes then.
    #[cfg(any(feature = "gui", test))]
    pub(super) fn load_weights(&self, net: GemstoneSetAttentionNetwork) -> Result<(), RunnerError> {
        self.idle()?;
        self.send(Request::LoadWeights(Box::new(net)))?;
        match self.replies.recv() {
            Ok(Reply::Ack(result)) => result.map_err(RunnerError::Train),
            Ok(_) => Err(out_of_step()),
            Err(_) => Err(stopped()),
        }
    }

    /// Builds a replacement trainer on the thread without installing it; follow with
    /// [`Self::commit`] or [`Self::discard`].
    ///
    /// # Errors
    ///
    /// [`RunnerError::Train`] when the trainer cannot be built.
    #[cfg(any(feature = "gui", test))]
    pub(super) fn stage(&self, args: BuildArgs) -> Result<Built, RunnerError> {
        self.idle()?;
        self.send(Request::Stage(Box::new(args)))?;
        self.recv_built()
    }

    /// Installs the staged trainer and waits for acknowledgement.
    #[cfg(any(feature = "gui", test))]
    pub(super) fn commit(&self) -> Result<(), RunnerError> {
        self.state_request(Request::Commit)
    }

    /// Drops the staged trainer.
    #[cfg(any(feature = "gui", test))]
    pub(super) fn discard(&self) -> Result<(), RunnerError> {
        self.state_request(Request::Discard)
    }

    /// Hands an idle trainer a new PPO configuration and waits for its decision.
    #[cfg(any(feature = "gui", test))]
    pub(super) fn set_ppo_config(&self, config: PpoConfig) -> Result<(), RunnerError> {
        self.state_request(Request::SetPpoConfig(Box::new(config)))
    }

    /// Writes the update trainer after the caller has synchronized its last update.
    pub(super) fn save_training_state(&self, directory: &Path) -> Result<(), RunnerError> {
        self.state_request(Request::SaveTrainingState(directory.to_owned()))
    }

    /// Restores Adam and weights together on the already selected training device.
    pub(super) fn restore_training_state(&self, directory: &Path) -> Result<(), RunnerError> {
        self.state_request(Request::RestoreTrainingState(directory.to_owned()))
    }

    /// The trainer's optimizer-step counter (the learning-rate schedule position).
    #[cfg(test)]
    pub(super) fn update_count(&self) -> Result<u64, RunnerError> {
        self.idle()?;
        self.send(Request::UpdateCount)?;
        match self.replies.recv() {
            Ok(Reply::Count(updates)) => Ok(updates),
            Ok(_) => Err(out_of_step()),
            Err(_) => Err(stopped()),
        }
    }

    /// The trainer's current weights as the pure-Rust twin.
    pub(super) fn export_weights(&self) -> Result<GemstoneSetAttentionNetwork, RunnerError> {
        self.idle()?;
        self.send(Request::ExportWeights)?;
        match self.replies.recv() {
            Ok(Reply::Weights(weights)) => (*weights).map_err(RunnerError::Train),
            Ok(_) => Err(out_of_step()),
            Err(_) => Err(stopped()),
        }
    }

    /// Configuration and optimizer provenance after exact recovery.
    pub(super) fn recovery_config(&self) -> Result<(PpoConfig, bool), RunnerError> {
        self.idle()?;
        self.send(Request::RecoveryConfig)?;
        match self.replies.recv() {
            Ok(Reply::RecoveryConfig(config, ambiguous)) => Ok((config, ambiguous)),
            Ok(_) => Err(out_of_step()),
            Err(_) => Err(stopped()),
        }
    }

    fn state_request(&self, request: Request) -> Result<(), RunnerError> {
        self.idle()?;
        self.send(request)?;
        match self.replies.recv() {
            Ok(Reply::Ack(result)) => result.map_err(RunnerError::Train),
            Ok(_) => Err(out_of_step()),
            Err(_) => Err(stopped()),
        }
    }
}

impl Drop for Updater {
    /// Closes the request channel and joins the thread: a queued or running update finishes
    /// first, the thread is never abandoned.
    fn drop(&mut self) {
        self.requests = None;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[path = "runner_update_commit.rs"]
mod commit;

#[path = "runner_update_admission.rs"]
mod admission;

#[cfg(test)]
#[path = "runner_update_snapshot_tests.rs"]
mod tests;
