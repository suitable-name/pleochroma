//! The drawn pieces of a printed view: the facet lines they make, and where their labels go.

use super::{
    DiagramStyle, LineWeight, VectorLine, VectorView, corner_tolerance,
    sizes::{Measure, Measurer, TextSizes},
};
use crate::{
    diagram2d::{
        NORMAL_EPS, PanelKind,
        layout::{PanelLayout, facet_normals, panel_shows_block, project_point},
        render::Turn,
    },
    raster::ring_normal,
};
use glam::DVec3;
use pleochroma::geometry::stone_metrics::SolidMesh;
use std::collections::{
    BTreeMap, BTreeSet, HashMap, btree_map::Entry as TreeEntry, hash_map::Entry,
};

/// Twice the area, in square drawing units, below which a piece is a sliver: the mean of its
/// corners stands in for its centroid.
const SLIVER_DOUBLED_AREA: f32 = 1e-3;

/// One drawn piece of a facet, projected into the view.
pub(super) struct Piece {
    /// The facet the piece belongs to.
    pub(super) facet_id: usize,
    /// The ring's corners in drawing units, in ring order.
    pub(super) points: Vec<(f32, f32)>,
    /// Parallel to `points`: segment `i -> i + 1` is a seam inside one curved facet.
    pub(super) seam: Vec<bool>,
}

/// Whether a facet with outward `normal` faces the viewer of a `kind` panel.
fn faces_viewer(kind: PanelKind, normal: DVec3) -> bool {
    let eps = f64::from(NORMAL_EPS);
    match kind {
        PanelKind::Crown => normal.y > eps,
        PanelKind::Pavilion => normal.y < -eps,
        PanelKind::Profile => normal.z > eps,
    }
}

/// Every piece of `mesh` that faces the viewer of `layout`'s view, projected, the stone seen
/// under `turn`: the points and normals are turned as they are read, so the end view makes no
/// turned copy of the mesh.
pub(super) fn facing_pieces(
    mesh: &SolidMesh,
    layout: &PanelLayout,
    style: &DiagramStyle,
    turn: Turn,
) -> Vec<Piece> {
    let facet_normal = facet_normals(mesh);
    let mut pieces = Vec::new();
    for (ring_index, (facet_id, ring)) in mesh.rings.iter().enumerate() {
        let normal = ring_normal(mesh, &facet_normal, ring_index, *facet_id);
        let Some(normal) = normal.map(|n| turn.of(n)) else {
            continue;
        };
        if !faces_viewer(layout.kind, normal) {
            continue;
        }
        if let Some(block) = style.tool_facet_block.get(*facet_id).copied().flatten()
            && !panel_shows_block(layout.kind, block)
        {
            continue;
        }
        if ring.len() < 3 {
            continue;
        }
        let flags = mesh
            .edge_visible
            .as_ref()
            .and_then(|visible| visible.get(ring_index));
        let points = ring
            .iter()
            .map(|&p| {
                let (x, y, _) = project_point(turn.of(p), layout);
                (x, y)
            })
            .collect();
        let seam = (0..ring.len())
            .map(|segment| {
                flags
                    .and_then(|flags| flags.get(segment))
                    .is_some_and(|&drawn| !drawn)
            })
            .collect();
        pieces.push(Piece {
            facet_id: *facet_id,
            points,
            seam,
        });
    }
    pieces
}

/// The projected corners of one view, merged within a tolerance: the corner id of a point is the
/// id of the first corner within `tolerance` of it on both axes.
struct Corners {
    tolerance: f32,
    points: Vec<(f32, f32)>,
    cells: HashMap<(i32, i32), Vec<usize>>,
}

impl Corners {
    fn new(tolerance: f32) -> Self {
        Self {
            tolerance: tolerance.max(1e-6),
            points: Vec::new(),
            cells: HashMap::new(),
        }
    }

    /// The grid cell (one tolerance wide) `point` falls in.
    fn cell(&self, point: (f32, f32)) -> (i32, i32) {
        (
            crate::stroke::floor_to_i32(point.0 / self.tolerance),
            crate::stroke::floor_to_i32(point.1 / self.tolerance),
        )
    }

    /// The id of the corner at `point`, a new one when no known corner is within the tolerance.
    fn id(&mut self, point: (f32, f32)) -> usize {
        let (cx, cy) = self.cell(point);
        for dx in -1..=1 {
            for dy in -1..=1 {
                let Some(ids) = self
                    .cells
                    .get(&(cx.saturating_add(dx), cy.saturating_add(dy)))
                else {
                    continue;
                };
                for &id in ids {
                    let known = self.points[id];
                    if (known.0 - point.0).abs() <= self.tolerance
                        && (known.1 - point.1).abs() <= self.tolerance
                    {
                        return id;
                    }
                }
            }
        }
        let id = self.points.len();
        self.points.push(point);
        self.cells.entry((cx, cy)).or_default().push(id);
        id
    }
}

/// One edge of the drawn pieces, after the copies of a shared edge are merged.
struct EdgeUse {
    /// The corner ids of its ends, in the order it was first met.
    ends: (usize, usize),
    /// How many drawn pieces have it (a piece whose edge repeats counts it once).
    count: usize,
    /// Whether some copy is a real facet edge rather than a seam of a curved facet.
    drawn: bool,
}

/// The facet lines of `pieces`: each edge once.
///
/// An edge of one drawn piece is the silhouette ([`LineWeight::Outline`]) when it is a real facet
/// edge; a seam of a curved facet that only one drawn piece has is drawn at edge weight. An edge
/// two drawn pieces share is an [`LineWeight::Edge`] unless it is a seam, which is not drawn.
pub(super) fn push_facet_lines(view: &mut VectorView, pieces: &[Piece]) {
    let mut corners = Corners::new(corner_tolerance(view));
    let mut edges: Vec<EdgeUse> = Vec::new();
    let mut lookup: HashMap<(usize, usize), usize> = HashMap::new();
    for piece in pieces {
        let ids: Vec<usize> = piece.points.iter().map(|&p| corners.id(p)).collect();
        // The edges this piece has already counted: a sliver whose two long edges collapse onto
        // the same corners is one edge, not two.
        let mut counted: Vec<(usize, usize)> = Vec::new();
        for (segment, &from) in ids.iter().enumerate() {
            let to = ids[(segment + 1) % ids.len()];
            if from == to {
                continue;
            }
            let seam = piece.seam.get(segment).copied().unwrap_or(false);
            let key = (from.min(to), from.max(to));
            let first_in_piece = !counted.contains(&key);
            if first_in_piece {
                counted.push(key);
            }
            match lookup.entry(key) {
                Entry::Occupied(slot) => {
                    let edge = &mut edges[*slot.get()];
                    if first_in_piece {
                        edge.count += 1;
                    }
                    edge.drawn |= !seam;
                }
                Entry::Vacant(slot) => {
                    slot.insert(edges.len());
                    edges.push(EdgeUse {
                        ends: (from, to),
                        count: 1,
                        drawn: !seam,
                    });
                }
            }
        }
    }
    for edge in edges {
        let weight = match (edge.count, edge.drawn) {
            (1, true) => LineWeight::Outline,
            (1, false) | (_, true) => LineWeight::Edge,
            (_, false) => continue,
        };
        view.lines.push(VectorLine {
            from: corners.points[edge.ends.0],
            to: corners.points[edge.ends.1],
            weight,
        });
    }
}

/// Whether `point` lies inside the convex polygon `polygon` (either winding), boundary included.
///
/// A point within `tolerance` of an edge's line counts as on it, and an edge shorter than
/// `tolerance` is skipped: it is a corner repeated where an edge is seen end-on, and its
/// direction is noise that would otherwise put every point outside. A polygon with no edge
/// longer than `tolerance` has nothing to test against: no point is inside it.
pub(super) fn inside_convex(polygon: &[(f32, f32)], point: (f32, f32), tolerance: f32) -> bool {
    let mut side = 0.0f32;
    let mut tested = false;
    for (index, &from) in polygon.iter().enumerate() {
        let to = polygon[(index + 1) % polygon.len()];
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let length = dx.hypot(dy);
        if length <= tolerance {
            continue;
        }
        tested = true;
        let distance = dx.mul_add(point.1 - from.1, -(dy * (point.0 - from.0))) / length;
        if distance.abs() <= tolerance {
            continue;
        }
        if side == 0.0 {
            side = distance.signum();
        } else if distance.signum() != side {
            return false;
        }
    }
    tested
}

/// Whether a label whose box is `half` (half its width and height), centred on `centre`, fits
/// inside `polygon` (`tolerance` as for [`inside_convex`]).
fn label_fits(
    polygon: &[(f32, f32)],
    centre: (f32, f32),
    half: (f32, f32),
    tolerance: f32,
) -> bool {
    let (half_width, half_height) = half;
    [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .iter()
        .all(|&(sx, sy)| {
            inside_convex(
                polygon,
                (
                    sx.mul_add(half_width, centre.0),
                    sy.mul_add(half_height, centre.1),
                ),
                tolerance,
            )
        })
}

/// `(area, centre)` of the convex `polygon`: its area and its centroid, computed relative to its
/// first corner so that a tiny polygon far from the origin keeps both exact; the mean of its
/// corners stands in for the centroid of a sliver.
pub(super) fn interior_of(polygon: &[(f32, f32)]) -> (f32, (f32, f32)) {
    let Some(&origin) = polygon.first() else {
        return (0.0, (0.0, 0.0));
    };
    let relative: Vec<(f32, f32)> = polygon
        .iter()
        .map(|&(x, y)| (x - origin.0, y - origin.1))
        .collect();
    let (mut doubled_area, mut sum_x, mut sum_y) = (0.0f32, 0.0f32, 0.0f32);
    for (index, &(x0, y0)) in relative.iter().enumerate() {
        let (x1, y1) = relative[(index + 1) % relative.len()];
        let cross = x0.mul_add(y1, -(x1 * y0));
        doubled_area += cross;
        sum_x = (x0 + x1).mul_add(cross, sum_x);
        sum_y = (y0 + y1).mul_add(cross, sum_y);
    }
    let area = doubled_area.abs() * 0.5;
    if doubled_area.abs() <= SLIVER_DOUBLED_AREA {
        let count = relative.len() as f32;
        let (total_x, total_y) = relative
            .iter()
            .fold((0.0f32, 0.0f32), |(acc_x, acc_y), &(x, y)| {
                (acc_x + x, acc_y + y)
            });
        return (
            area,
            (origin.0 + total_x / count, origin.1 + total_y / count),
        );
    }
    let thrice = 3.0 * doubled_area;
    (area, (origin.0 + sum_x / thrice, origin.1 + sum_y / thrice))
}

/// How many corners of `points` are told apart within `tolerance`.
fn distinct_corners(points: &[(f32, f32)], tolerance: f32) -> usize {
    let mut corners = Corners::new(tolerance);
    for &point in points {
        corners.id(point);
    }
    corners.points.len()
}

/// The identity of a tier: its id when the caller named one, else its label text.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum TierKey {
    /// A tier named by the caller.
    Id(usize),
    /// A facet the caller gave no tier id: its label text stands for the tier.
    Text(String),
}

/// One drawn facet with a label: where the label goes inside it, and where a leader to a label
/// outside it starts.
pub(super) struct LabelSpot<'a> {
    /// The facet.
    pub(super) facet_id: usize,
    /// Its label (on the sheet, its tier code).
    pub(super) text: &'a str,
    /// The tier the facet belongs to.
    pub(super) tier: TierKey,
    /// A point inside the facet's largest drawn piece ([`interior_of`]): where a label inside it
    /// is centred and where a leader line starts.
    pub(super) centre: (f32, f32),
    /// The index of that piece among the view's pieces.
    pub(super) piece: usize,
    /// Whether that piece keeps at least three corners after corners within the tolerance merge;
    /// a piece that collapses holds no label.
    pub(super) solid: bool,
    /// The facet's visible area in the view (all its drawn pieces), in square drawing units.
    pub(super) area: f32,
    /// The shorter side of the facet's screen box, in drawing units.
    pub(super) extent: f32,
    /// The label measured at the full size.
    pub(super) full: Measure,
    /// The label measured at the smaller size, the size of every leader label.
    pub(super) shrunk: Measure,
}

/// What [`label_spots`] gathers per facet.
struct FacetSum {
    /// The area and index of the largest piece so far.
    best: (f32, usize),
    /// The area of every piece.
    total: f32,
    /// The lowest corner coordinate on each axis.
    low: (f32, f32),
    /// The highest corner coordinate on each axis.
    high: (f32, f32),
}

/// The label spot of every drawn facet with a non-empty label, in facet order.
///
/// `tiers` names the tier of each facet (by facet id); a facet it does not name stands for its
/// own label text. `tolerance` is the corner tolerance of the view; each label is measured with
/// `measurer` at the full and the smaller size of `sizes`.
pub(super) fn label_spots<'a>(
    pieces: &[Piece],
    style: &'a DiagramStyle,
    tiers: &[Option<usize>],
    tolerance: f32,
    measurer: &mut Measurer,
    sizes: TextSizes,
) -> Vec<LabelSpot<'a>> {
    // One centroid per piece; the largest piece per facet carries its label. A `BTreeMap` keeps
    // the spots in facet order.
    let mut centres: Vec<(f32, f32)> = Vec::with_capacity(pieces.len());
    let mut facets: BTreeMap<usize, FacetSum> = BTreeMap::new();
    for (index, piece) in pieces.iter().enumerate() {
        let (area, centre) = interior_of(&piece.points);
        centres.push(centre);
        let sum = facets.entry(piece.facet_id).or_insert(FacetSum {
            best: (area, index),
            total: 0.0,
            low: (f32::INFINITY, f32::INFINITY),
            high: (f32::NEG_INFINITY, f32::NEG_INFINITY),
        });
        if area > sum.best.0 {
            sum.best = (area, index);
        }
        sum.total += area;
        for &(x, y) in &piece.points {
            sum.low = (sum.low.0.min(x), sum.low.1.min(y));
            sum.high = (sum.high.0.max(x), sum.high.1.max(y));
        }
    }
    let mut spots = Vec::with_capacity(facets.len());
    for (facet_id, sum) in facets {
        let Some(text) = style.facet_labels.get(facet_id) else {
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        let piece = sum.best.1;
        let tier = tiers
            .get(facet_id)
            .copied()
            .flatten()
            .map_or_else(|| TierKey::Text(text.clone()), TierKey::Id);
        spots.push(LabelSpot {
            facet_id,
            text: text.as_str(),
            tier,
            centre: centres[piece],
            piece,
            solid: distinct_corners(&pieces[piece].points, tolerance) >= 3,
            area: sum.total,
            extent: (sum.high.0 - sum.low.0).min(sum.high.1 - sum.low.1),
            full: measurer.measure(text, sizes.full),
            shrunk: measurer.measure(text, sizes.shrunk),
        });
    }
    spots
}

/// The spots of a side view: one per tier, on the facet of the tier with the largest visible area
/// (the lowest facet id on a tie), in facet order. A facet whose screen box is narrower than
/// `hairline` is a line in this view and is not a candidate.
pub(super) fn one_per_tier(spots: Vec<LabelSpot<'_>>, hairline: f32) -> Vec<LabelSpot<'_>> {
    let mut best: BTreeMap<&TierKey, usize> = BTreeMap::new();
    for (index, spot) in spots.iter().enumerate() {
        if spot.extent < hairline {
            continue;
        }
        match best.entry(&spot.tier) {
            TreeEntry::Occupied(mut slot) => {
                if spot.area > spots[*slot.get()].area {
                    *slot.get_mut() = index;
                }
            }
            TreeEntry::Vacant(slot) => {
                slot.insert(index);
            }
        }
    }
    let keep: BTreeSet<usize> = best.into_values().collect();
    spots
        .into_iter()
        .enumerate()
        .filter(|(index, _)| keep.contains(index))
        .map(|(_, spot)| spot)
        .collect()
}

/// The label of every spot whose label fits inside its piece (first at the full size, then, in a
/// plan view, smaller but never below the floor), centred on the spot. Returns, per spot, whether
/// its label went in. A piece that collapsed (`solid` false) holds none.
pub(super) fn push_inside_labels(
    view: &mut VectorView,
    pieces: &[Piece],
    spots: &[LabelSpot<'_>],
    full_size_only: bool,
) -> Vec<bool> {
    let tolerance = corner_tolerance(view);
    let mut fitted = Vec::with_capacity(spots.len());
    for spot in spots {
        let polygon = &pieces[spot.piece].points;
        let candidates = [spot.full, spot.shrunk];
        let candidates = if full_size_only {
            &candidates[..1]
        } else {
            &candidates[..]
        };
        let measure = if spot.solid {
            candidates
                .iter()
                .find(|measure| label_fits(polygon, spot.centre, measure.half, tolerance))
        } else {
            None
        };
        if let Some(measure) = measure {
            view.labels.push(measure.label(spot.text, spot.centre));
        }
        fitted.push(measure.is_some());
    }
    fitted
}
