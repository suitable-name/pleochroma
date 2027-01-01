//! Scenarios: an import that is partly refused asks "The Library Changed" alone, and offers
//! previews once, for everything the pick imported.
//!
//! The library holds `a.asc`. A folder with `a.asc` and `b.asc` is picked, the collision
//! question is up, and `a.asc`'s row is tagged over a second connection. Accepting then imports
//! `b.asc` only and asks again about `a.asc`.

use super::{Scenario, existing_install, filter_choices::browse_remote_library};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    driving,
};
use pleochroma_cut::{
    BatchModel, EditorModel, ImportStage, LibraryModel, MainWindow,
    harness_routes::control::Control, harness_support,
};
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model, platform::Key};
use std::{path::PathBuf, time::Duration};
use uiprobe::{AccessibleRole, view::WindowView};

/// How long an import, a list refresh or a preview batch may take.
const BOUND: Duration = Duration::from_secs(60);

/// How long the design library stays held before it lets go by itself.
const HOLD_LIMIT: Duration = Duration::from_secs(60);

/// Why the buttons of the import are grayed out while one is under way.
const BLOCKED: &str = "Disabled while the import is running.";
const PICK_REFUSED: &str = "The import is running. Wait for it to finish or cancel it first.";

pub(super) const SCHEDULE: &str = "GemCad 5.0\ng 96 0.0\ny 6 y\nI 1.72\nH Harness Import\n\
    a -41.000000 0.64991234 92 n 1 84 76 68 60\na 41.000000 0.5 92 n T\n";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "import_conflict_accepted_offers_previews_once_for_both_runs",
            seed: existing_install,
            run: accepted,
        },
        Scenario {
            name: "import_conflict_declined_offers_the_first_run",
            seed: existing_install,
            run: declined,
        },
        Scenario {
            name: "import_conflict_remembered_batch_waits_for_the_answer",
            seed: existing_install,
            run: remembered_choice_waits,
        },
        Scenario {
            name: "the_questions_of_an_import_are_answered_with_the_mouse",
            seed: existing_install,
            run: questions_by_mouse,
        },
        Scenario {
            name: "an_import_from_the_start_page_shows_its_progress",
            seed: existing_install,
            run: from_the_start_page,
        },
        Scenario {
            name: "a_second_pick_is_refused_in_the_window",
            seed: existing_install,
            run: second_pick_refused,
        },
        Scenario {
            name: "an_import_is_cancelled_in_its_dialog",
            seed: existing_install,
            run: cancelled_in_its_dialog,
        },
        Scenario {
            name: "an_import_under_a_remote_library_selects_nothing",
            seed: existing_install,
            run: under_a_remote_library,
        },
    ]
}

/// The ids of `a.asc` and, once imported, `b.asc`, read over a second connection.
fn ids_of(names: &[&str]) -> Vec<i64> {
    let Some(db) = harness_support::database_path()
        .to_str()
        .and_then(|path| Database::new(Some(path)).ok())
    else {
        return Vec::new();
    };
    let mut ids: Vec<i64> = names
        .iter()
        .filter_map(|name| db.local_entry_id_for_file_name(name).ok().flatten())
        .collect();
    ids.sort_unstable();
    ids
}

fn sorted(model: &slint::ModelRc<i32>) -> Vec<i64> {
    let mut ids: Vec<i64> = model.iter().map(i64::from).collect();
    ids.sort_unstable();
    ids
}

/// The designs the open preview offer names, sorted.
fn offered(batch: &BatchModel<'_>) -> Vec<i64> {
    let mut ids: Vec<i64> = batch
        .get_preview_offer_exact_ids()
        .iter()
        .filter_map(|text| text.parse().ok())
        .collect();
    ids.sort_unstable();
    ids
}

/// Whether the write-confirm question headed `heading` is up.
fn asks(ui: &MainWindow, heading: &str) -> bool {
    let editor = ui.global::<EditorModel>();
    editor.get_write_confirm_open() && editor.get_write_confirm_heading() == heading
}

/// Whether no preview offer and no preview batch is on screen.
fn no_preview_dialog(ui: &MainWindow) -> bool {
    !ui.global::<BatchModel>().get_preview_visible()
}

/// A folder of the scratch directory holding `files`.
fn folder(ctx: &Ctx<'_>, name: &str, files: &[(&str, String)]) -> Option<PathBuf> {
    let dir = ctx.scratch_file(name);
    std::fs::create_dir_all(&dir).ok()?;
    for (file, text) in files {
        std::fs::write(dir.join(file), text).ok()?;
    }
    Some(dir)
}

fn pick(ui: &MainWindow, dir: PathBuf) {
    harness_support::queue_picker_path(dir);
    ui.global::<LibraryModel>().invoke_pick_asc_folder(false);
}

/// Imports `a.asc`, then picks `a.asc` and `b.asc`, changes `a.asc`'s row while the collision
/// question is up, and accepts it. When "The Library Changed" came, gives the message mark taken
/// before that answer.
fn provoke_conflict(ctx: &mut Ctx<'_>, choice: i32) -> Option<usize> {
    let ui = ctx.app.ui().clone_strong();
    let other = SCHEDULE.replace("84 76 68 60", "84 76 68 12");
    // An unchanged file would write nothing and ask about no previews: this one is edited.
    let edited = SCHEDULE.replace("I 1.72", "I 1.74");
    let (Some(seed), Some(both)) = (
        folder(ctx, "conflict_seed", &[("a.asc", SCHEDULE.to_owned())]),
        folder(
            ctx,
            "conflict_both",
            &[
                ("a.asc", edited),
                ("b.asc", other),
                ("bad.asc", "not an asc file".to_owned()),
            ],
        ),
    ) else {
        ctx.expect(false, "import-folders", "the folders could not be written");
        return None;
    };
    pick(&ui, seed);
    let seeded = wait_until(BOUND, || {
        !no_preview_dialog(&ui) && !ui.global::<LibraryModel>().get_is_busy()
    });
    if !ctx.expect(
        seeded,
        "seed-import",
        "the first import offered no previews",
    ) {
        return None;
    }
    let batch = ui.global::<BatchModel>();
    batch.invoke_preview_dismiss_offer();
    batch.set_preview_import_choice(choice);
    pick(&ui, both);
    if !ctx.wait_for("the collision question", BOUND, || {
        asks(&ui, "Update Existing Design?")
    }) {
        return None;
    }
    let tagged = ids_of(&["a.asc"]).first().is_some_and(|&id| {
        harness_support::database_path()
            .to_str()
            .and_then(|path| Database::new(Some(path)).ok())
            .is_some_and(|db| db.add_tag_to_entry(id, "Competition").is_ok())
    });
    if !ctx.expect(
        tagged,
        "tag-the-row",
        "the row of a.asc could not be tagged",
    ) {
        return None;
    }
    let mark = harness_support::message_mark();
    ui.global::<EditorModel>().invoke_write_confirm_accept();
    let asked = ctx.wait_for("the library-changed question", BOUND, || {
        asks(&ui, "The Library Changed") && !ui.global::<LibraryModel>().get_is_busy()
    });
    pump(1000);
    let alone = asked
        && ctx.expect(
            no_preview_dialog(&ui) && asks(&ui, "The Library Changed"),
            "question-alone",
            "a preview offer or batch is up beside the question",
        );
    alone.then_some(mark)
}

/// Reads the one summary of the pick, which is an error because `bad.asc` was not imported.
fn read_summary(ctx: &mut Ctx<'_>, mark: usize) {
    ctx.expect_message(mark, "error", "Imported ");
}

/// Waits for the one preview offer and checks the ids it names; then nothing more may come.
fn expect_one_offer(ctx: &mut Ctx<'_>, names: &[&str]) {
    let ui = ctx.app.ui().clone_strong();
    let batch = ui.global::<BatchModel>();
    if !ctx.wait_for("the preview offer", BOUND, || !no_preview_dialog(&ui)) {
        return;
    }
    let (offered, wanted) = (offered(&batch), ids_of(names));
    ctx.expect(
        wanted.len() == names.len()
            && offered == wanted
            && !ui.global::<EditorModel>().get_write_confirm_open(),
        "offer-ids",
        format!("the offer names {offered:?}, expected {wanted:?} for {names:?}, and no question"),
    );
    batch.invoke_preview_dismiss_offer();
    pump(1500);
    ctx.expect(
        no_preview_dialog(&ui) && !ui.global::<EditorModel>().get_write_confirm_open(),
        "one-offer-only",
        "a second offer or question came after the offer was answered",
    );
}

/// Fails when the offer opens beside the question, names only the last run's design, or the
/// "just imported" filter forgets the first run.
fn accepted(ctx: &mut Ctx<'_>) {
    let Some(mark) = provoke_conflict(ctx, 0) else {
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    ui.global::<EditorModel>().invoke_write_confirm_accept();
    let library = ui.global::<LibraryModel>();
    if !ctx.wait_for("the second run ends", BOUND, || {
        library.get_import_stage() == ImportStage::Idle
    }) {
        return;
    }
    read_summary(ctx, mark);
    let said = library.get_import_result_text();
    ctx.expect(
        library.get_import_open() && said.contains("bad.asc") && said.contains("Imported 2 designs."),
        "summary-covers-both-runs",
        format!("the dialog says {said:?}"),
    );
    expect_one_offer(ctx, &["a.asc", "b.asc"]);
    let filter = sorted(&ui.global::<LibraryModel>().get_recent_import_filter());
    let wanted = ids_of(&["a.asc", "b.asc"]);
    ctx.expect(
        filter == wanted,
        "filter-covers-both-runs",
        format!("the list is filtered to {filter:?}, expected {wanted:?}"),
    );
}

/// Declined with Escape, the route Cancel, the close button and the backdrop share.
///
/// Fails when the offer opens beside the question or never comes after the decline.
fn declined(ctx: &mut Ctx<'_>) {
    let Some(mark) = provoke_conflict(ctx, 0) else {
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    driving::stroke(ui.window(), Key::Escape);
    ctx.expect(
        !ui.global::<EditorModel>().get_write_confirm_open(),
        "escape-declines",
        "Escape did not close the question",
    );
    read_summary(ctx, mark);
    expect_one_offer(ctx, &["b.asc"]);
}

/// Presses the button `name` with the pointer and waits for `done`; `false`, with a finding,
/// when it cannot be pressed or nothing follows.
fn point_at(ctx: &mut Ctx<'_>, name: &str, done: impl Fn() -> bool) -> bool {
    match driving::pointer_press(ctx.app, Control::named(name)) {
        Ok(credit) => {
            let followed = ctx.wait_for(name, BOUND, done);
            if followed {
                credit.verified();
            } else {
                credit.failed();
            }
            followed
        }
        Err(why) => ctx.expect(false, "press", why),
    }
}

/// Two new files and one the library holds, each press with the pointer.
fn questions_by_mouse(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let edited = SCHEDULE.replace("I 1.72", "I 1.74");
    let other = SCHEDULE.replace("84 76 68 60", "84 76 68 12");
    let (Some(seed), Some(both)) = (
        folder(ctx, "mouse_seed", &[("a.asc", SCHEDULE.to_owned())]),
        folder(ctx, "mouse_both", &[("a.asc", edited), ("b.asc", other)]),
    ) else {
        ctx.expect(false, "import-folders", "the folders could not be written");
        return;
    };
    pick(&ui, seed);
    if !ctx.wait_for("the first import", BOUND, || !no_preview_dialog(&ui)) {
        return;
    }
    ui.global::<BatchModel>().invoke_preview_dismiss_offer();
    pump(500);
    if !point_at(ctx, "Import", || library.get_import_open()) {
        return;
    }
    harness_support::queue_picker_path(both);
    if !point_at(ctx, "Choose Folder...", || {
        asks(&ui, "Update Existing Design?")
    }) {
        return;
    }
    let tagged = ids_of(&["a.asc"]).first().is_some_and(|&id| {
        harness_support::database_path()
            .to_str()
            .and_then(|path| Database::new(Some(path)).ok())
            .is_some_and(|db| db.add_tag_to_entry(id, "Competition").is_ok())
    });
    let mark = harness_support::message_mark();
    if !ctx.expect(tagged, "tag-the-row", "the row of a.asc could not be tagged")
        || !point_at(ctx, "Continue", || asks(&ui, "The Library Changed"))
        || !point_at(ctx, "Cancel", || {
            !ui.global::<EditorModel>().get_write_confirm_open() && !no_preview_dialog(&ui)
        })
    {
        return;
    }
    if point_at(ctx, "Skip", || no_preview_dialog(&ui)) {
        ctx.expect(
            library.get_import_open() && !library.get_import_result_text().is_empty(),
            "dialog-keeps-the-summary",
            "the Import dialog is not open below with the summary",
        );
        ctx.expect_message(
            mark,
            "error",
            "Imported 1 design. 1 file was not imported (a.asc (its designs in the library \
             changed: 1 design edited)).",
        );
    }
}

/// The card of the start page has no dialog of its own: the import opens one.
fn from_the_start_page(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let other = SCHEDULE.replace("84 76 68 60", "84 76 68 12");
    let Some(dir) = folder(
        ctx,
        "start_page",
        &[("a.asc", SCHEDULE.to_owned()), ("b.asc", other)],
    ) else {
        ctx.expect(false, "import-folders", "the folder could not be written");
        return;
    };
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(false, "library-hold", "the design library could not be held");
        return;
    };
    harness_support::queue_picker_path(dir);
    let checking = point_at(ctx, "Import a Folder", || {
        library.get_import_open() && library.get_import_stage() == ImportStage::Checking
    });
    if checking {
        let view = ctx.app.main_view();
        let start = Control::component("EmptyState").find_all(&view);
        let disabled = start.iter().any(|root| {
            WindowView::subtree("EmptyState", root.clone(), view.size)
                .find_role(AccessibleRole::Button, "Import a Folder")
                .is_ok_and(|button| button.accessible_enabled() == Some(false))
        });
        ctx.expect(
            library.get_import_blocked() == BLOCKED && disabled,
            "start-folder-disabled",
            "the real EmptyState Import a Folder card stayed enabled during the held check",
        );
    }
    drop(hold);
    if checking {
        ctx.wait_for("the dialog closes after the import", BOUND, || {
            !library.get_import_open() && library.get_import_stage() == ImportStage::Idle
        });
    }
}

/// While a question is up no button starts a second import.
fn second_pick_refused(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let edited = SCHEDULE.replace("I 1.72", "I 1.74");
    let other = SCHEDULE.replace("84 76 68 60", "84 76 68 12");
    // Two designs: one alone would be opened, and the start page with its card would go.
    let (Some(seed), Some(again)) = (
        folder(
            ctx,
            "second_seed",
            &[("a.asc", SCHEDULE.to_owned()), ("b.asc", other)],
        ),
        folder(ctx, "second_again", &[("a.asc", edited)]),
    ) else {
        ctx.expect(false, "import-folders", "the folders could not be written");
        return;
    };
    pick(&ui, seed);
    if !ctx.wait_for("the first import", BOUND, || !no_preview_dialog(&ui)) {
        return;
    }
    ui.global::<BatchModel>().invoke_preview_dismiss_offer();
    pick(&ui, again.clone());
    if !ctx.wait_for("the collision question", BOUND, || {
        asks(&ui, "Update Existing Design?")
    }) {
        return;
    }
    library.set_import_open(true);
    pump(200);
    let greyed = import_dialog_buttons(ctx, false);
    ctx.expect(
        greyed && library.get_import_blocked() == BLOCKED,
        "buttons-off",
        "a button of the import is live while one is under way",
    );
    let mark = harness_support::message_mark();
    if !ctx.expect(
        harness_support::pending_picker_answers() == 0,
        "no-queued-picker-answer",
        "a prior import left a picker answer",
    ) {
        return;
    }
    harness_support::queue_picker_path(again);
    library.invoke_pick_asc_folder(false);
    ctx.expect(
        harness_support::pending_picker_answers() == 1,
        "no-second-pick",
        "the refused pick opened a file dialog",
    );
    harness_support::clear_picker_answers();
    let refused = ctx.expect_message(mark, "info", PICK_REFUSED);
    let replies = harness_support::messages_since(mark);
    ctx.expect(
        refused && replies.iter().filter(|message| {
            message.window == "MainWindow" && message.kind == "info" && message.text == PICK_REFUSED
        }).count() == 1 && library.get_import_stage() == ImportStage::Asking
            && asks(&ui, "Update Existing Design?"),
        "second-pick-refused",
        format!("the import collision did not keep its question with one refusal: {replies:?}"),
    );
    ui.global::<EditorModel>().invoke_write_confirm_cancel();
    if !ctx.wait_for("the cancelled import returns to idle", BOUND, || {
        library.get_import_stage() == ImportStage::Idle && library.get_import_blocked().is_empty()
    }) {
        return;
    }
    if !library.get_import_open() {
        let header = Control::named("Import").inside_component("HeaderToolbar");
        match driving::press(ctx.app, header) {
            Ok(credit) => {
                let shown = ctx.wait_for("the Import dialog opens again", BOUND, || library.get_import_open());
                credit.judge(shown);
            }
            Err(why) => {
                ctx.expect(false, "buttons-on-again", why);
                return;
            }
        }
    }
    let enabled = import_dialog_buttons(ctx, true);
    ctx.expect(enabled, "buttons-on-again", "the dialog's two pick controls did not both return");
}

fn import_dialog_buttons(ctx: &Ctx<'_>, enabled: bool) -> bool {
    let view = ctx.app.main_view();
    let dialogs = Control::component("ImportDialog").find_all(&view);
    let [dialog] = dialogs.as_slice() else {
        return false;
    };
    let dialog = WindowView::subtree("ImportDialog", dialog.clone(), view.size);
    ["Choose File...", "Choose Folder..."].into_iter().all(|label| {
        dialog.find_role(AccessibleRole::Button, label).is_ok_and(|button| {
            button.accessible_enabled() == Some(enabled)
        })
    })
}

/// The pointer reaches Cancel while the check waits for the held library.
fn cancelled_in_its_dialog(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let other = SCHEDULE.replace("84 76 68 60", "84 76 68 12");
    let edited = SCHEDULE.replace("I 1.72", "I 1.74");
    let Some(dir) = folder(
        ctx,
        "cancel_three",
        &[
            ("a.asc", SCHEDULE.to_owned()),
            ("b.asc", other),
            ("c.asc", edited),
        ],
    ) else {
        ctx.expect(false, "import-folders", "the folder could not be written");
        return;
    };
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(false, "library-hold", "the design library could not be held");
        return;
    };
    pick(&ui, dir);
    pump(200);
    let pressed = point_at(ctx, "Cancel", || library.get_import_stopping());
    drop(hold);
    if !pressed
        || !ctx.wait_for("the cancelled import ends", BOUND, || {
            library.get_import_stage() == ImportStage::Idle
        })
    {
        return;
    }
    let said = library.get_import_result_text();
    ctx.expect(
        said.to_lowercase().contains("cancelled")
            && ids_of(&["a.asc", "b.asc", "c.asc"]).len() < 3
            && harness_support::running_jobs().is_empty(),
        "cancelled",
        format!(
            "the dialog says {said:?}, running {:?}",
            harness_support::running_jobs()
        ),
    );
}

/// A row number of the local library never reaches a remote one.
fn under_a_remote_library(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let other = SCHEDULE.replace("84 76 68 60", "84 76 68 12");
    let edited = SCHEDULE.replace("I 1.72", "I 1.74");
    let (Some(one), Some(two)) = (
        folder(ctx, "remote_one", &[("a.asc", SCHEDULE.to_owned())]),
        folder(ctx, "remote_two", &[("b.asc", other), ("c.asc", edited)]),
    ) else {
        ctx.expect(false, "import-folders", "the folders could not be written");
        return;
    };
    if !browse_remote_library(ctx) {
        return;
    }
    let before = (
        library.get_selected_entry_id(),
        library.get_requested_entry_id(),
    );
    for dir in [one, two] {
        let mark = harness_support::message_mark();
        pick(&ui, dir);
        if !ctx.wait_for("the import", BOUND, || {
            library.get_import_stage() == ImportStage::Idle
        }) {
            return;
        }
        // A run with nothing to read keeps no text in the dialog; its message has the summary.
        let said = harness_support::messages_since(mark);
        ctx.expect(
            (
                library.get_selected_entry_id(),
                library.get_requested_entry_id(),
            ) == before
                && library.get_recent_import_filter().row_count() == 0
                && said
                    .iter()
                    .any(|message| message.text.contains("in the local library")),
            "remote-list-untouched",
            format!("the message says {said:?}"),
        );
        ui.global::<BatchModel>().invoke_preview_dismiss_offer();
        pump(500);
    }
}

/// The remembered choice "solid previews" (2) starts its batch only after the answer.
///
/// Fails when the batch starts while the question is up.
fn remembered_choice_waits(ctx: &mut Ctx<'_>) {
    let Some(mark) = provoke_conflict(ctx, 2) else {
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    let batch = ui.global::<BatchModel>();
    ui.global::<EditorModel>().invoke_write_confirm_accept();
    if !ctx.wait_for("the remembered batch", BOUND, || !no_preview_dialog(&ui)) {
        return;
    }
    read_summary(ctx, mark);
    let (offered, wanted) = (offered(&batch), ids_of(&["a.asc", "b.asc"]));
    ctx.expect(
        offered == wanted && !batch.get_preview_confirming(),
        "batch-for-both-runs",
        format!("the batch was started for {offered:?}, expected {wanted:?}"),
    );
    if ctx.wait_for("the batch ends", BOUND, || batch.get_preview_done()) {
        batch.invoke_preview_close();
    }
}
