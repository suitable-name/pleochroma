//! The plan's progress: the bar bands of each plan path, the stage state machine driven by
//! the core's progress events and hints, and the progress and result lines it words.
//!
//! No clock is read here: the time left is passed in, in seconds. The parallel stages report
//! from several threads at once, so the state machine counts events instead of trusting the
//! `done` figure of any single one, and the fraction never moves back.

#[cfg(test)]
mod tests;

use super::texts::group_thousands;
use pleochroma_cut_core::rough_plan::{CutOrder, FitStage, PlanHint, PlanPath, REFINE_TOP};

pub use pleochroma_cut_core::rough_plan::PlanProgress as PlanProgressEvent;

/// The share of the progress bar the scan occupies when it has anything to do; the planning
/// stages use the rest.
pub const SCAN_BAND: f32 = 0.35;

/// How many cut orders the plan runs.
pub const ORDER_COUNT: usize = CutOrder::ALL.len();

/// The stage number before any event arrived.
const STAGE_NONE: u32 = 0;
/// The stage number of the design pruning.
const STAGE_PARETO: u32 = 1;
/// The stage number of the piece-table sizing.
const STAGE_GRID: u32 = 2;
/// The stage number of the cut-order DPs.
const STAGE_DP: u32 = 3;
/// The stage number of the leave-one-out alternatives and their own tables and DPs.
const STAGE_ALTERNATIVES: u32 = 4;
/// The stage number of the single-design pass.
const STAGE_UNIFORM: u32 = 5;
/// The stage number of the refinement.
const STAGE_REFINE: u32 = 6;
/// The stage number of a refused planner thread.
const STAGE_LANE_FAILED: u32 = 7;

/// The stage number of the screening sub-stage of fitting.
const FIT_STAGE_SCREEN: u32 = 8;
/// The stage number of the exact search sub-stage of fitting.
const FIT_STAGE_EXACT: u32 = 9;
/// The stage number of the polishing sub-stage of fitting.
const FIT_STAGE_POLISH: u32 = 10;

/// The stage number of a fit sub-stage.
const fn fit_stage_number(stage: FitStage) -> u32 {
    match stage {
        FitStage::Screen => FIT_STAGE_SCREEN,
        FitStage::Exact => FIT_STAGE_EXACT,
        FitStage::Polish => FIT_STAGE_POLISH,
    }
}

/// The line under the progress bar while a plan runs.
///
/// It names how many layouts the plan has found so far and the weight of the best, then
/// the time left when the run has a time limit ("6 layouts so far · best 29.43 ct · 1:40
/// left"). Empty when the plan has nothing to say yet. `left_secs` is the time left in
/// seconds (see [`PlanProgress::line`]).
#[must_use]
pub fn best_so_far_text(layouts: usize, best_ct: f64, left_secs: Option<f64>) -> String {
    let mut parts = Vec::new();
    if layouts > 0 {
        let plural = if layouts == 1 { "" } else { "s" };
        parts.push(format!("{layouts} layout{plural} so far"));
        parts.push(format!("best {best_ct:.2} ct"));
    }
    if let Some(left) = left_secs {
        parts.push(format!("{} left", remaining_secs_text(left)));
    }
    let text = parts.join(" \u{b7} ");
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + chars.as_str()
    })
}

/// The time left as shown next to the progress: `45 s` under a minute, else `m:ss`. Rounded
/// up, so it never reads `0 s` while the plan still runs.
fn remaining_secs_text(left_secs: f64) -> String {
    let secs = pleochroma::cast::f64_to_u64(left_secs.max(0.0).ceil());
    if secs < 60 {
        format!("{secs} s")
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

/// A stretch of the progress bar: `start + len * t` for `t` in `0..=1`.
#[derive(Debug, Clone, Copy)]
pub struct Span {
    /// Where the stretch begins on the bar, in `0..=1`.
    pub start: f32,
    /// Its length along the bar.
    pub len: f32,
}

impl Span {
    /// A stretch beginning at `start` with length `len`.
    #[must_use]
    pub const fn new(start: f32, len: f32) -> Self {
        Self { start, len }
    }

    /// The position of `t` (`0..=1`) inside the stretch.
    #[must_use]
    pub const fn at(self, t: f32) -> f32 {
        self.len.mul_add(t, self.start)
    }
}

/// Where each planning stage sits on the bar (after the scan's share).
#[derive(Debug, Clone, Copy)]
pub struct Bands {
    /// Sizing the pieces.
    pub grid: Span,
    /// The cut orders.
    pub dp: Span,
    /// The leave-one-out alternatives.
    pub alternatives: Span,
    /// The single-design layouts.
    pub uniform: Span,
    /// The refinement.
    pub refine: Span,
    /// Screening, exact search, polish.
    pub fit: [Span; 3],
}

/// The plain block runs its legacy stages first and the single-stone fit last.
const PLAIN_BANDS: Bands = Bands {
    grid: Span::new(0.02, 0.10),
    dp: Span::new(0.12, 0.38),
    alternatives: Span::new(0.50, 0.10),
    uniform: Span::new(0.60, 0.04),
    refine: Span::new(0.64, 0.08),
    fit: [
        Span::new(0.72, 0.08),
        Span::new(0.80, 0.10),
        Span::new(0.90, 0.10),
    ],
};

/// A shaped rough fits the single stones between the alternatives and the uniform pass.
const SHAPED_BANDS: Bands = Bands {
    grid: Span::new(0.02, 0.23),
    dp: Span::new(0.25, 0.30),
    alternatives: Span::new(0.55, 0.10),
    fit: [
        Span::new(0.65, 0.05),
        Span::new(0.70, 0.07),
        Span::new(0.77, 0.05),
    ],
    uniform: Span::new(0.82, 0.06),
    refine: Span::new(0.88, 0.12),
};

/// The bar layout of `path`.
#[must_use]
pub const fn bands_for(path: PlanPath) -> &'static Bands {
    match path {
        PlanPath::PlainBlock => &PLAIN_BANDS,
        PlanPath::Shaped => &SHAPED_BANDS,
    }
}

/// `done / total` in `0..=1` (`0` for an empty total).
#[must_use]
pub fn ratio(done: usize, total: usize) -> f32 {
    (done as f32 / total.max(1) as f32).clamp(0.0, 1.0)
}

const fn stage_index(stage: FitStage) -> usize {
    match stage {
        FitStage::Screen => 0,
        FitStage::Exact => 1,
        FitStage::Polish => 2,
    }
}

/// The progress state of one plan run: which stage it is in, its monotone share of the
/// planning part of the bar, and what the cut orders found so far.
///
/// Feed it every [`PlanProgressEvent`] through [`PlanProgress::on_event`] and every
/// [`PlanHint`] through [`PlanProgress::on_hint`]; the caller maps [`PlanProgress::fraction`]
/// onto its bar (after [`SCAN_BAND`] when a scan ran) and shows [`PlanProgress::line`].
#[derive(Debug, Clone)]
pub struct PlanProgress {
    /// Where this plan path's stages sit on the bar.
    bands: &'static Bands,
    grid_total: usize,
    grid_steps: usize,
    dp_total: usize,
    dp_steps: usize,
    /// Set by the first `Alternatives` event. From then on the `Grid` and `Dp` events belong
    /// to a leave-one-out round (each builds its own tables and runs its own DP), not to the
    /// first piece-table and cut-order stages.
    alternatives_seen: bool,
    /// `done` of the last `Alternatives` event.
    alternatives_done: usize,
    /// `total` of the last `Alternatives` event.
    alternatives_total: usize,
    orders_done: usize,
    refines: usize,
    fit_total: [usize; 3],
    fit_done: [usize; 3],
    /// The highest fraction reached so far.
    high: f32,
    /// How many layouts the cut orders found (see [`PlanHint::Found`]).
    found_layouts: usize,
    /// The weight of the heaviest of them.
    found_best_ct: f64,
    /// The last stage line.
    stage_line: String,
    /// The stage number of the last event.
    stage_number: u32,
    /// Set by a `LaneSpawnFailed` event.
    lane_failed: bool,
}

impl PlanProgress {
    /// A fresh progress state for a plan of `path`.
    #[must_use]
    pub const fn new(path: PlanPath) -> Self {
        Self {
            bands: bands_for(path),
            grid_total: 1,
            grid_steps: 0,
            dp_total: 1,
            dp_steps: 0,
            alternatives_seen: false,
            alternatives_done: 0,
            alternatives_total: 1,
            orders_done: 0,
            refines: 0,
            fit_total: [1, 1, 1],
            fit_done: [0, 0, 0],
            high: 0.0,
            found_layouts: 0,
            found_best_ct: 0.0,
            stage_line: String::new(),
            stage_number: STAGE_NONE,
            lane_failed: false,
        }
    }

    /// Records one progress event: its stage line, its share of the planning bar and the
    /// stage number.
    pub fn on_event(&mut self, event: &PlanProgressEvent) {
        let (line, within, number) = self.describe(event);
        self.stage_line = line;
        self.stage_number = number;
        let within = if within.is_nan() {
            0.0
        } else {
            within.clamp(0.0, 1.0)
        };
        if within > self.high {
            self.high = within;
        }
    }

    /// Records one hint of the work ahead.
    pub fn on_hint(&mut self, hint: &PlanHint) {
        match *hint {
            PlanHint::Found { layouts, best_ct } => {
                self.found_layouts = layouts;
                let positive = if best_ct > 0.0 { best_ct } else { 0.0 };
                if positive > self.found_best_ct {
                    self.found_best_ct = positive;
                }
            }
            PlanHint::Grid(total) => self.grid_total = total.max(1),
            PlanHint::Dp(total) => self.dp_total = total.max(1),
            PlanHint::Fit(stage, total) => {
                self.fit_total[stage_index(stage)] = total.max(1);
            }
            PlanHint::OrderFinished => self.orders_done += 1,
            // A hint without an effect on the progress line.
            _ => {}
        }
    }

    /// The stage line and the position inside the planning share (`0..=1`) of `event`, with
    /// the stage number it belongs to.
    fn describe(&mut self, event: &PlanProgressEvent) -> (String, f32, u32) {
        match *event {
            PlanProgressEvent::Pareto => {
                ("Planning: pruning designs".to_string(), 0.0, STAGE_PARETO)
            }
            PlanProgressEvent::Grid { .. } | PlanProgressEvent::Dp { .. }
                if self.alternatives_seen =>
            {
                let (line, within) = self.alternatives_line();
                (line, within, STAGE_ALTERNATIVES)
            }
            PlanProgressEvent::Grid { .. } => {
                self.grid_steps += 1;
                let total = self.grid_total;
                (
                    "Planning: sizing the pieces".to_string(),
                    self.bands.grid.at(ratio(self.grid_steps, total)),
                    STAGE_GRID,
                )
            }
            PlanProgressEvent::Dp { .. } => {
                self.dp_steps += 1;
                let total = self.dp_total;
                let finished = self.orders_done.min(ORDER_COUNT);
                (
                    format!("Planning: cut orders ({finished} of {ORDER_COUNT} finished)"),
                    self.bands.dp.at(ratio(self.dp_steps, total)),
                    STAGE_DP,
                )
            }
            PlanProgressEvent::Alternatives { done, total } => {
                self.alternatives_done = done;
                self.alternatives_total = total;
                self.alternatives_seen = true;
                let (line, within) = self.alternatives_line();
                (line, within, STAGE_ALTERNATIVES)
            }
            PlanProgressEvent::Uniform { done, total } => (
                "Planning: single-design layouts".to_string(),
                self.bands.uniform.at(ratio(done, total)),
                STAGE_UNIFORM,
            ),
            PlanProgressEvent::Refine => {
                self.refines += 1;
                (
                    "Refining".to_string(),
                    self.bands.refine.at(ratio(self.refines, REFINE_TOP)),
                    STAGE_REFINE,
                )
            }
            PlanProgressEvent::Fit { stage, done, .. } => self.describe_fit(stage, done),
            PlanProgressEvent::LaneSpawnFailed => {
                self.lane_failed = true;
                (
                    "Planning: a planner thread could not be started".to_string(),
                    0.0,
                    STAGE_LANE_FAILED,
                )
            }
        }
    }

    /// The alternatives stage at the last `Alternatives` event: the round's own `Grid` and
    /// `Dp` events show the same line and the same bar position, never an earlier stage.
    fn alternatives_line(&self) -> (String, f32) {
        (
            format!(
                "Planning: alternatives {} / {}",
                self.alternatives_done, self.alternatives_total
            ),
            self.bands
                .alternatives
                .at(ratio(self.alternatives_done, self.alternatives_total)),
        )
    }

    /// A fit event: `done > 0` means one more design finished the stage in some lane.
    fn describe_fit(&mut self, stage: FitStage, done: usize) -> (String, f32, u32) {
        let index = stage_index(stage);
        if done > 0 {
            self.fit_done[index] += 1;
        }
        let finished = self.fit_done[index];
        let total = self.fit_total[index].max(1);
        let finished = finished.min(total);
        let verb = ["screening", "exact search", "polishing"][index];
        (
            format!(
                "Fitting single stones: {verb} {} / {}",
                group_thousands(finished),
                group_thousands(total)
            ),
            self.bands.fit[index].at(ratio(finished, total)),
            fit_stage_number(stage),
        )
    }

    /// The share of the planning part of the bar reached so far, `0..=1`, never falling.
    #[must_use]
    pub const fn fraction(&self) -> f32 {
        self.high
    }

    /// The stage number of the last event: a different number means a new stage.
    #[must_use]
    pub const fn stage(&self) -> u32 {
        self.stage_number
    }

    /// The stage line with the time left in seconds appended ("... - 1:40 left") when
    /// `left_secs` is given; the plain stage line otherwise.
    #[must_use]
    pub fn line(&self, left_secs: Option<f64>) -> String {
        let Some(left_secs) = left_secs else {
            return self.stage_line.clone();
        };
        format!(
            "{} - {} left",
            self.stage_line,
            remaining_secs_text(left_secs)
        )
    }

    /// How many layouts the cut orders found so far.
    #[must_use]
    pub const fn found_layouts(&self) -> usize {
        self.found_layouts
    }

    /// The weight of the heaviest layout the cut orders found so far, in carat.
    #[must_use]
    pub const fn found_best_carat(&self) -> f64 {
        self.found_best_ct
    }

    /// Whether the core reported that the system refused a planner thread.
    #[must_use]
    pub const fn lane_spawn_failed(&self) -> bool {
        self.lane_failed
    }
}
