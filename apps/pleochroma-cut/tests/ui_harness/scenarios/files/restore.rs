//! Scenarios: the offer of a recovery file or a recent design at the start.

mod failed_delete;
mod long_solve;

use super::{
    super::{
        Scenario,
        editor::{
            Card, duplicate_first_tier, expect_template_replacement, show_edit_tab, shown_design,
            template_design,
        },
        existing_install,
    },
    save_as,
};
use crate::support::{self, Ctx, app::pump, driving, effects::Credit};
use pleochroma_cut::{
    BatchModel, CommandModel, EditorModel, MainWindow, harness_routes::control::Control,
    harness_support,
};
use pleochroma_formats::native::design::{DESIGN_EXTENSION, FileKind, detect_kind};
use slint::ComponentHandle;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

/// The scenarios of this file; the start-up prompt is the first.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "startup_restore_prompt",
            seed: existing_install,
            run: startup_restore_prompt,
        },
        Scenario {
            name: "the_window_does_not_look_at_recent_files_itself",
            seed: existing_install,
            run: the_window_does_not_look_at_recent_files_itself,
        },
        Scenario {
            name: "an_open_design_is_not_interrupted_by_a_late_offer",
            seed: existing_install,
            run: an_open_design_is_not_interrupted_by_a_late_offer,
        },
        Scenario {
            name: "a_failed_delete_keeps_the_offer",
            seed: existing_install,
            run: failed_delete::a_failed_delete_keeps_the_offer,
        },
        Scenario {
            name: "the_next_start_does_not_offer_a_live_snapshot",
            seed: existing_install,
            run: the_next_start_does_not_offer_a_live_snapshot,
        },
        Scenario {
            name: "the_next_start_offers_only_unanswered_work",
            seed: existing_install,
            run: the_next_start_offers_only_unanswered_work,
        },
        Scenario {
            name: "an_autosave_is_written_during_a_long_solve",
            seed: existing_install,
            run: long_solve::an_autosave_is_written_during_a_long_solve,
        },
    ]
}

/// The recovery files that lie beside the settings file.
fn recovery_files() -> Vec<PathBuf> {
    let Some(folder) = harness_support::settings_path()
        .parent()
        .map(Path::to_path_buf)
    else {
        return Vec::new();
    };
    let suffix = format!(".autosave.{DESIGN_EXTENSION}");
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.to_string_lossy().ends_with(&suffix))
        .collect()
}

/// A template design saved to `file_name`; `None` records the finding.
fn saved_design(ctx: &mut Ctx<'_>, file_name: &str) -> Option<PathBuf> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    save_as(ctx, file_name)
}

/// Edits the design and waits past the autosave interval for its recovery file.
fn edit_until_autosaved(ctx: &mut Ctx<'_>) -> bool {
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return false;
    }
    pump(121_000);
    ctx.wait_for(
        "the autosave writes a recovery file",
        Duration::from_secs(10),
        || !recovery_files().is_empty(),
    )
}

fn expect_no_recovery_file(ctx: &mut Ctx<'_>, after: &str) {
    ctx.wait_for(
        &format!("no recovery file after {after}"),
        Duration::from_secs(10),
        || recovery_files().is_empty(),
    );
}

/// Presses `button` of the recovery question; a button that cannot be pressed is a finding.
fn press_answer(ctx: &mut Ctx<'_>, button: &str) -> Option<Credit> {
    let control = Control::named(button).inside_component("ConfirmActionDialog");
    match driving::press(ctx.app, control) {
        Ok(credit) => Some(credit),
        Err(why) => {
            ctx.expect(false, "restore-button", format!("{button}: {why}"));
            None
        }
    }
}

/// The file of an instance that runs is not offered; once the instance has ended it is.
fn the_next_start_does_not_offer_a_live_snapshot(ctx: &mut Ctx<'_>) {
    let Some(source) = saved_design(ctx, "live_source.psdd") else {
        return;
    };
    let contents = fs::read(&source).unwrap_or_default();
    let epoch = "11111111-1111-4111-8111-111111111111";
    let name = format!(
        "recovery-live.22222222-2222-4222-8222-222222222222.{epoch}.1.1.autosave.{DESIGN_EXTENSION}"
    );
    let mut marker = None;
    let Some(leftover) = relaunch_with_recovery_file(ctx, &name, &contents, |folder| {
        marker = harness_support::hold_live_marker(folder, epoch).ok();
    }) else {
        return;
    };
    if !ctx.expect(marker.is_some(), "fixtures", "the marker cannot be held") {
        return;
    }
    {
        let ui = ctx.app.ui().clone_strong();
        let editor = ui.global::<EditorModel>();
        ctx.wait_for("the look ends", Duration::from_secs(10), || {
            !editor.get_startup_restore_pending()
        });
        ctx.expect(
            editor.get_startup_restore_path().is_empty(),
            "live-snapshot",
            "the file of a running instance is offered",
        );
    }
    drop(marker);
    if !ctx.restart("restart after the other instance ended", || Ok(())) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let wanted = leftover.display().to_string();
    ctx.wait_for("the file is offered", Duration::from_secs(10), || {
        editor.get_startup_restore_path().as_str() == wanted
    });
}

/// Undo to the saved state, New with Discard, closing with Discard, and Recover followed by
/// Save each leave no recovery file.
fn the_next_start_offers_only_unanswered_work(ctx: &mut Ctx<'_>) {
    let Some(source) = saved_design(ctx, "unanswered.psdd") else {
        return;
    };
    let contents = fs::read(&source).unwrap_or_default();

    if !edit_until_autosaved(ctx) {
        return;
    }
    ctx.app.ui().global::<EditorModel>().invoke_undo();
    pump(121_000);
    expect_no_recovery_file(ctx, "Undo back to the saved state");

    if !edit_until_autosaved(ctx) {
        return;
    }
    if !expect_template_replacement(ctx, Card::First, "template-design") {
        return;
    }
    expect_no_recovery_file(ctx, "New with Discard");

    if !edit_until_autosaved(ctx) {
        return;
    }
    {
        let ui = ctx.app.ui().clone_strong();
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::CloseRequested);
        if !ctx.wait_for("the close question opens", Duration::from_secs(10), || {
            ui.get_close_confirm_open()
        }) {
            return;
        }
        ui.invoke_close_confirm_discard();
    }
    expect_no_recovery_file(ctx, "closing with Discard");

    if relaunch_with_leftover_autosave(ctx, &contents).is_none() {
        return;
    }
    {
        let ui = ctx.app.ui().clone_strong();
        let editor = ui.global::<EditorModel>();
        if !ctx.wait_for(
            "the recovery file is offered",
            Duration::from_secs(5),
            || !editor.get_startup_restore_path().is_empty(),
        ) {
            return;
        }
        let Some(credit) = press_answer(ctx, "Recover") else {
            return;
        };
        let recovered = ctx.wait_for("Recover opens the design", Duration::from_secs(15), || {
            editor.get_is_dirty()
        });
        credit.judge(recovered);
    }
    if save_as(ctx, "recovered.psdd").is_none() {
        return;
    }
    expect_no_recovery_file(ctx, "Recover and Save");
    if !ctx.restart("restart after the Save", || Ok(())) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for("the look ends", Duration::from_secs(10), || {
        !editor.get_startup_restore_pending()
    });
    ctx.expect(
        !editor.get_startup_restore_is_autosave() || editor.get_startup_restore_path().is_empty(),
        "restore-file",
        "a saved design is offered as unsaved work",
    );
}

/// Relaunches the app with a leftover autosave in the profile's settings directory (written
/// after the app data wipe a plain relaunch makes). Returns the autosave's path.
fn relaunch_with_leftover_autosave(ctx: &mut Ctx<'_>, contents: &[u8]) -> Option<PathBuf> {
    let name = format!("untitled.autosave.{DESIGN_EXTENSION}");
    relaunch_with_recovery_file(ctx, &name, contents, |_| {})
}

/// [`relaunch_with_leftover_autosave`] for a file named `name`; `before_launch` gets the
/// settings directory once the file is there.
fn relaunch_with_recovery_file(
    ctx: &mut Ctx<'_>,
    name: &str,
    contents: &[u8],
    before_launch: impl FnOnce(&Path),
) -> Option<PathBuf> {
    let mut leftover = None;
    let started = ctx.relaunch_seeded("startup restore", |profile| {
        let settings = harness_support::settings_path();
        let dir = settings.parent().ok_or("the settings file has no folder")?;
        let path = dir.join(name);
        if !profile.contains(&path) {
            return Err(format!(
                "the autosave path {} is outside the profile",
                path.display()
            ));
        }
        fs::create_dir_all(dir)
            .and_then(|()| fs::write(&path, contents))
            .map_err(|e| format!("cannot write the autosave: {e}"))?;
        before_launch(dir);
        leftover = Some(path);
        Ok(())
    });
    if started { leftover } else { None }
}

/// What "Recover" must do: the autosaved design opens with its tiers, title and extras.
/// Whether the design and its title both came.
fn expect_recovered_design(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    signature: &str,
    title: &str,
) -> bool {
    let editor = ui.global::<EditorModel>();
    let opened = ctx.wait_for(
        "Recover opens the autosaved design (tiers, metadata and extras)",
        Duration::from_secs(15),
        || shown_design(ui) == signature,
    );
    let titled = ctx.expect(
        editor.get_design_title().as_str() == title,
        "recover-title",
        format!(
            "title {:?} after Recover, autosave {title:?}",
            editor.get_design_title()
        ),
    );
    ctx.check_health("startup restore: Recover");
    opened && titled
}

/// A leftover autosave raises the "Recover Unsaved Work?" prompt at startup. Proves "Not Now"
/// closes it and keeps the file, "Delete" closes it and removes the file (what the code
/// promises: the file is the user's unsaved work, only an explicit Delete discards it), and
/// "Recover" opens a real design with the autosave's tiers and title. The autosave is a real
/// saved design.
fn startup_restore_prompt(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    pump(300);
    let (signature, title) = {
        let ui = ctx.app.ui().clone_strong();
        (
            shown_design(&ui),
            ui.global::<EditorModel>().get_design_title().to_string(),
        )
    };
    let Some(source) = save_as(ctx, &format!("recover_source.{DESIGN_EXTENSION}")) else {
        return;
    };
    let contents = fs::read(&source).unwrap_or_default();
    if !ctx.expect(
        !signature.is_empty() && !title.is_empty() && detect_kind(&contents) == FileKind::Design,
        "document-identity",
        "the autosave source has no tiers, no title or no design header",
    ) {
        return;
    }
    for (button, delete) in [("Not Now", false), ("Delete", true), ("Recover", false)] {
        let Some(leftover) = relaunch_with_leftover_autosave(ctx, &contents) else {
            return;
        };
        let ui = ctx.app.ui().clone_strong();
        let editor = ui.global::<EditorModel>();
        let offered = ctx.wait_for(
            "the startup restore prompt appears",
            Duration::from_secs(5),
            || !editor.get_startup_restore_path().is_empty(),
        );
        if !offered {
            continue;
        }
        ctx.expect(
            editor.get_startup_restore_is_autosave(),
            "restore-is-autosave",
            "the prompt does not know the leftover file is an autosave",
        );
        let name = leftover
            .file_name()
            .map_or_default(|n| n.to_string_lossy().into_owned());
        ctx.expect(
            editor.get_startup_restore_path().contains(name.as_str()),
            "restore-path",
            format!(
                "the prompt offers {:?}, expected a path ending in {name}",
                editor.get_startup_restore_path()
            ),
        );
        if !delete {
            ctx.sweep_main_at_sizes("startup restore prompt");
        }
        let Some(credit) = press_answer(ctx, button) else {
            continue;
        };
        // "Delete" answers from a worker: the question stays until the answer is there.
        let closed = ctx.wait_for(
            &format!("the prompt closes after {button}"),
            Duration::from_secs(10),
            || editor.get_startup_restore_path().is_empty(),
        );
        pump(300);
        if button == "Recover" {
            let recovered = expect_recovered_design(ctx, &ui, &signature, &title);
            credit.judge(closed && recovered);
            continue;
        }
        let file_right = ctx.expect(
            leftover.exists() != delete,
            "restore-file",
            format!(
                "after {button} the autosave exists: {} (expected {})",
                leftover.exists(),
                !delete
            ),
        );
        credit.judge(closed && file_right);
        ctx.check_health(&format!("startup restore: {button}"));
    }
}

/// Neither look for a design to offer runs on the window thread.
fn the_window_does_not_look_at_recent_files_itself(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let (Some(_), Some(second), Some(newest)) = (
        save_as(ctx, "third.psdd"),
        save_as(ctx, "second.psdd"),
        save_as(ctx, "first.psdd"),
    ) else {
        return;
    };
    if !ctx.expect(
        fs::remove_file(&newest).is_ok(),
        "fixtures",
        "the newest file cannot be removed",
    ) {
        return;
    }
    let _ = harness_support::take_window_thread_work();
    if !ctx.restart("restart with a missing recent file", || Ok(())) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let wanted = second.display().to_string();
    ctx.wait_for(
        "the second file is offered",
        Duration::from_secs(10),
        || editor.get_startup_restore_path().as_str() == wanted,
    );
    ctx.expect(
        !editor.get_startup_restore_is_autosave(),
        "restore-is-autosave",
        "a recent file is offered as a recovery file",
    );
    let work = harness_support::take_window_thread_work();
    ctx.expect(work.is_empty(), "window-thread-work", format!("{work:?}"));
}

fn restart_with_a_held_offer(ctx: &mut Ctx<'_>) -> Option<harness_support::GateHold> {
    let mut hold = None;
    // Install the gate between windows so it cannot suspend the old window's shutdown.
    if !ctx.restart("restart with the looks held", || {
        hold = Some(harness_support::STARTUP_SCANS.block());
        Ok(())
    }) {
        return None;
    }
    let hold = hold?;
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new window's recovery scan is held",
        Duration::from_secs(10),
        || {
            hold.waiting() == 1
                && editor.get_startup_restore_pending()
                && editor.get_startup_restore_path().is_empty()
        },
    )
    .then_some(hold)
}

fn open_while_the_offer_waits(ctx: &mut Ctx<'_>, path: &Path) -> bool {
    let Some(hold) = restart_with_a_held_offer(ctx) else {
        return false;
    };
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let epoch = || harness_support::design_revision().map(|(epoch, _)| epoch);
    let before = epoch();
    let open_before = harness_support::opened_designs().len();
    if !open_picker_over_held_scan(ctx, &ui, path) {
        return false;
    }
    let chosen = path.display().to_string();
    let file_name = path.file_name().unwrap_or_default().to_string_lossy();
    let opened = crate::support::app::wait_until(Duration::from_secs(10), || {
        epoch().is_some()
            && epoch() != before
            && ui.get_loaded_design_name().as_str() == file_name
            && harness_support::opened_designs().get(open_before..)
                == Some(std::slice::from_ref(&chosen))
            && harness_support::pending_picker_answers() == 0
            && hold.waiting() == 1
    });
    if !ctx.expect(opened, "native-open-while-scan-held", format!(
        "expected {chosen:?}; epoch {before:?} -> {:?}, loaded name {:?}, receipts {:?}, pending answers {}, waiting scans {}, toast {:?}",
        epoch(), ui.get_loaded_design_name(), harness_support::opened_designs().get(open_before..),
        harness_support::pending_picker_answers(), hold.waiting(), ui.get_toast_message()
    )) {
        return false;
    }
    let opened = harness_support::editor_design_dump();
    hold.release();
    if !ctx.wait_for("the held scan exits", Duration::from_secs(10), || {
        hold.waiting() == 0 && !editor.get_startup_restore_pending()
    }) {
        return false;
    }
    let stays = support::stays(
        "no late offer over the chosen file",
        Duration::from_millis(500),
        || {
            editor.get_startup_restore_path().is_empty()
                && harness_support::editor_design_dump() == opened
        },
    );
    ctx.expect(stays.is_ok(), "late-offer", stays.err().unwrap_or_default())
}

fn open_picker_over_held_scan(ctx: &mut Ctx<'_>, ui: &MainWindow, path: &Path) -> bool {
    if !ctx.wait_for(
        "the independent preview scan settles",
        Duration::from_secs(10),
        || !harness_support::startup_preview_scan_pending(),
    ) {
        return false;
    }
    let batch = ui.global::<BatchModel>();
    if batch.get_preview_visible()
        && batch.get_preview_confirming()
        && !batch.get_preview_offer_from_import()
    {
        let control = Control::named("Not Now").inside_component("PreviewBatchDialog");
        let credit = match driving::pointer_press(ctx.app, control) {
            Ok(credit) => credit,
            Err(why) => return ctx.expect(false, "held-scan-preview-offer", why),
        };
        let closed = !batch.get_preview_visible() && !batch.get_preview_confirming();
        credit.judge(closed);
        if !ctx.expect(
            closed,
            "held-scan-preview-offer",
            "the separate preview offer stayed open",
        ) {
            return false;
        }
    }
    let commands = ui.global::<CommandModel>();
    if !ctx.expect(
        commands.invoke_can("file.open".into())
            && ui.get_open_dialog().is_empty()
            && !ui.get_question_open()
            && harness_support::pending_picker_answers() == 0
            && ui.global::<EditorModel>().get_startup_restore_pending(),
        "held-scan-open-command",
        format!(
            "dialog {:?}, question open {}, Open availability {:?}, pending answers {}",
            ui.get_open_dialog(),
            ui.get_question_open(),
            commands.invoke_why_not("file.open".into()),
            harness_support::pending_picker_answers()
        ),
    ) {
        return false;
    }
    // Move into the main window's keyboard tree before using the global Open shortcut.
    ctx.press("Tab");
    harness_support::queue_picker_path(path);
    let picker = harness_support::FILE_DIALOGS.block();
    ctx.press("Ctrl+O");
    let reached =
        crate::support::app::wait_until(Duration::from_secs(10), || picker.waiting() == 1);
    let began = ctx.expect(
        reached && harness_support::pending_picker_answers() == 0,
        "held-scan-open-picker",
        format!(
            "Ctrl+O: waiting {}, pending {}, focus {:?}, toast {:?}",
            picker.waiting(),
            harness_support::pending_picker_answers(),
            harness_support::focus_path(ui.window()),
            ui.get_toast_message()
        ),
    );
    picker.release();
    began
}

/// An offer that comes late does not interrupt the open design or a window that gave up waiting.
fn an_open_design_is_not_interrupted_by_a_late_offer(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let Some(opened) = save_as(ctx, "edited_while_offer_waits.psdd") else {
        return;
    };
    if !template_design(ctx, Card::Last)
        || save_as(ctx, "late_offer.psdd").is_none()
        || !open_while_the_offer_waits(ctx, &opened)
    {
        return;
    }
    let Some(hold) = restart_with_a_held_offer(ctx) else {
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    pump(5_100);
    let gave_up = ctx.expect(
        !editor.get_startup_restore_pending() && hold.waiting() == 1,
        "give-up",
        "the window did not give up while the worker was held",
    );
    hold.release();
    if !gave_up
        || !ctx.wait_for("the expired look exits", Duration::from_secs(10), || {
            hold.waiting() == 0
        })
    {
        return;
    }
    let stays = support::stays("no late offer", Duration::from_millis(500), || {
        editor.get_startup_restore_path().is_empty()
    });
    ctx.expect(stays.is_ok(), "late-offer", stays.err().unwrap_or_default());
}
