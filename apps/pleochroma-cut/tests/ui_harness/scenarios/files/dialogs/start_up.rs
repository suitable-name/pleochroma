//! Scenarios: the check of the last save folder at the start, and a design named at the start.

use super::super::super::{
    editor::{Card, show_edit_tab, shown_design, template_design},
    import_conflict::SCHEDULE,
};
use super::super::save_as;
use crate::support::{self, Ctx, app::pump};
use pleochroma_cut::{EditorModel, LibraryModel, harness_support};
use slint::ComponentHandle;
use std::{fs, time::Duration};

const BOUND: Duration = Duration::from_secs(20);

/// The check of the last save folder at the start says nothing about a design the editor saved,
/// and still names a design file the library does not hold.
pub(super) fn the_start_up_check_is_silent_about_saved_designs(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    // A folder of its own: the scratch directory holds the files of other scenarios.
    let folder = ctx.scratch_file("start-up-check");
    if let Err(error) = fs::create_dir_all(&folder) {
        ctx.expect(false, "fixtures", format!("no folder: {error}"));
        return;
    }
    if save_as(ctx, "start-up-check/ring.psdd").is_none() {
        return;
    }
    let said = |mark| {
        harness_support::messages_since(mark)
            .iter()
            .any(|message| message.text.contains("last save folder"))
    };

    let mark = harness_support::message_mark();
    if !ctx.restart("after the save", || Ok(())) || !library_listed(ctx) {
        return;
    }
    let quiet = support::stays("no word about the save folder", Duration::from_secs(2), || {
        !said(mark)
    });
    ctx.expect(
        quiet.is_ok(),
        "saved-design-called-new",
        "the start says that a saved design is new",
    );

    if let Err(error) = fs::write(folder.join("unknown.asc"), SCHEDULE) {
        ctx.expect(false, "fixtures", format!("cannot write the schedule: {error}"));
        return;
    }
    let mark = harness_support::message_mark();
    if !ctx.restart("with an unknown schedule", || Ok(())) {
        return;
    }
    ctx.wait_for("the start names the unknown design file", BOUND, || {
        harness_support::messages_since(mark)
            .iter()
            .any(|message| {
                message
                    .text
                    .contains("1 design file in your last save folder is not in the library")
            })
    });
}

/// A design named on the command line is read in the first turn of the event loop.
pub(super) fn a_design_named_at_the_start_opens_in_the_first_turn(ctx: &mut Ctx<'_>) {
    const FILE_NAME: &str = "named_at_start.psdd";
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let signature = shown_design(ctx.app.ui());
    let Some(path) = save_as(ctx, FILE_NAME) else {
        return;
    };
    let hold = harness_support::OPEN_READS.block_only(FILE_NAME);
    pleochroma_cut::gui::startup_file::request_open_at_startup(path);
    if !ctx.restart("restart with a design named on the command line", || Ok(())) {
        return;
    }
    pump(20);
    let waits = support::reach("the read waits", Duration::from_secs(5), || {
        hold.waiting() == 1
    });
    ctx.expect(
        waits.is_ok(),
        "start-up-open",
        waits.err().unwrap_or_default(),
    );
    hold.release();
    let ui = ctx.app.ui().clone_strong();
    ctx.wait_for("the named design is open", Duration::from_secs(15), || {
        shown_design(&ui) == signature
    });
    ctx.expect(
        ui.get_active_tab() == 0,
        "start-up-place",
        "the Design place does not show the design",
    );
    ctx.expect(
        ui.global::<EditorModel>()
            .get_startup_restore_path()
            .is_empty(),
        "start-up-offer",
        "a design is offered beside the named one",
    );
}

/// Waits until the library list of the started window is loaded.
fn library_listed(ctx: &mut Ctx<'_>) -> bool {
    let ui = ctx.app.ui().clone_strong();
    ctx.wait_for("the library is loaded", BOUND, || {
        !ui.global::<LibraryModel>()
            .get_bootstrap_status()
            .starts_with("Loading")
    })
}
