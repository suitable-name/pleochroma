//! Apply and undo, the risk bands, what the legacy meet gate refuses and lets through, the
//! anchored-tier refusal, the exported `.asc` schedule and the catalogue index.

use super::*;
use crate::retarget::test_fixtures::selection_at;

// --- Apply then undo leaves the design byte-identical ---

/// The standard brilliant as a 1.72 stone with every tier pinned (like an imported design) and
/// its retarget to 1.7681 with a third of the shift on the crown. The case is valid by Shift
/// alone (`check::tests::the_owners_sapphire_case_keeps_the_table_on_the_crown_side`).
///
/// A pinned design cannot take an angle-only proposal -- see
/// `build_proposal_refuses_a_pinned_design_instead_of_detaching_its_meets` -- so Apply commits
/// the checked candidate, which carries the masts too.
fn checked_pinned_brilliant() -> (Design, check::RetargetCheck) {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.material = selection_at(1.72);
    let target = resolved(&selection_at(1.7681));
    let crown = CrownShift {
        fraction: 0.33,
        scale_by_ratio: false,
        follow_pavilion: false,
    };
    let plan = plan_for(&design, &target, crown, &[]);
    let result = check::check_retarget(&check::CheckInputs {
        girdle: None,
        design: &design,
        plan: &plan,
        current_gem: None,
        metrics: check::MetricsRequest::Measure,
    });
    (design, result)
}

#[test]
fn apply_then_undo_leaves_the_design_byte_identical() {
    let (mut design, result) = checked_pinned_brilliant();
    let original = design.clone();
    assert!(result.allows_apply(), "{}", result.validity.headline());

    let edit = result.validated_edit(&design).expect("preserved retarget");
    let mut history = History::new();
    history
        .apply(&mut design, edit)
        .expect("retarget must apply");
    assert_ne!(
        design, original,
        "apply must have actually changed something"
    );

    assert!(history.undo(&mut design).unwrap());
    assert_eq!(
        design, original,
        "undo must restore the design byte-identically"
    );
}

// --- Risk badges at boundaries ---

#[test]
fn risk_badges_match_the_windowing_risk_boundaries() {
    // Same index in and out (a no-op shift), so each tier's angle IS its own
    // margin over the critical angle, chosen exactly at each boundary.
    let n = 1.5;
    let crit = critical_angle_deg(n);
    let cases = [
        (crit - 1.0, Risk::Windows),
        (crit + 0.0, Risk::Marginal),
        (crit + 1.999, Risk::Marginal),
        (crit + 2.0, Risk::Safe),
    ];

    let tiers = cases
        .iter()
        .enumerate()
        .map(|(i, &(theta, _))| ConstraintTier {
            angle_deg: -theta,
            name: format!("P{i}"),
            indices: vec![],
            constraint: MeetConstraint::ScaleReference(1.0),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        })
        .collect();
    let design = Design {
        material: MaterialSelection {
            name: None,
            specific_gravity_override: None,
            refractive_index_override: Some(n),
            body_color_override: None,
            body_color_bands_override: None,
            absorption_path_scale_override: None,
            color_pattern_override: None,
            color_variant_override: None,
        },
        ..Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::default(),
            tiers,
        )
    };
    let target = target_at(n);

    // The fixture's tiers are bare planes that do not enclose a stone, so `build_proposal`
    // (which needs the stone's meet network) cannot take it; the risk bands are the plan's.
    let proposal = whole_change_rows(&design, &target, CrownShift::default(), &[]);
    assert_eq!(proposal.rows.len(), cases.len());
    for (row, &(_, expected_risk)) in proposal.rows.iter().zip(&cases) {
        assert_eq!(
            row.risk, expected_risk,
            "tier {}: margin {}",
            row.tier_index, row.margin_deg
        );
    }
}

// --- What the legacy gate refuses and lets through ---

fn pinned_diamond_brilliant() -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.material = MaterialSelection {
        name: Some("Diamond".to_string()),
        ..MaterialSelection::none()
    };
    design
}

#[test]
fn build_proposal_refuses_a_pinned_design_instead_of_detaching_its_meets() {
    // Every tier of the standard brilliant is pinned (like an imported design): turning the
    // facets and leaving their masts alone splits the meets they take part in, and the legacy
    // interface has no way to carry the masts that would keep them.
    let design = pinned_diamond_brilliant();
    let (scope, _) = retarget_scope(&design);
    assert_ne!(
        anchored_tiers_in(&design, &scope).expect("current scope"),
        Vec::new(),
        "this is the pinned case callers route to the checked path"
    );
    let result = build_proposal(
        &design,
        &quartz(),
        CrownShift::default(),
        RetargetMode::Shift,
        &[],
    );
    assert!(
        matches!(
            result,
            Err(RetargetError::Solve(DesignSolveError::Preservation(_)))
        ),
        "{result:?}"
    );
}

#[test]
fn build_proposal_returns_the_plans_rows_when_nothing_moves() {
    // The same material in and out: no angle changes, so the gate has nothing to refuse and the
    // proposal is exactly the plan's moving rows.
    let design = pinned_diamond_brilliant();
    let same = resolved(&design.material);
    let proposal = build_proposal(
        &design,
        &same,
        CrownShift::default(),
        RetargetMode::Shift,
        &[],
    )
    .expect("a retarget that changes nothing keeps every meet");
    assert_eq!(
        proposal,
        shift_for(&design, &same, CrownShift::default(), &[]).proposal()
    );
    assert_ne!(proposal.rows, Vec::new());
    for row in &proposal.rows {
        assert!(
            (row.new_angle - row.old_angle).abs() < 1e-9,
            "tier {}: {} became {}",
            row.tier_index,
            row.old_angle,
            row.new_angle
        );
    }
}

// --- The anchored-tier refusal ---

#[test]
fn optimize_mode_refuses_anchored_tiers_and_lists_them() {
    let Some(design) = rbc_445() else {
        return;
    };
    let target = quartz();
    let config = OptimizeConfig {
        max_evaluations: 4,
        ..OptimizeConfig::default()
    };

    let err = build_proposal(
        &design,
        &target,
        CrownShift::default(),
        RetargetMode::Optimize(config),
        &[],
    )
    .expect_err("RBC-445's bootstrapped anchors must trigger a refusal");

    match err {
        RetargetError::AnchoredTiers(tiers) => {
            let indices: Vec<usize> = tiers.iter().map(|&(i, _)| i).collect();
            // Index 0 (pavilion "1") and index 7 (crown "A") are each the first
            // tier of their own block -- what the bootstrap pins as that
            // block's sole `ScaleReference` anchor.
            assert_eq!(indices, vec![0, 7]);
        }
        other => panic!("expected AnchoredTiers, got {other:?}"),
    }
}

#[test]
fn the_legacy_optimizer_refuses_an_uncut_preform_without_scoring_it() {
    let design = crate::templates::gallery_design(0).expect("a closed preform");
    assert_eq!(design.tiers, [] as [ConstraintTier; 0]);
    // The preform alone has no authored facets and must not enter the optimizer.
    OPTIMIZER_CONFIG.set(None);
    let no_facets = build_proposal(
        &design,
        &quartz(),
        CrownShift::default(),
        RetargetMode::Optimize(OptimizeConfig::default()),
        &[],
    );
    let refusal = no_facets.expect_err("the preform has no authored facets");
    assert!(matches!(refusal, RetargetError::Optics(_)));
    assert_eq!(refusal.to_string(), "There are no facets to measure.");
    assert_eq!(OPTIMIZER_CONFIG.get(), None);
}

#[test]
fn optimize_mode_succeeds_when_nothing_in_scope_is_anchored() {
    // A design with only a Girdle tier: `scope` is empty, so the anchored
    // check passes vacuously and `optimize_design` runs against an empty free
    // set rather than refusing.
    let tiers = vec![ConstraintTier {
        angle_deg: 90.0,
        name: "Girdle".to_string(),
        indices: vec![0.0],
        constraint: MeetConstraint::ScaleReference(0.75),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }];
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::default(),
        tiers,
    );
    assert_eq!(retarget_scope(&design).0, [] as [usize; 0]);
    let blocks = classify_blocks(&design.meet_tier_inputs());
    assert_eq!(blocks, vec![Block::Girdle]);

    let target = quartz();
    let canonical = OptimizeConfig {
        max_evaluations: 4,
        seed: 39,
        weights: pleochroma_cut_core::ObjectivePreset::LowWindowing.weights(),
        lighting: pleochroma_cut_core::CANONICAL_LIGHTING_PRESET,
        ..OptimizeConfig::default()
    };
    let optimize = |lighting| {
        OPTIMIZER_CONFIG.set(None);
        let proposal = build_proposal(
            &design,
            &target,
            CrownShift::default(),
            RetargetMode::Optimize(OptimizeConfig {
                lighting,
                ..canonical
            }),
            &[],
        )
        .expect("no anchored tiers are in scope, so this must succeed");
        assert_eq!(OPTIMIZER_CONFIG.take(), Some(canonical));
        assert_eq!(proposal.rows, Vec::new());
        proposal
    };
    let rings = pleochroma::optics::LightingPreset::RingLights;
    assert_ne!(canonical.lighting, rings);
    assert_eq!(optimize(rings), optimize(canonical.lighting));
}

// --- Exported `.asc` schedule for a retargeted design ---

#[test]
fn the_exported_schedule_carries_the_applied_angles() {
    // The retarget is committed as the checked candidate (see `checked_pinned_brilliant`); the
    // formula for the PLAN's angles is pinned by
    // `the_whole_change_moves_every_true_pavilion_tier_by_the_change_of_the_critical_angle`.
    // What is pinned here is that the exported schedule carries the angles the applied design
    // has.
    let (mut design, result) = checked_pinned_brilliant();
    let original = design.clone();
    assert!(result.allows_apply(), "{}", result.validity.headline());
    let edit = result.validated_edit(&design).expect("preserved retarget");
    let mut history = History::new();
    history
        .apply(&mut design, edit)
        .expect("retarget must apply");

    let schedule = design
        .to_asc_schedule()
        .expect("retargeted design must still solve");
    let text = pleochroma_formats::asc::to_asc_string(&schedule)
        .expect("fixture tier names carry no whitespace, so the writer accepts them");

    let pavilions = true_pavilion_indices(&design);
    assert_ne!(pavilions, Vec::<usize>::new());
    for &index in &pavilions {
        assert!(
            (schedule.tiers[index].angle_deg - design.tiers[index].angle_deg).abs() < 1e-6,
            "tier {index}: exported angle {} != applied angle {}",
            schedule.tiers[index].angle_deg,
            design.tiers[index].angle_deg
        );
    }
    assert!(
        pavilions.iter().any(|&index| {
            (design.tiers[index].angle_deg - original.tiers[index].angle_deg).abs() > 1e-3
        }),
        "the retarget must have moved a pavilion tier"
    );
    // A real, non-empty `.asc` schedule: a header and one line per tier at least.
    assert!(text.lines().count() > design.tiers.len(), "{text}");
}

// --- build_proposal resolves a custom catalogue material's real RI instead
//     of the built-ins-only fallback ---

#[test]
fn build_proposal_uses_the_custom_materials_own_ri() {
    let Some(mut design) = rbc_445() else {
        return;
    };
    let my_garnet = GemMaterial::new_custom("My Garnet", 1.74, 0.024, 0.0, [0.0, 0.0, 0.0]);
    design.material = MaterialSelection {
        name: Some("My Garnet".to_string()),
        ..MaterialSelection::none()
    };
    let custom = vec![my_garnet];

    let target = quartz();
    let legacy = design.meta.refractive_index;
    let n_from_with_custom = f64::from(custom[0].dispersion.n_d());
    assert!((n_from_with_custom - 1.74).abs() < 1e-6);
    assert!((legacy - n_from_with_custom).abs() > 0.1);
    assert_eq!(
        build_plan(&design, &target, CrownShift::default(), &[]),
        Err(MaterialProblem::NotInCatalog("My Garnet".to_owned()))
    );

    // The plan of the public entry point takes the custom material's own index.
    let plan = build_shift_plan(&design, &target, CrownShift::default(), &custom)
        .expect("the custom material resolves");
    assert!(!plan.rows.is_empty(), "the plan lists the fixture's tiers");
    assert_eq!(plan.n_from, n_from_with_custom);
    assert!((plan.n_from - 1.74).abs() < 1e-6);

    // The legacy entry point resolves the same material: the meet gate refuses the pinned
    // RBC-445, or its rows are the plan's.
    match build_proposal(
        &design,
        &target,
        CrownShift::default(),
        RetargetMode::Shift,
        &custom,
    ) {
        Ok(proposal) => assert_eq!(proposal.rows, plan.proposal().rows),
        Err(RetargetError::Solve(DesignSolveError::Preservation(_))) => {}
        Err(other) => panic!("the custom material must resolve: {other:?}"),
    }

    // The angles come from 1.74, not the schedule's own index: on the standard brilliant the
    // Shift moves the pavilion main to the 1.544 critical angle plus two degrees. Hand-computed
    // outside the crate with Python `math`: degrees(asin(1 / 1.544)) + 2.0 = 42.36603855815447.
    let mut known = pinned_diamond_brilliant();
    known.material = MaterialSelection {
        name: Some("My Garnet".to_string()),
        ..MaterialSelection::none()
    };
    let typed = target_at(1.544);
    let known_plan = build_shift_plan(&known, &typed, CrownShift::fixed(), &custom)
        .expect("the custom material resolves");
    assert_eq!(known_plan.n_from, n_from_with_custom);
    let main = known_plan
        .rows
        .iter()
        .find(|row| row.name == "Pavilion Main")
        .expect("the pavilion main is listed");
    let expected = 42.366_038_558_154_f64;
    assert!(
        (main.new_angle.abs() - expected).abs() < 1e-9,
        "{}",
        main.new_angle
    );
}

// The only pavilion tier needs two degrees above Quartz's critical angle.
// With the catalogue's n_D ≈ 1.54421, -(asin(1 / 1.54421) in degrees + 2) ≈ -42.3594.
const QUARTZ_MAIN_DEG: f64 = -42.3594;

pub(super) fn pointed_brilliant_shift() -> (Design, RetargetPlan) {
    use crate::test_support::PAVILION_MAIN;
    use pleochroma_cut_core::TierTarget;

    // Drop the flat culet and the pinned lower girdle. Either pin would place the
    // pavilion block instead of letting the mains' center point set its depth.
    let mut tiers = ConstraintTier::standard_round_brilliant();
    tiers.truncate(PAVILION_MAIN + 1);
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        tiers,
    );
    design.material = selection_at(1.72);
    design.ensure_tier_ids();
    let id = design.tier_ids[PAVILION_MAIN];
    design.tiers[PAVILION_MAIN].constraint = MeetConstraint::ScaleReference(0.0);
    design.tier_targets.insert(id, TierTarget::CenterPoint);
    let plan = shift_for(&design, &quartz(), CrownShift::fixed(), &[]);
    (design, plan)
}

fn analyze_pointed_brilliant(design: &Design) -> validity::StoneAnalysis {
    use crate::test_support::PAVILION_MAIN;
    use pleochroma_cut_core::TierTarget;

    let main = &design.tiers[PAVILION_MAIN];
    assert_eq!(
        design.tier_target(PAVILION_MAIN),
        Some(TierTarget::CenterPoint)
    );
    assert_eq!(main.constraint, MeetConstraint::ScaleReference(0.0));
    let analysis = validity::analyze(design, true).expect("pointed brilliant solves and closes");
    // A placed main passes through the unit girdle circle at height zero.
    let mast = analysis.solved[PAVILION_MAIN].mast;
    assert!(mast > 0.0 && (mast - main.angle_deg.abs().to_radians().sin()).abs() < 1e-9);
    analysis
}

#[test]
fn the_anchored_center_point_seed_requests_the_quartz_turn() {
    use crate::test_support::PAVILION_MAIN;

    let (design, plan) = pointed_brilliant_shift();
    let original = analyze_pointed_brilliant(&design);
    let (seed, anchors) =
        anchors::anchored_candidate_for(&design, &plan.moving_angles(), &original)
            .expect("the targeted main can turn");
    let angle = seed.tiers[PAVILION_MAIN].angle_deg;
    assert!((angle - QUARTZ_MAIN_DEG).abs() < 0.001, "seed {angle}");
    assert_eq!(anchors, [] as [AnchorChange; 0]);
    assert!(seed.tier_ids_eq(&design));
    analyze_pointed_brilliant(&seed);
}

#[test]
fn the_projected_center_point_keeps_the_quartz_turn_through_apply_and_undo() {
    use crate::{session::EditorSession, test_support::PAVILION_MAIN};

    let (original, plan) = pointed_brilliant_shift();
    analyze_pointed_brilliant(&original);
    let result = check::check_retarget(&check::CheckInputs {
        design: &original,
        plan: &plan,
        girdle: None,
        current_gem: None,
        metrics: check::MetricsRequest::Skip,
    });
    let projected = result
        .candidate
        .as_ref()
        .expect("a checked Quartz candidate");
    let before = original.tiers[PAVILION_MAIN].angle_deg;
    let after = projected.tiers[PAVILION_MAIN].angle_deg;
    assert!(
        after < before && (after - QUARTZ_MAIN_DEG).abs() <= 0.5,
        "projection took the main from {before} to {after}, requested {QUARTZ_MAIN_DEG}"
    );
    // A refused projection can return its unprojected seed for the preview.
    assert!(result.allows_apply(), "{}", result.validity.headline());
    assert!(projected.tier_ids_eq(&original));
    assert_eq!(projected.tier_targets, original.tier_targets);
    assert!(
        result
            .anchors
            .iter()
            .all(|change| change.tier_index != PAVILION_MAIN)
    );
    analyze_pointed_brilliant(projected);

    let edit = result.validated_edit(&original).expect("preserved shift");
    let mut session = EditorSession::with_history(original.clone(), History::new());
    session.apply(edit).expect("the checked turn applies");
    assert_eq!(session.design, *projected);
    assert!(session.design.tier_ids_eq(&original));
    assert!(session.undo().expect("undo works").is_some());
    assert_eq!(session.design, original);
    assert!(session.design.tier_ids_eq(&original));
    assert!(!session.history.can_undo());
}

#[test]
fn a_shift_preserves_the_target_and_never_uses_its_placeholder_as_a_mast() {
    use crate::test_support::{LOWER_GIRDLE, with_target};
    use pleochroma_cut_core::{TierTarget, meet_preservation::PreservationViolation};

    let mut session = crate::test_support::brilliant_session();
    // Deliberately give the anchor helper a hinge from the formerly pinned tier.
    // Even with that hinge available, the new target rules out any mast edit.
    let original = validity::analyze(&session.design, true).expect("brilliant closes");
    assert!(original.hinges.contains_key(&LOWER_GIRDLE));
    with_target(&mut session, LOWER_GIRDLE, TierTarget::DepthMm(1.0));
    let design = &session.design;
    let angle = design.tiers[LOWER_GIRDLE].angle_deg - 1.0;
    let (shifted, anchors) =
        anchors::anchored_candidate_for(design, &[(LOWER_GIRDLE, angle)], &original)
            .expect("independent angle");
    assert_eq!(
        shifted.tiers[LOWER_GIRDLE].angle_deg.to_bits(),
        angle.to_bits()
    );
    assert_eq!(shifted.tier_targets, design.tier_targets);
    assert_eq!(
        shifted.tiers[LOWER_GIRDLE].constraint,
        MeetConstraint::ScaleReference(0.0)
    );
    assert_eq!(anchors, [] as [AnchorChange; 0]);
    let mut changed = shifted;
    changed.tiers[LOWER_GIRDLE].constraint = MeetConstraint::ScaleReference(0.8);
    assert_eq!(
        anchors::mast_differences(design, &changed),
        [] as [AnchorChange; 0]
    );
    let proposal = plan_for(design, &quartz(), CrownShift::default(), &[]).proposal();
    let bogus = AnchorChange {
        tier_index: LOWER_GIRDLE,
        old_mast: 0.0,
        new_mast: 0.8,
    };
    assert!(matches!(
        apply_with_anchors(design, &proposal, &[bogus]),
        Err(PreservationViolation::StaleCandidate)
    ));
}

#[test]
fn the_angle_only_search_refuses_masts_and_keeps_targets_out_of_the_free_rows() {
    use crate::test_support::{LOWER_GIRDLE, PAVILION_MAIN, brilliant_session, with_target};

    let mut session = brilliant_session();
    with_target(
        &mut session,
        PAVILION_MAIN,
        pleochroma_cut_core::TierTarget::DepthMm(1.0),
    );
    let design = &mut session.design;
    let scope = [PAVILION_MAIN, LOWER_GIRDLE];
    let (_, blocks) = retarget_scope(design);
    design.tiers[LOWER_GIRDLE].constraint = MeetConstraint::ScaleReference(0.0);
    let pinned = vec![(LOWER_GIRDLE, "Lower Girdle".to_string())];
    assert_eq!(anchored_tiers_in(design, &scope), Ok(pinned.clone()));
    assert_eq!(
        build_optimized_angles(design, &quartz(), &scope, &OptimizeConfig::default()),
        Err(RetargetError::AnchoredTiers(pinned))
    );
    let error = build_optimized_angles(
        design,
        &quartz(),
        &[PAVILION_MAIN],
        &OptimizeConfig::default(),
    )
    .expect_err("a target has no independent angle");
    assert_eq!(error, RetargetError::NoMovableTiers);
    assert_eq!(
        error.to_string(),
        "Optimize cannot vary any independent angle in this selection. Choose other tiers."
    );

    design.tiers[LOWER_GIRDLE].constraint = MeetConstraint::MeetExisting;
    let (options, free) = optimize_scope(design, &scope).expect("one free tier");
    assert_eq!(free, [LOWER_GIRDLE]);
    assert_eq!(free_tier_indices_with(design, &options), free);
    let rows = rows_from_outcome(design, design, &scope, &blocks, 1.54, &[]).expect("valid scope");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].tier_index, LOWER_GIRDLE);
}

#[test]
fn invalid_retarget_positions_are_reported_before_indexing() {
    let design = pinned_diamond_brilliant();
    let (_, blocks) = retarget_scope(&design);
    let missing = [2, usize::MAX];
    let error = RetargetError::InvalidScope(usize::MAX);
    assert_eq!(
        error.to_string(),
        "The tier selection no longer matches the design. Select the tiers again."
    );
    assert_eq!(anchored_tiers_in(&design, &missing), Err(error.clone()));
    assert_eq!(
        build_optimized_angles(&design, &quartz(), &missing, &OptimizeConfig::default()),
        Err(error.clone())
    );
    assert_eq!(
        seed_shift_design(&design, &missing, &blocks, 1.54, 1.60, CrownShift::fixed()).unwrap_err(),
        error
    );
    assert_eq!(
        rows_from_outcome(&design, &design, &missing, &blocks, 1.54, &[]),
        Err(error)
    );
    assert_eq!(
        seed_shift_design(&design, &[2], &[], 1.54, 1.60, CrownShift::fixed()).unwrap_err(),
        RetargetError::InvalidScope(2)
    );
    assert_eq!(
        rows_from_outcome(&design, &design, &[2], &[], 1.54, &[]),
        Err(RetargetError::InvalidScope(2))
    );
}

#[test]
fn retarget_scope_holds_only_flat_tier_positions_when_concave_tiers_exist() {
    let design = pleochroma_cut_core::Design::concave_fixture();
    let (scope, blocks) = retarget_scope(&design);
    assert_eq!(blocks.len(), design.tiers.len());
    assert!(scope.iter().all(|&i| i < design.tiers.len()));
    // The girdle (tier 0) is excluded; every other flat tier is in.
    assert_eq!(scope, vec![1, 2, 3, 4]);
}

#[test]
fn optimize_rows_leave_out_a_tier_that_follows_a_relation() {
    use crate::test_support::{LOWER_GIRDLE, brilliant_session};

    let mut design = brilliant_session().design;
    design.ensure_tier_ids();
    let upper = design
        .tiers
        .iter()
        .position(|tier| tier.name == "Upper Girdle")
        .expect("the brilliant has an upper girdle");
    design.tiers[upper].constraint = MeetConstraint::MeetExisting;
    design.tiers[LOWER_GIRDLE].constraint = MeetConstraint::MeetExisting;
    let relation = design
        .parse_relation("[Pavilion Main] + 1.5")
        .expect("the relation reads");
    let id = design.tier_ids[LOWER_GIRDLE];
    design.tier_relations.insert(id, relation);
    let scope = [upper, LOWER_GIRDLE];
    let (_, blocks) = retarget_scope(&design);
    let rows = rows_from_outcome(&design, &design, &scope, &blocks, 1.544, &[])
        .expect("both tiers in scope are free of anchors");
    assert!(
        rows.iter().any(|row| row.tier_index == upper),
        "the free tier is a row: {rows:?}"
    );
    assert!(
        rows.iter().all(|row| row.tier_index != LOWER_GIRDLE),
        "the follower is never a row: {rows:?}"
    );
}

#[test]
fn applying_through_the_session_makes_the_follower_follow_in_the_same_undo_step() {
    use crate::{
        retarget::{anchors::angle_differences, check::best_attempt, validity::analyze},
        session::EditorSession,
    };

    let (design, _, _) = brilliant_with_a_follower();
    let crown = CrownShift {
        fraction: 0.33,
        scale_by_ratio: false,
        follow_pavilion: false,
    };
    let plan = plan_for(&design, &target_at(1.7681), crown, &[]);
    let original = analyze(&design, true).expect("the design solves and closes");
    let attempt = best_attempt(&design, &plan.moving_angles(), &original, None, &|| false)
        .expect("the relation can be followed")
        .expect("not stopped");

    let mut session = EditorSession::with_history(design.clone(), History::new());
    // The projection may turn a moving tier by a little more or less than the plan asked for,
    // so what is applied is the state that was validated: the attempt's own angles and masts,
    // never the plan's angles combined with the attempt's masts.
    let proposal = plan
        .with_angles(&design, &angle_differences(&design, &attempt.design))
        .proposal();
    let edit =
        apply_with_anchors(&design, &proposal, &attempt.anchors).expect("preserved retarget");
    // The checked edit carries the follower's settled angle. The conversion leaves that angle
    // to the session's relation fold, so the edit does not read as a direct change of a driven
    // tier.
    let edit = crate::session::edits_for_relation_session(&design, edit);
    session.apply(edit).expect("the retarget applies");
    assert_eq!(session.design.tiers, attempt.design.tiers);

    assert!(session.undo().expect("undo works").is_some());
    assert_eq!(session.design, design);
    assert!(!session.history.can_undo(), "one undo step");
}
