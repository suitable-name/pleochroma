//! The plane geometry of the printed views' leader placement: the stone's convex hull and the
//! index wheel's ring of ticks. The text boxes and segment crossings live in
//! [`crate::diagram2d::geometry`], shared with the raster diagram's label placement.

use super::{VectorLabel, pieces::Piece};
use crate::diagram2d::geometry::{TextBox, orientation};

impl TextBox {
    /// The box of `label`: the box its measured run needs, centred on the label's point.
    pub(super) fn of_label(label: &VectorLabel) -> Self {
        Self {
            centre: (label.x, label.y),
            half: (label.box_width / 2.0, label.box_height / 2.0),
        }
    }
}

/// `a . b`.
pub(super) fn dot(a: (f32, f32), b: (f32, f32)) -> f32 {
    a.0.mul_add(b.0, a.1 * b.1)
}

/// The distance from `point` to the segment `from`-`to`.
pub(super) fn distance_to_segment(point: (f32, f32), from: (f32, f32), to: (f32, f32)) -> f32 {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let length_squared = dx.mul_add(dx, dy * dy);
    if length_squared <= 0.0 {
        return (point.0 - from.0).hypot(point.1 - from.1);
    }
    let along =
        ((point.0 - from.0).mul_add(dx, (point.1 - from.1) * dy) / length_squared).clamp(0.0, 1.0);
    let nearest = (dx.mul_add(along, from.0), dy.mul_add(along, from.1));
    (point.0 - nearest.0).hypot(point.1 - nearest.1)
}

/// The convex hull of `points` (sorted by `x`, then `y`, without repeats), counter-clockwise in
/// the drawing's own axes (Andrew's monotone chain); fewer than three corners when the points
/// are collinear.
fn convex_ring(points: &[(f32, f32)]) -> Vec<(f32, f32)> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut lower: Vec<(f32, f32)> = Vec::with_capacity(points.len());
    for &point in points {
        while lower.len() >= 2
            && orientation(lower[lower.len() - 2], lower[lower.len() - 1], point) <= 0.0
        {
            lower.pop();
        }
        lower.push(point);
    }
    let mut upper: Vec<(f32, f32)> = Vec::with_capacity(points.len());
    for &point in points.iter().rev() {
        while upper.len() >= 2
            && orientation(upper[upper.len() - 2], upper[upper.len() - 1], point) <= 0.0
        {
            upper.pop();
        }
        upper.push(point);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// One edge of a [`Hull`].
struct HullEdge {
    /// The edge's outward unit normal.
    normal: (f32, f32),
    /// The hull's largest projection onto `normal`: the edge's own line.
    high: f32,
    /// The hull's smallest projection onto `normal`.
    low: f32,
}

/// The convex hull of a view's drawn pieces: the stone's silhouette (a hull around it, for a
/// concave stone), which a leader label keeps clear of.
pub(super) struct Hull {
    /// Every edge, counter-clockwise in the drawing's own axes; none when the corners are
    /// collinear.
    edges: Vec<HullEdge>,
    /// The lowest and the highest corner coordinate on each axis; `None` without any corner.
    bounds: Option<((f32, f32), (f32, f32))>,
}

impl Hull {
    /// The hull of every corner of `pieces`.
    pub(super) fn of(pieces: &[Piece]) -> Self {
        let mut points: Vec<(f32, f32)> = pieces
            .iter()
            .flat_map(|piece| piece.points.iter().copied())
            .filter(|point| point.0.is_finite() && point.1.is_finite())
            .collect();
        points.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        points.dedup();
        let bounds = points.first().map(|&first| {
            points.iter().fold((first, first), |(low, high), &point| {
                (
                    (low.0.min(point.0), low.1.min(point.1)),
                    (high.0.max(point.0), high.1.max(point.1)),
                )
            })
        });
        let ring = convex_ring(&points);
        let mut edges = Vec::with_capacity(ring.len());
        if ring.len() >= 3 {
            for (index, &from) in ring.iter().enumerate() {
                let to = ring[(index + 1) % ring.len()];
                let length = (to.0 - from.0).hypot(to.1 - from.1);
                if length <= 0.0 {
                    continue;
                }
                let normal = ((to.1 - from.1) / length, (from.0 - to.0) / length);
                let low = ring
                    .iter()
                    .map(|&point| dot(normal, point))
                    .fold(f32::INFINITY, f32::min);
                edges.push(HullEdge {
                    normal,
                    high: dot(normal, from),
                    low,
                });
            }
        }
        Self { edges, bounds }
    }

    /// Whether `area` keeps at least `gap` from the hull: some axis separates them, either axis
    /// of the box or an edge's normal.
    pub(super) fn clear_of(&self, area: TextBox, gap: f32) -> bool {
        let Some((low, high)) = self.bounds else {
            return true;
        };
        let (left, right) = area.x_range();
        let (top, bottom) = area.y_range();
        if left >= high.0 + gap
            || right <= low.0 - gap
            || top >= high.1 + gap
            || bottom <= low.1 - gap
        {
            return true;
        }
        self.edges.iter().any(|edge| {
            let middle = dot(edge.normal, area.centre);
            let reach = area
                .half
                .0
                .mul_add(edge.normal.0.abs(), area.half.1 * edge.normal.1.abs());
            middle - reach >= edge.high + gap || middle + reach <= edge.low - gap
        })
    }

    /// How far a ray from `from` along the unit `direction` runs before it leaves the hull; `0`
    /// from outside it or without edges.
    pub(super) fn exit_distance(&self, from: (f32, f32), direction: (f32, f32)) -> f32 {
        let mut exit = f32::INFINITY;
        for edge in &self.edges {
            let along = dot(edge.normal, direction);
            if along > 1e-6 {
                exit = exit.min((edge.high - dot(edge.normal, from)) / along);
            }
        }
        if exit.is_finite() { exit.max(0.0) } else { 0.0 }
    }
}

/// The index wheel's ticks: a ring around the view's centre.
#[derive(Debug, Clone, Copy)]
pub(super) struct TickRing {
    /// Where the ticks start, in drawing units from the centre.
    pub(super) inner: f32,
    /// Where the long ticks end.
    pub(super) outer: f32,
}

impl TickRing {
    /// Whether `area` keeps `gap` from the ticks around `centre`: wholly inside the ring or
    /// wholly outside it.
    pub(super) fn clear_of(self, area: TextBox, centre: (f32, f32), gap: f32) -> bool {
        area.farthest_distance(centre) <= self.inner - gap
            || area.nearest_distance(centre) >= self.outer + gap
    }
}
