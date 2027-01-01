//! The figures a sweep scores per angle, and which angle is best in each.

use super::{RowMetrics, SweepRow};
use crate::{best_marks::best_in_column, live_deltas::DeltaFigure};

/// The decimals the sweep table shows a figure with ([`SweepMetric::cell_text`]); the best
/// marks compare figures as shown with this many decimals.
const TABLE_DECIMALS: usize = 2;

/// One figure of a sweep row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SweepMetric {
    /// Table-up brilliance (higher is better).
    Brilliance,
    /// Table-up windowing (lower is better).
    Windowing,
    /// Table-up extinction (lower is better).
    Extinction,
    /// Fire, percent of the light on the face (higher is more fire).
    Fire,
    /// Scintillation (higher is more sparkle).
    Scintillation,
    /// The yield from the rough (higher is better).
    Yield,
    /// Tilt-averaged brilliance (higher is better).
    TiltBrilliance,
    /// Tilt-averaged windowing (lower is better).
    TiltWindowing,
    /// Tilt-averaged extinction (lower is better).
    TiltExtinction,
    /// Contrast of the table-up view, 0 to 100 (higher is better). Last, so the position of
    /// every other figure in [`Self::ALL`] stays the same.
    Contrast,
}

impl SweepMetric {
    /// Every figure, in table order: the single-pose figures, then the tilt averages.
    pub const ALL: [Self; 10] = [
        Self::Brilliance,
        Self::Windowing,
        Self::Extinction,
        Self::Fire,
        Self::Scintillation,
        Self::Yield,
        Self::TiltBrilliance,
        Self::TiltWindowing,
        Self::TiltExtinction,
        Self::Contrast,
    ];

    /// The figure at position `index` of [`Self::ALL`].
    #[must_use]
    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    /// The position of the figure in [`Self::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Brilliance => 0,
            Self::Windowing => 1,
            Self::Extinction => 2,
            Self::Fire => 3,
            Self::Scintillation => 4,
            Self::Yield => 5,
            Self::TiltBrilliance => 6,
            Self::TiltWindowing => 7,
            Self::TiltExtinction => 8,
            Self::Contrast => 9,
        }
    }

    /// The Live Deltas figure of the same name: label, direction and value come from it, so
    /// the sweep table and the Trials table name and read a figure alike.
    #[must_use]
    pub const fn figure(self) -> DeltaFigure {
        match self {
            Self::Brilliance => DeltaFigure::Brilliance,
            Self::Windowing => DeltaFigure::Windowing,
            Self::Extinction => DeltaFigure::Extinction,
            Self::Fire => DeltaFigure::Fire,
            Self::Scintillation => DeltaFigure::Scintillation,
            Self::Yield => DeltaFigure::Yield,
            Self::TiltBrilliance => DeltaFigure::TiltBrilliance,
            Self::TiltWindowing => DeltaFigure::TiltWindowing,
            Self::TiltExtinction => DeltaFigure::TiltExtinction,
            Self::Contrast => DeltaFigure::Contrast,
        }
    }

    /// The name of the figure in a sentence: the figure's Live Deltas label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        self.figure().label()
    }

    /// The column title in the table.
    #[must_use]
    pub const fn column_title(self) -> &'static str {
        match self {
            Self::Brilliance => "Brilliance %",
            Self::Windowing => "Windowing %",
            Self::Extinction => "Extinction %",
            Self::Fire => "Fire %",
            Self::Scintillation => "Scint. %",
            Self::Yield => "Yield %",
            Self::TiltBrilliance => "Tilt brill. %",
            Self::TiltWindowing => "Tilt wind. %",
            Self::TiltExtinction => "Tilt ext. %",
            Self::Contrast => "Contrast",
        }
    }

    /// The column name in the CSV header.
    #[must_use]
    pub const fn csv_name(self) -> &'static str {
        match self {
            Self::Brilliance => "brilliance_pct",
            Self::Windowing => "windowing_pct",
            Self::Extinction => "extinction_pct",
            Self::Fire => "fire_index",
            Self::Scintillation => "scintillation_pct",
            Self::Yield => "yield_pct",
            Self::TiltBrilliance => "tilt_brilliance_pct",
            Self::TiltWindowing => "tilt_windowing_pct",
            Self::TiltExtinction => "tilt_extinction_pct",
            Self::Contrast => "contrast",
        }
    }

    /// The unit written after a value: the figure's Live Deltas unit, `" %"` for a
    /// percentage and nothing for Contrast.
    #[must_use]
    pub const fn unit(self) -> &'static str {
        self.figure().unit()
    }

    /// Whether a larger figure is the better one.
    #[must_use]
    pub const fn higher_is_better(self) -> bool {
        self.figure().higher_is_better()
    }

    /// Whether the figure is one of the tilt averages, which only a sweep that asked
    /// for them carries.
    #[must_use]
    pub const fn is_tilt(self) -> bool {
        self.figure().is_tilt()
    }

    /// The figure of `row`; `None` when the row is not valid or lacks the figure.
    #[must_use]
    pub fn value(self, row: &SweepRow) -> Option<f64> {
        self.value_of(row.metrics.as_ref())
    }

    /// The figure of a bare set of figures; `None` when there is none or it lacks the
    /// figure.
    #[must_use]
    pub fn value_of(self, metrics: Option<&RowMetrics>) -> Option<f64> {
        self.figure().value(metrics?)
    }

    /// The figure of `row` as a table cell: two decimals, or `-` when there is none.
    #[must_use]
    pub fn cell_text(self, row: &SweepRow) -> String {
        self.value(row)
            .map_or_else(|| "-".to_owned(), |value| format!("{value:.2}"))
    }
}

/// Which figures of one row are the best of the sweep.
///
/// A bit set over [`SweepMetric`]: one bit per result column of a sweep row, at the figure's
/// [`SweepMetric::index`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BestFlags(u16);

impl BestFlags {
    /// The bit of `metric`.
    const fn bit(metric: SweepMetric) -> u16 {
        1 << metric.index()
    }

    /// Whether the row is the best in `metric`.
    #[must_use]
    pub const fn get(self, metric: SweepMetric) -> bool {
        self.0 & Self::bit(metric) != 0
    }

    const fn mark(&mut self, metric: SweepMetric) {
        self.0 |= Self::bit(metric);
    }
}

/// For every row, in which figures it is the best of the sweep.
///
/// Only valid rows compete. A row is best when its figure reads the same as the best
/// figure at the table's two decimals ([`SweepMetric::cell_text`]), so rows that show the
/// same number are all marked; a figure whose shown values are all equal marks none:
/// nothing stands out in it.
#[must_use]
pub fn best_flags(rows: &[SweepRow]) -> Vec<BestFlags> {
    let metrics: Vec<Option<RowMetrics>> = rows.iter().map(|row| row.metrics).collect();
    best_flags_of(&metrics)
}

/// [`best_flags`] over bare figures: one entry per cell of a grid, `None` for a cell that
/// gave no stone.
#[must_use]
pub fn best_flags_of(cells: &[Option<RowMetrics>]) -> Vec<BestFlags> {
    let mut flags = vec![BestFlags::default(); cells.len()];
    for metric in SweepMetric::ALL {
        let values: Vec<Option<f64>> = cells
            .iter()
            .map(|cell| metric.value_of(cell.as_ref()))
            .collect();
        let best = best_in_column(&values, metric.higher_is_better(), TABLE_DECIMALS);
        for (flag, best) in flags.iter_mut().zip(best) {
            if best {
                flag.mark(metric);
            }
        }
    }
    flags
}
