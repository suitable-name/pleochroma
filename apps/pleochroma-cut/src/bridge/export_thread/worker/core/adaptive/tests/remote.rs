//! Adaptive rendering with a scripted remote worker.

mod refusal_tests;

// The worker is a scripted stand-in that traces its chunks on this process's CPU with the same
// code the local share uses, so every comparison below is exact (no GPU twin tolerance) and needs
// no socket; the wire itself is tested in `remote::live_pass` and in the worker crate.

use super::{
    super::{
        remote_lane::{RemoteEngine, RemoteLane, open_with},
        split_pass::PassEngines,
        sweep_lane::Connect,
    },
    *,
};
use crate::{
    bridge::export_thread::remote::{
        LivePassFailure, RemoteCapability, scene_state_from_snapshot,
    },
    settings::WorkerSettings,
};
use pleochroma::optics::raytracer::FrameSolveReport;
use pleochroma_net::{SceneState, messages::gather_live};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

/// The chunks a scripted worker was asked for: first sample and tile indices, one per call.
type CallLog = Arc<Mutex<Vec<(u32, Vec<u32>)>>>;

/// A worker that answers like `pleochroma-worker` on the CPU, and from its `fail_from_call`-th
/// call on (1-based) breaks.
struct ScriptedWorker<'a> {
    scene: &'a SceneSnapshot,
    size: u32,
    calls: CallLog,
    fail_from_call: Option<usize>,
}

impl RemoteEngine for ScriptedWorker<'_> {
    fn trace(
        &mut self,
        _scene: &SceneState,
        (first_sample, spp): (u32, u32),
        live: &LiveTiles,
        cancel: &AtomicBool,
    ) -> Result<Vec<(Vec3, Vec3)>, LivePassFailure> {
        let call = {
            let mut calls = self.calls.lock().unwrap();
            calls.push((first_sample, live.indices().to_vec()));
            calls.len()
        };
        if self.fail_from_call.is_some_and(|from| call >= from) {
            return Err(LivePassFailure::Broken(
                "the scripted worker went away".to_owned(),
            ));
        }
        let size = self.size;
        let pixels = (size * size) as usize;
        with_export_ctx(
            CtxBase {
                scene: self.scene,
                pose: (0.3, 0.2),
                size: (size, size),
                gpu: &GpuBackend::disabled(),
                ray_gpu: None,
                cancel,
            },
            |ctx| {
                let ctx = ctx.expect("the context builds");
                let pass = Pass {
                    first_sample,
                    spp,
                    live: live.clone(),
                };
                let (mut sum, mut half_b) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
                let tables = CpuTables::of(ctx);
                let end = trace_live_pass(ctx, &tables, &pass, &mut sum, &mut half_b, cancel);
                if cancel.load(Ordering::Relaxed) {
                    return Err(LivePassFailure::Cancelled);
                }
                assert_eq!(end, PassEnd::Traced);
                Ok(gather_live(live, &sum, &half_b))
            },
        )
    }

    fn take_lost(&mut self) -> FrameSolveReport {
        FrameSolveReport::default()
    }
}

/// A worker whose every pass is black and says one solve failed in one pixel.
struct LossyWorker;

impl RemoteEngine for LossyWorker {
    fn trace(
        &mut self,
        _scene: &SceneState,
        _samples: (u32, u32),
        live: &LiveTiles,
        _cancel: &AtomicBool,
    ) -> Result<Vec<(Vec3, Vec3)>, LivePassFailure> {
        let pixels = usize::try_from(live.pixel_count()).unwrap();
        Ok(vec![(Vec3::ZERO, Vec3::ZERO); pixels])
    }

    fn take_lost(&mut self) -> FrameSolveReport {
        let mut lost = FrameSolveReport::default();
        lost.add_counts(1, 1);
        lost
    }
}

/// Fails when a worker's losses do not reach the export's note, or are noted again for
/// every pass.
#[test]
fn a_workers_lost_light_is_noted_once_for_the_export() {
    let scene = capture();
    let (size, pixels) = (24_u32, 24_usize * 24);
    let cancel = AtomicBool::new(false);
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (0.3, 0.2),
            size: (size, size),
            gpu: &GpuBackend::disabled(),
            ray_gpu: None,
            cancel: &cancel,
        },
        |ctx| {
            let ctx = ctx.expect("the context builds");
            let lane = RemoteLane {
                engines: vec![Box::new(LossyWorker)],
                scene: Some(scene_state_from_snapshot(&scene, size, size, 0.3, 0.2)),
                note: None,
                remote_only: true,
            };
            let mut engines = PassEngines::new(ctx, &cancel, false, lane, 9);
            let (mut sum, mut half_b) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
            let pass = Pass {
                first_sample: 0,
                spp: 2,
                live: LiveTiles::all(size, size, 8),
            };
            assert!(engines.trace(&pass, &mut sum, &mut half_b).is_ok());
            assert!(ctx.take_lost_light());
            assert!(engines.trace(&pass, &mut sum, &mut half_b).is_ok());
            assert!(!ctx.take_lost_light(), "once per export");
        },
    );
}

/// A lane with one scripted worker; `remote_only` makes this computer sit out.
fn scripted_lane<'a>(
    scene: &'a SceneSnapshot,
    size: u32,
    calls: &CallLog,
    fail_from_call: Option<usize>,
    remote_only: bool,
) -> RemoteLane<'a> {
    RemoteLane {
        engines: vec![Box::new(ScriptedWorker {
            scene,
            size,
            calls: Arc::clone(calls),
            fail_from_call,
        })],
        scene: Some(scene_state_from_snapshot(scene, size, size, 0.3, 0.2)),
        note: None,
        remote_only,
    }
}

/// An adaptive render driven through `lane`, returning the outcome and every progress report.
fn render_with_lane(
    scene: &SceneSnapshot,
    (size, cap): (u32, u32),
    lane: RemoteLane<'_>,
    compute_target: ComputeTarget,
) -> (
    Result<Accumulation, AccumulationOutcome>,
    Vec<ExportProgress>,
) {
    let cancel = AtomicBool::new(false);
    let taps = taps_with(settings(cap, 0.5));
    let mut reports = Vec::new();
    let outcome = with_export_ctx(
        CtxBase {
            scene,
            pose: (0.3, 0.2),
            size: (size, size),
            gpu: &GpuBackend::disabled(),
            ray_gpu: None,
            cancel: &cancel,
        },
        |ctx| {
            let ctx = ctx.expect("the context builds");
            let job = RenderJob {
                scene,
                cam_yaw: 0.3,
                cam_pitch: 0.2,
                width: size,
                height: size,
                samples_per_pixel: cap,
                sample_offset: 0,
                compute_target,
                worker: None,
                cancel: &cancel,
            };
            render_adaptive_with_lane(
                ctx,
                &job,
                LocalComputeTarget::Cpu,
                settings(cap, 0.5),
                &taps,
                lane,
                |progress| reports.push(progress),
            )
        },
    );
    (outcome, reports)
}

fn new_log() -> CallLog {
    Arc::new(Mutex::new(Vec::new()))
}

#[test]
fn an_adaptive_render_with_a_worker_is_the_local_render_and_the_split_is_sticky() {
    let scene = capture();
    let (size, cap) = (40_u32, 64_u32);
    let (local, _) = render_with_lane(
        &scene,
        (size, cap),
        RemoteLane::local_only(),
        ComputeTarget::LocalOnly,
    );
    let local = local.ok().expect("the local render completes");

    let calls = new_log();
    let lane = scripted_lane(&scene, size, &calls, None, false);
    let (split, _) = render_with_lane(&scene, (size, cap), lane, ComputeTarget::Both);
    let split = split.ok().expect("the split render completes");

    assert_eq!(split.accum, local.accum, "the same image, bit for bit");
    assert_eq!(
        split.adaptive, local.adaptive,
        "the same counts, so the same tiles were live in every pass"
    );

    let calls = calls.lock().unwrap();
    assert!(calls.len() >= 2, "the worker took part in several passes");
    let odd_tiles: Vec<u32> = (0..25).filter(|tile| tile % 2 == 1).collect();
    assert_eq!(calls[0].1, odd_tiles, "tile i goes to engine i % 2");
    for pair in calls.windows(2) {
        assert!(pair[1].0 > pair[0].0, "the passes advance");
        assert!(
            pair[1].1.iter().all(|tile| pair[0].1.contains(tile)),
            "a tile that stays live stays with its worker"
        );
    }
    assert!(
        calls
            .iter()
            .all(|(_, tiles)| tiles.iter().all(|t| t % 2 == 1))
    );
    drop(calls);
}

#[test]
fn a_remote_only_render_sends_every_tile_to_the_worker() {
    let scene = capture();
    let (size, cap) = (24_u32, 32_u32);
    let (local, _) = render_with_lane(
        &scene,
        (size, cap),
        RemoteLane::local_only(),
        ComputeTarget::LocalOnly,
    );
    let local = local.ok().expect("the local render completes");

    let calls = new_log();
    let lane = scripted_lane(&scene, size, &calls, None, true);
    let (remote, _) = render_with_lane(&scene, (size, cap), lane, ComputeTarget::RemoteOnly);
    let remote = remote.ok().expect("the remote render completes");

    assert_eq!(remote.accum, local.accum);
    assert_eq!(remote.adaptive, local.adaptive);
    let calls = calls.lock().unwrap();
    assert_eq!(
        calls[0].1,
        (0..9).collect::<Vec<u32>>(),
        "nothing stays here"
    );
}

#[test]
fn a_worker_that_fails_hands_its_tiles_back_and_is_not_asked_again() {
    let scene = capture();
    let (size, cap) = (40_u32, 64_u32);
    let (local, _) = render_with_lane(
        &scene,
        (size, cap),
        RemoteLane::local_only(),
        ComputeTarget::LocalOnly,
    );
    let local = local.ok().expect("the local render completes");

    let calls = new_log();
    // The worker answers the first pass and breaks on the second.
    let lane = scripted_lane(&scene, size, &calls, Some(2), false);
    let (split, reports) = render_with_lane(&scene, (size, cap), lane, ComputeTarget::Both);
    let split = split.ok().expect("the render survives the loss");

    assert_eq!(split.accum, local.accum, "the image does not notice");
    assert_eq!(split.adaptive, local.adaptive);
    assert_eq!(calls.lock().unwrap().len(), 2, "never asked again");
    let notes: Vec<String> = reports
        .into_iter()
        .filter_map(ExportProgress::into_note)
        .collect();
    assert_eq!(notes.len(), 2, "the loss and the closing line: {notes:?}");
    assert!(
        notes[0].contains("The coordinator stopped (the scripted worker went away)"),
        "{notes:?}"
    );
    assert!(notes[0].contains("this computer traces"), "{notes:?}");
}

#[test]
fn without_this_computer_a_failed_worker_fails_the_render() {
    let scene = capture();
    let calls = new_log();
    let lane = scripted_lane(&scene, 16, &calls, Some(1), true);
    let (outcome, _) = render_with_lane(&scene, (16, 32), lane, ComputeTarget::RemoteOnly);
    let Err(AccumulationOutcome::Failed(message)) = outcome else {
        panic!("a Remote Only render has nothing to fall back on");
    };
    assert_eq!(message, "The coordinator failed: the scripted worker went away");
}

/// A worker whose reply holds no pixels, so it never fits the tiles.
struct ShortWorker;

impl RemoteEngine for ShortWorker {
    fn trace(
        &mut self,
        _scene: &SceneState,
        _samples: (u32, u32),
        _live: &LiveTiles,
        _cancel: &AtomicBool,
    ) -> Result<Vec<(Vec3, Vec3)>, LivePassFailure> {
        Ok(Vec::new())
    }

    fn take_lost(&mut self) -> FrameSolveReport {
        FrameSolveReport::default()
    }
}

/// The two sentences about a lost coordinator, word for word.
#[test]
fn the_adaptive_render_names_the_coordinator_that_was_lost() {
    const WHY: &str = "the pixels it sent do not fit the tiles it was asked for";
    let scene = capture();
    let (size, pixels) = (24_u32, 24_usize * 24);
    let cancel = AtomicBool::new(false);
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (0.3, 0.2),
            size: (size, size),
            gpu: &GpuBackend::disabled(),
            ray_gpu: None,
            cancel: &cancel,
        },
        |ctx| {
            let ctx = ctx.expect("the context builds");
            let run = |workers: usize, remote_only: bool| {
                let lane = RemoteLane {
                    engines: (0..workers)
                        .map(|_| Box::new(ShortWorker) as Box<dyn RemoteEngine>)
                        .collect(),
                    scene: Some(scene_state_from_snapshot(&scene, size, size, 0.3, 0.2)),
                    note: None,
                    remote_only,
                };
                let mut engines = PassEngines::new(ctx, &cancel, false, lane, 9);
                let (mut sum, mut half_b) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
                let pass = Pass {
                    first_sample: 0,
                    spp: 2,
                    live: LiveTiles::all(size, size, 8),
                };
                engines.trace(&pass, &mut sum, &mut half_b)
            };

            let Ok(Some(note)) = run(1, false) else {
                panic!("this computer takes the tiles over");
            };
            assert_eq!(
                note.as_str(),
                format!(
                    "The coordinator stopped ({WHY}); this computer traces its tiles from here on."
                )
            );

            let Err(AccumulationOutcome::Failed(why)) = run(1, true) else {
                panic!("nothing to fall back on");
            };
            assert_eq!(why, format!("The coordinator failed: {WHY}"));

            let Ok(Some(note)) = run(2, false) else {
                panic!("this computer takes the tiles over");
            };
            for said in [
                "its tiles move to the next computer.",
                "this computer traces its tiles from here on.",
            ] {
                assert_eq!(note.as_str().matches(said).count(), 1, "{note:?}");
            }
        },
    );
}

#[test]
fn a_split_pass_merges_into_the_buffers_of_a_local_pass_and_failover_is_deterministic() {
    let scene = capture();
    let (size, pixels) = (24_u32, 24_usize * 24);
    let cancel = AtomicBool::new(false);
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (0.3, 0.2),
            size: (size, size),
            gpu: &GpuBackend::disabled(),
            ray_gpu: None,
            cancel: &cancel,
        },
        |ctx| {
            let ctx = ctx.expect("the context builds");
            // Two passes of the whole frame (an odd first sample, so half-buffer B has work).
            let passes = [(5_u32, 6_u32), (11, 6)];
            let pass = |(first_sample, spp): (u32, u32)| Pass {
                first_sample,
                spp,
                live: LiveTiles::all(size, size, 8),
            };
            let run = |lane: RemoteLane<'_>| {
                let mut engines = PassEngines::new(ctx, &cancel, false, lane, 9);
                let (mut sum, mut half_b) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
                let notes: Vec<Option<crate::bridge::progress_note::ProgressNote>> = passes
                    .iter()
                    .map(|&p| {
                        engines
                            .trace(&pass(p), &mut sum, &mut half_b)
                            .ok()
                            .expect("the pass completes")
                    })
                    .collect();
                (sum, half_b, notes, engines.assignment().clone())
            };

            let (want_sum, want_half, _, _) = run(RemoteLane::local_only());
            assert!(want_half.iter().any(|v| *v != Vec3::ZERO));

            let calls = new_log();
            let (sum, half_b, notes, assignment) =
                run(scripted_lane(&scene, size, &calls, None, false));
            assert_eq!(sum, want_sum, "the merged sums are the local pass's");
            assert_eq!(half_b, want_half, "so is the merged odd-sample half-buffer");
            assert_eq!(notes, [None, None]);
            assert!(assignment.is_alive(1));
            assert_eq!(calls.lock().unwrap().len(), 2);

            // The worker dies on the second pass: same buffers, and the tiles are all here now.
            let calls = new_log();
            let (sum, half_b, notes, assignment) =
                run(scripted_lane(&scene, size, &calls, Some(2), false));
            assert_eq!(sum, want_sum);
            assert_eq!(half_b, want_half);
            assert_eq!(notes[0], None);
            assert!(
                notes[1]
                    .as_ref()
                    .is_some_and(|n| n.as_str().contains("stopped"))
            );
            assert!(!assignment.is_alive(1));
            assert!((0..9).all(|tile| assignment.owner(tile) == Some(0)));
        },
    );
}

/// A worker that raises the render's cancel in the middle of its pass and reports it, the way a
/// stopped remote stream does.
struct CancellingWorker;

impl RemoteEngine for CancellingWorker {
    fn trace(
        &mut self,
        _scene: &SceneState,
        _samples: (u32, u32),
        _live: &LiveTiles,
        cancel: &AtomicBool,
    ) -> Result<Vec<(Vec3, Vec3)>, LivePassFailure> {
        cancel.store(true, Ordering::Relaxed);
        Err(LivePassFailure::Cancelled)
    }

    fn take_lost(&mut self) -> FrameSolveReport {
        FrameSolveReport::default()
    }
}

/// A cancel in the middle of a pass of `PassEngines::trace` (here raised
/// by a worker while this computer's share traces beside it) ends the pass as `Cancelled`, never
/// as a finished pass or a failover, whichever side sees the cancel first. The caller then drops
/// the half-merged sums (the contract of `trace_live_pass`).
#[test]
fn a_cancel_in_the_middle_of_a_split_pass_ends_it_cancelled() {
    let scene = capture();
    let (size, pixels) = (24_u32, 24_usize * 24);
    let cancel = AtomicBool::new(false);
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (0.3, 0.2),
            size: (size, size),
            gpu: &GpuBackend::disabled(),
            ray_gpu: None,
            cancel: &cancel,
        },
        |ctx| {
            let ctx = ctx.expect("the context builds");
            let lane = RemoteLane {
                engines: vec![Box::new(CancellingWorker)],
                scene: Some(scene_state_from_snapshot(&scene, size, size, 0.3, 0.2)),
                note: None,
                remote_only: false,
            };
            let mut engines = PassEngines::new(ctx, &cancel, false, lane, 9);
            let (mut sum, mut half_b) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
            let pass = Pass {
                first_sample: 5,
                spp: 6,
                live: LiveTiles::all(size, size, 8),
            };
            let result = engines.trace(&pass, &mut sum, &mut half_b);
            assert!(
                matches!(result, Err(AccumulationOutcome::Cancelled)),
                "a mid-pass cancel is a cancel, not a failover or a finished pass"
            );
            assert!(cancel.load(Ordering::Relaxed));
        },
    );
}

/// The job of one 24 x 24 frame of a sweep at camera yaw `yaw`.
fn sweep_job<'a>(
    scene: &'a SceneSnapshot,
    worker: &'a WorkerSettings,
    cancel: &'a AtomicBool,
    compute_target: ComputeTarget,
    yaw: f32,
) -> RenderJob<'a> {
    RenderJob {
        scene,
        cam_yaw: yaw,
        cam_pitch: 0.2,
        width: 24,
        height: 24,
        samples_per_pixel: 32,
        sample_offset: 0,
        compute_target,
        worker: Some(worker),
        cancel,
    }
}

/// A carry whose sweep has probed a coordinator for `worker`.
fn probed_carry(worker: &WorkerSettings) -> AccumulationCarry {
    AccumulationCarry {
        remote_probed: true,
        remote_capability: Some(RemoteCapability {
            worker: worker.clone(),
            max_pixels: 1 << 20,
            hdr: false,
            coordinator: true,
            zoning: false,
        }),
        ..AccumulationCarry::default()
    }
}

/// A worker whose every pass is lost.
struct GoneWorker;

impl RemoteEngine for GoneWorker {
    fn trace(
        &mut self,
        _scene: &SceneState,
        _samples: (u32, u32),
        _live: &LiveTiles,
        _cancel: &AtomicBool,
    ) -> Result<Vec<(Vec3, Vec3)>, LivePassFailure> {
        Err(LivePassFailure::Broken("gone".to_owned()))
    }

    fn take_lost(&mut self) -> FrameSolveReport {
        FrameSolveReport::default()
    }
}

/// The first connection gives a [`GoneWorker`], every later one is refused.
fn once_then_no_route(
    connects: &Arc<AtomicUsize>,
) -> impl FnOnce(RemoteCapability) -> Connect + use<> {
    let connects = Arc::clone(connects);
    move |_| {
        Box::new(move || {
            if connects.fetch_add(1, Ordering::SeqCst) == 0 {
                Ok(Box::new(GoneWorker) as Box<dyn RemoteEngine>)
            } else {
                Err("no route".to_owned())
            }
        })
    }
}

/// One pass of every tile through the first engine of `lane`.
fn trace_frame(lane: &mut RemoteLane<'_>) -> Result<Vec<(Vec3, Vec3)>, LivePassFailure> {
    let state = lane.scene.clone().expect("a lane with engines has a scene");
    lane.engines[0].trace(
        &state,
        (0, 2),
        &LiveTiles::all(24, 24, 8),
        &AtomicBool::new(false),
    )
}

#[test]
fn a_sweep_connects_once_for_all_its_adaptive_frames() {
    let scene = capture();
    let worker = WorkerSettings::default();
    let cancel = AtomicBool::new(false);
    let mut carry = probed_carry(&worker);
    let connects = Arc::new(AtomicUsize::new(0));
    for yaw in [0.1_f32, 0.2, 0.3] {
        let job = sweep_job(&scene, &worker, &cancel, ComputeTarget::Both, yaw);
        let counted = Arc::clone(&connects);
        let opened = open_with(&job, &mut carry, |_| {
            Box::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);
                Ok(Box::new(LossyWorker) as Box<dyn RemoteEngine>)
            })
        });
        let Ok(mut lane) = opened else {
            panic!("the lane opens");
        };
        assert_eq!(lane.engines.len(), 1);
        assert_eq!(lane.note, None);
        assert!(!lane.remote_only);
        assert_eq!(
            lane.scene.as_ref().map(|state| state.yaw.to_bits()),
            Some(yaw.to_bits())
        );
        assert!(trace_frame(&mut lane).is_ok());
    }
    assert_eq!(connects.load(Ordering::SeqCst), 1);
}

#[test]
fn a_coordinator_that_stays_away_is_left_alone_and_said_once() {
    let scene = capture();
    let worker = WorkerSettings::default();
    let cancel = AtomicBool::new(false);
    let gone = Err(LivePassFailure::Broken("gone".to_owned()));

    let job = sweep_job(&scene, &worker, &cancel, ComputeTarget::Both, 0.1);
    let mut carry = probed_carry(&worker);
    let connects = Arc::new(AtomicUsize::new(0));
    {
        let Ok(mut first) = open_with(&job, &mut carry, once_then_no_route(&connects)) else {
            panic!("the lane opens");
        };
        assert_eq!(first.engines.len(), 1);
        assert_eq!(trace_frame(&mut first), gone);
    }
    {
        let Ok(second) = open_with(&job, &mut carry, once_then_no_route(&connects)) else {
            panic!("this computer takes over");
        };
        assert!(second.engines.is_empty() && second.scene.is_none());
        assert_eq!(
            second.note.as_deref(),
            Some(
                "The coordinator could not be reached (no route). Rendering on this computer \
                 only."
            )
        );
    }
    assert!(carry.remote_capability.is_none() && carry.remote_probed);
    {
        let Ok(third) = open_with(&job, &mut carry, once_then_no_route(&connects)) else {
            panic!("this computer goes on");
        };
        assert!(third.engines.is_empty());
        assert_eq!(third.note, None);
    }
    assert_eq!(connects.load(Ordering::SeqCst), 2);

    let job = sweep_job(&scene, &worker, &cancel, ComputeTarget::RemoteOnly, 0.1);
    let mut carry = probed_carry(&worker);
    let connects = Arc::new(AtomicUsize::new(0));
    {
        let Ok(mut first) = open_with(&job, &mut carry, once_then_no_route(&connects)) else {
            panic!("the lane opens");
        };
        assert_eq!(trace_frame(&mut first), gone);
    }
    let second = open_with(&job, &mut carry, once_then_no_route(&connects));
    let Err(AccumulationOutcome::Failed(why)) = second else {
        panic!("Remote Only has nothing to fall back on");
    };
    assert_eq!(
        why,
        "The coordinator could not be reached (no route). Remote Only cannot render this \
         scene; choose Local Only or Local + Remote."
    );
}

#[test]
fn an_adaptive_sweep_probes_an_unreachable_coordinator_once() {
    let scene = capture();
    // Nothing answers there.
    let worker = WorkerSettings {
        address: "127.0.0.1:1".to_owned(),
        cert_dir: std::env::temp_dir().display().to_string(),
        ..WorkerSettings::default()
    };
    let cancel = AtomicBool::new(false);
    let mut carry = AccumulationCarry::with_taps(taps_with(settings(16, 0.5)));
    let mut notes = Vec::new();
    for _ in 0..3 {
        let outcome = render_accumulation(
            RenderSetup {
                scene: &scene,
                pose: (0.3, 0.2),
                params: params(&scene, 16, 16),
                gpu: &GpuBackend::disabled(),
                local_compute: LocalComputeTarget::Cpu,
            },
            ComputeTarget::Both,
            Some(&worker),
            &mut carry,
            &cancel,
            |message| notes.extend(message.into_note()),
        );
        assert!(matches!(outcome, AccumulationOutcome::Completed(_)));
    }
    let lost = notes
        .iter()
        .filter(|note| note.ends_with("Rendering locally only."))
        .count();
    assert_eq!(lost, 1, "{notes:?}");
    assert!(carry.remote_probed);
    assert!(carry.adaptive_lane.is_none());
}
