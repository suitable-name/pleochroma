//! The one planner pipeline: [`plan_with`] runs the plain-block and the shaped plan, stage
//! by stage, on up to `lanes` scoped threads, and every entry point is a caller of it.
//!
//! The stages and their order are the same for any lane count: the tables, the six cut orders,
//! the design-cap chain, the leave-one-out alternatives, with a cap of one design the
//! single-design DPs (a larger cap branches the chain), the single-stone fits, the equal-cell
//! pass, the refinement and the final ranking. Only the independent work inside a stage is
//! spread over lanes; its parts are merged in a fixed order, so the layouts are bitwise the same
//! for every lane count. [`plan`](super::plan::plan) is `plan_with` on one lane, which spawns
//! nothing, and [`plan_rough`](super::plan_rough) is the plain half of it.
//!
//! What a caller adds is a [`PlanHooks`]: it sees the progress events (on the calling thread),
//! the [`PlanHint`]s that announce the work ahead, and says when to stop (a cancel, or a time
//! limit that returns the layouts found so far).

mod fit_lanes;
mod plain;
mod shaped;
mod stages;
#[cfg(test)]
mod tests_hooks;
#[cfg(test)]
mod tests_lanes;
#[cfg(test)]
mod tests_stages;
#[cfg(test)]
mod tests_support;

use std::{
    collections::BTreeMap,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use super::{
    CandidateDesign, CutOrder, FitStage, PlanInput, PlanPath, PlanProgress, PlanSettings,
    RoughBlock, RoughLayout,
    orientation::{ResolvedRule, apply_suggested_poses},
    pareto::sanitize,
};

/// DP ticks the plain planner reports per cell of the first cut axis and order.
const PLAIN_TICKS_PER_CELL: usize = 1;

/// DP ticks the shaped planner reports per cell of the first cut axis and order.
const SHAPED_TICKS_PER_CELL: usize = 2;

/// What a caller gives [`plan_with`] to follow and steer a plan.
///
/// The hooks are shared by reference across the plan's lanes, so every method takes `&self`.
pub trait PlanHooks: Sync {
    /// Records a progress event. Called on the thread that called [`plan_with`] (a lane's events
    /// are forwarded to it), except for the events of the refinement's stop test, see
    /// [`PlanHooks::should_stop`]. Returns `false` when the plan should stop.
    fn event(&self, event: PlanProgress) -> bool;

    /// Records an expectation or a completed unit of parallel work. May be called from any lane.
    /// A caller without a progress bar ignores it.
    fn hint(&self, _hint: PlanHint) {}

    /// Whether the plan should stop now: the user cancelled or the time limit has passed. May be
    /// called from any lane, as often as a stage likes (the refinement asks before every
    /// boundary), so a stop ends it inside one layout. Unlike [`PlanHooks::event`] it need not
    /// report anything, so asking it does not have to move a progress bar.
    fn should_stop(&self) -> bool;

    /// Starts the clock of a time limit. The pipeline calls it once per search, for a rough with a
    /// mesh only: `job::obeys_time_limit` says which plans that are. Hooks without a limit ignore it.
    fn arm_deadline(&self) {}

    /// Whether the time limit (and not a cancel) stopped the plan. When it did, a plan stopped
    /// inside a stage after its six cut orders returns the layouts found so far (ranked, not
    /// refined) and not `None`. Hooks without a time limit answer `false`.
    fn time_stopped(&self) -> bool;

    /// Whether the plan ended because the operating system refused a planner thread (it was told
    /// [`PlanProgress::LaneSpawnFailed`]) and not because of a cancel. `plan_with` gives `None`
    /// for both; a caller that shows the user why the plan ended asks this. Hooks of a plan
    /// that runs on one lane answer `false`: no thread is started then.
    fn lane_spawn_failed(&self) -> bool;
}

/// What the plan tells its [`PlanHooks`] about the work ahead.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum PlanHint {
    /// The six cut orders found `layouts` layouts, the heaviest of them `best_ct` carat.
    Found {
        /// How many layouts the cut orders found.
        layouts: usize,
        /// The weight of the heaviest of them.
        best_ct: f64,
    },
    /// The piece-table stages will report this many `Grid` events in all.
    Grid(usize),
    /// The cut-order DPs will report this many `Dp` ticks in all.
    Dp(usize),
    /// A fit stage will report this many designs in all (over every lane).
    Fit(FitStage, usize),
    /// One cut order's DP has returned.
    OrderFinished,
    /// The shaped grid has fewer cells than the rough's size asks for: the DP cuts at multiples
    /// of the cell, and only the refinement moves a cut off the grid. Sent once per shaped
    /// plan, right after the grid is chosen, and only when it is capped. A caller may ignore
    /// it.
    ResolutionCapped {
        /// The cell counts the rough's size asks for.
        asked: [usize; 3],
        /// The cell counts of the grid the plan uses.
        cells: [usize; 3],
    },
}

/// [`PlanHooks`] over a callback: the hooks of [`plan`](super::plan::plan) and
/// [`plan_rough`](super::plan_rough).
///
/// The callback sits behind a lock, so lanes can share it; once it has answered `false` every
/// later event and stop test answers `false` too, without calling it again. The stop test is the
/// event stream's `Refine` event: the refinement asks it before every boundary, so a cancel is
/// seen inside one layout's refinement and not only between layouts.
pub struct CallbackHooks<'a> {
    callback: Mutex<&'a mut (dyn FnMut(PlanProgress) -> bool + Send)>,
    latched: AtomicBool,
    spawn_failed: AtomicBool,
}

impl<'a> CallbackHooks<'a> {
    /// Hooks that report to `callback`.
    pub fn new(callback: &'a mut (dyn FnMut(PlanProgress) -> bool + Send)) -> Self {
        Self {
            callback: Mutex::new(callback),
            latched: AtomicBool::new(false),
            spawn_failed: AtomicBool::new(false),
        }
    }
}

impl PlanHooks for CallbackHooks<'_> {
    fn event(&self, event: PlanProgress) -> bool {
        if event == PlanProgress::LaneSpawnFailed {
            self.spawn_failed.store(true, Ordering::Relaxed);
        }
        if self.latched.load(Ordering::Relaxed) {
            return false;
        }
        let go_on = (**self.callback.lock().unwrap_or_else(PoisonError::into_inner))(event);
        if !go_on {
            self.latched.store(true, Ordering::Relaxed);
        }
        go_on
    }

    fn should_stop(&self) -> bool {
        !self.event(PlanProgress::Refine)
    }

    /// A callback has no time limit.
    fn time_stopped(&self) -> bool {
        false
    }

    fn lane_spawn_failed(&self) -> bool {
        self.spawn_failed.load(Ordering::Relaxed)
    }
}

/// Executes the complete planning pipeline for `input` on up to `lanes` threads.
///
/// Dispatches to the plain-block or the shaped path by the model's geometry and returns up to 10
/// ranked layouts ([`FINAL_TOP`](super::FINAL_TOP)), as [`plan`](super::plan::plan) documents
/// (it is this function on one lane). The result never depends on `lanes`, on the order of
/// `input.designs`, or on a design the planner cannot use: the catalogue is sanitised once, here.
///
/// `None` when `hooks` stopped the plan (and the time limit did not: when
/// [`PlanHooks::time_stopped`] is true a plan stopped after its cut orders returns the layouts
/// found so far). Invalid settings, an invalid or empty model, no valid design or a rough too
/// small for any stone give `Some(Vec::new())`. The layouts take the pose the search valued
/// each stone at (`apply_suggested_poses`).
pub fn plan_with(
    input: &PlanInput<'_>,
    lanes: usize,
    hooks: &dyn PlanHooks,
) -> Option<Vec<RoughLayout>> {
    run_plan(
        input,
        lanes,
        hooks,
        #[cfg(test)]
        None,
    )
}

/// [`plan_with`] with, in tests, an optional cap on the shaped piece table's entries.
pub(super) fn run_plan(
    input: &PlanInput<'_>,
    lanes: usize,
    hooks: &dyn PlanHooks,
    #[cfg(test)] piece_cap: Option<usize>,
) -> Option<Vec<RoughLayout>> {
    if input.settings.validate().is_err() {
        return Some(Vec::new());
    }
    let clean = sanitize(input.designs);
    let mut layouts = match input.path() {
        PlanPath::PlainBlock => plain::plan_plain_block(input, &clean, lanes, hooks),
        PlanPath::Shaped => shaped::plan_shaped(
            input,
            &clean,
            lanes,
            hooks,
            #[cfg(test)]
            piece_cap,
        ),
    }?;
    // The search valued each stone at the best box pose of its rule; take that pose.
    for layout in &mut layouts {
        apply_suggested_poses(layout, input.designs);
    }
    Some(layouts)
}

/// The plain half of the pipeline on a bare block: what [`plan_rough`](super::plan_rough) is.
pub(super) fn plan_block_standalone(
    rough: &RoughBlock,
    settings: &PlanSettings,
    designs: &[CandidateDesign],
    on_progress: &mut (dyn FnMut(PlanProgress) -> bool + Send),
) -> Option<Vec<RoughLayout>> {
    if settings.validate().is_err() || rough.validate().is_err() {
        return Some(Vec::new());
    }
    let clean = sanitize(designs);
    plain::plain_layouts(rough, settings, &clean, 1, &CallbackHooks::new(on_progress))
}

/// Tells `hooks` what the six cut orders found: how many layouts and the weight of the heaviest,
/// which a window shows under its progress bar while the rest of the plan runs.
fn note_found(hooks: &dyn PlanHooks, layouts: &[RoughLayout]) {
    let best_ct = layouts
        .iter()
        .map(|layout| layout.total_carat)
        .fold(0.0_f64, f64::max);
    hooks.hint(PlanHint::Found {
        layouts: layouts.len(),
        best_ct,
    });
}

/// The DP ticks of all six orders on `cells`.
fn dp_ticks(cells: [usize; 3], ticks_per_cell: usize) -> usize {
    CutOrder::ALL
        .iter()
        .map(|order| ticks_per_cell * cells[order.axes()[0]])
        .sum()
}

/// How many times an order's DP can report its ticks: once without a stone cap, twice with one
/// (the free DP, then the count DP when the free optimum holds more stones than the cap).
/// The announced total counts both passes, so a cap that does not bind leaves the second pass
/// out and the progress stops short of the end of the DP band; it moves on at the next stage and
/// is never taken back.
fn dp_passes(settings: &PlanSettings) -> usize {
    1 + usize::from(settings.stone_cap().is_some())
}

/// The rule of every design that has one, by entry id.
pub(super) fn rules_by_design(designs: &[CandidateDesign]) -> BTreeMap<i64, ResolvedRule> {
    designs
        .iter()
        .filter_map(|design| design.orientation.map(|rule| (design.entry_id, rule)))
        .collect()
}

/// What a stage that returned `None` means: the time limit stopped the plan (the layouts found
/// so far, built by `partial`) or the user cancelled (`None`).
fn stopped_layouts(
    hooks: &dyn PlanHooks,
    partial: impl FnOnce() -> Vec<RoughLayout>,
) -> Option<Vec<RoughLayout>> {
    hooks.time_stopped().then(partial)
}
