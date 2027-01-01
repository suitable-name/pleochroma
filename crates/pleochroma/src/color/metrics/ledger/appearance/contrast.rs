//! Contrast: the mean step in lightness between neighboring cells of one pose's grid.
//!
//! The grid is a slice of `grid * grid` entries, entry `j * grid + i` for the cell of column
//! `i` and row `j`. An entry is `None` off the stone and for a cell without a finite budget.

use crate::{
    cast::f64_to_f32,
    color::{metrics::CONTRAST_GRID, xyz_to_lab},
};

/// The CIE lightness `L* / 100` of the brightness `y`, where 1 is the white of the model.
///
/// Brightness above 1 is white and brightness below 0 black. A `NaN` stays `NaN`.
#[must_use]
pub(in crate::color::metrics) fn lightness(y: f32) -> f32 {
    // `L*` reads only the `Y` of a color and of the white.
    let lab = xyz_to_lab([0.0, f64::from(y.clamp(0.0, 1.0)), 0.0], [1.0; 3]);
    f64_to_f32((lab[0] / 100.0).clamp(0.0, 1.0))
}

/// Every pair of left-right or up-down neighbors of `cells` that both hold a finite value, each
/// once: row by row, the right neighbor before the lower one. Rows do not wrap.
pub(in crate::color::metrics) fn neighbor_pairs(
    grid: u16,
    cells: &[Option<f32>],
) -> impl Iterator<Item = (f32, f32)> + '_ {
    let width = usize::from(grid);
    let count = width * width;
    let value = move |index: usize| {
        let cell = cells.get(index).copied().flatten();
        cell.filter(|value| value.is_finite())
    };
    (0..count).flat_map(move |index| {
        let right = (index % width + 1 < width).then(|| index + 1);
        right
            .into_iter()
            .chain(std::iter::once(index + width))
            .filter(move |&other| other < count)
            .filter_map(move |other| Some((value(index)?, value(other)?)))
    })
}

/// The Contrast figure, 0 to 100, of the lightness of the cells of a `grid` x `grid` pose.
///
/// The mean step falls with the size of a cell, so it is scaled by `grid / CONTRAST_GRID` to
/// the grid of 48; the figure is at most 100. Without a pair of neighbors it is 0.
#[must_use]
pub(in crate::color::metrics) fn contrast(grid: u16, lightness_by_cell: &[Option<f32>]) -> f32 {
    let (sum, pairs) = neighbor_pairs(grid, lightness_by_cell)
        .fold((0.0_f64, 0_u32), |(sum, pairs), (a, b)| {
            (sum + (f64::from(a) - f64::from(b)).abs(), pairs + 1)
        });
    if pairs == 0 {
        return 0.0;
    }
    let scale = f64::from(grid) / f64::from(CONTRAST_GRID);
    f64_to_f32((100.0 * scale * sum / f64::from(pairs)).min(100.0))
}
