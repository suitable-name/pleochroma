//! Deterministic scheduling and end-to-end admission tests without an adapter.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use glam::Vec3;

use super::{
    DECLINED_SAMPLES, Fake, Gate, GpuStream, Log, SAMPLES, StreamItem, StreamOutcome,
    TrySubmitError, chunk_sum, closed_gate, collect, id_of, item, open_gate, picture, run_stream,
    start, wait_gate, wait_until,
};
use crate::renderer::gpu_backend::{
    OutcomeSink, StreamSubmitter,
    callback_watchdog::{mode, report, silence_panic, supervise},
    turnstile::CHUNKS_PER_TURN,
};

struct OpenOnDrop<'a>(&'a Gate);

impl Drop for OpenOnDrop<'_> {
    fn drop(&mut self) {
        open_gate(self.0);
    }
}

fn run_ready_stream(ring: usize, sizes: &[(u32, u32)], waiter: bool) -> (Log, Vec<StreamOutcome>) {
    let gate = closed_gate();
    let mut fake = Fake::new(ring);
    fake.gate = Some(Arc::clone(&gate));
    fake.foreign.store(waiter, Ordering::Relaxed);
    let log = Arc::clone(&fake.log);
    let stream = start(fake, sizes.len(), Some((8, 8, SAMPLES)));
    let _release = OpenOnDrop(&gate);
    for (id, &(width, height)) in sizes.iter().enumerate() {
        stream
            .submit(item(id_of(id), width, height))
            .expect("each picture fits");
    }
    open_gate(&gate);
    let outcomes = collect(&stream, sizes.len());
    let _ = stream.close();
    (
        Arc::into_inner(log)
            .expect("only this test owns the log")
            .into_inner()
            .expect("log"),
        outcomes,
    )
}

#[test]
fn continuous_one_chunk_pictures_handoff_within_the_fifo_turn_budget() {
    let one_chunk = [(2, 2); 12];
    let mixed = [(2, 2), (4, 4), (2, 2), (8, 8)].repeat(3);
    for ring in 2..=4 {
        for sizes in [&one_chunk[..], &mixed[..]] {
            let (contended, outcomes) = run_ready_stream(ring, sizes, true);
            let (uncontended, reference) = run_ready_stream(ring, sizes, false);
            let completed: Vec<_> = contended
                .releases_at
                .iter()
                .copied()
                .filter(|&n| n > 0)
                .collect();
            let dispatches = contended.dispatches.len();
            assert!(dispatches > CHUNKS_PER_TURN);
            assert_eq!(completed.last(), Some(&dispatches));
            let gaps: Vec<_> = std::iter::once(0)
                .chain(completed.iter().copied())
                .zip(completed.iter().copied())
                .map(|(previous, next)| next - previous)
                .collect();
            assert!(gaps.iter().all(|&gap| gap <= CHUNKS_PER_TURN), "{gaps:?}");
            assert_eq!(
                uncontended.releases_at,
                [0, dispatches],
                "a warm backlog keeps its turn"
            );
            assert_eq!(
                uncontended.max_inflight, ring,
                "an uncontended ring remains full"
            );
            assert_eq!(
                (contended.slot_clashes, contended.release_with_inflight),
                (0, 0)
            );
            assert_eq!(contended.dispatches, uncontended.dispatches);
            for (id, (actual, expected)) in outcomes.iter().zip(&reference).enumerate() {
                let (
                    StreamOutcome::Done { id: got, accum, .. },
                    StreamOutcome::Done { accum: want, .. },
                ) = (actual, expected)
                else {
                    panic!("both runs must complete every picture")
                };
                assert_eq!(*got, id_of(id));
                assert_eq!(accum, want);
                assert_eq!(accum[0].x.to_bits(), chunk_sum(sizes[id].0, sizes[id].1));
            }
        }
    }
}

fn metered_stream(fake: Fake, slots: usize, bytes: usize) -> GpuStream {
    GpuStream::launch_with_budget(slots, bytes, None, move |rx, tx, shared| {
        let _ = run_stream(fake, Some((8, 8, DECLINED_SAMPLES)), rx, tx, shared);
    })
    .expect("start the fake stream")
}

#[test]
fn a_pending_head_and_queued_outcomes_share_the_same_byte_reservations() {
    let mut fake = Fake::new(4);
    let bind = closed_gate();
    let drain = closed_gate();
    fake.gate = Some(Arc::clone(&bind));
    fake.drain_gate = Some(Arc::clone(&drain));
    let log = Arc::clone(&fake.log);
    let pixel_bytes = size_of::<Vec3>();
    let reserved_pixels = 4 + 64 + 64 + 16 + 4;
    let stream = metered_stream(fake, 9, reserved_pixels * pixel_bytes);
    let _bind_guard = OpenOnDrop(&bind);
    let _drain_guard = OpenOnDrop(&drain);
    stream.submit(item(0, 2, 2)).expect("head");
    for id in 1..=2 {
        stream
            .submit(StreamItem::new(id, picture(8, 8), 0, 0))
            .expect("zero follower");
    }
    let cancel = Arc::new(AtomicBool::new(true));
    stream
        .submit(item(3, 4, 4).with_cancel(cancel))
        .expect("cancelled follower");
    stream
        .submit(StreamItem::new(4, picture(2, 2), 0, DECLINED_SAMPLES))
        .expect("declined follower");
    assert_eq!(
        stream.shared.budget.outstanding(),
        (5, reserved_pixels * pixel_bytes)
    );
    assert!(matches!(
        stream.submit(item(5, 2, 2)),
        Err(TrySubmitError::Full(_))
    ));
    assert!(matches!(
        stream.submit(item(99, 32, 32)),
        Err(TrySubmitError::TooLarge(_))
    ));

    open_gate(&bind);
    wait_until("followers to pass the pending head", || {
        stream.shared.taken.load(Ordering::SeqCst) == 5
            && log.lock().expect("scratch requests").scratch_requests.len() == 2
    });
    assert!(stream.outcomes().try_recv().is_err());
    assert_eq!(
        log.lock().expect("scratch requests").scratch_requests,
        [4, 4]
    );
    assert_eq!(
        stream.shared.budget.outstanding(),
        (5, reserved_pixels * pixel_bytes)
    );
    open_gate(&drain);

    let head = collect(&stream, 1);
    assert!(matches!(&head[0], StreamOutcome::Done { id: 0, accum, .. } if accum.capacity() == 4));
    assert_eq!(
        stream.shared.budget.outstanding(),
        (4, (reserved_pixels - 4) * pixel_bytes)
    );
    stream
        .submit(item(5, 2, 2))
        .expect("received head transfers four pixels of credit");
    let rest = collect(&stream, 5);
    assert_eq!(
        rest.iter().map(StreamOutcome::id).collect::<Vec<_>>(),
        [1, 2, 3, 4, 5]
    );
    for outcome in &rest[..2] {
        assert!(matches!(outcome, StreamOutcome::Done { accum, .. }
            if accum.len() == 64 && accum.capacity() == 64 && accum.iter().all(|&p| p == Vec3::ZERO)));
    }
    assert!(matches!(rest[2], StreamOutcome::Cancelled { .. }));
    assert!(matches!(rest[3], StreamOutcome::Declined { .. }));
    assert!(matches!(&rest[4], StreamOutcome::Done { accum, .. } if accum.capacity() == 4));
    assert_eq!(stream.shared.budget.outstanding(), (0, 0));
    assert_eq!(
        log.lock().expect("scratch requests").scratch_requests,
        [4, 4, 4]
    );
}

#[test]
fn losing_the_receiver_wakes_blocked_producers_and_releases_every_reservation() {
    let gate = closed_gate();
    let mut fake = Fake::new(3);
    fake.gate = Some(Arc::clone(&gate));
    let mut stream = metered_stream(fake, 2, 64 * size_of::<Vec3>());
    let _release = OpenOnDrop(&gate);
    let receiver = stream.take_outcomes();
    let shared = Arc::clone(&stream.shared);
    stream.submit(item(0, 2, 2)).expect("head");
    stream.submit(item(1, 2, 2)).expect("follower");
    let producer = stream.submitter();
    let (done, completed) = std::sync::mpsc::channel();
    let task = thread::spawn(move || {
        done.send(producer.submit_blocking(item(2, 2, 2)))
            .expect("a waiting test");
    });
    assert!(matches!(
        completed.recv_timeout(Duration::from_millis(100)),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    ));
    drop(receiver);
    assert!(matches!(
        completed.recv_timeout(Duration::from_secs(2)).expect("receiver drop wakes the producer"),
        Err(TrySubmitError::Closed(item)) if item.id == 2
    ));
    open_gate(&gate);
    let _ = stream.close();
    task.join().expect("producer finished");
    assert_eq!(shared.budget.outstanding(), (0, 0));
}

struct RecordingSink {
    callback: mpsc::Sender<u64>,
    submitter: Mutex<Option<StreamSubmitter>>,
    log: Arc<Mutex<Log>>,
    slow: Gate,
    panic_first: bool,
}

impl OutcomeSink for RecordingSink {
    fn post(&self, outcome: StreamOutcome) {
        let id = outcome.id();
        {
            let log = self.log.lock().expect("dispatch log");
            assert_eq!(log.releases_at.last().copied(), Some(log.dispatches.len()));
        }
        if id == 0 && !self.panic_first {
            let submitter = self
                .submitter
                .lock()
                .expect("reentrant sender")
                .clone()
                .expect("register producer before opening the gate");
            submitter
                .submit_blocking(item(3, 2, 2))
                .expect("the sink owns id 0");
            assert!(matches!(
                submitter.submit_blocking(item(4, 2, 2)),
                Err(TrySubmitError::Full(item)) if item.id == 4
            ));
        }
        self.callback.send(id).expect("a listening sink client");
        if id == 0 {
            assert!(!self.panic_first, "deliberately panicking sink");
            wait_gate(&self.slow);
        }
    }
}

fn probe_sink(panic_first: bool) {
    let gate = closed_gate();
    let slow = closed_gate();
    let mut fake = Fake::new(2);
    fake.gate = Some(Arc::clone(&gate));
    let (callback, receiver) = mpsc::channel();
    let sink = Arc::new(RecordingSink {
        callback,
        submitter: Mutex::new(None),
        log: Arc::clone(&fake.log),
        slow: Arc::clone(&slow),
        panic_first,
    });
    let outcome_sink: Arc<dyn OutcomeSink> = sink.clone();
    let stream = GpuStream::launch_with_budget(
        3,
        12 * size_of::<Vec3>(),
        Some(outcome_sink),
        move |rx, tx, shared| {
            let _ = run_stream(fake, None, rx, tx, shared);
        },
    )
    .expect("start the fake stream");
    let _start = OpenOnDrop(&gate);
    let _unblock_sink = OpenOnDrop(&slow);
    *sink.submitter.lock().expect("producer registration") = Some(stream.submitter());
    for id in 0..3 {
        stream.submit(item(id, 2, 2)).expect("initial admission");
    }
    open_gate(&gate);
    assert_eq!(
        receiver
            .recv_timeout(Duration::from_secs(2))
            .expect("first callback"),
        0
    );
    report("first-callback");
    if !panic_first {
        assert_eq!(
            stream.shared.budget.outstanding(),
            (3, 12 * size_of::<Vec3>())
        );
        assert!(matches!(
            stream.submit(item(9, 2, 2)),
            Err(TrySubmitError::Full(_))
        ));
        open_gate(&slow);
    }
    let count = if panic_first { 3 } else { 4 };
    for index in 1..count {
        assert_eq!(
            receiver
                .recv_timeout(Duration::from_secs(2))
                .expect("ordered disposition"),
            index
        );
    }
    let shared = Arc::clone(&stream.shared);
    let stats = stream.close();
    assert_eq!(stats.undelivered, u64::from(panic_first));
    assert_eq!(shared.budget.outstanding(), (0, 0));
}

#[test]
#[ignore = "launched by the native callback watchdog"]
fn stream_sink_child() {
    let Some(mode) = mode() else { return };
    report("ready");
    if mode == "panic" {
        silence_panic("deliberately panicking sink");
    }
    probe_sink(mode == "panic");
    report("completed");
}

#[test]
fn stream_sinks_transfer_outside_the_turn_and_release_backpressure_after_panic() {
    let fixture = concat!(module_path!(), "::stream_sink_child");
    for mode in ["slow", "panic"] {
        let observed = supervise(
            fixture,
            mode,
            Duration::from_secs(5),
            Duration::from_secs(5),
        );
        assert!(
            observed.status.success() && !observed.timed_out,
            "{observed:?}"
        );
        assert_eq!(observed.events, ["ready", "first-callback", "completed"]);
    }
}

#[test]
fn closing_the_stream_wakes_a_producer_and_discards_unread_reservations() {
    let gate = closed_gate();
    let mut fake = Fake::new(2);
    fake.gate = Some(Arc::clone(&gate));
    let stream = start(fake, 2, None);
    let _release = OpenOnDrop(&gate);
    let shared = Arc::clone(&stream.shared);
    stream.submit(item(0, 2, 2)).expect("head");
    stream.submit(item(1, 2, 2)).expect("queued follower");
    let submitter = stream.submitter();
    let (done, completed) = mpsc::channel();
    let producer = thread::spawn(move || {
        done.send(submitter.submit_blocking(item(2, 2, 2)))
            .expect("a waiting test");
    });
    assert!(matches!(
        completed.recv_timeout(Duration::from_millis(100)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    let close = thread::spawn(move || stream.close());
    assert!(matches!(
        completed.recv_timeout(Duration::from_secs(2)).expect("shutdown wakes admission"),
        Err(TrySubmitError::Closed(item)) if item.id == 2
    ));
    open_gate(&gate);
    let _ = close.join().expect("the stream closes");
    producer.join().expect("producer finished");
    assert_eq!(shared.budget.outstanding(), (0, 0));
}
