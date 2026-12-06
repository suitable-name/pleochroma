//! The state of the Paths panel: the form read from the model, the progress of a run, the stored
//! runs, the breadcrumb, the dismissed set and the selection.
//!
//! Everything in the first half is pure (no window, no thread) so the tests can drive it. The
//! thread-local [`PanelState`] at the end is read and written on the UI thread only, as the
//! Optimize panel keeps its stored run.

use super::pictures::PictureLight;
use pleochroma::{color::metrics::TiltWindow, optics::materials::GemMaterial};
use pleochroma_cut_core::{
    Design,
    explore::{
        ExploreConfig, ExploreOptions, ExploreProgress, ExploreResult, ExploreStage, MAX_STEPS,
        MoveFamily, PathId, SenseResult,
    },
};
use pleochroma_editor::explore_view::{
    BlockChoice, RunForm, RunSize, SheetChangeRowView, TiltRating,
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, PoisonError},
};

/// The most runs kept; the oldest goes first. A start value.
pub(super) const MAX_STORED_RUNS: usize = 4;

/// The fewest seeds per move the run card takes.
pub(super) const MIN_SEEDS: u32 = 1;
/// The most seeds per move the run card takes. A start value.
pub(super) const MAX_SEEDS: u32 = 200;
/// The most refine evaluations the run card takes. A start value.
pub(super) const MAX_REFINE: u32 = 1_000;
/// The fewest steps per path the run card takes.
pub(super) const MIN_STEPS: u32 = 1;

/// The separator of the breadcrumb.
pub(super) const BREADCRUMB_SEPARATOR: &str = " \u{25b8} ";

// ---------------------------------------------------------------------------------------------
// The form
// ---------------------------------------------------------------------------------------------

/// What the form of `PathsModel` holds, as plain values.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the five switches of the form, one per row the user sees"
)]
pub(super) struct FormValues {
    /// The size tile, 0 to 2.
    pub size: i32,
    /// "Rate Tilt Over", 0 or 1.
    pub tilt_rating: i32,
    /// "Add Facets".
    pub add_facets: bool,
    /// "Remove or Merge Tiers".
    pub remove_or_merge: bool,
    /// "Change the Table and Crown".
    pub change_table_and_crown: bool,
    /// "Keep the Outline".
    pub keep_outline: bool,
    /// "Keep Meet Points".
    pub keep_meet_points: bool,
    /// 0 whole, 1 pavilion, 2 crown.
    pub block: i32,
    /// "Paths to Show".
    pub max_paths: i32,
    /// The run card's seeds per move, as typed.
    pub seeds_text: String,
    /// The run card's refine evaluations, as typed.
    pub refine_text: String,
    /// The run card's steps per path, as typed.
    pub steps_text: String,
    /// The run card's seed, as typed.
    pub seed_text: String,
}

/// A count typed into the run card: empty reads as `own`, anything else must be a whole number
/// between `min` and `max`.
///
/// # Errors
///
/// The sentence for the toast, naming `name`.
pub(super) fn parse_count(
    text: &str,
    own: u32,
    min: u32,
    max: u32,
    name: &str,
) -> Result<u32, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(own);
    }
    let Ok(value) = text.parse::<u32>() else {
        return Err(format!("{name} must be a whole number."));
    };
    if !(min..=max).contains(&value) {
        return Err(format!("{name} must be between {min} and {max}."));
    }
    Ok(value)
}

/// The run form of `values`.
///
/// # Errors
///
/// The sentence for the toast when one of the three text fields cannot be read.
pub(super) fn form_from_values(values: &FormValues) -> Result<RunForm, String> {
    let size = usize::try_from(values.size)
        .ok()
        .and_then(RunSize::from_index)
        .unwrap_or_default();
    let own = RunForm::new(size);
    let seeds = parse_count(
        &values.seeds_text,
        own.seeds_per_family,
        MIN_SEEDS,
        MAX_SEEDS,
        "Seeds per Move",
    )?;
    let refine = parse_count(
        &values.refine_text,
        own.refine_evaluations,
        0,
        MAX_REFINE,
        "Refine Steps",
    )?;
    let steps = parse_count(
        &values.steps_text,
        own.steps,
        MIN_STEPS,
        u32::try_from(MAX_STEPS).unwrap_or(u32::MAX),
        "Steps",
    )?;
    let seed = parse_count(&values.seed_text, 0, 0, u32::MAX, "Paths Seed")?;
    Ok(RunForm {
        size,
        tilt_rating: if values.tilt_rating == 1 {
            TiltRating::Wide
        } else {
            TiltRating::Narrow
        },
        add_facets: values.add_facets,
        remove_or_merge: values.remove_or_merge,
        change_table_and_crown: values.change_table_and_crown,
        keep_outline: values.keep_outline,
        keep_meet_points: values.keep_meet_points,
        block: match values.block {
            1 => BlockChoice::PavilionOnly,
            2 => BlockChoice::CrownOnly,
            _ => BlockChoice::Whole,
        },
        max_paths: u32::try_from(values.max_paths).unwrap_or(0),
        seeds_per_family: seeds,
        refine_evaluations: refine,
        steps,
        seed,
    })
}

// ---------------------------------------------------------------------------------------------
// Progress
// ---------------------------------------------------------------------------------------------

/// The stage code of `PathsModel.stage`: 1 looking, 2 trying, 3 refining, 4 scoring, 5 choosing.
#[must_use]
pub(super) const fn stage_code(stage: ExploreStage) -> i32 {
    match stage {
        ExploreStage::Sensing => 1,
        ExploreStage::Trying => 2,
        ExploreStage::Refining => 3,
        ExploreStage::Scoring => 4,
        ExploreStage::Choosing => 5,
    }
}

/// How far a run is, kept from the events its lanes report.
///
/// The events come from several threads, so a count can arrive late: the largest count seen in a
/// stage is kept. A total is taken from every event. The count starts again when the stage or the
/// step changes, and when an event of the same stage and step opens at 0 after the count had
/// advanced (the next carried design of a deep run). For scoring that last case is the fall back
/// to this computer ([`Self::restarted`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RunProgress {
    /// The stage, `None` before the first event.
    pub stage: Option<ExploreStage>,
    /// The family the stage is at work on.
    pub family: Option<MoveFamily>,
    /// The count of the stage.
    pub done: usize,
    /// The total of the stage.
    pub total: usize,
    /// The scoring count started again.
    pub restarted: bool,
    /// The step the last event belongs to, from 1.
    pub step: usize,
    /// The steps the run goes up to, 1 for a run of single moves.
    pub steps: usize,
}

impl Default for RunProgress {
    fn default() -> Self {
        Self {
            stage: None,
            family: None,
            done: 0,
            total: 0,
            restarted: false,
            step: 1,
            steps: 1,
        }
    }
}

impl RunProgress {
    /// Takes one event.
    pub(super) fn apply(&mut self, event: ExploreProgress) {
        let step = event.step.max(1);
        if self.stage != Some(event.stage) || self.step != step {
            self.stage = Some(event.stage);
            self.done = event.done;
        } else if event.done == 0 && self.done > 0 {
            self.done = 0;
            if event.stage == ExploreStage::Scoring {
                self.restarted = true;
            }
        } else {
            self.done = self.done.max(event.done);
        }
        self.step = step;
        self.steps = event.steps.max(1);
        self.family = event.family;
        self.total = event.total;
    }

    /// The event the stage text is made from, `None` before the first.
    #[must_use]
    pub(super) fn as_event(&self) -> Option<ExploreProgress> {
        Some(ExploreProgress {
            stage: self.stage?,
            family: self.family,
            done: self.done,
            total: self.total,
            step: self.step,
            steps: self.steps,
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Results, the cache, the breadcrumb
// ---------------------------------------------------------------------------------------------

/// A finished run as the panel keeps it.
#[derive(Debug)]
pub(super) struct StoredRun {
    /// The run cache key (blueprint 4.8).
    pub key: u64,
    /// What the run returned.
    pub result: Arc<ExploreResult>,
    /// The base design of the run.
    pub design: Arc<Design>,
    /// The material the run rated in, sized as Optimize sizes it.
    pub material: Arc<GemMaterial>,
    /// The run size's word, for the summary line.
    pub size_label: &'static str,
    /// The light the pictures are made under (taken when the run started).
    pub light: Mutex<Option<PictureLight>>,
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
}

/// The runs kept in memory, the newest last.
#[derive(Debug, Default)]
pub(super) struct RunCache {
    runs: Vec<Arc<StoredRun>>,
}

impl RunCache {
    /// Keeps `run`; a run with the same key is replaced, the oldest goes beyond
    /// [`MAX_STORED_RUNS`].
    pub(super) fn insert(&mut self, run: Arc<StoredRun>) {
        self.runs.retain(|kept| kept.key != run.key);
        self.runs.push(run);
        while self.runs.len() > MAX_STORED_RUNS {
            self.runs.remove(0);
        }
    }

    /// The run stored under `key`.
    #[must_use]
    pub(super) fn get(&self, key: u64) -> Option<Arc<StoredRun>> {
        self.runs.iter().find(|run| run.key == key).cloned()
    }

    /// How many runs are kept.
    #[cfg(test)]
    #[must_use]
    pub(super) const fn len(&self) -> usize {
        self.runs.len()
    }
}

/// One level of "Explore Further": the run, and the path it was started from.
#[derive(Debug, Clone)]
pub(super) struct Level {
    /// The run of this level.
    pub run: Arc<StoredRun>,
    /// The move type of the path this level was explored from; empty for the first level.
    pub from: String,
    /// The paths the user dismissed at this level.
    pub dismissed: BTreeSet<u32>,
    /// The selected card of this level.
    pub selected: i32,
}

impl Level {
    /// A level of `run`.
    #[must_use]
    pub(super) fn new(run: Arc<StoredRun>, from: &str) -> Self {
        Self {
            run,
            from: from.to_owned(),
            dismissed: BTreeSet::new(),
            selected: -1,
        }
    }
}

/// The titles joined as the breadcrumb prints them.
#[must_use]
pub(super) fn join_titles<'a>(titles: impl Iterator<Item = &'a str>) -> String {
    titles.collect::<Vec<_>>().join(BREADCRUMB_SEPARATOR)
}

/// The breadcrumb text after "Start": the move types explored from, joined; empty for one level.
#[must_use]
pub(super) fn breadcrumb_text(levels: &[Level]) -> String {
    join_titles(levels.iter().skip(1).map(|level| level.from.as_str()))
}

/// The positions of the ids that are not dismissed, in the order given.
#[must_use]
pub(super) fn unhidden_positions(
    ids: impl Iterator<Item = u32>,
    dismissed: &BTreeSet<u32>,
) -> Vec<usize> {
    ids.enumerate()
        .filter(|(_, id)| !dismissed.contains(id))
        .map(|(position, _)| position)
        .collect()
}

/// The indices into `result.paths` of the paths that are not dismissed, in the order shown.
#[must_use]
pub(super) fn visible_indices(result: &ExploreResult, dismissed: &BTreeSet<u32>) -> Vec<usize> {
    unhidden_positions(result.paths.iter().map(|path| path.id.0), dismissed)
}

/// The selection after a step: `-1` for none, else kept inside `0..count`. A step from none lands
/// on the first card going forward and on the last going back.
#[must_use]
pub(super) fn move_selection(current: i32, count: usize, step: i32) -> i32 {
    let Ok(count) = i32::try_from(count) else {
        return -1;
    };
    if count == 0 {
        return -1;
    }
    if current < 0 {
        return if step >= 0 { 0 } else { count - 1 };
    }
    (current + step).clamp(0, count - 1)
}

// ---------------------------------------------------------------------------------------------
// The panel
// ---------------------------------------------------------------------------------------------

/// A sensing result kept for the design of one generation.
#[derive(Debug, Clone)]
pub(super) struct StoredSense {
    /// The design generation it describes.
    pub generation: u64,
    /// The result.
    pub sense: Arc<SenseResult>,
}

/// What the detail page needed a worker for, for one path.
#[derive(Debug, Clone)]
pub(super) struct PathExtra {
    /// The rows of "What changes on the sheet".
    pub sheet: Vec<SheetChangeRowView>,
    /// The path's maps, 256 px RGBA: Static When Rocked, then Viewer's Reflection.
    pub maps: [Vec<u8>; 2],
    /// The path's tilt profile traced to 90 degrees, when the display range needed it.
    pub wide: Option<Arc<TiltWindow>>,
}

/// What the detail pages of the shown run have had traced, kept for the session of the result.
#[derive(Debug, Default)]
pub(super) struct DetailCache {
    /// The run these belong to.
    pub run_key: u64,
    /// The base design's two maps, once.
    pub base_maps: Option<[Vec<u8>; 2]>,
    /// The base design's tilt profile to 90 degrees, once.
    pub base_wide: Option<Arc<TiltWindow>>,
    /// The paths', by path id.
    pub paths: BTreeMap<u32, PathExtra>,
    /// The path ids a worker was started for.
    pub asked: BTreeSet<u32>,
}

/// A run that has started and not ended: what its result is filed under.
#[derive(Debug, Clone)]
pub(super) struct PendingRun {
    /// The base design of the run.
    pub design: Arc<Design>,
    /// The material as the design names it (not sized), for the cache key.
    pub gem: Arc<GemMaterial>,
    /// The request.
    pub config: ExploreConfig,
    /// What may change.
    pub options: ExploreOptions,
    /// The run size's word.
    pub size_label: &'static str,
    /// The design generation the run started at.
    pub generation: u64,
    /// The move type of that path, for the breadcrumb.
    pub from_title: String,
    /// The run is the first level of a chain.
    pub first_level: bool,
}

/// What the panel keeps between callbacks, UI thread only.
#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags of the run in flight and the shown result, each read by its own row"
)]
pub(super) struct PanelState {
    /// Counts runs; a result for another number is dropped.
    pub epoch: u64,
    /// The cancel flag of the run in flight.
    pub cancel: Option<Arc<std::sync::atomic::AtomicBool>>,
    /// The registry id of the run's activity.
    pub activity: Option<u64>,
    /// A sensing alone ("Look at This Design") is in flight.
    pub looking: bool,
    /// "Cancel" was pressed and the run has not stopped yet.
    pub cancelling: bool,
    /// The status box of the inspector, empty hides it.
    pub status: String,
    /// 0 in progress, 1 good, 2 problem.
    pub status_tone: i32,
    /// The progress of the run in flight.
    pub progress: RunProgress,
    /// The render server failed during this run.
    pub fell_back: bool,
    /// The run in flight scores on a render server.
    pub scoring_on_server: bool,
    /// The stored runs.
    pub cache: RunCache,
    /// The breadcrumb chain; the last level is shown.
    pub levels: Vec<Level>,
    /// The sensing result of the open design.
    pub sense: Option<StoredSense>,
    /// The design generation the shown result is current for.
    pub generation: u64,
    /// The base sensing of the run in flight, shown from the end of stage 1.
    pub run_base: Option<Arc<SenseResult>>,
    /// The viewport's light taken when the run in flight started.
    pub run_light: Option<PictureLight>,
    /// Whether the viewport's light differs from the light the shown pictures were made under.
    pub can_refresh_pictures: bool,
    /// The measured rate, in units per second.
    pub rate: Option<f64>,
    /// The previewed path.
    pub previewed: Option<PathId>,
    /// What the detail pages have had traced.
    pub detail: DetailCache,
    /// The run in flight.
    pub pending: Option<PendingRun>,
    /// The design generation last seen, to notice an edit.
    pub seen_generation: u64,
    /// The layer to switch on when the layers' own look has landed (1 or 2).
    pub pending_layer: Option<i32>,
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
        self.cancel.is_some() || self.looking
    }

    /// Forgets the result shown and everything bound to it (the cache stays).
    pub(super) fn drop_result(&mut self) {
        self.levels.clear();
        self.previewed = None;
        self.detail = DetailCache::default();
        self.run_base = None;
        self.can_refresh_pictures = false;
    }
}

thread_local! {
    /// The panel's state; every reader and writer runs on the UI thread.
    pub(super) static PANEL: RefCell<PanelState> = RefCell::new(PanelState::default());
}

/// Runs `f` on the panel state.
pub(super) fn with_panel<R>(f: impl FnOnce(&mut PanelState) -> R) -> R {
    PANEL.with(|cell| f(&mut cell.borrow_mut()))
}
