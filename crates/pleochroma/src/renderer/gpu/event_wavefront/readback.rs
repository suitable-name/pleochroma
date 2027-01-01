//! GPU buffer readback for native and wasm32 targets.
//!
//! Every error path unmaps the staging buffer (cancelling a still-pending `map_async`),
//! so the next chunk's readback on the same buffer is valid again.

#[cfg(any(test, target_arch = "wasm32"))]
use super::clock::Raced;
use super::{EwError, clock::ReadDeadline};

/// The byte length of the first `count` `f32`s of a staging buffer: the part a readback maps.
const fn floats_bytes(count: usize) -> wgpu::BufferAddress {
    (count * size_of::<f32>()) as wgpu::BufferAddress
}

/// The refusal of a readback of `count` floats from a buffer that holds fewer.
fn staging_too_small(buffer: &wgpu::Buffer, count: usize) -> EwError {
    EwError::DeviceLost(format!(
        "staging buffer too small: expected {count} floats, found {}",
        buffer.size() / size_of::<f32>() as wgpu::BufferAddress
    ))
}

/// Copies the mapped data. The range is dropped before its caller releases the map.
fn mapped_copy(buffer: &wgpu::Buffer, count: usize) -> Result<Vec<f32>, EwError> {
    let data = buffer
        .slice(..floats_bytes(count))
        .get_mapped_range()
        .map_err(|error| {
            EwError::DeviceLost(format!("mapped buffer range could not be read: {error}"))
        })?;
    let floats = bytemuck::cast_slice::<u8, f32>(&data);
    if floats.len() < count {
        return Err(EwError::DeviceLost(format!(
            "mapped buffer too small: expected {count} floats, found {}",
            floats.len()
        )));
    }
    let copy = floats[..count].to_vec();
    drop(data);
    Ok(copy)
}

/// Writes the tracer event of a readback that did not finish in time.
///
/// `waited_ms` is the time spent waiting; it is `None` where the wait is not measured (wasm32).
fn note_timeout(waited_ms: Option<u64>) {
    tracing::warn!(
        target: crate::diag::TRACER_TARGET,
        ?waited_ms,
        "readback timed out"
    );
}

/// Writes the tracer event of a readback whose mapping or poll failed.
///
/// `what` names the failure ("map failure", "poll failure"); `error` is wgpu's text.
fn note_map_failure(what: &str, error: &dyn std::fmt::Display) {
    #[cfg(test)]
    super::diagnostics::probe::map_failed(what);
    tracing::warn!(
        target: crate::diag::TRACER_TARGET,
        what,
        error = %error,
        "readback failed"
    );
}

/// Reads `count` `f32`s from a mappable staging buffer.
///
/// On native: starts the async mapping and polls until it completes or `deadline` (the
/// chunk's own) passes, never sooner than `compute::GPU_WAIT_TIMEOUT`.
/// On wasm32: awaits a `futures_channel::oneshot` channel triggered by the browser `mapAsync`
/// callback, raced against `deadline`.
///
/// On a timeout the result is [`EwError::ChunkTimeout`]; on every error the staging buffer
/// is unmapped.
///
/// # Errors
///
/// [`EwError::ChunkTimeout`] if the mapping does not complete in time, or
/// [`EwError::DeviceLost`] if polling or mapping the buffer fails.
#[cfg(not(target_arch = "wasm32"))]
pub(in crate::renderer) async fn map_read(
    device: &wgpu::Device,
    _queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    count: usize,
    deadline: &ReadDeadline,
) -> Result<Vec<f32>, EwError> {
    if count == 0 {
        return Ok(Vec::new());
    }
    if floats_bytes(count) > buffer.size() {
        return Err(staging_too_small(buffer, count));
    }
    crate::renderer::gpu::async_readback::with_registered_map(
        || buffer.unmap(),
        || {
            let (tx, rx) = std::sync::mpsc::channel();
            buffer
                .slice(..floats_bytes(count))
                .map_async(wgpu::MapMode::Read, move |result| {
                    let _ = tx.send(result);
                });

            async move {
                #[cfg(test)]
                if PAUSE_NEXT_MAP.with(|pause| pause.replace(false)) {
                    yield_once().await;
                }

                wait_for_map(device, &rx, deadline)
            }
        },
        || mapped_copy(buffer, count),
    )
    .await
}

#[cfg(all(test, not(target_arch = "wasm32")))]
thread_local! {
    static PAUSE_NEXT_MAP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The wait of one native map, for as long as its chunk's `deadline` allows.
#[cfg(not(target_arch = "wasm32"))]
fn wait_for_map(
    device: &wgpu::Device,
    rx: &std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    deadline: &ReadDeadline,
) -> Result<(), EwError> {
    let wait = native_wait(deadline.ms);
    #[cfg(test)]
    observe_map(deadline, wait)?;
    // Wait for every submission because the buffer is written by several of them.
    await_mapping(rx, wait, &mut SystemClock::start(), |remaining| {
        crate::renderer::gpu::compute::wait_for_all_submissions(device, remaining)
    })
}

/// Returns `Pending` once, so a test can run other work while a map is registered.
#[cfg(all(test, not(target_arch = "wasm32")))]
async fn yield_once() {
    let mut yielded = false;
    std::future::poll_fn(|cx| {
        if std::mem::replace(&mut yielded, true) {
            std::task::Poll::Ready(())
        } else {
            cx.waker().wake_by_ref();
            std::task::Poll::Pending
        }
    })
    .await;
}

/// Records the wait this map applies in the renderer's probe and runs an armed fault, after
/// which the map fails.
#[cfg(all(test, not(target_arch = "wasm32")))]
fn observe_map(deadline: &ReadDeadline, wait: std::time::Duration) -> Result<(), EwError> {
    let Some(probe) = &deadline.probe else {
        return Ok(());
    };
    probe
        .waits_ms
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(wait.as_secs_f64() * 1000.0);
    let fault = probe
        .fault
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    let Some(fault) = fault else {
        return Ok(());
    };
    fault();
    Err(EwError::DeviceLost(
        "buffer mapping failed: injected by the test".to_owned(),
    ))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(super) fn pause_next_map_for_test() {
    PAUSE_NEXT_MAP.with(|pause| assert!(!pause.replace(true), "map already armed"));
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(super) fn map_was_registered_for_test() -> bool {
    PAUSE_NEXT_MAP.with(|pause| !pause.get())
}

/// The pause between two looks at the mapping channel when the poll returned without the
/// callback having fired.
#[cfg(not(target_arch = "wasm32"))]
const POLL_PAUSE: std::time::Duration = std::time::Duration::from_millis(1);

/// What the native wait does after one poll and one look at the mapping channel.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, PartialEq, Eq)]
enum PollStep<T> {
    /// The callback answered with `T`.
    Done(T),
    /// Nothing yet, time is left: sleep this long, then poll again.
    Wait(std::time::Duration),
    /// The callback was dropped without firing.
    Disconnected,
    /// Nothing yet, and the wait is over.
    TimedOut,
}

/// The step after the channel answered `received`, `waited` into a wait of `wait`.
#[cfg(not(target_arch = "wasm32"))]
fn poll_step<T>(
    received: Result<T, std::sync::mpsc::TryRecvError>,
    waited: std::time::Duration,
    wait: std::time::Duration,
) -> PollStep<T> {
    match received {
        Ok(answer) => PollStep::Done(answer),
        Err(std::sync::mpsc::TryRecvError::Disconnected) => PollStep::Disconnected,
        Err(std::sync::mpsc::TryRecvError::Empty) if waited >= wait => PollStep::TimedOut,
        Err(std::sync::mpsc::TryRecvError::Empty) => PollStep::Wait(POLL_PAUSE),
    }
}

/// What the native wait reads time from and sleeps on.
#[cfg(not(target_arch = "wasm32"))]
trait MapWaitClock {
    /// The time since the wait began.
    fn waited(&self) -> std::time::Duration;
    /// Lets `pause` pass.
    fn pause(&mut self, pause: std::time::Duration);
}

/// The real time since the wait began.
#[cfg(not(target_arch = "wasm32"))]
struct SystemClock(std::time::Instant);

#[cfg(not(target_arch = "wasm32"))]
impl SystemClock {
    fn start() -> Self {
        Self(std::time::Instant::now())
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl MapWaitClock for SystemClock {
    fn waited(&self) -> std::time::Duration {
        self.0.elapsed()
    }

    fn pause(&mut self, pause: std::time::Duration) {
        std::thread::sleep(pause);
    }
}

/// Waits up to `wait` for the answer of the mapping callback on `rx`; `poll(remaining)` waits for
/// the device for at most `remaining`. Every failure is a tracer event first; the caller unmaps.
///
/// # Errors
///
/// [`EwError::ChunkTimeout`] when the wait ends first, [`EwError::DeviceLost`] when the poll or
/// the mapping fails or the callback is dropped.
#[cfg(not(target_arch = "wasm32"))]
fn await_mapping(
    rx: &std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
    wait: std::time::Duration,
    clock: &mut impl MapWaitClock,
    mut poll: impl FnMut(std::time::Duration) -> Result<(), wgpu::PollError>,
) -> Result<(), EwError> {
    loop {
        match poll(wait.saturating_sub(clock.waited())) {
            Ok(()) => {}
            // A slow GPU, not a lost one.
            Err(wgpu::PollError::Timeout) => {
                note_timeout(Some(waited_ms(clock.waited())));
                return Err(EwError::ChunkTimeout);
            }
            Err(e) => {
                note_map_failure("poll failure", &e);
                return Err(EwError::DeviceLost(format!("device poll failed: {e}")));
            }
        }

        match poll_step(rx.try_recv(), clock.waited(), wait) {
            PollStep::Done(Ok(())) => return Ok(()),
            PollStep::Done(Err(e)) => {
                note_map_failure("map failure", &e);
                return Err(EwError::DeviceLost(format!("buffer mapping failed: {e}")));
            }
            PollStep::Wait(pause) => clock.pause(pause),
            PollStep::TimedOut => {
                note_timeout(Some(waited_ms(clock.waited())));
                return Err(EwError::ChunkTimeout);
            }
            PollStep::Disconnected => {
                note_map_failure("channel disconnect", &"callback dropped before firing");
                return Err(EwError::DeviceLost(
                    "readback channel disconnected unexpectedly".to_string(),
                ));
            }
        }
    }
}

/// `waited` in milliseconds, saturating.
#[cfg(not(target_arch = "wasm32"))]
fn waited_ms(waited: std::time::Duration) -> u64 {
    u64::try_from(waited.as_millis()).unwrap_or(u64::MAX)
}

/// How long a native readback waits for a chunk whose deadline is `deadline_ms`
/// (`clock::chunk_deadline_ms`, ten seconds for a scene's first chunk): that long, and never
/// less than `compute::GPU_WAIT_TIMEOUT`.
#[cfg(not(target_arch = "wasm32"))]
fn native_wait(deadline_ms: f64) -> std::time::Duration {
    let floor = crate::renderer::gpu::compute::GPU_WAIT_TIMEOUT;
    std::time::Duration::try_from_secs_f64(deadline_ms / 1000.0)
        .map_or(floor, |deadline| deadline.max(floor))
}

/// Reads `count` `f32`s from a mappable staging buffer on wasm32.
///
/// # Errors
///
/// [`EwError::ChunkTimeout`] if the browser's `mapAsync` callback does not fire before the
/// chunk deadline, or [`EwError::DeviceLost`] if the mapping fails or its callback is dropped.
#[cfg(target_arch = "wasm32")]
pub(in crate::renderer) async fn map_read(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    count: usize,
    deadline: &ReadDeadline,
) -> Result<Vec<f32>, EwError> {
    map_read_cancellable(
        device,
        queue,
        buffer,
        count,
        super::accumulate::Cancellation::default(),
        deadline,
    )
    .await
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) async fn map_read_cancellable(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    count: usize,
    cancel: super::accumulate::Cancellation<'_>,
    deadline: &ReadDeadline,
) -> Result<Vec<f32>, EwError> {
    cancel.check()?;
    let result = map_read(device, queue, buffer, count, deadline).await?;
    cancel.check()?;
    Ok(result)
}

#[cfg(target_arch = "wasm32")]
pub(super) async fn map_read_cancellable(
    _device: &wgpu::Device,
    _queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    count: usize,
    cancel: super::accumulate::Cancellation<'_>,
    deadline: &ReadDeadline,
) -> Result<Vec<f32>, EwError> {
    cancel.check()?;
    if count == 0 {
        return Ok(Vec::new());
    }
    if floats_bytes(count) > buffer.size() {
        return Err(staging_too_small(buffer, count));
    }
    crate::renderer::gpu::async_readback::with_registered_map(
        || buffer.unmap(),
        || {
            let (tx, rx) = futures_channel::oneshot::channel();
            buffer
                .slice(..floats_bytes(count))
                .map_async(wgpu::MapMode::Read, move |result| {
                    let _ = tx.send(result);
                });
            let deadline_ms = deadline.ms;
            async move {
                let mut clock = TimerClock(super::clock::Instant::now());
                await_browser_mapping(rx, deadline_ms, cancel, &mut clock).await
            }
        },
        || mapped_copy(buffer, count),
    )
    .await
}

/// What the browser wait reads time from and races the map against.
#[cfg(any(test, target_arch = "wasm32"))]
trait BrowserWaitClock {
    /// Seconds since the wait began.
    fn elapsed_secs(&self) -> f64;
    /// `future`, or [`Raced::TimedOut`] after `wait_ms`.
    fn race<F>(&mut self, future: F, wait_ms: f64) -> impl Future<Output = Raced<F::Output>> + Send
    where
        F: Future + Send,
        F::Output: Send;
}

/// The browser's clock and timers.
#[cfg(target_arch = "wasm32")]
struct TimerClock(super::clock::Instant);

#[cfg(target_arch = "wasm32")]
impl BrowserWaitClock for TimerClock {
    fn elapsed_secs(&self) -> f64 {
        self.0.elapsed().as_secs_f64()
    }

    fn race<F>(&mut self, future: F, wait_ms: f64) -> impl Future<Output = Raced<F::Output>> + Send
    where
        F: Future + Send,
        F::Output: Send,
    {
        super::clock::race_deadline(future, wait_ms)
    }
}

/// Waits for `completion` for at most `deadline_ms`, in slices of 16 ms when the pass can be
/// cancelled. An `Err` of `completion` is a mapping callback dropped before it fired.
#[cfg(any(test, target_arch = "wasm32"))]
async fn await_browser_mapping<E: Send>(
    completion: impl Future<Output = Result<Result<(), wgpu::BufferAsyncError>, E>> + Send,
    deadline_ms: f64,
    cancel: super::accumulate::Cancellation<'_>,
    clock: &mut impl BrowserWaitClock,
) -> Result<(), EwError> {
    let mut completion = std::pin::pin!(completion);
    loop {
        cancel.check()?;
        let remaining_ms = clock.elapsed_secs().mul_add(-1000.0, deadline_ms);
        if remaining_ms <= 0.0 {
            note_timeout(None);
            return Err(EwError::ChunkTimeout);
        }
        let wait_ms = if cancel.can_cancel() {
            remaining_ms.min(16.0)
        } else {
            remaining_ms
        };
        match clock.race(completion.as_mut(), wait_ms).await {
            Raced::TimedOut => {}
            Raced::Done(Err(_)) => {
                return Err(async_map_error(
                    "channel disconnect",
                    "buffer-mapping callback was dropped before firing",
                ));
            }
            Raced::Done(Ok(Err(error))) => {
                return Err(async_map_error(
                    "map failure",
                    &format!("wgpu buffer mapping failed: {error}"),
                ));
            }
            Raced::Done(Ok(Ok(()))) => return cancel.check(),
        }
    }
}

#[cfg(any(test, target_arch = "wasm32"))]
fn async_map_error(what: &str, detail: &str) -> EwError {
    note_map_failure(what, &detail);
    EwError::DeviceLost(detail.to_owned())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod browser_tests;

#[cfg(test)]
mod tests {
    #[test]
    fn the_wasm_readback_notes_a_dropped_callback_for_the_tracer() {
        use super::{EwError, async_map_error};
        use crate::renderer::gpu::event_wavefront::diagnostics::probe;

        probe::reset();
        let error = async_map_error("channel disconnect", "callback disappeared");
        assert!(matches!(error, EwError::DeviceLost(ref text) if text == "callback disappeared"));
        assert_eq!(probe::map_failures(), ["channel disconnect"]);
    }

    #[cfg(not(target_arch = "wasm32"))]
    mod native {
        use std::{
            sync::mpsc::{TryRecvError, channel},
            time::Duration,
        };

        use super::super::{
            EwError, MapWaitClock, POLL_PAUSE, PollStep, SystemClock, await_mapping, native_wait,
            poll_step,
        };
        use crate::renderer::gpu::event_wavefront::{clock::chunk_deadline_ms, diagnostics::probe};

        /// A wait clock that only advances when the wait pauses, and whose mapping callback
        /// fires once `answers_at` has passed.
        struct FakeClock {
            now: Duration,
            answers_at: Duration,
            answer: std::sync::mpsc::Sender<Result<(), wgpu::BufferAsyncError>>,
        }

        impl MapWaitClock for FakeClock {
            fn waited(&self) -> Duration {
                self.now
            }

            fn pause(&mut self, pause: Duration) {
                self.now += pause;
                if self.now >= self.answers_at {
                    self.answer.send(Ok(())).expect("the receiver is alive");
                }
            }
        }

        /// Waits for a chunk of `deadline_ms` whose map answers at `answers_at`.
        fn fake_wait(deadline_ms: f64, answers_at: Duration) -> Result<(), EwError> {
            let (answer, rx) = channel();
            let mut clock = FakeClock {
                now: Duration::ZERO,
                answers_at,
                answer,
            };
            await_mapping(&rx, native_wait(deadline_ms), &mut clock, |_| Ok(()))
        }

        /// The wait ends at the deadline it is given, on a manual clock: a first
        /// chunk (10 s) completes at 5 s and a stalled measured chunk (4 s native) times out, in
        /// either order. A wait that ignores its argument fails one of the two.
        #[test]
        fn each_chunk_waits_for_its_own_deadline() {
            let first = chunk_deadline_ms(None, 1000);
            let measured = chunk_deadline_ms(Some(100.0), 1000);
            assert_eq!(native_wait(first), Duration::from_secs(10));
            assert_eq!(native_wait(measured), Duration::from_secs(4));
            let five = Duration::from_secs(5);
            let never = Duration::from_hours(1);
            for first_runs_first in [true, false] {
                let stalled = || fake_wait(measured, never);
                let early = (!first_runs_first).then(stalled);
                let done = fake_wait(first, five);
                let late = early.unwrap_or_else(stalled);
                assert!(done.is_ok(), "{done:?}");
                assert!(matches!(late, Err(EwError::ChunkTimeout)), "{late:?}");
            }
        }

        /// One empty look at the channel waits a short, nonzero pause (no spin), the end
        /// of the wait is a timeout, a dropped callback is a disconnect and an answer is done.
        #[test]
        fn an_empty_poll_waits_and_a_disconnect_ends_the_wait() {
            let wait = Duration::from_secs(10);
            let PollStep::Wait(pause) =
                poll_step::<u8>(Err(TryRecvError::Empty), Duration::ZERO, wait)
            else {
                panic!("an empty channel with time left must wait");
            };
            assert!(
                pause > Duration::ZERO && pause <= Duration::from_millis(1),
                "{pause:?}"
            );
            assert_eq!(pause, POLL_PAUSE);
            assert_eq!(
                poll_step::<u8>(Err(TryRecvError::Empty), wait, wait),
                PollStep::TimedOut
            );
            assert_eq!(
                poll_step::<u8>(Err(TryRecvError::Empty), wait * 2, wait),
                PollStep::TimedOut
            );
            assert_eq!(
                poll_step::<u8>(Err(TryRecvError::Disconnected), Duration::ZERO, wait),
                PollStep::Disconnected
            );
            assert_eq!(poll_step(Ok(7u8), Duration::ZERO, wait), PollStep::Done(7));
        }

        /// A mapping callback dropped without firing ends the wait with a lost device and
        /// writes the tracer event; an answer ends it at once and a spent wait is a timeout.
        #[test]
        fn a_disconnected_map_channel_is_noted_for_the_tracer() {
            probe::reset();
            let (tx, rx) = channel::<Result<(), wgpu::BufferAsyncError>>();
            drop(tx);
            let minute = Duration::from_secs(60);
            let result = await_mapping(&rx, minute, &mut SystemClock::start(), |_| Ok(()));
            assert!(matches!(result, Err(EwError::DeviceLost(_))), "{result:?}");
            assert_eq!(probe::map_failures(), vec!["channel disconnect".to_owned()]);

            probe::reset();
            let (tx, rx) = channel::<Result<(), wgpu::BufferAsyncError>>();
            tx.send(Ok(())).expect("the receiver is alive");
            assert!(await_mapping(&rx, minute, &mut SystemClock::start(), |_| Ok(())).is_ok());
            assert_eq!(probe::map_failures(), [] as [String; 0]);

            let (_tx, rx) = channel::<Result<(), wgpu::BufferAsyncError>>();
            let result = await_mapping(&rx, Duration::ZERO, &mut SystemClock::start(), |_| Ok(()));
            assert!(matches!(result, Err(EwError::ChunkTimeout)), "{result:?}");
        }
    }
}
