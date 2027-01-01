//! The decline notice of a cached GPU pass, given by both callers of the cached GPU entry
//! . The GPU's outcomes are scripted; no adapter is needed. The live caller's
//! half is in `adaptive/decline_notice_tests.rs`.

use super::*;
use crate::bridge::{export_thread::batch::BatchEnd, render_thread::RenderContext};
use pleochroma::{
    optics::raytracer::surface::SurfaceScene,
    renderer::{
        frame_scene::{SceneError, StoneExtras},
        gpu_backend::GpuAccumulate,
        path_cache::{CacheOptions, PathCacheFrame, Placement},
    },
};
use std::sync::PoisonError;

/// Pixels per side.
pub(super) const SIZE: u32 = 16;
pub(super) const FIRST: &str = "first scripted cause";
pub(super) const SECOND: &str = "second scripted cause";

/// What one render with a scripted GPU left behind.
struct Render {
    notices: Vec<&'static str>,
    ends: Vec<BatchEnd>,
    accum: Vec<Vec3>,
}

/// Runs `body` on the context of one render that shades from a path cache, with the cache's GPU
/// side when `with_gpu`, after scripting the outcomes of its cached GPU calls.
pub(super) fn with_cached_ctx<R>(
    with_gpu: bool,
    script: &[GpuAccumulate],
    body: impl FnOnce(&ExportCtx<'_>, &CacheRun<'_>) -> R,
) -> R {
    let mut scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
    scene.material = GemMaterial::sapphire();
    let camera =
        camera_of(&scene, (scene.yaw, scene.pitch)).expect("the test scene's camera is valid");
    let environment = scene.environment_at(scene.yaw);
    let traced = scene.traced_material();
    let frame_scene = frame_scene_of(&scene, &camera, (SIZE, SIZE), &traced, environment);
    let soa = build_plane_soa(&scene.active_planes);
    let frame = PathCacheFrame::new(
        &frame_scene,
        &soa,
        StoneExtras {
            tools: &scene.tools,
            fluorescence: &scene.fluorescence,
            surface: SurfaceScene::IDEAL,
        },
        CacheOptions::default(),
    )
    .expect("the sapphire is cacheable");
    let (gpu, cancel) = (GpuBackend::disabled(), AtomicBool::new(false));
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (scene.yaw, scene.pitch),
            size: (SIZE, SIZE),
            gpu: &gpu,
            ray_gpu: None,
            cancel: &cancel,
        },
        |base| {
            let base = base.expect("the context is built");
            let gpu_cache = with_gpu
                .then(|| cache_run::gpu_cache(&gpu, &frame, &Placement::SystemRam))
                .flatten();
            assert_eq!(gpu_cache.is_some(), with_gpu);
            let run = CacheRun::new(&frame, gpu_cache, &frame_scene, &soa);
            run.probe
                .script
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend(script.iter().copied());
            let ctx = ExportCtx {
                width: base.width,
                height: base.height,
                camera: base.camera,
                scene: base.scene,
                prepared: base.prepared.clone(),
                gpu: base.gpu,
                gpu_scene: base.gpu_scene,
                tray_declines: Vec::new(),
                surface: base.surface,
                gpu_retired: base.gpu_retired,
                ray: base.ray,
                ray_gpu: base.ray_gpu,
                path_cache: Some(run),
                cache_note: Mutex::new(None),
                cache_not_kept: false,
                lost_light: AtomicBool::new(false),
                lost_light_waiting: AtomicBool::new(false),
                polls: PollHook::default(),
                gpu_probe: GpuProbe::default(),
            };
            let run = ctx.path_cache.as_ref().expect("just set");
            body(&ctx, run)
        },
    )
}

#[test]
fn a_decline_goes_in_front_of_the_waiting_note() {
    with_cached_ctx(false, &[], |ctx, _| {
        let taken = || ctx.take_cache_note().map(ProgressNote::into_text);
        ctx.queue_cache_note("Second");
        ctx.queue_note_first("First");
        assert_eq!(taken().as_deref(), Some("First. Second."));
        ctx.queue_note_first("Alone");
        assert_eq!(taken().as_deref(), Some("Alone."));
    });
}

/// Fails when a loss of light is queued among the notes, sent twice, or sent for a clean
/// report.
#[test]
fn a_loss_is_said_once_and_never_as_a_note() {
    use super::notes::send_lost_light;
    use pleochroma::optics::raytracer::{FieldSolveFailures, FrameSolveReport};

    let mut failures = FieldSolveFailures::NONE;
    failures.record(3);
    let mut own = FrameSolveReport::default();
    own.record(7, failures);
    with_cached_ctx(false, &[], |ctx, _| {
        let mut seen = Vec::new();
        ctx.note_solve_failures(&FrameSolveReport::default());
        assert!(!ctx.lost_light());
        send_lost_light(ctx, &mut |message| seen.push(message));
        assert_eq!(seen.len(), 0, "a clean report");
        ctx.note_solve_failures(&own);
        send_lost_light(ctx, &mut |message| seen.push(message));
        send_lost_light(ctx, &mut |message| seen.push(message));
        ctx.note_solve_failures(&own);
        send_lost_light(ctx, &mut |message| seen.push(message));
        assert_eq!(seen.len(), 1);
        assert!(matches!(seen[0], ExportProgress::LostLight));
        assert!(ctx.lost_light());
        assert_eq!(ctx.take_cache_note(), None);
    });
}

/// The decline notices `run` gave.
pub(super) fn notices(run: &CacheRun<'_>) -> Vec<&'static str> {
    run.probe
        .notices
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Two fixed-spp batches of one render whose cached GPU calls report `script` in turn.
fn fixed(with_gpu: bool, script: &[GpuAccumulate]) -> Render {
    with_cached_ctx(with_gpu, script, |ctx, run| {
        let cancel = AtomicBool::new(false);
        let mut accum = vec![Vec3::ZERO; (SIZE * SIZE) as usize];
        let ends = vec![
            run.accumulate(ctx, 0, 2, &mut accum, &cancel),
            run.accumulate(ctx, 2, 2, &mut accum, &cancel),
        ];
        Render {
            notices: notices(run),
            ends,
            accum,
        }
    })
}

/// A fixed-spp batch asks the GPU for the sums only: it hands over no half-buffer B.
#[test]
fn a_batch_offers_the_card_no_second_buffer() {
    with_cached_ctx(
        true,
        &[GpuAccumulate::Done, GpuAccumulate::Done],
        |ctx, run| {
            let cancel = AtomicBool::new(false);
            let mut accum = vec![Vec3::ZERO; (SIZE * SIZE) as usize];
            for first in [0, 2] {
                let end = run.accumulate(ctx, first, 2, &mut accum, &cancel);
                assert_eq!(end, BatchEnd::Done);
            }
            let second_sums = run
                .probe
                .second_sums
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            assert_eq!(second_sums, [false, false]);
        },
    );
}

/// Each fixed-spp render reports the reason of its first declined or refused
/// pass once, traces the batch on the CPU, and says nothing for a successful or cancelled pass.
/// Fails when the caller's notification is removed or forwards another reason.
#[test]
fn each_cached_batch_render_reports_its_first_decline_once() {
    let cpu = fixed(false, &[]);
    assert_eq!(cpu.notices, [] as [&str; 0]);
    assert!(cpu.accum.iter().any(|pixel| *pixel != Vec3::ZERO));

    let declined = fixed(
        true,
        &[
            GpuAccumulate::Declined(FIRST),
            GpuAccumulate::Declined(SECOND),
        ],
    );
    assert_eq!(declined.notices, [FIRST]);
    assert_eq!(declined.ends, [BatchEnd::Done, BatchEnd::Done]);
    assert_eq!(declined.accum, cpu.accum, "the CPU result, byte for byte");

    let other = fixed(true, &[GpuAccumulate::Declined(SECOND)]);
    assert_eq!(other.notices, [SECOND], "the second render's own cause");

    let refused = fixed(true, &[GpuAccumulate::Refused(SceneError::Buffer)]);
    assert_eq!(refused.notices, [SceneError::Buffer.message()]);
    assert_eq!(refused.accum, cpu.accum);

    let done = fixed(true, &[GpuAccumulate::Done, GpuAccumulate::Done]);
    assert_eq!(done.notices, [] as [&str; 0]);
    let cancelled = fixed(true, &[GpuAccumulate::Cancelled, GpuAccumulate::Cancelled]);
    assert_eq!(cancelled.notices, [] as [&str; 0]);
    assert_eq!(cancelled.ends, [BatchEnd::Cancelled, BatchEnd::Cancelled]);
}
