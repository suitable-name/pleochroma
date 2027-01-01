//! The clipped piece table for shaped roughs.
//!
//! Evaluates and caches the value, design and assignment of every possible piece
//! range `[a0, a1) x [b0, b1) x [c0, c1)` against the rough's geometry.
//!
//! Fast classification against non-bounding-box cut/prism planes classifies pieces into:
//! - Interior: all 8 corners satisfy all planes -> size-only table value O(1).
//! - Exterior: some plane has all 8 corners outside -> `-inf`.
//! - Partial: solves the LP for the best (design, orientation) pairs of the piece's size,
//!   taken in descending order of their unclipped box value (see [`CLIP_SHORTLIST`]). Only
//!   the scale is needed, so the LP is solved through its dual ([`PartialSolver::max_k`]).
//!
//! A corner counts as outside a plane only when it lies more than [`PLANE_EPS_MM`] beyond it,
//! so a box that touches a plane is interior however the two positions were rounded.
//!
//! A rough with a non-convex mesh adds a second test (see [`classify_box_in`]): a box in
//! air is exterior, and a box the mesh surface meets is partial even when no plane
//! crosses it, so the size-table shortcut for interior pieces is never taken for it.

use std::ops::Range;

use glam::DVec3;

use super::{
    ctx::mesh_clearance_mm,
    grid::ShapedGrid,
    rows::{ClipRegion, PartialSolver, caliper_extents},
};
use crate::rough_plan::{
    CandidateDesign, FitMesh, Grid, PieceTable, PlanProgress, PlanSettings,
    parallel::run_lanes_dynamic,
    piece::{ASSIGNMENTS, Norm, min_width_floor, stone_value},
    shape::{BoxState, RoughMesh},
};

/// Number of (design, orientation) candidate pairs evaluated via LP for a partial piece.
///
/// A piece whose first [`CLIP_SHORTLIST`] pairs all fail keeps trying down the bound
/// order, up to [`CLIP_SHORTLIST_MAX`] pairs, until one succeeds.
pub const CLIP_SHORTLIST: usize = 5;

/// Most pairs tried for one partial piece while none of them has produced a stone.
pub const CLIP_SHORTLIST_MAX: usize = 16;

/// Classification of a piece box relative to non-bounding-box rough planes.
pub const CLASS_INTERIOR: u8 = 0;
/// The piece box lies entirely outside at least one halfspace plane.
pub const CLASS_EXTERIOR: u8 = 1;
/// The piece box intersects one or more planes and must be scaled via LP.
pub const CLASS_PARTIAL: u8 = 2;

/// Distance in mm beyond a plane that a corner must exceed to count as outside it.
///
/// Piece boxes and planes reach the same position through different roundings, so an
/// exact comparison would flip the class of a box that merely touches a plane.
pub const PLANE_EPS_MM: f64 = 1e-9;

/// Pieces between two progress reports of [`build_clipped_table`]. The build polls for
/// cancellation at the same points.
pub const GRID_POLL_PIECES: usize = 1_024;

/// Progress events [`build_clipped_table`] reports for a build of `entries` table entries:
/// one before every [`GRID_POLL_PIECES`]-th entry, `ceil(entries / GRID_POLL_PIECES)` in all.
///
/// Event number `i` (from 1) is `PlanProgress::Grid { done: i, total }` with this count as
/// `total`. A table built in slices reports the sum of the slices' counts; a slice holds
/// `slice_entry_range(grid, &slice).len()` entries.
#[must_use]
pub const fn grid_poll_events(entries: usize) -> usize {
    entries.div_ceil(GRID_POLL_PIECES)
}

/// A precomputed clipped piece table over a grid.
#[derive(Debug, Clone, PartialEq)]
pub struct ClippedTable {
    /// Grid cells `[gx, gy, gz]`.
    pub cells: [usize; 3],
    /// Piece values per range triple (length `pa * pb * pc`).
    pub values: Vec<f64>,
    /// Best design index in `front` per range triple.
    pub design: Vec<u32>,
    /// Best assignment (0..6) per range triple.
    pub orient: Vec<u8>,
    /// Corner classification cache per range triple.
    pub classes: Vec<u8>,
}

impl ClippedTable {
    /// Flat index of canonical range indices `[ra, rb, rc]`.
    #[must_use]
    pub const fn index(&self, ra: usize, rb: usize, rc: usize) -> usize {
        let pb = self.cells[1] * (self.cells[1] + 1) / 2;
        let pc = self.cells[2] * (self.cells[2] + 1) / 2;
        ra * (pb * pc) + rb * pc + rc
    }

    /// Evaluates the value for canonical range indices `(ra, rb, rc)`.
    #[must_use]
    pub fn value(&self, ra: usize, rb: usize, rc: usize) -> f64 {
        self.values[self.index(ra, rb, rc)]
    }

    /// The corner classification alone: the values, designs and orientations are freed.
    ///
    /// The classes depend on the rough alone, so the rounds of the alternatives and of the
    /// design cap reuse them (see `ShapedAltParams::classes`) while the table, the larger
    /// part of the memory, goes.
    #[must_use]
    pub fn into_classes(self) -> Vec<u8> {
        self.classes
    }

    /// The table of `cells` made of `parts`: the tables of consecutive `a0`
    /// slices (see [`BuildClipParams::slice`]) in slice order, concatenated.
    ///
    /// Slices are laid out one after another, so the result is bitwise the table
    /// one full-range build would produce.
    #[must_use]
    pub fn concat(cells: [usize; 3], parts: Vec<Self>) -> Self {
        let mut table = Self {
            cells,
            values: Vec::new(),
            design: Vec::new(),
            orient: Vec::new(),
            classes: Vec::new(),
        };
        let total: usize = parts.iter().map(|part| part.values.len()).sum();
        table.values.reserve_exact(total);
        table.design.reserve_exact(total);
        table.orient.reserve_exact(total);
        table.classes.reserve_exact(total);
        for part in parts {
            table.values.extend(part.values);
            table.design.extend(part.design);
            table.orient.extend(part.orient);
            table.classes.extend(part.classes);
        }
        table
    }
}

/// The entries `slice` occupies in the full table of `grid`.
///
/// Use it to cut the matching part out of a full table's `classes` when handing
/// them to a sliced build as [`BuildClipParams::cached_classes`].
#[must_use]
pub const fn slice_entry_range(grid: &ShapedGrid, slice: &Range<usize>) -> Range<usize> {
    entries_before(grid, slice.start)..entries_before(grid, slice.end)
}

/// Entries of the full table that belong to the planes `a0' < a0`.
const fn entries_before(grid: &ShapedGrid, a0: usize) -> usize {
    let per_a = grid.range_count(1) * grid.range_count(2);
    (a0 * grid.cells[0] - a0 * a0.saturating_sub(1) / 2) * per_a
}

/// Classifies a box `[min_corner, max_corner]` against non-bounding-box planes, writing the
/// violated plane indices into a reusable buffer (cleared first; empty for an exterior box).
///
/// This is the one predicate every shaped stage classifies with. A plane `(n, m)`
/// excludes the box when even the corner nearest to it lies more than
/// [`PLANE_EPS_MM`] beyond it (`n . p > m + PLANE_EPS_MM`), and is listed as violated
/// when the farthest corner does.
pub fn classify_box_into(
    min_corner: [f64; 3],
    max_corner: [f64; 3],
    planes: &[(DVec3, f64)],
    violated: &mut Vec<usize>,
) -> u8 {
    violated.clear();
    for (i, &(n, m)) in planes.iter().enumerate() {
        let pick = |low: bool| {
            DVec3::new(
                if (n.x >= 0.0) == low {
                    min_corner[0]
                } else {
                    max_corner[0]
                },
                if (n.y >= 0.0) == low {
                    min_corner[1]
                } else {
                    max_corner[1]
                },
                if (n.z >= 0.0) == low {
                    min_corner[2]
                } else {
                    max_corner[2]
                },
            )
        };
        let limit = m + PLANE_EPS_MM;
        if n.dot(pick(true)) > limit {
            violated.clear();
            return CLASS_EXTERIOR;
        }
        if n.dot(pick(false)) > limit {
            violated.push(i);
        }
    }

    if violated.is_empty() {
        CLASS_INTERIOR
    } else {
        CLASS_PARTIAL
    }
}

/// [`classify_box_into`], then the rough's mesh if it has one.
///
/// A box in air (see [`BoxState::Air`]) is [`CLASS_EXTERIOR`]; a box the surface meets
/// (inflated by the mesh's clearance) is [`CLASS_PARTIAL`] whatever the planes say, with
/// `violated` as the planes alone left it (possibly empty); a box clear of the surface and
/// inside the material keeps the plane class. Without a mesh this is exactly
/// [`classify_box_into`].
pub fn classify_box_in(
    min_corner: [f64; 3],
    max_corner: [f64; 3],
    planes: &[(DVec3, f64)],
    mesh: Option<FitMesh<'_>>,
    violated: &mut Vec<usize>,
) -> u8 {
    let class = classify_box_into(min_corner, max_corner, planes, violated);
    let Some(mesh) = mesh else {
        return class;
    };
    if class == CLASS_EXTERIOR {
        return class;
    }
    match mesh.mesh.box_state(min_corner, max_corner, mesh.inset_mm) {
        BoxState::Clear => class,
        BoxState::Crossing => CLASS_PARTIAL,
        BoxState::Air => {
            violated.clear();
            CLASS_EXTERIOR
        }
    }
}

/// Input parameters for building a clipped piece table.
#[derive(Debug, Clone)]
pub struct BuildClipParams<'a> {
    /// The unit grid over the rough.
    pub grid: &'a ShapedGrid,
    /// Candidate Designs.
    pub front: &'a [CandidateDesign],
    /// Non-bounding-box cut/prism/pebble planes.
    pub non_box_planes: &'a [(DVec3, f64)],
    /// Size-only piece table for interior pieces. It must have been built from
    /// `front` (its design indices point into `front`).
    pub size_table: &'a PieceTable,
    /// Plan settings (allowance, min width).
    pub settings: &'a PlanSettings,
    /// The rough's non-convex mesh, `None` for a convex rough. Its clearance is
    /// `skin + allowance` of `settings`.
    pub mesh: Option<&'a RoughMesh>,
    /// The a0 slice of ranges to process.
    pub slice: Range<usize>,
    /// Optional cached classification flags (the `classes` of an earlier table
    /// over the same grid and planes, whatever its designs).
    ///
    /// The cache is indexed by the position of an entry WITHIN THIS SLICE:
    /// `cache[i]` is the class of the i-th entry the slice produces, so it holds
    /// exactly `slice_entry_range(grid, &slice).len()` flags. A build over a
    /// slice that starts past `0` must pass the matching part of a full table's
    /// classes, `&full.classes[slice_entry_range(grid, &slice)]`, never the whole
    /// cache.
    pub cached_classes: Option<&'a [u8]>,
}

/// One (design, orientation) pair of a piece size, ranked by its unclipped box value.
#[derive(Debug, Clone, Copy)]
struct Pair {
    /// Finished volume of the design in the unclipped stone box; an upper bound of
    /// any clipped value.
    bound: f64,
    /// Index into the front.
    design: u32,
    /// Assignment, an index into [`ASSIGNMENTS`].
    orient: u8,
}

impl Pair {
    /// A slot no pair has filled.
    const EMPTY: Self = Self {
        bound: f64::NEG_INFINITY,
        design: 0,
        orient: 0,
    };
}

/// Puts `pair` into the first `*len` slots of `slots`, which are ordered by descending
/// bound, keeping an earlier pair first on equal bounds. The last slot falls off when
/// all of them are full.
fn insert_pair(slots: &mut [Pair], len: &mut usize, pair: Pair) {
    let cap = slots.len();
    let at = slots[..*len]
        .iter()
        .position(|kept| kept.bound < pair.bound)
        .unwrap_or(*len);
    if at >= cap {
        return;
    }
    let end = (*len).min(cap - 1);
    slots.copy_within(at..end, at + 1);
    slots[at] = pair;
    *len = (*len + 1).min(cap);
}

/// Fills `slots` with the best pairs of `norms` in a stone box `dims`, by descending
/// bound and then ascending (design, assignment); returns how many it holds.
///
/// This is the prefix of the stable sort of all feasible pairs.
fn best_pairs(slots: &mut [Pair], norms: &[Norm], dims: [f64; 3], min_width: f64) -> usize {
    let mut len = 0;
    for (design, norm) in norms.iter().enumerate() {
        for orient in 0..ASSIGNMENTS.len() {
            let bound = stone_value(norm, orient, dims, min_width);
            if bound > f64::NEG_INFINITY {
                let pair = Pair {
                    bound,
                    design: u32::try_from(design).expect("a design index fits u32"),
                    orient: u8::try_from(orient).expect("an orientation index is below 6"),
                };
                insert_pair(slots, &mut len, pair);
            }
        }
    }
    len
}

/// The shortlist of (design, assignment) pairs for the piece sizes of a grid.
///
/// The unclipped box value of a pair depends on the piece's size alone, so the
/// ranking is done once per size instead of once per partial piece. A build over several
/// a-ranges ranks every size once; the job of a single a-range ranks only the sizes with
/// its own length along the first axis.
struct SizeShortlist {
    /// Grid cells per axis.
    cells: [usize; 3],
    /// The first length along the first axis the shortlist holds.
    first: usize,
    /// [`CLIP_SHORTLIST_MAX`] slots per size.
    pairs: Vec<Pair>,
    /// Filled slots per size.
    counts: Vec<u8>,
}

impl SizeShortlist {
    /// The shortlists of every size `(gx, gy, gz)` in `1..=cells` for `norms`, or, with
    /// `plane` set, of the sizes with `gx == plane` only.
    fn build(params: &BuildClipParams<'_>, norms: &[Norm], plane: Option<usize>) -> Self {
        let cells = params.grid.cells;
        let grid = Grid::with_cells(&params.grid.block(), params.settings, cells);
        let xs = plane.map_or(1..=cells[0], |gx| gx..=gx);
        let first = *xs.start();
        let sizes = xs.clone().count() * cells[1] * cells[2];
        let mut pairs = vec![Pair::EMPTY; sizes * CLIP_SHORTLIST_MAX];
        let mut counts = vec![0u8; sizes];
        let mut size = 0;
        for gx in xs {
            for gy in 1..=cells[1] {
                for gz in 1..=cells[2] {
                    let dims = grid.stone_box([gx, gy, gz]);
                    let slots = &mut pairs[size * CLIP_SHORTLIST_MAX..][..CLIP_SHORTLIST_MAX];
                    let min_width = params.settings.min_width_mm;
                    counts[size] = u8::try_from(best_pairs(slots, norms, dims, min_width))
                        .expect("a shortlist holds at most CLIP_SHORTLIST_MAX pairs");
                    size += 1;
                }
            }
        }
        Self {
            cells,
            first,
            pairs,
            counts,
        }
    }

    /// The pairs of a piece `lens` cells in size, best bound first.
    fn pairs_of(&self, lens: [usize; 3]) -> &[Pair] {
        let size = ((lens[0] - self.first) * self.cells[1] + (lens[1] - 1)) * self.cells[2]
            + (lens[2] - 1);
        &self.pairs[size * CLIP_SHORTLIST_MAX..][..usize::from(self.counts[size])]
    }
}

/// Per-build workspace: the norms, the solver and the scratch buffers.
struct PieceWork<'a> {
    params: &'a BuildClipParams<'a>,
    norms: Vec<Norm>,
    solver: PartialSolver,
    violated: Vec<usize>,
    /// Built when the first partial piece asks for it.
    shortlist: Option<SizeShortlist>,
    /// The one length along the first axis every piece of this build has (the a-range job),
    /// `None` when the build covers several.
    plane: Option<usize>,
    /// Progress events this build reports, see [`grid_poll_events`].
    polls: usize,
}

/// The mesh of `params` and its clearance (`skin + allowance`, see [`mesh_clearance_mm`]),
/// `None` for a convex rough.
fn fit_mesh<'a>(params: &BuildClipParams<'a>) -> Option<FitMesh<'a>> {
    params.mesh.map(|mesh| FitMesh {
        mesh,
        inset_mm: mesh_clearance_mm(params.settings),
    })
}

/// Where a build fills one plane: the a-range, and the entry numbering.
#[derive(Debug, Clone, Copy)]
struct PlaneSpan {
    /// First cell of the a-range.
    a0: usize,
    /// End cell of the a-range.
    a1: usize,
    /// The plane's first entry, counted over the whole grid.
    entry: usize,
    /// The entry of the whole grid that is entry `0` of the table in hand.
    base: usize,
}

impl PieceWork<'_> {
    /// Fills entry `entry` of `table` (an index into the slice's own table, not the
    /// whole grid's) for the piece with the given ranges.
    fn fill(
        &mut self,
        table: &mut ClippedTable,
        entry: usize,
        ranges: [(usize, usize); 3],
        cached: Option<u8>,
    ) {
        let params = self.params;
        let mesh = fit_mesh(params);
        let (origin_mm, size_mm) = params.grid.piece_box(ranges);
        let (b_min, b_max) =
            ShapedGrid::stone_box(origin_mm, size_mm, params.settings.allowance_mm);
        let class = match cached {
            Some(class) if class != CLASS_PARTIAL => class,
            _ => classify_box_in(
                b_min,
                b_max,
                params.non_box_planes,
                mesh,
                &mut self.violated,
            ),
        };
        table.classes[entry] = class;
        let lens = ranges.map(|(start, end)| end - start);
        match class {
            CLASS_INTERIOR => {
                let s_idx = params.size_table.index(lens);
                table.values[entry] = params.size_table.values[s_idx];
                table.design[entry] = params.size_table.design[s_idx];
                table.orient[entry] = params.size_table.orient[s_idx];
            }
            CLASS_PARTIAL => {
                let region = ClipRegion {
                    min: b_min,
                    max: b_max,
                    planes: params.non_box_planes,
                    violated: &self.violated,
                };
                let shortlist = self
                    .shortlist
                    .get_or_insert_with(|| SizeShortlist::build(params, &self.norms, self.plane));
                let (val, des, ori) = solve_partial_piece(
                    &region,
                    &self.norms,
                    params.settings.min_width_mm,
                    &mut self.solver,
                    shortlist.pairs_of(lens),
                    mesh,
                );
                table.values[entry] = val;
                table.design[entry] = des;
                table.orient[entry] = ori;
            }
            _ => {}
        }
    }

    /// Reports the progress event due before entry number `done` of this build, if any;
    /// `false` when `on_progress` cancels.
    fn poll(&self, done: usize, on_progress: &mut dyn FnMut(PlanProgress) -> bool) -> bool {
        if !done.is_multiple_of(GRID_POLL_PIECES) {
            return true;
        }
        on_progress(PlanProgress::Grid {
            done: done / GRID_POLL_PIECES + 1,
            total: self.polls,
        })
    }

    /// Fills the entries of the plane `span`: its entry counts over the whole grid while
    /// `table` holds only the slice (its first entry is `span.base`); returns the next free
    /// entry, or `None` when `on_progress` cancels.
    fn fill_plane(
        &mut self,
        table: &mut ClippedTable,
        on_progress: &mut dyn FnMut(PlanProgress) -> bool,
        span: PlaneSpan,
    ) -> Option<usize> {
        let PlaneSpan {
            a0,
            a1,
            mut entry,
            base,
        } = span;
        let a_range = (a0, a1);
        let [_, gb, gc] = self.params.grid.cells;
        for b0 in 0..gb {
            for b1 in (b0 + 1)..=gb {
                for c0 in 0..gc {
                    for c1 in (c0 + 1)..=gc {
                        let local = entry - base;
                        if !self.poll(local, on_progress) {
                            return None;
                        }
                        let cached = self.params.cached_classes.map(|cache| cache[local]);
                        self.fill(table, local, [a_range, (b0, b1), (c0, c1)], cached);
                        entry += 1;
                    }
                }
            }
        }
        Some(entry)
    }
}

/// Builds the clipped piece table for an `a0` range slice.
///
/// If `cached_classes` is provided (see [`BuildClipParams::cached_classes`] for
/// its slice-local indexing), skips geometry re-classification of interior and
/// exterior pieces and recomputes values only.
///
/// Reports `PlanProgress::Grid` before every [`GRID_POLL_PIECES`]-th entry of the slice:
/// `grid_poll_events(entries)` events in all, each with that count as its `total`.
/// `on_progress` is also the cancellation point.
///
/// # Returns
///
/// `None` if cancelled via `on_progress`.
pub fn build_clipped_table(
    params: &BuildClipParams<'_>,
    on_progress: &mut dyn FnMut(PlanProgress) -> bool,
) -> Option<ClippedTable> {
    let ga = params.grid.cells[0];
    let entries = slice_entry_range(params.grid, &params.slice);
    let base = entries.start;
    let total_slice_entries = entries.len();
    let mut table = ClippedTable {
        cells: params.grid.cells,
        values: vec![f64::NEG_INFINITY; total_slice_entries],
        design: vec![0u32; total_slice_entries],
        orient: vec![0u8; total_slice_entries],
        classes: vec![CLASS_EXTERIOR; total_slice_entries],
    };
    let mut work = PieceWork {
        params,
        norms: params.front.iter().map(Norm::of).collect(),
        solver: PartialSolver::new(),
        violated: Vec::new(),
        shortlist: None,
        plane: None,
        polls: grid_poll_events(total_slice_entries),
    };

    let mut entry = base;
    for a0 in params.slice.clone() {
        for a1 in (a0 + 1)..=ga {
            let span = PlaneSpan {
                a0,
                a1,
                entry,
                base,
            };
            entry = work.fill_plane(&mut table, on_progress, span)?;
        }
    }
    Some(table)
}

/// Every a-range `(a0, a1)` of `grid` in `range_index(0, ..)` order: the order the serial
/// build fills them in.
#[must_use]
pub fn a_range_jobs(grid: &ShapedGrid) -> Vec<(usize, usize)> {
    let ga = grid.cells[0];
    (0..ga)
        .flat_map(|a0| ((a0 + 1)..=ga).map(move |a1| (a0, a1)))
        .collect()
}

/// The entries of the a-range `(a0, a1)` in the full table: `ra * per_a .. (ra + 1) * per_a`.
#[must_use]
pub const fn a_range_entry_range(grid: &ShapedGrid, a0: usize, a1: usize) -> Range<usize> {
    let per_a = grid.range_count(1) * grid.range_count(2);
    let ra = grid.range_index(0, a0, a1);
    (ra * per_a)..((ra + 1) * per_a)
}

/// The block of the table for one a-range.
///
/// `a_range` names the block; `params.slice` is not read. `cached_classes`, when given,
/// holds exactly this block's classes (cut with
/// [`a_range_entry_range`]). Reports `grid_poll_events(per_a)` `Grid` events, each with
/// that count as its `total`, where `per_a` is the block's entry count; a whole grid built
/// from its a-range jobs therefore reports `ra_count` times that. `on_progress` is also the
/// cancellation point; `None` when it cancels.
pub fn build_clipped_a_range(
    params: &BuildClipParams<'_>,
    a_range: (usize, usize),
    on_progress: &mut dyn FnMut(PlanProgress) -> bool,
) -> Option<ClippedTable> {
    let per_a = params.grid.range_count(1) * params.grid.range_count(2);
    let mut table = ClippedTable {
        cells: params.grid.cells,
        values: vec![f64::NEG_INFINITY; per_a],
        design: vec![0u32; per_a],
        orient: vec![0u8; per_a],
        classes: vec![CLASS_EXTERIOR; per_a],
    };
    let mut work = PieceWork {
        params,
        norms: params.front.iter().map(Norm::of).collect(),
        solver: PartialSolver::new(),
        violated: Vec::new(),
        shortlist: None,
        plane: Some(a_range.1 - a_range.0),
        polls: grid_poll_events(per_a),
    };
    // Entry counting starts at 0 with base 0: the entry is the index into the block and
    // into the block's cached classes.
    let span = PlaneSpan {
        a0: a_range.0,
        a1: a_range.1,
        entry: 0,
        base: 0,
    };
    work.fill_plane(&mut table, on_progress, span)?;
    Some(table)
}

/// [`build_clipped_table`] of the whole grid (`params.slice` must be `0..cells[0]`) on
/// `lanes` scoped threads, one a-range per job.
///
/// The jobs are handed out in `ra` order to `min(lanes, jobs)` threads and their blocks are
/// concatenated in that order, so the table is bitwise the serial one for any lane count.
/// Cached classes are cut per block. Progress events of the lanes arrive at `on_progress` on
/// the calling thread: [`build_clipped_a_range`]'s `grid_poll_events(per_a)` events per job,
/// `a_range_jobs(grid).len()` jobs. With one lane, or a slice that is not the whole grid, it
/// is [`build_clipped_table`] itself. `None` when cancelled.
pub fn build_clipped_table_jobs(
    params: &BuildClipParams<'_>,
    lanes: usize,
    on_progress: &mut dyn FnMut(PlanProgress) -> bool,
) -> Option<ClippedTable> {
    let grid = params.grid;
    if lanes <= 1 || params.slice != (0..grid.cells[0]) {
        return build_clipped_table(params, on_progress);
    }
    let parts = run_lanes_dynamic(
        a_range_jobs(grid),
        lanes,
        |(a0, a1), report| {
            let cached = params
                .cached_classes
                .map(|classes| &classes[a_range_entry_range(grid, a0, a1)]);
            let part = BuildClipParams {
                grid,
                front: params.front,
                non_box_planes: params.non_box_planes,
                size_table: params.size_table,
                settings: params.settings,
                mesh: params.mesh,
                slice: a0..(a0 + 1),
                cached_classes: cached,
            };
            build_clipped_a_range(&part, (a0, a1), report)
        },
        on_progress,
    )?;
    Some(ClippedTable::concat(grid.cells, parts))
}

/// Share of the minimum-width floor below which the planes-only scale rules a pair out
/// before the mesh is consulted.
///
/// The dual solver of the screen and the tableau solver of the mesh solve round
/// differently, so a stone exactly at the floor is left to the mesh solve. A convex rough
/// uses the same share: a dual scale within it of the floor is decided by the tableau solver
/// the layout builder uses.
pub const MESH_SCREEN_SLACK: f64 = 1.0e-9;

/// The scale of a convex piece: the dual scale `dual_k`, except within
/// [`MESH_SCREEN_SLACK`] of `floor`, where `tableau` (the solver the layout builder places
/// the stone with) decides, so the table and the builder agree on a stone at the floor.
fn near_floor_decided(
    dual_k: f64,
    floor: f64,
    tableau: impl FnOnce() -> Option<(f64, [f64; 3])>,
) -> Option<f64> {
    if (dual_k - floor).abs() <= floor * MESH_SCREEN_SLACK {
        tableau().map(|(k, _)| k)
    } else {
        Some(dual_k)
    }
}

/// Solves the LP for the best pairs of a partial piece's size, in descending order of
/// their unclipped box value.
///
/// A pair is skipped, and the search ends, once its bound cannot beat the best clipped
/// value found. Only the first [`CLIP_SHORTLIST`] pairs are solved when one of them
/// produced a stone; while none has, the search goes on down the list.
///
/// Only the scale of a pair is needed, so it comes from [`PartialSolver::max_k`], the dual
/// solver. With a `mesh` that scale first screens the pair (below the floor less
/// [`MESH_SCREEN_SLACK`] it gives no stone, as the mesh rows only shrink the region); a
/// pair that passes is decided by a [`PartialSolver::solve_in_mesh`], so a stone that would
/// reach into air is shrunk or dropped. Its value is still at most the pair's box bound,
/// so the early exits hold.
///
/// Returns `(value, design index, assignment)`; the value is `-inf` when no
/// pair fits.
fn solve_partial_piece(
    region: &ClipRegion<'_>,
    norms: &[Norm],
    min_width: f64,
    solver: &mut PartialSolver,
    pairs: &[Pair],
    mesh: Option<FitMesh<'_>>,
) -> (f64, u32, u8) {
    let mut best = (f64::NEG_INFINITY, 0u32, 0u8);
    for (attempt, pair) in pairs.iter().enumerate() {
        // The clipped value never exceeds the box bound, and the bounds only
        // fall from here on: nothing left can strictly beat the incumbent.
        if pair.bound <= best.0 || (attempt >= CLIP_SHORTLIST && best.0 > f64::NEG_INFINITY) {
            break;
        }
        let norm = &norms[pair.design as usize];
        let extents = caliper_extents(norm, usize::from(pair.orient));
        let floor = min_width_floor(min_width);
        let scale = match mesh {
            // The dual scale decides, except next to the floor: there the tableau solver
            // that places the stone decides, so the table and the layout builder agree.
            None => solver.max_k(region, extents).and_then(|k| {
                near_floor_decided(k, floor, || solver.solve_with(region, extents, None))
            }),
            // The mesh rows only shrink the region: a region without a stone of this pair
            // holds none with them.
            Some(mesh) => solver
                .max_k(region, extents)
                .filter(|&screen| screen >= floor * (1.0 - MESH_SCREEN_SLACK))
                .and_then(|_| solver.solve_in_mesh(region, extents, mesh))
                .map(|(k, _)| k),
        };
        if let Some(k) = scale
            && k >= floor
        {
            let val = norm.value_at(k, usize::from(pair.orient));
            if val > best.0 {
                best = (val, pair.design, pair.orient);
            }
        }
    }
    best
}

#[cfg(test)]
mod tests;
