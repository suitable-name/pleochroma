//! Moves over steps that change neither geometry nor look: the RI range choice and the
//! printed proportions.

use pleochroma::geometry::{meet_solver::MeetConstraint, stone_metrics::ExternalProportions};
use pleochroma_cut_core::{
    ConstraintTier, Edit, ObjectiveComponents, OptimizeOutcome, native::RiRangeChoice,
};
use pleochroma_editor::ResultBasis;
use slint::ComponentHandle;

use super::*;
use crate::gui::editor::callbacks::test_window::{TestWindow, round_brilliant};

fn lw(value: f64) -> ExternalProportions {
    ExternalProportions {
        lw: Some(value),
        ..ExternalProportions::default()
    }
}

/// Five tiers (steps 1 to 5), a range choice (6), a figure (7), a note (8) and a figure (9).
#[test]
fn an_undo_of_a_printed_figure_is_a_move_without_a_look() {
    let mut state = EditorState::fresh();
    for index in 0..5 {
        state
            .apply(Edit::AddTier {
                index,
                tier: ConstraintTier {
                    angle_deg: -40.0,
                    name: format!("P{index}"),
                    indices: Vec::new(),
                    constraint: MeetConstraint::ScaleReference(0.5),
                    imported_meet: None,
                    original_notes: None,
                    detached: Vec::new(),
                },
            })
            .expect("a tier adds");
    }
    state
        .apply(Edit::SetRiRangeChoice {
            choice: RiRangeChoice::Estimate,
        })
        .expect("the choice applies");
    state
        .set_printed_proportions(Some(lw(1.1)))
        .expect("the step applies")
        .expect("the figures differ");
    state
        .apply(Edit::SetTierNote {
            index: 0,
            note: Some("a".to_string()),
        })
        .expect("a note sets");
    state
        .set_printed_proportions(Some(lw(1.2)))
        .expect("the step applies")
        .expect("the figures differ");
    let cases = [
        (8, MoveKind::NoLook),
        (7, MoveKind::Finish),
        (5, MoveKind::NoLook),
        (9, MoveKind::Finish),
        (4, MoveKind::General),
        (99, MoveKind::General),
        (4, MoveKind::NoLook),
    ];
    for (position, expected) in cases {
        let (result, _) = state.jump_to_mapped(position);
        assert_eq!(jump_move_kind(&result), expected, "to {position}");
    }
}

/// A finished Optimize outcome without a change.
fn outcome() -> OptimizeOutcome {
    let components = ObjectiveComponents {
        windowing_pct: 10.0,
        extinction_pct: 10.0,
        tilt_brilliance_pct: 80.0,
    };
    OptimizeOutcome {
        provenance: None,
        before: components,
        before_score: 10.0,
        before_yield_loss_pct: 5.0,
        after: components,
        after_score: 9.0,
        after_yield_loss_pct: 5.0,
        evaluations: 30,
        changes: Vec::new(),
        cancelled: false,
        polish_evaluations: 0,
        polish_improvement: 0.0,
    }
}

/// Jumps `state` to `position` and refreshes the window as the History tab does.
fn jump(window: &TestWindow, state: &mut EditorState, position: usize) {
    let (result, renumbering) = state.jump_to_mapped(position);
    let change = result
        .as_ref()
        .ok()
        .and_then(|outcome| outcome.change)
        .unwrap_or_else(|| EditChange {
            generation: state.current_generation(),
            tier_count_before: state.design.tiers.len(),
            tier_count_after: state.design.tiers.len(),
            concave_count_before: 0,
            concave_count_after: 0,
        });
    refresh_after_jump(
        &window.ui,
        &window.render_ctx,
        &window.preview_state,
        &window.solid_last_solved,
        state,
        &result,
        &HistoryMove::new(change, renumbering),
    );
}

/// Whether the pending Optimize result describes the design.
fn carried(state: &EditorState) -> bool {
    let now = state.current_design_id();
    state
        .pending_optimize
        .lock()
        .expect("unpoisoned")
        .as_ref()
        .is_some_and(|(_, basis)| basis.describes(&now))
}

#[test]
fn a_jump_over_figures_keeps_the_results() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        for haze in [false, true] {
            let window = TestWindow::on(round_brilliant());
            let mut state = window.state.borrow_mut();
            state
                .set_printed_proportions(Some(lw(1.1)))
                .expect("the step applies")
                .expect("the figures differ");
            if haze {
                let mut effects = state.design.render_effects;
                effects.inclusion_sigma_s = 0.5;
                state
                    .apply(Edit::SetRenderEffects { effects })
                    .expect("the haze applies");
            }
            state
                .set_printed_proportions(Some(lw(1.2)))
                .expect("the step applies")
                .expect("the figures differ");
            let basis = ResultBasis::of(&state.session);
            *state.pending_optimize.lock().expect("unpoisoned") = Some((outcome(), basis));

            jump(&window, &mut state, 0);
            assert_eq!(carried(&state), !haze, "haze {haze}");
            let editor = window.ui.global::<EditorModel>();
            assert_eq!(editor.get_optimize_can_apply(), !haze, "haze {haze}");
            jump(&window, &mut state, 0);
            assert_eq!(carried(&state), !haze, "haze {haze}");
        }
        crate::gui::window_local::release_all();
    });
}
