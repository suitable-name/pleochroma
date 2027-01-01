//! Time source and per-chunk deadline for the event wavefront renderer.
//!
//! `std::time::Instant::now()` panics on `wasm32-unknown-unknown`, so the wasm target
//! uses `web_time::Instant` (backed by `performance.now()`), which has the same API. The
//! chunk-time EMA and the ~30 ms chunk target therefore work in the browser exactly as
//! they do natively.
//!
//! [`race_deadline`] only takes effect on wasm32. Native readback bounds its own poll loop by
//! the same deadline, never shorter than `compute::GPU_WAIT_TIMEOUT`, so there it is a plain
//! `await`.
//!
//! A chunk's deadline is a value ([`ReadDeadline`]) computed when the chunk is submitted and
//! handed to the map that reads it, so no renderer can change the wait of another.

use super::accumulate::CHUNK_TIMING_EMA_ALPHA;

#[cfg(not(target_arch = "wasm32"))]
pub use std::time::Instant;
#[cfg(target_arch = "wasm32")]
pub use web_time::Instant;

/// Floor of the per-chunk deadline in milliseconds, see [`chunk_deadline_ms`].
pub const MIN_CHUNK_DEADLINE_MS: f64 = 2000.0;

/// Multiple of the EMA-predicted chunk time that is still accepted as "slow but alive".
pub const CHUNK_DEADLINE_EMA_FACTOR: f64 = 20.0;

/// Deadline for a chunk dispatched before any EMA exists. The first chunk may include
/// driver-side pipeline compilation that the staged `GpuCompile` probe did not cover.
pub const FIRST_CHUNK_DEADLINE_MS: f64 = 10_000.0;

/// Deadline for one chunk in milliseconds: `max(2000, 20 x predicted chunk time)`, or
/// [`FIRST_CHUNK_DEADLINE_MS`] when no timing measurement exists yet.
#[must_use]
pub fn chunk_deadline_ms(ema_ns_per_tuple: Option<f64>, chunk_rays: usize) -> f64 {
    ema_ns_per_tuple
        .filter(|v| v.is_finite() && *v > 0.0)
        .map_or(FIRST_CHUNK_DEADLINE_MS, |ns| {
            (ns * chunk_rays as f64 * 1.0e-6 * CHUNK_DEADLINE_EMA_FACTOR).max(MIN_CHUNK_DEADLINE_MS)
        })
}

/// Folds a new per-tuple measurement into the exponential moving average.
#[must_use]
pub fn blend_ema(previous: Option<f64>, ns_per_tuple: f64) -> f64 {
    previous.map_or(ns_per_tuple, |ema| {
        let fresh = CHUNK_TIMING_EMA_ALPHA * ns_per_tuple;
        let kept = (1.0 - CHUNK_TIMING_EMA_ALPHA) * ema;
        fresh + kept
    })
}

/// The estimate after a chunk of `chunk_rays` rays finished in `elapsed_ns`.
///
/// The first chunk of a session (`first_of_session`) carries pipeline warm-up and first-use
/// driver cost, which is not the cost of a chunk: it leaves `previous` as it was, so the sizing
/// of the following chunks is not seeded by it. A chunk without rays does the same.
#[must_use]
pub fn ema_after_chunk(
    previous: Option<f64>,
    first_of_session: bool,
    elapsed_ns: f64,
    chunk_rays: usize,
) -> Option<f64> {
    if first_of_session || chunk_rays == 0 {
        return previous;
    }
    Some(blend_ema(previous, elapsed_ns / chunk_rays as f64))
}

/// The estimate after a chunk of `chunk_rays` rays ran for `elapsed_ns` without finishing.
///
/// Its wall time per ray is a lower bound of the real cost, so the estimate never drops below it
/// and the next call sizes its first chunk to finish. A chunk without rays or a nonfinite time
/// leaves `previous` as it was.
#[must_use]
pub fn timeout_ema(previous: Option<f64>, elapsed_ns: f64, chunk_rays: usize) -> Option<f64> {
    if chunk_rays == 0 {
        return previous;
    }
    let ns_per_tuple = elapsed_ns / chunk_rays as f64;
    if !ns_per_tuple.is_finite() || ns_per_tuple <= 0.0 {
        return previous;
    }
    Some(previous.map_or(ns_per_tuple, |ema| ema.max(ns_per_tuple)))
}

/// The estimate after a chunk failed with `error`: a [`EwError::ChunkTimeout`] folds in its wall
/// time ([`timeout_ema`]); any other error says nothing about the cost and leaves `previous`.
#[must_use]
pub fn ema_after_failure(
    previous: Option<f64>,
    error: &super::EwError,
    elapsed_ns: f64,
    chunk_rays: usize,
) -> Option<f64> {
    if matches!(error, super::EwError::ChunkTimeout) {
        timeout_ema(previous, elapsed_ns, chunk_rays)
    } else {
        previous
    }
}

/// The deadline of one chunk's readback ([`chunk_deadline_ms`] at its submission).
#[derive(Clone)]
pub(in crate::renderer) struct ReadDeadline {
    /// The deadline in milliseconds.
    pub(in crate::renderer) ms: f64,
    /// What the maps of one test renderer report and obey.
    #[cfg(test)]
    pub(in crate::renderer) probe: Option<std::sync::Arc<MapProbe>>,
}

impl ReadDeadline {
    /// A deadline of `ms` milliseconds, for a path without a timing estimate (the browser's
    /// Ray-Traced chunk).
    #[cfg(any(test, target_arch = "wasm32"))]
    pub(in crate::renderer) const fn new(ms: f64) -> Self {
        Self {
            ms,
            #[cfg(test)]
            probe: None,
        }
    }
}

/// Test seam of the native maps of one renderer.
#[cfg(test)]
#[derive(Default)]
pub(in crate::renderer) struct MapProbe {
    /// The wait each map applied, in milliseconds.
    pub(in crate::renderer) waits_ms: std::sync::Mutex<Vec<f64>>,
    /// Runs at the next map, between the pass's preflight and the completion; that map then
    /// fails.
    pub(in crate::renderer) fault: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

/// Outcome of [`race_deadline`].
pub enum Raced<T> {
    /// The future finished first.
    Done(T),
    /// The deadline fired first; the future was dropped.
    TimedOut,
}

/// Native: readback is bounded by its own poll loop, so this is a plain `await`.
#[cfg(not(target_arch = "wasm32"))]
pub async fn race_deadline<F: std::future::Future>(fut: F, _deadline_ms: f64) -> Raced<F::Output> {
    Raced::Done(fut.await)
}

/// wasm32: races `fut` against a `setTimeout` timer of `deadline_ms`.
///
/// If no `setTimeout` exists in the global scope the future is simply awaited.
#[cfg(target_arch = "wasm32")]
pub async fn race_deadline<F: std::future::Future>(fut: F, deadline_ms: f64) -> Raced<F::Output> {
    use std::{future::Future, pin::Pin, task::Poll};

    let (tx, mut rx) = futures_channel::oneshot::channel::<()>();
    let Some(timer) = schedule_timeout(deadline_ms, tx) else {
        return Raced::Done(fut.await);
    };
    let mut fut = std::pin::pin!(fut);
    let out = std::future::poll_fn(|cx| {
        if let Poll::Ready(value) = fut.as_mut().poll(cx) {
            return Poll::Ready(Raced::Done(value));
        }
        if Pin::new(&mut rx).poll(cx).is_ready() {
            return Poll::Ready(Raced::TimedOut);
        }
        Poll::Pending
    })
    .await;
    // The timer is released here when the future finished or fired; if the caller drops this
    // future while it is pending, the guard releases it as well.
    drop(timer);
    out
}

/// The callbacks that are alive, by key. A key counts up and is never reused, so a key the table
/// handed out names that callback or nothing, never a later one.
///
/// The table owns what a timer's callback needs to stay alive; the timer's guard holds only the
/// key, which keeps the guard (and the future that holds it) `Send`.
#[cfg(any(target_arch = "wasm32", test))]
struct CallbackTable<C> {
    next: u64,
    slots: std::collections::BTreeMap<u64, C>,
}

#[cfg(any(target_arch = "wasm32", test))]
impl<C> CallbackTable<C> {
    /// An empty table.
    const fn new() -> Self {
        Self {
            next: 0,
            slots: std::collections::BTreeMap::new(),
        }
    }

    /// Stores `callback` and returns its key.
    fn insert(&mut self, callback: C) -> u64 {
        let key = self.next;
        self.next += 1;
        self.slots.insert(key, callback);
        key
    }

    /// The callback stored under `key`.
    fn get(&self, key: u64) -> Option<&C> {
        self.slots.get(&key)
    }

    /// Takes the callback stored under `key` out of the table.
    fn remove(&mut self, key: u64) -> Option<C> {
        self.slots.remove(&key)
    }

    /// How many callbacks are stored.
    #[cfg(test)]
    fn len(&self) -> usize {
        self.slots.len()
    }
}

/// What a timer guard needs from the host that scheduled the timer.
#[cfg(any(target_arch = "wasm32", test))]
trait TimerHost {
    /// Cancels the timer `timer_id`.
    fn clear(timer_id: f64);
    /// Frees the callback stored under `key`.
    fn release(key: u64);
}

/// A scheduled timer: the key of its callback and the id of the timer. Dropping the guard clears
/// the timer first and then frees the callback, so a callback that never ran is freed
/// and a timer never fires into a freed callback (which wasm-bindgen reports as "closure invoked
/// after being dropped"), whether the future finished first, the timer fired, or the future was
/// dropped while pending. A callback that fired is freed here too, never by itself.
///
/// The guard holds two numbers, so it is `Send`.
#[cfg(any(target_arch = "wasm32", test))]
struct TimerGuard<H: TimerHost> {
    key: u64,
    timer_id: f64,
    host: std::marker::PhantomData<fn() -> H>,
}

#[cfg(any(target_arch = "wasm32", test))]
impl<H: TimerHost> TimerGuard<H> {
    /// The guard of the timer `timer_id` whose callback is stored under `key`.
    const fn new(key: u64, timer_id: f64) -> Self {
        Self {
            key,
            timer_id,
            host: std::marker::PhantomData,
        }
    }
}

#[cfg(any(target_arch = "wasm32", test))]
impl<H: TimerHost> Drop for TimerGuard<H> {
    fn drop(&mut self) {
        H::clear(self.timer_id);
        H::release(self.key);
    }
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    /// The JS closures of the scheduled timers. A closure is a handle to the JS side and is not
    /// `Send`, so the table owns them and the guards name them by key.
    static TIMER_CALLBACKS: std::cell::RefCell<
        CallbackTable<wasm_bindgen::closure::Closure<dyn FnMut()>>,
    > = const { std::cell::RefCell::new(CallbackTable::new()) };
}

/// The browser's timers: `setTimeout` and `clearTimeout` of the global scope, and the closures
/// of [`TIMER_CALLBACKS`].
#[cfg(target_arch = "wasm32")]
struct BrowserTimers;

#[cfg(target_arch = "wasm32")]
impl TimerHost for BrowserTimers {
    fn clear(timer_id: f64) {
        use wasm_bindgen::{JsCast, JsValue};

        let global = js_sys::global();
        if let Some(clear) = js_sys::Reflect::get(&global, &JsValue::from_str("clearTimeout"))
            .ok()
            .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
        {
            let _ = clear.call1(&global, &JsValue::from_f64(timer_id));
        }
    }

    fn release(key: u64) {
        // Taken out of the table first, so the closure drops outside the table's borrow.
        let callback = TIMER_CALLBACKS.with(|table| table.borrow_mut().remove(key));
        drop(callback);
    }
}

/// Schedules the timeout: the callback sends on `tx` once. The callback lives in
/// [`TIMER_CALLBACKS`] and the guard keeps only its key and the numeric timer id, so the future
/// of [`race_deadline`] holds no JS handle across an await (it is `Send`). Dropping the guard
/// clears the timer and frees the callback, whether the timer fired or not.
#[cfg(target_arch = "wasm32")]
fn schedule_timeout(
    deadline_ms: f64,
    tx: futures_channel::oneshot::Sender<()>,
) -> Option<TimerGuard<BrowserTimers>> {
    use wasm_bindgen::{JsCast, JsValue, closure::Closure};

    let global = js_sys::global();
    let set_timeout = js_sys::Reflect::get(&global, &JsValue::from_str("setTimeout"))
        .ok()?
        .dyn_into::<js_sys::Function>()
        .ok()?;
    let callback = Closure::once(move || {
        let _ = tx.send(());
    });
    let key = TIMER_CALLBACKS.with(|table| table.borrow_mut().insert(callback));
    let timer_id = TIMER_CALLBACKS.with(|table| {
        let table = table.borrow();
        let callback = table.get(key)?;
        set_timeout
            .call2(
                &global,
                callback.as_ref(),
                &JsValue::from_f64(deadline_ms.max(1.0)),
            )
            .ok()?
            .as_f64()
    });
    let Some(timer_id) = timer_id else {
        BrowserTimers::release(key);
        return None;
    };
    Some(TimerGuard::new(key, timer_id))
}

/// The future of [`race_deadline`] is `Send` when the raced future is.
#[cfg(target_arch = "wasm32")]
const _: fn() = || {
    const fn assert_send<T: Send>(_: &T) {}
    assert_send(&race_deadline(std::future::ready(()), 1.0));
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadline_floors_at_two_seconds_and_scales_with_ema() {
        assert!((chunk_deadline_ms(None, 1000) - FIRST_CHUNK_DEADLINE_MS).abs() < 1e-9);
        // 100 ns/tuple x 1000 rays = 0.1 ms predicted; 20x = 2 ms -> floor.
        assert!((chunk_deadline_ms(Some(100.0), 1000) - MIN_CHUNK_DEADLINE_MS).abs() < 1e-9);
        // 1000 ns x 1e6 rays = 1000 ms predicted; 20x = 20000 ms.
        let big = chunk_deadline_ms(Some(1000.0), 1_000_000);
        assert!((big - 20_000.0).abs() < 1e-6, "got {big}");
        assert!((chunk_deadline_ms(Some(f64::NAN), 10) - FIRST_CHUNK_DEADLINE_MS).abs() < 1e-9);
        assert!((chunk_deadline_ms(Some(-1.0), 10) - FIRST_CHUNK_DEADLINE_MS).abs() < 1e-9);
    }

    #[test]
    fn ema_blend_seeds_then_smooths() {
        assert!((blend_ema(None, 50.0) - 50.0).abs() < 1e-12);
        let next = blend_ema(Some(100.0), 200.0);
        // The expected value is written out as the blend's own formula.
        let fresh = CHUNK_TIMING_EMA_ALPHA * 200.0;
        let kept = (1.0 - CHUNK_TIMING_EMA_ALPHA) * 100.0;
        let expected = fresh + kept;
        assert!((next - expected).abs() < 1e-12);
    }

    /// A chunk that timed out seeds the estimate with its own cost per ray, and a later, cheaper
    /// measurement never lowers it; degenerate inputs leave the estimate alone.
    #[test]
    fn a_timed_out_chunk_sets_a_pessimistic_estimate() {
        // 10 s over a million rays: 10 000 ns per ray, which sizes the next chunk to the target
        // time instead of the million-ray first dispatch.
        let seeded = timeout_ema(None, 10.0e9, 1_000_000).expect("a timed-out chunk seeds");
        assert!((seeded - 10_000.0).abs() < 1e-9, "got {seeded}");
        let next = crate::renderer::gpu::event_wavefront::next_chunk_pixels(
            Some(seeded),
            usize::MAX,
            1,
            usize::MAX,
        );
        assert!(next < 100_000, "the next chunk is {next} pixels");
        assert_eq!(
            timeout_ema(Some(20_000.0), 10.0e9, 1_000_000),
            Some(20_000.0)
        );
        assert_eq!(timeout_ema(Some(5.0), 10.0e9, 1_000_000), Some(10_000.0));
        assert_eq!(timeout_ema(Some(5.0), 1.0, 0), Some(5.0));
        assert_eq!(timeout_ema(None, f64::NAN, 10), None);
    }

    /// The renderer's failure hook (`note_chunk_failure` calls this) seeds the estimate
    /// after a timeout and leaves it alone after any other error.
    #[test]
    fn only_a_chunk_timeout_changes_the_estimate() {
        use crate::renderer::gpu::event_wavefront::EwError;

        let timeout = ema_after_failure(None, &EwError::ChunkTimeout, 10.0e9, 1_000_000);
        assert_eq!(timeout, timeout_ema(None, 10.0e9, 1_000_000));
        assert_eq!(timeout, Some(10_000.0));
        let lost = EwError::DeviceLost("lost".to_owned());
        assert_eq!(ema_after_failure(None, &lost, 10.0e9, 1_000_000), None);
        assert_eq!(
            ema_after_failure(Some(7.0), &lost, 10.0e9, 1_000_000),
            Some(7.0)
        );
    }

    /// The first chunk of a session never seeds the estimate; every later chunk folds in.
    #[test]
    fn the_first_chunk_of_a_session_does_not_seed_the_estimate() {
        // A warm-up chunk of 1e9 ns over 1000 rays would be 1e6 ns per ray.
        assert_eq!(ema_after_chunk(None, true, 1.0e9, 1000), None);
        assert_eq!(ema_after_chunk(Some(7.0), true, 1.0e9, 1000), Some(7.0));
        // The next chunk seeds with its own cost, undiluted by the warm-up.
        assert_eq!(ema_after_chunk(None, false, 5.0e5, 1000), Some(500.0));
        let blended = ema_after_chunk(Some(100.0), false, 2.0e5, 1000).expect("a chunk folds in");
        assert!((blended - blend_ema(Some(100.0), 200.0)).abs() < 1e-12);
        assert_eq!(ema_after_chunk(Some(5.0), false, 1.0, 0), Some(5.0));
    }

    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    /// A table frees exactly the callback that is removed, never lends a key twice, and
    /// reports what it holds.
    #[test]
    fn a_callback_table_frees_exactly_the_removed_callback() {
        let (a, b) = (Rc::new(()), Rc::new(()));
        let mut table = CallbackTable::new();
        let key_a = table.insert(Rc::clone(&a));
        let key_b = table.insert(Rc::clone(&b));
        assert_ne!(key_a, key_b);
        assert_eq!((Rc::strong_count(&a), Rc::strong_count(&b)), (2, 2));
        let removed = table.remove(key_a).expect("the callback is stored");
        drop(removed);
        assert_eq!((Rc::strong_count(&a), Rc::strong_count(&b)), (1, 2));
        assert_eq!(table.len(), 1);
        assert!(table.remove(key_a).is_none());
        let key_c = table.insert(Rc::new(()));
        assert!(key_c != key_a && key_c != key_b, "a key was lent twice");
    }

    /// A call the test host received.
    #[derive(Debug, PartialEq)]
    enum Call {
        Clear(f64),
        Release(u64),
    }

    thread_local! {
        /// The calls the test host received, in order, and its callbacks.
        static LOG: RefCell<Vec<Call>> = const { RefCell::new(Vec::new()) };
        static TABLE: RefCell<CallbackTable<Rc<Cell<u32>>>> =
            const { RefCell::new(CallbackTable::new()) };
    }

    /// A host that records `clear` and `release` calls and frees through [`TABLE`], like the
    /// browser's host does through its own table.
    struct Recorded;

    impl TimerHost for Recorded {
        fn clear(timer_id: f64) {
            LOG.with_borrow_mut(|log| log.push(Call::Clear(timer_id)));
        }

        fn release(key: u64) {
            LOG.with_borrow_mut(|log| log.push(Call::Release(key)));
            let freed = TABLE.with_borrow_mut(|table| table.remove(key));
            drop(freed);
        }
    }

    /// Arms a timer on [`Recorded`]: stores a callback and builds the guard with the constructor
    /// the browser's scheduler uses.
    fn armed(timer_id: f64) -> (TimerGuard<Recorded>, u64, Rc<Cell<u32>>) {
        LOG.with_borrow_mut(Vec::clear);
        let callback = Rc::new(Cell::new(0));
        let key = TABLE.with_borrow_mut(|table| table.insert(Rc::clone(&callback)));
        (TimerGuard::new(key, timer_id), key, callback)
    }

    /// A guard that is dropped, as when the caller drops the pending race future, clears
    /// the timer first and then frees its callback; nothing is left in the table.
    #[test]
    fn a_dropped_timer_guard_clears_its_timer_then_frees_its_callback() {
        let (guard, key, callback) = armed(41.0);
        assert_eq!(Rc::strong_count(&callback), 2);
        assert!(
            LOG.with_borrow(Vec::is_empty),
            "nothing happens before the drop"
        );
        drop(guard);
        LOG.with_borrow(|log| assert_eq!(*log, [Call::Clear(41.0), Call::Release(key)]));
        assert_eq!(TABLE.with_borrow(CallbackTable::len), 0);
        assert_eq!(Rc::strong_count(&callback), 1);
        assert_eq!(callback.get(), 0, "the callback never ran");
    }

    /// A timer that fired is freed by its guard too: the fired callback does not remove
    /// itself from the table.
    #[test]
    fn a_fired_timer_is_freed_by_its_guard_too() {
        let (guard, key, callback) = armed(7.0);
        TABLE.with_borrow(|table| {
            let stored = table.get(key).expect("the callback is stored");
            stored.set(stored.get() + 1);
        });
        assert_eq!(callback.get(), 1, "the timer fired");
        assert_eq!(
            TABLE.with_borrow(CallbackTable::len),
            1,
            "the fired callback stays"
        );
        drop(guard);
        LOG.with_borrow(|log| assert_eq!(*log, [Call::Clear(7.0), Call::Release(key)]));
        assert_eq!(TABLE.with_borrow(CallbackTable::len), 0);
        assert_eq!(Rc::strong_count(&callback), 1);
    }

    /// The guard holds two numbers, so the future that holds it is `Send`.
    #[test]
    fn a_timer_guard_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<TimerGuard<Recorded>>();
    }

    /// The browser's part of this file is not compiled by the host gate; its text keeps
    /// the table of closures and the guard of the browser host, and has neither a closure that
    /// frees itself after its call nor a leaked one.
    #[test]
    fn the_browser_timer_keeps_its_closures_in_the_table() {
        let source = include_str!("clock.rs").replace("\r\n", "\n");
        let production = source
            .split("\n#[cfg(test)]\nmod tests {")
            .next()
            .expect("the file has a production part");
        assert!(production.contains("TIMER_CALLBACKS"));
        assert!(production.contains("TimerGuard<BrowserTimers>"));
        assert!(!production.contains("once_into_js"));
        assert!(!production.contains(".forget()"));
    }
}
