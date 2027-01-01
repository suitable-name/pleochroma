//! The state of the Paths panel: the progress of a run, the stored runs, the breadcrumb, the
//! dismissed set and the selection.
//!
//! The form, the progress of a run, the levels and their selection rules are the shared ones of
//! `pleochroma_editor::explore_view`, which the browser uses too. This module keeps what only
//! the desktop has: its shared pointers (the workers hold a run), its document epoch and the
//! panel's own fields. Everything in the first half is pure (no window, no thread) so the tests
//! can drive it. The window-local [`PanelState`] at the end is read and written on the UI thread
//! only, as the Optimize panel keeps its stored run.

use super::{
    detail::DetailJob,
    pictures::PictureLight,
    run::{Finished, Outcome, Tick},
    shown::{RunRows, SenseRows},
};
use crate::{
    PathsSection,
    gui::{
        background::CancelOnDrop,
        latest_worker::LatestWorker,
        long_jobs::{JobId, JobTicket},
        window_local::window_local,
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    Design,
    explore::{ExploreConfig, ExploreOptions, ExploreResult, Path, SenseResult},
};
use pleochroma_editor::{
    HistoryDesignId,
    explore_view::{
        self, CachedRun, RunProgress,
        observations::{
            base_observation_notice, has_measured_base, is_complete_run, was_cancelled,
        },
        text::{GONE_TEXT, RUN_FAILED_TEXT},
    },
};
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicU64, Ordering},
};

/// The sentence of a run whose document was replaced while it worked.
pub(super) const RUN_REPLACED_TEXT: &str =
    "The design was replaced while the run was working. The result was not kept.";

/// What design a result was made for.
pub(super) type Origin = explore_view::Origin;

/// One level of "Explore Further" on the desktop.
pub(super) type Level = explore_view::Level<Arc<StoredRun>>;

/// The runs the desktop keeps in memory.
pub(super) type RunCache = explore_view::RunCache<Arc<StoredRun>>;

/// A finished run as the panel keeps it.
#[derive(Debug)]
pub(super) struct StoredRun {
    /// The number of this run alone, from [`next_run_id`]: two runs of one request have one
    /// key and their path ids name different paths.
    pub id: u64,
    /// The cache key for this design, material and density, request and options, scoring source,
    /// and the preceding path for Explore Further.
    pub key: u64,
    /// What the run returned.
    pub result: Arc<ExploreResult>,
    /// The base design of the run.
    pub design: Arc<Design>,
    /// The material the run rated in, sized as Optimize sizes it.
    pub material: Arc<GemMaterial>,
    /// The material as the design named it, not sized.
    pub gem: Arc<GemMaterial>,
    /// The specific gravity the run weighed at.
    pub specific_gravity: Option<f64>,
    /// The run size's word, for the summary line.
    pub size_label: &'static str,
    /// The light the pictures are made under (taken when the run started).
    pub light: Mutex<Option<PictureLight>>,
}

impl CachedRun for StoredRun {
    fn cache_key(&self) -> u64 {
        self.key
    }
}

impl StoredRun {
    /// The light the pictures of this run are made under.
    #[must_use]
    pub(super) fn picture_light(&self) -> Option<PictureLight> {
        self.light
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Keeps `light` as the one the pictures are made under.
    pub(super) fn set_picture_light(&self, light: PictureLight) {
        *self.light.lock().unwrap_or_else(PoisonError::into_inner) = Some(light);
    }

    /// Whether the run was asked in this stone.
    #[must_use]
    pub(super) fn rates(&self, gem: &GemMaterial, specific_gravity: Option<f64>) -> bool {
        *self.gem == *gem && self.specific_gravity == specific_gravity
    }
}

/// A problem the inspector shows, and what it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Status {
    /// The sentence.
    pub text: String,
    /// What it is about; the sentence goes with it.
    pub about: About,
}

/// What a [`Status`] is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum About {
    /// The design that was open; it goes with the first change of it.
    Design(HistoryDesignId),
    /// The traced pictures; it goes when they are made again.
    Pictures,
}

// ---------------------------------------------------------------------------------------------
// The panel
// ---------------------------------------------------------------------------------------------

/// The number of the next run or look. It never repeats, so a late answer of an older one, of
/// an earlier window too, matches nothing.
static NEXT_RUN: AtomicU64 = AtomicU64::new(1);

/// A number for a new run or look.
pub(super) fn next_run() -> u64 {
    NEXT_RUN.fetch_add(1, Ordering::Relaxed)
}

/// The number of the next [`StoredRun`]. It never repeats.
static NEXT_RUN_ID: AtomicU64 = AtomicU64::new(1);

/// The id of a new [`StoredRun`].
pub(super) fn next_run_id() -> u64 {
    NEXT_RUN_ID.fetch_add(1, Ordering::Relaxed)
}

/// What the end of a run means for the panel.
pub(super) enum Landing {
    /// The result goes on screen.
    Show(Box<Finished>),
    /// The cutter stopped the run before its base was measured: nothing to say.
    Cancelled,
    /// The run ended in a problem: its sentence, also kept as the status.
    Problem(String),
}

/// A sensing result kept for the design of one generation.
#[derive(Debug, Clone)]
pub(super) struct StoredSense {
    /// The design generation it describes.
    pub generation: u64,
    /// The result and the stone it was made of.
    pub base: SensedBase,
}

/// A sensing with the stone it was made of.
#[derive(Debug, Clone)]
pub(super) struct SensedBase {
    /// The result.
    pub sense: Arc<SenseResult>,
    /// The measured stone's name as the live figures give it.
    pub stone: String,
}

pub(super) use super::detail_cache::{Asks, DetailCache, MapPair, Next};

/// A run that has started and not ended: what its result is filed under.
#[derive(Debug, Clone)]
pub(super) struct PendingRun {
    /// The base design of the run.
    pub design: Arc<Design>,
    /// The material as the design names it (not sized), for the cache key.
    pub gem: Arc<GemMaterial>,
    /// The specific gravity the run weighs at, for the cache key.
    pub specific_gravity: Option<f64>,
    /// The request.
    pub config: ExploreConfig,
    /// What may change.
    pub options: ExploreOptions,
    /// The run size's word.
    pub size_label: &'static str,
    /// The document and generation the run started at.
    pub origin: Origin,
    /// The move type of that path, for the breadcrumb.
    pub from_title: String,
    /// The run is the first level of a chain.
    pub first_level: bool,
    /// The path an Explore Further goes on from, `None` for a run from a design: it belongs to
    /// the cache key.
    pub further_from: Option<Box<Path>>,
}

/// The run in flight's controls: a sensing alone is in flight, and "Cancel" was pressed and
/// the run has not stopped yet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct InFlightFlags {
    /// A sensing alone ("Look at This Design") is in flight.
    pub looking: bool,
    /// "Cancel" was pressed and the run has not stopped yet.
    pub cancelling: bool,
}

/// Where the run in flight scores and whether its server failed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct ServerFlags {
    /// The render server failed during this run.
    pub fell_back: bool,
    /// The run in flight scores on a render server.
    pub scoring_on_server: bool,
}

/// What is open on the gallery and its page, the same in both windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PageState {
    /// The segment of the rock maps.
    pub map_layer: i32,
    open: [bool; 6],
}

impl Default for PageState {
    /// Every section open, the list of the move types closed, the first map layer.
    fn default() -> Self {
        let mut page = Self {
            map_layer: 0,
            open: [true; 6],
        };
        page.set_open(PathsSection::Tried, false);
        page
    }
}

impl PageState {
    /// The place of `section` in `open`.
    const fn index(section: PathsSection) -> usize {
        match section {
            PathsSection::Steps => 0,
            PathsSection::Figures => 1,
            PathsSection::Regions => 2,
            PathsSection::Maps => 3,
            PathsSection::Sheet => 4,
            PathsSection::Tried => 5,
        }
    }

    /// Whether `section` is open.
    #[must_use]
    pub(super) const fn is_open(&self, section: PathsSection) -> bool {
        self.open[Self::index(section)]
    }

    /// Folds an open section and opens a folded one.
    pub(super) const fn toggle(&mut self, section: PathsSection) {
        let open = self.is_open(section);
        self.set_open(section, !open);
    }

    /// Opens or folds `section`.
    pub(super) const fn set_open(&mut self, section: PathsSection, open: bool) {
        self.open[Self::index(section)] = open;
    }
}

/// What the panel keeps between callbacks, UI thread only.
#[derive(Default)]
pub(super) struct PanelState {
    /// The number of the newest run or look; a result for another number is dropped.
    pub epoch: u64,
    /// The cancel flag of the run in flight; dropping it stops the run.
    pub cancel: Option<CancelOnDrop>,
    /// The job of the run or look in flight: it holds the chip, the busy flag and the render
    /// hold.
    pub ticket: Option<JobTicket>,
    /// The in-flight controls: a sensing alone, and a cancel asked for.
    pub in_flight: InFlightFlags,
    /// The problem the inspector's status box shows.
    pub status: Option<Status>,
    /// The design's material is another one than the shown run was asked in.
    pub stone_changed: bool,
    /// The progress of the run in flight.
    pub progress: RunProgress,
    /// Where the run in flight scores and whether the render server failed.
    pub server: ServerFlags,
    /// The complete runs, kept for the same request.
    pub cache: RunCache,
    /// What is open on the gallery and its page. A fold is the cutter's choice for the
    /// session, so it outlives the result.
    pub page: PageState,
    /// The breadcrumb chain; the last level is shown.
    pub levels: Vec<Level>,
    /// The sensing result of the open design.
    pub sense: Option<StoredSense>,
    /// The base sensing of the run in flight, shown from the end of stage 1.
    pub run_base: Option<SensedBase>,
    /// The viewport's light taken when the run in flight started.
    pub run_light: Option<PictureLight>,
    /// Whether the viewport's light differs from the light the shown pictures were made under.
    pub can_refresh_pictures: bool,
    /// The measured rate, in units per second.
    pub rate: Option<f64>,
    /// What the detail pages have had traced.
    pub detail: DetailCache,
    /// The one worker of the detail pages, made at the first request.
    pub detail_worker: Option<LatestWorker<DetailJob>>,
    /// The finished rows of the shown run.
    pub run_rows: Option<RunRows>,
    /// The finished rows of the look without a result.
    pub sense_rows: Option<SenseRows>,
    /// The detail page is open, in whichever window shows the gallery.
    pub detail_open: bool,
    /// The run in flight.
    pub pending: Option<PendingRun>,
    /// The document last seen, to notice that it was replaced.
    pub seen_document: Option<HistoryDesignId>,
}

impl PanelState {
    /// The level shown.
    #[must_use]
    pub(super) fn level(&self) -> Option<&Level> {
        self.levels.last()
    }

    /// The level shown, mutable.
    pub(super) fn level_mut(&mut self) -> Option<&mut Level> {
        self.levels.last_mut()
    }

    /// Whether a run or a sensing is in flight.
    #[must_use]
    pub(super) const fn busy(&self) -> bool {
        self.cancel.is_some() || self.in_flight.looking
    }

    /// Keeps `run` for the same request, when every part of it was evaluated.
    pub(super) fn keep_run(&mut self, run: &Arc<StoredRun>) {
        if is_complete_run(&run.result) {
            self.cache.insert(Arc::clone(run));
        }
    }

    /// Takes a ticker's report and returns the run's fraction and job, when there is
    /// a total. A tick of another run, or one that arrives after its run ended (no pending
    /// run), changes nothing.
    pub(super) fn apply_tick(&mut self, epoch: u64, tick: Tick) -> Option<(f32, Option<JobId>)> {
        if self.epoch != epoch || self.pending.is_none() {
            return None;
        }
        self.progress = tick.progress;
        if tick.gave_up || tick.progress.restarted {
            self.server.fell_back = true;
        }
        if let Some(base) = tick.base {
            self.run_base = Some(base);
        }
        (tick.progress.total > 0).then(|| {
            let job = self.ticket.as_ref().map(JobTicket::id);
            (tick.progress.fraction(), job)
        })
    }

    /// Judges the end of a run before anything of it can enter the cache or the gallery. A
    /// problem is kept as the status of the design the run was about.
    pub(super) fn land(&mut self, outcome: Outcome, about: &Origin) -> Landing {
        let text = match outcome {
            Outcome::Finished(mut finished) => {
                if has_measured_base(&finished.result) {
                    // A run shorter than one tick delivers its base here.
                    if let Some(base) = finished.base.take() {
                        self.run_base.get_or_insert(base);
                    }
                    return Landing::Show(finished);
                }
                let status = finished.result.observations.base;
                if was_cancelled(status) {
                    self.forget_run();
                    return Landing::Cancelled;
                }
                base_observation_notice(status)
            }
            Outcome::PathGone => GONE_TEXT.to_owned(),
            Outcome::Failed { problem } => problem.unwrap_or_else(|| RUN_FAILED_TEXT.to_owned()),
        };
        self.status = Some(Status {
            text: text.clone(),
            about: About::Design(about.design.clone()),
        });
        self.forget_run();
        Landing::Problem(text)
    }

    /// Drops what the run in flight held for its result.
    fn forget_run(&mut self) {
        self.progress = RunProgress::default();
        self.run_base = None;
        self.run_light = None;
    }

    /// Takes the open document; `true` when it is another document than the one seen before.
    pub(super) fn note_document(&mut self, now: &HistoryDesignId) -> bool {
        let replaced = self
            .seen_document
            .as_ref()
            .is_some_and(|seen| !seen.same_document(now));
        self.seen_document = Some(now.clone());
        replaced
    }

    /// A run whose document was replaced: says so under the document that is open now and keeps
    /// nothing of the run.
    pub(super) fn discard_replaced_run(&mut self, now: &Origin) {
        self.status = Some(Status {
            text: RUN_REPLACED_TEXT.to_owned(),
            about: About::Design(now.design.clone()),
        });
        self.forget_run();
    }

    /// The sentence of the status box, empty when there is none.
    #[must_use]
    pub(super) fn status_text(&self) -> String {
        self.status
            .as_ref()
            .map_or_else(String::new, |status| status.text.clone())
    }

    /// The open design is `now`: drops a status about another design.
    pub(super) fn design_moved_to(&mut self, now: &HistoryDesignId) {
        if matches!(
            &self.status,
            Some(Status { about: About::Design(design), .. }) if design != now
        ) {
            self.status = None;
        }
    }

    /// The pictures are made again or gone: drops a status about them.
    pub(super) fn pictures_replaced(&mut self) {
        if matches!(
            &self.status,
            Some(Status {
                about: About::Pictures,
                ..
            })
        ) {
            self.status = None;
        }
    }

    /// Whether the detail page shows: it is open and the shown level has a selected path.
    #[must_use]
    pub(super) fn page_shown(&self) -> bool {
        self.detail_open && self.level().is_some_and(|level| level.selected >= 0)
    }

    /// The shown cards or the selection changed: `true` when the open page must be filled
    /// again. A page without a selected path is closed.
    pub(super) fn page_follows(&mut self) -> bool {
        if !self.detail_open {
            return false;
        }
        let names_a_card = self.level().is_some_and(|level| {
            usize::try_from(level.selected).is_ok_and(|card| {
                card < explore_view::visible_indices(&level.run.result, &level.dismissed).len()
            })
        });
        self.detail_open = names_a_card;
        names_a_card
    }

    /// Forgets the result shown and everything bound to it (the cache stays).
    pub(super) fn drop_result(&mut self) {
        self.levels.clear();
        self.reset_detail(DetailCache::default());
        self.run_rows = None;
        self.sense_rows = None;
        self.detail_open = false;
        self.run_base = None;
        self.can_refresh_pictures = false;
        self.stone_changed = false;
        self.pictures_replaced();
    }

    /// Stops the detail page's job and drops what waits for it.
    pub(super) fn cancel_detail(&self) {
        if let Some(worker) = &self.detail_worker {
            let _ = worker.cancel();
        }
    }

    /// Puts another detail cache in place; the job asked for the old one stops.
    pub(super) fn reset_detail(&mut self, cache: DetailCache) {
        self.cancel_detail();
        self.detail = cache;
    }
}

window_local! {
    /// The panel's state; every reader and writer runs on the UI thread.
    pub(super) static PANEL: PanelState, holds: |_| false;
}

/// Runs `f` on the panel state.
pub(super) fn with_panel<R>(f: impl FnOnce(&mut PanelState) -> R) -> R {
    PANEL.with_mut(f)
}
