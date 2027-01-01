//! The browser wait loop, driven on the host by a manual clock.

use std::{
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    task::{Context, Poll},
};

use super::{BrowserWaitClock, EwError, Raced, await_browser_mapping};
use crate::renderer::gpu::{
    async_readback::with_registered_map,
    event_wavefront::{accumulate::Cancellation, diagnostics::probe},
};

/// What the fake browser delivered and saw of one map.
#[derive(Default)]
struct Map {
    delivered: AtomicBool,
    polls: AtomicU32,
    dropped: AtomicBool,
    released: AtomicU32,
}

/// The completion of a map: pending until delivered, then `Ok` or, for a dropped sender,
/// `Err`.
struct Completion {
    map: Arc<Map>,
    sender_dropped: bool,
}

impl Future for Completion {
    type Output = Result<Result<(), wgpu::BufferAsyncError>, ()>;

    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
        self.map.polls.fetch_add(1, Ordering::Relaxed);
        if !self.map.delivered.load(Ordering::Relaxed) {
            return Poll::Pending;
        }
        Poll::Ready(if self.sender_dropped {
            Err(())
        } else {
            Ok(Ok(()))
        })
    }
}

impl Drop for Completion {
    fn drop(&mut self) {
        self.map.dropped.store(true, Ordering::Relaxed);
    }
}

/// A clock that only advances inside a race; the map's event happens at `event_at_ms`.
struct Manual {
    now_ms: f64,
    event_at_ms: Option<f64>,
    races: u32,
    map: Arc<Map>,
}

impl BrowserWaitClock for Manual {
    fn elapsed_secs(&self) -> f64 {
        self.now_ms / 1000.0
    }

    fn race<F>(&mut self, future: F, wait_ms: f64) -> impl Future<Output = Raced<F::Output>> + Send
    where
        F: Future + Send,
        F::Output: Send,
    {
        self.races += 1;
        assert!(self.races <= 32, "the wait does not end");
        let fires = self.event_at_ms.filter(|at| *at <= self.now_ms + wait_ms);
        let now = &mut self.now_ms;
        let map = Arc::clone(&self.map);
        let mut future = Box::pin(future);
        std::future::poll_fn(move |cx| {
            if let Poll::Ready(value) = future.as_mut().poll(cx) {
                return Poll::Ready(Raced::Done(value));
            }
            let delivered = map.delivered.load(Ordering::Relaxed);
            if let Some(at) = fires.filter(|_| !delivered) {
                *now = at;
                map.delivered.store(true, Ordering::Relaxed);
                cx.waker().wake_by_ref();
                return Poll::Pending;
            }
            *now += wait_ms;
            Poll::Ready(Raced::TimedOut)
        })
    }
}

/// The whole browser wait of one map: deadline, event time and whether the event is a dropped
/// sender. Returns the outcome, the map's record and the races run.
async fn wait(
    deadline_ms: f64,
    event_at_ms: Option<f64>,
    sender_dropped: bool,
    cancel: Cancellation<'_>,
) -> (Result<(), EwError>, Arc<Map>, u32) {
    let map = Arc::new(Map::default());
    let mut clock = Manual {
        now_ms: 0.0,
        event_at_ms,
        races: 0,
        map: Arc::clone(&map),
    };
    let completion = Completion {
        map: Arc::clone(&map),
        sender_dropped,
    };
    let result = with_registered_map(
        || {
            map.released.fetch_add(1, Ordering::Relaxed);
        },
        || await_browser_mapping(completion, deadline_ms, cancel, &mut clock),
        || Ok(()),
    )
    .await;
    (result, map, clock.races)
}

/// A callback dropped after the first pending poll ends the wait at once with one
/// tracer event, one release and nothing left scheduled; a late success and a map that never
/// answers are the controls.
#[test]
fn a_dropped_callback_ends_the_browser_wait_at_once() {
    probe::reset();
    let (result, map, races) =
        pollster::block_on(wait(10_000.0, Some(3.0), true, Cancellation::default()));
    assert!(
        matches!(result, Err(EwError::DeviceLost(ref text)) if text.contains("dropped")),
        "{result:?}"
    );
    assert_eq!(probe::map_failures(), ["channel disconnect"]);
    assert_eq!(races, 1, "nothing is scheduled after the disconnect");
    assert_eq!(map.polls.load(Ordering::Relaxed), 2);
    assert_eq!(map.released.load(Ordering::Relaxed), 1);
    assert!(
        map.dropped.load(Ordering::Relaxed),
        "the callback was leaked"
    );

    probe::reset();
    let flag = AtomicBool::new(false);
    let cancel = Cancellation::watching(&flag);
    let (result, map, races) = pollster::block_on(wait(100.0, Some(40.0), false, cancel));
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(races, 3, "two empty slices of 16 ms, then the answer");
    assert_eq!(map.released.load(Ordering::Relaxed), 1);

    let (result, map, _) = pollster::block_on(wait(100.0, None, false, cancel));
    assert!(matches!(result, Err(EwError::ChunkTimeout)), "{result:?}");
    assert_eq!(map.released.load(Ordering::Relaxed), 1);
    assert!(map.dropped.load(Ordering::Relaxed));
    assert_eq!(probe::map_failures(), [] as [String; 0]);
}

/// Two browser waits keep their own deadlines: at 5 s the first chunk's (10 s)
/// completes and a measured chunk's (2 s) has timed out.
#[test]
fn each_browser_wait_keeps_its_own_deadline() {
    let (first, measured) = pollster::block_on(async {
        let first = wait(10_000.0, Some(5000.0), false, Cancellation::default());
        let measured = wait(2000.0, Some(5000.0), false, Cancellation::default());
        (first.await.0, measured.await.0)
    });
    assert!(first.is_ok(), "{first:?}");
    assert!(
        matches!(measured, Err(EwError::ChunkTimeout)),
        "{measured:?}"
    );
}
