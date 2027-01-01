//! The steps of the Angle Sweep's export row: the short sweep it saves, and the dialogs that
//! write nothing.

use super::{
    super::{Row, expect_exact_message, run_row, toast_says},
    WORK_BOUND,
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{MainWindow, SweepModel, harness_support};
use pleochroma_editor::sweep::CSV_COPIED;
use slint::ComponentHandle;
use std::{fs, path::Path};

/// Opens the sweep dialog in the wanted mode and fills its form with a short range.
pub(super) fn fill_short_sweep(ui: &MainWindow, two_dimensional: bool) -> bool {
    let sweep = ui.global::<SweepModel>();
    sweep.invoke_open_dialog();
    pump(300);
    sweep.set_mode(i32::from(two_dimensional));
    sweep.invoke_mode_changed();
    pump(200);
    let one_degree_up = |from: slint::SharedString| {
        from.trim()
            .parse::<f64>()
            .ok()
            .map(|from| slint::SharedString::from(format!("{:.2}", from + 1.0)))
    };
    let Some(to) = one_degree_up(sweep.get_from_text()) else {
        return false;
    };
    sweep.set_to_text(to);
    sweep.set_step_text("1".into());
    sweep.set_tilt_average(false);
    if two_dimensional {
        let Some(to) = one_degree_up(sweep.get_from_b_text()) else {
            return false;
        };
        sweep.set_to_b_text(to);
        sweep.set_step_b_text("1".into());
        sweep.invoke_form_changed_2d();
    } else {
        sweep.invoke_form_changed();
    }
    pump(100);
    true
}

/// Refuses the sweep's thread once, then runs the filled form until its rows are there.
pub(super) fn refused_then_run(ctx: &mut Ctx<'_>, ui: &MainWindow, two_dimensional: bool) -> bool {
    let sweep = ui.global::<SweepModel>();
    let row = Row {
        thread: if two_dimensional {
            "angle-sweep-2d"
        } else {
            "angle-sweep"
        },
        start: &|| {
            if two_dimensional {
                sweep.invoke_run_2d();
            } else {
                sweep.invoke_run();
            }
        },
        told: &|| toast_says(ui, "The sweep could not start"),
        free: &|| !sweep.get_running(),
        again: &|| {
            let shown = if two_dimensional {
                sweep.get_has_results_2d()
            } else {
                sweep.get_has_results()
            };
            shown && !sweep.get_running()
        },
    };
    run_row(ctx, &row)
}

/// Whether this action's exact message reached the main window after its start.
pub(super) fn heard(mark: usize, kind: &str, sentence: &str) -> bool {
    harness_support::messages_since(mark).iter().any(|message| {
        message.window == "MainWindow" && message.kind == kind && message.text == sentence
    })
}

/// Copies the completed table and compares its captured bytes after the copy worker replies.
pub(super) fn copied_csv(
    ctx: &mut Ctx<'_>,
    sweep: &SweepModel<'_>,
    two_dimensional: bool,
    target: &Path,
    file: &str,
) -> Option<Vec<u8>> {
    let previous = harness_support::take_clipboard_writes();
    if !ctx.expect(
        previous.is_empty(),
        "sweep-csv-copy",
        format!("{file}: {} clipboard writes arrived before Copy CSV", previous.len()),
    ) {
        return None;
    }
    let mark = harness_support::message_mark();
    if two_dimensional {
        sweep.invoke_copy_csv_2d();
    } else {
        sweep.invoke_copy_csv();
    }
    if !ctx.wait_for(&format!("Copy CSV for {file} replies"), WORK_BOUND, || {
        heard(mark, "success", CSV_COPIED)
    }) || !expect_exact_message(ctx, mark, "success", CSV_COPIED)
    {
        return None;
    }
    let captured = harness_support::take_clipboard_writes();
    let saved = fs::read(target);
    let matches = match (captured.as_slice(), saved.as_ref()) {
        ([copied], Ok(bytes)) => !copied.is_empty() && copied.as_bytes() == bytes.as_slice(),
        _ => false,
    };
    if !ctx.expect(
        matches,
        "sweep-csv",
        format!(
            "{file} is not the shown table: {} clipboard writes, saved byte count {:?}",
            captured.len(), saved.as_ref().map(Vec::len),
        ),
    ) {
        return None;
    }
    saved.ok()
}

/// A dismissed save dialog consumes Cancel without starting a writer, writing or saying anything.
pub(super) fn dismissed_save(
    ctx: &mut Ctx<'_>,
    file: &str,
    target: &Path,
    saved: &[u8],
    save: &dyn Fn(),
) -> bool {
    if !ctx.expect(
        harness_support::pending_picker_answers() == 0,
        "sweep-csv-dismissed",
        format!("the picker queue for {file} was not empty before Cancel"),
    ) {
        return false;
    }
    let mark = harness_support::message_mark();
    let writer = harness_support::refuse_next_thread("sweep-csv");
    harness_support::queue_picker_cancel();
    save();
    let no_writer = writer.withdraw();
    let pending = harness_support::pending_picker_answers();
    let messages = harness_support::messages_since(mark).len();
    let same_file = fs::read(target).is_ok_and(|contents| contents.as_slice() == saved);
    ctx.expect(
        pending == 0 && no_writer && messages == 0 && same_file,
        "sweep-csv-dismissed",
        format!("Cancel for {file}: {pending} picker answers pending, no writer {no_writer}, {messages} messages, file unchanged {same_file}"),
    )
}

/// A save onto a folder fails and leaves the folder and its file alone.
pub(super) fn folder_in_the_way(ctx: &mut Ctx<'_>, file: &str, save: &dyn Fn()) -> bool {
    let folder = ctx.scratch_file(&format!("folder-{file}"));
    let kept = folder.join("kept.txt");
    let made = fs::create_dir(&folder).and_then(|()| fs::write(&kept, "kept"));
    if !ctx.expect(
        made.is_ok() && harness_support::pending_picker_answers() == 0,
        "sweep-csv-folder",
        format!("could not prepare an unused folder and picker for {file}: {made:?}"),
    ) {
        return false;
    }
    let mark = harness_support::message_mark();
    harness_support::queue_picker_path(folder.clone());
    // No event-loop pump since Cancel. The next picker can claim its answer only if
    // the previous picker released its turn before returning.
    save();
    if !ctx.expect(
        harness_support::pending_picker_answers() == 0,
        "sweep-csv-folder",
        format!("the picker for the folder of {file} did not take its own answer after Cancel"),
    ) {
        return false;
    }
    let expected = format!(
        "Could not write {} (the destination is not a regular file). Nothing was saved.",
        folder.display(),
    );
    let told = ctx.wait_for(&format!("the folder in the way of {file} is told"), WORK_BOUND, || {
        heard(mark, "error", &expected)
    });
    let intact = ctx.expect(
        harness_support::pending_picker_answers() == 0
            && folder.is_dir()
            && fs::read_to_string(&kept).is_ok_and(|text| text == "kept"),
        "sweep-csv-folder",
        format!("the folder of {file} was touched or the picker answer was not consumed"),
    );
    told && expect_exact_message(ctx, mark, "error", &expected) && intact
}
