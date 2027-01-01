//! Edit > Angle Sweep...: one tier's angle over a range, every angle solved and scored, as
//! a table, a chart and CSV (`ui/components/sweep_dialog.slint`, state in
//! `ui/models/sweep.slint`).
//!
//! The sweep and the dialog (its form, rows, selection, lines, heat map and sentences) are
//! `pleochroma_editor::sweep`, shared with the web app; this group is the desktop's glue around
//! it:
//!
//! - [`state`] -- the shared dialog states with the running jobs.
//! - [`run`] and [`run2d`] -- the jobs the UI thread polls.
//! - [`present`] and [`present2d`] -- the pushes into `SweepModel`.
//! - [`follow`] -- what the dialog does when the design changes under it.
//! - [`csv`] -- Save CSV of both modes.
//! - this file -- the [`Controller`] that answers the model's callbacks, and [`control2d`],
//!   its answers for the Two Tiers mode (two tiers' angles over a grid, shown as a heat map).
//!
//! A sweep solves every angle on a clone of the design, so the design is never touched while
//! it runs; "Use this angle" is the one edit, a single undo step through
//! `pleochroma_editor::sweep::apply_sweep_angle` (the tiers whose angles follow a relation
//! follow in the same step). It is refused while the open design is not one the rows
//! describe.

mod control2d;
mod csv;
mod follow;
#[cfg(any(test, feature = "ui-harness"))]
mod harness;
#[cfg(test)]
mod layout_pins;
mod present;
mod present2d;
mod run;
mod run2d;
mod state;
#[cfg(test)]
mod tests;

pub(super) use follow::design_moved;
#[cfg(feature = "ui-harness")]
pub(super) use harness::{publish_sweep, publish_sweep_2d};

use self::{
    run::Job,
    state::{OneTier, TwoTier},
};
use super::{relation_ui::refresh_with_followers, state::EditorState};
use crate::{
    EditorModel, MainWindow, SweepModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::{JobPoll, PolledJob},
        library::clipboard::copy_to_clipboard_with_toast,
        long_jobs::{self, JobSpec, JobTicket},
        messages::MessageKind,
        show_toast,
        solid_preview::preview_state::{SolidLastSolved, SolidPreviewState},
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_editor::{
    HistoryDesignId, ResultBasis,
    long_jobs::LongJob,
    sweep::{
        CSV_COPIED, Checked, DESIGN_MOVED_ON, Fields, NO_CHANGE, NOTHING_TO_SWEEP, RowStep,
        STOPPING, SWEEP_STOPPED_UNEXPECTEDLY, SweepMetric, SweepOptions, SweepOutcome, SweepPlan,
        angle_used_text, apply_sweep_angle, check, csv_file_name, default_worker_count,
        finished_status, open, retier, running_status, sweep_csv,
    },
};
use pleochroma_formats::asc::title_header;
use slint::{ComponentHandle, Timer, TimerMode, Weak};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

/// How often the UI thread looks at a running sweep.
const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// Answers `SweepModel`'s callbacks.
struct Controller {
    ui: Weak<MainWindow>,
    editor: Rc<RefCell<EditorState>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    preview_state: Arc<SolidPreviewState>,
    solid_last_solved: SolidLastSolved,
    dialog: RefCell<OneTier>,
    /// Polls a running sweep; stopped whenever none runs.
    timer: Timer,
    /// How many threads a sweep uses (the machine's, less one).
    workers: usize,
    /// The Two Tiers mode's state (see `control2d.rs`).
    two: RefCell<TwoTier>,
    /// Polls a running two-tier sweep; stopped whenever none runs.
    timer_2d: Timer,
    /// The design the dialog was opened on; another document closes it.
    opened_on: RefCell<Option<HistoryDesignId>>,
}

crate::gui::window_local::window_local! {
    /// The dialog's controller, for [`open_two_tier_prefilled`] (the Tune view's Pair With).
    static CONTROLLER: Option<std::rc::Weak<Controller>>, holds: |_| false;
}

/// The live dialog controller.
fn controller() -> Option<Rc<Controller>> {
    CONTROLLER.with(|slot| slot.as_ref().and_then(std::rc::Weak::upgrade))
}

/// Pair With (the Optimize tab's Tune view): opens the dialog in Two Tiers mode with `tier_a`
/// across and `tier_b` down, each over its own default range (two degrees either side of its
/// angle). Does nothing when a sweep is running, or when either tier is not one a sweep can
/// take.
pub(in crate::gui::editor) fn open_two_tier_prefilled(
    ui: &MainWindow,
    tier_a: usize,
    tier_b: usize,
) {
    let Some(controller) = controller() else {
        return;
    };
    let model = ui.global::<SweepModel>();
    if model.get_running() {
        return;
    }
    if !model.get_dialog_open() {
        controller.open();
    }
    if !model.get_dialog_open() {
        return;
    }
    let (across, down) = {
        let dialog = controller.dialog.borrow();
        (dialog.entry_of(tier_a), dialog.entry_of(tier_b))
    };
    let (Some(across), Some(down)) = (across, down) else {
        return;
    };
    if model.get_mode() != 1 {
        model.set_mode(1);
        controller.mode_changed();
    }
    model.set_tier_index(across);
    model.set_tier_b_index(down);
    controller.tier_a_changed();
    controller.tier_b_changed();
}

/// Registers `SweepModel`'s callbacks: the dialog's open and close, the form, Run and
/// Cancel, the table and chart, "Use this angle" and the two CSV buttons, and the Two Tiers
/// mode's own (the mode switch, its form, the heat map and its actions).
pub(super) fn setup_sweep_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let controller = Rc::new(Controller {
        ui: ui.as_weak(),
        editor: Rc::clone(state),
        render_ctx: Arc::clone(render_ctx),
        preview_state: Arc::clone(preview_state),
        solid_last_solved: Arc::clone(solid_last_solved),
        dialog: RefCell::new(OneTier::new()),
        timer: Timer::default(),
        workers: default_worker_count(),
        two: RefCell::new(TwoTier::new()),
        timer_2d: Timer::default(),
        opened_on: RefCell::new(None),
    });
    let model = ui.global::<SweepModel>();
    CONTROLLER.set(Some(Rc::downgrade(&controller)));

    let c = Rc::clone(&controller);
    model.on_open_dialog(move || c.open());
    let c = Rc::clone(&controller);
    model.on_close_dialog(move || c.close());
    let c = Rc::clone(&controller);
    model.on_form_changed(move || c.form_changed());
    let c = Rc::clone(&controller);
    model.on_tier_changed(move || c.tier_changed());
    let c = Rc::clone(&controller);
    model.on_run(move || c.run());
    let c = Rc::clone(&controller);
    model.on_cancel(move || c.cancel());
    let c = Rc::clone(&controller);
    model.on_select_row(move |row| c.select_row(row));
    let c = Rc::clone(&controller);
    model.on_step_row(move |code| c.step_row(code));
    let c = Rc::clone(&controller);
    model.on_toggle_series(move |series| c.toggle_series(series));
    let c = Rc::clone(&controller);
    model.on_chart_hover(move |fraction| c.chart_hover(fraction));
    let c = Rc::clone(&controller);
    model.on_plot_resized(move || c.plot_resized());
    let c = Rc::clone(&controller);
    model.on_use_selected(move || c.use_selected());
    let c = Rc::clone(&controller);
    model.on_copy_csv(move || c.copy_csv());
    let c = Rc::clone(&controller);
    model.on_save_csv(move || c.save_csv());
    setup_two_tier_callbacks(&model, &controller);
}

/// Registers the callbacks of the Two Tiers mode.
fn setup_two_tier_callbacks(model: &SweepModel<'_>, controller: &Rc<Controller>) {
    let c = Rc::clone(controller);
    model.on_mode_changed(move || c.mode_changed());
    let c = Rc::clone(controller);
    model.on_form_changed_2d(move || c.form_changed_2d());
    let c = Rc::clone(controller);
    model.on_tier_a_changed(move || c.tier_a_changed());
    let c = Rc::clone(controller);
    model.on_tier_b_changed(move || c.tier_b_changed());
    let c = Rc::clone(controller);
    model.on_run_2d(move || c.run_2d());
    let c = Rc::clone(controller);
    model.on_confirm_tilt(move |yes| c.confirm_tilt(yes));
    let c = Rc::clone(controller);
    model.on_heat_pointer(move |x, y, kind| c.heat_pointer(x, y, kind));
    let c = Rc::clone(controller);
    model.on_heat_key(move |key| c.heat_key(key));
    let c = Rc::clone(controller);
    model.on_heat_figure_changed(move || c.heat_figure_changed());
    let c = Rc::clone(controller);
    model.on_contour_changed(move || c.contour_changed());
    let c = Rc::clone(controller);
    model.on_use_cells(move || c.use_cells());
    let c = Rc::clone(controller);
    model.on_refine(move || c.refine());
    let c = Rc::clone(controller);
    model.on_copy_csv_2d(move || c.copy_csv_2d());
    let c = Rc::clone(controller);
    model.on_save_csv_2d(move || c.save_csv_2d());
}

/// Shows what the form comes to under it: the summary line, or why it cannot run.
fn push_check(ui: &MainWindow, checked: &Checked) {
    let model = ui.global::<SweepModel>();
    match checked {
        Checked::Ready { summary, .. } => {
            model.set_summary_text(summary.as_str().into());
            model.set_form_ok(true);
        }
        Checked::Refused(message) => {
            model.set_summary_text(message.as_str().into());
            model.set_form_ok(false);
        }
    }
}

/// Puts a tier's range into the three number fields.
fn push_fields(ui: &MainWindow, fields: &Fields) {
    let model = ui.global::<SweepModel>();
    model.set_from_text(fields.from.as_str().into());
    model.set_to_text(fields.to.as_str().into());
    model.set_step_text(fields.step.as_str().into());
}

impl Controller {
    /// Edit > Angle Sweep...: fills the form for the selected tier and shows the dialog.
    fn open(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let model = ui.global::<SweepModel>();
        if model.get_dialog_open() {
            return;
        }
        if !crate::gui::editor::drain_pending_edits(&ui) {
            return;
        }
        let selected = usize::try_from(ui.global::<EditorModel>().get_selected_tier_index()).ok();
        let tilt_average = model.get_tilt_average();
        let opening = {
            let st = self.editor.borrow();
            open(&st.design, selected, tilt_average, self.workers)
        };
        let Some(opening) = opening else {
            show_toast(&ui, NOTHING_TO_SWEEP, MessageKind::Info);
            return;
        };
        *self.opened_on.borrow_mut() = Some(self.editor.borrow().current_design_id());
        self.end_job(&ui);
        {
            let mut dialog = self.dialog.borrow_mut();
            dialog.list(opening.choices.clone());
            dialog.run = None;
            dialog.clear_results();
        }
        let labels = opening.choices.into_iter().map(|choice| choice.label);
        model.set_tier_names(present::tier_names(labels.collect()));
        model.set_tier_index(i32::try_from(opening.chosen).unwrap_or(0));
        push_fields(&ui, &opening.fields);
        model.set_notice_text(opening.notice.into());
        push_check(&ui, &opening.checked);
        model.set_progress(0.0);
        self.say(&ui, String::new());
        present::push_results(&ui, &self.dialog.borrow(), false);
        self.reset_two_tier(&ui);
        model.set_dialog_open(true);
    }

    /// Keeps `text` as the One Tier status line and shows the line of the mode on screen.
    fn say(&self, ui: &MainWindow, text: String) {
        self.dialog.borrow_mut().status = text;
        present::push_status(ui, &self.dialog.borrow(), &self.two.borrow());
    }

    /// Whether there are rows and the open design is not one they describe.
    fn rows_are_old(&self) -> bool {
        let now = self.editor.borrow().current_design_id();
        self.dialog.borrow().is_old(&now)
    }

    /// Whether there are cells and the open design is not one they describe.
    fn cells_are_old(&self) -> bool {
        let now = self.editor.borrow().current_design_id();
        self.two.borrow().is_old(&now)
    }

    /// Closes the dialog; a sweep still running is stopped and its rows are dropped.
    fn close(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        self.timer.stop();
        {
            // Dropping the run handle stops the sweep.
            let mut dialog = self.dialog.borrow_mut();
            dialog.run = None;
            dialog.clear_results();
        }
        self.end_job(&ui);
        *self.opened_on.borrow_mut() = None;
        present::push_results(&ui, &self.dialog.borrow(), false);
        self.reset_two_tier(&ui);
        ui.global::<SweepModel>().set_dialog_open(false);
    }

    /// The tier the combo has chosen and the form's three fields and tilt choice.
    fn read_form(&self, ui: &MainWindow) -> Option<(usize, Fields, bool)> {
        let model = ui.global::<SweepModel>();
        let tier = self.dialog.borrow().tier_at(model.get_tier_index())?;
        let fields = Fields {
            from: model.get_from_text().to_string(),
            to: model.get_to_text().to_string(),
            step: model.get_step_text().to_string(),
        };
        Some((tier, fields, model.get_tilt_average()))
    }

    /// A number field or the tilt option changed: say what the form comes to.
    fn form_changed(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some((tier, fields, tilt_average)) = self.read_form(&ui) else {
            return;
        };
        let checked = {
            let st = self.editor.borrow();
            check(&st.design, tier, &fields, tilt_average, self.workers)
        };
        push_check(&ui, &checked);
    }

    /// Another tier was chosen: its own range goes into the fields.
    fn tier_changed(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some((tier, _, tilt_average)) = self.read_form(&ui) else {
            return;
        };
        let range = {
            let st = self.editor.borrow();
            retier(&st.design, tier, tilt_average, self.workers)
        };
        if let Some((fields, checked)) = range {
            push_fields(&ui, &fields);
            push_check(&ui, &checked);
        }
    }

    /// What a sweep of either mode reads from the window: the materials and the options.
    fn reads(&self, tilt_average: bool) -> (Arc<Vec<GemMaterial>>, SweepOptions) {
        let options = SweepOptions {
            tilt_average,
            workers: self.workers,
        };
        (RenderContext::custom_catalog(&self.render_ctx), options)
    }

    /// Everything a sweep of `plan` reads, taken from the design now.
    fn job(&self, st: &EditorState, plan: SweepPlan, tilt_average: bool) -> Job {
        let (custom_materials, options) = self.reads(tilt_average);
        Job {
            design: st.design.clone(),
            plan,
            custom_materials,
            options,
        }
    }

    /// Run: starts the sweep on a worker thread and the timer that watches it.
    fn run(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if self.dialog.borrow().run.is_some() {
            return;
        }
        if !crate::gui::editor::drain_pending_edits(&ui) {
            return;
        }
        let Some((tier, fields, tilt_average)) = self.read_form(&ui) else {
            return;
        };
        let prepared = {
            let st = self.editor.borrow();
            match check(&st.design, tier, &fields, tilt_average, self.workers) {
                Checked::Ready { plan, .. } => Ok((
                    self.job(&st, plan, tilt_average),
                    ResultBasis::of(&st.session),
                )),
                Checked::Refused(message) => Err(message),
            }
        };
        match prepared {
            Ok((job, basis)) => self.begin(&ui, job, basis),
            Err(message) => show_toast(&ui, &message, MessageKind::Error),
        }
    }

    /// The job of a sweep of either mode, on the status strip with its Cancel; `None` (and the
    /// refusal told) while a running job stands in its way.
    fn begin_job(self: &Rc<Self>, ui: &MainWindow) -> Option<JobTicket> {
        let weak = Rc::downgrade(self);
        let cancel = Box::new(move || {
            if let Some(controller) = weak.upgrade() {
                controller.cancel();
            }
        });
        long_jobs::begin_or_tell(
            ui,
            JobSpec::with_chip(LongJob::AngleSweep, "Angle Sweep", cancel),
        )
    }

    /// Ends the One Tier sweep's job: its chip, its hold of the picture and the running flag.
    fn end_job(&self, ui: &MainWindow) {
        let ticket = self.dialog.borrow_mut().ticket.take();
        if let Some(ticket) = ticket {
            ticket.finish(ui);
        }
    }

    /// Starts `job` and shows the dialog as running; `basis` is the design it reads.
    fn begin(self: &Rc<Self>, ui: &MainWindow, job: Job, basis: ResultBasis) {
        // No sweep of this mode runs here, so a job left over from one has ended.
        self.end_job(ui);
        let Some(ticket) = self.begin_job(ui) else {
            return;
        };
        let total = job.plan.angles.len();
        let handle = match run::start(job) {
            Ok(handle) => handle,
            Err(message) => {
                ticket.finish(ui);
                show_toast(ui, &message, MessageKind::Error);
                return;
            }
        };
        {
            let mut dialog = self.dialog.borrow_mut();
            dialog.clear_results();
            dialog.basis = Some(basis);
            dialog.run = Some(handle);
            dialog.ticket = Some(ticket);
        }
        let model = ui.global::<SweepModel>();
        model.set_progress(0.0);
        self.say(ui, running_status(0, total));
        present::push_results(ui, &self.dialog.borrow(), self.rows_are_old());
        let weak = Rc::downgrade(self);
        self.timer
            .start(TimerMode::Repeated, POLL_INTERVAL, move || {
                if let Some(controller) = weak.upgrade() {
                    controller.poll();
                }
            });
    }

    /// The timer's tick: progress while the sweep runs, the rows when it is over.
    fn poll(&self) {
        let Some(ui) = self.ui.upgrade() else {
            self.timer.stop();
            return;
        };
        let polled = {
            let mut dialog = self.dialog.borrow_mut();
            dialog.run.as_mut().map(|run| (run.poll(), run.total()))
        };
        match polled {
            None => self.timer.stop(),
            Some((polled, total)) => self.landed(&ui, polled, total),
        }
    }

    /// One answer of a running sweep of `total` angles.
    fn landed(&self, ui: &MainWindow, polled: JobPoll<SweepOutcome>, total: usize) {
        let model = ui.global::<SweepModel>();
        match polled {
            JobPoll::Running { done } => {
                let fraction = done as f32 / total.max(1) as f32;
                model.set_progress(fraction);
                let (job, stopping) = {
                    let dialog = self.dialog.borrow();
                    (
                        dialog.ticket.as_ref().map(JobTicket::id),
                        dialog.run.as_ref().is_some_and(PolledJob::is_cancelled),
                    )
                };
                if let Some(job) = job {
                    long_jobs::progress(job, fraction);
                }
                if !stopping {
                    self.say(ui, running_status(done, total));
                }
            }
            JobPoll::Finished(outcome) => self.finish(ui, outcome),
            JobPoll::Died(_) => {
                self.timer.stop();
                self.dialog.borrow_mut().run = None;
                self.end_job(ui);
                self.say(ui, SWEEP_STOPPED_UNEXPECTEDLY.to_owned());
                show_toast(ui, SWEEP_STOPPED_UNEXPECTEDLY, MessageKind::Error);
            }
        }
    }

    /// A sweep is over (finished or stopped): shows its rows.
    fn finish(&self, ui: &MainWindow, outcome: SweepOutcome) {
        self.timer.stop();
        let status = finished_status(&outcome);
        {
            let mut dialog = self.dialog.borrow_mut();
            dialog.run = None;
            dialog.clear_results();
            // A sweep stopped before its first angle has no rows to show.
            dialog.outcome = (!outcome.rows.is_empty()).then_some(outcome);
        }
        self.end_job(ui);
        let model = ui.global::<SweepModel>();
        model.set_progress(1.0);
        self.say(ui, status);
        present::push_results(ui, &self.dialog.borrow(), self.rows_are_old());
    }

    /// Cancel: asks the sweep to stop; the rows finished so far still arrive.
    fn cancel(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let stopping = self
            .dialog
            .borrow()
            .run
            .as_ref()
            .map(PolledJob::cancel)
            .is_some();
        if stopping {
            self.say(&ui, STOPPING.to_owned());
        }
        self.cancel_two_tier(&ui);
    }

    /// A table row or the chart was clicked.
    fn select_row(&self, row: i32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Ok(index) = usize::try_from(row) else {
            return;
        };
        if self.dialog.borrow_mut().select(index) {
            present::push_pointer(&ui, &self.dialog.borrow(), self.rows_are_old());
        }
    }

    /// A key on the chart or the table moved the selection (the numbers of
    /// [`RowStep::from_code`]).
    fn step_row(&self, code: i32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some(step) = RowStep::from_code(code) else {
            return;
        };
        if self.dialog.borrow_mut().step_selection(step) {
            present::push_pointer(&ui, &self.dialog.borrow(), self.rows_are_old());
        }
    }

    /// The chart's plot area changed size: the dashed lines are rebuilt, because their
    /// dash length is fixed in screen pixels.
    fn plot_resized(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        present::push_lines(&ui, &self.dialog.borrow());
    }

    /// A figure's pill was clicked: its line goes on or off the chart.
    fn toggle_series(&self, series: i32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some(metric) = usize::try_from(series)
            .ok()
            .and_then(SweepMetric::from_index)
        else {
            return;
        };
        self.dialog.borrow_mut().toggle(metric);
        present::push_lines(&ui, &self.dialog.borrow());
    }

    /// The pointer moved over the chart (`fraction` across the plot, negative for left it).
    fn chart_hover(&self, fraction: f32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let fraction = (fraction >= 0.0).then(|| f64::from(fraction));
        if self.dialog.borrow_mut().hover_at(fraction) {
            present::push_pointer(&ui, &self.dialog.borrow(), self.rows_are_old());
        }
    }

    /// "Use this angle": the selected row's angle becomes the tier's angle, as one undo step.
    fn use_selected(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if !crate::gui::editor::drain_pending_edits(&ui) {
            return;
        }
        let Some(pick) = self.dialog.borrow().pick() else {
            return;
        };
        let mut st = self.editor.borrow_mut();
        if self.dialog.borrow().is_old(&st.current_design_id()) {
            drop(st);
            show_toast(&ui, DESIGN_MOVED_ON, MessageKind::Error);
            return;
        }
        let name = pleochroma_editor::retarget::plan::tier_display_name(&st.design, pick.tier);
        // Use edits the tier the rows were swept for, by name too.
        let swept = self.dialog.borrow().swept_tier_name().map(str::to_owned);
        if !state::is_swept_tier(swept.as_deref(), &name) {
            drop(st);
            show_toast(&ui, DESIGN_MOVED_ON, MessageKind::Error);
            return;
        }
        match apply_sweep_angle(&mut st, pick.tier, pick.angle_deg) {
            Ok(Some(_)) => {
                refresh_with_followers(
                    &ui,
                    &self.render_ctx,
                    &self.preview_state,
                    &self.solid_last_solved,
                    &st,
                    [pick.tier],
                );
                crate::gui::editor::trials::record_after_apply(
                    &ui,
                    &st,
                    crate::gui::editor::trials::TrialOrigin::Sweep,
                );
                let after = ResultBasis::of(&st.session);
                drop(st);
                self.dialog.borrow_mut().mark_applied(pick.row, after);
                present::push_marks(&ui, &self.dialog.borrow(), self.rows_are_old());
                let text = angle_used_text(&name, pick.angle_deg);
                show_toast(&ui, &text, MessageKind::Success);
            }
            Ok(None) => {
                drop(st);
                show_toast(&ui, NO_CHANGE, MessageKind::Info);
            }
            Err(error) => {
                drop(st);
                show_toast(&ui, &error.to_string(), MessageKind::Error);
            }
        }
    }

    /// The shown rows as CSV text.
    fn csv_text(&self) -> Option<String> {
        self.dialog.borrow().outcome.as_ref().map(sweep_csv)
    }

    /// Copy CSV: the clipboard gets the table.
    fn copy_csv(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if let Some(csv) = self.csv_text() {
            copy_to_clipboard_with_toast(&ui, csv, CSV_COPIED.to_owned());
        }
    }

    /// Save CSV...: asks for a file, then writes the table to it.
    fn save_csv(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some(csv) = self.csv_text() else {
            return;
        };
        let tier_name = self
            .dialog
            .borrow()
            .outcome
            .as_ref()
            .map_or_default(|outcome| outcome.tier_name.clone());
        csv::save(&ui, csv, csv_file_name(&self.design_title(), &tier_name));
    }

    /// The open design's title, "" for one without a header.
    fn design_title(&self) -> String {
        title_header(&self.editor.borrow().design.meta.headers)
            .unwrap_or_default()
            .to_owned()
    }
}
