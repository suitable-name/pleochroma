//! The user brush of the Masks step: clicks that exclude or restore round patches of a view's
//! working-resolution mask.
//!
//! Only the `USER` flag is touched. The automatic flags (saturated, below the noise floor, outside
//! the outline, edge band, inclusion, ghost) belong to the mask computation and are kept.

use pleochroma_cut_core::rough_plan::photometry::{PixelMask, flag};

/// What a click does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrushMode {
    /// Mark the patch as unusable.
    Exclude,
    /// Take the user mark off the patch again.
    Restore,
}

/// The largest brush radius in working pixels.
pub const MAX_BRUSH_RADIUS_PX: f64 = 40.0;

/// The smallest brush radius in working pixels: it always reaches the pixel under the click.
pub const MIN_BRUSH_RADIUS_PX: f64 = 0.75;

/// The working-pixel position under a click given as fractions of the picture (0 to 1), or
/// `None` outside the picture.
#[must_use]
pub fn working_position(fx: f32, fy: f32, width: usize, height: usize) -> Option<[f64; 2]> {
    if width == 0 || height == 0 || !fx.is_finite() || !fy.is_finite() {
        return None;
    }
    if !(0.0..=1.0).contains(&fx) || !(0.0..=1.0).contains(&fy) {
        return None;
    }
    Some([
        (f64::from(fx) * width as f64).min(width as f64 - 1e-6),
        (f64::from(fy) * height as f64).min(height as f64 - 1e-6),
    ])
}

/// A whole-number pixel coordinate as an index: negative values become 0 and NaN maps to 0.
fn pixel_index(v: f64) -> usize {
    pleochroma::cast::f64_to_usize(v.max(0.0))
}

/// The pixels of a `width` x `height` picture whose centre lies within the brush at `centre`.
///
/// The radius is held between [`MIN_BRUSH_RADIUS_PX`] and [`MAX_BRUSH_RADIUS_PX`]; one that is
/// not a number counts as the smallest.
pub fn patch(
    centre: [f64; 2],
    radius_px: f64,
    width: usize,
    height: usize,
) -> impl Iterator<Item = (usize, usize)> {
    let radius = if radius_px.is_nan() {
        MIN_BRUSH_RADIUS_PX
    } else {
        radius_px.clamp(MIN_BRUSH_RADIUS_PX, MAX_BRUSH_RADIUS_PX)
    };
    // Only the box around the click is looked at. The ends are one past the last pixel, so an
    // empty picture gives empty ranges.
    let x_lo = pixel_index((centre[0] - radius).floor());
    let y_lo = pixel_index((centre[1] - radius).floor());
    let x_end = pixel_index((centre[0] + radius).ceil())
        .saturating_add(1)
        .min(width);
    let y_end = pixel_index((centre[1] + radius).ceil())
        .saturating_add(1)
        .min(height);
    (y_lo..y_end)
        .flat_map(move |y| (x_lo..x_end).map(move |x| (x, y)))
        .filter(move |&(x, y)| {
            let dx = x as f64 + 0.5 - centre[0];
            let dy = y as f64 + 0.5 - centre[1];
            dx.hypot(dy) <= radius
        })
}

/// Applies one click at working position `centre` with `radius_px` to the pixels of [`patch`].
///
/// Returns how many pixels changed.
pub fn apply(mask: &mut PixelMask, centre: [f64; 2], radius_px: f64, mode: BrushMode) -> usize {
    let want = matches!(mode, BrushMode::Exclude);
    let mut changed = 0;
    for (x, y) in patch(centre, radius_px, mask.width(), mask.height()) {
        if mask.has(x, y, flag::USER) != want {
            mask.set_user(x, y, want);
            changed += 1;
        }
    }
    changed
}

/// Removes every user mark.
pub fn clear_user(mask: &mut PixelMask) -> usize {
    let mut cleared = 0;
    for y in 0..mask.height() {
        for x in 0..mask.width() {
            if mask.has(x, y, flag::USER) {
                mask.set_user(x, y, false);
                cleared += 1;
            }
        }
    }
    cleared
}

/// The user marks of `source` copied into `target` (after the automatic flags were computed
/// again, the brush work is not lost). Sizes must match; otherwise nothing is copied.
pub fn carry_user_marks(source: &PixelMask, target: &mut PixelMask) -> usize {
    if source.width() != target.width() || source.height() != target.height() {
        return 0;
    }
    let mut copied = 0;
    for y in 0..source.height() {
        for x in 0..source.width() {
            if source.has(x, y, flag::USER) {
                target.set_user(x, y, true);
                copied += 1;
            }
        }
    }
    copied
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small(width: usize, height: usize) -> PixelMask {
        PixelMask::new(width, height).expect("a small mask")
    }

    #[test]
    fn a_click_excludes_a_round_patch() {
        let mut mask = small(20, 20);
        let changed = apply(&mut mask, [10.0, 10.0], 3.0, BrushMode::Exclude);
        assert_eq!(mask.count(flag::USER), changed);
        // About pi r^2 pixels.
        assert!((24..=34).contains(&changed), "{changed}");
        assert!(mask.has(10, 10, flag::USER));
        assert!(!mask.has(10, 15, flag::USER));
        assert!(!mask.has(0, 0, flag::USER));
    }

    #[test]
    fn restoring_removes_only_the_user_flag() {
        let mut mask = small(10, 10);
        mask.set(5, 5, flag::SATURATED);
        apply(&mut mask, [5.5, 5.5], 2.0, BrushMode::Exclude);
        assert!(mask.has(5, 5, flag::USER));
        assert!(mask.has(5, 5, flag::SATURATED));
        apply(&mut mask, [5.5, 5.5], 2.0, BrushMode::Restore);
        assert!(!mask.has(5, 5, flag::USER));
        assert!(mask.has(5, 5, flag::SATURATED), "automatic flags stay");
        assert_eq!(mask.count(flag::USER), 0);
    }

    #[test]
    fn the_brush_is_clipped_at_the_edges() {
        let mut mask = small(8, 8);
        let changed = apply(&mut mask, [0.0, 0.0], 3.0, BrushMode::Exclude);
        assert!(changed > 0);
        assert!(changed < 28);
        assert!(mask.has(0, 0, flag::USER));
        let none = apply(&mut mask, [100.0, 100.0], 3.0, BrushMode::Exclude);
        assert_eq!(none, 0);
    }

    #[test]
    fn repeating_a_click_changes_nothing_the_second_time() {
        let mut mask = small(12, 12);
        let first = apply(&mut mask, [6.0, 6.0], 2.5, BrushMode::Exclude);
        let second = apply(&mut mask, [6.0, 6.0], 2.5, BrushMode::Exclude);
        assert!(first > 0);
        assert_eq!(second, 0);
    }

    #[test]
    fn the_radius_is_clamped() {
        let mut mask = small(200, 200);
        let big = apply(&mut mask, [100.0, 100.0], 1.0e9, BrushMode::Exclude);
        let limit = pixel_index(std::f64::consts::PI * MAX_BRUSH_RADIUS_PX * MAX_BRUSH_RADIUS_PX);
        assert!(big <= limit + 200, "{big} vs {limit}");
        let mut other = small(20, 20);
        let tiny = apply(&mut other, [10.5, 10.5], f64::NAN, BrushMode::Exclude);
        assert!(tiny >= 1);
    }

    #[test]
    fn the_smallest_brush_reaches_the_pixel_under_every_click() {
        let clicks: [[f64; 2]; 5] = [
            [2.0, 2.0],
            [2.5, 2.0],
            [2.5, 2.5],
            [0.0, 0.0],
            [4.999, 4.999],
        ];
        for click in clicks {
            let under = (pixel_index(click[0].floor()), pixel_index(click[1].floor()));
            let smallest: Vec<_> = patch(click, MIN_BRUSH_RADIUS_PX, 5, 5).collect();
            for radius in [0.0, 0.5, 0.75, f64::NAN, -1.0] {
                let pixels: Vec<_> = patch(click, radius, 5, 5).collect();
                assert!(pixels.contains(&under), "{click:?} radius {radius}");
                assert_eq!(pixels, smallest, "{click:?} radius {radius}");
            }
        }
        let corner: Vec<_> = patch([2.0, 2.0], 0.5, 5, 5).collect();
        assert_eq!(corner, [(1, 1), (2, 1), (1, 2), (2, 2)]);
        let centre: Vec<_> = patch([2.5, 2.5], 0.5, 5, 5).collect();
        assert_eq!(centre, [(2, 2)]);
    }

    #[test]
    fn a_patch_looks_only_around_the_click() {
        let pixels: Vec<_> = patch([500.0, 500.0], 2.0, 1000, 1000).collect();
        assert_eq!(pixels.len(), 12);
        for (x, y) in pixels {
            let away = (x as f64 + 0.5 - 500.0).hypot(y as f64 + 0.5 - 500.0);
            assert!(away <= 2.0, "({x}, {y})");
        }
        assert_eq!(patch([2000.0, 2000.0], 2.0, 1000, 1000).count(), 0);
        assert_eq!(patch([-50.0, -50.0], 2.0, 1000, 1000).count(), 0);
        assert_eq!(patch([0.0, 0.0], 2.0, 0, 5).count(), 0);
        let huge: Vec<_> = patch([100.0, 100.0], 1.0e9, 200, 200).collect();
        let limit: Vec<_> = patch([100.0, 100.0], MAX_BRUSH_RADIUS_PX, 200, 200).collect();
        assert_eq!(huge, limit);
    }

    #[test]
    fn clicks_map_to_working_pixels() {
        assert_eq!(working_position(0.5, 0.5, 100, 50), Some([50.0, 25.0]));
        let end = working_position(1.0, 1.0, 100, 50).unwrap();
        assert!(end[0] < 100.0 && end[1] < 50.0);
        assert_eq!(working_position(-0.1, 0.5, 100, 50), None);
        assert_eq!(working_position(0.5, 1.5, 100, 50), None);
        assert_eq!(working_position(f32::NAN, 0.5, 100, 50), None);
        assert_eq!(working_position(0.5, 0.5, 0, 50), None);
    }

    #[test]
    fn clearing_and_carrying_user_marks() {
        let mut mask = small(10, 10);
        apply(&mut mask, [3.0, 3.0], 2.0, BrushMode::Exclude);
        let marks = mask.count(flag::USER);
        let mut fresh = small(10, 10);
        fresh.set(1, 1, flag::EDGE_BAND);
        assert_eq!(carry_user_marks(&mask, &mut fresh), marks);
        assert!(fresh.has(1, 1, flag::EDGE_BAND));
        assert_eq!(fresh.count(flag::USER), marks);
        let mut wrong_size = small(5, 5);
        assert_eq!(carry_user_marks(&mask, &mut wrong_size), 0);
        assert_eq!(clear_user(&mut mask), marks);
        assert_eq!(mask.count(flag::USER), 0);
    }
}
