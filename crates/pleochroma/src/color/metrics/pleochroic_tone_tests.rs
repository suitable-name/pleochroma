//! Tests for the face-up tone of a pleochroic stone, built from the per-ray principal paths.
//! The tone depends on the axis direction, unlike the orientation mean `(2 T_o + T_e) / 3`.

use std::f32::consts::FRAC_PI_2;

use glam::Vec3;
use pleochroma_vault::test_designs::TestDesign;

use super::{
    FACE_GRID, FaceUpTone, STANDARD_HEAD_DEG, ToneIlluminant, canonical_environment,
    evaluate_gem_optical_metrics_with_tone,
    ledger::{Head, LeafKind, Sky, test_stones::library, trace_pose, trace_pose_ledger},
    prepared::PreparedEval,
    tone::sink::ToneSink,
};
use crate::{
    geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::{GemMaterial, OpticalCharacter},
        raytracer::{LightingPreset, camera::FACE_UP_PITCH},
    },
};

/// A tourmaline-like uniaxial stone: the ordinary ray absorbs orange, the extraordinary one
/// blue, so the face-up color depends on which way `c_axis` points.
///
/// Its birefringence is zero and it has no independent extraordinary dispersion curve (such a curve selects the two-mode trace even at zero nominal birefringence), so the
/// light-return trace is the single-mode one and the axis moves only the absorption (with real
/// birefringence the two-mode trace makes the returned light depend on the axis too).
fn tourmaline_like(c_axis: Vec3) -> GemMaterial {
    let mut material = GemMaterial::sapphire();
    material.birefringence_delta = 0.0;
    material.uniaxial_extraordinary_dispersion = None;
    material.absorption = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::new(580.0, 60.0, 0.5)],
        vec![AbsorptionBand::new(450.0, 50.0, 0.5)],
    );
    material.c_axis = c_axis;
    material
}

/// A trichroic stone whose three principal axes absorb at clearly different wavelengths;
/// `gamma_axis` places the whole principal frame.
fn trichroic(gamma_axis: Vec3) -> GemMaterial {
    let mut material = GemMaterial::by_name("Tanzanite").expect("Tanzanite resolves");
    material.optical_character = OpticalCharacter::BiaxialPositive;
    material.biaxial_delta_beta_alpha = Some(0.0025);
    material.birefringence_delta = 0.009;
    material.absorption = AbsorptionTensor::biaxial(
        vec![AbsorptionBand::new(600.0, 50.0, 0.5)],
        vec![AbsorptionBand::new(510.0, 40.0, 0.5)],
        vec![AbsorptionBand::new(430.0, 40.0, 0.5)],
    );
    material.c_axis = gamma_axis;
    material
}

fn table_up_tone(material: &GemMaterial) -> FaceUpTone {
    evaluate_gem_optical_metrics_with_tone(
        &StandardGemCuts::standard_round_brilliant(),
        material,
        0.0,
        FRAC_PI_2,
        LightingPreset::Daylight.studio(1.0, 0.85, 0.95),
    )
    .1
    .value
    .expect("the tone is measured")
}

#[test]
fn the_face_up_tone_depends_on_the_axis_direction() {
    let along_view = table_up_tone(&tourmaline_like(Vec3::Y));
    let across_view = table_up_tone(&tourmaline_like(Vec3::X));
    assert_ne!(along_view.srgb, across_view.srgb);
    // The direction, not only the difference: with c along the view the light is the ordinary
    // ray's, which absorbs orange, so the tone is bluer than with c across the view.
    let blueness = |tone: &FaceUpTone| i32::from(tone.srgb[2]) - i32::from(tone.srgb[0]);
    assert!(
        blueness(&along_view) > blueness(&across_view),
        "along {along_view:?}, across {across_view:?}"
    );
    assert!(along_view.returned_fraction > 0.0);
    // The geometry is the same, only the axis differs.
    assert_eq!(
        along_view.returned_fraction.to_bits(),
        across_view.returned_fraction.to_bits()
    );
    assert_eq!(
        along_view.mean_path_units.to_bits(),
        across_view.mean_path_units.to_bits()
    );
}

#[test]
fn rotating_a_biaxial_frame_changes_the_tone() {
    let material = trichroic(Vec3::Y);
    assert!(material.biaxial_indicatrix(589.3).is_some());
    let gamma_up = table_up_tone(&material);
    let gamma_sideways = table_up_tone(&trichroic(Vec3::X));
    assert_ne!(gamma_up.srgb, gamma_sideways.srgb);
}

#[test]
fn only_a_pleochroic_material_prepares_a_principal_frame() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let colorless = PreparedEval::new(StoneGeometry::planes_only(&planes), &GemMaterial::diamond())
        .expect("planes");
    assert!(!colorless.is_pleochroic());
    let tourmaline = tourmaline_like(Vec3::Y);
    let prepared =
        PreparedEval::new(StoneGeometry::planes_only(&planes), &tourmaline).expect("planes");
    assert!(prepared.is_pleochroic());
    assert!(prepared.stone().principal.is_none());
    assert!(prepared.stone_with_principal().principal.is_some());
}

/// The three principal paths of every leaf inside the stone add up to its path (the weights
/// of each segment sum to 1), for a tilted uniaxial axis, and the split is not all on one
/// axis.
#[test]
fn the_principal_paths_split_the_total_path() {
    let Some(planes) = library(TestDesign::ForFun) else {
        return;
    };
    let material = tourmaline_like(Vec3::new(0.3, 1.0, 0.2).normalize());
    let prepared =
        PreparedEval::new(StoneGeometry::planes_only(&planes), &material).expect("planes");
    let ledger =
        trace_pose_ledger(&prepared, 0.0, FACE_UP_PITCH, FACE_GRID, Some(1), true).expect("traced");
    assert_eq!(ledger.paths.len(), ledger.leaves.len());
    let (mut checked, mut shared) = (0, 0);
    for (leaf, record) in ledger.leaves.iter().zip(&ledger.paths) {
        if leaf.kind != LeafKind::Refracted {
            continue;
        }
        let total: f32 = record.principal.iter().sum();
        assert!(
            (total - leaf.len).abs() <= 1e-4 * leaf.len,
            "{:?} sums to {total}, path {}",
            record.principal,
            leaf.len
        );
        assert!(record.principal.iter().all(|&d| d >= -1e-5));
        shared += usize::from(record.principal.iter().filter(|&&d| d > 0.0).count() >= 2);
        checked += 1;
    }
    assert!(checked > 0, "no leaf left the stone");
    assert!(shared > 0, "every path runs along one axis");
}

/// The table-up tone of `material` on the round brilliant, read from the leaves under the
/// standard sky and head.
fn tone_on_leaves(material: &GemMaterial) -> FaceUpTone {
    let planes = StandardGemCuts::standard_round_brilliant();
    let environment = canonical_environment();
    let prepared =
        PreparedEval::new(StoneGeometry::planes_only(&planes), material).expect("planes");
    let mut sink = ToneSink::new(
        prepared.tone_accumulator(),
        Sky::standard(),
        Head::soft(STANDARD_HEAD_DEG),
        Vec3::Y,
    );
    trace_pose(&prepared, 0.0, FACE_UP_PITCH, FACE_GRID, Some(1), &mut sink).expect("traced");
    sink.into_accumulator()
        .observe_returning(material, ToneIlluminant::for_environment(environment), 0.5)
        .value
        .expect("the tone is measured")
}

/// Fails when the tone read from the leaves does not follow the optic axis.
#[test]
fn a_pleochroic_tone_on_leaves_depends_on_the_axis_direction() {
    let along_view = tone_on_leaves(&tourmaline_like(Vec3::Y));
    let across_view = tone_on_leaves(&tourmaline_like(Vec3::X));
    assert_ne!(along_view.srgb, across_view.srgb);
    // The geometry is the same, only the axis differs.
    assert_eq!(
        along_view.mean_path_units.to_bits(),
        across_view.mean_path_units.to_bits()
    );
}
