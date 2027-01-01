//! The light a picture loses to failed crystal boundary solves reaches the caller of exactly
//! that picture, through every entry of [`GpuBackend`].
//!
//! The fault is the seam `GpuBackend::count_channel_three_as_failed` (a patch of the one line
//! of the crystal bounce that counts a solve's outcome). The tests need an adapter: they skip
//! with a note without one, or fail under `PLEOCHROMA_REQUIRE_GPU=1`.

use std::sync::{PoisonError, atomic::AtomicBool};

use glam::Vec3;

use super::{
    CacheTier, GpuAccumulate, GpuBackend, GpuBatchItem, GpuPass, GpuPathCache, GpuPictureOutput,
    GpuSceneRef, GpuWorkLimits, backend::TurnEnd, tests::acquire_or_skip,
};
use crate::{
    geometry::{GpuFacetPlane, cuts::StandardGemCuts},
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, FieldSolveFailures, FrameSolveReport, LightingPreset, build_plane_soa,
            refraction::InjectedFieldSolveFailure, surface::SurfaceScene,
        },
    },
    renderer::{
        adaptive::{LiveTiles, Pass},
        frame_scene::StoneExtras,
        gpu::frame::live_pixel_indices,
        path_cache::{BuildSettings, CacheOptions, PathCacheFrame},
    },
};

const FRAME: (u32, u32) = (40, 36);
const PIXELS: u32 = FRAME.0 * FRAME.1;
/// The channel the seam counts as failed.
const FAILED: usize = 3;
const SPP: u32 = 2;

/// A stone in a view so narrow (8 degrees; the frame's top corners leave the stone beyond 8.7)
/// that every camera ray enters it, with one bounce: a zircon solves exactly one crystal
/// boundary per sample, a diamond (cubic) none.
struct Narrow {
    camera: Camera,
    planes: Vec<GpuFacetPlane>,
    zircon: GemMaterial,
    diamond: GemMaterial,
}

impl Narrow {
    fn new() -> Self {
        Self {
            camera: Camera::new(0.35, 0.28, 5.0, 8.0).expect("a fixed pose is a valid camera"),
            planes: StandardGemCuts::standard_round_brilliant(),
            zircon: GemMaterial::by_name("Zircon").expect("built-in material"),
            diamond: GemMaterial::diamond(),
        }
    }

    fn scene<'a>(&'a self, material: &'a GemMaterial) -> GpuSceneRef<'a> {
        GpuSceneRef {
            interior_extent: None,
            camera: &self.camera,
            width: FRAME.0,
            height: FRAME.1,
            planes: &self.planes,
            facet_finishes: &[],
            material,
            max_bounces: 1,
            environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
            estimator: None,
        }
    }
}

const fn pass<'a>(scene: &'a GpuSceneRef<'a>) -> GpuPass<'a> {
    GpuPass {
        scene,
        tools: &[],
        surface: &SurfaceScene::IDEAL,
        sample_offset: 0,
        spp: SPP,
    }
}

/// The report worked out by hand: each of `pixels` loses channel 3 once per sample.
fn expected(pixels: impl IntoIterator<Item = u32>, spp: u32) -> FrameSolveReport {
    let mut once = FieldSolveFailures::NONE;
    once.record(FAILED);
    let mut report = FrameSolveReport::default();
    for pixel in pixels {
        for _ in 0..spp {
            report.record(pixel, once);
        }
    }
    report
}

/// A backend whose kernels count channel 3 as failed, or `None` without an adapter.
fn lossy_backend(test: &str) -> Option<GpuBackend> {
    let backend = acquire_or_skip(test)?;
    assert!(backend.count_channel_three_as_failed());
    Some(backend)
}

/// Whether nothing of any request is left in the renderer.
fn renderer_holds_nothing(backend: &GpuBackend) -> bool {
    backend
        .renderer
        .as_ref()
        .expect("an adapter is in use")
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take_solve_report()
        .is_clean()
}

/// One ordinary picture of `material`, with its outcome and its report.
fn single(
    backend: &GpuBackend,
    fixture: &Narrow,
    material: &GemMaterial,
) -> (GpuAccumulate, FrameSolveReport) {
    let scene = fixture.scene(material);
    let mut accum = vec![Vec3::ZERO; PIXELS as usize];
    let mut lost = FrameSolveReport::default();
    let outcome = backend.try_accumulate_geom_surface_cancellable(
        pass(&scene),
        &mut accum,
        &AtomicBool::new(false),
        &mut lost,
    );
    (outcome, lost)
}

/// One live pass of `material` over `live`, with its outcome and its report.
fn live_pass(
    backend: &GpuBackend,
    fixture: &Narrow,
    material: &GemMaterial,
    live: &LiveTiles,
) -> (GpuAccumulate, FrameSolveReport) {
    let scene = fixture.scene(material);
    let mut accum = vec![Vec3::ZERO; PIXELS as usize];
    let mut half_b = accum.clone();
    let mut lost = FrameSolveReport::default();
    let outcome = backend.try_accumulate_geom_surface_live_cancellable(
        pass(&scene),
        live,
        &mut accum,
        &mut half_b,
        &AtomicBool::new(false),
        &mut lost,
    );
    (outcome, lost)
}

fn two_tiles() -> LiveTiles {
    LiveTiles::from_indices(FRAME.0, FRAME.1, 16, vec![1, 4])
}

/// Lost light, single-picture entries: fails when an entry hands out no report, another
/// picture's or a doubled one, or leaves losses in the renderer (an entry that never
/// reads them leaves every picture's in the renderer).
#[test]
fn every_picture_entry_reports_its_own_picture() {
    let Some(backend) = lossy_backend("every_picture_entry_reports_its_own_picture") else {
        return;
    };
    let fixture = Narrow::new();
    let scene = fixture.scene(&fixture.zircon);
    let whole = expected(0..PIXELS, SPP);
    let never = AtomicBool::new(false);
    let mut accum = vec![Vec3::ZERO; PIXELS as usize];

    let mut lost = FrameSolveReport::default();
    assert!(backend.try_accumulate_geom_surface(
        &scene,
        &[],
        &SurfaceScene::IDEAL,
        0,
        SPP,
        &mut GpuPictureOutput {
            accum: &mut accum,
            lost: &mut lost,
        },
    ));
    assert_eq!(lost, whole, "geom_surface");
    assert!(renderer_holds_nothing(&backend));

    assert_eq!(
        single(&backend, &fixture, &fixture.zircon),
        (GpuAccumulate::Done, whole.clone())
    );
    let mut lost = FrameSolveReport::default();
    let outcome =
        backend.try_accumulate_filtered(pass(&scene), &mut accum, &never, |_| {}, &mut lost);
    assert_eq!((outcome, &lost), (GpuAccumulate::Done, &whole), "filtered");
    // The report is merged into, not replaced: a second picture adds its samples.
    let (outcome, _) =
        backend.try_accumulate_filtered_timed(pass(&scene), &mut accum, &never, |_| {}, &mut lost);
    assert_eq!(outcome, GpuAccumulate::Done);
    assert_eq!(lost, expected(0..PIXELS, 2 * SPP), "filtered_timed merges");
    assert!(renderer_holds_nothing(&backend));
    assert_eq!(
        single(&backend, &fixture, &fixture.diamond),
        (GpuAccumulate::Done, FrameSolveReport::default())
    );
}

/// Lost light, live entries: fails when a live pass hands out no report, another
/// picture's, or one with positions in the live list instead of frame pixels, or leaves losses
/// in the renderer.
#[test]
fn every_live_entry_reports_the_frame_pixels_of_its_own_pass() {
    let Some(backend) = lossy_backend("every_live_entry_reports_the_frame_pixels_of_its_own_pass")
    else {
        return;
    };
    let fixture = Narrow::new();
    let scene = fixture.scene(&fixture.zircon);
    let never = AtomicBool::new(false);
    let mut accum = vec![Vec3::ZERO; PIXELS as usize];
    let live = two_tiles();
    let live_expected = expected(live_pixel_indices(&live), SPP);
    assert_eq!(
        live_pass(&backend, &fixture, &fixture.zircon, &live),
        (GpuAccumulate::Done, live_expected.clone()),
        "live_cancellable"
    );
    let mut half_b = accum.clone();
    let mut lost = FrameSolveReport::default();
    let (outcome, tuples) = backend.try_accumulate_geom_surface_live_observed(
        pass(&scene),
        &live,
        &mut accum,
        &mut half_b,
        &never,
        &mut lost,
    );
    assert_eq!(outcome, GpuAccumulate::Done);
    assert!(tuples > 0);
    assert_eq!(lost, live_expected, "live_observed");

    assert_eq!(
        live_pass(&backend, &fixture, &fixture.diamond, &live),
        (GpuAccumulate::Done, FrameSolveReport::default())
    );
    assert!(renderer_holds_nothing(&backend));
}

/// Fails when a request that is cancelled or declined after its turn did the work leaves
/// its losses in the renderer or hands them to its caller or to the next request (as a turn
/// loop that never takes them does).
#[test]
fn a_cancelled_or_declined_request_leaves_nothing_behind() {
    let Some(backend) = lossy_backend("a_cancelled_or_declined_request_leaves_nothing_behind")
    else {
        return;
    };
    let fixture = Narrow::new();
    let live = two_tiles();
    let live_expected = expected(live_pixel_indices(&live), SPP);
    let arm = |end| {
        *backend
            .end_after_turn
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some((0, end));
    };
    for end in [TurnEnd::Cancel, TurnEnd::Decline] {
        for through_live in [false, true] {
            arm(end);
            let (outcome, lost) = if through_live {
                live_pass(&backend, &fixture, &fixture.zircon, &live)
            } else {
                single(&backend, &fixture, &fixture.zircon)
            };
            match end {
                TurnEnd::Cancel => assert_eq!(outcome, GpuAccumulate::Cancelled),
                TurnEnd::Decline => assert!(outcome.decline_reason().is_some(), "{outcome:?}"),
            }
            assert_eq!(lost, FrameSolveReport::default(), "{end:?} {through_live}");
            assert!(renderer_holds_nothing(&backend), "{end:?} {through_live}");
            assert_eq!(
                single(&backend, &fixture, &fixture.diamond),
                (GpuAccumulate::Done, FrameSolveReport::default())
            );
            assert_eq!(
                live_pass(&backend, &fixture, &fixture.zircon, &live),
                (GpuAccumulate::Done, live_expected.clone())
            );
        }
    }
}

/// Fails when a picture traced over many turns loses a turn's losses or counts one
/// twice, or a chunk books them at the wrong pixel.
#[test]
fn a_picture_of_many_turns_reports_every_pixel_once_per_sample() {
    let Some(backend) =
        lossy_backend("a_picture_of_many_turns_reports_every_pixel_once_per_sample")
    else {
        return;
    };
    // 100 pixels a chunk at 2 samples, one chunk a turn: at least 15 turns.
    backend.set_work_limits(GpuWorkLimits {
        max_frame_pixels: u64::from(PIXELS),
        max_samples_per_call: SPP,
        chunk_budget_bytes: 200 * 3 * size_of::<f32>(),
        chunks_per_turn: 1,
    });
    let fixture = Narrow::new();
    assert_eq!(
        single(&backend, &fixture, &fixture.zircon),
        (GpuAccumulate::Done, expected(0..PIXELS, SPP))
    );
    assert_eq!(
        live_pass(
            &backend,
            &fixture,
            &fixture.zircon,
            &LiveTiles::all(FRAME.0, FRAME.1, 16)
        ),
        (GpuAccumulate::Done, expected(0..PIXELS, SPP))
    );
}

/// Fails when the resident run or the batch counts a loss twice, takes another picture's,
/// or leaves one for the next request.
#[test]
fn resident_runs_and_batches_count_nothing_twice() {
    let Some(backend) = lossy_backend("resident_runs_and_batches_count_nothing_twice") else {
        return;
    };
    let fixture = Narrow::new();
    let live = two_tiles();
    let never = AtomicBool::new(false);
    let scene = fixture.scene(&fixture.zircon);
    let mut run = backend
        .try_adaptive_resident(&scene, &[], &SurfaceScene::IDEAL, SPP)
        .expect("a resident run");
    let resident_pass = Pass {
        first_sample: 0,
        spp: SPP,
        live: live.clone(),
    };
    assert_eq!(run.pass(&resident_pass, &never), GpuAccumulate::Done);
    let (_, _, lost) = run.finish().expect("the run delivers its sums");
    assert_eq!(lost, expected(live_pixel_indices(&live), SPP), "resident");
    assert!(renderer_holds_nothing(&backend));

    let materials = [&fixture.zircon, &fixture.diamond, &fixture.zircon];
    let mut outs = vec![vec![Vec3::ZERO; PIXELS as usize]; materials.len()];
    let mut items: Vec<GpuBatchItem<'_>> = materials
        .iter()
        .zip(&mut outs)
        .map(|(material, out)| GpuBatchItem {
            scene: fixture.scene(material),
            tools: &[],
            surface: SurfaceScene::IDEAL,
            first_sample: 0,
            samples: SPP,
            out: out.as_mut_slice(),
        })
        .collect();
    let mut reports = Vec::new();
    backend.try_accumulate_batch_cancellable(&mut items, &never, &mut |index, outcome, lost| {
        reports.push((index, outcome, lost));
    });
    let whole = expected(0..PIXELS, SPP);
    assert_eq!(
        reports,
        [
            (0, GpuAccumulate::Done, whole.clone()),
            (1, GpuAccumulate::Done, FrameSolveReport::default()),
            (2, GpuAccumulate::Done, whole.clone()),
        ]
    );
    assert_eq!(
        single(&backend, &fixture, &fixture.zircon),
        (GpuAccumulate::Done, whole)
    );
}

/// Fails when one backend's report holds what another's request lost.
#[test]
fn two_backends_do_not_mix_their_reports() {
    let test = "two_backends_do_not_mix_their_reports";
    let (Some(lossy), Some(clean)) = (lossy_backend(test), acquire_or_skip(test)) else {
        return;
    };
    let fixture = Narrow::new();
    let (from_lossy, from_clean) = std::thread::scope(|scope| {
        let a = scope.spawn(|| single(&lossy, &fixture, &fixture.zircon));
        let b = scope.spawn(|| single(&clean, &fixture, &fixture.zircon));
        (
            a.join().expect("the lossy request does not panic"),
            b.join().expect("the clean request does not panic"),
        )
    });
    assert_eq!(from_lossy, (GpuAccumulate::Done, expected(0..PIXELS, SPP)));
    assert_eq!(
        from_clean,
        (GpuAccumulate::Done, FrameSolveReport::default())
    );
}

const CACHE_FRAME: (u32, u32) = (32, 24);
const CACHE_TILE: u32 = 8;
const CACHE_SPP: u32 = 4;

/// The pixels a report names, in order.
fn named(report: &FrameSolveReport) -> Vec<u32> {
    report.pixels().map(|(pixel, _)| pixel).collect()
}

/// One cached pass of the whole frame.
fn cached_pass(
    backend: &GpuBackend,
    scene: &GpuSceneRef<'_>,
    cache: &GpuPathCache<'_, '_, '_>,
) -> GpuAccumulate {
    let mut accum = vec![Vec3::ZERO; (CACHE_FRAME.0 * CACHE_FRAME.1) as usize];
    let mut half_b = accum.clone();
    backend.try_accumulate_cached_live_cancellable(
        GpuPass {
            scene,
            tools: &[],
            surface: &SurfaceScene::IDEAL,
            sample_offset: 0,
            spp: CACHE_SPP,
        },
        &LiveTiles::all(CACHE_FRAME.0, CACHE_FRAME.1, CACHE_TILE),
        cache,
        &mut accum,
        &mut half_b,
        &AtomicBool::new(false),
    )
}

/// Cached entry: fails when the slab turns or the rest pass record nothing in the cache
/// frame's report, a reused cache reports other pixels, samples completed on the host and on
/// the graphics card report other pixels, or a declined or cancelled pass records its host
/// completions or turns there (neither at once on host completion, nor not at all from a turn
/// loop).
#[test]
fn a_cached_pass_records_its_losses_only_when_it_finishes() {
    let Some(backend) = lossy_backend("a_cached_pass_records_its_losses_only_when_it_finishes")
    else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let soa = build_plane_soa(&planes);
    let material = GemMaterial::new_custom("lossy cache", 1.768, 0.0106, 0.008, [0.0; 3]);
    let scene = GpuSceneRef {
        interior_extent: None,
        camera: &camera,
        width: CACHE_FRAME.0,
        height: CACHE_FRAME.1,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 6,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        estimator: None,
    };
    let frame_scene = scene.frame();
    let options = CacheOptions {
        // A coarse cutoff: most positions drop enough light to fire a completion.
        settings: BuildSettings {
            tile: CACHE_TILE,
            k_max: 8,
            cutoff: 0.05,
            ..BuildSettings::default()
        },
        ..CacheOptions::default()
    };
    let frame = PathCacheFrame::new(&frame_scene, &soa, StoneExtras::plain(), options)
        .expect("the stone may use the cache");
    let on_gpu = GpuPathCache::new(&frame, CacheTier::Vram);
    let on_host = GpuPathCache::new(&frame, CacheTier::Vram).with_cpu_completion();

    assert_eq!(cached_pass(&backend, &scene, &on_gpu), GpuAccumulate::Done);
    let first = frame.take_solve_report();
    assert!(!first.is_clean(), "the stone loses light");
    assert!(renderer_holds_nothing(&backend));
    assert_eq!(cached_pass(&backend, &scene, &on_gpu), GpuAccumulate::Done);
    assert_eq!(frame.take_solve_report(), first, "reused slabs");

    // The tiles are built, so the injected failure reaches the host completions only.
    let injected = InjectedFieldSolveFailure::channel(FAILED);
    assert_eq!(cached_pass(&backend, &scene, &on_host), GpuAccumulate::Done);
    assert_eq!(named(&frame.take_solve_report()), named(&first), "host");
    for end in [TurnEnd::Decline, TurnEnd::Cancel] {
        // Past the slab's turn and its host completions, in the rest pass; then in the slab.
        for turns_to_pass in [1, 0] {
            *backend
                .end_after_turn
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some((turns_to_pass, end));
            assert_ne!(cached_pass(&backend, &scene, &on_host), GpuAccumulate::Done);
            assert_eq!(
                frame.take_solve_report(),
                FrameSolveReport::default(),
                "{end:?} after {turns_to_pass} turns"
            );
            assert!(renderer_holds_nothing(&backend));
        }
    }
    drop(injected);
    assert_eq!(cached_pass(&backend, &scene, &on_gpu), GpuAccumulate::Done);
    assert_eq!(frame.take_solve_report(), first, "nothing was carried over");
}
