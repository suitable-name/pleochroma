//! The two rock layers of Optical Diagnostics: "Static When Rocked" and "Viewer's Reflection".
//!
//! The states come from the pattern stack of the stone (table up, rocked, under the grading tray),
//! not from the viewport light. Each viewport pixel looks up the stone-fixed cell its ray enters
//! through: the entry point on a crown facet, projected along the stone axis onto the girdle plane
//! (`y = 0`), is the point handed to `pattern_cell_at`. That is exact for the table-up pose the
//! states were scored at.
//!
//! The stack is traced only on request, and at most once for one stone (planes, tools, finishes)
//! and material: a new capture of the same stone under another camera, light or exposure reuses
//! it. This module holds the pure parts: the layer flags, the crown-entry search and cell lookup,
//! the map painting and the trace body of the stack under the grading tray.
//!
//! The layers are drawn only for rays that enter on the crown side, and only while the camera is
//! above the girdle plane. Tools (cylinder cuts) are not part of the entry search; the cells are
//! still the stack's, which traced the whole stone.

use crate::trials::NoPattern;
use glam::Vec3;
use pleochroma::{
    cast::f32_to_u8,
    color::metrics::{
        FinishedStone, PatternRequest, PatternStack, evaluate_pattern_stack_finished,
        pattern_grid_half_extent,
    },
    geometry::{
        plane::GpuFacetPlane,
        tool::{StoneGeometry, ToolPrimitive},
    },
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, FacetFinish},
    },
    renderer::{
        pattern_overlay::{PatternLayer, pattern_cell_at},
        tonemap::live_cpu_budget,
    },
};

/// The longer edge of the drawn map in pixels, as the refined diagnostic pass.
pub const MAP_EDGE: u32 = 320;

/// The hatch period, in beauty pixels, of the static layer.
///
/// The windowing layer uses 7 on the other diagonal, so the two never read as one.
pub const HATCH_PERIOD: u32 = 6;

/// Bit of a cell's flags: the same lit state in every pose.
pub const STATIC_BIT: u8 = 1;

/// Bit of a cell's flags: the viewer's reflection at the table-up pose.
pub const VIEWER_BIT: u8 = 2;

/// The static layer's data colors, normal and high contrast: the Extinction colors of the
/// optical overlay, as the table-up maps of `pattern_overlay` use them.
const STATIC_RGB: [[f32; 3]; 2] = [[0.85, 0.3, 0.75], [1.0, 0.45, 0.9]];

/// The viewer's reflection data colors, normal and high contrast: the Windowing colors of the
/// optical overlay, as the table-up maps of `pattern_overlay` use them.
const VIEWER_RGB: [[f32; 3]; 2] = [[0.0, 0.65, 1.0], [0.0, 0.85, 1.0]];

/// The smallest upward normal component of a crown facet.
///
/// Girdle facets stand upright (zero) and pavilion facets point down, so neither lets a layer
/// through.
const CROWN_MIN_NORMAL_Y: f32 = 1.0e-3;

/// A ray this close to parallel with a facet plane is treated as parallel.
const PARALLEL_EPSILON: f32 = 1.0e-9;

/// The cell value of a pixel whose ray reaches no cell.
const NO_CELL: u32 = u32::MAX;

/// Shown under "Look at This Design" when the pattern trace could not be started.
pub const NOTE_NOT_STARTED: &str = "The look could not be started.";

/// Shown under "Look at This Design" when the trace ended without a stack.
pub const NOTE_FAILED: &str = "This design could not be looked at.";

/// Shown under "Look at This Design" when the window holds no solved stone.
pub const NOTE_NO_STONE: &str = "There is no solved stone to look at. Solve the design first.";

/// The smallest hatch period, in map pixels, that still leaves gaps between the lines.
pub const MIN_MAP_HATCH_PERIOD: u32 = 3;

/// A stone a pattern stack is traced for: its planes, tools, finishes and material.
pub struct PatternStone<'a> {
    /// The facet planes.
    pub planes: &'a [GpuFacetPlane],
    /// The concave tools cut out of `planes`; empty for a planar stone.
    pub tools: &'a [ToolPrimitive],
    /// The finish of each facet; empty for a polished stone.
    pub finishes: &'a [FacetFinish],
    /// The traced material.
    pub material: &'a GemMaterial,
}

/// A traced stack with what the cell lookup needs.
#[derive(Clone, Debug, PartialEq)]
pub struct Traced {
    /// The traced stack.
    pub stack: PatternStack,
    /// The half side of the square grid, in model units.
    pub half_extent: f32,
    /// Whether the grid is shifted by half a cell in both directions.
    pub half_cell_shift: bool,
}

/// Everything the per-pixel lookup reads.
#[derive(Clone, Copy, Debug)]
pub struct CellGrid<'a> {
    /// The traced stack the cells belong to.
    pub stack: &'a PatternStack,
    /// The half side of the square grid, in model units.
    pub half_extent: f32,
    /// Whether the grid is shifted by half a cell in both directions.
    pub half_cell_shift: bool,
}

/// Traces the stack of `stone` under the grading tray.
///
/// `cancelled` is asked between cells of a pose. On wasm the stack is traced on the calling
/// thread alone; native builds spread each pose over the display share of the CPU budget.
///
/// # Errors
///
/// [`NoPattern::NoStone`] for a stone without an extent and [`NoPattern::Cancelled`] for a
/// cancelled trace.
pub fn trace(
    stone: &PatternStone<'_>,
    cancelled: impl Fn() -> bool + Sync,
) -> Result<Traced, NoPattern> {
    let half_extent = pattern_grid_half_extent(stone.planes).ok_or(NoPattern::NoStone)?;
    let request = PatternRequest::rock();
    let threads = live_cpu_budget::partition().1;
    let stack = evaluate_pattern_stack_finished(
        FinishedStone::new(
            StoneGeometry {
                planes: stone.planes,
                tools: stone.tools,
            },
            stone.finishes,
        ),
        stone.material,
        &request,
        Some(threads),
        &cancelled,
    )
    .ok_or(NoPattern::Cancelled)?;
    Ok(Traced {
        stack,
        half_extent,
        half_cell_shift: request.half_cell_shift,
    })
}

/// The layer bits of every cell, row-major.
#[must_use]
pub fn flags_of(stack: &PatternStack) -> Vec<u8> {
    let cells = usize::from(stack.grid) * usize::from(stack.grid);
    (0..cells)
        .map(|index| {
            let mut flags = 0;
            if PatternLayer::StaticWhenRocked.contains(stack, index) {
                flags |= STATIC_BIT;
            }
            if PatternLayer::ViewerReflection.contains(stack, index) {
                flags |= VIEWER_BIT;
            }
            flags
        })
        .collect()
}

/// Which layers are drawn, and how.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paint {
    /// Whether the static layer's hatch is drawn.
    pub static_layer: bool,
    /// Whether the viewer's reflection fill is drawn.
    pub viewer_layer: bool,
    /// Whether the high-contrast layer colors are used.
    pub high_contrast: bool,
    /// The layer opacity, clamped to `0..=1`.
    pub opacity: f32,
}

/// An 8-bit channel from a value already scaled to `0..=255`: rounded, saturating.
#[must_use]
pub fn to_byte(scaled: f32) -> u8 {
    f32_to_u8(scaled.round().clamp(0.0, 255.0))
}

/// The straight-alpha bytes of a layer color at `alpha`.
#[must_use]
pub fn rgba(color: [f32; 3], alpha: u8) -> [u8; 4] {
    let [red, green, blue] = color.map(|channel| to_byte(channel * 255.0));
    [red, green, blue, alpha]
}

/// Whether beauty pixel `(x, y)` is on the static layer's hatch line (the anti-diagonal),
/// summed in 64 bits so a coordinate near `u32::MAX` cannot overflow.
#[must_use]
pub const fn on_hatch(x: u32, y: u32, period: u32) -> bool {
    let period = period as u64;
    (x as u64 + period - (y as u64 % period)).is_multiple_of(period)
}

/// The hatch period in MAP pixels: [`HATCH_PERIOD`] beauty pixels scaled by the map's reduction
/// of the frame, never below [`MIN_MAP_HATCH_PERIOD`].
///
/// The line is one map pixel wide, so the hatch is applied after the resampling: sampling it at
/// beauty coordinates would make every sampled coordinate a multiple of the reduction and turn
/// the hatch solid at six times.
#[must_use]
pub fn map_hatch_period(frame: u32, map: u32) -> u32 {
    let frame = u64::from(frame.max(1));
    let scaled = (u64::from(HATCH_PERIOD) * u64::from(map) + frame / 2) / frame;
    u32::try_from(scaled)
        .unwrap_or(HATCH_PERIOD)
        .clamp(MIN_MAP_HATCH_PERIOD, HATCH_PERIOD)
}

/// The color of one pixel from its cell's flags, or `None` for a pixel the layers leave clear.
///
/// The viewer's reflection is a fill and wins over the static hatch where both mark a cell.
#[must_use]
pub fn pixel_color(flags: u8, at: [u32; 2], period: u32, paint: &Paint) -> Option<[u8; 4]> {
    let alpha = to_byte(paint.opacity.clamp(0.0, 1.0) * 255.0);
    let mode = usize::from(paint.high_contrast);
    if paint.viewer_layer && flags & VIEWER_BIT != 0 {
        return Some(rgba(VIEWER_RGB[mode], alpha));
    }
    (paint.static_layer && flags & STATIC_BIT != 0 && on_hatch(at[0], at[1], period))
        .then(|| rgba(STATIC_RGB[mode], alpha))
}

/// A drawn map: straight-alpha RGBA8, top row first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapImage {
    /// Map width in pixels.
    pub width: u32,
    /// Map height in pixels.
    pub height: u32,
    /// `width * height * 4` straight-alpha RGBA bytes, top row first.
    pub bytes: Vec<u8>,
}

/// The map extent for a beauty frame: the longer edge becomes `MAP_EDGE`, never larger than the
/// frame, every edge at least one pixel.
#[must_use]
pub fn map_extent(frame: [u32; 2]) -> [u32; 2] {
    let longest = u64::from(frame[0].max(frame[1]).max(1));
    let edge = u64::from(MAP_EDGE);
    frame.map(|side| {
        if longest <= edge {
            return side.max(1);
        }
        let scaled = (u64::from(side) * edge + longest / 2) / longest;
        u32::try_from(scaled).unwrap_or(MAP_EDGE).max(1)
    })
}

/// The point where a ray enters the stone through a crown facet, or `None`.
///
/// The stone is the convex solid `n . x + d <= 0` over the planes. A ray that misses it, enters
/// through a girdle or pavilion facet, or starts inside it has no entry here.
#[must_use]
pub fn crown_entry(planes: &[GpuFacetPlane], origin: Vec3, dir: Vec3) -> Option<Vec3> {
    let mut enter = f32::NEG_INFINITY;
    let mut enter_plane = None;
    let mut leave = f32::INFINITY;
    for (index, plane) in planes.iter().enumerate() {
        let normal = Vec3::from_array(plane.normal);
        let slope = normal.dot(dir);
        let room = -(normal.dot(origin) + plane.d);
        if slope.abs() < PARALLEL_EPSILON {
            if room < 0.0 {
                return None;
            }
            continue;
        }
        let at = room / slope;
        if slope < 0.0 {
            if at > enter {
                enter = at;
                enter_plane = Some(index);
            }
        } else if at < leave {
            leave = at;
        }
        if enter > leave {
            return None;
        }
    }
    let facet = planes.get(enter_plane?)?;
    (enter > 0.0 && enter <= leave && facet.normal[1] > CROWN_MIN_NORMAL_Y)
        .then_some(origin + dir * enter)
}

/// What the cell lookup depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HitKey {
    sensed: u64,
    pose: [u32; 3],
    roll: u32,
    pan: [u32; 2],
    frame: [u32; 2],
}

impl HitKey {
    /// The key of stack `sensed` seen from `pose` (`[yaw, pitch, distance]`), with the
    /// camera's `roll` and `pan`, over a beauty frame of `frame` pixels.
    #[must_use]
    pub fn new(sensed: u64, pose: [f32; 3], roll: f32, pan: [f32; 2], frame: [u32; 2]) -> Self {
        Self {
            sensed,
            pose: pose.map(f32::to_bits),
            roll: roll.to_bits(),
            pan: pan.map(f32::to_bits),
            frame,
        }
    }
}

/// The cell every map pixel's ray lands in, row-major, top row first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HitMap {
    key: HitKey,
    extent: [u32; 2],
    cells: Vec<u32>,
}

impl HitMap {
    /// What the lookup was made for.
    #[must_use]
    pub const fn key(&self) -> HitKey {
        self.key
    }

    /// The map's extent `[width, height]`.
    #[must_use]
    pub const fn extent(&self) -> [u32; 2] {
        self.extent
    }

    /// The cell of map pixel `index`, if its ray reaches one.
    #[must_use]
    pub fn cell(&self, index: usize) -> Option<usize> {
        self.cells
            .get(index)
            .copied()
            .filter(|&cell| cell != NO_CELL)
            .and_then(|cell| usize::try_from(cell).ok())
    }
}

/// The frame coordinate of the centre of map pixel `at` of a `map`-sized map laid over a
/// beauty frame of `frame` pixels.
///
/// The beauty frame is mapped onto the map's extent, so a reduced draft and the full pass
/// sample the same frame points.
#[must_use]
pub fn beauty_coord(at: [u32; 2], frame: [u32; 2], map: [u32; 2]) -> [f32; 2] {
    let along =
        |axis: usize| (at[axis] as f32 + 0.5) * frame[axis] as f32 / map[axis].max(1) as f32;
    [along(0), along(1)]
}

/// The cell of map pixel `at`: its ray's entry point on a crown facet, the cell there.
///
/// `frame` is the beauty frame the map is drawn on and `map` the map's own extent
/// ([`map_extent`]).
#[must_use]
pub fn sample(
    planes: &[GpuFacetPlane],
    grid: &CellGrid<'_>,
    camera: &Camera,
    frame: [u32; 2],
    map: [u32; 2],
    at: [u32; 2],
) -> Option<usize> {
    let [x, y] = beauty_coord(at, frame, map);
    let ray = camera.generate_ray(x, y, frame[0] as f32, frame[1] as f32, 0.0, 0.0);
    let entry = crown_entry(planes, ray.origin, ray.dir)?;
    pattern_cell_at(
        grid.stack,
        grid.half_extent,
        grid.half_cell_shift,
        (entry.x, entry.z),
    )
}

/// Traces the cell of every map pixel for one camera over a beauty frame of `frame` pixels.
///
/// `None` for an empty frame. A pixel whose ray misses the stone, enters below the crown or lands
/// in no cell has no cell.
#[must_use]
pub fn trace_hits(
    key: HitKey,
    planes: &[GpuFacetPlane],
    grid: &CellGrid<'_>,
    camera: &Camera,
) -> Option<HitMap> {
    let frame = key.frame;
    if frame[0] == 0 || frame[1] == 0 {
        return None;
    }
    let map = map_extent(frame);
    let count = map[0] as usize * map[1] as usize;
    let cells = (0..count)
        .map(|index| {
            let index = u32::try_from(index).unwrap_or(u32::MAX);
            let at = [index % map[0], index / map[0]];
            sample(planes, grid, camera, frame, map, at)
                .and_then(|cell| u32::try_from(cell).ok())
                .unwrap_or(NO_CELL)
        })
        .collect();
    Some(HitMap {
        key,
        extent: map,
        cells,
    })
}

/// Paints the layers over the traced cells of a map: a pixel with no cell stays transparent.
#[must_use]
pub fn paint_map(hits: &HitMap, flags: &[u8], frame: [u32; 2], paint: &Paint) -> MapImage {
    let map = hits.extent();
    let period = map_hatch_period(frame[0], map[0]);
    let mut bytes = vec![0_u8; map[0] as usize * map[1] as usize * 4];
    for (index, pixel) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let Some(cell) = hits.cell(index) else {
            continue;
        };
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        let at = [index % map[0], index / map[0]];
        let flags = flags.get(cell).copied().unwrap_or(0);
        if let Some(color) = pixel_color(flags, at, period, paint) {
            pixel.copy_from_slice(&color);
        }
    }
    MapImage {
        width: map[0],
        height: map[1],
        bytes,
    }
}

/// Draws the layers over the cells of `planes` seen from `camera` over a beauty frame of
/// `frame` pixels: the cell lookup, then the painting.
///
/// `None` for an empty frame.
#[must_use]
pub fn draw_map(
    planes: &[GpuFacetPlane],
    grid: &CellGrid<'_>,
    flags: &[u8],
    camera: &Camera,
    frame: [u32; 2],
    paint: &Paint,
) -> Option<MapImage> {
    let key = HitKey::new(0, [0.0; 3], 0.0, [0.0, 0.0], frame);
    let hits = trace_hits(key, planes, grid, camera)?;
    Some(paint_map(&hits, flags, frame, paint))
}
