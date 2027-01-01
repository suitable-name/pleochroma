//! The editor group's smaller `setup_*` wirings: the solve-cancel button and the tier-cutoff
//! slider's replan queue. Each registers its Slint callbacks on the
//! `EditorModel`/`SolidPreviewModel` globals and is called once from
//! [`super::setup_editor_callbacks`].

use super::{auto_solve, edit_intent, stall_guard, state::EditorState, view};
use crate::{
    MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        render::camera_lighting::resubmit_at_current_pose,
        solid_preview::{
            cut_slider::{self, MODEL_FINISHED},
            preview_state::SolidPreviewState,
        },
        tutorial_events::raise,
        view_modes::EditViewMode,
    },
};
use pleochroma_editor::{
    edit_intent::DRAIN_INTERVAL,
    guide::viewing_events::{DIAGRAM_PANEL_ENLARGED, cut_slider_event},
};
use slint::ComponentHandle as _;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
};

/// Wires the Solve cancel button (`EditorModel.solve_cancel`).
///
/// It hands the button's press to `auto_solve::cancel_solve`, which the chip on the status
/// strip calls too.
pub(super) fn setup_solve_cancel_callback(ui: &MainWindow) {
    let ui_weak = ui.as_weak();
    ui.global::<crate::EditorModel>().on_solve_cancel(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        auto_solve::cancel_solve(&ui);
    });
}

/// What one Cut slider replan needs, shared by the queue's drain and its retries.
struct CutReplan {
    ui_weak: slint::Weak<MainWindow>,
    state: Rc<RefCell<EditorState>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    preview_state: Arc<SolidPreviewState>,
    solid_last_solved: view::SolidLastSolved,
}

/// Submits the replan a moved Cut slider (or a changed enlarged panel) asks for. The
/// editor state is only borrowed, never held across a Slint call that can re-enter; when
/// a writer holds it, this tries again on the queue's own 16 ms beat until
/// `retries_left` runs out.
fn run_cut_replan(replan: &Rc<CutReplan>, retries_left: u8) {
    let Some(ui) = replan.ui_weak.upgrade() else {
        return;
    };
    let Ok(st) = replan.state.try_borrow() else {
        if let Some(next) = cut_slider::retries_after_busy(retries_left) {
            let again = Rc::clone(replan);
            slint::Timer::single_shot(DRAIN_INTERVAL, move || run_cut_replan(&again, next));
        }
        return;
    };
    view::submit_preview_replan(
        &ui,
        &replan.render_ctx,
        &replan.preview_state,
        &replan.solid_last_solved,
        &st,
        std::collections::BTreeSet::new(),
        false,
    );
}

crate::gui::window_local::window_local! {
    /// The Cut slider's replan, for [`replan_cut_for_view`]. Weak: the slider's queue owns it.
    static VIEW_REPLAN: std::rc::Weak<CutReplan>, holds: |_| false;
}

/// Whether a switch to `view` must plan the cut again. The Diagram plans the finished stone
/// whatever the slider says, so the stone held after an edit made there is not the cut.
fn view_switch_needs_replan(view: EditViewMode, cutoff: i32, shows_editor_design: bool) -> bool {
    view != EditViewMode::Diagram && cutoff != MODEL_FINISHED && shows_editor_design
}

/// The view mode changed: plans the Cut slider's cut again when the new view needs it
/// ([`view_switch_needs_replan`]). Call it without holding the render context.
pub(in crate::gui) fn replan_cut_for_view(ui: &MainWindow) {
    let solid = ui.global::<crate::SolidPreviewModel>();
    let view = EditViewMode::from_raw(solid.get_view_mode());
    let shown = ui
        .global::<crate::ViewportModel>()
        .get_shows_editor_design();
    if view_switch_needs_replan(view, solid.get_tier_cutoff(), shown)
        && let Some(replan) = VIEW_REPLAN.peek(std::rc::Weak::upgrade)
    {
        run_cut_replan(&replan, cut_slider::REPLAN_RETRIES);
    }
}

/// Redraws the Solid viewport when the high-contrast preference switches, so the diagram
/// takes the other palette at once instead of at the next edit. The plan worker reads the
/// flag itself, so this only asks for a replan of the committed design with an empty dirty
/// set (the solve is reused). A picture of another stone (a library row, a render job) has no
/// plan to make again: it is redrawn at its pose, and the render worker reads the flag too.
/// The sink's first call happens while it registers and is not a switch. It holds weak handles
/// to the window and the editor state, and unregisters (returns `false`) once either is gone.
fn register_theme_replan(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &view::SolidLastSolved,
) {
    let ui_weak = ui.as_weak();
    let state_weak = Rc::downgrade(state);
    let render_ctx = Arc::clone(render_ctx);
    let preview_state = Arc::clone(preview_state);
    let solid_last_solved = Arc::clone(solid_last_solved);
    let registered = std::cell::Cell::new(false);
    crate::gui::preferences::register_theme_sink(move |_| {
        let (Some(ui), Some(state)) = (ui_weak.upgrade(), state_weak.upgrade()) else {
            return false;
        };
        if !registered.replace(true) {
            return true;
        }
        if ui
            .global::<crate::ViewportModel>()
            .get_shows_editor_design()
        {
            let replan = Rc::new(CutReplan {
                ui_weak: ui_weak.clone(),
                state,
                render_ctx: Arc::clone(&render_ctx),
                preview_state: Arc::clone(&preview_state),
                solid_last_solved: Arc::clone(&solid_last_solved),
            });
            run_cut_replan(&replan, cut_slider::REPLAN_RETRIES);
        } else {
            let ctx = render_ctx.lock().unwrap_or_else(PoisonError::into_inner);
            resubmit_at_current_pose(&ui, &ctx, &preview_state);
        }
        true
    });
}

/// Redraws the preview when the tier-cutoff slider moves, and when the Diagram's enlarged
/// panel changes (`on_diagram_enlarged_panel_changed`, same queue). A move by the program
/// (`on_tier_cutoff_moved`) shares the queue but raises no lesson event.
///
/// The slider's own `changed(value)` callback is the cutter's move. It fires on a drag, a
/// keyboard nudge or a click, not when a tier push moves the bound value. Changing how much of
/// the schedule is drawn leaves the design as it is, so the solve is reused and only the plane
/// arrangement is rebuilt. That is an empty `dirty` set with `force_full_solve: false`.
///
/// This handler uses `try_borrow`. A tick that finds the editor state borrowed is retried a few
/// ticks later ([`cut_slider::retries_after_busy`]). A writer that holds the state for longer
/// (a blocking file dialog) submits its own replan on the way out, reading the slider fresh.
///
/// A `changed(value)` tick fires on every pixel of a drag. Each one posts an
/// [`edit_intent::EditIntent::CutOff`] into a queue built once here, which coalesces them
/// (see [`edit_intent::EditIntentQueue`]). This avoids calling [`view::submit_preview_replan`]
/// per tick, which clones the whole `Design`, so a drag pays for at most one replan per tick.
pub(super) fn setup_tier_cutoff_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &view::SolidLastSolved,
) {
    let replan = Rc::new(CutReplan {
        ui_weak: ui.as_weak(),
        state: Rc::clone(state),
        render_ctx: Arc::clone(render_ctx),
        preview_state: Arc::clone(preview_state),
        solid_last_solved: Arc::clone(solid_last_solved),
    });
    register_theme_replan(ui, state, render_ctx, preview_state, solid_last_solved);
    VIEW_REPLAN.set(Rc::downgrade(&replan));
    let intent_queue = edit_intent::EditIntentQueue::new(move |_intent| {
        run_cut_replan(&replan, cut_slider::REPLAN_RETRIES);
    });
    // The diagram's enlarged-panel choice (`SolidPreviewModel.diagram_enlarged_panel`)
    // is read by the plan worker just like the tier cutoff, and changing it alone
    // redraws nothing, so it shares this queue: the drain ignores the intent's
    // payload and `submit_preview_replan` reads every property fresh. Raised for a
    // pill click, a double-click and Escape alike (`changed diagram_enlarged_panel`
    // in `models/solid_preview.slint`).
    let enlarged_queue = Rc::clone(&intent_queue);
    let ui_weak_enlarged = ui.as_weak();
    ui.global::<crate::SolidPreviewModel>()
        .on_diagram_enlarged_panel_changed(move || {
            stall_guard::stall_guard("on_diagram_enlarged_panel_changed", || {
                let Some(ui) = ui_weak_enlarged.upgrade() else {
                    return;
                };
                let model = ui.global::<crate::SolidPreviewModel>();
                let count = model.get_tier_cutoff();
                enlarged_queue.post(edit_intent::EditIntent::CutOff { count });
                // A tutorial step may wait for a panel to be enlarged (not for it to go
                // back to all three).
                if model.get_diagram_enlarged_panel() >= 0 {
                    raise(&ui, DIAGRAM_PANEL_ENLARGED);
                }
            });
        });
    // A move by the program shares the queue and tells the lessons nothing.
    let moved_queue = Rc::clone(&intent_queue);
    let ui_weak_moved = ui.as_weak();
    ui.global::<crate::SolidPreviewModel>()
        .on_tier_cutoff_moved(move || {
            stall_guard::stall_guard("on_tier_cutoff_moved", || {
                let Some(ui) = ui_weak_moved.upgrade() else {
                    return;
                };
                let count = ui.global::<crate::SolidPreviewModel>().get_tier_cutoff();
                moved_queue.post(edit_intent::EditIntent::CutOff { count });
            });
        });
    let ui_weak = ui.as_weak();
    ui.global::<crate::SolidPreviewModel>()
        .on_tier_cutoff_changed(move || {
            stall_guard::stall_guard("on_tier_cutoff_changed", || {
                let Some(ui) = ui_weak.upgrade() else {
                    return;
                };
                let count = ui.global::<crate::SolidPreviewModel>().get_tier_cutoff();
                intent_queue.post(edit_intent::EditIntent::CutOff { count });
                // A tutorial step may wait for the slider to reach the rough, a step in
                // between, or the finished stone.
                raise(&ui, cut_slider_event(count));
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::solid_preview::preview_state::{LastSolved, PreviewFrame, PreviewSink};
    use pleochroma_cut_core::{ConstraintTier, Design, History, PreformSpec, ScheduleMeta};
    use pleochroma_cut_ui_units::{Calls, on_ui_thread, pump};
    use pleochroma_editor::EditorSession;
    use std::{sync::mpsc, time::Duration};

    #[test]
    fn a_view_switch_after_the_release_plans_nothing() {
        use crate::bridge::render_thread::PlanesOwner;
        use crate::gui::{
            editor::finished_stone::push_viewport_owner,
            window_local::{registered, release_all},
        };

        struct NullSink;
        impl PreviewSink for NullSink {
            fn apply(&self, _: PreviewFrame) {}
        }

        on_ui_thread(|| {
            release_all();
            let ui = MainWindow::new().expect("the window is built");
            let replan = Rc::new(CutReplan {
                ui_weak: ui.as_weak(),
                state: Rc::new(RefCell::new(EditorState::fresh())),
                render_ctx: Arc::default(),
                preview_state: SolidPreviewState::new(Arc::new(NullSink)),
                solid_last_solved: Arc::default(),
            });
            VIEW_REPLAN.set(Rc::downgrade(&replan));
            assert!(registered().iter().any(|name| name.ends_with("setup VIEW_REPLAN")));
            assert!(VIEW_REPLAN.peek(std::rc::Weak::upgrade).is_some());
            assert_eq!(Rc::strong_count(&replan), 1);

            let solid = ui.global::<crate::SolidPreviewModel>();
            solid.set_view_mode(EditViewMode::Solid.raw());
            solid.set_tier_cutoff(1);
            push_viewport_owner(&ui, PlanesOwner::Editor { generation: 0 });
            release_all();
            assert_eq!(Rc::weak_count(&replan), 0);
            replan_cut_for_view(&ui);
            assert_eq!(registered(), [] as [&str; 0]);
            assert_eq!(Rc::strong_count(&replan), 1);

            VIEW_REPLAN.set(Rc::downgrade(&replan));
            assert_eq!(Rc::strong_count(&replan), 1);
            drop(replan);
            assert!(VIEW_REPLAN.peek(std::rc::Weak::upgrade).is_none());
            release_all();
        });
    }

    /// Counts of both slider callbacks of `ui`, as `(moved, changed)`.
    fn slider_calls(ui: &MainWindow) -> (Calls<()>, Calls<()>) {
        let solid = ui.global::<crate::SolidPreviewModel>();
        let (moved, changed) = (Calls::default(), Calls::default());
        let sink = moved.sink();
        solid.on_tier_cutoff_moved(move || sink(()));
        let sink = changed.sink();
        solid.on_tier_cutoff_changed(move || sink(()));
        (moved, changed)
    }

    /// A sink that hands every frame to the test.
    struct FrameSink(Mutex<mpsc::Sender<PreviewFrame>>);

    impl PreviewSink for FrameSink {
        fn apply(&self, frame: PreviewFrame) {
            // A closed receiver means the test is over.
            let _closed = self
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .send(frame);
        }
    }

    /// Wires the slider of `ui` over the standard round brilliant with solved masts and
    /// returns the frames it plans.
    fn wire_slider_on_brilliant(ui: &MainWindow) -> mpsc::Receiver<PreviewFrame> {
        ui.global::<crate::SolidPreviewModel>().set_viewport_width(640.0);
        ui.global::<crate::SolidPreviewModel>().set_viewport_height(480.0);
        ui.global::<crate::ViewportModel>().set_view_owner(1);
        let mut design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        design.material.name = Some("Diamond".to_owned());
        let session = EditorSession::with_history(design, History::new());
        let state = Rc::new(RefCell::new(EditorState::fresh_from_session(session)));
        let solved_last: view::SolidLastSolved = Arc::default();
        {
            let state = state.borrow();
            let masts = state.design.solve().expect("every tier is pinned");
            let held = LastSolved::for_design(
                state.current_generation(),
                masts,
                Arc::new(state.design.clone()),
            );
            *solved_last.lock().unwrap_or_else(PoisonError::into_inner) = Some(held);
        }
        let render_ctx = Arc::new(Mutex::new(RenderContext {
            width: 640,
            height: 480,
            material_name: "Diamond".to_owned(),
            ..RenderContext::default()
        }));
        let (sender, frames) = mpsc::channel();
        let preview_state = SolidPreviewState::new(Arc::new(FrameSink(Mutex::new(sender))));
        setup_tier_cutoff_callback(ui, &state, &render_ctx, &preview_state, &solved_last);
        frames
    }

    #[test]
    fn a_move_by_the_program_replans_and_tells_no_lesson() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let frames = wire_slider_on_brilliant(&ui);

            let guide = ui.global::<crate::GuideModel>();
            guide.set_open(true);
            let events: Calls<slint::SharedString> = Calls::default();
            guide.on_event(events.sink());
            // One frame is asked for per turn: it arrives, and no second planned one.
            let one_frame = || {
                pump(16);
                let next_planned = |bound: Duration| loop {
                    match frames.recv_timeout(bound) {
                        Ok(frame) if frame.planned => break true,
                        Ok(_) => {}
                        Err(_) => break false,
                    }
                };
                assert!(next_planned(Duration::from_secs(20)), "a frame arrives");
                assert!(!next_planned(Duration::from_millis(300)), "only one frame");
            };

            let solid = ui.global::<crate::SolidPreviewModel>();
            solid.set_tier_cutoff(3);
            solid.invoke_tier_cutoff_moved();
            one_frame();
            assert_eq!(events.take(), [] as [slint::SharedString; 0]);

            solid.invoke_tier_cutoff_changed();
            one_frame();
            let step = [slint::SharedString::from(cut_slider_event(3))];
            assert_eq!(events.take(), step);

            solid.invoke_tier_cutoff_moved();
            solid.invoke_tier_cutoff_changed();
            one_frame();
            assert_eq!(events.take(), step);
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn the_diagram_puts_the_slider_on_finished_without_the_cutter() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let (moved, changed) = slider_calls(&ui);
            let solid = ui.global::<crate::SolidPreviewModel>();
            solid.set_cut_step_count(8);
            pump(0);
            // (cutoff, new view) -> (cutoff, handle, moved, changed)
            for (row, (cutoff, view, after, handle, moves)) in [
                (3, 3, -1, 8.0_f32, 1),
                (-1, 3, -1, 2.0, 0),
                (3, 1, 3, 2.0, 0),
            ]
            .into_iter()
            .enumerate()
            {
                solid.set_view_mode(0);
                pump(0);
                solid.set_tier_cutoff(cutoff);
                solid.set_cut_position(2.0);
                let _ = (moved.take(), changed.take());
                solid.set_view_mode(view);
                pump(0);
                assert_eq!(solid.get_tier_cutoff(), after, "row {row}");
                assert_eq!(solid.get_cut_position().to_bits(), handle.to_bits(), "row {row}");
                assert_eq!(moved.take().len(), moves, "row {row}");
                assert!(changed.take().is_empty(), "row {row}");
            }

            // "Show finished" is a press by the cutter.
            solid.set_view_mode(0);
            pump(0);
            solid.set_tier_cutoff(3);
            let _ = (moved.take(), changed.take());
            solid.invoke_show_finished();
            assert_eq!(solid.get_tier_cutoff(), -1);
            assert_eq!(changed.take().len(), 1);
            assert_eq!(moved.take(), [] as [(); 0]);
        });
    }

    #[test]
    fn only_a_cut_stone_outside_the_diagram_is_planned_again_on_a_view_switch() {
        let needs = view_switch_needs_replan;
        assert!(needs(EditViewMode::Solid, 1, true));
        assert!(!needs(EditViewMode::Diagram, 1, true));
        assert!(!needs(EditViewMode::Solid, MODEL_FINISHED, true));
        assert!(!needs(EditViewMode::Solid, 1, false));
    }
}
