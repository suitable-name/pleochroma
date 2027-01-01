//! The Paths view's window state: the runs kept in memory, the levels of Explore Further, the
//! sensing result, the run in flight's flags and progress, the form read from `PathsModel`, the
//! gallery's stand-in pictures, the detail page's cache and the open design's library entry.
//!
//! Everything runs on the UI thread (the page's one thread), held in a `thread_local!` as the Tune
//! view keeps its hub. The plain values and their rules are the shared ones in
//! `pleochroma_editor::explore_view`.

use crate::PathsModel;
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{
    Design,
    explore::{ExploreProgress, ExploreResult, ExploreStage, PathId, SenseResult},
};
use pleochroma_editor::{
    HistoryDesignId,
    explore_view::{CachedRun, FormValues, Level, RunCache, RunProgress, Switch, Switches},
};
use pleochroma_web_core::scene::SceneSpec;
use std::{cell::RefCell, rc::Rc};

/// A finished run as the browser keeps it.
#[derive(Debug)]
pub(super) struct StoredRun {
    /// The run cache key.
    pub key: u64,
    /// This run's own number: its pictures, rock maps and detail page belong to it, not to the
    /// key, which a later run of the same request has too.
    pub id: u64,
    /// What the run returned.
    pub result: Rc<ExploreResult>,
    /// The base design of the run (the open design, or the path's design of an Explore Further).
    pub design: Rc<Design>,
    /// The run size's word, for the summary line.
    pub size_label: &'static str,
    /// The light the pictures are made under: the live view's `SceneSpec` taken when the run
    /// started (the traced pictures of the cards are made under it; the still-picture builder
    /// replaces its planes, camera and frame).
    pub light: RefCell<Option<SceneSpec>>,
    /// The solved masts of the base design; `None` when it does not solve.
    pub base_masts: Option<Vec<SolvedTier>>,
    /// One entry per path of `result.paths`, `None` when that path's design does not solve.
    pub path_masts: Vec<Option<Vec<SolvedTier>>>,
}

impl CachedRun for StoredRun {
    fn cache_key(&self) -> u64 {
        self.key
    }
}

impl StoredRun {
    /// Debug checks that the stored parts agree with the result: one mast list per path, the base
    /// masts of the base design and a picture light that is not lent out.
    pub(super) fn check_parts(&self) {
        debug_assert_eq!(self.path_masts.len(), self.result.paths.len());
        debug_assert_ne!(self.design.tiers.len(), 0);
        debug_assert!(
            self.base_masts
                .as_ref()
                .is_none_or(|masts| masts.len() == self.design.tiers.len())
        );
        debug_assert!(self.light.try_borrow().is_ok());
    }
}

/// The state of the Paths view, UI thread only.
#[derive(Default)]
pub(super) struct Runtime {
    /// Counts requests; an answer for another number is dropped.
    pub epoch: u64,
    /// "Look at This Design" is in flight.
    pub looking: bool,
    /// An Explore Paths run is in flight.
    pub running: bool,
    /// "Cancel" was pressed and the job has not stopped yet.
    pub cancelling: bool,
    /// The status box of the view, empty hides it.
    pub status: String,
    /// 0 in progress, 1 good, 2 problem.
    pub status_tone: i32,
    /// The run in flight's progress (the stage and count).
    pub progress: RunProgress,
    /// The stage line the Worker last reported.
    pub stage_text: String,
    /// The bar's fill the Worker last reported, 0 to 1.
    pub fraction: f32,
    /// The stored runs, the fully evaluated ones only.
    pub cache: RunCache<Rc<StoredRun>>,
    /// The number of the newest [`StoredRun`].
    pub newest_run_id: u64,
    /// The breadcrumb chain; the last level is shown.
    pub levels: Vec<Level<Rc<StoredRun>>>,
    /// The sensing result of the open design, with the generation it describes.
    pub sense: Option<(u64, SenseResult)>,
    /// The previewed path, an id of the shown result (the gallery preview).
    pub previewed: Option<PathId>,
    /// The design generation last seen, to notice an edit.
    pub generation: Option<u64>,
    /// The identity of the open design, as last read; `None` before the first read.
    pub open_design: Option<HistoryDesignId>,
    /// The measured rate of this page's last timed run, in units per second.
    pub rate: Option<f64>,
    /// The pictures of the shown result, stand-ins and traced ones: made once per run
    /// (`gallery`, `traced`).
    pub pictures: Option<super::gallery::PictureSet>,
    /// The detail page's data for the selected path, filled by `detail`.
    pub detail: Option<super::detail::DetailData>,
    /// The detail page's rock maps of the shown run: the base design's once per run and the
    /// paths' by path id (`detail::MapCache`).
    pub detail_maps: super::detail::MapCache,
    /// The id of the library entry the open design is known to have: set when a design is opened
    /// from the library or saved to it, cleared when that entry is deleted.
    pub library_entry: Option<String>,
}

impl Runtime {
    /// Whether a sensing or a run is in flight.
    pub(super) const fn busy(&self) -> bool {
        self.looking || self.running
    }

    /// Clears the status, progress and cancel flags and returns the new epoch.
    pub(super) fn begin_request(&mut self) -> u64 {
        self.epoch = self.epoch.wrapping_add(1);
        self.cancelling = false;
        self.status.clear();
        self.status_tone = 0;
        self.progress = RunProgress::default();
        self.stage_text.clear();
        self.fraction = 0.0;
        self.epoch
    }

    /// The number of the next [`StoredRun`].
    pub(super) const fn next_run_id(&mut self) -> u64 {
        self.newest_run_id = self.newest_run_id.wrapping_add(1);
        self.newest_run_id
    }

    /// Clears what a finished request held, when `epoch` is still the current one.
    pub(super) fn finish_request(&mut self, epoch: u64) -> bool {
        if self.epoch != epoch {
            return false;
        }
        self.looking = false;
        self.running = false;
        self.cancelling = false;
        self.progress = RunProgress::default();
        self.stage_text.clear();
        self.fraction = 0.0;
        true
    }
}

/// Ends a preview if one is on the stone: `true` when one was, so the view draws the design again.
#[must_use]
pub(super) const fn end_preview(rt: &mut Runtime) -> bool {
    rt.previewed.take().is_some()
}

thread_local! {
    /// The Paths view's state; every reader and writer runs on the UI thread.
    static RUNTIME: RefCell<Runtime> = RefCell::new(Runtime::default());
}

/// Runs `f` on the Paths view's runtime state.
pub(super) fn with_rt<R>(f: impl FnOnce(&mut Runtime) -> R) -> R {
    RUNTIME.with(|cell| f(&mut cell.borrow_mut()))
}

/// The form `model` holds, as plain values.
pub(super) fn read_form(model: &PathsModel<'_>) -> FormValues {
    FormValues {
        size: model.get_size(),
        tilt_rating: model.get_tilt_rating(),
        switches: Switches::ALL_ON
            .with(Switch::AddFacets, model.get_add_facets())
            .with(Switch::RemoveOrMerge, model.get_remove_or_merge())
            .with(
                Switch::ChangeTableAndCrown,
                model.get_change_table_and_crown(),
            )
            .with(Switch::KeepOutline, model.get_keep_outline())
            .with(Switch::KeepMeetPoints, model.get_keep_meet_points()),
        block: model.get_block(),
        max_paths: model.get_max_paths(),
        seeds_text: model.get_seeds_text().to_string(),
        refine_text: model.get_refine_text().to_string(),
        steps_text: model.get_steps_text().to_string(),
        seed_text: model.get_seed_text().to_string(),
    }
}

/// The opening event of the sensing stage: "Looking at the design...".
pub(super) const fn sensing_event() -> ExploreProgress {
    ExploreProgress {
        stage: ExploreStage::Sensing,
        family: None,
        done: 0,
        total: 1,
        step: 1,
        steps: 1,
    }
}
