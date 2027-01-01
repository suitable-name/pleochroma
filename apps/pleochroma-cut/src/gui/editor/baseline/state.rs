//! The desktop's side of the Baseline strip: the window, the clock, the scoring thread and the
//! library's facts. What the strip holds, scores next, dims and says is the shared
//! `pleochroma_editor::baseline_view::BaselineBook`.
//!
//! One [`Hub`] per window, in a window holder (the
//! callbacks that feed it have no handle to anything else). A timer on the UI thread calls
//! [`Hub::tick`] every [`TICK_MS`]. A tick compares what a look depends on and files the
//! running job's figures when it is over. Only when something changed, or a moment has come at
//! which time alone changes something, it looks:
//!
//! 1. it tells the book the Baseline store's marker (a Baseline replaced behind its back, the
//!    guide's reference design, is noticed here);
//! 2. it resolves the material again if it can have changed;
//! 3. it asks the book for the next job, unless another job holds the cores, and starts it on
//!    the worker with a job ticket;
//! 4. it pushes the book's view when it changed.
//!
//! The strip never solves. The masts come from the solves the editor already runs
//! (`baseline::on_solved`).
//!
//! Figures belong to the resolved material the worker traces, not to the selection's name: the
//! hub resolves it before it asks for a job, files one or hands figures out.

#[cfg(test)]
mod hub_tests;
#[cfg(test)]
mod identity_tests;
#[cfg(test)]
mod optics_tests;

use crate::gui::messages::MessageKind;
use super::{
    keys::{optics_of, side_key},
    present,
    worker::{self, Job, Part, Scored},
};
use crate::{
    EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        background::{JobPoll, PolledJob},
        thread_start::refusal_sentence,
        editor::{
            callbacks::{baseline_clone, baseline_marker, fill_baseline_masts, install_baseline},
            material_lookup::design_stone_material,
            state::EditorState,
            trials::Catalogue,
            view::design_label,
        },
        long_jobs::{self, JobSpec, JobTicket},
        preferences::{display_tilt_window_deg, register_tilt_range_sink},
        show_toast,
    },
};
use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::Design;
pub(in crate::gui::editor) use pleochroma_editor::baseline_view::Origin;
use pleochroma_editor::{
    baseline_view::{BaselineBook, ScoreJob, ScoredPart, Side, View, book::TICK_MS},
    long_jobs::LongJob,
    snapshot::{DesignSnapshot, SnapshotOrigin},
    sweep::RowMetrics,
};
use pleochroma_vault::db::sqlite::MaterialsRevision;
use slint::{ComponentHandle, Timer, TimerMode, Weak};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, TryLockError},
    time::{Duration, Instant},
};

crate::gui::window_local::window_local! {
    /// The strip's state for the current window.
    static HUB: Hub, holds: |hub| hub.editor.is_some();
}

/// How long after a refused thread the strip asks for one again.
const RETRY_AFTER: Duration = Duration::from_secs(5);

/// Whether a job may be started at `now`, given when a thread was refused last.
fn may_start(refused_at: Option<Instant>, now: Instant) -> bool {
    refused_at.is_none_or(|at| now.saturating_duration_since(at) >= RETRY_AFTER)
}

/// What the book files for a run that finished: nothing for one that was stopped.
fn scored_part(key: String, scored: Scored) -> Option<ScoredPart> {
    match scored.part {
        Part::Scored(metrics) => Some(ScoredPart {
            key,
            metrics: metrics.map(|figures| *figures),
            tilt_profiles: scored.profiles,
        }),
        Part::Cancelled => None,
    }
}

/// A job in flight, with the key its figures are filed under.
struct Run {
    job: ScoreJob,
    handle: PolledJob<Scored>,
    key: String,
    /// Says that the run is under way, until it is dropped with the run; `None` in a test,
    /// which has no window.
    ticket: Option<JobTicket>,
}

/// What the material told to the book last was resolved from.
struct OpticsSeen {
    /// The book's feed ([`BaselineBook::fed_serial`]).
    fed: u64,
    /// The window's custom materials; held, so that no later list takes its place in memory.
    custom: Arc<Vec<GemMaterial>>,
    /// The library's rows as the catalogue last read them.
    library: Option<MaterialsRevision>,
}

/// Everything outside the hub that a look depends on.
#[derive(Clone, PartialEq)]
struct Outside {
    /// The Baseline store's marker.
    epoch: u64,
    present: bool,
    /// The design's generation.
    generation: u64,
    solving: bool,
    /// Another job holds the cores.
    held_up: bool,
    /// The Tilt Average Range.
    window_deg: u8,
    /// The address of the window's custom materials; `None` while the context is busy.
    custom: Option<usize>,
    /// The library's rows as the catalogue last read them.
    library: Option<MaterialsRevision>,
}

/// The window's custom materials, never waited for: a caller of the figures may hold the
/// context. `None` while it is busy.
fn custom_list(ctx: &Mutex<RenderContext>) -> Option<Arc<Vec<GemMaterial>>> {
    match ctx.try_lock() {
        Ok(context) => Some(Arc::clone(&context.custom_materials)),
        Err(TryLockError::Poisoned(poisoned)) => {
            Some(Arc::clone(&poisoned.into_inner().custom_materials))
        }
        Err(TryLockError::WouldBlock) => None,
    }
}

/// What the window's strip knows.
pub(super) struct Hub {
    ui: Option<Weak<MainWindow>>,
    editor: Option<Rc<RefCell<EditorState>>>,
    render_ctx: Option<Arc<Mutex<RenderContext>>>,
    /// Calls [`tick_now`]; stopped (dropped) with the window.
    timer: Timer,
    /// The instant the book's millisecond clock counts from.
    started: Instant,
    book: BaselineBook,
    run: Option<Run>,
    /// When the system last refused the scoring thread; `None` after a start.
    refused_at: Option<Instant>,
    last_view: Option<View>,
    /// The library's custom materials as this window's keys see them.
    catalogue: Catalogue,
    /// What the material told last was resolved from; `None` before the first time.
    optics_seen: Option<OpticsSeen>,
    /// The render context was busy when the material was to be resolved.
    optics_pending: bool,
    /// The hub was told something since its last look.
    changed: bool,
    /// What the last look saw outside; `None` before the first one.
    outside: Option<Outside>,
    /// The moment, on the book's clock, at which time alone changes something.
    due: Option<u64>,
    /// How many ticks looked.
    #[cfg(test)]
    looks: u32,
    /// How many ticks reached the hub, whether or not they looked.
    #[cfg(test)]
    ticks: u32,
    /// How many times the material was resolved.
    #[cfg(test)]
    materials_resolved: u32,
}

impl Default for Hub {
    fn default() -> Self {
        Self {
            ui: None,
            editor: None,
            render_ctx: None,
            timer: Timer::default(),
            started: Instant::now(),
            book: BaselineBook::new(),
            run: None,
            refused_at: None,
            last_view: None,
            catalogue: Catalogue::default(),
            optics_seen: None,
            optics_pending: false,
            changed: false,
            outside: None,
            due: None,
            #[cfg(test)]
            looks: 0,
            #[cfg(test)]
            ticks: 0,
            #[cfg(test)]
            materials_resolved: 0,
        }
    }
}

impl Hub {
    /// `at` on the book's clock.
    fn ms(&self, at: Instant) -> u64 {
        u64::try_from(at.saturating_duration_since(self.started).as_millis()).unwrap_or(u64::MAX)
    }

    /// Tells the book what the design fed last is traced with now: what the library knows of
    /// its material and the resolved material itself, either of which may have been edited
    /// since the feed. A run under another material is stopped.
    ///
    /// Nothing is worked out while the feed, the window's list of custom materials and the
    /// library's rows are those of the last time. While the context is busy, the material
    /// told last stands and the next tick tries again.
    fn refresh_optics(&mut self) {
        let fed = self.book.fed_serial();
        if fed == 0 {
            return;
        }
        let custom = match self.render_ctx.as_deref() {
            Some(ctx) => {
                let Some(list) = custom_list(ctx) else {
                    self.optics_pending = true;
                    return;
                };
                Some(list)
            }
            None => None,
        };
        self.optics_pending = false;
        let revision = self.catalogue.held_revision();
        if let (Some(seen), Some(custom)) = (&self.optics_seen, &custom)
            && seen.fed == fed
            && Arc::ptr_eq(&seen.custom, custom)
            && seen.library == revision
        {
            return;
        }
        let Some(design) = self.book.fed_design() else {
            return;
        };
        let optics = optics_of(&self.catalogue, design);
        let material = custom
            .as_ref()
            .map(|custom| design_stone_material(design, custom));
        #[cfg(test)]
        {
            self.materials_resolved += u32::from(material.is_some());
        }
        // Read again: working out the optics may have read the library's rows.
        self.optics_seen = custom.map(|custom| OpticsSeen {
            fed,
            custom,
            library: self.catalogue.held_revision(),
        });
        self.book.set_library_optics(optics);
        if let Some(material) = material
            && self.book.set_material(material)
        {
            // Dropping the handle stops the job.
            self.run = None;
        }
    }

    /// A new Baseline was installed (`epoch`).
    fn baseline_installed(
        &mut self,
        epoch: u64,
        origin: Origin,
        awaiting: Option<u64>,
        design: &Design,
        now: Instant,
    ) {
        // Set as Baseline takes the open design's figures over only while they are of the
        // material it has now.
        self.changed = true;
        self.refresh_optics();
        let now_ms = self.ms(now);
        if self
            .book
            .baseline_installed(epoch, origin, awaiting, design, now_ms)
        {
            // Dropping the handle stops the job.
            self.run = None;
        }
    }

    /// Follows the Baseline store: a Baseline replaced by a path that did not come through
    /// [`install_parts`] is installed here; one released with its window is dropped.
    fn sync_baseline(&mut self, epoch: u64, present: bool, now: Instant) {
        if epoch != self.book.baseline_epoch()
            && let Some((held, snapshot)) = baseline_clone()
            && held == epoch
        {
            self.baseline_installed(epoch, Origin::Set, None, &snapshot.design, now);
        }
        let now_ms = self.ms(now);
        if self.book.sync_baseline(epoch, present, now_ms) {
            self.run = None;
        }
    }

    /// The masts of a solve of `design` at `generation`.
    fn feed(&mut self, design: &Arc<Design>, solved: &[SolvedTier], generation: u64, now: Instant) {
        self.changed = true;
        let now_ms = self.ms(now);
        let outcome = self.book.feed(design, solved, generation, now_ms);
        if outcome.fill_baseline_masts {
            fill_baseline_masts(self.book.baseline_epoch(), solved.to_vec());
        }
        if outcome.cancel_tilt {
            // Dropping the handle stops the job.
            self.run = None;
        }
    }

    /// "Measure Tilt": asks for a tilt measurement, or stops the one that runs.
    fn toggle_tilt(&mut self) {
        self.changed = true;
        let running = self.run.as_ref().is_some_and(|run| run.job.tilt);
        if self.book.toggle_tilt(running) {
            self.run = None;
        }
    }

    /// The book's time rules at `now`, for the design at `generation`; why a tilt
    /// measurement was refused just now.
    fn advance(&mut self, now: Instant, generation: u64, solving: bool) -> Option<String> {
        self.refresh_optics();
        let now_ms = self.ms(now);
        self.book.tick(now_ms, generation, solving)
    }

    /// What the strip shows at `now`.
    fn view(&mut self, now: Instant, present: bool) -> View {
        let now_ms = self.ms(now);
        let origin = self.book.origin().label();
        self.book
            .view(now_ms, present, origin, display_tilt_window_deg())
    }

    /// One look at everything; see the module doc comment.
    fn tick(&mut self, now: Instant) {
        #[cfg(test)]
        {
            self.ticks += 1;
        }
        let Some(ui) = self.ui.as_ref().and_then(Weak::upgrade) else {
            return;
        };
        let Some(editor) = self.editor.clone() else {
            return;
        };
        let Some(outside) = self.outside_of(&ui, &editor) else {
            return;
        };
        self.poll_run(now);
        if !self.needs_look(self.ms(now), &outside) {
            return;
        }
        self.look(&ui, &outside, now);
        // Read again: the look may have read the library's rows.
        self.outside = Some(Outside {
            library: self.catalogue.held_revision(),
            ..outside
        });
        self.changed = false;
        self.due = self.next_due(self.ms(now));
    }

    /// What a look would depend on outside the hub; `None` while the editor state is borrowed.
    fn outside_of(&self, ui: &MainWindow, editor: &RefCell<EditorState>) -> Option<Outside> {
        let generation = editor.try_borrow().ok()?.current_generation();
        let (epoch, present) = baseline_marker();
        Some(Outside {
            epoch,
            present,
            generation,
            solving: ui.global::<EditorModel>().get_solve_running(),
            held_up: long_jobs::refusal(LongJob::BaselineFigures).is_some(),
            window_deg: display_tilt_window_deg(),
            custom: self
                .render_ctx
                .as_deref()
                .and_then(custom_list)
                .map(|list| Arc::as_ptr(&list).addr()),
            library: self.catalogue.held_revision(),
        })
    }

    /// Whether the tick at `now_ms` has anything to do beyond the running job.
    fn needs_look(&self, now_ms: u64, outside: &Outside) -> bool {
        self.changed
            || self.optics_pending
            || self.outside.as_ref() != Some(outside)
            || self.due.is_some_and(|due| now_ms >= due)
    }

    /// The next moment after `now_ms` at which the passing of time alone calls for a look.
    fn next_due(&self, now_ms: u64) -> Option<u64> {
        // One millisecond on, so that the clock's rounding does not fall short of the wait.
        let retry = self
            .refused_at
            .map(|at| self.ms(at + RETRY_AFTER).saturating_add(1))
            .filter(|&at| at > now_ms);
        [self.book.next_due_ms(now_ms), retry]
            .into_iter()
            .flatten()
            .min()
    }

    /// The work of a tick in which something happened.
    fn look(&mut self, ui: &MainWindow, outside: &Outside, now: Instant) {
        #[cfg(test)]
        {
            self.looks += 1;
        }
        self.sync_baseline(outside.epoch, outside.present, now);
        // "Compare" in the command bar waits for it.
        ui.global::<EditorModel>()
            .set_has_snapshot(outside.present);
        let refused = self.advance(now, outside.generation, outside.solving);
        // The card may be out of sight (Diagram view, folded, another tab).
        if let Some(why) = refused {
            show_toast(ui, &why, MessageKind::Info);
        }
        // The strip's figures start by themselves, so they wait for whatever holds the cores.
        if self.run.is_none() && long_jobs::refusal(LongJob::BaselineFigures).is_none() {
            self.start_next(now);
            if let Some(run) = &mut self.run {
                run.ticket = long_jobs::begin(ui, JobSpec::plain(LongJob::BaselineFigures)).ok();
            }
        }

        let view = self.view(now, outside.present);
        if self.last_view.as_ref() != Some(&view) {
            present::push(ui, &view);
            self.last_view = Some(view);
        }
    }

    /// Files the running job's figures when it is over, or its failure.
    fn poll_run(&mut self, now: Instant) {
        let Some(mut run) = self.run.take() else {
            return;
        };
        let end = match run.handle.poll() {
            JobPoll::Running { .. } => {
                self.run = Some(run);
                return;
            }
            JobPoll::Finished(scored) => Ok(scored),
            JobPoll::Died(reason) => Err(reason),
        };
        // The run is over: its ticket ends before the figures are filed.
        if let Some(ticket) = run.ticket.take()
            && let Some(ui) = self.ui.as_ref().and_then(Weak::upgrade)
        {
            ticket.finish(&ui);
        }
        self.changed = true;
        match end {
            Ok(scored) => {
                let part = scored_part(run.key, scored);
                // The book compares with the material of this moment: an answer of a
                // material that is gone is dropped.
                self.refresh_optics();
                self.book.file_parts(run.job, part);
            }
            Err(reason) => {
                tracing::warn!(%reason, "The figures could not be scored");
                let now_ms = self.ms(now);
                self.book.fail_job(run.job, now_ms);
            }
        }
    }

    /// Starts the job the book asks for at `now`. Both sides are scored under the material of
    /// the design now; the Baseline keeps its own effects and axis.
    fn start_next(&mut self, now: Instant) {
        if !may_start(self.refused_at, now) {
            return;
        }
        let now_ms = self.ms(now);
        let Some(job) = self.book.next_job(now_ms) else {
            return;
        };
        let Some(current) = self.book.fed_design().cloned() else {
            self.book.abandon_job(job);
            return;
        };
        let subject = match job.side {
            Side::Design => Some((Arc::clone(&current), self.book.solved_masts(job.generation))),
            Side::Baseline => baseline_clone()
                .filter(|(epoch, _)| *epoch == self.book.baseline_epoch())
                .map(|(_, snapshot): (u64, DesignSnapshot)| {
                    (Arc::new(snapshot.design), snapshot.solved)
                }),
        };
        let Some((design, solved)) = subject else {
            self.book.abandon_job(job);
            return;
        };
        // The very value the figures are filed under. A design that names no material is
        // scored at its own refractive index, not as diamond; one that cannot be resolved is
        // not scored, and the book's view says why.
        let Some(Ok(material)) = self.book.material() else {
            self.book.abandon_job(job);
            return;
        };
        let material = material.clone();
        let key = side_key(&self.catalogue, &current, &design);
        let scoring = Job {
            design,
            solved,
            material,
            tilt: job.tilt,
        };
        // A refused thread leaves the strip as it is; a later tick tries again.
        match worker::start(scoring) {
            // The tick, which has the window, gives the run its ticket.
            Ok(handle) => {
                self.refused_at = None;
                self.run = Some(Run {
                    job,
                    handle,
                    key,
                    ticket: None,
                });
            }
            Err(error) => {
                self.book.abandon_job(job);
                // Said once for a row of refusals.
                if self.refused_at.is_none() {
                    tracing::warn!(
                        "{}",
                        refusal_sentence("The figures could not be scored", &error)
                    );
                }
                self.refused_at = Some(now);
            }
        }
    }
}

/// Connects the window: the handles the tick reads, and the timer that calls it.
pub(super) fn attach(
    ui: &MainWindow,
    editor: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    HUB.with_mut(|hub| {
        hub.ui = Some(ui.as_weak());
        hub.editor = Some(Rc::clone(editor));
        hub.render_ctx = Some(Arc::clone(render_ctx));
        // The first tick pushes a Baseline installed before the window was wired (the design a
        // startup restore opens).
        hub.timer.start(
            TimerMode::Repeated,
            Duration::from_millis(TICK_MS),
            tick_now,
        );
    });
    // A new Tilt Average Range shows the figures again at once (the tick would catch it within
    // 100 ms). The sink is called once while it registers; the borrow above has ended, so that
    // call is a full look and does not wait for the timer.
    let weak = ui.as_weak();
    register_tilt_range_sink(move |_| {
        if weak.upgrade().is_none() {
            return false;
        }
        tick_now();
        true
    });
}

/// Stops the timer and abandons pending and running scoring on accepted close.
pub(in crate::gui::editor) fn stop_for_close() {
    let hub = HUB.take();
    hub.timer.stop();
}

/// The timer's callback.
fn tick_now() {
    // A tick that lands while the hub is borrowed (it is not, on one thread, unless a
    // callback of ours pumped the event loop) is skipped; the next one catches up.
    let _ = HUB.try_with_mut(|hub| hub.tick(Instant::now()));
}

/// Feeds the masts of a solve of `design` at `generation`: the strip scores them. A no-op until
/// the window is wired.
pub(super) fn feed_solved(design: &Arc<Design>, solved: &[SolvedTier], generation: u64) {
    let _ = HUB.try_with_mut(|hub| {
        if hub.ui.is_some() {
            hub.feed(design, solved, generation, Instant::now());
        }
    });
}

/// Whether no figures are being worked out, as the strip was last told.
#[cfg(any(test, feature = "ui-harness"))]
pub(in crate::gui::editor) fn at_rest() -> bool {
    HUB.try_with_mut(|hub| hub.last_view.as_ref().is_none_or(|view| !view.status.busy))
        .unwrap_or(false)
}

/// The Baseline's figures and the whole comparison key they were scored under (material,
/// optics, the Baseline's effects); the figures are `None` for a Baseline that gives no stone.
/// `None` while the Baseline is not scored under the material of the design now.
#[must_use]
pub(in crate::gui::editor) fn baseline_figures() -> Option<(String, Option<RowMetrics>)> {
    HUB.try_with_mut(|hub| {
        hub.refresh_optics();
        hub.book.baseline_figures()
    })
    .flatten()
}

/// Gives the strip the window's catalogue of the library's custom materials, which its
/// comparison keys are made with.
pub(in crate::gui::editor) fn set_catalogue(catalogue: Catalogue) {
    let _ = HUB.try_with_mut(|hub| {
        hub.catalogue = catalogue;
        hub.optics_seen = None;
        hub.changed = true;
    });
}

/// The figures of the design as it is at `generation` and the whole comparison key they were
/// scored under (the trial key of the design); `None` when the strip has not scored that
/// generation (yet) under the material it has now.
#[must_use]
pub(in crate::gui::editor) fn design_figures(
    generation: u64,
) -> Option<(String, Option<RowMetrics>)> {
    HUB.try_with_mut(|hub| {
        hub.refresh_optics();
        hub.book.design_figures(generation)
    })
    .flatten()
}

/// The masts the last solve produced for the design at `generation`; `None` for another
/// generation.
#[must_use]
pub(in crate::gui::editor) fn solved_masts(generation: u64) -> Option<Vec<SolvedTier>> {
    HUB.try_with_mut(|hub| hub.book.solved_masts(generation))
        .flatten()
}

/// "Measure Tilt" (or "Stop Measuring").
pub(super) fn toggle_tilt() {
    let _ = HUB.try_with_mut(|hub| {
        hub.toggle_tilt();
    });
}

/// Holds `design` as the Baseline: `solved` are its masts when known, `generation` is the design
/// generation it was taken at (so the solve of that generation fills missing masts in), `label`
/// names it in the comparison.
pub(in crate::gui::editor) fn install_parts(
    origin: Origin,
    design: Design,
    solved: Option<Vec<SolvedTier>>,
    generation: Option<u64>,
    label: &str,
) {
    let awaiting = if solved.is_none() { generation } else { None };
    let held = design.clone();
    let epoch = install_baseline(DesignSnapshot {
        design,
        solved,
        label: label.to_string(),
        origin: SnapshotOrigin::Taken,
    });
    let _ = HUB.try_with_mut(|hub| {
        hub.baseline_installed(epoch, origin, awaiting, &held, Instant::now());
    });
}

/// Holds the design of `state`, as it is now, as the Baseline. Its masts arrive with the next
/// solve of this generation.
pub(in crate::gui::editor) fn install(origin: Origin, state: &EditorState) {
    install_parts(
        origin,
        state.design.clone(),
        None,
        Some(state.current_generation()),
        &design_label(state),
    );
}
