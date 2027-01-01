//! Exercises the real close and temporary-library callbacks in an isolated profile.

use super::super::{
    Piece,
    editor::{Card, duplicate_first_tier, show_edit_tab, shown_design, template_design},
    existing_install,
    files::save_as,
};
use crate::support::{
    Ctx, SettingsSeed,
    app::{pump, wait_until},
    driving::{self, KEY_SETTLE_MS, stroke_held},
    library_source::relaunch_with_database,
};
use pleochroma_cut::{
    CommandModel, EditorModel, ExportModel, HelpModel, LibraryModel, LibrarySessionModel,
    MainWindow, PreferencesModel, SettingsModel, harness_routes::control::Control, harness_support,
};
use pleochroma_vault::db::sqlite::Database;
use rusqlite::Connection;
use slint::{
    ComponentHandle, Model,
    platform::{Key, WindowEvent},
};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

const WAIT: Duration = Duration::from_secs(10);
/// A close-save that must reach the disk runs a full native solve, the catalogue measurement and
/// the library refresh; under coverage instrumentation that can take longer than ten seconds.
const SAVE_WAIT: Duration = Duration::from_secs(45);
const ASC: &str = "GemCad 5.0\ng 96 0.0\ny 4 y\nI 1.54\nH Temporary Library Test\na -45 0.55 0 24 48 72 n P1\na 90 0.5 0 24 48 72 n G1\na 35 0.6 0 24 48 72 n C1\na 0 0.7 0 n T\n";

mod blocked_help;
mod close_question;
mod refused_close;

pub(super) fn pieces() -> Vec<Piece> {
    let mut all = vec![
        Piece::new(
            "temporary_library_export_and_close",
            existing_install,
            temporary_library,
        ),
        Piece::new(
            "a_refused_close_still_retires_the_view_workers",
            existing_install,
            refused_close::refused_close_retires_workers,
        ),
        Piece::new(
            "close_waits_for_its_own_save",
            existing_install,
            close_save_order,
        ),
        Piece::new(
            "close_save_rechecks_later_edits",
            existing_install,
            close_question::close_save_after_edit,
        ),
        Piece::new(
            "close_save_releases_help",
            existing_install,
            close_saves_and_releases_help,
        ),
        Piece::new(
            "settings_flush_refuses_close_until_confirmed",
            protected_settings,
            failed_flush,
        ),
        Piece::new(
            "custom_quality_survives_reload",
            custom_quality_seed,
            custom_quality_reload,
        ),
        Piece::new(
            "preferences_and_help_work_while_the_library_is_blocked",
            high_contrast_seed,
            preferences_and_help_while_blocked,
        ),
        Piece::new(
            "the_palette_the_shortcuts_and_the_glossary_work_without_a_library",
            existing_install,
            blocked_help::palette_shortcuts_and_glossary,
        ),
        Piece::new(
            "the_window_stands_while_the_library_is_held",
            existing_install,
            window_stands_while_the_library_is_held,
        ),
    ];
    all.extend(close_question::pieces());
    all
}

fn high_contrast_seed() -> SettingsSeed {
    SettingsSeed::Raw(
        "[settings]\nui_mode = \"advanced\"\nhigh_contrast = true\n\n\
         [settings.update_check]\nenabled = false\n"
            .into(),
    )
}

fn preferences_and_help_while_blocked(ctx: &mut Ctx<'_>) {
    const CHECK: &str = "blocked-preferences";
    if seed_newer_library(ctx).is_none() {
        return;
    }
    {
        let ui = ctx.app.ui().clone_strong();
        let model = ui.global::<LibrarySessionModel>();
        let prefs = ui.global::<PreferencesModel>();
        let context = harness_support::render_context_address();
        ctx.expect(
            model.get_blocked() && context.is_some(),
            CHECK,
            "the start is not blocked",
        );
        stroke_held(ui.window(), Key::Control, ",", KEY_SETTLE_MS);
        ctx.expect(
            prefs.get_dialog_open() && prefs.get_high_contrast() && !prefs.get_simple_mode(),
            CHECK,
            "the dialog does not show the stored choices",
        );
        match driving::press(ctx.app, Control::named("High Contrast")) {
            Ok(credit) => credit.judge(!prefs.get_high_contrast()),
            Err(why) => {
                ctx.expect(false, CHECK, why);
            }
        }
        prefs.set_dialog_open(false);
        pump(150);
        ui.global::<CommandModel>().invoke_run("help.manual".into());
        if !ctx.wait_for("the manual", WAIT, || harness_support::help_window().is_some()) {
            return;
        }
        if !banner_button(
            ctx,
            CHECK,
            "Use Temporary Library",
            "the temporary library",
            || model.get_temporary(),
        ) {
            return;
        }
        ctx.expect(
            harness_support::render_context_address() == context,
            CHECK,
            "the library got a render context of its own",
        );
    }
    ctx.restart("restart after a blocked start", || {
        let text = fs::read_to_string(harness_support::settings_path())
            .map_err(|error| error.to_string())?;
        if text.contains("high_contrast = false") {
            Ok(())
        } else {
            Err("the choice made while blocked was not stored".to_owned())
        }
    });
}

/// Closes the app and starts it again while the opening of the library is held, with the
/// design file `design` named on the command line.
fn restart_held(
    ctx: &mut Ctx<'_>,
    design: Option<&Path>,
) -> Option<(MainWindow, harness_support::GateHold)> {
    let hold = harness_support::LIBRARY_OPENINGS.block();
    if let Some(path) = design {
        pleochroma_cut::gui::startup_file::request_open_at_startup(path.to_path_buf());
    }
    if !ctx.restart("restart with a held library", || Ok(())) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<LibrarySessionModel>();
    if !ctx.wait_for("the opening waits on the worker", WAIT, || hold.waiting() == 1) {
        return None;
    }
    ctx.expect(
        ui.window().is_visible()
            && model.get_blocked()
            && model.get_checking()
            && ctx.app.view_worker_roles().is_empty(),
        "held-library",
        "the window must report the held library before starting viewport workers",
    );
    Some((ui, hold))
}

fn use_temporary_library(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let model = ui.global::<LibrarySessionModel>();
    banner_button(
        ctx,
        "held-library",
        "Use Temporary Library",
        "the temporary library",
        || model.get_temporary(),
    )
}

/// Presses the banner button `label` and waits for the fact `reached`, which `what` puts into
/// words. `false` with a finding `check` when it cannot be pressed or the fact is not reached.
fn banner_button(
    ctx: &mut Ctx<'_>,
    check: &str,
    label: &str,
    what: &str,
    reached: impl Fn() -> bool,
) -> bool {
    match driving::press(ctx.app, Control::named(label)) {
        Ok(credit) => {
            let answered = ctx.wait_for(what, WAIT, reached);
            credit.judge(answered);
            answered
        }
        Err(why) => {
            ctx.expect(false, check, why);
            false
        }
    }
}

fn window_stands_while_the_library_is_held(ctx: &mut Ctx<'_>) {
    const CHECK: &str = "held-library";
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let signature = shown_design(ctx.app.ui());
    let Some(path) = save_as(ctx, "held_library.psdd") else {
        return;
    };

    let Some((ui, hold)) = restart_held(ctx, Some(&path)) else {
        return;
    };
    drop(hold);
    let model = ui.global::<LibrarySessionModel>();
    if !ctx.wait_for("the library and the named design", SAVE_WAIT, || {
        !model.get_blocked() && shown_design(&ui) == signature
    }) {
        return;
    }
    drop(ui);

    let render_started = wait_until(WAIT, || ctx.app.view_worker_roles().contains(&"render"));
    ctx.expect(render_started, CHECK, "the landed library must start the viewport worker");

    let Some((ui, hold)) = restart_held(ctx, None) else {
        return;
    };
    ui.global::<CommandModel>().invoke_run("help.manual".into());
    if !ctx.wait_for("the manual", WAIT, || harness_support::help_window().is_some()) {
        return;
    }
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    ctx.expect(
        !ui.window().is_visible() && harness_support::help_window().is_none(),
        CHECK,
        "closing a held start must close the window and the manual at once",
    );
    let ignored = harness_support::ignored_library_openings();
    hold.release();
    if !ctx.wait_for("the retired window ignores its late opening", WAIT, || {
        harness_support::ignored_library_openings() > ignored
    }) {
        return;
    }
    ctx.expect(
        ctx.app.view_worker_roles().is_empty()
            && ui.global::<LibrarySessionModel>().get_blocked(),
        CHECK,
        "an answer after the blocked close must not wire the viewport into the retired window",
    );
    drop(ui);

    go_on_while_held(ctx, &path, &signature);

    let Some((ui, hold)) = restart_held(ctx, None) else {
        return;
    };
    if !use_temporary_library(ctx, &ui) {
        return;
    }
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    ui.invoke_close_confirm_discard();
    ctx.expect(
        !ui.window().is_visible(),
        CHECK,
        "the window waits for the held library",
    );
    drop(hold);
}

/// The temporary library is chosen while the opening is held; the late answer only changes
/// the line about the original.
fn go_on_while_held(ctx: &mut Ctx<'_>, path: &Path, signature: &str) {
    const CHECK: &str = "held-library";
    let Some((ui, hold)) = restart_held(ctx, Some(path)) else {
        return;
    };
    let model = ui.global::<LibrarySessionModel>();
    let editor = ui.global::<EditorModel>();
    if !use_temporary_library(ctx, &ui)
        || !ctx.wait_for("the named design", SAVE_WAIT, || {
            shown_design(&ui) == signature
        })
    {
        return;
    }
    for _ in 0..3 {
        model.invoke_retry();
    }
    ctx.expect(hold.waiting() == 1, CHECK, "the original is still being opened");
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    ctx.expect(
        hold.waiting() == 1 && model.get_temporary() && editor.get_is_dirty(),
        CHECK,
        "the tier edit must land in the temporary library session while the original is held",
    );
    drop(hold);
    if !ctx.wait_for("the late answer", WAIT, || !model.get_checking()) {
        return;
    }
    ctx.expect(
        model.get_temporary()
            && model.get_restart_available()
            && editor.get_is_dirty()
            && shown_design(&ui) != signature,
        CHECK,
        "the late library replaced the work, or is not offered",
    );
    ctx.expect(
        model.get_original_result()
            == "The original library can be opened for writing again. Export your temporary \
                work, then restart to use it.",
        CHECK,
        format!("the banner says {:?}", model.get_original_result()),
    );
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    ctx.expect(
        ui.get_close_question()
            .message
            .contains("Closing discards temporary library work."),
        CHECK,
        "Closing must warn about temporary library work.",
    );
    ui.invoke_close_confirm_discard();
}

/// Writes a library fixture whose writer generation is newer than this build's and relaunches
/// the app on a copy of it in the profile. Returns the profile copy's path and the bytes it
/// held when the app was handed it, before the app touched anything.
fn seed_newer_library(ctx: &mut Ctx<'_>) -> Option<(PathBuf, Vec<u8>)> {
    let source = ctx.scratch_file("startup-writer-generation.sqlite");
    let result = (|| -> anyhow::Result<()> {
        let connection = Connection::open(&source)?;
        connection.execute_batch(
            "CREATE TABLE library_writer (id INTEGER PRIMARY KEY, min_generation INTEGER);
             INSERT INTO library_writer VALUES (1, 99999);",
        )?;
        Ok(())
    })();
    if let Err(error) = result {
        ctx.expect(
            false,
            "temporary-library",
            format!("Could not seed a newer library: {error}"),
        );
        return None;
    }
    match relaunch_with_database(ctx, &source) {
        Ok(original) => match fs::read(&original) {
            Ok(bytes) => Some((original, bytes)),
            Err(error) => {
                ctx.expect(
                    false,
                    "temporary-library",
                    format!("Could not read the original library copy: {error}"),
                );
                None
            }
        },
        Err(error) => {
            ctx.expect(false, "temporary-library", error);
            None
        }
    }
}

fn consent_to_temporary_library(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    model: &LibrarySessionModel<'_>,
) -> bool {
    if !ctx.expect(
        model.get_blocked() && model.get_visible() && !model.get_temporary(),
        "temporary-library",
        "The newer library must require permission before enabling writes.",
    ) {
        return false;
    }
    ui.global::<LibraryModel>().invoke_pick_asc_file();
    if !ctx.expect(
        harness_support::take_picker_failures().is_empty(),
        "temporary-library",
        "The import action must remain unavailable until consent.",
    ) {
        return false;
    }
    if !banner_button(
        ctx,
        "temporary-library",
        "Use Temporary Library",
        "the temporary library",
        || model.get_temporary(),
    ) {
        return false;
    }
    pleochroma_cut::harness_support::raise_message(ui, "info", "A separate status message");
    if !ctx.expect(
        model.get_visible() && model.get_temporary() && !model.get_blocked(),
        "temporary-library",
        "The temporary-library warning must remain visible after a toast.",
    ) {
        return false;
    }
    if !banner_button(
        ctx,
        "temporary-library",
        "Retry Original Library",
        "the try of the original library",
        || !model.get_checking(),
    ) {
        return false;
    }
    ctx.expect(
        model.get_temporary() && model.get_visible() && !model.get_restart_available(),
        "temporary-library",
        "Retrying the still-newer original library must keep the temporary library",
    )
}

/// The finished export reports a success; an export onto the file it wrote reports a failure.
fn result_kinds(ctx: &mut Ctx<'_>, model: &LibrarySessionModel<'_>, existing: std::path::PathBuf) -> bool {
    ctx.expect(
        model.get_result_ok() && model.get_result().starts_with("Exported a library copy to"),
        "temporary-library",
        "A finished export must be reported as a success.",
    );
    harness_support::queue_picker_path(existing);
    model.invoke_export_copy();
    ctx.wait_for("a refused library export", WAIT, || {
        !model.get_busy() && !model.get_result_ok()
    })
}

fn temporary_library(ctx: &mut Ctx<'_>) {
    let Some((original, bytes)) = seed_newer_library(ctx) else {
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<LibrarySessionModel>();
    let library = ui.global::<LibraryModel>();
    if !consent_to_temporary_library(ctx, &ui, &model) {
        return;
    }

    let import = ctx.scratch_file("temporary-library-import.asc");
    if !ctx.expect(
        fs::write(&import, ASC).is_ok(),
        "temporary-library",
        "Could not write synthetic import.",
    ) {
        return;
    }
    harness_support::queue_picker_path(import);
    library.invoke_pick_asc_file();
    if !ctx.wait_for("temporary library import", WAIT, || {
        library.get_diagram_list().row_count() == 1
    }) {
        return;
    }
    let target = ctx.scratch_file("temporary-library-recovery.sqlite");
    harness_support::queue_picker_cancel();
    model.invoke_export_copy();
    if !ctx.wait_for("declined library export", WAIT, || !model.get_busy()) {
        return;
    }
    ctx.expect(
        library.get_diagram_list().row_count() == 1,
        "temporary-library",
        "Cancelling export must retain the imported design.",
    );
    harness_support::queue_picker_path(target.clone());
    model.invoke_export_copy();
    if !ctx.wait_for("temporary library recovery copy", WAIT, || {
        model.get_result().contains("Exported a library copy")
    }) {
        return;
    }
    let count = target
        .to_str()
        .and_then(|path| Database::open_read_only(path).ok())
        .and_then(|db| db.get_total_count().ok());
    ctx.expect(
        count == Some(1),
        "temporary-library",
        "The recovery copy must include the imported row.",
    );
    if !result_kinds(ctx, &model, target) {
        return;
    }
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    ctx.expect(
        ui.window().is_visible()
            && ui
                .get_close_question()
                .message
                .contains("temporary library work"),
        "temporary-library",
        "Closing must warn about temporary library work.",
    );
    ui.invoke_close_confirm_discard();
    ctx.expect(
        !ui.window().is_visible(),
        "temporary-library",
        "Explicit discard must close the window.",
    );
    // The app was handed a snapshot of the fixture source, which is not byte-identical to the
    // raw source file; `bytes` are the copy's own bytes as they were when it was handed over.
    ctx.expect(
        fs::read(original).is_ok_and(|contents| contents == bytes),
        "temporary-library",
        "The newer original library must remain byte-identical.",
    );
}

fn close_save_order(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let blocked = ctx.scratch_file("close-save-a.psdd");
    if !ctx.expect(
        fs::write(&blocked, b"existing file").is_ok(),
        "close-save-order",
        "Could not seed a save conflict.",
    ) {
        return;
    }
    harness_support::queue_picker_path(blocked);
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    ui.invoke_close_confirm_save();
    if !ctx.wait_for("close save reaches overwrite confirmation", WAIT, || {
        editor.get_write_confirm_open()
    }) {
        return;
    }
    let second = ctx.scratch_file("close-save-b.psdd");
    harness_support::queue_picker_path(second.clone());
    editor.invoke_save_native_as();
    let expected = second.display().to_string();
    if !ctx.wait_for("the unrelated save completes first", SAVE_WAIT, || {
        editor.get_last_saved_path().as_str() == expected
    }) {
        return;
    }
    ctx.expect(
        ui.window().is_visible(),
        "close-save-order",
        "An unrelated save closed the window.",
    );
    editor.invoke_write_confirm_accept();
    if !ctx.wait_for("the older guarded save asks again", SAVE_WAIT, || {
        ui.get_close_confirm_open()
    }) {
        return;
    }
    ctx.expect(
        ui.window().is_visible() && ui.get_close_question().save_label.is_empty(),
        "close-save-order",
        "The older save must leave the later clean design accessible.",
    );
}

fn close_saves_and_releases_help(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ui.global::<HelpModel>().invoke_open_context_help();
    if !ctx.wait_for("help is visible before closing", WAIT, || {
        harness_support::help_window().is_some_and(|window| window.window().is_visible())
    }) {
        return;
    }
    let path = ctx.scratch_file("close-save-current.psdd");
    harness_support::queue_picker_path(path.clone());
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    ui.invoke_close_confirm_save();
    if !ctx.wait_for(
        "this close's saved design hides the window",
        SAVE_WAIT,
        || !ui.window().is_visible(),
    ) {
        return;
    }
    ctx.expect(
        path.is_file()
            && !harness_support::help_window().is_some_and(|window| window.window().is_visible()),
        "close-save",
        "Closing after a successful save must leave the file and hide Help.",
    );
}

fn custom_quality_seed() -> SettingsSeed {
    SettingsSeed::Raw(
        "[settings]\nrender_width = 3840\nrender_height = 2160\nmax_bounces = 20\ntarget_samples = 111\n\
         [settings.output.still]\nsize_preset = 2\ncustom_width = 3840\ncustom_height = 2160\nbounces = 20\n".into(),
    )
}

fn custom_quality_reload(ctx: &mut Ctx<'_>) {
    {
        let ui = ctx.app.ui();
        let settings = ui.global::<SettingsModel>();
        let quality = (
            settings.get_resolution_index(),
            settings.get_resolution_width(),
            settings.get_resolution_height(),
            settings.get_bounce_index(),
            settings.get_bounce_count(),
            settings.get_target_samples_count(),
        );
        let export = ui.global::<ExportModel>();
        export.set_is_open(true);
        export.invoke_populate_fanout_presets();
        let opened = crate::support::app::wait_until(WAIT, || {
            (
                export.get_custom_width(),
                export.get_custom_height(),
                export.get_bounce_index(),
                export.get_custom_bounces(),
            ) == (3840, 2160, -1, 20)
        });
        export.set_is_open(false);
        settings.invoke_target_samples_changed(8);
        ctx.expect(
            quality == (-1, 3840, 2160, -1, 20, 111) && opened,
            "custom-quality",
            "The live and export controls must display the stored custom values.",
        );
    }
    if !ctx.restart("custom quality", || Ok(())) {
        return;
    }
    let settings = ctx.app.ui().global::<SettingsModel>();
    let reloaded = (
        settings.get_resolution_width(),
        settings.get_resolution_height(),
        settings.get_bounce_count(),
        settings.get_target_samples_count(),
    );
    ctx.expect(reloaded == (3840, 2160, 20, 256), "custom-quality",
        "Editing the sample slider must leave the custom resolution and bounces intact after reload.");
}

fn protected_settings() -> SettingsSeed {
    SettingsSeed::Raw("presets = false\n".into())
}

fn failed_flush(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<SettingsModel>().invoke_exposure_changed(2.5);
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    ctx.expect(
        ui.window().is_visible()
            && ui.get_close_confirm_open()
            && ui.get_close_question().close_label == "Close Anyway",
        "settings-flush",
        "The window must remain open and offer an informed exit after saving fails.",
    );
    ui.invoke_close_confirm_discard();
    ctx.expect(
        !ui.window().is_visible(),
        "settings-flush",
        "An explicit exit decision must close the window.",
    );
    ctx.expect(
        fs::read_to_string(harness_support::settings_path())
            .as_deref()
            .is_ok_and(|text| text == "presets = false\n"),
        "settings-flush",
        "Exiting after a failed flush must preserve the original settings file.",
    );
}
