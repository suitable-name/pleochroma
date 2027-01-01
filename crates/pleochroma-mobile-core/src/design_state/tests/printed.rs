//! The printed proportions on the phone: one undo step that keeps the solve.

use pleochroma::geometry::{meet_solver::MeetConstraint, stone_metrics::ExternalProportions};

use super::{CROWN, generation, solve_now, template_state};
use crate::{
    deep_solve::{DeepSolveJob, fingerprint},
    design_state::set_printed_proportions,
    operations::OperationPhase,
};

fn lw(value: f64) -> ExternalProportions {
    ExternalProportions {
        lw: Some(value),
        ..ExternalProportions::default()
    }
}

#[test]
fn apply_printed_is_one_undo_step() {
    let mut state = template_state();
    state.session.design.tiers[CROWN].constraint = MeetConstraint::MeetExisting;
    state.session.seed_printed_proportions(Some(lw(1.0)));
    solve_now(&mut state);
    let job = DeepSolveJob::capture(&mut state).expect("Deep Solve is available");

    assert_eq!(set_printed_proportions(&mut state, Some(lw(1.1))), Ok(true));
    assert!(state.solve.is_current(generation(&state)));
    assert!(state.session.is_dirty());
    assert!(job.token.is_cancelled());
    assert_eq!(state.operations.phase(), Some(&OperationPhase::Stale));
    let inputs = fingerprint(&state).expect("encodes");
    let now = generation(&state);
    assert!(!state.operations.publish(
        job.token.identity,
        now,
        inputs,
        OperationPhase::Running
    ));

    let position = state.session.history_position();
    assert_eq!(set_printed_proportions(&mut state, Some(lw(1.1))), Ok(false));
    assert_eq!(state.session.history_position(), position);

    assert!(state.session.undo().expect("undo").is_some());
    let held = state.session.printed_proportions().and_then(|p| p.lw);
    assert_eq!(held, Some(1.0));
}
