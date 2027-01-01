//! The comparison reuses a catalog choice, never the absorption scale of another stone.

use super::*;
use crate::{
    retarget::{
        metrics::reference::{canonical_column, count_columns},
        plan::{PlanTarget, shift_for_target},
    },
    solve_policy::design_to_gpu_planes_from_solved,
};
use pleochroma::{
    cast::f64_to_f32,
    color::metrics::{
        FinishedStone, canonical_environment, evaluate_gem_optical_metrics_with_tone_finished_core,
    },
    geometry::{GpuFacetPlane, StoneGeometry},
    optics::materials::{GemMaterial, OpticalCharacter},
    render_setup::{material_for_stone_oriented, measure_model_width},
};
use pleochroma_cut_core::{
    CrystalAxis,
    material::{BuiltinMaterials, MaterialLookup},
};

pub(super) fn planes(design: &Design) -> Vec<GpuFacetPlane> {
    let solved = design.solve().expect("the reference stone solves");
    design_to_gpu_planes_from_solved(design, &solved)
}

/// The lightness of the face-up tone of `design` in `gem`, as bits. The three columns are traced
/// without the stone's body color, so only the tone tells a stale absorption scale from the
/// right one.
fn tone_bits(design: &Design, gem: &GemMaterial) -> u32 {
    let (_, tone) = evaluate_gem_optical_metrics_with_tone_finished_core(
        FinishedStone::polished(StoneGeometry::planes_only(&planes(design))),
        gem,
        0.0,
        std::f32::consts::FRAC_PI_2,
        canonical_environment(),
    );
    tone.value.expect("the tone is measured").l_star.to_bits()
}

// Independent of StoneMaterial and the check's prepared geometry. These fixtures
// use an isotropic or uniaxial host and either plain color or absorption bands.
pub(super) fn sized(design: &Design, choice: &MaterialSelection) -> GemMaterial {
    let host = BuiltinMaterials
        .lookup(choice.name.as_deref().expect("named host"))
        .expect("built-in material");
    let mm = design.girdle_diameter_mm.unwrap_or_default();
    let gem = choice.apply_overrides_at_width(host, mm);
    let effects = &design.render_effects;
    let anisotropic = gem.optical_character != OpticalCharacter::Isotropic;
    let axis = (effects.c_axis_override_enabled && anisotropic).then(|| {
        let gamma = CrystalAxis::slider_direction(
            f64_to_f32(effects.c_axis_tilt_deg),
            f64_to_f32(effects.c_axis_azimuth_deg),
        );
        (gamma, None)
    });
    material_for_stone_oriented(gem, f64_to_f32(mm), &planes(design), axis)
}

pub(super) fn expected(
    original: &Design,
    candidate: &Design,
    target: &MaterialSelection,
) -> RetargetMetrics {
    let column = |design, selection| Some(canonical_column(design, &sized(design, selection)));
    RetargetMetrics {
        current_in_current: column(original, &original.material),
        current_in_target: column(original, target),
        retargeted_in_target: column(candidate, target),
    }
}

fn absorbing_stones() -> (Design, MaterialSelection) {
    let mut design = brilliant();
    design.girdle_diameter_mm = Some(11.0);
    design.render_effects.c_axis_override_enabled = true;
    design.render_effects.c_axis_tilt_deg = 90.0;
    design.render_effects.c_axis_azimuth_deg = 0.0;
    design.material = selection_named("Diamond").with_body_color_bands(
        None,
        Some(vec![[460.0, 80.0, 0.06]]),
        Some(17.5),
    );
    let target = selection_named("Sapphire").with_body_color_bands(
        None,
        Some(vec![[550.0, 100.0, 0.12]]),
        Some(24.5),
    );
    (design, target)
}

#[test]
fn the_checked_stone_uses_only_the_chosen_targets_color_and_repeats_from_cache() {
    let (design, choice) = absorbing_stones();
    let current = resolved(&design.material);
    let target = resolved(&choice);
    let plan = plan_for(&design, &target, CrownShift::default(), &[]);
    let inputs = CheckInputs {
        design: &design,
        plan: &plan,
        current_gem: Some(&current),
        girdle: None,
        metrics: MetricsRequest::Measure,
    };
    let ((cache, checked), count) =
        count_columns(|| run_check(&inputs, None, &|| false).expect("completed check"));
    assert_eq!(count, 3);
    assert!(checked.validated_edit(&design).is_ok());
    let candidate = checked.candidate.as_ref().expect("checked geometry");
    assert_ne!(candidate.tiers, design.tiers);
    assert_eq!(checked.metrics, expected(&design, candidate, &choice));
    let sapphire = sized(&design, &selection_named("Sapphire"));
    assert_ne!(
        tone_bits(&design, &sized(&design, &choice)),
        tone_bits(&design, &sapphire)
    );
    let (again, repeated) =
        run_check(&inputs, Some(Arc::clone(&cache)), &|| false).expect("cached check");
    assert!(Arc::ptr_eq(&cache, &again));
    assert_eq!(repeated.metrics, checked.metrics);
    assert_eq!(plan.target.material(), Some(&target));
    assert_eq!(current, resolved(&design.material));
}

#[test]
fn a_different_candidate_model_width_requires_its_own_absorption_scale() {
    let (design, choice) = absorbing_stones();
    let current = resolved(&design.material);
    let plan = plan_for(&design, &resolved(&choice), CrownShift::default(), &[]);
    let inputs = CheckInputs {
        design: &design,
        plan: &plan,
        current_gem: Some(&current),
        girdle: None,
        metrics: MetricsRequest::Measure,
    };
    let skip = CheckInputs {
        metrics: MetricsRequest::Skip,
        ..inputs
    };
    let ((cache, checked), count) =
        count_columns(|| run_check(&skip, None, &|| false).expect("geometry check"));
    assert_eq!(count, 0);
    assert_eq!(checked.metrics, RetargetMetrics::default());
    assert!(checked.allows_apply());
    let original = cache.as_ref().as_ref().expect("original closes");
    let mut candidate = checked.candidate.expect("shifted brilliant");

    // Shift keeps the girdle outline. Express that same cut in smaller model
    // units at the same physical girdle width to expose a stale absorption scale.
    for tier in &mut candidate.tiers {
        if let MeetConstraint::ScaleReference(mast) = &mut tier.constraint {
            *mast *= 0.6;
        }
    }
    let shifted = analyze(&candidate, false).expect("scaled stone closes");
    let width = |stone| measure_model_width(&planes(stone)).expect("measurable width");
    assert_ne!(width(&design).to_bits(), width(&candidate).to_bits());
    let actual = measure(&inputs, original, &Ok(shifted), &|| false).expect("not stopped");
    assert_eq!(actual, expected(&design, &candidate, &choice));

    let wrong_current = sized(&candidate, &design.material);
    assert_ne!(
        tone_bits(&design, &sized(&design, &design.material)),
        tone_bits(&design, &wrong_current)
    );
    let stale = sized(&design, &choice);
    let correct = sized(&candidate, &choice);
    assert_eq!(
        correct.absorption_path_scale.to_bits(),
        f64_to_f32(11.0 / width(&candidate)).to_bits()
    );
    assert_ne!(
        stale.absorption_path_scale.to_bits(),
        correct.absorption_path_scale.to_bits()
    );
    assert_ne!(
        tone_bits(&candidate, &correct),
        tone_bits(&candidate, &stale)
    );
    assert_ne!(
        tone_bits(&design, &sized(&design, &choice)),
        tone_bits(&design, &correct)
    );
}

#[test]
fn a_stale_candidate_cannot_supply_a_column_even_if_it_solved() {
    let (design, choice) = absorbing_stones();
    let plan = plan_for(&design, &resolved(&choice), CrownShift::default(), &[]);
    let original = analyze(&design, true).expect("original closes");
    let mut stale = original.clone();
    stale.planes[0].1 += 0.125;
    let candidate = Ok(stale);
    let inputs = CheckInputs {
        design: &design,
        plan: &plan,
        current_gem: Some(&resolved(&design.material)),
        girdle: None,
        metrics: MetricsRequest::Measure,
    };
    let (actual, count) =
        count_columns(|| measure(&inputs, &original, &candidate, &|| false).expect("not stopped"));
    assert_eq!(count, 2);
    let mut wanted = expected(&design, &design, &choice);
    wanted.retargeted_in_target = None;
    assert_eq!(actual, wanted);
    let skip = CheckInputs {
        metrics: MetricsRequest::Skip,
        ..inputs
    };
    assert_eq!(
        count_columns(|| measure(&skip, &original, &candidate, &|| false).expect("not stopped")),
        (RetargetMetrics::default(), 0)
    );
}

#[test]
fn a_template_index_never_supplies_an_optical_material() {
    let mut design = brilliant();
    design.material = MaterialSelection::none();
    let index = PlanTarget::template_index(1.7681).expect("usable schedule index");
    let plan =
        shift_for_target(&design, 2.42, index, CrownShift::default()).expect("valid source index");
    assert!(plan.target.material().is_none());
    for metrics in [MetricsRequest::Skip, MetricsRequest::Measure] {
        let (check, count) = count_columns(|| {
            check_retarget(&CheckInputs {
                design: &design,
                plan: &plan,
                current_gem: None,
                girdle: None,
                metrics,
            })
        });
        assert!(check.candidate.is_some());
        assert_eq!(check.metrics, RetargetMetrics::default());
        assert_eq!(count, 0);
    }
}
