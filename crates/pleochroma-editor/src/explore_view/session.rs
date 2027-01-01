//! What a Paths view keeps between runs: the form values, the progress, the run cache and the
//! levels of Explore Further.
//!
//! The desktop Paths panel and the browser Paths view can keep the same plain values and call
//! the same engine entry point ([`run_paths`]). Nothing here reads a clock, opens a window
//! or starts a thread; each front end runs [`run_paths`] on its own worker and feeds these
//! values as it goes.

use super::form::{BlockChoice, RunForm, RunSize, Switches, TiltRating};
use crate::{EditorSession, HistoryDesignId};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    Design,
    explore::{
        ExploreProgress, ExploreResult, ExploreRun, ExploreStage, MAX_STEPS, MoveFamily, Path,
        PathId, explore_design_run, explore_further_run,
    },
};
use std::{
    collections::{BTreeSet, hash_map::DefaultHasher},
    fmt,
    hash::{Hash, Hasher},
    ops::Deref,
};

/// The most runs kept; the oldest goes first. A start value.
pub const MAX_STORED_RUNS: usize = 4;

/// The fewest seeds per move the run card takes.
pub const MIN_SEEDS: u32 = 1;
/// The most seeds per move the run card takes. A start value.
pub const MAX_SEEDS: u32 = 200;
/// The most refine evaluations the run card takes. A start value.
pub const MAX_REFINE: u32 = 1_000;
/// The fewest steps per path the run card takes.
pub const MIN_STEPS: u32 = 1;

/// The separator of the breadcrumb.
pub const BREADCRUMB_SEPARATOR: &str = " \u{25b8} ";

// ---------------------------------------------------------------------------------------------
// The form
// ---------------------------------------------------------------------------------------------

/// What the form of `PathsModel` holds, as plain values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormValues {
    /// The size tile, 0 to 2.
    pub size: i32,
    /// "Rate Tilt Over", 0 or 1.
    pub tilt_rating: i32,
    /// "What may change": the five switches, one per row the user sees.
    pub switches: Switches,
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
pub fn parse_count(text: &str, own: u32, min: u32, max: u32, name: &str) -> Result<u32, String> {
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

/// The size of the tile `index`; a number outside 0 to 2 is the default size.
fn size_of(index: i32) -> RunSize {
    usize::try_from(index)
        .ok()
        .and_then(RunSize::from_index)
        .unwrap_or_default()
}

/// What the three number fields of the run card stand for while they are empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnCounts {
    /// "Seeds per Move".
    pub seeds: String,
    /// "Refine Steps".
    pub refine: String,
    /// "Steps".
    pub steps: String,
}

/// The run card's own numbers of the size tile `size` (0 to 2).
#[must_use]
pub fn own_counts(size: i32) -> OwnCounts {
    let own = RunForm::new(size_of(size));
    OwnCounts {
        seeds: own.seeds_per_family.to_string(),
        refine: own.refine_evaluations.to_string(),
        steps: own.steps.to_string(),
    }
}

/// The run form of `values`.
///
/// # Errors
///
/// The sentence for the toast when one of the three text fields cannot be read.
pub fn form_from_values(values: &FormValues) -> Result<RunForm, String> {
    let size = size_of(values.size);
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
        switches: values.switches,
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

/// The number of a stage on the wire of the browser's worker: 1 looking, 2 trying, 3 refining,
/// 4 scoring, 5 choosing.
#[must_use]
pub const fn stage_code(stage: ExploreStage) -> i32 {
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
pub struct RunProgress {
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
    pub fn apply(&mut self, event: ExploreProgress) {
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
    pub fn as_event(&self) -> Option<ExploreProgress> {
        Some(ExploreProgress {
            stage: self.stage?,
            family: self.family,
            done: self.done,
            total: self.total,
            step: self.step,
            steps: self.steps,
        })
    }

    /// How far the run is on a progress bar, from 0 to 1: the done count over the total of the
    /// current stage, clamped to the bar. A stage without a total reads 0.
    #[must_use]
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.done as f32 / self.total as f32).clamp(0.0, 1.0)
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Results, the cache, the breadcrumb
// ---------------------------------------------------------------------------------------------

/// A stored run that a [`RunCache`] files under its key.
pub trait CachedRun {
    /// The cache key of the run (`pleochroma_cut_core::explore::run_cache_key_on`).
    #[must_use]
    fn cache_key(&self) -> u64;
}

/// The cache key of a run: `fresh` for a run from a design, and for an Explore Further from
/// `from` that key folded with the history of the path.
///
/// `fresh` is `run_cache_key_on` of the run's base design. An extension of a path of the same
/// design is another result than a fresh run of it: its paths carry `from` as their parent and
/// its chain as their prefix, and the base is read from the figures `from` stored.
#[must_use]
pub fn ancestry_key(fresh: u64, from: Option<&Path>) -> u64 {
    let Some(path) = from else {
        return fresh;
    };
    let mut hasher = DefaultHasher::new();
    fresh.hash(&mut hasher);
    path.id.0.hash(&mut hasher);
    format!("{:?}", path.chain).hash(&mut hasher);
    format!("{:?}", path.figures).hash(&mut hasher);
    hasher.finish()
}

/// The runs kept in memory, the newest last.
///
/// `P` is the front end's shared pointer to a run: `Rc` in the browser, `Arc` on the desktop,
/// whose picture and detail workers hold the run too.
#[derive(Debug)]
pub struct RunCache<P> {
    runs: Vec<P>,
}

impl<P> Default for RunCache<P> {
    fn default() -> Self {
        Self { runs: Vec::new() }
    }
}

impl<P> RunCache<P>
where
    P: Clone + Deref,
    P::Target: CachedRun,
{
    /// Keeps `run`; a run with the same key is replaced, the oldest goes beyond
    /// [`MAX_STORED_RUNS`].
    pub fn insert(&mut self, run: P) {
        self.runs.retain(|kept| kept.cache_key() != run.cache_key());
        self.runs.push(run);
        while self.runs.len() > MAX_STORED_RUNS {
            self.runs.remove(0);
        }
    }

    /// The run stored under `key`.
    #[must_use]
    pub fn get(&self, key: u64) -> Option<P> {
        self.runs.iter().find(|run| run.cache_key() == key).cloned()
    }

    /// How many runs are kept.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.runs.len()
    }

    /// Whether no run is kept.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }
}

/// The design a run started from, with its generation for ordering sensing replies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    /// The exact design in the history of the open document.
    pub design: HistoryDesignId,
    /// The generation at launch.
    pub generation: u64,
}

impl Origin {
    /// Captures the open design.
    #[must_use]
    pub fn of(session: &EditorSession) -> Self {
        Self {
            design: session.current_design_id(),
            generation: session.current_generation(),
        }
    }

    /// Whether this result describes the other origin's exact design.
    #[must_use]
    pub fn is_current(&self, other: &Self) -> bool {
        self.design == other.design
    }

    /// Whether the two origins refer to the same document.
    #[must_use]
    pub fn is_same_document(&self, other: &Self) -> bool {
        self.design.same_document(&other.design)
    }
}

/// Whether the shown level describes the open design and can be explored further.
#[must_use]
pub fn further_allowed(level: Option<&Origin>, open: &Origin) -> bool {
    level.is_some_and(|origin| origin.is_current(open))
}

/// One level of "Explore Further": the run, and the path it was started from.
///
/// `R` is the front end's shared pointer to the run.
#[derive(Clone)]
pub struct Level<R> {
    /// The run of this level.
    pub run: R,
    /// What the run was made for; fixed when the run started.
    pub origin: Origin,
    /// The move type of the path this level was explored from; empty for the first level.
    pub from: String,
    /// The paths the user dismissed at this level.
    pub dismissed: BTreeSet<u32>,
    /// The selected card of this level.
    pub selected: i32,
}

impl<R: fmt::Debug> fmt::Debug for Level<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Level")
            .field("run", &self.run)
            .field("origin", &self.origin)
            .field("from", &self.from)
            .field("dismissed", &self.dismissed)
            .field("selected", &self.selected)
            .finish()
    }
}

impl<R> Level<R> {
    /// A level of `run`.
    #[must_use]
    pub fn new(run: R, from: &str, origin: Origin) -> Self {
        Self {
            run,
            origin,
            from: from.to_owned(),
            dismissed: BTreeSet::new(),
            selected: -1,
        }
    }
}

/// The titles joined as the breadcrumb prints them.
#[must_use]
pub fn join_titles<'a>(titles: impl Iterator<Item = &'a str>) -> String {
    titles.collect::<Vec<_>>().join(BREADCRUMB_SEPARATOR)
}

/// The breadcrumb text after "Start": the move types explored from, joined; empty for one level.
#[must_use]
pub fn breadcrumb_text<R>(levels: &[Level<R>]) -> String {
    join_titles(levels.iter().skip(1).map(|level| level.from.as_str()))
}

/// The positions of the ids that are not dismissed, in the order given.
#[must_use]
pub fn unhidden_positions(ids: impl Iterator<Item = u32>, dismissed: &BTreeSet<u32>) -> Vec<usize> {
    ids.enumerate()
        .filter(|(_, id)| !dismissed.contains(id))
        .map(|(position, _)| position)
        .collect()
}

/// The indices into `result.paths` of the paths that are not dismissed, in the order shown.
#[must_use]
pub fn visible_indices(result: &ExploreResult, dismissed: &BTreeSet<u32>) -> Vec<usize> {
    unhidden_positions(result.paths.iter().map(|path| path.id.0), dismissed)
}

/// The selection after a step: `-1` for none, else kept inside `0..count`. A step from none lands
/// on the first card going forward and on the last going back.
#[must_use]
pub fn move_selection(current: i32, count: usize, step: i32) -> i32 {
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

/// The selected card after the path `dismissed` left the list of shown path ids `shown`.
///
/// The same path stays selected, at its new position. When the selected path itself is
/// dismissed, the selection moves to the card that took its place.
#[must_use]
pub fn selection_after_dismiss(shown: &[u32], selected: i32, dismissed: u32) -> i32 {
    let Some(selected_id) = usize::try_from(selected)
        .ok()
        .and_then(|position| shown.get(position))
        .copied()
    else {
        return selected;
    };
    if selected_id == dismissed {
        return move_selection(selected, shown.len().saturating_sub(1), 0);
    }
    shown
        .iter()
        .filter(|&&id| id != dismissed)
        .position(|&id| id == selected_id)
        .and_then(|position| i32::try_from(position).ok())
        .unwrap_or(-1)
}

/// The selected card after the dismissed paths came back: `shown` and `all` are the path ids
/// before and after, in card order; the same path stays selected, at its place among all of them.
#[must_use]
pub fn selection_after_restore(shown: &[u32], all: &[u32], selected: i32) -> i32 {
    let Some(selected_id) = usize::try_from(selected)
        .ok()
        .and_then(|position| shown.get(position))
        .copied()
    else {
        return selected;
    };
    all.iter()
        .position(|&id| id == selected_id)
        .and_then(|position| i32::try_from(position).ok())
        .unwrap_or(-1)
}

/// Whether the shown level was made for the document that is open now.
///
/// A card of document A is never filed under document B, also before the poll has noticed the
/// replacement. Without a level or without an open document the answer is no.
#[must_use]
pub fn level_is_of_open_document(
    level: Option<&Origin>,
    open: Option<&Origin>,
) -> bool {
    matches!((level, open), (Some(level), Some(open)) if level.is_same_document(open))
}

// ---------------------------------------------------------------------------------------------
// The run
// ---------------------------------------------------------------------------------------------

/// Runs the engine once: Design Paths of `design`, or Explore Further from a path of `earlier`.
///
/// `run` carries the request, the hooks, the final scorer and the specific gravity of the
/// carat estimate. `None` when `further` names a path that is not in `earlier`; a design run
/// always answers `Some`.
#[must_use]
pub fn run_paths(
    design: &Design,
    material: &GemMaterial,
    further: Option<(&ExploreResult, PathId)>,
    run: &ExploreRun<'_>,
) -> Option<ExploreResult> {
    match further {
        Some((earlier, from)) => explore_further_run(earlier, from, material, run),
        None => Some(explore_design_run(design, material, run)),
    }
}
