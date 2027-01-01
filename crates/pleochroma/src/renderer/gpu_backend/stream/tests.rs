//! The stream's plumbing against a fake stepper: no adapter, no shader.
//!
//! The fake traces a picture in chunks of [`CHUNK_PIXELS`] pixels; draining a chunk adds `1.0` to
//! `accum[0].x`, so a picture's sum is its chunk count and a lost or discarded chunk shows. It
//! also checks the ring discipline itself: a ring slot is never reused while a chunk still sits
//! in it, and the ring grows only with nothing queued.

use std::{
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use glam::Vec3;

mod layouts;
mod ownership;

use super::{
    GpuStream, StreamItem, StreamOutcome, StreamStats, TrySubmitError,
    feeder::{Fault, RingNeed, Stepper, run_stream},
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, FieldSolveFailures, FrameSolveReport, LightingPreset, surface::SurfaceScene,
        },
    },
    renderer::{
        gpu::frame::PreparedPicture,
        gpu_backend::{GpuBackend, GpuSceneRef, StreamConfig, StreamUnavailable},
    },
};

/// Pixels one fake chunk covers.
const CHUNK_PIXELS: usize = 8;
/// Samples every test picture asks for.
const SAMPLES: u32 = 2;

type Gate = Arc<(Mutex<bool>, Condvar)>;

/// What the fake saw.
#[derive(Default)]
struct Log {
    /// The ring size after every growth.
    grows: Vec<RingNeed>,
    /// Growths while a chunk was still queued.
    grow_with_inflight: usize,
    /// Chunks dispatched into a slot that still held a chunk.
    slot_clashes: usize,
    /// The most chunks queued at once.
    max_inflight: usize,
    /// Times the turn was given up with a chunk still queued.
    release_with_inflight: usize,
    /// Times the turn was taken.
    acquires: usize,
    scratch_requests: Vec<usize>,
    dispatches: Vec<(u64, usize)>,
    releases_at: Vec<usize>,
}

/// A stepper that needs no GPU.
struct Fake {
    ring: usize,
    held: RingNeed,
    busy: [bool; 4],
    inflight: usize,
    chunks_of_current: usize,
    current_id: u64,
    /// The picture whose chunk sits in each ring slot.
    slot_ids: [u64; 4],
    log: Arc<Mutex<Log>>,
    foreign: Arc<AtomicBool>,
    gate: Option<Gate>,
    drains: usize,
    drain_gate: Option<Gate>,
    /// `(n, lost)`: the n-th drain fails with a loss (`lost`) or a rejection.
    fail: Option<(usize, bool)>,
    /// `(id, flag, n)`: sets `flag` once picture `id` has queued `n` chunks.
    trip: Option<(u64, Arc<AtomicBool>, usize)>,
    turn: bool,
    max_scratch: usize,
}

impl Fake {
    fn new(ring: usize) -> Self {
        Self {
            ring,
            held: (0, 0),
            busy: [false; 4],
            inflight: 0,
            chunks_of_current: 0,
            current_id: 0,
            slot_ids: [0; 4],
            log: Arc::new(Mutex::new(Log::default())),
            foreign: Arc::new(AtomicBool::new(false)),
            gate: None,
            drains: 0,
            drain_gate: None,
            fail: None,
            trip: None,
            turn: false,
            max_scratch: usize::MAX,
        }
    }

    fn log(&self) -> std::sync::MutexGuard<'_, Log> {
        self.log.lock().expect("the fake's log")
    }
}

impl Stepper for Fake {
    type Chunk = usize;
    type Cursor = usize;
    type Bound<'p> = ();

    fn ring(&self) -> usize {
        self.ring
    }

    fn admit(&mut self, _item: &StreamItem) -> Result<(), Fault> {
        Ok(())
    }

    fn scratch(&self, len: usize) -> Result<Vec<Vec3>, Fault> {
        self.log().scratch_requests.push(len);
        if len > self.max_scratch {
            return Err(Fault::Picture(
                "recording allocator refused the scratch request",
            ));
        }
        Ok(vec![Vec3::ZERO; len])
    }

    fn acquire(&mut self) -> Result<(), Fault> {
        if !self.turn {
            self.turn = true;
            self.log().acquires += 1;
        }
        Ok(())
    }

    fn release(&mut self) {
        if self.turn {
            self.turn = false;
            let mut log = self.log();
            let dispatched = log.dispatches.len();
            log.releases_at.push(dispatched);
            log.release_with_inflight += usize::from(self.inflight != 0);
        }
    }

    fn yield_wanted(&self) -> bool {
        self.turn && self.foreign.load(Ordering::Relaxed)
    }

    fn ring_check(&mut self, pixels: usize, spp: u32) -> Result<Option<RingNeed>, Fault> {
        let need = (pixels, pixels * spp as usize);
        Ok((need.0 > self.held.0 || need.1 > self.held.1).then_some(need))
    }

    fn grow_ring(&mut self, need: RingNeed) -> Result<(), Fault> {
        self.held = (self.held.0.max(need.0), self.held.1.max(need.1));
        let held = self.held;
        let inflight = self.inflight;
        let mut log = self.log();
        if inflight != 0 {
            log.grow_with_inflight += 1;
        }
        log.grows.push(held);
        drop(log);
        Ok(())
    }

    fn with_bound<R>(
        &mut self,
        item: &StreamItem,
        f: impl FnOnce(&mut Self, &mut ()) -> R,
    ) -> Result<R, Fault> {
        if let Some(gate) = &self.gate {
            wait_gate(gate);
        }
        if item.samples == DECLINED_SAMPLES {
            return Err(Fault::Picture("the fake declines this picture"));
        }
        self.current_id = item.id;
        self.chunks_of_current = item.picture.num_pixels().div_ceil(CHUNK_PIXELS);
        Ok(f(self, &mut ()))
    }

    fn dispatch(
        &mut self,
        _bound: &mut (),
        cursor: &mut usize,
        global_chunk: usize,
    ) -> Result<(usize, bool), Fault> {
        let slot = global_chunk % self.ring;
        let clash = self.busy[slot];
        self.busy[slot] = true;
        self.slot_ids[slot] = self.current_id;
        self.inflight += 1;
        let inflight = self.inflight;
        {
            let mut log = self.log();
            log.dispatches.push((self.current_id, *cursor));
            log.slot_clashes += usize::from(clash);
            log.max_inflight = log.max_inflight.max(inflight);
        }
        *cursor += 1;
        if let Some((id, flag, after)) = &self.trip
            && *id == self.current_id
            && *cursor == *after
        {
            flag.store(true, Ordering::SeqCst);
        }
        Ok((slot, *cursor >= self.chunks_of_current))
    }

    fn drain(
        &mut self,
        chunk: &usize,
        _spp: u32,
        accum: Option<&mut [Vec3]>,
    ) -> Result<FrameSolveReport, Fault> {
        if let Some(gate) = &self.drain_gate {
            wait_gate(gate);
        }
        self.drains += 1;
        self.busy[*chunk] = false;
        self.inflight -= 1;
        if let Some((at, lost)) = self.fail
            && self.drains == at
        {
            self.busy = [false; 4];
            self.inflight = 0;
            return Err(if lost {
                Fault::Lost("the fake device is lost".to_string())
            } else {
                Fault::Rejected("the fake device rejected the work")
            });
        }
        // One lost solve per summed chunk, at the pixel numbered like the chunk's picture.
        let mut lost = FrameSolveReport::default();
        if let Some(accum) = accum {
            accum[0].x += 1.0;
            let mut failures = FieldSolveFailures::NONE;
            failures.record(0);
            let pixel = u32::try_from(self.slot_ids[*chunk]).expect("a small id");
            lost.record(pixel, failures);
        }
        Ok(lost)
    }
}

/// Fails when a stream picture's report holds another picture's chunks or misses one of its
/// own.
#[test]
fn every_stream_picture_reports_its_own_chunks_only() {
    let sizes = [(4, 4), (8, 8), (2, 2), (8, 4)];
    let stream = start(Fake::new(3), 8, None);
    let submitter = stream.submitter();
    for (index, &(width, height)) in sizes.iter().enumerate() {
        submitter
            .submit_blocking(item(id_of(index), width, height))
            .expect("the stream is open");
    }
    let outcomes = collect(&stream, sizes.len());
    for (index, outcome) in outcomes.iter().enumerate() {
        let (width, height) = sizes[index];
        let StreamOutcome::Done { lost, .. } = outcome else {
            panic!("picture {index} was not traced: {outcome:?}");
        };
        let pixel = u32::try_from(index).expect("a small index");
        let named: Vec<_> = lost
            .pixels()
            .map(|(pixel, entry)| (pixel, entry.samples))
            .collect();
        let expected = u32::try_from(chunks(width, height)).expect("a few chunks");
        assert_eq!(named, [(pixel, expected)], "picture {index}");
    }
}

/// A sample count the fake declines at bind time.
const DECLINED_SAMPLES: u32 = 999;

/// A prepared picture of `width` x `height` pixels (CPU work only).
fn picture(width: u32, height: u32) -> PreparedPicture {
    try_picture(width, height).expect("a plain scene prepares")
}

fn try_picture(
    width: u32,
    height: u32,
) -> Result<PreparedPicture, crate::renderer::gpu::frame::DeclineReason> {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let scene = GpuSceneRef {
        interior_extent: None,
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 2,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        estimator: None,
    };
    PreparedPicture::build(&scene, &[], SurfaceScene::IDEAL)
}

fn item(id: u64, width: u32, height: u32) -> StreamItem {
    StreamItem::new(id, picture(width, height), 0, SAMPLES)
}

/// How many chunks the fake traces a `width` x `height` picture in.
fn chunks(width: u32, height: u32) -> usize {
    (width as usize * height as usize).div_ceil(CHUNK_PIXELS)
}

/// `chunks` as the bits of the sum the fake's drain leaves in `accum[0].x`.
fn chunk_sum(width: u32, height: u32) -> u32 {
    f32::from(u8::try_from(chunks(width, height)).expect("a few chunks")).to_bits()
}

fn closed_gate() -> Gate {
    Arc::new((Mutex::new(false), Condvar::new()))
}

fn wait_gate(gate: &Gate) {
    let (lock, opened) = &**gate;
    let open = lock.lock().expect("the gate");
    drop(opened.wait_while(open, |open| !*open).expect("the gate"));
}

fn open_gate(gate: &Gate) {
    let (lock, opened) = &**gate;
    *lock.lock().expect("the gate") = true;
    opened.notify_all();
}

fn start(fake: Fake, capacity: usize, hint: Option<(u32, u32, u32)>) -> GpuStream {
    GpuStream::launch_with(capacity, None, move |rx, tx, shared| {
        let _ = run_stream(fake, hint, rx, tx, shared);
    })
    .expect("the feeder thread starts")
}

fn collect(stream: &GpuStream, count: usize) -> Vec<StreamOutcome> {
    (0..count)
        .map(|_| {
            stream
                .outcomes()
                .recv_timeout(Duration::from_secs(20))
                .expect("an outcome arrives")
        })
        .collect()
}

fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(2));
    }
}

fn id_of(index: usize) -> u64 {
    u64::try_from(index).expect("a small index")
}

/// Every id comes out exactly once, in submission order, with the sum of its own chunks, for
/// every ring depth; no ring slot is reused while queued.
#[test]
fn every_picture_is_reported_once_in_submission_order() {
    let sizes = [(2, 2), (4, 4), (8, 8), (2, 2), (4, 4), (8, 2)];
    for ring in 2..=4 {
        let fake = Fake::new(ring);
        let log = Arc::clone(&fake.log);
        let stream = start(fake, 8, None);
        let submitter = stream.submitter();
        let producer = thread::spawn(move || {
            for index in 0..30 {
                let (width, height) = sizes[index % sizes.len()];
                submitter
                    .submit_blocking(item(id_of(index), width, height))
                    .expect("the stream is open");
            }
        });
        let outcomes = collect(&stream, 30);
        producer.join().expect("the producer finishes");
        for (index, outcome) in outcomes.iter().enumerate() {
            let (width, height) = sizes[index % sizes.len()];
            let StreamOutcome::Done { id, accum, .. } = outcome else {
                panic!("picture {index} was not traced: {outcome:?}");
            };
            assert_eq!(*id, id_of(index), "ring {ring}: submission order");
            assert_eq!(accum.len(), width as usize * height as usize);
            assert_eq!(
                accum[0].x.to_bits(),
                chunk_sum(width, height),
                "ring {ring}: picture {index}"
            );
        }
        let stats = stream.close();
        assert_eq!(stats.pictures, 30);
        let log = log.lock().expect("the fake's log");
        assert_eq!(
            log.slot_clashes, 0,
            "ring {ring}: a slot was reused while queued"
        );
        assert!(
            log.max_inflight <= ring,
            "ring {ring}: {} queued",
            log.max_inflight
        );
        assert_eq!(log.grow_with_inflight, 0);
    }
}

/// A picture the GPU declines is reported in its place even while an earlier picture's chunks
/// are still queued.
#[test]
fn a_declined_picture_keeps_its_place_in_the_order() {
    let stream = start(Fake::new(3), 8, None);
    stream.submit(item(0, 4, 4)).expect("open");
    let mut declined = item(1, 4, 4);
    declined.samples = DECLINED_SAMPLES;
    stream.submit(declined).expect("open");
    stream.submit(item(2, 4, 4)).expect("open");
    let outcomes = collect(&stream, 3);
    assert!(matches!(outcomes[0], StreamOutcome::Done { id: 0, .. }));
    assert!(matches!(outcomes[1], StreamOutcome::Declined { id: 1, .. }));
    assert!(matches!(outcomes[2], StreamOutcome::Done { id: 2, .. }));
}

/// A cancel flag ends only its own picture, before it starts or between two of its chunks; the
/// neighbours' sums are untouched.
#[test]
fn per_item_cancel_ends_only_that_item() {
    let mut fake = Fake::new(3);
    let before = Arc::new(AtomicBool::new(true));
    let during = Arc::new(AtomicBool::new(false));
    fake.trip = Some((5, Arc::clone(&during), 2));
    let stream = start(fake, 16, None);
    for id in 0..8 {
        let mut next = item(id, 8, 8);
        if id == 3 {
            next = next.with_cancel(Arc::clone(&before));
        }
        if id == 5 {
            next = next.with_cancel(Arc::clone(&during));
        }
        stream.submit(next).expect("open");
    }
    let outcomes = collect(&stream, 8);
    for (index, outcome) in outcomes.iter().enumerate() {
        match (index, outcome) {
            (3 | 5, StreamOutcome::Cancelled { id }) => assert_eq!(*id, id_of(index)),
            (3 | 5, other) => panic!("picture {index} should be cancelled, got {other:?}"),
            (_, StreamOutcome::Done { id, accum, .. }) => {
                assert_eq!(*id, id_of(index));
                assert_eq!(accum[0].x.to_bits(), chunk_sum(8, 8), "picture {index}");
            }
            (_, other) => panic!("picture {index} should be traced, got {other:?}"),
        }
    }
}

/// A device loss fails the picture in flight and every queued one, once each, in order, and
/// closes the stream.
#[test]
fn a_lost_device_returns_every_id_and_closes_the_stream() {
    let mut fake = Fake::new(3);
    fake.fail = Some((5, true));
    let gate = closed_gate();
    fake.gate = Some(Arc::clone(&gate));
    let stream = start(fake, 16, None);
    for id in 0..12 {
        stream.submit(item(id, 4, 4)).expect("open");
    }
    open_gate(&gate);
    let outcomes = collect(&stream, 12);
    let mut lost_seen = false;
    for (index, outcome) in outcomes.iter().enumerate() {
        assert_eq!(
            outcome.id(),
            id_of(index),
            "outcomes keep the submission order"
        );
        match outcome {
            StreamOutcome::Done { .. } => assert!(!lost_seen, "a Done after a DeviceLost"),
            StreamOutcome::DeviceLost { .. } => lost_seen = true,
            other => panic!("picture {index}: unexpected {other:?}"),
        }
    }
    assert!(lost_seen, "the loss must fail at least one picture");
    assert!(
        matches!(outcomes[0], StreamOutcome::Done { .. }),
        "a picture finished before the loss keeps its result"
    );
    wait_until("the stream to close", || {
        stream.submit(item(99, 2, 2)).is_err()
    });
    assert!(matches!(
        stream.submit(item(100, 2, 2)),
        Err(TrySubmitError::Closed(_))
    ));
}

/// A device that rejects the work fails the pictures in flight with `Declined`; the stream goes on.
#[test]
fn rejected_work_declines_the_open_pictures_and_the_stream_goes_on() {
    let mut fake = Fake::new(3);
    fake.fail = Some((5, false));
    let gate = closed_gate();
    fake.gate = Some(Arc::clone(&gate));
    let stream = start(fake, 16, None);
    for id in 0..12 {
        stream.submit(item(id, 4, 4)).expect("open");
    }
    open_gate(&gate);
    let outcomes = collect(&stream, 12);
    for (index, outcome) in outcomes.iter().enumerate() {
        assert_eq!(outcome.id(), id_of(index));
        assert!(
            matches!(
                outcome,
                StreamOutcome::Done { .. } | StreamOutcome::Declined { .. }
            ),
            "picture {index}: {outcome:?}"
        );
    }
    assert!(
        outcomes
            .iter()
            .any(|outcome| matches!(outcome, StreamOutcome::Declined { .. }))
    );
    assert!(matches!(outcomes[11], StreamOutcome::Done { .. }));
    stream.submit(item(100, 4, 4)).expect("still open");
    let after = collect(&stream, 1);
    assert!(matches!(after[0], StreamOutcome::Done { id: 100, .. }));
}

/// A direct producer can keep receiving while an explicit blocking producer waits for dequeue.
#[test]
fn submit_blocks_at_capacity_and_try_submit_returns_the_item() {
    let stream = start(Fake::new(3), 2, None);
    stream.submit(item(0, 2, 2)).expect("open");
    stream
        .try_submit(item(1, 2, 2))
        .expect("one remaining slot");
    wait_until("both pictures to leave the input queue", || {
        stream.shared.taken.load(Ordering::SeqCst) == 2
    });

    let Err(TrySubmitError::Full(back)) = stream.submit(item(2, 2, 2)) else {
        panic!("queued outcomes still own both slots");
    };
    assert_eq!((back.id, back.samples), (2, SAMPLES));
    assert!(matches!(
        stream.submitter().submit(item(99, 2, 2)),
        Err(TrySubmitError::Full(_))
    ));

    let (done, completed) = std::sync::mpsc::channel();
    let submitter = stream.submitter();
    let blocked = thread::spawn(move || {
        let reply = submitter.submit_blocking(*back);
        done.send(reply).expect("a waiting test");
    });
    assert!(matches!(
        completed.recv_timeout(Duration::from_millis(100)),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    ));
    let mut outcomes = collect(&stream, 1);
    completed
        .recv_timeout(Duration::from_secs(2))
        .expect("dequeue wakes a producer")
        .expect("one credit is now available");
    blocked.join().expect("the submitting thread finishes");
    outcomes.extend(collect(&stream, 2));
    assert_eq!(
        outcomes.iter().map(StreamOutcome::id).collect::<Vec<_>>(),
        [0, 1, 2]
    );
    assert_eq!(stream.shared.budget.outstanding(), (0, 0));
}

/// Runs a small-big-small stream and returns what the stream and the fake recorded.
fn run_growing_stream(hint: Option<(u32, u32, u32)>) -> (StreamStats, Vec<RingNeed>, usize) {
    let mut fake = Fake::new(3);
    let log = Arc::clone(&fake.log);
    let gate = closed_gate();
    fake.gate = Some(Arc::clone(&gate));
    let stream = start(fake, 16, hint);
    for id in 0..11 {
        let size = if id == 6 { 8 } else { 2 };
        stream.submit(item(id, size, size)).expect("open");
    }
    open_gate(&gate);
    let outcomes = collect(&stream, 11);
    assert!(
        outcomes
            .iter()
            .all(|outcome| matches!(outcome, StreamOutcome::Done { .. })),
        "every picture is traced"
    );
    let stats = stream.stats();
    let log = log.lock().expect("the fake's log");
    (stats, log.grows.clone(), log.grow_with_inflight)
}

/// A bigger picture in the middle of small ones: the queue is read back before the ring grows,
/// the ring never shrinks, and the barrier is counted once.
#[test]
fn a_bigger_picture_makes_the_feeder_read_back_and_grow_the_ring() {
    let (stats, grows, grow_with_inflight) = run_growing_stream(None);
    assert_eq!(stats.ring_barriers, 1);
    assert_eq!(
        grow_with_inflight, 0,
        "the ring grew while a chunk was queued"
    );
    assert_eq!(
        grows.len(),
        2,
        "one growth for the first picture, one for the big one"
    );
    assert!(
        grows[0].0 <= grows[1].0 && grows[0].1 <= grows[1].1,
        "the ring never shrinks"
    );
    assert_eq!(grows[1], (64, 128));
    assert_eq!(stats.pictures, 11);
}

/// With the size hint set to the big picture the ring is sized at the start and no barrier fires.
#[test]
fn a_size_hint_keeps_the_ring_barrier_from_firing() {
    let (stats, grows, grow_with_inflight) = run_growing_stream(Some((8, 8, SAMPLES)));
    assert_eq!(stats.ring_barriers, 0);
    assert_eq!(grows, vec![(64, 128)], "the hint sized the ring once");
    assert_eq!(grow_with_inflight, 0);
}

/// With another request waiting the feeder reads everything back before it gives the turn up,
/// takes a new turn and carries on with the same picture.
#[test]
fn the_feeder_drains_before_it_yields_to_a_waiting_request() {
    let fake = Fake::new(3);
    fake.foreign.store(true, Ordering::SeqCst);
    let log = Arc::clone(&fake.log);
    let stream = start(fake, 8, None);
    for id in 0..4 {
        stream.submit(item(id, 8, 8)).expect("open");
    }
    for (index, outcome) in collect(&stream, 4).iter().enumerate() {
        let StreamOutcome::Done { accum, .. } = outcome else {
            panic!("picture {index}: {outcome:?}");
        };
        assert_eq!(
            accum[0].x.to_bits(),
            chunk_sum(8, 8),
            "a yield must not lose or repeat a chunk"
        );
    }
    let log = log.lock().expect("the fake's log");
    assert_eq!(
        log.release_with_inflight, 0,
        "the turn was given up with a chunk queued"
    );
    assert!(
        log.acquires > 4,
        "the feeder re-took its turn after yielding"
    );
    assert_eq!(log.slot_clashes, 0);
}

/// A closed stream refuses further pictures through every handle.
#[test]
fn a_closed_stream_refuses_pictures() {
    let stream = start(Fake::new(2), 4, None);
    let submitter = stream.submitter();
    let stats = stream.close();
    assert_eq!(stats.pictures, 0);
    assert!(matches!(
        submitter.submit(item(1, 2, 2)),
        Err(TrySubmitError::Closed(_))
    ));
    match submitter.try_submit(item(2, 2, 2)) {
        Err(TrySubmitError::Closed(back)) => assert_eq!(back.id, 2),
        other => panic!("expected the item back as Closed, got {other:?}"),
    }
}

/// A backend without an adapter has no stream.
#[test]
fn a_disabled_backend_has_no_stream() {
    let backend = Arc::new(GpuBackend::disabled());
    assert_eq!(
        backend.open_stream(StreamConfig::default()).err(),
        Some(StreamUnavailable::NoGpu)
    );
}
