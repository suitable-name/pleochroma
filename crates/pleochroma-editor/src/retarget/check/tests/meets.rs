//! A retarget keeps a meet-point design meet-point ([`crate::retarget::keep_meets`]): every tier
//! that met a point of the stone cut so far still meets one after the check's candidate is
//! applied, and the round brilliant template's pin-prick culet stays a facet.

use super::*;
use crate::retarget::{
    anchors::anchored_candidate_for,
    keep_meets::{keep_meets, meets_kept},
    plan::{build_plan_from, build_shift_plan_from, source_index},
    refit::refit_flats,
    test_fixtures::selection_at,
    validity::{FlatRing, RetargetStrategy, analyze},
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolveControl};
use pleochroma_cut_core::{CutMeet, templates::TEMPLATES};
use pleochroma_vault::test_designs::{self, TestDesign};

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

/// `design` with the `plan` checked by the Retarget check (the default crown policy) and its
/// Apply edit applied through the history.
fn checked_and_applied(design: &Design, plan: &RetargetPlan) -> Design {
    let result = check_retarget(&CheckInputs {
        girdle: None,
        design,
        plan,
        current_gem: None,
        metrics: MetricsRequest::Measure,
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

/// `design`, designed for index `n_from`, retargeted to `target` by the whole critical-angle
/// change with the default crown policy, and its Apply edit applied through the history.
fn retargeted(design: &Design, n_from: f64, target: &StoneMaterial) -> Design {
    let plan = build_plan_from(design, n_from, target, CrownShift::default()).unwrap();
    checked_and_applied(design, &plan)
}

/// [`retargeted`] with the Shift plan: the part of the critical-angle change the Shift makes,
/// as a template's adaptation runs it.
fn shift_adapted(design: &Design, n_from: f64, target: &StoneMaterial) -> Design {
    let plan = build_shift_plan_from(design, n_from, target, CrownShift::default()).unwrap();
    checked_and_applied(design, &plan)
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
    design.material = selection_at(1.76);
    let meeting = meeting_tiers(&design);
    assert_eq!(meeting, [2, 3, 4, 6, 7, 8]);
    let solved = design.solve().expect("pinned");
    let targets = design.meet_targets(&solved).expect("the stone closes");

    let mut there = retargeted(&design, 1.76, &resolved(&selection_at(2.16)));
    let now = meeting_tiers(&there);
    assert!(
        meeting.iter().all(|tier| now.contains(tier)),
        "at 2.16 the tiers {meeting:?} met, now {now:?}"
    );
    assert!(meets_kept(&there, &targets));

    there.material = selection_at(2.16);
    let back = retargeted(&there, 2.16, &resolved(&selection_at(1.76)));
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

    let adapted = shift_adapted(
        &design,
        spec.design_ri,
        &resolved(&selection_named("Quartz")),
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

/// The meet-point round brilliant template, as a design of its own material.
fn round_brilliant_template() -> Design {
    let spec = &TEMPLATES[0];
    let mut design = Design::new(spec.preform.clone(), spec.schedule_meta(), spec.tiers());
    design.material = spec.default_material_selection();
    design
}

/// `design` with its pavilion main turned to -45 degrees, its masts left where they are.
fn with_pavilion_main_moved(design: &Design) -> Design {
    let mut changed = design.clone();
    let main = changed
        .tiers
        .iter()
        .position(|tier| tier.name == "Pavilion Main")
        .expect("the template has a pavilion main");
    changed.tiers[main].angle_deg = -45.0;
    changed
}

/// A template whose re-anchored stone the gate refuses says the meets were not kept: the
/// original claims far more live facets than any candidate has, so the gate refuses the
/// re-anchored stone and the changed stone is kept as it came, with its culet off its point.
#[test]
fn a_refused_reanchor_reports_the_meets_not_kept() {
    let design = round_brilliant_template();
    let mut original = analyze(&design, true).expect("the template solves and closes");
    assert!(
        !original.meet_targets.is_empty(),
        "the template is meet-point"
    );
    let alive = original
        .facets
        .tiers
        .iter()
        .position(|facets| facets.alive > 0)
        .expect("a tier is alive");
    original.facets.tiers[alive].total = 999;
    original.facets.tiers[alive].alive = 999;
    let changed = with_pavilion_main_moved(&design);
    let settled = keep_meets(
        &design,
        &original,
        changed.clone(),
        &SolveControl::default(),
    )
    .expect("the repair completes");
    assert!(
        settled.analysis.is_ok(),
        "the changed stone solves and closes: {:?}",
        settled.analysis.as_ref().err()
    );
    assert!(
        !settled.reasons.is_empty(),
        "the gate refuses the re-anchored stone"
    );
    assert_eq!(
        settled.design, changed,
        "the changed stone is kept as it came"
    );
    assert!(!settled.kept, "a tier no longer meets its point");
    assert_eq!(
        settled.kept,
        meets_kept(&settled.design, &original.meet_targets)
    );
}

/// A re-anchor that skips every target because each would put its tier at a non-positive
/// offset moves nothing and is not reported as kept: a tier is off its point.
#[test]
fn a_skipped_reanchor_target_is_not_reported_kept() {
    let design = round_brilliant_template();
    let mut original = analyze(&design, true).expect("the template solves and closes");
    assert!(
        !original.meet_targets.is_empty(),
        "the template is meet-point"
    );
    for target in &mut original.meet_targets {
        target.miss = -1.0e6;
    }
    let changed = with_pavilion_main_moved(&design);
    let targets = original.meet_targets.clone();
    let settled = keep_meets(
        &design,
        &original,
        changed.clone(),
        &SolveControl::default(),
    )
    .expect("the repair completes");
    assert!(
        settled.analysis.is_ok(),
        "the changed stone solves and closes: {:?}",
        settled.analysis.as_ref().err()
    );
    assert_eq!(settled.design, changed, "re-anchoring moved nothing");
    assert!(
        !meets_kept(&settled.design, &targets),
        "a tier is off its point"
    );
    assert_eq!(settled.kept, meets_kept(&settled.design, &targets));
    assert!(!settled.kept);
}

/// The Standard Round Brilliant template's culet meets the point of the pavilion mains, so
/// the refit leaves it alone: meets win, and the culet's size is whatever the meet gives.
#[test]
fn the_round_brilliants_culet_keeps_its_meet_point_and_is_not_refitted() {
    let design = crate::templates::gallery_design(1).expect("template 1 is a usable spec");
    let original = analyze(&design, true).expect("the template solves and closes");
    let culet = design
        .tiers
        .iter()
        .position(|tier| tier.name == "Culet")
        .expect("the template has a culet");
    assert!(
        original
            .meet_targets
            .iter()
            .any(|target| target.tier == culet),
        "the premise: the culet meets a point of the original"
    );
    let plan = plan_for(
        &design,
        &resolved(&selection_named("Sapphire")),
        CrownShift::fixed(),
        &[],
    );
    let (shifted, _) = anchored_candidate_for(&design, &plan.moving_angles(), &original)
        .expect("the relations hold");
    let candidate = analyze(&shifted, false).expect("the shifted stone closes");
    let area_of = |flats: &[FlatRing]| {
        flats
            .iter()
            .find(|flat| flat.tier_index == culet)
            .expect("the culet has a ring")
            .area
    };
    let change = (area_of(&candidate.flats) / area_of(&original.flats)).sqrt() - 1.0;
    assert!(
        change.abs() > 0.02,
        "the premise: the culet's linear size changed by {:.1} %",
        100.0 * change
    );
    let refits = refit_flats(&shifted, &candidate, &original, &|| false);
    assert!(
        refits.is_empty(),
        "the culet is left to its meet: {refits:?}"
    );
}

/// The Shift to quartz with a fixed crown puts the culet back on its meet point.
/// The dialog reports the changed pins without claiming a flat refit.
#[test]
fn a_retarget_that_keeps_the_culet_on_its_meet_reports_adjusted_pins() {
    let design = crate::templates::gallery_design(1).expect("template 1 is a usable spec");
    let original = analyze(&design, true).expect("the template solves and closes");
    let quartz = resolved(&selection_named("Quartz"));
    let n_from = source_index(&design, &[]).expect("Diamond has a catalog index");
    let plan = build_shift_plan_from(&design, n_from, &quartz, CrownShift::fixed()).unwrap();
    assert!(!plan.changes_nothing(), "the Shift moves the pavilion");
    let current = resolved(&design.material);
    let result = check_retarget(&CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: Some(&current),
        metrics: MetricsRequest::Measure,
    });
    assert!(result.allows_apply(), "{}", result.validity.headline());
    let candidate = result
        .candidate
        .as_ref()
        .expect("a valid check has a stone");
    assert!(
        meets_kept(candidate, &original.meet_targets),
        "every original meet is kept"
    );
    let mut tiers = design.tiers.iter().zip(&candidate.tiers);
    assert!(
        tiers
            .clone()
            .any(|(old, new)| old.angle_deg != new.angle_deg)
    );
    assert!(tiers.any(|(old, new)| matches!(
        (&old.constraint, &new.constraint),
        (MeetConstraint::ScaleReference(was), MeetConstraint::ScaleReference(now)) if was != now
    )));
    let caption = "The retarget adjusts pinned depths to follow the new geometry.";
    assert_eq!(result.validity.strategy, RetargetStrategy::Anchored);
    assert_eq!(result.validity.strategy.label(), caption);
    let view = crate::retarget::view::CheckView::from_check(&result);
    assert_eq!(view.strategy, caption);
}
