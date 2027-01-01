//! Line clipping, the Bresenham walk and the stroke brush, shared by the Solid raster and
//! the diagram so both draw an edge with one definition.
//!
//! Pixel convention (one for the whole crate, the path tracer's): pixel `p` is centred on
//! the integer coordinate `p`, so a screen position `x` belongs to pixel `round(x)` and the
//! picture spans `-0.5 ..= width - 0.5`.
//!
//! The float to pixel conversions here are pure integer arithmetic on the bit pattern, so
//! no `as` cast from a float is needed anywhere in the crate's drawing code.

/// The brush of a 1 px stroke: the pixel on the line.
const BRUSH_1: [(i32, i32); 1] = [(0, 0)];
/// The brush of a 2 px stroke: the line pixel and the pixels to its right and below.
const BRUSH_2: [(i32, i32); 3] = [(0, 0), (1, 0), (0, 1)];
/// The brush of a 3 px stroke: a plus centred on the line pixel, so the stroke is symmetric
/// about the line and covers three pixels across a horizontal or a vertical edge.
const BRUSH_3: [(i32, i32); 5] = [(0, 0), (1, 0), (0, 1), (-1, 0), (0, -1)];

/// The pixel offsets, from a pixel on the line, that a stroke of `width` pixels paints.
///
/// `1` and below is the single pixel, `2` adds the pixel to the right and the one below,
/// `3` and above is the plus-shaped brush centred on the line.
#[must_use]
pub const fn brush(width: i32) -> &'static [(i32, i32)] {
    match width {
        i32::MIN..=1 => &BRUSH_1,
        2 => &BRUSH_2,
        _ => &BRUSH_3,
    }
}

/// `value` truncated toward zero as an `i32`, saturating at the `i32` range; NaN is `0`.
///
/// Integer arithmetic on the bit pattern (sign, exponent, 24 bit mantissa), so it needs no
/// float to integer `as` cast.
#[must_use]
pub fn truncate_to_i32(value: f32) -> i32 {
    if value.is_nan() {
        return 0;
    }
    let bits = value.to_bits();
    let negative = bits >> 31 == 1;
    let exponent = (bits >> 23) & 0xff;
    if exponent < 127 {
        return 0; // |value| < 1
    }
    let shift = exponent - 127;
    if shift >= 31 {
        return if negative { i32::MIN } else { i32::MAX };
    }
    let mantissa = (bits & 0x007f_ffff) | 0x0080_0000;
    let magnitude = if shift >= 23 {
        mantissa << (shift - 23)
    } else {
        mantissa >> (23 - shift)
    };
    let magnitude = i32::try_from(magnitude).unwrap_or(i32::MAX);
    if negative { -magnitude } else { magnitude }
}

/// The pixel a screen coordinate belongs to: `value` rounded to the nearest integer.
#[must_use]
pub fn round_to_i32(value: f32) -> i32 {
    truncate_to_i32(value.round())
}

/// `value` rounded down, as an `i32` (saturating).
#[must_use]
pub fn floor_to_i32(value: f32) -> i32 {
    truncate_to_i32(value.floor())
}

/// `value` rounded up, as an `i32` (saturating).
#[must_use]
pub fn ceil_to_i32(value: f32) -> i32 {
    truncate_to_i32(value.ceil())
}

/// The index of pixel `(x, y)` in a row-major `width x height` buffer, `None` outside it.
/// Computed in `usize`, so no product of two `u32` can wrap.
#[must_use]
pub fn pixel_index(width: u32, height: u32, x: u32, y: u32) -> Option<usize> {
    (x < width && y < height).then(|| y as usize * width as usize + x as usize)
}

/// The inclusive range of pixel indices `p` in `0 .. count` with `lo <= p <= hi`, or `None`
/// when no pixel qualifies (or either bound is NaN).
///
/// The clamp to the buffer is done in integers after the float to integer conversion, so a
/// buffer wider than the `f32` mantissa (2^24) can never be overrun by a float that rounds
/// up to the buffer size.
#[must_use]
pub fn pixel_span(lo: f32, hi: f32, count: u32) -> Option<(u32, u32)> {
    if count == 0 || lo.is_nan() || hi.is_nan() {
        return None;
    }
    let first = ceil_to_i32(lo).max(0);
    let last = floor_to_i32(hi).min(i32::try_from(count - 1).unwrap_or(i32::MAX));
    (first <= last).then(|| (first.cast_unsigned(), last.cast_unsigned()))
}

/// The inclusive range of pixel indices `p` in `0 .. count` with `lo <= p < hi`, or `None`
/// when no pixel qualifies (or either bound is NaN).
///
/// The half-open twin of [`pixel_span`]: a pixel centre exactly on `hi` is left to the shape
/// that starts there, so two shapes that share an edge on a pixel centre fill it once.
#[must_use]
pub fn pixel_span_half_open(lo: f32, hi: f32, count: u32) -> Option<(u32, u32)> {
    if count == 0 || lo.is_nan() || hi.is_nan() {
        return None;
    }
    let first = ceil_to_i32(lo).max(0);
    let last = ceil_to_i32(hi)
        .saturating_sub(1)
        .min(i32::try_from(count - 1).unwrap_or(i32::MAX));
    (first <= last).then(|| (first.cast_unsigned(), last.cast_unsigned()))
}

/// The parameter range `(t_from, t_to)` of the part of the segment `from -> to` that lies in
/// the rectangle `(min_x, min_y, max_x, max_y)` (Liang-Barsky), `None` when none does or an
/// endpoint is not finite. `0` is `from` and `1` is `to`.
#[must_use]
pub fn clip_segment(
    from: (f32, f32),
    to: (f32, f32),
    rect: (f32, f32, f32, f32),
) -> Option<(f32, f32)> {
    let (t_from, t_to) = clip_segment_f64(from, to, rect)?;
    Some((narrow(t_from), narrow(t_to)))
}

/// A world-space `f64` narrowed to the `f32` screen/GPU/camera precision, rounded to nearest.
///
/// Done through `glam`'s own `as_vec2` (the same `as` conversion), so no lossy cast is written
/// out here. The one definition of the crate: the diagram's projections and the camera narrow
/// through it too.
#[must_use]
pub fn narrow(value: f64) -> f32 {
    glam::DVec2::new(value, 0.0).as_vec2().x
}

/// [`clip_segment`] with the range computed in `f64`.
///
/// An end point 1e9 pixels away has a granularity of 64 px in `f32`, and a parameter near `0.5`
/// one of 6e-8 of the span; both put the cut up to 64 px off the rectangle edge. In `f64` the
/// cut lands on the edge to well under a pixel for any `f32` end points.
fn clip_segment_f64(
    from: (f32, f32),
    to: (f32, f32),
    rect: (f32, f32, f32, f32),
) -> Option<(f64, f64)> {
    let (fx, fy) = (f64::from(from.0), f64::from(from.1));
    let (dx, dy) = (f64::from(to.0) - fx, f64::from(to.1) - fy);
    if !(fx.is_finite() && fy.is_finite() && dx.is_finite() && dy.is_finite()) {
        return None;
    }
    let (min_x, min_y) = (f64::from(rect.0), f64::from(rect.1));
    let (max_x, max_y) = (f64::from(rect.2), f64::from(rect.3));
    let mut range = (0.0_f64, 1.0_f64);
    let sides = [
        (-dx, fx - min_x),
        (dx, max_x - fx),
        (-dy, fy - min_y),
        (dy, max_y - fy),
    ];
    for (p, q) in sides {
        if p == 0.0 {
            if q < 0.0 {
                return None; // Parallel to this side and outside it.
            }
            continue;
        }
        let ratio = q / p;
        if p < 0.0 {
            range.0 = range.0.max(ratio);
        } else {
            range.1 = range.1.min(ratio);
        }
        if range.0 > range.1 {
            return None;
        }
    }
    Some(range)
}

/// Walks the pixels of the segment `from -> to` clipped to the pixel rectangle
/// `(min_x, min_y, max_x, max_y)` (inclusive indices), calling `visit(x, y, t)` for each,
/// where `t` runs along the *unclipped* segment (`0` at `from`, `1` at `to`), so a caller
/// interpolates its depth with `t` exactly as it would without the clip. Returns the number
/// of pixels visited.
///
/// The clip is done on the float endpoints before they are rounded: an endpoint a billion
/// pixels away costs nothing and cannot overflow, and the walk never leaves the rectangle.
/// A segment wholly outside the rectangle visits no pixel.
///
/// Pixel `0` spans `-0.5 .. 0.5` (see the module doc), so the segment is clipped to the pixel
/// rectangle grown by half a pixel on every side: a part of the segment that rounds to a border
/// pixel is walked, as the fill of the facet beside it is.
pub fn walk_line(
    from: (f32, f32),
    to: (f32, f32),
    rect: (i32, i32, i32, i32),
    visit: impl FnMut(i32, i32, f32),
) -> usize {
    walk(from, to, rect, true, visit)
}

/// [`walk_line`], computing the parameter `t` only when `want_t` (a sink that does not read
/// it passes `false` and is handed `0.0`). `t` is stepped, one addition per pixel, not
/// computed with a division per pixel.
fn walk(
    from: (f32, f32),
    to: (f32, f32),
    rect: (i32, i32, i32, i32),
    want_t: bool,
    mut visit: impl FnMut(i32, i32, f32),
) -> usize {
    let (min_x, min_y, max_x, max_y) = rect;
    if max_x < min_x || max_y < min_y {
        return 0;
    }
    let half = 0.5_f64;
    let float_rect = (
        narrow(f64::from(min_x) - half),
        narrow(f64::from(min_y) - half),
        narrow(f64::from(max_x) + half),
        narrow(f64::from(max_y) + half),
    );
    let Some((t_from, t_to)) = clip_segment_f64(from, to, float_rect) else {
        return 0;
    };
    let (fx, fy) = (f64::from(from.0), f64::from(from.1));
    let (dx, dy) = (f64::from(to.0) - fx, f64::from(to.1) - fy);
    let at = |t: f64| (t.mul_add(dx, fx), t.mul_add(dy, fy));
    let (start, end) = (at(t_from), at(t_to));
    // Rounded and clamped in `f64`; the rectangle is `i32`, so the result fits.
    let pixel = |point: (f64, f64)| {
        let rounded = glam::DVec2::new(point.0.round(), point.1.round()).as_ivec2();
        (rounded.x.clamp(min_x, max_x), rounded.y.clamp(min_y, max_y))
    };
    let ((x0, y0), (x1, y1)) = (pixel(start), pixel(end));
    // Clip to the pixel footprints for coverage, then sample at the centers on
    // Bresenham's stepping axis. The first covered pixel can be half a step past
    // the clip boundary. Use the original segment for both the origin and rate.
    let horizontal = if x0 == x1 && y0 == y1 {
        dx.abs() >= dy.abs()
    } else {
        (x1 - x0).abs() >= (y1 - y0).abs()
    };
    let (mut t, dt) = if !want_t || (dx == 0.0 && dy == 0.0) {
        (0.0, 0.0)
    } else if horizontal {
        ((f64::from(x0) - fx) / dx, dx.abs().recip())
    } else {
        ((f64::from(y0) - fy) / dy, dy.abs().recip())
    };
    let dx = (x1 - x0).abs();
    let dy = -(y1 - y0).abs();
    let step_x: i32 = if x0 < x1 { 1 } else { -1 };
    let step_y: i32 = if y0 < y1 { 1 } else { -1 };
    let (mut x, mut y) = (x0, y0);
    let mut err = dx + dy;
    let mut step = 0_i32;
    loop {
        visit(
            x,
            y,
            if want_t {
                narrow(t.clamp(0.0, 1.0))
            } else {
                0.0
            },
        );
        if x == x1 && y == y1 {
            return step.cast_unsigned() as usize + 1;
        }
        let doubled = 2 * err;
        if doubled >= dy {
            err += dy;
            x += step_x;
        }
        if doubled <= dx {
            err += dx;
            y += step_y;
        }
        step += 1;
        t += dt;
    }
}

/// What an edge is drawn into: the Solid raster and the diagram frame each decide how a
/// pixel of the stroke is tested (depth plane, linear depth, none) and written.
pub trait EdgeSink {
    /// Whether the sink reads the parameter `t` of [`Self::paint`]. A sink that does not is
    /// handed `0.0` and the walk computes no parameter for it.
    const READS_T: bool = true;

    /// Paints the stroke pixel `(x, y)`, where `t` runs along the unclipped segment (`0` at its
    /// start, `1` at its end). The sink tests the pixel against its own clip and depth.
    fn paint(&mut self, x: i32, y: i32, t: f32);
}

/// The one edge stroke of the crate: the segment `from -> to` clipped to `clip` on its float
/// endpoints, walked pixel by pixel with the brush of `width`, every brush pixel handed to
/// `sink`. The Solid raster, the edge layer and the diagram all stroke through it, so their
/// clip, width and walk cannot drift apart.
pub fn stroke_edge<S: EdgeSink>(
    sink: &mut S,
    from: (f32, f32),
    to: (f32, f32),
    clip: (i32, i32, i32, i32),
    width: i32,
) {
    let offsets = brush(width);
    walk(from, to, clip, S::READS_T, |x, y, t| {
        for &(dx, dy) in offsets {
            sink.paint(x + dx, y + dy, t);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncation_matches_the_float_semantics() {
        for value in [
            0.0_f32,
            0.4,
            -0.4,
            1.0,
            1.9,
            -1.9,
            255.5,
            -255.5,
            8_388_609.0,
        ] {
            assert_eq!(f64::from(truncate_to_i32(value)), f64::from(value).trunc());
        }
        assert_eq!(truncate_to_i32(f32::NAN), 0);
        assert_eq!(truncate_to_i32(f32::INFINITY), i32::MAX);
        assert_eq!(truncate_to_i32(f32::NEG_INFINITY), i32::MIN);
        assert_eq!(truncate_to_i32(3.0e9), i32::MAX);
        assert_eq!(round_to_i32(2.5), 3);
        assert_eq!(round_to_i32(-2.5), -3);
        assert_eq!(floor_to_i32(-0.1), -1);
        assert_eq!(ceil_to_i32(0.1), 1);
    }

    /// The column clamp of a buffer wider than 2^24 stays below the width: a float clamp
    /// `min((width - 1) as f32)` rounds `16_777_219` up to `16_777_220` = width.
    #[test]
    fn pixel_span_of_a_wide_buffer_stays_below_the_width() {
        let width = 16_777_220_u32;
        let (first, last) = pixel_span(-5.0, 3.0e9, width).expect("the span is not empty");
        assert_eq!(first, 0);
        assert_eq!(last, width - 1);
        assert!(last < width);
        assert_eq!(pixel_span(2.2, 2.9, 10), None, "no integer position inside");
        assert_eq!(pixel_span(2.0, 2.9, 10), Some((2, 2)));
        assert_eq!(pixel_span(f32::NAN, 2.0, 10), None);
        assert_eq!(pixel_span(0.0, 1.0, 0), None);
        // The half-open twin leaves a pixel centre exactly on `hi` to the next shape.
        assert_eq!(pixel_span_half_open(2.0, 5.0, 10), Some((2, 4)));
        assert_eq!(pixel_span_half_open(2.0, 5.5, 10), Some((2, 5)));
        assert_eq!(
            pixel_span_half_open(2.2, 3.0, 10),
            None,
            "3 is not inside [2.2, 3)"
        );
        assert_eq!(
            pixel_span_half_open(-5.0, 3.0e9, width).map(|span| span.1),
            Some(width - 1)
        );
        assert_eq!(pixel_span_half_open(f32::NAN, 2.0, 10), None);
        // `ceil_to_i32` saturates at `i32::MIN`: `- 1` there overflowed.
        assert_eq!(pixel_span_half_open(0.0, f32::NEG_INFINITY, 10), None);
        assert_eq!(pixel_span_half_open(-5.0, -1e30, 10), None);
        assert_eq!(
            pixel_span_half_open(f32::NEG_INFINITY, 3.0, 10),
            Some((0, 2))
        );
    }

    /// An endpoint 1e9 pixels away is clipped on the floats, the walk stays inside the
    /// image and visits no more pixels than the image diagonal.
    #[test]
    fn a_far_endpoint_is_clipped_before_the_walk() {
        let (width, height) = (200, 100);
        let rect = (0, 0, width - 1, height - 1);
        let mut visited = Vec::new();
        let count = walk_line((50.0, 40.0), (1.0e9, 40.0), rect, |x, y, _| {
            visited.push((x, y));
        });
        assert_eq!(count, visited.len());
        assert!(count <= 200, "no more than the image diagonal, got {count}");
        assert_eq!(visited.first(), Some(&(50, 40)));
        assert_eq!(visited.last(), Some(&(199, 40)));
        assert!(
            visited
                .iter()
                .all(|&(x, y)| (0..200).contains(&x) && y == 40)
        );
        // Both ends far away: the visible part is exactly the row inside the image.
        let mut both = Vec::new();
        let n = walk_line((-1.2e9, 7.0), (1.2e9, 7.0), rect, |x, y, _| {
            both.push((x, y));
        });
        assert_eq!(n, 200);
        assert_eq!(both.first(), Some(&(0, 7)));
        assert_eq!(both.last(), Some(&(199, 7)));
    }

    /// A horizontal segment from -1e9 to 1e9 visits exactly the row inside the rectangle, first
    /// and last column included: with the cut computed in `f32` it landed up to 64 px off the
    /// edge and the visible part was lost or shortened.
    #[test]
    fn a_segment_between_far_ends_visits_the_whole_row_inside_the_rect() {
        let rect = (8, 0, 15, 31);
        for ends in [((-1.0e9, 8.0), (1.0e9, 8.0)), ((1.0e9, 8.0), (-1.0e9, 8.0))] {
            let mut visited = Vec::new();
            let count = walk_line(ends.0, ends.1, rect, |x, y, _| visited.push((x, y)));
            assert_eq!(count, 8);
            visited.sort_unstable();
            let row: Vec<(i32, i32)> = (8..=15).map(|x| (x, 8)).collect();
            assert_eq!(visited, row, "{ends:?}");
        }
    }

    #[test]
    fn a_segment_wholly_off_screen_visits_nothing() {
        let rect = (0, 0, 63, 63);
        let mut hits = 0;
        assert_eq!(
            walk_line((-10.0, -10.0), (-5.0, 90.0), rect, |_, _, _| hits += 1),
            0
        );
        assert_eq!(
            walk_line((70.0, 0.0), (1.0e9, 63.0), rect, |_, _, _| hits += 1),
            0
        );
        assert_eq!(
            walk_line((f32::NAN, 0.0), (5.0, 5.0), rect, |_, _, _| hits += 1),
            0
        );
        assert_eq!(hits, 0);
    }

    /// The parameter handed to `visit` runs along the unclipped segment.
    #[test]
    fn the_walk_reports_the_parameter_of_the_unclipped_segment() {
        let mut ts = Vec::new();
        walk_line((-10.0, 5.0), (10.0, 5.0), (0, 0, 20, 20), |x, _, t| {
            ts.push((x, t));
        });
        let (x, t) = ts[0];
        assert_eq!(x, 0);
        assert!((t - 0.5).abs() < 1e-6, "pixel 0 is half way along, got {t}");
        let (x, t) = *ts.last().expect("visited");
        assert_eq!(x, 10);
        assert!((t - 1.0).abs() < 1e-6);
    }

    #[test]
    fn clipped_steps_use_pixel_centers_in_both_directions_on_either_axis() {
        let rect = (0, 0, 4, 4);
        for (start, end) in [
            ((-2.0, 2.0), (6.0, 2.0)),
            ((2.0, -2.0), (2.0, 6.0)),
            ((-2.0, -2.0), (6.0, 6.0)),
        ] {
            for (from, to) in [(start, end), (end, start)] {
                let mut values = Vec::new();
                walk_line(from, to, rect, |_, _, t| values.push(t));
                assert_eq!(values, [0.25, 0.375, 0.5, 0.625, 0.75]);
            }
        }
    }

    #[test]
    fn fractional_endpoints_sample_centers_even_with_a_single_visible_pixel() {
        let mut values = Vec::new();
        walk_line((-0.25, 0.0), (0.25, 0.0), (0, 0, 0, 0), |_, _, t| {
            values.push(t);
        });
        assert_eq!(values, [0.5]);
        values.clear();
        walk_line((2.25, 0.0), (-1.75, 0.0), (0, 0, 2, 0), |_, _, t| {
            values.push(t);
        });
        assert_eq!(values, [0.0625, 0.3125, 0.5625]);
        values.clear();
        walk_line((0.25, 0.25), (0.25, 0.25), (0, 0, 0, 0), |_, _, t| {
            values.push(t);
        });
        assert_eq!(values, [0.0]);
    }

    /// Pixel 0 spans `-0.5 .. 0.5`, so a segment within half a pixel of the border is
    /// walked on the border pixel, as the fill beside it is. Fails when the clip rectangle is
    /// the pixel indices themselves (`0 ..= width - 1`): all three walks then visit nothing
    /// or start at the wrong row.
    #[test]
    fn a_segment_within_half_a_pixel_of_the_border_is_walked_on_the_border_pixel() {
        let rect = (0, 0, 15, 15);
        let walk_of = |from, to| {
            let mut visited = Vec::new();
            walk_line(from, to, rect, |x, y, _| visited.push((x, y)));
            visited
        };
        let left = walk_of((-0.4, 2.0), (-0.4, 9.0));
        assert_eq!(left, (2..=9).map(|y| (0, y)).collect::<Vec<_>>());
        let right = walk_of((15.4, 2.0), (15.4, 9.0));
        assert_eq!(right, (2..=9).map(|y| (15, y)).collect::<Vec<_>>());
        let top = walk_of((2.0, -0.4), (9.0, -0.4));
        assert_eq!(top, (2..=9).map(|x| (x, 0)).collect::<Vec<_>>());
        let bottom = walk_of((2.0, 15.4), (9.0, 15.4));
        assert_eq!(bottom, (2..=9).map(|x| (x, 15)).collect::<Vec<_>>());
        // A slanted segment that starts half a pixel outside keeps its first row.
        let slanted = walk_of((-0.4, 0.0), (5.0, 54.0));
        assert_eq!(slanted.first(), Some(&(0, 0)));
        assert!(slanted.iter().all(|&(x, _)| x >= 0));
        // More than half a pixel outside is still cut.
        assert_eq!(walk_of((-0.6, 2.0), (-0.6, 9.0)).len(), 0);
    }

    /// A sloping edge clipped at the border pixel centers changes its interior
    /// path as well as losing the first and last row. The line y = 2x + 1
    /// meets the outer boundaries x = -0.5 and x = 4.5 at y = 0 and y = 10.
    /// After clamping the rounded endpoints, the walk from (0, 0) to (4, 10)
    /// advances two columns every five rows, with no rounding ties.
    #[test]
    fn clipping_at_pixel_boundaries_preserves_the_interior_stroke_path() {
        let mut pixels = Vec::new();
        walk_line((-1.0, -1.0), (5.0, 11.0), (0, 0, 4, 10), |x, y, _| {
            pixels.push((x, y));
        });
        let expected: Vec<_> = (0..=10).map(|y| ((2 * y + 2) / 5, y)).collect();
        assert_eq!(pixels, expected);
    }

    /// The stepped parameter equals the direct value `x / 2000` at every pixel of a 2000 px
    /// edge (one addition per pixel, no division): the drift of the stepping stays far below
    /// the `1e-4` relative depth slack that the depth tests use.
    #[test]
    fn the_stepped_parameter_agrees_with_the_direct_value_on_a_long_edge() {
        let mut worst = 0.0_f32;
        let mut count = 0_usize;
        let walked = walk_line(
            (0.0, 0.0),
            (2000.0, 500.0),
            (0, 0, 2047, 2047),
            |x, _, t| {
                let direct = f32::from(u16::try_from(x).expect("small")) / 2000.0;
                worst = worst.max((t - direct).abs());
                count += 1;
            },
        );
        assert_eq!(walked, 2001);
        assert_eq!(count, 2001);
        assert!(worst < 1e-6, "worst drift {worst}");
        // A sink that does not read the parameter is handed none, and the walk is the same.
        let mut plain = Vec::new();
        walk(
            (0.0, 0.0),
            (2000.0, 500.0),
            (0, 0, 2047, 2047),
            false,
            |x, y, t| {
                assert_eq!(t.to_bits(), 0.0_f32.to_bits());
                plain.push((x, y));
            },
        );
        let mut with = Vec::new();
        walk_line(
            (0.0, 0.0),
            (2000.0, 500.0),
            (0, 0, 2047, 2047),
            |x, y, _| {
                with.push((x, y));
            },
        );
        assert_eq!(plain, with);
    }

    /// Width 3 is symmetric about the line and one pixel wider than width 2.
    #[test]
    fn the_three_pixel_brush_is_symmetric_and_wider_than_two() {
        let across = |offsets: &[(i32, i32)], horizontal: bool| {
            let mut set: Vec<i32> = offsets
                .iter()
                .map(|&(x, y)| if horizontal { y } else { x })
                .collect();
            set.sort_unstable();
            set.dedup();
            set
        };
        for horizontal in [true, false] {
            let two = across(brush(2), horizontal);
            let three = across(brush(3), horizontal);
            assert_eq!(three.len(), two.len() + 1);
            assert_eq!(three, vec![-1, 0, 1], "centred on the line");
        }
        assert_eq!(brush(1), &[(0, 0)]);
        assert!(brush(3).iter().all(|&(x, y)| brush(3).contains(&(-x, -y))));
    }
}
