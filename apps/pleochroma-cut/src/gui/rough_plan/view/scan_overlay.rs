//! The scan's layers drawn into a finished frame of the rough view: the outline ghost, the
//! repaired triangles in amber and the rings of crossings and of a finding's Show.
//!
//! The render thread draws them: the UI thread takes a snapshot of
//! what the view shows ([`ScanOverlay`]) and sends it with the render request, so no repaired
//! triangle is rasterized on the event loop.

use super::render::Pixels;
use crate::gui::rough_colour::handles::{
    Marker, Overlay, Segment, ViewMap, draw_overlay as draw_handles,
};
use glam::DVec3;
use pleochroma::{cast, optics::raytracer::Camera};
use pleochroma_cut_core::rough_plan::{RoughBase, mesh_io::ScanLayers};
use pleochroma_editor::rough_planner::view::{renderer::camera_for, scene::WorldFrame};
use pleochroma_solid::preview::CameraPose;
use std::sync::Arc;

/// The color of the repaired triangles: amber.
const REPAIRED_COLOUR: [u8; 3] = [245, 158, 11];

/// The color of the places where the mesh crosses itself: red.
const CROSSING_COLOUR: [u8; 3] = [239, 68, 68];

/// The color of the outline ghost and of the ring a finding's Show leaves: the accent cyan.
pub(super) const OUTLINE_COLOUR: [u8; 3] = [56, 189, 248];

/// The colors of the key under the view: repaired, crossing, outline.
#[must_use]
pub(super) fn key_colors() -> [slint::Color; 3] {
    [REPAIRED_COLOUR, CROSSING_COLOUR, OUTLINE_COLOUR]
        .map(|[r, g, b]| slint::Color::from_rgb_u8(r, g, b))
}

/// How opaque the repaired triangles are drawn.
const REPAIRED_ALPHA: f32 = 0.7;

/// The most repaired triangles drawn.
const MAX_REPAIRED_DRAWN: usize = 5000;

/// The radius, in logical pixels, of the ring round a crossing.
const CROSSING_RING_PX: f32 = 12.0;

/// The radius, in logical pixels, of the ring a finding's Show leaves.
const FOCUS_RING_PX: f32 = 20.0;

/// What the render thread draws of the scan into a frame of the rough view: the layers at the
/// rough's present size and the layer switches of the scan card.
pub(super) struct ScanOverlay {
    /// The geometry the view draws for the scan.
    pub(super) layers: Arc<ScanLayers>,
    /// The rough base the layers are drawn on.
    pub(super) base: RoughBase,
    /// The factor that carries the layers to the rough's present size.
    pub(super) factor: f64,
    /// The place a finding's Show turned to, in the rough's frame at the import's size.
    pub(super) focus: Option<DVec3>,
    /// Draw the repaired triangles and the crossings (the Problems layer).
    pub(super) problems: bool,
    /// Draw the outline the grid uses (the Outline layer).
    pub(super) outline: bool,
}

/// The size of the view in logical pixels, rounded.
fn pixel_size(size: (f32, f32)) -> (u32, u32) {
    (
        pleochroma::cast::f32_to_u32(size.0.round()),
        pleochroma::cast::f32_to_u32(size.1.round()),
    )
}

/// Adds a ring of radius `radius` round `at` to `overlay`.
fn add_ring(overlay: &mut Overlay, at: (f32, f32), radius: f32) {
    const SIDES: usize = 20;
    let point = |k: usize| {
        let angle = std::f32::consts::TAU * k as f32 / SIDES as f32;
        (
            radius.mul_add(angle.cos(), at.0),
            radius.mul_add(angle.sin(), at.1),
        )
    };
    for k in 0..SIDES {
        overlay.segments.push(Segment {
            from: point(k),
            to: point(k + 1),
        });
    }
}

/// The twice-the-area edge function of the point `q` against the edge `a`-`b`.
fn edge_function(a: (f32, f32), b: (f32, f32), q: (f32, f32)) -> f32 {
    (q.0 - a.0).mul_add(b.1 - a.1, -((q.1 - a.1) * (b.0 - a.0)))
}

/// Blends `colour` at `alpha` over the pixels of the triangle `p` (in pixels of the buffer).
///
/// A triangle with a point that is not finite (a vertex at or behind the camera plane) is not
/// drawn: its bounds would otherwise cover the whole buffer and cost a full scan.
fn fill_triangle(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    p: [(f32, f32); 3],
    colour: [u8; 3],
    alpha: f32,
) {
    let low = |pick: fn(&(f32, f32)) -> f32| p.iter().map(pick).fold(f32::INFINITY, f32::min);
    let high = |pick: fn(&(f32, f32)) -> f32| p.iter().map(pick).fold(f32::NEG_INFINITY, f32::max);
    let min_x = low(|q| q.0).floor().max(0.0);
    let min_y = low(|q| q.1).floor().max(0.0);
    let max_x = high(|q| q.0).ceil().min(width as f32 - 1.0);
    let max_y = high(|q| q.1).ceil().min(height as f32 - 1.0);
    let area = edge_function(p[0], p[1], p[2]);
    let finite = p.iter().all(|q| q.0.is_finite() && q.1.is_finite());
    if !finite || min_x > max_x || min_y > max_y || area.abs() < 1e-6 {
        return;
    }
    let (x_from, x_to) = (cast::f32_to_usize(min_x), cast::f32_to_usize(max_x));
    for y in cast::f32_to_usize(min_y)..=cast::f32_to_usize(max_y) {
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
            let at = (y * width as usize + x) * 4;
            if let Some(pixel) = rgba.get_mut(at..at + 4) {
                for (byte, &c) in pixel.iter_mut().zip(&colour) {
                    *byte = cast::f32_to_u8(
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
///
/// `factor` carries the layers to the rough's present size, `scale` the view's logical pixels
/// to the frame's physical ones.
fn draw_repaired(
    pixels: &mut Pixels,
    map: &ViewMap,
    camera: &Camera,
    layers: &ScanLayers,
    factor: f64,
    scale: f32,
) {
    let (width, height) = (pixels.width(), pixels.height());
    let mut edges = Overlay::default();
    for &[a, b, c] in layers.repaired.iter().take(MAX_REPAIRED_DRAWN) {
        let corners = [a, b, c].map(|p| p * factor);
        let world = corners.map(|p| map.world(p));
        let normal = (world[1] - world[0]).cross(world[2] - world[0]);
        if normal.dot(camera.origin - world[0]) <= 0.0 {
            continue;
        }
        let [Some(sa), Some(sb), Some(sc)] = corners.map(|p| map.screen(p)) else {
            continue;
        };
        let physical = [sa, sb, sc].map(|(x, y)| (x * scale, y * scale));
        fill_triangle(
            pixels.make_mut_bytes(),
            width,
            height,
            physical,
            REPAIRED_COLOUR,
            REPAIRED_ALPHA,
        );
        for (from, to) in [(sa, sb), (sb, sc), (sc, sa)] {
            edges.segments.push(Segment { from, to });
        }
    }
    draw_handles(
        pixels.make_mut_bytes(),
        width,
        height,
        &edges,
        REPAIRED_COLOUR,
        scale,
    );
}

/// Draws the scan's layers into a frame of the rough view on the render thread.
///
/// `pose` is the frame's camera and `area` the image area in logical pixels the frame was
/// drawn for. With Outline on, the outline the grid uses is drawn as a cyan ghost. With
/// Problems on, the repaired triangles are drawn in amber, with a red ring at every crossing
/// and the ring a finding's Show left.
pub(super) fn draw_scan_overlay(
    overlay: &ScanOverlay,
    pose: CameraPose,
    area: (f32, f32),
    pixels: &mut Pixels,
) {
    if (!overlay.problems && !overlay.outline) || area.0 <= 0.0 || area.1 <= 0.0 {
        return;
    }
    let Some(camera) = camera_for(pose) else {
        return;
    };
    let frame = WorldFrame::for_base(&overlay.base);
    let map = ViewMap {
        camera: &camera,
        size: pixel_size(area),
        centre: frame.centre,
        scale: frame.scale,
    };
    let (width, height) = (pixels.width(), pixels.height());
    let scale = width as f32 / area.0;
    let factor = overlay.factor;
    let layers = &overlay.layers;
    if overlay.outline {
        let mut ghost = Overlay::default();
        for &[a, b] in &layers.outline {
            if let (Some(from), Some(to)) = (map.screen(a * factor), map.screen(b * factor)) {
                ghost.segments.push(Segment { from, to });
            }
        }
        draw_handles(
            pixels.make_mut_bytes(),
            width,
            height,
            &ghost,
            OUTLINE_COLOUR,
            scale,
        );
    }
    if !overlay.problems {
        return;
    }
    draw_repaired(pixels, &map, &camera, layers, factor, scale);
    let mut crossings = Overlay::default();
    for &place in &layers.crossings {
        if let Some(at) = map.screen(place * factor) {
            add_ring(&mut crossings, at, CROSSING_RING_PX);
            crossings.markers.push(Marker { at, lit: true });
        }
    }
    draw_handles(
        pixels.make_mut_bytes(),
        width,
        height,
        &crossings,
        CROSSING_COLOUR,
        scale,
    );
    if let Some(at) = overlay.focus.and_then(|place| map.screen(place * factor)) {
        let mut ring = Overlay::default();
        add_ring(&mut ring, at, FOCUS_RING_PX);
        draw_handles(
            pixels.make_mut_bytes(),
            width,
            height,
            &ring,
            OUTLINE_COLOUR,
            scale,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A triangle with a point that is not finite is not drawn: its bounds would cover the whole
    /// buffer.
    #[test]
    fn a_triangle_with_a_point_that_is_not_finite_is_not_drawn() {
        let mut rgba = vec![0_u8; 8 * 8 * 4];
        let p = [(f32::NAN, 1.0), (7.0, 1.0), (1.0, 7.0)];
        fill_triangle(&mut rgba, 8, 8, p, [255, 0, 0], 1.0);
        assert!(rgba.iter().all(|&byte| byte == 0));
        let infinite = [(f32::INFINITY, 1.0), (7.0, 1.0), (1.0, 7.0)];
        fill_triangle(&mut rgba, 8, 8, infinite, [255, 0, 0], 1.0);
        assert!(rgba.iter().all(|&byte| byte == 0));
    }

    #[test]
    fn the_key_and_the_overlay_use_the_same_colors() {
        let colors = key_colors();
        let expected = [(245, 158, 11), (239, 68, 68), (56, 189, 248)];
        for (color, (r, g, b)) in colors.iter().zip(expected) {
            assert_eq!((color.red(), color.green(), color.blue()), (r, g, b));
        }
        let painted = [REPAIRED_COLOUR, CROSSING_COLOUR, OUTLINE_COLOUR];
        for (painted, key) in painted.into_iter().zip(colors) {
            let mut pixels = vec![0_u8; 10 * 10 * 4];
            fill_triangle(
                &mut pixels,
                10,
                10,
                [(1.0, 1.0), (9.0, 1.0), (1.0, 9.0)],
                painted,
                REPAIRED_ALPHA,
            );
            let at = (2 * 10 + 2) * 4;
            for (byte, channel) in pixels[at..at + 3]
                .iter()
                .zip([key.red(), key.green(), key.blue()])
            {
                let wanted = f32::from(channel) * 0.7;
                assert!(
                    (f32::from(*byte) - wanted).abs() <= 1.0,
                    "{byte} against {wanted}"
                );
            }
        }
    }

    #[test]
    fn a_triangle_is_filled_in_amber_inside_and_not_outside() {
        let mut pixels = vec![0_u8; 10 * 10 * 4];
        fill_triangle(
            &mut pixels,
            10,
            10,
            [(1.0, 1.0), (9.0, 1.0), (1.0, 9.0)],
            [200, 100, 0],
            1.0,
        );
        let at = |x: usize, y: usize| &pixels[(y * 10 + x) * 4..(y * 10 + x) * 4 + 4];
        assert_eq!(at(2, 2), [200, 100, 0, 255]);
        assert_eq!(at(8, 8), [0, 0, 0, 0], "outside the hypotenuse");
        // The same triangle wound the other way fills the same pixels.
        let mut turned = vec![0_u8; 10 * 10 * 4];
        fill_triangle(
            &mut turned,
            10,
            10,
            [(1.0, 1.0), (1.0, 9.0), (9.0, 1.0)],
            [200, 100, 0],
            1.0,
        );
        assert_eq!(pixels, turned);
    }
}
