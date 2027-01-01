//! The equivalence checks give back the engine switches the
//! caller had on every exit, an error exit included.

use glam::Vec3;

use super::super::{run_chunk_equivalence, run_pipeline_equivalence, run_wavefront_determinism};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, Estimator, LightingPreset},
    },
    renderer::gpu::{
        frame::{
            FrameExecution, FramePath, GpuFrameRenderer, GpuFrameScene, GpuPipelineKind,
            SortedSettings, SortedSwitch,
        },
        merge_tests::renderer_or_skip,
    },
};

/// Estimator, stage ends, sorted switch, pipeline kind and chunk budget.
pub(in super::super) type Switches = (
    Option<Estimator>,
    Option<Vec<u32>>,
    SortedSwitch,
    GpuPipelineKind,
    usize,
);

/// The raw switches the checks pin, as a comparable value.
pub(in super::super) fn switches(renderer: &GpuFrameRenderer) -> Switches {
    (
        renderer.estimator,
        renderer
            .staged
            .ends_override
            .as_ref()
            .map(|ends| ends.to_vec()),
        renderer.sorted.switch,
        renderer.pipeline_kind(),
        renderer.chunk_budget_bytes,
    )
}

/// Non-default switches: an own estimator, stage ends, no sorted wavefront, the wavefront
/// pipeline where the device runs it, and a chunk budget of its own.
fn set_non_default(renderer: &mut GpuFrameRenderer) {
    // The legacy wavefront declines a frame that would collect
    // (`LegacyWavefrontCollect`), so the own estimator the frame below runs under is branching.
    renderer.set_estimator(Some(Estimator::Branching));
    renderer.set_stage_ends(Some(vec![2]));
    renderer.set_sorted(SortedSwitch::Off);
    renderer.set_pipeline_kind(GpuPipelineKind::Wavefront);
    renderer.set_chunk_budget_bytes(123_456);
}

/// A frame of a small fixed scene under the switches in force.
fn frame(renderer: &mut GpuFrameRenderer) -> Vec<Vec3> {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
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
    let mut accum = vec![Vec3::ZERO; 256];
    renderer
        .accumulate(&scene, 0, 2, &mut accum)
        .expect("the frame renders");
    accum
}

/// Runs each check with a declined frame forced at its first chunk and requires the error and
/// the switches `before` after each return.
fn fail_every_check(renderer: &mut GpuFrameRenderer, before: &Switches) {
    renderer.test_oom_at_chunk = Some(0);
    assert!(
        run_chunk_equivalence(renderer).is_err(),
        "the chunk check must end on the declined frame"
    );
    assert_eq!(&switches(renderer), before, "after run_chunk_equivalence");

    renderer.test_oom_at_chunk = Some(0);
    assert!(
        run_pipeline_equivalence(renderer).is_err(),
        "the pipeline check must end on the declined frame"
    );
    assert_eq!(
        &switches(renderer),
        before,
        "after run_pipeline_equivalence"
    );

    renderer.test_oom_at_chunk = Some(0);
    assert!(
        run_wavefront_determinism(renderer).is_err(),
        "the determinism check must end on the declined frame"
    );
    assert_eq!(
        &switches(renderer),
        before,
        "after run_wavefront_determinism"
    );
}

/// A frame of the fixed scene of [`frame`] with the path and estimator of each of its chunks.
fn observed_frame(renderer: &mut GpuFrameRenderer) -> (Vec<Vec3>, Vec<(FramePath, Estimator)>) {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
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
    let mut accum = vec![Vec3::ZERO; 256];
    let mut observed = FrameExecution::default();
    renderer
        .accumulate_observed(&scene, &[], 0, 2, &mut accum, &mut observed)
        .expect("the control frame renders");
    let chunks = observed
        .chunks()
        .iter()
        .map(|chunk| (chunk.path.clone(), chunk.estimator))
        .collect();
    (accum, chunks)
}

/// A caller on exit collection, the sorted wavefront
/// and own stage ends (each unlike what the checks pin) gets them back after every failed check,
/// and its next frame runs as a twin's does. Fails when the guard leaves any one of them pinned.
#[test]
fn failed_checks_give_back_exit_collection_and_the_sorted_wavefront() {
    let name = "failed_checks_give_back_exit_collection_and_the_sorted_wavefront";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    let Some(mut twin) = renderer_or_skip(name) else {
        return;
    };
    let sorted = SortedSwitch::On(SortedSettings::with_pool(64 * 1024 * 1024));
    for own in [&mut renderer, &mut twin] {
        own.set_estimator(Some(Estimator::ExitCollection));
        own.set_stage_ends(Some(vec![2]));
        own.set_sorted(sorted);
        own.set_pipeline_kind(GpuPipelineKind::Megakernel);
        own.set_chunk_budget_bytes(123_456);
    }
    let before = switches(&renderer);
    assert_eq!(
        before,
        (
            Some(Estimator::ExitCollection),
            Some(vec![2]),
            sorted,
            GpuPipelineKind::Megakernel,
            123_456
        )
    );

    fail_every_check(&mut renderer, &before);

    let (got, got_chunks) = observed_frame(&mut renderer);
    let (want, want_chunks) = observed_frame(&mut twin);
    assert!(!got_chunks.is_empty(), "the control frame ran");
    assert_eq!(got_chunks, want_chunks, "path and estimator of the control");
    for (path, estimator) in &got_chunks {
        assert_eq!(*estimator, Estimator::ExitCollection);
        // A device that declines the sorted wavefront has no such path to observe.
        assert!(
            twin.has_declined_sorted() || *path == FramePath::Sorted,
            "{path:?}"
        );
    }
    let bits = |frame: &[Vec3]| -> Vec<[u32; 3]> {
        frame
            .iter()
            .map(|pixel| pixel.to_array().map(f32::to_bits))
            .collect()
    };
    assert_eq!(
        bits(&got),
        bits(&want),
        "the control frame equals the twin's"
    );
}

/// Each check, with a declined frame forced at its first chunk, returns the error and leaves
/// the renderer on the switches the caller set; the next frame equals one of a twin renderer
/// that never ran a check.
#[test]
fn an_equivalence_check_that_fails_gives_back_the_callers_engine_switches() {
    let name = "an_equivalence_check_that_fails_gives_back_the_callers_engine_switches";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    let Some(mut twin) = renderer_or_skip(name) else {
        return;
    };
    set_non_default(&mut renderer);
    set_non_default(&mut twin);
    let before = switches(&renderer);
    assert_eq!(before, switches(&twin));
    assert_ne!(
        before.1,
        Some(Vec::new()),
        "the stage ends are not the pinned ones"
    );

    fail_every_check(&mut renderer, &before);

    let got = frame(&mut renderer);
    let want = frame(&mut twin);
    let same = got
        .iter()
        .zip(&want)
        .all(|(a, b)| a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits));
    assert!(
        same,
        "the frame after the failed checks differs from the twin's"
    );
}
