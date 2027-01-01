//! The window-free pictures of a pattern and the handles over them.
//!
//! * [`render_slice_styled`]: a flat cut through the stone, perpendicular to the pattern axis.
//!   Every pixel asks the zone kernel which zone holds that point (`ZoneKernel::zone_index_at`)
//!   and takes the zone's swatch; the stone's outline is drawn over it, the selected zone's edge
//!   in cyan and the other zones dimmed.
//! * [`render_rod`]: the Crystal view, a stack of such cuts drawn one above the other like a rod.
//! * [`stone_outline_mm`] makes that outline from the stone's facet planes, and [`zone_at`]
//!   answers which zone a picture point lies in.
//! * [`handles_for`], [`dragged_value`], [`handle_label`]: the in-plane handles of the selected
//!   zone (the outer radius of a rod, the edges of a plane or a stripe, the edges of a wedge),
//!   what a drag of one of them sets and the words the window shows while it is dragged.
//!
//! Everything is in the pattern frame, where the pattern axis is `+Y`: the cut is the plane
//! `y = const`, a picture pixel is `(x, z)`, `x` to the right and `z` down. The angle of a
//! rod's or wedge's reference direction runs from `+X`, counter-clockwise as seen on the picture
//! when the zone's axis is `+Y` (clockwise for `-Y`), as `ZoneShape` defines it.

use super::{
    colors::{Rgb, SwatchStone, pattern_swatches},
    model::f32_of,
    raster::Rgba,
};
use glam::{DVec3, Vec3};
use pleochroma::{
    cast::{f32_to_u8, f64_to_usize},
    geometry::GpuFacetPlane,
    optics::{
        absorption::AbsorptionTensor,
        zoning::{Zone, ZoneAbsorption, ZoneFrame, ZoneKernel, ZonedAbsorption},
    },
    render_setup::measure_model_width,
};
use pleochroma_cut_core::{
    material::pattern::{ColorPattern, follow_c_axis},
    rough_plan::zoned_plan::resolve_relative,
};
use std::f64::consts::TAU;

/// The picture shows a square this many stone widths wide, centered on the axis.
const VIEW_WIDTHS: f64 = 1.5;
/// The cut moves along this many stone widths between Slice 0 and 1.
const SLICE_TRAVEL_WIDTHS: f64 = 0.8;
/// The color around the stone, as the picture area's own background.
const BACKGROUND: Rgb = [0x12, 0x14, 0x1c];
/// How strongly the picture outside the stone is dimmed.
const DIM: f32 = 0.6;
/// How many cuts the Crystal view stacks.
const ROD_SLICES: usize = 5;
/// How far (pixels) from a handle a pointer still picks it.
pub const PICK_RADIUS_PX: f64 = 12.0;
/// The radius, in stored length units, the wedge handles sit at.
const WEDGE_HANDLE_RADIUS: f64 = 0.35;
/// The selected zone's edge in the styled slice (`#38bdf8`).
const SELECTED_EDGE: Rgb = [0x38, 0xbd, 0xf8];
/// The stone's outline in the styled slice.
const OUTLINE: Rgb = [255, 255, 255];
/// Half the outline's stroke width, pixels (the line is 2 px wide).
const OUTLINE_HALF_WIDTH_PX: f64 = 1.0;
/// How much the zones other than the selected one are darkened (they keep 78 % of their light).
const OTHER_ZONE_DIM: f32 = 0.22;
/// How many segments the dashed stand-in circle is drawn with (every second one is stroked).
const CIRCLE_SEGMENTS: usize = 96;
/// The outline polygon starts as a square this many stone widths wide, which any stone fits in.
const OUTLINE_REACH_WIDTHS: f64 = 3.0;
/// The size of the stone, as a fraction of a thumbnail disc's edge.
const DISC_FILL: f64 = 0.96;

/// A pattern ready to be drawn: its zone kernel (none for a pattern without zones), its frame,
/// the color of each zone and the stone width.
pub struct SliceScene {
    kernel: Option<ZoneKernel>,
    frame: ZoneFrame,
    swatches: Vec<Rgb>,
    width_mm: f64,
}

/// The zones of `pattern` as the kernels read them, in millimeters for a stone `width_mm` wide.
///
/// The colors are placeholders: only the geometry matters here, so a pattern with unsolved
/// colors can be drawn too. `None` for a pattern without zones or with geometry that does not
/// validate.
///
/// A pattern that follows the Crystal Axis is turned to `c_axis` (the stone's axis as the design
/// gives it), the frame the Stone render uses; without an axis it keeps its stored frame.
fn classification(
    pattern: &ColorPattern,
    width_mm: f64,
    c_axis: Option<Vec3>,
) -> Option<ZonedAbsorption> {
    if pattern.zones.is_empty() {
        return None;
    }
    let clear = ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new()));
    let mut zoned = ZonedAbsorption::new(clear.clone());
    zoned.frame = pattern.axis.frame();
    if pattern.axis.follows_crystal_axis()
        && let Some(axis) = c_axis
    {
        follow_c_axis(&mut zoned, axis);
    }
    zoned.boundary_softness_mm = pattern.softness;
    zoned.zones = pattern
        .zones
        .iter()
        .map(|zone| Zone {
            shape: zone.shape.clone(),
            absorption: clear.clone(),
        })
        .collect();
    let zoned = if pattern.relative_to_stone {
        resolve_relative(&zoned, width_mm)?
    } else {
        zoned
    };
    zoned.validate().ok()?;
    Some(zoned)
}

/// Builds the scene of `pattern` for `stone` (its width is the stone width); the swatches are the
/// colors of the zones for that stone.
#[must_use]
pub fn scene(pattern: &ColorPattern, stone: &SwatchStone<'_>) -> SliceScene {
    scene_oriented(pattern, stone, None)
}

/// [`scene`] for a stone whose Crystal Axis is `c_axis`: a pattern that follows the axis is cut
/// in the frame the axis gives it, so the slice and its outline are those of the stone the
/// design renders.
#[must_use]
pub fn scene_oriented(
    pattern: &ColorPattern,
    stone: &SwatchStone<'_>,
    c_axis: Option<Vec3>,
) -> SliceScene {
    let width_mm = stone.width_mm;
    let zoned = classification(pattern, width_mm, c_axis);
    SliceScene {
        kernel: zoned.as_ref().map(ZoneKernel::new),
        frame: zoned.map_or(ZoneFrame::IDENTITY, |zoned| zoned.frame),
        swatches: pattern_swatches(pattern, stone)
            .into_iter()
            .map(|swatch| swatch.blend)
            .collect(),
        width_mm: width_mm.max(1e-6),
    }
}

impl SliceScene {
    /// The color of the zone that holds the pattern-frame point `(x, y, z)` (millimeters).
    fn color_at(&self, x: f64, y: f64, z: f64) -> Rgb {
        self.swatch_of(self.index_at(x, y, z))
    }

    /// The color of zone `index` (0 is the base).
    fn swatch_of(&self, index: usize) -> Rgb {
        self.swatches
            .get(index)
            .or_else(|| self.swatches.first())
            .copied()
            .unwrap_or(BACKGROUND)
    }

    /// The index of the zone that holds the pattern-frame point (0 is the base).
    fn index_at(&self, x: f64, y: f64, z: f64) -> usize {
        self.kernel.as_ref().map_or(0, |kernel| {
            kernel.zone_index_at(self.frame.point(DVec3::new(x, y, z)))
        })
    }
}

/// How the picture maps to millimeters in the cutting plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    width: f64,
    height: f64,
    /// Pixels per millimeter.
    scale: f64,
}

impl View {
    /// The view of a `width` x `height` picture of a stone `stone_width_mm` wide.
    #[must_use]
    pub fn new(width: usize, height: usize, stone_width_mm: f64) -> Self {
        let (w, h) = (to_f64(width).max(1.0), to_f64(height).max(1.0));
        Self {
            width: w,
            height: h,
            scale: w.min(h) / (VIEW_WIDTHS * stone_width_mm.max(1e-6)),
        }
    }

    /// The millimeter position `(x, z)` of the center of pixel `(px, py)`.
    fn to_mm(self, px: usize, py: usize) -> (f64, f64) {
        (
            (to_f64(px) + 0.5 - self.width / 2.0) / self.scale,
            (to_f64(py) + 0.5 - self.height / 2.0) / self.scale,
        )
    }

    /// The position `(x, z)` in millimeters of the picture fractions `(fx, fy)` (0 to 1).
    #[must_use]
    pub fn at_fraction(self, fx: f64, fy: f64) -> (f64, f64) {
        (
            (fx - 0.5) * self.width / self.scale,
            (fy - 0.5) * self.height / self.scale,
        )
    }

    /// The picture fractions of the position `(x, z)` in millimeters.
    #[must_use]
    pub fn to_fraction(self, x_mm: f64, z_mm: f64) -> (f64, f64) {
        (
            0.5 + x_mm * self.scale / self.width,
            0.5 + z_mm * self.scale / self.height,
        )
    }

    /// The picture's size in pixels.
    #[must_use]
    pub const fn size(self) -> (f64, f64) {
        (self.width, self.height)
    }
}

/// A pixel count as a float (the sizes are a few hundred; a count past `u32::MAX` saturates).
#[must_use]
pub fn to_f64(value: usize) -> f64 {
    f64::from(u32::try_from(value).unwrap_or(u32::MAX))
}

/// A channel value in `0..=255` as a byte.
fn to_byte(value: f32) -> u8 {
    f32_to_u8(value.round().clamp(0.0, 255.0))
}

/// Mixes `top` over `bottom` with weight `alpha` of `top`.
#[must_use]
pub fn mix(bottom: Rgb, top: Rgb, alpha: f32) -> Rgb {
    let a = alpha.clamp(0.0, 1.0);
    let channel = |b: u8, t: u8| to_byte(f32::from(t).mul_add(a, f32::from(b) * (1.0 - a)));
    [
        channel(bottom[0], top[0]),
        channel(bottom[1], top[1]),
        channel(bottom[2], top[2]),
    ]
}

/// The position of the cut along the pattern axis, millimeters, for `slice_pos` (0 to 1).
fn slice_y_mm(scene: &SliceScene, slice_pos: f64) -> f64 {
    (slice_pos.clamp(0.0, 1.0) - 0.5) * SLICE_TRAVEL_WIDTHS * scene.width_mm
}

/// The zone index of every pixel of a `width` x `height` cut at `y_mm`, row by row.
fn zone_grid(scene: &SliceScene, view: View, y_mm: f64, width: usize, height: usize) -> Vec<usize> {
    let mut zones = Vec::with_capacity(width * height);
    for py in 0..height {
        for px in 0..width {
            let (x, z) = view.to_mm(px, py);
            zones.push(scene.index_at(x, y_mm, z));
        }
    }
    zones
}

/// How the styled slice is drawn.
#[derive(Debug, Clone, Copy)]
pub struct SliceStyle<'a> {
    /// The stored index of the selected zone (0 is the base): its edge is drawn in cyan and the
    /// other zones are dimmed. `None` leaves every zone as it is.
    pub selected: Option<usize>,
    /// The stone's outline in millimeters `(x, z)` of the cutting plane
    /// ([`stone_outline_mm`]). `None` draws a dashed circle one stone width across.
    pub outline: Option<&'a [(f64, f64)]>,
}

/// A pixel count or index as a pixel index no larger than `limit`.
fn clamp_index(value: f64, limit: usize) -> usize {
    f64_to_usize(value.clamp(0.0, to_f64(limit)))
}

/// The distance from point `p` to the segment `a`-`b`.
fn segment_distance(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length_squared = dx.mul_add(dx, dy * dy);
    let t = if length_squared <= 1e-12 {
        0.0
    } else {
        ((p.0 - a.0).mul_add(dx, (p.1 - a.1) * dy) / length_squared).clamp(0.0, 1.0)
    };
    (p.0 - t.mul_add(dx, a.0)).hypot(p.1 - t.mul_add(dy, a.1))
}

/// Raises `coverage` (one value per pixel, `width` x `height`) to the antialiased coverage of
/// the segment `a`-`b`.
///
/// The line is [`OUTLINE_HALF_WIDTH_PX`] * 2 pixels wide. Points are in pixel coordinates, where
/// the center of pixel `(px, py)` is `(px + 0.5, py + 0.5)`.
fn stroke(coverage: &mut [f32], width: usize, height: usize, a: (f64, f64), b: (f64, f64)) {
    let pad = OUTLINE_HALF_WIDTH_PX + 1.5;
    let x0 = clamp_index((a.0.min(b.0) - pad).floor(), width);
    let x1 = clamp_index((a.0.max(b.0) + pad).ceil(), width);
    let y0 = clamp_index((a.1.min(b.1) - pad).floor(), height);
    let y1 = clamp_index((a.1.max(b.1) + pad).ceil(), height);
    for py in y0..y1 {
        for px in x0..x1 {
            let center = (to_f64(px) + 0.5, to_f64(py) + 0.5);
            let distance = segment_distance(center, a, b);
            let value = f32_of((OUTLINE_HALF_WIDTH_PX + 0.5 - distance).clamp(0.0, 1.0));
            let at = py * width + px;
            if value > coverage[at] {
                coverage[at] = value;
            }
        }
    }
}

/// The outline in pixel coordinates, and whether it is drawn dashed.
///
/// The given polygon (millimeters) is drawn solid. Without one (or with fewer than three
/// points), a circle one stone width across is drawn dashed.
fn outline_pixels(
    outline: Option<&[(f64, f64)]>,
    view: View,
    width_mm: f64,
) -> (Vec<(f64, f64)>, bool) {
    let (cx, cy) = (view.width / 2.0, view.height / 2.0);
    outline.filter(|points| points.len() >= 3).map_or_else(
        || {
            let radius = 0.5 * width_mm * view.scale;
            let circle = (0..CIRCLE_SEGMENTS)
                .map(|i| {
                    let angle = TAU * to_f64(i) / to_f64(CIRCLE_SEGMENTS);
                    (
                        radius.mul_add(angle.cos(), cx),
                        radius.mul_add(angle.sin(), cy),
                    )
                })
                .collect();
            (circle, true)
        },
        |points| {
            (
                points
                    .iter()
                    .map(|&(x, z)| (x.mul_add(view.scale, cx), z.mul_add(view.scale, cy)))
                    .collect(),
                false,
            )
        },
    )
}

/// `1.0` for a polygon wound one way and `-1.0` for the other (its signed area's sign), so
/// [`inside_convex`] works for either winding.
fn winding(points: &[(f64, f64)]) -> f64 {
    let area: f64 = points
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let b = points[(i + 1) % points.len()];
            a.0.mul_add(b.1, -(b.0 * a.1))
        })
        .sum();
    if area < 0.0 { -1.0 } else { 1.0 }
}

/// Whether `(x, y)` lies inside the convex polygon `points`, wound as `wound` ([`winding`])
/// says.
fn inside_convex(points: &[(f64, f64)], wound: f64, x: f64, y: f64) -> bool {
    points.iter().enumerate().all(|(i, a)| {
        let b = points[(i + 1) % points.len()];
        let cross = (b.0 - a.0).mul_add(y - a.1, -((b.1 - a.1) * (x - a.0)));
        wound * cross >= 0.0
    })
}

/// The styled cut through the stone at `slice_pos` (0 to 1 along the pattern axis), for the
/// Slice view.
///
/// Every pixel takes its zone's color. The zones other than `style.selected` are dimmed to 78 %,
/// the edge of the selected zone is drawn in cyan, the picture outside the stone is dimmed and
/// the stone's outline is a 2 px white line (`style.outline`, or a dashed circle one stone width
/// across without one).
#[must_use]
pub fn render_slice_styled(
    scene: &SliceScene,
    slice_pos: f64,
    width: usize,
    height: usize,
    style: &SliceStyle<'_>,
) -> Rgba {
    let mut image = Rgba::filled(
        width,
        height,
        [BACKGROUND[0], BACKGROUND[1], BACKGROUND[2], 255],
    );
    if width == 0 || height == 0 {
        return image;
    }
    let view = View::new(width, height, scene.width_mm);
    let zones = zone_grid(scene, view, slice_y_mm(scene, slice_pos), width, height);
    let (outline, dashed) = outline_pixels(style.outline, view, scene.width_mm);
    let wound = winding(&outline);
    let mut coverage = vec![0.0_f32; width * height];
    for (i, &a) in outline.iter().enumerate() {
        if dashed && i % 2 == 1 {
            continue;
        }
        stroke(
            &mut coverage,
            width,
            height,
            a,
            outline[(i + 1) % outline.len()],
        );
    }
    for py in 0..height {
        for px in 0..width {
            let here = zones[py * width + px];
            let mut color = scene.swatch_of(here);
            if style.selected.is_some_and(|selected| selected != here) {
                color = mix(color, [0, 0, 0], OTHER_ZONE_DIM);
            }
            let neighbor = |dx: isize, dy: isize| {
                let nx = px.checked_add_signed(dx)?;
                let ny = py.checked_add_signed(dy)?;
                (nx < width && ny < height).then(|| zones[ny * width + nx])
            };
            let around = [
                neighbor(1, 0),
                neighbor(0, 1),
                neighbor(-1, 0),
                neighbor(0, -1),
            ];
            let differs = |other: Option<usize>| other.is_some_and(|other| other != here);
            if differs(around[0]) || differs(around[1]) {
                color = mix(color, [0, 0, 0], 0.4);
            }
            if !inside_convex(&outline, wound, to_f64(px) + 0.5, to_f64(py) + 0.5) {
                color = mix(color, BACKGROUND, DIM);
            }
            let on_selected_edge = style.selected.is_some_and(|selected| {
                around.iter().any(|other| {
                    other.is_some_and(|other| {
                        other != here && (other == selected || here == selected)
                    })
                })
            });
            if on_selected_edge {
                color = mix(color, SELECTED_EDGE, 0.95);
            }
            let line = coverage[py * width + px];
            if line > 0.0 {
                color = mix(color, OUTLINE, line * 0.95);
            }
            image.set(px, py, [color[0], color[1], color[2], 255]);
        }
    }
    image
}

/// The cut through the stone at `slice_pos` as a disc that fills a `size` x `size` picture, on a
/// transparent background: what a thumbnail of a radial pattern shows.
#[must_use]
pub fn render_slice_disc(scene: &SliceScene, slice_pos: f64, size: usize) -> Rgba {
    let mut image = Rgba::filled(size, size, [0, 0, 0, 0]);
    if size == 0 {
        return image;
    }
    let edge = to_f64(size);
    let scale = edge * DISC_FILL / scene.width_mm;
    let view = View {
        width: edge,
        height: edge,
        scale,
    };
    let zones = zone_grid(scene, view, slice_y_mm(scene, slice_pos), size, size);
    let radius_px = 0.5 * edge * DISC_FILL;
    for py in 0..size {
        for px in 0..size {
            let (x, z) = view.to_mm(px, py);
            let distance_px = x.hypot(z) * scale;
            let alpha = (radius_px - distance_px + 0.5).clamp(0.0, 1.0);
            if alpha <= 0.0 {
                continue;
            }
            let here = zones[py * size + px];
            let mut color = scene.swatch_of(here);
            let differs = |other: Option<&usize>| other.is_some_and(|other| *other != here);
            let right = (px + 1 < size).then(|| &zones[py * size + px + 1]);
            let below = (py + 1 < size).then(|| &zones[(py + 1) * size + px]);
            if differs(right) || differs(below) {
                color = mix(color, [0, 0, 0], 0.3);
            }
            image.set(
                px,
                py,
                [color[0], color[1], color[2], to_byte(f32_of(alpha * 255.0))],
            );
        }
    }
    image
}

/// The index of the zone that holds the picture point `(px, py)` (pixels) of the cut at
/// `slice_pos`, as a stored zone index (0 is the base); `None` outside the picture.
#[must_use]
pub fn zone_at(scene: &SliceScene, view: &View, slice_pos: f64, px: f64, py: f64) -> Option<usize> {
    let (width, height) = view.size();
    if !(0.0..width).contains(&px) || !(0.0..height).contains(&py) {
        return None;
    }
    let x = (px - width / 2.0) / view.scale;
    let z = (py - height / 2.0) / view.scale;
    Some(scene.index_at(x, slice_y_mm(scene, slice_pos), z))
}

// ---- the stone's outline ---------------------------------------------------------------------

/// `polygon` cut to the half-plane `nx * x + nz * z + offset <= 0` (Sutherland-Hodgman); `None`
/// when nothing is left.
fn clip(polygon: &[(f64, f64)], nx: f64, nz: f64, offset: f64) -> Option<Vec<(f64, f64)>> {
    if nx.hypot(nz) < 1e-9 {
        // A plane parallel to the cutting plane: it keeps the whole cut or none of it.
        return (offset <= 0.0).then(|| polygon.to_vec());
    }
    let side = |point: (f64, f64)| nx.mul_add(point.0, nz.mul_add(point.1, offset));
    let mut out = Vec::with_capacity(polygon.len() + 1);
    for (i, &from) in polygon.iter().enumerate() {
        let to = polygon[(i + 1) % polygon.len()];
        let (side_from, side_to) = (side(from), side(to));
        if side_from <= 0.0 {
            out.push(from);
        }
        if (side_from < 0.0 && side_to > 0.0) || (side_from > 0.0 && side_to < 0.0) {
            let along = side_from / (side_from - side_to);
            out.push((
                along.mul_add(to.0 - from.0, from.0),
                along.mul_add(to.1 - from.1, from.1),
            ));
        }
    }
    out.dedup_by(|first, second| {
        (first.0 - second.0).abs() < 1e-9 && (first.1 - second.1).abs() < 1e-9
    });
    (out.len() >= 3).then_some(out)
}

/// The section of the stone bounded by `planes` with the cutting plane `y = y_mm`.
///
/// `planes` are `n . x + d <= 0` inside, in model units. The result is in millimeters `(x, z)`
/// of the pattern frame's cutting plane. `frame` maps pattern-frame points to the stone frame
/// (`frame.point(p)`), and `mm_per_unit` is the millimeters of one model unit. The result is a
/// convex polygon with its corners in order, not repeated at the end. It is `None` when the
/// plane misses the stone. `reach_mm` bounds the polygon: the stone must fit in a square that
/// wide.
fn outline_from_planes(
    planes: &[GpuFacetPlane],
    frame: &ZoneFrame,
    mm_per_unit: f64,
    y_mm: f64,
    reach_mm: f64,
) -> Option<Vec<(f64, f64)>> {
    let mut polygon = vec![
        (-reach_mm, -reach_mm),
        (reach_mm, -reach_mm),
        (reach_mm, reach_mm),
        (-reach_mm, reach_mm),
    ];
    let inverse = frame.rotation.inverse();
    for plane in planes {
        let normal = DVec3::new(
            f64::from(plane.normal[0]),
            f64::from(plane.normal[1]),
            f64::from(plane.normal[2]),
        );
        // `n . (R p + t) + d = (R^-1 n) . p + n . t + d` with the offset in millimeters.
        let local = inverse * normal;
        let offset = f64::from(plane.d).mul_add(mm_per_unit, normal.dot(frame.translation));
        polygon = clip(&polygon, local.x, local.z, local.y.mul_add(y_mm, offset))?;
    }
    Some(polygon)
}

/// The outline of the stone whose finished facet planes are `planes` at `slice_pos` (0 to 1
/// along the pattern axis).
///
/// It is in millimeters `(x, z)` of the cutting plane, in the scene's pattern frame. It is the
/// planes intersected with the cut, scaled so the girdle is as wide as the stone (the scale the
/// zones get). The caller supplies the finished design's facet planes (the desktop solves them
/// off the UI thread; the browser passes the planes of its last solve). Concave tools are not
/// part of it.
///
/// `None` when the cut misses the stone or the planes do not bound a measurable solid. The
/// outline is measured from `planes`, so keep them rather than solving the design again.
#[must_use]
pub fn stone_outline_mm(
    scene: &SliceScene,
    planes: &[GpuFacetPlane],
    slice_pos: f64,
) -> Option<Vec<(f64, f64)>> {
    let model_width = measure_model_width(planes).filter(|width| *width > 1e-9)?;
    outline_from_planes(
        planes,
        &scene.frame,
        scene.width_mm / model_width,
        slice_y_mm(scene, slice_pos),
        OUTLINE_REACH_WIDTHS * scene.width_mm,
    )
}

/// The Crystal view, `width` x `height` pixels: `ROD_SLICES` cuts along the pattern axis drawn
/// as discs seen at a slant, the lowest first, so the higher ones cover the lower.
#[must_use]
pub fn render_rod(scene: &SliceScene, width: usize, height: usize) -> Rgba {
    render_rod_on(
        scene,
        width,
        height,
        [BACKGROUND[0], BACKGROUND[1], BACKGROUND[2], 255],
    )
}

/// [`render_rod`] on a picture that starts as `background` (RGBA): a transparent one makes a
/// thumbnail.
#[must_use]
pub fn render_rod_on(scene: &SliceScene, width: usize, height: usize, background: [u8; 4]) -> Rgba {
    let mut image = Rgba::filled(width, height, background);
    if width == 0 || height == 0 {
        return image;
    }
    let (w, h) = (to_f64(width), to_f64(height));
    let mut rx = 0.34 * w;
    let mut ry = 0.42 * rx;
    let mut gap = 0.13 * h;
    let steps = to_f64(ROD_SLICES - 1);
    let total = ry.mul_add(2.0, steps * gap);
    if total > 0.9 * h {
        let shrink = 0.9 * h / total;
        rx *= shrink;
        ry *= shrink;
        gap *= shrink;
    }
    let lowest = h / 2.0 + steps * gap / 2.0;
    let radius_mm = 0.5 * scene.width_mm;
    for k in 0..ROD_SLICES {
        let along = to_f64(k) / steps - 0.5;
        let y_mm = along * SLICE_TRAVEL_WIDTHS * scene.width_mm;
        let cy = to_f64(k).mul_add(-gap, lowest);
        let (top, bottom) = (cy - ry, cy + ry);
        for py in 0..height {
            let fy = to_f64(py) + 0.5;
            if fy < top || fy > bottom {
                continue;
            }
            for px in 0..width {
                let nx = (to_f64(px) + 0.5 - w / 2.0) / rx;
                let ny = (fy - cy) / ry;
                if nx.mul_add(nx, ny * ny) > 1.0 {
                    continue;
                }
                let mut color = scene.color_at(nx * radius_mm, y_mm, ny * radius_mm);
                if nx.mul_add(nx, ny * ny) > 0.9 {
                    color = mix(color, [0, 0, 0], 0.35);
                }
                image.set(px, py, [color[0], color[1], color[2], 255]);
            }
        }
    }
    image
}

// ---- handles ---------------------------------------------------------------------------------

mod handles;
pub use handles::{
    Handle, dragged_value, handle_fractions, handle_label, handles_for, pick_handle,
};

#[cfg(test)]
mod tests;
