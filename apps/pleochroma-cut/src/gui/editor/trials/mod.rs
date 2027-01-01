//! Trials: the designs a cutter kept to compare or come back to, with their figures. The History
//! tab's third view (`ui/components/editor_inspector/trials_view.slint`, state in
//! `ui/models/trials.slint`). The list, its rules, its keys and its view are
//! `pleochroma_editor::trials`; this module is the desktop's part: the Slint model, the clock,
//! the threads and the library's facts about custom materials.
//!
//! The stone's preview of a picked trial belongs to `gui::editor::stone_preview`, which alone
//! knows what the stone shows. This module keeps the pick (`TrialBook::selected` and the design
//! it was made over) and asks `status_of` for the words. A pick ends with a second click on the
//! row, Delete, Restore, an edit, an Undo, another design, or when the view leaves the screen.
//!
//! A trial is the design with its solved masts, its figures (the Baseline strip's score, under
//! the Grading tray), the material those figures were scored in and the design it belongs to.
//! The list lives only in this session: [`clear`] empties it whenever another design opens
//! (`EditorState::replace_wholesale`), the registry releases it with the window, and
//! "Save as Variant..." is the way to keep one.
//!
//! # Recording
//!
//! - Keep as Trial: the button on the Baseline strip and in the view, Ctrl+Shift+K and the
//!   palette ([`actions`]).
//! - The hooks: an Optimize apply records the design before it and the candidate applied, a
//!   Retarget apply records the design before it ([`hold`], [`record_held`], [`record_design`]),
//!   and Use This Angle records the design after its edit ([`record_after_apply`]).
//! - Record Every Change (off by default): when the design moved since the last look at the
//!   history, or an edit is still owed, the timer below looks for a revision it has not seen,
//!   which is what a committed edit is and what an Undo, a Redo and a jump never make
//!   (`TrialBook::wants_edit_trial`), and records at most one trial a second.
//!
//! A trial recorded before the strip scored its design has no figures yet: the timer files them
//! when the strip delivers them for that design generation. Trials scored in another material, with
//! other optics, under another crystal axis, or not at all, show grey until "Re-score Trials"
//! ([`rescore`]); a figure that differs only in its effects stays grey, with no Re-score.
//!
//! # Threads
//!
//! Everything runs on the UI thread except the re-scoring and "Measure the Pattern", which have a
//! thread of their own that the timer polls, and the library's news about custom materials,
//! which the timer asks for on the vault desk ([`Catalogue::follow`]). A look of the timer
//! compares a few numbers ([`look`]): the history is read and the key built only when the
//! design or the library's facts changed, and the view only when one of its inputs did. A
//! measured pattern belongs to the material and the
//! Baseline it was made against; when either changes it is dropped, and a run under way stops.
//! The state is one [`Hub`] per window in a window holder, like the Baseline's; no borrow of it
//! is held across a call into the editor or into Slint, except the timer's own pushes, which call
//! nothing that comes back here.

mod actions;
mod default_axis;
mod entry;
#[cfg(test)]
mod hub_tests;
mod look;
#[cfg(test)]
mod optics_tests;
mod pattern_measure;
mod present;
mod record;
mod rescore;
#[cfg(test)]
pub(in crate::gui::editor) mod test_support;
#[cfg(test)]
mod tests;

pub(in crate::gui::editor) use default_axis::Catalogue;
pub(in crate::gui::editor) use entry::{
    can_record, clear, hold, record_after_apply, record_design, record_held, record_trial,
    register_vault, set_pattern, window_catalogue,
};
pub(in crate::gui::editor) use pleochroma_editor::trials::TrialOrigin;

use look::{Moment, Snap, ViewSeen};

use crate::{
    BaselineModel, EditorModel, MainWindow, TrialsModel, VariantsModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::{JobPoll, Lost},
        editor::{
            baseline,
            callbacks::{baseline_clone, baseline_marker},
            state::EditorState,
            stone_preview::{self, PreviewStatus},
            variants::VariantsHandle,
        },
        messages::MessageKind,
        show_toast,
        solid_preview::preview_state::{SolidLastSolved, SolidPreviewState},
    },
};
use pleochroma::color::metrics::PatternFigures;
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    HistoryDesignId,
    guide::{HistoryView, InspectorTab},
    stone_preview::PreviewOwner,
    trials::{
        HeldTrial, PatternStamp, TRIAL_GONE_TEXT, TrialBook, TrialsView, ViewInputs,
        checked_note, comparable_baseline, revisions_of, unscored_text,
    },
};
use slint::{ComponentHandle, Model, SharedString, Timer, TimerMode, Weak};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering},
    time::{Duration, Instant},
};

/// How often the timer looks at the history, the strip's figures and the re-scoring.
const TICK: Duration = Duration::from_millis(250);

crate::gui::window_local::window_local! {
    /// The window's trials.
    static HUB: Hub, holds: |hub| hub.deps.is_some();
}

/// The handles the actions and the timer need.
struct Deps {
    state: Rc<RefCell<EditorState>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    preview_state: Arc<SolidPreviewState>,
    solid_last_solved: SolidLastSolved,
    /// The window's Variants state, for "Save as Variant...".
    variants: VariantsHandle,
}

/// What a click on a row of the list does.
#[derive(Debug)]
pub(super) enum Choice {
    /// The row is the picked one: the pick ends.
    Unpick,
    /// The row's design is previewed on the stone.
    Preview(Box<Design>),
    /// The list holds no such trial.
    Gone,
}

/// What the window's Trials view knows.
struct Hub {
    ui: Option<Weak<MainWindow>>,
    deps: Option<Rc<Deps>>,
    /// Calls [`tick_now`]; stopped (dropped) with the window.
    timer: Timer,
    started: Instant,
    /// The trials and their rules, shared with the browser.
    book: TrialBook,
    /// The design the picked row was picked over; `None` without a pick.
    picked_over: Option<HistoryDesignId>,
    rescoring: Option<rescore::Run>,
    /// The running "Measure the Pattern" (one at a time), and what it was started against.
    pattern_run: Option<pattern_measure::Run>,
    pattern_stamp: PatternStamp,
    /// The key the measured trial's figures were filed under when the run started.
    pattern_filed: String,
    /// The Baseline's pattern figures (`None`: it gives no stone, or there is no Baseline) and
    /// what they were made against.
    baseline_pattern: Option<(PatternStamp, Option<PatternFigures>)>,
    /// The trials the running re-score could not score.
    unscored: Vec<u32>,
    design_open: bool,
    last_view: Option<TrialsView>,
    /// The library's custom materials as this window's keys see them.
    catalogue: Catalogue,
    /// The last snapshot of the editor, with the moment it was taken at.
    seen: Option<(Moment, Rc<Snap>)>,
    /// The moment of the last look at the history for "Record Every Change".
    watched: Option<Moment>,
    /// The inputs of the last built view; `None` while the view is hidden.
    seen_view: Option<ViewSeen>,
    /// The list changed since the view was last built.
    book_changed: bool,
    /// How many snapshots were built.
    #[cfg(test)]
    snaps: u32,
    /// How many times a built view was noted.
    #[cfg(test)]
    views: u32,
}

impl Default for Hub {
    fn default() -> Self {
        Self {
            ui: None,
            deps: None,
            timer: Timer::default(),
            started: Instant::now(),
            book: TrialBook::new(),
            picked_over: None,
            rescoring: None,
            pattern_run: None,
            pattern_stamp: (String::new(), 0),
            pattern_filed: String::new(),
            baseline_pattern: None,
            unscored: Vec::new(),
            design_open: false,
            last_view: None,
            catalogue: Catalogue::default(),
            seen: None,
            watched: None,
            seen_view: None,
            book_changed: false,
            #[cfg(test)]
            snaps: 0,
            #[cfg(test)]
            views: 0,
        }
    }
}

impl Hub {
    /// Another design opened: the trials of the one before are gone. The stone is about to show
    /// the new design, so nothing here puts the old one back.
    fn clear_for_new_design(&mut self) {
        self.book.clear_for_new_design();
        self.picked_over = None;
        self.rescoring = None;
        self.unscored.clear();
        // What was measured belongs to the old design's trials; a running measurement stops.
        self.pattern_run = None;
        self.baseline_pattern = None;
        self.book_changed = true;
    }

    /// The Baseline for a measurement started now: the figures kept under the current stamp,
    /// else `subject` to be traced, else nothing.
    fn baseline_job(
        &self,
        subject: Option<pattern_measure::Subject>,
    ) -> pattern_measure::BaselineJob {
        use pattern_measure::BaselineJob;
        match &self.baseline_pattern {
            Some((stamp, figures)) if *stamp == self.current_stamp() => {
                BaselineJob::Known(figures.map(Box::new))
            }
            _ => subject.map_or(BaselineJob::Known(None), |subject| {
                BaselineJob::Trace(Box::new(subject))
            }),
        }
    }

    /// What a pattern measurement started now is made against.
    fn current_stamp(&self) -> PatternStamp {
        self.book.current_stamp(baseline_marker().0)
    }

    /// Adds `held` to the list and returns its number.
    fn push(&mut self, held: HeldTrial) -> u32 {
        let baseline = baseline_clone().map(|(_, snapshot)| snapshot.design);
        self.book.push(held, baseline.as_ref())
    }

    /// Keeps the typed note of the trial `number` names; `Err` is the sentence for the cutter.
    fn keep_note(&mut self, number: &str, text: &str) -> Result<(), String> {
        let Ok(number) = number.parse::<u32>() else {
            return Err(TRIAL_GONE_TEXT.to_owned());
        };
        let note = checked_note(text)?;
        if self.book.set_note(number, &note) {
            self.book_changed = true;
            Ok(())
        } else {
            Err(TRIAL_GONE_TEXT.to_owned())
        }
    }

    /// The stored note, `None` when `number` names no trial in the list.
    fn note_of(&self, number: &str) -> Option<&str> {
        let number = number.parse::<u32>().ok()?;
        self.book.list.get(number).map(|trial| trial.note.as_str())
    }

    /// Picks trial `number` over the design `over`; `None, None` clears the pick.
    fn pick(&mut self, number: Option<u32>, over: Option<HistoryDesignId>) {
        self.book.select(number);
        self.picked_over = over;
    }

    /// The open design is `now`: a pick made over another design ends. Whether it ended.
    fn design_moved(&mut self, now: &HistoryDesignId) -> bool {
        if self.picked_over.as_ref().is_none_or(|over| over == now) {
            return false;
        }
        self.pick(None, None);
        true
    }

    /// The view left the screen (`showing` is `false`) with a row picked: the pick ends, and
    /// the answer names the preview that has to end.
    fn leave_when_hidden(&mut self, showing: bool) -> Option<PreviewOwner> {
        if showing {
            return None;
        }
        let number = self.book.selected?;
        self.pick(None, None);
        Some(PreviewOwner::Trial { number })
    }

    /// What a click on the row of trial `number` does.
    fn choice(&self, number: u32) -> Choice {
        if self.book.selected == Some(number) {
            return Choice::Unpick;
        }
        self.book.list.get(number).map_or(Choice::Gone, |trial| {
            Choice::Preview(Box::new(trial.design.clone()))
        })
    }

    /// Removes the picked trial and stops its pattern measurement; its number, or `None`
    /// without a pick.
    fn delete_picked(&mut self) -> Option<u32> {
        let number = self.book.selected?;
        self.book.remove(number);
        if self
            .pattern_run
            .as_ref()
            .is_some_and(|run| run.number() == number)
        {
            // The trial is gone: its measurement stops.
            self.pattern_run = None;
        }
        self.picked_over = None;
        Some(number)
    }

    /// The trials "Re-score Trials" scores, each with the key its figures are filed under: the
    /// material and optics of `now` (the design now), the trial's own effects and the axis of
    /// `now`.
    fn rescore_items(&self, now: &Design) -> Vec<rescore::Item> {
        let key = record::key_of_design(&self.catalogue, now);
        self.book
            .items_to_rescore(&key, now)
            .into_iter()
            .map(|item| {
                let filed_under = self.catalogue.key_of(
                    &now.material,
                    &item.design.render_effects,
                    now.meta.refractive_index,
                );
                rescore::Item {
                    number: item.number,
                    design: item.design,
                    filed_under,
                    solved: item.solved,
                }
            })
            .collect()
    }

    /// One look at everything; see the module doc comment. The answer names the preview that
    /// has to end because the view left the screen; the caller ends it with the hub free.
    fn tick(&mut self, now: Instant) -> Option<(MainWindow, PreviewOwner)> {
        let ui = self.ui.as_ref().and_then(Weak::upgrade)?;
        let deps = self.deps.clone()?;
        let materials = self.catalogue.held_revision();
        let snap = self.snap_of(&deps.state, materials);
        let leave = self.leave_when_hidden(trials_showing(&ui));
        self.fill_pending(snap.as_deref(), &baseline::design_figures);
        if let Some(problem) = self.poll_rescore() {
            show_toast(&ui, &problem, MessageKind::Error);
        }
        if let Some((kind, problem)) = self.poll_pattern() {
            show_toast(&ui, &problem, kind);
        }
        self.record_edits(&deps.state, now);
        self.refresh(&ui, snap.as_deref(), false);
        leave.map(|owner| (ui, owner))
    }

    /// Files the figures the strip scored for trials that were recorded before it had them.
    fn fill_pending(
        &mut self,
        snap: Option<&Snap>,
        figures_of: &dyn Fn(u64) -> Option<(String, Option<pleochroma_editor::sweep::RowMetrics>)>,
    ) {
        if self
            .book
            .fill_pending(snap.map(|snap| snap.generation), figures_of)
        {
            self.book_changed = true;
        }
    }

    /// Files the results a re-score has delivered. The answer is the sentence to show once the
    /// run has ended, when trials could not be scored or the thread died.
    fn poll_rescore(&mut self) -> Option<String> {
        let run = self.rescoring.as_mut()?;
        // Polled before the drain, so that the drain after the end takes everything.
        let end = run.job.poll();
        for scored in run.drain() {
            self.book_changed = true;
            match scored.outcome {
                rescore::Outcome::Figures(metrics) => {
                    self.book
                        .file_rescored(scored.number, Some(*metrics), &scored.filed_under);
                }
                rescore::Outcome::NoStone => {
                    self.book
                        .file_rescored(scored.number, None, &scored.filed_under);
                }
                rescore::Outcome::Failed => {
                    if self.book.file_failed(scored.number, &run.asked_under) {
                        self.unscored.push(scored.number);
                    }
                }
            }
        }
        let died = match end {
            JobPoll::Running { .. } => return None,
            JobPoll::Finished(()) => false,
            JobPoll::Died(_) => true,
        };
        // The run ends, and its ticket with it.
        drop(self.rescoring.take().and_then(|run| run.ticket));
        let unscored = std::mem::take(&mut self.unscored);
        if died {
            return Some(Lost::Panicked.sentence("The trials could not be scored"));
        }
        (!unscored.is_empty()).then(|| Lost::Panicked.sentence(&unscored_text(&unscored)))
    }

    /// Files the pattern figures a "Measure the Pattern" has delivered. A measurement started
    /// against another material or another Baseline than the ones now is dropped unread.
    /// Returns the sentence to show for a trial that has no pattern figures, with its kind.
    fn poll_pattern(&mut self) -> Option<(MessageKind, String)> {
        self.pattern_run.as_ref()?;
        if self.pattern_stamp != self.current_stamp() {
            self.pattern_run = None;
            return None;
        }
        let run = self.pattern_run.as_mut()?;
        let number = run.number();
        let end = run.job.poll();
        let result = match end {
            JobPoll::Running { .. } => return None,
            JobPoll::Finished(result) => result,
            JobPoll::Died(_) => {
                self.pattern_run = None;
                let sentence = Lost::Panicked.sentence("The pattern could not be measured");
                return Some((MessageKind::Error, sentence));
            }
        };
        // The run ends, and its ticket with it.
        drop(self.pattern_run.take().and_then(|run| run.ticket));
        match result {
            Ok(measured) => {
                self.baseline_pattern = Some((self.pattern_stamp.clone(), measured.baseline));
                self.book.file_pattern(
                    number,
                    measured,
                    self.pattern_stamp.clone(),
                    self.pattern_filed.clone(),
                );
                self.book_changed = true;
                None
            }
            Err(why) => why
                .problem()
                .map(|problem| (MessageKind::Info, problem.to_owned())),
        }
    }

    /// "Record Every Change": records the design when a committed edit landed. It looks at the
    /// history of the last snapshot when its moment is not the one looked at before, or an edit
    /// is still owed.
    fn record_edits(&mut self, state: &RefCell<EditorState>, now: Instant) {
        let Some((moment, snap)) = self
            .seen
            .as_ref()
            .map(|(moment, snap)| (*moment, Rc::clone(snap)))
        else {
            return;
        };
        if self.watched == Some(moment) && self.book.owed.is_none() {
            return;
        }
        let Ok(state) = state.try_borrow() else {
            return;
        };
        self.watched = Some(moment);
        let millis =
            u64::try_from(now.duration_since(self.started).as_millis()).unwrap_or(u64::MAX);
        if self
            .book
            .wants_edit_trial(snap.epoch, &snap.revisions, snap.has_design, millis)
        {
            let held = record::hold(&self.catalogue, &state, TrialOrigin::Manual, None);
            self.push(held);
            self.book_changed = true;
        }
    }

    /// Works out what the view shows now and pushes what changed. The view is built when
    /// [`Self::view_due`] says so, and always when `forced` (an action).
    fn refresh(&mut self, ui: &MainWindow, snap: Option<&Snap>, forced: bool) {
        if let Some(snap) = snap {
            self.book.current_key.clone_from(&snap.key);
            self.design_open = snap.has_design;
        }
        let showing = trials_showing(ui);
        if !showing {
            // The one figure other views read, whether a design is open, is still kept current.
            ui.global::<TrialsModel>().set_design_open(self.design_open);
            self.seen_view = None;
            return;
        }
        let seen = self.view_seen(ui);
        if !forced && !self.view_due(showing, &seen) {
            return;
        }
        if let Some(view) = self.next_view(showing, |hub| hub.build_view(ui)) {
            present::push(ui, &view, self.last_view.as_ref());
            self.last_view = Some(view);
        }
        self.view_built(seen);
    }

    /// The view to push, or `None` when there is nothing to push. Hidden (`showing` false), the
    /// view is not even built, so nothing is sorted or formatted for it; shown, it is built
    /// once and kept only where it differs from the last push.
    fn next_view(
        &self,
        showing: bool,
        build: impl FnOnce(&Self) -> TrialsView,
    ) -> Option<TrialsView> {
        if !showing {
            return None;
        }
        let view = build(self);
        (self.last_view.as_ref() != Some(&view)).then_some(view)
    }

    /// The view: the rows against the Baseline, and the selected trial's details.
    fn build_view(&self, ui: &MainWindow) -> TrialsView {
        let strip = ui.global::<BaselineModel>();
        let label = if strip.get_has_baseline() {
            strip.get_label().to_string()
        } else {
            String::new()
        };
        let key = self.book.current_key.as_str();
        let baseline_metrics = comparable_baseline(baseline::baseline_figures(), key);
        self.book.view(ViewInputs {
            current_key: key,
            design_open: self.design_open,
            baseline_label: &label,
            baseline_metrics: baseline_metrics.as_ref(),
            stamp_now: self.current_stamp(),
            rescoring: self.rescoring.is_some(),
            pattern_measuring: self.pattern_run.is_some(),
        })
    }
}

/// Runs `action` on the window's [`Hub`]; `None` when it is in use (which cannot happen on one
/// thread unless a callback of ours pumped the event loop).
fn with_hub<R>(action: impl FnOnce(&mut Hub) -> R) -> Option<R> {
    HUB.try_with_mut(action)
}

/// Trial identities in the active window, including when its Trials view is closed.
#[cfg(feature = "ui-harness")]
#[must_use]
pub fn harness_trial_numbers() -> Option<Vec<u32>> {
    HUB.with(|hub| {
        hub.deps.as_ref()?;
        Some(hub.book.list.iter().map(|trial| trial.number).collect())
    })
}

/// The timer's callback.
fn tick_now() {
    let now = Instant::now();
    if let Some((ui, owner)) = with_hub(|hub| hub.tick(now)).flatten() {
        stone_preview::end(&ui, &owner);
    }
    follow_library(now);
}

/// Lets the catalogue ask the library for news, with the hub free.
fn follow_library(now: Instant) {
    let handles = with_hub(|hub| {
        let ui = hub.ui.as_ref().and_then(Weak::upgrade)?;
        Some((ui, hub.deps.clone()?, hub.catalogue.clone()))
    })
    .flatten();
    if let Some((ui, deps, catalogue)) = handles {
        catalogue.follow(&ui, &RenderContext::custom_catalog(&deps.render_ctx), now);
    }
}

/// A window of the app got the focus back: another program may have changed the library.
#[cfg(any(test, not(feature = "ui-harness")))]
pub(in crate::gui) fn window_came_back() {
    let _ = with_hub(|hub| hub.catalogue.library_may_have_moved());
}

/// Whether the Trials view is on screen: the History tab is selected, not collapsed, and showing
/// its Trials.
fn trials_showing(ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    editor.get_inspector_tab() == InspectorTab::History.index()
        && !editor.get_inspector_collapsed()
        && ui.global::<VariantsModel>().get_view() == HistoryView::Trials.index()
}

/// What the stone shows of the picked trial. Without a pick it is `Off`, and `ask` is not
/// called.
fn status_of_pick(
    picked: Option<u32>,
    ask: impl FnOnce(&PreviewOwner) -> PreviewStatus,
) -> PreviewStatus {
    picked.map_or(PreviewStatus::Off, |number| {
        ask(&PreviewOwner::Trial { number })
    })
}

/// Shows what changed in the list, with `snap` as the editor now (`None`: the last look), and
/// what the stone shows of the picked trial.
fn refresh_with(ui: &MainWindow, snap: Option<&Snap>) {
    let picked = with_hub(|hub| hub.book.selected).flatten();
    let status = status_of_pick(picked, |owner| stone_preview::status_of(ui, owner));
    let _ = with_hub(|hub| hub.refresh(ui, snap, true));
    present::push_preview(ui, status);
}

/// The stone's preview changed: the card says again what the stone shows.
pub(in crate::gui::editor) fn preview_changed(ui: &MainWindow) {
    actions::refresh_now(ui);
}

/// The open design is `design` now: a pick made over another design ends.
pub(in crate::gui::editor) fn design_moved(ui: &MainWindow, design: &HistoryDesignId) {
    if with_hub(|hub| hub.design_moved(design)).unwrap_or(false) {
        actions::refresh_now(ui);
    }
}

/// The newest edit of `state` was made by a hook that records its own trials.
pub(in crate::gui::editor) fn own_edit_recorded(state: &EditorState) {
    let epoch = state.design_epoch.load(Ordering::Relaxed);
    let revisions = revisions_of(&state.session);
    let _ = with_hub(|hub| hub.book.own_edit_recorded(epoch, &revisions));
}

/// Wires the Trials view's callbacks and starts the timer that watches the history, files the
/// strip's figures and polls the re-scoring.
pub(super) fn setup_trials(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    variants: &VariantsHandle,
) {
    let _ = with_hub(|hub| {
        // The library was registered before or after this; the window's catalogue is kept.
        let catalogue = hub.catalogue.clone();
        *hub = Hub::default();
        hub.catalogue = catalogue;
        hub.ui = Some(ui.as_weak());
        hub.deps = Some(Rc::new(Deps {
            state: Rc::clone(state),
            render_ctx: Arc::clone(render_ctx),
            preview_state: Arc::clone(preview_state),
            solid_last_solved: Arc::clone(solid_last_solved),
            variants: variants.clone(),
        }));
        hub.timer.start(TimerMode::Repeated, TICK, tick_now);
    });
    present::push_static(ui);
    actions::wire(ui);
}

/// The stored note of the trial `number` names, for the draft store; `None`: the trial is gone.
/// While the hub is in use the list on screen answers, so that "in use" never reads as "gone".
pub(in crate::gui::editor) fn saved_note(ui: &MainWindow, number: &str) -> Option<SharedString> {
    if let Some(note) = with_hub(|hub| hub.note_of(number).map(SharedString::from)) {
        return note;
    }
    let number = number.parse::<i32>().ok()?;
    ui.global::<TrialsModel>()
        .get_rows()
        .iter()
        .find(|row| row.number == number)
        .map(|row| row.note)
}
