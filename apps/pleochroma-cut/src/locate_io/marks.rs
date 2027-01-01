//! What the user marked on the photos of an inclusion: a point, a line or a polygon in each
//! view, and the stone's outline in each view.
//!
//! Every point is stored as fractions of the picture's width and height (0 to 1, `u` right,
//! `v` down), so it does not depend on the size the photo was loaded at. It becomes a pixel of
//! the camera's image size where the core's types are made. The set is plain data, so a
//! located inclusion can keep a copy and be solved again after the rig was calibrated anew.

use pleochroma_cut_core::rough_plan::locate::{Mark, OutlineView, ViewPolyline, ViewPose};

use super::overlay::to_pixel;

/// The fewest vertices of a marked line.
const MIN_LINE_VERTICES: usize = 2;

/// The fewest vertices of a marked polygon, and of an outline.
const MIN_POLYGON_VERTICES: usize = 3;

/// What kind of inclusion is marked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkKind {
    /// A compact inclusion: one click per view.
    Point,
    /// A feather or a silk bundle seen edge-on: a polyline, the same vertices in every view.
    Line,
    /// A planar inclusion: a closed polygon, the same vertices in every view.
    Polygon,
}

impl MarkKind {
    /// Whether the last vertex joins the first.
    #[must_use]
    pub const fn closed(self) -> bool {
        matches!(self, Self::Polygon)
    }

    /// The fewest vertices a view needs.
    #[must_use]
    pub const fn min_vertices(self) -> usize {
        match self {
            Self::Point => 1,
            Self::Line => MIN_LINE_VERTICES,
            Self::Polygon => MIN_POLYGON_VERTICES,
        }
    }

    /// The word for the kind in messages.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Point => "point",
            Self::Line => "line",
            Self::Polygon => "polygon",
        }
    }
}

/// What a click, Undo or Clear on the photo works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkLayer {
    /// The marks of the inclusion, of the set's kind.
    Inclusion,
    /// The stone's outline.
    Outline,
}

/// The pill above the photo: what a click does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickMode {
    /// Marks the inclusion, as the given kind.
    Mark(MarkKind),
    /// Adds a vertex to the stone's outline.
    Outline,
}

impl ClickMode {
    /// The mode of pill `index`: 0 point, 1 line, 2 polygon, 3 outline.
    #[must_use]
    pub const fn from_index(index: i32) -> Self {
        match index {
            1 => Self::Mark(MarkKind::Line),
            2 => Self::Mark(MarkKind::Polygon),
            3 => Self::Outline,
            _ => Self::Mark(MarkKind::Point),
        }
    }

    /// The number of the pill, the inverse of [`Self::from_index`].
    #[must_use]
    pub const fn index(self) -> i32 {
        match self {
            Self::Mark(MarkKind::Point) => 0,
            Self::Mark(MarkKind::Line) => 1,
            Self::Mark(MarkKind::Polygon) => 2,
            Self::Outline => 3,
        }
    }

    /// What a click of this pill works on.
    #[must_use]
    pub const fn layer(self) -> MarkLayer {
        match self {
            Self::Mark(_) => MarkLayer::Inclusion,
            Self::Outline => MarkLayer::Outline,
        }
    }
}

/// The marks of one view.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ViewMarks {
    /// The clicked point of a point inclusion.
    pub point: Option<[f64; 2]>,
    /// The vertices of a line or polygon, in order.
    pub path: Vec<[f64; 2]>,
    /// The vertices of the stone's outline (a closed polygon), in order.
    pub outline: Vec<[f64; 2]>,
}

/// The marks of every view.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkSet {
    /// What is being marked.
    kind: MarkKind,
    /// One entry per view of the rig.
    pub views: Vec<ViewMarks>,
}

impl MarkSet {
    /// An empty set for a rig of `views` views.
    #[must_use]
    pub fn new(views: usize) -> Self {
        Self {
            kind: MarkKind::Point,
            views: vec![ViewMarks::default(); views],
        }
    }

    /// The kind of inclusion that is marked, drawn and solved.
    #[must_use]
    pub const fn kind(&self) -> MarkKind {
        self.kind
    }

    /// Chooses the kind of inclusion; the marks of the other kinds are kept. `false` when it was
    /// that kind already.
    pub fn set_kind(&mut self, kind: MarkKind) -> bool {
        let changed = self.kind != kind;
        self.kind = kind;
        changed
    }

    /// Makes room for `views` views (keeps the marks of the views that remain).
    pub fn resize(&mut self, views: usize) {
        self.views.resize(views, ViewMarks::default());
    }

    /// Applies a click at `at` (fractions of the picture) in `view` on `layer`.
    pub fn click(&mut self, view: usize, layer: MarkLayer, at: [f64; 2]) {
        let kind = self.kind;
        let Some(marks) = self.views.get_mut(view) else {
            return;
        };
        match layer {
            MarkLayer::Inclusion if kind == MarkKind::Point => marks.point = Some(at),
            MarkLayer::Inclusion => marks.path.push(at),
            MarkLayer::Outline => marks.outline.push(at),
        }
    }

    /// Takes back the last click of `layer` in `view`.
    pub fn undo(&mut self, view: usize, layer: MarkLayer) {
        let kind = self.kind;
        let Some(marks) = self.views.get_mut(view) else {
            return;
        };
        match layer {
            MarkLayer::Inclusion if kind == MarkKind::Point => marks.point = None,
            MarkLayer::Inclusion => {
                marks.path.pop();
            }
            MarkLayer::Outline => {
                marks.outline.pop();
            }
        }
    }

    /// Removes everything `layer` holds in `view`.
    pub fn clear(&mut self, view: usize, layer: MarkLayer) {
        let kind = self.kind;
        let Some(marks) = self.views.get_mut(view) else {
            return;
        };
        match layer {
            MarkLayer::Inclusion if kind == MarkKind::Point => marks.point = None,
            MarkLayer::Inclusion => marks.path.clear(),
            MarkLayer::Outline => marks.outline.clear(),
        }
    }

    /// The point marks, one per marked view of the rig, in pixels of that view's image size
    /// (empty unless the kind is a point).
    #[must_use]
    pub fn point_marks(&self, views: &[ViewPose]) -> Vec<Mark> {
        if self.kind != MarkKind::Point {
            return Vec::new();
        }
        self.views
            .iter()
            .enumerate()
            .filter_map(|(view, marks)| {
                let size = views.get(view)?.image_size;
                marks.point.map(|at| Mark {
                    view,
                    pixel: to_pixel(at, size),
                })
            })
            .collect()
    }

    /// The paths that are long enough to count, with their view (none for a point).
    fn long_paths(&self) -> impl Iterator<Item = (usize, &[[f64; 2]])> {
        let line = self.kind != MarkKind::Point;
        let least = self.kind.min_vertices();
        self.views
            .iter()
            .enumerate()
            .filter(move |(_, marks)| line && marks.path.len() >= least)
            .map(|(view, marks)| (view, marks.path.as_slice()))
    }

    /// The lines or polygons, one per view of the rig that has enough vertices, in pixels of
    /// that view's image size (empty for a point).
    #[must_use]
    pub fn polylines(&self, views: &[ViewPose]) -> Vec<ViewPolyline> {
        self.long_paths()
            .filter_map(|(view, path)| {
                let size = views.get(view)?.image_size;
                Some(ViewPolyline {
                    view,
                    pixels: path.iter().map(|at| to_pixel(*at, size)).collect(),
                })
            })
            .collect()
    }

    /// The outlines, one per view of the rig that has enough vertices, in pixels of that
    /// view's image size.
    #[must_use]
    pub fn outlines(&self, views: &[ViewPose]) -> Vec<OutlineView> {
        self.views
            .iter()
            .enumerate()
            .filter(|(_, marks)| marks.outline.len() >= MIN_POLYGON_VERTICES)
            .filter_map(|(view, marks)| {
                let size = views.get(view)?.image_size;
                Some(OutlineView {
                    view,
                    outline: marks.outline.iter().map(|at| to_pixel(*at, size)).collect(),
                })
            })
            .collect()
    }

    /// How many views carry a mark of the current kind.
    #[must_use]
    pub fn marked_views(&self) -> usize {
        match self.kind {
            MarkKind::Point => self.views.iter().filter(|v| v.point.is_some()).count(),
            _ => self.long_paths().count(),
        }
    }

    /// What is marked in `view`, for its slot in the window's list ("outline 6, mark").
    #[must_use]
    pub fn summary(&self, view: usize) -> String {
        let Some(marks) = self.views.get(view) else {
            return String::new();
        };
        let mut parts = Vec::new();
        if !marks.outline.is_empty() {
            parts.push(format!("outline {}", marks.outline.len()));
        }
        let point = self.kind == MarkKind::Point;
        if point && marks.point.is_some() {
            parts.push("mark".to_owned());
        }
        if !point && !marks.path.is_empty() {
            parts.push(format!("vertices {}", marks.path.len()));
        }
        parts.join(", ")
    }

    /// A message when the marked lines or polygons do not have the same number of vertices in
    /// every view (the core pairs vertex `k` of every view). `names` are the views' names.
    #[must_use]
    pub fn vertex_count_problem(&self, names: &[String]) -> Option<String> {
        if self.kind == MarkKind::Point {
            return None;
        }
        let mut lines = self.long_paths();
        let (first, path) = lines.next()?;
        let count = path.len();
        let (odd, other) = lines.find(|(_, line)| line.len() != count)?;
        let name = |view: usize| names.get(view).map_or("a view", String::as_str);
        Some(format!(
            "Every view needs the same {} vertices in the same order: {} has {}, {} has {}.",
            self.kind.word(),
            name(first),
            count,
            name(odd),
            other.len()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::rough_plan::locate::{Projection, RigProfile};

    fn set() -> MarkSet {
        MarkSet::new(4)
    }

    /// The views of a rig: view 0 has 4000 x 3000 px, view 1 half of it.
    fn views() -> Vec<ViewPose> {
        let mut views = RigProfile::side_layout(
            150.0,
            30.0,
            Projection::Pinhole { focal_px: 4000.0 },
            [4000, 3000],
        );
        views[1].image_size = [2000, 1500];
        views
    }

    #[test]
    fn marks_become_pixels_of_the_camera_of_their_view() {
        let views = views();
        let mut marks = MarkSet::new(10);
        for view in [0, 1, 9] {
            marks.click(view, MarkLayer::Inclusion, [0.25, 0.5]);
            for _ in 0..3 {
                marks.click(view, MarkLayer::Outline, [0.25, 0.5]);
            }
        }
        let points = marks.point_marks(&views);
        assert_eq!(points.len(), 2, "the rig has no view 9");
        assert_eq!(points[0].pixel, [1000.0, 1500.0]);
        assert_eq!(points[1].pixel, [500.0, 750.0]);
        let outlines = marks.outlines(&views);
        assert_eq!(outlines.len(), 2);
        assert_eq!(outlines[0].outline, [[1000.0, 1500.0]; 3]);
        assert_eq!(outlines[1].outline, [[500.0, 750.0]; 3]);
        assert_eq!(marks.marked_views(), 3, "counting needs no views");
        assert_eq!(marks.polylines(&views), [] as [ViewPolyline; 0], "a point");

        marks.set_kind(MarkKind::Line);
        for view in [0, 1, 9] {
            marks.click(view, MarkLayer::Inclusion, [0.25, 0.5]);
            marks.click(view, MarkLayer::Inclusion, [0.75, 0.5]);
        }
        let lines = marks.polylines(&views);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].pixels, [[1000.0, 1500.0], [3000.0, 1500.0]]);
        assert_eq!(lines[1].pixels, [[500.0, 750.0], [1500.0, 750.0]]);
        assert_eq!(marks.marked_views(), 3);
        assert_eq!(marks.vertex_count_problem(&[]), None);
    }

    #[test]
    fn the_pills_map_to_the_modes_and_back() {
        let rows = [
            (0, ClickMode::Mark(MarkKind::Point), MarkLayer::Inclusion),
            (1, ClickMode::Mark(MarkKind::Line), MarkLayer::Inclusion),
            (2, ClickMode::Mark(MarkKind::Polygon), MarkLayer::Inclusion),
            (3, ClickMode::Outline, MarkLayer::Outline),
        ];
        for (index, mode, layer) in rows {
            assert_eq!(ClickMode::from_index(index), mode);
            assert_eq!(mode.index(), index);
            assert_eq!(mode.layer(), layer);
        }
        assert_eq!(ClickMode::from_index(-1), ClickMode::Mark(MarkKind::Point));
    }

    #[test]
    fn a_click_never_changes_the_kind() {
        let mut marks = set();
        assert!(!marks.set_kind(MarkKind::Point));
        assert!(marks.set_kind(MarkKind::Polygon));
        marks.click(0, MarkLayer::Inclusion, [1.0, 1.0]);
        marks.click(0, MarkLayer::Outline, [2.0, 2.0]);
        assert_eq!(marks.kind(), MarkKind::Polygon);
        assert_eq!(marks.views[0].path.len(), 1);
        assert_eq!(marks.views[0].outline.len(), 1);
        assert_eq!(marks.views[0].point, None);
        marks.undo(0, MarkLayer::Inclusion);
        assert_eq!(marks.views[0].path, [] as [[f64; 2]; 0]);
        marks.clear(0, MarkLayer::Outline);
        assert_eq!(marks.views[0].outline, [] as [[f64; 2]; 0]);
        let before = marks.clone();
        marks.click(9, MarkLayer::Inclusion, [0.0, 0.0]);
        assert_eq!(marks, before);
    }

    #[test]
    fn a_point_click_replaces_the_point_of_that_view() {
        let mut marks = set();
        let point = MarkLayer::Inclusion;
        marks.click(1, point, [0.25, 0.25]);
        marks.click(1, point, [0.5, 0.5]);
        marks.click(3, point, [0.25, 0.5]);
        assert_eq!(
            marks.point_marks(&views()),
            vec![
                Mark {
                    view: 1,
                    pixel: [1000.0, 750.0]
                },
                Mark {
                    view: 3,
                    pixel: [1000.0, 1500.0]
                }
            ]
        );
        assert_eq!(marks.marked_views(), 2);
        marks.undo(1, point);
        assert_eq!(marks.marked_views(), 1);
        marks.clear(3, point);
        assert_eq!(marks.marked_views(), 0);
    }

    #[test]
    fn a_line_click_adds_a_vertex_and_a_view_needs_two_to_count() {
        let mut marks = set();
        marks.set_kind(MarkKind::Line);
        let line = MarkLayer::Inclusion;
        let views = views();
        marks.click(0, line, [0.1, 0.1]);
        assert!(marks.polylines(&views).is_empty(), "one vertex is not a line");
        marks.click(0, line, [0.2, 0.2]);
        marks.click(2, line, [0.3, 0.3]);
        marks.click(2, line, [0.4, 0.4]);
        assert_eq!(marks.polylines(&views).len(), 2);
        assert!(
            marks.point_marks(&views).is_empty(),
            "a line is not a point mark"
        );
        marks.undo(2, line);
        assert_eq!(marks.polylines(&views).len(), 1);
        marks.clear(0, line);
        assert_eq!(marks.polylines(&views).len(), 0);
    }

    #[test]
    fn a_polygon_needs_three_vertices() {
        let mut marks = set();
        marks.set_kind(MarkKind::Polygon);
        let polygon = MarkLayer::Inclusion;
        let views = views();
        for at in [[0.0, 0.0], [0.5, 0.0]] {
            marks.click(0, polygon, at);
        }
        assert_eq!(marks.polylines(&views).len(), 0);
        marks.click(0, polygon, [0.5, 0.5]);
        assert_eq!(marks.polylines(&views).len(), 1);
        assert!(marks.kind().closed());
    }

    #[test]
    fn the_outline_is_kept_apart_from_the_marks() {
        let mut marks = set();
        let views = views();
        for at in [[0.0, 0.0], [0.9, 0.0], [0.9, 0.9]] {
            marks.click(2, MarkLayer::Outline, at);
        }
        assert_eq!(marks.outlines(&views).len(), 1);
        assert_eq!(marks.outlines(&views)[0].view, 2);
        assert_eq!(marks.marked_views(), 0);
        marks.undo(2, MarkLayer::Outline);
        assert_eq!(marks.outlines(&views).len(), 0);
        marks.clear(2, MarkLayer::Outline);
        assert_eq!(marks.views[2].outline.len(), 0);
    }

    #[test]
    fn a_click_outside_the_views_is_ignored() {
        let mut marks = set();
        marks.click(9, MarkLayer::Outline, [1.0, 1.0]);
        marks.undo(9, MarkLayer::Outline);
        marks.clear(9, MarkLayer::Outline);
        assert_eq!(marks, set());
    }

    #[test]
    fn unequal_vertex_counts_are_reported_by_view_name() {
        let names: Vec<String> = ["+X upper", "-X upper", "+Y upper", "-Y upper"]
            .iter()
            .map(ToString::to_string)
            .collect();
        let mut marks = set();
        marks.set_kind(MarkKind::Line);
        let line = MarkLayer::Inclusion;
        for pixel in [[0.0, 0.0], [1.0, 1.0]] {
            marks.click(0, line, pixel);
        }
        for pixel in [[0.0, 0.0], [1.0, 1.0], [2.0, 2.0]] {
            marks.click(1, line, pixel);
        }
        let message = marks.vertex_count_problem(&names).expect("a problem");
        assert!(message.contains("+X upper has 2"), "{message}");
        assert!(message.contains("-X upper has 3"), "{message}");
        marks.undo(1, line);
        assert_eq!(marks.vertex_count_problem(&names), None);
    }

    #[test]
    fn the_summary_says_what_a_view_holds() {
        let mut marks = set();
        assert_eq!(marks.summary(0), "");
        marks.click(0, MarkLayer::Outline, [0.0, 0.0]);
        marks.click(0, MarkLayer::Inclusion, [1.0, 1.0]);
        assert_eq!(marks.summary(0), "outline 1, mark");
        marks.set_kind(MarkKind::Line);
        assert_eq!(marks.summary(0), "outline 1");
        marks.click(1, MarkLayer::Inclusion, [1.0, 1.0]);
        assert_eq!(marks.summary(1), "vertices 1");
        assert_eq!(marks.summary(9), "");
    }

    #[test]
    fn resizing_keeps_the_marks_of_the_remaining_views() {
        let mut marks = set();
        marks.click(0, MarkLayer::Inclusion, [1.0, 2.0]);
        marks.resize(8);
        assert_eq!(marks.views.len(), 8);
        marks.resize(1);
        assert_eq!(marks.point_marks(&views()).len(), 1);
    }
}
