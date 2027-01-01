//! The Angle Sweep dialog's Two Tiers mode: the [`Controller`]'s answers to the model's
//! callbacks for the mode switch, the form, Run and Cancel, the heat map's pointer and keys,
//! the figure choice, "Use These Angles", "Refine Around This" and the two CSV buttons.
//!
//! One Tier's answers are in `mod.rs`; the two modes share the dialog, the tier list, the
//! tilt option and the progress bar, and keep their own results and status lines.

use super::{
    Controller, POLL_INTERVAL, csv, present, present2d,
    run2d::{Job2d, start_2d},
    state::is_swept_pair,
};
use crate::{
    MainWindow, SweepModel,
    gui::{
        background::{JobPoll, PolledJob},
        editor::{relation_ui::refresh_with_followers, state::EditorState},
        library::clipboard::copy_to_clipboard_with_toast,
        long_jobs::{self, JobTicket},
        messages::MessageKind,
        show_toast,
        tutorial_events::raise,
    },
};
use pleochroma_editor::{
    ResultBasis,
    guide::solving_events as events,
    solve_policy::SolveCostEstimate,
    sweep::{
        CSV_COPIED, Checked2d, DESIGN_MOVED_ON, Fields, NO_CHANGE, REFINE_TIMES_FINER, STOPPING,
        SWEEP_STOPPED_UNEXPECTEDLY, SavedForm, Sweep2dOutcome, Sweep2dPlan, apply_sweep_angles,
        axis_fields, cell_at, check_2d, csv_file_name_2d, default_b_choice, default_fields_2d,
        dialog2d::{finished_status, running_status},
        estimate_seconds_2d, needs_tilt_confirm, pair_used_text, refine_around, refine_combos,
        refusal_text, sweep2d_csv, tilt_question,
    },
};
use slint::{ComponentHandle, TimerMode};
use std::rc::Rc;

/// Puts the two tiers' ranges into the six number fields.
fn push_fields_2d(ui: &MainWindow, across: &Fields, down: &Fields) {
    let model = ui.global::<SweepModel>();
    model.set_from_text(across.from.as_str().into());
    model.set_to_text(across.to.as_str().into());
    model.set_step_text(across.step.as_str().into());
    model.set_from_b_text(down.from.as_str().into());
    model.set_to_b_text(down.to.as_str().into());
    model.set_step_b_text(down.step.as_str().into());
}

/// What the form reads: the across tier and its fields, the down tier and its fields, and
/// the tilt choice.
type FormRead = (usize, Fields, usize, Fields, bool);

impl Controller {
    /// A new dialog session (or the end of one): Two Tiers starts from scratch, a running
    /// sweep is stopped and One Tier is shown.
    pub(super) fn reset_two_tier(&self, ui: &MainWindow) {
        self.timer_2d.stop();
        // A Two Tiers sweep still running ends with its job.
        self.end_job_2d(ui);
        // Dropping the run handle stops the sweep.
        self.two.borrow_mut().reset();
        let model = ui.global::<SweepModel>();
        model.set_mode(0);
        model.set_confirm_tilt_text("".into());
        model.set_cells_summary("".into());
        model.set_form_ok_2d(false);
        present2d::push_results(ui, &self.two.borrow(), false);
        present::push_status(ui, &self.dialog.borrow(), &self.two.borrow());
    }

    /// Ends the Two Tiers sweep's job: its chip, its hold of the picture and the running flag.
    fn end_job_2d(&self, ui: &MainWindow) {
        let ticket = self.two.borrow_mut().ticket.take();
        if let Some(ticket) = ticket {
            ticket.finish(ui);
        }
    }

    /// Keeps `text` as the Two Tiers status line and shows the line of the mode on screen.
    fn say_2d(&self, ui: &MainWindow, text: String) {
        self.two.borrow_mut().status = text;
        present::push_status(ui, &self.dialog.borrow(), &self.two.borrow());
    }

    /// A mode pill was clicked (`SweepModel.mode` holds the new mode).
    pub(super) fn mode_changed(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let two_tiers = ui.global::<SweepModel>().get_mode() == 1;
        // A click on the pill of the mode already shown changes nothing: saving or restoring the
        // Two Tiers form then would empty or revert its fields.
        if self.two.borrow().shown == two_tiers {
            return;
        }
        self.two.borrow_mut().shown = two_tiers;
        if two_tiers {
            self.enter_two_tier(&ui);
        } else {
            self.leave_two_tier(&ui);
        }
        present::push_status(&ui, &self.dialog.borrow(), &self.two.borrow());
    }

    /// Going to Two Tiers: the form as it was left, else the starting form.
    fn enter_two_tier(&self, ui: &MainWindow) {
        let model = ui.global::<SweepModel>();
        let saved = self.two.borrow().saved.clone();
        if let Some(saved) = saved {
            model.set_tier_index(saved.a_index);
            model.set_tier_b_index(saved.b_index);
            push_fields_2d(ui, &saved.a, &saved.b);
        } else {
            let tiers = self.dialog.borrow().tiers();
            let a_choice = usize::try_from(model.get_tier_index()).unwrap_or(0);
            let Some(&a_tier) = tiers.get(a_choice) else {
                return;
            };
            let (across, b_choice, down) = {
                let st = self.editor.borrow();
                let b_choice = default_b_choice(&st.design, &tiers, a_choice);
                let angle = |tier: usize| st.design.tiers.get(tier).map_or(0.0, |t| t.angle_deg);
                let b_tier = tiers.get(b_choice).copied().unwrap_or(a_tier);
                (
                    default_fields_2d(angle(a_tier)),
                    b_choice,
                    default_fields_2d(angle(b_tier)),
                )
            };
            model.set_tier_b_index(i32::try_from(b_choice).unwrap_or(0));
            push_fields_2d(ui, &across, &down);
        }
        self.check_two_tier(ui);
    }

    /// Going back to One Tier: the Two Tiers form is kept, and One Tier starts again from
    /// its tier's own range.
    fn leave_two_tier(&self, ui: &MainWindow) {
        let model = ui.global::<SweepModel>();
        self.two.borrow_mut().saved = Some(SavedForm {
            a_index: model.get_tier_index(),
            b_index: model.get_tier_b_index(),
            a: Fields {
                from: model.get_from_text().to_string(),
                to: model.get_to_text().to_string(),
                step: model.get_step_text().to_string(),
            },
            b: Fields {
                from: model.get_from_b_text().to_string(),
                to: model.get_to_b_text().to_string(),
                step: model.get_step_b_text().to_string(),
            },
        });
        self.tier_changed();
    }

    /// The combos, the six number fields and the tilt choice.
    fn read_form_2d(&self, ui: &MainWindow) -> Option<FormRead> {
        let model = ui.global::<SweepModel>();
        let dialog = self.dialog.borrow();
        let across = dialog.tier_at(model.get_tier_index())?;
        let down = dialog.tier_at(model.get_tier_b_index())?;
        let fields_a = Fields {
            from: model.get_from_text().to_string(),
            to: model.get_to_text().to_string(),
            step: model.get_step_text().to_string(),
        };
        let fields_b = Fields {
            from: model.get_from_b_text().to_string(),
            to: model.get_to_b_text().to_string(),
            step: model.get_step_b_text().to_string(),
        };
        Some((across, fields_a, down, fields_b, model.get_tilt_average()))
    }

    /// Says what the form comes to, and drops a question the form no longer matches.
    pub(super) fn check_two_tier(&self, ui: &MainWindow) {
        let model = ui.global::<SweepModel>();
        model.set_confirm_tilt_text("".into());
        self.two.borrow_mut().pending = None;
        let Some((across, fields_a, down, fields_b, tilt_average)) = self.read_form_2d(ui) else {
            return;
        };
        let checked = {
            let st = self.editor.borrow();
            check_2d(
                &st.design,
                (across, &fields_a),
                (down, &fields_b),
                tilt_average,
                self.workers,
            )
        };
        match checked {
            Checked2d::Ready { summary, .. } => {
                model.set_cells_summary(summary.into());
                model.set_form_ok_2d(true);
            }
            Checked2d::Refused(message) => {
                model.set_cells_summary(message.into());
                model.set_form_ok_2d(false);
            }
        }
    }

    /// A number field or the tilt option changed: say what the form comes to.
    pub(super) fn form_changed_2d(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        self.check_two_tier(&ui);
    }

    /// The across tier was chosen: its own range goes into its fields.
    pub(super) fn tier_a_changed(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some((across, _, _, fields_b, _)) = self.read_form_2d(&ui) else {
            return;
        };
        let fields_a = self.starting_fields(across);
        push_fields_2d(&ui, &fields_a, &fields_b);
        self.check_two_tier(&ui);
    }

    /// The down tier was chosen: its own range goes into its fields.
    pub(super) fn tier_b_changed(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some((_, fields_a, down, _, _)) = self.read_form_2d(&ui) else {
            return;
        };
        let fields_b = self.starting_fields(down);
        push_fields_2d(&ui, &fields_a, &fields_b);
        self.check_two_tier(&ui);
    }

    /// The range `tier` starts with in Two Tiers.
    fn starting_fields(&self, tier: usize) -> Fields {
        let angle = self
            .editor
            .borrow()
            .design
            .tiers
            .get(tier)
            .map_or(0.0, |found| found.angle_deg);
        default_fields_2d(angle)
    }

    /// Everything a two-tier sweep of `plan` reads, taken from the design now.
    fn job_2d(&self, st: &EditorState, plan: Sweep2dPlan, tilt_average: bool) -> Job2d {
        let (custom_materials, options) = self.reads(tilt_average);
        Job2d {
            design: st.design.clone(),
            plan,
            custom_materials,
            options,
        }
    }

    /// Run: reads the form and starts the sweep, after the one question a long tilt sweep
    /// asks.
    pub(super) fn run_2d(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if self.two.borrow().run.is_some() {
            return;
        }
        if !crate::gui::editor::drain_pending_edits(&ui) {
            return;
        }
        let Some((across, fields_a, down, fields_b, tilt_average)) = self.read_form_2d(&ui) else {
            return;
        };
        let checked = {
            let st = self.editor.borrow();
            check_2d(
                &st.design,
                (across, &fields_a),
                (down, &fields_b),
                tilt_average,
                self.workers,
            )
        };
        match checked {
            Checked2d::Ready { plan, .. } => self.request_run(&ui, plan, tilt_average),
            Checked2d::Refused(message) => show_toast(&ui, &message, MessageKind::Error),
        }
    }

    /// Starts the sweep of `plan`, or, for a long one with tilt averages that has not been
    /// confirmed in this dialog session, shows the question and waits for the answer.
    fn request_run(self: &Rc<Self>, ui: &MainWindow, plan: Sweep2dPlan, tilt_average: bool) {
        if needs_tilt_confirm(plan.len(), tilt_average) && !self.two.borrow().tilt_confirmed {
            let seconds = {
                let st = self.editor.borrow();
                estimate_seconds_2d(
                    plan.len(),
                    tilt_average,
                    self.workers,
                    SolveCostEstimate::of(&st.design),
                )
            };
            let asked_on = self.editor.borrow().current_design_id();
            self.two.borrow_mut().pending = Some((plan, asked_on));
            ui.global::<SweepModel>()
                .set_confirm_tilt_text(tilt_question(seconds).into());
            return;
        }
        self.begin_2d(ui, plan, tilt_average);
    }

    /// The answer to the tilt question: "Run Anyway" runs the waiting sweep (and the question
    /// is not asked again in this dialog session); "Cancel" drops it.
    pub(super) fn confirm_tilt(self: &Rc<Self>, yes: bool) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let model = ui.global::<SweepModel>();
        model.set_confirm_tilt_text("".into());
        let pending = self.two.borrow_mut().pending.take();
        if !yes {
            return;
        }
        self.two.borrow_mut().tilt_confirmed = true;
        let Some((plan, asked_on)) = pending else {
            return;
        };
        let now = self.editor.borrow().current_design_id();
        if asked_on == now {
            self.begin_2d(&ui, plan, model.get_tilt_average());
        } else {
            // The design moved on: plan from the form as it is now.
            self.run_2d();
        }
    }

    /// Starts the sweep of `plan` and shows the dialog as running.
    fn begin_2d(self: &Rc<Self>, ui: &MainWindow, plan: Sweep2dPlan, tilt_average: bool) {
        let (job, basis) = {
            let st = self.editor.borrow();
            (
                self.job_2d(&st, plan, tilt_average),
                ResultBasis::of(&st.session),
            )
        };
        // No sweep of this mode runs here, so a job left over from one has ended.
        self.end_job_2d(ui);
        let Some(ticket) = self.begin_job(ui) else {
            return;
        };
        let total = job.plan.len();
        let handle = match start_2d(job) {
            Ok(handle) => handle,
            Err(message) => {
                ticket.finish(ui);
                show_toast(ui, &message, MessageKind::Error);
                return;
            }
        };
        {
            let mut two = self.two.borrow_mut();
            two.clear_results();
            two.basis = Some(basis);
            two.pending = None;
            two.run = Some(handle);
            two.ticket = Some(ticket);
        }
        let model = ui.global::<SweepModel>();
        model.set_confirm_tilt_text("".into());
        model.set_progress(0.0);
        self.say_2d(ui, running_status(0, total));
        present2d::push_results(ui, &self.two.borrow(), self.cells_are_old());
        let weak = Rc::downgrade(self);
        self.timer_2d
            .start(TimerMode::Repeated, POLL_INTERVAL, move || {
                if let Some(controller) = weak.upgrade() {
                    controller.poll_2d();
                }
            });
    }

    /// The timer's tick: progress while the sweep runs, the cells when it is over.
    pub(super) fn poll_2d(&self) {
        let Some(ui) = self.ui.upgrade() else {
            self.timer_2d.stop();
            return;
        };
        let polled = {
            let mut two = self.two.borrow_mut();
            two.run.as_mut().map(|run| (run.poll(), run.total()))
        };
        match polled {
            None => self.timer_2d.stop(),
            Some((polled, total)) => self.landed_2d(&ui, polled, total),
        }
    }

    /// One answer of a running two-tier sweep of `total` angle pairs.
    pub(super) fn landed_2d(
        &self,
        ui: &MainWindow,
        polled: JobPoll<Sweep2dOutcome>,
        total: usize,
    ) {
        let model = ui.global::<SweepModel>();
        match polled {
            JobPoll::Running { done } => {
                let fraction = done as f32 / total.max(1) as f32;
                model.set_progress(fraction);
                let (job, stopping) = {
                    let two = self.two.borrow();
                    (
                        two.ticket.as_ref().map(JobTicket::id),
                        two.run.as_ref().is_some_and(PolledJob::is_cancelled),
                    )
                };
                if let Some(job) = job {
                    long_jobs::progress(job, fraction);
                }
                if !stopping {
                    self.say_2d(ui, running_status(done, total));
                }
            }
            JobPoll::Finished(outcome) => self.finish_2d(ui, outcome),
            JobPoll::Died(_) => {
                self.timer_2d.stop();
                self.two.borrow_mut().run = None;
                self.end_job_2d(ui);
                self.say_2d(ui, SWEEP_STOPPED_UNEXPECTEDLY.to_owned());
                show_toast(ui, SWEEP_STOPPED_UNEXPECTEDLY, MessageKind::Error);
            }
        }
    }

    /// A two-tier sweep is over (finished or stopped): shows its cells.
    pub(super) fn finish_2d(&self, ui: &MainWindow, outcome: Sweep2dOutcome) {
        self.timer_2d.stop();
        let status = finished_status(&outcome);
        let has_cells = !outcome.cells.is_empty();
        {
            let mut two = self.two.borrow_mut();
            two.run = None;
            two.clear_results();
            // A sweep stopped before its first pair has nothing to show.
            two.outcome = has_cells.then_some(outcome);
        }
        self.end_job_2d(ui);
        let model = ui.global::<SweepModel>();
        model.set_progress(1.0);
        self.say_2d(ui, status);
        present2d::push_results(ui, &self.two.borrow(), self.cells_are_old());
        // The Two Tiers lesson waits for a finished sweep.
        if has_cells {
            raise(ui, events::TWO_TIER_SWEEP_RUN);
        }
    }

    /// Cancel (and Escape): asks a running two-tier sweep to stop; the cells finished so far
    /// still arrive.
    pub(super) fn cancel_two_tier(&self, ui: &MainWindow) {
        let stopping = self
            .two
            .borrow()
            .run
            .as_ref()
            .map(PolledJob::cancel)
            .is_some();
        if stopping {
            self.say_2d(ui, STOPPING.to_owned());
        }
    }

    /// The pointer over the map (`kind` 0 a move, 1 a click, 2 it left) at `(x, y)`, each a
    /// fraction of the image.
    pub(super) fn heat_pointer(&self, x: f32, y: f32, kind: i32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let changed = {
            let mut two = self.two.borrow_mut();
            let cell = two
                .outcome
                .as_ref()
                .map(|outcome| (outcome.plan.columns(), outcome.plan.rows()))
                .filter(|_| kind != 2)
                .and_then(|(columns, rows)| cell_at(columns, rows, x, y));
            if kind == 1 {
                let selected = cell.is_some_and(|(col, row)| two.select(col, row));
                let hovered = two.hover_at(cell);
                selected || hovered
            } else {
                two.hover_at(cell)
            }
        };
        if changed {
            present2d::push_marks(&ui, &self.two.borrow(), self.cells_are_old());
        }
    }

    /// A key on the map: the arrows move the selection, Enter uses the pair.
    pub(super) fn heat_key(&self, key: i32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let (dcol, drow) = match key {
            0 => (-1, 0),
            1 => (1, 0),
            2 => (0, -1),
            3 => (0, 1),
            4 => {
                self.use_cells();
                return;
            }
            _ => return,
        };
        let moved = self.two.borrow_mut().step_selection(dcol, drow);
        if moved {
            present2d::push_marks(&ui, &self.two.borrow(), self.cells_are_old());
        }
    }

    /// The figure combo changed: the map is drawn again for that figure.
    pub(super) fn heat_figure_changed(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let index = usize::try_from(ui.global::<SweepModel>().get_heat_figure_index());
        let changed = index.is_ok_and(|index| self.two.borrow_mut().set_figure_index(index));
        if changed {
            present2d::push_results(&ui, &self.two.borrow(), self.cells_are_old());
        }
    }

    /// The outline checkbox changed: the map is drawn again.
    pub(super) fn contour_changed(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        self.two.borrow_mut().contour = ui.global::<SweepModel>().get_contour();
        present2d::push_results(&ui, &self.two.borrow(), self.cells_are_old());
    }

    /// Whether the tiers at the swept positions still carry the names the sweep ran for.
    fn still_swept(&self, st: &EditorState, tiers: (usize, usize)) -> bool {
        let two = self.two.borrow();
        let name = |tier| pleochroma_editor::retarget::plan::tier_display_name(&st.design, tier);
        let (now_a, now_b) = (name(tiers.0), name(tiers.1));
        is_swept_pair(two.swept_pair_names(), (now_a.as_str(), now_b.as_str()))
    }

    /// "Use These Angles": the selected pair becomes the two tiers' angles, as one undo step.
    pub(super) fn use_cells(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if !crate::gui::editor::drain_pending_edits(&ui) {
            return;
        }
        let pick = {
            let two = self.two.borrow();
            if two.run.is_some() {
                return;
            }
            two.pick()
        };
        let Some(pick) = pick else {
            return;
        };
        let mut st = self.editor.borrow_mut();
        // The design and the pair behind the cells are what Use is about to edit.
        let moved_on = self.two.borrow().is_old(&st.current_design_id())
            || !self.still_swept(&st, (pick.tier_a, pick.tier_b));
        if moved_on {
            drop(st);
            show_toast(&ui, DESIGN_MOVED_ON, MessageKind::Error);
            return;
        }
        let name_a = pleochroma_editor::retarget::plan::tier_display_name(&st.design, pick.tier_a);
        let name_b = pleochroma_editor::retarget::plan::tier_display_name(&st.design, pick.tier_b);
        match apply_sweep_angles(
            &mut st,
            (pick.tier_a, pick.angle_a),
            (pick.tier_b, pick.angle_b),
        ) {
            Ok(Some(_)) => {
                refresh_with_followers(
                    &ui,
                    &self.render_ctx,
                    &self.preview_state,
                    &self.solid_last_solved,
                    &st,
                    [pick.tier_a, pick.tier_b],
                );
                crate::gui::editor::trials::record_after_apply(
                    &ui,
                    &st,
                    crate::gui::editor::trials::TrialOrigin::TwoTierSweep,
                );
                let after = ResultBasis::of(&st.session);
                drop(st);
                self.two
                    .borrow_mut()
                    .mark_applied(pick.col, pick.row, after);
                present2d::push_marks(&ui, &self.two.borrow(), self.cells_are_old());
                let text = pair_used_text(&name_a, pick.angle_a, &name_b, pick.angle_b);
                show_toast(&ui, &text, MessageKind::Success);
                raise(&ui, events::TWO_TIER_APPLIED);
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

    /// "Refine Around This": a finer grid around the selected pair, run at once. The form
    /// shows the new ranges.
    pub(super) fn refine(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if self.two.borrow().run.is_some() {
            return;
        }
        if !crate::gui::editor::drain_pending_edits(&ui) {
            return;
        }
        let (plan, cell) = {
            let two = self.two.borrow();
            let (Some(outcome), Some(cell)) = (&two.outcome, two.selected) else {
                return;
            };
            (outcome.plan.clone(), cell)
        };
        // The results belong to the design as it was when they ran, and to the pair they were
        // run for, not to what the combos show now.
        let moved_on = {
            let st = self.editor.borrow();
            self.two.borrow().is_old(&st.current_design_id())
                || !self.still_swept(&st, (plan.tier_a, plan.tier_b))
        };
        if moved_on {
            show_toast(&ui, DESIGN_MOVED_ON, MessageKind::Error);
            return;
        }
        let model = ui.global::<SweepModel>();
        let choices = {
            let dialog = self.dialog.borrow();
            refine_combos(&dialog.tiers(), plan.tier_a, plan.tier_b)
        };
        let Some((across_choice, down_choice)) = choices else {
            show_toast(&ui, DESIGN_MOVED_ON, MessageKind::Error);
            return;
        };
        model.set_tier_index(across_choice);
        model.set_tier_b_index(down_choice);
        let refined = {
            let st = self.editor.borrow();
            refine_around(&plan, &st.design, cell, REFINE_TIMES_FINER)
        };
        let refined = match refined {
            Ok(refined) => refined,
            Err(error) => {
                show_toast(&ui, &refusal_text(&error), MessageKind::Error);
                return;
            }
        };
        let across = axis_fields(&refined.angles_a, model.get_step_text().as_str());
        let down = axis_fields(&refined.angles_b, model.get_step_b_text().as_str());
        push_fields_2d(&ui, &across, &down);
        self.check_two_tier(&ui);
        self.request_run(&ui, refined, model.get_tilt_average());
    }

    /// The shown cells as CSV text.
    pub(super) fn csv_text_2d(&self) -> Option<String> {
        self.two.borrow().outcome.as_ref().map(sweep2d_csv)
    }

    /// Copy CSV: the clipboard gets the cells.
    pub(super) fn copy_csv_2d(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if let Some(csv) = self.csv_text_2d() {
            copy_to_clipboard_with_toast(&ui, csv, CSV_COPIED.to_owned());
        }
    }

    /// Save CSV...: asks for a file, then writes the cells to it.
    pub(super) fn save_csv_2d(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Some(csv) = self.csv_text_2d() else {
            return;
        };
        let (name_a, name_b) = self
            .two
            .borrow()
            .outcome
            .as_ref()
            .map_or_default(|outcome| {
                (
                    outcome.plan.tier_a_name.clone(),
                    outcome.plan.tier_b_name.clone(),
                )
            });
        let file_name = csv_file_name_2d(&self.design_title(), &name_a, &name_b);
        csv::save(&ui, csv, file_name);
    }
}
