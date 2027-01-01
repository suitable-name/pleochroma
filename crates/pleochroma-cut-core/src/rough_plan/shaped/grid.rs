//! Unit grid sizing and coordinate mapping for multi-stone planning in shaped roughs.
//!
//! Provides [`ShapedGrid`] over the bounding box of usable rough, sized with caps on
//! total piece table entries and positional DP operations.
//!
//! For example, a 20 mm cube yields a resolution of 16 x 16 x 16 cells, fitting within the
//! 2,600,000 piece table entry cap.

use crate::rough_plan::{
    CandidateDesign, CutOrder, Grid, OP_CAP, PieceTable, PlanProgress, PlanSettings, RoughBlock,
    build_piece_table, choose_grid,
    piece::{build_piece_table_lanes, usable_rough},
};

/// Maximum grid cells along any single axis in shaped rough planning.
pub const SHAPED_MAX_CELLS: usize = 20;

/// Maximum total piece table entries across all axis ranges (`2,600,000`).
pub const SHAPED_PIECE_CAP: usize = 2_600_000;

/// Maximum total piece table entries for a mesh rough: `325,000`.
///
/// An eighth of [`SHAPED_PIECE_CAP`]. Every entry of a mesh rough's clipped table costs
/// a classification against the whole mesh, so that table dominates the cost; an eighth of
/// the entries is 11 cells per axis for a cube instead of 16.
pub const SHAPED_MESH_PIECE_CAP: usize = SHAPED_PIECE_CAP / 8;

/// Maximum estimated DP operations summed over all 6 cut orders (`3.0e9`): the plain
/// planner's cap.
pub const SHAPED_OP_CAP: f64 = OP_CAP;

/// The unit grid over the bounding box of usable shaped rough.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapedGrid {
    /// Number of grid cells along each canonical axis `[x, y, z]`.
    pub cells: [usize; 3],
    /// Unit cell width along each axis in mm (kerf included).
    pub unit: [f64; 3],
    /// Minimum corner of the usable bounding box in the rough frame in mm: the
    /// corner of the solid's bounding box plus the skin.
    pub origin_mm: [f64; 3],
    /// Usable bounding box extents in mm (the bounding box minus the skin on
    /// both sides).
    pub usable_mm: [f64; 3],
    /// Extents of the solid's bounding box in mm, before the skin.
    pub extents_mm: [f64; 3],
    /// Saw kerf in mm.
    pub kerf_mm: f64,
    /// The cell counts the rough's size asks for (what the plain chooser gives for its box),
    /// before [`SHAPED_MAX_CELLS`] and the caps on the table and the DP took cells away.
    pub asked_cells: [usize; 3],
}

impl ShapedGrid {
    /// Whether the cell counts are below what the rough's size asks for, because of
    /// [`SHAPED_MAX_CELLS`] or a cap on the table or the DP. Cut positions of the DP are then
    /// multiples of the unit, coarser than the plain planner's; only the refinement moves a
    /// cut off the grid.
    #[must_use]
    pub fn resolution_capped(&self) -> bool {
        self.cells != self.asked_cells
    }

    /// The rough block that has this grid's bounding-box extents. Its plain
    /// [`Grid`] with the same cells is the size-only table's frame.
    #[must_use]
    pub const fn block(&self) -> RoughBlock {
        RoughBlock {
            x_mm: self.extents_mm[0],
            y_mm: self.extents_mm[1],
            z_mm: self.extents_mm[2],
        }
    }

    /// The size-only piece table of `front` over this grid's cell counts: the
    /// value of an interior piece depends on its size alone, never its position.
    ///
    /// The table is specific to `front`: its design indices point into `front`,
    /// so a caller that changes the design pool must build a new one.
    /// Reports [`PlanProgress::Grid`] once per x-plane; `None` when cancelled.
    pub fn size_table(
        &self,
        settings: &PlanSettings,
        front: &[CandidateDesign],
        on_progress: &mut dyn FnMut(PlanProgress) -> bool,
    ) -> Option<PieceTable> {
        let grid = Grid::with_cells(&self.block(), settings, self.cells);
        build_piece_table(&grid, front, on_progress)
    }

    /// [`Self::size_table`] on `lanes` scoped threads, one run of x-planes per thread.
    ///
    /// Every cell is computed by the same call as in the serial build, and the runs are
    /// concatenated in plane order, so the table is bitwise the serial one whatever the
    /// lane count. Reports [`PlanProgress::Grid`] once per x-plane (`done` is the plane,
    /// 1-based; the events of different lanes interleave) on the calling thread; `None`
    /// when cancelled. With one lane nothing is spawned.
    pub fn size_table_lanes(
        &self,
        settings: &PlanSettings,
        front: &[CandidateDesign],
        lanes: usize,
        on_progress: &mut dyn FnMut(PlanProgress) -> bool,
    ) -> Option<PieceTable> {
        let grid = Grid::with_cells(&self.block(), settings, self.cells);
        build_piece_table_lanes(&grid, front, lanes, on_progress)
    }

    /// Number of cell ranges `0 <= start < end <= G` along `axis`.
    #[must_use]
    pub const fn range_count(&self, axis: usize) -> usize {
        let g = self.cells[axis];
        g * (g + 1) / 2
    }

    /// Flat index of range `[start, end)` along `axis` (`0 <= start < end <= G`).
    #[must_use]
    pub const fn range_index(&self, axis: usize, start: usize, end: usize) -> usize {
        let g = self.cells[axis];
        let prev = start * g - start * start.saturating_sub(1) / 2;
        prev + (end - start - 1)
    }

    /// Length in mm of a run of `g` units along `axis`.
    #[must_use]
    pub fn run_mm(&self, axis: usize, g: usize) -> f64 {
        (g as f64).mul_add(self.unit[axis], -self.kerf_mm)
    }

    /// Computes the piece box `(origin_mm, size_mm)` for ranges along axes 0, 1, 2.
    #[must_use]
    pub fn piece_box(&self, ranges: [(usize, usize); 3]) -> ([f64; 3], [f64; 3]) {
        let mut origin = [0.0; 3];
        let mut size = [0.0; 3];
        for i in 0..3 {
            let (start, end) = ranges[i];
            let len = end - start;
            origin[i] = (start as f64).mul_add(self.unit[i], self.origin_mm[i]);
            size[i] = self.run_mm(i, len);
        }
        (origin, size)
    }

    /// Computes the usable stone box `(min_corner, max_corner)` inside piece box.
    #[must_use]
    pub fn stone_box(
        origin_mm: [f64; 3],
        size_mm: [f64; 3],
        allowance_mm: f64,
    ) -> ([f64; 3], [f64; 3]) {
        let mut min_corner = [0.0; 3];
        let mut max_corner = [0.0; 3];
        for i in 0..3 {
            min_corner[i] = origin_mm[i] + allowance_mm;
            max_corner[i] = origin_mm[i] + size_mm[i] - allowance_mm;
        }
        (min_corner, max_corner)
    }
}

/// Computes the total number of piece table entries for given grid cells.
#[must_use]
pub const fn piece_count(cells: [usize; 3]) -> usize {
    let px = cells[0] * (cells[0] + 1) / 2;
    let py = cells[1] * (cells[1] + 1) / 2;
    let pz = cells[2] * (cells[2] + 1) / 2;
    px * py * pz
}

/// Evaluates the positional DP operation estimate summed over all 6 cut orders.
///
/// Per order: the bars (`p_a * p_b * p_c`, one split per range of every axis), the slabs
/// (`p_a * p_b`) and the root (`p_a`), `p_x` being the range count of axis `x`.
#[must_use]
pub fn shaped_op_estimate(cells: [usize; 3]) -> f64 {
    let mut total = 0.0;
    for order in CutOrder::ALL {
        let [pa, pb, pc] = order.axes().map(|i| (cells[i] * (cells[i] + 1) / 2) as f64);
        total += (pa * pb).mul_add(pc, pa.mul_add(pb, pa));
    }
    total
}

/// Chooses the unit grid over the bounding box `[min_corner, min_corner + extents]`
/// of the solid rough (the box of the cut solid, not of the uncut base).
///
/// Starts from the cells computed by [`choose_grid`] clamped to [`SHAPED_MAX_CELLS`], then
/// removes one cell at a time from the axis whose cells are finest (smallest unit) until both
/// [`SHAPED_PIECE_CAP`] and [`SHAPED_OP_CAP`] hold. With at most [`SHAPED_MAX_CELLS`] cells
/// an axis the op cap holds with room to spare, so the piece cap is the one that binds.
/// [`ShapedGrid::resolution_capped`] tells whether the grid ended below the asked-for cells.
#[must_use]
pub fn choose_shaped_grid_at(
    min_corner: [f64; 3],
    extents: [f64; 3],
    settings: &PlanSettings,
) -> ShapedGrid {
    choose_shaped_grid_capped(min_corner, extents, settings, SHAPED_PIECE_CAP)
}

/// [`choose_shaped_grid_at`] with another piece-table entry cap.
///
/// `piece_cap` replaces [`SHAPED_PIECE_CAP`] (the op cap [`SHAPED_OP_CAP`] is unchanged). With
/// `piece_cap == SHAPED_PIECE_CAP` the result is exactly that of the plain chooser.
#[must_use]
pub fn choose_shaped_grid_capped(
    min_corner: [f64; 3],
    extents: [f64; 3],
    settings: &PlanSettings,
    piece_cap: usize,
) -> ShapedGrid {
    let block = RoughBlock {
        x_mm: extents[0],
        y_mm: extents[1],
        z_mm: extents[2],
    };
    let base_grid = choose_grid(&block, settings);
    let usable = usable_rough(&block, settings.skin_mm);
    let unit_of =
        |cells: [usize; 3], axis: usize| (usable[axis] + settings.kerf_mm) / cells[axis] as f64;
    let mut cells = base_grid.cells().map(|g| g.min(SHAPED_MAX_CELLS));

    // While a cap is exceeded, the axis with the finest cells (the smallest unit; the lowest
    // axis on a tie) loses one cell, so the cap is spent on the axes that need it least.
    // An axis keeps at least two cells.
    while piece_count(cells) > piece_cap || shaped_op_estimate(cells) > SHAPED_OP_CAP {
        let finest = (0..3)
            .filter(|&axis| cells[axis] > 2)
            .min_by(|&a, &b| unit_of(cells, a).total_cmp(&unit_of(cells, b)));
        let Some(axis) = finest else {
            break;
        };
        cells[axis] -= 1;
    }

    let unit = [0, 1, 2].map(|axis| unit_of(cells, axis));
    let origin_mm = min_corner.map(|c| c + settings.skin_mm);

    ShapedGrid {
        cells,
        unit,
        origin_mm,
        usable_mm: usable,
        extents_mm: extents,
        kerf_mm: settings.kerf_mm,
        asked_cells: base_grid.cells(),
    }
}
