//! Tests of the viewport's path cache: when it applies, when it is built and dropped, a stone it
//! refuses, and the mean of a cached CPU pass against the traced one. No adapter needed.

use super::*;
use crate::{bridge::render_thread::gpu_backend::PassStage, harness_support::refuse_next_thread};
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset, surface::SurfaceScene},
    },
    renderer::cpu_frame::trace_pixels_interleaved_surface,
};
use pleochroma_cut_test_support::markdown::Page;

const SIZE: (u32, u32) = (32, 32);

/// A material the preparation refuses refuses the
/// cache for this accumulation, with no panic; a valid one leaves the stage untouched.
#[test]
fn a_material_the_preparation_refuses_refuses_the_viewport_cache() {
    let good = GemMaterial::diamond();
    let mut cache = ViewportCache::default();
    assert!(cache.prepare_or_refuse(&good).is_some());
    assert!(!cache.is_refused(), "a valid material refuses nothing");

    let broken = good.clone().with_scattering(0.5, f32::NAN);
    assert!(cache.prepare_or_refuse(&broken).is_none());
    assert!(cache.is_refused());
    assert!(
        !cache.sync(CacheWanted {
            applies: true,
            reset: false,
            samples: u32::MAX,
            size: SIZE,
        }),
        "a refused stone is not built again in this accumulation"
    );
}

/// Runs `check` on a frame of the standard brilliant in `material`, `spp` samples from
/// `sample_offset`.
fn with_frame<R>(
    material: &GemMaterial,
    (sample_offset, spp): (u32, u32),
    check: impl FnOnce(&BackendFrame<'_>) -> R,
) -> R {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.3, 0.4, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let frame = BackendFrame {
        width: SIZE.0,
        height: SIZE.1,
        yaw: 0.3,
        pitch: 0.4,
        distance: 5.0,
        camera: &camera,
        planes: &planes,
        tools: &[],
        fluorescence: Fluorescence::none(),
        facet_finishes: &[],
        surface: SurfaceScene::IDEAL,
        ray_surface_words: &[],
        material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        spp,
        sample_offset,
        scene_generation: None,
    };
    check(&frame)
}

fn spinel() -> GemMaterial {
    GemMaterial::by_name("Spinel").expect("Spinel is a built-in material")
}

fn want(samples: u32, reset: bool) -> CacheWanted {
    CacheWanted {
        applies: true,
        reset,
        samples,
        size: SIZE,
    }
}

fn never() -> AtomicBool {
    AtomicBool::new(false)
}

#[test]
fn the_viewport_cache_applies_to_a_still_path_traced_view_only() {
    let branching = Estimator::Branching;
    assert!(applies_with(true, false, RenderPhase::Final, branching));
    assert!(
        !applies_with(false, false, RenderPhase::Final, branching),
        "preference off"
    );
    assert!(
        !applies_with(true, true, RenderPhase::Final, branching),
        "Ray-Traced"
    );
    assert!(!applies_with(true, false, RenderPhase::Moving, branching));
    assert!(!applies_with(
        true,
        false,
        RenderPhase::Bootstrap,
        branching
    ));
}

#[test]
fn the_viewport_cache_never_applies_under_exit_collection() {
    let collect = Estimator::ExitCollection;
    for phase in [
        RenderPhase::Final,
        RenderPhase::Moving,
        RenderPhase::Bootstrap,
    ] {
        assert!(!applies_with(true, false, phase, collect));
    }
    assert!(!applies_with(true, true, RenderPhase::Final, collect));
}

#[test]
fn the_cache_waits_for_the_still_samples() {
    assert_eq!(VIEWPORT_CACHE_AFTER_SPP, 64);
    let mut cache = ViewportCache::default();
    for samples in [0, 1, VIEWPORT_CACHE_AFTER_SPP - 1] {
        assert!(!cache.sync(want(samples, false)), "{samples} samples");
    }
    assert!(cache.sync(want(VIEWPORT_CACHE_AFTER_SPP, false)));
    assert!(cache.sync(want(VIEWPORT_CACHE_AFTER_SPP + 1, false)));
    let off = CacheWanted {
        applies: false,
        ..want(500, false)
    };
    assert!(!cache.sync(off), "a view the cache does not apply to");
    assert!(!cache.is_built());
}

#[test]
fn a_built_cache_is_dropped_by_a_pose_change_a_new_size_or_a_view_it_no_longer_applies_to() {
    let material = spinel();
    with_frame(&material, (0, 1), |frame| {
        let cancel = never();
        for dropped_by in ["reset", "size", "applies"] {
            let mut cache = ViewportCache::default();
            assert!(cache.sync(want(64, false)));
            assert!(cache.ensure_built(frame, &cancel), "{dropped_by}");
            assert!(cache.is_built());
            assert!(cache.built_bytes() > 0);
            // The same pose keeps it.
            assert!(cache.sync(want(80, false)));
            assert!(cache.is_built(), "a still pose keeps its cache");

            let next = match dropped_by {
                "reset" => want(0, true),
                "size" => CacheWanted {
                    size: (SIZE.0 + 1, SIZE.1),
                    ..want(80, false)
                },
                _ => CacheWanted {
                    applies: false,
                    ..want(80, false)
                },
            };
            cache.sync(next);
            assert!(!cache.is_built(), "{dropped_by} drops the cache at once");
            assert_eq!(cache.built_bytes(), 0);
        }
    });
}

#[test]
fn a_stone_the_cache_cannot_serve_is_refused_until_the_accumulation_resets() {
    let mut opal = spinel();
    opal.name = "Precious Opal (White)".to_owned();
    with_frame(&opal, (0, 1), |frame| {
        let cancel = never();
        let mut cache = ViewportCache::default();
        assert!(cache.sync(want(64, false)));
        assert!(!cache.ensure_built(frame, &cancel));
        assert!(cache.is_refused());
        assert!(!cache.sync(want(70, false)), "no second attempt");
        // The ordinary pass is all that is left, and says so.
        let mut accum = vec![Vec3::ZERO; (SIZE.0 * SIZE.1) as usize];
        assert_eq!(
            cache.accumulate(None, frame, &mut accum, &cancel),
            CacheOutcome::Unavailable
        );
        assert!(accum.iter().all(|pixel| *pixel == Vec3::ZERO), "untouched");
        // A reset forgives it.
        assert!(!cache.sync(want(0, true)));
        assert!(!cache.is_refused());
    });
}

#[test]
fn a_cancelled_build_leaves_nothing_and_is_tried_again() {
    let material = spinel();
    with_frame(&material, (0, 1), |frame| {
        let mut cache = ViewportCache::default();
        assert!(cache.sync(want(64, false)));
        let cancelled = AtomicBool::new(true);
        assert!(!cache.ensure_built(frame, &cancelled));
        assert!(!cache.is_built());
        assert!(!cache.is_refused(), "a cancel is not a refusal");
        assert!(cache.ensure_built(frame, &never()), "the next frame builds");
    });
}

#[test]
fn a_cached_cpu_pass_has_the_traced_mean_and_keeps_its_tiles() {
    let material = spinel();
    // 128 samples after the 64 that stood still.
    let (offset, spp) = (64, 128);
    let reference = with_frame(&material, (0, 512), |frame| {
        let scene = frame_scene(frame);
        let soa = build_plane_soa(frame.planes);
        trace_pixels_interleaved_surface(
            &scene,
            StoneExtras {
                tools: frame.tools,
                fluorescence: frame.fluorescence,
                surface: frame.surface,
            },
            &soa,
            0,
            1,
            0,
            512,
        )
        .expect("a valid frame")
    });
    with_frame(&material, (offset, spp), |frame| {
        let cancel = never();
        let mut cache = ViewportCache::default();
        assert!(cache.ensure_built(frame, &cancel));
        let bytes = cache.built_bytes();
        let mut accum = vec![Vec3::ZERO; (SIZE.0 * SIZE.1) as usize];
        assert_eq!(
            cache.accumulate(None, frame, &mut accum, &cancel),
            CacheOutcome::Done
        );
        assert!(cache.is_built(), "the tiles come back after the pass");
        assert_eq!(cache.built_bytes(), bytes);
        assert!(accum.iter().all(|pixel| pixel.is_finite()));

        // The centre of the frame is the stone.
        let centre = |sums: &[Vec3], samples: f32| {
            let mut total = 0.0;
            for y in 12..20 {
                for x in 12..20 {
                    total += sums[(y * SIZE.0 + x) as usize].y;
                }
            }
            total / 64.0 / samples
        };
        let (got, want) = (centre(&accum, spp as f32), centre(&reference, 512.0));
        assert!(want > 0.0, "the stone has light");
        assert!(
            (got - want).abs() <= 0.10 * want,
            "cached mean {got} against the traced mean {want}"
        );

        // A second pass adds on, and the tiles survive it too.
        let before = accum.clone();
        assert_eq!(
            cache.accumulate(None, frame, &mut accum, &cancel),
            CacheOutcome::Done
        );
        assert!(accum.iter().zip(&before).all(|(a, b)| a.y >= b.y));
        assert_eq!(cache.built_bytes(), bytes);
    });
}

#[test]
fn a_cancelled_cached_pass_adds_nothing() {
    let material = spinel();
    with_frame(&material, (64, 8), |frame| {
        let mut cache = ViewportCache::default();
        assert!(cache.ensure_built(frame, &never()));
        let mut accum = vec![Vec3::ZERO; (SIZE.0 * SIZE.1) as usize];
        let cancelled = AtomicBool::new(true);
        assert_eq!(
            cache.accumulate(None, frame, &mut accum, &cancelled),
            CacheOutcome::Cancelled
        );
        assert!(accum.iter().all(|pixel| *pixel == Vec3::ZERO));
        assert!(cache.is_built());
    });
}

#[test]
fn a_refused_thread_changes_neither_the_cache_nor_its_pass() {
    let material = spinel();
    with_frame(&material, (64, 2), |frame| {
        let cancel = never();
        let run = |refuse: bool| {
            let arm = |name: &'static str| {
                (refuse && live_cpu_budget::partition().0 > 1).then(|| refuse_next_thread(name))
            };
            let mut cache = ViewportCache::default();
            let tiles = arm("cache-tiles");
            let built = cache.ensure_built(frame, &cancel);
            let rows = arm("cache-rows");
            let mut accum = vec![Vec3::ZERO; (SIZE.0 * SIZE.1) as usize];
            let outcome = cache.accumulate(None, frame, &mut accum, &cancel);
            assert!(tiles.is_none_or(|fault| fault.reached()));
            assert!(rows.is_none_or(|fault| fault.reached()));
            let sums: Vec<[u32; 3]> = accum
                .iter()
                .map(|pixel| pixel.to_array().map(f32::to_bits))
                .collect();
            (built, outcome, cache.built_bytes(), sums)
        };
        let with_helpers = run(false);
        let alone = run(true);
        assert!(with_helpers.0 && alone.0);
        assert_eq!(
            (with_helpers.1, alone.1),
            (CacheOutcome::Done, CacheOutcome::Done)
        );
        assert_eq!(with_helpers.2, alone.2);
        assert_eq!(with_helpers.3, alone.3);
    });
}

/// The half-written stage of a failed pass is not used, and the next cached pass is the
/// processor's.
#[test]
fn a_cached_pass_whose_card_fails_is_left_to_the_ordinary_pass() {
    let material = spinel();
    with_frame(&material, (64, 1), |frame| {
        let cancel = never();
        let mut cache = ViewportCache::default();
        assert!(cache.ensure_built(frame, &cancel));
        let mut viewport = ViewportGpu::without_card();
        viewport.fail_passes_at(Some(PassStage::BeforeRadiance));
        let mut accum = vec![Vec3::ZERO; (SIZE.0 * SIZE.1) as usize];
        let failed = cache.accumulate(
            Some((&mut viewport, false)),
            frame,
            &mut accum,
            &cancel,
        );
        assert_eq!(failed, CacheOutcome::Unavailable);
        assert!(cache.is_built());
        assert!(cache.take_solve_report().is_clean());

        viewport.fail_passes_at(None);
        let next = cache.accumulate(
            Some((&mut viewport, false)),
            frame,
            &mut accum,
            &cancel,
        );
        assert_eq!(next, CacheOutcome::Done);
        assert!(accum.iter().any(|pixel| *pixel != Vec3::ZERO));
    });
}

/// The limit the manual states for the stored light paths is the one of the code.
#[test]
fn the_manual_states_the_memory_limit_of_instant_lighting() {
    let gb = VIEWPORT_CACHE_CAP_BYTES >> 30;
    let section = Page::topic("17-preferences-and-accessibility#instant-lighting-changes");
    assert_eq!(gb, 4);
    assert_eq!(VIEWPORT_CACHE_CAP_BYTES % (1 << 30), 0);
    let sentence = format!("up to {gb} GB and never on disk");
    assert!(section.contains(&sentence), "the manual does not say: {sentence}");
}
