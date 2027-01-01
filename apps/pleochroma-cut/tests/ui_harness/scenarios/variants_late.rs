//! Scenarios: the answer of a variants action that arrives after the design was edited or
//! replaced.
//!
//! A job's answer is picked up by a future on the window's event loop, so it cannot arrive before
//! the scenario pumps. Each case clicks, edits or replaces the design at once, and only then
//! pumps: the answer is always late. Where the design is replaced, the last action of a case is a
//! marker whose answer comes after the late one.

use super::{
    Scenario, dialogs,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    variants_actions::add_foreign_variant,
};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
};
use pleochroma_cut::{
    CommandPaletteModel, EditorModel, MainWindow, PreferencesModel, TemplateGalleryModel,
    TrialsModel, VariantsModel, ViewportModel,
    harness_effects::judges::variants::{late_save_problem, stored_changed},
    harness_support,
};
use pleochroma_editor::variants::texts;
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// `EditorModel.inspector_tab` of the History tab.
const HISTORY_TAB: i32 = 4;
/// `VariantsModel.view` of the Variants view.
const VARIANTS_VIEW: i32 = 1;
/// `VariantsModel.view` of the Trials view.
const TRIALS_VIEW: i32 = 2;
/// How long a library action may take.
const SETTLE: Duration = Duration::from_secs(30);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "simple_opens_no_hidden_variant_form",
            seed: existing_install,
            run: simple_opens_no_hidden_variant_form,
        },
        Scenario {
            name: "variants_late_replies_after_an_edit",
            seed: existing_install,
            run: after_an_edit,
        },
        Scenario {
            name: "variants_late_replies_after_a_switch",
            seed: existing_install,
            run: after_a_switch,
        },
        Scenario {
            name: "variants_late_trial_save_after_a_switch",
            seed: existing_install,
            run: trial_save_after_a_switch,
        },
    ]
}

/// A template design with the Variants view on screen; a design that did not come is a finding.
pub(super) fn open_view(ctx: &mut Ctx<'_>) -> bool {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return false;
    }
    show_variants(ctx.app.ui());
    true
}

/// Brings the Variants view of the open design on screen.
fn show_variants(ui: &MainWindow) {
    ui.global::<EditorModel>().set_inspector_tab(HISTORY_TAB);
    ui.global::<VariantsModel>().set_view(VARIANTS_VIEW);
    ui.global::<VariantsModel>().invoke_refresh();
    pump(300);
}

/// Waits until nothing is being worked out.
pub(super) fn idle(ui: &MainWindow) -> bool {
    let variants = ui.global::<VariantsModel>();
    wait_until(SETTLE, || !variants.get_busy())
}

/// The names of the listed variants.
pub(super) fn names(ui: &MainWindow) -> Vec<String> {
    ui.global::<VariantsModel>()
        .get_rows()
        .iter()
        .map(|row| row.name.to_string())
        .collect()
}

/// The key of the listed variant `name`.
pub(super) fn key_of(ui: &MainWindow, name: &str) -> Option<slint::SharedString> {
    ui.global::<VariantsModel>()
        .get_rows()
        .iter()
        .find(|row| row.name == name)
        .map(|row| row.key)
}

/// The variant new saves are made from ("Working From").
pub(super) fn working_from(ui: &MainWindow) -> Option<String> {
    ui.global::<VariantsModel>()
        .get_rows()
        .iter()
        .find(|row| row.opened_from)
        .map(|row| row.name.to_string())
}

/// Submits the save form as `name`.
pub(super) fn submit_save(ui: &MainWindow, name: &str) {
    let variants = ui.global::<VariantsModel>();
    variants.invoke_begin_save(-1);
    pump(50);
    variants.set_form_name(name.into());
    variants.invoke_submit_form();
}

/// Saves the design as `name` and waits until it is listed.
pub(super) fn save(ui: &MainWindow, name: &str) -> bool {
    submit_save(ui, name);
    idle(ui) && wait_until(SETTLE, || names(ui).iter().any(|listed| listed == name))
}

/// Undoes one step without pumping, so a reply that is out stays out. Returns the design's
/// signature after it.
fn edit_under_the_reply(ui: &MainWindow) -> Option<String> {
    ui.global::<EditorModel>().invoke_undo();
    harness_support::editor_design_dump()
}

/// Every reply of an edit case: the design is what the edit left, and the answer was said to be
/// late with its own `sentence` of `kind`, after `mark`.
fn expect_untouched(
    ctx: &mut Ctx<'_>,
    case: &str,
    after_edit: Option<&str>,
    mark: usize,
    kind: &str,
    sentence: &str,
) {
    ctx.expect(
        after_edit.is_some() && harness_support::editor_design_dump().as_deref() == after_edit,
        "variants-late-design",
        format!("{case}: the late reply changed the design"),
    );
    ctx.expect_message(mark, kind, sentence);
}

/// Takes the edit back, so the next case starts from the same design.
fn redo(ui: &MainWindow) {
    ui.global::<EditorModel>().invoke_redo();
    pump(300);
}

/// Save, Delete, Compare and Open each answer after an edit (an Undo) made
/// while they were out: the branch and the design stay as the edit left them, the form ends
/// with its action, and the page is unlocked. Each has its control without an edit. Fails if a
/// continuation applies its answer after checking only the page's ticket (the branch moves or
/// the comparison of the old design opens).
fn after_an_edit(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !open_view(ctx) {
        return;
    }
    let ready = save(&ui, "Base") && dialogs::nudge_first_tier(&ui) && save(&ui, "Now");
    if !ctx.expect(ready, "variants-late-setup", "the variants were not saved") {
        return;
    }
    if !save_after_an_edit(ctx, &ui) {
        return;
    }
    delete_after_an_edit(ctx, &ui);
    compare_after_an_edit(ctx, &ui);
    open_after_an_edit(ctx, &ui);
    refused_open_brings_no_material(ctx, &ui, texts::OPEN_DESIGN_EDITED_TEXT, |ui| {
        edit_under_the_reply(ui);
    });
    redo(&ui);
    ctx.check_health("late variants replies after an edit");
}

/// Whether the library could be read, so that the cases after this one can go on.
fn save_after_an_edit(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let variants = ui.global::<VariantsModel>();
    let Some(before) = count(ctx) else {
        return false;
    };
    let mark = harness_support::message_mark();
    submit_save(ui, "Late");
    ctx.expect(variants.get_busy(), "variants-late-out", "save: not out");
    let after = edit_under_the_reply(ui);
    let listed = idle(ui) && wait_until(SETTLE, || names(ui).iter().any(|name| name == "Late"));
    ctx.expect(listed, "variants-late-saved", "save: not in the library");
    ctx.expect(
        stored_changed(before, &stored_variants(), 1) == Ok(true),
        "variants-late-saved-once",
        format!("save: the library holds {:?} variants", stored_variants()),
    );
    ctx.expect(
        variants.get_form_mode() == 0,
        "variants-late-form",
        "save: the form stayed open after its variant was saved",
    );
    ctx.expect(
        working_from(ui).as_deref() == Some("Now"),
        "variants-late-branch",
        format!("save: the branch moved to {:?}", working_from(ui)),
    );
    let sentence = texts::changed_since(&texts::saved_text("Late"));
    expect_untouched(ctx, "save", after.as_deref(), mark, "info", &sentence);
    redo(ui);
    // Control: without an edit the form closes and the new variant is the branch.
    let saved = save(ui, "Control");
    ctx.expect(
        saved && variants.get_form_mode() == 0 && working_from(ui).as_deref() == Some("Control"),
        "variants-late-save-control",
        format!("save control: branch {:?}", working_from(ui)),
    );
    true
}

fn delete_after_an_edit(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let variants = ui.global::<VariantsModel>();
    let Some(key) = key_of(ui, "Late") else {
        ctx.expect(
            false,
            "variants-late-delete",
            "delete: no variant to delete",
        );
        return;
    };
    variants.invoke_begin_delete(key);
    let mark = harness_support::message_mark();
    variants.invoke_submit_form();
    ctx.expect(variants.get_busy(), "variants-late-out", "delete: not out");
    let after = edit_under_the_reply(ui);
    let gone = idle(ui) && wait_until(SETTLE, || !names(ui).iter().any(|name| name == "Late"));
    ctx.expect(
        gone,
        "variants-late-deleted",
        "delete: still in the library",
    );
    ctx.expect(
        variants.get_form_mode() == 0,
        "variants-late-form",
        "delete: the question stayed after the variant was deleted",
    );
    ctx.expect(
        working_from(ui).as_deref() == Some("Control"),
        "variants-late-branch",
        format!("delete: the branch is {:?}", working_from(ui)),
    );
    let said = texts::changed_since(texts::DELETED_TEXT);
    expect_untouched(ctx, "delete", after.as_deref(), mark, "info", &said);
    redo(ui);
    // Control: without an edit the form closes.
    if let Some(key) = key_of(ui, "Now") {
        variants.invoke_begin_delete(key);
        variants.invoke_submit_form();
    }
    let gone = idle(ui) && wait_until(SETTLE, || !names(ui).iter().any(|name| name == "Now"));
    ctx.expect(
        gone && variants.get_form_mode() == 0,
        "variants-late-delete-control",
        "delete control: the variant or the form stayed",
    );
}

fn compare_after_an_edit(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let variants = ui.global::<VariantsModel>();
    variants.set_compare_first(0);
    variants.set_compare_second(1);
    let mark = harness_support::message_mark();
    variants.invoke_compare_text();
    ctx.expect(variants.get_busy(), "variants-late-out", "compare: not out");
    let after = edit_under_the_reply(ui);
    let answered = idle(ui);
    pump(200);
    ctx.expect(
        answered && !variants.get_diff_open(),
        "variants-late-compare",
        "compare: a comparison of the design before the edit is on screen",
    );
    let said = texts::STALE_COMPARE_TEXT;
    expect_untouched(ctx, "compare", after.as_deref(), mark, "info", said);
    redo(ui);
    // Control: without an edit the comparison page shows rows.
    variants.invoke_compare_text();
    let shown = idle(ui)
        && wait_until(SETTLE, || {
            variants.get_diff_open() && !variants.get_diff_busy()
        });
    ctx.expect(
        shown,
        "variants-late-compare-control",
        "compare control: no comparison page",
    );
    variants.invoke_close_diff();
    pump(100);
}

fn open_after_an_edit(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let variants = ui.global::<VariantsModel>();
    let Some(key) = key_of(ui, "Base") else {
        ctx.expect(false, "variants-late-open", "open: no variant to open");
        return;
    };
    let branch = working_from(ui);
    let mark = harness_support::message_mark();
    variants.invoke_open_variant(key.clone());
    ctx.expect(variants.get_busy(), "variants-late-out", "open: not out");
    let after = edit_under_the_reply(ui);
    let answered = idle(ui);
    pump(200);
    ctx.expect(
        answered && working_from(ui) == branch,
        "variants-late-branch",
        format!("open: the branch moved to {:?}", working_from(ui)),
    );
    let said = texts::OPEN_DESIGN_EDITED_TEXT;
    expect_untouched(ctx, "open", after.as_deref(), mark, "warning", said);
    redo(ui);
    // Control: without an edit the variant is opened and becomes the branch.
    variants.invoke_open_variant(key);
    let opened = idle(ui) && wait_until(SETTLE, || working_from(ui).as_deref() == Some("Base"));
    ctx.expect(
        opened,
        "variants-late-open-control",
        format!("open control: branch {:?}", working_from(ui)),
    );
}

/// Opens a variant with a material the library does not hold and lets `change` overtake it:
/// the refused open leaves neither the material nor the variant's design behind.
fn refused_open_brings_no_material(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    refusal: &str,
    change: impl FnOnce(&MainWindow),
) {
    let variants = ui.global::<VariantsModel>();
    let added = add_foreign_variant("Carrier", "Gone Material", 0.0);
    variants.invoke_refresh();
    let listed = added && wait_until(SETTLE, || key_of(ui, "Carrier").is_some());
    let Some(key) = key_of(ui, "Carrier").filter(|_| listed) else {
        ctx.expect(false, "variants-late-material", "no carrying variant");
        return;
    };
    let offered = || {
        ui.global::<ViewportModel>()
            .get_material_options()
            .iter()
            .collect::<Vec<_>>()
    };
    let options = offered();
    let mark = harness_support::message_mark();
    variants.invoke_open_variant(key);
    ctx.expect(variants.get_busy(), "variants-late-carrier-out", "the carrier Open did not start");
    change(ui);
    let design = harness_support::editor_design_dump();
    let answered = expect_open_refusal(ctx, mark, refusal) && idle(ui);
    let material = harness_support::render_material();
    ctx.expect(
        answered && design.is_some()
            && harness_support::editor_design_dump() == design
            && offered() == options
            && material.as_deref().is_some_and(|text| !text.contains("Gone Material")),
        "variants-late-material",
        format!("the refused open left {material:?}"),
    );
}

fn expect_open_refusal(ctx: &mut Ctx<'_>, mark: usize, sentence: &str) -> bool {
    let count = || harness_support::messages_since(mark).iter().filter(|message| {
        message.window == "MainWindow" && message.kind == "warning" && message.text == sentence
    }).count();
    ctx.wait_for("MainWindow reports the obsolete variant Open", SETTLE, || count() > 0)
        && ctx.expect(count() == 1, "variants-late-open-warning", format!("expected one {sentence:?}"))
        && ctx.expect_message(mark, "warning", sentence)
}

/// Ctrl+K, `query`, Enter. Whether `wanted` was the row Enter took.
fn run_from_palette(ctx: &mut Ctx<'_>, ui: &MainWindow, query: &str, wanted: &str) -> bool {
    ctx.press("Ctrl+K");
    pump(200);
    let palette = ui.global::<CommandPaletteModel>();
    palette.set_query(query.into());
    palette.invoke_query_changed();
    pump(200);
    let first = palette.get_rows().row_data(0).map(|row| row.title.to_string());
    ctx.press("Return");
    pump(200);
    first.as_deref() == Some(wanted)
}

/// In the Simple interface no way into the Variants view leaves a form behind that cannot be
/// seen, and no trial is kept that could not be found again. The control: in Advanced the same
/// command shows its form. Fails when the form opens or the trial is kept in Simple.
fn simple_opens_no_hidden_variant_form(ctx: &mut Ctx<'_>) {
    const NEEDS: &str = "Switch to the Advanced interface first.";
    const SAVE_AS: &str = "Save as Variant...";
    let ui = ctx.app.ui().clone_strong();
    if !open_view(ctx) {
        return;
    }
    let preferences = ui.global::<PreferencesModel>();
    let variants = ui.global::<VariantsModel>();
    let trials = ui.global::<TrialsModel>();
    preferences.set_simple_mode(true);
    pump(300);

    let mark = harness_support::message_mark();
    let chosen = run_from_palette(ctx, &ui, "variant", SAVE_AS);
    ctx.expect(chosen, "simple-variant-palette", "Save as Variant... is not the first row");
    ctx.expect_message(
        mark,
        "info",
        &format!("{SAVE_AS} is not available right now. {NEEDS}"),
    );
    ctx.expect(
        variants.get_form_mode() == 0,
        "simple-variant-form",
        "the palette opened a form in the Simple interface",
    );
    ui.global::<CommandPaletteModel>().invoke_close_palette();
    pump(200);

    let mark = harness_support::message_mark();
    variants.invoke_begin_save(-1);
    pump(200);
    ctx.expect_message(mark, "info", NEEDS);
    ctx.expect(
        variants.get_form_mode() == 0,
        "simple-variant-form",
        "begin_save opened a form in the Simple interface",
    );

    let kept = trials.get_rows().row_count();
    let mark = harness_support::message_mark();
    ctx.press("Ctrl+Shift+K");
    pump(400);
    ctx.expect_message(
        mark,
        "info",
        &format!("Keep as Trial is not available right now. {NEEDS}"),
    );

    preferences.set_simple_mode(false);
    variants.set_view(TRIALS_VIEW);
    pump(400);
    ctx.expect(
        trials.get_rows().row_count() == kept,
        "simple-trial",
        format!("a trial was kept: {} rows", trials.get_rows().row_count()),
    );
    ctx.expect(
        variants.get_form_mode() == 0,
        "simple-variant-form",
        "a form waited for the Advanced interface",
    );

    let chosen = run_from_palette(ctx, &ui, "variant", SAVE_AS);
    ctx.expect(chosen, "simple-variant-palette", "Save as Variant... is not the first row");
    ctx.wait_for("the save form opens", SETTLE, || variants.get_form_mode() == 1);
    ctx.expect(
        variants.get_view() == VARIANTS_VIEW,
        "simple-variant-view",
        "the form is not on screen",
    );
    variants.invoke_cancel_form();
    pump(200);
    ctx.check_health("variant forms and the Simple interface");
}

/// How many variants the library file holds, of every design. The error names the file or the
/// query that failed.
pub(super) fn stored_variants() -> Result<i64, String> {
    const COUNT: &str = "SELECT COUNT(*) FROM design_variants";
    let path = harness_support::database_path();
    let library = rusqlite::Connection::open_with_flags(
        &path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|error| format!("cannot open {}: {error}", path.display()))?;
    library
        .query_row(COUNT, [], |row| row.get(0))
        .map_err(|error| format!("{COUNT}: {error}"))
}

/// The count of [`stored_variants`]; `None` and a finding when the library cannot be read.
fn count(ctx: &mut Ctx<'_>) -> Option<i64> {
    match stored_variants() {
        Ok(count) => Some(count),
        Err(why) => {
            ctx.expect(false, "variants-late-library", why);
            None
        }
    }
}

/// Waits until the library holds `change` more variants than `before` and says whether it does.
/// `None` and a finding when the library cannot be read.
fn wait_for_change(ctx: &mut Ctx<'_>, before: i64, change: i64) -> Option<bool> {
    let reached = wait_until(SETTLE, || {
        stored_changed(before, &stored_variants(), change) != Ok(false)
    });
    match stored_changed(before, &stored_variants(), change) {
        Ok(there) => Some(reached && there),
        Err(why) => {
            ctx.expect(false, "variants-late-library", why);
            None
        }
    }
}

/// The four actions whose answers are made late by replacing the design.
#[derive(Clone, Copy, Debug)]
enum Action {
    Save,
    Delete,
    Compare,
    Open,
}

/// Clicks `action` on the variant "Kept" (Save saves a new one).
fn click(ui: &MainWindow, action: Action) -> bool {
    let variants = ui.global::<VariantsModel>();
    let key = key_of(ui, "Kept");
    match (action, key) {
        (Action::Save, _) => submit_save(ui, "Late"),
        (Action::Delete, Some(key)) => {
            variants.invoke_begin_delete(key);
            variants.invoke_submit_form();
        }
        (Action::Compare, Some(_)) => {
            variants.set_compare_first(0);
            variants.set_compare_second(1);
            variants.invoke_compare_text();
        }
        (Action::Open, Some(key)) => variants.invoke_open_variant(key),
        (_, None) => return false,
    }
    variants.get_busy()
}

/// Replaces the design through the New Design dialog's callbacks without pumping. The dialog
/// must already be open with its template chosen.
pub(super) fn replace_design(ui: &MainWindow) -> Option<String> {
    let editor = ui.global::<EditorModel>();
    let gallery = ui.global::<TemplateGalleryModel>();
    // Create is invoked, not pressed: the design is replaced inside this one event-loop turn.
    gallery.invoke_create(
        editor.get_new_template_index(),
        gallery.get_gear_index(),
        gallery.get_material_index(),
        gallery.get_width_text(),
    );
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
    }
    harness_support::editor_design_dump()
}

/// The Trials view's "Save as Variant" answers after another design
/// replaced the trial's and the Variants page started over for it: the variant is in the
/// library, and nothing is said or unlocked on the new page. The control, without a switch,
/// says it was saved. Fails if the trial save's continuation does not check its page (the new
/// design is told the old trial was saved).
fn trial_save_after_a_switch(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !open_view(ctx) {
        return;
    }
    let trials = ui.global::<TrialsModel>();
    // The Trials list is filled only while its view is on screen.
    ui.global::<VariantsModel>().set_view(TRIALS_VIEW);
    pump(400);
    trials.invoke_keep_trial();
    let kept = wait_until(SETTLE, || trials.get_rows().row_count() == 1);
    let Some(number) = trials.get_rows().row_data(0).map(|row| row.number) else {
        ctx.expect(false, "variants-late-trial", "no trial was kept");
        return;
    };
    trials.invoke_select(number);
    pump(400);
    let Some(before) = count(ctx) else {
        return;
    };
    let mark = harness_support::message_mark();
    trials.invoke_save_as_variant();
    let settled = idle(&ui);
    let control = ctx.expect_message(mark, "success", "Saved \"") && settled;
    ctx.expect(
        kept && control && stored_changed(before, &stored_variants(), 1) == Ok(true),
        "variants-late-trial-control",
        "the trial was not saved as a variant",
    );

    choose_new_template(&ui);
    let mark = harness_support::message_mark();
    trials.invoke_save_as_variant();
    let variants = ui.global::<VariantsModel>();
    ctx.expect(
        variants.get_busy(),
        "variants-late-out",
        "trial save: not out",
    );
    replace_design(&ui);
    variants.set_view(VARIANTS_VIEW);
    variants.invoke_refresh();
    let Some(persisted) = wait_for_change(ctx, before, 2) else {
        return;
    };
    let empty = wait_until(SETTLE, || {
        !variants.get_busy() && variants.get_loaded() && names(&ui).is_empty()
    });
    // The library writes answer in the order they were asked for, so an answer to the trial
    // save has arrived before the marker's.
    let listed = save(&ui, "Marker");
    let said: Vec<String> = harness_support::messages_since(mark)
        .into_iter()
        .map(|message| message.text)
        .collect();
    let problem = late_save_problem(&said, "Marker");
    ctx.expect(
        persisted
            && empty
            && listed
            && names(&ui) == ["Marker"]
            && !variants.get_busy()
            && problem.is_none(),
        "variants-late-trial-switch",
        format!(
            "busy {}, rows {:?}: {}",
            variants.get_busy(),
            names(&ui),
            problem.unwrap_or_default()
        ),
    );
    ctx.check_health("late trial save after a design switch");
}

/// Save, Delete, Compare and Open each answer after another design replaced
/// the one they were started on: the new design, its form, its branch and its lock are as a new
/// page has them. The controls are those of `variants_late_replies_after_an_edit`. Fails if a
/// continuation applies to whatever is on screen (a comparison opens, the design is replaced,
/// the form or the lock of the new page change).
fn after_a_switch(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !open_view(ctx) {
        return;
    }
    for action in [Action::Save, Action::Delete, Action::Compare, Action::Open] {
        if !action_after_a_switch(ctx, &ui, action) {
            return;
        }
    }
    if ctx.expect(
        dialogs::nudge_first_tier(&ui) && save(&ui, "Kept"),
        "variants-late-setup",
        "no variant was saved for the carried material",
    ) {
        choose_new_template(&ui);
        refused_open_brings_no_material(ctx, &ui, texts::OPEN_DESIGN_CHANGED_TEXT, |ui| {
            replace_design(ui);
        });
    }
    ctx.check_health("late variants replies after a design switch");
}

/// Opens the New Design dialog with its second template chosen, for [`replace_design`].
fn choose_new_template(ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    editor.set_new_template_index(1);
    editor.set_new_dialog_open(true);
    pump(200);
    ui.global::<TemplateGalleryModel>()
        .invoke_template_chosen(1);
    pump(100);
}

/// One action of `variants_late_replies_after_a_switch`. False ends the scenario.
fn action_after_a_switch(ctx: &mut Ctx<'_>, ui: &MainWindow, action: Action) -> bool {
    let ready = dialogs::nudge_first_tier(ui) && save(ui, "Kept");
    if !ctx.expect(
        ready,
        "variants-late-setup",
        format!("{action:?}: no variant was saved"),
    ) {
        return false;
    }
    choose_new_template(ui);
    // What the library must hold once the action has run: it did happen, for the design it
    // was started on.
    let change = match action {
        Action::Save => 1,
        Action::Delete => -1,
        Action::Compare | Action::Open => 0,
    };
    let Some(before) = count(ctx) else {
        return false;
    };
    let mark = harness_support::message_mark();
    if !ctx.expect(
        click(ui, action),
        "variants-late-out",
        format!("{action:?}: not out"),
    ) {
        return false;
    }
    let replaced = replace_design(ui);
    // The new design's page: unlocked and, once listed, empty.
    let variants = ui.global::<VariantsModel>();
    let settled = wait_until(SETTLE, || {
        !variants.get_busy() && variants.get_loaded() && names(ui).is_empty()
    });
    let Some(persisted) = wait_for_change(ctx, before, change) else {
        return false;
    };
    ctx.expect(
        persisted,
        "variants-late-persisted",
        format!(
            "{action:?}: the library holds {:?} variants, {before} before and a change of {change}",
            stored_variants()
        ),
    );
    pump(300);
    ctx.expect(
        settled
            && variants.get_form_mode() == 0
            && !variants.get_diff_open()
            && working_from(ui).is_none(),
        "variants-late-switch",
        format!(
            "{action:?}: busy {}, form {}, diff {}, rows {:?}",
            variants.get_busy(),
            variants.get_form_mode(),
            variants.get_diff_open(),
            names(ui)
        ),
    );
    ctx.expect(
        replaced.is_some() && harness_support::editor_design_dump() == replaced,
        "variants-late-design",
        format!("{action:?}: the late reply changed the new design"),
    );
    if matches!(action, Action::Open) {
        expect_open_refusal(ctx, mark, texts::OPEN_DESIGN_CHANGED_TEXT);
    }
    // A trailing action on the new design: it works, and nothing of the late one is left to
    // arrive after it.
    let marked = save(ui, "Marker");
    pump(300);
    ctx.expect(
        marked
            && names(ui) == ["Marker"]
            && working_from(ui).as_deref() == Some("Marker")
            && !variants.get_diff_open()
            && harness_support::editor_design_dump() == replaced,
        "variants-late-marker",
        format!(
            "{action:?}: after the switch the page shows {:?}",
            names(ui)
        ),
    );
    true
}
