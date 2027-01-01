//! Close requests own their Save and reopen after a dismissed or refused write.

use super::{STEP_BOUND, duplicate_first_tier, save_as};
use crate::support::{Ctx, driving};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut::{EditorModel, MainWindow, SolverState, harness_routes::control::Control, harness_support};
use pleochroma_cut_core::{
    Design,
    native::{DesignExtras, design_from_str, design_to_string},
};
use pleochroma_formats::native::design::DESIGN_EXTENSION;
use slint::{ComponentHandle, Model, platform::WindowEvent};
use std::{fs, path::Path};

fn saved_tiers_match(path: &Path, design: &Design) -> bool {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| design_from_str(&text).ok())
        .is_some_and(|saved| saved.design.tiers == design.tiers && saved.design.tier_ids_eq(design))
}

pub(super) fn save_landed(ctx: &mut Ctx<'_>, ui: &MainWindow, path: &Path, check: &str) -> bool {
    let editor = ui.global::<EditorModel>();
    let Some(design) = harness_support::editor_design() else {
        return ctx.expect(false, "save-document", format!("{check}: no design is installed"));
    };
    let wanted = path.display().to_string();
    ctx.wait_for(check, STEP_BOUND, || {
        !editor.get_is_dirty()
            && !ui.get_question_open()
            && editor.get_last_saved_path().as_str() == wanted
            && saved_tiers_match(path, &design)
    })
}

fn duplicate_at(ctx: &mut Ctx<'_>, ui: &MainWindow, stage: &str) -> bool {
    let result = duplicate_first_tier(ctx.app);
    let editor = ui.global::<EditorModel>();
    ctx.expect(
        result.is_ok() && editor.get_is_dirty(),
        "duplicate-tier",
        format!("{stage}: {result:?}; dirty {}, question {}, anchor {}, write {}, close {}",
            editor.get_is_dirty(), ui.get_question_open(), editor.get_anchor_explainer_open(),
            editor.get_write_confirm_open(), ui.get_close_confirm_open()),
    )
}

/// Quick Save uses the installed file, and both disk and window acknowledge the edited design.
pub(super) fn quick_save_off_the_window_thread(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    path: &Path,
) -> bool {
    if !duplicate_at(ctx, ui, "before checking quick Save") {
        return false;
    }
    let Ok(before) = fs::read(path) else {
        return ctx.expect(false, "quick-save-before", "the earlier Save is missing");
    };
    let _ = harness_support::take_window_thread_work();
    ui.global::<EditorModel>().invoke_save_native();
    if !save_landed(ctx, ui, path, "the quick Save reaches disk and the window") {
        return false;
    }
    let work = harness_support::take_window_thread_work();
    let changed = fs::read(path).is_ok_and(|bytes| bytes != before);
    ctx.expect(changed && work.is_empty(), "destination-on-window-thread",
        format!("the quick Save changed the file: {changed}; window-thread work: {work:?}"))
}

const fn modal_button(label: &str) -> Control<'_> {
    Control::named(label).inside_component("ConfirmActionDialog")
}

fn press_confirm(
    ctx: &mut Ctx<'_>,
    label: &str,
    check: &str,
    settled: impl FnMut() -> bool,
) -> bool {
    let credit = match driving::pointer_press(ctx.app, modal_button(label)) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "save-question-button", format!("{check}: {why}")),
    };
    let done = ctx.wait_for(check, STEP_BOUND, settled);
    credit.judge(done);
    done
}

/// The same dirty document and visible window must be there when the close receipt returns.
fn prompt_comes_back(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    after: &str,
    end: impl FnOnce(&mut Ctx<'_>) -> bool,
) -> bool {
    let editor = ui.global::<EditorModel>();
    let before = harness_support::editor_design();
    if !ctx.expect(
        before.is_some() && editor.get_is_dirty() && !ui.get_question_open(),
        "before-close-request",
        format!("{after}: the edited design must be ready for a new close request"),
    ) {
        return false;
    }
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    if !ctx.wait_for("a new close question offers Save", STEP_BOUND, || {
        ui.get_close_confirm_open() && ui.get_close_question().heading == "Unsaved Changes"
            && !ui.get_close_question().save_label.is_empty()
    }) {
        return false;
    }
    let label = ui.get_close_question().save_label;
    let credit = match driving::pointer_press(ctx.app, modal_button(&label)) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "close-save-button", format!("{after}: {why}")),
    };
    let reopened = end(ctx) && ctx.wait_for(
        &format!("the close receipt brings back the question after {after}"),
        STEP_BOUND,
        || ui.get_close_confirm_open() && ui.window().is_visible()
            && !editor.get_write_confirm_open() && editor.get_is_dirty()
            && harness_support::editor_design() == before,
    );
    credit.judge(reopened);
    reopened && press_confirm(ctx, "Cancel", "Cancel keeps the current design open", || {
        !ui.get_question_open() && ui.window().is_visible() && editor.get_is_dirty()
            && harness_support::editor_design() == before
    })
}

fn write_question(ctx: &mut Ctx<'_>, ui: &MainWindow, heading: &str) -> bool {
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(&format!("the write question {heading:?}"), STEP_BOUND, || {
        !ui.get_close_confirm_open() && editor.get_write_confirm_open()
            && editor.get_write_confirm_heading() == heading
    })
}

fn decline(ctx: &mut Ctx<'_>, ui: &MainWindow, heading: &str) -> bool {
    write_question(ctx, ui, heading)
        && press_confirm(ctx, "Cancel", "the offered write is declined", || {
            !ui.global::<EditorModel>().get_write_confirm_open()
        })
}

fn open_unsolvable(ctx: &mut Ctx<'_>, ui: &MainWindow, path: &Path) -> bool {
    let Some(mut design) = harness_support::editor_design() else {
        return ctx.expect(false, "fixture", "no design is open");
    };
    for tier in &mut design.tiers {
        tier.constraint = MeetConstraint::MeetExisting;
    }
    let written = design_to_string(&design, None, &DesignExtras::default())
        .map_err(|error| error.to_string())
        .and_then(|text| fs::write(path, text).map_err(|error| error.to_string()));
    if !ctx.expect(written.is_ok(), "fixture-file", format!("the design was not written: {written:?}")) {
        return false;
    }
    let landed = harness_support::solve_generation();
    let before = harness_support::opened_designs().len();
    let wanted = path.display().to_string();
    let editor = ui.global::<EditorModel>();
    harness_support::queue_picker_path(path.to_path_buf());
    editor.invoke_open_native();
    if !ctx.wait_for("File Open installs the unanchored design and its explanation", STEP_BOUND, || {
        let opened = harness_support::opened_designs();
        opened.len() == before + 1
            && opened.last() == Some(&wanted)
            && harness_support::pending_picker_answers() == 0
            && harness_support::editor_design().is_some_and(|now| now.tiers == design.tiers)
            && harness_support::solve_generation() > landed
            && editor.get_solve_state() == SolverState::Failed
            && !editor.get_solve_running()
            && editor.get_cutting_rows().row_count() == 0
            && editor.get_anchor_explainer_open()
            && ui.get_question_open()
    }) {
        return false;
    }
    let control = Control::named("Got It").inside_component("AnchorExplainer");
    let credit = match driving::pointer_press(ctx.app, control) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "unsolvable-anchor-explainer", why),
    };
    let before = harness_support::editor_design();
    let dismissed = ctx.wait_for("Got It closes the explanation without changing the design", STEP_BOUND, || {
        !editor.get_anchor_explainer_open() && !ui.get_question_open() && ui.get_open_dialog().is_empty()
            && harness_support::editor_design() == before && editor.get_cutting_rows().row_count() == 0
    });
    credit.judge(dismissed);
    dismissed
}

/// A cancelled picker or a declined write brings the close question back for the dirty design.
pub(super) fn every_end_of_a_close_save_brings_the_prompt_back(ctx: &mut Ctx<'_>) {
    super::show_edit_tab(ctx.app);
    if !super::template_design(ctx, super::Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    if !duplicate_at(ctx, &ui, "before cancelling the Save picker") {
        return;
    }
    harness_support::clear_picker_answers();
    harness_support::queue_picker_cancel();
    if !prompt_comes_back(ctx, &ui, "a dismissed Save dialog", |ctx| {
        ctx.wait_for("the close Save consumes the cancelled picker answer", STEP_BOUND, || {
            harness_support::pending_picker_answers() == 0
        })
    }) {
        return;
    }
    let Some(path) = save_as(ctx, &format!("ends.{DESIGN_EXTENSION}")) else {
        return;
    };
    if !save_landed(ctx, &ui, &path, "the first Save As lands before the replacement case")
        || !duplicate_at(ctx, &ui, "before declining a file replacement")
    {
        return;
    }
    let foreign = b"another program";
    if !ctx.expect(fs::write(&path, foreign).is_ok(), "fixture-file", "the file cannot be rewritten")
        || !prompt_comes_back(ctx, &ui, "a declined replacement", |ctx| {
            decline(ctx, &ui, "File Changed on Disk")
        })
        || !ctx.expect(fs::read(&path).is_ok_and(|bytes| bytes == foreign),
            "replacement-declined", "declining replacement changed the external file")
    {
        return;
    }
    ui.global::<EditorModel>().invoke_save_native();
    if !write_question(ctx, &ui, "File Changed on Disk")
        || !press_confirm(ctx, "Replace File", "the accepted replacement question closes", || {
            !ui.global::<EditorModel>().get_write_confirm_open()
        })
        || !save_landed(ctx, &ui, &path, "the replacement file reaches disk and the window")
        || !quick_save_off_the_window_thread(ctx, &ui, &path)
    {
        return;
    }
    let unsolvable = ctx.scratch_file(&format!("unsolvable.{DESIGN_EXTENSION}"));
    if !open_unsolvable(ctx, &ui, &unsolvable) || !duplicate_at(ctx, &ui, "on the unanchored design") {
        return;
    }
    let Ok(before) = fs::read(&unsolvable) else {
        ctx.expect(false, "read-unsolvable", "the unanchored fixture could not be read");
        return;
    };
    if prompt_comes_back(ctx, &ui, "a declined unsolved write", |ctx| {
        decline(ctx, &ui, "This Design Is Not a Closed Solid")
    }) {
        ctx.expect(fs::read(&unsolvable).is_ok_and(|bytes| bytes == before),
            "unsolved-write-declined", "declining the unsolved write changed its file");
    }
}
