//! The default names offered while the real Variants list is still on its way.

use super::{HISTORY_TAB, SETTLE, VARIANTS_VIEW, names, open_view, save};
use crate::{
    scenarios::{editor::show_edit_tab, files::save_as},
    support::{Ctx, app::{pump, wait_until}, driving},
};
use pleochroma_cut::{
    BatchModel, EditorModel, GuideModel, MainWindow, PreferencesModel, TrialsModel, VariantsModel,
    harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Model};
use std::{path::{Path, PathBuf}, time::Duration};

const TRIALS_VIEW: i32 = 2;

fn stored_named(name: &str) -> Option<i64> {
    let library = rusqlite::Connection::open_with_flags(
        harness_support::database_path(),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .ok()?;
    library
        .query_row(
            "SELECT COUNT(*) FROM design_variants WHERE name = ?1",
            [name],
            |row| row.get(0),
        )
        .ok()
}

/// Reopens the named design in a fresh window before its Variants view has been mounted.
fn reopen_variant_source(ctx: &mut Ctx<'_>, path: &Path) -> Option<MainWindow> {
    let ui = ctx.app.ui().clone_strong();
    if !settle_name_fixture_startup(ctx, &ui, path) {
        return None;
    }
    let editor = ui.global::<EditorModel>();
    if !ctx.expect(
        !editor.get_has_design() && harness_support::pending_picker_answers() == 0,
        "variants-names-open",
        "the restarted editor must be empty and have no queued picker answers",
    ) {
        return None;
    }
    let chosen = path.display().to_string();
    let before = harness_support::opened_designs().len();
    harness_support::queue_picker_path(path);
    editor.invoke_open_native();
    let opened = ctx.wait_for("the exact variant source design reopens", SETTLE, || {
        editor.get_has_design() && !editor.get_is_dirty()
            && harness_support::pending_picker_answers() == 0
            && harness_support::opened_designs().get(before..) == Some(std::slice::from_ref(&chosen))
    });
    opened.then_some(ui)
}

fn settle_name_fixture_startup(ctx: &mut Ctx<'_>, ui: &MainWindow, path: &Path) -> bool {
    let editor = ui.global::<EditorModel>();
    if !ctx.wait_for("the startup scans finish before Variants opens", SETTLE, || {
        !editor.get_startup_restore_pending() && !harness_support::startup_preview_scan_pending()
    }) {
        return false;
    }
    let offered = editor.get_startup_restore_path();
    if !offered.is_empty() {
        if !ctx.expect(
            Path::new(offered.as_str()) == path && !editor.get_startup_restore_is_autosave(),
            "variants-startup-recent",
            format!("expected only a recent offer for {}, got {offered:?}", path.display()),
        ) {
            return false;
        }
        let answer = Control::named("Not Now").inside_component("ConfirmActionDialog");
        let credit = match driving::pointer_press(ctx.app, answer) {
            Ok(credit) => credit,
            Err(why) => return ctx.expect(false, "variants-startup-recent", why),
        };
        let closed = editor.get_startup_restore_path().is_empty();
        credit.judge(closed);
        if !ctx.expect(closed, "variants-startup-recent", "the recent-file offer stayed open") {
            return false;
        }
    }
    let batch = ui.global::<BatchModel>();
    if batch.get_preview_visible() && batch.get_preview_confirming() && !batch.get_preview_offer_from_import() {
        let answer = Control::named("Not Now").inside_component("PreviewBatchDialog");
        let credit = match driving::pointer_press(ctx.app, answer) {
            Ok(credit) => credit,
            Err(why) => return ctx.expect(false, "variants-startup-preview", why),
        };
        let closed = !batch.get_preview_visible() && !batch.get_preview_confirming();
        credit.judge(closed);
        if !ctx.expect(closed, "variants-startup-preview", "the preview offer stayed open") {
            return false;
        }
    }
    ctx.expect(!ui.get_question_open() && ui.get_open_dialog().is_empty(), "variants-startup-clear",
        format!("question open {}, dialog {:?}", ui.get_question_open(), ui.get_open_dialog()))
}

/// A template design saved to a file, with the variant "Trial 1", in a restarted app on the
/// same library with that file open and the Variants view never shown.
fn restarted_with_a_trial_variant(ctx: &mut Ctx<'_>) -> Option<(MainWindow, PathBuf)> {
    if !open_view(ctx) {
        return None;
    }
    let path = save_as(ctx, "trial-names.psdd")?;
    let saved = save(ctx.app.ui(), "Trial 1");
    if !ctx.expect(saved, "variants-names-setup", "Trial 1 was not saved") {
        return None;
    }
    if !ctx.restart("restart with a variant", || Ok(())) {
        return None;
    }
    let ui = reopen_variant_source(ctx, &path)?;
    Some((ui, path))
}

pub(super) fn trial_saved_before_the_view_was_shown(ctx: &mut Ctx<'_>) {
    let Some((ui, _)) = restarted_with_a_trial_variant(ctx) else {
        return;
    };
    let trials = ui.global::<TrialsModel>();
    ui.global::<EditorModel>().set_inspector_tab(HISTORY_TAB);
    ui.global::<VariantsModel>().set_view(TRIALS_VIEW);
    pump(400);
    trials.invoke_keep_trial();
    let kept = wait_until(SETTLE, || trials.get_rows().row_count() == 1);
    let Some(number) = trials.get_rows().row_data(0).map(|row| row.number) else {
        ctx.expect(false, "variants-names-trial", "no trial was kept");
        return;
    };
    trials.invoke_select(number);
    pump(400);
    let mark = harness_support::message_mark();
    trials.invoke_save_as_variant();
    let told = || -> Vec<String> {
        harness_support::messages_since(mark)
            .into_iter()
            .map(|message| message.text)
            .collect()
    };
    let said = wait_until(SETTLE, || {
        told()
            .iter()
            .any(|text| text == "Saved \"Variant 2\" as a variant.")
    });
    ctx.expect(
        kept && said && stored_named("Trial 1") == Some(1),
        "variants-names-free",
        format!("the trial was told {:?}", told()),
    );
    ctx.check_health("trial saved before the view was shown");
}

pub(super) fn save_form_offers_a_free_name(ctx: &mut Ctx<'_>) {
    let path = {
        let Some((ui, path)) = restarted_with_a_trial_variant(ctx) else {
            return;
        };
        if !names_after_listing(ctx, &ui, None) {
            return;
        }
        path
    };
    if !ctx.restart("restart before the typed name", || Ok(())) {
        return;
    }
    let Some(ui) = reopen_variant_source(ctx, &path) else {
        return;
    };
    names_after_listing(ctx, &ui, Some("Mine"));
    ctx.check_health("offered variant names");
}

fn names_after_listing(ctx: &mut Ctx<'_>, ui: &MainWindow, typed: Option<&str>) -> bool {
    show_edit_tab(ctx.app);
    ui.global::<PreferencesModel>().set_simple_mode(false);
    let editor = ui.global::<EditorModel>();
    let variants = ui.global::<VariantsModel>();
    let hold = harness_support::variants::LIST_ANSWERS.block();
    let listings = harness_support::variants::listings();
    let name = Control::named("Variant Name").inside_component("VariantForm");
    editor.set_inspector_collapsed(false);
    editor.set_inspector_tab(HISTORY_TAB);
    variants.invoke_begin_save(-1);
    let waiting = wait_until(Duration::from_secs(3), || {
        variants.get_form_mode() == 1 && variants.get_view() == VARIANTS_VIEW
            && harness_support::variants::listings() == listings + 1
            && hold.waiting() == 1 && !variants.get_loaded()
            && driving::field_text(ctx.app, name).as_deref() == Some("Variant 1")
    });
    if !ctx.expect(waiting, "variants-names-before-list", format!(
        "mode {}, view {}, advanced {}, waiting reads {}, loaded {}, form {:?}, toast {:?}",
        variants.get_form_mode(), variants.get_view(), ui.global::<GuideModel>().invoke_shows_advanced(),
        hold.waiting(), variants.get_loaded(), variants.get_form_name(), ui.get_toast_message(),
    )) {
        return false;
    }
    let edit = match typed.map(|text| driving::type_into(ctx.app, name, text)).transpose() {
        Ok(edit) => edit,
        Err(why) => return ctx.expect(false, "variants-names-typing", why),
    };
    let typed_while_waiting = typed.is_none_or(|text| {
        hold.waiting() == 1 && !variants.get_loaded() && variants.get_form_name() == text
    });
    hold.release();
    let expected = typed.unwrap_or("Variant 2");
    let listed = wait_until(SETTLE, || hold.waiting() == 0 && variants.get_loaded() && names(ui) == ["Trial 1"]);
    let kept = ctx.expect(
        typed_while_waiting && listed && variants.get_form_mode() == 1
            && variants.get_form_name() == expected
            && driving::field_text(ctx.app, name).as_deref() == Some(expected),
        "variants-names-after-list",
        format!("expected {expected:?}, loaded {listed}, listed {:?}, form {:?}", names(ui), variants.get_form_name()),
    );
    if let Some(credit) = edit {
        credit.judge(kept);
    }
    variants.invoke_cancel_form();
    kept
}
