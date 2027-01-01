//! What the user does in pick mode: hovering, clicking, the arrow keys, Enter and the Clear
//! button of the Meet Point row, and the wiring of those callbacks.

use crate::gui::messages::MessageKind;
use super::{
    end_mode, is_armed, leave,
    rings::{now_of, sync_lit},
    toggled,
};
use crate::{
    EditorModel, MainWindow, ManipulateModel, SolidPreviewModel,
    gui::{
        editor::{
            callbacks::pick_scale,
            manipulate::{SESSION, Shared, handles},
            view::{refresh_editor_panel_stale, submit_preview_replan},
        },
        show_toast,
    },
};
use pleochroma_editor::manipulate::{
    ScreenPoint,
    meet_pick::{RING_HIT_RADIUS_PX, hit_ring, toast_cleared},
    pick_mode::{PickAfter, PickChoice, PickExit, PickMode, after_pick},
};
use slint::ComponentHandle as _;
use std::collections::BTreeSet;

/// The ring under the logical pointer `(x, y)`, as an index into the mode's rings.
fn ring_at(ui: &MainWindow, x: f32, y: f32) -> Option<usize> {
    let pointer = handles::pointer_to_pick(ui, x, y);
    let radius =
        RING_HIT_RADIUS_PX * pick_scale(ui) * ui.global::<ManipulateModel>().get_handle_scale();
    SESSION.with(|session| {
        let mode = session.pick.mode.as_ref()?;
        hit_ring(mode.rings(), ScreenPoint::new(pointer.x, pointer.y), radius)
    })
}

/// Lights the ring at `index` (or none) and refreshes what follows it.
fn set_lit(ui: &MainWindow, ctx: &Shared, index: Option<usize>) {
    let changed = SESSION.with_mut(|cell| {
        cell
            .pick
            .mode
            .as_mut()
            .is_some_and(|mode| mode.light(index))
    });
    if changed {
        sync_lit(ui, ctx);
    }
}

/// `ManipulateModel.pick_hover`: the pointer moved over the viewport in pick mode.
fn hover(ui: &MainWindow, ctx: &Shared, x: f32, y: f32) {
    if is_armed() {
        set_lit(ui, ctx, ring_at(ui, x, y));
    }
}

/// `ManipulateModel.pick_click`: a left release that moved little. Cuts the tier to the ring
/// under the pointer; a miss changes nothing.
fn click(ui: &MainWindow, ctx: &Shared, x: f32, y: f32) {
    if !is_armed() {
        return;
    }
    if let Some(index) = ring_at(ui, x, y) {
        accept_ring(ui, ctx, index);
    }
}

/// `ManipulateModel.pick_step`: the arrow keys walk the rings.
fn step(ui: &MainWindow, ctx: &Shared, delta: i32) {
    let changed = SESSION.with_mut(|cell| {
        cell
            .pick
            .mode
            .as_mut()
            .is_some_and(|mode| mode.step(delta))
    });
    if changed {
        sync_lit(ui, ctx);
    }
}

/// `ManipulateModel.pick_accept`: Enter picks the lit ring.
fn accept(ui: &MainWindow, ctx: &Shared) {
    let lit = SESSION.with(|cell| cell.pick.mode.as_ref().and_then(PickMode::lit));
    if let Some(index) = lit {
        accept_ring(ui, ctx, index);
    }
}

/// Accept a current ring by leaving silently. A new pick updates the design and shows a toast.
fn accept_ring(ui: &MainWindow, ctx: &Shared, index: usize) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Some(armed) = SESSION.with(|cell| cell.pick.mode.as_ref().map(PickMode::armed))
    else {
        return;
    };
    let choice = {
        let Ok(st) = ctx.state.try_borrow() else {
            return;
        };
        // The same checks every landed frame runs: selection, epoch, generation, slider and view.
        let now = now_of(ui, &armed, &st);
        SESSION.with(|cell| cell.pick.accept(index, &now))
    };
    let (corner, toast) = match choice {
        PickChoice::Nothing => return,
        PickChoice::Leave(exit) => {
            leave(ui, ctx, exit);
            return;
        }
        PickChoice::Cut { corner, toast } => (corner, toast),
    };
    let outcome = {
        let Ok(mut st) = ctx.state.try_borrow_mut() else {
            return;
        };
        st.pick_meet_corner(armed.tier, &corner)
            .map(|change| change.is_some())
            .map_err(|error| error.to_string())
    };
    match after_pick(outcome, toast) {
        PickAfter::Refused(reason) => show_toast(ui, &reason, MessageKind::Error),
        PickAfter::Leave { exit, toast } => {
            if exit == PickExit::Picked {
                // The slider goes back before the replan, so the picture is of the
                // restored cut.
                let moved = end_mode(ui, ctx, exit);
                replan_after_pick(ui, ctx, moved);
            } else {
                leave(ui, ctx, exit);
            }
            if let Some(toast) = toast {
                show_toast(ui, &toast, MessageKind::Info);
            }
        }
    }
}

/// The refresh and the one replan after a picked corner. `moved`: the slider went back. When the
/// editor state is in use the replan goes through the slider's queue, which tries again, so the
/// picture is never left at the parked cut.
pub(super) fn replan_after_pick(ui: &MainWindow, ctx: &Shared, moved: bool) {
    let Ok(st) = ctx.state.try_borrow() else {
        if moved {
            ui.global::<SolidPreviewModel>().invoke_tier_cutoff_moved();
        }
        return;
    };
    refresh_editor_panel_stale(ui, &ctx.render_ctx, &st, &BTreeSet::new());
    submit_preview_replan(
        ui,
        &ctx.render_ctx,
        &ctx.preview_state,
        &ctx.solid_last_solved,
        &st,
        BTreeSet::new(),
        false,
    );
}

/// `EditorModel.meet_pick_clear`: forgets the picked corner of tier `index` as one undo step.
fn clear_pick(ui: &MainWindow, ctx: &Shared, index: usize) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let (outcome, label) = {
        let Ok(mut st) = ctx.state.try_borrow_mut() else {
            return;
        };
        let label = pleochroma_editor::shown_tier_name(&st.design, index);
        (st.clear_meet_pick(index), label)
    };
    match outcome {
        Ok(Some(_)) => {
            if let Ok(st) = ctx.state.try_borrow() {
                refresh_editor_panel_stale(ui, &ctx.render_ctx, &st, &BTreeSet::new());
                submit_preview_replan(
                    ui,
                    &ctx.render_ctx,
                    &ctx.preview_state,
                    &ctx.solid_last_solved,
                    &st,
                    BTreeSet::new(),
                    false,
                );
            }
            show_toast(ui, &toast_cleared(&label), MessageKind::Info);
        }
        Ok(None) => {}
        Err(error) => show_toast(ui, &error.to_string(), MessageKind::Error),
    }
}

/// Wires the pick-mode callbacks of `ManipulateModel` and the row's Clear button.
pub(in crate::gui::editor::manipulate) fn setup(ui: &MainWindow, ctx: &Shared) {
    let manipulate = ui.global::<ManipulateModel>();
    let ui_weak = ui.as_weak();
    let toggle_ctx = ctx.clone();
    manipulate.on_pick_toggled(move || {
        if let Some(ui) = ui_weak.upgrade() {
            toggled(&ui, &toggle_ctx);
        }
    });
    let ui_weak = ui.as_weak();
    let hover_ctx = ctx.clone();
    manipulate.on_pick_hover(move |x: f32, y: f32| {
        if let Some(ui) = ui_weak.upgrade() {
            hover(&ui, &hover_ctx, x, y);
        }
    });
    let ui_weak = ui.as_weak();
    let click_ctx = ctx.clone();
    manipulate.on_pick_click(move |x: f32, y: f32| {
        if let Some(ui) = ui_weak.upgrade() {
            click(&ui, &click_ctx, x, y);
        }
    });
    let ui_weak = ui.as_weak();
    let step_ctx = ctx.clone();
    manipulate.on_pick_step(move |delta: i32| {
        if let Some(ui) = ui_weak.upgrade() {
            step(&ui, &step_ctx, delta);
        }
    });
    let ui_weak = ui.as_weak();
    let accept_ctx = ctx.clone();
    manipulate.on_pick_accept(move || {
        if let Some(ui) = ui_weak.upgrade() {
            accept(&ui, &accept_ctx);
        }
    });
    let ui_weak = ui.as_weak();
    let clear_ctx = ctx.clone();
    ui.global::<EditorModel>()
        .on_meet_pick_clear(move |index: i32| {
            if let (Some(ui), Ok(index)) = (ui_weak.upgrade(), usize::try_from(index)) {
                clear_pick(&ui, &clear_ctx, index);
            }
        });
}
