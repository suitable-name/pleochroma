//! Scenarios: actions whose thread the system refuses. Each says why, is no longer running, and
//! the next try works. An action is a row: the thread's name, how a person starts it, what must
//! be shown, what must be free afterwards, and what the next try must reach. The rule test
//! `tests/rules/threads.rs` names the row or unit test of every thread.
//!
//! Every action is a scenario of its own, so a failed one hides no other.

mod background;
mod copies;
mod cutting;
mod design;
mod folder;
mod job_dialogs;
mod launch;
mod library;
mod pattern;
mod reference;
mod rough_shape;
mod variants;

use super::{
    Piece, Scenario,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    files::save_as,
    vault_held_save::select_saved_row,
};
use crate::support::{Ctx, app::wait_until};
use pleochroma_cut::{
    BatchModel, EditorModel, LibraryModel, MainWindow, RiBatchModel, ViewportModel,
    harness_effects::judges::retries::{CAUSE, did_one_design, is_refusal},
    harness_support,
};
use pleochroma_formats::native::design::DESIGN_EXTENSION;
use slint::ComponentHandle;
use std::time::Duration;

/// How long a step is waited for.
const STEP_BOUND: Duration = Duration::from_secs(60);

/// The scenarios of this file and its parts.
pub fn pieces() -> Vec<Piece> {
    let mut all = step_pieces(
        "a_refused_batch_or_copy_is_not_left_running",
        selected_template,
        &[
            ("clipboard_copy", clipboard_copy),
            ("tilt_scan", tilt_scan),
            ("tilt_batch", tilt_batch),
            ("preview_batch", preview_batch),
            ("ri_count", ri_count),
            ("ri_batch", ri_batch),
            ("open_design_curves", open_design_curves),
        ],
    );
    all.extend(background::scenarios().into_iter().map(Piece::from));
    all.extend(copies::scenarios().into_iter().map(Piece::from));
    all.extend(cutting::scenarios().into_iter().map(Piece::from));
    all.extend(design::pieces());
    all.extend(folder::scenarios().into_iter().map(Piece::from));
    all.extend(job_dialogs::scenarios().into_iter().map(Piece::from));
    all.extend(library::pieces());
    all.extend(pattern::scenarios().into_iter().map(Piece::from));
    all.extend(reference::scenarios().into_iter().map(Piece::from));
    all.extend(rough_shape::scenarios().into_iter().map(Piece::from));
    all.extend(launch::pieces());
    all.extend(variants::scenarios().into_iter().map(Piece::from));
    all
}

/// One action, or a few that need the same preparation: a scenario of its own.
type Step = fn(&mut Ctx<'_>, &MainWindow) -> bool;

/// A piece per step, named "<scenario>:<step>", each on a fresh app that `setup` prepared.
fn step_pieces(
    scenario: &'static str,
    setup: fn(&mut Ctx<'_>) -> Option<MainWindow>,
    steps: &[(&'static str, Step)],
) -> Vec<Piece> {
    steps
        .iter()
        .map(|&(name, step)| {
            let piece = format!("{scenario}:{name}");
            let label = piece.clone();
            Piece::new(piece, existing_install, move |ctx: &mut Ctx<'_>| {
                let Some(ui) = setup(ctx) else {
                    return;
                };
                if step(ctx, &ui) {
                    ctx.check_health(&label);
                }
            })
        })
        .collect()
}

/// A template design saved as `file_name` (without the ending).
fn saved_template(ctx: &mut Ctx<'_>, file_name: &str) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    save_as(ctx, &format!("{file_name}.{DESIGN_EXTENSION}"))?;
    Some(ctx.app.ui().clone_strong())
}

/// The saved template with its library row selected.
fn selected_template(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    let ui = saved_template(ctx, "batches")?;
    select_saved_row(ctx, &ui).then_some(ui)
}

/// The scenarios that have to run before the rest of the program's.
pub fn first_scenarios() -> Vec<Scenario> {
    background::first_scenarios()
}

/// One refused start of a window action.
struct Row<'a> {
    /// The thread's name.
    thread: &'static str,
    /// Starts the action the way a person does.
    start: &'a dyn Fn(),
    /// Whether the refusal is shown.
    told: &'a dyn Fn() -> bool,
    /// Whether nothing of the action is left running.
    free: &'a dyn Fn() -> bool,
    /// Whether the next try got where it goes: a result that was not there before it. Not a flag
    /// that is set before the thread starts, and not the absence of the refusal. It is the last
    /// field: a rule test reads it.
    again: &'a dyn Fn() -> bool,
}

/// Refuses the row's thread, starts the action, checks what is told and given back, and starts
/// it again.
fn run_row(ctx: &mut Ctx<'_>, row: &Row<'_>) -> bool {
    run_row_within(ctx, row, STEP_BOUND)
}

/// [`run_row`] with its own bound for the next try, for a result that takes long to appear.
fn run_row_within(ctx: &mut Ctx<'_>, row: &Row<'_>, bound: Duration) -> bool {
    let name = row.thread;
    if check_refused_row(ctx, row, || format!("the refused {name} left its action running")).is_none() {
        return false;
    }
    read_notices();
    (row.start)();
    ctx.wait_for(&format!("the next {name} works"), bound, row.again)
}

/// Returns whether a proven refusal left its action free.
fn check_refused_row(ctx: &mut Ctx<'_>, row: &Row<'_>, detail: impl FnOnce() -> String) -> Option<bool> {
    refused(ctx, row.thread, row.start, row.told)
        .then(|| ctx.expect((row.free)(), "refused-thread-free", detail()))
}

/// Whether the toast on screen starts its sentence with `what` and names the cause.
fn toast_says(ui: &MainWindow, what: &str) -> bool {
    ui.get_toast_visible() && is_refusal(&ui.get_toast_message(), what)
}

/// Expects every error and warning after `mark` that `wanted` accepts, so that none of them is
/// left for the health check; any other one stays.
fn read_messages(ctx: &mut Ctx<'_>, mark: usize, wanted: impl Fn(&str) -> bool) {
    for message in harness_support::messages_since(mark) {
        if matches!(message.kind.as_str(), "error" | "warning") && wanted(&message.text) {
            ctx.expect_message(mark, &message.kind, &message.text);
        }
    }
}

/// Checks the one exact warning or error attributed to this action and consumes it.
fn expect_exact_message(ctx: &mut Ctx<'_>, mark: usize, kind: &str, sentence: &str) -> bool {
    let matching: Vec<_> = harness_support::messages_since(mark)
        .into_iter()
        .filter(|message| message.kind == kind && message.text.starts_with(sentence))
        .collect();
    ctx.expect(
        matching.len() == 1 && matching[0].text == sentence,
        "refused-thread-message",
        format!("expected one {kind} {sentence:?}, got {matching:?}"),
    ) && ctx.expect_message(mark, kind, sentence)
}

/// Reads every info and success message, so that an old one cannot answer for the next try.
/// Errors and warnings stay for [`read_messages`] and the health check.
fn read_notices() {
    for message in harness_support::messages_since(0) {
        if !matches!(message.kind.as_str(), "error" | "warning") {
            let _ = harness_support::dismiss_message(&message.text);
        }
    }
}

/// Refuses the next start of the thread `name`, runs `start` and waits until `said`.
fn refused(
    ctx: &mut Ctx<'_>,
    name: &'static str,
    start: impl FnOnce(),
    said: impl Fn() -> bool,
) -> bool {
    let mark = harness_support::message_mark();
    let fault = harness_support::refuse_next_thread(name);
    start();
    let seen = ctx.wait_for(&format!("the refused {name} is told"), STEP_BOUND, said);
    let reached = fault.reached();
    if !seen || !reached {
        ctx.expect(
            false,
            "refused-thread-taken",
            format!("{name}: refusal taken: {reached}"),
        );
    }
    read_messages(ctx, mark, |text| text.contains(CAUSE));
    seen && reached
}

fn clipboard_copy(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let viewport = ui.global::<ViewportModel>();
    // Without a result the card has nothing to copy and starts no thread.
    if !ctx.wait_for("the card has figures", STEP_BOUND, || {
        viewport.get_figures_measured()
    }) {
        return false;
    }
    let row = Row {
        thread: "clipboard-copy",
        start: &|| {
            drop(harness_support::take_clipboard_writes());
            viewport.invoke_copy_metrics();
        },
        told: &|| toast_says(ui, "Could not copy to the clipboard"),
        free: &|| !ui.get_toast_message().contains("copied"),
        again: &|| {
            ui.get_toast_visible()
                && ui.get_toast_message() == "Optical metrics copied to clipboard!"
        },
    };
    if !run_row(ctx, &row) {
        return false;
    }
    let writes = harness_support::take_clipboard_writes();
    ctx.expect(
        writes.len() == 1 && writes[0].starts_with("Optical Metrics:"),
        "copied-text",
        format!("the clipboard took {writes:?}"),
    )
}

fn tilt_scan(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let library = ui.global::<LibraryModel>();
    let batch = ui.global::<BatchModel>();
    let row = Row {
        thread: "tilt-scan",
        // The question is open while the scan counts, so the refusal is said in its dialog.
        start: &|| {
            batch.invoke_tilt_close();
            library.invoke_compute_missing_tilt_curves();
        },
        told: &|| {
            let summary = batch.get_tilt_summary();
            batch.get_tilt_done()
                && summary.starts_with("The tilt curves could not be counted: ")
                && summary.contains(CAUSE)
        },
        free: &|| !batch.get_tilt_batch_running() && !batch.get_tilt_confirming(),
        again: &|| {
            (batch.get_tilt_confirming() && batch.get_tilt_offer_count() >= 0)
                || ui.get_toast_message().contains("has current tilt curves")
        },
    };
    let counted = run_row(ctx, &row);
    batch.invoke_tilt_dismiss_offer();
    counted
}

fn tilt_batch(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let library = ui.global::<LibraryModel>();
    let id = library.get_current_detail().id;
    let batch = ui.global::<BatchModel>();
    let row = Row {
        thread: "tilt-batch",
        start: &|| {
            batch.invoke_tilt_close();
            library.invoke_compute_tilt_curves_for_entry(id);
        },
        told: &|| {
            let summary = batch.get_tilt_summary();
            is_refusal(&summary, "No tilt curves were computed")
                && batch.get_tilt_heading() == "Tilt Curves: Not Computed"
                && !batch.get_tilt_batch_running()
        },
        free: &|| !batch.get_tilt_batch_running(),
        again: &|| {
            batch.get_tilt_done()
                && did_one_design(&batch.get_tilt_summary(), "Computed tilt curves")
        },
    };
    if !run_row(ctx, &row) {
        return false;
    }
    batch.invoke_tilt_close();
    true
}

fn preview_batch(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let library = ui.global::<LibraryModel>();
    let batch = ui.global::<BatchModel>();
    let id = library.get_current_detail().id;
    let row = Row {
        thread: "preview-batch",
        start: &|| library.invoke_generate_previews_for_entry(id),
        told: &|| {
            let summary = batch.get_preview_summary();
            is_refusal(&summary, "No previews were generated")
                && batch.get_preview_heading() == "Preview Images: Not Computed"
                && !batch.get_preview_batch_running()
        },
        free: &|| !batch.get_preview_batch_running(),
        // Which of the two it says depends on the Preview Renderer.
        again: &|| {
            let summary = batch.get_preview_summary();
            batch.get_preview_done()
                && !batch.get_preview_batch_running()
                && (did_one_design(&summary, "Generated previews")
                    || did_one_design(&summary, "Generated solid previews"))
        },
    };
    let generated = run_row(ctx, &row);
    batch.set_preview_visible(false);
    generated && cancelled_batches(ctx, ui, id)
}

/// A batch that is cancelled at once says so over its summary.
fn cancelled_batches(ctx: &mut Ctx<'_>, ui: &MainWindow, id: i32) -> bool {
    let library = ui.global::<LibraryModel>();
    let batch = ui.global::<BatchModel>();
    library.invoke_compute_tilt_curves_for_entry(id);
    batch.invoke_tilt_cancel();
    if !ctx.wait_for("the cancelled tilt batch says so", STEP_BOUND, || {
        batch.get_tilt_done() && batch.get_tilt_heading() == "Tilt Curves: Cancelled"
    }) {
        return false;
    }
    batch.invoke_tilt_close();
    library.invoke_generate_previews_for_entry(id);
    batch.invoke_preview_cancel();
    let said = ctx.wait_for("the cancelled preview batch says so", STEP_BOUND, || {
        batch.get_preview_done() && batch.get_preview_heading() == "Preview Images: Cancelled"
    });
    batch.invoke_preview_close();
    said
}

fn ri_count(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let model = ui.global::<RiBatchModel>();
    let row = Row {
        thread: "ri-count",
        start: &|| model.invoke_open_batch(),
        told: &|| {
            model.get_done()
                && model.get_summary().contains(CAUSE)
                && model.get_heading() == "RI Ranges: Not Computed"
        },
        free: &|| !model.get_running(),
        again: &|| model.get_confirming() && model.get_design_count() == 1,
    };
    let counted = run_row(ctx, &row);
    model.set_visible(false);
    counted
}

fn ri_batch(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let model = ui.global::<RiBatchModel>();
    let row = Row {
        thread: "ri-batch",
        // A count that never lands starts nothing, and the row reports it.
        start: &|| {
            model.invoke_open_batch();
            if wait_until(STEP_BOUND, || {
                model.get_confirming() && model.get_design_count() >= 0
            }) {
                model.invoke_start();
            }
        },
        told: &|| {
            model.get_done()
                && model.get_summary().contains(CAUSE)
                && model.get_heading() == "RI Ranges: Not Computed"
                && !model.get_running()
        },
        free: &|| !model.get_running(),
        again: &|| {
            model.get_done()
                && !model.get_running()
                && did_one_design(&model.get_summary(), "Computed RI ranges")
        },
    };
    let ran = run_row(ctx, &row);
    model.set_visible(false);
    ran
}

fn open_design_curves(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    let batch = ui.global::<BatchModel>();
    let what = "The tilt curves of this design were not computed";
    let said = || {
        let summary = batch.get_tilt_summary();
        is_refusal(&summary, what) || toast_says(ui, what)
    };
    show_edit_tab(ctx.app);
    if !super::design_helpers::wait_for_tilt_fixture(ctx, ui, STEP_BOUND) {
        return false;
    }
    let row = Row {
        thread: "editor-tilt-curves",
        start: &|| {
            batch.invoke_tilt_close();
            editor.invoke_compute_tilt_curves_for_open_design();
        },
        told: &said,
        // The refusal also ends the long job.
        free: &|| {
            (!batch.get_tilt_visible() || batch.get_tilt_done())
                && harness_support::running_jobs().is_empty()
        },
        again: &|| {
            batch.get_tilt_done()
                && batch.get_tilt_visible()
                && batch.get_tilt_single()
                && batch.get_tilt_heading() == "Tilt Curves: Finished"
                && batch
                    .get_tilt_summary()
                    .starts_with("Saved the tilt curves of this design")
                && harness_support::running_jobs().is_empty()
        },
    };
    let stored = check_refused_row(ctx, &row, || {
        format!("the refused {} left jobs {:?}, summary {:?}", row.thread,
            harness_support::running_jobs(), batch.get_tilt_summary())
    }) == Some(true)
        && super::design_helpers::wait_for_tilt_fixture(ctx, ui, STEP_BOUND)
        && retry_open_design_curves(ctx, &row);
    batch.invoke_tilt_close();
    stored
}

fn retry_open_design_curves(ctx: &mut Ctx<'_>, row: &Row<'_>) -> bool {
    read_notices();
    (row.start)();
    let jobs = harness_support::running_jobs();
    ctx.expect(
        jobs == [pleochroma_editor::long_jobs::LongJob::TiltCurves.id()],
        "retry-tilt-starts",
        format!("the retry started jobs {jobs:?}"),
    ) && ctx.wait_for("the next editor-tilt-curves works", STEP_BOUND, row.again)
}
