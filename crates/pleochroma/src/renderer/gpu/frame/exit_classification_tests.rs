//! A failure the device recorded decides the error of a chunk's early exits (the
//! readback copy that was not submitted, the failed wait for its map), not the exit's own
//! symptom. The same holds for a path cache slab whose creation mapping cannot be written.
//!
//! The fault is `GpuFrameRenderer::arm_exit_fault`: after the chunk has passed its checks the
//! device records a failure and the exit fails. A test needs an adapter: it skips with a note
//! without one, or fails under `PLEOCHROMA_REQUIRE_GPU=1`.

use glam::Vec3;

use super::{
    CachedSlabJob, CachedSlabProgress, FaultedExit, GpuFrameError, GpuFrameRenderer, GpuFrameScene,
    SlabGeometry,
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
    renderer::{
        gpu::{
            context::{DECLINED_PREFIX, OUT_OF_MEMORY_TAG},
            merge_tests::renderer_or_skip,
        },
        gpu_backend::{HostSlab, SlabSpan},
    },
};

const PIXELS: usize = 16 * 16;
const SENTINEL: Vec3 = Vec3::new(1.0, 2.0, 3.0);

fn render(renderer: &mut GpuFrameRenderer, accum: &mut [Vec3]) -> Result<(), GpuFrameError> {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in material");
    let scene = GpuFrameScene {
        camera: &camera,
        width: 16,
        height: 16,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    renderer.accumulate(&scene, 0, 2, accum)
}

fn bits(pixels: &[Vec3]) -> Vec<[u32; 3]> {
    pixels
        .iter()
        .map(|p| p.to_array().map(f32::to_bits))
        .collect()
}

/// A path cache slab whose creation mapping cannot be written is classified like the
/// other exits: a recorded refusal declines with its own text and the next upload succeeds, a
/// recorded loss stays a loss with its diagnostic first, and with nothing recorded the mapping's
/// symptom is the loss. A staging upload that fails reports nothing and leaves the record for
/// the turn to take. Returning a lost device without asking the record fails the first two
/// cases; classifying inside the upload fails the staging case.
#[test]
fn a_slab_that_cannot_be_written_is_classified_by_the_recorded_failure() {
    let name = "a_slab_that_cannot_be_written_is_classified_by_the_recorded_failure";
    let slab = HostSlab {
        index: 0,
        span: SlabSpan {
            first_tile: 0,
            tile_count: 0,
            bytes: 0,
        },
        tiles: Vec::new(),
        tile_offsets: Vec::new(),
        pixels: Vec::new(),
        rest: Vec::new(),
        has_residual: false,
    };
    let job = CachedSlabJob {
        cache_id: 7,
        resident: true,
        slab: &slab,
        next: None,
        geometry: SlabGeometry {
            tile: 8,
            tiles_x: 2,
            width: 16,
        },
        fire: false,
        stage_delay: std::time::Duration::ZERO,
        cpu_completion: false,
    };
    let refused = format!("{DECLINED_PREFIX}{OUT_OF_MEMORY_TAG}slab words");
    let lost = "device lost (Unknown): test";
    let symptom = "mapped buffer range could not be written";

    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    renderer.arm_exit_fault(FaultedExit::SlabMap, &refused);
    let failed = renderer.ensure_slab_resident(&job);
    assert!(
        matches!(failed, Err(GpuFrameError::Declined(ref text)) if *text == format!("{OUT_OF_MEMORY_TAG}slab words")),
        "{failed:?}"
    );
    assert_eq!(renderer.context().failure(), None);
    assert_eq!(renderer.cached_slab_count(), 0);
    renderer
        .ensure_slab_resident(&job)
        .expect("the next upload");
    assert_eq!(renderer.cached_slab_count(), 1);

    for (record, first) in [(lost, lost), ("", symptom)] {
        let Some(mut renderer) = renderer_or_skip(name) else {
            return;
        };
        renderer.arm_exit_fault(FaultedExit::SlabMap, record);
        let failed = renderer.ensure_slab_resident(&job);
        assert!(
            matches!(failed, Err(GpuFrameError::DeviceLost(ref text)) if text.starts_with(first) && text.contains(symptom)),
            "{record:?}: {failed:?}"
        );
        assert_eq!(renderer.cached_slab_count(), 0);
    }

    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    let staged = CachedSlabJob {
        next: Some(&slab),
        cache_id: 8,
        ..job
    };
    renderer.arm_exit_fault(FaultedExit::SlabMap, &refused);
    renderer.stage_next_slab(&staged, &mut CachedSlabProgress::default());
    assert_eq!(renderer.cached_slab_count(), 0);
    assert!(
        renderer.context().failure().is_some(),
        "staging took the record"
    );
}

/// A refusal recorded at either exit is a decline with its own text: the failure state and the
/// staging slots are cleared and the same renderer renders the reference frame next. A recorded
/// loss stays a loss with its diagnostic first. Reporting every exit as a lost device, or
/// leaving the decline recorded, fails.
#[test]
fn a_recorded_failure_decides_the_error_of_an_early_exit() {
    let name = "a_recorded_failure_decides_the_error_of_an_early_exit";
    let cases = [
        (
            format!("{DECLINED_PREFIX}{OUT_OF_MEMORY_TAG}copy staging"),
            Some(format!("{OUT_OF_MEMORY_TAG}copy staging")),
        ),
        (
            format!("{DECLINED_PREFIX}refused copy"),
            Some("refused copy".to_owned()),
        ),
        ("device lost (Unknown): test".to_owned(), None),
    ];
    for exit in [FaultedExit::Copy, FaultedExit::Map] {
        for (record, declined) in &cases {
            let Some(mut renderer) = renderer_or_skip(name) else {
                return;
            };
            let mut reference = vec![SENTINEL; PIXELS];
            render(&mut renderer, &mut reference).expect("the reference frame");
            assert_ne!(
                bits(&reference),
                bits(&[SENTINEL; PIXELS]),
                "the frame adds light"
            );

            renderer.arm_exit_fault(exit, record);
            let mut accum = vec![SENTINEL; PIXELS];
            let failed = render(&mut renderer, &mut accum);
            assert_eq!(
                bits(&accum),
                bits(&[SENTINEL; PIXELS]),
                "{exit:?}: a failed frame wrote"
            );

            if let Some(reason) = declined {
                assert!(
                    matches!(failed, Err(GpuFrameError::Declined(ref text)) if text == reason),
                    "{exit:?}: {failed:?}"
                );
                assert_eq!(renderer.context().failure(), None);
                assert!(renderer.staging.iter().all(Option::is_none), "{exit:?}");
                render(&mut renderer, &mut accum).expect("the next frame");
                assert_eq!(bits(&accum), bits(&reference), "{exit:?}");
            } else {
                assert!(
                    matches!(failed, Err(GpuFrameError::DeviceLost(ref text)) if text.starts_with(record)),
                    "{exit:?}: {failed:?}"
                );
                let again = render(&mut renderer, &mut accum);
                assert!(
                    matches!(again, Err(GpuFrameError::DeviceLost(_))),
                    "{exit:?}: a loss was forgotten: {again:?}"
                );
            }
        }
    }
}
