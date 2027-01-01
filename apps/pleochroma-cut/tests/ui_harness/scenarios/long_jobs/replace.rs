//! Replacing the open design while a run works on it: the command asks first, and both answers
//! do what they say in the wired window.

use super::super::{
    Scenario,
    editor::{Card, show_edit_tab, start_template},
    existing_install,
    library::{ensure_library_open, select_row},
};
use crate::support::{Ctx, app::pump, driving, library_designs};
use pleochroma_cut::{
    EditorModel, LibraryModel, MainWindow, ViewportModel,
    gui::harness_source_entry_id, harness_routes::control::Control, harness_support,
};
use pleochroma_editor::long_jobs::LongJob;
use slint::{ComponentHandle, Model as _};
use std::time::Duration;

/// The longest a design may take to open or a line to change.
const BOUND: Duration = Duration::from_secs(60);

/// The heading of the plain question.
const HEADING: &str = "Cancel the Running Action?";

/// The journeys of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "new_design_asks_before_it_cancels_a_run",
        seed: existing_install,
        run: new_design_asks_before_it_cancels_a_run,
    }]
}

/// Fails unless the plain question is up, and nothing else was asked or replaced.
fn expect_asked(ctx: &mut Ctx<'_>, ui: &MainWindow, open: Option<&str>, when: &str) -> bool {
    pump(200);
    let editor = ui.global::<EditorModel>();
    let asked = editor.get_write_confirm_open()
        && editor.get_write_confirm_heading() == HEADING
        && !editor.get_unsaved_dialog_open();
    ctx.expect(
        asked && harness_support::editor_design_dump().as_deref() == open,
        "replace-asks",
        format!(
            "{when}: question {:?}, unsaved question {}",
            editor.get_write_confirm_heading(),
            editor.get_unsaved_dialog_open()
        ),
    )
}

/// Declines the question on screen: the design and the run stay.
fn decline(ctx: &mut Ctx<'_>, ui: &MainWindow, open: Option<&str>, when: &str) {
    let editor = ui.global::<EditorModel>();
    editor.invoke_write_confirm_cancel();
    pump(300);
    let jobs = harness_support::running_jobs();
    ctx.expect(
        !editor.get_write_confirm_open()
            && harness_support::editor_design_dump().as_deref() == open
            && jobs.contains(&LongJob::Optimize.id()),
        "replace-declined",
        format!("{when}: jobs {jobs:?}"),
    );
}

/// Accepts the question on screen: the other design comes, and no second question.
fn accept(ctx: &mut Ctx<'_>, ui: &MainWindow, open: Option<&str>, when: &str) -> bool {
    let editor = ui.global::<EditorModel>();
    editor.invoke_write_confirm_accept();
    let replaced = ctx.wait_for(&format!("{when}: the other design is open"), BOUND, || {
        !editor.get_new_dialog_open()
            && editor.get_tiers().row_count() > 0
            && harness_support::editor_design_dump().as_deref() != open
    });
    pump(300);
    ctx.expect(
        !editor.get_write_confirm_open() && !editor.get_unsaved_dialog_open(),
        "replace-asks-once",
        format!("{when}: a second question came up"),
    );
    replaced
}

/// Returns to the editor's Tiers panel before starting New through File.
fn start_new(ctx: &mut Ctx<'_>, when: &str) -> bool {
    show_edit_tab(ctx.app);
    match start_template(ctx.app, Card::Last) {
        Ok(()) => true,
        Err(why) => ctx.expect(false, "template-design", format!("{when}: {why}")),
    }
}

/// Closes the gallery left by declining Create so the next attempt starts through File too.
fn cancel_gallery(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let cancel = Control::named("Cancel").inside_component("NewDesignDialog");
    match driving::press(ctx.app, cancel) {
        Ok(credit) => {
            let closed = ctx.wait_for("Cancel closes the gallery", BOUND, || {
                !ui.global::<EditorModel>().get_new_dialog_open()
            });
            credit.judge(closed);
            closed
        }
        Err(why) => ctx.expect(false, "template-cancel", why),
    }
}

/// Load Selected, then New Design, each over a clean design with Optimize held: declined, then
/// accepted.
fn new_design_asks_before_it_cancels_a_run(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    ensure_library_open(ctx);
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let viewport = ui.global::<ViewportModel>();
    let library = ui.global::<LibraryModel>();
    if !ctx.wait_for("both seeded designs are listed", BOUND, || {
        library.get_diagram_list().row_count() >= 2
    }) {
        return;
    }
    let Some((first, _)) = select_row(ctx, 0) else {
        ctx.expect(false, "library-select", "the library list is empty");
        return;
    };
    if !ctx.wait_for("the clicked design opens in the editor", BOUND, || {
        harness_source_entry_id() == Some(i64::from(first))
            && viewport.get_view_owner() == 1
            && editor.get_tiers().row_count() > 0
            && harness_support::solved_masts_match_design()
    }) {
        return;
    }

    let held = harness_support::hold_long_job(&ui, LongJob::Optimize);
    // The click on another row is held back, so the listed design is not the open one.
    let Some((second, _)) = select_row(ctx, 1) else {
        ctx.expect(false, "library-select", "the library has no second row");
        return;
    };
    if !ctx.expect(second != first, "library-select", "both picks addressed one row")
        || !ctx.wait_for("the second row is held back", BOUND, || {
            library.get_selected_entry_id() == second
                && viewport.get_view_only_reason() == 2
                && harness_source_entry_id() == Some(i64::from(first))
        })
    {
        return;
    }
    let open = harness_support::editor_design_dump();
    if !ctx.expect(open.is_some(), "replace-design", "no design is open") {
        return;
    }
    let open = open.as_deref();
    editor.invoke_load_selected();
    if !expect_asked(ctx, &ui, open, "Load Selected") {
        return;
    }
    decline(ctx, &ui, open, "Load Selected");
    editor.invoke_load_selected();
    if !expect_asked(ctx, &ui, open, "Load Selected again")
        || !accept(ctx, &ui, open, "Load Selected")
    {
        return;
    }
    drop(held);
    if !ctx.wait_for("the second row is open and solved in the editor", BOUND, || {
        harness_source_entry_id() == Some(i64::from(second))
            && viewport.get_view_owner() == 1
            && harness_support::solved_masts_match_design()
    }) {
        return;
    }

    let held = harness_support::hold_long_job(&ui, LongJob::Optimize);
    let open = harness_support::editor_design_dump();
    if !ctx.expect(open.is_some(), "replace-design", "no design is open") {
        return;
    }
    let open = open.as_deref();
    if !start_new(ctx, "New Design") || !expect_asked(ctx, &ui, open, "New Design") {
        return;
    }
    decline(ctx, &ui, open, "New Design");
    if !cancel_gallery(ctx, &ui) || !start_new(ctx, "New Design again") {
        return;
    }
    if !expect_asked(ctx, &ui, open, "New Design again")
        || !accept(ctx, &ui, open, "New Design")
    {
        return;
    }
    drop(held);
    ctx.check_health("replacing a design under a run asks first");
}
