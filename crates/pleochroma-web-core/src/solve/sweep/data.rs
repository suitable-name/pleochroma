//! The plain-data wire mirrors of the editor's sweep types.
//!
//! Each mirror converts both ways: `From<&EditorType>` turns the editor's value into the
//! wire form and `to_editor` turns it back. Every conversion destructures its source in
//! full, so a field added to the editor's type later fails to compile here instead of
//! being dropped from the wire. Counts travel as `u64`, the way
//! `OptimizeResultData` carries its counts; the `usize` fields convert back with
//! `usize::try_from(..).unwrap_or(usize::MAX)` so a 32-bit browser build stays lossless
//! for every value the editor can produce.

use pleochroma_editor::sweep::{
    RowMetrics, Sweep2dCell, Sweep2dOutcome, Sweep2dPlan, SweepOutcome, SweepPlan, SweepRow,
    TiltAverages,
};
use serde::{Deserialize, Serialize};

use crate::solve::{
    ActiveEnergyData, AsetSharesData, FaceAppearanceData, HeadLadderData, LightBudgetData,
};

/// [`SweepPlan`] as plain data: one tier's angle sweep, ready to run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SweepPlanData {
    /// The tier swept: its position in the design's tiers.
    pub tier: u64,
    /// The tier's name for messages and files.
    pub tier_name: String,
    /// The tier's angle now, signed as the tier stores it.
    pub current_deg: f64,
    /// The step the range was made with, in degrees: the distance between grid angles.
    pub step_deg: f64,
    /// Every angle to try, the current one among them, signed as the tier stores them.
    pub angles: Vec<f64>,
    /// The position of the current angle in `angles`.
    pub current_row: u64,
}

impl From<&SweepPlan> for SweepPlanData {
    fn from(plan: &SweepPlan) -> Self {
        let SweepPlan {
            tier,
            tier_name,
            current_deg,
            step_deg,
            angles,
            current_row,
        } = plan;
        Self {
            tier: u64::try_from(*tier).unwrap_or(u64::MAX),
            tier_name: tier_name.clone(),
            current_deg: *current_deg,
            step_deg: *step_deg,
            angles: angles.clone(),
            current_row: u64::try_from(*current_row).unwrap_or(u64::MAX),
        }
    }
}

impl SweepPlanData {
    /// The editor's plan these fields came from.
    #[must_use]
    pub fn to_editor(&self) -> SweepPlan {
        let Self {
            tier,
            tier_name,
            current_deg,
            step_deg,
            angles,
            current_row,
        } = self;
        SweepPlan {
            tier: usize::try_from(*tier).unwrap_or(usize::MAX),
            tier_name: tier_name.clone(),
            current_deg: *current_deg,
            step_deg: *step_deg,
            angles: angles.clone(),
            current_row: usize::try_from(*current_row).unwrap_or(usize::MAX),
        }
    }
}

/// The [`crate::solve::SolveRequest::AngleSweep`] inputs: the one-tier plan and whether
/// the rows carry the tilt averages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SweepParams {
    /// The tier and its angles, as the dialog's form made the plan.
    pub plan: SweepPlanData,
    /// Whether the rows carry the tilt averages from a 721-pose sweep per row.
    pub tilt_average: bool,
}

/// [`Sweep2dPlan`] as plain data: two tiers' angle grid, ready to run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sweep2dPlanData {
    /// The across tier: its position in the design's tiers.
    pub tier_a: u64,
    /// The across tier's name for messages and files.
    pub tier_a_name: String,
    /// The across tier's angle now, signed as the tier stores it.
    pub current_a_deg: f64,
    /// The across tier's angles, signed as stored, ascending magnitude: the columns.
    pub angles_a: Vec<f64>,
    /// The across step the range was made with, in degrees.
    pub step_a_deg: f64,
    /// The position of the current across angle in `angles_a`.
    pub current_col: u64,
    /// The down tier: its position in the design's tiers.
    pub tier_b: u64,
    /// The down tier's name for messages and files.
    pub tier_b_name: String,
    /// The down tier's angle now, signed as the tier stores it.
    pub current_b_deg: f64,
    /// The down tier's angles, signed as stored, ascending magnitude: the rows.
    pub angles_b: Vec<f64>,
    /// The down step the range was made with, in degrees.
    pub step_b_deg: f64,
    /// The position of the current down angle in `angles_b`.
    pub current_row: u64,
}

impl From<&Sweep2dPlan> for Sweep2dPlanData {
    fn from(plan: &Sweep2dPlan) -> Self {
        let Sweep2dPlan {
            tier_a,
            tier_a_name,
            current_a_deg,
            angles_a,
            step_a_deg,
            current_col,
            tier_b,
            tier_b_name,
            current_b_deg,
            angles_b,
            step_b_deg,
            current_row,
        } = plan;
        Self {
            tier_a: u64::try_from(*tier_a).unwrap_or(u64::MAX),
            tier_a_name: tier_a_name.clone(),
            current_a_deg: *current_a_deg,
            angles_a: angles_a.clone(),
            step_a_deg: *step_a_deg,
            current_col: u64::try_from(*current_col).unwrap_or(u64::MAX),
            tier_b: u64::try_from(*tier_b).unwrap_or(u64::MAX),
            tier_b_name: tier_b_name.clone(),
            current_b_deg: *current_b_deg,
            angles_b: angles_b.clone(),
            step_b_deg: *step_b_deg,
            current_row: u64::try_from(*current_row).unwrap_or(u64::MAX),
        }
    }
}

impl Sweep2dPlanData {
    /// The editor's grid these fields came from.
    #[must_use]
    pub fn to_editor(&self) -> Sweep2dPlan {
        let Self {
            tier_a,
            tier_a_name,
            current_a_deg,
            angles_a,
            step_a_deg,
            current_col,
            tier_b,
            tier_b_name,
            current_b_deg,
            angles_b,
            step_b_deg,
            current_row,
        } = self;
        Sweep2dPlan {
            tier_a: usize::try_from(*tier_a).unwrap_or(usize::MAX),
            tier_a_name: tier_a_name.clone(),
            current_a_deg: *current_a_deg,
            angles_a: angles_a.clone(),
            step_a_deg: *step_a_deg,
            current_col: usize::try_from(*current_col).unwrap_or(usize::MAX),
            tier_b: usize::try_from(*tier_b).unwrap_or(usize::MAX),
            tier_b_name: tier_b_name.clone(),
            current_b_deg: *current_b_deg,
            angles_b: angles_b.clone(),
            step_b_deg: *step_b_deg,
            current_row: usize::try_from(*current_row).unwrap_or(usize::MAX),
        }
    }
}

/// The [`crate::solve::SolveRequest::TwoTierSweep`] inputs: the two-tier grid and
/// whether the cells carry the tilt averages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sweep2dParams {
    /// The two tiers and their angles, as the dialog's form made the grid.
    pub plan: Sweep2dPlanData,
    /// Whether the cells carry the tilt averages from a 721-pose sweep per cell.
    pub tilt_average: bool,
}

/// [`TiltAverages`] as plain data: the tilt performance averaged over the four axes
/// and the 181 angles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TiltAveragesData {
    /// Mean brilliance, percent.
    pub brilliance_pct: f32,
    /// Mean windowing, percent.
    pub windowing_pct: f32,
    /// Mean extinction, percent.
    pub extinction_pct: f32,
}

impl From<&TiltAverages> for TiltAveragesData {
    fn from(averages: &TiltAverages) -> Self {
        let TiltAverages {
            brilliance_pct,
            windowing_pct,
            extinction_pct,
        } = averages;
        Self {
            brilliance_pct: *brilliance_pct,
            windowing_pct: *windowing_pct,
            extinction_pct: *extinction_pct,
        }
    }
}

impl TiltAveragesData {
    /// The editor's averages these fields came from.
    #[must_use]
    pub const fn to_editor(&self) -> TiltAverages {
        let Self {
            brilliance_pct,
            windowing_pct,
            extinction_pct,
        } = self;
        TiltAverages {
            brilliance_pct: *brilliance_pct,
            windowing_pct: *windowing_pct,
            extinction_pct: *extinction_pct,
        }
    }
}

/// [`RowMetrics`] as plain data: the figures of one angle, or pair of angles, that
/// solved and closed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RowMetricsData {
    /// Table-up brilliance, percent (higher is better).
    pub brilliance_pct: f32,
    /// Table-up windowing: the see-through share of the face, percent (lower is better).
    pub windowing_pct: f32,
    /// Table-up extinction: the dark share of the face, percent (lower is better).
    pub extinction_pct: f32,
    /// The fire index (higher is more fire).
    pub fire_index: f32,
    /// Scintillation, percent.
    pub scintillation_pct: f32,
    /// The finished stone's volume over the rough's, percent; `None` when the rough
    /// has no volume.
    pub yield_pct: Option<f64>,
    /// How many facets vanish or come out very small at this angle.
    pub warning_count: u64,
    /// Whether the stone has a girdle band at this angle.
    pub has_girdle: bool,
    /// The tilt averages, when the sweep asked for them.
    pub tilt: Option<TiltAveragesData>,
    /// The Zones (ASET-style) shares and Contrast of the table-up view; `None` when the
    /// measurement did not trace them.
    pub aset: Option<AsetSharesData>,
    /// Brilliance, Glare, Brightness and head shadow of the table-up view.
    pub active_energy: Option<ActiveEnergyData>,
    /// Where all the light of the table-up view goes.
    pub budget: Option<LightBudgetData>,
    /// The lit, window and extinct shares of the face.
    pub appearance: Option<FaceAppearanceData>,
    /// The figures at the head angles of the ladder and under the comparison skies.
    pub ladder: Option<HeadLadderData>,
}

impl From<&RowMetrics> for RowMetricsData {
    fn from(metrics: &RowMetrics) -> Self {
        let RowMetrics {
            brilliance_pct,
            windowing_pct,
            extinction_pct,
            fire_index,
            scintillation_pct,
            yield_pct,
            warning_count,
            has_girdle,
            tilt,
            aset,
            active_energy,
            budget,
            appearance,
            ladder,
            // The wire does not carry these three: the browser's popover has no block
            // "For comparison".
            fire_unpaired_pct: _,
            fire_spread_deg: _,
            rock_difference: _,
        } = metrics;
        Self {
            brilliance_pct: *brilliance_pct,
            windowing_pct: *windowing_pct,
            extinction_pct: *extinction_pct,
            fire_index: *fire_index,
            scintillation_pct: *scintillation_pct,
            yield_pct: *yield_pct,
            warning_count: u64::try_from(*warning_count).unwrap_or(u64::MAX),
            has_girdle: *has_girdle,
            tilt: tilt.as_ref().map(TiltAveragesData::from),
            aset: (*aset).map(AsetSharesData::from_shares),
            active_energy: (*active_energy).map(ActiveEnergyData::from_energy),
            budget: (*budget).map(LightBudgetData::from_budget),
            appearance: (*appearance).map(FaceAppearanceData::from_appearance),
            ladder: (*ladder).map(HeadLadderData::from_ladder),
        }
    }
}

impl RowMetricsData {
    /// The editor's figures these fields came from.
    #[must_use]
    pub fn to_editor(&self) -> RowMetrics {
        let Self {
            brilliance_pct,
            windowing_pct,
            extinction_pct,
            fire_index,
            scintillation_pct,
            yield_pct,
            warning_count,
            has_girdle,
            tilt,
            aset,
            active_energy,
            budget,
            appearance,
            ladder,
        } = self;
        RowMetrics {
            brilliance_pct: *brilliance_pct,
            windowing_pct: *windowing_pct,
            extinction_pct: *extinction_pct,
            fire_index: *fire_index,
            scintillation_pct: *scintillation_pct,
            yield_pct: *yield_pct,
            warning_count: usize::try_from(*warning_count).unwrap_or(usize::MAX),
            has_girdle: *has_girdle,
            tilt: tilt.as_ref().map(TiltAveragesData::to_editor),
            aset: (*aset).map(AsetSharesData::to_shares),
            active_energy: (*active_energy).map(ActiveEnergyData::to_energy),
            budget: (*budget).map(LightBudgetData::to_budget),
            appearance: (*appearance).map(FaceAppearanceData::to_appearance),
            ladder: (*ladder).map(HeadLadderData::to_ladder),
            // The wire does not carry these three: the browser's popover has no block
            // "For comparison".
            fire_unpaired_pct: None,
            fire_spread_deg: None,
            rock_difference: None,
        }
    }
}

/// [`SweepRow`] as plain data: one angle of a sweep.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SweepRowData {
    /// The angle tried, in degrees, signed as the tier stores it (a pavilion tier's is
    /// negative).
    pub angle_deg: f64,
    /// Whether this is the design's own angle.
    pub is_current: bool,
    /// The figures; `None` when the angle does not give a stone (see `notes`).
    pub metrics: Option<RowMetricsData>,
    /// Plain-English remarks: why the row is invalid, or what to watch at this angle.
    pub notes: Vec<String>,
}

impl From<&SweepRow> for SweepRowData {
    fn from(row: &SweepRow) -> Self {
        let SweepRow {
            angle_deg,
            is_current,
            metrics,
            notes,
        } = row;
        Self {
            angle_deg: *angle_deg,
            is_current: *is_current,
            metrics: metrics.as_ref().map(RowMetricsData::from),
            notes: notes.clone(),
        }
    }
}

impl SweepRowData {
    /// The editor's row these fields came from.
    #[must_use]
    pub fn to_editor(&self) -> SweepRow {
        let Self {
            angle_deg,
            is_current,
            metrics,
            notes,
        } = self;
        SweepRow {
            angle_deg: *angle_deg,
            is_current: *is_current,
            metrics: metrics.as_ref().map(RowMetricsData::to_editor),
            notes: notes.clone(),
        }
    }
}

/// [`SweepOutcome`] as plain data: the rows of a one-tier sweep, finished or stopped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SweepOutcomeData {
    /// The tier swept: its position in the design's tiers.
    pub tier: u64,
    /// The tier's name.
    pub tier_name: String,
    /// The tier's angle when the sweep started.
    pub current_deg: f64,
    /// How many angles the plan held.
    pub requested: u64,
    /// Whether the sweep was stopped before every angle was done.
    pub cancelled: bool,
    /// Whether the rows carry tilt averages.
    pub tilt_average: bool,
    /// The finished rows, in the plan's order: flattest angle first.
    pub rows: Vec<SweepRowData>,
}

impl From<&SweepOutcome> for SweepOutcomeData {
    fn from(outcome: &SweepOutcome) -> Self {
        let SweepOutcome {
            tier,
            tier_name,
            current_deg,
            requested,
            cancelled,
            tilt_average,
            rows,
        } = outcome;
        Self {
            tier: u64::try_from(*tier).unwrap_or(u64::MAX),
            tier_name: tier_name.clone(),
            current_deg: *current_deg,
            requested: u64::try_from(*requested).unwrap_or(u64::MAX),
            cancelled: *cancelled,
            tilt_average: *tilt_average,
            rows: rows.iter().map(SweepRowData::from).collect(),
        }
    }
}

impl SweepOutcomeData {
    /// The editor's outcome these fields came from.
    #[must_use]
    pub fn to_editor(&self) -> SweepOutcome {
        let Self {
            tier,
            tier_name,
            current_deg,
            requested,
            cancelled,
            tilt_average,
            rows,
        } = self;
        SweepOutcome {
            tier: usize::try_from(*tier).unwrap_or(usize::MAX),
            tier_name: tier_name.clone(),
            current_deg: *current_deg,
            requested: usize::try_from(*requested).unwrap_or(usize::MAX),
            cancelled: *cancelled,
            tilt_average: *tilt_average,
            rows: rows.iter().map(SweepRowData::to_editor).collect(),
        }
    }
}

/// [`Sweep2dCell`] as plain data: one pair of angles of a two-tier sweep and its
/// figures.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sweep2dCellData {
    /// The column of the cell: its position in the grid's across angles.
    pub col: u64,
    /// The row of the cell: its position in the grid's down angles.
    pub row: u64,
    /// The across tier's angle, signed as the tier stores it.
    pub angle_a: f64,
    /// The down tier's angle, signed as the tier stores it.
    pub angle_b: f64,
    /// The figures; `None` when the pair does not give a stone (see `notes`).
    pub metrics: Option<RowMetricsData>,
    /// Plain-English remarks: why the cell is invalid, or what to watch at this pair of
    /// angles.
    pub notes: Vec<String>,
    /// Whether this is the design's own pair of angles.
    pub is_current: bool,
}

impl From<&Sweep2dCell> for Sweep2dCellData {
    fn from(cell: &Sweep2dCell) -> Self {
        let Sweep2dCell {
            col,
            row,
            angle_a,
            angle_b,
            metrics,
            notes,
            is_current,
        } = cell;
        Self {
            col: u64::try_from(*col).unwrap_or(u64::MAX),
            row: u64::try_from(*row).unwrap_or(u64::MAX),
            angle_a: *angle_a,
            angle_b: *angle_b,
            metrics: metrics.as_ref().map(RowMetricsData::from),
            notes: notes.clone(),
            is_current: *is_current,
        }
    }
}

impl Sweep2dCellData {
    /// The editor's cell these fields came from.
    #[must_use]
    pub fn to_editor(&self) -> Sweep2dCell {
        let Self {
            col,
            row,
            angle_a,
            angle_b,
            metrics,
            notes,
            is_current,
        } = self;
        Sweep2dCell {
            col: usize::try_from(*col).unwrap_or(usize::MAX),
            row: usize::try_from(*row).unwrap_or(usize::MAX),
            angle_a: *angle_a,
            angle_b: *angle_b,
            metrics: metrics.as_ref().map(RowMetricsData::to_editor),
            notes: notes.clone(),
            is_current: *is_current,
        }
    }
}

/// [`Sweep2dOutcome`] as plain data: the cells of a two-tier sweep, finished or
/// stopped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sweep2dOutcomeData {
    /// The grid that was run.
    pub plan: Sweep2dPlanData,
    /// How many cells the plan held.
    pub requested: u64,
    /// Whether the sweep was stopped before every cell was done.
    pub cancelled: bool,
    /// Whether the cells carry tilt averages.
    pub tilt_average: bool,
    /// The finished cells in row-major order: a row of the down tier at a time, the
    /// flattest first.
    pub cells: Vec<Sweep2dCellData>,
}

impl From<&Sweep2dOutcome> for Sweep2dOutcomeData {
    fn from(outcome: &Sweep2dOutcome) -> Self {
        let Sweep2dOutcome {
            plan,
            requested,
            cancelled,
            tilt_average,
            cells,
        } = outcome;
        Self {
            plan: Sweep2dPlanData::from(plan),
            requested: u64::try_from(*requested).unwrap_or(u64::MAX),
            cancelled: *cancelled,
            tilt_average: *tilt_average,
            cells: cells.iter().map(Sweep2dCellData::from).collect(),
        }
    }
}

impl Sweep2dOutcomeData {
    /// The editor's outcome these fields came from.
    #[must_use]
    pub fn to_editor(&self) -> Sweep2dOutcome {
        let Self {
            plan,
            requested,
            cancelled,
            tilt_average,
            cells,
        } = self;
        Sweep2dOutcome {
            plan: plan.to_editor(),
            requested: usize::try_from(*requested).unwrap_or(usize::MAX),
            cancelled: *cancelled,
            tilt_average: *tilt_average,
            cells: cells.iter().map(Sweep2dCellData::to_editor).collect(),
        }
    }
}
