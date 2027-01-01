//! Angle sweeps: one tier's angle over a range, every angle solved and scored.
//!
//! A cutter who wants to know "what does 40.5 degrees do to this pavilion compared
//! with 41.5?" sweeps that tier: the design is cloned once per angle, the tier is set
//! to it (the tiers whose angles follow a relation are re-evaluated on the clone, like
//! every real edit), the clone is solved, checked and scored, and the figures come back
//! as a table. The score is the same cheap one Optimize searches with (table-up
//! brilliance, windowing, extinction, fire and scintillation under the grading tray),
//! plus the yield and the manufacturability count. Tilt Performance averages are opt-in.
//! Each row adds a 721-pose sweep, about 29.5 s on the 16-thread Linux reference run.
//! When several row workers are active, each traces its own row on one thread.
//!
//! - [`plan_sweep`] turns a [`SweepRange`] into the angles to try and refuses what
//!   cannot be swept (a driven, flat or vertical tier, a range too flat or too steep, a
//!   step below [`MIN_SWEEP_STEP_DEG`], more than [`MAX_SWEEP_STEPS`] angles). It never
//!   solves, so a dialog can call it on every keystroke.
//! - [`sweep_tier_angle`] runs the plan: pure, cancellable (a [`SweepOutcome`] with the
//!   rows finished so far and `cancelled` set), parallel over the angles (the rows come
//!   back in angle order whatever the number of workers). The current angle is always a
//!   row, and it is scored first, so a stopped sweep keeps its baseline.
//! - [`sweep_csv`] writes the rows as CSV (angles as magnitudes, like the table);
//!   [`best_flags`], [`chart_path`] and [`nearest_row`] are what a table and a chart need
//!   on top of the rows.
//! - [`apply_sweep_angle`] makes a row's angle the tier's real angle, as one undo step
//!   (the relations follow in the same step).
//! - [`dialog`]: what the Angle Sweep dialog shows and decides (form, rows, readout, texts),
//!   for the desktop and the browser.
//! - [`dialog2d`]: what the Two Tiers mode shows and decides.
//! - [`heatmap`]: the heat map and its legend as RGBA pixels.
//!
//! # Magnitudes and signs
//!
//! A person works in magnitudes: "39 to 43 degrees" for a pavilion tier, whose side of
//! the girdle comes from the tier itself. The range is therefore read as magnitudes (a
//! sign typed in front is ignored), the angles run from the flattest to the steepest, and
//! every figure shown to a person is a magnitude. Inside, the engine keeps the stored
//! signed convention: a pavilion row carries its negative angle, because that is what
//! [`apply_sweep_angle`] and the design file take.
//!
//! The work runs on threads natively: the calling thread is always one worker and up to
//! `workers - 1` more are started best effort, so a thread the OS refuses leaves the work
//! to the others. On `wasm32-unknown-unknown`, which cannot spawn one, it runs inline in
//! the same order, so the result is identical either way. A panic in a worker stops the
//! sweep and is raised again on the calling thread.
//!
//! The stone is scored with the tools of its concave tiers (the stone the Compare window
//! draws): the table-up figures and the tilt averages are those of the carved stone. A
//! design without concave tiers is measured on its flat facets.

mod chart;
mod csv;
pub mod dialog;
pub mod dialog2d;
mod form;
pub mod heatmap;
mod metric;
mod rows;
mod score;
#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_concave;
#[cfg(test)]
mod tests_figures;
#[cfg(test)]
mod tests_material;
#[cfg(test)]
mod tests_plan;
#[cfg(test)]
mod tests_run;
#[cfg(test)]
mod tests_scheduling;
#[cfg(test)]
mod tests_supplied;
#[cfg(test)]
mod tests_two_tier;
#[cfg(test)]
mod tests_workers;
mod two_tier;
mod workers;

pub use chart::{
    chart_path, chart_x_percent, current_x_percent, hover_text, nearest_row, series_range_text,
};
pub use csv::sweep_csv;
pub use dialog::{
    CSV_COPIED, Checked, DASH_PX, DEFAULT_PLOT_PX, DEFAULT_SHOWN, DESIGN_MOVED_ON, Fields, GAP_PX,
    NOTHING_TO_SWEEP, Opening, Pick, READOUT_HINT, RowStep, SAVE_CSV_TITLE, SweepCellView,
    SweepColumnView,
    SweepDialog, SweepLegendView, SweepPathView, SweepRowView, TIER_GONE, TierChoice, USE_LABEL,
    angle_used_text, axis_labels, chart_x, check, choice_label, column_views, columns_of,
    combo_index_of, csv_file_name, dash_path, default_choice, default_fields, finished_status,
    followed, form_notice, is_dashed, left_out_notice, legend_views, open, path_views, readout,
    refine_combos, result_title, retier, running_status, status_label, table_views, tier_choices,
    use_label, use_refusal,
};
pub use dialog2d::{
    Checked2d, HeatView, NO_CHANGE, NOT_SHOWN, Pick2d, READOUT_HINT_2D, REFINE_TIMES_FINER,
    Readout, STOPPING, SWEEP_STOPPED_UNEXPECTEDLY, SavedForm, TILT_CONFIRM_CELLS, TwoTierDialog,
    axis_fields, axis_label, cell_figures, center_of, check_2d, csv_file_name_2d, csv_saved_text,
    default_b_choice, default_fields_2d, figure_label, figures_of,
    heat_view, legend_texts, needs_tilt_confirm, pair_used_text, refusal_text, tilt_question,
};
pub use form::{
    DEFAULT_SWEEP_HALF_RANGE_DEG, DEFAULT_SWEEP_STEP_DEG, HALF_RANGE_2D_DEG, RANGE_FLOOR_2D_DEG,
    default_down_tier, default_range, default_range_2d, default_sweep_tier, estimate_seconds,
    format_angle_input, format_duration_estimate, nudged_angle, parse_sweep_range, plan_summary,
};
pub use heatmap::{
    CellFigure, MAX_MAP_HEIGHT, MAX_MAP_WIDTH, Pixels, best_index, cell_at, legend_pixels, plateau,
    render, value_range,
};
pub use metric::{BestFlags, SweepMetric, best_flags, best_flags_of};
pub use score::{
    Cancelled, NoStoneReason, ScoreOutcome, ScoredDesign, score_design, score_design_with_profiles,
    score_prepared_design_with_profiles,
};
pub use two_tier::{
    MAX_SWEEP_CELLS, Sweep2dCell, Sweep2dError, Sweep2dOutcome, Sweep2dPlan, SweepApplyError,
    apply_sweep_angles, estimate_seconds_2d, plan_sweep_2d, refine_around, sweep_two_tier_angles,
    sweep2d_csv,
};
#[cfg(not(target_arch = "wasm32"))]
pub use workers::MAX_WORKERS;
pub use workers::default_worker_count;

use crate::{EditChange, EditorSession, material_lookup::StoneMaterial, session::SessionEditError};
use pleochroma::{
    color::metrics::{ActiveEnergy, AsetAreaShares, FaceAppearance, HeadLadder, LightBudget},
    geometry::stone_metrics::measure_solid,
};
use pleochroma_cut_core::{ConstraintTier, Design, Edit, EditError, design::snap_noise};
use rows::{note_lost_girdles, set_angles};
use score::{Place, SweepInputs, score_clone};
use std::{fmt, sync::atomic::AtomicBool};
use workers::{active_workers, run_claimed, tilt_threads_for};

/// The most angles one sweep takes, the current one included.
pub const MAX_SWEEP_STEPS: usize = 200;

/// The flattest angle (degrees from flat, either side) a sweep takes.
pub const MIN_SWEEP_ANGLE_DEG: f64 = 0.1;

/// The steepest angle (degrees from flat, either side) a sweep takes; a tier steeper
/// than this is a girdle tier and has no angle to sweep.
pub const MAX_SWEEP_ANGLE_DEG: f64 = 89.9;

/// The smallest step a sweep takes, degrees.
///
/// It is the step a free drag sets an angle by (`manipulate::drag::FREE_ANGLE_STEP_DEG`)
/// and the precision every swept angle is shown with (the table cell, the chart label and
/// the "Use" button), so a finer step would give rows that read the same.
pub const MIN_SWEEP_STEP_DEG: f64 = 0.01;

/// A tier closer to flat than this is a table or a culet.
const FLAT_TIER_DEG: f64 = 1e-9;

/// The nearest grid angle within this distance of the current angle is the current angle.
const CURRENT_MATCH_DEG: f64 = 1e-4;

/// Why a sweep cannot start.
#[derive(Debug, Clone, PartialEq)]
pub enum SweepError {
    /// The tier is not in the design.
    NoSuchTier {
        /// The index asked for.
        tier: usize,
        /// How many tiers the design has.
        tier_count: usize,
    },
    /// The tier's angle follows a relation, so it is not free.
    Driven {
        /// The tier's name for messages.
        tier: String,
        /// Its relation as a cutter reads it.
        relation: String,
    },
    /// The tier is a table or a culet.
    Flat {
        /// The tier's name for messages.
        tier: String,
    },
    /// The tier is a girdle tier (vertical).
    Vertical {
        /// The tier's name for messages.
        tier: String,
    },
    /// A number field could not be read; the text is the whole message.
    BadNumber(String),
    /// The step is zero, negative or not a number.
    StepNotPositive,
    /// The step is below what a sweep takes, so its rows would read the same.
    StepTooSmall {
        /// The smallest step a sweep takes, in degrees.
        min: f64,
    },
    /// An end of the range is too flat or too steep to sweep.
    OutOfBounds {
        /// The angle, in degrees.
        value: f64,
    },
    /// The range holds more angles than a sweep takes.
    TooManySteps {
        /// How many angles the range holds (the current one included).
        steps: usize,
        /// The most a sweep takes.
        max: usize,
    },
}

impl fmt::Display for SweepError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSuchTier { .. } => f.write_str("That tier is not in the design."),
            Self::Driven { tier, relation } => write!(
                f,
                "{tier} follows a relation ({tier} = {relation}), so its angle is not free to \
                 sweep. Sweep a tier it reads instead, or remove the relation."
            ),
            Self::Flat { tier } => write!(
                f,
                "{tier} is flat (a table or a culet), so it has no angle to sweep."
            ),
            Self::Vertical { tier } => write!(
                f,
                "{tier} is a girdle tier (vertical), so it has no angle to sweep."
            ),
            Self::BadNumber(message) => f.write_str(message),
            Self::StepNotPositive => f.write_str("The step must be more than 0."),
            Self::StepTooSmall { min } => write!(f, "The step must be at least {min} degrees."),
            Self::OutOfBounds { value } => write!(
                f,
                "An angle of {:.2} degrees is outside what a sweep takes: between \
                 {MIN_SWEEP_ANGLE_DEG} and {MAX_SWEEP_ANGLE_DEG} degrees from flat.",
                value.abs()
            ),
            Self::TooManySteps { steps, max } => write!(
                f,
                "That is {steps} angles, and a sweep takes at most {max}. Use a larger step \
                 or a shorter range."
            ),
        }
    }
}

impl std::error::Error for SweepError {}

/// The range to sweep, in degrees from flat.
///
/// The ends are magnitudes: `39` to `43` for a pavilion tier, whose side of the girdle
/// comes from the tier. A sign typed in front of an end (`-39`) is ignored, so a signed
/// and an unsigned entry give the same range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SweepRange {
    /// One end of the range.
    pub from_deg: f64,
    /// The other end; either may be the larger.
    pub to_deg: f64,
    /// The distance between angles; a sweep takes at least [`MIN_SWEEP_STEP_DEG`].
    pub step_deg: f64,
}

/// The angles a sweep tries, ready to run: see [`plan_sweep`].
#[derive(Debug, Clone, PartialEq)]
pub struct SweepPlan {
    /// The tier swept.
    pub tier: usize,
    /// Its name for messages and files.
    pub tier_name: String,
    /// Its angle now, signed as the tier stores it.
    pub current_deg: f64,
    /// The step the range was made with, in degrees: the distance between grid angles. The
    /// current angle may sit between two, added as its own row.
    pub step_deg: f64,
    /// Every angle to try, the current one among them, from the flattest to the steepest
    /// (ascending magnitude). Signed as the tier stores them: a pavilion tier's are
    /// negative, so they run `-39`, `-40`, `-41`.
    pub angles: Vec<f64>,
    /// The position of the current angle in `angles`.
    pub current_row: usize,
}

/// Which figures to compute and how many workers to run.
#[derive(Debug, Clone, Copy)]
pub struct SweepOptions {
    /// Also average tilt performance over four axes and 181 angles per axis, sharing
    /// the table-up pose for a total of 721 traces per row.
    pub tilt_average: bool,
    /// How many workers to run: `0` and `1` run everything on the calling thread. The
    /// calling thread is always one worker; the others are started best effort. A
    /// `wasm32` build always runs on the calling thread alone.
    pub workers: usize,
}

impl Default for SweepOptions {
    fn default() -> Self {
        Self {
            tilt_average: false,
            workers: default_worker_count(),
        }
    }
}

/// The tilt performance averaged over the four axes and the 181 angles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TiltAverages {
    /// Mean brilliance, percent.
    pub brilliance_pct: f32,
    /// Mean windowing, percent.
    pub windowing_pct: f32,
    /// Mean extinction, percent.
    pub extinction_pct: f32,
}

/// The figures of one angle that solved and closed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowMetrics {
    /// Table-up brilliance, percent (higher is better).
    pub brilliance_pct: f32,
    /// Table-up windowing, percent (lower is better).
    pub windowing_pct: f32,
    /// Table-up extinction, percent (lower is better).
    pub extinction_pct: f32,
    /// Fire, percent of the light on the face (higher is more fire).
    pub fire_index: f32,
    /// Scintillation, percent.
    pub scintillation_pct: f32,
    /// The finished stone's volume over the rough's, percent; `None` when the rough
    /// has no volume.
    pub yield_pct: Option<f64>,
    /// How many facets vanish or come out very small at this angle.
    pub warning_count: usize,
    /// Whether the stone has a girdle band at this angle.
    pub has_girdle: bool,
    /// The tilt averages, when the sweep asked for them.
    pub tilt: Option<TiltAverages>,
    /// The Zones (ASET-style) shares and Contrast of the table-up view; `None` when the
    /// measurement did not trace them.
    pub aset: Option<AsetAreaShares>,
    /// Brilliance, Glare, Brightness and head shadow of the table-up view; `None` in a row
    /// that is not a rating of a stone, as for the three groups below.
    pub active_energy: Option<ActiveEnergy>,
    /// Where all the light of the table-up view goes.
    pub budget: Option<LightBudget>,
    /// The lit, window and extinct shares of the face, the head's part among them.
    pub appearance: Option<FaceAppearance>,
    /// Brilliance and Glare at the head angles of the ladder, and the comparison skies.
    pub ladder: Option<HeadLadder>,
    /// The share of the light on the face that Fire could not judge, in percent; `None`
    /// where Fire and Scintillation were not asked for, as for the two figures below.
    pub fire_unpaired_pct: Option<f32>,
    /// The mean spread of the returned light in degrees; `None` also where no returned light
    /// has a spread.
    pub fire_spread_deg: Option<f32>,
    /// The mean difference in lightness between opposite views of the rock, 0 to 100.
    pub rock_difference: Option<f32>,
}

/// One angle of a sweep.
#[derive(Debug, Clone, PartialEq)]
pub struct SweepRow {
    /// The angle tried, in degrees, signed as the tier stores it (a pavilion tier's is
    /// negative). Everything shown to a person uses its magnitude.
    pub angle_deg: f64,
    /// Whether this is the design's own angle.
    pub is_current: bool,
    /// The figures; `None` when the angle does not give a stone (see `notes`).
    pub metrics: Option<RowMetrics>,
    /// Plain-English remarks: why the row is invalid, or what to watch at this angle,
    /// including a concave tool that misses the stone or sits inside it.
    pub notes: Vec<String>,
}

impl SweepRow {
    /// Whether the angle gives a stone that was scored.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.metrics.is_some()
    }

    /// The notes as one line.
    #[must_use]
    pub fn notes_text(&self) -> String {
        self.notes.join("; ")
    }
}

/// The rows of a sweep, finished or stopped.
#[derive(Debug, Clone, PartialEq)]
pub struct SweepOutcome {
    /// The tier swept.
    pub tier: usize,
    /// Its name.
    pub tier_name: String,
    /// Its angle when the sweep started.
    pub current_deg: f64,
    /// How many angles the plan held.
    pub requested: usize,
    /// Whether the sweep was stopped before every angle was done.
    pub cancelled: bool,
    /// Whether the rows carry tilt averages.
    pub tilt_average: bool,
    /// The finished rows, in the plan's order: flattest angle first.
    pub rows: Vec<SweepRow>,
}

impl SweepOutcome {
    /// The row of the design's own angle, when it finished.
    #[must_use]
    pub fn current_row(&self) -> Option<&SweepRow> {
        self.rows.iter().find(|row| row.is_current)
    }

    /// How many finished rows are valid.
    #[must_use]
    pub fn valid_count(&self) -> usize {
        self.rows.iter().filter(|row| row.is_valid()).count()
    }
}

/// Why a sweep cannot take a tier, before the tier's name is read for a message.
enum SweepRefusal {
    /// The position is not in the design.
    NoSuchTier {
        /// The index asked for.
        tier: usize,
        /// How many tiers the design has.
        tier_count: usize,
    },
    /// The tier's angle follows a relation.
    Driven {
        /// Its relation as a cutter reads it.
        relation: String,
    },
    /// The tier is a table or a culet.
    Flat,
    /// The tier is a girdle tier (vertical).
    Vertical,
}

/// The tier at `tier` when a sweep can take it whatever the range, or why it cannot: it is
/// not in the design, its angle follows a relation, or it is flat (a table or a culet) or
/// vertical (a girdle). Reads no tier name.
fn sweep_refusal(design: &Design, tier: usize) -> Result<&ConstraintTier, SweepRefusal> {
    let Some(swept) = design.tiers.get(tier) else {
        return Err(SweepRefusal::NoSuchTier {
            tier,
            tier_count: design.tiers.len(),
        });
    };
    if let Some(relation) = design.relation_text(tier) {
        return Err(SweepRefusal::Driven { relation });
    }
    let magnitude = swept.angle_deg.abs();
    if magnitude < FLAT_TIER_DEG {
        return Err(SweepRefusal::Flat);
    }
    if magnitude > MAX_SWEEP_ANGLE_DEG {
        return Err(SweepRefusal::Vertical);
    }
    Ok(swept)
}

/// The tier at `tier` when a sweep can take it whatever the range, or why it cannot as a
/// [`SweepError`]. Only a refusal computes the tier's name.
fn sweepable_tier(design: &Design, tier: usize) -> Result<&ConstraintTier, SweepError> {
    sweep_refusal(design, tier).map_err(|refusal| match refusal {
        SweepRefusal::NoSuchTier { tier, tier_count } => {
            SweepError::NoSuchTier { tier, tier_count }
        }
        SweepRefusal::Driven { relation } => SweepError::Driven {
            tier: crate::tier_label::shown_tier_name(design, tier),
            relation,
        },
        SweepRefusal::Flat => SweepError::Flat {
            tier: crate::tier_label::shown_tier_name(design, tier),
        },
        SweepRefusal::Vertical => SweepError::Vertical {
            tier: crate::tier_label::shown_tier_name(design, tier),
        },
    })
}

/// The tiers of `design` a sweep can take (positions, ascending).
///
/// These are the ones with a free angle on the crown or the pavilion. A table, a culet, a
/// girdle tier and a tier whose angle follows a relation are left out. Listing the tiers
/// computes no tier names: only a refusal names the tier it refuses.
#[must_use]
pub fn sweepable_tiers(design: &Design) -> Vec<usize> {
    (0..design.tiers.len())
        .filter(|&tier| sweep_refusal(design, tier).is_ok())
        .collect()
}

/// Works out the angles of a sweep of `tier` over `range`, and refuses what cannot be
/// swept. Never solves.
///
/// The range is read as magnitudes (a sign on an end is ignored): the angles are
/// `min + k * step` degrees from flat for every `k` that stays within the range, flattest
/// first, each cleaned of float noise (`41.1`, not `41.099999999999994`), and each given
/// the tier's own side of the girdle (a pavilion tier's angles come out negative, as the
/// design stores them). The tier's current angle is added when the grid misses it, so the
/// table always has the design as it is to compare to; the nearest grid angle within
/// 0.0001 degrees of it is the current row.
///
/// # Errors
///
/// [`SweepError::NoSuchTier`], [`SweepError::Driven`] (the tier follows a relation),
/// [`SweepError::Flat`], [`SweepError::Vertical`], [`SweepError::StepNotPositive`],
/// [`SweepError::StepTooSmall`] for a step below [`MIN_SWEEP_STEP_DEG`],
/// [`SweepError::OutOfBounds`] for an end of the range, and [`SweepError::TooManySteps`]
/// for more than [`MAX_SWEEP_STEPS`] angles.
pub fn plan_sweep(
    design: &Design,
    tier: usize,
    range: SweepRange,
) -> Result<SweepPlan, SweepError> {
    let swept = sweepable_tier(design, tier)?;
    let name = crate::tier_label::shown_tier_name(design, tier);
    let current_deg = swept.angle_deg;
    if !(range.step_deg.is_finite() && range.step_deg > 0.0) {
        return Err(SweepError::StepNotPositive);
    }
    if range.step_deg < MIN_SWEEP_STEP_DEG {
        return Err(SweepError::StepTooSmall {
            min: MIN_SWEEP_STEP_DEG,
        });
    }
    for end in [range.from_deg, range.to_deg] {
        if !end.is_finite() || !(MIN_SWEEP_ANGLE_DEG..=MAX_SWEEP_ANGLE_DEG).contains(&end.abs()) {
            return Err(SweepError::OutOfBounds { value: end });
        }
    }
    // The grid is worked out in magnitudes; the tier's side comes back at the end.
    let side = if current_deg.is_sign_negative() {
        -1.0
    } else {
        1.0
    };
    let current_magnitude = current_deg.abs();
    let low = range.from_deg.abs().min(range.to_deg.abs());
    let high = range.from_deg.abs().max(range.to_deg.abs());
    // The count is worked out in floating point first: a tiny step over a wide range
    // must be refused before anything is allocated.
    let grid_count = ((high - low) / range.step_deg + 1e-9).floor() + 1.0;
    let grid_steps = pleochroma::cast::f64_to_usize(grid_count);
    if grid_count >= (MAX_SWEEP_STEPS + 1) as f64 {
        return Err(SweepError::TooManySteps {
            steps: grid_steps,
            max: MAX_SWEEP_STEPS,
        });
    }
    let mut magnitudes: Vec<f64> = (0..grid_steps)
        .map(|k| snap_noise((k as f64).mul_add(range.step_deg, low)))
        .collect();
    let current_row = if let Some(found) = magnitudes
        .iter()
        .enumerate()
        .filter(|(_, magnitude)| (**magnitude - current_magnitude).abs() < CURRENT_MATCH_DEG)
        .min_by(|(_, a), (_, b)| {
            (**a - current_magnitude)
                .abs()
                .total_cmp(&(**b - current_magnitude).abs())
        })
        .map(|(index, _)| index)
    {
        magnitudes[found] = current_magnitude;
        found
    } else {
        let at = magnitudes.partition_point(|magnitude| *magnitude < current_magnitude);
        magnitudes.insert(at, current_magnitude);
        at
    };
    let mut angles: Vec<f64> = magnitudes
        .into_iter()
        .map(|magnitude| side * magnitude)
        .collect();
    // The current row is exactly the angle the tier has, whatever float noise the
    // magnitude carried.
    angles[current_row] = current_deg;
    if angles.len() > MAX_SWEEP_STEPS {
        return Err(SweepError::TooManySteps {
            steps: angles.len(),
            max: MAX_SWEEP_STEPS,
        });
    }
    Ok(SweepPlan {
        tier,
        tier_name: name,
        current_deg,
        step_deg: range.step_deg,
        angles,
        current_row,
    })
}

/// What the workers share while a sweep runs.
struct Shared<'a> {
    design: &'a Design,
    plan: &'a SweepPlan,
    material: &'a StoneMaterial,
    options: &'a SweepOptions,
    /// The rough's volume, for the yield.
    preform_volume: Option<f64>,
    cancel: &'a AtomicBool,
    /// The threads a row's tilt average gets (see [`tilt_threads_for`]).
    tilt_threads: Option<usize>,
}

/// Sweeps the tier of `plan`, solving and scoring each angle on its own clone of `design`.
///
/// Resolve `material` once before the sweep. Each row sizes
/// absorption using its own solved planes and the design's physical girdle width.
///
/// The rows are in the plan's angle order (flattest first) whatever `options.workers` is,
/// and a row is a pure function of its angle, so the result does not depend on the
/// number of workers. The current angle is scored first, so a stopped sweep keeps its
/// baseline row as soon as one row is finished. `progress(done, total)` is called after
/// each finished row, from whichever worker finished it. Setting `cancel` stops the sweep: the rows finished
/// so far come back with [`SweepOutcome::cancelled`] set, and a solve or tilt sweep in
/// flight is abandoned at its next check. The calling thread is always one of the
/// workers. One native sweep worker may use the tracer's pool for tilt averaging. With
/// several sweep workers, each traces its own rows inline. On `wasm32`, both loops run
/// inline. A panic in a worker stops the sweep and is raised again on the calling thread.
#[must_use]
pub fn sweep_tier_angle(
    design: &Design,
    plan: &SweepPlan,
    material: &StoneMaterial,
    options: &SweepOptions,
    cancel: &AtomicBool,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> SweepOutcome {
    let workers = active_workers(plan.angles.len(), options.workers);
    let shared = Shared {
        design,
        plan,
        material,
        options,
        preform_volume: measure_solid(&design.preform.planes()).map(|solid| solid.volume),
        cancel,
        tilt_threads: tilt_threads_for(workers),
    };
    let mut found = run_claimed(
        plan.angles.len(),
        workers,
        Some(plan.current_row),
        cancel,
        progress,
        &|index| evaluate_step(&shared, index),
    );
    found.sort_by_key(|(index, _)| *index);
    let mut rows: Vec<SweepRow> = found.into_iter().map(|(_, row)| row).collect();
    note_lost_girdles(&mut rows);
    SweepOutcome {
        tier: plan.tier,
        tier_name: plan.tier_name.clone(),
        current_deg: plan.current_deg,
        requested: plan.angles.len(),
        cancelled: rows.len() < plan.angles.len(),
        tilt_average: options.tilt_average,
        rows,
    }
}

/// Solves and scores the angle at `index` on a clone of the design; `None` when the sweep
/// was cancelled.
fn evaluate_step(shared: &Shared<'_>, index: usize) -> Option<SweepRow> {
    let angle_deg = *shared.plan.angles.get(index)?;
    let mut row = SweepRow {
        angle_deg,
        is_current: index == shared.plan.current_row,
        metrics: None,
        notes: Vec::new(),
    };
    let mut scratch = shared.design.clone();
    if let Err(message) = set_angles(&mut scratch, &[(shared.plan.tier, angle_deg)]) {
        row.notes.push(message);
        return Some(row);
    }
    match score_clone(
        &scratch,
        shared.material,
        shared.options,
        SweepInputs {
            preform_volume: shared.preform_volume,
            tilt_threads: shared.tilt_threads,
            place: Place::Angle,
        },
        shared.cancel,
        &mut row.notes,
    ) {
        Ok(metrics) => {
            row.metrics = metrics;
            Some(row)
        }
        Err(Cancelled) => None,
    }
}

/// Makes `new_deg` the real angle of `tier`, as one undo step: the tiers whose angles
/// follow a relation to it follow in the same step. `Ok(None)` when the tier already
/// has the angle.
///
/// # Errors
///
/// [`SessionEditError::Edit`] for a tier the design does not have;
/// [`SessionEditError::Driven`] if the tier has come to follow a relation since the
/// sweep ran; [`SessionEditError::Relation`] when a relation cannot be satisfied at
/// the angle. The design is untouched on `Err`.
pub fn apply_sweep_angle(
    session: &mut EditorSession,
    tier: usize,
    new_deg: f64,
) -> Result<Option<EditChange>, SessionEditError> {
    let Some(old_deg) = session.design.tiers.get(tier).map(|t| t.angle_deg) else {
        return Err(SessionEditError::Edit(EditError::at(
            tier,
            session.design.tiers.len(),
        )));
    };
    if (old_deg - new_deg).abs() < 1e-9 {
        return Ok(None);
    }
    session
        .try_apply(Edit::RetargetAngles {
            changes: vec![(tier, old_deg, new_deg)],
        })
        .map(Some)
}
