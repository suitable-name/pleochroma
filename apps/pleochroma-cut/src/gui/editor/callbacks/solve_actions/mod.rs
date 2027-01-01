//! The Deep Solve, Optimize, batch-tilt and tier "Adopt" callbacks: one `setup_*` per callback.
//!
//! Every callback here changes the design through a method of `EditorSession`, so each change
//! is one step of its History. Nothing here writes to `Design` directly.
//!
//! - [`adopt`]: the tier list's "Adopt" action.
//! - [`deep_solve_run`] and [`deep_solve_pin`]: Deep Solve's run and outcome, and the per-tier
//!   "Pin to verified mast" action.
//! - [`optimize_run`] and [`optimize_outcome`]: Optimize's run, outcome, apply and preview.
//! - [`batch_tilt`]: "Compute Tilt Curves" for the open design.
//! - [`run_slot`]: which run of each kind the window waits for.
//! - [`delivery`]: whether a run that lands may still be shown.
//! - [`deep_solve_result`]: what the last complete Deep Solve left.
//!
//! [`RunProvenance`] and the holders below are shared by every run-dispatching submodule.
//! Private items are visible to descendants, so no extra visibility is needed.

mod adopt;
mod batch_tilt;
mod deep_solve_pin;
mod deep_solve_result;
mod deep_solve_run;
mod delivery;
mod optimize_outcome;
mod optimize_run;
mod run_slot;

pub(in crate::gui::editor) use adopt::setup_adopt_meet_callback;
pub(in crate::gui::editor) use batch_tilt::setup_batch_tilt_for_open_design_callback;
pub(in crate::gui::editor) use deep_solve_pin::{
    setup_deep_solve_cancel_callback, setup_deep_solve_pin_callback,
};
pub(in crate::gui::editor) use deep_solve_run::setup_deep_solve_callback;
pub(in crate::gui::editor) use optimize_outcome::{
    setup_optimize_apply_callback, setup_optimize_cancel_callback, setup_optimize_preview_callback,
};
pub(in crate::gui::editor) use optimize_run::setup_optimize_callback;

use super::super::{auto_solve, state::EditorState};
use crate::{
    EditorModel, MainWindow, OptimizeResultRow, OptimizeRunState, gui::window_local::window_local,
};
use deep_solve_result::DeepSolveResult;
use run_slot::RunSlot;
use slint::{ComponentHandle, ModelRc, VecModel};
use pleochroma_editor::{DesignWatch, ResultBasis};

window_local! {
    /// The Deep Solve this window waits for.
    static DEEP_SOLVE_RUN: RunSlot, holds: |_| false;
    /// The Optimize run this window waits for.
    static OPTIMIZE_RUN: RunSlot, holds: |_| false;
    /// The last Deep Solve that ran to its end for the open design: texts and numbers only,
    /// read by the "Pin to verified mast" action and shown again after a cancelled or failed
    /// run. Emptied in [`clear_analysis_results`], so a pin never acts on another design's tier
    /// indices.
    static LAST_DEEP_SOLVE: Option<DeepSolveResult>, holds: |_| false;
}

/// The design a background run started from and the watch that follows the open design.
#[derive(Clone)]
struct RunProvenance {
    watch: DesignWatch,
    basis: ResultBasis,
}

impl RunProvenance {
    fn capture(state: &EditorState) -> Self {
        Self {
            watch: state.session.design_watch(),
            basis: ResultBasis::of(&state.session),
        }
    }

    /// Whether the result describes the open design.
    fn is_stale(&self) -> bool {
        !self.basis.describes(&self.watch.now())
    }

    /// Whether the open design is in another document.
    fn design_replaced(&self) -> bool {
        !self.basis.same_document(&self.watch.now())
    }
}

/// Clears every Deep Solve and Optimize result on screen: both status lines and their problem
/// flags, the three result tables, the Optimize tab's candidate list and `optimize_can_apply`,
/// and the kept result of the last Deep Solve. It also ends a running Tilt Batch with its
/// dialog.
///
/// Called once by every route that replaces the open design: New (`tier_actions::new_design`),
/// a file (`native_io::open_commit`) and a library design
/// (`tier_actions::lifecycle::notes::refresh_after_landing`). It also ends the wait for the
/// runs of the old design: their late reports find no ticket and change nothing
/// (`delivery::land`).
pub(in crate::gui::editor) fn clear_analysis_results(ui: &MainWindow) {
    let tickets = [
        DEEP_SOLVE_RUN.with_mut(RunSlot::take),
        OPTIMIZE_RUN.with_mut(RunSlot::take),
    ];
    for ticket in tickets.into_iter().flatten() {
        ticket.finish(ui);
    }
    batch_tilt::abandon_tilt_run(ui);
    LAST_DEEP_SOLVE.take();
    ui.global::<EditorModel>().set_deep_solve_status("".into());
    #[cfg(feature = "ui-harness")]
    crate::harness_support::note_deep_solve(None);
    ui.global::<EditorModel>()
        .set_deep_solve_status_is_problem(false);
    ui.global::<EditorModel>()
        .set_deep_solve_tier_rows(ModelRc::new(VecModel::from(
            Vec::<crate::DeepSolveTierRow>::new(),
        )));
    crate::gui::editor::optimize_panel::set_run_status(ui, OptimizeRunState::None, "");
    ui.global::<EditorModel>()
        .set_optimize_result_rows(ModelRc::new(
            VecModel::from(Vec::<OptimizeResultRow>::new()),
        ));
    ui.global::<EditorModel>()
        .set_optimize_change_rows(ModelRc::new(VecModel::from(
            Vec::<crate::OptimizeChangeRow>::new(),
        )));
    ui.global::<crate::OptimizeModel>()
        .set_change_note("".into());
    ui.global::<EditorModel>().set_optimize_cancelling(false);
    ui.global::<crate::Zoning>().set_typical_pattern_busy(false);
    // The Optimize tab's candidate list and picked candidate described the old design too.
    crate::gui::editor::optimize_panel::clear_results(ui);
    // A replaced design has no result yet, so the stale badges are reset too, rather than
    // showing the old design's staleness for a frame. The new design's pending outcome is
    // empty. Where the state is held for writing, the refresh that follows the replacement
    // writes the Optimize facts.
    ui.global::<EditorModel>().set_deep_solve_stale(false);
    ui.global::<EditorModel>()
        .set_deep_solve_end_is_current(false);
    if let Some(state) = auto_solve::editor_state()
        && let Ok(state) = state.try_borrow()
    {
        crate::gui::editor::optimize_panel::push_result_state(ui, &state);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DEEP_SOLVE_RUN, LAST_DEEP_SOLVE, OPTIMIZE_RUN, RunSlot, clear_analysis_results,
        deep_solve_result::result_of, settle_tests::adoptable,
    };
    use crate::{
        DeepSolveTierRow, EditorModel, OptimizeChangeRow, OptimizeResultRow,
        gui::{
            editor::{
                auto_solve,
                callbacks::test_window::TestWindow,
                optimize_panel::{
                    self,
                    tests::{fixture, outcome_of},
                },
                state::EditorState,
            },
            long_jobs::JobTicket,
        },
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::{ComponentHandle, Model, ModelRc, VecModel};

    #[test]
    fn adopt_pin_and_apply_are_each_one_history_step() {
        let (session, _, candidate) = fixture();
        let mut st = EditorState::fresh();
        st.session = session;
        let first = st.design.clone();
        let applied = optimize_panel::apply_pending(&mut st.session, &outcome_of(&candidate));
        assert_eq!(applied, Ok(2));
        assert_eq!(st.history_entries().len(), 1);
        let pinned = st.pin_tier(1, 0.6).expect("the pin applies");
        assert!(pinned.is_some());
        assert_eq!(st.history_entries().len(), 2);
        st.undo().expect("the pin undoes");
        st.undo().expect("the apply undoes");
        assert_eq!(st.design, first);

        let mut st = EditorState::fresh();
        st.session.design = adoptable();
        st.session.design.ensure_tier_ids();
        let first = st.design.clone();
        assert!(st.adopt_imported_meet(5).expect("the adopt applies"));
        assert_eq!(st.history_entries().len(), 1);
        st.undo().expect("the adopt undoes");
        assert_eq!(st.design, first);
    }

    #[test]
    fn a_replaced_design_ends_the_wait_for_its_runs() {
        on_ui_thread(|| {
            let window = TestWindow::on(adoptable());
            auto_solve::stash_editor_state(&window.state);
            DEEP_SOLVE_RUN.with_mut(|slot| slot.hold(JobTicket::for_test(1)));
            OPTIMIZE_RUN.with_mut(|slot| slot.hold(JobTicket::for_test(2)));
            LAST_DEEP_SOLVE.set(Some(result_of(
                "verdict".to_owned(),
                true,
                None,
                &window.state.borrow().design,
            )));
            let model = window.ui.global::<EditorModel>();
            model.set_deep_solve_status("old".into());
            model.set_optimize_status("old".into());
            model.set_deep_solve_tier_rows(ModelRc::new(VecModel::from(vec![
                DeepSolveTierRow::default(),
            ])));
            model.set_optimize_result_rows(ModelRc::new(VecModel::from(vec![
                OptimizeResultRow::default(),
            ])));
            model.set_optimize_change_rows(ModelRc::new(VecModel::from(vec![
                OptimizeChangeRow::default(),
            ])));
            model.set_optimize_can_apply(true);

            clear_analysis_results(&window.ui);

            assert!(DEEP_SOLVE_RUN.with_mut(RunSlot::take).is_none());
            assert!(OPTIMIZE_RUN.with_mut(RunSlot::take).is_none());
            assert!(LAST_DEEP_SOLVE.with(Option::is_none));
            assert_eq!(model.get_deep_solve_status(), "");
            assert_eq!(model.get_optimize_status(), "");
            assert_eq!(model.get_deep_solve_tier_rows().row_count(), 0);
            assert_eq!(model.get_optimize_result_rows().row_count(), 0);
            assert_eq!(model.get_optimize_change_rows().row_count(), 0);
            assert!(!model.get_optimize_can_apply());
        });
    }
}

#[cfg(test)]
mod settle_tests {
    use super::{
        setup_adopt_meet_callback, setup_optimize_apply_callback, setup_optimize_callback,
    };
    use crate::{
        EditorModel, TypedDrafts,
        gui::{
            editor::{
                callbacks::test_window::TestWindow,
                optimize_panel::tests::{fixture, outcome_of},
            },
            long_jobs,
        },
    };
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{
        ConstraintTier, Design, Edit, PreformSpec, ScheduleMeta,
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::ResultBasis;
    use slint::ComponentHandle;
    use std::{cell::RefCell, rc::Rc};

    /// A round brilliant whose pavilion main has an imported meet; the tiers after it keep the
    /// pavilion pinned, so Adopt may switch it.
    pub(super) fn adoptable() -> Design {
        let mut tiers = ConstraintTier::standard_round_brilliant();
        tiers[5].imported_meet = Some(MeetConstraint::MeetNamed(vec!["Girdle".into()]));
        Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            tiers,
        )
    }

    fn wire(window: &TestWindow) {
        setup_optimize_callback(&window.ui, &window.state, &window.render_ctx);
        setup_optimize_apply_callback(&window.ui, &window.state, &window.render_ctx);
        setup_adopt_meet_callback(
            &window.ui,
            &window.state,
            &window.render_ctx,
            &window.preview_state,
            &window.solid_last_solved,
        );
    }

    /// A result for the open design that waits for Apply.
    fn put_pending(window: &TestWindow) {
        let (_, _, candidate) = fixture();
        let st = window.state.borrow();
        let basis = ResultBasis::of(&st.session);
        *st.pending_optimize
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some((outcome_of(&candidate), basis));
    }

    #[test]
    fn optimize_and_adopt_settle_before_they_read_the_design() {
        on_ui_thread(|| {
            let window = TestWindow::on(adoptable());
            wire(&window);
            put_pending(&window);
            let seen = Rc::new(RefCell::new(Vec::new()));
            window.ui.global::<TypedDrafts>().on_settle({
                let state = Rc::clone(&window.state);
                let seen = Rc::clone(&seen);
                move || {
                    seen.borrow_mut().push(state.try_borrow_mut().is_ok());
                    2
                }
            });
            let before = window.state.borrow().design.clone();
            let model = window.ui.global::<EditorModel>();
            let presses: [&dyn Fn(); 3] = [
                &|| {
                    model.invoke_optimize("1".into(), "1".into(), "1".into(), 0.0, 0.0);
                },
                &|| {
                    model.invoke_optimize_apply();
                },
                &|| {
                    model.invoke_adopt_meet(5);
                },
            ];
            for press in presses {
                seen.borrow_mut().clear();
                press();
                assert_eq!(*seen.borrow(), [true]);
                let st = window.state.borrow();
                assert!(st.design == before, "the design is unchanged");
                assert!(!st.history().can_undo());
                assert!(
                    st.pending_optimize
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .is_some()
                );
                assert_eq!(long_jobs::running(), [] as [pleochroma_editor::long_jobs::LongJob; 0]);
                assert_eq!(model.get_optimize_status(), "");
            }
        });
    }

    #[test]
    fn an_adopt_measures_from_the_settled_depth() {
        on_ui_thread(|| {
            let window = TestWindow::on(adoptable());
            wire(&window);
            window.ui.global::<TypedDrafts>().on_settle({
                let state = Rc::clone(&window.state);
                move || {
                    state.borrow_mut().pin_tier(5, 0.9).expect("the pin applies");
                    0
                }
            });
            window.ui.global::<EditorModel>().invoke_adopt_meet(5);
            {
                let mut st = window.state.borrow_mut();
                assert_eq!(
                    st.design.tiers[5].constraint,
                    MeetConstraint::MeetNamed(vec!["Girdle".into()])
                );
                st.undo().expect("the adopt undoes");
                assert_eq!(
                    st.design.tiers[5].constraint,
                    MeetConstraint::ScaleReference(0.9)
                );
            }

            let window = TestWindow::on(adoptable());
            wire(&window);
            put_pending(&window);
            window.ui.global::<TypedDrafts>().on_settle({
                let state = Rc::clone(&window.state);
                move || {
                    state
                        .borrow_mut()
                        .apply(Edit::SetGirdleDiameterMm {
                            girdle_diameter_mm: Some(8.0),
                        })
                        .expect("the edit applies");
                    0
                }
            });
            window.ui.global::<EditorModel>().invoke_optimize_apply();
            assert_eq!(window.message().1, "warning");
            let mut st = window.state.borrow_mut();
            st.undo().expect("the settled edit undoes");
            assert!(!st.history().can_undo(), "Apply committed nothing");
        });
    }
}
