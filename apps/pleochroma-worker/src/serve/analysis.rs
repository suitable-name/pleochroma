//! The scaffolding the three analysis requests share: `TILT_CURVES`, `RI_RANGE` and
//! `PATTERN_SCORE`.
//!
//! Each of them is one request, one reply, no pipelining. The computation runs on a scoped
//! thread under the process-wide CPU thread permits (`render_core::hold_cpu_threads`, the pool
//! live renders draw from), so concurrent analyses and renders queue instead of oversubscribing
//! the cores. Meanwhile the connection thread polls the socket for a `CANCEL` of this
//! `request_id` ([`super::poll_for_cancel`], every [`CANCEL_POLL_INTERVAL`]) and raises the flag the
//! computation reads. A thread the system refuses is [`Outcome::NotStarted`]; the work has not
//! run then. [`run`] does that and reports how it ended as an [`Outcome`]; [`answer`]
//! turns an outcome into the reply of the request's own reply family ([`Replies`]). The poll
//! leaves a short read timeout on the socket; the request loop arms its own before every wait
//! for the next message.
//!
//! What stays with each handler: the refusals before the work (version, validation), the
//! computation itself and the reply's content.

use super::{
    CancelPoll, ConnectionTimeouts, connection::LibraryMode, library::LibraryHandle,
    poll_for_cancel,
};
use crate::{
    blocks::{
        clock::Clock,
        thread_start::{ScopedThreadStarter, SystemThreads},
    },
    render_core,
    stream_emit::{TimeoutRead, TimeoutWrite},
};
use pleochroma_net::messages::{ErrorMsg, NetError, SingleReply, write_single_reply};
use std::{
    io::{Read, Write},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, TryRecvError},
    },
    thread,
    time::Duration,
};

/// How often the connection thread looks for a `CANCEL` while the computation runs.
pub(super) const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(25);

/// How a computation under [`run`] ended.
#[derive(Debug)]
pub(super) enum Outcome<T> {
    /// The computation finished with its result.
    Done(T),
    /// A `CANCEL` for this request arrived.
    Cancelled,
    /// The peer hung up.
    Closed,
    /// The socket failed.
    Failed(NetError),
    /// The computation stopped without a result although nothing cancelled it.
    NoResult,
    /// The computation panicked.
    Panicked,
    /// The system refused a thread the computation needs; there is no result.
    NotStarted(String),
}

/// The reply family of one analysis request: how its replies are built.
pub(super) struct Replies<R, T> {
    /// What the request is called in log lines.
    pub what: &'static str,
    /// The reply to an honored `CANCEL`, from the request id.
    pub cancelled: fn(u32) -> R,
    /// The reply that carries a refusal.
    pub error: fn(ErrorMsg) -> R,
    /// The reply that carries the result.
    pub done: fn(T) -> R,
    /// The refusal message after a panic of the computation.
    pub panic_message: &'static str,
    /// The refusal message after a computation that gave no result without being cancelled.
    pub no_result_message: &'static str,
}

/// Runs `work` on a scoped thread while this thread polls `stream` for a `CANCEL` of
/// `request_id`.
///
/// The thread first holds up to `wanted_threads` CPU thread permits; `work` receives the count
/// it was granted (the pool is the bound) and the cancel flag, and hands out no more threads
/// than it was granted. `None` from `work`, or from the wait for permits, means the flag was
/// raised. A cancel, a hang-up or a socket failure raises the flag and is joined before this
/// returns, so no computation outlives the call. A thread the system refuses is
/// [`Outcome::NotStarted`]; the work has not run then.
///
/// Leaves a short read timeout on `stream`: the request loop arms its own before the next
/// message.
pub(super) fn run<S, T, W>(
    stream: &mut S,
    request_id: u32,
    context: (Option<&LibraryHandle>, &ConnectionTimeouts),
    wanted_threads: usize,
    work: W,
) -> Outcome<T>
where
    S: Read + Write + TimeoutRead + TimeoutWrite,
    T: Send,
    W: FnOnce(usize, &AtomicBool) -> Option<T> + Send,
{
    run_with(
        &SystemThreads,
        stream,
        request_id,
        context,
        wanted_threads,
        work,
    )
}

/// [`run`] with the thread of the computation started by `starter`.
pub(super) fn run_with<S, T, W>(
    starter: &impl ScopedThreadStarter,
    stream: &mut S,
    request_id: u32,
    (library, timeouts): (Option<&LibraryHandle>, &ConnectionTimeouts),
    wanted_threads: usize,
    work: W,
) -> Outcome<T>
where
    S: Read + Write + TimeoutRead + TimeoutWrite,
    T: Send,
    W: FnOnce(usize, &AtomicBool) -> Option<T> + Send,
{
    let cancel = &AtomicBool::new(false);
    // A message that arrives meanwhile is answered under the standing write bound.
    let replies = timeouts.replies(timeouts.standing_write);
    #[cfg(test)]
    let observer = MATERIAL_OBSERVER.with_borrow(Clone::clone);
    thread::scope(|scope| {
        let (done, result) = mpsc::channel();
        let computation = move || {
            let _ = done.send(catch_unwind(AssertUnwindSafe(|| {
                #[cfg(test)]
                MATERIAL_OBSERVER.set(observer);
                // `None` only when a cancel arrived while waiting for permits.
                let threads = render_core::hold_cpu_threads(wanted_threads, cancel)?;
                work(threads.granted(), cancel)
            })));
        };
        if let Err(error) = starter.start_scoped(scope, "analysis", computation) {
            return Outcome::NotStarted(error.to_string());
        }
        loop {
            match result.try_recv() {
                Ok(Ok(Some(value))) => return Outcome::Done(value),
                // Nothing raised the flag on this path, so `None` is a computation that gave up.
                Ok(Ok(None)) => return Outcome::NoResult,
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => return Outcome::Panicked,
                Err(TryRecvError::Empty) => {}
            }
            let stopped = match poll_for_cancel(
                stream,
                request_id,
                LibraryMode::Serve(library),
                &replies,
            ) {
                Ok(CancelPoll::Pending) => {
                    thread::sleep(CANCEL_POLL_INTERVAL);
                    continue;
                }
                Ok(CancelPoll::Cancelled) => Outcome::Cancelled,
                Ok(CancelPoll::Closed) => Outcome::Closed,
                Err(error) => Outcome::Failed(error),
            };
            // The computation stops at its next check; the scope joins it.
            cancel.store(true, Ordering::Relaxed);
            return stopped;
        }
    })
}

// A connection test can inspect the material actually used by a measurement even
// when the metric is invariant under zoning. Only its scoped worker inherits the sender.
#[cfg(test)]
thread_local! {
    static MATERIAL_OBSERVER: std::cell::RefCell<Option<std::sync::mpsc::Sender<pleochroma::optics::materials::GemMaterial>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) fn note_material(material: &pleochroma::optics::materials::GemMaterial) {
    MATERIAL_OBSERVER.with_borrow(|slot| {
        if let Some(tx) = slot {
            tx.send(material.clone()).unwrap();
        }
    });
}

#[cfg(test)]
pub(super) fn measured_material<T>(
    run: impl FnOnce() -> T,
) -> (T, pleochroma::optics::materials::GemMaterial) {
    let (tx, rx) = std::sync::mpsc::channel();
    assert!(MATERIAL_OBSERVER.replace(Some(tx)).is_none());
    let result = run();
    MATERIAL_OBSERVER.set(None);
    let material = rx.try_recv().expect("the computation used a material");
    assert!(rx.try_recv().is_err(), "expected just one measurement");
    (result, material)
}

/// Runs `run` and counts the measurements its computations started.
#[cfg(test)]
pub(super) fn measurement_count<T>(run: impl FnOnce() -> T) -> (T, usize) {
    let (tx, rx) = std::sync::mpsc::channel();
    assert!(MATERIAL_OBSERVER.replace(Some(tx)).is_none());
    let result = run();
    MATERIAL_OBSERVER.set(None);
    (result, rx.try_iter().count())
}

/// Writes the refusal `code` / `message` in the request's reply family.
///
/// # Errors
///
/// Returns [`NetError`] when the reply cannot be written.
pub(super) fn refuse<W, C, R, T>(
    stream: &mut W,
    request_id: u32,
    replies: &Replies<R, T>,
    code: u32,
    message: String,
    deadline: (&ConnectionTimeouts, C),
) -> Result<(), NetError>
where
    W: Write + TimeoutWrite,
    C: Clock,
    R: SingleReply,
{
    write_reply(
        stream,
        deadline,
        &(replies.error)(ErrorMsg {
            code,
            message,
            request_id: Some(request_id),
        }),
    )
}

/// Writes `reply`, the one reply of its request, under one deadline for the whole reply
/// ([`ConnectionTimeouts::write_reply_on`]), read against the clock of `deadline`, and puts the
/// standing write bound back.
fn write_reply<W, C, R>(
    stream: &mut W,
    (timeouts, clock): (&ConnectionTimeouts, C),
    reply: &R,
) -> Result<(), NetError>
where
    W: Write + TimeoutWrite,
    C: Clock,
    R: SingleReply,
{
    timeouts.write_reply_on(stream, 0, clock, "analysis reply", |mut out| {
        write_single_reply(&mut out, reply)
    })
}

/// Answers how a computation ended: the result, the cancellation, or a refusal for a panic, a
/// missing result or a missing thread; a hang-up gets no reply and a failed socket is returned.
///
/// # Errors
///
/// Returns the [`NetError`] of a failed socket, or of a reply that cannot be written.
pub(super) fn answer<W, C, R, T>(
    stream: &mut W,
    request_id: u32,
    replies: &Replies<R, T>,
    outcome: Outcome<T>,
    deadline: (&ConnectionTimeouts, C),
) -> Result<(), NetError>
where
    W: Write + TimeoutWrite,
    C: Clock,
    R: SingleReply,
{
    match outcome {
        Outcome::Done(result) => write_reply(stream, deadline, &(replies.done)(result)),
        Outcome::Closed => Ok(()),
        Outcome::Failed(error) => Err(error),
        Outcome::Cancelled => {
            tracing::debug!("request_id={request_id}: CANCEL honored");
            write_reply(stream, deadline, &(replies.cancelled)(request_id))
        }
        Outcome::NoResult => refuse(
            stream,
            request_id,
            replies,
            super::connection::TRACE_PANIC_CODE,
            replies.no_result_message.to_string(),
            deadline,
        ),
        Outcome::NotStarted(error) => {
            tracing::warn!(
                "no thread for the {} (request_id={request_id}): {error}",
                replies.what
            );
            let (code, message) = super::no_thread::refusal(replies.what, &error);
            refuse(stream, request_id, replies, code, message, deadline)
        }
        Outcome::Panicked => {
            tracing::warn!(
                "{} panicked for a request that passed validation (request_id={request_id})",
                replies.what
            );
            refuse(
                stream,
                request_id,
                replies,
                super::connection::TRACE_PANIC_CODE,
                replies.panic_message.to_string(),
                deadline,
            )
        }
    }
}
