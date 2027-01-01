//! UI-thread publication of completed solid preview frames.

use std::sync::{Arc, Mutex};

use pleochroma::geometry::meet_solver::SolvedTier;

use crate::{MainWindow, bridge::render_thread::RenderContext};

use super::{
    auto_solve, baseline, manipulate,
    view::{self, PanelLook, SolvedPanel},
};

/// Called from `gui::solid_sink::SlintSolidSink::apply` once a solid-preview frame lands.
///
/// It names `generation` (that frame's own
/// `solid_preview::preview_state::PreviewFrame::generation`), `solved` (its masts) and `panel`,
/// what the plan worker built from them. A no-op without a panel, and when `generation` no
/// longer names the live design -- see [`auto_solve::take_matching_design`]'s own doc comment
/// for the exact staleness check. Otherwise [`view::push_solved_panel`] shows the panel, so
/// this call works nothing out.
///
/// A panel made with other materials than the window has now is built again on the solve
/// worker from these masts (`auto_solve::rebuild_for_the_look`).
///
/// With Auto-Solve Off a "stale" design is not marked solved by a frame (it pushes nothing and
/// returns `false`, see [`auto_solve::preview_may_push_status`]); only Solve does.
///
/// Returns whether the rows were pushed. `false` means the frame changed nothing: it built no
/// panel, or the design stash is taken by the FIRST frame with a panel of a generation to
/// land, so a second one of the same generation pushes no rows, and neither does a frame of a
/// design the editor has left. The caller must record only frames that return `true` as having
/// shown anything.
pub fn apply_matching_preview_frame(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    generation: u64,
    solved: &[SolvedTier],
    panel: Option<SolvedPanel>,
) -> bool {
    // The job of this generation landed for the live design (the UI harness matches it with the
    // generation its action produced), with a panel or without.
    #[cfg(feature = "ui-harness")]
    if names_the_open_design(generation)
        && auto_solve::design_of_generation(generation).is_some()
    {
        crate::harness_support::note_preview_job_landed(generation);
    }
    let same_look = panel
        .as_ref()
        .is_some_and(|panel| PanelLook::of(&RenderContext::lock(render_ctx)).is(&panel.look));
    // Asked before the design is taken from the stash: the plan behind a frame without a
    // panel still finds it.
    let Some(panel) = panel else {
        return false;
    };
    let Some(design) = auto_solve::take_matching_design(generation) else {
        return false;
    };
    // A frame planned before an edit that left the stone as it is describes the live design;
    // what is filed from here on goes under the number the live design has.
    let live = auto_solve::generation_now(generation);
    // Harness seam: the frame pushes no rows while a scenario holds them.
    #[cfg(feature = "ui-harness")]
    if crate::harness_support::preview_rows_held() {
        return false;
    }
    match panel_landing(true, auto_solve::preview_may_push_status(ui), same_look) {
        // Auto-Solve Off: only the picture takes the frame (no rows, and the Baseline strip
        // scores real solves only, so it never scores a design the table still calls "Not
        // solved").
        PanelLanding::Leave => false,
        PanelLanding::Show => {
            view::push_solved_panel(ui, &design, solved, panel, live);
            // Feeds the Baseline strip with these masts, which a synchronous solve and every
            // replan publish through here (it scores them, never solves).
            baseline::on_solved(&design, solved, live);
            true
        }
        PanelLanding::Rebuild => {
            let request =
                auto_solve::editor_state().and_then(|state| auto_solve::live_request(&state));
            auto_solve::rebuild_for_the_look(ui, render_ctx, request, Some(solved.to_vec()));
            false
        }
    }
}

/// Whether `generation` is that of the design that is open; a held state counts as yes.
#[cfg(feature = "ui-harness")]
fn names_the_open_design(generation: u64) -> bool {
    let live = auto_solve::generation_now(generation);
    auto_solve::editor_state().is_none_or(|state| {
        state
            .try_borrow()
            .ok()
            .is_none_or(|state| state.current_generation() == live)
    })
}

/// What becomes of the panel of a landed frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PanelLanding {
    /// The rows stay as they are.
    Leave,
    /// The panel is shown.
    Show,
    /// The panel is built again, in the look of now.
    Rebuild,
}

/// `may_push`: `preview_may_push_status`. `same_look`: the panel's look is the window's.
const fn panel_landing(has_panel: bool, may_push: bool, same_look: bool) -> PanelLanding {
    if !has_panel || !may_push {
        PanelLanding::Leave
    } else if same_look {
        PanelLanding::Show
    } else {
        PanelLanding::Rebuild
    }
}

/// The number the live design has for the stone of `generation` (see
/// `auto_solve::generation_now`): the sink compares and files a frame's masts under it.
///
/// `pub` because `gui::solid_sink::SlintSolidSink::apply` lives outside this module.
#[must_use]
pub fn generation_now(generation: u64) -> u64 {
    auto_solve::generation_now(generation)
}

/// Runs on the UI thread after every solid-preview frame has been stored (its pick
/// buffer, `SolidPickState::geometry` and the pushed images); the manipulation
/// handles refresh from here (see `manipulate::on_frame_landed`: a few locks, one cached
/// `FacetMap`, and only projections while the design stays the same).
///
/// `planned` is `PreviewFrame::planned`: only a planned provisional frame answers a provisional
/// replan, a camera-follow frame carrying the same tag does not.
///
/// `generation` is the landed frame's own generation
/// (`PreviewFrame::generation`): a frame of the COMMITTED design landing while a
/// provisional slice is on screen has replaced the provisional picture, and the Slice
/// tool re-renders it (or, when the design moved on, discards the slice).
///
/// `pub` because its caller, `gui::solid_sink::SlintSolidSink::apply`, lives in `gui`,
/// outside this module.
pub fn on_solid_frame_landed(ui: &MainWindow, generation: u64, planned: bool) {
    manipulate::on_frame_landed(ui, generation, planned);
}

/// The picture asked for could not be drawn: the handles of the stone on screen go. Not a
/// landed frame, so the Slice tool is not told that its picture arrived.
///
/// `pub` because `gui::solid_sink` lives outside this module.
pub fn on_solid_picture_failed(ui: &MainWindow) {
    manipulate::on_picture_failed(ui);
}

/// Whether a solid-preview frame stamped `generation` describes the COMMITTED design
/// and so may update `solid_last_solved`, the tier table and the path tracer's planes.
///
/// The editor's rule: `false` only for the Slice tool's reserved provisional tags
/// (`ProvisionalSlice::generation`), whose frames show a design that is not (yet) the
/// committed one. Public because `gui::solid_sink::SlintSolidSink::apply` lives outside
/// this module.
pub use pleochroma_editor::manipulate::provisional::frame_updates_mast_cache;

/// The design the solve of `generation` ran against, while the editor still knows it (see
/// `auto_solve::design_of_generation`): the sink files it with the masts in `solid_last_solved`.
///
/// `pub` because `gui::solid_sink::SlintSolidSink::apply` lives outside this module.
#[must_use]
pub fn design_of_generation(generation: u64) -> Option<Arc<pleochroma_cut_core::Design>> {
    auto_solve::design_of_generation(generation)
}

/// Hands the Slice tool the solved masts of a provisional frame stamped `generation` -- the
/// sink keeps them out of `solid_last_solved`, but the provisional tier's outline and
/// handles need them. A no-op without a provisional slice, and for a frame whose tag names an
/// older revision of the provisional design than the one on screen now.
///
/// `pub` because `gui::solid_sink::SlintSolidSink::apply` lives outside this module.
pub fn note_provisional_frame_masts(generation: u64, masts: Vec<SolvedTier>) {
    manipulate::note_provisional_masts(generation, masts);
}

/// Hands the Slice tool the plane arrangement a provisional-generation frame was drawn
/// from, so later camera / view-mode / background-solve redraws (which reproject the
/// committed planes) keep drawing the provisional facet. A no-op without a provisional
/// slice, and for planes that do not match the provisional design.
///
/// `pub` because `gui::solid_sink::SlintSolidSink::apply` lives outside this module.
pub fn note_provisional_frame_planes(generation: u64, planes: &[(glam::Vec3, f32)]) {
    manipulate::note_provisional_planes(generation, planes);
}

#[cfg(test)]
mod tests {
    use super::{PanelLanding, apply_matching_preview_frame, panel_landing};
    use crate::{
        EditorModel, MainWindow, SolverState,
        bridge::render_thread::RenderContext,
        gui::editor::{
            auto_solve, baseline,
            callbacks::test_window::{TestWindow, round_brilliant},
            state::EditorState,
            view::{PanelLook, SolvedPanel, ToolCheck},
        },
    };
    use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
    use pleochroma_cut_core::{ConstraintTier, Design, History, PreformSpec, ScheduleMeta};
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::EditorSession;
    use slint::{ComponentHandle as _, Model as _};
    use std::{
        cell::RefCell,
        collections::BTreeSet,
        rc::Rc,
        sync::{Arc, Mutex, TryLockError},
    };

    /// The panel of `design` in the look of `ctx`.
    fn panel_for(design: &Design, solved: &[SolvedTier], ctx: &Mutex<RenderContext>) -> SolvedPanel {
        let look = PanelLook::of(&RenderContext::lock(ctx));
        SolvedPanel::of(design, solved, &look, ToolCheck::Now, &|| false)
            .expect("nothing stops it")
    }

    #[test]
    fn a_panel_is_left_shown_or_built_again() {
        for may_push in [false, true] {
            for same_look in [false, true] {
                assert_eq!(
                    panel_landing(false, may_push, same_look),
                    PanelLanding::Leave
                );
            }
        }
        assert_eq!(panel_landing(true, false, false), PanelLanding::Leave);
        assert_eq!(panel_landing(true, false, true), PanelLanding::Leave);
        assert_eq!(panel_landing(true, true, true), PanelLanding::Show);
        assert_eq!(panel_landing(true, true, false), PanelLanding::Rebuild);
    }

    #[test]
    fn a_frame_without_a_panel_leaves_the_design_for_the_next_one() {
        on_ui_thread(|| {
            let w = TestWindow::on(round_brilliant());
            auto_solve::stash_editor_state(&w.state);
            baseline::setup_baseline(&w.ui, &w.state, &w.render_ctx);
            w.ui.global::<EditorModel>().set_auto_solve_budget_ms(60_000);
            let design = w.state.borrow().design.clone();
            let generation = w.state.borrow().current_generation();
            let solved = design.solve().expect("it solves");
            auto_solve::stash_current_design(generation, Arc::new(design.clone()));
            #[cfg(feature = "ui-harness")]
            let landed = crate::harness_support::preview_jobs_landed();

            let land = |panel| {
                apply_matching_preview_frame(&w.ui, &w.render_ctx, generation, &solved, panel)
            };
            assert!(!land(None));
            assert!(auto_solve::design_of_generation(generation).is_some());
            assert!(baseline::solved_masts(generation).is_none());
            assert!(land(Some(panel_for(&design, &solved, &w.render_ctx))));
            let rows = w.ui.global::<EditorModel>().get_tiers();
            assert_eq!(rows.row_count(), 8);
            assert!(rows.iter().all(|row| row.mast != "-"), "the masts are shown");
            assert_eq!(baseline::solved_masts(generation), Some(solved.clone()));
            #[cfg(feature = "ui-harness")]
            assert_eq!(crate::harness_support::preview_jobs_landed(), landed + 2);
        });
    }

    /// A landed frame reads the two material lists of the context themselves, also after
    /// another thread panicked with the lock, and holds no lock afterwards.
    #[test]
    fn a_landed_frame_takes_the_contexts_own_lists() {
        let ctx = Mutex::new(RenderContext {
            custom_materials: Arc::new(vec![GemMaterial::sapphire()]),
            custom_material_specific_gravity: Arc::new(vec![("Sapphire".to_owned(), 4.0)]),
            ..RenderContext::default()
        });
        let shared = || {
            let look = PanelLook::of(&RenderContext::lock(&ctx));
            assert!(
                !matches!(ctx.try_lock(), Err(TryLockError::WouldBlock)),
                "the lock is released"
            );
            let held = ctx.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            assert!(Arc::ptr_eq(&look.custom, &held.custom_materials));
            assert!(Arc::ptr_eq(
                &look.custom_sg,
                &held.custom_material_specific_gravity
            ));
            drop(held);
        };
        shared();
        std::thread::scope(|scope| {
            let poisoner = scope.spawn(|| {
                let _held = ctx.lock();
                panic!("poison");
            });
            assert!(poisoner.join().is_err());
        });
        assert!(ctx.is_poisoned());
        shared();
    }

    /// A frame marks the rows with the ticks of the moment it lands, and a frame that pushes
    /// nothing leaves them.
    #[test]
    fn ticks_made_while_a_picture_is_under_way_stay() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let design = Design::new(
                PreformSpec::block(2.0, 1.0, 2.0),
                ScheduleMeta::standard_round_brilliant(),
                ConstraintTier::standard_round_brilliant(),
            );
            let state = Rc::new(RefCell::new(EditorState::fresh_from_session(
                EditorSession::with_history(design, History::new()),
            )));
            auto_solve::stash_editor_state(&state);
            let generation = state.borrow().current_generation();
            auto_solve::stash_current_design(generation, Arc::new(state.borrow().design.clone()));
            state.borrow_mut().multi_selected = BTreeSet::from([1, 2]);
            let solved = state.borrow().design.solve().expect("the template solves");
            let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
            let land = || {
                let design = state.borrow().design.clone();
                let panel = panel_for(&design, &solved, &render_ctx);
                apply_matching_preview_frame(&ui, &render_ctx, generation, &solved, Some(panel))
            };
            let ticked = || {
                let model = ui.global::<EditorModel>();
                let rows: Vec<usize> = model
                    .get_tiers()
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| row.multi_selected)
                    .map(|(place, _)| place)
                    .collect();
                (rows, model.get_multi_selected_count())
            };

            assert!(land());
            assert_eq!(ticked(), (vec![1, 2], 2));
            assert!(!land(), "the first frame took the stash");
            assert_eq!(ticked(), (vec![1, 2], 2));

            auto_solve::stash_current_design(generation, Arc::new(state.borrow().design.clone()));
            let model = ui.global::<EditorModel>();
            model.set_auto_solve_budget_ms(0);
            model.set_solve_state(SolverState::Stale);
            state.borrow_mut().multi_selected = BTreeSet::from([3]);
            assert!(!land(), "a frame does not mark a stale design solved");
            assert_eq!(ticked(), (vec![1, 2], 2));
        });
    }
}
