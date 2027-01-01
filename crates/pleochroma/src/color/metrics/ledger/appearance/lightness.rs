//! The lightness of every cell of one pose, the values Contrast is computed from.
//!
//! [`LightnessSink`] is the one place the lightness of a cell is computed for Contrast, and
//! [`LightnessGrid::contrast`] the one reduction of it, so a grid that is printed and the figure
//! of its pose cannot differ.

use glam::Vec3;

use super::{
    super::{Head, Leaf, LeafPaths, LedgerSink, Sky, budget::LeafSource},
    contrast::{contrast, lightness, neighbor_pairs},
    sample_budget,
};

/// The lightness `L* / 100` of every cell of a square grid, 1 being the white of the model.
///
/// It holds `grid * grid` entries: entry `j * grid + i` is the cell of column `i` and row `j`,
/// row 0 the top row of the view. An entry is `None` off the stone, and for a cell on it
/// without a finite light budget.
#[derive(Clone, Debug, PartialEq)]
pub struct LightnessGrid {
    grid: u16,
    lightness: Vec<Option<f32>>,
}

/// Why values do not make a [`LightnessGrid`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightnessGridError {
    /// There are not `grid * grid` entries.
    Length {
        /// The cells across.
        grid: u16,
        /// The entries that were handed over.
        cells: usize,
    },
    /// An entry holds a value that is no lightness: not finite, or outside 0 to 1.
    Value {
        /// The position of the entry.
        index: usize,
        /// What it holds.
        value: f32,
    },
}

impl std::fmt::Display for LightnessGridError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Self::Length { grid, cells } => {
                write!(
                    f,
                    "a grid of {grid} cells across does not hold {cells} values"
                )
            }
            Self::Value { index, value } => {
                write!(f, "cell {index} holds {value}, which is no lightness")
            }
        }
    }
}

impl std::error::Error for LightnessGridError {}

impl LightnessGrid {
    /// The grid of `grid` x `grid` cells that holds `lightness`, row by row.
    ///
    /// # Errors
    ///
    /// Refuses another number of entries than `grid * grid`, and a value that is not finite or
    /// outside 0 to 1.
    pub fn new(grid: u16, lightness: Vec<Option<f32>>) -> Result<Self, LightnessGridError> {
        let cells = lightness.len();
        let side = usize::from(grid);
        if side.checked_mul(side) != Some(cells) {
            return Err(LightnessGridError::Length { grid, cells });
        }
        let wrong = lightness.iter().enumerate().find_map(|(index, entry)| {
            let value = (*entry)?;
            (!(0.0..=1.0).contains(&value)).then_some(LightnessGridError::Value { index, value })
        });
        wrong.map_or(Ok(Self { grid, lightness }), Err)
    }

    /// The cells across.
    #[must_use]
    pub const fn grid(&self) -> u16 {
        self.grid
    }

    /// The `grid * grid` values, row by row from the top of the view.
    #[must_use]
    pub fn lightness(&self) -> &[Option<f32>] {
        &self.lightness
    }

    /// The number of left-right and up-down pairs of cells with a value, the pairs
    /// [`Self::contrast`] takes its mean over.
    #[must_use]
    pub fn pairs(&self) -> usize {
        neighbor_pairs(self.grid, &self.lightness).count()
    }

    /// The Contrast figure of the grid, 0 to 100; 0 without a pair of neighbors.
    #[must_use]
    pub fn contrast(&self) -> f32 {
        contrast(self.grid, &self.lightness)
    }
}

/// What a [`LightnessSink`] has read.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::color::metrics) struct LightnessReading {
    /// The cells whose ray meets the stone.
    pub(in crate::color::metrics) on_stone: u32,
    /// Those among them with a finite budget: the cells that have a value.
    pub(in crate::color::metrics) samples: u32,
    /// The values; `None` without a sample, which has no Contrast and not a Contrast of zero.
    pub(in crate::color::metrics) grid: Option<LightnessGrid>,
}

/// The sink of the lightness of one pose under one sky and head.
pub(in crate::color::metrics) struct LightnessSink<S = Sky> {
    sky: S,
    head: Head,
    eye: Vec3,
    grid: u16,
    lightness: Vec<Option<f32>>,
    on_stone: u32,
    samples: u32,
}

impl<S: LeafSource> LightnessSink<S> {
    /// An empty sink of a `grid` x `grid` pose seen from the unit direction `eye`.
    pub(in crate::color::metrics) fn new(grid: u16, eye: Vec3, sky: S, head: Head) -> Self {
        let side = usize::from(grid);
        Self {
            sky,
            head,
            eye,
            grid,
            lightness: vec![None; side * side],
            on_stone: 0,
            samples: 0,
        }
    }

    /// The values of the cells the sink was handed.
    #[must_use]
    pub(in crate::color::metrics) fn finish(self) -> LightnessReading {
        let (grid, lightness) = (self.grid, self.lightness);
        LightnessReading {
            on_stone: self.on_stone,
            samples: self.samples,
            // The entries are `grid * grid` by construction and every value is a lightness.
            grid: (self.samples > 0).then_some(LightnessGrid { grid, lightness }),
        }
    }
}

impl<S: LeafSource> LedgerSink for LightnessSink<S> {
    /// Keeps the lightness of the cell. Panics on a cell outside the grid.
    fn cell(
        &mut self,
        i: u16,
        j: u16,
        leaves: &[Leaf],
        _paths: &[LeafPaths],
        _facets: &[u16],
        unresolved: f32,
    ) {
        assert!(
            i < self.grid && j < self.grid,
            "cell ({i}, {j}) is outside a grid of {}",
            self.grid
        );
        self.on_stone += 1;
        if let Some(budget) = sample_budget(leaves, unresolved, &self.sky, self.eye, self.head) {
            self.samples += 1;
            let index = usize::from(j) * usize::from(self.grid) + usize::from(i);
            // The lightness of what the eye gets, glare included; above white it is white.
            self.lightness[index] = Some(lightness(budget.b));
        }
    }

    fn miss(&mut self, _i: u16, _j: u16) {}
}
