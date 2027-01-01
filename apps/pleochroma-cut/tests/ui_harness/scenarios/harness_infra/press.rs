//! The check of the press that takes the last of the buttons that fit.

use crate::{
    scenarios::{
        dialogs::press_last,
        editor::{Card, open_new_design_dialog, show_edit_tab, template_design},
    },
    support::{Ctx, app::pump},
};
use pleochroma_cut::EditorModel;
use slint::ComponentHandle;

/// With New Design open over a template design, the press reaches the dialog's button and not
/// one of the window behind it, and a press that finds nothing says what it looked for.
pub(super) fn the_last_button_wins_and_a_missing_one_is_named(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_seeded("before the press check", |_| Ok(())) {
        return;
    }
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    if let Err(why) = open_new_design_dialog(ctx.app) {
        ctx.expect(false, "harness-infra", why);
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    match press_last(ctx.app, &["No Such", "Cancel"]) {
        Ok((label, cancel)) => {
            pump(250);
            let closed = !ui.global::<EditorModel>().get_new_dialog_open();
            cancel.judge(ctx.expect(
                label == "Cancel" && closed,
                "harness-infra",
                format!("the press took {label:?}; dialog closed: {closed}"),
            ));
        }
        Err(why) => {
            ctx.expect(false, "harness-infra", why);
        }
    }
    match press_last(ctx.app, &["No Such"]) {
        Ok((label, found)) => {
            found.failed();
            ctx.expect(false, "harness-infra", format!("a press found {label:?}"));
        }
        Err(why) => {
            let named =
                why.starts_with(r#"no enabled Button labelled ["No Such"]; similar labels:"#);
            ctx.expect(named, "harness-infra", why);
        }
    }
}
