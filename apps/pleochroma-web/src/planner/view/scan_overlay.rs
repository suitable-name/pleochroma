//! The scan's layers drawn into a finished frame of the rough view: the outline ghost, the
//! repaired triangles in amber and the rings of the crossings, as the planner window draws
//! them.
//!
//! The layers are in the rough's frame in millimetres at the size the scan was imported with;
//! `factor` carries them to the rough's present size.

use glam::{DVec3, Vec3};
use pleochroma::{
    cast::{f32_to_i32, f32_to_u8, f32_to_usize},
    optics::raytracer::Camera,
};
use pleochroma_cut_core::rough_plan::{RoughBase, mesh_io::ScanLayers};
use pleochroma_editor::rough_planner::view::{compose, renderer::camera_for, scene::WorldFrame};
use pleochroma_solid::{preview::CameraPose, raster::project_point};

/// The color of the repaired triangles: amber.
const REPAIRED: [u8; 3] = [245, 158, 11];

/// The color of the places where the mesh crosses itself: red.
const CROSSING: [u8; 3] = [239, 68, 68];

/// The color of the outline ghost: the accent cyan.
const OUTLINE: [u8; 3] = compose::OUTLINE;

/// How opaque the repaired triangles are drawn.
const REPAIRED_ALPHA: f32 = 0.7;

/// The most repaired triangles drawn.
const MAX_REPAIRED_DRAWN: usize = 5000;

/// The radius, in logical pixels, of the ring round a crossing.
const CROSSING_RING_PX: f32 = 12.0;

/// The radius, in logical pixels, of the dot at the centre of a crossing.
const CROSSING_DOT_PX: f32 = 2.5;

/// The sides of a crossing ring.
const RING_SIDES: usize = 20;

/// What the frame draws of the scan: the layers at the rough's present size and the layer
/// switches of the scan card.
pub(super) struct ScanOverlay {
    /// The geometry the view draws for the scan.
    pub(super) layers: ScanLayers,
    /// The rough base the layers are drawn on.
    pub(super) base: RoughBase,
    /// The factor that carries the layers to the rough's present size.
    pub(super) factor: f64,
    /// Draw the repaired triangles and the crossings (the Problems layer).
    pub(super) problems: bool,
    /// Draw the outline the grid uses (the Outline layer).
    pub(super) outline: bool,
}

/// The camera of a frame and the map from the rough frame (mm) to its pixels.
struct Screen {
    /// The frame's camera.
    camera: Camera,
    /// The map from the rough's millimetres to world units.
    frame: WorldFrame,
    /// The frame buffer's size in pixels.
    width: u32,
    /// The frame buffer's height in pixels.
    height: u32,
}

impl Screen {
    /// The frame buffer's size in pixels.
    const fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The position of a point of the rough frame in the frame's pixels, `None` behind the
    /// camera.
    fn at(&self, mm: DVec3) -> Option<(f32, f32)> {
        let world: Vec3 = ((mm - self.frame.centre) * self.frame.scale).as_vec3();
        project_point(&self.camera, world, self.width, self.height).map(|p| (p.0, p.1))
    }
}

/// The twice-the-area edge function of the point `q` against the edge `a`-`b`.
fn edge_function(a: (f32, f32), b: (f32, f32), q: (f32, f32)) -> f32 {
    (q.0 - a.0).mul_add(b.1 - a.1, -((q.1 - a.1) * (b.0 - a.0)))
}

/// Blends `color` at `alpha` over the pixels of the triangle `p` (pixel coordinates).
///
/// A triangle with a point that is not finite (a vertex at or behind the camera plane) is not
/// drawn: its bounds would otherwise cover the whole buffer and cost a full scan.
fn fill_triangle(
    rgba: &mut [u8],
    size: (u32, u32),
    p: [(f32, f32); 3],
    color: [u8; 3],
    alpha: f32,
) {
    let low = |pick: fn(&(f32, f32)) -> f32| p.iter().map(pick).fold(f32::INFINITY, f32::min);
    let high = |pick: fn(&(f32, f32)) -> f32| p.iter().map(pick).fold(f32::NEG_INFINITY, f32::max);
    let min_x = low(|q| q.0).floor().max(0.0);
    let min_y = low(|q| q.1).floor().max(0.0);
    let max_x = high(|q| q.0).ceil().min(size.0 as f32 - 1.0);
    let max_y = high(|q| q.1).ceil().min(size.1 as f32 - 1.0);
    let area = edge_function(p[0], p[1], p[2]);
    let finite = p.iter().all(|q| q.0.is_finite() && q.1.is_finite());
    if !finite || min_x > max_x || min_y > max_y || area.abs() < 1e-6 {
        return;
    }
    let (x_from, x_to) = (f32_to_usize(min_x), f32_to_usize(max_x));
    for y in f32_to_usize(min_y)..=f32_to_usize(max_y) {
        for x in x_from..=x_to {
            let q = (x as f32 + 0.5, y as f32 + 0.5);
            let w = [
                edge_function(p[1], p[2], q),
                edge_function(p[2], p[0], q),
                edge_function(p[0], p[1], q),
            ];
            let inside = if area > 0.0 {
                w.iter().all(|&v| v >= 0.0)
            } else {
                w.iter().all(|&v| v <= 0.0)
            };
            if !inside {
                continue;
            }
            let at = (y * size.0 as usize + x) * 4;
            if let Some(pixel) = rgba.get_mut(at..at + 4) {
                for (byte, &c) in pixel.iter_mut().zip(&color) {
                    *byte = f32_to_u8(
                        f32::from(*byte)
                            .mul_add(1.0 - alpha, f32::from(c) * alpha)
                            .round(),
                    );
                }
                pixel[3] = 0xff;
            }
        }
    }
}

/// Draws the repaired triangles that face the camera, as amber fills with their edges on top.
fn draw_repaired(rgba: &mut [u8], screen: &Screen, overlay: &ScanOverlay, line_width: i32) {
    let factor = overlay.factor;
    let size = screen.size();
    for &[a, b, c] in overlay.layers.repaired.iter().take(MAX_REPAIRED_DRAWN) {
        let corners = [a * factor, b * factor, c * factor];
        let world = corners.map(|p| ((p - screen.frame.centre) * screen.frame.scale).as_vec3());
        let normal = (world[1] - world[0]).cross(world[2] - world[0]);
        if normal.dot(screen.camera.origin - world[0]) <= 0.0 {
            continue;
        }
        let [Some(sa), Some(sb), Some(sc)] = corners.map(|p| screen.at(p)) else {
            continue;
        };
        fill_triangle(rgba, size, [sa, sb, sc], REPAIRED, REPAIRED_ALPHA);
        for (from, to) in [(sa, sb), (sb, sc), (sc, sa)] {
            compose::draw_line(rgba, size, from, to, line_width, REPAIRED);
        }
    }
}

/// Adds a ring of `radius` pixels round `at` to `rgba`.
fn draw_ring(
    rgba: &mut [u8],
    size: (u32, u32),
    at: (f32, f32),
    radius: f32,
    line_width: i32,
    color: [u8; 3],
) {
    let point = |k: usize| {
        let angle = std::f32::consts::TAU * k as f32 / RING_SIDES as f32;
        (
            radius.mul_add(angle.cos(), at.0),
            radius.mul_add(angle.sin(), at.1),
        )
    };
    for k in 0..RING_SIDES {
        compose::draw_line(rgba, size, point(k), point(k + 1), line_width, color);
    }
}

/// Draws the crossings: a red ring and dot at every place the mesh crosses itself.
fn draw_crossings(
    rgba: &mut [u8],
    screen: &Screen,
    overlay: &ScanOverlay,
    scale: f32,
    line_width: i32,
) {
    let factor = overlay.factor;
    let size = screen.size();
    let radius = CROSSING_RING_PX * scale;
    let dot = f32_to_i32((CROSSING_DOT_PX * scale).round().max(1.0));
    for &place in &overlay.layers.crossings {
        let Some(at) = screen.at(place * factor) else {
            continue;
        };
        draw_ring(rgba, size, at, radius, line_width, CROSSING);
        compose::draw_dot(rgba, size, at, dot, CROSSING);
    }
}

/// Draws the scan's layers into the RGBA frame of `width` x `height` pixels.
///
/// `pose` is the frame's camera and `area` the image area in logical pixels the frame was
/// drawn for. With Outline on, the outline the grid uses is drawn as a cyan ghost. With
/// Problems on, the repaired triangles face the camera in amber, and a red ring marks every
/// crossing.
pub(super) fn draw(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    overlay: &ScanOverlay,
    pose: CameraPose,
    area: (f32, f32),
) {
    if (!overlay.problems && !overlay.outline)
        || width == 0
        || height == 0
        || !(area.0 > 0.0 && area.1 > 0.0)
    {
        return;
    }
    let Some(camera) = camera_for(pose) else {
        return;
    };
    let screen = Screen {
        camera,
        frame: WorldFrame::for_base(&overlay.base),
        width,
        height,
    };
    let size = screen.size();
    let scale = width as f32 / area.0;
    let line_width = f32_to_i32((1.5 * scale).round()).max(1);
    let factor = overlay.factor;
    if overlay.outline {
        for &[a, b] in &overlay.layers.outline {
            if let (Some(from), Some(to)) = (screen.at(a * factor), screen.at(b * factor)) {
                compose::draw_line(rgba, size, from, to, line_width, OUTLINE);
            }
        }
    }
    if !overlay.problems {
        return;
    }
    draw_repaired(rgba, &screen, overlay, line_width);
    draw_crossings(rgba, &screen, overlay, scale, line_width);
}
