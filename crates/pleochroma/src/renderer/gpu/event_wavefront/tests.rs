//! Native GPU tests for event wavefront rendering.
//!
//! Skips cleanly if no GPU adapter is available, unless `PLEOCHROMA_REQUIRE_GPU=1` is set.

use glam::Vec3;

use super::{
    BYTES_PER_RAY, CHUNK_BUDGET_BYTES, EwError, MIN_CHUNK_TUPLES, chunk_pixels_for,
    compare::compare_frames, next_chunk_pixels,
};
use crate::{
    geometry::{GpuFacetPlane, cuts::StandardGemCuts},
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
    renderer::{
        frame_scene::FrameScene,
        gpu::{
            event_wavefront::EventWavefrontRenderer,
            frame::{diagnose_event_wavefront, run_event_wavefront_equivalence},
            test_support::context_or_skip,
        },
    },
};

use super::accumulate::FIRST_DISPATCH_MAX_TUPLES;

fn ew_renderer_or_skip(test_name: &str) -> Option<EventWavefrontRenderer> {
    context_or_skip(test_name).map(EventWavefrontRenderer::new)
}

#[test]
fn ew_renderer_initializes_cleanly() {
    let Some(renderer) = ew_renderer_or_skip("ew_renderer_initializes_cleanly") else {
        return;
    };
    assert!(renderer.ns_per_tuple_ema().is_none());
    assert_eq!(
        renderer.chunk_budget_bytes(),
        super::accumulate::CHUNK_BUDGET_BYTES
    );
}

#[test]
fn ew_renders_spinel_tiny() {
    let Some(mut renderer) = ew_renderer_or_skip("ew_renders_spinel_tiny") else {
        return;
    };

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in material");
    let (width, height) = (16u32, 16u32);
    let spp = 2u32;
    let num_pixels = (width * height) as usize;

    let scene = FrameScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 6,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };

    let mut accum = vec![Vec3::ZERO; num_pixels];
    renderer.set_estimator(Some(crate::optics::raytracer::Estimator::Branching));
    pollster::block_on(renderer.accumulate(&scene, 0, spp, &mut accum))
        .expect("accumulate should succeed for Spinel");
    let mut observed = vec![Vec3::ZERO; num_pixels];
    let execution =
        pollster::block_on(renderer.accumulate_observed(&scene, &[], 0, spp, &mut observed))
            .expect("synchronized event wavefront");
    assert_eq!(execution.tuples, 512);
    assert_eq!(
        execution.estimator,
        Some(crate::optics::raytracer::Estimator::Branching)
    );
    assert_eq!(
        execution.pipeline_class,
        crate::renderer::gpu::frame::classify_material(&material)
    );
    assert_eq!(observed, accum);
    assert!(
        pollster::block_on(renderer.accumulate_observed(&scene, &[], 0, spp, &mut observed[..1],))
            .is_err()
    );
    assert_eq!(observed, accum);

    assert!(
        accum.iter().all(|v| v.is_finite()),
        "all accumulated XYZ values must be finite"
    );
    assert!(
        accum.iter().any(|v| v.y > 0.0),
        "at least some pixels must receive light"
    );
}

/// Renders a small Spinel scene with the given sample range into a fresh buffer.
fn render_spinel(
    renderer: &mut EventWavefrontRenderer,
    sample_offset: u32,
    spp: u32,
) -> Result<Vec<Vec3>, EwError> {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in material");
    let (width, height) = (32u32, 32u32);
    let scene = FrameScene {
        camera: &camera,
        width,
        height,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 6,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let mut accum = vec![Vec3::ZERO; (width * height) as usize];
    pollster::block_on(renderer.accumulate(&scene, sample_offset, spp, &mut accum))?;
    Ok(accum)
}

#[test]
fn ew_sample_offset_ranges_add_up_to_one_larger_pass() {
    let Some(mut renderer) = ew_renderer_or_skip("ew_sample_offset_ranges_add_up") else {
        return;
    };
    let first = render_spinel(&mut renderer, 0, 4).expect("samples 0..4");
    let second = render_spinel(&mut renderer, 4, 4).expect("samples 4..8");
    let whole = render_spinel(&mut renderer, 0, 8).expect("samples 0..8");
    let summed: Vec<Vec3> = first.iter().zip(&second).map(|(a, b)| *a + *b).collect();

    // The seed and jitter come from the absolute sample index, so the two halves are
    // exactly the larger pass up to float summation order.
    let diff = compare_frames(&summed, &whole, 8);
    assert_eq!(diff.non_finite_pixels, 0);
    assert!(
        diff.tol_passed(whole.len()),
        "sample_offset ranges do not add up: {diff:?}"
    );
    // And the second range must really differ from the first (it is not a replay).
    assert!(compare_frames(&first, &second, 4).differing_pixels > 0);
}

#[test]
fn ew_multi_chunk_accumulation_equals_single_chunk() {
    let Some(mut single) = ew_renderer_or_skip("ew_multi_chunk_accumulation") else {
        return;
    };
    let reference = render_spinel(&mut single, 0, 2).expect("single-chunk render");

    let Some(mut chunked) = ew_renderer_or_skip("ew_multi_chunk_accumulation") else {
        return;
    };
    // 64 rays per chunk: 32 pixels at spp 2, so a 32x32 frame needs 32 chunks.
    chunked.set_chunk_budget_bytes(BYTES_PER_RAY * 64);
    let pieces = render_spinel(&mut chunked, 0, 2).expect("multi-chunk render");

    // Every pixel is reduced from its own samples only, so chunking changes nothing.
    let diff = compare_frames(&reference, &pieces, 2);
    assert_eq!(
        diff.differing_pixels, 0,
        "chunking changed the image: {diff:?}"
    );
}

#[test]
fn ew_renderer_recovers_after_a_failed_call() {
    let Some(mut renderer) = ew_renderer_or_skip("ew_renderer_recovers_after_a_failed_call") else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in material");
    let scene = FrameScene {
        camera: &camera,
        width: 16,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let mut wrong = vec![Vec3::ZERO; 3];
    let err = pollster::block_on(renderer.accumulate(&scene, 0, 1, &mut wrong))
        .expect_err("a wrong-sized accumulator must be refused");
    assert!(matches!(err, EwError::InvalidBufferSize { .. }));
    render_spinel(&mut renderer, 0, 1).expect("renderer must work after an error");
}

/// The bind groups of the kernels and the reduction are built once for a scene and kept
/// across calls; one sample per call (the mobile backend) must not rebuild them per call. The
/// probe counts the builds of the cache slot, so no timing is involved.
#[test]
fn ew_bind_groups_are_built_once_across_calls_over_the_same_buffers() {
    let Some(mut renderer) = ew_renderer_or_skip("ew_bind_groups_are_built_once") else {
        return;
    };
    assert_eq!(renderer.bind_builds(), 0);
    render_spinel(&mut renderer, 0, 1).expect("the first sample renders");
    assert_eq!(renderer.bind_builds(), 1);
    for sample in 1..4 {
        render_spinel(&mut renderer, sample, 1).expect("a later sample renders");
    }
    assert_eq!(
        renderer.bind_builds(),
        1,
        "later samples over the same buffers rebuilt the bind groups"
    );
}

/// Renders `planes` as a square frame of `size` pixels at two samples per pixel.
fn render_planes(
    renderer: &mut EventWavefrontRenderer,
    planes: &[GpuFacetPlane],
    size: u32,
) -> Vec<Vec3> {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in material");
    let scene = FrameScene {
        camera: &camera,
        width: size,
        height: size,
        planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let mut accum = vec![Vec3::ZERO; (size * size) as usize];
    pollster::block_on(renderer.accumulate(&scene, 0, 2, &mut accum))
        .expect("accumulate should succeed for Spinel");
    accum
}

/// A renderer that keeps its bind groups and scene uploads across calls renders every scene
/// exactly as a renderer made for that call alone: scene A twice, then a larger stone and frame
/// (every buffer grows), then a smaller stone, then A again. Compared bit for bit.
#[test]
fn a_reused_renderer_renders_what_a_fresh_one_renders() {
    let test_name = "a_reused_renderer_renders_what_a_fresh_one_renders";
    let Some(mut reused) = ew_renderer_or_skip(test_name) else {
        return;
    };
    let stone_a = StandardGemCuts::standard_round_brilliant();
    let mut stone_b = stone_a.clone();
    stone_b.extend(StandardGemCuts::emerald_cut());
    let stone_c = StandardGemCuts::emerald_cut();
    assert!(stone_b.len() > stone_a.len());
    assert!(stone_c.len() < stone_b.len());

    let calls: [(&[GpuFacetPlane], u32); 5] = [
        (stone_a.as_slice(), 16),
        (stone_a.as_slice(), 16),
        (stone_b.as_slice(), 24),
        (stone_c.as_slice(), 16),
        (stone_a.as_slice(), 16),
    ];
    for (index, (planes, size)) in calls.into_iter().enumerate() {
        let got = render_planes(&mut reused, planes, size);
        let Some(mut fresh) = ew_renderer_or_skip(test_name) else {
            return;
        };
        let want = render_planes(&mut fresh, planes, size);
        let same = got
            .iter()
            .zip(&want)
            .all(|(g, w)| g.to_array().map(f32::to_bits) == w.to_array().map(f32::to_bits));
        assert!(
            same,
            "call {index}: the reused renderer differs from a fresh one"
        );
    }
}

/// Dispatching every kernel over all ray slots (no indirect dispatch) gives the same frame as the
/// indirect dispatch: the extra threads hit the tag guard and do nothing.
#[test]
fn ew_direct_dispatch_fallback_matches_indirect_dispatch() {
    let test_name = "ew_direct_dispatch_fallback_matches_indirect_dispatch";
    let Some(mut indirect) = ew_renderer_or_skip(test_name) else {
        return;
    };
    let Some(mut direct) = ew_renderer_or_skip(test_name) else {
        return;
    };
    direct.force_direct_dispatch();
    let want = render_spinel(&mut indirect, 0, 2).expect("indirect dispatch render");
    let got = render_spinel(&mut direct, 0, 2).expect("direct dispatch render");
    let diff = compare_frames(&want, &got, 2);
    assert_eq!(
        diff.differing_pixels, 0,
        "the direct dispatch changed the image: {diff:?}"
    );
}

/// One 16x16 Spinel pass of 2 samples with `max_bounces` bounces (a single chunk).
fn render_spinel_bounces(
    renderer: &mut EventWavefrontRenderer,
    max_bounces: u32,
) -> Result<Vec<Vec3>, EwError> {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in material");
    let scene = FrameScene {
        camera: &camera,
        width: 16,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let mut accum = vec![Vec3::ZERO; 16 * 16];
    pollster::block_on(renderer.accumulate(&scene, 0, 2, &mut accum))?;
    Ok(accum)
}

/// The first chunk of a session (pipeline warm-up, first-use driver cost) does not seed
/// the timing estimate; the next chunk does.
#[test]
fn ew_the_first_chunk_of_a_session_does_not_seed_the_timing_estimate() {
    let Some(mut renderer) =
        ew_renderer_or_skip("ew_the_first_chunk_of_a_session_does_not_seed_the_timing_estimate")
    else {
        return;
    };
    render_spinel_bounces(&mut renderer, 4).expect("first pass");
    assert_eq!(renderer.ns_per_tuple_ema(), None);
    render_spinel_bounces(&mut renderer, 4).expect("second pass");
    assert!(renderer.ns_per_tuple_ema().is_some_and(|ns| ns > 0.0));
}

/// Another bounce count is another cost per ray, so it drops the timing estimate; the same
/// scene keeps it (the estimate then blends the next measurement in).
#[test]
fn ew_a_changed_bounce_count_resets_the_timing_estimate() {
    let Some(mut renderer) =
        ew_renderer_or_skip("ew_a_changed_bounce_count_resets_the_timing_estimate")
    else {
        return;
    };
    // The first chunk of the session never measures; a seeded estimate stands in.
    render_spinel_bounces(&mut renderer, 4).expect("first pass");
    renderer.note_chunk_failure(&EwError::ChunkTimeout, 1.0e15, 1);
    assert_eq!(renderer.ns_per_tuple_ema(), Some(1.0e15));
    render_spinel_bounces(&mut renderer, 4).expect("same scene");
    assert!(
        renderer.ns_per_tuple_ema().is_some_and(|ns| ns > 1.0e14),
        "the same scene must keep its estimate"
    );
    renderer.note_chunk_failure(&EwError::ChunkTimeout, 1.0e15, 1);
    render_spinel_bounces(&mut renderer, 64).expect("more bounces");
    assert!(
        renderer.ns_per_tuple_ema().is_some_and(|ns| ns < 1.0e12),
        "a new bounce count must size from its own measurement, got {:?}",
        renderer.ns_per_tuple_ema()
    );
}

/// The diagnostic renderer validates every finalized sample; validation must not change a result.
#[test]
fn ew_diagnostic_validation_does_not_change_the_frame() {
    let test_name = "ew_diagnostic_validation_does_not_change_the_frame";
    let Some(mut plain) = ew_renderer_or_skip(test_name) else {
        return;
    };
    let Some(ctx) = context_or_skip(test_name) else {
        return;
    };
    let mut diagnostic = EventWavefrontRenderer::new_diagnostic(ctx);
    let want = render_spinel(&mut plain, 0, 2).expect("plain render");
    let got = render_spinel(&mut diagnostic, 0, 2).expect("diagnostic render");
    let diff = compare_frames(&want, &got, 2);
    assert_eq!(
        diff.differing_pixels, 0,
        "diagnostic validation changed the image: {diff:?}"
    );
}

/// The event wavefront and the megakernel agree on every scene of every material class under the
/// twin rule (`compare::FrameDiff::twin_passed`). All three classes are compared before anything
/// is asserted, each scene's tier is printed, and a failing class prints its per-scene diagnostic.
#[test]
#[ignore = "over 60 s in the workspace run; run on request: scripts/run_tests_on_request.sh"]
fn ew_matches_megakernel_per_material_class() {
    let Some(renderer) = ew_renderer_or_skip("ew_matches_megakernel_per_material_class") else {
        return;
    };
    let mut failures = Vec::new();
    for class in [1u32, 2, 3] {
        let result = run_event_wavefront_equivalence(renderer.context(), class)
            .expect("the event wavefront equivalence check runs");
        for scene in &result.scenes {
            println!(
                "class {class}, {}: {:?}, {:?}",
                scene.name, scene.tier, scene.diff
            );
        }
        println!("class {class}: weakest tier {:?}", result.tier);
        if !result.passed() {
            failures.push(format!(
                "class {class}: {} / {} pixels differ, {} beyond the golden tolerance, {} beyond the rounding bound, max |delta| {:e}",
                result.differing_pixels,
                result.total_pixels,
                result.tol_failing_pixels,
                result.rounding_failing_pixels,
                result.max_abs_diff
            ));
            for line in diagnose_event_wavefront(renderer.context(), class)
                .expect("the event wavefront diagnosis runs")
            {
                println!("{line}");
            }
        }
    }
    assert!(
        failures.is_empty(),
        "the event wavefront differs from the megakernel: {failures:#?}"
    );
}

/// Diagnostic for a failing [`ew_matches_megakernel_per_material_class`]: prints the
/// per-scene breakdown of `PLEOCHROMA_EW_DIAG_CLASS` (default 2, uniaxial). Run with
/// `--ignored --nocapture`.
#[test]
#[ignore = "diagnostic: prints a per-scene breakdown, asserts nothing"]
fn ew_per_scene_diagnostic() {
    let Some(renderer) = ew_renderer_or_skip("ew_per_scene_diagnostic") else {
        return;
    };
    let class = std::env::var("PLEOCHROMA_EW_DIAG_CLASS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2u32);
    for line in diagnose_event_wavefront(renderer.context(), class)
        .expect("the event wavefront diagnosis runs")
    {
        println!("{line}");
    }
}

#[test]
fn chunk_pixels_for_respects_budget_binding_and_workgroup_limits() {
    let big_binding = u64::MAX / 2;
    // Budget-bound: the budget's rays, divided by spp.
    let rays = CHUNK_BUDGET_BYTES / BYTES_PER_RAY;
    assert_eq!(
        chunk_pixels_for(CHUNK_BUDGET_BYTES, 4, usize::MAX, big_binding),
        (rays.min(65_535 * 64)) / 4
    );
    // Never more pixels than exist.
    assert_eq!(chunk_pixels_for(CHUNK_BUDGET_BYTES, 1, 10, big_binding), 10);
    // Binding-bound: 288 B per ray in the chan buffer.
    assert_eq!(
        chunk_pixels_for(usize::MAX / 2, 1, usize::MAX, 288 * 100),
        100
    );
    // The browser's lifted limit (a 2 GiB binding instead of the 128 MiB baseline) does not
    // change the chunk size: the 64 MiB budget binds first, so the binding limit is only a
    // ceiling.
    let baseline_binding = 128 * 1024 * 1024;
    let lifted_binding = 2_147_483_644;
    assert_eq!(
        chunk_pixels_for(CHUNK_BUDGET_BYTES, 4, usize::MAX, lifted_binding),
        chunk_pixels_for(CHUNK_BUDGET_BYTES, 4, usize::MAX, baseline_binding)
    );
    // Always at least one pixel.
    assert_eq!(chunk_pixels_for(1, 1, 50, big_binding), 1);
    assert_eq!(chunk_pixels_for(CHUNK_BUDGET_BYTES, 0, 50, big_binding), 50);
}

#[test]
fn next_chunk_pixels_uses_first_dispatch_cap_then_the_ema() {
    // No EMA yet: bounded by FIRST_DISPATCH_MAX_TUPLES / spp, the byte budget and the pixels left.
    assert_eq!(
        next_chunk_pixels(None, usize::MAX, 4, usize::MAX),
        FIRST_DISPATCH_MAX_TUPLES / 4
    );
    assert_eq!(next_chunk_pixels(None, 10, 4, 1000), 10);
    assert_eq!(next_chunk_pixels(None, 1000, 4, 7), 7);
    // With an EMA: target tuples = TARGET_CHUNK_MS / ns-per-tuple, then / spp.
    let ns = 1000.0;
    let target_tuples = super::TARGET_CHUNK_MS * 1.0e6 / ns;
    // `target_tuples` is a positive, finite count far below `usize::MAX`.
    let expected = crate::cast::f64_to_usize((target_tuples / 2.0).floor());
    assert_eq!(
        next_chunk_pixels(Some(ns), usize::MAX, 2, usize::MAX),
        expected
    );
    // Clamped by the byte budget and the pixels left; never zero.
    assert_eq!(next_chunk_pixels(Some(ns), 5, 2, usize::MAX), 5);
    assert_eq!(next_chunk_pixels(Some(ns), usize::MAX, 2, 3), 3);
    assert!(next_chunk_pixels(Some(1.0e12), 100, 1, 100) >= 1);
    // An estimate that is all overhead cannot shrink a chunk below the floor in ray tuples;
    // the byte budget and the pixels left still win where they are smaller.
    let overhead = 1.0e12;
    assert_eq!(
        next_chunk_pixels(Some(overhead), usize::MAX, 1, usize::MAX),
        MIN_CHUNK_TUPLES
    );
    assert_eq!(
        next_chunk_pixels(Some(overhead), usize::MAX, 64, usize::MAX),
        MIN_CHUNK_TUPLES / 64
    );
    assert_eq!(
        next_chunk_pixels(Some(overhead), usize::MAX, 1_000_000, usize::MAX),
        1
    );
    assert_eq!(next_chunk_pixels(Some(overhead), 7, 1, usize::MAX), 7);
    assert_eq!(next_chunk_pixels(Some(overhead), usize::MAX, 1, 9), 9);
    // A non-positive EMA is ignored like a missing one.
    assert_eq!(
        next_chunk_pixels(Some(0.0), usize::MAX, 4, usize::MAX),
        FIRST_DISPATCH_MAX_TUPLES / 4
    );
}

/// The Rust tag/arm/flag constants are twins of `00_common.wgsl`; a drift would route
/// rays to no kernel. Pure text check, no GPU.
#[test]
fn rust_tag_constants_match_the_wgsl_common_unit() {
    use super::{
        ARM_FROSTED, ARM_GENERIC, ARM_TIR, ARM_UNI_ENTRY, ARM_UNI_INTERNAL, TAG_ARM_BASE, TAG_DONE,
        TAG_EXTEND, TAG_FINALIZE, TAG_NEE_HG, TAG_SCATTER, TAG_SCATTER_ORIENTED, TAG_SPLIT,
        TAG_SURFACE, TAG_TAIL, TAG_UNI_ENTRY_FINISH, TAG_UNI_ENTRY_TRANSMIT,
        TAG_UNI_INTERNAL_TRANSMIT, TAG_ZONE_ABSORB,
    };

    const WGSL: &str = include_str!("../../shaders/event_wavefront/00_common.wgsl");
    let wgsl_value = |name: &str| -> u32 {
        let needle = format!("const {name}: u32 = ");
        let start = WGSL
            .find(&needle)
            .unwrap_or_else(|| panic!("{name} is missing from 00_common.wgsl"))
            + needle.len();
        let digits: String = WGSL[start..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        digits.parse().expect("numeric WGSL constant")
    };
    for (name, rust) in [
        ("TAG_DONE", TAG_DONE),
        ("TAG_EXTEND", TAG_EXTEND),
        ("TAG_SCATTER", TAG_SCATTER),
        ("TAG_SURFACE", TAG_SURFACE),
        ("TAG_ARM_BASE", TAG_ARM_BASE),
        ("TAG_SPLIT", TAG_SPLIT),
        ("TAG_TAIL", TAG_TAIL),
        ("TAG_FINALIZE", TAG_FINALIZE),
        ("TAG_NEE_HG", TAG_NEE_HG),
        ("TAG_SCATTER_ORIENTED", TAG_SCATTER_ORIENTED),
        ("TAG_ZONE_ABSORB", TAG_ZONE_ABSORB),
        ("TAG_UNI_ENTRY_TRANSMIT", TAG_UNI_ENTRY_TRANSMIT),
        ("TAG_UNI_ENTRY_FINISH", TAG_UNI_ENTRY_FINISH),
        ("TAG_UNI_INTERNAL_TRANSMIT", TAG_UNI_INTERNAL_TRANSMIT),
    ] {
        assert_eq!(wgsl_value(name), rust, "{name} drifted from the WGSL unit");
    }
    // Arms are offsets from TAG_ARM_BASE; the WGSL spells them as `ARM_*` constants too
    // when present.
    for (name, rust) in [
        ("ARM_FROSTED", ARM_FROSTED),
        ("ARM_TIR", ARM_TIR),
        ("ARM_UNI_ENTRY", ARM_UNI_ENTRY),
        ("ARM_UNI_INTERNAL", ARM_UNI_INTERNAL),
        ("ARM_GENERIC", ARM_GENERIC),
    ] {
        if WGSL.contains(&format!("const {name}: u32 = ")) {
            assert_eq!(wgsl_value(name), rust, "{name} drifted from the WGSL unit");
        }
    }
}

/// The event wavefront collects exit rays as the megakernel does.
///
/// A uniaxial stone (Zircon) covers the uniaxial arms, the split resolution that adds the leaves
/// and the tail's collect roulette; an isotropic one (Diamond) covers the generic arm. Both
/// engines run the same functions, so the frames must agree within compiler rounding
/// (`rounding_passed`), and the estimator switch must change the picture.
#[test]
#[ignore = "over 60 s in retest step 02d; run on request: scripts/run_tests_on_request.sh"]
fn ew_exit_collection_follows_the_megakernel() {
    use crate::optics::raytracer::Estimator;

    let Some(mut ew) = ew_renderer_or_skip("ew_exit_collection_follows_the_megakernel") else {
        return;
    };
    let Some(mut megakernel) = crate::renderer::gpu::merge_tests::renderer_or_skip(
        "ew_exit_collection_follows_the_megakernel",
    ) else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let (width, height, spp) = (24u32, 24u32, 8u32);
    let num_pixels = (width * height) as usize;
    for name in ["Zircon", "Diamond"] {
        let material = GemMaterial::by_name(name)
            .unwrap_or_else(|| panic!("{name} must be a built-in material"));
        let scene = FrameScene {
            camera: &camera,
            width,
            height,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 10,
            environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
        };
        let mut frames = Vec::new();
        for estimator in [Estimator::ExitCollection, Estimator::Branching] {
            megakernel.set_estimator(Some(estimator));
            let mut megakernel_frame = vec![Vec3::ZERO; num_pixels];
            megakernel
                .accumulate(&scene, 0, spp, &mut megakernel_frame)
                .expect("the megakernel frame renders");
            ew.set_estimator(Some(estimator));
            let mut ew_frame = vec![Vec3::ZERO; num_pixels];
            pollster::block_on(ew.accumulate(&scene, 0, spp, &mut ew_frame))
                .expect("the event wavefront frame renders");
            frames.push((megakernel_frame, ew_frame));
        }
        let collected = compare_frames(&frames[0].0, &frames[0].1, spp);
        assert!(
            collected.rounding_passed(num_pixels),
            "{name}: the event wavefront does not collect as the megakernel does: {collected:?}"
        );
        assert!(
            compare_frames(&frames[0].1, &frames[1].1, spp).differing_pixels > 0,
            "{name}: exit collection changed no pixel of the event wavefront frame: the switch \
             is ignored"
        );
    }
}
