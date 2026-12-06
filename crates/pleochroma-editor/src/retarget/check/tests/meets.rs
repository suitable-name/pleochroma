//! A retarget keeps a meet-point design meet-point ([`crate::retarget::keep_meets`]): every tier
//! that met a point of the stone cut so far still meets one after the check's candidate is
//! applied, and the round brilliant template's pin-prick culet stays a facet.

use super::*;
use crate::retarget::{keep_meets::meets_kept, plan::build_plan_from, validity::analyze};
use pleochroma_cut_core::{CutMeet, ResolvedMaterial, templates::TEMPLATES};
use pleochroma_vault::test_designs::{self, TestDesign};

/// A material given by its refractive index alone.
fn index_material(n_d: f64) -> MaterialSelection {
    MaterialSelection {
        name: None,
        specific_gravity_override: None,
        refractive_index_override: Some(n_d),
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    }
}

/// The tiers of `design` that meet a point of the stone cut so far.
fn meeting_tiers(design: &Design) -> Vec<usize> {
    let solved = design.solve().expect("the design solves");
    let meets = design.cut_meets(&solved).expect("the stone closes");
    meets
        .tiers
        .iter()
        .enumerate()
        .filter(|(_, meet)| matches!(meet, CutMeet::Meets(_)))
        .map(|(tier, _)| tier)
        .collect()
}

/// `design`, designed for index `n_from`, retargeted to `target` by the check the Retarget
/// dialog runs (the default crown policy, as a template's adaptation uses), and its Apply edit
/// applied through the history.
fn retargeted(design: &Design, n_from: f64, target: &ResolvedMaterial) -> Design {
    let plan = build_plan_from(design, n_from, target, CrownShift::default());
    let result = check_retarget(&CheckInputs {
        girdle: None,
        design,
        plan: &plan,
        current_gem: None,
        lighting: LightingPreset::RingLights,
    });
    assert_eq!(
        result.validity.status,
        ValidityStatus::Valid,
        "{}",
        result.validity.headline()
    );
    let edit = result
        .validated_edit(design)
        .expect("the candidate validates");
    let mut retargeted = design.clone();
    History::new()
        .apply(&mut retargeted, edit)
        .expect("the retarget applies");
    assert_ne!(retargeted.tiers, design.tiers, "the angles moved");
    retargeted
}

/// Cam's Portuguese retargeted from 1.76 to 2.16 and back: after each step every tier that met
/// a point of the stone cut so far (tiers 3, 4, 5, b, c and t) still meets one.
///
/// PC 45.140, by Greg Ninedorf (2014), a true meet-point design ("This design works for R.I.
/// 1.76 - 2.16"), read from the design library ([`pleochroma_vault::test_designs`]); the test
/// is skipped without it.
#[test]
fn a_retarget_there_and_back_keeps_cams_portuguese_meeting() {
    let Some(text) = test_designs::asc(TestDesign::CamsPortuguese) else {
        return;
    };
    let mut design = crate::loading::design_from_asc_text("cams.asc", &text, None)
        .expect("the fixture parses")
        .design;
    design.material = index_material(1.76);
    let meeting = meeting_tiers(&design);
    assert_eq!(meeting, [2, 3, 4, 6, 7, 8]);
    let solved = design.solve().expect("pinned");
    let targets = design.meet_targets(&solved).expect("the stone closes");

    let mut there = retargeted(
        &design,
        1.76,
        &index_material(2.16).resolve(&BuiltinMaterials),
    );
    let now = meeting_tiers(&there);
    assert!(
        meeting.iter().all(|tier| now.contains(tier)),
        "at 2.16 the tiers {meeting:?} met, now {now:?}"
    );
    assert!(meets_kept(&there, &targets));

    there.material = index_material(2.16);
    let back = retargeted(
        &there,
        2.16,
        &index_material(1.76).resolve(&BuiltinMaterials),
    );
    let now = meeting_tiers(&back);
    assert!(
        meeting.iter().all(|tier| now.contains(tier)),
        "back at 1.76 the tiers {meeting:?} met, now {now:?}"
    );
}

/// The meet-point Standard Round Brilliant template, adapted from diamond to quartz as a template
/// created in quartz is: every tier that met still meets, and the culet, a pin-prick 5e-5 above
/// the mains' point, is still a facet of its own (it keeps its signed miss), not cut away.
#[test]
fn the_round_brilliant_template_adapted_to_quartz_keeps_its_meets_and_its_culet() {
    let spec = &TEMPLATES[0];
    let mut design = Design::new(spec.preform.clone(), spec.schedule_meta(), spec.tiers());
    design.material = spec.default_material_selection();
    assert_eq!(design.tiers[3].name, "Culet");
    let meeting = meeting_tiers(&design);
    assert!(meeting.contains(&3), "the culet meets the mains' point");

    let adapted = retargeted(
        &design,
        spec.design_ri,
        &selection("Quartz").resolve(&BuiltinMaterials),
    );
    let now = meeting_tiers(&adapted);
    assert!(
        meeting.iter().all(|tier| now.contains(tier)),
        "the tiers {meeting:?} met, now {now:?}"
    );
    let analysis = analyze(&adapted, false).expect("the adapted stone closes");
    assert!(
        analysis.facets.tiers[3].alive >= 1,
        "the culet was cut away: {:?}",
        analysis.facets.tiers[3]
    );
}
