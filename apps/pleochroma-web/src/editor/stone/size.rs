//! The Stone tab's SIZE section: the design's one girdle width.
//!
//! Mirrors the desktop Stone tab's SIZE section
//! (`apps/pleochroma-cut/ui/components/parameters_panel/stone_tab.slint`) and its apply
//! (`set_stone_width` in
//! `apps/pleochroma-cut/src/gui/editor/callbacks/tier_actions/viewport_material.rs`): the
//! field shares its scratch text with the Preform tab's Girdle Width
//! (`InspectorModel.girdle-diameter-mm`), Enter or leaving the field applies one undoable
//! `Edit::SetGirdleDiameterMm` through `pleochroma_editor::stone_look::width_edit`
//! (arithmetic allowed, blank clears the width) and raises `STONE_WIDTH_SET` when the new
//! width is set. A value that already is the design's width makes no edit, and a refused
//! value shows its message and leaves the design unchanged. The status sentence under the
//! field is the shared `width_status`.
//!
//! Nothing here reads a clock, a file or a thread, so it runs the same on wasm32.

use crate::{
    AppWindow, StoneModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    editor::{guide::raise, inspector::finish_size},
};
use pleochroma_cut_core::Edit;
use pleochroma_editor::{
    guide::viewing_events::STONE_WIDTH_SET,
    stone_look::{width_edit, width_status},
};
use slint::ComponentHandle;

/// Enter or leaving the Girdle Width field: apply the typed width as one undo step, or show
/// the message when it is refused. A value the design already has changes nothing.
fn apply_width(ctx: &Ctx, typed: &str) {
    let outcome = {
        let mut app = ctx.state.borrow_mut();
        let Some(design_state) = app.design.as_mut() else {
            return;
        };
        width_edit(&design_state.session.design, typed).and_then(|edit| match edit {
            Some(Edit::SetGirdleDiameterMm { girdle_diameter_mm }) => design_state
                .session
                .apply(Edit::SetGirdleDiameterMm { girdle_diameter_mm })
                .map(|_| Some(girdle_diameter_mm))
                .map_err(|error| error.to_string()),
            Some(other) => design_state
                .session
                .apply(other)
                .map(|_| None)
                .map_err(|error| error.to_string()),
            None => Ok(None),
        })
    };
    match outcome {
        Ok(Some(girdle_diameter_mm)) => {
            finish_size(ctx);
            // Only a set width (not a cleared one) satisfies the stone-effects lesson.
            if girdle_diameter_mm.is_some() {
                raise(ctx, STONE_WIDTH_SET);
            }
        }
        Ok(None) => {}
        Err(message) => show_message(ctx, MessageKind::Error, &message),
    }
}

/// Registers the SIZE section's callbacks.
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<StoneModel>();
    let c = ctx.clone();
    model.on_width_entered(move |text| apply_width(&c, &text));
    model.on_width_status(|typed, design| width_status(&typed, &design).into());
}
