//! What the overlay scenarios check beside opening and closing: the Updates section of
//! Preferences and the side panel in a narrow window.

use super::super::press_last;
use super::scroll_dialog_until_visible;
use crate::support::{
    Ctx,
    app::{DEFAULT_SIZE, MINIMUM_SIZE, pump},
};
use pleochroma_cut::{ParametersModel, PreferencesModel, UpdateModel};
use slint::ComponentHandle;

/// Preferences > Updates: the section exists, shows the answered state and is not clicked.
pub(super) fn preferences_updates_section(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<PreferencesModel>().set_dialog_open(true);
    pump(300);
    // The Updates section sits mid-dialog: a control scrolled out of a `ScrollView` is not
    // enumerated, so the area is scrolled until the button shows.
    scroll_dialog_until_visible(ctx.app, "PreferencesDialog", "Check Now");
    let view = ctx.app.main_view();
    ctx.expect(
        view.has("Check Now"),
        "preferences-updates",
        "the Preferences Updates section has no Check Now button (not pressed here)",
    );
    let update = ui.global::<UpdateModel>();
    ctx.expect(
        !update.get_check_enabled() && !update.get_consent_pending(),
        "preferences-updates-state",
        "an existing install is seeded as Don't Check, but the daily check is on or the question pending",
    );
    ctx.expect(
        update.get_status_text().is_empty() && !update.get_checking(),
        "preferences-updates-idle",
        "a check ran or is running although nothing asked for one",
    );
    ctx.sweep_main_at_sizes("Preferences with the Updates section");
    ui.global::<PreferencesModel>().set_dialog_open(false);
    pump(150);
    ctx.check_health("Preferences Updates section");
}

/// The label prefix of the side panel's fold button.
const FOLD_BUTTON: &str = "Fold the panel away";

/// The side panel in a narrow window, where it lies under the picture: every tab shows and
/// sweeps; the panel folds to its strip with its fold button and with Ctrl+E and unfolds with
/// Ctrl+E. In the short one-pane layout (the minimum window) the pane switch decides what shows:
/// every tab shows and sweeps, and the panel has no fold button.
pub(super) fn narrow_side_panel(ctx: &mut Ctx<'_>) {
    const STACKED: (u32, u32) = (MINIMUM_SIZE.0, 800);
    let ui = ctx.app.ui().clone_strong();
    let panel = ui.global::<ParametersModel>();
    for (size, name, foldable) in [
        (STACKED, "narrow stack", true),
        (MINIMUM_SIZE, "one-pane layout", false),
    ] {
        ctx.app.set_size(size.0, size.1);
        pump(300);
        for tab in 0..=3 {
            panel.invoke_show_panel(tab);
            pump(300);
            ctx.expect(
                panel.get_open() && panel.get_panel_tab() == tab,
                "side-panel-open",
                format!("{name}: side panel tab {tab} did not open after show_panel"),
            );
            let view = ctx.app.main_view();
            ctx.sweep_view(&view, &format!("side panel tab {tab}, {name}"));
            ctx.check_health(&format!("side panel tab {tab}, {name}"));
        }
        let fold = press_last(ctx.app, &[FOLD_BUTTON]);
        if !foldable {
            // The one-pane layout has no fold button: the press must find nothing.
            if let Ok((label, fold)) = fold {
                fold.failed();
                ctx.expect(
                    false,
                    "side-panel-fold-button",
                    format!("{name}: a button {label:?} is there, none expected"),
                );
            }
            continue;
        }
        let fold = match fold {
            Ok((_, fold)) => fold,
            Err(why) => {
                ctx.expect(false, "side-panel-fold-button", format!("{name}: {why}"));
                continue;
            }
        };
        pump(250);
        fold.judge(ctx.expect(
            !panel.get_open(),
            "side-panel-folds",
            format!("{name}: still open after its fold button"),
        ));
        let folded_view = ctx.app.main_view();
        ctx.sweep_view(&folded_view, &format!("side panel folded, {name}"));
        ctx.press("Ctrl+E");
        pump(250);
        ctx.expect(
            panel.get_open(),
            "side-panel-unfolds",
            format!("{name}: still folded after Ctrl+E"),
        );
        ctx.press("Ctrl+E");
        pump(250);
        ctx.expect(
            !panel.get_open(),
            "side-panel-folds-by-key",
            format!("{name}: still open after Ctrl+E"),
        );
        if !panel.get_open() {
            panel.invoke_show_panel(0);
        }
        ctx.check_health(&format!("side panel folded and unfolded, {name}"));
    }
    ctx.app.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
}
