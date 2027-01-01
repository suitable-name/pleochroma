use super::*;
use crate::{
    MainWindow,
    bridge::{
        export_thread::SceneSnapshot, frame_cache::guide_pass::generate_guide_buffers,
        remote::live_lane::LiveLane,
    },
    gui::{
        messages::MessageKind,
        remote::orchestrator::{
            generation::{DenoisedFrame, ReadyGuides},
            tick::{
                dispatch::start_guide_prepass,
                poll::{retry_owed, tell_refused_thread},
                preview::preview_rgba,
                testing::RecordingUi,
            },
        },
    },
    harness_support::refuse_next_thread,
    settings::{LiveComputeTarget, SettingsFile, SettingsPersister},
};
use std::{sync::atomic::Ordering, time::Duration};
use glam::Vec3;
use pleochroma_net::{
    client::Accumulator,
    messages::{FrameHeader, PreviewHeader, StreamEvent},
    radiance,
};
use slint::Weak;

#[test]
fn the_pass_over_the_last_samples_is_the_last() {
    assert!(!is_last(3, 4));
    assert!(is_last(4, 4));
    assert!(is_last(5, 4));
    assert!(is_last(0, 0));
}

const WIDTH: u32 = 64;
const HEIGHT: u32 = 48;
const PIXELS: usize = WIDTH as usize * HEIGHT as usize;
/// One copy of the merged sum: three `f32` per pixel.
const ONE_SNAPSHOT: usize = PIXELS * 12;

/// Adds sample `first` of the chunk in flight, every pixel `color`, to its accumulator.
fn apply_sample(accumulator: &Mutex<Accumulator>, first: u32, color: Vec3) {
    let bytes = radiance::encode(&vec![color; PIXELS]);
    let header = FrameHeader::for_payload_sized(1, first, 1, (WIDTH, HEIGHT), &bytes);
    accumulator
        .lock()
        .expect("not poisoned")
        .apply(&StreamEvent::Frame(header), Some(&bytes))
        .expect("the frame applies");
}

/// A `RemoteOnly` view with denoising on and its first chunk in flight.
struct LiveRedraw {
    ctx: Arc<Mutex<RenderContext>>,
    state: Arc<Mutex<Orchestrator>>,
    epoch: Arc<LiveEpoch>,
    accumulator: Arc<Mutex<Accumulator>>,
    _temp: tempfile::TempDir,
}

impl LiveRedraw {
    /// The view with one sample of white.
    fn new() -> Self {
        let live = Self::without_sample();
        apply_sample(&live.accumulator, 0, Vec3::ONE);
        live
    }

    fn without_sample() -> Self {
        let temp = tempfile::tempdir().expect("a temporary settings folder");
        let settings = Arc::new(SettingsPersister::spawn(
            temp.path().join("settings.toml"),
            SettingsFile::default(),
        ));
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        {
            let mut held = RenderContext::lock(&ctx);
            held.live_compute_target = LiveComputeTarget::RemoteOnly;
            held.switches.denoise_enabled = true;
        }
        let state = Arc::new(Mutex::new(Orchestrator::new(&ctx, &settings)));
        let epoch = Arc::new(LiveEpoch::new(WIDTH, HEIGHT, 100).for_scene(5));
        let mut lane = LiveLane::new(Arc::clone(&epoch), false);
        let chunk = lane.next_chunk(1, Instant::now()).expect("a first chunk");
        let snapshot = SceneSnapshot::capture(&ctx).expect("default resolves");
        let view = LaneView::of(&snapshot, (WIDTH, HEIGHT), 5).expect("a view");
        {
            let mut orch = lock(&state);
            orch.live_lane = Some(lane);
            orch.lane_view = Some(Arc::new(view));
        }
        chunk.start();
        Self {
            ctx,
            state,
            epoch,
            accumulator: chunk.accumulator,
            _temp: temp,
        }
    }

    fn job(&self, seq: u64, with_preview: bool) -> RedrawJob {
        RedrawJob {
            ui_weak: Weak::<MainWindow>::default(),
            render_ctx: Arc::clone(&self.ctx),
            state: Arc::clone(&self.state),
            width: WIDTH,
            height: HEIGHT,
            preview: with_preview.then(|| Arc::clone(&self.accumulator)),
            seq,
            at: Instant::now(),
        }
    }

    /// A job without a preview, submitted at `at`.
    fn job_at(&self, seq: u64, at: Instant) -> RedrawJob {
        RedrawJob {
            at,
            ..self.job(seq, false)
        }
    }

    /// The tick of this view against `ui`.
    fn tick<'a>(&'a self, ui: &'a RecordingUi) -> Tick<'a> {
        Tick {
            ui,
            render_ctx: &self.ctx,
            state: &self.state,
        }
    }

    fn redraw(&self, seq: u64) {
        run_redraw(self.job(seq, false));
    }

    fn view(&self) -> Arc<LaneView> {
        lock(&self.state).lane_view.clone().expect("a view")
    }

    /// A 2 x 2 `PREVIEW` of 4 samples.
    fn preview(&self) {
        let bytes = radiance::encode(&[Vec3::splat(4.0); 4]);
        let header = PreviewHeader::for_payload(1, 2, 2, 4, &bytes);
        self.accumulator
            .lock()
            .expect("not poisoned")
            .apply(&StreamEvent::Preview(header), Some(&bytes))
            .expect("the preview applies");
    }
}

/// A redraw while the next render is delayed copies the sum once when the
/// frame is new and never again while what is shown covers the accepted samples, however
/// often it redraws. Fails when an unchanged sum is copied on each redraw, although the shown
/// bytes are reused.
#[test]
fn redraws_of_an_unchanged_sum_copy_nothing() {
    let live = LiveRedraw::new();
    let view = live.view();
    let (state, epoch) = (&live.state, &live.epoch);

    // The new frame: no stored picture yet, so the sum is read once, and only once while the
    // guides of the denoise pass are not there.
    for seq in 1..4 {
        live.redraw(seq);
    }
    assert_eq!(epoch.snapshot_bytes_copied(), ONE_SNAPSHOT);
    assert!(lock(state).pending_denoise_gen.is_none());

    // The denoised picture of exactly these samples lands; the next render is delayed.
    let stored = shared_pixels(&vec![7_u8; PIXELS * 4], WIDTH, HEIGHT).expect("a picture");
    lock(state).last_denoised = Some(DenoisedFrame {
        picture: view.picture().clone(),
        samples: 1,
        pixels: stored.clone(),
    });
    for seq in 4..20 {
        live.redraw(seq);
    }
    assert_eq!(
        epoch.snapshot_bytes_copied(),
        ONE_SNAPSHOT,
        "an idle redraw copies nothing"
    );
    let still_stored = lock(state)
        .last_denoised
        .as_ref()
        .is_some_and(|frame| frame.pixels.as_slice().as_ptr() == stored.as_slice().as_ptr());
    assert!(still_stored, "the same picture is shown, not a new one");

    // The control: without a stored picture one more accepted sample is read, once.
    apply_sample(&live.accumulator, 1, Vec3::ONE);
    lock(state).last_denoised = None;
    for seq in 20..24 {
        live.redraw(seq);
    }
    assert_eq!(epoch.snapshot_bytes_copied(), 2 * ONE_SNAPSHOT);
    assert_eq!(epoch.copy_count().read(), (0, 1), "no copy is kept");
}

/// While a denoise pass is held in flight, unchanged redraws neither copy
/// the sum nor add a live buffer: the pass owns one, and a new sample's plain tonemap borrows
/// a second for its own redraw alone. Releasing the pass returns to none. Fails when the
/// delayed pass lets each tick copy again, or when a redraw keeps its copy.
#[test]
fn a_delayed_denoise_pass_keeps_at_most_two_sum_copies_alive() {
    let live = LiveRedraw::new();
    let view = live.view();
    ready_guides(&live, &view);
    let (release, hold) = std::sync::mpsc::channel::<()>();
    lock(&live.state).denoise_hold = Some(hold);
    let copies = live.epoch.copy_count();

    for seq in 1..18 {
        live.redraw(seq);
        assert_eq!(
            copies.read(),
            (1, 1),
            "redraw {seq}: the pass holds its copy"
        );
    }
    assert_eq!(live.epoch.snapshot_bytes_copied(), ONE_SNAPSHOT);
    assert!(lock(&live.state).pending_denoise_gen.is_some());

    apply_sample(&live.accumulator, 1, Vec3::ONE);
    for seq in 18..35 {
        live.redraw(seq);
        assert_eq!(
            copies.read(),
            (1, 2),
            "redraw {seq}: the pass and a passing copy"
        );
    }
    assert_eq!(live.epoch.snapshot_bytes_copied(), 2 * ONE_SNAPSHOT);

    drop(release);
    copies.wait_until_none();
    assert_eq!(copies.read(), (0, 2));
}

#[test]
fn a_refused_denoise_pass_is_told_once_and_copies_nothing_until_it_is_tried_again() {
    let live = LiveRedraw::new();
    let view = live.view();
    ready_guides(&live, &view);
    let ui = RecordingUi::default();
    let tick = live.tick(&ui);
    let t0 = Instant::now();

    let fault = refuse_next_thread("remote-denoise");
    run_redraw(live.job_at(1, t0));
    assert!(fault.reached());
    tell_refused_thread(tick);
    assert_eq!(live.epoch.snapshot_bytes_copied(), ONE_SNAPSHOT);
    for seq in 2..12 {
        run_redraw(live.job_at(seq, t0 + Duration::from_secs(1)));
        tell_refused_thread(tick);
    }
    assert_eq!(live.epoch.snapshot_bytes_copied(), ONE_SNAPSHOT);
    let messages = ui.messages.borrow().clone();
    let [(text, kind)] = messages.as_slice() else {
        panic!("one message, not {}", messages.len());
    };
    assert_eq!(*kind, MessageKind::Warning);
    assert!(
        text.starts_with(
            "The coordinator's picture could not be denoised: the worker thread could not be \
             created"
        ),
        "{text}"
    );

    retry_owed(tick, t0 + Duration::from_millis(4900));
    assert!(ui.redraw.borrow().is_none());
    retry_owed(tick, t0 + Duration::from_secs(5));
    let job = ui.redraw.borrow_mut().take().expect("a redraw job");
    assert_eq!(job.at, t0 + Duration::from_secs(5));
    run_redraw(job);
    let orch = lock(&live.state);
    assert!(orch.pending_denoise_gen.is_some());
    assert!(orch.denoise_after.is_none());
    drop(orch);
}

#[test]
fn refused_guides_are_asked_for_again() {
    let live = LiveRedraw::new();
    let view = live.view();
    let ui = RecordingUi::default();
    let tick = live.tick(&ui);
    let t0 = Instant::now();
    let pending = || {
        lock(&live.state)
            .pending_guide_gen
            .as_ref()
            .map(|pending| (pending.key == view.picture().key, Arc::clone(&pending.cancel)))
    };

    let fault = refuse_next_thread("remote-guides");
    start_guide_prepass(tick, &view, t0);
    assert!(fault.reached());
    tell_refused_thread(tick);
    assert!(pending().is_none());
    let messages = ui.messages.borrow().clone();
    assert_eq!(messages.len(), 1);
    assert!(messages[0].0.contains("could not be denoised"));

    retry_owed(tick, t0 + Duration::from_millis(4900));
    assert!(pending().is_none());
    retry_owed(tick, t0 + Duration::from_secs(5));
    let (of_this_view, older) = pending().expect("a prepass");
    assert!(of_this_view);

    start_guide_prepass(tick, &view, t0 + Duration::from_secs(6));
    assert!(older.load(Ordering::Relaxed));
}

/// With denoising off the accepted samples are shown as their plain tonemap and no pass
/// starts, although the guides of the view are there.
#[test]
fn render_merged_frame_skips_denoising_when_disabled() {
    let live = LiveRedraw::new();
    let view = live.view();
    ready_guides(&live, &view);
    RenderContext::lock(&live.ctx).switches.denoise_enabled = false;

    let drawn = draw(&live.job(1, false)).expect("a picture");

    let (sum, samples) = displayable_snapshot(&live.epoch).expect("accepted samples");
    assert_eq!(
        drawn.pixels.as_bytes(),
        tonemap_running_average(WIDTH, HEIGHT, samples, &sum).as_slice()
    );
    assert!(lock(&live.state).pending_denoise_gen.is_none());
}

/// Puts the finished guides of `view` in, as the prepass would.
fn ready_guides(live: &LiveRedraw, view: &LaneView) {
    let guides = generate_guide_buffers(WIDTH, HEIGHT, view.camera(), view.planes());
    lock(&live.state).ready_guides = Some(ReadyGuides {
        key: view.picture().key.clone(),
        buffers: Arc::new(guides),
    });
}

/// The redraw keys its pass on the view of the epoch, whatever the context holds by now.
#[test]
fn a_redraw_reads_nothing_of_the_scene_again() {
    let live = LiveRedraw::new();
    let view = live.view();
    ready_guides(&live, &view);
    let (release, hold) = std::sync::mpsc::channel::<()>();
    lock(&live.state).denoise_hold = Some(hold);
    RenderContext::lock(&live.ctx).active_planes =
        Arc::new(vec![pleochroma::geometry::plane::GpuFacetPlane {
            normal: [0.0, 1.0, 0.0],
            d: 1.0,
        }]);
    live.redraw(1);
    assert_eq!(
        lock(&live.state)
            .pending_denoise_gen
            .as_ref()
            .map(|pending| pending.picture.clone()),
        Some(view.picture().clone())
    );
    drop(release);

    let without = LiveRedraw::new();
    lock(&without.state).lane_view = None;
    without.redraw(1);
    let orch = lock(&without.state);
    assert!(orch.last_plain.is_some());
    assert!(orch.pending_denoise_gen.is_none());
    drop(orch);
}

/// A frame that arrives between the two reads of the epoch: the picture and its count are made
/// together.
#[test]
fn a_frame_between_the_two_reads_is_shown() {
    let live = LiveRedraw::new();
    let stale = shared_pixels(&vec![7_u8; PIXELS * 4], WIDTH, HEIGHT).expect("a picture");
    lock(&live.state).last_plain = Some(PlainFrame {
        epoch: Arc::downgrade(&live.epoch),
        samples: 1,
        pixels: stale,
    });
    apply_sample(&live.accumulator, 1, Vec3::new(3.0, 0.0, 0.0));
    let (sum, samples) = displayable_snapshot(&live.epoch).expect("accepted samples");
    assert_eq!(samples, 2);

    let picture = |epoch: &Arc<LiveEpoch>| {
        plain_picture(&live.state, epoch, (WIDTH, HEIGHT), &sum, samples).expect("a picture")
    };
    let first = picture(&live.epoch);
    assert_eq!(
        first.as_bytes(),
        tonemap_running_average(WIDTH, HEIGHT, 2, &sum).as_slice()
    );
    let stored = lock(&live.state)
        .last_plain
        .as_ref()
        .map(|frame| (frame.samples, frame.pixels.as_slice().as_ptr()));
    assert_eq!(stored, Some((2, first.as_slice().as_ptr())));
    assert_eq!(
        picture(&live.epoch).as_slice().as_ptr(),
        first.as_slice().as_ptr()
    );
    let other = Arc::new(LiveEpoch::new(WIDTH, HEIGHT, 100).for_scene(5));
    assert_ne!(picture(&other).as_slice().as_ptr(), first.as_slice().as_ptr());
}

/// [`draw`] decides between the sum and the preview when it runs.
#[test]
fn a_preview_never_displaces_samples() {
    let drawn = |live: &LiveRedraw, with_preview: bool| {
        draw(&live.job(1, with_preview)).map(|drawn| drawn.pixels.as_bytes().to_vec())
    };

    let live = LiveRedraw::without_sample();
    live.preview();
    let snapshot = live
        .accumulator
        .lock()
        .expect("not poisoned")
        .last_preview()
        .cloned()
        .expect("a preview");
    assert_eq!(drawn(&live, true), preview_rgba(&snapshot, WIDTH, HEIGHT));
    assert_eq!(drawn(&live, false), None);
    assert_eq!(live.epoch.remote_done(), 0, "a preview commits nothing");

    let summed = LiveRedraw::new();
    summed.preview();
    let (sum, samples) = displayable_snapshot(&summed.epoch).expect("a sample");
    assert_eq!(
        drawn(&summed, true),
        Some(tonemap_running_average(WIDTH, HEIGHT, samples, &sum))
    );

    let combined = LiveRedraw::without_sample();
    combined.preview();
    RenderContext::lock(&combined.ctx).live_compute_target = LiveComputeTarget::Both;
    assert_eq!(drawn(&combined, true), None);
}
