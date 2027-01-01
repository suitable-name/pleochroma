//! The pattern stack: what every stone-fixed cell shows, at table-up and at a few rocked poses.
//!
//! The cells are points on the girdle plane (`y = 0`) of the stone, laid out as a square grid over
//! the bounding square of the outline. Every pose follows the ray of each cell along that pose's
//! view direction through the cell's own point, so a cell is the same spot of the stone at every
//! pose. The outline mask is the set of cells whose table-up ray hits the stone, and the regions
//! are thirds of the radius, normalised per direction by the outline's reach in that direction.
//! The figures that read the stack live in [`super::pattern_figures`].
//!
//! The light of a cell is followed as the pose figures follow it: every share that leaves the
//! stone is a leaf, and a birefringent stone carries one ray while its light stays coherent and
//! two from the split on. A cell's state is its class under the rated standard, an even dome
//! about the pose's line of sight with the standard head, whatever the scene's light. Its zone
//! weights, exit direction and path are those of its main leaf, the light path through the stone
//! that carries the most.

use std::f32::consts::{PI, TAU};

use glam::{DVec3, Vec3};
use serde::{Deserialize, Serialize};

use super::{
    STANDARD_HEAD_DEG,
    finished::FinishedStone,
    ledger::{
        CellClass, CellSquare, Head, Leaf, LeafPaths, LedgerSink, PathEvent, PoseFrame,
        PoseTraceError, Sky, StoneOutline, main_leaf_of, path_events, sample_budget,
        trace_square_cancellable, zone_shares_of,
    },
    prepared::PreparedEval,
};
use crate::{
    geometry::plane::GpuFacetPlane,
    optics::{materials::GemMaterial, raytracer::camera::FACE_UP_PITCH},
};

/// The version of the pattern model; a change of any definition below raises it.
pub const PATTERN_MODEL_VERSION: u32 = 2;

/// Region code of a cell outside the outline.
pub const REGION_OFF_STONE: u8 = 0;
/// Region code of the center third of the radius.
pub const REGION_CENTER: u8 = 1;
/// Region code of the middle third of the radius.
pub const REGION_MID: u8 = 2;
/// Region code of the outer third of the radius.
pub const REGION_RIM: u8 = 3;

/// Largest normalised radius that still counts as center.
const CENTER_RADIUS: f32 = 1.0 / 3.0;
/// Largest normalised radius that still counts as mid.
const MID_RADIUS: f32 = 2.0 / 3.0;
/// Direction bins the outline's reach is measured in; a multiple of 4 keeps a quarter turn exact.
const ANGLE_BINS: usize = 32;
/// Grid half extent, in girdle half-widths, when the design does not measure.
const FALLBACK_EXTENT_FACTOR: f32 = 1.05;
/// The largest rock angle; a rocked camera never goes below the horizon.
const MAX_ROCK_DEG: f32 = 89.0;

/// The largest grid side a [`PatternRequest`] is traced with; a larger `grid` is clamped to it.
pub const MAX_PATTERN_GRID: u16 = 256;

/// What one stack asks for: the grid and the rock.
///
/// The rock is a tilt of each of `rock_deg` (angles of zero are unused) toward each stone
/// azimuth of `rock_axes_deg`, both signs, after the table-up pose.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PatternRequest {
    /// Cells across the face: 40 for screening, 64 for reported figures; clamped to
    /// 1 through [`MAX_PATTERN_GRID`] (see [`Self::side`]).
    pub grid: u16,
    /// The rock angles in degrees; a value of zero or less leaves its slot unused. A request
    /// that comes over the wire is limited to 0 through 89 degrees: the network layer refuses a
    /// negative angle.
    pub rock_deg: [f32; 3],
    /// The stone azimuths in degrees of the two tilt directions.
    pub rock_axes_deg: [f32; 2],
    /// Shifts the grid by half a cell in both directions (the second grid of the final score).
    pub half_cell_shift: bool,
}

impl PatternRequest {
    /// The reported stack: grid 64, rock 2, 4 and 6 degrees on the axes 0 and 90, 13 poses.
    #[must_use]
    pub const fn rock() -> Self {
        Self {
            grid: 64,
            rock_deg: [2.0, 4.0, 6.0],
            rock_axes_deg: [0.0, 90.0],
            half_cell_shift: false,
        }
    }

    /// The screening stack: grid 40, rock 4 degrees only, 5 poses.
    #[must_use]
    pub const fn screening() -> Self {
        Self {
            grid: 40,
            rock_deg: [4.0, 0.0, 0.0],
            rock_axes_deg: [0.0, 90.0],
            half_cell_shift: false,
        }
    }

    /// [`Self::rock`] on the grid shifted by half a cell.
    #[must_use]
    pub const fn second_grid() -> Self {
        Self {
            half_cell_shift: true,
            ..Self::rock()
        }
    }

    /// How many poses the stack has: table-up plus both signs of every used rock angle on both axes.
    #[must_use]
    pub const fn pose_count(&self) -> usize {
        let mut used = 0;
        let mut slot = 0;
        while slot < self.rock_deg.len() {
            if self.rock_deg[slot] > 0.0 {
                used += 1;
            }
            slot += 1;
        }
        1 + 2 * self.rock_axes_deg.len() * used
    }

    /// The grid side in use: `grid` clamped to 1 through [`MAX_PATTERN_GRID`].
    ///
    /// A stored or hostile request cannot ask for an unbounded `grid * grid` stack.
    #[must_use]
    pub const fn side(&self) -> u16 {
        if self.grid < 1 {
            1
        } else if self.grid > MAX_PATTERN_GRID {
            MAX_PATTERN_GRID
        } else {
            self.grid
        }
    }
}

/// What one cell shows at one pose: its class under the rated standard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CellState {
    /// The ray misses the stone.
    Miss,
    /// The light through the stone makes the spot at least middle gray.
    Lit,
    /// Dark, and the viewer's head takes at least as much as everything else: the viewer's own
    /// reflection.
    Observer,
    /// Dark for another reason than the head or light that was not followed: the light that
    /// comes back is genuinely little.
    Unlit,
    /// Most of the light leaves through the back (a window).
    Leak,
    /// Dark, and most of the light that is not returned was not followed to an exit, so what
    /// it looks at is unresolved. Also a cell whose numbers are not all finite.
    Lost,
}

/// One cell at one pose.
///
/// The main leaf is the light path through the stone that carries the most, the first traced
/// on a tie. The reflection off the outside of the stone is never one.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PatternCell {
    /// The class of the cell.
    pub state: CellState,
    /// Red, green and blue zone weights of the main leaf's direction about the line of sight;
    /// zero for a window, for a lost cell, without a main leaf, with a main leaf through the
    /// back, and when more light was not followed than the main leaf carries.
    pub zone: [f32; 3],
    /// The direction of the main leaf in the stone frame; `None` without one.
    pub exit: Option<[f32; 3]>,
    /// A signature of the main leaf's path, every surface and whether the light passed or was
    /// reflected there; `None` without a main leaf.
    pub path: Option<u32>,
}

impl PatternCell {
    /// A ray that missed the stone.
    const MISS: Self = Self {
        state: CellState::Miss,
        zone: [0.0; 3],
        exit: None,
        path: None,
    };

    /// A cell on the stone without a number to read.
    const UNREADABLE: Self = Self {
        state: CellState::Lost,
        ..Self::MISS
    };

    /// The cell on the stone that holds `leaves`, whose paths lie in `facets`, and did not
    /// follow `unresolved` of its light, seen from the unit direction `eye` under `head`.
    pub(super) fn of_leaves(
        leaves: &[Leaf],
        facets: &[u16],
        unresolved: f32,
        eye: Vec3,
        head: Head,
    ) -> Self {
        let Some(budget) = sample_budget(leaves, unresolved, &Sky::standard(), eye, head) else {
            return Self::UNREADABLE;
        };
        let state = match budget.class() {
            CellClass::Window => CellState::Leak,
            CellClass::Lit => CellState::Lit,
            CellClass::Extinct { by_head: true } => CellState::Observer,
            CellClass::Extinct { by_head: false }
                if budget.u > budget.h.max(budget.k).max(budget.d) =>
            {
                CellState::Lost
            }
            CellClass::Extinct { by_head: false } => CellState::Unlit,
        };
        let main = main_leaf_of(leaves);
        let zone = if matches!(state, CellState::Leak | CellState::Lost) {
            [0.0; 3]
        } else {
            let [red, green, blue, ..] = zone_shares_of(leaves, unresolved, eye);
            [red, green, blue]
        };
        Self {
            state,
            zone,
            exit: main.map(|leaf| leaf.dir.to_array()),
            path: main.and_then(|leaf| {
                let start = usize::from(leaf.path_start);
                facets
                    .get(start..start + usize::from(leaf.path_len))
                    .and_then(path_signature)
            }),
        }
    }
}

/// A hash (FNV-1a) of the surfaces one leaf's light met, in order, each with whether it passed
/// through or was reflected there; `None` for an empty path.
pub(super) fn path_signature(path: &[u16]) -> Option<u32> {
    (!path.is_empty()).then(|| {
        path_events(path).fold(0x811c_9dc5_u32, |hash, (surface, event)| {
            let part = (u32::from(surface) << 1) | u32::from(event == PathEvent::Passes);
            (hash ^ part).wrapping_mul(0x0100_0193)
        })
    })
}

/// All cells of one pose, row-major (`row * grid + col`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatternPose {
    /// `grid * grid` cells; a cell outside the outline is [`CellState::Miss`].
    pub cells: Vec<PatternCell>,
}

/// The poses of one request on one stone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatternStack {
    /// Cells across the face.
    pub grid: u16,
    /// Per cell: 0 off the stone, 1 center, 2 mid, 3 rim (see [`REGION_CENTER`]); from table-up.
    pub region: Vec<u8>,
    /// Pose 0 is table-up, then the rock poses: per axis, the positive then the negative
    /// direction, each over the used rock angles in ascending slot order.
    pub poses: Vec<PatternPose>,
}

/// The half side, in model units, of the square grid of a stone with these `planes`.
///
/// `None` when the design does not measure. The square is centered on the stone's axis and
/// reaches 1 percent past the widest vertex in x or z. This measures `planes`; a stone that
/// carries its [`StoneOutline`] hands the same number to the pattern stack and the region
/// lightness without a measure.
#[must_use]
pub fn pattern_grid_half_extent(planes: &[GpuFacetPlane]) -> Option<f32> {
    StoneOutline::measure(planes).grid_reach()
}

/// The stone point `(x, z)` on the girdle plane of the cell in `row` and `col` of a grid.
///
/// `half_extent` is [`pattern_grid_half_extent`]; `half_cell_shift` is the request's flag.
#[must_use]
pub fn pattern_cell_point(
    half_extent: f32,
    grid: u16,
    half_cell_shift: bool,
    row: usize,
    col: usize,
) -> (f32, f32) {
    let cell = 2.0 * half_extent / f32::from(grid.clamp(1, MAX_PATTERN_GRID));
    let shift = if half_cell_shift { 0.5 } else { 0.0 };
    let at = |index: usize| (index as f32 + 0.5 + shift).mul_add(cell, -half_extent);
    (at(col), at(row))
}

/// Narrows a `f64` figure to the `f32` precision of the metrics geometry.
///
/// f32 is the metrics geometry precision; the values are in the normal float range.
pub(super) fn narrow(value: f64) -> f32 {
    crate::cast::f64_to_f32(value)
}

/// The bin index of a non-negative position along the bins.
///
/// The position is clamped to be non-negative and is below the bin count.
fn bin_index(position: f32) -> usize {
    crate::cast::f32_to_usize(position.max(0.0).floor())
}

/// The direction bin of the stone point `(x, z)`.
fn angle_bin(x: f32, z: f32) -> usize {
    let unit = ((z.atan2(x) + PI) / TAU).clamp(0.0, 1.0);
    bin_index(unit * ANGLE_BINS as f32).min(ANGLE_BINS - 1)
}

/// The half side of the grid of the stone `prepared` holds.
///
/// It is the reach of the outline the preparation holds (carried by the stone or measured by
/// the preparation), so no measure happens here; a stone whose design does not measure falls
/// back to the outline's half-width.
fn grid_half(prepared: &PreparedEval<'_>) -> f32 {
    prepared
        .outline()
        .grid_reach()
        .unwrap_or_else(|| prepared.outline().half_width() * FALLBACK_EXTENT_FACTOR)
}

/// Every cell point of `request`'s grid on the stone `prepared` holds, row-major.
pub(super) fn prepared_grid_points(
    prepared: &PreparedEval<'_>,
    request: &PatternRequest,
) -> Vec<(f32, f32)> {
    grid_points(request, grid_half(prepared))
}

/// Every cell point of the grid, row-major.
fn grid_points(request: &PatternRequest, half_extent: f32) -> Vec<(f32, f32)> {
    let grid = request.side();
    let side = usize::from(grid);
    (0..side)
        .flat_map(|row| {
            (0..side).map(move |col| {
                pattern_cell_point(half_extent, grid, request.half_cell_shift, row, col)
            })
        })
        .collect()
}

/// The `(yaw, pitch)` in radians of every pose of `request`, table-up first.
///
/// The tilt of angle `t` toward the azimuth `A` is the tilt profile's pose: pitch `90 - t`, yaw
/// `A` for the positive and `A + 180` for the negative direction.
fn pose_angles(request: &PatternRequest) -> Vec<(f32, f32)> {
    let mut poses = Vec::with_capacity(request.pose_count());
    poses.push((0.0_f32, FACE_UP_PITCH));
    for &axis in &request.rock_axes_deg {
        for flip in [0.0_f32, 180.0] {
            for &deg in &request.rock_deg {
                if deg > 0.0 {
                    poses.push((
                        (axis + flip).to_radians(),
                        (90.0 - deg.min(MAX_ROCK_DEG)).to_radians(),
                    ));
                }
            }
        }
    }
    poses
}

/// Keeps the cells of one pose of a stack.
struct CellSink<'a> {
    /// The region codes from table-up; empty at table-up itself, where every cell is kept.
    region: &'a [u8],
    side: usize,
    /// The unit vector from the stone to the eye of the pose.
    eye: Vec3,
    head: Head,
    cells: Vec<PatternCell>,
}

impl LedgerSink for CellSink<'_> {
    fn cell(
        &mut self,
        i: u16,
        j: u16,
        leaves: &[Leaf],
        _paths: &[LeafPaths],
        facets: &[u16],
        unresolved: f32,
    ) {
        let at = usize::from(j) * self.side + usize::from(i);
        if self.region.get(at) != Some(&REGION_OFF_STONE) {
            self.cells[at] =
                PatternCell::of_leaves(leaves, facets, unresolved, self.eye, self.head);
        }
    }

    fn miss(&mut self, _i: u16, _j: u16) {}
}

/// The region codes of the cells, from the table-up pose.
///
/// A cell's radius from the stone axis is divided by the largest radius of any on-stone cell in
/// its direction bin, so an oval's center is an oval; the thirds of that number are center, mid
/// and rim.
fn assign_regions(table_up: &[PatternCell], points: &[(f32, f32)]) -> Vec<u8> {
    regions_of_hits(
        table_up.iter().map(|cell| cell.state != CellState::Miss),
        points,
    )
}

/// [`assign_regions`] from which cells' table-up rays hit the stone (`hits`, in cell order): what
/// the region lightness has of its own table-up observations.
pub(super) fn regions_of_hits(hits: impl Iterator<Item = bool>, points: &[(f32, f32)]) -> Vec<u8> {
    let polar: Vec<Option<(f32, usize)>> = hits
        .zip(points)
        .map(|(hit, &(x, z))| hit.then(|| (x.hypot(z), angle_bin(x, z))))
        .collect();
    let mut reach = [0.0_f32; ANGLE_BINS];
    for &(radius, bin) in polar.iter().flatten() {
        reach[bin] = reach[bin].max(radius);
    }
    polar
        .iter()
        .map(|entry| {
            entry.map_or(REGION_OFF_STONE, |(radius, bin)| {
                region_of(radius, reach[bin])
            })
        })
        .collect()
}

/// The region code of a cell at `radius` in a direction whose outline reaches `reach`.
fn region_of(radius: f32, reach: f32) -> u8 {
    let normalised = if reach > 0.0 { radius / reach } else { 0.0 };
    if normalised <= CENTER_RADIUS {
        REGION_CENTER
    } else if normalised <= MID_RADIUS {
        REGION_MID
    } else {
        REGION_RIM
    }
}

/// A stack in which every ray missed: the stone has nothing to trace.
fn empty_stack(request: &PatternRequest) -> PatternStack {
    let side = usize::from(request.side());
    let cells = vec![PatternCell::MISS; side * side];
    PatternStack {
        grid: request.side(),
        region: vec![REGION_OFF_STONE; side * side],
        poses: vec![PatternPose { cells }; request.pose_count()],
    }
}

/// Traces the pattern stack of `stone` made of `material`, rated under the standard.
///
/// `None` when `cancelled` answered `true`. The poses are traced in order, and inside a pose
/// the rows are split over at most `max_threads` workers (`None` = the machine's parallelism, at
/// most 16) and collected in row order, so the stack is bit-identical for any thread count. A
/// stone without planes, or whose planes close no solid, gives a stack of misses.
#[must_use]
pub fn evaluate_pattern_stack_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    request: &PatternRequest,
    max_threads: Option<usize>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<PatternStack> {
    let Some(prepared) = PreparedEval::new_finished(stone, material) else {
        return Some(empty_stack(request));
    };
    if cancelled() {
        return None;
    }
    match trace_stack(&prepared, request, max_threads, cancelled) {
        Ok(stack) => stack,
        // The planes close no solid. The other refusal does not arise: the grid is clamped.
        Err(PoseTraceError::NoSolid | PoseTraceError::Grid(_)) => Some(empty_stack(request)),
    }
}

/// The stack of a prepared stone; `Ok(None)` when cancelled. The cells are those of the
/// table-up pose, and every pose sends its rays through them along its own view direction.
fn trace_stack(
    prepared: &PreparedEval<'_>,
    request: &PatternRequest,
    max_threads: Option<usize>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<Option<PatternStack>, PoseTraceError> {
    let points = prepared_grid_points(prepared, request);
    let side = usize::from(request.side());
    let square = CellSquare {
        center: PoseFrame::of(0.0, FACE_UP_PITCH),
        grid: request.side(),
        half: grid_half(prepared),
        half_cell_shift: request.half_cell_shift,
    };
    let head = Head::soft(STANDARD_HEAD_DEG);
    let mut region = Vec::new();
    let mut poses = Vec::with_capacity(request.pose_count());
    for (yaw, pitch) in pose_angles(request) {
        let pose = PoseFrame::of(yaw, pitch);
        let mut sink = CellSink {
            region: &region,
            side,
            // As the ledger takes it: no component is a negative zero.
            eye: (DVec3::ZERO - pose.forward).as_vec3(),
            head,
            cells: vec![PatternCell::MISS; side * side],
        };
        if !trace_square_cancellable(prepared, square, pose, max_threads, cancelled, &mut sink)? {
            return Ok(None);
        }
        let cells = sink.cells;
        if region.is_empty() {
            region = assign_regions(&cells, &points);
        }
        poses.push(PatternPose { cells });
    }
    Ok(Some(PatternStack {
        grid: request.side(),
        region,
        poses,
    }))
}
