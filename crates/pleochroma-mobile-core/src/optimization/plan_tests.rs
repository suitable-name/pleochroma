//! Reading the Optimize form needs no solve; the worker prepares the plan.

use super::*;
use crate::{operations::OperationPhase, platform_mock::MockPlatform};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, PreformSpec, templates::TEMPLATES};
use pleochroma_editor::{
    EditorSession,
    optimize_view::{RangeInput, RunForm, Toggle, Toggles, build_run_plan_for, read_run_form},
};

/// The custom weight and tone read a number like every number field, and only a finite one.
#[test]
fn a_custom_weight_takes_a_decimal_comma_and_only_a_number() {
    for (text, value) in [
        ("0", 0.0_f32),
        ("0,5", 0.5),
        ("0.5", 0.5),
        (" -1,25 ", -1.25),
        ("1 + 0,5", 1.5),
    ] {
        assert_eq!(custom_number(text), Ok(value), "{text:?}");
    }
    for text in [
        "abc",
        "",
        "  ",
        "nan",
        "inf",
        "1e300",
        "1,234.5",
        "0,5 + 0.5",
    ] {
        assert_eq!(
            custom_number(text),
            Err("Custom weight/tone must be a number.".to_owned()),
            "{text:?}"
        );
    }
}

/// The tier position of the round brilliant's Crown Main.
const CROWN_MAIN: usize = 5;

fn form(vary: bool) -> RunForm<'static> {
    RunForm {
        preset_index: 2,
        weight_windowing: "",
        weight_extinction: "",
        weight_tilt_brilliance: "",
        yield_weight: 0.0,
        tone: 0.0,
        weight_lively: 0.0,
        toggles: Toggles::NONE
            .with(Toggle::VaryAnchored, vary)
            .with(Toggle::KeepGirdle, true)
            .with(Toggle::Polish, true),
        budget_text: "100",
        starts: 8,
        seed_text: "0",
        candidates: 2,
        ranges: &[],
    }
}

pub(super) fn state_of(design: Design) -> AppState {
    let mut state = AppState::new(Arc::new(MockPlatform::default()));
    state.session = EditorSession::with_history(design, History::new());
    state
}

/// The standard round brilliant: every tier pinned, a real closed stone.
pub(super) fn brilliant() -> Design {
    let template = &TEMPLATES[0];
    EditorSession::from_template(
        template.fresh_spec(template.default_material_selection()),
        1,
    )
    .design
}

/// A tier with one facet at index position `0`.
fn single_facet(name: &str, angle_deg: f64, constraint: MeetConstraint) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_owned(),
        indices: vec![0.0],
        constraint,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// A design that cannot solve: nothing fixes its scale.
pub(super) fn unsolvable() -> Design {
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    design
        .tiers
        .push(single_facet("A", 30.0, MeetConstraint::MeetExisting));
    design
}

fn crown_range() -> [RangeInput; 1] {
    [RangeInput {
        tier: CROWN_MAIN,
        min_text: "30".to_owned(),
        max_text: "44".to_owned(),
    }]
}

fn identity(
    state: &AppState,
    asked: &RunForm<'_>,
    only: Option<&BTreeSet<usize>>,
) -> InputFingerprint {
    let draft = read_run_form(&state.session.design, asked, only).expect("the form reads");
    fingerprint(state, &draft).expect("the design encodes")
}

/// The changed angles of every candidate, by bits.
fn angles(result: &OptimizeResult) -> Vec<Vec<(usize, u64)>> {
    result
        .candidates
        .iter()
        .map(|candidate| {
            candidate
                .changes
                .iter()
                .map(|change| (change.index, change.to_deg.to_bits()))
                .collect()
        })
        .collect()
}

#[test]
fn the_form_and_the_fingerprint_need_no_solve() {
    let design = unsolvable();
    let failure = design
        .solve()
        .expect_err("premise: the design cannot solve")
        .to_string();
    let mut state = state_of(design.clone());

    let draft = read_run_form(&design, &form(true), None).expect("reading needs no solve");
    fingerprint(&state, &draft).expect("the fingerprint needs no solve");

    let job = OptimizationJob::capture(&mut state, draft).expect("the job starts");
    assert_eq!(state.operations.phase(), Some(&OperationPhase::Preparing));
    assert_eq!(job.run(&|_, _| {}).map(|_| ()), Err(failure));
}

#[test]
fn the_fingerprint_follows_every_choice_of_the_form() {
    let mut state = state_of(brilliant());
    let ranges = crown_range();
    let selection = BTreeSet::from([CROWN_MAIN]);
    let base = identity(&state, &form(true), None);
    assert_eq!(identity(&state, &form(true), None), base);

    let seeded = RunForm {
        seed_text: "1",
        ..form(true)
    };
    let narrowed = RunForm {
        ranges: &ranges,
        ..form(true)
    };
    let mut seen = vec![
        base,
        identity(&state, &seeded, None),
        identity(&state, &form(false), None),
        identity(&state, &narrowed, None),
        identity(&state, &form(true), Some(&selection)),
    ];
    state.session.design.tiers[CROWN_MAIN].angle_deg = 33.0;
    seen.push(identity(&state, &form(true), None));

    for (position, one) in seen.iter().enumerate() {
        for (other, two) in seen.iter().enumerate().skip(position + 1) {
            assert_ne!(one, two, "choices {position} and {other}");
        }
    }
}

#[test]
fn a_run_with_nothing_to_turn_is_refused_before_it_starts() {
    let design = brilliant();
    let mut state = state_of(design.clone());

    let fixed = read_run_form(&design, &form(false), None).expect("the form reads");
    let (_, hint) = optimize_availability(&design, 100, &fixed.options);
    assert_eq!(
        OptimizationJob::capture(&mut state, fixed).map(|_| ()),
        Err(hint)
    );
    assert_eq!(state.operations.phase(), None);

    let nothing = BTreeSet::new();
    let empty = read_run_form(&design, &form(true), Some(&nothing)).expect("the form reads");
    assert_eq!(
        OptimizationJob::capture(&mut state, empty).map(|_| ()),
        Err("Select at least one flat tier for selected scope.".to_owned())
    );
    assert_eq!(state.operations.phase(), None);

    state.session.design.material.name = Some("Unobtainium".to_owned());
    let unknown =
        read_run_form(&state.session.design, &form(true), None).expect("the form reads");
    let Err(message) = OptimizationJob::capture(&mut state, unknown) else {
        panic!("an unknown material must be refused");
    };
    assert!(
        message.contains("Unobtainium") && message.contains("not in the library"),
        "{message}"
    );
    assert_eq!(state.operations.phase(), None);

    state
        .session
        .design
        .material
        .name
        .clone_from(&design.material.name);
    let good = read_run_form(&design, &form(true), None).expect("the form reads");
    assert!(OptimizationJob::capture(&mut state, good).is_ok());
    assert_eq!(state.operations.phase(), Some(&OperationPhase::Preparing));
}

#[test]
fn the_worker_prepares_the_plan_the_form_asks_for() {
    let design = brilliant();
    let ranges = crown_range();
    let asked = RunForm {
        toggles: Toggles::NONE
            .with(Toggle::VaryAnchored, true)
            .with(Toggle::KeepGirdle, true),
        starts: 1,
        ranges: &ranges,
        ..form(true)
    };
    let mut state = state_of(design.clone());
    let draft = read_run_form(&design, &asked, None).expect("the form reads");
    let job = OptimizationJob::capture(&mut state, draft).expect("the job starts");
    let ran = job.run(&|_, _| {}).expect("the search runs");

    let mut plan = build_run_plan_for(&design, &asked, None).expect("the plan builds");
    plan.config.max_lanes = 1;
    let solved = design.solve().expect("the design solves");
    let material = prepare_optimize_material(&design, &solved, &[]).expect("a known material");
    let hooks = SearchHooks {
        cancel: None,
        on_progress: None,
        on_start: None,
    };
    let reference = optimize_design_with(
        &design,
        &material.gem,
        &plan.config,
        &plan.options,
        &hooks,
    )
    .expect("the reference search runs");

    assert!(!reference.candidates.is_empty(), "premise: a candidate");
    assert_eq!(angles(&ran.result), angles(&reference));
    for change in ran.result.candidates.iter().flat_map(|one| &one.changes) {
        if change.index == CROWN_MAIN {
            assert!(
                (30.0..=44.0).contains(&change.to_deg.abs()),
                "{}",
                change.to_deg
            );
        }
    }
}

#[test]
fn a_selection_without_a_usable_hinge_is_refused_by_the_worker() {
    let mut design = brilliant();
    let idle = design.tiers.len();
    design.tiers.push(single_facet(
        "Idle",
        20.0,
        MeetConstraint::ScaleReference(5.0),
    ));
    let only = BTreeSet::from([idle]);
    let solved = design.solve().expect("the design solves");
    let prepared = read_run_form(&design, &form(true), Some(&only))
        .and_then(|draft| draft.prepare(&design, Some(&solved)))
        .expect("the plan prepares");
    assert_eq!(prepared.movable_tiers, 0, "premise: no hinge");
    assert_eq!(estimated_movable_tiers(&design, true, Some(&only)), 1);

    let mut state = state_of(design.clone());
    let draft = read_run_form(&design, &form(true), Some(&only)).expect("the form reads");
    let job = OptimizationJob::capture(&mut state, draft).expect("the job starts");
    assert_eq!(
        job.run(&|_, _| {}).map(|_| ()),
        Err("No pinned tier has a usable hinge. Choose another tier or edit a meet.".to_owned())
    );
}
