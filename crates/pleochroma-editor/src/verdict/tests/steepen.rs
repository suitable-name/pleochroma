//! The Steepen fix: its refusals by tier kind, relation and stone gate, its hint, and the
//! proof that the girdle outline stays.

use super::{
    brilliant, brilliant_keeping,
    fixes::{apply, position_of, session_of},
};
use crate::{
    retarget::{
        anchors::anchored_candidate_for,
        validity::{analyze, judge},
    },
    verdict::{FixAction, gather, plan_fix, steep_target_deg},
};
use pleochroma_cut_core::{
    Edit,
    design::hinge::tier_hinge_points,
    is_horizontal_angle,
    meet_preservation::{MeetPreservationBaseline, PreservationPolicy},
    optics_hints::{MAX_RETARGET_ANGLE_DEG, SAFE_MARGIN_DEG},
};

/// The girdle outline is the contract: the steepened facet turns about its girdle corners,
/// the product's own gate accepts the result, and the measured band moves by at most half a
/// percentage point.
#[test]
fn steepening_a_pavilion_keeps_the_girdle_and_removes_the_windowing() {
    // A small, easy-to-reason-about stone: table, crown mains, girdle, pavilion mains, culet.
    let design = brilliant_keeping(&["Table", "Crown Main", "Girdle", "Pavilion Main", "Culet"]);
    let n_d = 1.5;
    let main = position_of(&design, "Pavilion Main");
    let solved = design.solve().expect("every tier is pinned");
    let inputs = gather(&design, Some(&solved), n_d, None);
    assert!(
        inputs.windowing.iter().any(|w| w.tier == main && w.fixable),
        "{:?}",
        inputs.windowing
    );

    let plan = plan_fix(&design, &FixAction::SteepenPavilion { tier: main }, n_d)
        .expect("a steeper main is valid here");
    let target = steep_target_deg(n_d);
    assert!(
        (target - 43.82).abs() < 1e-9,
        "critical 41.81 + 2, rounded up: {target}"
    );
    let Edit::Batch(steps) = &plan.edit else {
        panic!(
            "the angle and its re-anchored mast travel together: {:?}",
            plan.edit
        );
    };
    assert_eq!(
        steps[0],
        Edit::RetargetAngles {
            changes: vec![(main, -41.0, -target)]
        }
    );
    assert!(
        steps[1..]
            .iter()
            .all(|step| matches!(step, Edit::SetConstraint { .. })),
        "{steps:?}"
    );

    let mut session = session_of(design.clone());
    apply(&mut session, plan.edit);
    assert_eq!(session.history.len_undo(), 1, "one undo step");
    assert!((session.design.tiers[main].angle_deg + target).abs() < 1e-9);

    // The girdle outline is the contract: the facet turns about its girdle corners, so the
    // pivot has not moved, the fix passes the product's meet-preservation gate, and the
    // measured band (read at the ridge points, which move when the corners stay) changes by
    // no more than half a percentage point.
    let after_solved = session.design.solve().expect("still solves");
    let before_pivot = tier_hinge_points(&design, &solved)[&main];
    let after_pivot = tier_hinge_points(&session.design, &after_solved)[&main];
    assert!(
        (before_pivot - after_pivot).length() < 1e-6,
        "pivot moved from {before_pivot:?} to {after_pivot:?}"
    );
    let girdle_before = analyze(&design, false)
        .expect("closes")
        .girdle_percent
        .expect("a girdle");
    let girdle_after = analyze(&session.design, false)
        .expect("closes")
        .girdle_percent
        .expect("a girdle");
    // (a) The product's own gate accepts the fixed stone: the outline junctions stay.
    MeetPreservationBaseline::capture(&design)
        .expect("the original captures")
        .validate(&session.design, PreservationPolicy::OPTIMIZE)
        .expect("the steepened stone keeps the girdle outline and every meet");
    // (b) The measured band may move a little: the ridge points are not outline corners.
    assert!(
        (girdle_after - girdle_before).abs() <= 0.5,
        "girdle {girdle_before} % became {girdle_after} %"
    );

    // The verdict, recomputed from the new solve, no longer lists the facet.
    let after = gather(&session.design, Some(&after_solved), n_d, None);
    assert!(after.windowing.is_empty(), "{:?}", after.windowing);

    session.undo().expect("undoes");
    assert!((session.design.tiers[main].angle_deg + 41.0).abs() < 1e-12);
}

#[test]
fn steepening_refuses_when_the_safe_angle_cannot_be_reached() {
    let design = brilliant_keeping(&["Table", "Crown Main", "Girdle", "Pavilion Main", "Culet"]);
    let main = position_of(&design, "Pavilion Main");
    // At an index of 1.0005 the critical angle is above 88 degrees: critical + 2 is steeper
    // than the editor allows.
    let refusal = plan_fix(&design, &FixAction::SteepenPavilion { tier: main }, 1.0005)
        .expect_err("not reachable");
    assert!(refusal.contains("steeper than"), "{refusal}");
}

#[test]
fn steepening_refuses_a_flat_facet_a_safe_facet_and_a_stale_tier() {
    let design = brilliant();
    let table = position_of(&design, "Table");
    let lower_girdle = position_of(&design, "Lower Girdle");
    let flat = plan_fix(&design, &FixAction::SteepenPavilion { tier: table }, 1.5)
        .expect_err("a table has no angle");
    assert!(flat.contains("flat facet"), "{flat}");
    // 42.5 degrees is already past critical + 2 at index 1.54 (40.5 + 2).
    let safe = plan_fix(
        &design,
        &FixAction::SteepenPavilion { tier: lower_girdle },
        1.54,
    )
    .expect_err("already safe");
    assert!(safe.contains("already at"), "{safe}");
    assert!(plan_fix(&design, &FixAction::SteepenPavilion { tier: 99 }, 1.54).is_err());
    assert!(
        plan_fix(
            &design,
            &FixAction::SteepenPavilion { tier: lower_girdle },
            f64::NAN
        )
        .is_err()
    );
}

/// A crown tier never windows, so only a pavilion facet is steepened.
#[test]
fn steepening_refuses_a_crown_tier() {
    let design = brilliant();
    let crown = position_of(&design, "Crown Main");
    let refusal = plan_fix(&design, &FixAction::SteepenPavilion { tier: crown }, 1.5)
        .expect_err("a crown tier is below the target angle but is not steepened");
    assert_eq!(
        refusal,
        "Crown Main is not a pavilion tier. Only a pavilion facet is steepened to stop windowing."
    );
}

/// The hint names the margin from the app's own constant and speaks of the whole tier.
#[test]
fn the_steepen_hint_names_the_margin_and_the_tier() {
    let hint = FixAction::SteepenPavilion { tier: 0 }.hint();
    assert!(
        hint.contains(&format!("plus {SAFE_MARGIN_DEG:.0} degrees")),
        "{hint}"
    );
    assert!(hint.contains("this tier"), "{hint}");
    assert_eq!(
        hint,
        format!(
            "Raises this tier to the critical angle plus {SAFE_MARGIN_DEG:.0} degrees. It turns \
             about its girdle corners, so the girdle outline stays where it is."
        )
    );
}

/// A tier that follows a relation takes its angle from the relation, so steepening it is
/// refused and the cutter is sent to the relation.
#[test]
fn steepening_refuses_a_tier_that_follows_a_relation() {
    let design = brilliant_keeping(&["Table", "Crown Main", "Girdle", "Pavilion Main", "Culet"]);
    let main = position_of(&design, "Pavilion Main");
    let mut session = session_of(design);
    session
        .set_tier_relation(main, "[Crown Main] + 6")
        .expect("a valid relation");
    assert!(session.design.is_tier_driven(main));
    let refusal = plan_fix(
        &session.design,
        &FixAction::SteepenPavilion { tier: main },
        1.5,
    )
    .expect_err("a relation sets the angle");
    assert_eq!(
        refusal,
        "Pavilion Main follows a relation, so the relation sets its angle. Change the relation \
         instead."
    );
}

/// A steepening so steep that the gate refuses the stone it makes: the candidate the planner
/// builds raises a gate reason, and the refusal names the break.
#[test]
fn steepening_refuses_a_change_that_breaks_the_stone() {
    let design = brilliant();
    let original = analyze(&design, true).expect("the brilliant closes");
    let mut broken = None;
    'search: for tier in 0..design.tiers.len() {
        let angle = design.tiers[tier].angle_deg;
        if is_horizontal_angle(angle) || angle >= 0.0 {
            continue;
        }
        for n_d in [1.5_f64, 1.45, 1.4, 1.35, 1.3, 1.25, 1.2, 1.15, 1.1] {
            let target = steep_target_deg(n_d);
            if target > MAX_RETARGET_ANGLE_DEG || angle.abs() >= target {
                continue;
            }
            let new_angle = target.copysign(angle);
            let Ok((candidate, _)) =
                anchored_candidate_for(&design, &[(tier, new_angle)], &original)
            else {
                continue;
            };
            let analysis = analyze(&candidate, false);
            if !judge(&design, &original, &analysis).is_empty() {
                broken = Some((tier, n_d, target));
                break 'search;
            }
        }
    }
    let (tier, n_d, target) = broken.expect("some steepening breaks the brilliant");
    let names = crate::retarget::plan::tier_display_names(&design);
    let label = names.get(tier).cloned().unwrap_or_default();
    let refusal = plan_fix(&design, &FixAction::SteepenPavilion { tier }, n_d)
        .expect_err("the broken stone is refused");
    assert!(
        refusal.starts_with(&format!(
            "Steepening {label} to {target:.2}\u{b0} would break the stone: "
        )),
        "{refusal}"
    );
    assert!(
        refusal.ends_with("Change the pavilion by hand."),
        "{refusal}"
    );
}
