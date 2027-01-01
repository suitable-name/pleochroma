//! How the keyboard-shortcut list presents itself when it opens.

use crate::support::{Ctx, app::pump};
use pleochroma_cut::{ShortcutsModel, harness_support};
use slint::ComponentHandle;
use uiprobe::AccessibleRole;

/// The open shortcut list is one named group for a screen reader and has the keyboard.
pub(super) fn the_shortcut_list_is_announced_as_a_dialog_in_the_app(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<ShortcutsModel>().set_open(true);
    pump(200);
    let dialogs = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .find_all()
        .iter()
        .filter(|element| {
            element.accessible_role() == Some(AccessibleRole::Groupbox)
                && element
                    .accessible_label()
                    .is_some_and(|label| label == "Keyboard Shortcuts")
        })
        .count();
    ctx.expect(
        dialogs == 1,
        "shortcut-list-announced",
        format!("{dialogs} groups are named Keyboard Shortcuts"),
    );
    let path = harness_support::focus_path(ui.window());
    ctx.expect(
        path.iter().any(|name| name.as_str() == "ShortcutOverlay"),
        "shortcut-list-keyboard",
        format!("the open list does not have the keyboard: {path:?}"),
    );
    ui.global::<ShortcutsModel>().set_open(false);
    pump(150);
}
