//! The rectangle of the picture and video programs, and the arithmetic of scrolling and
//! cropping a scroll area.

/// A rectangle in logical pixels: the left and top corner, the width and the height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    /// The left edge.
    pub x: f32,
    /// The top edge.
    pub y: f32,
    /// The width.
    pub w: f32,
    /// The height.
    pub h: f32,
}

impl Rect {
    /// Whether the point `at` lies in it; the left and top edge count, the right and bottom edge
    /// do not.
    #[must_use]
    pub fn contains(self, at: (f32, f32)) -> bool {
        at.0 >= self.x && at.0 < self.x + self.w && at.1 >= self.y && at.1 < self.y + self.h
    }

    /// Whether the two share an area; rectangles that only touch do not.
    #[must_use]
    pub fn overlaps(self, other: Self) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }

    /// The right edge.
    #[must_use]
    pub const fn right(self) -> f32 {
        self.x + self.w
    }

    /// The bottom edge.
    #[must_use]
    pub const fn bottom(self) -> f32 {
        self.y + self.h
    }

    /// The center.
    #[must_use]
    pub const fn center(self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// The smallest rectangle holding both.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self {
            x,
            y,
            w: self.right().max(other.right()) - x,
            h: self.bottom().max(other.bottom()) - y,
        }
    }

    /// The part both rectangles cover; `None` when they do not meet.
    #[must_use]
    pub fn common(self, other: Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let w = self.right().min(other.right()) - x;
        let h = self.bottom().min(other.bottom()) - y;
        (w > 0.0 && h > 0.0).then_some(Self { x, y, w, h })
    }

    /// `margin` more on every side.
    #[must_use]
    pub const fn grow(self, margin: f32) -> Self {
        Self {
            x: self.x - margin,
            y: self.y - margin,
            w: 2.0f32.mul_add(margin, self.w),
            h: 2.0f32.mul_add(margin, self.h),
        }
    }

    /// Whether `other` lies inside this rectangle (1 pixel of slack).
    #[must_use]
    pub const fn holds(self, other: Self) -> bool {
        other.x >= self.x - 1.0
            && other.y >= self.y - 1.0
            && other.right() <= self.right() + 1.0
            && other.bottom() <= self.bottom() + 1.0
    }
}

/// How far to scroll so that `top` stands `room` below the top of the area; `None` when it does
/// already (1 px of slack). A positive number scrolls down, a negative one up.
#[must_use]
pub fn scroll_need(top: f32, area_top: f32, room: f32) -> Option<f32> {
    let need = top - area_top - room;
    (need.abs() > 1.0).then_some(need)
}

/// What to do next to bring an element to the top of its scroll area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn {
    /// Turn the wheel by this many pixels, positive towards the end.
    Wheel(f32),
    /// Nothing more moves the element.
    Stop,
}

/// Which pane gets the next wheel gesture to reveal a group in a nested scroll area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NestedTurn {
    /// Scroll the outer pane this many pixels down.
    Outer(f32),
    /// Scroll the inner pane over its visible part.
    Inner {
        /// How many pixels to scroll down.
        down: f32,
        /// The inner pane's visible area.
        visible: Rect,
    },
    /// The group is whole within both panes.
    Shown,
}

/// Scroll only far enough to reveal the group. The inner pane can be taller than the outer
/// viewport, so only a visible band tall enough for the group is needed.
///
/// # Errors
///
/// The group cannot fit vertically in both panes, or it is clipped sideways.
pub fn next_nested_turn(outer: Rect, inner: Rect, group: Rect) -> Result<NestedTurn, &'static str> {
    if group.h <= 0.0 || group.w <= 0.0 || group.h > outer.h || group.h > inner.h {
        return Err("the figures cannot fit in both scroll areas");
    }
    if group.x < outer.x.max(inner.x) - 1.0
        || group.right() > outer.right().min(inner.right()) + 1.0
    {
        return Err("the figures are clipped sideways");
    }

    if let Some(visible) = outer.common(inner)
        && visible.h >= group.h
    {
        if visible.holds(group) {
            return Ok(NestedTurn::Shown);
        }
        let down = if group.y < visible.y {
            group.y - visible.y
        } else {
            group.bottom() - visible.bottom()
        };
        return Ok(NestedTurn::Inner { down, visible });
    }

    Ok(NestedTurn::Outer(expose_nested_band(outer, inner, group.h)))
}

fn expose_nested_band(outer: Rect, inner: Rect, height: f32) -> f32 {
    if inner.y > outer.y {
        inner.y - (outer.bottom() - height)
    } else {
        inner.bottom() - (outer.y + height)
    }
}

/// The next wheel gesture before all parts of a nested group can be read from the window.
///
/// A named caption, when visible, anchors the search. The minimum height only directs the
/// wheel. It cannot certify that any part of the group is present.
///
/// # Errors
///
/// The group cannot fit vertically in both panes, or its caption is already in place while
/// parts of the group are still missing.
pub fn next_nested_discovery_turn(
    outer: Rect,
    inner: Rect,
    caption: Option<Rect>,
    minimum_height: f32,
    forward: bool,
) -> Result<NestedTurn, &'static str> {
    let band_height = caption.map_or(minimum_height, |title| minimum_height.max(title.h));
    if band_height <= 0.0 || band_height > outer.h || band_height > inner.h {
        return Err("the figures cannot fit in both scroll areas");
    }

    let Some(visible) = outer.common(inner).filter(|clip| clip.h >= band_height) else {
        return Ok(NestedTurn::Outer(expose_nested_band(outer, inner, band_height)));
    };
    let down = match caption {
        None => visible.h * if forward { 0.5 } else { -0.5 },
        Some(title) if title.y < visible.y => title.y - visible.y,
        Some(title) if title.y + band_height > visible.bottom() => {
            title.y + band_height - visible.bottom()
        }
        Some(_) => return Err("the tilt caption is in view but its three rows are not"),
    };
    Ok(NestedTurn::Inner { down, visible })
}

/// After the inner pane reaches its limit, move the outer pane if its clip alone hides the group.
#[must_use]
pub fn outer_turn_at_inner_limit(outer: Rect, inner: Rect, group: Rect) -> Option<f32> {
    if !inner.holds(group) || outer.holds(group) {
        return None;
    }
    if group.y < outer.y - 1.0 {
        Some(group.y - outer.y)
    } else if group.bottom() > outer.bottom() + 1.0 {
        Some(group.bottom() - outer.bottom())
    } else {
        None
    }
}

/// The next turn of the wheel that brings an element to the top of `area`: `seen` is the element
/// (`None`: not in the tree), `last_top` its top before the last turn.
#[must_use]
pub fn next_turn(area: Rect, seen: Option<Rect>, last_top: Option<f32>, room: f32) -> Turn {
    let Some(element) = seen else {
        return Turn::Wheel(0.8 * area.h);
    };
    let Some(need) = scroll_need(element.y, area.y, room) else {
        return Turn::Stop;
    };
    if last_top.is_some_and(|top| (top - element.y).abs() < 1.0) {
        Turn::Stop
    } else {
        Turn::Wheel(need)
    }
}

/// The element when it shows whole in `area`, or fills it from its top on.
///
/// Only the height counts, with 1 px of slack. An element higher than the area is in place when
/// its top stands at most `room` below the top of the area.
///
/// # Errors
///
/// `{what} does not come into view`.
pub fn in_place(what: &str, seen: Option<Rect>, area: Rect, room: f32) -> Result<Rect, String> {
    seen.filter(|element| {
        let below_the_top = element.y >= area.y - 1.0;
        let whole = element.bottom() <= area.bottom() + 1.0;
        let filling = element.y <= area.y + room + 1.0;
        below_the_top && (whole || filling)
    })
    .ok_or_else(|| format!("{what} does not come into view"))
}

/// What shows of a panel in its scroll area.
///
/// # Errors
///
/// `{what} shows {n} px of its height, less than {least}`.
pub fn shown_part(what: &str, panel: Rect, area: Rect, least: f32) -> Result<Rect, String> {
    let shown = panel.common(area);
    let height = shown.map_or(0.0, |part| part.h);
    shown.filter(|part| part.h >= least).ok_or_else(|| {
        format!("{what} shows {height:.0} px of its height, less than {least:.0}")
    })
}
