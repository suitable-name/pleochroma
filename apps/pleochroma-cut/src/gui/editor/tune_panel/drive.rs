//! What a look of the timer does with the editor and the mini sweep.
//!
//! The hub keeps the design of its last look and the basis of the picked tier, each with the
//! numbers it was made for. While the numbers stand, a look reads the running job and nothing
//! else; what is on screen is pushed again only when it differs.

use super::{
    ChartKey, Deps, Hub, RETRY_AFTER, SETTLE, may_try_again, metrics, mini_sweep,
    mini_sweep::prepare_sweep,
    note_text,
    present::{self, clear_chart},
    rules::{Chart, SweepStep, sweep_step},
};
use crate::{
    MainWindow, TuneModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::JobPoll,
        editor::state::EditorState,
        long_jobs::{self, JobSpec, JobTicket},
        thread_start::refusal_sentence,
    },
};
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    long_jobs::LongJob,
    sweep::SWEEP_STOPPED_UNEXPECTEDLY,
    tune_view::{Basis, FIGURES, chart_marks, jump_reason, jump_target, readout},
};
use pleochroma_vault::db::sqlite::MaterialsRevision;
use slint::ComponentHandle;
use std::{rc::Rc, sync::atomic::Ordering, time::Instant};

/// The design as the last look found it, with the numbers that say whether it moved.
pub(super) struct Seen {
    epoch: u64,
    generation: u64,
    materials: Option<MaterialsRevision>,
    design: Rc<Design>,
}

/// The sweep's state as last pushed into the model.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct SweepShown {
    /// The chart on screen; `None` when none is drawn.
    pub(super) chart: Option<ChartKey>,
    pub(super) state: i32,
    pub(super) progress: f32,
    pub(super) note: String,
    pub(super) jump_reason: String,
    pub(super) stale: bool,
    pub(super) can_jump: bool,
}

/// Stores `now` in `held` and answers whether it differs from what was there.
pub(super) fn replaces<T: PartialEq>(held: &mut Option<T>, now: T) -> bool {
    let differs = held.as_ref() != Some(&now);
    *held = Some(now);
    differs
}

impl Hub {
    /// Looks at the editor: takes a copy of the design when it, its epoch or the materials
    /// revision moved since the last look, and starts over for another design.
    pub(super) fn look(&mut self, state: &EditorState, materials: Option<MaterialsRevision>) {
        let epoch = state.design_epoch.load(Ordering::Relaxed);
        let generation = state.current_generation();
        if epoch != self.epoch {
            self.reset_for_design(epoch);
        }
        let stands = self.seen.as_ref().is_some_and(|seen| {
            (seen.epoch, seen.generation, seen.materials) == (epoch, generation, materials)
        });
        if stands {
            return;
        }
        self.seen = Some(Seen {
            epoch,
            generation,
            materials,
            design: Rc::new(state.design.clone()),
        });
        self.basis = None;
        #[cfg(test)]
        {
            self.designs_taken += 1;
        }
    }

    /// The design of the last look.
    pub(super) fn kept_design(&self) -> Option<Rc<Design>> {
        self.seen.as_ref().map(|seen| Rc::clone(&seen.design))
    }

    /// The basis of a sweep of the picked tier as the last look found the design; `None`
    /// without a pick.
    pub(super) fn basis_of_pick(&mut self) -> Option<Basis> {
        let picked = self.picked?;
        let design = self.kept_design()?;
        let tier = design.index_of_tier_id(picked)?;
        if self.basis.as_ref().is_some_and(|basis| basis.tier == tier) {
            return self.basis.clone();
        }
        let basis = mini_sweep::basis_now(&design, self.epoch, tier);
        self.basis = Some(basis.clone());
        #[cfg(test)]
        {
            self.bases_built += 1;
        }
        Some(basis)
    }

    /// Polls the running mini sweep, starts one when the picked tier needs it and shows what
    /// there is: the chart, its marks and the sweep's state.
    pub(super) fn drive_sweep(&mut self, ui: &MainWindow, deps: &Deps, now: Instant) {
        self.waits_for = None;
        let Some((design, basis)) = self.kept_design().zip(self.basis_of_pick()) else {
            self.run = None;
            self.shown = None;
            let idle = SweepShown {
                chart: None,
                state: 0,
                progress: 0.0,
                note: String::new(),
                jump_reason: String::new(),
                stale: false,
                can_jump: false,
            };
            self.push_sweep(ui, &idle, 0, 0.0);
            return;
        };
        let progress = self.poll_run();
        if self.shown.as_ref().map(|(shown, _)| shown) != Some(&basis)
            && let Some(outcome) = self.cache.get(&basis).cloned()
        {
            self.shown = Some((basis.clone(), outcome));
            self.shown_version += 1;
        }
        let fresh = self
            .shown
            .as_ref()
            .is_some_and(|(shown, _)| *shown == basis);
        // A stale chart waits for the design to settle; no chart at all starts at once.
        let settled = self.shown.is_none() || now.duration_since(self.changed_at) >= SETTLE;
        // The ticket of a sweep that ended in this look goes in the next turn of the event
        // loop; until then the next one waits without naming it.
        let ticket_left =
            self.run.is_none() && long_jobs::running().contains(&LongJob::TuneSweep);
        let step = sweep_step(
            if fresh { Chart::Fresh } else { Chart::Due },
            self.run.as_ref().map(|(_, run, _)| *run == basis),
            self.refused.reason(&basis).is_some(),
            settled,
            may_try_again(self.retry_at, now) && !ticket_left,
        );
        match step {
            SweepStep::Nothing => {}
            // Its ticket ends first; the new sweep starts at the next look.
            SweepStep::DropOld => self.run = None,
            // A sweep waits for the runs that hold the cores and says which one.
            SweepStep::Start => match long_jobs::begin(ui, JobSpec::plain(LongJob::TuneSweep)) {
                Ok(ticket) => self.start_sweep(deps, &design, &basis, ticket, now),
                Err(sentence) => self.waits_for = Some(sentence),
            },
        }
        self.show_sweep(ui, &design, &basis, progress);
    }

    /// Looks at the running sweep: its progress, or its outcome, which goes to the cache. Only
    /// a sweep of the basis now is shown; another one waits in the cache.
    pub(super) fn poll_run(&mut self) -> f32 {
        let polled = self
            .run
            .as_mut()
            .map(|(run, basis, _)| (run.poll(), basis.clone(), run.total()));
        match polled {
            None => 0.0,
            Some((JobPoll::Running { done }, _, total)) => done as f32 / total.max(1) as f32,
            Some((JobPoll::Finished(outcome), basis, _)) => {
                self.run = None;
                if !outcome.cancelled {
                    self.cache.put(basis, outcome);
                }
                1.0
            }
            Some((JobPoll::Died(_), basis, _)) => {
                self.run = None;
                self.refused
                    .note(basis, SWEEP_STOPPED_UNEXPECTEDLY.to_owned());
                0.0
            }
        }
    }

    /// Starts the mini sweep of `basis` on a worker thread. A tier that cannot be swept or a
    /// material that cannot be used is kept with its sentence and not tried again; a refused
    /// thread is tried again after [`RETRY_AFTER`].
    fn start_sweep(
        &mut self,
        deps: &Deps,
        design: &Design,
        basis: &Basis,
        ticket: JobTicket,
        now: Instant,
    ) {
        // A design that names no material is scored at its own refractive index, not as
        // diamond.
        let job = prepare_sweep(design, basis.tier, || {
            RenderContext::design_material(&deps.render_ctx, design)
        });
        let job = match job {
            Ok(job) => job,
            Err(reason) => {
                self.refused.note(basis.clone(), reason);
                return;
            }
        };
        match mini_sweep::start(job) {
            Ok(running) => {
                self.retry_at = None;
                self.no_thread = None;
                self.run = Some((running, basis.clone(), Some(ticket)));
            }
            Err(error) => {
                let sentence = refusal_sentence("The sweep could not start", &error);
                // Logged once: the later tries of the same refusal stay quiet.
                if self.retry_at.is_none() {
                    tracing::warn!("{sentence}");
                }
                self.no_thread = Some(sentence);
                self.retry_at = Some(now + RETRY_AFTER);
            }
        }
    }

    /// The line over the chart of `basis`. A refused thread is said only while the chart of
    /// `basis` is not `fresh`: a drawn chart is not waiting for one.
    pub(super) fn sweep_note(&self, basis: &Basis, fresh: bool) -> &str {
        note_text(
            self.refused.reason(basis),
            self.waits_for.as_deref(),
            self.no_thread.as_deref().filter(|_| !fresh),
        )
    }

    /// The sweep's state, why there is no sweep of `basis` or no jump, and which chart is to be
    /// on screen.
    fn sweep_values(&self, basis: &Basis, figure: usize, current: f64, progress: f32) -> SweepShown {
        let fresh = self.shown.as_ref().is_some_and(|(shown, _)| shown == basis);
        let note = self.sweep_note(basis, fresh).to_owned();
        let Some((_, outcome)) = &self.shown else {
            return SweepShown {
                chart: None,
                state: i32::from(self.run.is_some()),
                progress,
                jump_reason: jump_reason(&note, false, false, false).to_owned(),
                note,
                stale: false,
                can_jump: false,
            };
        };
        let valid = outcome.valid_count() > 0;
        let has_target = jump_target(&outcome.rows, figure, current).is_some();
        SweepShown {
            chart: Some(ChartKey {
                version: self.shown_version,
                figure,
                angle: current.to_bits(),
            }),
            state: if valid { 2 } else { 3 },
            progress,
            jump_reason: jump_reason(&note, fresh, valid, has_target).to_owned(),
            note,
            stale: !fresh,
            can_jump: fresh && has_target,
        }
    }

    /// Pushes what there is to show of the sweep of `basis`.
    fn show_sweep(&mut self, ui: &MainWindow, design: &Design, basis: &Basis, progress: f32) {
        let figure = usize::try_from(ui.global::<TuneModel>().get_figure_index())
            .unwrap_or(0)
            .min(FIGURES.len() - 1);
        let current = design
            .tiers
            .get(basis.tier)
            .map_or(0.0, |found| found.angle_deg);
        let shown = self.sweep_values(basis, figure, current, progress);
        self.push_sweep(ui, &shown, figure, current);
    }

    /// Pushes `shown` when it differs from the last push, and the chart when it changed.
    fn push_sweep(&mut self, ui: &MainWindow, shown: &SweepShown, figure: usize, current: f64) {
        if !replaces(&mut self.sweep_shown, shown.clone()) {
            return;
        }
        let model = ui.global::<TuneModel>();
        model.set_sweep_note(shown.note.as_str().into());
        model.set_jump_reason(shown.jump_reason.as_str().into());
        model.set_sweep_state(shown.state);
        model.set_sweep_progress(shown.progress);
        model.set_sweep_stale(shown.stale);
        model.set_can_jump(shown.can_jump);
        let Some(key) = shown.chart else {
            if self.chart.clear() {
                clear_chart(ui, self.visible_metrics);
            }
            return;
        };
        if let Some((_, outcome)) = &self.shown
            && self.chart.show(key)
        {
            self.hover = None;
            present::push_chart(ui, &chart_marks(&outcome.rows, figure, current));
            metrics::push(ui, &outcome.rows, self.visible_metrics);
            model.set_hover_x(-1.0);
            model.set_readout_text(
                readout(&outcome.rows, figure, None, self.visible_metrics).into(),
            );
        }
    }
}
