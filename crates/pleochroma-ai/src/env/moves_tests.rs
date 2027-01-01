use super::*;

#[test]
fn imported_designs_have_four_movable_tiers() {
    let design = Design::concave_fixture();
    let space = MoveSpace::measure(&design, true).expect("the fixture has movable tiers");
    assert_eq!(space.geometric_free(), &[1, 2, 3, 4]);
}

#[test]
fn pinned_imports_do_not_move_without_anchoring() {
    let design = Design::concave_fixture();
    assert!(matches!(
        MoveSpace::measure(&design, false),
        Err(EnvError::NoMovableTiers)
    ));
}

#[test]
fn a_small_feasible_action_moves_and_preserves_the_exact_meet_baseline() {
    let design = Design::concave_fixture();
    let space = MoveSpace::measure(&design, true).expect("movable");
    let mut deltas = vec![0.0; design.tiers.len()];
    deltas[2] = 0.05;
    let candidate = apply_action(&space, &design, &ContinuousTierAction::new(deltas), 0.1)
        .expect("small feasible tier move");
    assert_ne!(candidate, design, "the test must demonstrate useful motion");
    assert!((candidate.tiers[2].angle_deg - design.tiers[2].angle_deg).abs() > 1e-6);
    space
        .certify(&candidate)
        .expect("candidate preserves original meets");
    let mut second_delta = vec![0.0; candidate.tiers.len()];
    second_delta[2] = 0.05;
    let next = apply_action(
        &space,
        &candidate,
        &ContinuousTierAction::new(second_delta),
        0.1,
    )
    .expect("second step uses the same immutable baseline");
    assert_ne!(next, candidate, "the second feasible step should also move");
    space
        .certify(&next)
        .expect("both steps certify against the original baseline");
    let no_op = apply_action(
        &space,
        &next,
        &ContinuousTierAction::new(vec![0.0; next.tiers.len()]),
        0.1,
    )
    .expect("zero action");
    assert_eq!(no_op, next, "zero action must not reanchor masts");
}

#[test]
fn large_request_is_clamped_to_a_feasible_step_limit() {
    let design = Design::concave_fixture();
    let space = MoveSpace::measure(&design, true).expect("movable");
    let mut deltas = vec![0.0; design.tiers.len()];
    deltas[2] = 5.0;
    let candidate = apply_action(&space, &design, &ContinuousTierAction::new(deltas), 0.1)
        .expect("small clamped step is feasible");
    let moved = (candidate.tiers[2].angle_deg - design.tiers[2].angle_deg).abs();
    assert!(
        moved > 1e-6 && moved <= 0.1 + 1e-9,
        "projected displacement {moved}"
    );
}

#[test]
fn explicit_tier_scope_survives_measurement_and_projection() {
    let design = Design::concave_fixture();
    let only_tiers = BTreeSet::from([2]);
    let space = MoveSpace::measure_with(
        &design,
        true,
        Some(&only_tiers),
        PreservationPolicy::OPTIMIZE,
        &BTreeMap::new(),
        1.0,
    )
    .expect("scoped tier is movable");
    assert_eq!(space.geometric_free(), &[2]);
    let mut deltas = vec![0.0; design.tiers.len()];
    deltas[2] = 0.05;
    let candidate = apply_action(&space, &design, &ContinuousTierAction::new(deltas), 0.1)
        .expect("scoped move remains feasible");
    assert_ne!(candidate, design);
    space
        .certify(&candidate)
        .expect("preservation policy is retained");
}

#[test]
fn configured_bounds_clip_a_useful_step_without_exceeding_the_request() {
    let design = Design::concave_fixture();
    let angle = design.tiers[2].angle_deg;
    let bounds = BTreeMap::from([(2, (angle - 0.1, angle + 0.1))]);
    let space = MoveSpace::measure_with(
        &design,
        true,
        None,
        PreservationPolicy::OPTIMIZE,
        &bounds,
        0.5,
    )
    .expect("the current design is inside the request");
    let mut deltas = vec![0.0; design.tiers.len()];
    deltas[2] = 0.5;
    let candidate = apply_action(&space, &design, &ContinuousTierAction::new(deltas), 0.5)
        .expect("projection stays in configured bounds");
    assert!((angle..=angle + 0.1 + 1e-9).contains(&candidate.tiers[2].angle_deg));
    assert!(candidate.tiers[2].angle_deg > angle + 1e-6);
}

#[test]
fn wrong_length_and_non_finite_actions_are_rejected() {
    let design = Design::concave_fixture();
    let space = MoveSpace::measure(&design, true).expect("movable");
    let short = ContinuousTierAction::new(vec![0.1; design.tiers.len() - 1]);
    assert!(matches!(
        apply_action(&space, &design, &short, 0.75),
        Err(StepRejection::WrongActionLength { .. })
    ));
    let mut deltas = vec![0.0; design.tiers.len()];
    deltas[2] = f64::NAN;
    assert_eq!(
        apply_action(&space, &design, &ContinuousTierAction::new(deltas), 0.75).err(),
        Some(StepRejection::NonFiniteDelta)
    );
}

#[test]
fn a_tier_cannot_cross_the_girdle() {
    let design = Design::concave_fixture();
    let space = MoveSpace::measure(&design, true).expect("movable");
    // Tier 1 is the -42 degree pavilion; a huge step limit lets the delta reach zero.
    let mut deltas = vec![0.0; design.tiers.len()];
    deltas[1] = 100.0;
    assert_eq!(
        apply_action(&space, &design, &ContinuousTierAction::new(deltas), 100.0).err(),
        Some(StepRejection::UnsafeAngle)
    );
}
#[test]
fn step_endpoints_accept_the_exact_bounds_and_reject_adjacent_excess() {
    let bounds = super::step_bounds(45.0, 0.1);
    let lower = *bounds.start();
    let upper = *bounds.end();
    assert!(bounds.contains(&lower));
    assert!(bounds.contains(&upper));
    assert!(!bounds.contains(&lower.next_down()));
    assert!(!bounds.contains(&upper.next_up()));
    assert!(!bounds.contains(&f64::NAN));
}
