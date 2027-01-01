//! Distinct GPU admissions at the two adjacent CPU Bragg collision caps.

use std::{sync::atomic::AtomicBool, time::Duration};

use glam::Vec3;

use super::{InteriorExtent, adjacent_bragg_structures};
use crate::{
    geometry::{GpuFacetPlane, cuts::StandardGemCuts},
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, Estimator, LightingPreset, build_plane_soa, surface::SurfaceScene},
    },
    renderer::{
        adaptive::{LiveTiles, Pass},
        frame_scene::StoneExtras,
        gpu::{
            event_wavefront::compare::compare_frames,
            frame::{
                GpuFrameError, GpuFrameRenderer, PreparedPicture, SortedSwitch, TurnRequest,
                preflight_browser_frame,
            },
            test_support::context_or_skip,
        },
        gpu_backend::{
            CacheTier, GpuAccumulate, GpuBackend, GpuBatchItem, GpuPass, GpuPathCache,
            GpuSceneDecline, GpuSceneRef, GpuWarmFamilies, GpuWarmUp, StreamConfig, StreamItem,
            StreamOutcome,
        },
        path_cache::{BuildSettings, CacheOptions, PathCacheFrame, PathCacheOff},
    },
};

const SIDE: u32 = 8;
const PIXELS: usize = (SIDE * SIDE) as usize;
const OFFSET: u32 = 1;
const SPP: u32 = 2;
const SENTINEL: [Vec3; PIXELS] = [Vec3::new(1.0, 2.0, 3.0); PIXELS];

struct Boundary {
    camera: Camera,
    planes: Vec<GpuFacetPlane>,
    extent: InteriorExtent,
    at_limit: GemMaterial,
    over_limit: GemMaterial,
}

impl Boundary {
    fn new() -> Self {
        let planes = StandardGemCuts::standard_round_brilliant();
        let extent = InteriorExtent::measure(&planes);
        let (at_limit, over_limit) =
            adjacent_bragg_structures(extent.length().expect("bounded solid"));
        Self {
            camera: Camera::new(0.35, 0.28, 5.0, 18.0).expect("camera"),
            planes,
            extent,
            at_limit: GemMaterial::diamond().with_structure(at_limit),
            over_limit: GemMaterial::diamond().with_structure(over_limit),
        }
    }

    fn scene<'a>(&'a self, material: &'a GemMaterial) -> GpuSceneRef<'a> {
        GpuSceneRef {
            camera: &self.camera,
            width: SIDE,
            height: SIDE,
            planes: &self.planes,
            facet_finishes: &[],
            material,
            max_bounces: 6,
            environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
            estimator: Some(Estimator::Branching),
            interior_extent: Some(self.extent.clone()),
        }
    }
}

fn backend(name: &str) -> Option<GpuBackend> {
    let ctx = context_or_skip(name)?;
    let mut renderer = GpuFrameRenderer::with_context(ctx).expect("regular renderer");
    renderer.set_sorted(SortedSwitch::Off);
    renderer.set_stage_ends(Some(Vec::new()));
    Some(GpuBackend::from_renderer(renderer))
}

const fn pass<'a>(scene: &'a GpuSceneRef<'a>) -> GpuPass<'a> {
    GpuPass {
        scene,
        tools: &[],
        surface: &SurfaceScene::IDEAL,
        sample_offset: OFFSET,
        spp: SPP,
    }
}

fn assert_lit(sum: &[Vec3]) {
    assert_eq!(sum.len(), PIXELS);
    assert!(sum.iter().all(|pixel| pixel.is_finite()));
    assert!(sum.iter().any(|pixel| pixel.y > 0.0));
}

#[test]
fn browser_preflight_uses_the_adjacent_bragg_boundary_before_planning_chunks() {
    let fixture = Boundary::new();
    let good = fixture.scene(&fixture.at_limit).frame();
    let bad = fixture.scene(&fixture.over_limit).frame();
    let request = TurnRequest {
        scene: &good,
        tools: &[],
        pipeline_class: 0,
        sample_offset: OFFSET,
        spp: SPP,
        cancel: None,
        max_chunks: usize::MAX,
        surface: None,
        estimator: Some(Estimator::Branching),
        interior_extent: None,
    };
    let limits = wgpu::Limits::default();
    let preflight = |request: &TurnRequest<'_>| {
        preflight_browser_frame(
            request,
            SurfaceScene::IDEAL,
            OFFSET,
            PIXELS,
            &limits,
            1 << 20,
        )
    };
    assert_eq!(
        preflight(&request).expect("the exact cap fits a browser dispatch"),
        PIXELS
    );
    let refused = TurnRequest {
        scene: &bad,
        ..request
    };
    assert!(matches!(
        preflight(&refused),
        Err(GpuFrameError::SceneDeclined(GpuSceneDecline::BraggDensity)),
    ));
}

/// A refusal of the scene itself is a final answer: there is nothing to build for it.
#[test]
fn a_scene_the_device_never_runs_needs_no_kernel() {
    let fixture = Boundary::new();
    let outcome = GpuBackend::disabled().warm_pipelines_cancellable(
        &fixture.scene(&fixture.over_limit),
        &[],
        &SurfaceScene::IDEAL,
        GpuWarmFamilies::default(),
        &AtomicBool::new(false),
    );
    assert_eq!(
        outcome,
        GpuWarmUp::NotNeeded(GpuSceneDecline::BraggDensity.message())
    );
}

#[test]
fn native_single_live_resident_and_warmup_agree_at_the_bragg_boundary() {
    let name = "native_single_live_resident_and_warmup_agree_at_the_bragg_boundary";
    let Some(backend) = backend(name) else { return };
    let fixture = Boundary::new();
    let cancel = AtomicBool::new(false);
    let live = LiveTiles::all(SIDE, SIDE, SIDE);
    for (material, accepted) in [(&fixture.over_limit, false), (&fixture.at_limit, true)] {
        let scene = fixture.scene(material);
        let expected = if accepted {
            GpuAccumulate::Done
        } else {
            GpuAccumulate::Declined(GpuSceneDecline::BraggDensity.message())
        };
        let (mut single, mut live_sum, mut odd) = (SENTINEL, SENTINEL, SENTINEL);
        assert_eq!(
            backend.warm_pipelines_cancellable(
                &scene,
                &[],
                &SurfaceScene::IDEAL,
                GpuWarmFamilies::default(),
                &cancel,
            ),
            if accepted {
                GpuWarmUp::Built
            } else {
                GpuWarmUp::NotNeeded(GpuSceneDecline::BraggDensity.message())
            },
        );
        assert_eq!(
            backend.try_accumulate_cancellable(&scene, OFFSET, SPP, &mut single, &cancel),
            expected,
        );
        assert_eq!(
            backend.try_accumulate_geom_surface_live_cancellable(
                pass(&scene),
                &live,
                &mut live_sum,
                &mut odd,
                &cancel,
                &mut crate::optics::raytracer::FrameSolveReport::default(),
            ),
            expected,
        );
        let resident = backend.try_adaptive_resident(&scene, &[], &SurfaceScene::IDEAL, SPP);
        if accepted {
            let mut resident = resident.expect("the exact cap admits a resident run");
            assert_eq!(
                resident.pass(
                    &Pass {
                        first_sample: OFFSET,
                        spp: SPP,
                        live: live.clone()
                    },
                    &cancel
                ),
                expected
            );
            let (resident_sum, resident_odd, _) = resident.finish().expect("resident results");
            let single_xyz = single.map(|pixel| pixel - SENTINEL[0]);
            assert_lit(&single_xyz);
            let diff = compare_frames(&single_xyz, &resident_sum, SPP);
            assert!(diff.tol_passed(PIXELS), "{diff:?}");
            for (host, resident) in live_sum
                .into_iter()
                .zip(resident_sum)
                .chain(odd.into_iter().zip(resident_odd))
            {
                assert_eq!(host, SENTINEL[0] + resident);
            }
        } else {
            assert!(resident.is_none());
            assert_eq!((single, live_sum, odd), (SENTINEL, SENTINEL, SENTINEL));
        }
    }
}

#[test]
fn batch_and_stream_preparation_preserve_order_at_the_bragg_boundary() {
    let name = "batch_and_stream_preparation_preserve_order_at_the_bragg_boundary";
    let Some(backend) = backend(name) else { return };
    let fixture = Boundary::new();
    let cancel = AtomicBool::new(false);
    let decline = GpuSceneDecline::BraggDensity.message();
    let (mut accepted, mut rejected) = (SENTINEL, SENTINEL);
    let mut outputs = Vec::new();
    backend.try_accumulate_batch_cancellable(
        &mut [
            GpuBatchItem {
                scene: fixture.scene(&fixture.over_limit),
                tools: &[],
                surface: SurfaceScene::IDEAL,
                first_sample: OFFSET,
                samples: SPP,
                out: &mut rejected,
            },
            GpuBatchItem {
                scene: fixture.scene(&fixture.at_limit),
                tools: &[],
                surface: SurfaceScene::IDEAL,
                first_sample: OFFSET,
                samples: SPP,
                out: &mut accepted,
            },
        ],
        &cancel,
        &mut |index, outcome, _| outputs.push((index, outcome)),
    );
    assert_eq!(
        outputs,
        [
            (0, GpuAccumulate::Declined(decline)),
            (1, GpuAccumulate::Done)
        ]
    );
    assert_eq!(rejected, SENTINEL);
    assert_lit(&accepted.map(|pixel| pixel - SENTINEL[0]));

    // A dense picture has no PreparedPicture, so no StreamItem can bypass its typed preparation.
    let prepare =
        |material| PreparedPicture::build(&fixture.scene(material), &[], SurfaceScene::IDEAL);
    assert_eq!(
        prepare(&fixture.over_limit).err().map(|error| error.0),
        Some(decline)
    );
    let backend = std::sync::Arc::new(backend);
    let stream = backend
        .open_stream(StreamConfig::default())
        .expect("stream");
    let picture = prepare(&fixture.at_limit).expect("the exact cap prepares a stream item");
    stream
        .submit(StreamItem::new(1, picture, OFFSET, SPP))
        .expect("submit accepted picture");
    let outcome = stream
        .outcomes()
        .recv_timeout(Duration::from_secs(30))
        .expect("stream result");
    let StreamOutcome::Done { id: 1, accum, .. } = outcome else {
        panic!("unexpected stream outcome: {outcome:?}");
    };
    assert_lit(&accum);
    for (stream, batch) in accum.into_iter().zip(accepted) {
        assert_eq!(SENTINEL[0] + stream, batch);
    }
}

#[test]
fn cached_live_checks_bragg_density_before_its_oriented_inclusion_constraint() {
    let name = "cached_live_checks_bragg_density_before_its_oriented_inclusion_constraint";
    let Some(backend) = backend(name) else { return };
    let fixture = Boundary::new();
    let plain = GemMaterial::diamond();
    let plain_scene = fixture.scene(&plain);
    let frame = plain_scene.frame();
    let planes = build_plane_soa(frame.planes);
    let options = CacheOptions {
        settings: BuildSettings {
            tile: SIDE,
            k_max: 8,
            ..BuildSettings::default()
        },
        ..CacheOptions::default()
    };
    let path_frame =
        PathCacheFrame::new(&frame, &planes, StoneExtras::plain(), options).expect("plain cache");
    let cache = GpuPathCache::new(&path_frame, CacheTier::SystemRam);
    let cancel = AtomicBool::new(false);
    let live = LiveTiles::all(SIDE, SIDE, SIDE);
    let (mut sum, mut odd) = (SENTINEL, SENTINEL);
    let built = path_frame.built_tiles();
    for (material, expected) in [
        (&fixture.over_limit, GpuSceneDecline::BraggDensity.message()),
        (
            &fixture.at_limit,
            PathCacheOff::OrientedInclusions.message(),
        ),
    ] {
        let scene = fixture.scene(material);
        let observed = backend.try_accumulate_cached_live_cancellable(
            pass(&scene),
            &live,
            &cache,
            &mut sum,
            &mut odd,
            &cancel,
        );
        assert_eq!(observed, GpuAccumulate::Declined(expected));
        assert_eq!((sum, odd), (SENTINEL, SENTINEL));
        assert_eq!(
            path_frame.built_tiles(),
            built,
            "a refusal must not build cache tiles"
        );
    }

    let observed = backend.try_accumulate_cached_live_cancellable(
        pass(&plain_scene),
        &live,
        &cache,
        &mut sum,
        &mut odd,
        &cancel,
    );
    assert_eq!(observed, GpuAccumulate::Done);
    assert_lit(&sum.map(|pixel| pixel - SENTINEL[0]));
}
