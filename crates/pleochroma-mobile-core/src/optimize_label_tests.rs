//! The name the history gives an applied Optimize candidate on the phone.

use crate::{
    app_state::AppState,
    operations::OperationPhase,
    optimization::{self, OptimizationJob},
    platform_mock::MockPlatform,
};
use pleochroma_cut_core::{optimize::optimize_label, templates::TEMPLATES};
use pleochroma_editor::{
    EditorSession,
    optimize_view::{RunForm, Toggle, Toggles, read_run_form},
};
use std::sync::Arc;

/// Applying an Optimize candidate lists the step as the core words it
/// (`optimize_label`, the number of tiers the candidate changed), not as a text of the
/// phone's own. Runs a short Low Windowing search on the in-crate Rich Teaching Design.
#[test]
fn an_applied_candidate_is_listed_with_the_cores_optimize_label() {
    let mut state = AppState::new(Arc::new(MockPlatform::default()));
    let template = &TEMPLATES[4];
    state.session = EditorSession::from_template(
        template.fresh_spec(template.default_material_selection()),
        5,
    );
    let draft = read_run_form(
        &state.session.design,
        &RunForm {
            preset_index: 2,
            weight_windowing: "",
            weight_extinction: "",
            weight_tilt_brilliance: "",
            yield_weight: 0.0,
            tone: 0.0,
            weight_lively: 0.0,
            toggles: Toggles::NONE
                .with(Toggle::VaryAnchored, true)
                .with(Toggle::KeepGirdle, true)
                .with(Toggle::Polish, true),
            budget_text: "100",
            starts: 8,
            seed_text: "0",
            candidates: 2,
            ranges: &[],
        },
        None,
    )
    .expect("the form is valid");
    let inputs = optimization::fingerprint(&state, &draft).expect("fingerprint");
    let job = OptimizationJob::capture(&mut state, draft).expect("Optimize can run");
    let generation = state.session.current_generation();
    assert_eq!(state.operations.phase(), Some(&OperationPhase::Preparing));
    assert!(state.operations.publish(
        job.token.identity,
        generation,
        inputs,
        OperationPhase::Running
    ));
    let result = job.run(&|_, _| {}).expect("the search runs");
    assert!(!result.partial);
    assert!(
        result.previews.first().is_some_and(Result::is_ok),
        "the run must leave a candidate to apply"
    );

    let steps = state.session.history_entries().len();
    let interrupted = "This search result is interrupted or stale. Run it again.";
    // The worker has returned, but the UI has yet to publish its result.
    assert_eq!(
        optimization::apply(&mut state, &result, 0, inputs).unwrap_err(),
        interrupted
    );
    assert_eq!(state.session.history_entries().len(), steps);
    assert!(state.operations.publish(
        result.identity,
        generation,
        inputs,
        OperationPhase::Completed
    ));
    let preview = optimization::preview(&state, &result, 0, inputs).expect("current preview");
    let changed =
        optimization::apply(&mut state, &result, 0, inputs).expect("the candidate applies");
    assert!(changed >= 1);
    assert_eq!(
        state.session.history_entries().last().unwrap().label,
        optimize_label(changed)
    );
    assert_eq!(state.session.design, preview);
    assert_ne!(state.session.current_generation(), generation);
    assert_eq!(state.operations.phase(), Some(&OperationPhase::Stale));
    assert_eq!(
        optimization::apply(&mut state, &result, 0, inputs).unwrap_err(),
        interrupted
    );
    assert_eq!(state.session.history_entries().len(), steps + 1);
    assert_eq!(state.session.design, preview);
}
