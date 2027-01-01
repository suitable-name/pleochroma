//! "Adopt" (all/selected) and its inverse "Pin to mast".

use crate::gui::messages::MessageKind;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma::geometry::meet_solver::SolveStrategy;
use pleochroma_editor::{adoption::AdoptionBaseline, manipulate::text::pin_toast};
use slint::ComponentHandle;

use crate::{
    EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            callbacks::adoption_notice::{self, Adopted},
            stall_guard::stall_guard,
            state::EditorState,
            view::{
                SolidLastSolved, refresh_all_now, refresh_editor_panel_stale, submit_preview_replan,
            },
        },
        show_toast,
        solid_preview::preview_state::{LastSolved, SolidPreviewState},
    },
};

/// Adopts every tier that still has an unadopted `imported_meet`, as one undo step. It is a
/// single [`pleochroma_cut_core::Edit::Batch`] of per-tier
/// [`pleochroma_cut_core::Edit::SetConstraint`]s, like the one-tier "Adopt" in
/// `solve_actions`. Undo reverses it all, and only one re-solve runs. A no-op when nothing is
/// left to adopt.
///
/// It calls [`refresh_all_now`], not `refresh_editor_panel_stale`: every adopted tier gets a new
/// depth, so the whole design is solved again.
///
/// The meets the solver finds can land at other depths than the ones the tiers were pinned to.
/// [`adoption_notice::announce`] says how far, in the toast, once the design is solved.
///
/// Every block keeps one tier pinned to a depth, so the design keeps its solve: where every
/// pinned tier of a block has a meet to adopt, the first stays pinned, is not counted, and the
/// toast names it. When those are the only tiers left to adopt, the session refuses with the
/// reason, shown as an error toast.
///
/// Wired to `EditorModel.adopt_all()` (declared in `ui/models/editor.slint`). "Adopt All" in
/// the list menu of `ui/components/editor_tier_table/tier_table_toolbar.slint` calls it.
///
/// `pub(super)` since [`super::tier_list::setup_tier_list_callbacks`] is the one call site
/// that registers it.
pub(super) fn setup_adopt_all_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_adopt_all(move || {
        stall_guard("on_adopt_all", || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let mut st = state.borrow_mut();
            // The pinned depths, read before the edit replaces them.
            let baseline = AdoptionBaseline::capture(&st.design, None);
            // One `Edit::Batch` of `Edit::SetConstraint`s, or nothing when no tier
            // has an imported meet left -- `EditorSession::adopt_all_imported_meets`.
            match st.adopt_all_imported_meets() {
                Ok(0) => {}
                Ok(count) => {
                    let design = st.design.clone();
                    let generation = st.current_generation();
                    drop(st);
                    // Armed before the refresh, so the solve it runs delivers the notice and the
                    // adopted design is solved once.
                    adoption_notice::announce(
                        &ui,
                        design,
                        generation,
                        baseline,
                        Adopted::All(count),
                    );
                    refresh_all_now(&ui, &render_ctx, &state, false);
                }
                Err(e) => show_toast(&ui, &e.to_string(), MessageKind::Error),
            }
        });
    });
}

/// Like [`setup_adopt_all_callback`], but only for [`EditorState::multi_selected`]. Other pinned
/// tiers are left alone. It is one [`pleochroma_cut_core::Edit::Batch`], so the same single undo step and re-solve
/// apply. A no-op when the selection is empty or has nothing to adopt.
///
/// Wired to `EditorModel.adopt_selected()` (declared in `ui/models/editor.slint`). "Adopt Sel."
/// in the bar of `ui/components/editor_tier_table/tier_table_toolbar.slint` calls it.
///
/// `pub(super)` for the same reason as [`setup_adopt_all_callback`].
pub(super) fn setup_adopt_selected_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_adopt_selected(move || {
        stall_guard("on_adopt_selected", || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let mut st = state.borrow_mut();
            // The pinned depths of the selection, read before the edit replaces them.
            let baseline = AdoptionBaseline::capture(&st.design, Some(&st.multi_selected));
            // The same batch restricted to the multi-selection --
            // `EditorSession::adopt_selected_imported_meets`.
            match st.adopt_selected_imported_meets() {
                Ok(0) => {}
                Ok(count) => {
                    let design = st.design.clone();
                    let generation = st.current_generation();
                    drop(st);
                    // Armed before the refresh, as in "Adopt all".
                    adoption_notice::announce(
                        &ui,
                        design,
                        generation,
                        baseline,
                        Adopted::Selection(count),
                    );
                    refresh_all_now(&ui, &render_ctx, &state, false);
                }
                Err(e) => show_toast(&ui, &e.to_string(), MessageKind::Error),
            }
        });
    });
}

/// The inverse of "Adopt": Pin freezes the solved depth of a tier, read from the shared
/// `solid_last_solved` cache, as an anchor, and removes a target or a picked corner in the
/// same undo step ([`pleochroma_editor::EditorSession::pin_tier`]). This lets a cutter lock a
/// value the solver derived before optimizing the rest. If there is no usable solve for this
/// tier, nothing is pinned and a warning toast is shown. That covers an out-of-range index, an empty cache, a cache from an
/// older generation or another tier count (the table shows Pin buttons right after an edit),
/// and an estimated mast (see [`pinnable_mast`]).
///
/// It does not call `refresh_all`: the pinned value is what the last real solve produced, so
/// the UI updates from the cached solve, and the background dirty-set replan
/// (`submit_preview_replan`) confirms it.
///
/// Wired to `EditorModel.pin_to_mast(int)` (declared in `ui/models/editor.slint`). The per-row
/// "Pin" button in the tier table calls it.
///
/// `pub(super)` for the same reason as [`setup_adopt_all_callback`].
pub(super) fn setup_pin_to_mast_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let preview_state = Arc::clone(preview_state);
    let solid_last_solved = Arc::clone(solid_last_solved);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_pin_to_mast(move |index: i32| {
            stall_guard("on_pin_to_mast", || {
                let Some(ui) = ui_weak.upgrade() else {
                    return;
                };
                if !crate::gui::editor::drain_pending_edits(&ui) {
                    return;
                }
                let Ok(index) = usize::try_from(index) else {
                    return;
                };
                let mut st = state.borrow_mut();
                let mast = {
                    let cache = solid_last_solved
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    pinnable_mast(
                        cache.as_ref(),
                        st.current_generation(),
                        st.design.tiers.len(),
                        index,
                    )
                };
                let Some(mast) = mast else {
                    show_toast(
                        &ui,
                        "Wait for the current design to finish solving before pinning.",
                        MessageKind::Warning,
                    );
                    return;
                };
                let pinned = st.pin_tier(index, mast);
                match pinned {
                    Ok(Some(outcome)) => {
                        // The pinned mast is what the last real solve produced, so no
                        // full re-solve is needed. Only this tier changes: the UI updates
                        // from the cached solve (`refresh_editor_panel_stale` with
                        // `dirty = {index}`), and `resolve_dirty` confirms it in the background.
                        let dirty: BTreeSet<usize> = std::iter::once(index).collect();
                        refresh_editor_panel_stale(&ui, &render_ctx, &st, &dirty);
                        submit_preview_replan(
                            &ui,
                            &render_ctx,
                            &preview_state,
                            &solid_last_solved,
                            &st,
                            dirty,
                            false,
                        );
                        let text = pin_toast(&st.design, index, mast, outcome.replaced.as_ref());
                        show_toast(&ui, &text, MessageKind::Info);
                    }
                    Ok(None) => show_toast(
                        &ui,
                        "This tier is already pinned at this depth.",
                        MessageKind::Info,
                    ),
                    Err(e) => show_toast(&ui, &e.to_string(), MessageKind::Error),
                }
            });
        });
}

/// The mast of tier `index` from the last real solve, when it is safe to freeze.
///
/// `None` when there is no cache, when the cache belongs to another design `generation`
/// or another tier count (the design was edited since), when `index` is out of range, or
/// when the mast is only an estimate (`LeastSquaresFallback`) or a placeholder (`Failed`).
fn pinnable_mast(
    cache: Option<&LastSolved>,
    generation: u64,
    tier_count: usize,
    index: usize,
) -> Option<f64> {
    cache
        .filter(|held| held.generation == generation && held.masts.len() == tier_count)
        .and_then(|held| held.masts.get(index))
        .filter(|tier| {
            !matches!(
                tier.strategy,
                SolveStrategy::LeastSquaresFallback | SolveStrategy::Failed
            )
        })
        .map(|tier| tier.mast)
}

#[cfg(test)]
mod tests {
    use super::{pinnable_mast, setup_pin_to_mast_callback};
    use crate::{
        EditorModel,
        gui::{
            editor::callbacks::test_window::{TestWindow, round_brilliant},
            solid_preview::preview_state::LastSolved,
        },
    };
    use pleochroma::geometry::meet_solver::{MeetConstraint, SolveStrategy, SolvedTier};
    use pleochroma_cut_core::{
        ConstraintTier, Design, History, PreformSpec, ScheduleMeta, TierTarget,
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::EditorSession;
    use slint::ComponentHandle as _;

    const WAIT_TEXT: &str = "Wait for the current design to finish solving before pinning.";
    const ALREADY_TEXT: &str = "This tier is already pinned at this depth.";

    /// The round brilliant on a preform deep enough for every corner.
    fn deep_brilliant() -> Design {
        Design::new(
            PreformSpec::block(2.0, 1.0, 4.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        )
    }

    /// The window with Pin wired over `design`.
    fn pin_window(design: Design) -> TestWindow {
        let w = TestWindow::on(design);
        setup_pin_to_mast_callback(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
        w
    }

    /// Holds `masts` as the solve of the design of now.
    fn hold(w: &TestWindow, masts: &[SolvedTier]) {
        let generation = w.state.borrow().current_generation();
        *w.solid_last_solved.lock().expect("not poisoned") =
            Some(LastSolved::without_design(generation, masts.to_vec()));
    }

    fn said(text: &str, kind: &str) -> (String, String) {
        (text.to_owned(), kind.to_owned())
    }

    #[test]
    fn the_pin_button_replaces_a_picked_corner_and_a_target() {
        on_ui_thread(|| {
            let mut design = deep_brilliant();
            let table = design.tier_id_at(0).expect("the table has an id");
            design.girdle_diameter_mm = Some(6.5);
            design.tier_targets.insert(table, TierTarget::DepthMm(1.0));
            let w = pin_window(design);
            let corner = {
                let st = w.state.borrow();
                let solved = st.design.solve().expect("the design solves");
                st.design
                    .pick_corners(&solved, 6)
                    .expect("the stone closes")
                    .into_iter()
                    .find(|corner| corner.tiers == [4, 5])
                    .expect("the girdle and the pavilion main meet")
            };
            w.state
                .borrow_mut()
                .pick_meet_corner(6, &corner)
                .expect("the corner is offered");
            let mut masts = w.state.borrow().design.solve().expect("the design solves");
            masts[6].mast = 0.8123;
            hold(&w, &masts);
            let before = w.state.borrow().current_generation();

            w.ui.global::<EditorModel>().invoke_pin_to_mast(6);

            {
                let st = w.state.borrow();
                assert_eq!(
                    st.design.tiers[6].constraint,
                    MeetConstraint::ScaleReference(0.8123)
                );
                assert!(st.design.tier_meet_pick(6).is_none());
                assert!(st.current_generation() > before);
                assert_eq!(w.planned_generation(), st.current_generation());
            }
            assert_eq!(
                w.message(),
                said("Pinned Lower Girdle at 0.8123 (was: picked corner)", "info")
            );

            hold(&w, &masts);
            let before = w.state.borrow().current_generation();
            w.ui.global::<EditorModel>().invoke_pin_to_mast(0);
            {
                let st = w.state.borrow();
                assert_eq!(st.design.tier_target(0), None);
                assert!(st.current_generation() > before);
                assert_eq!(w.planned_generation(), st.current_generation());
            }
            let (text, kind) = w.message();
            assert!(text.ends_with("(was: cut to depth 1.00 mm)"), "{text}");
            assert_eq!(kind, "info");

            let mut st = w.state.borrow_mut();
            assert!(st.undo().expect("the second pin is undone").is_some());
            assert_eq!(st.design.tier_target(0), Some(TierTarget::DepthMm(1.0)));
            assert!(st.undo().expect("the first pin is undone").is_some());
            assert!(st.design.tier_meet_pick(6).is_some());
        });
    }

    #[test]
    fn a_pin_that_changes_nothing_says_so() {
        on_ui_thread(|| {
            let design = round_brilliant();
            let mut masts = design.solve().expect("every tier is pinned");
            masts[5].strategy = SolveStrategy::LeastSquaresFallback;
            let w = pin_window(design);
            hold(&w, &masts);
            let editor = w.ui.global::<EditorModel>();

            // A negative row says nothing, so it is asked for before any message is shown.
            let quiet = w.message();
            editor.invoke_pin_to_mast(-1);
            assert_eq!(w.message(), quiet);
            assert_eq!(w.state.borrow().history_position(), 0);

            editor.invoke_pin_to_mast(4);
            assert_eq!(w.message(), said(ALREADY_TEXT, "info"));
            assert_eq!(w.state.borrow().history_position(), 0);

            editor.invoke_pin_to_mast(5);
            assert_eq!(w.message(), said(WAIT_TEXT, "warning"));
            assert_eq!(w.state.borrow().history_position(), 0);
        });
    }

    #[test]
    fn a_pin_that_replaces_only_a_depth_names_no_earlier_rule() {
        on_ui_thread(|| {
            let design = round_brilliant();
            let mut masts = design.solve().expect("every tier is pinned");
            masts[4].mast = 0.95;
            let w = pin_window(design);
            hold(&w, &masts);

            w.ui.global::<EditorModel>().invoke_pin_to_mast(4);

            assert_eq!(w.message(), said("Pinned Girdle at 0.9500", "info"));
            assert_eq!(w.state.borrow().history_position(), 1);
        });
    }

    #[test]
    fn a_refused_pin_says_why_and_changes_nothing() {
        on_ui_thread(|| {
            let mut design = round_brilliant();
            let mut masts = design.solve().expect("every tier is pinned");
            masts[6].mast = 0.7;
            let relation = design
                .parse_relation("[Crown Main] + 60")
                .expect("the text is a relation");
            let upper_girdle = design.tier_id_at(3).expect("the tier has an id");
            design.tier_relations.insert(upper_girdle, relation);
            let refusal = EditorSession::with_history(design.clone(), History::new())
                .pin_tier(6, 0.7)
                .expect_err("the relation cannot hold")
                .to_string();
            let w = pin_window(design);
            hold(&w, &masts);
            let before = w.state.borrow().design.clone();

            w.ui.global::<EditorModel>().invoke_pin_to_mast(6);

            assert_eq!(w.message(), said(&refusal, "error"));
            assert!(w.state.borrow().design == before, "nothing changed");
            assert_eq!(w.state.borrow().history_position(), 0);
        });
    }

    fn tier(mast: f64, strategy: SolveStrategy) -> SolvedTier {
        SolvedTier {
            mast,
            strategy,
            detail: String::new(),
        }
    }

    fn cache(generation: u64) -> LastSolved {
        LastSolved::without_design(
            generation,
            vec![
                tier(1.5, SolveStrategy::DependencyOrder),
                tier(2.5, SolveStrategy::LeastSquaresFallback),
                tier(3.5, SolveStrategy::Failed),
                tier(4.5, SolveStrategy::ScaleReference),
                tier(5.5, SolveStrategy::JointGroup),
            ],
        )
    }

    #[test]
    fn a_current_solved_tier_pins_its_mast() {
        let cache = cache(7);
        assert_eq!(pinnable_mast(Some(&cache), 7, 5, 0), Some(1.5));
        assert_eq!(pinnable_mast(Some(&cache), 7, 5, 3), Some(4.5));
        assert_eq!(pinnable_mast(Some(&cache), 7, 5, 4), Some(5.5));
    }

    #[test]
    fn a_stale_generation_pins_nothing() {
        let cache = cache(7);
        assert_eq!(pinnable_mast(Some(&cache), 8, 5, 0), None);
    }

    #[test]
    fn a_different_tier_count_pins_nothing() {
        let cache = cache(7);
        assert_eq!(pinnable_mast(Some(&cache), 7, 4, 0), None);
        assert_eq!(pinnable_mast(Some(&cache), 7, 6, 0), None);
    }

    #[test]
    fn estimated_and_failed_masts_are_not_pinned() {
        let cache = cache(7);
        assert_eq!(pinnable_mast(Some(&cache), 7, 5, 1), None);
        assert_eq!(pinnable_mast(Some(&cache), 7, 5, 2), None);
    }

    #[test]
    fn no_cache_or_an_out_of_range_index_pins_nothing() {
        let cache = cache(7);
        assert_eq!(pinnable_mast(None, 7, 5, 0), None);
        assert_eq!(pinnable_mast(Some(&cache), 7, 5, 5), None);
    }
}
