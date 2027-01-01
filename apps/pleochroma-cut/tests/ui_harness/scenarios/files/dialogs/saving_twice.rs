//! Saving twice quickly, over a changed file and into a close.

use super::{
    super::{
        super::editor::{Card, duplicate_first_tier, show_edit_tab, template_design},
        expect_design_file, save_as,
    },
    BOUND,
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{EditorModel, harness_support};
use pleochroma_cut_core::{Design, native::design_from_str};
use pleochroma_vault::{
    db::sqlite::Database,
    local::{format_source_stamp, is_source_stamp_footnote},
};
use slint::{ComponentHandle, platform::WindowEvent};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// A saved design with one more edit that has not been saved.
fn saved_and_edited(ctx: &mut Ctx<'_>, file_name: &str) -> Option<PathBuf> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    let path = save_as(ctx, file_name)?;
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return None;
    }
    pump(300);
    Some(path)
}

/// Waits until the design is saved, then expects no error message since `mark`.
fn expect_both_saves(ctx: &mut Ctx<'_>, mark: usize) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let saved = ctx.wait_for("both saves land", BOUND, || {
        !editor.get_is_dirty() && harness_support::live_holders()
            .iter()
            .all(|holder| !holder.contains("native_io::save"))
    });
    pump(300);
    let errors: Vec<String> = harness_support::messages_since(mark)
        .into_iter()
        .filter(|message| message.kind == "error")
        .map(|message| message.text)
        .collect();
    let quiet = ctx.expect(errors.is_empty(), "save-errors", format!("{errors:?}"));
    saved && quiet
}

/// Two quick presses, a change by another program and a close during a save: the last edit is
/// on disk each time.
pub(super) fn saving_twice_quickly_saves_the_last_edit(ctx: &mut Ctx<'_>) {
    let Some(path) = saved_and_edited(ctx, "twice.psdd") else {
        return;
    };
    if two_presses_land(ctx, &path) && a_changed_file_is_asked_about(ctx, &path) {
        a_close_during_a_save_keeps_the_last_edit(ctx, &path);
    }
}

/// The file includes the independently read provenance of this document's catalog row.
fn expected_file() -> Result<Design, String> {
    let mut expected = harness_support::editor_design().ok_or("no live design")?;
    let entry = harness_support::editor_source_entry_id().ok_or("no source row is bound to the design")?;
    let path = harness_support::database_path();
    let path = path.to_str().ok_or("the library path is not valid UTF-8")?;
    let library = Database::open_read_only(path).map_err(|why| why.to_string())?;
    let stamp = library.source_stamp_for_entry(entry).map_err(|why| why.to_string())?;
    expected.meta.footnotes.retain(|line| !is_source_stamp_footnote(line));
    expected.meta.footnotes.extend(format_source_stamp(&stamp));
    Ok(expected)
}

fn expected_save(ctx: &mut Ctx<'_>) -> Option<Design> {
    expected_file().inspect_err(|why| {
        ctx.expect(false, "second-save-source", why);
    }).ok()
}

fn design_on_disk(ctx: &mut Ctx<'_>, path: &Path, expected: &Design) -> Option<Design> {
    let saved = fs::read_to_string(path).map_err(|why| why.to_string())
        .and_then(|text| design_from_str(&text).map_err(|why| why.to_string()));
    match saved {
        Ok(saved) => ctx.expect(
            saved.design == *expected && saved.design.tier_ids_eq(expected),
            "native-save-contents",
            format!("expected {} tiers and footnotes {:?}; read {} tiers and footnotes {:?}; tier identities match: {}",
                expected.tiers.len(), expected.meta.footnotes, saved.design.tiers.len(),
                saved.design.meta.footnotes, saved.design.tier_ids_eq(expected)),
        ).then_some(saved.design),
        Err(why) => {
            ctx.expect(false, "native-save-contents", why);
            None
        }
    }
}

/// Save, edit, Save while the first writer is held: one save at a time, and the file holds the
/// second edit.
fn two_presses_land(ctx: &mut Ctx<'_>, path: &Path) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let gate = harness_support::NATIVE_WRITERS.block();
    let mark = harness_support::message_mark();
    let Some(first) = expected_save(ctx) else {
        return false;
    };
    let original_file = fs::read(path);
    editor.invoke_save_native();
    if !ctx.wait_for("the first writer is parked", BOUND, || gate.waiting() == 1) {
        return false;
    }
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return false;
    }
    let Some(last) = expected_save(ctx) else {
        return false;
    };
    if !ctx.expect(
        last.tiers.len() == first.tiers.len() + 1 && editor.get_is_dirty(),
        "two-distinct-saves", "the second press would not save a new tier",
    ) {
        return false;
    }
    editor.invoke_save_native();
    pump(300);
    let pending = ctx.expect(
        gate.waiting() == 1 && original_file.is_ok_and(|bytes| fs::read(path).is_ok_and(|now| now == bytes)),
        "one-save",
        "the second press dispatched a concurrent writer or the held write changed the file",
    );
    gate.release();
    if !expect_both_saves(ctx, mark) || !pending {
        return false;
    }
    design_on_disk(ctx, path, &last).is_some_and(|saved| reopen_saved_edit(ctx, path, &saved))
}

fn reopen_saved_edit(ctx: &mut Ctx<'_>, path: &Path, saved: &Design) -> bool {
    if !template_design(ctx, Card::Last) {
        return false;
    }
    if !ctx.expect(
        harness_support::editor_design().is_some_and(|current| current != *saved),
        "reopen-over-another-design", "the replacement template did not change the design",
    ) {
        return false;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let epoch = || harness_support::design_revision().map(|(epoch, _)| epoch);
    let before = epoch();
    harness_support::queue_picker_path(path);
    editor.invoke_open_native();
    pump(150);
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
    }
    ctx.wait_for("the file holds the last edit", BOUND, || {
        epoch().is_some() && epoch() != before
            && harness_support::restart_design_file().as_deref() == Some(path)
            && harness_support::editor_design().is_some_and(|current| current == *saved && current.tier_ids_eq(saved))
            && !editor.get_is_dirty() && harness_support::pending_picker_answers() == 0
    })
}

/// The Save of the close question over a file another program rewrote, declined: nothing is
/// written, and the close question comes back.
fn a_declined_replacement_keeps_the_file_and_the_window(
    ctx: &mut Ctx<'_>,
    path: &Path,
) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    if !ctx.wait_for("the close question opens", BOUND, || {
        ui.get_close_confirm_open()
    }) {
        return false;
    }
    ui.invoke_close_confirm_save();
    if !ctx.wait_for("the question about the changed file", BOUND, || {
        editor.get_write_confirm_open()
    }) {
        return false;
    }
    editor.invoke_write_confirm_cancel();
    let asked_again = ctx.wait_for("the close question comes back", BOUND, || {
        ui.get_close_confirm_open()
    });
    ctx.expect(
        fs::read(path).is_ok_and(|bytes| bytes == b"another program") && editor.get_is_dirty(),
        "declined-save-wrote",
        "a declined replacement wrote the file or marked the design saved",
    );
    ui.set_close_confirm_open(false);
    pump(300);
    asked_again
}

/// Another program rewrites the file: a declined Save leaves it, and the next Save asks again
/// and replaces it after consent.
fn a_changed_file_is_asked_about(ctx: &mut Ctx<'_>, path: &Path) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    if fs::write(path, "another program").is_err() {
        ctx.expect(false, "fixtures", "the file cannot be rewritten");
        return false;
    }
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return false;
    }
    pump(300);
    if !a_declined_replacement_keeps_the_file_and_the_window(ctx, path) {
        return false;
    }
    editor.invoke_save_native();
    if !ctx.wait_for("the question about the changed file", BOUND, || {
        editor.get_write_confirm_open()
    }) {
        return false;
    }
    ctx.expect(
        editor.get_write_confirm_heading() == "File Changed on Disk",
        "changed-question",
        format!("asked {:?}", editor.get_write_confirm_heading()),
    );
    editor.invoke_write_confirm_accept();
    let replaced = ctx.wait_for("the file is replaced", BOUND, || !editor.get_is_dirty());
    expect_design_file(ctx, path);
    replaced
}

/// The close question's Save during a running save: the window closes once the last edit is
/// written.
fn a_close_during_a_save_keeps_the_last_edit(ctx: &mut Ctx<'_>, path: &Path) {
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    pump(300);
    let before = fs::read(path).unwrap_or_default();
    let gate = harness_support::NATIVE_WRITERS.block();
    editor.invoke_save_native();
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    pump(200);
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    if !ctx.wait_for("the close question opens", BOUND, || {
        ui.get_close_confirm_open()
    }) {
        return;
    }
    ui.invoke_close_confirm_save();
    ctx.wait_for("the first writer is parked", BOUND, || gate.waiting() == 1);
    gate.release();
    ctx.wait_for("the window closes", BOUND, || !ui.window().is_visible());
    ctx.expect(
        fs::read(path).is_ok_and(|bytes| bytes != before),
        "close-saved",
        "the window closed without writing the file",
    );
}
