//! The rename of a layer. The field's text and the number of its layer live in the model, so a
//! name that is still in the field is applied before every action of the dialog.

use crate::{ColorPatternModel, app::Ctx};
use pleochroma_editor::color_pattern::layer_actions::{name_of, rename_action};
use slint::ComponentHandle;

use super::with_open;

/// Applies the name that is still in the field and closes the field. No borrow of the dialog may
/// be held around this call.
pub(super) fn settle(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<ColorPatternModel>();
    let id = model.get_rename_id();
    if id < 0 {
        return;
    }
    // Closed first: the action below settles again and finds nothing.
    model.set_rename_id(-1);
    let text = model.get_rename_text().to_string();
    let action = with_open(|open| rename_action(&open.session, id, text)).flatten();
    if let Some(action) = action {
        super::act(ctx, action);
    }
}

/// Opens the name field of the layer `id`, after the one that was open is applied.
pub(super) fn start(ctx: &Ctx, id: i32) {
    settle(ctx);
    let Some(name) = with_open(|open| name_of(&open.session, id)).flatten() else {
        return;
    };
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<ColorPatternModel>();
    model.set_rename_text(name.into());
    model.set_rename_id(id);
}

/// Closes the name field and keeps the old name.
pub(super) fn cancel(ctx: &Ctx) {
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<ColorPatternModel>().set_rename_id(-1);
    }
}
