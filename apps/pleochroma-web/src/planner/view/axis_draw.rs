//! Drawing the Crystal Axis overlay into a finished planner frame: the line through the rough
//! with its handle while the model is shown, or a short line through every stone while a result
//! is. The projection is the shared camera and `project_point`; the pixels are drawn into the
//! RGBA buffer of the frame.

use super::axis_gizmo::{ViewMap, lit};
use crate::planner::{axis, with_state};
use glam::DVec3;
use pleochroma::cast::{f32_to_i32, f32_to_u32, f64_to_i64};
use pleochroma_editor::rough_planner::view::{
    axis_gizmo::axis_ends,
    renderer::{FrameMeta, ViewFrame, camera_for},
    scene::WorldFrame,
};

/// The color of the rough's axis: the accent cyan.
const AXIS_COLOR: [u8; 3] = [56, 189, 248];

/// The color of the axis through the stones of a result: amber.
const STONE_AXIS_COLOR: [u8; 3] = [245, 158, 11];

/// How long the line through a stone is, as a multiple of the stone's longest side (half on each
/// side of its centre).
const STONE_LINE: f64 = 1.4;

/// The radius of a drawn handle marker, in logical pixels.
const MARKER_RADIUS_PX: f32 = 5.0;

/// A line segment of the overlay, in pixels.
#[derive(Debug, Clone, Copy)]
struct Segment {
    from: (f32, f32),
    to: (f32, f32),
}

/// A handle marker of the overlay.
#[derive(Debug, Clone, Copy)]
struct Marker {
    at: (f32, f32),
    lit: bool,
}

/// What to draw for the axis: its line and an optional handle marker.
#[derive(Default)]
struct Overlay {
    segments: Vec<Segment>,
    markers: Vec<Marker>,
}

/// The overlay of the line through `from` and `to` (rough frame) with an optional marker at `to`.
fn line_overlay(map: &ViewMap<'_>, from: DVec3, to: DVec3, marker: Option<bool>) -> Overlay {
    let mut overlay = Overlay::default();
    if let (Some(a), Some(b)) = (map.screen(from), map.screen(to)) {
        overlay.segments.push(Segment { from: a, to: b });
        if let Some(lit) = marker {
            overlay.markers.push(Marker { at: b, lit });
        }
    }
    overlay
}

/// Draws the Crystal Axis into `frame`: the rough's axis with its handle while the model is
/// shown, a line through every stone while a result is.
pub(super) fn draw(
    frame: &mut ViewFrame,
    meta: &FrameMeta,
    model_shown: bool,
    fit_result: Option<usize>,
) {
    let Some((base, orientation)) = with_state(|state| {
        if model_shown {
            Some((state.history.model.base, state.history.model.orientation))
        } else {
            let plan = state.shown.as_ref()?;
            Some((plan.model.base, plan.model.orientation))
        }
    }) else {
        return;
    };
    let Some(orientation) = orientation else {
        return;
    };
    if !(meta.area.0 > 0.0 && meta.area.1 > 0.0) || frame.width == 0 || frame.height == 0 {
        return;
    }
    let Some(camera) = camera_for(meta.pose) else {
        return;
    };
    let size = (
        f32_to_u32(meta.area.0.round()),
        f32_to_u32(meta.area.1.round()),
    );
    let frame_world = WorldFrame::for_base(&base);
    let map = ViewMap {
        camera: &camera,
        size,
        centre: frame_world.centre,
        scale: frame_world.scale,
    };
    let (width, height) = (frame.width, frame.height);
    let scale = width as f32 / meta.area.0;
    if model_shown {
        let (tip, tail) = axis_ends(&base, &orientation);
        let overlay = line_overlay(&map, tail, tip, Some(lit()));
        draw_overlay(&mut frame.rgba, width, height, &overlay, AXIS_COLOR, scale);
        return;
    }
    let Some(index) = fit_result else {
        return;
    };
    let Some(layout) = with_state(|state| axis::effective_layout_at(state, index)) else {
        return;
    };
    let direction = orientation.axis.direction();
    let mut stones = Overlay::default();
    for stone in &layout.stones {
        let half = stone
            .stone_size_mm
            .iter()
            .fold(0.0_f64, |acc, &side| acc.max(side))
            * STONE_LINE
            * 0.5;
        let centre = DVec3::from_array(stone.pose.center_mm);
        let line = line_overlay(
            &map,
            centre - direction * half,
            centre + direction * half,
            None,
        );
        stones.segments.extend(line.segments);
    }
    draw_overlay(
        &mut frame.rgba,
        width,
        height,
        &stones,
        STONE_AXIS_COLOR,
        scale,
    );
}

fn scaled(point: (f32, f32), scale: f32) -> (f32, f32) {
    (point.0 * scale, point.1 * scale)
}

/// Puts a pixel into `rgba`, skipping points outside the buffer.
fn put_pixel(rgba: &mut [u8], width: u32, height: u32, x: i64, y: i64, rgb: [u8; 3]) {
    if x < 0 || y < 0 || x >= i64::from(width) || y >= i64::from(height) {
        return;
    }
    let (px, py) = (
        usize::try_from(x).unwrap_or(0),
        usize::try_from(y).unwrap_or(0),
    );
    let at = (py * width as usize + px) * 4;
    if let Some(pixel) = rgba.get_mut(at..at + 4) {
        pixel[..3].copy_from_slice(&rgb);
        pixel[3] = 0xff;
    }
}

/// Walks the part of `segment` inside the buffer and paints it in `color`.
fn draw_segment(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    segment: &Segment,
    color: [u8; 3],
    scale: f32,
) {
    let (from, to) = (scaled(segment.from, scale), scaled(segment.to, scale));
    // Only the part inside the buffer is walked: a segment that runs far outside costs at most
    // the buffer's extent.
    let Some((t0, t1)) = clip_segment(from, to, width as f32, height as f32) else {
        return;
    };
    let (from_x, from_y) = (f64::from(from.0), f64::from(from.1));
    let (run_x, run_y) = (f64::from(to.0) - from_x, f64::from(to.1) - from_y);
    let at = |t: f64| (run_x.mul_add(t, from_x), run_y.mul_add(t, from_y));
    let (start, end) = (at(t0), at(t1));
    let steps = f64_to_i64(
        (end.0 - start.0)
            .abs()
            .max((end.1 - start.1).abs())
            .ceil()
            .max(1.0),
    );
    for step in 0..=steps {
        let t = step as f64 / steps as f64;
        put_pixel(
            rgba,
            width,
            height,
            f64_to_i64((end.0 - start.0).mul_add(t, start.0).round()),
            f64_to_i64((end.1 - start.1).mul_add(t, start.1).round()),
            color,
        );
    }
}

/// Paints `marker` as a disc in `color` (white when lit) with a dark ring.
fn draw_marker(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    marker: &Marker,
    color: [u8; 3],
    scale: f32,
) {
    let radius = MARKER_RADIUS_PX * scale;
    let reach = i64::from(f32_to_i32(radius.ceil())) + 1;
    let centre = scaled(marker.at, scale);
    let reach_f = reach as f32;
    if !(centre.0.is_finite() && centre.1.is_finite())
        || centre.0 < -reach_f
        || centre.1 < -reach_f
        || centre.0 > width as f32 + reach_f
        || centre.1 > height as f32 + reach_f
    {
        return;
    }
    let fill = if marker.lit { [255, 255, 255] } else { color };
    let (centre_x, centre_y) = (
        i64::from(f32_to_i32(centre.0.round())),
        i64::from(f32_to_i32(centre.1.round())),
    );
    for dy in -reach..=reach {
        for dx in -reach..=reach {
            let distance = (dx as f32).hypot(dy as f32);
            let ink = if distance <= radius - 1.0 {
                fill
            } else if distance <= radius {
                // A dark ring so a marker shows on a light picture too.
                [16, 18, 24]
            } else {
                continue;
            };
            put_pixel(rgba, width, height, centre_x + dx, centre_y + dy, ink);
        }
    }
}

/// Draws `overlay` into an RGBA8 buffer of `width` x `height` pixels in `color`. `scale` is the
/// buffer's pixels per overlay pixel (the overlay is in logical pixels, the frame in physical
/// ones). Pixels outside the buffer are skipped.
fn draw_overlay(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    overlay: &Overlay,
    color: [u8; 3],
    scale: f32,
) {
    for segment in &overlay.segments {
        draw_segment(rgba, width, height, segment, color, scale);
    }
    for marker in &overlay.markers {
        draw_marker(rgba, width, height, marker, color, scale);
    }
}

/// The parameter range `t0..=t1` of the part of a segment inside a rectangle; `None` when none of
/// the segment is inside or an end is not finite.
fn clip_segment(from: (f32, f32), to: (f32, f32), width: f32, height: f32) -> Option<(f64, f64)> {
    if ![from.0, from.1, to.0, to.1]
        .iter()
        .all(|value| value.is_finite())
    {
        return None;
    }
    let (from, to) = (
        (f64::from(from.0), f64::from(from.1)),
        (f64::from(to.0), f64::from(to.1)),
    );
    let (width, height) = (f64::from(width), f64::from(height));
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for (p, q) in [
        (-dx, from.0),
        (dx, width - from.0),
        (-dy, from.1),
        (dy, height - from.1),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
            continue;
        }
        let r = q / p;
        if p < 0.0 {
            if r > t1 {
                return None;
            }
            t0 = t0.max(r);
        } else {
            if r < t0 {
                return None;
            }
            t1 = t1.min(r);
        }
    }
    (t0 <= t1).then_some((t0, t1))
}
