//! Scenario: a press on a row of the start card "Open Recent" opens the file under the pointer.

use super::{
    super::{
        super::{
            editor::{Card, show_edit_tab, shown_design, template_design},
        },
        save_as,
    },
    BOUND,
};
use crate::support::{Ctx, app::pump, driving};
use pleochroma_cut::{EditorModel, ViewportModel, harness_routes::control::Control};
use pleochroma_formats::native::design::DESIGN_EXTENSION;
use slint::{ComponentHandle, Model};

/// Two saved designs, no design showing, and a press on the second (older) entry of the card.
pub(super) fn the_recent_card_in_the_wired_app(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let older_design = shown_design(ctx.app.ui());
    let Some(older) = save_as(ctx, &format!("recent-older.{DESIGN_EXTENSION}")) else {
        return;
    };
    if !template_design(ctx, Card::Last) {
        return;
    }
    if save_as(ctx, &format!("recent-newer.{DESIGN_EXTENSION}")).is_none() {
        return;
    }

    let ui = ctx.app.ui().clone_strong();
    ui.global::<EditorModel>().set_has_design(false);
    // The start cards show only while the picture's owner is the placeholder.
    ui.global::<ViewportModel>().set_view_owner(0);
    pump(300);

    let name = older
        .file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned());
    let folder = older
        .parent()
        .map_or_default(|folder| folder.display().to_string());
    let row = format!("{name}, {folder}");
    let pressed = driving::pointer_press(ctx.app, Control::named(&row));
    ctx.expect(
        pressed.is_ok(),
        "recent-card",
        format!(
            "the card does not list the older file: {:?}",
            pressed.as_ref().err()
        ),
    );
    let Ok(credit) = pressed else {
        return;
    };
    ctx.wait_for("the file of the second entry opens", BOUND, || {
        shown_design(&ui) == older_design
    });
    pump(300);
    let wanted = older.display().to_string();
    let opened = ctx.expect(
        ui.get_recent_native_files()
            .row_data(0)
            .is_some_and(|path| path.as_str() == wanted),
        "recent-card-file",
        "another file than the one under the pointer was opened",
    );
    credit.judge(opened);
}
