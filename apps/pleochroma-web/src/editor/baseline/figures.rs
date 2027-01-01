//! The Baseline's figures on the page: the `BaselineBook`'s rules driving the figures Worker.
//!
//! A repeating Slint timer of [`TICK_MS`] calls [`tick`]. Each tick
//!
//! 1. tells the book the page's Baseline store marker ([`BaselineBook::sync_baseline`]);
//! 2. tells it the design generation and whether a solve runs ([`BaselineBook::tick`]);
//! 3. takes the next scoring job ([`BaselineBook::next_job`]) and submits it as
//!    `SolveRequest::ScoreDesign` on the figures Worker through `crate::figures::submit`,
//!    under `JobKey::Card(side)` and with the design's material, its solved masts when known
//!    and whether tilt is measured; the Worker's answer is filed with
//!    [`BaselineBook::file_parts`];
//! 4. works out the view ([`BaselineBook::view`]) and pushes it into `BaselineModel` when it
//!    changed, together with the figures card built from its cells
//!    ([`push_card`]).
//!
//! [`solved`] feeds the book the masts of every solve the page finishes
//! (`app::solve::finish`), stamped with the page clock (`performance.now()`).
//!
//! [`refresh_optics`] hands the book the resolved material before a job is asked for, before
//! an answer is filed and before figures are read, so no figures of another material are
//! kept. When the book says the fed masts fill an awaiting Baseline they are stored in the
//! Baseline store, and when it says a tilt measurement of an older design must stop its job
//! is cancelled.
//!
//! Every page time here is [`now_ms`]; the module never reads a system clock and the page
//! never holds a `RefCell` borrow across a submission.

use std::{cell::RefCell, sync::Arc, time::Duration};

use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{Design, StoneRenderEffects};
use pleochroma_editor::{
    baseline_view::{
        BaselineBook, CellView, Origin, ScoreJob, ScoredPart, Side, View, baseline_subject,
        book::TICK_MS,
        present::{CardRow, card_of},
    },
    live_deltas::DeltaFigure,
    material_lookup::design_stone_material,
    metric_deltas::{display_tilt_window_caption, display_tilt_window_plain},
    rating::{FigureReadout, LightBlock, LightView},
    sweep::RowMetrics,
};
use pleochroma_web_core::{
    jobs::JobKey,
    solve::{
        MaterialSelectionData, RowMetricsData, ScoreAnswer, ScoreParams, SolveRequest,
        SolveResponse, SolvedTierData, TiltAxisData,
    },
};
use slint::{ComponentHandle, ModelRc, Timer, TimerMode, VecModel};

use crate::{
    AppWindow, BaselineCell, BaselineFigure, BaselineModel, PleoFigure, PleoLight, PleoLightCell,
    PleoLightKey, PleoLightState,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    editor::trials::MaterialFacts,
};

/// The Tilt Average Range, in degrees: the browser offers one range, 90 degrees, so the tilt
/// cells average the kept profiles over every tilt.
const TILT_WINDOW_DEG: u8 = 90;

/// Pushes the Tilt Average Range words into `BaselineModel`: the caption ("to ±90°") and the
/// plain words ("to 90°") of the one range the browser offers.
pub(super) fn push_tilt_words(ui: &AppWindow) {
    let model = ui.global::<BaselineModel>();
    model.set_tilt_range(display_tilt_window_caption(TILT_WINDOW_DEG).into());
    model.set_tilt_range_plain(display_tilt_window_plain(TILT_WINDOW_DEG).into());
}

/// What the figures timer remembers between ticks.
#[derive(Default)]
struct Runtime {
    book: BaselineBook,
    /// The view pushed into `BaselineModel` last.
    last_view: Option<View>,
    /// The submission number and job handed to the figures Worker and not answered yet.
    in_flight: Option<(u64, ScoreJob)>,
    /// Counts the submissions, so a late answer of an older job is told apart from the job
    /// in flight.
    next_submission: u64,
    /// Calls [`tick`] every `TICK_MS`.
    timer: Timer,
}

impl Runtime {
    /// Forgets the job in flight, whose answer is not wanted any more; the side to cancel with
    /// [`cancel_card`] once the runtime is no longer borrowed.
    fn stop_job(&mut self) -> Option<Side> {
        self.in_flight.take().map(|(_, job)| job.side)
    }
}

/// Cancels the figures Worker's job of `side`, if there is one to cancel.
fn cancel_card(side: Option<Side>) {
    if let Some(side) = side {
        crate::figures::cancel(JobKey::Card(side));
    }
}

thread_local! {
    static RUNTIME: RefCell<Runtime> = RefCell::new(Runtime::default());
}

/// Milliseconds since the page's time origin (`performance.now()`); zero if missing.
fn now_ms() -> u64 {
    u64::try_from(crate::platform::monotonic().as_millis()).unwrap_or(u64::MAX)
}

/// Starts the timer that scores the design against the Baseline; call once from the editor
/// wiring.
pub(super) fn wire(ctx: &Ctx) {
    let c = ctx.clone();
    RUNTIME.with(|rt| {
        if let Ok(rt) = rt.try_borrow_mut() {
            rt.timer.start(
                TimerMode::Repeated,
                Duration::from_millis(TICK_MS),
                move || {
                    tick(&c);
                },
            );
        }
    });
}

/// Tells the book that the Baseline store installed Baseline `epoch` with `origin`, awaiting
/// its masts from generation `awaiting` when that is `Some`, for `design`. A job that scores the
/// Baseline before it is cancelled.
pub(super) fn installed(epoch: u64, origin: Origin, awaiting: Option<u64>, design: &Design) {
    let now = now_ms();
    let stopped = RUNTIME.with(|rt| {
        let mut rt = rt.try_borrow_mut().ok()?;
        rt.book
            .baseline_installed(epoch, origin, awaiting, design, now)
            .then(|| rt.stop_job())
            .flatten()
    });
    cancel_card(stopped);
}

/// A step that only changed a finish keeps the solve, so no solve lands to tell the figures of
/// the design as it is now: tells them here. Does nothing while the design is not solved. Call
/// with no borrow of the state held.
pub fn solve_kept(ctx: &Ctx) {
    let kept = {
        let app = ctx.state.borrow();
        app.design
            .as_ref()
            .zip(app.current_solved())
            .map(|(state, tiers)| {
                (
                    state.session.design.clone(),
                    tiers.to_vec(),
                    state.session.current_generation(),
                )
            })
    };
    if let Some((design, tiers, generation)) = kept {
        solved(&design, &tiers, generation);
    }
}

/// Feeds the book the masts of a solve of `design` at `generation`, arriving at the page
/// clock.
///
/// When the book says the masts fill an awaiting Baseline they are stored in the Baseline
/// store; when it says a tilt measurement of an older design must stop, that job is
/// cancelled.
pub fn solved(design: &Design, solved: &[SolvedTier], generation: u64) {
    let now = now_ms();
    let mut fill = false;
    let mut cancel = None;
    let shared = Arc::new(design.clone());
    RUNTIME.with(|rt| {
        let Ok(mut rt) = rt.try_borrow_mut() else {
            return;
        };
        let outcome = rt.book.feed(&shared, solved, generation, now);
        fill = outcome.fill_baseline_masts;
        if outcome.cancel_tilt {
            cancel = rt.stop_job();
        }
    });
    if fill {
        let (epoch, present) = super::marker();
        if present {
            super::fill_masts(epoch, solved);
        }
    }
    cancel_card(cancel);
}

/// "Measure Tilt" (or "Stop Measuring"): asks for the tilt profiles of both sides, or stops
/// the measurement in flight by cancelling its job.
pub fn toggle_tilt(_ctx: &Ctx) {
    let mut cancel = None;
    RUNTIME.with(|rt| {
        let Ok(mut rt) = rt.try_borrow_mut() else {
            return;
        };
        let running = rt.in_flight.is_some_and(|(_, job)| job.tilt);
        if rt.book.toggle_tilt(running) {
            cancel = rt.stop_job();
        }
    });
    cancel_card(cancel);
}

/// The Baseline's figures and the whole comparison key they were scored under (material,
/// optics, the Baseline's effects and axis); `None` while the Baseline is not scored yet.
/// The figures are `None` for a Baseline that gives no stone.
#[must_use]
pub fn baseline_figures() -> Option<(String, Option<RowMetrics>)> {
    RUNTIME.with(|rt| {
        rt.try_borrow()
            .ok()
            .and_then(|rt| rt.book.baseline_figures())
    })
}

/// The figures of the design as it is at `generation` and the whole comparison key they were
/// scored under (the trial key of the design); `None` when the book has not scored that
/// generation yet.
#[must_use]
pub fn design_figures(generation: u64) -> Option<(String, Option<RowMetrics>)> {
    RUNTIME.with(|rt| {
        rt.try_borrow()
            .ok()
            .and_then(|rt| rt.book.design_figures(generation))
    })
}

/// The masts the last solve produced for the design at `generation`; `None` for another
/// generation.
#[must_use]
pub fn solved_masts(generation: u64) -> Option<Vec<SolvedTier>> {
    RUNTIME.with(|rt| {
        rt.try_borrow()
            .ok()
            .and_then(|rt| rt.book.solved_masts(generation))
    })
}

/// One tick: sync the book with the page state, submit the next scoring job, and push the
/// view when it changed.
fn tick(ctx: &Ctx) {
    let now = now_ms();
    let (epoch, present) = super::marker();
    let generation = ctx.state.borrow().generation().unwrap_or(0);
    let solving = crate::app::solve::is_solving(ctx);
    // A custom material edited in place keeps its name: the book has to hear of it to score
    // both sides again.
    refresh_optics(ctx);
    let (stopped, refused, job) = RUNTIME.with(|rt| {
        let Ok(mut rt) = rt.try_borrow_mut() else {
            return (None, None, None);
        };
        let stopped = rt
            .book
            .sync_baseline(epoch, present, now)
            .then(|| rt.stop_job())
            .flatten();
        let refused = rt.book.tick(now, generation, solving);
        (stopped, refused, next_job(&mut rt.book, now))
    });
    cancel_card(stopped);
    // The card may be out of sight (another view or tab, a folded card).
    if let Some(why) = refused {
        show_message(ctx, MessageKind::Info, &why);
    }
    if let Some(job) = job {
        submit(ctx, job);
    }
    push_view(ctx, now, present);
}

/// The job to run now. A material that does not resolve scores nothing, as on the desktop: the
/// job is taken back, and the book's view says why.
fn next_job(book: &mut BaselineBook, now: u64) -> Option<ScoreJob> {
    let job = book.next_job(now)?;
    if matches!(book.material(), Some(Err(_))) {
        book.abandon_job(job);
        return None;
    }
    Some(job)
}

/// Tells the book what the design fed last is traced with now, and cancels the job that a
/// change of the material makes obsolete. Does nothing before a design was fed.
pub fn refresh_optics(ctx: &Ctx) {
    let cancel = RUNTIME.with(|rt| {
        rt.try_borrow_mut()
            .ok()
            .and_then(|mut rt| sync_optics(ctx, &mut rt))
    });
    cancel_card(cancel);
}

/// The book's side of [`refresh_optics`]: the whole key of the material without effects,
/// with the stamp and default axis of a custom material (the desktop strip's
/// `keys::optics_of`), and the material as the figures Worker resolves it. Answers the side of
/// the job to cancel.
fn sync_optics(ctx: &Ctx, rt: &mut Runtime) -> Option<Side> {
    let design = rt.book.fed_design()?;
    let app = ctx.state.try_borrow().ok()?;
    let state = app.design.as_ref()?;
    let facts = MaterialFacts::of(&app, state, design.material.name.as_deref());
    let optics = facts.key(
        &design.material,
        &StoneRenderEffects::default(),
        design.meta.refractive_index,
    );
    let material = design_stone_material(design, &app.custom_materials);
    drop(app);
    rt.book.set_library_optics(optics);
    if !rt.book.set_material(material) {
        return None;
    }
    rt.stop_job()
}

/// The design and its masts (when known) to score for `job`'s side; `None` when that design
/// is gone (the Baseline was cleared or the design generation moved on).
fn side_inputs(ctx: &Ctx, job: ScoreJob) -> Option<(Design, Option<Vec<SolvedTier>>)> {
    match job.side {
        Side::Baseline => {
            let (_, snapshot) = super::current()?;
            // Scored under the material of the design now, as the desktop does: a delta never
            // comes from two materials.
            let design = RUNTIME.with(|rt| {
                rt.try_borrow().ok().and_then(|rt| {
                    rt.book
                        .fed_design()
                        .map(|now| baseline_subject(&snapshot.design, now))
                })
            })?;
            Some((design, snapshot.solved))
        }
        Side::Design => {
            let design = {
                let app = ctx.state.borrow();
                let state = app.design.as_ref()?;
                if state.session.current_generation() != job.generation {
                    return None;
                }
                state.session.design.clone()
            };
            let solved = super::solved_masts(job.generation);
            Some((design, solved))
        }
    }
}

/// Submits the scoring job `job` for its side on the figures Worker; its answer is filed in
/// the book when it arrives.
fn submit(ctx: &Ctx, job: ScoreJob) {
    let Some((design, solved)) = side_inputs(ctx, job) else {
        file_nothing(job);
        return;
    };
    let (custom_materials, facts) = {
        let app = ctx.state.borrow();
        let facts = app
            .design
            .as_ref()
            .map_or_else(MaterialFacts::default, |state| {
                MaterialFacts::of(&app, state, design.material.name.as_deref())
            });
        (app.custom_materials.clone(), facts)
    };
    // The key names the orientation the stone renders with (the design's own Crystal Axis,
    // else the custom material's stored default) and its optics: the rule every trial key
    // follows.
    let key = facts.design_key(&design);
    let params = ScoreParams {
        material: MaterialSelectionData::from(&design.material),
        solved: solved.map(|tiers| tiers.iter().map(SolvedTierData::from).collect()),
        tilt: job.tilt,
    };
    let request = SolveRequest::ScoreDesign {
        params,
        custom_materials,
    };
    let submission = RUNTIME.with(|rt| {
        let Ok(mut rt) = rt.try_borrow_mut() else {
            return None;
        };
        rt.next_submission = rt.next_submission.saturating_add(1);
        rt.in_flight = Some((rt.next_submission, job));
        Some(rt.next_submission)
    });
    let Some(submission) = submission else {
        file_nothing(job);
        return;
    };
    crate::figures::submit(
        ctx,
        JobKey::Card(job.side),
        &design,
        request,
        Box::new(move |ctx: &Ctx, response: SolveResponse| {
            refresh_optics(ctx);
            answer(submission, job, key, response);
        }),
    );
}

/// Files the answer of submission `submission` to `job`, under `key`: the figures of
/// `DesignScored`, nothing for a cancelled (or superseded) job, and a failure for anything
/// else. An answer of a job that is no longer the one in flight is ignored.
fn answer(submission: u64, job: ScoreJob, key: String, response: SolveResponse) {
    let answered = response.into_score_answer();
    RUNTIME.with(|rt| {
        let Ok(mut rt) = rt.try_borrow_mut() else {
            return;
        };
        if rt.in_flight != Some((submission, job)) {
            return;
        }
        rt.in_flight = None;
        match answered {
            ScoreAnswer::Scored(scored) => {
                let part = ScoredPart {
                    key,
                    metrics: scored.metrics.as_ref().map(RowMetricsData::to_editor),
                    tilt_profiles: scored
                        .profiles
                        .and_then(|axes| axes.iter().map(TiltAxisData::to_profile).collect()),
                };
                rt.book.file_parts(job, Some(part));
            }
            ScoreAnswer::Stopped => rt.book.file_parts(job, None),
            ScoreAnswer::Failed => rt.book.fail_job(job, now_ms()),
        }
    });
}

/// Files `job` as a job that scored nothing: the design it was for is gone.
fn file_nothing(job: ScoreJob) {
    RUNTIME.with(|rt| {
        if let Ok(mut rt) = rt.try_borrow_mut() {
            rt.book.file_parts(job, None);
        }
    });
}

/// Works out the view and pushes it into `BaselineModel` when it differs from the last push.
fn push_view(ctx: &Ctx, now: u64, present: bool) {
    let origin = super::held_origin();
    let changed = RUNTIME.with(|rt| {
        let Ok(mut rt) = rt.try_borrow_mut() else {
            return None;
        };
        let view = rt.book.view(now, present, origin.label(), TILT_WINDOW_DEG);
        if rt.last_view.as_ref() == Some(&view) {
            None
        } else {
            rt.last_view = Some(view.clone());
            Some(view)
        }
    });
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if let Some(view) = changed {
        let model = ui.global::<BaselineModel>();
        model.set_has_baseline(view.has_baseline);
        model.set_label(view.label.as_str().into());
        model.set_cells(ModelRc::new(VecModel::from(
            view.cells.iter().map(cell_of).collect::<Vec<_>>(),
        )));
        push_card(&model, &view.cells, &view.readout.copy_light_line);
        push_readout(&model, &view.readout);
        model.set_stale(view.status.stale);
        model.set_busy(view.status.busy);
        model.set_measuring_tilt(view.status.measuring_tilt);
        model.set_note(view.note.as_str().into());
        model.set_note_names_baseline(view.note_names_baseline);
    }
}

/// Puts the figures card built from `cells` into `model`: its open and folded rows, the row
/// indexes of the two dividers, whether the tilt averages are there and the copied text. The
/// card is the shared rule (`pleochroma_editor::baseline_view::card_of`), built from the typed
/// figure ids of the cells.
fn push_card(model: &BaselineModel<'_>, cells: &[CellView], light_line: &str) {
    let card = card_of(cells, light_line);
    model.set_card_subtitle(card.subtitle.as_str().into());
    model.set_card_open(kit_rows(&card.open));
    model.set_card_folded(kit_rows(&card.folded));
    model.set_card_divider_a(card.divider_a);
    model.set_card_divider_b(card.divider_b);
    model.set_card_has_tilt(card.has_tilt);
    model.set_card_compared(card.compared);
    model.set_card_copy(card.copy_text.as_str().into());
}

/// Puts what the figures card says beside its rows into `model`: the head's part of the dark
/// face and the block "Where the light goes", both as the shared rule wrote them.
fn push_readout(model: &BaselineModel<'_>, readout: &FigureReadout) {
    model.set_card_extinction_note(readout.extinction_note.as_str().into());
    model.set_card_light(pleo_light(&readout.light));
}

/// `block` as the kit's `PleoLightBudget` takes it.
fn pleo_light(block: &LightBlock) -> PleoLight {
    let (state, shares, keys, line) = match &block.view {
        LightView::Unavailable => (PleoLightState::Unavailable, Vec::new(), Vec::new(), ""),
        LightView::Budget { shares, keys } => {
            let keys = keys
                .iter()
                .map(|key| PleoLightKey {
                    kind: i32::from(key.share),
                    name: key.name.into(),
                    value: key.value.as_str().into(),
                })
                .collect();
            (PleoLightState::Budget, shares.to_vec(), keys, "")
        }
        LightView::Line(line) => (PleoLightState::Line, Vec::new(), Vec::new(), line.as_str()),
    };
    let ladder: Vec<PleoLightCell> = block
        .ladder
        .iter()
        .map(|cell| PleoLightCell {
            top: cell.top.into(),
            bottom: cell.bottom.into(),
            value: cell.value.as_str().into(),
            marked: cell.marked,
        })
        .collect();
    PleoLight {
        state,
        shares: ModelRc::new(VecModel::from(shares)),
        keys: ModelRc::new(VecModel::from(keys)),
        line: line.into(),
        ladder: ModelRc::new(VecModel::from(ladder)),
    }
}

/// The rows of the figures card as the kit's figure struct. `ink` only colors the bars, which
/// the card never shows, so it stays at its default.
fn kit_rows(rows: &[CardRow]) -> ModelRc<PleoFigure> {
    let rows: Vec<PleoFigure> = rows
        .iter()
        .map(|row| PleoFigure {
            name: row.name.as_str().into(),
            value: row.value.as_str().into(),
            delta: row.delta.as_str().into(),
            trend: row.trend,
            flag: row.flag,
            ..PleoFigure::default()
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

/// One figure cell as `BaselineCell` takes it.
fn cell_of(cell: &CellView) -> BaselineCell {
    BaselineCell {
        figure: slint_figure(cell.figure),
        short_label: cell.short_label.as_str().into(),
        text: cell.text.as_str().into(),
        tone: cell.tone,
        tooltip: cell.tooltip.as_str().into(),
        name: cell.name.as_str().into(),
        value: cell.value.as_str().into(),
        delta: cell.delta.as_str().into(),
        flag: cell.flag,
    }
}

/// The Baseline model's typed id of `figure`.
const fn slint_figure(figure: DeltaFigure) -> BaselineFigure {
    match figure {
        DeltaFigure::Brilliance => BaselineFigure::Brilliance,
        DeltaFigure::Windowing => BaselineFigure::Windowing,
        DeltaFigure::Extinction => BaselineFigure::Extinction,
        DeltaFigure::Fire => BaselineFigure::Fire,
        DeltaFigure::Scintillation => BaselineFigure::Scintillation,
        DeltaFigure::Yield => BaselineFigure::Yield,
        DeltaFigure::Warnings => BaselineFigure::Warnings,
        DeltaFigure::TiltBrilliance => BaselineFigure::TiltBrilliance,
        DeltaFigure::TiltWindowing => BaselineFigure::TiltWindowing,
        DeltaFigure::TiltExtinction => BaselineFigure::TiltExtinction,
        DeltaFigure::Contrast => BaselineFigure::Contrast,
    }
}
