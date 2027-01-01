//! The index wheel (tick ring, tooth numbers, tooth hit-tagging) and the
//! symmetry/mirror-line and selected-facet radial overlays drawn on top of it.

use super::{
    DiagramFrame, DiagramStyle, PanelKind,
    fill::draw_overlay_edge,
    geometry::TextBox,
    labels::draw_run,
    layout::{
        LONG_TICK_OUTER, NUMBER_RADIUS, PanelLayout, TICK_INNER, index_azimuth, tooth_number,
        wheel_direction,
    },
    render::WheelConfig,
};
use crate::{
    stroke::{ceil_to_i32, floor_to_i32, round_to_i32},
    text::{TextRole, Typesetter, box_at, centred_pen, drawn_box},
};
use pleochroma_text::Run;
use std::sync::Arc;

/// The most ticks [`draw_index_wheel`] draws. A wheel with more teeth draws every
/// k-th one: past this many the ticks are sub-pixel apart on any panel, and a
/// hostile tooth count must not turn the ring into millions of line draws and
/// 81-pixel hit boxes.
const MAX_WHEEL_TICKS: u32 = 240;

/// The half side, in pixels, of the hit box around a tick's midpoint.
const HIT_RADIUS: i32 = 4;
/// The gap, in pixels, two tooth numbers keep: touching digits would read as one number.
const NUMBER_GAP: f32 = 1.0;

/// The spacing, in teeth, between drawn ticks: 1 up to [`MAX_WHEEL_TICKS`] teeth,
/// then the smallest step that keeps the drawn ticks within that cap. The line-drawing
/// views (`vector.rs`) draw their wheel with the same stride.
pub fn tick_stride(gear_teeth: u32) -> u32 {
    gear_teeth.div_ceil(MAX_WHEEL_TICKS).max(1)
}

/// Whether the tick of `tooth` is a long one, which carries the tooth number: every 8th drawn
/// tick (every 4th for a gear of 64 teeth or fewer, so a small wheel doesn't end up with only
/// one or two numbered ticks). The rhythm counts drawn ticks, not teeth. The printed wheel
/// (`vector.rs`) uses the same rule.
pub fn is_major_tick(tooth: u32, stride: u32, gear_teeth: u32) -> bool {
    let every = if gear_teeth <= 64 { 4 } else { 8 };
    (tooth / stride.max(1)).is_multiple_of(every)
}

/// Where the elements of one panel's index wheel lie.
struct WheelGeometry<'a> {
    layout: &'a PanelLayout,
    teeth: u32,
    index_offset: f64,
    stride: u32,
    mirrored: bool,
}

impl<'a> WheelGeometry<'a> {
    fn new(layout: &'a PanelLayout, teeth: u32, index_offset: f64) -> Self {
        Self {
            layout,
            teeth,
            index_offset,
            stride: tick_stride(teeth),
            mirrored: matches!(layout.kind, PanelKind::Pavilion),
        }
    }

    /// The unit screen direction `(right, up)` of the (possibly fractional) `index`.
    fn direction(&self, index: f64) -> (f32, f32) {
        wheel_direction(
            index_azimuth(index, self.index_offset, self.teeth),
            self.mirrored,
        )
    }

    /// The screen point `r` pixels from the panel centre along the direction of `index`.
    fn point(&self, index: f64, r: f32) -> (f32, f32) {
        let (right, up) = self.direction(index);
        (
            right.mul_add(r, self.layout.center_x),
            up.mul_add(-r, self.layout.center_y),
        )
    }

    /// The pixel at the middle of the tick of `tooth`: the centre of its hit box.
    fn tick_midpoint(&self, tooth: u32) -> (i32, i32) {
        let radius = self.layout.wheel_radius_px;
        let outer = if is_major_tick(tooth, self.stride, self.teeth) {
            radius * LONG_TICK_OUTER
        } else {
            radius
        };
        let (x, y) = self.point(f64::from(tooth), (radius * TICK_INNER).midpoint(outer));
        (round_to_i32(x), round_to_i32(y))
    }
}

/// The pixel at the middle of the tick of `tooth`, the centre of its hit box (see
/// [`DiagramFrame::tooth_at`]).
#[cfg(test)]
pub fn tick_midpoint(
    layout: &PanelLayout,
    gear_teeth: u32,
    gear_index_offset: f64,
    tooth: u32,
) -> (i32, i32) {
    WheelGeometry::new(layout, gear_teeth, gear_index_offset).tick_midpoint(tooth)
}

/// One tooth number of the wheel: its text and where it is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct WheelNumber {
    /// The tooth the number stands at.
    pub tooth: u32,
    /// The text (tooth 0 is written as the tooth count, see [`tooth_number`]).
    pub text: String,
    /// The shaped text.
    pub run: Arc<Run>,
    /// The pen start on the baseline, in whole pixels.
    pub pen: (f32, f32),
}

impl WheelNumber {
    /// The pixel box of the text: the box of the shaped run ([`box_at`]), the one that is
    /// drawn, tagged as the number's hit area and tested for collisions.
    pub(super) fn bounds(&self) -> (f32, f32, f32, f32) {
        box_at(&self.run, self.pen)
    }

    /// The box of the text as a [`TextBox`].
    pub(super) fn area(&self) -> TextBox {
        let (left, top, right, bottom) = self.bounds();
        let half = ((right - left) / 2.0, (bottom - top) / 2.0);
        TextBox {
            centre: (left + half.0, top + half.1),
            half,
        }
    }
}

/// The tooth numbers of a panel's wheel, in tooth order, shaped with `text` at the display
/// scale factor `scale`.
///
/// Every long tick carries its number, pulled back inside the panel's clip. The number of
/// tooth 0 is always present; any other number whose text box (with a gap) would overlap a
/// number already placed is left out, its tick stays. The rule is decided on the boxes of the
/// shaped runs, so it holds for every gear, every frame size and every scale factor.
pub fn wheel_numbers(
    layout: &PanelLayout,
    gear_teeth: u32,
    gear_index_offset: f64,
    (scale, text): (f32, &mut Typesetter),
) -> Vec<WheelNumber> {
    let geometry = WheelGeometry::new(layout, gear_teeth, gear_index_offset);
    let label_r = layout.wheel_radius_px * NUMBER_RADIUS;
    let mut placed: Vec<WheelNumber> = Vec::new();
    for tooth in (0..gear_teeth).step_by(geometry.stride as usize) {
        if !is_major_tick(tooth, geometry.stride, gear_teeth) {
            continue;
        }
        let digits = tooth_number(tooth, gear_teeth).to_string();
        let run = text.shape(&digits, TextRole::ToothNumber, scale);
        let (x, y) = geometry.point(f64::from(tooth), label_r);
        // `label_r` alone puts the two horizontal ticks' labels (3 and 9 o'clock) past the
        // panel's own column edge. The ticks stay where they are; only the label's drawing
        // origin is pulled back inside the clip rect so the full glyph string survives.
        let local = drawn_box(&run);
        let centred = centred_pen(&run, x, y);
        let pen = (
            keep_inside(
                centred.0,
                layout.clip.0,
                layout.clip.2,
                (local.left, local.right),
            ),
            keep_inside(
                centred.1,
                layout.clip.1,
                layout.clip.3,
                (local.top, local.bottom),
            ),
        );
        let number = WheelNumber {
            tooth,
            text: digits,
            run,
            pen,
        };
        let clear = !placed
            .iter()
            .any(|other| other.area().grown(NUMBER_GAP).overlaps(number.area()));
        if tooth == 0 || clear {
            placed.push(number);
        }
    }
    placed
}

/// Draws the index wheel: one tick per tooth, a longer tick at every
/// [`is_major_tick`], with the tooth number at every long tick (see [`wheel_numbers`]).
/// Above [`MAX_WHEEL_TICKS`] teeth only every k-th tooth gets a tick (and a hit region),
/// and the long-tick rhythm counts drawn ticks rather than teeth.
///
/// Every tick and every number is also a hit region of [`DiagramFrame::tooth_at`]; a pixel
/// that two ticks' boxes share belongs to the nearer tick.
pub fn draw_index_wheel(
    frame: &mut DiagramFrame,
    layout: &PanelLayout,
    gear_teeth: u32,
    gear_index_offset: f64,
    color: [u8; 3],
    text: (f32, &mut Typesetter),
) {
    let geometry = WheelGeometry::new(layout, gear_teeth, gear_index_offset);
    let radius = layout.wheel_radius_px;
    let inner_r = radius * TICK_INNER;
    let (scale, text) = text;

    for tooth in (0..gear_teeth).step_by(geometry.stride as usize) {
        let outer_r = if is_major_tick(tooth, geometry.stride, gear_teeth) {
            radius * LONG_TICK_OUTER
        } else {
            radius
        };
        let (from, to) = (
            geometry.point(f64::from(tooth), inner_r),
            geometry.point(f64::from(tooth), outer_r),
        );
        draw_overlay_edge(frame, from, to, color, layout.clip, 1);
        // Tag a small hit region at this tick's midpoint so hover/click can
        // resolve "which tooth" from a generous target, not the 1px stroke.
        tag_tooth_hit(frame, &geometry, tooth);
    }
    for number in wheel_numbers(layout, gear_teeth, gear_index_offset, (scale, &mut *text)) {
        draw_run(
            frame,
            text,
            &number.run,
            number.pen,
            color,
            Some(layout.clip),
        );
        tag_number_hit(frame, &geometry, &number);
    }
}

/// The pen position `pen` of a text whose box reaches from `near` to `far` (relative to the
/// pen, `near` the smaller), pulled back inside the inclusive clip range `lo..=hi` so the whole
/// box fits, in whole pixels.
///
/// A box longer than the range cannot fit; then the range's start wins and the clip cuts the
/// rest off. This is not `f32::clamp`, which panics when its bounds cross, as a column narrower
/// than the label does.
pub(super) fn keep_inside(pen: f32, lo: i32, hi: i32, (near, far): (f32, f32)) -> f32 {
    let latest = (hi as f32 + 1.0) - far.ceil();
    let earliest = lo as f32 - near.floor();
    pen.min(latest).max(earliest)
}

/// The squared distance between two pixels.
fn distance_squared(a: (i32, i32), b: (i32, i32)) -> i64 {
    let (dx, dy) = (i64::from(a.0 - b.0), i64::from(a.1 - b.1));
    dx * dx + dy * dy
}

/// Fills a `(2 * HIT_RADIUS + 1)` square of [`DiagramFrame::tooth_at`]'s backing buffer
/// around the midpoint of the tick of `tooth` with `tooth + 1`.
///
/// Each pixel belongs to the nearest tick: a pixel that already carries a tooth keeps the one
/// whose midpoint is nearer (integer squared distances; on a tie the earlier tooth stays), so
/// overlapping boxes never leave a pixel with the later tooth only because it was tagged
/// later. Pixels outside the panel's clip or the frame are skipped.
fn tag_tooth_hit(frame: &mut DiagramFrame, geometry: &WheelGeometry<'_>, tooth: u32) {
    let (cx, cy) = geometry.tick_midpoint(tooth);
    let clip = geometry.layout.clip;
    for dy in -HIT_RADIUS..=HIT_RADIUS {
        for dx in -HIT_RADIUS..=HIT_RADIUS {
            let (x, y) = (cx + dx, cy + dy);
            if x < clip.0 || y < clip.1 || x > clip.2 || y > clip.3 {
                continue;
            }
            let Some(idx) = frame.idx(x, y) else {
                continue;
            };
            let current = frame.tooth[idx];
            let nearer = current == 0 || {
                let other = geometry.tick_midpoint(current - 1);
                distance_squared((x, y), (cx, cy)) < distance_squared((x, y), other)
            };
            if nearer {
                frame.tooth[idx] = tooth + 1;
            }
        }
    }
}

/// Tags the pixels of a tooth number with its tooth, so the number is part of the hit area.
///
/// A pixel that is the midpoint of some tick keeps that tick's tooth.
fn tag_number_hit(frame: &mut DiagramFrame, geometry: &WheelGeometry<'_>, number: &WheelNumber) {
    let clip = geometry.layout.clip;
    let (left, top, right, bottom) = number.bounds();
    for y in floor_to_i32(top)..ceil_to_i32(bottom) {
        for x in floor_to_i32(left)..ceil_to_i32(right) {
            if x < clip.0 || y < clip.1 || x > clip.2 || y > clip.3 {
                continue;
            }
            let Some(idx) = frame.idx(x, y) else {
                continue;
            };
            let current = frame.tooth[idx];
            if current != 0 && geometry.tick_midpoint(current - 1) == (x, y) {
                continue;
            }
            frame.tooth[idx] = number.tooth + 1;
        }
    }
}

/// The steps (out of `symmetry_order`) at which a symmetry guide line is drawn:
/// every step up to [`MAX_WHEEL_TICKS`] of them, otherwise every k-th step with the
/// same stride rule as [`tick_stride`], so a hostile symmetry order cannot turn the
/// overlay into billions of line draws.
fn symmetry_line_steps(symmetry_order: u32) -> impl Iterator<Item = u32> {
    (0..symmetry_order).step_by(tick_stride(symmetry_order) as usize)
}

/// Draws the wheel's radial guide lines and, when `wheel.mirror` is set, its mirror axis.
///
/// The guide lines are `wheel.symmetry_order` evenly spaced radials (decimated to at most
/// [`MAX_WHEEL_TICKS`] lines), the `k`-th through the tick of tooth `k * teeth / order`. The
/// mirror axis is the line through the centre and the tick of index 0, so with an index
/// offset it turns with the facets. Only the horizontal axis flips for the pavilion (see
/// [`super::layout::wheel_direction`]). Drawn first, so the wheel and the facets sit on top
/// of these reference lines.
pub fn draw_symmetry_and_mirror_lines(
    frame: &mut DiagramFrame,
    layout: &PanelLayout,
    wheel: WheelConfig,
    style: &DiagramStyle,
) {
    let geometry = WheelGeometry::new(layout, wheel.gear_teeth, wheel.gear_index_offset);
    let line_len = layout.wheel_radius_px * 1.05;
    let center = (layout.center_x, layout.center_y);

    if wheel.symmetry_order > 1 {
        for k in symmetry_line_steps(wheel.symmetry_order) {
            let index =
                f64::from(k) * f64::from(wheel.gear_teeth) / f64::from(wheel.symmetry_order);
            let tip = geometry.point(index, line_len);
            draw_overlay_edge(
                frame,
                center,
                tip,
                style.symmetry_line_color,
                layout.clip,
                1,
            );
        }
    }

    if wheel.mirror {
        let (near, far) = (
            geometry.point(0.0, line_len),
            geometry.point(0.0, -line_len),
        );
        draw_overlay_edge(frame, near, far, style.mirror_line_color, layout.clip, 2);
    }
}

/// Draws a radial line from the panel centre to a highlighted facet's own
/// index-wheel tooth (`DiagramStyle::facet_index_on_gear`), linking "here is
/// tooth N on the wheel" to "here is the facet sitting at that tooth". Only
/// ever called for a crown/pavilion panel (see `super::render::draw_panel`): a
/// profile panel has no index wheel to point at.
///
/// One radial per selected, multi-selected or hovered facet, in the color of that facet's
/// boundary (selected facet, then selected tier, then multi-selection, then hover). It is
/// drawn over the stone with no depth test: the stone's surface does not lie on the girdle
/// plane, and a radial hidden by it would mark nothing.
pub fn draw_selected_index_radials(
    frame: &mut DiagramFrame,
    layout: &PanelLayout,
    gear_teeth: u32,
    gear_index_offset: f64,
    style: &DiagramStyle,
    edge_ranges: &[(u32, usize, usize)],
) {
    let geometry = WheelGeometry::new(layout, gear_teeth, gear_index_offset);
    for &(facet_key, _start, _count) in edge_ranges {
        let facet_id = facet_key as usize;
        let color = if style.selected_facet == Some(facet_key) {
            style.selected_facet_color
        } else if style.selected.get(facet_id).copied().unwrap_or(false) {
            style.selected_color
        } else if style.multi_selected.contains(&facet_key) {
            style.multi_selected_color
        } else if style.hovered == Some(facet_key) {
            style.hover_color
        } else {
            continue;
        };
        // A facet without an index (the table, the culet, a preform plane) points at no tooth.
        let Some(&Some(index)) = style.facet_index_on_gear.get(facet_id) else {
            continue;
        };
        let tip = geometry.point(index, layout.wheel_radius_px);
        draw_overlay_edge(
            frame,
            (layout.center_x, layout.center_y),
            tip,
            color,
            layout.clip,
            2,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{DiagramFrame, DiagramStyle, PanelKind, layout::PanelLayout, render::WheelConfig},
        MAX_WHEEL_TICKS, draw_symmetry_and_mirror_lines, keep_inside, symmetry_line_steps,
        tick_stride,
    };

    /// A box that reaches from -1 to 12 pixels around its pen (13 px wide).
    const BOX: (f32, f32) = (-1.0, 12.0);

    #[test]
    fn a_label_is_pulled_back_inside_its_range() {
        assert_eq!(keep_inside(-3.0, 0, 99, BOX), 1.0, "past the start");
        assert_eq!(keep_inside(95.0, 0, 99, BOX), 88.0, "past the end");
        assert_eq!(keep_inside(40.0, 0, 99, BOX), 40.0, "already inside");
    }

    #[test]
    fn a_label_longer_than_its_range_keeps_the_start_instead_of_panicking() {
        // The clip of a one-third column of a 16 px frame: 0..=5, with a two-digit label.
        assert_eq!(keep_inside(2.0, 0, 5, BOX), 1.0);
        assert_eq!(keep_inside(-7.0, 0, 5, BOX), 1.0);
        assert_eq!(keep_inside(9.0, 4, 5, BOX), 5.0);
        // A column that ends before it starts (an empty frame's clip).
        assert_eq!(keep_inside(1.0, 0, -1, BOX), 1.0);
    }

    #[test]
    fn a_hostile_symmetry_order_draws_a_bounded_number_of_lines() {
        assert_eq!(symmetry_line_steps(8).count(), 8);
        for order in [241, 720, 100_000, 4_000_000_000, u32::MAX] {
            let count = symmetry_line_steps(order).count();
            assert!(
                (1..=MAX_WHEEL_TICKS as usize).contains(&count),
                "{order} drew {count}"
            );
        }
        // What is drawn is bounded too: the hostile order paints the same pixels as the most
        // lines the cap allows (order 240, one line per step), within the rounding of the
        // line angles, and not the lines of a larger cap.
        let style = DiagramStyle::default();
        let layout = PanelLayout {
            kind: PanelKind::Crown,
            center_x: 300.0,
            center_y: 300.0,
            scale: 1.0,
            wheel_radius_px: 280.0,
            clip: (0, 0, 599, 599),
            caption: (0, 0, 599, 0),
        };
        let drawn = |symmetry_order: u32| {
            let mut frame = DiagramFrame::blank(600, 600, style.background);
            let wheel = WheelConfig {
                gear_teeth: 96,
                gear_index_offset: 0.0,
                symmetry_order,
                mirror: false,
            };
            draw_symmetry_and_mirror_lines(&mut frame, &layout, wheel, &style);
            frame.color
        };
        let blank = DiagramFrame::blank(600, 600, style.background).color;
        let capped = drawn(MAX_WHEEL_TICKS);
        let hostile = drawn(4_000_000_000);
        let changed = |frame: &[u8]| frame.iter().zip(&blank).filter(|(a, b)| a != b).count();
        let apart = hostile.iter().zip(&capped).filter(|(a, b)| a != b).count();
        // 240 lines of about 290 px, three color bytes per pixel.
        assert!(
            changed(&capped) > 100_000,
            "{} bytes of lines",
            changed(&capped)
        );
        assert!(
            changed(&hostile) * 100 <= changed(&capped) * 101,
            "hostile {} bytes, capped {}",
            changed(&hostile),
            changed(&capped)
        );
        assert!(
            apart * 50 < changed(&capped),
            "{apart} bytes differ from the capped lines"
        );
    }

    #[test]
    fn a_wheel_up_to_the_cap_keeps_every_tick() {
        for teeth in [0, 1, 64, 96, MAX_WHEEL_TICKS] {
            assert_eq!(tick_stride(teeth), 1, "{teeth} teeth");
        }
    }

    #[test]
    fn a_larger_wheel_draws_at_most_the_cap() {
        for teeth in [241, 480, 720, 100_000, 2_000_000_000, u32::MAX] {
            let stride = tick_stride(teeth);
            assert!(stride > 1, "{teeth} teeth");
            assert!(
                teeth.div_ceil(stride) <= MAX_WHEEL_TICKS,
                "{teeth} teeth drew {} ticks",
                teeth.div_ceil(stride)
            );
        }
    }
}
