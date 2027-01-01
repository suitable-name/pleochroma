//! Direct invokes and profile-backed settings recovery scenarios.

use super::{
    super::Piece,
    table::{Invoke, Row, Setup},
};
use crate::support::{
    Ctx, SettingsSeed,
    app::{pump, wait_until},
    driving, effects::Credit,
};
use pleochroma_cut::{
    KeyboardHolder, MainWindow, PreferencesModel, SettingsRecoveryModel,
    harness_routes::control::Control, harness_support,
};
use pleochroma_cut_ui_units::keys;
use slint::ComponentHandle;
use std::{fs, path::Path, time::{Duration, Instant}};

const INCOMPATIBLE: &str = "presets = false\n";
const REPAIRED: &str = "[settings]\nexposure = 2.5\n";
const WAIT: Duration = Duration::from_secs(5);

const RECOVERY_MAIN_SHARED: &[Row] = rows!(MainWindow, Main, Startup, false;
    SettingsRecoveryModel.invoke_retry();
    SettingsRecoveryModel.invoke_backup_and_enable();
    SettingsRecoveryModel.invoke_dismiss();
);

pub(super) fn rows() -> Vec<&'static Row> {
    RECOVERY_MAIN_SHARED.iter().collect()
}

pub(super) fn pieces() -> Vec<Piece> {
    vec![
        Piece::new(
            "settings_recovery_close",
            incompatible_seed,
            close_without_edits,
        ),
        Piece::new(
            "settings_recovery_retry",
            incompatible_seed,
            retry_repaired_file,
        ),
        Piece::new(
            "settings_recovery_export",
            incompatible_seed,
            export_original,
        ),
        Piece::new(
            "settings_recovery_while_running",
            good_seed,
            broken_while_running,
        ),
        Piece::new(
            "the_settings_notes_can_be_closed",
            adjusted_seed,
            close_the_note,
        ),
    ]
}

fn good_seed() -> SettingsSeed {
    SettingsSeed::Raw(REPAIRED.to_owned())
}

/// The file breaks after a good start: the notice appears, and once the file is repaired the
/// changes are saved without a restart.
fn broken_while_running(ctx: &mut Ctx<'_>) {
    let path = harness_support::settings_path();
    if let Err(error) = fs::write(&path, "[settings") {
        ctx.expect(
            false,
            "settings-recovery",
            format!("could not break the file: {error}"),
        );
        return;
    }
    // Entry 5 is 125 %.
    ctx.app
        .ui()
        .global::<PreferencesModel>()
        .invoke_ui_scale_changed(5);
    let paused = {
        let model = ctx.app.ui().global::<SettingsRecoveryModel>();
        wait_until(WAIT, || {
            model.get_notice_visible()
                && !model.get_busy()
                && model.get_actions_available()
                && model.get_message().contains("Saving is paused")
        })
    };
    ctx.expect(
        paused,
        "settings-recovery",
        "a file that breaks while the app runs must bring the notice with its actions",
    );
    if let Err(error) = fs::write(&path, REPAIRED) {
        ctx.expect(
            false,
            "settings-recovery",
            format!("could not seed repair: {error}"),
        );
        return;
    }
    let (pressed, resumed) = {
        let model = ctx.app.ui().global::<SettingsRecoveryModel>();
        let pressed = driving::press(ctx.app, Control::named("Retry Reading"));
        let resumed = wait_until(WAIT, || {
            !model.get_busy()
                && !model.get_actions_available()
                && model
                    .get_message()
                    .contains("The settings file can be used again")
        });
        (pressed, resumed)
    };
    match pressed {
        Ok(credit) => credit.judge(resumed),
        Err(why) => {
            ctx.expect(false, "settings-recovery", why);
        }
    }
    ctx.expect(
        resumed,
        "settings-recovery",
        "retry must save again and say so",
    );
    ctx.expect(
        fs::read_to_string(&path).is_ok_and(|text| text.contains("ui_scale_percent = 125")),
        "settings-recovery",
        "the change made while saving was paused must be in the file",
    );
    ctx.app
        .ui()
        .global::<PreferencesModel>()
        .invoke_ui_scale_changed(0);
}

fn incompatible_seed() -> SettingsSeed {
    SettingsSeed::Raw(INCOMPATIBLE.to_owned())
}

fn adjusted_seed() -> SettingsSeed {
    SettingsSeed::Raw("[settings]\nexposure = 99.0\n[settings.update_check]\nenabled = false\n".to_owned())
}

/// Presses the close button of the notice and waits until the notice is gone.
fn close_notice(ctx: &mut Ctx<'_>) {
    let pressed = driving::press(ctx.app, Control::named("Close This Note"));
    let gone = {
        let model = ctx.app.ui().global::<SettingsRecoveryModel>();
        wait_until(WAIT, || {
            !model.get_notice_visible() && model.get_corrections().is_empty()
        })
    };
    match pressed {
        Ok(credit) => {
            credit.judge(gone);
            ctx.expect(gone, "settings-recovery", "the close button must hide the note");
        }
        Err(why) => {
            ctx.expect(false, "settings-recovery", why);
        }
    }
}

/// More Tab presses than the main window has controls.
const MAX_TABS: usize = 200;

/// The height of a control of the workspace, which lies below the note.
fn workspace_y(ctx: &Ctx<'_>) -> Option<f32> {
    ctx.app
        .main_view()
        .by_label("Cutting Instructions")
        .into_iter()
        .next()
        .map(|element| element.absolute_position().y)
}

/// Presses "Close This Note" with Tab and Space. The workspace takes the note's row, and some
/// control holds the keyboard.
fn close_note_with_the_keyboard(ctx: &mut Ctx<'_>) -> bool {
    let before = workspace_y(ctx);
    let ui = ctx.app.ui().clone_strong();
    let control = Control::named("Close This Note")
        .role(uiprobe::AccessibleRole::Button)
        .inside_component("SettingsRecoveryBanner");
    if !ctx.expect(
        control.find_all(&ctx.app.main_view()).len() == 1
            && ui.get_open_dialog().is_empty() && !ui.get_question_open(),
        "settings-recovery-note-ready",
        format!("the settings note needs one enabled button and no modal; dialog {:?}, question open {}",
            ui.get_open_dialog(), ui.get_question_open()),
    ) {
        return false;
    }
    let mut focused = None;
    for _ in 0..MAX_TABS {
        keys(&ui, "Tab");
        let view = ctx.app.main_view();
        if let Some(button) = control.find_all(&view).into_iter().find(|button| {
            button.query_descendants().match_inherits("KitPress").find_all().iter().any(|press| {
                press.query_descendants().match_inherits("FocusScope").find_all().iter()
                    .any(|scope| harness_support::focus_is_in(ui.window(), scope))
            })
        }) {
            focused = Some((view, button));
            break;
        }
    }
    let Some((view, button)) = focused else {
        return ctx.expect(false, "settings-recovery", format!("Tab never reached Close This Note; final focus {:?}",
            harness_support::focus_path(ui.window())));
    };
    let credit = Credit::pressed(&view.root, &button).drives("SettingsRecoveryModel.dismiss");
    keys(&ui, "Space");
    let model = ui.global::<SettingsRecoveryModel>();
    let gone = ctx.wait_for("Space dismisses the settings banner", WAIT, || {
        !model.get_notice_visible() && model.get_corrections().is_empty()
            && control.find_all(&uiprobe::view::WindowView::of("MainWindow", &ui)).is_empty()
    });
    credit.judge(gone);
    if !gone {
        return false;
    }
    pump(150);
    let after = workspace_y(ctx);
    ctx.expect(
        before.zip(after).is_some_and(|(before, after)| after < before),
        "settings-recovery",
        format!("the workspace did not take the note's row: {before:?}, {after:?}"),
    );
    ctx.wait_for("the workspace receives the keyboard after the note closes", WAIT, || {
        harness_support::keyboard_holder(ui.window()) != KeyboardHolder::Nothing
    })
}

fn stored_exposure(path: &Path) -> Result<u64, String> {
    let text = fs::read_to_string(path).map_err(|why| format!("{}: {why}", path.display()))?;
    let document: toml::Table = toml::from_str(&text).map_err(|why| format!("invalid settings document: {why}"))?;
    document.get("settings").and_then(|settings| settings.get("exposure"))
        .and_then(toml::Value::as_float).map(f64::to_bits)
        .ok_or_else(|| "settings.exposure is missing or is not a float".to_owned())
}

fn read_exposure_after_write(wanted: Option<u64>) -> Result<u64, String> {
    let path = harness_support::settings_path();
    super::read_back("settings-read", move || {
        let deadline = Instant::now() + WAIT;
        loop {
            let found = stored_exposure(&path);
            if wanted.is_none_or(|bits| found.as_ref() == Ok(&bits)) || Instant::now() >= deadline {
                return found;
            }
            // File publication is asynchronous. Let the writer progress between observations.
            std::thread::park_timeout(Duration::from_millis(50));
        }
    })
}

/// Closing the note about adjusted settings stores them, so the next start says nothing.
fn close_the_note(ctx: &mut Ctx<'_>) {
    let original = read_exposure_after_write(None);
    if !ctx.expect(original.as_ref() == Ok(&99.0_f64.to_bits()),
        "settings-recovery", format!("the unadjusted file should hold 99.0 before dismissal, read {:?}",
            original.map(f64::from_bits))) {
        return;
    }
    let noted = !ctx
        .app
        .ui()
        .global::<SettingsRecoveryModel>()
        .get_corrections()
        .is_empty();
    ctx.expect(noted, "settings-recovery", "the start must name what it adjusted");
    if !close_note_with_the_keyboard(ctx) {
        return;
    }
    // Observe the writer's actual publication without initiating another write or flush.
    let persisted = read_exposure_after_write(Some(5.0_f64.to_bits()));
    if !ctx.expect(persisted.as_ref() == Ok(&5.0_f64.to_bits()),
        "settings-recovery", format!("the file should hold 5.0 after dismissal, read {:?}",
            persisted.map(f64::from_bits))) {
        return;
    }
    if !ctx.restart("close the note about adjusted settings", || Ok(())) {
        return;
    }
    let model = ctx.app.ui().global::<SettingsRecoveryModel>();
    let quiet = !model.get_notice_visible() && model.get_corrections().is_empty();
    ctx.expect(
        quiet,
        "settings-recovery",
        "the stored values must not be named again",
    );
}

fn close_without_edits(ctx: &mut Ctx<'_>) {
    let recovery_visible = {
        let model = ctx.app.ui().global::<SettingsRecoveryModel>();
        model.get_notice_visible()
            && model.get_actions_available()
            && model.get_message().contains("Saving is paused")
    };
    ctx.expect(
        recovery_visible,
        "settings-recovery",
        "startup must show suspended saving",
    );
    check_closed_settings(ctx, "close without edits", INCOMPATIBLE);
}

fn retry_repaired_file(ctx: &mut Ctx<'_>) {
    let path = harness_support::settings_path();
    if let Err(error) = fs::write(&path, REPAIRED) {
        ctx.expect(
            false,
            "settings-recovery",
            format!("could not seed repair: {error}"),
        );
        return;
    }
    let (pressed, shows_restart) = {
        let model = ctx.app.ui().global::<SettingsRecoveryModel>();
        let pressed = driving::press(ctx.app, Control::named("Retry Reading"));
        let shows_restart = wait_until(WAIT, || {
            model.get_notice_visible()
                && !model.get_busy()
                && !model.get_actions_available()
                && model.get_message().contains("Restart to use it")
        });
        (pressed, shows_restart)
    };
    match pressed {
        Ok(credit) => credit.judge(shows_restart),
        Err(why) => {
            ctx.expect(false, "settings-recovery", why);
        }
    }
    ctx.expect(
        shows_restart,
        "settings-recovery",
        "retry must show that restarting can load repaired settings",
    );
    check_closed_settings(ctx, "retry repaired settings", REPAIRED);
}

fn export_original(ctx: &mut Ctx<'_>) {
    let backup = ctx.scratch_file("verified-settings-backup.toml");
    harness_support::queue_picker_path(backup.clone());
    let enabled = {
        let model = ctx.app.ui().global::<SettingsRecoveryModel>();
        model.invoke_backup_and_enable();
        wait_until(WAIT, || {
            model.get_notice_visible()
                && !model.get_busy()
                && !model.get_actions_available()
                && model.get_message().contains("Saving is enabled")
        })
    };
    ctx.expect(
        enabled,
        "settings-recovery",
        "successful export and first save must show that saving is enabled",
    );
    close_notice(ctx);
    ctx.expect(
        fs::read(harness_support::settings_path())
            .is_ok_and(|bytes| bytes != INCOMPATIBLE.as_bytes()),
        "settings-recovery",
        "explicit recovery must commit the session settings before reporting success",
    );
    let mut backup_matches = false;
    let mut settings_saved = false;
    ctx.restart("export original settings", || {
        backup_matches = fs::read(&backup).is_ok_and(|bytes| bytes == INCOMPATIBLE.as_bytes());
        settings_saved = fs::read(harness_support::settings_path())
            .is_ok_and(|bytes| bytes != INCOMPATIBLE.as_bytes());
        Ok(())
    });
    ctx.expect(
        backup_matches,
        "settings-recovery",
        "the backup must hold the original settings bytes after closing",
    );
    ctx.expect(
        settings_saved,
        "settings-recovery",
        "closing after a verified export must save the session settings",
    );
}

fn check_closed_settings(ctx: &mut Ctx<'_>, label: &str, expected: &str) {
    let mut preserved = false;
    ctx.restart(label, || {
        preserved = fs::read(harness_support::settings_path())
            .is_ok_and(|bytes| bytes == expected.as_bytes());
        Ok(())
    });
    ctx.expect(
        preserved,
        "settings-recovery",
        "closing during recovery must preserve the settings file byte for byte",
    );
}
