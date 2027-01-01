//! The gate of the "two runs, bit-exact" wavefront determinism check, without a GPU.

use glam::Vec3;

use super::{
    PipelineEquivalenceResult, SpecialisationCaseResult, SpecialisationEquivalenceResult,
    SubmittedKey,
};
use crate::renderer::gpu::{
    event_wavefront::compare::compare_frames,
    frame::{FramePath, material_class},
};

const PIXELS: usize = 64;

fn gate(a: &[Vec3], b: &[Vec3]) -> PipelineEquivalenceResult {
    PipelineEquivalenceResult::of_determinism(&compare_frames(a, b, 2), PIXELS)
}

fn key(path: FramePath, pipeline_class: u32) -> SubmittedKey {
    SubmittedKey {
        path,
        pipeline_class,
    }
}

/// Identical pictures do not pass when the second frame ran the
/// first's engine or another class. Fails when the gate judges the pictures alone.
#[test]
fn a_pipeline_compared_with_itself_fails_with_identical_pictures() {
    let frame = vec![Vec3::splat(1.0); PIXELS];
    let iso = material_class::ISOTROPIC;
    let mega = || key(FramePath::Megakernel, iso);
    let wave = || key(FramePath::LegacyWavefront, iso);
    let with = |submitted: Vec<SubmittedKey>| {
        let mut result = gate(&frame, &frame.clone());
        result.submitted = submitted;
        result.expected = vec![
            (FramePath::Megakernel, iso),
            (FramePath::LegacyWavefront, iso),
        ];
        result.passed()
    };
    assert!(with(vec![mega(), wave()]));
    assert!(!with(vec![mega(), mega()]), "the megakernel twice");
    assert!(!with(vec![wave(), wave()]), "the wavefront twice");
    let uniaxial = key(FramePath::LegacyWavefront, material_class::UNIAXIAL);
    assert!(!with(vec![mega(), uniaxial]), "another class");
    assert!(!with(vec![mega()]), "a frame nobody submitted");
}

/// One specialisation case whose three frames ran a megakernel of `ran`, `ran` and GENERIC.
fn case(expected_kind: u32, ran: u32) -> SpecialisationCaseResult {
    let specialised = key(FramePath::Megakernel, ran);
    SpecialisationCaseResult {
        material_name: format!("kind {expected_kind}"),
        material_class: ran,
        expected_kind,
        submitted: [
            specialised.clone(),
            specialised,
            key(FramePath::Megakernel, material_class::GENERIC),
        ],
        self_determinism_differing_pixels: 0,
        generic_vs_specialised_differing_pixels: 0,
        total_pixels: PIXELS,
        generic_vs_specialised_max_abs_diff: 0.0,
    }
}

/// Three results are not three classes. Fails when a repeated class,
/// a wrong kind under the right label or a repeat frame of another pipeline passes.
#[test]
fn the_specialisation_gate_rejects_a_repeated_class() {
    let [iso, uni, bi] = [
        material_class::ISOTROPIC,
        material_class::UNIAXIAL,
        material_class::BIAXIAL,
    ];
    let verdict = |cases| SpecialisationEquivalenceResult { cases }.passed();
    assert!(verdict(vec![case(iso, iso), case(uni, uni), case(bi, bi)]));
    assert!(
        !verdict(vec![case(iso, iso), case(uni, iso), case(bi, bi)]),
        "the isotropic class under the uniaxial label"
    );
    assert!(
        !verdict(vec![case(iso, iso), case(iso, iso), case(bi, bi)]),
        "one class twice"
    );
    let mut other_repeat = case(uni, uni);
    other_repeat.submitted[1].pipeline_class = material_class::GENERIC;
    assert!(!verdict(vec![other_repeat]));
}

/// Two identical runs pass, and the gate accepts nothing else: not one ULP, not a NaN in
/// one run against a finite value in the other (a NaN would drop out of a `f32::max` and leave
/// `max_abs_diff` at 0).
#[test]
fn determinism_gate_is_bit_exact_and_a_nan_against_a_finite_value_fails() {
    let a = vec![Vec3::splat(1.0); PIXELS];
    assert!(gate(&a, &a.clone()).passed());

    let mut one_ulp = a.clone();
    one_ulp[5].x = f32::from_bits(one_ulp[5].x.to_bits() + 1);
    let result = gate(&a, &one_ulp);
    assert_eq!(result.differing_pixels, 1);
    assert!(
        !result.passed(),
        "one ULP is inside the 5e-6 band but not bit-exact"
    );

    let mut nan = a.clone();
    nan[9].y = f32::NAN;
    for result in [gate(&a, &nan), gate(&nan, &a)] {
        assert_eq!(result.differing_pixels, 1);
        assert!(result.max_abs_diff.is_infinite());
        assert!(!result.passed(), "NaN against a finite value must fail");
    }

    // A NaN at the same place in both runs is a non-finite pixel too: the gate fails it.
    let result = gate(&nan, &nan.clone());
    assert_eq!(result.differing_pixels, 1);
    assert!(!result.passed(), "NaN against NaN must fail");
}
