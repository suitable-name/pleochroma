//! The measured geometry of the Inspector's scrolling form: its visible viewport, the scroll
//! bars at its edges and the area between them where a click is safe.

use crate::{
    support::WindowView,
    targets::{self, Spot},
};

/// How far a scroll bar may stand from the viewport edge and still count as its edge bar.
const EDGE_TOLERANCE: f32 = 18.0;
/// The room an overlaid vertical scroll bar takes at the right edge when no bar was found.
const OVERLAY_BAR_WIDTH: f32 = 14.0;

/// One measurement of the form, taken from the current accessibility tree.
pub(super) struct FormGeometry {
    /// The form's scroll area, clipped to the editor dock.
    pub(super) viewport: Spot,
    /// Every scroll bar element inside the form.
    bars: Vec<Spot>,
    /// The indices (into `bars`) of the bars that sit at the viewport's edges.
    boundary: Vec<usize>,
    /// The safe click area: left, right, top and bottom edge.
    left: f32,
    right: f32,
    pub(super) top: f32,
    pub(super) bottom: f32,
}

impl FormGeometry {
    /// Measures the form of the Inspector in `view`.
    ///
    /// # Errors
    ///
    /// The Inspector, its scroll area or the dock is missing, or the form lies outside the dock.
    pub(super) fn measure(view: &WindowView) -> Result<Self, String> {
        let inspector = view
            .root
            .query_descendants()
            .match_inherits("EditorInspector")
            .find_first()
            .ok_or("Inspector disappeared while revealing its form")?;
        let scroll = inspector
            .query_descendants()
            .match_inherits("ScrollView")
            .find_first()
            .ok_or("Inspector form ScrollView disappeared")?;
        let dock = targets::run(view, &targets::Query::Id("EditorView::dock_scroll"))
            .ok_or("editor dock scroll area is missing")?;
        let viewport = Spot::of(&scroll)
            .clipped_to(&dock, view.size)
            .ok_or("inspector form is outside the editor dock")?;
        let bars: Vec<Spot> = scroll
            .query_descendants()
            .match_inherits("ScrollBar")
            .find_all()
            .into_iter()
            .map(|element| Spot::of(&element))
            .filter(|bar| bar.w >= 2.0 && bar.h >= 2.0)
            .collect();
        let boundary: Vec<usize> = bars
            .iter()
            .enumerate()
            .filter(|(_, bar)| is_edge_bar(bar, &viewport))
            .map(|(index, _)| index)
            .collect();
        let mut geometry = Self {
            left: viewport.x,
            right: viewport.x + viewport.w,
            top: viewport.y,
            bottom: viewport.y + viewport.h,
            viewport,
            bars,
            boundary,
        };
        geometry.narrow_to_the_edge_bars();
        Ok(geometry)
    }

    /// Moves each safe edge inside the edge bars that overlay it.
    fn narrow_to_the_edge_bars(&mut self) {
        for &index in &self.boundary {
            let bar = &self.bars[index];
            let upright = bar.h > bar.w;
            let in_width = bar.x < self.right && bar.x + bar.w > self.viewport.x;
            let in_height = bar.y < self.bottom && bar.y + bar.h > self.viewport.y;
            if upright && in_width {
                if bar.center().0 >= self.viewport.center().0 {
                    self.right = self.right.min(bar.x);
                } else {
                    self.left = self.left.max(bar.x + bar.w);
                }
            } else if !upright && in_height {
                if bar.center().1 >= self.viewport.center().1 {
                    self.bottom = self.bottom.min(bar.y);
                } else {
                    self.top = self.top.max(bar.y + bar.h);
                }
            }
        }
        // Fluent 1.18.1 overlays 14 px ScrollBars. The form only scrolls vertically, so a
        // bottom reserve would make the last control unreachable at the scroll end; keep
        // the right reserve only when no vertical bar element was found.
        let has_vertical_bar = self.bars.iter().any(|bar| bar.h > bar.w);
        if !has_vertical_bar && self.right == self.viewport.x + self.viewport.w {
            self.right -= OVERLAY_BAR_WIDTH;
        }
    }

    /// Whether the center of `spot` can be clicked: inside the safe area and on no scroll bar.
    pub(super) fn safe_click(&self, spot: &Spot) -> bool {
        let (x, y) = spot.center();
        x > self.left
            && x < self.right
            && y > self.top
            && y < self.bottom
            && !self
                .bars
                .iter()
                .any(|bar| x >= bar.x && x <= bar.x + bar.w && y >= bar.y && y <= bar.y + bar.h)
    }

    /// Whether the horizontal center of `spot` is clear of the edge bars.
    pub(super) fn horizontal_center_is_safe(&self, spot: &Spot) -> bool {
        let (x, y) = spot.center();
        x > self.left
            && x < self.right
            && !self
                .boundary
                .iter()
                .map(|&index| &self.bars[index])
                .any(|bar| {
                    bar.h > bar.w
                        && x >= bar.x
                        && x <= bar.x + bar.w
                        && y >= bar.y
                        && y <= bar.y + bar.h
                })
    }
}

/// Whether `bar` is a scroll bar at an edge of `viewport` (a tall one at the left or right edge,
/// a wide one at the top or bottom edge) that spans most of it.
fn is_edge_bar(bar: &Spot, viewport: &Spot) -> bool {
    if bar.h > bar.w {
        let right_edge = (bar.x + bar.w - (viewport.x + viewport.w)).abs() <= EDGE_TOLERANCE;
        let left_edge = (bar.x - viewport.x).abs() <= EDGE_TOLERANCE;
        bar.h >= viewport.h * 0.65
            && bar.y < viewport.y + viewport.h
            && bar.y + bar.h > viewport.y
            && (right_edge || left_edge)
    } else {
        let bottom_edge = (bar.y + bar.h - (viewport.y + viewport.h)).abs() <= EDGE_TOLERANCE;
        let top_edge = (bar.y - viewport.y).abs() <= EDGE_TOLERANCE;
        bar.w >= viewport.w * 0.65
            && bar.x < viewport.x + viewport.w
            && bar.x + bar.w > viewport.x
            && (bottom_edge || top_edge)
    }
}
