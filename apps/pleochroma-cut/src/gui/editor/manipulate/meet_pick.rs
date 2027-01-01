//! Pick mode: choosing the corner a tier is cut to by clicking it in the Solid viewport.
//!
//! The life of the mode (what can be armed, the lit ring, the corner cache, the row stamp,
//! accepting a ring and every reason to leave) is `pleochroma_editor::manipulate::pick_mode`,
//! and the geometry and words are `pleochroma_editor::manipulate::meet_pick`, both shared
//! with the web app. This module is the desktop wiring around them: it arms and leaves
//! (window pane, Cut slider, drag handles); `rings` places the rings on every landed frame,
//! `input` handles the pointer, the keys and the callbacks, and `row` publishes the Meet
//! Point row.
//!
//! # Life of the mode
//!
//! Arming ([`toggled`]) refuses a tier that cannot take a pick, switches the Slice tool off,
//! parks the Cut slider on "before the tier" (the stone the tier is cut from) and hides the drag
//! handles. Every landed frame ([`rings::refresh`]) re-places the corner rings on the frame. A
//! click on a ring or Enter on the lit ring applies the pick through the session as one undo
//! step; every other exit only restores the view ([`leave`]). While the mode is off, the tier
//! that is selected and already has a pick keeps its own ring on screen.
//!
//! # What ends the mode
//!
//! Escape or the Cancel button (the model clears `pick_mode`), a tier selection change, a
//! picture without the Solid layer (the traced views, the Diagram) or of another design, a
//! change of the design from elsewhere (an edit, Undo, Redo), another design replacing this
//! one, the Cut slider moved by hand, and the Slice tool being switched on.
//! `pick_mode::pending_exit` decides it from plain values.

mod input;
mod rings;
mod row;

use crate::gui::messages::MessageKind;
use super::{CTX, SESSION, Shared, handles, slice, view_offers_tools};
use crate::{
    EditorModel, MainWindow, ManipulateModel, MeetPickRing, SolidPreviewModel, ViewportModel,
    gui::{
        editor::callbacks::resubmit_facet_overlay,
        show_toast,
        solid_preview::{cut_slider, facet_selection},
    },
};
use pleochroma_editor::manipulate::pick_mode::{PickExit, PickMode, restored_cutoff};
pub(super) use rings::{refresh, sync_lit};
use row::publish_row_now;
use slint::{ComponentHandle as _, ModelRc, VecModel};
use std::sync::atomic::Ordering;

#[cfg(feature = "ui-harness")]
crate::gui::window_local::window_local! {
    /// Why the mode ended the last time it did, for the harness's failure messages.
    static LAST_EXIT: Option<PickExit>, holds: |_| false;
}

pub(super) use input::setup;
#[cfg(feature = "ui-harness")]
pub(super) use rings::explain;
pub(super) use rings::on_frame_landed;
pub(in crate::gui::editor) use row::publish_row;

/// Whether pick mode is armed. The drag handles stay hidden while it is.
pub(super) fn is_armed() -> bool {
    SESSION.with(|cell| cell.pick.mode.is_some())
}

/// The mode armed for the selected tier, or why that tier cannot take a pick.
fn armed_mode(ui: &MainWindow, ctx: &Shared) -> Result<PickMode, Option<String>> {
    let selected = usize::try_from(ui.global::<EditorModel>().get_selected_tier_index())
        .map_err(|_| None::<String>)?;
    let st = ctx.state.try_borrow().map_err(|_| None::<String>)?;
    PickMode::arm(
        &st.design,
        selected,
        st.current_generation(),
        st.design_epoch.load(Ordering::Relaxed),
        ui.global::<SolidPreviewModel>().get_tier_cutoff(),
    )
}

/// `ManipulateModel.pick_toggled`: `pick_mode` already holds its new value.
pub(super) fn toggled(ui: &MainWindow, ctx: &Shared) {
    if ui.global::<ManipulateModel>().get_pick_mode() {
        arm(ui, ctx);
    } else {
        leave(ui, ctx, PickExit::Cancel);
    }
}

/// Starts pick mode for the selected tier, or says why not and leaves `pick_mode` off.
fn arm(ui: &MainWindow, ctx: &Shared) {
    let model = ui.global::<ManipulateModel>();
    if is_armed() {
        return;
    }
    if !view_offers_tools(ui) {
        model.set_pick_mode(false);
        // "Pick in View" of the Tier form can be pressed in any view, so say what to do.
        let reason = if ui.global::<ViewportModel>().get_view_only() {
            "Go back to your own design first: Pick Meet works on the design in the editor."
        } else {
            "Select Solid in the view switch first: Pick Meet needs the stone's facets."
        };
        show_toast(ui, reason, MessageKind::Info);
        return;
    }
    let mode = match armed_mode(ui, ctx) {
        Ok(mode) => mode,
        Err(reason) => {
            model.set_pick_mode(false);
            if let Some(reason) = reason {
                show_toast(ui, &reason, MessageKind::Info);
            }
            return;
        }
    };
    // The two tools exclude each other.
    if model.get_slice_mode() {
        model.set_slice_mode(false);
        slice::cancel_gesture(ui);
        slice::discard(ui, ctx, pleochroma_editor::manipulate::DiscardReason::User);
    }
    cut_slider::move_and_replan(ui, mode.armed().parked);
    SESSION.with_mut(|session| {
        session.hover_hint_active = false;
        session.pick.mode = Some(mode);
    });
    // No facet readout or tint while the rings are on screen. Not through a facet hover that
    // misses: a miss shows the label of the last clicked facet.
    ui.global::<SolidPreviewModel>().set_hover_text("".into());
    facet_selection::set_hovered_facet(&ctx.preview_state, None);
    model.set_pick_lit(-1);
    // The rings are picked in the 3D view. In the short one-pane layout the mode may have been
    // armed from the Tier form ("Pick in View"), where that view is not on screen: it is
    // brought up for the pick, and `leave` goes back afterwards.
    ui.global::<EditorModel>().invoke_request_pane_temporary(0);
    handles::refresh_handles(ui, ctx);
    refresh(ui, ctx);
    publish_row_now(ui, ctx);
}

/// Whether the tier editor pane comes back when the mode ends with `exit`, in the short
/// one-pane layout and only when arming switched the pane: after a pick or a cancel the Meet
/// Point row of the Tier form shows the result. Every other exit follows something the user
/// did elsewhere, and leaves them where they are.
const fn returns_to_tier_editor(exit: PickExit) -> bool {
    matches!(exit, PickExit::Picked | PickExit::Cancel)
}

/// Ends pick mode ([`end_mode`]) and plans the picture again when the Cut slider went back.
pub(super) fn leave(ui: &MainWindow, ctx: &Shared, exit: PickExit) {
    if end_mode(ui, ctx, exit) {
        ui.global::<SolidPreviewModel>().invoke_tier_cutoff_moved();
    }
}

/// Ends pick mode: clears the rings and the outline, puts the Cut slider back when `exit` asks
/// for it and brings the drag handles back. Does nothing but clear `pick_mode` when the mode is
/// not armed.
///
/// Returns whether the slider went back. No redraw is asked for: that is the caller's.
pub(super) fn end_mode(ui: &MainWindow, ctx: &Shared, exit: PickExit) -> bool {
    let model = ui.global::<ManipulateModel>();
    let taken = SESSION.with_mut(|cell| cell.pick.mode.take());
    model.set_pick_mode(false);
    let Some(mode) = taken else {
        return false;
    };
    #[cfg(feature = "ui-harness")]
    LAST_EXIT.set(Some(exit));
    if returns_to_tier_editor(exit) {
        ui.global::<EditorModel>().invoke_release_temporary_pane();
    } else {
        ui.global::<EditorModel>().invoke_forget_temporary_pane();
    }
    model.set_pick_lit(-1);
    model.set_pick_rings(ModelRc::new(VecModel::<MeetPickRing>::default()));
    let outlined = SESSION.with_mut(|cell| std::mem::take(&mut cell.pick_outline));
    if !outlined.is_empty() {
        resubmit_facet_overlay(&ctx.preview_state, |overlay| overlay.multi_selected.clear());
    }
    let current = ui.global::<SolidPreviewModel>().get_tier_cutoff();
    let moved = restored_cutoff(exit, current, mode.armed().parked, mode.saved_cutoff())
        .is_some_and(|cutoff| cut_slider::place(ui, cutoff));
    handles::refresh_handles(ui, ctx);
    slice::resting_hint(ui);
    refresh(ui, ctx);
    publish_row_now(ui, ctx);
    moved
}

/// A tier-list selection change is about to replan the committed design: the mode cannot
/// outlive it. The caller plans the design right after this and reads the slider fresh, so no
/// replan is asked for here.
pub(super) fn leave_for_selection(ui: &MainWindow) {
    let Some(ctx) = CTX.with(Clone::clone) else {
        return;
    };
    end_mode(ui, &ctx, PickExit::Selection);
}

#[cfg(test)]
mod tests {
    use super::{
        end_mode, input::replan_after_pick, is_armed, leave, leave_for_selection, toggled,
    };
    use crate::{
        ManipulateModel, SolidPreviewModel,
        gui::editor::manipulate::tests::stage::{Stage, brilliant_to_pick},
    };
    use pleochroma_cut_ui_units::{Calls, on_ui_thread};
    use pleochroma_editor::manipulate::pick_mode::PickExit;
    use slint::ComponentHandle as _;

    /// Arms pick mode for the selected tier as the pill does.
    fn arm_pick(stage: &Stage) {
        stage.ui.global::<ManipulateModel>().set_pick_mode(true);
        toggled(&stage.ui, &stage.ctx);
        assert!(is_armed());
    }

    #[test]
    fn accepting_a_corner_leaves_one_replan_to_its_caller() {
        on_ui_thread(|| {
            let stage = Stage::of(brilliant_to_pick(), "Diamond");
            let (ui, ctx) = (&stage.ui, &stage.ctx);
            let solid = ui.global::<SolidPreviewModel>();
            let moved = Calls::<()>::default();
            let changed = Calls::<()>::default();
            let sink = moved.sink();
            solid.on_tier_cutoff_moved(move || sink(()));
            let sink = changed.sink();
            solid.on_tier_cutoff_changed(move || sink(()));

            solid.set_tier_cutoff(-1);
            stage.select(6);
            stage.land();
            let _ = moved.take();
            arm_pick(&stage);
            // Girdle and Pavilion Main are cut before Lower Girdle: "before the tier" is after
            // two steps, which the slider counts as 1.
            let parked = 1;
            assert_eq!(solid.get_tier_cutoff(), parked);
            assert_eq!(moved.take().len(), 1);

            assert!(end_mode(ui, ctx, PickExit::Picked));
            assert_eq!(solid.get_tier_cutoff(), -1);
            assert_eq!(moved.take(), [] as [(); 0]);

            arm_pick(&stage);
            let _ = moved.take();
            leave(ui, ctx, PickExit::Cancel);
            assert_eq!(solid.get_tier_cutoff(), -1);
            assert_eq!(moved.take().len(), 1);

            arm_pick(&stage);
            let _ = moved.take();
            leave_for_selection(ui);
            assert_eq!(solid.get_tier_cutoff(), -1);
            assert_eq!(moved.take(), [] as [(); 0]);

            arm_pick(&stage);
            let _ = moved.take();
            solid.set_tier_cutoff(2);
            leave(ui, ctx, PickExit::SliderMoved);
            assert_eq!(solid.get_tier_cutoff(), 2);
            assert_eq!(moved.take(), [] as [(); 0]);

            assert!(!end_mode(ui, ctx, PickExit::Cancel));
            assert!(!ui.global::<ManipulateModel>().get_pick_mode());

            {
                let _held = ctx.state.borrow_mut();
                replan_after_pick(ui, ctx, true);
                assert_eq!(moved.take().len(), 1);
                replan_after_pick(ui, ctx, false);
                assert_eq!(moved.take(), [] as [(); 0]);
            }
            replan_after_pick(ui, ctx, true);
            assert_eq!(moved.take(), [] as [(); 0]);
            stage.land();
            assert_eq!(changed.take(), [] as [(); 0]);
        });
    }
}
