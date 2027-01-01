//! The self-checks of this module tree as unit tests on a real adapter, so `cargo test` runs them
//! and not only the `gpu_equivalence_harness` example.
//!
//! Each test skips with a reported skip when no adapter exists, and fails under
//! `PLEOCHROMA_REQUIRE_GPU=1`. A check that needs the wavefront pipeline skips the same way on a
//! device that cannot run it (it would otherwise compare the megakernel with itself).

use super::{
    pins::tests::switches, run_chunk_equivalence, run_pipeline_equivalence,
    run_specialisation_equivalence, run_wavefront_determinism,
};
use crate::{
    optics::raytracer::Estimator,
    renderer::gpu::{
        frame::{FramePath, GpuFrameRenderer, GpuPipelineKind, material_class},
        merge_tests::renderer_or_skip,
        test_support::able_or_skip,
    },
};

/// Whether `renderer` can run the wavefront pipeline; a device that cannot makes the test skip,
/// or fail under `PLEOCHROMA_REQUIRE_GPU=1`. The renderer is left on the megakernel.
fn wavefront_available(renderer: &mut GpuFrameRenderer, name: &str) -> bool {
    renderer.set_pipeline_kind(GpuPipelineKind::Wavefront);
    let available = renderer.pipeline_kind() == GpuPipelineKind::Wavefront;
    renderer.set_pipeline_kind(GpuPipelineKind::Megakernel);
    able_or_skip(name, available, "cannot run the wavefront pipeline")
}

/// The chunk check runs in `cargo test`, and it counts the chunks the renderer
/// dispatched (observed, not computed): the run is bit-exact over more than one chunk.
#[test]
fn the_chunk_check_observes_several_chunks_and_a_bit_exact_frame() {
    let name = "the_chunk_check_observes_several_chunks_and_a_bit_exact_frame";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    let result = run_chunk_equivalence(&mut renderer).expect("the chunk equivalence check runs");
    assert!(
        result.chunks_forced > 1,
        "the small budget dispatched {} chunk(s)",
        result.chunks_forced
    );
    assert!(
        result.passed(),
        "{} of {} pixels differ between whole and chunked, max abs {}",
        result.differing_pixels,
        result.total_pixels,
        result.max_abs_diff
    );
}

/// Switches unlike the ones a check pins, with `kind` as the caller's pipeline.
fn set_callers_switches(renderer: &mut GpuFrameRenderer, kind: GpuPipelineKind) {
    renderer.set_estimator(Some(Estimator::Branching));
    renderer.set_stage_ends(Some(vec![2]));
    renderer.set_pipeline_kind(kind);
}

/// The megakernel and the wavefront pipeline agree under the
/// twin rule, both kinds submitted with the isotropic class, and the caller's switches are back.
/// Fails when either frame is dispatched by the other engine or another class kind.
#[test]
fn the_pipeline_check_compares_two_different_pipelines_under_the_twin_rule() {
    let name = "the_pipeline_check_compares_two_different_pipelines_under_the_twin_rule";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    if !wavefront_available(&mut renderer, name) {
        return;
    }
    set_callers_switches(&mut renderer, GpuPipelineKind::Wavefront);
    let before = switches(&renderer);
    let result =
        run_pipeline_equivalence(&mut renderer).expect("the pipeline equivalence check runs");
    let ran: Vec<(FramePath, u32)> = result
        .submitted
        .iter()
        .map(|key| {
            (
                key.path.clone(),
                key.pipeline_class & material_class::KIND_MASK,
            )
        })
        .collect();
    assert_eq!(
        ran,
        [
            (FramePath::Megakernel, material_class::ISOTROPIC),
            (FramePath::LegacyWavefront, material_class::ISOTROPIC),
        ]
    );
    assert!(
        result.passed(),
        "{} of {} pixels differ, max abs {}, tier {:?}",
        result.differing_pixels,
        result.total_pixels,
        result.max_abs_diff,
        result.tier
    );
    assert_eq!(
        switches(&renderer),
        before,
        "the check puts the switches back"
    );
}

/// The wavefront pipeline run twice is bit-identical (no 5e-6 band).
#[test]
fn the_wavefront_determinism_check_is_bit_exact() {
    let name = "the_wavefront_determinism_check_is_bit_exact";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    if !wavefront_available(&mut renderer, name) {
        return;
    }
    set_callers_switches(&mut renderer, GpuPipelineKind::Megakernel);
    let before = switches(&renderer);
    let result =
        run_wavefront_determinism(&mut renderer).expect("the wavefront determinism check runs");
    assert_eq!(
        switches(&renderer),
        before,
        "the check puts the switches back"
    );
    assert_eq!(result.submitted.len(), 2);
    for key in &result.submitted {
        assert_eq!(key.path, FramePath::LegacyWavefront);
        assert_eq!(key, &result.submitted[0]);
    }
    assert!(result.bit_exact, "the rule of the check is bit-exactness");
    assert!(
        result.passed(),
        "{} of {} pixels differ between two wavefront runs, max abs {}",
        result.differing_pixels,
        result.total_pixels,
        result.max_abs_diff
    );
}

/// Each specialised pipeline is deterministic, and the check covers the three
/// representative classes.
#[test]
fn the_specialisation_check_covers_three_classes_and_each_is_deterministic() {
    let name = "the_specialisation_check_covers_three_classes_and_each_is_deterministic";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    set_callers_switches(&mut renderer, GpuPipelineKind::Megakernel);
    let before = switches(&renderer);
    let result = run_specialisation_equivalence(&mut renderer)
        .expect("the specialisation equivalence check runs");
    assert_eq!(
        switches(&renderer),
        before,
        "the check puts the switches back"
    );
    let kinds: Vec<u32> = result
        .cases
        .iter()
        .flat_map(|case| &case.submitted[..2])
        .map(|key| key.pipeline_class & material_class::KIND_MASK)
        .collect();
    assert_eq!(
        kinds,
        [
            material_class::ISOTROPIC,
            material_class::ISOTROPIC,
            material_class::UNIAXIAL,
            material_class::UNIAXIAL,
            material_class::BIAXIAL,
            material_class::BIAXIAL,
        ]
    );
    for case in &result.cases {
        let generic = &case.submitted[2];
        assert_eq!(generic.path, FramePath::Megakernel);
        assert_eq!(
            generic.pipeline_class & material_class::KIND_MASK,
            material_class::GENERIC
        );
    }
    assert!(
        result.passed(),
        "self-determinism differences: {:?}",
        result
            .cases
            .iter()
            .map(|c| (
                c.material_name.as_str(),
                c.self_determinism_differing_pixels
            ))
            .collect::<Vec<_>>()
    );
}
