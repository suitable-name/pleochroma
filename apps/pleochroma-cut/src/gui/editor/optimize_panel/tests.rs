use super::{range_edit::keep_range_text, results::gate_pick, *};
use crate::OptimizeRangeRow;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    AngleChange, ConstraintTier, Edit, MastChange, ObjectiveComponents, OptimizeCandidate,
    OptimizeOutcome, OptimizeResult, PreformSpec, ScheduleMeta,
    meet_preservation::{MeetPreservationBaseline, PreservationPolicy},
    native::RiRangeChoice,
    optimize::{OptimizationProvenance, authoring_identity},
};
use pleochroma_editor::{
    EditorSession, ResultBasis,
    optimize_view::{
        RunForm, Toggle, Toggles, candidate_outcome, optimize_availability, read_run_form,
    },
};
use slint::Model;
use std::{collections::BTreeSet, sync::Arc};

mod runs;
mod search_space;
mod texts;

/// A row of the range table with the limits "30" and "40".
fn range_row(tier_index: i32) -> OptimizeRangeRow {
    OptimizeRangeRow {
        tier_index,
        min_text: "30".into(),
        max_text: "40".into(),
        ..OptimizeRangeRow::default()
    }
}

/// The minimum and maximum texts of every row.
fn limits(rows: &ModelRc<OptimizeRangeRow>) -> Vec<(String, String)> {
    rows.iter()
        .map(|row| (row.min_text.to_string(), row.max_text.to_string()))
        .collect()
}

fn texts_of(min: &str, max: &str) -> (String, String) {
    (min.to_owned(), max.to_owned())
}

#[test]
fn the_range_table_keeps_a_typed_text_in_its_row() {
    let rows = ModelRc::new(VecModel::from(vec![range_row(0), range_row(2), range_row(5)]));
    let same = rows.clone();
    keep_range_text(&rows, 2, "4", "41,5 ");
    let expected = [
        texts_of("30", "40"),
        texts_of("4", "41,5 "),
        texts_of("30", "40"),
    ];
    assert_eq!(limits(&rows), expected);
    keep_range_text(&rows, 3, "1", "2");
    keep_range_text(&rows, -1, "1", "2");
    assert_eq!(limits(&rows), expected);
    assert!(rows == same, "the rows are changed in place");
}

/// The handler of the range table writes what it got into the row of the field.
#[test]
fn the_three_row_handlers_echo_what_was_typed() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        setup_optimize_panel(&ui, &state);
        let model = ui.global::<OptimizeModel>();
        model.set_range_rows(ModelRc::new(VecModel::from(vec![range_row(0), range_row(2)])));

        model.invoke_range_edited(2, "4".into(), "41,5 ".into());
        let expected = [texts_of("30", "40"), texts_of("4", "41,5 ")];
        assert_eq!(limits(&model.get_range_rows()), expected);
        model.invoke_range_edited(7, "1".into(), "2".into());
        model.invoke_range_edited(-1, "1".into(), "2".into());
        assert_eq!(limits(&model.get_range_rows()), expected);
    });
}

/// The draft of the tab's form with preset 0, budget 200 and 3 candidates.
fn draft(design: &Design, vary: bool, only: Option<&BTreeSet<usize>>) -> RunDraft {
    let form = RunForm {
        preset_index: 0,
        weight_windowing: "1.0",
        weight_extinction: "1.0",
        weight_tilt_brilliance: "1.0",
        yield_weight: 0.0,
        tone: 0.0,
        weight_lively: 0.0,
        toggles: Toggles::NONE.with(Toggle::VaryAnchored, vary),
        budget_text: "200",
        starts: 1,
        seed_text: "0",
        candidates: 3,
        ranges: &[],
    };
    read_run_form(design, &form, only).expect("the form reads")
}

fn components() -> ObjectiveComponents {
    ObjectiveComponents {
        windowing_pct: 10.0,
        extinction_pct: 10.0,
        tilt_brilliance_pct: 80.0,
    }
}

/// A closed bipyramid and its vertical stretch: angles AND masts move while
/// every original meet stays joined. Certify the geometry through the real gate.
pub(in crate::gui::editor) fn fixture() -> (EditorSession, Design, OptimizeCandidate) {
    let tiers = [45.0, -45.0]
        .into_iter()
        .enumerate()
        .map(|(index, angle_deg)| ConstraintTier {
            angle_deg,
            name: format!("Tier {index}"),
            indices: vec![0.0, 24.0, 48.0, 72.0],
            constraint: MeetConstraint::ScaleReference(0.5),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        })
        .collect();
    let mut session = EditorSession::fresh();
    let meta = ScheduleMeta {
        symmetry_order: 4,
        ..ScheduleMeta::standard_round_brilliant()
    };
    session.design = Design::new(PreformSpec::block(4.0, 4.0, 4.0), meta, tiers);
    session.design.ensure_tier_ids();
    let original = &session.design;
    let mut accepted = original.clone();
    for tier in &mut accepted.tiers {
        let theta = tier.angle_deg.abs().to_radians();
        let length = theta.sin().hypot(theta.cos() / 1.03);
        tier.angle_deg = (theta.tan() * 1.03)
            .atan()
            .to_degrees()
            .copysign(tier.angle_deg);
        if let MeetConstraint::ScaleReference(mast) = &mut tier.constraint {
            *mast /= length;
        }
    }
    let baseline = Arc::new(MeetPreservationBaseline::capture(original).expect("closed baseline"));
    let facts = baseline
        .validate(&accepted, PreservationPolicy::OPTIMIZE)
        .expect("an affine stretch preserves the original meets");
    let changes = original
        .tiers
        .iter()
        .zip(&accepted.tiers)
        .enumerate()
        .map(|(index, (before, after))| AngleChange {
            index,
            from_deg: before.angle_deg,
            to_deg: after.angle_deg,
        })
        .collect();
    let mast_changes: Vec<_> = original
        .tiers
        .iter()
        .zip(&accepted.tiers)
        .enumerate()
        .map(|(index, (before, after))| {
            let (MeetConstraint::ScaleReference(from), MeetConstraint::ScaleReference(to)) =
                (&before.constraint, &after.constraint)
            else {
                panic!("pinned fixture")
            };
            MastChange {
                index,
                from_mast: *from,
                to_mast: *to,
            }
        })
        .collect();
    let provenance = OptimizationProvenance {
        source: authoring_identity(original).unwrap().into(),
        candidate: authoring_identity(&accepted).unwrap(),
        scoring: "geometry-only panel fixture".into(),
        policy: PreservationPolicy::OPTIMIZE,
        masts: mast_changes
            .iter()
            .map(|m| (m.index, m.from_mast, m.to_mast))
            .collect(),
        diagnostics: baseline.diagnostics(),
        preservation: facts,
    };
    let candidate = OptimizeCandidate {
        provenance: Some(provenance),
        preservation_baseline: Some(baseline),
        changes,
        mast_changes,
        after: components(),
        score: 9.0,
        yield_loss_pct: 4.0,
        tone: None,
        look: None,
    };
    (session, accepted, candidate)
}

#[test]
fn the_tone_note_names_the_grading_tray_whatever_the_viewport_shows() {
    let mut design = EditorSession::fresh().design;
    design.girdle_diameter_mm = Some(6.5);
    let material = pleochroma::optics::materials::GemMaterial::sapphire().with_body_color(
        pleochroma::optics::materials::body_color::BODY_COLOR_PRESETS[1].absorption_rgb,
    );
    let note = tone_scale_note(&design, &material);
    assert!(
        note.contains(&pleochroma_editor::optimize_view::tone_lighting_label()),
        "{note}"
    );
}

#[test]
fn a_patterned_design_gets_the_zones_note_and_a_plain_one_does_not() {
    use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};
    let mut design = EditorSession::fresh().design;
    design.material.body_color_override =
        Some(pleochroma::optics::materials::body_color::BODY_COLOR_PRESETS[1].absorption_rgb);
    let plain = tone_note_for(&design, &[], true);
    assert!(!plain.contains("color zones"), "{plain}");

    let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    for at in pattern.unsolved_colors() {
        assert!(pattern.set_color_bands(at, vec![[480.0, 2100.0, 0.22], [620.0, 38.0, 0.05]]));
    }
    design.material.color_pattern_override = Some(pattern);
    let patterned = tone_note_for(&design, &[], true);
    assert!(patterned.contains("color zones"), "{patterned}");
    // Girdle width set or not, the zones are found.
    design.girdle_diameter_mm = Some(6.5);
    assert!(tone_note_for(&design, &[], true).contains("color zones"));
    // No note while the objective is off.
    assert_eq!(tone_note_for(&design, &[], false), "");
}

pub(in crate::gui::editor) fn outcome_of(candidate: &OptimizeCandidate) -> OptimizeOutcome {
    let base = OptimizeOutcome {
        provenance: None,
        before: components(),
        before_score: 10.0,
        before_yield_loss_pct: 5.0,
        after: components(),
        after_score: 10.0,
        after_yield_loss_pct: 5.0,
        evaluations: 30,
        changes: Vec::new(),
        cancelled: false,
        polish_evaluations: 0,
        polish_improvement: 0.0,
    };
    candidate_outcome(&base, candidate)
}

pub(in crate::gui::editor) fn stored(
    session: &EditorSession,
    candidates: Vec<OptimizeCandidate>,
) -> StoredRun {
    let best = &candidates[0];
    StoredRun {
        result: OptimizeResult {
            outcome: outcome_of(best),
            mast_changes: best.mast_changes.clone(),
            candidates,
            tone_before: None,
            tone_goal: None,
            lighting: pleochroma_cut_core::CANONICAL_LIGHTING_PRESET,
            starts_run: 1,
            best_start: 0,
            keep_look: false,
        },
        design: Arc::new(session.design.clone()),
        basis: ResultBasis::of(session),
        selected: Some(0),
    }
}

#[test]
fn a_candidate_of_the_last_run_is_applied_with_its_masts_in_one_undo_step() {
    let (mut session, accepted, candidate) = fixture();
    let original = session.design.clone();
    let outcome = outcome_of(&candidate);
    with_panel(|panel| panel.run = Some(stored(&session, vec![candidate])));
    let applied = apply_pending(&mut session, &outcome);
    with_panel(|panel| panel.run = None);
    assert_eq!(applied, Ok(2));
    assert_eq!(session.design, accepted);
    assert!(session.undo().unwrap().is_some());
    assert_eq!(session.design, original);
    assert!(
        session.undo().unwrap().is_none(),
        "one edit for angles and masts"
    );
    assert!(session.redo().unwrap().is_some());
    assert_eq!(session.design, accepted);
}

#[test]
fn a_certified_outcome_without_panel_state_keeps_its_masts() {
    with_panel(|panel| panel.run = None);
    let (mut session, accepted, candidate) = fixture();
    assert_eq!(apply_pending(&mut session, &outcome_of(&candidate)), Ok(2));
    assert_eq!(
        session.design, accepted,
        "portable outcomes retain the complete result"
    );
}

#[test]
fn an_uncertified_outcome_cannot_borrow_a_matching_panel_candidates_identity() {
    let (mut session, _, candidate) = fixture();
    let original = session.design.clone();
    let mut outcome = outcome_of(&candidate);
    outcome.provenance = None;
    with_panel(|panel| panel.run = Some(stored(&session, vec![candidate])));
    let applied = apply_pending(&mut session, &outcome);
    with_panel(|panel| panel.run = None);
    assert!(applied.is_err());
    assert_eq!(session.design, original);
    assert!(session.undo().unwrap().is_none());
}

#[test]
fn equal_angles_do_not_confuse_candidates_with_different_depth_identity() {
    let (session, _, candidate) = fixture();
    let mut other = candidate.clone();
    // This lookup-only alternative deliberately differs in depth; Apply would
    // still require its accepted geometry to pass certification independently.
    other.mast_changes[0].to_mast += 0.01;
    other.provenance.as_mut().unwrap().masts[0].2 += 0.01;
    let outcome = outcome_of(&other);
    let run = stored(&session, vec![candidate, other.clone()]);
    let found = run
        .candidate_for(&outcome)
        .expect("the outcome's own candidate");
    assert_eq!(found.mast_changes, other.mast_changes);
}

#[test]
fn optimize_can_be_applied_after_an_edit_was_undone() {
    let (mut session, accepted, candidate) = fixture();
    let run = stored(&session, vec![candidate.clone()]);
    assert!(run.is_current(&session.current_design_id()));
    edit_width(&mut session);
    assert!(!run.is_current(&session.current_design_id()));
    session.undo().unwrap().unwrap();
    assert!(run.is_current(&session.current_design_id()));
    with_panel(|panel| panel.run = Some(run));
    let applied = apply_pending(&mut session, &outcome_of(&candidate));
    with_panel(|panel| panel.run = None);
    assert!(applied.is_ok());
    assert_eq!(session.design, accepted);
}

fn edit_width(session: &mut EditorSession) {
    session
        .apply(Edit::SetGirdleDiameterMm { girdle_diameter_mm: Some(8.0) })
        .expect("the width applies");
}

fn edit_range(session: &mut EditorSession) {
    session
        .apply(Edit::SetRiRangeChoice {
            choice: RiRangeChoice::Designer { low: 1.63, high: None },
        })
        .expect("the RI range applies");
}

#[test]
fn a_result_preserving_ri_range_edit_keeps_the_run_and_the_pending_proposal_in_step() {
    let mut state = EditorState::fresh();
    let before = state.current_design_id();
    let (_, _, candidate) = fixture();
    let run = stored(&state.session, vec![candidate]);
    let outcome = run.selected_outcome().expect("a picked candidate");
    *state.pending_optimize.lock().unwrap() = Some((outcome, run.basis.clone()));
    super::with_panel(|panel| panel.run = Some(run));

    edit_range(&mut state.session);
    state.keep_results_current(&before);
    let edited = state.current_design_id();
    assert_ne!(edited, before);
    state.session.undo().unwrap().unwrap();
    assert_eq!(state.current_design_id(), before);
    let run = super::with_panel(|panel| panel.run.take()).expect("the stored run");
    let pending = state.pending_optimize.lock().unwrap();
    let (_, basis) = pending.as_ref().expect("the pending result");
    for id in [&edited, &before] {
        assert!(run.is_current(id));
        assert!(basis.describes(id));
    }
    drop(pending);
}

#[test]
fn an_already_stale_run_and_pending_proposal_stay_stale_after_a_result_preserving_edit() {
    let mut state = EditorState::fresh();
    let (_, _, candidate) = fixture();
    let run = stored(&state.session, vec![candidate]);
    let outcome = run.selected_outcome().expect("a picked candidate");
    let older = run.basis.clone();
    *state.pending_optimize.lock().unwrap() = Some((outcome, older.clone()));
    super::with_panel(|panel| panel.run = Some(run));

    edit_width(&mut state.session);
    let before = state.current_design_id();
    edit_range(&mut state.session);
    state.keep_results_current(&before);

    let now = state.current_design_id();
    let run = super::with_panel(|panel| panel.run.take()).expect("the stored run");
    assert!(!run.is_current(&now));
    assert_eq!(run.basis, older);
    let pending = state.pending_optimize.lock().unwrap();
    assert_eq!(pending.as_ref().map(|(_, basis)| basis), Some(&older));
}

#[test]
fn an_ri_edit_makes_the_run_stale_and_a_pick_drops_outcome_tables_and_ghost() {
    let mut state = EditorState::fresh();
    let (_, _, candidate) = fixture();
    let run = stored(&state.session, vec![candidate]);
    let outcome = run.selected_outcome().expect("a picked candidate");
    let tables = Some(vec![1_u8, 2]);

    assert!(run.is_current(&state.current_design_id()));
    let (run_stale, kept, shown) = gate_pick(
        run.is_current(&state.current_design_id()),
        Some(outcome.clone()),
        tables.clone(),
    );
    assert!(!run_stale);
    assert!(kept.is_some(), "a current run keeps the pick's outcome");
    assert_eq!(shown, vec![1, 2]);

    edit_range(&mut state.session);
    assert!(!run.is_current(&state.current_design_id()));
    let (run_stale, kept, shown) =
        gate_pick(run.is_current(&state.current_design_id()), Some(outcome), tables);
    assert!(run_stale, "the list says the results are stale");
    assert!(kept.is_none(), "no pending outcome and no ghost for a stale run");
    assert!(shown.is_empty(), "no tables for a stale run");
}

#[test]
fn a_stale_outcome_is_refused_without_changing_history() {
    with_panel(|panel| panel.run = None);
    let (mut session, _, candidate) = fixture();
    let basis = ResultBasis::of(&session);
    edit_width(&mut session);
    let before_apply = session.current_design_id();
    let original = session.design.clone();
    assert!(!basis.describes(&before_apply));
    assert!(apply_pending(&mut session, &outcome_of(&candidate)).is_err());
    assert_eq!(session.design, original);
    assert_eq!(session.current_design_id(), before_apply);
}

/// What is known without a solve is refused at the click: "Only Selected Tiers" with nothing
/// selected or with a tier that cannot turn, and a fully pinned design with varying off.
#[test]
fn only_selected_tiers_with_nothing_selected_refuses_the_run() {
    let design = pleochroma_editor::templates::gallery_design(1).expect("the template builds");
    let reason = |vary: bool, only: Option<&BTreeSet<usize>>| {
        refusal_before_solve(&design, &draft(&design, vary, only))
    };

    let none = reason(true, Some(&BTreeSet::new())).expect("refused");
    assert!(none.contains("no tier is selected"), "{none}");
    let girdle = reason(true, Some(&BTreeSet::from([1]))).expect("refused");
    assert!(
        girdle.starts_with("None of the selected tiers can change."),
        "{girdle}"
    );
    assert_eq!(reason(true, Some(&BTreeSet::from([5]))), None);
    assert_eq!(reason(true, None), None);

    let off = draft(&design, false, None);
    let (_, sentence) = optimize_availability(&design, off.config.max_evaluations, &off.options);
    assert_ne!(sentence, "");
    assert_eq!(reason(false, None), Some(sentence));
}

/// The three sources of hinges give the same ones, none with "Vary anchored tiers" off, and
/// an unusable mast list gives none.
#[test]
fn each_source_of_hinges_gives_the_same_ones_or_none() {
    let design = crate::gui::editor::callbacks::test_window::round_brilliant();
    let solved = design.solve().expect("it solves");
    let points = pleochroma_cut_core::design::tier_hinge_points(&design, &solved);
    let hinges = |vary, source| panel_options(&design, vary, source).anchor_hinges;

    assert!(hinges(true, Hinges::Unknown).is_empty());
    let from_solve = hinges(true, Hinges::Solve(&solved));
    assert!(!from_solve.is_empty());
    assert_eq!(hinges(true, Hinges::Measured(&points)), from_solve);
    for source in [
        Hinges::Unknown,
        Hinges::Solve(&solved),
        Hinges::Measured(&points),
    ] {
        assert!(hinges(false, source).is_empty());
    }
    assert!(hinges(true, Hinges::Solve(&solved[..7])).is_empty());
}

/// A pinned template (the Standard Round Brilliant) is offered by Optimize once the anchored
/// tiers' hinges are measured from the design's solve: without the solve the tab saw no free
/// tier and disabled Optimize on every template design.
#[test]
fn a_pinned_template_is_available_once_its_solve_supplies_the_anchored_hinges() {
    let design = pleochroma_editor::templates::gallery_design(1).expect("the template builds");
    let solved = design.solve().expect("the template solves");
    let unsolved = panel_options(&design, true, Hinges::Unknown);
    let (available, _) = optimize_availability(&design, 800, &unsolved);
    assert!(!available, "without a solve there are no hinges to offer");
    let options = panel_options(&design, true, Hinges::Solve(&solved));
    let (available, hint) = optimize_availability(&design, 800, &options);
    assert!(available, "{hint}");
    assert!(
        !listed_range_rows(&design, &options).is_empty(),
        "the ranges table lists the anchored tiers the search may turn"
    );
}
