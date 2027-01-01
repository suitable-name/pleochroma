//! The Worker double's memory: a rating asked for before in this process is answered with the
//! messages the Worker posted the first time.
//!
//! # Why
//!
//! A page test drives the real Worker code, and opening a design asks it for several full
//! ratings, each about a minute of processor time (a tilt sweep is 721 poses on one thread).
//! Many tests open the same few designs.
//!
//! # What it must not hide
//!
//! - The memory never crosses a process: every test run computes every distinct request.
//! - The key is the whole message the Worker gets, byte for byte, with the job id set to 0,
//!   plus the HDR map the Worker holds where the answer is scored under it. A request with any
//!   other content computes.
//! - A test that steers the computation gets the computation: a Worker clock that moves
//!   ([`super::set_compute_ms_per_reading`]), a cancel waiting for a progress report
//!   ([`super::cancel_on_progress`]), a job already cancelled by message and a cancel URL that
//!   no longer answers all run the handler and remember nothing. A crashed Worker handles
//!   nothing, and a scripted answer ([`super::answer`]) does not reach the handler.
//! - A cancelled, refused or panicked computation is not remembered.
//!
//! # What is remembered
//!
//! The expensive solve jobs whose answer follows from the request (and, for the metrics, the
//! held map) alone: the view metrics, the tilt sweep, the design scores, the table-up and
//! pattern measurements, the angle sweeps, Optimize, Retarget, Deep Solve and Design Paths.
//! With the clock standing still none of them can run into a time limit. Every other message
//! goes to the handler each time: render, picture and optical passes, the plain solve, the
//! color solves and the Rough Planner's jobs (their time limit and files make them the ones
//! least worth the doubt).
//!
//! A replayed answer does not fill the Worker's metrics cache. That cache is keyed on all its
//! inputs, so a later computation gives the same figures either way.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
};

use sha2::{Digest, Sha256};

use crate::{
    protocol::{FromWorker, ToWorker, decode_from_worker, encode_from_worker, encode_to_worker},
    solve::{SolveRequest, SolveResponse},
    worker::{CancelProbe, WorkerHandler},
};

#[cfg(test)]
mod tests;

/// The process's memory, shared by the threads of a test run.
static MEMORY: Memory = Memory::new();

/// An HDR map a Worker holds: its id and the SHA-256 of the file.
type HeldMap = (u64, [u8; 32]);

/// The encoded messages of one job: its progress reports, then its reply.
type Posted = Arc<Vec<Vec<u8>>>;

/// What the answer to a solve job follows from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    /// The `Solve` message as the Worker gets it, with job id 0.
    request: Vec<u8>,
    /// The held map, for a job that is scored under it.
    map: Option<HeldMap>,
}

enum Slot {
    /// A thread is computing this answer.
    Computing,
    Done(Posted),
}

struct Memory {
    slots: Mutex<BTreeMap<Key, Slot>>,
    /// Signalled when a computation ends, with or without an answer.
    settled: Condvar,
    /// How often a thread found its answer being computed and waited.
    waits: AtomicUsize,
}

/// What [`Memory::recall`] found.
enum Recall<'memory> {
    Known(Posted),
    /// Nobody has the answer: the caller computes it.
    Mine(Claim<'memory>),
}

/// The duty to compute one answer. Dropping it without [`Claim::keep`] (a cancel, a refusal, a
/// panic) leaves nothing behind and lets a waiting thread compute.
struct Claim<'memory> {
    memory: &'memory Memory,
    key: Option<Key>,
}

impl Claim<'_> {
    fn keep(mut self, posted: Vec<Vec<u8>>) {
        if let Some(key) = self.key.take() {
            self.memory.lock().insert(key, Slot::Done(Arc::new(posted)));
        }
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        if let Some(key) = self.key.take() {
            self.memory.lock().remove(&key);
        }
        self.memory.settled.notify_all();
    }
}

impl Memory {
    const fn new() -> Self {
        Self {
            slots: Mutex::new(BTreeMap::new()),
            settled: Condvar::new(),
            waits: AtomicUsize::new(0),
        }
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<Key, Slot>> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The answer to `key`, waiting while another thread computes it.
    fn recall(&self, key: Key) -> Recall<'_> {
        let mut slots = self
            .settled
            .wait_while(self.lock(), |slots| {
                let computing = matches!(slots.get(&key), Some(Slot::Computing));
                if computing {
                    self.waits.fetch_add(1, Ordering::SeqCst);
                }
                computing
            })
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(Slot::Done(posted)) = slots.get(&key) {
            return Recall::Known(Arc::clone(posted));
        }
        slots.insert(key.clone(), Slot::Computing);
        drop(slots);
        Recall::Mine(Claim {
            memory: self,
            key: Some(key),
        })
    }
}

/// What handling one message may call, and whether the test steers the computation.
pub(super) struct Run<'a> {
    pub(super) now_ms: &'a dyn Fn() -> f64,
    pub(super) emit: &'a dyn Fn(FromWorker),
    pub(super) probe: &'a dyn Fn(&str) -> CancelProbe,
    /// The Worker's clock moves or a cancel waits for a progress report.
    pub(super) steered: bool,
}

/// One Worker's handler, and what of its state goes into a [`Key`].
#[derive(Default)]
pub(super) struct Seat {
    handler: WorkerHandler,
    map: Option<HeldMap>,
}

impl Seat {
    /// [`WorkerHandler::handle_probed`], answering a remembered job from the memory.
    pub(super) fn handle(&mut self, message: ToWorker, run: &Run<'_>) -> Option<FromWorker> {
        match message {
            ToWorker::HdrMap { id, bytes } => {
                let digest: [u8; 32] = Sha256::digest(&bytes).into();
                let reply = self.pass(ToWorker::HdrMap { id, bytes }, run);
                match reply {
                    Some(FromWorker::HdrLoaded { .. }) => self.map = Some((id, digest)),
                    Some(FromWorker::HdrError { .. }) => self.map = None,
                    _ => {}
                }
                reply
            }
            ToWorker::ClearHdr => {
                self.map = None;
                self.pass(ToWorker::ClearHdr, run)
            }
            ToWorker::Solve {
                job_id,
                design_toml,
                request,
            } if is_remembered(&request) => self.solve(job_id, design_toml, request, run),
            message => self.pass(message, run),
        }
    }

    fn pass(&mut self, message: ToWorker, run: &Run<'_>) -> Option<FromWorker> {
        self.handler
            .handle_probed(message, run.now_ms, run.emit, run.probe)
    }

    /// A job of a remembered kind.
    fn solve(
        &mut self,
        job_id: u64,
        design_toml: String,
        request: SolveRequest,
        run: &Run<'_>,
    ) -> Option<FromWorker> {
        let live = |url: &str| (run.probe)(url) == CancelProbe::Live;
        let undisturbed = !run.steered && self.handler.solve_job_runs_plainly(job_id, &live);
        let key = undisturbed
            .then(|| self.key(&design_toml, &request))
            .flatten();
        let message = ToWorker::Solve {
            job_id,
            design_toml,
            request,
        };
        let Some(key) = key else {
            count_computation();
            return self.pass(message, run);
        };
        match MEMORY.recall(key) {
            Recall::Known(posted) => {
                self.handler.drop_cancel_watch();
                replay(&posted, job_id, run.emit)
            }
            Recall::Mine(claim) => {
                count_computation();
                let streamed = RefCell::new(Vec::new());
                let reply = self.handler.handle_probed(
                    message,
                    run.now_ms,
                    &|progress| streamed.borrow_mut().push(progress),
                    run.probe,
                );
                let progress = streamed.into_inner();
                if is_answer(reply.as_ref())
                    && let Some(posted) = encoded_all(progress.iter().chain(&reply))
                {
                    claim.keep(posted);
                }
                for report in progress {
                    (run.emit)(report);
                }
                reply
            }
        }
    }

    fn key(&self, design_toml: &str, request: &SolveRequest) -> Option<Key> {
        let scored_under_the_map = matches!(
            request,
            SolveRequest::Metrics { .. } | SolveRequest::MetricsWithTools { .. }
        );
        let request = encode_to_worker(&ToWorker::Solve {
            job_id: 0,
            design_toml: design_toml.to_owned(),
            request: request.clone(),
        })
        .ok()?;
        Some(Key {
            request,
            map: self.map.filter(|_| scored_under_the_map),
        })
    }
}

/// The kinds of job the module doc lists. A kind not named here is computed every time.
const fn is_remembered(request: &SolveRequest) -> bool {
    matches!(
        request,
        SolveRequest::Metrics { .. }
            | SolveRequest::MetricsWithTools { .. }
            | SolveRequest::Tilt { .. }
            | SolveRequest::TiltWithTools { .. }
            | SolveRequest::ScoreDesign { .. }
            | SolveRequest::MeasureTableUp { .. }
            | SolveRequest::MeasurePattern { .. }
            | SolveRequest::AngleSweep { .. }
            | SolveRequest::TwoTierSweep { .. }
            | SolveRequest::Optimize { .. }
            | SolveRequest::Retarget { .. }
            | SolveRequest::DeepSolve { .. }
            | SolveRequest::ExploreSense { .. }
            | SolveRequest::ExplorePaths { .. }
    )
}

/// Whether `reply` is a finished job's answer, not a cancel or a refusal.
fn is_answer(reply: Option<&FromWorker>) -> bool {
    matches!(
        reply,
        Some(FromWorker::SolveResult { response, .. }) if !matches!(
            **response,
            SolveResponse::Cancelled
                | SolveResponse::InvalidDesign { .. }
                | SolveResponse::AnalysisFailed { .. }
        )
    )
}

/// The messages as bytes the page can read back; `None` when one of them is not.
fn encoded_all<'a>(messages: impl Iterator<Item = &'a FromWorker>) -> Option<Vec<Vec<u8>>> {
    messages
        .map(|message| {
            encode_from_worker(message)
                .ok()
                .filter(|bytes| decode_from_worker(bytes).is_ok())
        })
        .collect()
}

const fn renumber(message: &mut FromWorker, to: u64) {
    if let FromWorker::Progress { job_id, .. } | FromWorker::SolveResult { job_id, .. } = message {
        *job_id = to;
    }
}

/// Posts the remembered messages under `job_id`: the reports through `emit`, the reply returned.
fn replay(posted: &[Vec<u8>], job_id: u64, emit: &dyn Fn(FromWorker)) -> Option<FromWorker> {
    let mut messages: Vec<FromWorker> = posted
        .iter()
        .map(|bytes| {
            let mut message = decode_from_worker(bytes).expect("decoded when it was kept");
            renumber(&mut message, job_id);
            message
        })
        .collect();
    let reply = messages.pop();
    for report in messages {
        emit(report);
    }
    reply
}

thread_local! {
    /// The jobs of a remembered kind this thread's Workers have run through the handler.
    static COMPUTED: Cell<usize> = const { Cell::new(0) };
}

fn count_computation() {
    COMPUTED.set(COMPUTED.get() + 1);
}

/// How many jobs of a remembered kind this thread's Workers have run through the handler; a
/// job answered from the memory does not count.
pub(super) fn computed_here() -> usize {
    COMPUTED.get()
}
