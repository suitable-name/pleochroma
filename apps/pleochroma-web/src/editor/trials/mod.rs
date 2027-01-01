//! Trials: the designs a cutter kept to compare or come back to, with their figures. The list,
//! its rules and its view are `pleochroma_editor::trials`; the page holds one [`TrialBook`]
//! here and pushes its view into `ui/models/trials_model.slint` (`TrialsModel`).
//!
//! A trial is the design with its solved masts, its figures (the Baseline strip's score), the
//! material those figures were scored in and the design it belongs to. The list lives only in
//! this page's memory for the session: [`clear`] empties it whenever another design opens
//! (`WebApp::replace_design` in `src/app/state.rs`), and a reload starts without trials.
//!
//! # Recording
//!
//! - The hooks: an Optimize apply records the design before it and the candidate applied
//!   (`editor::optimize`), and a Retarget apply records the design before it
//!   (`editor::retarget`), through [`hold`], [`hold_design`], [`record_held`],
//!   [`record_trial`], [`record_after_apply`] and [`record_design`] -- the desktop's names.
//! - "Record Every Change" (off by default): the timer below looks at the history for a
//!   revision it has not seen, which is what a committed edit is and what an Undo, a Redo and
//!   a jump never make ([`TrialBook::wants_edit_trial`]), and records at most one trial a
//!   second.
//! - The view's own actions (Keep as Trial, Use and Use These Angles, Tune's Accept, the Paths
//!   apply and Keep as Trial) record through the same functions.
//!
//! # View actions and jobs
//!
//! The Trials view's buttons and the Ctrl+Shift+K shortcut are in [`actions`]. Selecting a
//! row (`preview`) previews the trial on the stone through `views::show_candidate` as a quiet
//! preview (no `PATHS_PREVIEWED` lesson event; solving the trial on the figures Worker first
//! when it has no masts). Restore, Compare to Current, Set as Baseline, Save as Variant..., Delete, the star and the note, the sort, Record Every
//! Change, Re-score Trials and Measure the Pattern. Re-scores are `ScoreDesign` jobs under
//! `JobKey::Rescore(number)`; a pattern measurement is one `MeasurePattern` job under
//! `JobKey::Pattern`. Their answers arrive on the page thread and are filed into the book
//! here; an answer of an older run (another design opened, another run started, another
//! material or Baseline) is dropped unread.
//!
//! The timer [`tick`] ends a preview when the design epoch or generation moves, or when the
//! History tab or its Trials segment leaves the screen, and puts the real design back on the
//! stone.
//!
//! A trial recorded before the Baseline strip scored its design has no figures yet: the timer
//! files them when the strip delivers them for that design generation
//! ([`TrialBook::fill_pending`]).
//!
//! # Clock
//!
//! Time is the page's: `performance.now()` measured from the store's start (`started_ms`),
//! never a system clock. A repeating Slint timer of [`TICK`] runs [`tick`], started by
//! [`wire`].
//!
//! # Threads
//!
//! Everything runs on the page's one thread. The state is one [`Store`] in a
//! `thread_local!`; its borrow is never held across a borrow of [`Ctx`]'s app state, nor
//! across a call into Slint that could call back here: the tick reads what it needs from the
//! app first, releases it, then borrows the store.

pub(super) mod actions;
mod present;
mod preview;

pub use actions::settle_note;

use self::present::PreviewStatus;
use crate::{
    AppModel, AppWindow, BaselineModel, InspectorModel,
    app::{
        Ctx,
        state::{DesignState, WebApp},
    },
    editor::{baseline, edit::with_app, history::HISTORY_TAB},
    views,
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{CrystalOrientation, Design, MaterialSelection, StoneRenderEffects};
use pleochroma_editor::{
    guide::HistoryView,
    trials::{
        self, HeldTrial, PatternStamp, PreviewMark, StripState, TrialBook, TrialOrigin,
        TrialPattern, TrialsView, ViewInputs, revisions_of, scored_key,
    },
};
use pleochroma_web_core::{
    document_material::material_data, jobs::JobKey, typed_draft::TypedDraft,
    views_state::view_mode_for_tab,
};
use slint::{ComponentHandle, Timer, TimerMode};
use std::{cell::RefCell, time::Duration};

/// How often the timer looks at the history, the strip's figures and the list.
const TICK: Duration = Duration::from_millis(250);

thread_local! {
    /// The page's trials; see the module doc comment for why it is a `thread_local!`.
    static STORE: RefCell<Store> = RefCell::new(Store::new());
    /// Calls [`tick`] every [`TICK`].
    static TIMER: RefCell<Timer> = RefCell::new(Timer::default());
}

/// What the page's Trials view knows.
pub struct Store {
    pub book: TrialBook,
    /// The note typed for a trial and not kept yet.
    note_draft: TypedDraft<u32>,
    /// Set while the stone shows the selected trial, or is about to once its solve answers.
    preview: Option<PreviewMark>,
    /// The trial whose preview solve is out.
    preview_job: Option<u32>,
    /// Identifies the preview click in force: every end of a preview starts a new number, and
    /// an answer of an older one is dropped.
    preview_attempt: u64,
    /// The re-score jobs still being scored.
    rescore_left: usize,
    /// Identifies the re-score run the jobs in flight belong to: a new run or another design
    /// starts a new number, and an answer of an older run is dropped.
    rescore_run: u64,
    /// The running "Measure the Pattern" and what it was started against.
    pattern: Option<(u32, PatternStamp)>,
    /// Identifies the pattern measurement in flight: a new measurement, the deleted trial or
    /// another design starts a new number, and an answer of an older run is dropped.
    pattern_run: u64,
    design_open: bool,
    last_view: Option<TrialsView>,
    /// `performance.now()` when the store was created; the page clock starts here.
    started_ms: f64,
}

impl Store {
    fn new() -> Self {
        Self {
            book: TrialBook::new(),
            note_draft: TypedDraft::default(),
            preview: None,
            preview_job: None,
            preview_attempt: 0,
            rescore_left: 0,
            rescore_run: 0,
            pattern: None,
            pattern_run: 0,
            design_open: false,
            last_view: None,
            started_ms: crate::render::now_ms(),
        }
    }

    /// Ends the preview, shown or still being solved, and stops its solve. The stone is the
    /// caller's to put back.
    fn end_preview(&mut self) {
        self.preview = None;
        self.preview_attempt = self.preview_attempt.wrapping_add(1);
        if let Some(number) = self.preview_job.take() {
            crate::figures::cancel(JobKey::TrialPreview(number));
        }
    }
}

/// Runs `action` on the page's [`Store`]; `None` when it is in use (which cannot happen on one
/// thread unless a callback of ours pumped the event loop).
pub fn with_store<R>(action: impl FnOnce(&mut Store) -> R) -> Option<R> {
    STORE.with(|cell| {
        cell.try_borrow_mut()
            .ok()
            .map(|mut store| action(&mut store))
    })
}

/// Whether a trial can be recorded now. An action that changes the design only along with its
/// trial asks this before it changes anything.
#[must_use]
pub fn can_record() -> bool {
    with_store(|_| ()).is_some()
}

/// Milliseconds since the page clock was at `started`, on the page's clock.
fn elapsed_ms(started: f64) -> u64 {
    let elapsed = (crate::render::now_ms() - started).max(0.0);
    if elapsed.is_finite() {
        u64::try_from(Duration::from_secs_f64(elapsed / 1000.0).as_millis()).unwrap_or(u64::MAX)
    } else {
        u64::MAX
    }
}

/// The editor as one look at it found it.
struct Snap {
    /// The design epoch (another one is another design).
    epoch: u64,
    /// The design generation, `None` without a design.
    generation: Option<u64>,
    /// Whether a design is open.
    has_design: bool,
    /// The trial key of the design now; empty without a design.
    key: String,
    /// The history's `(revision, undone)` pairs.
    revisions: Vec<(u64, bool)>,
}

/// The editor now, read in one short borrow of the app state.
fn snap_of(ctx: &Ctx) -> Snap {
    with_app(ctx, |app| {
        let epoch = app.design_epoch;
        let Some(state) = app.design.as_ref() else {
            return Snap {
                epoch,
                generation: None,
                has_design: false,
                key: String::new(),
                revisions: Vec::new(),
            };
        };
        Snap {
            epoch,
            generation: Some(state.session.current_generation()),
            has_design: true,
            key: key_of_design(app, state),
            revisions: revisions_of(&state.session),
        }
    })
}

/// What a trial key reads of the custom material a design names, besides its selection and
/// effects: its stored default Crystal Axis and its optics stamp. Every browser trial key and
/// the Baseline figures' keys (`editor::baseline::figures`) are built through this.
#[derive(Default)]
pub(in crate::editor) struct MaterialFacts {
    default_axis: Option<CrystalOrientation>,
    optics: Option<String>,
}

impl MaterialFacts {
    /// The facts of the material `name` of the open document `state`, from the data in use:
    /// the file's carried material or the library's record.
    pub(in crate::editor) fn of(app: &WebApp, state: &DesignState, name: Option<&str>) -> Self {
        let data = material_data(name, state.embedded_named(name), &app.custom_records);
        Self {
            default_axis: data.default_orientation(),
            optics: data.optics_stamp(),
        }
    }

    /// The key of figures scored in `material` with `effects`; `legacy_ri` is the schedule's
    /// index, what a design that names no material is scored at.
    pub(in crate::editor) fn key(
        &self,
        material: &MaterialSelection,
        effects: &StoneRenderEffects,
        legacy_ri: f64,
    ) -> String {
        scored_key(
            material,
            effects,
            legacy_ri,
            self.default_axis,
            self.optics.as_deref(),
        )
    }

    /// [`Self::key`] of `design`'s own material, effects and index.
    pub(in crate::editor) fn design_key(&self, design: &Design) -> String {
        self.key(
            &design.material,
            &design.render_effects,
            design.meta.refractive_index,
        )
    }
}

/// The trial key of the design now.
fn key_of_design(app: &WebApp, state: &DesignState) -> String {
    let design = &state.session.design;
    MaterialFacts::of(app, state, design.material.name.as_deref()).design_key(design)
}

/// The design the open document holds now, as a trial of `origin` that has no number yet;
/// `None` without a design or for an empty one. Its key is its material, its effects and its
/// custom material's stored default Crystal Axis ([`key_of_design`]'s rule).
#[must_use]
pub fn hold(ctx: &Ctx, origin: TrialOrigin, label: Option<String>) -> Option<HeldTrial> {
    // The strip's figures are taken over only under the material the design has now.
    baseline::refresh_optics(ctx);
    with_app(ctx, |app| {
        let epoch = app.design_epoch;
        let state = app.design.as_ref()?;
        let design = &state.session.design;
        if design.tiers.is_empty() && design.concave_tiers.is_empty() {
            return None;
        }
        let generation = state.session.current_generation();
        let strip = StripState {
            figures: baseline::design_figures(generation),
            solved: baseline::solved_masts(generation),
        };
        Some(trials::hold_now(
            design,
            epoch,
            generation,
            strip,
            &|_| key_of_design(app, state),
            origin,
            label,
        ))
    })
}

/// Another design of the open document (the one before a Retarget apply) as a trial of
/// `origin` that has no number yet; `None` without an open design. Its figures are not known:
/// "Re-score Trials" scores them.
#[must_use]
pub fn hold_design(
    ctx: &Ctx,
    design: Design,
    solved: Option<Vec<SolvedTier>>,
    origin: TrialOrigin,
    label: Option<String>,
) -> Option<HeldTrial> {
    with_app(ctx, |app| {
        let epoch = app.design_epoch;
        let state = app.design.as_ref()?;
        Some(trials::hold_other(
            design,
            solved,
            epoch,
            &|design| {
                MaterialFacts::of(app, state, design.material.name.as_deref()).design_key(design)
            },
            origin,
            label,
        ))
    })
}

/// Records `held` as a trial and shows the list; the trial's number.
#[must_use]
pub fn record_held(ctx: &Ctx, held: HeldTrial) -> Option<u32> {
    let baseline_design = baseline::current().map(|(_, snapshot)| snapshot.design);
    let number = with_store(|store| store.book.push(held, baseline_design.as_ref()))?;
    let snap = snap_of(ctx);
    refresh(ctx, &snap);
    Some(number)
}

/// Records the design the open document holds now as a trial of `origin`; `label` replaces
/// the automatic one from the tier diff.
#[must_use]
pub fn record_trial(ctx: &Ctx, origin: TrialOrigin, label: Option<String>) -> Option<u32> {
    let held = hold(ctx, origin, label)?;
    record_held(ctx, held)
}

/// Records the design the open document holds now, after a change that was applied to it (Use
/// This Angle, Use These Angles), as a trial of `origin`.
pub fn record_after_apply(ctx: &Ctx, origin: TrialOrigin) {
    let _ = record_trial(ctx, origin, None);
    own_edit_recorded(ctx);
}

/// The newest edit of the open design was made by a hook that records its own trials:
/// "Record Every Change" does not record it again.
pub fn own_edit_recorded(ctx: &Ctx) {
    let snap = snap_of(ctx);
    let _ = with_store(|store| {
        store
            .book
            .own_edit_recorded(snap.epoch, &snap.revisions);
    });
}

/// Stores the pattern figures of trial `number`: the Paths run's figures of the path and of the
/// run's base design (`TrialPattern::Run`). A trial that is no longer in the list is ignored.
pub fn set_pattern(number: u32, pattern: TrialPattern) {
    let _ = with_store(|store| store.book.set_pattern(number, pattern));
}

/// Records another design of the open document as a trial of `origin` (the design before a
/// Retarget apply). Its figures are not known: "Re-score Trials" scores them.
#[must_use]
pub fn record_design(
    ctx: &Ctx,
    design: Design,
    solved: Option<Vec<SolvedTier>>,
    origin: TrialOrigin,
    label: Option<String>,
) -> Option<u32> {
    let held = hold_design(ctx, design, solved, origin, label)?;
    record_held(ctx, held)
}

/// Empties the list: another design opened (`WebApp::replace_design`). The preview, any
/// re-score and any pattern measurement belong to the design before and are dropped too, and
/// the figures jobs still out for them are stopped.
pub fn clear() {
    let _ = with_store(|store| {
        if store.rescore_left > 0 {
            for trial in store.book.list.iter() {
                crate::figures::cancel(JobKey::Rescore(trial.number));
            }
        }
        if store.pattern.is_some() {
            crate::figures::cancel(JobKey::Pattern);
        }
        store.book.clear_for_new_design();
        store.note_draft.discard();
        store.end_preview();
        store.rescore_left = 0;
        store.rescore_run = store.rescore_run.wrapping_add(1);
        store.pattern = None;
        store.pattern_run = store.pattern_run.wrapping_add(1);
    });
}

/// Wires the Trials model and starts the timer that watches the history, files the strip's
/// figures and pushes the view.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    present::push_static(ui);
    let ctx = ctx.clone();
    TIMER.with(|timer| {
        if let Ok(timer) = timer.try_borrow_mut() {
            timer.start(TimerMode::Repeated, TICK, move || tick(&ctx));
        }
    });
}

/// The timer's callback: files the strip's figures, checks the preview, records a committed
/// edit while "Record Every Change" is on, and pushes the view when it changed.
fn tick(ctx: &Ctx) {
    let Some(now_ms) = with_store(|store| elapsed_ms(store.started_ms)) else {
        return;
    };
    let snap = snap_of(ctx);
    let showing = trials_showing(ctx);
    baseline::refresh_optics(ctx);
    let (wants_edit, end_preview) = with_store(|store| {
        store
            .book
            .fill_pending(snap.generation, &baseline::design_figures);
        let end_preview = store.book.end_stale_preview(
            &mut store.preview,
            Some((snap.epoch, snap.generation)),
            showing,
        );
        let wants_edit =
            store
                .book
                .wants_edit_trial(snap.epoch, &snap.revisions, snap.has_design, now_ms);
        (wants_edit, end_preview)
    })
    .unwrap_or((false, false));
    if end_preview {
        // The Trials view left the screen (not an edit, whose own replan already put the real
        // design back): the real design returns to the stone.
        views::end_candidate(ctx);
    }
    if wants_edit && let Some(held) = hold(ctx, TrialOrigin::Manual, None) {
        let _ = record_held(ctx, held);
    }
    refresh(ctx, &snap);
}

/// Whether the Trials view is on screen: the History tab is selected, not collapsed, and
/// showing its Trials segment.
fn trials_showing(ctx: &Ctx) -> bool {
    ctx.ui.upgrade().is_some_and(|ui| {
        let inspector = ui.global::<InspectorModel>();
        inspector.get_tab() == HISTORY_TAB
            && !inspector.get_collapsed()
            && inspector.get_history_view() == HistoryView::Trials.index()
    })
}

/// What the stone shows of the selected trial now.
fn preview_status(ui: &AppWindow) -> PreviewStatus {
    let tab = ui.global::<AppModel>().get_view_tab();
    with_store(|store| {
        if store.preview.is_none() {
            PreviewStatus::Off
        } else if store.preview_job.is_some() {
            PreviewStatus::Solving
        } else if view_mode_for_tab(tab).is_some() {
            PreviewStatus::Shown
        } else {
            PreviewStatus::OtherView
        }
    })
    .unwrap_or(PreviewStatus::Off)
}

/// Works out what the view shows now and pushes what changed into `TrialsModel`.
fn refresh(ctx: &Ctx, snap: &Snap) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    baseline::refresh_optics(ctx);
    let baseline_epoch = baseline::marker().0;
    let label = {
        let strip = ui.global::<BaselineModel>();
        if strip.get_has_baseline() {
            strip.get_label().to_string()
        } else {
            String::new()
        }
    };
    let changed = with_store(|store| {
        store.book.current_key.clone_from(&snap.key);
        store.design_open = snap.has_design;
        let key = store.book.current_key.clone();
        let baseline_metrics = trials::comparable_baseline(baseline::baseline_figures(), &key);
        let view = store.book.view(ViewInputs {
            current_key: &key,
            design_open: store.design_open,
            baseline_label: &label,
            baseline_metrics: baseline_metrics.as_ref(),
            stamp_now: store.book.current_stamp(baseline_epoch),
            rescoring: store.rescore_left > 0,
            pattern_measuring: store.pattern.is_some(),
        });
        if store.last_view.as_ref() == Some(&view) {
            None
        } else {
            let last = store.last_view.replace(view.clone());
            Some((view, last))
        }
    });
    if let Some((view, last)) = changed.flatten() {
        present::push(&ui, &view, last.as_ref());
    }
    // Every time: a solve that answers and a changed view tab change nothing in the view.
    present::push_preview(&ui, preview_status(&ui));
    // Every time: a refused note changes nothing in the view.
    let note = with_store(|store| {
        store.book.selected.map_or_default(|number| {
            let stored = store
                .book
                .list
                .get(number)
                .map_or("", |trial| trial.note.as_str());
            let text = store.note_draft.text_for(&number).unwrap_or(stored);
            (
                text.to_owned(),
                store.note_draft.problem_for(&number).to_owned(),
            )
        })
    });
    if let Some((text, problem)) = note {
        present::push_note(&ui, &text, &problem);
    }
}
