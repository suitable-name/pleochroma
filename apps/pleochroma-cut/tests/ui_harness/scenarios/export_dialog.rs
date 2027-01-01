//! Scenarios of the export dialog: the note under Transfer says what this computer does, and
//! a result is shown at one opening only.

use super::{Scenario, existing_install};
use crate::support::{
    Ctx, HarnessApp,
    app::{DEFAULT_SIZE, pump, wait_until},
};
use pleochroma_cut::{
    ExportModel, MainWindow, PreferencesModel, RemoteAvailabilityItem, RemoteWorkerModel,
    SettingsModel,
};
use slint::ComponentHandle;
use std::time::Duration;

/// How long a text may take to appear.
const WAIT: Duration = Duration::from_secs(10);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_export_dialog_says_what_this_computer_does",
            seed: existing_install,
            run: says_what_this_computer_does,
        },
        Scenario {
            name: "a_seen_export_result_is_gone_at_the_next_opening",
            seed: existing_install,
            run: a_seen_export_result_is_gone,
        },
    ]
}

/// Opens or closes the export dialog and lets the handlers run.
fn set_export_open(export: &ExportModel<'_>, open: bool) {
    export.set_is_open(open);
    pump(50);
}

/// A result is shown at one opening of the dialog only, also one that arrived in the background.
fn a_seen_export_result_is_gone(ctx: &mut Ctx<'_>) {
    const FIRST: &str = "Exported to A.png";
    const SECOND: &str = "Exported to B.png";
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let export = ui.global::<ExportModel>();
    set_export_open(&export, true);
    export.set_status_message(FIRST.into());
    pump(50);
    set_export_open(&export, false);
    set_export_open(&export, true);
    let gone = !ctx.app.main_view().has(FIRST);
    ctx.expect(
        gone,
        "export-result-stays",
        "the result of the earlier export is shown again",
    );

    export.set_is_exporting(true);
    set_export_open(&export, false);
    export.set_status_message(SECOND.into());
    export.set_is_exporting(false);
    set_export_open(&export, true);
    let shown = ctx.app.main_view().has(SECOND);
    ctx.expect(
        shown,
        "export-result-missing",
        "the result of the export in the background is not shown",
    );
    set_export_open(&export, false);
    set_export_open(&export, true);
    let gone = !ctx.app.main_view().has(SECOND);
    ctx.expect(
        gone,
        "export-result-stays",
        "the result of the background export is shown twice",
    );
    set_export_open(&export, false);
}

/// Whether one text of the main window contains every part.
fn text_with(app: &HarnessApp, parts: &[&str]) -> bool {
    app.main_view()
        .labels()
        .iter()
        .any(|label| parts.iter().all(|part| label.contains(part)))
}

/// Records a finding unless a text with every part appears.
fn expect_text(ctx: &mut Ctx<'_>, check: &str, parts: &[&str]) {
    let shown = wait_until(WAIT, || text_with(ctx.app, parts));
    ctx.expect(shown, check, format!("no text contains all of {parts:?}"));
}

fn says_what_this_computer_does(ctx: &mut Ctx<'_>) {
    ctx.app.set_size(1400, 1400);
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let preferences = ui.global::<PreferencesModel>();
    let remote = ui.global::<RemoteWorkerModel>();
    let export = ui.global::<ExportModel>();
    let settings = ui.global::<SettingsModel>();
    let availability = remote.get_availability();
    let target = export.get_compute_target_index();
    let transfer = export.get_transfer_index();
    let share = settings.get_contribute_to_final_picture();

    preferences.set_simple_mode(false);
    export.set_is_open(true);
    // The dialog asks for the coordinator at every opening and publishes what it finds; this
    // computer has none, so the made-up one is published after that answer.
    if !ctx.wait_for("the dialog has asked for the coordinator", WAIT, || {
        !export.get_remote_unavailable_reason().is_empty()
    }) {
        return;
    }
    remote.set_availability(RemoteAvailabilityItem {
        configured: true,
        reachable_render_capable: true,
    });
    export.set_compute_target_index(2);
    export.set_transfer_index(1);
    settings.set_contribute_to_final_picture(true);
    pump(300);
    expect_text(
        ctx,
        "share-said",
        &[
            "This computer traces a share of the samples too.",
            "switch off \"Final-Picture Exports: This Machine Renders a Share Too\"",
        ],
    );

    settings.set_contribute_to_final_picture(false);
    pump(300);
    expect_text(
        ctx,
        "switch-off-said",
        &[
            "This computer traces nothing.",
            "is off in the Render tab.",
        ],
    );

    export.set_compute_target_index(1);
    export.set_transfer_index(0);
    pump(300);
    expect_text(
        ctx,
        "remote-only-said",
        &["This computer only puts the picture together."],
    );

    export.set_is_open(false);
    remote.set_availability(availability);
    export.set_compute_target_index(target);
    export.set_transfer_index(transfer);
    settings.set_contribute_to_final_picture(share);
    ctx.app.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
    pump(200);
}
