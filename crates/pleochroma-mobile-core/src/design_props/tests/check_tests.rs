use super::*;

// --- checks ------------------------------------------------------------------------------

#[test]
fn a_solved_template_has_a_verdict_and_proportions() {
    let session = template_session(0);
    let solved = session.design.solve().expect("the template solves");
    let (view, _) = compute_view(&session.design, &solved);
    assert!(view.ready);
    assert_ne!(view.verdict_text.len(), 0);
    assert!((0..=2).contains(&view.verdict_level));
    let table = view
        .proportions
        .iter()
        .find(|row| row.label == "Table")
        .expect("a table row");
    assert!(table.value.ends_with('%'), "{}", table.value);
    assert!(view.proportions.len() >= 8);
    assert_ne!(view.preform.shape_label.len(), 0);
    assert!(view.preform.editable);
}

#[test]
fn a_design_without_tiers_has_nothing_to_check() {
    let session = EditorSession::fresh();
    let solved = session.design.solve().expect("an empty design solves");
    let (view, _) = compute_view(&session.design, &solved);
    assert_eq!(view.proportions.len(), 0);
    assert_eq!(view.verdict_level, 0);
    assert!(
        view.verdict_text.contains("Nothing to check"),
        "{}",
        view.verdict_text
    );
    assert_eq!(view.warnings.len(), 0);
}

#[test]
fn a_girdle_diameter_gives_a_weight_estimate() {
    let mut state = state();
    state.session = template_session(0);
    set_stone_width(&mut state, "6.5").expect("a width");
    let solved = state.session.design.solve().expect("the template solves");
    let (view, _) = compute_view(&state.session.design, &solved);
    let carat = view
        .carat
        .expect("a weight needs a width and a specific gravity");
    assert!(carat.ends_with("(est.)"), "{carat}");
    assert!(
        view.yield_lines
            .iter()
            .any(|line| line.starts_with("Weight"))
    );
    assert_eq!(view.preform.girdle_mm, "6.5");
    assert!(
        view.preform.half_width_mm.contains("mm"),
        "{}",
        view.preform.half_width_mm
    );
}

#[test]
fn without_a_matching_solve_the_checks_say_so() {
    let mut state = state();
    state.session = template_session(0);
    let view = checks(&state);
    assert!(!view.ready);
    assert_ne!(view.note.len(), 0);
    assert_eq!(view.warnings.len(), 0);
    assert!(
        view.preform.editable,
        "the preform fields work without a solve"
    );
    assert_eq!(
        view.preform.half_width,
        trimmed(state.session.design.preform.half_width, 4)
    );
}

#[test]
fn preform_edits_round_trip_through_undo() {
    let mut state = state();
    state.session = template_session(0);
    let before = state.session.design.preform.clone();

    assert_eq!(
        set_preform_field(&mut state, PreformField::HalfWidth, "1.25"),
        Ok(true)
    );
    assert!((state.session.design.preform.half_width - 1.25).abs() < 1e-12);
    assert_eq!(
        set_preform_field(&mut state, PreformField::HalfWidth, "1.25"),
        Ok(false)
    );
    assert_eq!(
        set_preform_field(&mut state, PreformField::LengthOverWidth, "1.5"),
        Ok(true)
    );
    assert_eq!(
        set_preform_field(&mut state, PreformField::Depth, "2+0.5"),
        Ok(true)
    );
    assert!((state.session.design.preform.depth - 2.5).abs() < 1e-12);

    assert!(set_preform_field(&mut state, PreformField::Depth, "-1").is_err());
    assert!(set_preform_field(&mut state, PreformField::Depth, "").is_err());
    assert!(set_preform_field(&mut state, PreformField::HalfWidth, "abc").is_err());

    undo_all(&mut state);
    assert_eq!(state.session.design.preform, before);
}

#[test]
fn the_girdle_and_gravity_fields_may_be_cleared() {
    let mut state = state();
    state.session = template_session(0);
    assert_eq!(
        set_preform_field(&mut state, PreformField::GirdleMm, "7"),
        Ok(true)
    );
    assert_eq!(state.session.design.girdle_diameter_mm, Some(7.0));
    assert_eq!(
        set_preform_field(&mut state, PreformField::SpecificGravity, "3.5"),
        Ok(true)
    );
    assert_eq!(
        state.session.design.material.specific_gravity_override,
        Some(3.5)
    );
    assert!(set_preform_field(&mut state, PreformField::SpecificGravity, "-2").is_err());
    assert_eq!(
        set_preform_field(&mut state, PreformField::SpecificGravity, ""),
        Ok(true)
    );
    assert_eq!(
        state.session.design.material.specific_gravity_override,
        None
    );
    assert_eq!(
        set_preform_field(&mut state, PreformField::GirdleMm, ""),
        Ok(true)
    );
    assert_eq!(state.session.design.girdle_diameter_mm, None);
}

#[test]
fn preform_fields_have_stable_ids() {
    assert_eq!(
        PreformField::from_id("half-width"),
        Some(PreformField::HalfWidth)
    );
    assert_eq!(
        PreformField::from_id("length-width"),
        Some(PreformField::LengthOverWidth)
    );
    assert_eq!(PreformField::from_id("depth"), Some(PreformField::Depth));
    assert_eq!(
        PreformField::from_id("girdle-mm"),
        Some(PreformField::GirdleMm)
    );
    assert_eq!(
        PreformField::from_id("sg"),
        Some(PreformField::SpecificGravity)
    );
    assert_eq!(PreformField::from_id("nope"), None);
}

/// The first template whose checks offer a fix, with a state holding it.
fn state_with_a_fix() -> Option<(AppState, FixRequest)> {
    (0..TEMPLATES.len()).find_map(|index| {
        let mut state = state();
        state.session = template_session(index);
        let solved = state.session.design.solve().ok()?;
        let request = first_fix_request(&state.session.design, &solved)?;
        Some((state, request))
    })
}

#[test]
fn a_fix_plans_and_applies_as_one_undoable_step() {
    let Some((mut state, request)) = state_with_a_fix() else {
        // No template needs a fix, so there is no plan to check.
        return;
    };
    let before = state.session.design.tiers.clone();
    let Ok(planned) = request.plan() else {
        // The planner may decline a finding it cannot fix safely.
        return;
    };
    let applied = apply_planned_fix(&mut state, planned).expect("the plan fits its design");
    assert_ne!(applied.message.len(), 0);
    assert_ne!(state.session.design.tiers, before);
    assert!(state.session.undo().expect("undo replays").is_some());
    assert_eq!(state.session.design.tiers, before);
}

#[test]
fn a_plan_for_a_design_that_moved_on_is_refused() {
    let Some((mut state, request)) = state_with_a_fix() else {
        return;
    };
    let Ok(planned) = request.plan() else {
        return;
    };
    state.session.design.tiers.pop();
    let error = apply_planned_fix(&mut state, planned).expect_err("the design changed");
    assert!(error.contains("changed"), "{error}");
}

#[test]
fn a_fix_needs_a_current_solve() {
    let state = state();
    let error = fix_request(&state, 0).expect_err("nothing is solved");
    assert!(error.contains("Solve"), "{error}");
}

/// Pentalume, the cut-core girdle-level fixture: its P2, G2 and C2 snap to meet points, and the
/// new depths cut P3 and C3 away.
const PENTALUME: &str =
    include_str!("../../../../pleochroma-cut-core/src/design/girdle_level/pentalume.asc");

#[test]
fn the_snap_is_planned_first_and_asks_what_it_cuts_away_before_it_is_applied() {
    let mut design = design_from_asc_text("pentalume.asc", PENTALUME, None)
        .expect("the fixture parses")
        .design;
    design.girdle_diameter_mm = Some(10.0);
    let mut state = state();
    state.session = EditorSession::with_history(design, History::new());
    let solved = state.session.design.solve().expect("every tier is pinned");
    let (request, row) = fix_request_for(&state.session.design, &solved, &FixAction::SnapToMeets)
        .expect("Pentalume has tiers within the snap's reach");
    // The row asks nothing: the question comes with the plan.
    assert_eq!(row.fix_label.as_deref(), Some("Snap to Meets"));
    assert_eq!(row.confirm, None);

    let before = state.session.design.tiers.clone();
    let planned = request.plan().expect("the snap plans");
    let question = planned
        .question()
        .expect("the snap asks before it is applied");
    assert_eq!(question.title, "Move Depths to Meet Points?");
    assert_eq!(question.confirm, "Move");
    assert!(
        question.body.starts_with("Move the depth of "),
        "{}",
        question.body
    );
    assert!(
        question
            .body
            .ends_with("It cuts away P3 (all 10 facets) and C3 (all 10 facets)."),
        "{}",
        question.body
    );
    // Planning changed nothing; applying it, once the user agreed, is one undo step.
    assert_eq!(state.session.design.tiers, before);
    let applied = apply_planned_fix(&mut state, planned).expect("the plan fits its design");
    assert!(
        applied.message.starts_with("Moved the depth of P2"),
        "{}",
        applied.message
    );
    assert_ne!(state.session.design.tiers, before);
    assert!(state.session.undo().expect("undo replays").is_some());
    assert_eq!(state.session.design.tiers, before);
}
