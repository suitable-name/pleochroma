//! Pins solve by magnitude, but a change must reproduce the authored sign.
use super::{mast_changes, octahedron, stretch};
use crate::{
    Design, History, MastChange, OptimizeOptions,
    design::{TierTarget, tier_hinge_points},
    meet_preservation::PreservationPolicy,
    optimize::{
        MaterializeError, materialize_preserved_changes, project_preserved_design,
        project_preserved_design_report,
    },
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolveControl};

fn with_table(mast: f64) -> (Design, usize) {
    let mut design = octahedron();
    let mut table = design.tiers[0].clone();
    table.name = "Table".into();
    table.angle_deg = 0.0;
    table.constraint = MeetConstraint::ScaleReference(mast);
    let index = design.tiers.len();
    design.tiers.push(table);
    design.ensure_tier_ids();
    (design, index)
}

#[test]
fn signed_table_depth_projects_and_applies_as_one_exact_edit() {
    let (mut positive, index) = with_table(0.40);
    let (mut negative, _) = with_table(-0.40);
    let original = negative.clone();
    let options = OptimizeOptions {
        vary_anchored: true,
        preservation_policy: PreservationPolicy::RETARGET,
        ..Default::default()
    };
    // A proposed magnitude is not itself an edit, even on the early feasible path.
    let unchanged = project_preserved_design(&negative, &positive, &options, None).unwrap();
    assert_eq!(unchanged, original);
    positive.tiers[index].constraint = MeetConstraint::ScaleReference(0.45);
    let projected = project_preserved_design(&negative, &positive, &options, None).unwrap();
    assert_eq!(
        projected.tiers[index].constraint,
        MeetConstraint::ScaleReference(-0.45)
    );
    assert_eq!(projected.planes().unwrap(), positive.planes().unwrap());

    let change = MastChange {
        index,
        from_mast: -0.40,
        to_mast: -0.45,
    };
    let (trial, edit, count) = materialize_preserved_changes(
        &negative,
        &[],
        &[change],
        None,
        PreservationPolicy::RETARGET,
    )
    .expect("a signed depth edit that preserves every meet");
    assert_eq!(count, 1);
    assert_eq!(trial, projected);
    let mut history = History::new();
    history.apply(&mut negative, edit).unwrap();
    assert_eq!(negative, projected);
    assert!(history.undo(&mut negative).unwrap());
    assert_eq!(negative, original);
    assert!(history.redo(&mut negative).unwrap());
    assert_eq!(negative, projected);
}

#[test]
fn corrected_depths_keep_the_source_sign_and_match_positive_geometry() {
    let positive = octahedron();
    let mut negative = positive.clone();
    for tier in &mut negative.tiers {
        tier.constraint = MeetConstraint::ScaleReference(-0.5);
    }
    let options = OptimizeOptions {
        vary_anchored: true,
        anchor_hinges: tier_hinge_points(&positive, &positive.solve().unwrap()),
        preservation_policy: PreservationPolicy::RETARGET,
        ..Default::default()
    };
    let mut proposal = stretch(&positive, 1.04);
    proposal.tiers[0].angle_deg += 0.2;
    let reference = project_preserved_design(&positive, &proposal, &options, None).unwrap();
    let report =
        project_preserved_design_report(&negative, &proposal, &options, &SolveControl::default());
    let corrected = report.result.unwrap();
    assert!(report.iterations > 0, "exercise the correction path");
    assert!(
        mast_changes(&proposal, &reference)
            .iter()
            .any(|change| { change.from_mast.to_bits() != change.to_mast.to_bits() }),
        "at least one proposed depth must move during correction"
    );
    for change in mast_changes(&reference, &corrected) {
        assert!(change.from_mast > 0.0);
        assert_eq!((-change.from_mast).to_bits(), change.to_mast.to_bits());
    }
    assert_eq!(corrected.planes().unwrap(), reference.planes().unwrap());
}

#[test]
fn signed_depths_do_not_bypass_edit_or_preservation_checks() {
    let (mut design, index) = with_table(-0.40);
    let check = |source: &Design, from_mast, to_mast| {
        let change = MastChange {
            index,
            from_mast,
            to_mast,
        };
        materialize_preserved_changes(source, &[], &[change], None, PreservationPolicy::RETARGET)
            .expect_err("invalid or stale pin")
    };
    for bad in [0.0, -0.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
        assert_eq!(check(&design, -0.40, bad).index(), Some(index));
        let (invalid, _) = with_table(bad);
        assert_eq!(check(&invalid, bad, -0.45).index(), Some(index));
    }
    assert_eq!(check(&design, -0.41, -0.45).index(), Some(index));
    assert_eq!(check(&design, 0.40, 0.45).index(), Some(index));
    assert_eq!(check(&design, -0.40, 0.45).index(), Some(index));
    let (positive, _) = with_table(0.40);
    assert_eq!(check(&positive, 0.40, -0.45).index(), Some(index));
    // This signed change passes preflight but removes the table from the stone.
    assert!(matches!(
        check(&design, -0.40, -2.0),
        MaterializeError::Preservation(_)
    ));
    let id = design.tier_id_at_or_synthetic(index);
    design.tier_targets.insert(id, TierTarget::DepthMm(2.0));
    assert_eq!(check(&design, -0.40, -0.45).index(), Some(index));
}
