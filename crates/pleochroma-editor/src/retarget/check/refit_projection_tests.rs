//! Numeric target resolution before projection and flat-facet repair after a failed projection.
use super::{attempts::refit_attempt, *};
use crate::retarget::validity::analyze;
use pleochroma::render_setup::anchor_width;
use pleochroma_cut_core::{AlignedMasts, ConstraintTier, PreformSpec, ScheduleMeta};

fn swallowed_culet() -> (Design, StoneAnalysis, Attempt, usize) {
    let live = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let original = analyze(&live, true).expect("original geometry and meet network");
    let culet = live
        .tiers
        .iter()
        .position(|tier| tier.name == "Culet")
        .unwrap();
    assert!(original.flats.iter().any(|flat| flat.tier_index == culet));
    let mut design = live.clone();
    // The same intermediate state as a pavilion apex moving above the old culet:
    // the stone still closes, but this flat no longer reaches its boundary.
    design.tiers[culet].constraint = MeetConstraint::ScaleReference(1.2);
    let raw = analyze(&design, false).expect("proposal is closed despite its missing culet");
    assert!(raw.flats.iter().all(|flat| flat.tier_index != culet));
    let violation = original
        .preservation
        .as_ref()
        .unwrap()
        .validate(
            &design,
            pleochroma_cut_core::meet_preservation::PreservationPolicy::RETARGET,
        )
        .expect_err("a vanished original flat must be refused");
    let reason = InvalidReason::ProjectionFailed(violation);
    let base = Attempt {
        anchors: super::super::anchors::mast_differences(&live, &design),
        requested: design.clone(),
        design,
        strategy: RetargetStrategy::Anchored,
        analysis: Err(reason.clone()),
        reasons: vec![reason],
        girdle_step: None,
        meets_kept: true,
    };
    (live, original, base, culet)
}

#[test]
fn a_nonzero_depth_seed_must_reproduce_the_original_solve_before_projection() {
    use crate::{retarget::test_fixtures::brilliant_at, test_support::PAVILION_MAIN};

    let mut live = brilliant_at(1.72);
    let main = PAVILION_MAIN;
    let id = live.tier_ids[main];
    // Opposite girdle faces are two model units apart, to the single precision the facet
    // planes are built in. Keep an older nonzero
    // search seed distinct from the physical mast the depth should resolve to.
    live.girdle_diameter_mm = Some(6.5);
    live.tiers[main].constraint = MeetConstraint::ScaleReference(0.70);
    let target = TierTarget::DepthMm(0.67 * 6.5 / 2.0);
    live.tier_targets.insert(id, target);
    let original = analyze(&live, true).expect("the depth-targeted brilliant solves and closes");
    let mast = original.solved[main].mast;
    // A depth of `mm` millimeters is the mast `mm * width / girdle_mm`: here 0.67 times half
    // the measured width.
    let solved = AlignedMasts::try_new(&live, &original.solved).expect("one mast per tier");
    let width = anchor_width(&live.planes_from_aligned(&solved)).expect("a closed stone");
    assert!(
        (width - 2.0).abs() < 4.0 * f64::from(f32::EPSILON),
        "measured width {width}"
    );
    assert!(
        (mast - 0.67 * width / 2.0).abs() < 1e-9,
        "resolved mast {mast}"
    );

    // One representable step gives the main angle freedom without splitting a meet.
    let turn = live.tiers[main].angle_deg.next_down();
    let mut proposed = live.clone();
    proposed.tiers[main].angle_deg = turn;
    let project = |analysis: &StoneAnalysis| {
        let options = retarget_projection_options(&live, analysis, &proposed, &[(main, turn)]);
        assert!(options.may_vary(&live, main));
        assert!(!options.anchor_hinges.contains_key(&main));
        project_retarget(
            &live,
            analysis,
            &proposed,
            &options,
            &SolveControl::default(),
        )
    };
    let mut changed = original.clone();
    changed.solved[main].mast = mast.next_up();
    let projected = project(&original).expect("the same solved depths permit projection");
    assert_eq!(projected.tiers[main].angle_deg.to_bits(), turn.to_bits());
    assert_eq!(
        projected.tiers[main].constraint,
        live.tiers[main].constraint
    );
    assert_eq!(projected.tier_targets.get(&id), Some(&target));

    // Only the saved solve differs. A missing guard would return the same candidate.
    let error = project(&changed).expect_err("the saved mast differs by one ULP");
    assert!(
        matches!(
            &error,
            PreservationViolation::ProjectionFailed { stage, reason }
                if stage == "target resolution"
                && matches!(reason.as_ref(), PreservationViolation::TargetResolution(_))
        ),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "Meet-preserving projection stopped during target resolution. Candidate geometry check: \
         The saved target resolves to different depths. Re-enter the target and check again."
    );
}

#[test]
fn rejected_projection_can_refit_a_swallowed_culet() {
    let (live, original, base, culet) = swallowed_culet();
    let repaired = refit_attempt(&live, &original, &base, &[], &|| false)
        .expect("the failed first projection must not suppress the refit");
    assert!(repaired.reasons.is_empty(), "{:?}", repaired.reasons);
    assert!(
        repaired
            .analysis
            .as_ref()
            .unwrap()
            .flats
            .iter()
            .any(|flat| flat.tier_index == culet)
    );
    assert_eq!(
        repaired.design.tiers[culet].angle_deg.to_bits(),
        live.tiers[culet].angle_deg.to_bits()
    );
    original
        .preservation
        .as_ref()
        .unwrap()
        .validate(
            &repaired.design,
            pleochroma_cut_core::meet_preservation::PreservationPolicy::RETARGET,
        )
        .expect("repair must preserve the original network");
}

#[test]
fn geometry_only_refit_cannot_bypass_the_authoring_gate() {
    let (live, original, mut base, _) = swallowed_culet();
    base.design.tiers[0].name = "Unrelated authoring change".into();
    let repaired = refit_attempt(&live, &original, &base, &[], &|| false)
        .expect("geometry-only analysis still produces a refit proposal");
    assert!(repaired.analysis.is_err());
    assert!(
        !repaired.reasons.is_empty(),
        "the refit is not permission to apply"
    );
}
