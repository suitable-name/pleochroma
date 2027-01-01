//! The round brilliant template the cutting tests work on, unsolved or solved.

use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use pleochroma_cut_core::templates::TEMPLATES;
use pleochroma_editor::EditorSession;

use crate::{
    app_state::AppState,
    design_state::{Installed, begin_solve, install, run_solve},
    platform::Platform,
    platform_mock::MockPlatform,
};

/// A state over the round brilliant template, titled "Test Stone", not solved yet.
pub(super) fn unsolved_template() -> AppState {
    let platform: Arc<dyn Platform> = Arc::new(MockPlatform::default());
    let mut state = AppState::new(platform);
    let template = &TEMPLATES[0];
    state.session = EditorSession::from_template(
        template.fresh_spec(template.default_material_selection()),
        1,
    );
    state.session.design.meta.headers = vec!["Test Stone".to_owned()];
    state
}

pub(super) fn solve_now(state: &mut AppState) {
    let job = begin_solve(state).expect("a design with no answer gets a job");
    let response = run_solve(&job, &AtomicBool::new(false));
    let installed = install(state, job.generation, response, Duration::from_millis(5));
    assert_eq!(installed, Installed::Applied);
}

pub(super) fn solved_template() -> AppState {
    let mut state = unsolved_template();
    solve_now(&mut state);
    state
}
