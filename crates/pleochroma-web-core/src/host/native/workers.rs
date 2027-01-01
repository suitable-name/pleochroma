//! The thread's Workers: each one is the real [`WorkerHandler`] behind the browser's postcard
//! encoding, run when the test says so.
//!
//! A new Worker has posted nothing yet; its first [`run_next`] delivers `Loaded`. As in the
//! browser, what was posted to it before that is lost. From then on each [`run_next`] handles
//! the oldest posted message and delivers its progress reports and its reply, then runs the
//! page's ready tasks. [`compute_next`] holds the reply back.
//!
//! The expensive ratings are computed once per process and replayed afterwards; `memory.rs` has
//! the rules of that memory, and [`computed_jobs`] counts what was computed.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, VecDeque},
    rc::Rc,
};

use super::{clock, console, tasks};
use crate::{
    GPU_WORKER_LOADER_URL, WORKER_LOADER_URL,
    protocol::{
        FromWorker, ToWorker, WorkerRole, decode_from_worker, decode_to_worker, encode_from_worker,
    },
    worker::{CANCEL_POLL_INTERVAL_MS, CancelProbe, WorkerHandler},
};
use memory::{Run, Seat};

mod memory;

/// The processor count a thread's page reports unless a test sets another.
const DEFAULT_CORES: f64 = 4.0;

pub(crate) type OnMessage = Rc<RefCell<dyn FnMut(FromWorker)>>;
pub(crate) type OnError = Rc<RefCell<dyn FnMut(String)>>;

/// A Worker's identity on this thread, in the order they were spawned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct WorkerId(u64);

/// One Worker as the test sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkerView {
    /// Its identity.
    pub id: WorkerId,
    /// Whether it was started from the GPU Worker's loader.
    pub gpu: bool,
    /// The role of the `Init` the page posted; `None` before it did.
    pub role: Option<WorkerRole>,
    /// The index of that `Init` (0 before it).
    pub index: u32,
    /// How many posted messages it has not handled.
    pub waiting: usize,
}

struct Entry {
    gpu: bool,
    role: Option<WorkerRole>,
    index: u32,
    seat: Rc<RefCell<Seat>>,
    inbox: VecDeque<Vec<u8>>,
    loaded: bool,
    crashed: bool,
    refused_posts: Option<String>,
    refused_once: Option<String>,
    on_message: OnMessage,
    on_error: OnError,
}

struct Registry {
    spawned: u64,
    alive: BTreeMap<WorkerId, Entry>,
    terminated: Vec<WorkerId>,
    refused_spawns: Option<String>,
    urls: u64,
    live_urls: BTreeSet<String>,
    compute_ms_per_reading: u64,
    cores: Option<f64>,
    revoke_on_progress: Option<String>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            spawned: 0,
            alive: BTreeMap::new(),
            terminated: Vec::new(),
            refused_spawns: None,
            urls: 0,
            live_urls: BTreeSet::new(),
            compute_ms_per_reading: 0,
            cores: Some(DEFAULT_CORES),
            revoke_on_progress: None,
        }
    }
}

thread_local! {
    static REGISTRY: RefCell<Registry> = RefCell::default();
}

/// A reply a Worker has computed and not yet delivered to the page.
#[must_use]
pub struct HeldReply {
    worker: WorkerId,
    bytes: Option<Vec<u8>>,
}

impl HeldReply {
    /// The reply; `None` when the handled message has none.
    #[must_use]
    pub fn message(&self) -> Option<FromWorker> {
        self.bytes
            .as_deref()
            .and_then(|bytes| decode_from_worker(bytes).ok())
    }

    /// Delivers the reply to the page and runs its ready tasks. A Worker terminated in the
    /// meantime delivers nothing.
    pub fn deliver(self) {
        if let Some(bytes) = self.bytes {
            deliver(self.worker, &bytes);
        }
    }
}

/// The Workers not yet terminated, oldest first.
#[must_use]
pub fn alive() -> Vec<WorkerView> {
    REGISTRY.with_borrow(|registry| {
        registry
            .alive
            .iter()
            .map(|(&id, entry)| WorkerView {
                id,
                gpu: entry.gpu,
                role: entry.role,
                index: entry.index,
                waiting: entry.inbox.len(),
            })
            .collect()
    })
}

/// How many Workers were started on this thread.
#[must_use]
pub fn spawned() -> usize {
    REGISTRY.with_borrow(|registry| registry.alive.len() + registry.terminated.len())
}

/// The terminated Workers, in the order they were terminated.
#[must_use]
pub fn terminated() -> Vec<WorkerId> {
    REGISTRY.with_borrow(|registry| registry.terminated.clone())
}

/// The messages posted to `id` that it has not handled, oldest first.
#[must_use]
pub fn inbox(id: WorkerId) -> Vec<ToWorker> {
    REGISTRY.with_borrow(|registry| {
        registry.alive.get(&id).map_or_else(Vec::new, |entry| {
            entry
                .inbox
                .iter()
                .filter_map(|bytes| decode_to_worker(bytes).ok())
                .collect()
        })
    })
}

/// How many of the expensive solve jobs this thread's Workers have computed; one answered from
/// the process's memory does not count.
#[must_use]
pub fn computed_jobs() -> usize {
    memory::computed_here()
}

/// Lets `id` handle its oldest message (or load) and delivers what it answers. `false` when
/// there is nothing to do: no such Worker, a crashed one, or an empty inbox.
#[must_use]
pub fn run_next(id: WorkerId) -> bool {
    let Some(held) = handle_next(id) else {
        return false;
    };
    held.deliver();
    true
}

/// Lets `id` handle its messages up to the next one that is answered and holds that reply back.
///
/// A job that can be stopped has its cancel URL posted ahead of it, a message without an
/// answer. Progress reports are delivered at once.
#[must_use]
pub fn compute_next(id: WorkerId) -> Option<HeldReply> {
    while oldest_is_unanswered(id) {
        let _ = handle_next(id)?;
    }
    handle_next(id)
}

/// Whether the oldest message of the loaded Worker `id` is one that is never answered.
fn oldest_is_unanswered(id: WorkerId) -> bool {
    REGISTRY.with_borrow(|registry| {
        registry
            .alive
            .get(&id)
            .filter(|entry| entry.loaded)
            .and_then(|entry| entry.inbox.front())
            .is_some_and(|bytes| never_answered(bytes))
    })
}

/// Lets `id` handle its oldest message (or load) and holds its reply back.
fn handle_next(id: WorkerId) -> Option<HeldReply> {
    enum Next {
        Load,
        Message(Vec<u8>, Rc<RefCell<Seat>>),
    }
    let (next, step) = REGISTRY.with_borrow_mut(|registry| {
        let step = registry.compute_ms_per_reading;
        let entry = registry.alive.get_mut(&id).filter(|entry| !entry.crashed)?;
        if !entry.loaded {
            entry.loaded = true;
            entry.inbox.clear();
            return Some((Next::Load, step));
        }
        let bytes = entry.inbox.pop_front()?;
        Some((Next::Message(bytes, Rc::clone(&entry.seat)), step))
    })?;
    let reply = match next {
        Next::Load => Some(WorkerHandler::loaded_message()),
        Next::Message(bytes, seat) => handle(id, &bytes, &seat, step),
    };
    Some(HeldReply {
        worker: id,
        bytes: reply.and_then(|message| encoded(&message)),
    })
}

/// Runs the real handler on one posted message, delivers its progress reports and returns
/// its reply.
fn handle(id: WorkerId, bytes: &[u8], seat: &RefCell<Seat>, step: u64) -> Option<FromWorker> {
    let message = match decode_to_worker(bytes) {
        Ok(message) => message,
        Err(message) => return Some(FromWorker::Error { message }),
    };
    // The Worker's own clock: it starts at the page's time and moves on at every reading
    // by the step the test set.
    let reading = Cell::new(clock::now_ms());
    let now = || {
        let at = reading.get();
        reading.set(at + step as f64);
        at
    };
    let streamed = RefCell::new(Vec::new());
    let cancel_awaited = REGISTRY.with_borrow(|registry| registry.revoke_on_progress.is_some());
    let steered = step != 0 || cancel_awaited;
    let reply = seat.borrow_mut().handle(
        message,
        &Run {
            now_ms: &now,
            emit: &|progress| {
                // The Worker asks its URL again only a poll interval after its last look.
                if revoke_if_awaited(&progress) {
                    reading.set(reading.get() + CANCEL_POLL_INTERVAL_MS);
                }
                streamed.borrow_mut().push(progress);
            },
            probe: &probe,
            steered,
        },
    );
    for progress in streamed.into_inner() {
        if let Some(bytes) = encoded(&progress) {
            deliver(id, &bytes);
        }
    }
    reply
}

/// Revokes every cancel URL when `progress` is the report [`cancel_on_progress`] waits for,
/// and says whether it did.
fn revoke_if_awaited(progress: &FromWorker) -> bool {
    let FromWorker::Progress { message, .. } = progress else {
        return false;
    };
    REGISTRY.with_borrow_mut(|registry| {
        let awaited = registry.revoke_on_progress.as_deref();
        let due = awaited.is_some_and(|fragment| message.contains(fragment));
        if due {
            registry.revoke_on_progress = None;
            registry.live_urls.clear();
        }
        due
    })
}

/// Once, at a progress report containing `fragment`, every cancel URL is revoked.
///
/// That is as when the page cancels at the moment a computing Worker reports it. The Worker's
/// clock jumps a poll interval at that report, so its next look at the URL sees it.
pub fn cancel_on_progress(fragment: &str) {
    REGISTRY.with_borrow_mut(|registry| registry.revoke_on_progress = Some(fragment.to_owned()));
}

fn probe(url: &str) -> CancelProbe {
    if REGISTRY.with_borrow(|registry| registry.live_urls.contains(url)) {
        CancelProbe::Live
    } else {
        CancelProbe::Revoked
    }
}

fn encoded(message: &FromWorker) -> Option<Vec<u8>> {
    encode_from_worker(message)
        .inspect_err(|error| console::error(error))
        .ok()
}

fn deliver(id: WorkerId, bytes: &[u8]) {
    let callbacks = REGISTRY.with_borrow(|registry| {
        registry
            .alive
            .get(&id)
            .map(|entry| (Rc::clone(&entry.on_message), Rc::clone(&entry.on_error)))
    });
    let Some((on_message, on_error)) = callbacks else {
        return;
    };
    match decode_from_worker(bytes) {
        Ok(message) => (on_message.borrow_mut())(message),
        Err(error) => (on_error.borrow_mut())(error),
    }
    let _ = tasks::run_until_stalled();
}

/// Delivers `message` as `id`'s answer without running the handler.
///
/// A reply takes the oldest posted message with it, along with the cancel messages (which
/// are never answered) before it. `Loaded` loads the Worker; a `Progress` report takes
/// nothing, since its job is still running.
pub fn answer(id: WorkerId, message: FromWorker) {
    REGISTRY.with_borrow_mut(|registry| {
        let Some(entry) = registry.alive.get_mut(&id) else {
            return;
        };
        match &message {
            FromWorker::Loaded { .. } => {
                entry.loaded = true;
                entry.inbox.clear();
            }
            FromWorker::Progress { .. } => {}
            _ => take_answered(&mut entry.inbox),
        }
    });
    let bytes = encoded(&message);
    drop(message);
    if let Some(bytes) = bytes {
        deliver(id, &bytes);
    }
}

fn take_answered(inbox: &mut VecDeque<Vec<u8>>) {
    while let Some(bytes) = inbox.pop_front() {
        if !never_answered(&bytes) {
            break;
        }
    }
}

/// Whether the posted message `bytes` is a cancel message, which has no answer.
fn never_answered(bytes: &[u8]) -> bool {
    matches!(
        decode_to_worker(bytes),
        Ok(ToWorker::WatchCancel { .. } | ToWorker::Cancel { .. })
    )
}

/// `id` dies with `text`: the page gets the Worker's `error` event. It handles nothing more,
/// and stays until the page terminates it.
pub fn crash(id: WorkerId, text: &str) {
    let crashed = REGISTRY.with_borrow_mut(|registry| {
        registry.alive.get_mut(&id).map(|entry| {
            entry.crashed = true;
            entry.inbox.clear();
            (Rc::clone(&entry.on_error), entry.gpu)
        })
    });
    let Some((on_error, gpu)) = crashed else {
        return;
    };
    let url = if gpu {
        GPU_WORKER_LOADER_URL
    } else {
        WORKER_LOADER_URL
    };
    (on_error.borrow_mut())(format!("worker failed: {text} ({url}:0)"));
    let _ = tasks::run_until_stalled();
}

/// Every later spawn fails with `reason`; `None` lets them succeed again.
pub fn refuse_spawns(reason: Option<&str>) {
    REGISTRY.with_borrow_mut(|registry| registry.refused_spawns = reason.map(str::to_owned));
}

/// Every later post to `id` fails with `reason`; `None` lets them succeed again.
pub fn refuse_posts(id: WorkerId, reason: Option<&str>) {
    REGISTRY.with_borrow_mut(|registry| {
        if let Some(entry) = registry.alive.get_mut(&id) {
            entry.refused_posts = reason.map(str::to_owned);
        }
    });
}

/// The next post to `id` alone fails with `reason`.
pub fn refuse_next_post(id: WorkerId, reason: &str) {
    REGISTRY.with_borrow_mut(|registry| {
        if let Some(entry) = registry.alive.get_mut(&id) {
            entry.refused_once = Some(reason.to_owned());
        }
    });
}

/// Loads every Worker that has not loaded and lets it handle its `Init`, so it is ready for
/// jobs; returns how many messages that took.
#[must_use]
pub fn boot() -> usize {
    let mut ran = 0;
    while let Some(id) = first_where(|entry| {
        !entry.loaded
            || entry
                .inbox
                .front()
                .is_some_and(|bytes| matches!(decode_to_worker(bytes), Ok(ToWorker::Init { .. })))
    }) {
        if !run_next(id) {
            break;
        }
        ran += 1;
    }
    ran
}

/// [`run_next`] on the Workers of `role` until none has a message waiting; returns how many
/// were handled. A Worker has a role once the page posted its `Init` (see [`boot`]).
#[must_use]
pub fn run_role(role: WorkerRole) -> usize {
    let mut ran = 0;
    while let Some(id) = first_where(|entry| entry.role == Some(role) && !entry.inbox.is_empty()) {
        if !run_next(id) {
            break;
        }
        ran += 1;
    }
    ran
}

fn first_where(wanted: impl Fn(&Entry) -> bool) -> Option<WorkerId> {
    REGISTRY.with_borrow(|registry| {
        registry
            .alive
            .iter()
            .find(|(_, entry)| !entry.crashed && wanted(entry))
            .map(|(&id, _)| id)
    })
}

/// How far a Worker's clock moves each time it reads it (0, the default: time stands still
/// while it computes, so a chunk never asks its cancel URL).
pub fn set_compute_ms_per_reading(ms: u64) {
    REGISTRY.with_borrow_mut(|registry| registry.compute_ms_per_reading = ms);
}

/// What the page reports as `navigator.hardwareConcurrency`; `None`: there is no `window`.
pub fn set_hardware_concurrency(cores: Option<f64>) {
    REGISTRY.with_borrow_mut(|registry| registry.cores = cores);
}

/// The page's `navigator.hardwareConcurrency`.
#[must_use]
pub fn hardware_concurrency() -> Option<f64> {
    REGISTRY.with_borrow(|registry| registry.cores)
}

pub(crate) fn spawn(
    gpu: bool,
    on_message: OnMessage,
    on_error: OnError,
) -> Result<WorkerId, String> {
    REGISTRY.with_borrow_mut(|registry| {
        if let Some(reason) = &registry.refused_spawns {
            return Err(reason.clone());
        }
        registry.spawned += 1;
        let id = WorkerId(registry.spawned);
        let entry = Entry {
            gpu,
            role: None,
            index: 0,
            seat: Rc::default(),
            inbox: VecDeque::new(),
            loaded: false,
            crashed: false,
            refused_posts: None,
            refused_once: None,
            on_message,
            on_error,
        };
        registry.alive.insert(id, entry);
        Ok(id)
    })
}

/// Queues `bytes` for `id`; a terminated Worker takes and ignores them, as in the browser.
pub(crate) fn post(id: WorkerId, bytes: Vec<u8>) -> Result<(), String> {
    REGISTRY.with_borrow_mut(|registry| {
        let Some(entry) = registry.alive.get_mut(&id) else {
            return Ok(());
        };
        if let Some(reason) = &entry.refused_posts {
            return Err(reason.clone());
        }
        if let Some(reason) = entry.refused_once.take() {
            return Err(reason);
        }
        if let Ok(ToWorker::Init {
            role, worker_index, ..
        }) = decode_to_worker(&bytes)
        {
            entry.role = Some(role);
            entry.index = worker_index;
        }
        entry.inbox.push_back(bytes);
        Ok(())
    })
}

pub(crate) fn terminate(id: WorkerId) {
    // The removed callbacks are dropped after the registry's borrow has ended.
    let removed = REGISTRY.try_with(|registry| {
        let mut registry = registry.borrow_mut();
        let entry = registry.alive.remove(&id);
        if entry.is_some() {
            registry.terminated.push(id);
        }
        entry
    });
    drop(removed);
}

pub(crate) fn create_url() -> Option<String> {
    REGISTRY
        .try_with(|registry| {
            let mut registry = registry.borrow_mut();
            registry.urls += 1;
            let url = format!("blob:native/{}", registry.urls);
            registry.live_urls.insert(url.clone());
            url
        })
        .ok()
}

pub(crate) fn revoke_url(url: &str) {
    let _ = REGISTRY.try_with(|registry| registry.borrow_mut().live_urls.remove(url));
}
