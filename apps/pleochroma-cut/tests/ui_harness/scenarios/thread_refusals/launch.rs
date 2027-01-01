//! Rows of the threads the app starts by itself: at launch (the looks for a design to offer
//! included), for the first 3D picture, and for reading the settings file again.

use super::{
    super::{
        Piece, Scenario,
        editor::{Card, show_edit_tab, shown_design, start_template, template_design},
        existing_install,
        files::save_as,
    },
    CAUSE, Row, STEP_BOUND, run_row, toast_says,
};
use crate::support::{Ctx, SettingsSeed, app::pump, stays};
use pleochroma_cut::{
    EditorModel, LibrarySessionModel, MainWindow, PreferencesModel, SettingsRecoveryModel,
    ViewportModel, harness_effects::judges::retries::is_refusal, harness_support,
    harness_support::ArmedFault,
};
use slint::ComponentHandle;
use std::{cell::Cell, fs, time::Duration};

/// The scenarios of this file.
pub(super) fn pieces() -> Vec<Piece> {
    [

        Scenario {
            name: "a_refused_plan_thread_is_started_again",
            seed: existing_install,
            run: a_refused_plan_thread_is_started_again,
        },
        Scenario {
            name: "a_refused_picture_thread_is_started_again",
            seed: existing_install,
            run: a_refused_picture_thread_is_started_again,
        },
        Scenario {
            name: "a_refused_launch_thread_is_told_and_the_app_runs",
            seed: existing_install,
            run: a_refused_launch_thread_is_told_and_the_app_runs,
        },
        Scenario {
            name: "a_refused_library_opening_is_told_and_can_be_retried",
            seed: existing_install,
            run: a_refused_library_opening_is_told_and_can_be_retried,
        },
        Scenario {
            name: "a_refused_settings_retry_can_be_retried",
            seed: unreadable_settings,
            run: a_refused_settings_retry_can_be_retried,
        },
        Scenario {
            name: "a_refused_startup_look_ends_and_the_next_start_offers_again",
            seed: existing_install,
            run: a_refused_startup_look_ends_and_the_next_start_offers_again,
        },
        Scenario {
            name: "a_limit_nobody_can_apply_is_told_in_the_dialog",
            seed: existing_install,
            run: a_limit_nobody_can_apply_is_told_in_the_dialog,
        },
    ]
    .into_iter()
    .map(Piece::from)
    .collect()
}

/// The path cache thread is refused at the launch: an entered limit and Clear both say so.
fn a_limit_nobody_can_apply_is_told_in_the_dialog(ctx: &mut Ctx<'_>) {
    let Some((ui, _fault)) = restart_refused(ctx, "path-cache-maintenance") else {
        return;
    };
    let prefs = ui.global::<PreferencesModel>();
    prefs.set_dialog_open(true);
    pump(300);
    let told = |what: &str| {
        prefs.get_path_cache_status().as_str() == what && prefs.get_path_cache_status_is_error()
    };
    prefs.set_path_cache_limit_text("60".into());
    prefs.invoke_path_cache_limit_entered();
    ctx.expect(
        told("The path cache limit was saved but could not be applied: the worker did not start."),
        "refused-path-cache-limit",
        format!("the line says {:?}", prefs.get_path_cache_status()),
    );
    prefs.invoke_clear_path_cache();
    ctx.expect(
        told("The path cache could not be cleared: the worker did not start."),
        "refused-path-cache-clear",
        format!("the line says {:?}", prefs.get_path_cache_status()),
    );
    prefs.set_dialog_open(false);
    pump(150);
    ctx.check_health("refused path cache thread");
}

/// Starts the app again with its data kept and the thread `name` refused, and checks that the
/// look ends: `offered` says whether the recent file is offered all the same.
fn refused_startup_look(ctx: &mut Ctx<'_>, name: &'static str, file_name: &str, offered: bool) {
    let fault = harness_support::refuse_next_thread(name);
    if !ctx.restart("restart with a refused start-up look", || Ok(())) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    if !ctx.wait_for(&format!("the refused {name} ends the look"), STEP_BOUND, || {
        !editor.get_startup_restore_pending()
            && (!offered || editor.get_startup_restore_path().contains(file_name))
    }) {
        return;
    }
    ctx.expect(
        fault.reached(),
        "refused-startup-look",
        format!("the start-up never started {name}"),
    );
    ctx.expect(
        offered || editor.get_startup_restore_path().is_empty(),
        "refused-startup-offer",
        format!("a design is offered although {name} was refused"),
    );
}

/// The two looks for a design to offer at the start.
fn a_refused_startup_look_ends_and_the_next_start_offers_again(ctx: &mut Ctx<'_>) {
    const FILE_NAME: &str = "offered_again.psdd";
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) || save_as(ctx, FILE_NAME).is_none() {
        return;
    }
    refused_startup_look(ctx, "startup-recovery-scan", FILE_NAME, true);
    refused_startup_look(ctx, "startup-recent-scan", FILE_NAME, false);
    if !ctx.restart("restart after the refused looks", || Ok(())) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ctx.wait_for("the next start offers the recent file", STEP_BOUND, || {
        ui.global::<EditorModel>()
            .get_startup_restore_path()
            .contains(FILE_NAME)
    });
    ctx.check_health("refused start-up looks");
}

/// Creates a design with the 3D view's worker `name` refused, which its first request starts:
/// the refusal says `what`, and the next edit starts the worker and is drawn. `mark` is taken
/// before the refusal can be said.
fn refused_view_worker(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    mark: usize,
    name: &str,
    what: &str,
    fault: &ArmedFault,
) {
    show_edit_tab(ctx.app);
    if let Err(why) = start_template(ctx.app, Card::First) {
        ctx.expect(false, "template-design", why);
        return;
    }
    let sentence = format!("{what}: {CAUSE} (refused by the UI harness).");
    if !ctx.wait_for(&format!("the refused {name} is told"), STEP_BOUND, || {
        fault.reached()
            && harness_support::messages_since(mark).iter().any(|message| {
                message.kind == "error" && message.text == sentence
            })
    }) || !super::expect_exact_message(ctx, mark, "error", &sentence) {
        return;
    }
    let solid = ui.global::<pleochroma_cut::SolidPreviewModel>();
    let frame = solid.get_frame_serial();
    let landed = harness_support::preview_jobs_landed();
    ui.global::<EditorModel>().invoke_duplicate_tier(0);
    if !ctx.wait_for("the next edit is drawn", STEP_BOUND, || {
        harness_support::preview_jobs_landed() > landed
            && Some(harness_support::preview_job_generation())
                == harness_support::editor_generation()
            && solid.get_frame_serial() != frame
            && solid.get_image_current()
            && solid.get_image().size().width > 0
    }) {
        return;
    }
    ctx.expect(
        !(ui.get_toast_visible() && ui.get_toast_message().contains(CAUSE)),
        "picture-threads",
        "the next edit was refused a 3D picture thread again",
    );
    ctx.check_health("refused 3D view thread");
}

/// The worker that solves the design for the 3D view.
fn a_refused_plan_thread_is_started_again(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let mark = harness_support::message_mark();
    let fault = harness_support::refuse_next_thread("solid-plan");
    let what = "The design could not be solved for the picture";
    refused_view_worker(ctx, &ui, mark, "solid-plan", what, &fault);
}

/// The worker that draws it, refused from the launch on: any redraw may be its first request.
fn a_refused_picture_thread_is_started_again(ctx: &mut Ctx<'_>) {
    let mark = harness_support::message_mark();
    let Some((ui, fault)) = restart_refused(ctx, "solid-render") else {
        return;
    };
    let what = "The picture could not be drawn";
    refused_view_worker(ctx, &ui, mark, "solid-render", what, &fault);
}

/// Closes the app and starts it again with the thread `name` refused once. The refusal is armed while the
/// app is down: armed before, the app that closes could take it. Keep the guard until the refusal is told.
fn restart_refused(ctx: &mut Ctx<'_>, name: &'static str) -> Option<(MainWindow, ArmedFault)> {
    let mut fault = None;
    let up = ctx.restart(&format!("restart without the thread {name}"), || {
        fault = Some(harness_support::refuse_next_thread(name));
        Ok(())
    });
    let fault = fault?;
    up.then(|| (ctx.app.ui().clone_strong(), fault))
}

/// Whether the launch with `name` refused says `what`.
fn told_at_launch(
    ctx: &mut Ctx<'_>,
    name: &'static str,
    said: impl Fn(&MainWindow) -> bool,
) -> bool {
    let Some((ui, fault)) = restart_refused(ctx, name) else {
        return false;
    };
    let told = ctx.wait_for(&format!("the refused {name} is told"), STEP_BOUND, || {
        said(&ui)
    });
    drop(fault);
    told
}

/// The render thread, the display thread, the check of the last save folder and the
/// decoder of the library previews start at launch. The window opens, says why, and the next launch has none of it.
fn a_refused_launch_thread_is_told_and_the_app_runs(ctx: &mut Ctx<'_>) {
    let line = |ui: &MainWindow, what: &str| {
        is_refusal(&ui.global::<ViewportModel>().get_trace_refusal(), what)
    };
    if !told_at_launch(ctx, "render", |ui| {
        line(ui, "The live render could not start")
    }) || !told_at_launch(ctx, "display", |ui| {
        line(ui, "The live view cannot be drawn")
    }) || !told_at_launch(ctx, "save-folder-rescan", |ui| {
        toast_says(ui, "Could not check your last save folder for new designs")
    }) || !told_at_launch(ctx, "preview-image-decoder", |ui| {
        toast_says(ui, "The library previews cannot be shown")
    }) {
        return;
    }
    if !ctx.restart("restart with every thread", || Ok(())) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let quiet = stays(
        "the launch says nothing about a refused thread",
        Duration::from_secs(1),
        || {
            !ui.global::<ViewportModel>()
                .get_trace_refusal()
                .contains(CAUSE)
        },
    );
    ctx.expect(quiet.is_ok(), "next-launch", quiet.err().unwrap_or_default());
    ctx.check_health("refused launch threads");
}

/// The thread of the first opening is refused: the banner names the cause and "Retry Original
/// Library" opens the library and the design named on the command line.
fn a_refused_library_opening_is_told_and_can_be_retried(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let signature = shown_design(ctx.app.ui());
    let Some(path) = save_as(ctx, "refused_opening.psdd") else {
        return;
    };
    pleochroma_cut::gui::startup_file::request_open_at_startup(path);
    let Some((ui, _fault)) = restart_refused(ctx, "library-open") else {
        return;
    };
    let model = ui.global::<LibrarySessionModel>();
    if !ctx.wait_for("the refused library-open is told", STEP_BOUND, || {
        model.get_blocked() && model.get_message().contains(CAUSE)
    }) {
        return;
    }
    model.invoke_retry();
    ctx.wait_for("the retry opens the library", STEP_BOUND, || {
        !model.get_blocked() && !model.get_visible() && shown_design(&ui) == signature
    });
    ctx.check_health("refused library thread");
}

/// A settings file this version cannot read, so the recovery banner shows.
fn unreadable_settings() -> SettingsSeed {
    SettingsSeed::Raw("presets = false\n".to_owned())
}

/// "Retry Reading" whose thread is refused is no longer busy and works the next time.
fn a_refused_settings_retry_can_be_retried(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<SettingsRecoveryModel>();
    let starts = Cell::new(0);
    let row = Row {
        thread: "settings-retry",
        start: &|| {
            // The second try reads a repaired file.
            if starts.replace(starts.get() + 1) > 0 {
                let repaired = "[settings]\nexposure = 2.5\n";
                if let Err(error) = fs::write(harness_support::settings_path(), repaired) {
                    tracing::warn!(%error, "the repaired settings file could not be written");
                }
            }
            model.invoke_retry();
        },
        told: &|| {
            let message = model.get_message();
            is_refusal(&message, "The settings file could not be read again")
        },
        free: &|| !model.get_busy(),
        again: &|| !model.get_busy() && model.get_message().contains("Restart to use it"),
    };
    run_row(ctx, &row);
}
