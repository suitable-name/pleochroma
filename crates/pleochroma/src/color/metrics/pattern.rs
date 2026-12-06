//! The pattern stack: one center ray per stone-fixed cell, at table-up and at a few rocked poses.
//!
//! The cells are points on the girdle plane (`y = 0`) of the stone, laid out as a square grid over
//! the bounding square of the outline. Every pose fires the ray of each cell along that pose's
//! view direction through the cell's own point, so a cell is the same spot of the stone at every
//! pose. The outline mask is the set of cells whose table-up ray hits the stone, and the regions
//! are thirds of the radius, normalised per direction by the outline's reach in that direction.
//! The figures that read the stack live in [`super::pattern_figures`].
//!
//! The rays are classified by the same code as the 18 x 18 fan ([`classify_ray`]), with the
//! head-shadow cone centred on the pose's own view direction. An anisotropic stone is traced as
//! its ordinary mode only (unlike the diagnostic image, which traces both eigenmodes).

use std::f32::consts::{PI, TAU};

use glam::{DVec3, Vec3};
use serde::{Deserialize, Serialize};

use super::{
    aset::AsetZoneWeights,
    camera::camera_view_basis,
    classify::{ApertureSampleContext, RayClassification, classify_ray},
    finished::FinishedStone,
    image_types::{ExtinctionReason, RayDetail},
    pose_batch::resolve_threads,
    prepared::PreparedEval,
};
use crate::{
    geometry::{plane::GpuFacetPlane, stone_metrics::measure_solid_with_vertices},
    optics::{
        materials::GemMaterial,
        raytracer::{EnvironmentSource, Ray},
    },
};

/// The version of the pattern model; a change of any definition below raises it.
pub const PATTERN_MODEL_VERSION: u32 = 1;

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
/// The grid reaches this much past the outline's widest vertex.
const GRID_MARGIN: f64 = 1.01;
/// Grid half extent, in girdle half-widths, when the design does not measure.
const FALLBACK_EXTENT_FACTOR: f32 = 1.05;
/// The largest rock angle; a rocked camera never goes below the horizon.
const MAX_ROCK_DEG: f32 = 89.0;
/// A worker asks the cancel hook before every this many cells.
const CANCEL_STRIDE: usize = 64;
/// The ray origins stand this many times as far back as the fan's, so they are outside the stone.
const STANDOFF_FACTOR: f32 = 2.0;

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
    /// The rock angles in degrees; a value of zero or less leaves its slot unused.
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

/// What the center ray of one cell did at one pose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CellState {
    /// The ray misses the stone.
    Miss,
    /// Upward exit outside the head-shadow cone, looking at a light.
    Lit,
    /// Upward exit inside the head-shadow cone: the viewer's own reflection.
    Observer,
    /// Upward exit that looks at no light.
    Unlit,
    /// The ray leaves through the pavilion (a window).
    Leak,
    /// The ray never leaves upward: side exit, bounce budget, or blocked at entry.
    Lost,
}

/// One cell at one pose.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PatternCell {
    /// What the ray did.
    pub state: CellState,
    /// Red, green and blue zone weights of the exit direction; zero without an upward exit.
    pub zone: [f32; 3],
    /// The world exit direction; zero without an upward exit.
    pub exit: [f32; 3],
    /// A signature of the facet sequence (entry facet, bounce count, exit facet).
    pub path: u32,
}

impl PatternCell {
    /// A ray that missed the stone.
    const MISS: Self = Self {
        state: CellState::Miss,
        zone: [0.0; 3],
        exit: [0.0; 3],
        path: 0,
    };

    /// The cell of a classified ray; `detail` carries the facets and the reason of an extinct ray.
    fn from_class(class: Option<&RayClassification>, detail: &RayDetail) -> Self {
        let path = path_signature(detail);
        let lost = Self {
            state: CellState::Lost,
            zone: [0.0; 3],
            exit: [0.0; 3],
            path,
        };
        match class {
            None => Self::MISS,
            Some(
                RayClassification::Invalid
                | RayClassification::EntryBlocked
                | RayClassification::Extinct { exit_dir: None },
            ) => lost,
            Some(RayClassification::Windowed) => Self {
                state: CellState::Leak,
                ..lost
            },
            Some(RayClassification::Extinct {
                exit_dir: Some(dir),
            }) => {
                let state = if detail.reason == ExtinctionReason::ObserverShadow {
                    CellState::Observer
                } else {
                    CellState::Unlit
                };
                Self::upward(state, *dir, lost)
            }
            Some(RayClassification::Returned(ray)) => {
                Self::upward(CellState::Lit, ray.exit_dir, lost)
            }
        }
    }

    /// A cell with an upward exit along `dir`; a direction that is not finite makes it `lost`.
    fn upward(state: CellState, dir: Vec3, lost: Self) -> Self {
        if !dir.is_finite() {
            return lost;
        }
        let weights = AsetZoneWeights::from_exit(dir);
        Self {
            state,
            zone: [weights.red, weights.green, weights.blue],
            exit: dir.to_array(),
            path: lost.path,
        }
    }
}

/// The signature of a ray's facet sequence: entry facet, exit facet and bounce count, hashed.
fn path_signature(detail: &RayDetail) -> u32 {
    let facet = |facet: Option<usize>| {
        facet.map_or(u32::MAX, |index| {
            u32::try_from(index).unwrap_or(u32::MAX - 1)
        })
    };
    [
        facet(detail.entry_facet),
        facet(detail.exit_facet),
        detail.bounces,
    ]
    .into_iter()
    .fold(0x811c_9dc5_u32, |hash, part| {
        (hash ^ part).wrapping_mul(0x0100_0193)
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
/// reaches 1 percent past the widest vertex in x or z.
#[must_use]
pub fn pattern_grid_half_extent(planes: &[GpuFacetPlane]) -> Option<f32> {
    let converted: Vec<(DVec3, f64)> = planes
        .iter()
        .map(|plane| {
            (
                DVec3::new(
                    f64::from(plane.normal[0]),
                    f64::from(plane.normal[1]),
                    f64::from(plane.normal[2]),
                ),
                -f64::from(plane.d),
            )
        })
        .collect();
    let (_, vertices) = measure_solid_with_vertices(&converted)?;
    let reach = vertices
        .iter()
        .map(|vertex| vertex.x.abs().max(vertex.z.abs()))
        .fold(0.0_f64, f64::max);
    if reach.is_finite() && reach > 0.0 {
        Some(narrow(reach * GRID_MARGIN))
    } else {
        None
    }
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
#[expect(
    clippy::cast_possible_truncation,
    reason = "f32 is the metrics geometry precision; the values are in the normal float range"
)]
pub(super) const fn narrow(value: f64) -> f32 {
    value as f32
}

/// The bin index of a non-negative position along the bins.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the position is clamped to be non-negative and is below the bin count"
)]
const fn bin_index(position: f32) -> usize {
    position.max(0.0).floor() as usize
}

/// The direction bin of the stone point `(x, z)`.
fn angle_bin(x: f32, z: f32) -> usize {
    let unit = ((z.atan2(x) + PI) / TAU).clamp(0.0, 1.0);
    bin_index(unit * ANGLE_BINS as f32).min(ANGLE_BINS - 1)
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
    poses.push((0.0_f32, 90.0_f32.to_radians()));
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

/// The camera frame of one pose and the offset of its ray origins from their stone points.
#[derive(Clone, Copy)]
struct PoseFrame {
    forward: Vec3,
    right: Vec3,
    up: Vec3,
    /// From a stone point back along the view direction to where its ray starts.
    behind: Vec3,
}

/// The frame of the pose `(yaw, pitch)` for `prepared`'s stone.
fn pose_frame(prepared: &PreparedEval<'_>, yaw: f32, pitch: f32) -> PoseFrame {
    let (forward, right, up) = camera_view_basis(yaw, pitch);
    let behind = prepared.fan.origin(forward, right, up, 0.0, 0.0) * STANDOFF_FACTOR;
    PoseFrame {
        forward,
        right,
        up,
        behind,
    }
}

/// The ray classification context of one pose; no Fire companions are traced.
const fn aperture_context<'p>(
    prepared: &'p PreparedEval<'_>,
    frame: PoseFrame,
) -> ApertureSampleContext<'p> {
    ApertureSampleContext {
        stone: prepared.stone(),
        nd: prepared.nd,
        n_f: prepared.n_f,
        n_c: prepared.n_c,
        cam_forward: frame.forward,
        cam_right: frame.right,
        cam_up: frame.up,
        fan: prepared.fan,
        lighting: &prepared.lighting,
        want_fire: false,
    }
}

/// The cell at the stone point `(x, z)`: the ray of the pose through it along the view direction.
fn trace_cell(ctx: &ApertureSampleContext<'_>, behind: Vec3, (x, z): (f32, f32)) -> PatternCell {
    let ray = Ray {
        origin: Vec3::new(x, 0.0, z) + behind,
        dir: ctx.cam_forward,
    };
    let mut detail = RayDetail::default();
    let class = classify_ray(ctx, ray, -ctx.cam_forward, Some(&mut detail));
    PatternCell::from_class(class.as_ref(), &detail)
}

/// What the workers of one stack share.
struct Tracer<'a, 'p> {
    prepared: &'a PreparedEval<'p>,
    points: &'a [(f32, f32)],
    threads: usize,
    cancelled: &'a (dyn Fn() -> bool + Sync),
}

impl Tracer<'_, '_> {
    /// The cells at the listed `indices` for one pose, in the order of `indices`; `None` when the
    /// cancel hook answered `true`.
    ///
    /// Worker `t` takes the cells `t`, `t + threads`, ... of the list and every cell lands in the
    /// slot it owns, so the result does not depend on the thread count.
    fn trace_pose(&self, (yaw, pitch): (f32, f32), indices: &[usize]) -> Option<Vec<PatternCell>> {
        let frame = pose_frame(self.prepared, yaw, pitch);
        let threads = self.threads.clamp(1, indices.len().max(1));
        if threads == 1 {
            return self.worker(frame, indices, 0, 1);
        }
        let per_thread: Vec<Option<Vec<PatternCell>>> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..threads)
                .map(|first| scope.spawn(move || self.worker(frame, indices, first, threads)))
                .collect();
            let mut joined = Vec::with_capacity(threads);
            for handle in handles {
                joined.push(
                    handle
                        .join()
                        .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
                );
            }
            joined
        });
        let mut out = vec![PatternCell::MISS; indices.len()];
        for (first, values) in per_thread.into_iter().enumerate() {
            for (k, value) in values?.into_iter().enumerate() {
                out[first + k * threads] = value;
            }
        }
        Some(out)
    }

    /// The cells `first`, `first + step`, ... of `indices`; `None` on cancel.
    fn worker(
        &self,
        frame: PoseFrame,
        indices: &[usize],
        first: usize,
        step: usize,
    ) -> Option<Vec<PatternCell>> {
        let ctx = aperture_context(self.prepared, frame);
        let mut cells = Vec::with_capacity(indices.len() / step + 1);
        for (done, &index) in indices.iter().skip(first).step_by(step).enumerate() {
            if done.is_multiple_of(CANCEL_STRIDE) && (self.cancelled)() {
                return None;
            }
            cells.push(trace_cell(&ctx, frame.behind, self.points[index]));
        }
        Some(cells)
    }
}

/// The region codes of the cells, from the table-up pose.
///
/// A cell's radius from the stone axis is divided by the largest radius of any on-stone cell in
/// its direction bin, so an oval's center is an oval; the thirds of that number are center, mid
/// and rim.
fn assign_regions(table_up: &[PatternCell], points: &[(f32, f32)]) -> Vec<u8> {
    let polar: Vec<Option<(f32, usize)>> = table_up
        .iter()
        .zip(points)
        .map(|(cell, &(x, z))| {
            (cell.state != CellState::Miss).then(|| (x.hypot(z), angle_bin(x, z)))
        })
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

/// A stack in which every ray missed: the stone has no planes to trace.
fn empty_stack(request: &PatternRequest) -> PatternStack {
    let side = usize::from(request.side());
    let cells = vec![PatternCell::MISS; side * side];
    PatternStack {
        grid: request.side(),
        region: vec![REGION_OFF_STONE; side * side],
        poses: vec![PatternPose { cells }; request.pose_count()],
    }
}

/// Traces the pattern stack of `stone` made of `material` under `environment`.
///
/// `None` only when `cancelled` answered `true`. The poses are traced in order, and inside a pose
/// the cells are split over at most `max_threads` workers (`None` = the machine's parallelism, at
/// most 16) that each write the slots they own, so the stack is bit-identical for any thread
/// count. A stone without planes gives a stack of misses.
#[must_use]
pub fn evaluate_pattern_stack_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    request: &PatternRequest,
    max_threads: Option<usize>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<PatternStack> {
    let Some(prepared) =
        PreparedEval::new_finished(stone.geom, stone.finishes, material, environment)
    else {
        return Some(empty_stack(request));
    };
    let angles = pose_angles(request);
    let (table_up_angle, rock_angles) = angles.split_first()?;
    let half_extent = pattern_grid_half_extent(stone.geom.planes)
        .unwrap_or_else(|| prepared.fan.half_width() * FALLBACK_EXTENT_FACTOR);
    let points = grid_points(request, half_extent);
    let tracer = Tracer {
        prepared: &prepared,
        points: &points,
        threads: resolve_threads(max_threads),
        cancelled,
    };
    if cancelled() {
        return None;
    }
    let all: Vec<usize> = (0..points.len()).collect();
    let table_up = tracer.trace_pose(*table_up_angle, &all)?;
    let region = assign_regions(&table_up, &points);
    let on_stone: Vec<usize> = (0..points.len())
        .filter(|&index| region[index] != REGION_OFF_STONE)
        .collect();
    let mut poses = Vec::with_capacity(angles.len());
    poses.push(PatternPose { cells: table_up });
    for &angle in rock_angles {
        let pose_cells = tracer.trace_pose(angle, &on_stone)?;
        let mut cells = vec![PatternCell::MISS; points.len()];
        for (&index, cell) in on_stone.iter().zip(pose_cells) {
            cells[index] = cell;
        }
        poses.push(PatternPose { cells });
    }
    Some(PatternStack {
        grid: request.side(),
        region,
        poses,
    })
}
