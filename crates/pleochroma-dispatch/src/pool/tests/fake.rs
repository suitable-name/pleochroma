//! In-process fake lanes whose output is a deterministic function of `(pixel, sample
//! index)`, so coverage and merged sums are checkable exactly. No network, no GPU.

use crate::{CancelToken, ChunkResult, SampleRange, WorkerLane};
use glam::Vec3;
use pleochroma_net::{SceneState, messages::LostLight};
use std::{
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
    time::Duration,
};

/// How long a gated first chunk waits at most (see [`FakeLane::after_chunks_of`]).
///
/// Long enough for any machine; a pool that never hands the other lane that many
/// chunks then fails the test's assertions instead of hanging the suite.
const GATE_TIMEOUT: Duration = Duration::from_secs(30);

/// A one-shot flag a thread can wait on. A wait that is never answered ends after
/// [`GATE_TIMEOUT`] and reports it, so a broken pool fails the assertions instead of
/// hanging the suite.
pub(super) struct Signal {
    raised: Mutex<bool>,
    changed: Condvar,
}

impl Signal {
    pub(super) fn new() -> Self {
        Self {
            raised: Mutex::new(false),
            changed: Condvar::new(),
        }
    }

    pub(super) fn raise(&self) {
        *self.raised.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.changed.notify_all();
    }

    /// Waits until [`Self::raise`] was called, at most [`GATE_TIMEOUT`]; whether it was.
    pub(super) fn wait(&self) -> bool {
        self.wait_for(GATE_TIMEOUT)
    }

    /// Waits until [`Self::raise`] was called, at most `timeout`; whether it was. Returns
    /// at once when it was raised already.
    pub(super) fn wait_for(&self, timeout: Duration) -> bool {
        let (guard, _) = self
            .changed
            .wait_timeout_while(
                self.raised.lock().unwrap_or_else(PoisonError::into_inner),
                timeout,
                |raised| !*raised,
            )
            .unwrap_or_else(PoisonError::into_inner);
        let raised = *guard;
        drop(guard);
        raised
    }
}

/// A meeting point for `parties` threads that gives up after [`GATE_TIMEOUT`] instead of
/// waiting forever: a roster miscount of the pool fails the test's assertions instead of
/// hanging the suite (a `Barrier` has no timeout).
pub(super) struct Rendezvous {
    parties: usize,
    arrived: Mutex<usize>,
    changed: Condvar,
}

impl Rendezvous {
    pub(super) fn new(parties: usize) -> Self {
        Self {
            parties,
            arrived: Mutex::new(0),
            changed: Condvar::new(),
        }
    }

    /// Arrives and waits until every party has arrived, at most [`GATE_TIMEOUT`];
    /// whether they all did.
    pub(super) fn meet(&self) -> bool {
        *self.arrived.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        self.changed.notify_all();
        let (guard, _) = self
            .changed
            .wait_timeout_while(
                self.arrived.lock().unwrap_or_else(PoisonError::into_inner),
                GATE_TIMEOUT,
                |arrived| *arrived < self.parties,
            )
            .unwrap_or_else(PoisonError::into_inner);
        let all = *guard >= self.parties;
        drop(guard);
        all
    }
}

/// Raises its [`Signal`] when dropped.
struct RaiseOnDrop<'a>(&'a Signal);

impl Drop for RaiseOnDrop<'_> {
    fn drop(&mut self) {
        self.0.raise();
    }
}

/// Runs `run` under a watchdog: when it has not returned after [`GATE_TIMEOUT`] the
/// watchdog cancels `cancel`, so a pool defect that would hang the run ends it, and the
/// test then fails with a message instead of hanging the suite.
pub(super) fn watched<R>(cancel: &CancelToken, run: impl FnOnce() -> R) -> R {
    let done = Signal::new();
    let fired = AtomicBool::new(false);
    let out = thread::scope(|scope| {
        scope.spawn(|| {
            if !done.wait() {
                fired.store(true, Ordering::Relaxed);
                cancel.cancel();
            }
        });
        // Raised however `run` ends, a panic of the test included, so the scope never
        // waits out the watchdog for a run that already ended.
        let _ended = RaiseOnDrop(&done);
        run()
    });
    assert!(
        !fired.load(Ordering::Relaxed),
        "the run did not end within {GATE_TIMEOUT:?}: the pool hangs"
    );
    out
}

/// The body of an [`FnLane`]'s `render_chunk`.
type RenderFn = dyn Fn(&SceneState, SampleRange, &CancelToken) -> ChunkResult + Send + Sync;

/// A lane whose behaviour is a closure, for a scenario a test scripts itself.
pub(super) struct FnLane {
    name: &'static str,
    render: Box<RenderFn>,
    lost: Box<dyn Fn() -> bool + Send + Sync>,
}

impl FnLane {
    pub(super) fn new(
        name: &'static str,
        render: impl Fn(&SceneState, SampleRange, &CancelToken) -> ChunkResult + Send + Sync + 'static,
    ) -> Self {
        Self {
            name,
            render: Box::new(render),
            lost: Box::new(|| false),
        }
    }

    /// Makes [`WorkerLane::lost`] answer with `lost`.
    pub(super) fn with_lost(mut self, lost: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        self.lost = Box::new(lost);
        self
    }
}

impl WorkerLane for FnLane {
    fn name(&self) -> &str {
        self.name
    }

    fn render_chunk(
        &self,
        scene: &SceneState,
        range: SampleRange,
        cancel: &CancelToken,
    ) -> ChunkResult {
        (self.render)(scene, range, cancel)
    }

    fn lost(&self) -> bool {
        (self.lost)()
    }
}

/// A small real scene: only its `width x height` matters to the fakes.
pub(super) fn scene(width: u32, height: u32) -> SceneState {
    use pleochroma::{
        geometry::cuts::StandardGemCuts,
        optics::{materials::GemMaterial, raytracer::LightingPreset},
    };
    SceneState {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width,
        height,
        yaw: 0.4,
        camera_roll: 0.0,
        stone_shadow: false,
        tray_reflection: 0.0,
        hdr_orientation: pleochroma::renderer::env_map::HdrOrientation::default(),
        estimator: pleochroma::optics::raytracer::Estimator::Branching,
        pitch: 0.3,
        distance: 3.0,
        light_yaw: 0.85,
        light_pitch: 0.95,
        exposure: 1.0,
        max_bounces: 4,
        lighting_preset: LightingPreset::Daylight,
        material: GemMaterial::diamond(),
        planes: StandardGemCuts::standard_round_brilliant(),
        girdle_frosted: false,
        backdrop: 0.0,
        environment: pleochroma_net::scene::SceneEnvironment::Studio,
        surface_glare: 1.0,
        tools: Vec::new(),
        fluorescence: pleochroma::optics::fluorescence::Fluorescence::default(),
        head_shadow_deg: 16.0,
        frosted_planes: Vec::new(),
        effects: pleochroma_net::scene::effects::SceneEffects::default(),
        camera_pan: [0.0, 0.0],
        stone_pose: [0.0, 0.0, 0.0],
    }
}

/// A valid test range.
pub(super) fn span(first_sample: u32, samples: u32) -> SampleRange {
    SampleRange::new(first_sample, samples).expect("a valid test range")
}

/// Which values a fake traces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Values {
    /// Small integers: every partial sum of the test ranges is exact in `f32`, so a
    /// merged buffer equals the reference sum exactly whatever the chunking.
    Integer,
    /// Fractional values of varying magnitude: summation order changes the rounding.
    Fractional,
}

/// The radiance of sample `sample` at pixel `pixel`.
pub(super) fn value(values: Values, pixel: u32, sample: u32) -> Vec3 {
    match values {
        Values::Integer => Vec3::new(
            ((pixel * 7 + sample) % 13) as f32,
            ((pixel + sample * 3) % 5) as f32,
            // A prime period well above the longest test range: the three
            // components together repeat only every 13 * 5 * 1021 samples, so a wrong
            // sample can never hide behind an equal value.
            (sample % 1021) as f32,
        ),
        Values::Fractional => {
            let h = pixel
                .wrapping_mul(0x9e37_79b9)
                .wrapping_add(sample.wrapping_mul(0x85eb_ca6b))
                .rotate_left(13);
            let scale = ((sample % 1000) as f32).mul_add(37.0, 1.0);
            Vec3::new(
                (h % 1_000_003) as f32 / 997.0 * scale,
                (h % 7919) as f32 / 13.0,
                (h >> 20) as f32 * 1e-3,
            )
        }
    }
}

/// The sum a lane computes for one chunk: samples in ascending order, per pixel.
pub(super) fn chunk_sum(values: Values, pixels: usize, range: SampleRange, done: u32) -> Vec<Vec3> {
    let mut sum = vec![Vec3::ZERO; pixels];
    for sample in range.first_sample..range.first_sample + done {
        for (pixel, dst) in sum.iter_mut().enumerate() {
            *dst += value(
                values,
                u32::try_from(pixel).expect("a test pixel index fits u32"),
                sample,
            );
        }
    }
    sum
}

/// When a fake fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Failure {
    Never,
    /// Every chunk stops after tracing `after` samples (if it is longer than that).
    Always {
        after: u32,
    },
    /// The first `chunks` chunks stop after `after` samples; later ones succeed.
    First {
        chunks: u32,
        after: u32,
    },
    /// Panics on every chunk.
    Panic,
}

/// A fake lane that traces at a fixed speed and fails as scripted by `Failure`.
pub(super) struct FakeLane {
    name: String,
    values: Values,
    /// Sleep per traced sample (the lane's speed).
    per_sample: Duration,
    failure: Failure,
    /// How many chunks this lane was handed so far; [`Self::wait_until_handed`] sleeps on
    /// the condition variable until it reaches the number it waits for.
    chunks_seen: Mutex<u32>,
    handed: Condvar,
    /// Every sample index this lane reported as done.
    traced: Mutex<Vec<u32>>,
    /// Another lane and a chunk count: this lane's first chunk waits until that lane
    /// has been handed that many chunks.
    gate: Option<(Arc<Self>, u32)>,
    /// Called with the chunk's number and range as the chunk starts, before it is traced.
    started: Option<StartHook>,
    /// Called with the chunk's range when the merger accepted it (see
    /// [`WorkerLane::chunk_merged`]), in the order the merger saw the chunks.
    merged: Option<MergedHook>,
}

/// What a test runs when a chunk starts: its number (from 0) and range.
pub(super) type StartHook = Box<dyn Fn(u32, SampleRange) + Send + Sync>;

/// What a test runs when the merger accepted a chunk: the chunk's range.
pub(super) type MergedHook = Box<dyn Fn(SampleRange) + Send + Sync>;

impl FakeLane {
    pub(super) fn new(name: &str, values: Values, per_sample: Duration, failure: Failure) -> Self {
        Self {
            name: name.to_owned(),
            values,
            per_sample,
            failure,
            chunks_seen: Mutex::new(0),
            handed: Condvar::new(),
            traced: Mutex::new(Vec::new()),
            gate: None,
            started: None,
            merged: None,
        }
    }

    /// Runs `hook` as every chunk starts: a test blocks the chunk on a [`Signal`] or a
    /// [`Rendezvous`] here, so the order of the lanes is the test's and never the clock's.
    pub(super) fn on_start(
        mut self,
        hook: impl Fn(u32, SampleRange) + Send + Sync + 'static,
    ) -> Self {
        self.started = Some(Box::new(hook));
        self
    }

    /// Runs `hook` with the range of every chunk the merger accepted from this lane.
    pub(super) fn on_merged(mut self, hook: impl Fn(SampleRange) + Send + Sync + 'static) -> Self {
        self.merged = Some(Box::new(hook));
        self
    }

    /// The sample indices this lane delivered.
    pub(super) fn traced(&self) -> Vec<u32> {
        self.traced
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Makes this lane's first chunk wait until `other` has been handed `chunks` chunks.
    ///
    /// Orders two lanes without depending on their speed; the wait ends after
    /// [`GATE_TIMEOUT`] at the latest.
    pub(super) fn after_chunks_of(mut self, other: Arc<Self>, chunks: u32) -> Self {
        self.gate = Some((other, chunks));
        self
    }

    /// Counts one more chunk handed to this lane and returns its number (from 0), waking
    /// every thread that waits in [`Self::wait_until_handed`].
    fn hand_out(&self) -> u32 {
        let mut seen = self
            .chunks_seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let number = *seen;
        *seen += 1;
        drop(seen);
        self.handed.notify_all();
        number
    }

    /// Sleeps on the condition variable until this lane has been handed `chunks` chunks
    /// or [`GATE_TIMEOUT`] passed.
    fn wait_until_handed(&self, chunks: u32) {
        let seen = self
            .chunks_seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        drop(
            self.handed
                .wait_timeout_while(seen, GATE_TIMEOUT, |seen| *seen < chunks)
                .unwrap_or_else(PoisonError::into_inner),
        );
    }

    /// How many samples of `range` this chunk will trace before failing.
    fn limit(&self, chunk_number: u32, range: SampleRange) -> Option<u32> {
        match self.failure {
            Failure::Always { after } => Some(after),
            Failure::First { chunks, after } if chunk_number < chunks => Some(after),
            Failure::Never | Failure::First { .. } | Failure::Panic => None,
        }
        .filter(|&after| after < range.samples)
    }
}

/// A lane whose backing resource dies: it traces `healthy_chunks` chunks completely, then
/// traces only `after` samples of the next one, reports it short, and is
/// [`WorkerLane::lost`] from then on (every later chunk fails outright).
pub(super) struct DyingLane {
    inner: FakeLane,
    healthy_chunks: u32,
    after: u32,
    chunks: AtomicU32,
    dead: AtomicBool,
}

impl DyingLane {
    pub(super) fn new(healthy_chunks: u32, after: u32) -> Self {
        Self {
            inner: FakeLane::new("dying", Values::Integer, Duration::ZERO, Failure::Never),
            healthy_chunks,
            after,
            chunks: AtomicU32::new(0),
            dead: AtomicBool::new(false),
        }
    }

    /// Runs `hook` as every chunk the lane traces starts (see [`FakeLane::on_start`]; the
    /// chunks it fails outright once it is lost never reach the hook).
    pub(super) fn on_start(
        mut self,
        hook: impl Fn(u32, SampleRange) + Send + Sync + 'static,
    ) -> Self {
        self.inner = self.inner.on_start(hook);
        self
    }

    /// The sample indices this lane delivered.
    pub(super) fn traced(&self) -> Vec<u32> {
        self.inner.traced()
    }

    /// How many chunks this lane was handed.
    pub(super) fn chunks(&self) -> u32 {
        self.chunks.load(Ordering::Relaxed)
    }
}

impl WorkerLane for DyingLane {
    fn name(&self) -> &'static str {
        "dying"
    }

    fn render_chunk(
        &self,
        scene: &SceneState,
        range: SampleRange,
        cancel: &CancelToken,
    ) -> ChunkResult {
        let number = self.chunks.fetch_add(1, Ordering::Relaxed);
        if self.dead.load(Ordering::Relaxed) {
            return ChunkResult::failed("connection closed".to_owned());
        }
        if number < self.healthy_chunks {
            return self.inner.render_chunk(scene, range, cancel);
        }
        let head = span(range.first_sample, self.after.min(range.samples));
        let traced = self.inner.render_chunk(scene, head, cancel);
        self.dead.store(true, Ordering::Relaxed);
        ChunkResult::partial(traced.sum, traced.done, "connection closed".to_owned())
    }

    fn lost(&self) -> bool {
        self.dead.load(Ordering::Relaxed)
    }
}

/// A lane that traces instantly (an all-zero sum), reports a fixed `rate` and records the
/// length of every chunk it is handed, so a test sees exactly how the pool sized them.
pub(super) struct SizeRecorder {
    /// The rate every chunk reports, in samples per second.
    rate: f64,
    sizes: Mutex<Vec<u32>>,
    /// Met at inside the first chunk, so that every lane sharing the rendezvous has
    /// claimed its first chunk before any of them finishes one.
    rendezvous: Option<Arc<Rendezvous>>,
}

impl SizeRecorder {
    pub(super) const fn new(rate: f64) -> Self {
        Self {
            rate,
            sizes: Mutex::new(Vec::new()),
            rendezvous: None,
        }
    }

    /// Makes the first chunk wait at `gate` until every other holder of it arrives.
    pub(super) fn meeting_at(mut self, gate: Arc<Rendezvous>) -> Self {
        self.rendezvous = Some(gate);
        self
    }

    /// The length of every chunk handed to this lane, in the order it received them.
    pub(super) fn sizes(&self) -> Vec<u32> {
        self.sizes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl WorkerLane for SizeRecorder {
    fn name(&self) -> &'static str {
        "size recorder"
    }

    fn render_chunk(
        &self,
        scene: &SceneState,
        range: SampleRange,
        _cancel: &CancelToken,
    ) -> ChunkResult {
        let first = {
            let mut sizes = self.sizes.lock().unwrap_or_else(PoisonError::into_inner);
            sizes.push(range.samples);
            sizes.len() == 1
        };
        if let Some(gate) = self.rendezvous.as_ref().filter(|_| first) {
            assert!(
                gate.meet(),
                "the other lane never claimed its first chunk (a roster miscount)"
            );
        }
        let pixels = scene.width as usize * scene.height as usize;
        ChunkResult::complete(vec![Vec3::ZERO; pixels], range.samples, Some(self.rate))
    }
}

impl WorkerLane for FakeLane {
    fn name(&self) -> &str {
        &self.name
    }

    fn render_chunk(
        &self,
        scene: &SceneState,
        range: SampleRange,
        cancel: &CancelToken,
    ) -> ChunkResult {
        let chunk_number = self.hand_out();
        if let Some(hook) = &self.started {
            hook(chunk_number, range);
        }
        if let Some((other, chunks)) = self.gate.as_ref().filter(|_| chunk_number == 0) {
            other.wait_until_handed(*chunks);
        }
        assert!(
            self.failure != Failure::Panic,
            "fake lane {} panics",
            self.name
        );
        let limit = self.limit(chunk_number, range);
        let pixels = scene.width as usize * scene.height as usize;
        let mut done = 0;
        for _ in 0..limit.unwrap_or(range.samples) {
            if cancel.is_cancelled() {
                break;
            }
            if !self.per_sample.is_zero() {
                thread::sleep(self.per_sample);
            }
            done += 1;
        }
        let sum = chunk_sum(self.values, pixels, range, done);
        self.traced
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(range.first_sample..range.first_sample + done);
        if done == range.samples {
            ChunkResult::complete(sum, done, None)
        } else if cancel.is_cancelled() {
            ChunkResult::partial(sum, done, "cancelled".to_owned())
        } else {
            ChunkResult::partial(sum, done, format!("{} dropped the connection", self.name))
        }
    }

    fn chunk_merged(&self, range: SampleRange, _done: u32, _sum: &[Vec3], _lost: LostLight) {
        if let Some(hook) = &self.merged {
            hook(range);
        }
    }
}
