//! Where things are on screen: rectangles and the track of a slider.

/// An element's rectangle in the logical coordinates of its window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl Rect {
    /// The middle of the rectangle.
    #[must_use]
    pub const fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// Whether `point` lies in the rectangle, its edges included.
    #[must_use]
    pub const fn contains(&self, point: (f32, f32)) -> bool {
        point.0 >= self.x
            && point.0 <= self.x + self.w
            && point.1 >= self.y
            && point.1 <= self.y + self.h
    }

    /// Whether `inner` lies in the rectangle, give or take a pixel of rounding.
    #[must_use]
    pub const fn covers(&self, inner: &Self) -> bool {
        inner.x >= self.x - 1.0
            && inner.y >= self.y - 1.0
            && inner.x + inner.w <= self.x + self.w + 1.0
            && inner.y + inner.h <= self.y + self.h + 1.0
    }

    /// The rectangle with `pad` more on every side.
    #[must_use]
    pub const fn grown(&self, pad: f32) -> Self {
        Self {
            x: self.x - pad,
            y: self.y - pad,
            w: self.w + pad + pad,
            h: self.h + pad + pad,
        }
    }
}

/// A slider on screen: its whole bar and its thumb.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    bar: Rect,
    thumb: Rect,
}

impl Track {
    /// The track of `bar` with the first of `thumbs` whose middle lies in it; `None` without one,
    /// and for a bar that is not wider than its thumb.
    #[must_use]
    pub fn new(bar: Rect, thumbs: &[Rect]) -> Option<Self> {
        let thumb = thumbs
            .iter()
            .copied()
            .find(|thumb| bar.contains(thumb.center()))?;
        (bar.w > thumb.w).then_some(Self { bar, thumb })
    }

    /// Where the thumb is grabbed: its middle.
    #[must_use]
    pub const fn grip(&self) -> (f32, f32) {
        self.thumb.center()
    }

    /// Where the thumb's middle is at `fraction` of its travel, held to 0..=1.
    #[must_use]
    pub fn at(&self, fraction: f32) -> (f32, f32) {
        let travel = self.bar.w - self.thumb.w;
        let x = travel.mul_add(fraction.clamp(0.0, 1.0), self.bar.x + self.thumb.w / 2.0);
        (x, self.grip().1)
    }

    /// The grip moved by `share` of the bar's width, held to the bar.
    #[must_use]
    pub fn moved_by(&self, share: f32) -> (f32, f32) {
        let (from, y) = self.grip();
        let x = self
            .bar
            .w
            .mul_add(share, from)
            .clamp(self.bar.x, self.bar.x + self.bar.w);
        (x, y)
    }
}

#[cfg(test)]
mod tests {
    use super::{Rect, Track};

    const BAR: Rect = Rect {
        x: 100.0,
        y: 50.0,
        w: 220.0,
        h: 20.0,
    };
    const THUMB: Rect = Rect {
        x: 200.0,
        y: 50.0,
        w: 20.0,
        h: 20.0,
    };

    #[test]
    fn a_point_on_the_edge_is_inside() {
        let rect = Rect {
            x: 10.0,
            y: 20.0,
            w: 30.0,
            h: 40.0,
        };
        for point in [
            (10.0, 20.0),
            (40.0, 20.0),
            (10.0, 60.0),
            (40.0, 60.0),
            (25.0, 40.0),
        ] {
            assert!(rect.contains(point), "{point:?}");
        }
        for point in [(9.0, 40.0), (41.0, 40.0), (25.0, 19.0), (25.0, 61.0)] {
            assert!(!rect.contains(point), "{point:?}");
        }
        assert_eq!(rect.center(), (25.0, 40.0));
    }

    #[test]
    fn a_pixel_of_rounding_does_not_uncover_a_control() {
        const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
            Rect { x, y, w, h }
        }
        let outer = rect(10.0, 10.0, 100.0, 50.0);
        for inner in [outer, rect(9.0, 9.0, 102.0, 52.0)] {
            assert!(outer.covers(&inner), "{inner:?}");
        }
        for inner in [
            rect(8.5, 10.0, 10.0, 10.0),
            rect(10.0, 8.5, 10.0, 10.0),
            rect(10.0, 10.0, 101.5, 10.0),
            rect(10.0, 10.0, 10.0, 51.5),
        ] {
            assert!(!outer.covers(&inner), "{inner:?}");
        }
        assert_eq!(outer.grown(4.0), rect(6.0, 6.0, 108.0, 58.0));
    }

    #[test]
    fn the_thumb_travels_between_the_ends_of_the_bar() {
        let track = Track::new(BAR, &[THUMB]).expect("a thumb in the bar");
        assert_eq!(track.grip(), (210.0, 60.0));
        for (fraction, x) in [
            (0.0, 110.0),
            (0.5, 210.0),
            (1.0, 310.0),
            (-0.5, 110.0),
            (1.5, 310.0),
        ] {
            assert_eq!(track.at(fraction), (x, 60.0), "{fraction}");
        }
        for (share, x) in [(0.25, 265.0), (0.9, 320.0), (-0.9, 100.0)] {
            assert_eq!(track.moved_by(share), (x, 60.0), "{share}");
        }
    }

    #[test]
    fn a_track_needs_a_thumb_of_its_own_and_room() {
        let other = Rect { y: 200.0, ..THUMB };
        assert_eq!(Track::new(BAR, &[]), None);
        assert_eq!(Track::new(BAR, &[other]), None);
        assert_eq!(
            Track::new(BAR, &[other, THUMB]).map(|track| track.grip()),
            Some((210.0, 60.0))
        );
        let narrow = Rect { w: 20.0, ..BAR };
        let filling = Rect { x: 100.0, ..THUMB };
        assert_eq!(Track::new(narrow, &[filling]), None);
    }
}
