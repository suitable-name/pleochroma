//! Edit > Angle Sweep...: one tier's angle over a range, every angle solved and scored, as
//! a table, a chart and CSV, or two tiers' angles over a grid as a heat map
//! (`ui/editor/sweep_dialog.slint`, state in `ui/editor/sweep_model.slint`).
//!
//! # Flow
//!
//! The rules and the views come from `pleochroma_editor::sweep`:
//!
//! - [`open`]: `pleochroma_editor::sweep::open` fills the form for the tier selected in the
//!   tier table; a design with no tier a sweep can vary shows `NOTHING_TO_SWEEP` and opens
//!   nothing.
//! - The form's fields and the tier combo re-check the range on every edit (`check` and
//!   `retier`) and show what the run will take, or what is wrong.
//! - Run ([`run::run`]) submits `SolveRequest::AngleSweep` on the analysis lane of the
//!   Worker pool (`JobKey::AngleSweep`) with the design as native TOML, the plan, the tilt
//!   choice and the custom materials; progress reports fill the progress bar and the status
//!   line. Cancel asks for a graceful stop: the answer keeps the rows finished so far.
//! - The answer's `SweepOutcomeData::to_editor` becomes the dialog's outcome; [`push`] maps
//!   the shared dialog views (table rows, chart lines, legend, readout, the Use button's
//!   label) onto the Slint structs.
//! - Use This Angle ([`use_selected`]) makes the selected row's angle the tier's angle with
//!   `apply_sweep_angle` as one undo step, records a trial with origin Sweep, and reports the
//!   new angle; it refuses while the open design is not one the rows describe.
//! - [`design_changed`] follows every change of the design: it lists the tiers again, keeps
//!   each choice on its tier and marks old results; another document closes the dialog.
//! - Copy CSV and Save CSV... hand `sweep_csv`'s text to the clipboard or a `.csv` download.
//!
//! The Two Tiers mode (`two_tier.rs`, views in `ui/editor/sweep_dialog/sweep_two_tier.slint`
//! and `sweep_heatmap.slint`) keeps its own state (`TwoTierDialog`) beside the One Tier
//! dialog's, shares the tier list, the tilt choice and the progress bar, keeps its own status
//! line, and runs `SolveRequest::TwoTierSweep` under the same `JobKey::AngleSweep`. Its form check, heat
//! map picture, legend, readout and sentences come from `pleochroma_editor::sweep::dialog2d`
//! and `pleochroma_editor::sweep::heatmap`; `push2d.rs` maps them onto `SweepModel`.
//!
//! The live render keeps running: a sweep uses the analysis Worker, not the render pool.
//!
//! # What differs from the desktop
//!
//! - Save CSV... downloads the file through the browser instead of writing a path picked in
//!   a save dialog.
//! - Copy CSV uses the page's clipboard permission (`navigator.clipboard.writeText`): it
//!   needs a secure page and the browser's permission, and a refusal is shown as an error.

mod push;
mod push2d;
mod run;
pub mod two_tier;

pub use two_tier::open_two_tier_prefilled;

/// The Tune view's entry into Two Tiers keeps the re-exported path and its signature until it
/// has a caller.
const _: fn(&crate::app::Ctx, usize, usize) = open_two_tier_prefilled;

use crate::{
    AppWindow, SweepModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    editor::{
        edit::{Dirty, finish_edit, with_app},
        trials::record_after_apply,
    },
    workers,
};
use pleochroma_editor::{
    HistoryDesignId, ResultBasis,
    retarget::plan::tier_display_name,
    sweep::{
        CSV_COPIED, DESIGN_MOVED_ON, Fields, NOTHING_TO_SWEEP, RowStep, SweepDialog, SweepMetric,
        TierChoice, TwoTierDialog, angle_used_text, apply_sweep_angle, check, csv_file_name,
        default_b_choice, default_choice, followed, form_notice, left_out_notice, open as open_form,
        retier, sweep_csv, tier_choices,
    },
    trials::TrialOrigin,
};
use pleochroma_web_core::{jobs::JobKey, rows::with_followers};
use slint::ComponentHandle;
use std::{cell::RefCell, collections::BTreeSet};

/// How many threads a sweep runs on: the analysis Worker runs its sweep on its own thread,
/// so the time estimate is made for one worker.
const SWEEP_WORKERS: usize = 1;

/// The dialog's state between callbacks.
pub(super) struct Runtime {
    /// The dialog's rules and state: the tiers it offers, the rows being shown, the lines
    /// the chart draws, and the selected and hovered rows.
    pub(super) dialog: SweepDialog,
    /// The Two Tiers mode's state: the cells being shown, the figure on the map, the selected
    /// and hovered pairs and the form as it was left.
    pub(super) two: TwoTierDialog,
    /// Bumped by every Run and by Close; an answer of an older sweep is ignored.
    pub(super) epoch: u64,
    /// Whether a sweep is running on the analysis lane.
    pub(super) running: bool,
    /// Whether the running sweep was asked to stop and has not answered yet.
    pub(super) cancelling: bool,
    /// The design the dialog was opened on; another document closes it.
    pub(super) opened_on: Option<HistoryDesignId>,
}

impl Runtime {
    fn new() -> Self {
        Self {
            dialog: SweepDialog::new(),
            two: TwoTierDialog::new(),
            epoch: 0,
            running: false,
            cancelling: false,
            opened_on: None,
        }
    }
}

thread_local! {
    static RUNTIME: RefCell<Runtime> = RefCell::new(Runtime::new());
}

/// Keeps `line` as the status of the mode `two_tiers` names and shows the line of the mode on
/// screen.
pub(super) fn say(ui: &AppWindow, two_tiers: bool, line: String) {
    RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        if two_tiers {
            rt.two.status = line;
        } else {
            rt.dialog.status = line;
        }
        push::push_status(ui, &rt.dialog, &rt.two);
    });
}

/// The tier the combo has chosen (its position in the design) and the form's three fields
/// and tilt choice, read from the model; `None` when the combo's entry names no tier.
pub(super) fn read_form(ui: &AppWindow) -> Option<(usize, Fields, bool)> {
    let model = ui.global::<SweepModel>();
    let tier = RUNTIME.with(|cell| cell.borrow().dialog.tier_at(model.get_tier_index()))?;
    let fields = Fields {
        from: model.get_from_text().to_string(),
        to: model.get_to_text().to_string(),
        step: model.get_step_text().to_string(),
    };
    Some((tier, fields, model.get_tilt_average()))
}

/// Edit > Angle Sweep..., the command palette: fills the form for the selected tier and shows
/// the dialog; a design with no tier a sweep can vary shows `NOTHING_TO_SWEEP`.
pub fn open(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<SweepModel>();
    if model.get_dialog_open() {
        return;
    }
    let tilt_average = model.get_tilt_average();
    let opening = {
        let app = ctx.state.borrow();
        let Some(state) = app.design.as_ref() else {
            return;
        };
        let opening = open_form(
            &state.session.design,
            app.selected_tier,
            tilt_average,
            SWEEP_WORKERS,
        );
        opening.map(|opening| (opening, state.session.current_design_id()))
    };
    let Some((opening, opened_on)) = opening else {
        show_message(ctx, MessageKind::Info, NOTHING_TO_SWEEP);
        return;
    };
    RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        rt.dialog = SweepDialog::new();
        rt.dialog.list(opening.choices.clone());
        rt.opened_on = Some(opened_on);
        rt.running = false;
        rt.cancelling = false;
    });
    let labels = opening
        .choices
        .into_iter()
        .map(|choice| choice.label)
        .collect();
    model.set_tier_names(push::tier_names(labels));
    model.set_tier_index(i32::try_from(opening.chosen).unwrap_or(0));
    push::push_fields(&ui, &opening.fields);
    model.set_notice(opening.notice.into());
    push::push_check(&ui, &opening.checked);
    model.set_running(false);
    model.set_cancelling(false);
    model.set_progress(0.0);
    RUNTIME.with(|cell| push::push_results(&ui, &cell.borrow().dialog, false));
    two_tier::reset(&ui);
    model.set_dialog_open(true);
}

/// Close (the Close button, Escape, or a click beside the card): stops a running sweep and
/// clears the dialog.
pub fn close(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let was_running = RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        let was_running = rt.running;
        rt.epoch = rt.epoch.wrapping_add(1);
        rt.running = false;
        rt.cancelling = false;
        rt.dialog = SweepDialog::new();
        rt.opened_on = None;
        was_running
    });
    if was_running && let Ok(pool) = workers::pool() {
        pool.cancel_job(JobKey::AngleSweep);
    }
    let model = ui.global::<SweepModel>();
    model.set_running(false);
    model.set_cancelling(false);
    RUNTIME.with(|cell| push::push_results(&ui, &cell.borrow().dialog, false));
    two_tier::reset(&ui);
    model.set_dialog_open(false);
}

/// A number field or the tilt option changed: says what the form comes to.
pub fn form_changed(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let Some((tier, fields, tilt_average)) = read_form(&ui) else {
        return;
    };
    let checked = {
        let app = ctx.state.borrow();
        let Some(state) = app.design.as_ref() else {
            return;
        };
        check(
            &state.session.design,
            tier,
            &fields,
            tilt_average,
            SWEEP_WORKERS,
        )
    };
    push::push_check(&ui, &checked);
}

/// Another tier was chosen: its own range goes into the fields.
pub fn tier_changed(ctx: &Ctx, index: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<SweepModel>();
    if model.get_tier_index() != index {
        model.set_tier_index(index);
    }
    let Some(tier) = RUNTIME.with(|cell| cell.borrow().dialog.tier_at(index)) else {
        return;
    };
    let tilt_average = model.get_tilt_average();
    let range = {
        let app = ctx.state.borrow();
        let Some(state) = app.design.as_ref() else {
            return;
        };
        retier(&state.session.design, tier, tilt_average, SWEEP_WORKERS)
    };
    if let Some((fields, checked)) = range {
        push::push_fields(&ui, &fields);
        push::push_check(&ui, &checked);
    }
}

/// A table row or the chart was clicked.
pub fn select_row(ctx: &Ctx, row: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let Ok(index) = usize::try_from(row) else {
        return;
    };
    let changed = RUNTIME.with(|cell| cell.borrow_mut().dialog.select(index));
    if changed {
        let old = rows_are_old(ctx);
        RUNTIME.with(|cell| push::push_pointer(&ui, &cell.borrow().dialog, old));
    }
}

/// A key on the chart or the table moved the selection (the numbers of
/// [`RowStep::from_code`]).
pub fn step_row(ctx: &Ctx, code: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let Some(step) = RowStep::from_code(code) else {
        return;
    };
    let changed = RUNTIME.with(|cell| cell.borrow_mut().dialog.step_selection(step));
    if changed {
        let old = rows_are_old(ctx);
        RUNTIME.with(|cell| push::push_pointer(&ui, &cell.borrow().dialog, old));
    }
}

/// A figure's pill was clicked: its line goes on or off the chart.
pub fn toggle_series(ctx: &Ctx, series: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let Some(metric) = usize::try_from(series)
        .ok()
        .and_then(SweepMetric::from_index)
    else {
        return;
    };
    RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        rt.dialog.toggle(metric);
    });
    RUNTIME.with(|cell| push::push_lines(&ui, &cell.borrow().dialog));
}

/// The pointer moved over the chart (`fraction` across the plot, negative for left it).
pub fn chart_hover(ctx: &Ctx, fraction: f32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let fraction = (fraction >= 0.0).then_some(f64::from(fraction));
    let changed = RUNTIME.with(|cell| cell.borrow_mut().dialog.hover_at(fraction));
    if changed {
        let old = rows_are_old(ctx);
        RUNTIME.with(|cell| push::push_pointer(&ui, &cell.borrow().dialog, old));
    }
}

/// The chart's plot changed size: the dashed lines are rebuilt, because their dash length is
/// fixed in screen pixels.
pub fn plot_resized(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    RUNTIME.with(|cell| push::push_lines(&ui, &cell.borrow().dialog));
}

/// "Use this angle": makes the selected row's angle the tier's angle, as one undo step.
///
/// The tier's angle and the tiers whose angles follow it are the edit's rows. While the open
/// design is not one the rows describe, the use is refused with `DESIGN_MOVED_ON`.
pub fn use_selected(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let Some(pick) = RUNTIME.with(|cell| cell.borrow().dialog.pick()) else {
        return;
    };
    let moved = ctx.state.borrow().design.is_none() || rows_are_old(ctx);
    if moved {
        show_message(ctx, MessageKind::Error, DESIGN_MOVED_ON);
        return;
    }
    let applied = with_app(ctx, |app| {
        let state = app.design.as_mut()?;
        let name = tier_display_name(&state.session.design, pick.tier);
        Some((
            name,
            apply_sweep_angle(&mut state.session, pick.tier, pick.angle_deg),
        ))
    });
    match applied {
        None => show_message(ctx, MessageKind::Error, DESIGN_MOVED_ON),
        Some((name, Ok(Some(_)))) => {
            let dirty = ctx.state.borrow().design.as_ref().map_or_else(
                || BTreeSet::from([pick.tier]),
                |state| with_followers(&state.session.design, [pick.tier]),
            );
            finish_edit(ctx, Dirty::Tiers(dirty));
            record_after_apply(ctx, TrialOrigin::Sweep);
            let after = ctx
                .state
                .borrow()
                .design
                .as_ref()
                .map(|state| ResultBasis::of(&state.session));
            if let Some(after) = after {
                RUNTIME.with(|cell| cell.borrow_mut().dialog.mark_applied(pick.row, after));
            }
            let (rows, cells) = (rows_are_old(ctx), cells_are_old(ctx));
            RUNTIME.with(|cell| push::push_results(&ui, &cell.borrow().dialog, rows));
            ui.global::<SweepModel>()
                .set_stale_text_2d(push::stale_text(cells));
            show_message(
                ctx,
                MessageKind::Success,
                &angle_used_text(&name, pick.angle_deg),
            );
        }
        Some((_, Ok(None))) => show_message(ctx, MessageKind::Info, "No change."),
        Some((_, Err(error))) => show_message(ctx, MessageKind::Error, &error.to_string()),
    }
}

/// The identity of the open design; `None` without one.
pub(super) fn current_design(ctx: &Ctx) -> Option<HistoryDesignId> {
    let app = ctx.state.borrow();
    app.design
        .as_ref()
        .map(|state| state.session.current_design_id())
}

/// Whether there are rows and the open design is not one they describe.
pub(super) fn rows_are_old(ctx: &Ctx) -> bool {
    current_design(ctx)
        .is_some_and(|now| RUNTIME.with(|cell| cell.borrow().dialog.is_old(&now)))
}

/// Whether there are cells and the open design is not one they describe.
pub(super) fn cells_are_old(ctx: &Ctx) -> bool {
    current_design(ctx).is_some_and(|now| RUNTIME.with(|cell| cell.borrow().two.is_old(&now)))
}

/// The design changed: lists the tiers again, keeps each choice on its tier and marks the
/// results of an earlier design. Another document closes the dialog without a message, because
/// the message of the open follows and there is room for one. Call with no borrow held.
pub fn design_changed(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if !ui.global::<SweepModel>().get_dialog_open() {
        return;
    }
    let found = {
        let app = ctx.state.borrow();
        app.design.as_ref().map(|state| {
            let design = &state.session.design;
            (state.session.current_design_id(), tier_choices(design))
        })
    };
    let Some((now, choices)) = found else {
        close(ctx);
        return;
    };
    let same_document = RUNTIME.with(|cell| {
        let rt = cell.borrow();
        rt.opened_on
            .as_ref()
            .is_some_and(|opened| opened.same_document(&now))
    });
    if !same_document {
        close(ctx);
    } else if choices.is_empty() {
        close(ctx);
        show_message(ctx, MessageKind::Info, NOTHING_TO_SWEEP);
    } else {
        follow_design(ctx, &ui, choices);
        push_result_state(&ui, &now);
    }
}

/// Lists `choices` again and keeps each choice of the form on its tier.
fn follow_design(ctx: &Ctx, ui: &AppWindow, choices: Vec<TierChoice>) {
    let model = ui.global::<SweepModel>();
    // A waiting tilt question was asked about the design before.
    RUNTIME.with(|cell| cell.borrow_mut().two.pending = None);
    model.set_confirm_tilt_text("".into());
    let selected = ctx.state.borrow().selected_tier;
    let shown = model.get_mode() == 1;
    let (index, index_b) = (model.get_tier_index(), model.get_tier_b_index());
    let (found_a, found_b, saved) = RUNTIME.with(|cell| {
        let rt = cell.borrow();
        (
            rt.dialog.follow(&choices, index),
            rt.dialog.follow(&choices, index_b),
            rt.two
                .saved
                .as_ref()
                .and_then(|saved| saved.follow(&rt.dialog, &choices)),
        )
    });
    let (across, gone_a) = followed(found_a, default_choice(&choices, selected));
    let (down, gone_b) = if shown {
        let tiers: Vec<usize> = choices.iter().map(|choice| choice.tier).collect();
        let fallback = ctx.state.borrow().design.as_ref().map_or(0, |state| {
            let a_choice = usize::try_from(across).unwrap_or(0);
            default_b_choice(&state.session.design, &tiers, a_choice)
        });
        followed(found_b, fallback)
    } else {
        (found_b.unwrap_or(0), false)
    };
    let labels = choices.iter().map(|choice| choice.label.clone()).collect();
    RUNTIME.with(|cell| {
        let mut rt = cell.borrow_mut();
        rt.dialog.list(choices);
        rt.two.saved = saved;
    });
    // The entries first: a combo box corrects its index when it gets a new list.
    model.set_tier_names(push::tier_names(labels));
    model.set_tier_index(across);
    model.set_tier_b_index(down);
    if shown {
        if gone_a {
            two_tier::tier_a_changed(ctx, across);
        }
        if gone_b {
            two_tier::tier_b_changed(ctx, down);
        }
        two_tier::check_two_tier(ctx, ui);
    } else if gone_a {
        tier_changed(ctx, across);
    } else {
        form_changed(ctx);
    }
    let left_out = ctx
        .state
        .borrow()
        .design
        .as_ref()
        .map_or_else(String::new, |state| left_out_notice(&state.session.design));
    model.set_notice(form_notice(gone_a || gone_b, &left_out).into());
}

/// Says for both modes whether the shown results can still be used.
fn push_result_state(ui: &AppWindow, now: &HistoryDesignId) {
    let model = ui.global::<SweepModel>();
    RUNTIME.with(|cell| {
        let rt = cell.borrow();
        let (rows, cells) = (rt.dialog.is_old(now), rt.two.is_old(now));
        push::push_pointer(ui, &rt.dialog, rows);
        push2d::push_marks(ui, &rt.two, cells);
        model.set_stale_text(push::stale_text(rows));
        model.set_stale_text_2d(push::stale_text(cells));
    });
}

/// The shown rows as CSV text; `None` before a sweep has answered.
fn csv_text() -> Option<String> {
    RUNTIME.with(|cell| cell.borrow().dialog.outcome.as_ref().map(sweep_csv))
}

/// Copy CSV: the shown rows' CSV text goes to the page's clipboard.
pub fn copy_csv(ctx: &Ctx) {
    let Some(csv) = csv_text() else {
        return;
    };
    let ctx = ctx.clone();
    crate::io::clipboard::copy_text(&csv, move |result| match result {
        Ok(()) => show_message(&ctx, MessageKind::Success, CSV_COPIED),
        Err(message) => show_message(&ctx, MessageKind::Error, &message),
    });
}

/// Save CSV...: downloads the table as a `.csv` file named after the design and the tier.
pub fn save_csv(ctx: &Ctx) {
    let Some((csv, tier_name)) = RUNTIME.with(|cell| {
        let rt = cell.borrow();
        let outcome = rt.dialog.outcome.as_ref()?;
        Some((sweep_csv(outcome), outcome.tier_name.clone()))
    }) else {
        return;
    };
    let design_title = {
        let app = ctx.state.borrow();
        let Some(state) = app.design.as_ref() else {
            return;
        };
        state.save_asc_name()
    };
    let file_name = csv_file_name(&design_title, &tier_name);
    match crate::platform::out::download(&file_name, "text/csv", csv.as_bytes()) {
        Ok(()) => show_message(
            ctx,
            MessageKind::Success,
            &format!("Downloaded {file_name}."),
        ),
        Err(message) => show_message(ctx, MessageKind::Error, &message),
    }
}

/// Registers `SweepModel`'s callbacks.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<SweepModel>();
    let c = ctx.clone();
    model.on_open_dialog(move || {
        if crate::editor::settle_typed(&c) {
            open(&c);
        }
    });
    let c = ctx.clone();
    model.on_close(move || close(&c));
    let c = ctx.clone();
    model.on_form_changed(move || form_changed(&c));
    let c = ctx.clone();
    model.on_tier_changed(move |index| tier_changed(&c, index));
    let c = ctx.clone();
    model.on_run(move || {
        if crate::editor::settle_typed(&c) {
            run::run(&c);
        }
    });
    let c = ctx.clone();
    model.on_cancel(move || run::cancel(&c));
    let c = ctx.clone();
    model.on_select_row(move |row| select_row(&c, row));
    let c = ctx.clone();
    model.on_step_row(move |code| step_row(&c, code));
    let c = ctx.clone();
    model.on_toggle_series(move |series| toggle_series(&c, series));
    let c = ctx.clone();
    model.on_chart_hover(move |fraction| chart_hover(&c, fraction));
    let c = ctx.clone();
    model.on_plot_resized(move || plot_resized(&c));
    let c = ctx.clone();
    model.on_use_selected(move || {
        if crate::editor::settle_typed(&c) {
            use_selected(&c);
        }
    });
    let c = ctx.clone();
    model.on_copy_csv(move || copy_csv(&c));
    let c = ctx.clone();
    model.on_save_csv(move || save_csv(&c));
    let c = ctx.clone();
    model.on_mode_changed(move |mode| two_tier::mode_changed(&c, mode));
    let c = ctx.clone();
    model.on_form_changed_2d(move || two_tier::form_changed_2d(&c));
    let c = ctx.clone();
    model.on_tier_a_changed(move |index| two_tier::tier_a_changed(&c, index));
    let c = ctx.clone();
    model.on_tier_b_changed(move |index| two_tier::tier_b_changed(&c, index));
    let c = ctx.clone();
    model.on_run_2d(move || {
        if crate::editor::settle_typed(&c) {
            two_tier::run_2d(&c);
        }
    });
    let c = ctx.clone();
    model.on_confirm_tilt(move |yes| two_tier::confirm_tilt(&c, yes));
    let c = ctx.clone();
    model.on_heat_pointer(move |x, y, kind| two_tier::heat_pointer(&c, x, y, kind));
    let c = ctx.clone();
    model.on_heat_key(move |key| two_tier::heat_key(&c, key));
    let c = ctx.clone();
    model.on_heat_figure_changed(move |index| two_tier::heat_figure_changed(&c, index));
    let c = ctx.clone();
    model.on_contour_changed(move |contour| two_tier::contour_changed(&c, contour));
    let c = ctx.clone();
    model.on_use_cells(move || {
        if crate::editor::settle_typed(&c) {
            two_tier::use_cells(&c);
        }
    });
    let c = ctx.clone();
    model.on_refine(move || {
        if crate::editor::settle_typed(&c) {
            two_tier::refine(&c);
        }
    });
    let c = ctx.clone();
    model.on_copy_csv_2d(move || two_tier::copy_csv_2d(&c));
    let c = ctx.clone();
    model.on_save_csv_2d(move || two_tier::save_csv_2d(&c));
}
