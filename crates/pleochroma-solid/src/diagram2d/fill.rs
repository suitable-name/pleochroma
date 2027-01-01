//! Low-level scanline polygon fill and depth-tested edge/marker drawing
//! primitives shared by [`super::render`] and [`super::legend`].

use super::{DiagramFrame, DiagramStyle, HATCH_PERIOD};
use crate::{
    raster::{
        EDGE_SLACK_PIXELS, EDGE_SLACK_RELATIVE, blend_toward, fit_affine_plane, row_span,
        screen_bounds, screen_centroid, to_byte,
    },
    stroke::{EdgeSink, ceil_to_i32, floor_to_i32, round_to_i32, stroke_edge},
};
use glam::{DVec3, Vec3};
use pleochroma::geometry::stone_metrics::SolidMesh;

/// Flat, simple lighting for the diagram: no camera-relative rim term (there is
/// no single camera in an orthographic multi-panel diagram), just a fixed key
/// light so facets at different elevations read as visually distinct.
pub fn shade(normal: Vec3, style: &DiagramStyle) -> [u8; 3] {
    const KEY_LIGHT: Vec3 = Vec3::new(0.35, 0.8, 0.48);
    let light = KEY_LIGHT.normalize();
    let n_dot_l = normal.normalize().dot(light).max(0.0);
    let intensity = 0.45f32.mul_add(n_dot_l, 0.55).clamp(0.0, 1.0);
    std::array::from_fn(|i| to_byte(f32::from(style.base_color[i]) * intensity))
}

/// Depth-tested scanline span fill of one screen-space convex polygon, clipped to
/// `clip` (inclusive `x0,y0,x1,y1`). Unlike `raster::SolidRasterizer::
/// fill_convex_polygon`, `depth` is already affine in screen position (an
/// orthographic projection of a flat facet), so the fitted plane is used
/// directly with no `1/depth` step. Returns the fitted depth plane (`None` for a polygon with
/// no area, which draws nothing): the plane the facet's edges are depth-tested against.
pub fn fill_polygon(
    frame: &mut DiagramFrame,
    verts: &[(f32, f32, f32)],
    facet_id: u32,
    color: [u8; 3],
    style: &DiagramStyle,
    clip: (i32, i32, i32, i32),
) -> Option<DepthPlane> {
    let plane = fit_affine_plane(verts, std::convert::identity)?;
    let (grad_x, grad_y, plane_c) = plane;
    let (_, _, min_y, max_y) = screen_bounds(verts);
    // The clip cut to the frame, so every pixel inside it has a buffer index and the loop
    // below indexes directly.
    let (clip_left, clip_top, clip_right, clip_bottom) = (
        clip.0.max(0),
        clip.1.max(0),
        clip.2.min(frame.width.cast_signed() - 1),
        clip.3.min(frame.height.cast_signed() - 1),
    );
    // Pixel `p` is centred on the coordinate `p`, as in the Solid raster.
    let row_start = ceil_to_i32(min_y).max(clip_top);
    let row_end = floor_to_i32(max_y).min(clip_bottom);
    if row_start > row_end {
        return Some(plane);
    }

    let facet_index = facet_id as usize;
    let flagged = style.flagged.get(facet_index).copied().unwrap_or(false);
    let selected = style.selected.get(facet_index).copied().unwrap_or(false);
    // Blended well toward the highlight color (58%) so a selected facet reads
    // clearly against its neighbors -- see `raster::SolidRasterizer::
    // fill_convex_polygon`'s matching comment.
    let selected_fill = selected.then(|| blend_toward(color, style.selected_color, 0.58));

    let pick_id = facet_id.saturating_add(1);

    for py in row_start..=row_end {
        let sy = py as f32;
        let Some((x_left, x_right)) = row_span(verts, sy) else {
            continue;
        };
        let col_start = ceil_to_i32(x_left).max(clip_left);
        // Half-open, like `crate::stroke::pixel_span_half_open`: a pixel centre exactly on the
        // right edge belongs to the facet that starts there, so a shared edge fills once.
        let col_end = ceil_to_i32(x_right).saturating_sub(1).min(clip_right);
        if col_start > col_end {
            continue;
        }
        // The depth is affine: the row-invariant part once per row, then a step per pixel.
        let row_depth = grad_y.mul_add(sy, plane_c);
        let mut step_depth = grad_x.mul_add(col_start as f32, row_depth);
        let row_base = py.cast_unsigned() as usize * frame.width as usize;
        for px in col_start..=col_end {
            let depth = step_depth;
            step_depth += grad_x;
            let idx = row_base + px.cast_unsigned() as usize;
            if depth < frame.depth[idx] {
                frame.depth[idx] = depth;
                frame.pick[idx] = pick_id;
                // The stripe is tested only for a flagged facet.
                let painted = if flagged && (px + py).rem_euclid(HATCH_PERIOD * 2) < HATCH_PERIOD {
                    style.hatch_color
                } else {
                    selected_fill.unwrap_or(color)
                };
                let o = idx * 4;
                frame.color[o] = painted[0];
                frame.color[o + 1] = painted[1];
                frame.color[o + 2] = painted[2];
                frame.color[o + 3] = 255;
            }
        }
    }
    Some(plane)
}

/// The affine depth plane `(grad_x, grad_y, plane_c)` of a facet in a panel: the depth at
/// pixel `(x, y)` is `grad_x * x + grad_y * y + plane_c`, in the panel's world units.
pub type DepthPlane = (f32, f32, f32);

/// Whether an edge pixel at `(x, y)` on its facet's `plane` passes against `buffered`, the
/// depth the fill pass left there.
///
/// The edge pixel lies on its own facet's surface, up to a pixel away from the facet's filled
/// pixels, so the test allows [`EDGE_SLACK_PIXELS`] of the facet's depth change per pixel plus
/// [`EDGE_SLACK_RELATIVE`] of the magnitude the plane is evaluated from: the same rule as the
/// Solid raster's `edge_depth_passes`, so the slack follows the facet and the picture, never
/// the size of the design.
fn plane_passes(plane: DepthPlane, x: i32, y: i32, buffered: f32) -> bool {
    let (grad_x, grad_y, plane_c) = plane;
    let (px, py) = (x as f32, y as f32);
    let depth = grad_x.mul_add(px, grad_y.mul_add(py, plane_c));
    let step = grad_x.abs() + grad_y.abs();
    let magnitude = (grad_x * px).abs() + (grad_y * py).abs() + plane_c.abs();
    let slack = EDGE_SLACK_PIXELS.mul_add(step, EDGE_SLACK_RELATIVE * magnitude);
    depth <= buffered + slack
}

/// The depth slack of a mark that has no facet plane of its own (a meet marker): `pixels`
/// pixels of the panel, in the panel's world units (`scale` pixels per unit).
fn pixel_slack(pixels: f32, scale: f32) -> f32 {
    pixels / scale.max(1e-6)
}

/// Draws one depth-tested edge line of a facet into the diagram frame, tested against the
/// facet's `plane` (see [`fill_polygon`]).
///
/// `width` is `1` for a facet boundary and `3` for the broadened highlights (see
/// `super::render::draw_panel_edges`).
pub fn draw_edge(
    frame: &mut DiagramFrame,
    from: (f32, f32),
    to: (f32, f32),
    plane: DepthPlane,
    color: [u8; 3],
    clip: (i32, i32, i32, i32),
    width: i32,
) {
    // The shared stroke of `crate::stroke`: the segment is clipped to `clip` on its float
    // endpoints, so an endpoint far off the panel costs nothing and cannot overflow, and the
    // brush is the Solid raster's (width 3 is centred on the line).
    let mut sink = DiagramEdge {
        frame,
        color,
        clip,
        plane: Some(plane),
    };
    stroke_edge(&mut sink, from, to, clip, width);
}

/// The diagram frame as the target of [`stroke_edge`]: depth-tested against the fill pass
/// along the facet `plane` when given, painted over everything when `None`.
struct DiagramEdge<'a> {
    frame: &'a mut DiagramFrame,
    color: [u8; 3],
    clip: (i32, i32, i32, i32),
    plane: Option<DepthPlane>,
}

impl EdgeSink for DiagramEdge<'_> {
    /// The depth is the plane's, by position, not by the parameter of the segment.
    const READS_T: bool = false;

    fn paint(&mut self, x: i32, y: i32, _t: f32) {
        let Some(idx) = pixel_in_clip(self.frame, x, y, self.clip) else {
            return;
        };
        if let Some(plane) = self.plane
            && !plane_passes(plane, x, y, self.frame.depth[idx])
        {
            return;
        }
        paint_pixel(self.frame, idx, self.color);
    }
}

/// Paints one pixel at `(x, y)` with `color` when inside `clip` and `depth` is at most
/// `slack` (plus [`EDGE_SLACK_RELATIVE`] of `depth`) behind the fill pass: the primitive of the
/// marks that have no facet plane of their own.
fn try_paint_edge_pixel(
    frame: &mut DiagramFrame,
    x: i32,
    y: i32,
    (depth, slack): (f32, f32),
    color: [u8; 3],
    clip: (i32, i32, i32, i32),
) {
    let Some(idx) = pixel_in_clip(frame, x, y, clip) else {
        return;
    };
    if depth <= EDGE_SLACK_RELATIVE.mul_add(depth.abs(), frame.depth[idx] + slack) {
        paint_pixel(frame, idx, color);
    }
}

/// Paints one pixel at `(x, y)` with `color` when inside `clip`, over everything already in the
/// frame: the primitive of the leader lines, which are annotations like the labels they end at.
pub(super) fn paint_overlay_pixel(
    frame: &mut DiagramFrame,
    x: i32,
    y: i32,
    color: [u8; 3],
    clip: (i32, i32, i32, i32),
) {
    if let Some(idx) = pixel_in_clip(frame, x, y, clip) {
        paint_pixel(frame, idx, color);
    }
}

/// The buffer index of pixel `(x, y)` when it lies inside `clip` and the frame.
const fn pixel_in_clip(
    frame: &DiagramFrame,
    x: i32,
    y: i32,
    clip: (i32, i32, i32, i32),
) -> Option<usize> {
    if x < clip.0 || y < clip.1 || x > clip.2 || y > clip.3 {
        return None;
    }
    frame.idx(x, y)
}

/// Writes `color`, opaque, to the pixel at buffer index `idx`.
fn paint_pixel(frame: &mut DiagramFrame, idx: usize, color: [u8; 3]) {
    let offset = idx * 4;
    frame.color[offset] = color[0];
    frame.color[offset + 1] = color[1];
    frame.color[offset + 2] = color[2];
    frame.color[offset + 3] = 255;
}

/// Draws one edge line over everything already in the frame, with no depth test: the index
/// radials, which mark a position on the wheel and must stay visible over the stone.
pub fn draw_overlay_edge(
    frame: &mut DiagramFrame,
    from: (f32, f32),
    to: (f32, f32),
    color: [u8; 3],
    clip: (i32, i32, i32, i32),
    width: i32,
) {
    let mut sink = DiagramEdge {
        frame,
        color,
        clip,
        plane: None,
    };
    stroke_edge(&mut sink, from, to, clip, width);
}

/// A facet's label spot and size, `(center_x, center_y, width, height)`: the area centroid of
/// the projected ring (the vertex mean for a sliver) and the extent of its bounding box.
///
/// The midpoint of the bounding box is not used: for a triangle it lies on the hypotenuse.
pub fn label_spot(screen: &[(f32, f32, f32)]) -> (f32, f32, f32, f32) {
    let (min_x, max_x, min_y, max_y) = screen_bounds(screen);
    let (_, cx, cy) = screen_centroid(screen);
    (cx, cy, max_x - min_x, max_y - min_y)
}

/// Resolves [`DiagramStyle::meet_marker_pairs`] to world-space points.
///
/// Each facet-id pair (from `FacetMap::meeting_facet_pairs`) gives the vertex its two facets'
/// mesh rings share, found by nearest-point matching, since the pairs say which tiers meet but
/// not where. A pair with no ring vertex within `tolerance` contributes nothing.
///
/// `tolerance` should scale with the mesh's size: `render_diagram` uses a fraction of its
/// bounding-box diagonal, as `raster::simplify_ring` scales its merge tolerance to the ring.
pub fn meet_marker_points(mesh: &SolidMesh, pairs: &[(u32, u32)], tolerance: f64) -> Vec<DVec3> {
    if pairs.is_empty() {
        return Vec::new();
    }
    // Every piece of a facet: a facet cut into several pieces has one ring each.
    let rings_of = |facet_id: u32| {
        mesh.rings
            .iter()
            .filter(move |(id, _)| *id == facet_id as usize)
            .map(|(_, ring)| ring)
    };
    let mut points: Vec<DVec3> = Vec::new();
    for &(facet_a, facet_b) in pairs {
        for ring_a in rings_of(facet_a) {
            for ring_b in rings_of(facet_b) {
                add_shared_vertices(&mut points, ring_a, ring_b, tolerance);
            }
        }
    }
    points
}

/// Adds to `points` every vertex `ring_a` and `ring_b` share within `tolerance`.
///
/// A vertex already in `points` is not added again: one shared by more than two facets (a
/// table/star apex, say) would otherwise get one marker per pair.
fn add_shared_vertices(
    points: &mut Vec<DVec3>,
    ring_a: &[DVec3],
    ring_b: &[DVec3],
    tolerance: f64,
) {
    for &pa in ring_a {
        let shared = ring_b.iter().any(|&pb| (pa - pb).length() <= tolerance);
        if shared && !points.iter().any(|&p| (p - pa).length() <= tolerance) {
            points.push(pa);
        }
    }
}

/// The radius, in pixels, of a meet marker's diamond.
const MARKER_RADIUS: i32 = 2;

/// The depth slack of a meet marker of a panel with `scale` pixels per world unit: the
/// edge slack plus the marker's own radius, in pixels, so it follows the picture, not the size
/// of the design.
pub(super) fn marker_slack(scale: f32) -> f32 {
    pixel_slack(EDGE_SLACK_PIXELS + MARKER_RADIUS as f32, scale)
}

/// Draws one meet-point marker: a small filled diamond, depth-tested against `frame`'s fill
/// pass with `slack` (see [`marker_slack`]), so a marker on the far side of the stone from
/// this panel's view stays hidden rather than drawing through the solid.
pub fn draw_meet_marker(
    frame: &mut DiagramFrame,
    point: (f32, f32, f32),
    slack: f32,
    color: [u8; 3],
    clip: (i32, i32, i32, i32),
) {
    let (cx, cy, depth) = point;
    let (cx, cy) = (round_to_i32(cx), round_to_i32(cy));
    for dy in -MARKER_RADIUS..=MARKER_RADIUS {
        for dx in -MARKER_RADIUS..=MARKER_RADIUS {
            if dx.abs() + dy.abs() > MARKER_RADIUS {
                continue; // Diamond, not a square.
            }
            try_paint_edge_pixel(frame, cx + dx, cy + dy, (depth, slack), color, clip);
        }
    }
}
