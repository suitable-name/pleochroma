//! Native GPU tests of how the bounce rounds of one chunk are dispatched: over the workgroup
//! count of each kernel's flag record where the adapter has indirect dispatch, over every ray slot
//! where it has not.
//!
//! Skips cleanly if no GPU adapter is available, unless `PLEOCHROMA_REQUIRE_GPU=1` is set.

use std::sync::atomic::{AtomicBool, Ordering};

use glam::Vec3;

use super::{
    BYTES_PER_RAY, EventWavefrontRenderer, EwError, LivePassRequest, compare::compare_frames,
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
    renderer::{
        adaptive::LiveTiles,
        frame_scene::FrameScene,
        gpu::test_support::{NO_INDIRECT, able_or_skip, context_or_skip},
    },
};

const SIDE: u32 = 16;
const SPP: u32 = 2;

/// One pass of `material` over a 16 x 16 frame with `max_bounces` bounces (a single chunk).
fn pass(
    renderer: &mut EventWavefrontRenderer,
    material: &str,
    max_bounces: u32,
) -> Result<Vec<Vec3>, EwError> {
    pass_samples(renderer, material, max_bounces, (0, SPP))
}

/// [`pass`] over the samples `sample_offset..sample_offset + spp`.
fn pass_samples(
    renderer: &mut EventWavefrontRenderer,
    material: &str,
    max_bounces: u32,
    (sample_offset, spp): (u32, u32),
) -> Result<Vec<Vec3>, EwError> {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name(material).expect("a built-in material");
    let scene = FrameScene {
        camera: &camera,
        width: SIDE,
        height: SIDE,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let mut accum = vec![Vec3::ZERO; (SIDE * SIDE) as usize];
    pollster::block_on(renderer.accumulate(&scene, sample_offset, spp, &mut accum))?;
    Ok(accum)
}

/// The scene key (kernel set and plane hash) is built once per call, never per
/// chunk. A one-sample pass of several chunks counts one build, three more one-sample calls (the
/// phone pattern) count one each and leave the bind groups alone: they fit the buffers of the
/// first pass. Moving `reset_timing_for` into the chunk loop makes the first count the number of
/// chunks. (A call with fewer samples per pixel than the one before needs more pixels per chunk,
/// grows the pixel buffers and rebuilds the bind groups, as it must.)
#[test]
fn ew_the_scene_key_is_built_once_per_call_not_per_chunk() {
    let name = "ew_the_scene_key_is_built_once_per_call_not_per_chunk";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let mut renderer = EventWavefrontRenderer::new(ctx);
    // 64 rays per chunk: 64 pixels at spp 1, so a 16 x 16 frame needs 4 chunks.
    renderer.set_chunk_budget_bytes(BYTES_PER_RAY * 64);
    assert_eq!(renderer.scene_key_builds(), 0);
    pass_samples(&mut renderer, "Spinel", 4, (0, 1)).expect("the multi-chunk pass renders");
    assert!(
        renderer.test_chunk_pixels.len() >= 2,
        "the pass ran {} chunks",
        renderer.test_chunk_pixels.len()
    );
    assert_eq!(
        renderer.scene_key_builds(),
        1,
        "the key was built per chunk"
    );
    for sample in 1..4 {
        pass_samples(&mut renderer, "Spinel", 4, (sample, 1)).expect("a one-sample call");
    }
    assert_eq!(renderer.scene_key_builds(), 4, "one build per call");
    assert_eq!(renderer.bind_builds(), 1, "the bind groups were rebuilt");
}

/// The bounce-round passes one chunk of `max_bounces` bounces records on a fresh renderer: every
/// compiled kernel but generation runs once per round.
fn expected_round_passes(renderer: &EventWavefrontRenderer, max_bounces: u32) -> u32 {
    let kernels =
        u32::try_from(renderer.compiled_pipelines().count()).expect("a handful of kernels");
    assert!(kernels > 1, "a pass compiles generation and round kernels");
    max_bounces * (kernels - 1)
}

/// On an adapter with indirect dispatch every bounce-round pass of a chunk is an indirect
/// one, on an adapter without it every one is direct, and a renderer forced to direct dispatch
/// records only direct passes. `direct` always being `Some` in `submit_bounce_rounds` leaves the
/// indirect count at zero and fails the first assertion.
#[test]
fn ew_bounce_rounds_use_indirect_passes_on_an_adapter_that_has_them() {
    let name = "ew_bounce_rounds_use_indirect_passes_on_an_adapter_that_has_them";
    let (Some(ctx), Some(forced_ctx)) = (context_or_skip(name), context_or_skip(name)) else {
        return;
    };
    let bounces = 4;
    let mut renderer = EventWavefrontRenderer::new(ctx);
    pass(&mut renderer, "Spinel", bounces).expect("the pass renders");
    let total = expected_round_passes(&renderer, bounces);

    let mut forced = EventWavefrontRenderer::new(forced_ctx);
    forced.force_direct_dispatch();
    pass(&mut forced, "Spinel", bounces).expect("the forced direct pass renders");
    assert_eq!(
        forced.round_passes(),
        (expected_round_passes(&forced, bounces), 0)
    );

    if !renderer.has_indirect_dispatch() {
        assert_eq!(renderer.round_passes(), (total, 0));
    }
    if able_or_skip(name, renderer.has_indirect_dispatch(), NO_INDIRECT) {
        assert_eq!(renderer.round_passes(), (0, total));
    }
}

#[test]
fn ew_direct_and_indirect_submit_the_effective_rounds_and_finalize_survivors() {
    use crate::optics::raytracer::MAX_TRACER_BOUNCES;

    let name = "ew_direct_and_indirect_submit_the_effective_rounds_and_finalize_survivors";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let mut indirect = EventWavefrontRenderer::new(ctx.clone());
    let mut direct = EventWavefrontRenderer::new(ctx);
    direct.force_direct_dispatch();

    let render = |renderer: &mut EventWavefrontRenderer, asked: u32| {
        let expected = asked.min(MAX_TRACER_BOUNCES);
        let (rounds_before, finales_before, _) = renderer.observed_round_schedule();
        let image = pass(renderer, "Diamond", asked).expect("a bounded pass renders");
        let (rounds, finales, finalizer) = renderer.observed_round_schedule();
        assert_eq!(rounds - rounds_before, expected, "requested {asked}");
        assert_eq!(finales - finales_before, 1, "requested {asked}");
        assert_eq!(finalizer, expected, "requested {asked}");
        image
    };
    let requests = [0, 1, MAX_TRACER_BOUNCES, MAX_TRACER_BOUNCES + 1, u32::MAX];
    let images = requests.map(|asked| render(&mut direct, asked));
    assert!(images.iter().flatten().all(|pixel| pixel.is_finite()));
    assert!(images[2].iter().any(|pixel| pixel.y > 0.0));
    assert_eq!(images[3], images[2], "one bounce above the limit");
    assert_eq!(images[4], images[2], "the largest request");
    if able_or_skip(name, indirect.has_indirect_dispatch(), NO_INDIRECT) {
        for (asked, expected) in requests.into_iter().zip(&images) {
            assert_eq!(
                &render(&mut indirect, asked),
                expected,
                "requested {asked}"
            );
        }
    }
}

#[test]
fn ew_indirect_publication_preserves_xyz_at_workgroup_edges_and_after_reuse() {
    let name = "ew_indirect_publication_preserves_xyz_at_workgroup_edges_and_after_reuse";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let mut indirect = EventWavefrontRenderer::new(ctx.clone());
    let mut direct = EventWavefrontRenderer::new(ctx);
    direct.force_direct_dispatch();

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel")
        .expect("Spinel")
        .with_scattering(1.0, 0.3);
    let scene = FrameScene {
        camera: &camera,
        width: 1,
        height: 1,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 8,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let counts = [4097, 0, 1, 63, 64, 65, 4097];
    let sums = counts.map(|spp| {
        let mut sum = [Vec3::ZERO; 1];
        pollster::block_on(direct.accumulate(&scene, 11, spp, &mut sum)).expect("direct");
        assert!(sum[0].is_finite());
        if spp == 4097 {
            assert!(
                sum[0].y > 0.0,
                "the scattering fixture must produce a lit image"
            );
        }
        sum
    });
    if able_or_skip(name, indirect.has_indirect_dispatch(), NO_INDIRECT) {
        for (spp, expected) in counts.into_iter().zip(sums) {
            let mut sum = [Vec3::ZERO; 1];
            pollster::block_on(indirect.accumulate(&scene, 11, spp, &mut sum)).expect("indirect");
            assert_eq!(
                sum,
                expected,
                "absolute samples 11..{}",
                u64::from(spp) + 11
            );
        }
    }
}

#[test]
fn ew_cancellation_stops_submitting_rounds_and_never_commits_partial_sums() {
    let name = "ew_cancellation_stops_submitting_rounds_and_never_commits_partial_sums";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("camera");
    let material = GemMaterial::diamond();
    let planes = StandardGemCuts::standard_round_brilliant();
    let scene = FrameScene {
        camera: &camera,
        width: 8,
        height: 8,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 8,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let mut indirect = EventWavefrontRenderer::new(ctx.clone());
    let mut direct = EventWavefrontRenderer::new(ctx);
    direct.force_direct_dispatch();
    assert_cancellation_commits_nothing(&mut direct, &scene);
    if able_or_skip(name, indirect.has_indirect_dispatch(), NO_INDIRECT) {
        assert_cancellation_commits_nothing(&mut indirect, &scene);
    }
}

/// A pass of `renderer` cancelled at its second round, whole-frame and live, stops there, leaves
/// the sums alone and leaves the renderer fit for the next pass.
fn assert_cancellation_commits_nothing(
    renderer: &mut EventWavefrontRenderer,
    scene: &FrameScene<'_>,
) {
    let tiles = LiveTiles::all(8, 8, 8);
    let cancel = AtomicBool::new(false);
    for live in [false, true] {
        cancel.store(false, Ordering::Release);
        renderer.test_cancel_at_round = Some(2);
        let mut sum = [Vec3::ONE; 64];
        let mut odd = [Vec3::splat(2.0); 64];
        let request = LivePassRequest {
            scene,
            tools: &[],
            live: &tiles,
            sample_offset: 1,
            spp: 2,
        };
        let (before, starts, _) = renderer.observed_round_schedule();
        let result = if live {
            pollster::block_on(
                renderer.accumulate_live_cancellable(request, &mut sum, &mut odd, &cancel),
            )
        } else {
            pollster::block_on(renderer.accumulate_cancellable(
                scene,
                &[],
                (1, 2),
                &mut sum,
                &cancel,
            ))
        };
        let (after, finalizers, _) = renderer.observed_round_schedule();
        assert!(matches!(result, Err(EwError::Cancelled)));
        assert_eq!((after - before, finalizers - starts), (2, 0));
        assert_eq!((sum, odd), ([Vec3::ONE; 64], [Vec3::splat(2.0); 64]));

        renderer.test_cancel_at_round = None;
        cancel.store(false, Ordering::Release);
        let mut reference = [Vec3::ONE; 64];
        pollster::block_on(renderer.accumulate(scene, 1, 2, &mut reference)).expect("control");
        pollster::block_on(renderer.accumulate_cancellable(
            scene,
            &[],
            (1, 2),
            &mut sum,
            &cancel,
        ))
        .expect("reuse after a cancelled chunk");
        assert_eq!(sum, reference);
        assert!(sum.iter().any(|pixel| *pixel != Vec3::ONE));
    }
}

/// The indirect path passes the workgroup count of the kernel's flag record, not the full
/// count. After a 64-bounce pass of a Diamond round brilliant the dispatch slots hold no count
/// above the ray workgroups and at least one round kernel's slot holds zero (late rounds have
/// dead kernels), and the frame equals the one of a renderer forced to direct dispatch (the
/// kernels a clear flag skips would have done nothing).
#[test]
fn ew_a_clear_flag_dispatches_no_workgroup() {
    let name = "ew_a_clear_flag_dispatches_no_workgroup";
    let (Some(ctx), Some(forced_ctx)) = (context_or_skip(name), context_or_skip(name)) else {
        return;
    };
    let bounces = 64;
    let mut renderer = EventWavefrontRenderer::new(ctx);
    let indirect_frame = pass(&mut renderer, "Diamond", bounces).expect("the pass renders");
    let mut forced = EventWavefrontRenderer::new(forced_ctx);
    forced.force_direct_dispatch();
    let direct_frame = pass(&mut forced, "Diamond", bounces).expect("the forced direct pass");
    let diff = compare_frames(&indirect_frame, &direct_frame, SPP);
    assert_eq!(
        diff.differing_pixels, 0,
        "the dispatch kind changed the image: {diff:?}"
    );

    let total = expected_round_passes(&renderer, bounces);
    if !renderer.has_indirect_dispatch() {
        assert_eq!(renderer.round_passes(), (total, 0));
    }
    if !able_or_skip(name, renderer.has_indirect_dispatch(), NO_INDIRECT) {
        return;
    }
    let rays = renderer
        .test_chunk_pixels
        .last()
        .copied()
        .expect("the pass sized a chunk")
        * SPP as usize;
    let ray_workgroups = u32::try_from(rays.div_ceil(64)).expect("a small chunk");
    let slots = renderer.dispatch_slots();
    let counts: Vec<u32> = renderer
        .compiled_pipelines()
        .filter_map(|(kernel, _)| kernel.tag())
        .map(|tag| slots[tag as usize * 3])
        .collect();
    assert!(!counts.is_empty(), "no round kernel has a tag");
    assert!(
        counts.iter().all(|&count| count <= ray_workgroups),
        "a slot holds more than the {ray_workgroups} ray workgroups: {counts:?}"
    );
    assert!(
        counts.contains(&0),
        "no round kernel ended the pass with a cleared flag: {counts:?}"
    );
}
