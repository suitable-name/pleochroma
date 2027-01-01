//! A coarse grid over the text boxes already placed in a view, so that a free-spot test looks at
//! the few boxes near the candidate and not at all of them.

use crate::{diagram2d::geometry::TextBox, stroke::truncate_to_i32};

/// How many cells the grid has along the view's longer side.
const GRID_CELLS: usize = 16;

/// The text boxes of one view, indexed by the grid cells they touch.
///
/// Coordinates outside the view fall in the cells at its edge, so a box that sticks out of the
/// view is still found by every candidate that overlaps it. The answers are those of a scan of
/// every box.
pub(super) struct BoxGrid {
    /// A cell's side, in drawing units.
    cell: f32,
    /// Cells along each axis.
    dim: usize,
    /// For every cell, the indexes of the boxes touching it.
    cells: Vec<Vec<usize>>,
    /// Every box, in the order it was added.
    boxes: Vec<TextBox>,
    /// Answer from a scan of every box instead of the grid (the grid's reference in tests).
    #[cfg(test)]
    linear: bool,
}

impl BoxGrid {
    /// An empty grid over a `width` x `height` view.
    pub(super) fn new(width: f32, height: f32) -> Self {
        let cell = (width.max(height) / GRID_CELLS as f32).max(1.0);
        let dim = GRID_CELLS + 2;
        Self {
            cell,
            dim,
            cells: vec![Vec::new(); dim * dim],
            boxes: Vec::new(),
            #[cfg(test)]
            linear: false,
        }
    }

    /// The grid cell along one axis that `value` falls in.
    fn index(&self, value: f32) -> usize {
        usize::try_from(truncate_to_i32(value.max(0.0) / self.cell))
            .unwrap_or(0)
            .min(self.dim - 1)
    }

    /// The cells along both axes that the ranges `x` and `y` touch, as `(first, last)` pairs.
    fn span(&self, x: (f32, f32), y: (f32, f32)) -> ((usize, usize), (usize, usize)) {
        (
            (self.index(x.0), self.index(x.1)),
            (self.index(y.0), self.index(y.1)),
        )
    }

    /// Adds `area`.
    pub(super) fn insert(&mut self, area: TextBox) {
        let id = self.boxes.len();
        self.boxes.push(area);
        let ((first_x, last_x), (first_y, last_y)) = self.span(area.x_range(), area.y_range());
        for row in first_y..=last_y {
            for column in first_x..=last_x {
                self.cells[row * self.dim + column].push(id);
            }
        }
    }

    /// Whether some box shares area with `area`.
    pub(super) fn any_overlap(&self, area: TextBox) -> bool {
        #[cfg(test)]
        {
            if self.linear {
                return self.boxes.iter().any(|&other| area.overlaps(other));
            }
        }
        self.any_in_span(area.x_range(), area.y_range(), |other| area.overlaps(other))
    }

    /// Whether the segment `from`-`to` runs through some box.
    pub(super) fn any_crossed_by(&self, from: (f32, f32), to: (f32, f32)) -> bool {
        #[cfg(test)]
        {
            if self.linear {
                return self.boxes.iter().any(|other| other.crossed_by(from, to));
            }
        }
        self.any_in_span(
            (from.0.min(to.0), from.0.max(to.0)),
            (from.1.min(to.1), from.1.max(to.1)),
            |other| other.crossed_by(from, to),
        )
    }

    /// Whether `test` holds for some box that touches a cell of the ranges `x` and `y`.
    fn any_in_span(&self, x: (f32, f32), y: (f32, f32), test: impl Fn(TextBox) -> bool) -> bool {
        let ((first_x, last_x), (first_y, last_y)) = self.span(x, y);
        (first_y..=last_y).any(|row| {
            (first_x..=last_x).any(|column| {
                self.cells[row * self.dim + column]
                    .iter()
                    .any(|&id| test(self.boxes[id]))
            })
        })
    }

    /// Answers from a scan of every box from now on.
    #[cfg(test)]
    pub(super) const fn use_linear_scan(&mut self) {
        self.linear = true;
    }
}
