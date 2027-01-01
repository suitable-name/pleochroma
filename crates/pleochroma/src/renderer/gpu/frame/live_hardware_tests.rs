//! Hardware tests of adaptive (live-tile) passes on [`GpuFrameRenderer`] itself: chunking and
//! turn resumption, and the declines of the legacy wavefront. Like `gpu_hardware_tests`, each
//! test acquires its own renderer through
//! [`renderer_or_skip`](crate::renderer::gpu::merge_tests::renderer_or_skip), which skips with
//! a reported skip when no adapter exists (`PLEOCHROMA_REQUIRE_GPU=1` turns that into a failure).
//! The backend-level pass contract tests live in `renderer::gpu_backend::live_tests`.

use glam::Vec3;

use super::{
    ChunkCursor, ChunkTurnOutcome, GpuFrameError, GpuFrameRenderer, GpuFrameScene, GpuPipelineKind,
    LivePass, LiveSums, TurnRequest, classify_material,
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
    renderer::{
        adaptive::LiveTiles,
        gpu::{event_wavefront::compare::compare_frames, merge_tests::renderer_or_skip},
    },
};

pub(super) const FRAME: (u32, u32) = (40, 36);

/// Interior tile plus the three clipped edge tiles of a 40 x 36 frame at tile 16.
pub(super) fn live_tiles() -> LiveTiles {
    LiveTiles::from_indices(FRAME.0, FRAME.1, 16, vec![1, 5, 7, 8])
}

/// Runs one live pass to completion, `max_chunks` chunks per turn, and returns the compact
/// summed and half-buffer sums (one entry per live pixel).
pub(super) fn run_pass(
    renderer: &mut GpuFrameRenderer,
    max_chunks: usize,
    (sample_offset, spp): (u32, u32),
) -> Result<(Vec<Vec3>, Vec<Vec3>), GpuFrameError> {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let scene = GpuFrameScene {
        camera: &camera,
        width: FRAME.0,
        height: FRAME.1,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 6,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let request = TurnRequest {
        interior_extent: None,
        scene: &scene,
        tools: &[],
        pipeline_class: classify_material(&material),
        sample_offset,
        spp,
        cancel: None,
        max_chunks,
        surface: None,
        estimator: None,
    };
    let pass: LivePass = renderer.begin_live_pass(&live_tiles())?;
    let live_count = pass.pixels().len();
    let mut sum = vec![Vec3::ZERO; live_count];
    let mut half_b = vec![Vec3::ZERO; live_count];
    let mut cursor = ChunkCursor::default();
    loop {
        let outcome = renderer.accumulate_live_turn(
            &request,
            &pass,
            &mut LiveSums {
                sum: &mut sum,
                half_b: &mut half_b,
            },
            &mut cursor,
        )?;
        match outcome {
            ChunkTurnOutcome::Done => return Ok((sum, half_b)),
            ChunkTurnOutcome::Cancelled => panic!("nothing cancels this pass"),
            ChunkTurnOutcome::MoreWork => {}
        }
    }
}

/// A live pass cut into many small chunks and resumed one chunk per turn equals the same pass
/// in big chunks, bit for bit: chunk boundaries and turn boundaries change nothing.
#[test]
fn a_live_pass_in_many_chunks_and_turns_equals_one_in_big_chunks() {
    let name = "a_live_pass_in_many_chunks_and_turns_equals_one_in_big_chunks";
    let Some(mut whole) = renderer_or_skip(name) else {
        return;
    };
    let Some(mut pieces) = renderer_or_skip(name) else {
        return;
    };
    let pass = (3, 4);
    let (whole_sum, whole_half) = run_pass(&mut whole, usize::MAX, pass).expect("one big turn");
    // 64 tuples per chunk is 16 pixels at 4 spp: the live set takes dozens of chunks, resumed
    // one per turn.
    pieces.set_chunk_budget_bytes(12 * 64);
    let (piece_sum, piece_half) = run_pass(&mut pieces, 1, pass).expect("many small turns");
    for (label, a, b) in [
        ("sum", &whole_sum, &piece_sum),
        ("half B", &whole_half, &piece_half),
    ] {
        let diff = compare_frames(a, b, pass.1);
        println!("{label}: {diff:?}");
        // One kernel over the same tuples: chunk and turn boundaries move no bit.
        assert_eq!(
            diff.differing_pixels, 0,
            "{label} changed with the chunking: {diff:?}"
        );
    }
    assert!(
        whole_sum.iter().any(|p| p.length_squared() > 0.0),
        "the probe must see light"
    );
}

/// A live pass asking for more samples per pixel than one dispatch holds is an
/// `InvalidRequest` that does not poison the renderer: the next pass runs.
#[test]
fn a_live_pass_over_the_sample_limit_is_declined_and_the_renderer_stays_usable() {
    let name = "a_live_pass_over_the_sample_limit_is_declined_and_the_renderer_stays_usable";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    let too_many = u32::try_from(super::MAX_WORKGROUPS_PER_DIMENSION * super::WORKGROUP_SIZE)
        .expect("fits u32")
        + 1;
    let refused = run_pass(&mut renderer, usize::MAX, (0, too_many));
    assert!(
        matches!(
            refused,
            Err(GpuFrameError::SceneDeclined(
                crate::renderer::gpu_backend::GpuSceneDecline::SampleCount
            ))
        ),
        "expected SceneDeclined(SampleCount) (a typed decline), got {:?}",
        refused.err()
    );
    run_pass(&mut renderer, usize::MAX, (0, 1))
        .expect("the renderer is not poisoned by the declined pass");
}

/// A live request that is wrong on its face (a sums slice one entry short, too many
/// samples per pixel for one dispatch, a live pixel outside the frame) is refused before any
/// renderer state changes: it counts as no sorted live pass, runs under no turn, poisons nothing
/// and records no device failure; a correct pass on the same renderer is bit-equal to one on a
/// fresh renderer.
#[test]
fn a_wrong_live_request_is_refused_before_any_renderer_state_changes() {
    use super::{SortedSettings, SortedSwitch};

    let name = "a_wrong_live_request_is_refused_before_any_renderer_state_changes";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    let Some(mut fresh) = renderer_or_skip(name) else {
        return;
    };
    let sorted = || SortedSwitch::On(SortedSettings::with_pool(256 * 1024 * 1024));
    renderer.set_sorted(sorted());
    fresh.set_sorted(sorted());
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let scene = GpuFrameScene {
        camera: &camera,
        width: FRAME.0,
        height: FRAME.1,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let request = |spp: u32| TurnRequest {
        interior_extent: None,
        scene: &scene,
        tools: &[],
        pipeline_class: classify_material(&material),
        sample_offset: 0,
        spp,
        cancel: None,
        max_chunks: usize::MAX,
        surface: None,
        estimator: None,
    };
    let too_many = u32::try_from(super::MAX_WORKGROUPS_PER_DIMENSION * super::WORKGROUP_SIZE)
        .expect("fits u32")
        + 1;
    let tiles = renderer
        .begin_live_pass(&live_tiles())
        .expect("the tiles are a live pass");
    let outside = renderer
        .begin_pixel_pass(vec![0, FRAME.0 * FRAME.1])
        .expect("the list itself is well formed");
    let live = tiles.pixels().len();
    assert!(
        !renderer.has_declined_sorted(),
        "a fresh renderer has declined nothing"
    );
    for (label, spp, pass, sums_len) in [
        ("sums one short", 1, &tiles, live - 1),
        ("too many samples", too_many, &tiles, live),
        ("pixel outside the frame", 1, &outside, 2),
    ] {
        let mut sum = vec![Vec3::ZERO; sums_len];
        let mut half_b = vec![Vec3::ZERO; sums_len];
        let result = renderer.accumulate_live_turn(
            &request(spp),
            pass,
            &mut LiveSums {
                sum: &mut sum,
                half_b: &mut half_b,
            },
            &mut ChunkCursor::default(),
        );
        // The sample limit is a typed scene decline; the shape errors stay
        // `InvalidRequest`.
        let expected = if label == "too many samples" {
            matches!(
                result,
                Err(GpuFrameError::SceneDeclined(
                    crate::renderer::gpu_backend::GpuSceneDecline::SampleCount
                ))
            )
        } else {
            matches!(result, Err(GpuFrameError::InvalidRequest(_)))
        };
        assert!(expected, "{label}: unexpected result {:?}", result.err());
        assert!(!renderer.turn_in_progress, "{label}: ran under a turn");
        assert!(!renderer.poisoned, "{label}: poisoned the renderer");
        assert!(
            !renderer.has_declined_sorted(),
            "{label}: counted as a sorted live pass"
        );
        assert_eq!(renderer.ctx.failure(), None, "{label}");
    }
    let after = run_pass(&mut renderer, usize::MAX, (0, 1)).expect("a correct pass runs");
    let reference = run_pass(&mut fresh, usize::MAX, (0, 1)).expect("a correct pass runs");
    assert_eq!(after, reference, "the refused requests left no trace");
}

/// An explicit pixel list that names a pixel twice is declined at upload (two threads
/// would race on that pixel's sums), and the renderer stays usable.
#[test]
fn a_pixel_list_with_a_repeated_pixel_is_declined_at_upload() {
    let name = "a_pixel_list_with_a_repeated_pixel_is_declined_at_upload";
    let Some(renderer) = renderer_or_skip(name) else {
        return;
    };
    let result = renderer.begin_pixel_pass(vec![3, 5, 3]);
    assert!(
        matches!(result, Err(GpuFrameError::LivePassUnavailable(_))),
        "expected LivePassUnavailable, got {:?}",
        result.err()
    );
    assert!(renderer.begin_pixel_pass(vec![3, 5, 4]).is_ok());
}

/// A pixel list that names a pixel outside the frame is declined when a turn runs, before
/// any dispatch: the driver would clamp the index onto another pixel and corrupt its sums.
#[test]
fn a_pixel_outside_the_frame_is_declined_when_the_turn_runs() {
    let name = "a_pixel_outside_the_frame_is_declined_when_the_turn_runs";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let scene = GpuFrameScene {
        camera: &camera,
        width: FRAME.0,
        height: FRAME.1,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let request = TurnRequest {
        scene: &scene,
        tools: &[],
        pipeline_class: classify_material(&material),
        sample_offset: 0,
        spp: 1,
        cancel: None,
        max_chunks: usize::MAX,
        surface: None,
        estimator: None,
        interior_extent: None,
    };
    let outside = FRAME.0 * FRAME.1;
    let pass = renderer
        .begin_pixel_pass(vec![0, outside])
        .expect("the list itself is well formed");
    let mut sum = vec![Vec3::ZERO; 2];
    let mut half_b = vec![Vec3::ZERO; 2];
    let result = renderer.accumulate_live_turn(
        &request,
        &pass,
        &mut LiveSums {
            sum: &mut sum,
            half_b: &mut half_b,
        },
        &mut ChunkCursor::default(),
    );
    assert!(
        matches!(result, Err(GpuFrameError::InvalidRequest(_))),
        "expected InvalidRequest, got {:?}",
        result.err()
    );
    assert!(
        sum.iter().chain(&half_b).all(|p| *p == Vec3::ZERO),
        "nothing may be summed for a refused list"
    );
}

/// The legacy wavefront kernels have no live variant: a renderer set to them declines a live
/// pass with [`GpuFrameError::LivePassUnavailable`] instead of tracing a wrong one.
#[test]
fn the_legacy_wavefront_declines_a_live_pass() {
    let Some(mut renderer) = renderer_or_skip("the_legacy_wavefront_declines_a_live_pass") else {
        return;
    };
    renderer.set_pipeline_kind(GpuPipelineKind::Wavefront);
    if !crate::renderer::gpu::test_support::able_or_skip(
        "the_legacy_wavefront_declines_a_live_pass",
        renderer.pipeline_kind() == GpuPipelineKind::Wavefront,
        "stays on the megakernel",
    ) {
        return;
    }
    let result = run_pass(&mut renderer, usize::MAX, (0, 2));
    assert!(
        matches!(result, Err(GpuFrameError::LivePassUnavailable(_))),
        "expected LivePassUnavailable, got {result:?}"
    );
}
