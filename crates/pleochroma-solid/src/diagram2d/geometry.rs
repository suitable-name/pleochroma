//! The plane geometry the text placement of the printed views and of the raster diagram share:
//! axis-aligned text boxes and segment crossings.
//!
//! Both placers (`vector/leaders.rs` in drawing units, `label_plan.rs` in pixels) apply the same
//! collision rule through these helpers; neither carries its own copy.

/// An axis-aligned box of text, in the units of whoever places it (drawing units or pixels).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct TextBox {
    /// The box's centre.
    pub(super) centre: (f32, f32),
    /// Half its width and half its height.
    pub(super) half: (f32, f32),
}

impl TextBox {
    /// The box grown by `by` on every side.
    pub(super) const fn grown(self, by: f32) -> Self {
        Self {
            centre: self.centre,
            half: (self.half.0 + by, self.half.1 + by),
        }
    }

    /// The box's left and right edge.
    pub(super) const fn x_range(self) -> (f32, f32) {
        (self.centre.0 - self.half.0, self.centre.0 + self.half.0)
    }

    /// The box's top and bottom edge.
    pub(super) const fn y_range(self) -> (f32, f32) {
        (self.centre.1 - self.half.1, self.centre.1 + self.half.1)
    }

    /// Whether the two boxes share some area (touching is not overlapping).
    pub(super) const fn overlaps(self, other: Self) -> bool {
        (self.centre.0 - other.centre.0).abs() < self.half.0 + other.half.0
            && (self.centre.1 - other.centre.1).abs() < self.half.1 + other.half.1
    }

    /// Whether the box lies inside a drawing `width` x `height` units.
    pub(super) const fn inside(self, width: f32, height: f32) -> bool {
        self.centre.0 - self.half.0 >= 0.0
            && self.centre.1 - self.half.1 >= 0.0
            && self.centre.0 + self.half.0 <= width
            && self.centre.1 + self.half.1 <= height
    }

    /// The distance from `point` to the box (`0` inside it).
    pub(super) fn nearest_distance(self, point: (f32, f32)) -> f32 {
        let dx = ((point.0 - self.centre.0).abs() - self.half.0).max(0.0);
        let dy = ((point.1 - self.centre.1).abs() - self.half.1).max(0.0);
        dx.hypot(dy)
    }

    /// The distance from `point` to the box's farthest corner.
    pub(super) fn farthest_distance(self, point: (f32, f32)) -> f32 {
        ((point.0 - self.centre.0).abs() + self.half.0)
            .hypot((point.1 - self.centre.1).abs() + self.half.1)
    }

    /// Whether the segment `from`-`to` runs through the box (Liang-Barsky clipping).
    pub(super) fn crossed_by(self, from: (f32, f32), to: (f32, f32)) -> bool {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let (left, right) = self.x_range();
        let (top, bottom) = self.y_range();
        let mut enter = 0.0f32;
        let mut leave = 1.0f32;
        for (step, room) in [
            (-dx, from.0 - left),
            (dx, right - from.0),
            (-dy, from.1 - top),
            (dy, bottom - from.1),
        ] {
            if step == 0.0 {
                if room < 0.0 {
                    return false;
                }
                continue;
            }
            let at = room / step;
            if step < 0.0 {
                enter = enter.max(at);
            } else {
                leave = leave.min(at);
            }
            if enter >= leave {
                return false;
            }
        }
        true
    }
}

/// Twice the signed area of the triangle `origin`, `a`, `b`: positive when `b` lies on the
/// right-hand side of `origin -> a` as the picture shows it (the pixel `y` axis points down, so
/// the turn from `a` to `b` is clockwise on the screen), negative on the left-hand side, zero
/// when the three points are collinear.
pub(super) fn orientation(origin: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - origin.0).mul_add(b.1 - origin.1, -((a.1 - origin.1) * (b.0 - origin.0)))
}

/// Whether two orientations lie strictly on opposite sides of zero.
const fn opposite(first: f32, second: f32) -> bool {
    (first > 0.0 && second < 0.0) || (first < 0.0 && second > 0.0)
}

/// Whether the segments `first_from`-`first_to` and `second_from`-`second_to` cross at a point
/// inside both.
pub(super) fn segments_cross(
    first_from: (f32, f32),
    first_to: (f32, f32),
    second_from: (f32, f32),
    second_to: (f32, f32),
) -> bool {
    opposite(
        orientation(second_from, second_to, first_from),
        orientation(second_from, second_to, first_to),
    ) && opposite(
        orientation(first_from, first_to, second_from),
        orientation(first_from, first_to, second_to),
    )
}
