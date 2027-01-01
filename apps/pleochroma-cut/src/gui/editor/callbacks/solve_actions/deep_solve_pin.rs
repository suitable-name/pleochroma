//! Deep Solve's "Cancel" button and its per-tier "Pin to verified mast" action.

use super::{
    DEEP_SOLVE_RUN, LAST_DEEP_SOLVE,
    deep_solve_result::{Shown, show},
    deep_solve_run::tell_end_for_open_design,
    run_slot::RunSlot,
};
use crate::{
    EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            state::EditorState,
            view::refresh_all_now,
        },
        messages::MessageKind,
        show_toast,
    },
};
use pleochroma_cut_core::{Design, EditError};
use pleochroma_editor::{deep_solve::TierMastDelta, manipulate::text::pin_toast};
use slint::{ComponentHandle, SharedString};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

/// "Cancel", shown only while a Deep Solve runs. See [`cancel_deep_solve`].
pub(in crate::gui::editor) fn setup_deep_solve_cancel_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
) {
    let state = Rc::clone(state);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_deep_solve_cancel(move || {
        if let Some(ui) = ui_weak.upgrade() {
            cancel_deep_solve(&ui, &state);
        }
    });
}

/// Cancels the Deep Solve: the window stops waiting for it at once, without waiting for the
/// worker, so a report that comes later changes nothing. [`crate::gui::editor::deep_solve::DeepSolveHandle::cancel`]
/// stops the search itself. Does nothing while no Deep Solve runs.
///
/// The button, the status-strip chip and the palette command run this.
pub(super) fn cancel_deep_solve(ui: &MainWindow, state: &Rc<RefCell<EditorState>>) {
    let Some(ticket) = DEEP_SOLVE_RUN.with_mut(RunSlot::take) else {
        return;
    };
    if let Some(handle) = state.borrow().deep_solve.as_ref() {
        handle.cancel();
    }
    ticket.finish(ui);
    tell_end_for_open_design(state);
    show(ui, &state.borrow(), Shown::Cancelled);
}

/// The tier index encoded in a `"#N"` (1-based) row label -- the inverse of
/// `view::tier_name_for_row`'s callers, which all build that exact string via
/// `format!("#{}", tier_index + 1)` (see [`crate::DeepSolveTierRow::tier_number`]/
/// [`crate::OptimizeChangeRow::tier_number`]). `None` for anything that isn't
/// `#` followed by a positive integer -- in particular for `"#0"`, which this
/// format never produces (row numbers start at `#1`).
#[must_use]
fn tier_index_from_row_number(text: &str) -> Option<usize> {
    text.strip_prefix('#')?
        .parse::<usize>()
        .ok()?
        .checked_sub(1)
}

/// The verified mast Deep Solve proposed for `tier_index` in the last complete run, checked
/// against the design the Pin lands on: `None` unless the tier is still named in `deltas`, the
/// delta's tier id is still the id of the tier at `tier_index` in `design`, and the mast is
/// finite. Pin verifies by identity instead of trusting the row the table printed, so a stale or
/// foreign row can never constrain another tier.
#[must_use]
fn pinnable_mast(
    deltas: &[TierMastDelta],
    tier_index: usize,
    design: &Design,
) -> Option<f64> {
    let delta = deltas.iter().find(|d| d.tier_index == tier_index)?;
    if design.tier_id_at(tier_index) != Some(delta.tier_id) {
        return None;
    }
    Some(delta.after_mast).filter(|mast| mast.is_finite())
}

/// What a press of "Pin to verified mast" did.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PinEnd {
    /// The tier now holds the verified depth; the text says what it replaced.
    Pinned(String),
    /// The tier was pinned at that depth already.
    AlreadyThere,
    /// The last complete run has no usable depth for the tier.
    NoDepth,
}

/// Pins tier `index` to the depth `deltas` verified for it, through the session's shared pin
/// rule.
fn pin_verified(
    st: &mut EditorState,
    deltas: &[TierMastDelta],
    index: usize,
) -> Result<PinEnd, EditError> {
    let Some(mast) = pinnable_mast(deltas, index, &st.design) else {
        return Ok(PinEnd::NoDepth);
    };
    let before = st.current_design_id();
    let Some(pin) = st.pin_tier(index, mast)? else {
        return Ok(PinEnd::AlreadyThere);
    };
    // The depths of one run belong together, so a Pin keeps the other rows usable.
    st.keep_deep_solve_current(&before);
    Ok(PinEnd::Pinned(pin_toast(
        &st.design,
        index,
        mast,
        pin.replaced.as_ref(),
    )))
}

/// The per-tier "Pin to verified mast" action in Deep Solve's disagreement table
/// (`EditorModel.deep_solve_tier_rows`). It takes the `"#N"` tier number the table prints (see
/// [`tier_index_from_row_number`]), so the button calling `EditorModel.pin_verified_mast` needs
/// no extra field on `DeepSolveTierRow`.
///
/// It applies through `EditorSession::pin_tier`: the exact depth replaces the tier's whole rule,
/// a target or a picked corner included, as one undo step. It never applies the whole verified
/// configuration: the repair's other wins are vertex-level picks with no constraint (see
/// `deep_solve`'s module doc). If the last complete run no longer names the tier (a replaced
/// design or a tier-count change), it shows a message and does nothing. The rows of one run can
/// be pinned one after another; any other edit makes them out of date.
pub(in crate::gui::editor) fn setup_deep_solve_pin_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_pin_verified_mast(move |tier_number: SharedString| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let Some(index) = tier_index_from_row_number(&tier_number) else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let mut st = state.borrow_mut();
            let described = st
                .deep_solve_result_basis
                .as_ref()
                .is_some_and(|basis| basis.describes(&st.current_design_id()));
            if !described {
                show_toast(
                    &ui,
                    "The design or verification targets changed. Run Deep Solve again.",
                    MessageKind::Warning,
                );
                return;
            }
            let deltas = LAST_DEEP_SOLVE
                .with(|last| last.as_ref().map(|result| result.deltas.clone()))
                .unwrap_or_default();
            match pin_verified(&mut st, &deltas, index) {
                Ok(PinEnd::Pinned(text)) => {
                    // `refresh_all_now` takes the shared state, so release the borrow first.
                    drop(st);
                    refresh_all_now(&ui, &render_ctx, &state, false);
                    show_toast(&ui, &text, MessageKind::Success);
                }
                Ok(PinEnd::AlreadyThere) => show_toast(
                    &ui,
                    "This tier is already pinned at this depth.",
                    MessageKind::Info,
                ),
                Ok(PinEnd::NoDepth) => show_toast(
                    &ui,
                    "Deep Solve has no verified depth for this tier. Run Deep Solve again.",
                    MessageKind::Error,
                ),
                Err(e) => show_toast(&ui, &e.to_string(), MessageKind::Error),
            }
        });
}

#[cfg(test)]
mod tests {
    use super::{super::deep_solve_result::result_of, *};
    use crate::gui::editor::callbacks::test_window::TestWindow;
    use pleochroma_cut_core::{ConstraintTier, History, PreformSpec, ScheduleMeta, TierId};
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::{EditorSession, ResultBasis};

    // --- tier_index_from_row_number ---

    #[test]
    fn tier_index_from_row_number_parses_the_1_based_label_back_to_a_0_based_index() {
        assert_eq!(tier_index_from_row_number("#1"), Some(0));
        assert_eq!(tier_index_from_row_number("#17"), Some(16));
    }

    #[test]
    fn tier_index_from_row_number_rejects_anything_that_is_not_hash_digits() {
        assert_eq!(tier_index_from_row_number("17"), None);
        assert_eq!(tier_index_from_row_number("#"), None);
        assert_eq!(tier_index_from_row_number("#abc"), None);
        assert_eq!(tier_index_from_row_number(""), None);
    }

    #[test]
    fn tier_index_from_row_number_rejects_hash_zero() {
        // This format never produces "#0" (rows are numbered from #1), so there is
        // no valid 0-based index to underflow to.
        assert_eq!(tier_index_from_row_number("#0"), None);
    }

    // --- pinnable_mast ---

    fn delta(tier_index: usize, before: f64, after: f64) -> TierMastDelta {
        TierMastDelta {
            tier_index,
            tier_id: TierId(tier_index as u64),
            before_mast: before,
            after_mast: after,
        }
    }

    /// A fixture whose tier at index `i` has id `TierId(i)`.
    fn design_with_ids(count: u64) -> Design {
        let mut design = Design::concave_fixture();
        design.tier_ids = (0..count).map(TierId).collect();
        design
    }

    /// Pin verifies by identity. A row naming a tier index the design no longer has, a tier whose
    /// id at that index changed (reorder, replace), or a non-finite mast is refused; the matching
    /// id is accepted.
    #[test]
    fn pinnable_mast_refuses_a_tier_whose_id_differs_from_the_solved_one() {
        let deltas = vec![delta(3, 2.0, 2.5), delta(1, 1.0, f64::NAN)];
        let design = design_with_ids(4);
        assert_eq!(pinnable_mast(&deltas, 3, &design), Some(2.5));
        assert_eq!(pinnable_mast(&deltas, 3, &design_with_ids(3)), None);
        assert_eq!(pinnable_mast(&deltas, 1, &design), None);
        let mut reordered = design_with_ids(4);
        reordered.tier_ids.swap(3, 2);
        assert_eq!(pinnable_mast(&deltas, 3, &reordered), None);
    }

    #[test]
    fn pinnable_mast_finds_the_matching_tiers_after_mast_and_none_for_an_unlisted_tier() {
        let deltas = vec![delta(0, 1.0, 1.1), delta(3, 2.0, 2.5)];
        let design = design_with_ids(4);
        assert_eq!(pinnable_mast(&deltas, 3, &design), Some(2.5));
        assert_eq!(pinnable_mast(&deltas, 2, &design), None);
    }

    // --- pin_verified and the two callbacks ---

    fn brilliant(height: f64) -> Design {
        Design::new(
            PreformSpec::block(2.0, 1.0, height),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        )
    }

    /// A round brilliant whose tier 7 is cut to the corner of the girdle and the pavilion main.
    fn cut_to_a_corner() -> EditorState {
        let mut st = EditorState::fresh();
        st.session = EditorSession::with_history(brilliant(4.0), History::new());
        let solved = st.design.solve().expect("every tier is pinned");
        let corner = st
            .design
            .pick_corners(&solved, 6)
            .expect("the stone closes")
            .into_iter()
            .find(|corner| corner.tiers == [4, 5])
            .expect("the girdle and the pavilion main meet");
        st.pick_meet_corner(6, &corner)
            .expect("the corner is offered");
        st
    }

    /// A delta for tier `index` carrying the id of tier `id_of`.
    fn verified(st: &EditorState, index: usize, id_of: usize, after: f64) -> TierMastDelta {
        TierMastDelta {
            tier_index: index,
            tier_id: st.design.tier_id_at(id_of).expect("the tier exists"),
            before_mast: 1.0,
            after_mast: after,
        }
    }

    #[test]
    fn pinning_a_verified_depth_removes_a_picked_corner_in_one_step() {
        let mut st = cut_to_a_corner();
        assert!(st.design.tier_meet_pick(6).is_some());
        let deltas = vec![verified(&st, 6, 6, 0.8)];

        let end = pin_verified(&mut st, &deltas, 6);

        let Ok(PinEnd::Pinned(text)) = end else {
            panic!("expected a pin, got {end:?}");
        };
        assert!(text.ends_with("(was: picked corner)"), "{text}");
        assert_eq!(
            st.design.tiers[6].constraint,
            pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference(0.8)
        );
        assert!(st.design.tier_meet_pick(6).is_none());
        st.undo().expect("the pin undoes");
        assert!(st.design.tier_meet_pick(6).is_some());
    }

    #[test]
    fn a_pin_that_changes_nothing_or_has_no_depth_says_so() {
        let mut st = cut_to_a_corner();
        let entries = st.history_entries().len();
        let deltas = vec![verified(&st, 6, 6, 0.8)];

        assert!(matches!(
            pin_verified(&mut st, &deltas, 6),
            Ok(PinEnd::Pinned(_))
        ));
        assert_eq!(
            pin_verified(&mut st, &deltas, 6),
            Ok(PinEnd::AlreadyThere)
        );
        assert_eq!(st.history_entries().len(), entries + 1);

        let design = st.design.clone();
        assert_eq!(pin_verified(&mut st, &deltas, 5), Ok(PinEnd::NoDepth));
        let foreign = vec![verified(&st, 5, 4, 0.8)];
        assert_eq!(pin_verified(&mut st, &foreign, 5), Ok(PinEnd::NoDepth));
        assert!(st.design == design, "nothing changed");
    }

    /// Whether the last Deep Solve's rows describe the design as it is.
    fn rows_are_current(st: &EditorState) -> bool {
        st.deep_solve_result_basis
            .as_ref()
            .is_some_and(|basis| basis.describes(&st.current_design_id()))
    }

    #[test]
    fn every_row_of_one_run_can_be_pinned() {
        use pleochroma::geometry::meet_solver::MeetConstraint;
        let mut st = cut_to_a_corner();
        st.deep_solve_result_basis = Some(ResultBasis::of(&st.session));
        let deltas = vec![verified(&st, 5, 5, 0.81), verified(&st, 6, 6, 0.80)];
        let entries = st.history_entries().len();

        assert!(matches!(
            pin_verified(&mut st, &deltas, 5),
            Ok(PinEnd::Pinned(_))
        ));
        assert!(rows_are_current(&st), "after the first Pin");
        assert!(matches!(
            pin_verified(&mut st, &deltas, 6),
            Ok(PinEnd::Pinned(_))
        ));
        assert!(rows_are_current(&st), "after the second Pin");
        assert_eq!(st.history_entries().len(), entries + 2);
        assert_eq!(
            st.design.tiers[5].constraint,
            MeetConstraint::ScaleReference(0.81)
        );
        assert_eq!(
            st.design.tiers[6].constraint,
            MeetConstraint::ScaleReference(0.80)
        );

        st.undo().expect("the second Pin undoes");
        assert!(rows_are_current(&st), "after one Undo");
        st.undo().expect("the first Pin undoes");
        assert!(rows_are_current(&st), "after two Undos");
        st.redo().expect("the first Pin returns");
        assert!(rows_are_current(&st), "after Redo");
        let nudged = st.nudge_angles(&[2], 0.5);
        assert!(matches!(nudged, Ok(Some(_))), "the crown main moves");
        assert!(!rows_are_current(&st), "another edit ends the rows");
    }

    #[test]
    fn a_pin_that_changed_nothing_carries_nothing_over() {
        let mut st = cut_to_a_corner();
        st.deep_solve_result_basis = Some(ResultBasis::of(&st.session));
        let nudged = st.nudge_angles(&[2], 0.5);
        assert!(matches!(nudged, Ok(Some(_))), "an edit after the run");
        let deltas = vec![verified(&st, 5, 5, 0.81)];

        assert!(matches!(
            pin_verified(&mut st, &deltas, 5),
            Ok(PinEnd::Pinned(_))
        ));
        assert!(!rows_are_current(&st), "an old result is not revived");
        assert_eq!(
            pin_verified(&mut st, &deltas, 5),
            Ok(PinEnd::AlreadyThere)
        );
        assert!(!rows_are_current(&st));
    }

    #[test]
    fn each_answer_of_a_pin_reaches_the_cutter() {
        on_ui_thread(|| {
            let window = TestWindow::on(brilliant(2.0));
            setup_deep_solve_pin_callback(&window.ui, &window.state, &window.render_ctx);
            let model = window.ui.global::<EditorModel>();
            let press = |label: &str| model.invoke_pin_verified_mast(label.into());

            press("x");
            assert_eq!(window.message().0, "");
            window.answer_settle(2);
            press("#1");
            assert_eq!(window.message().0, "");
            window.answer_settle(0);

            let told = |text: &str, kind: &str| (text.to_owned(), kind.to_owned());
            press("#1");
            assert_eq!(
                window.message(),
                told(
                    "The design or verification targets changed. Run Deep Solve again.",
                    "warning"
                )
            );

            let basis = ResultBasis::of(&window.state.borrow().session);
            window.state.borrow_mut().deep_solve_result_basis = Some(basis);
            press("#1");
            assert_eq!(
                window.message(),
                told(
                    "Deep Solve has no verified depth for this tier. Run Deep Solve again.",
                    "error"
                )
            );

            let delta = verified(&window.state.borrow(), 0, 0, 0.32);
            let design = window.state.borrow().design.clone();
            LAST_DEEP_SOLVE.set(Some(result_of(
                "S".to_owned(),
                true,
                Some(vec![delta]),
                &design,
            )));
            press("#1");
            assert_eq!(
                window.message(),
                told("This tier is already pinned at this depth.", "info")
            );
            assert!(!window.state.borrow().history().can_undo());
        });
    }

    #[test]
    fn cancel_without_a_run_leaves_the_verdict() {
        on_ui_thread(|| {
            let window = TestWindow::on(brilliant(2.0));
            setup_deep_solve_cancel_callback(&window.ui, &window.state);
            let model = window.ui.global::<EditorModel>();
            model.set_deep_solve_status("Verified.".into());
            model.set_deep_solve_status_is_problem(true);

            model.invoke_deep_solve_cancel();
            model.invoke_deep_solve_cancel();

            assert_eq!(model.get_deep_solve_status(), "Verified.");
            assert!(model.get_deep_solve_status_is_problem());
        });
    }
}
