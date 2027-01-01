//! The record of a trace: its cells, the leaves of each cell and the surfaces they met.
//!
//! A trace hands every cell to a [`LedgerSink`] in row order (row `j`, column `i` in it).
//! [`Ledger`] is the sink that keeps them, and [`Ledger::replay`] hands them out again with
//! the same arguments, so a sum over a kept ledger and a sum during a trace run one code.
//!
//! A facet sequence lists every surface the light of one chain meets, from the surface the
//! cell's ray meets first. An entry holds the surface in its low 15 bits; its highest bit,
//! [`FACET_PASSES`], says that the light passes through the surface there and is clear where
//! it is reflected.

use super::frame::{CellSquare, PoseFrame, anchored_cell_ray};
use crate::{
    cast::f64_to_f32,
    color::metrics::zone_path::{NO_ZONE_PATH, ZonePath},
    optics::raytracer::Ray,
};
use glam::{DVec3, Vec3};

/// The flag of a facet entry: the light passes through the surface.
pub const FACET_PASSES: u16 = 0x8000;

/// The number of surfaces a facet entry can name (15 bits).
const SURFACE_LIMIT: usize = 0x8000;

/// How far a length may be from 1 and a cosine below 0 by rounding alone.
const UNIT_TOLERANCE: f32 = 1.0e-4;

/// The surface of a facet entry.
#[must_use]
pub const fn path_facet(entry: u16) -> u16 {
    entry & !FACET_PASSES
}

/// Whether the light passes through the surface of a facet entry.
#[must_use]
pub const fn path_passes(entry: u16) -> bool {
    entry & FACET_PASSES != 0
}

/// The facet entry of `surface`; `None` when an entry cannot name it.
#[must_use]
pub fn facet_entry(surface: usize, passes: bool) -> Option<u16> {
    let id = u16::try_from(surface)
        .ok()
        .filter(|_| surface < SURFACE_LIMIT)?;
    Some(if passes { id | FACET_PASSES } else { id })
}

/// Whether the surfaces of a stone, its planes and then its tools, can all be named by a
/// facet entry.
#[must_use]
pub const fn surfaces_fit(plane_count: usize, tool_count: usize) -> bool {
    matches!(plane_count.checked_add(tool_count), Some(count) if count < SURFACE_LIMIT)
}

/// What the light does at a surface of its path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathEvent {
    /// The light passes through the surface.
    Passes,
    /// The light is reflected at the surface.
    Reflects,
}

/// The surface and the event of every entry of a leaf's path.
///
/// An entry before the last has the event of its flag. The last entry is the surface the
/// leaf left from, and there the leaf takes the event that leaves it outside the stone: the
/// passage if it arrives from inside, the reflection if it arrives from outside. Light starts
/// outside, so the passages before an entry tell from which side it arrives.
pub fn path_events(path: &[u16]) -> impl Iterator<Item = (u16, PathEvent)> + '_ {
    let mut inside = false;
    path.iter().enumerate().map(move |(at, &entry)| {
        let passes = if at + 1 == path.len() {
            inside
        } else {
            let passes = path_passes(entry);
            inside ^= passes;
            passes
        };
        let event = if passes {
            PathEvent::Passes
        } else {
            PathEvent::Reflects
        };
        (path_facet(entry), event)
    })
}

/// Where the light of a leaf has been.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeafKind {
    /// Reflected off the outside of the stone, never inside it.
    Glare,
    /// Left the stone after being inside it.
    Refracted,
}

/// One direction in which the light of a cell leaves the stone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leaf {
    /// The direction the light leaves in, in the stone frame, unit length.
    pub dir: Vec3,
    /// The share of the cell's incident energy, before illumination and tone.
    pub weight: f32,
    /// The cosine between [`Self::dir`] and the outward normal at the point the light left
    /// from, in `[0, 1]` (see [`Self::outgoing_cosine`]).
    pub exit_cos: f32,
    /// The path length inside the stone in model units (0 for glare).
    pub len: f32,
    /// The surface the leaf left from; tool `k` is surface `planes + k`.
    pub exit_facet: u16,
    /// Internal reflections before this exit (saturating).
    pub reflections: u8,
    /// Where the light has been.
    pub kind: LeafKind,
    /// The outward normal at the exit point points down: the leaf leaves through the back.
    pub down_facing: bool,
    /// Which ray of the cell emitted it: 0, or 1 for the second ray of a birefringent stone.
    pub ray: u8,
    /// Light of the other mode travelling on that ray (`false` for an isotropic stone).
    pub guest: bool,
    /// Light of a birefringent stone that is of neither of the two rays of its cell, although
    /// it has the number 0: it left before the light split, or it is the glare of the first
    /// entry, also where that enters the stone again. `false` for a singly refracting stone.
    pub unsplit: bool,
    /// Where the leaf's path starts in the cell's facet entries.
    pub path_start: u16,
    /// How many entries the path has.
    pub path_len: u16,
}

impl Leaf {
    /// The cosine between an outgoing unit direction and the outward unit normal of the
    /// surface it leaves, clamped to `[0, 1]`.
    ///
    /// `None` when a vector is not finite or not of unit length, or when the direction points
    /// into the surface by more than rounding.
    #[must_use]
    pub fn outgoing_cosine(dir: Vec3, outward_normal: Vec3) -> Option<f32> {
        let unit = |v: Vec3| v.is_finite() && (v.length_squared() - 1.0).abs() <= UNIT_TOLERANCE;
        if !(unit(dir) && unit(outward_normal)) {
            return None;
        }
        let cosine = dir.dot(outward_normal);
        (cosine >= -UNIT_TOLERANCE).then(|| cosine.clamp(0.0, 1.0))
    }
}

/// The `Refracted` leaf of the leaves of one cell with the largest weight, the first one on a
/// tie.
#[must_use]
pub(in crate::color::metrics) fn main_leaf_of(leaves: &[Leaf]) -> Option<&Leaf> {
    leaves
        .iter()
        .filter(|leaf| leaf.kind == LeafKind::Refracted)
        .reduce(|best, leaf| {
            if leaf.weight > best.weight {
                leaf
            } else {
                best
            }
        })
}

/// Whether the unresolved share of a cell and the weight and direction of every leaf are
/// finite; a cell where one is not is on the stone and no sample of a figure.
#[must_use]
pub(in crate::color::metrics) fn cell_is_finite(leaves: &[Leaf], unresolved: f32) -> bool {
    unresolved.is_finite()
        && leaves
            .iter()
            .all(|leaf| leaf.weight.is_finite() && leaf.dir.is_finite())
}

/// The side record of a leaf: its path split for the absorption of the body color.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeafPaths {
    /// The path inside the stone per principal axis of the material.
    pub principal: [f32; 3],
    /// The path per color zone and axis.
    pub zones: ZonePath,
}

impl LeafPaths {
    /// No path: the record of glare, and what a trace starts from.
    pub const NONE: Self = Self {
        principal: [0.0; 3],
        zones: NO_ZONE_PATH,
    };
}

/// One cell of a ledger: where its leaves and facet entries are, and what was not traced.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CellRecord {
    /// The first leaf of the cell in [`Ledger::leaves`].
    pub first_leaf: u32,
    /// The number of leaves of the cell.
    pub leaf_count: u16,
    /// The share of the cell's incident energy that no leaf carries.
    pub unresolved: f32,
    /// The first facet entry of the cell in [`Ledger::facets`].
    pub first_facet: u32,
    /// The number of facet entries of the cell.
    pub facet_count: u16,
    /// Whether the cell's ray meets the stone.
    pub on_stone: bool,
}

/// What a trace writes into, one call per cell in row order.
pub trait LedgerSink {
    /// Whether the trace shall fill the side records of the leaves.
    fn wants_paths(&self) -> bool {
        false
    }

    /// The cell in column `i` and row `j` meets the stone. `paths` is empty or parallel to
    /// `leaves`; `facets` holds the facet sequences the leaves' paths lie in.
    fn cell(
        &mut self,
        i: u16,
        j: u16,
        leaves: &[Leaf],
        paths: &[LeafPaths],
        facets: &[u16],
        unresolved: f32,
    );

    /// The ray of the cell in column `i` and row `j` misses the stone.
    fn miss(&mut self, i: u16, j: u16);
}

/// The kept record of one pose.
#[derive(Clone, Debug, PartialEq)]
pub struct Ledger {
    /// Cells across the sampling square.
    pub grid: u16,
    /// Half the side of the sampling square, in model units.
    pub half: f32,
    /// The bounding radius of the stone about its origin, in model units.
    pub radius: f32,
    /// The unit vector from the stone to the eye.
    pub eye: Vec3,
    /// The cells in row order: cell `(i, j)` is at `j * grid + i`.
    pub cells: Vec<CellRecord>,
    /// The leaves of all cells.
    pub leaves: Vec<Leaf>,
    /// The facet entries of all cells.
    pub facets: Vec<u16>,
    /// Empty, or one side record per leaf.
    pub paths: Vec<LeafPaths>,
    /// Whether this ledger asks the trace for side records.
    keeps_paths: bool,
    /// The pose whose plane holds the cells.
    center: PoseFrame,
    /// The view direction the rays of the cells run along.
    forward: DVec3,
    /// [`CellSquare::half_cell_shift`] of the square that was traced.
    half_cell_shift: bool,
}

impl Ledger {
    /// An empty ledger of the cells of `square` seen along `pose`, about a stone of the
    /// bounding `radius`. Its eye direction is that of `pose`.
    #[must_use]
    pub fn new(square: CellSquare, pose: PoseFrame, radius: f32) -> Self {
        Self {
            grid: square.grid,
            half: square.half,
            radius,
            // Subtracted from zero so that no component is a negative zero.
            eye: (DVec3::ZERO - pose.forward).as_vec3(),
            cells: Vec::new(),
            leaves: Vec::new(),
            facets: Vec::new(),
            paths: Vec::new(),
            keeps_paths: false,
            center: square.center,
            forward: pose.forward,
            half_cell_shift: square.half_cell_shift,
        }
    }

    /// The ray of cell `(i, j)`, bit for bit the one the trace followed; `None` outside the
    /// grid.
    #[must_use]
    pub fn cell_ray(&self, i: u16, j: u16) -> Option<Ray> {
        let square = CellSquare {
            center: self.center,
            grid: self.grid,
            half: self.half,
            half_cell_shift: self.half_cell_shift,
        };
        anchored_cell_ray(square, self.radius, i, j, self.forward)
    }

    /// Whether the cells are those of the grid shifted by half a cell.
    #[must_use]
    pub(in crate::color::metrics) const fn half_cell_shift(&self) -> bool {
        self.half_cell_shift
    }

    /// The pose whose plane holds the cells: for the ledger of one view, that view.
    #[must_use]
    pub(super) const fn center_frame(&self) -> PoseFrame {
        self.center
    }

    /// This ledger, keeping the side records of the leaves.
    #[must_use]
    pub const fn with_paths(mut self) -> Self {
        self.keeps_paths = true;
        self
    }

    /// The leaves of `cell`, in the order its light was followed.
    #[must_use]
    pub fn leaves_of(&self, cell: &CellRecord) -> &[Leaf] {
        span(&self.leaves, cell.first_leaf, cell.leaf_count)
    }

    /// The side records of the leaves of `cell`; empty when the ledger holds none.
    #[must_use]
    pub fn paths_of(&self, cell: &CellRecord) -> &[LeafPaths] {
        if self.paths.len() == self.leaves.len() {
            span(&self.paths, cell.first_leaf, cell.leaf_count)
        } else {
            &[]
        }
    }

    /// The path of `leaf`, a leaf of `cell`: the surfaces its light met, in order.
    #[must_use]
    pub fn path(&self, cell: &CellRecord, leaf: &Leaf) -> &[u16] {
        let entries = span(&self.facets, cell.first_facet, cell.facet_count);
        span(entries, u32::from(leaf.path_start), leaf.path_len)
    }

    /// The `Refracted` leaf of `cell` with the largest weight, the first one on a tie.
    #[must_use]
    pub fn main_leaf(&self, cell: &CellRecord) -> Option<&Leaf> {
        main_leaf_of(self.leaves_of(cell))
    }

    /// Hands every kept cell to `sink`, in row order, with the arguments the ledger was given.
    pub fn replay(&self, sink: &mut impl LedgerSink) {
        let grid = self.grid;
        let positions = (0..grid).flat_map(|j| (0..grid).map(move |i| (i, j)));
        for ((i, j), cell) in positions.zip(&self.cells) {
            if cell.on_stone {
                sink.cell(
                    i,
                    j,
                    self.leaves_of(cell),
                    self.paths_of(cell),
                    span(&self.facets, cell.first_facet, cell.facet_count),
                    cell.unresolved,
                );
            } else {
                sink.miss(i, j);
            }
        }
    }

    /// Stops a trace that does not hand its cells out in row order.
    fn expect_next(&self, i: u16, j: u16) {
        let grid = usize::from(self.grid);
        assert!(
            usize::from(i) < grid
                && usize::from(j) < grid
                && usize::from(j) * grid + usize::from(i) == self.cells.len(),
            "cell ({i}, {j}) is not the next cell of a grid of {grid} in row order"
        );
    }
}

impl LedgerSink for Ledger {
    fn wants_paths(&self) -> bool {
        self.keeps_paths
    }

    /// Keeps the cell. A cell holds at most `u16::MAX` leaves and facet entries: from the
    /// first leaf that does not fit on, the weight of the leaves goes to `unresolved`.
    ///
    /// Panics on a cell out of row order, a path outside the cell's entries, and side records
    /// that are not parallel to the leaves.
    fn cell(
        &mut self,
        i: u16,
        j: u16,
        leaves: &[Leaf],
        paths: &[LeafPaths],
        facets: &[u16],
        unresolved: f32,
    ) {
        self.expect_next(i, j);
        let records = self.keeps_paths && !paths.is_empty();
        if records {
            assert_eq!(paths.len(), leaves.len(), "one side record per leaf");
            assert_eq!(
                self.paths.len(),
                self.leaves.len(),
                "side records for every leaf of the ledger or for none"
            );
        } else if !leaves.is_empty() {
            assert!(
                self.paths.is_empty(),
                "side records for every leaf of the ledger or for none"
            );
        }
        assert!(
            leaves.iter().all(|leaf| path_end(leaf) <= facets.len()),
            "a leaf's path lies in the cell's facet entries"
        );

        let limit = usize::from(u16::MAX);
        let mut kept = leaves
            .iter()
            .take(limit)
            .take_while(|leaf| path_end(leaf) <= limit)
            .count();
        let mut entries = facets.len().min(limit);
        let starts =
            append_start(self.leaves.len(), kept).zip(append_start(self.facets.len(), entries));
        let (first_leaf, first_facet) = starts.unwrap_or_else(|| {
            (kept, entries) = (0, 0);
            (0, 0)
        });
        let dropped: f64 = leaves[kept..]
            .iter()
            .map(|leaf| f64::from(leaf.weight))
            .sum();

        self.cells.push(CellRecord {
            first_leaf,
            // Both counts are at most `u16::MAX`.
            leaf_count: u16::try_from(kept).unwrap_or(u16::MAX),
            unresolved: f64_to_f32(f64::from(unresolved) + dropped),
            first_facet,
            facet_count: u16::try_from(entries).unwrap_or(u16::MAX),
            on_stone: true,
        });
        self.leaves.extend_from_slice(&leaves[..kept]);
        self.facets.extend_from_slice(&facets[..entries]);
        if records {
            self.paths.extend_from_slice(&paths[..kept]);
        }
    }

    fn miss(&mut self, i: u16, j: u16) {
        self.expect_next(i, j);
        self.cells.push(CellRecord::default());
    }
}

/// The first index past the path of `leaf` in its cell's facet entries.
fn path_end(leaf: &Leaf) -> usize {
    usize::from(leaf.path_start) + usize::from(leaf.path_len)
}

/// Where `added` elements start in a list of `stored`; `None` when the list would grow past
/// what a `u32` offset can address.
fn append_start(stored: usize, added: usize) -> Option<u32> {
    u32::try_from(stored.checked_add(added)?).ok()?;
    u32::try_from(stored).ok()
}

/// The `count` elements from `first` on; empty when they are not all in `items`.
fn span<T>(items: &[T], first: u32, count: u16) -> &[T] {
    usize::try_from(first)
        .ok()
        .and_then(|start| items.get(start..start.checked_add(usize::from(count))?))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
