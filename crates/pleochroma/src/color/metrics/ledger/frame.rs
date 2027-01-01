//! What is measured of a stone once, and the frames a pose lays its sampling square in.
//!
//! The square lies in the view plane through the stone's origin. Column `i` runs along
//! [`PoseFrame::right`] and row `j` along [`PoseFrame::down`], so row 0 is at the top of the
//! picture, and every cell takes both coordinates from [`pattern_cell_point`].

use glam::{DVec3, Vec3};

use super::super::{
    model::GRID_MARGIN,
    pattern::{MAX_PATTERN_GRID, pattern_cell_point},
};
use crate::{
    geometry::{plane::GpuFacetPlane, stone_metrics::measure_solid_with_vertices},
    optics::raytracer::camera::{FACE_UP_PITCH, Ray},
};

/// Below this cosine of the pitch the camera is at a pole and `right` follows the yaw, as in
/// the render camera.
const POLE_COSINE: f64 = 1.0e-4;

/// Half-width assumed when the design does not measure (an unfinished plane set).
const FALLBACK_HALF_WIDTH: f32 = 1.0;

#[cfg(test)]
thread_local! {
    /// How many times this thread measured a stone outline (test instrumentation).
    static EXTENT_MEASUREMENTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The number of [`StoneOutline::measure`] calls this thread has made (test instrumentation).
#[cfg(test)]
pub(in crate::color::metrics) fn extent_measurements_on_this_thread() -> usize {
    EXTENT_MEASUREMENTS.with(std::cell::Cell::get)
}

/// The outline of one stone, in model units: the vertices of its planes' solid and the sizes
/// read off them.
///
/// For a stone with concave tools this is the outline of its convex shell. Measuring
/// enumerates every plane triple, far more than one evaluation costs, so a caller that scores
/// one stone many times measures once and carries the value in the
/// [`FinishedStone`](crate::color::metrics::FinishedStone); without it every call measures.
#[derive(Clone, Debug, PartialEq)]
pub struct StoneOutline {
    plane_bits: std::sync::Arc<[[u32; 4]]>,
    /// The vertices of the finished solid; empty when the planes close no solid.
    vertices: Vec<DVec3>,
    /// The girdle half-width.
    half_width: f32,
    /// The radius of the sphere around the model origin that holds every vertex; zero when
    /// the design does not measure.
    radius: f32,
    /// The half side of the pattern grid, read off the same vertices; `None` when the design
    /// does not measure.
    grid_reach: Option<f32>,
}

fn plane_bits(plane: &GpuFacetPlane) -> [u32; 4] {
    [plane.normal[0], plane.normal[1], plane.normal[2], plane.d].map(f32::to_bits)
}

/// The half side of the pattern grid of a stone with these vertices: 1 percent past the widest
/// vertex in x or z; `None` when that reach is not a positive finite number.
fn grid_reach_of(vertices: &[DVec3]) -> Option<f32> {
    let reach = vertices
        .iter()
        .map(|vertex| vertex.x.abs().max(vertex.z.abs()))
        .fold(0.0_f64, f64::max);
    (reach.is_finite() && reach > 0.0).then(|| crate::cast::f64_to_f32(reach * GRID_MARGIN))
}

impl StoneOutline {
    /// The outline of `planes`, one counted measure.
    ///
    /// A design that does not measure has a half-width of one model unit, a radius of zero and
    /// no grid reach.
    #[must_use]
    pub fn measure(planes: &[GpuFacetPlane]) -> Self {
        #[cfg(test)]
        EXTENT_MEASUREMENTS.with(|count| count.set(count.get() + 1));
        let plane_bits = planes.iter().map(plane_bits).collect();
        let converted: Vec<(DVec3, f64)> = planes
            .iter()
            .map(|p| {
                (
                    DVec3::new(
                        f64::from(p.normal[0]),
                        f64::from(p.normal[1]),
                        f64::from(p.normal[2]),
                    ),
                    -f64::from(p.d),
                )
            })
            .collect();
        let Some((metrics, vertices)) = measure_solid_with_vertices(&converted) else {
            return Self {
                plane_bits,
                vertices: Vec::new(),
                half_width: FALLBACK_HALF_WIDTH,
                radius: 0.0,
                grid_reach: None,
            };
        };
        let half_width = crate::cast::f64_to_f32(metrics.width_axis * 0.5);
        let radius =
            crate::cast::f64_to_f32(vertices.iter().map(|v| v.length()).fold(0.0, f64::max));
        let measures = half_width > 0.0 && half_width.is_finite() && radius.is_finite();
        let (half_width, radius) = if measures {
            (half_width, radius)
        } else {
            (FALLBACK_HALF_WIDTH, 0.0)
        };
        let grid_reach = grid_reach_of(&vertices);
        Self {
            plane_bits,
            vertices,
            half_width,
            radius,
            grid_reach,
        }
    }

    /// Whether this outline was measured from these exact plane inputs.
    pub(in crate::color::metrics) fn matches(&self, planes: &[GpuFacetPlane]) -> bool {
        self.plane_bits.len() == planes.len()
            && self
                .plane_bits
                .iter()
                .copied()
                .eq(planes.iter().map(plane_bits))
    }

    /// Whether there is a solid to trace: a vertex and a bounding radius above zero.
    #[must_use]
    pub fn has_solid(&self) -> bool {
        !self.vertices.is_empty() && self.radius > 0.0
    }

    /// The girdle half-width.
    #[must_use]
    pub const fn half_width(&self) -> f32 {
        self.half_width
    }

    /// The radius of the sphere around the model origin that holds every vertex.
    #[must_use]
    pub const fn radius(&self) -> f32 {
        self.radius
    }

    /// The half side of the pattern grid
    /// ([`pattern_grid_half_extent`](crate::color::metrics::pattern_grid_half_extent)).
    #[must_use]
    pub const fn grid_reach(&self) -> Option<f32> {
        self.grid_reach
    }
}

/// The axes of one view, in the stone frame: the axes of the render camera at the same yaw and
/// pitch, computed in `f64`, with `down` for `up`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PoseFrame {
    /// Along a row of the picture, to the right.
    pub right: DVec3,
    /// Along a column of the picture, downwards.
    pub down: DVec3,
    /// From the eye to the stone.
    pub forward: DVec3,
}

impl PoseFrame {
    /// The frame of the view at `yaw` and `pitch`, in radians.
    ///
    /// A pitch that is exactly [`FACE_UP_PITCH`] or its negative is a quarter turn: the `f32`
    /// value of it has a cosine of -4.4e-8, which is the rounding of a constant and not a
    /// tilt. No component of the frame is a negative zero.
    #[must_use]
    pub fn of(yaw: f32, pitch: f32) -> Self {
        let (sin_p, cos_p) = if pitch.to_bits() == FACE_UP_PITCH.to_bits() {
            (1.0, 0.0)
        } else if pitch.to_bits() == (-FACE_UP_PITCH).to_bits() {
            (-1.0, 0.0)
        } else {
            f64::from(pitch).sin_cos()
        };
        let (sin_y, cos_y) = f64::from(yaw).sin_cos();
        let forward = DVec3::new(-cos_p * sin_y, -sin_p, -cos_p * cos_y);
        // Past a pole the camera's up turns over, so `right` stays continuous; at a pole the
        // cross product is zero and is not taken.
        let right = if cos_p.abs() < POLE_COSINE {
            DVec3::new(cos_y, 0.0, -sin_y)
        } else {
            let world_up = if cos_p < 0.0 { DVec3::NEG_Y } else { DVec3::Y };
            forward.cross(world_up).normalize()
        };
        let down = forward.cross(right).normalize();
        // Adding zero turns -0.0 into +0.0 and changes no other value.
        Self {
            right: right + DVec3::ZERO,
            down: down + DVec3::ZERO,
            forward: forward + DVec3::ZERO,
        }
    }
}

/// The half side of the sampling square of the view `frame`: 1 percent past the widest vertex
/// of the outline along `right` or `down`. Zero for an outline without a solid.
#[must_use]
pub fn silhouette_half_extent(outline: &StoneOutline, frame: PoseFrame) -> f32 {
    let reach = outline
        .vertices
        .iter()
        .map(|vertex| {
            vertex
                .dot(frame.right)
                .abs()
                .max(vertex.dot(frame.down).abs())
        })
        .fold(0.0_f64, f64::max);
    crate::cast::f64_to_f32(reach * GRID_MARGIN)
}

/// The cells of a view, or of a stack of views: a square of `grid` x `grid` cells with the
/// half side `half` on the plane through the stone's origin that the `center` pose spans.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellSquare {
    /// The pose whose plane holds the cells.
    pub center: PoseFrame,
    /// Cells across the square.
    pub grid: u16,
    /// Half the side of the square, in model units.
    pub half: f32,
    /// Moves every cell center by half a cell along `right` and `down`: the second grid a
    /// validation compares with. Every shown figure is traced without the shift.
    pub half_cell_shift: bool,
}

/// The point of cell `(i, j)` of `square`; `None` for a grid outside
/// [`1..=MAX_PATTERN_GRID`](MAX_PATTERN_GRID) or a cell outside the grid.
fn cell_point(square: CellSquare, i: u16, j: u16) -> Option<DVec3> {
    let CellSquare {
        center,
        grid,
        half,
        half_cell_shift,
    } = square;
    if !(1..=MAX_PATTERN_GRID).contains(&grid) || i >= grid || j >= grid {
        return None;
    }
    let (a, b) = pattern_cell_point(half, grid, half_cell_shift, usize::from(j), usize::from(i));
    Some(center.right * f64::from(a) + center.down * f64::from(b) + DVec3::ZERO)
}

/// The ray of cell `(i, j)` of the view `frame`: along `forward`, through the cell's point.
///
/// It starts twice the bounding `radius` before that point, which is outside the stone in
/// every view. `half_cell_shift` is [`CellSquare::half_cell_shift`].
///
/// `None` for a grid outside [`1..=MAX_PATTERN_GRID`](MAX_PATTERN_GRID) or a cell outside
/// the grid.
#[must_use]
pub fn view_cell_ray(
    frame: PoseFrame,
    half: f32,
    radius: f32,
    grid: u16,
    i: u16,
    j: u16,
    half_cell_shift: bool,
) -> Option<Ray> {
    let square = CellSquare {
        center: frame,
        grid,
        half,
        half_cell_shift,
    };
    anchored_cell_ray(square, radius, i, j, frame.forward)
}

/// The ray of cell `(i, j)` of a stack of views: along the view direction `forward` of one
/// pose, through the cell's point of the `square` of the central pose.
///
/// A cell so stays on the same spot of the stone from pose to pose. With the central pose's
/// own direction this is [`view_cell_ray`].
#[must_use]
pub fn anchored_cell_ray(
    square: CellSquare,
    radius: f32,
    i: u16,
    j: u16,
    forward: DVec3,
) -> Option<Ray> {
    let point = cell_point(square, i, j)?;
    let origin: Vec3 = (point - forward * (2.0 * f64::from(radius))).as_vec3();
    Some(Ray {
        origin,
        dir: forward.as_vec3(),
    })
}

/// Angular separation of two directions in degrees, accurate for the tiny angles a doubling or a
/// dispersion produces: `atan2` of the cross and dot products in `f64`, never `acos` of an `f32`
/// dot product (which rounds to one: two copies of one direction along `(1, 1, 0)` read 0.0198
/// degrees). Equal directions give exactly 0, and a zero vector gives 0.
///
/// The one separation of Fire, the pattern spread and Doubling.
pub(in crate::color::metrics) fn separation_deg(a: Vec3, b: Vec3) -> f64 {
    // Widen before the cross product so subtracting nearly equal products retains the
    // separation of directions off the coordinate axes.
    let (a, b) = (a.as_dvec3(), b.as_dvec3());
    a.cross(b).length().atan2(a.dot(b)).to_degrees()
}

#[cfg(test)]
mod cell_tests;
#[cfg(test)]
mod tests;
