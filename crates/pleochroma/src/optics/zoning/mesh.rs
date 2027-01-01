//! Closed triangle shells for [`ZoneShape::MeshShell`](super::ZoneShape::MeshShell): the
//! validity check and the segment-line intersection (f64, sharp edges).
//!
//! Projected half-open triangle edges count a shared crossing once. Coincident
//! enter/leave contacts cancel before clipping to the query segment. Coplanar
//! runs belong to the closed shell.

use super::{MAX_MESH_TRIANGLES, MeshProblem};
use std::collections::BTreeMap;

const ROUNDING: f64 = 32.0 * f64::EPSILON;

/// A copy of a shell's geometry, as held by a [`ZoneKernel`](super::ZoneKernel).
#[derive(Debug, Clone)]
pub(super) struct MeshData {
    vertices: Vec<[f64; 3]>,
    triangles: Vec<[u32; 3]>,
    valid: bool,
    /// The corners of the box that holds every vertex, widened by [`BOX_MARGIN`] of its size.
    box_lo: [f64; 3],
    box_hi: [f64; 3],
}

/// The share of the box size by which the bounding box is widened, so that the barycentric slack
/// of the triangle test can never put a crossing outside it.
const BOX_MARGIN: f64 = 1e-6;

impl MeshData {
    pub(super) fn new(vertices: Vec<[f64; 3]>, triangles: Vec<[u32; 3]>) -> Self {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for vertex in &vertices {
            lo = std::array::from_fn(|axis| lo[axis].min(vertex[axis]));
            hi = std::array::from_fn(|axis| hi[axis].max(vertex[axis]));
        }
        let margin: [f64; 3] =
            std::array::from_fn(|axis| BOX_MARGIN * (hi[axis] - lo[axis]).abs().max(1e-9));
        let valid = check(&vertices, &triangles).is_ok();
        Self {
            vertices,
            triangles,
            valid,
            box_lo: std::array::from_fn(|axis| lo[axis] - margin[axis]),
            box_hi: std::array::from_fn(|axis| hi[axis] + margin[axis]),
        }
    }

    /// Whether the line `p0 + t dv` (all `t`) misses the bounding box, so that it cannot cross
    /// the shell. False when the box or the line is not finite.
    fn line_misses_box(&self, p0: [f64; 3], dv: [f64; 3]) -> bool {
        let mut t_near = f64::NEG_INFINITY;
        let mut t_far = f64::INFINITY;
        for (((&lo, &hi), &p), &d) in self.box_lo.iter().zip(&self.box_hi).zip(&p0).zip(&dv) {
            if !(lo.is_finite() && hi.is_finite() && p.is_finite() && d.is_finite()) {
                return false;
            }
            if d == 0.0 {
                if p < lo || p > hi {
                    return true;
                }
            } else {
                let a = (lo - p) / d;
                let b = (hi - p) / d;
                t_near = t_near.max(a.min(b));
                t_far = t_far.min(a.max(b));
            }
        }
        t_near > t_far
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[2].mul_add(b[2], a[1].mul_add(b[1], a[0] * b[0]))
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[2].mul_add(-b[1], a[1] * b[2]),
        a[0].mul_add(-b[2], a[2] * b[0]),
        a[1].mul_add(-b[0], a[0] * b[1]),
    ]
}

fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

/// Checks that the shell is a closed, consistently wound, non-degenerate triangle mesh.
pub(super) fn check(vertices: &[[f64; 3]], triangles: &[[u32; 3]]) -> Result<(), MeshProblem> {
    if triangles.len() < 4 {
        return Err(MeshProblem::TooFewTriangles);
    }
    if triangles.len() > MAX_MESH_TRIANGLES {
        return Err(MeshProblem::TooManyTriangles);
    }
    if vertices.iter().any(|v| !v.iter().all(|c| c.is_finite())) {
        return Err(MeshProblem::NotFinite);
    }
    let n = vertices.len();
    let reference = vertices.first().copied().unwrap_or([0.0; 3]);
    let mut volume6 = 0.0;
    let mut edges: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for tri in triangles {
        if tri.iter().any(|&i| (i as usize) >= n) {
            return Err(MeshProblem::IndexOutOfRange);
        }
        if tri[0] == tri[1] || tri[1] == tri[2] || tri[0] == tri[2] {
            return Err(MeshProblem::DegenerateTriangle);
        }
        let v0 = vertices[tri[0] as usize];
        let v1 = vertices[tri[1] as usize];
        let v2 = vertices[tri[2] as usize];
        let e1 = sub(v1, v0);
        let e2 = sub(v2, v0);
        let area2 = norm(cross(e1, e2));
        if area2 <= 1e-12 * norm(e1) * norm(e2) || area2 == 0.0 {
            return Err(MeshProblem::DegenerateTriangle);
        }
        volume6 += dot(
            sub(v0, reference),
            cross(sub(v1, reference), sub(v2, reference)),
        );
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            *edges.entry((a, b)).or_insert(0) += 1;
        }
    }
    if edges.values().any(|&count| count > 1) {
        return Err(MeshProblem::InconsistentWinding);
    }
    if edges.keys().any(|&(a, b)| !edges.contains_key(&(b, a))) {
        return Err(MeshProblem::NotClosed);
    }
    if volume6 == 0.0 {
        return Err(MeshProblem::ZeroVolume);
    }
    Ok(())
}

/// Closed containment. The transverse line supplies the interior state even
/// when its origin is already inside. A boundary contact at the origin also counts.
pub(super) fn contains_point(mesh: &MeshData, p: [f64; 3]) -> bool {
    let (spans, _, on_boundary) = scan(
        mesh,
        p,
        [0.577_350_269_189_625_8, 0.309_016_994_374_947_4, 0.754_7],
    );
    on_boundary || spans.as_slice().first().is_some_and(|&(a, _)| a <= 0.0)
}

/// Sorted disjoint closed-shell spans of `p0 + t dv` clipped to `[0, 1]`.
pub(super) fn line_spans(mesh: &MeshData, p0: [f64; 3], dv: [f64; 3]) -> SpanList {
    scan_line(mesh, p0, dv).0
}

/// Spans and count of triangles actually tested. A box miss tests zero.
pub(super) fn scan_line(mesh: &MeshData, p0: [f64; 3], dv: [f64; 3]) -> (SpanList, usize) {
    let (spans, tested, _) = scan(mesh, p0, dv);
    (spans, tested)
}

#[derive(Clone, Copy)]
struct Event {
    t: f64,
    crossing: i32,
    boundary: i32,
}

impl Event {
    const EMPTY: Self = Self {
        t: 0.0,
        crossing: 0,
        boundary: 0,
    };
}

struct Line {
    origin: [f64; 3],
    dir: [f64; 3],
    dominant: usize,
}

impl Line {
    fn new(origin: [f64; 3], dir: [f64; 3]) -> Self {
        let abs = dir.map(f64::abs);
        let dominant = if abs[0] >= abs[1] && abs[0] >= abs[2] {
            0
        } else {
            usize::from(abs[2] > abs[1]) + 1
        };
        Self {
            origin,
            dir,
            dominant,
        }
    }

    /// Shear along the line, so its transverse coordinates are exactly the origin.
    fn project(&self, v: [f64; 3]) -> [f64; 2] {
        let i = self.dominant;
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        [
            v[i].mul_add(-self.dir[j] / self.dir[i], v[j]),
            v[i].mul_add(-self.dir[k] / self.dir[i], v[k]),
        ]
    }
}

/// Returns (inside-or-on-edge, half-open owner) for an edge of a CCW projected triangle.
/// Opposite edges compute opposite determinants using the same two products.
fn edge_ownership(a: [f64; 2], b: [f64; 2]) -> (bool, bool) {
    let (p, q) = (a[0] * b[1], a[1] * b[0]);
    let tolerance = ROUNDING * (p.abs() + q.abs());
    let sign = p - q;
    let owns_tie = a[1] < b[1] || (a[1] == b[1] && a[0] > b[0]);
    (
        sign >= -tolerance,
        sign > tolerance || (sign >= -tolerance && owns_tie),
    )
}

/// Clipping a coplanar line against the three closed half-planes of a triangle
/// produces its boundary measure. Isolated touches are retained for point queries.
fn coplanar_span(relative: [[f64; 3]; 3], dir: [f64; 3], normal: [f64; 3]) -> Option<(f64, f64)> {
    let mut lo = f64::NEG_INFINITY;
    let mut hi = f64::INFINITY;
    for (a, b) in [
        (relative[0], relative[1]),
        (relative[1], relative[2]),
        (relative[2], relative[0]),
    ] {
        let edge = sub(b, a);
        let inward = cross(normal, edge);
        let at_origin = -dot(a, inward);
        let slope = dot(dir, inward);
        if slope.abs() <= ROUNDING * norm(inward) * norm(dir) {
            if at_origin < -ROUNDING * norm(a) * norm(inward) {
                return None;
            }
        } else {
            let t = -at_origin / slope;
            if slope > 0.0 {
                lo = lo.max(t);
            } else {
                hi = hi.min(t);
            }
        }
    }
    (lo <= hi && lo.is_finite() && hi.is_finite()).then_some((lo, hi))
}

fn triangle_events(line: &Line, tri: [[f64; 3]; 3]) -> ([Event; 2], usize, bool) {
    let relative = tri.map(|v| sub(v, line.origin));
    let normal = cross(sub(tri[1], tri[0]), sub(tri[2], tri[0]));
    let slope = dot(line.dir, normal);
    let at_origin = dot(relative[0], normal);
    let on_plane = at_origin.abs() <= ROUNDING * norm(relative[0]) * norm(normal);
    if slope.abs() <= ROUNDING * norm(normal) * norm(line.dir) {
        if on_plane && let Some((lo, hi)) = coplanar_span(relative, line.dir, normal) {
            return (
                [
                    Event {
                        t: lo,
                        crossing: 0,
                        boundary: 1,
                    },
                    Event {
                        t: hi,
                        crossing: 0,
                        boundary: -1,
                    },
                ],
                2,
                lo <= 0.0 && hi >= 0.0,
            );
        }
        return ([Event::EMPTY; 2], 0, false);
    }

    let [a, mut b, mut c] = relative.map(|v| line.project(v));
    let area = (b[0] - a[0]).mul_add(c[1] - a[1], -((b[1] - a[1]) * (c[0] - a[0])));
    if area < 0.0 {
        std::mem::swap(&mut b, &mut c);
    }
    let edges = [
        edge_ownership(a, b),
        edge_ownership(b, c),
        edge_ownership(c, a),
    ];
    let on_boundary = on_plane && edges.iter().all(|&(closed, _)| closed);
    let t = at_origin / slope;
    if t.is_finite() && edges.iter().all(|&(closed, _)| closed) {
        let crossing = if edges.iter().all(|&(_, owned)| owned) {
            if slope > 0.0 { -1 } else { 1 }
        } else {
            0
        };
        return (
            [
                Event {
                    t,
                    crossing,
                    boundary: 0,
                },
                Event::EMPTY,
            ],
            1,
            on_boundary,
        );
    }
    ([Event::EMPTY; 2], 0, on_boundary)
}

fn scan(mesh: &MeshData, p0: [f64; 3], dv: [f64; 3]) -> (SpanList, usize, bool) {
    if !mesh.valid || norm(dv) == 0.0 || mesh.line_misses_box(p0, dv) {
        return (SpanList::EMPTY, 0, false);
    }
    let line = Line::new(p0, dv);
    let mut events = [Event::EMPTY; 2 * MAX_MESH_TRIANGLES];
    let mut count = 0;
    let mut boundary = false;
    for tri in &mesh.triangles {
        let tri = tri.map(|index| mesh.vertices[index as usize]);
        let (found, len, on_boundary) = triangle_events(&line, tri);
        events[count..count + len].copy_from_slice(&found[..len]);
        count += len;
        boundary |= on_boundary;
    }
    let spans = resolve_events(mesh, &line, &mut events[..count]);
    (spans, mesh.triangles.len(), boundary)
}

fn resolve_events(mesh: &MeshData, line: &Line, events: &mut [Event]) -> SpanList {
    sweep(events).unwrap_or_else(|| solid_angle_spans(mesh, line, events))
}

/// The geometrically valid intervals between sorted contacts, using an
/// independent closed-surface winding classifier if half-open votes disagree.
fn solid_angle_spans(mesh: &MeshData, line: &Line, events: &[Event]) -> SpanList {
    let mut spans = SpanList::EMPTY;
    let mut start = None;
    let mut lo = 0.0;
    for hi in events
        .iter()
        .map(|event| event.t.clamp(0.0, 1.0))
        .chain([1.0])
    {
        if hi <= lo {
            continue;
        }
        let t = f64::midpoint(lo, hi);
        let point = std::array::from_fn(|i| line.dir[i].mul_add(t, line.origin[i]));
        if solid_angle_inside(mesh, point) {
            start.get_or_insert(lo);
        } else if let Some(from) = start.take() {
            spans.push(from, lo);
        }
        lo = hi;
    }
    if let Some(from) = start {
        spans.push(from, 1.0);
    }
    spans
}

fn solid_angle_inside(mesh: &MeshData, point: [f64; 3]) -> bool {
    let mut total = 0.0;
    let probe = Line::new(
        point,
        [0.577_350_269_189_625_8, 0.309_016_994_374_947_4, 0.754_7],
    );
    for tri in &mesh.triangles {
        let tri = tri.map(|index| mesh.vertices[index as usize]);
        if triangle_events(&probe, tri).2 {
            return true;
        }
        let [a, b, c] = tri.map(|v| {
            let v = sub(v, point);
            let len = norm(v);
            v.map(|value| value / len)
        });
        let determinant = dot(a, cross(b, c));
        let denominator = 1.0 + dot(a, b) + dot(b, c) + dot(c, a);
        total = 2.0_f64.mul_add(determinant.atan2(denominator), total);
    }
    let winding = (total / (4.0 * std::f64::consts::PI)).round();
    winding.rem_euclid(2.0) != 0.0
}

fn sweep(events: &mut [Event]) -> Option<SpanList> {
    events.sort_unstable_by(|a, b| a.t.total_cmp(&b.t));
    let mut spans = SpanList::EMPTY;
    let (mut winding, mut boundary) = (0_i32, 0_i32);
    let mut start = 0.0_f64;
    let mut groups = events.iter().peekable();
    while let Some(first) = groups.next() {
        let occupied = winding.rem_euclid(2) != 0 || boundary > 0;
        let t = first.t;
        let mut last = t;
        winding += first.crossing;
        boundary += first.boundary;
        while groups
            .peek()
            .is_some_and(|e| (e.t - t).abs() <= ROUNDING * t.abs().max(1.0))
        {
            let next = groups.next().expect("peeked event");
            winding += next.crossing;
            boundary += next.boundary;
            last = next.t;
        }
        let representative = f64::midpoint(t, last);
        match (occupied, winding.rem_euclid(2) != 0 || boundary > 0) {
            (false, true) => start = representative,
            (true, false) if representative.min(1.0) > start.max(0.0) => {
                spans.push(start.max(0.0), representative.min(1.0));
            }
            _ => {}
        }
    }
    // A validated closed shell starts and ends outside. Numerical failure to
    // resolve a contact can never create an unbounded interval.
    (winding == 0 && boundary == 0).then_some(spans)
}

/// Every triangle contributes at most two endpoints, hence at most one final span.
pub(super) const MAX_MESH_SPANS: usize = MAX_MESH_TRIANGLES;

/// Sorted spans of the segment parameter `t` in a fixed buffer, so a query allocates nothing.
/// Holds at most [`MAX_MESH_SPANS`] spans by the crossing count.
#[derive(Clone, Copy)]
pub(super) struct SpanList {
    n: usize,
    s: [(f64, f64); MAX_MESH_SPANS],
}

impl SpanList {
    pub(super) const EMPTY: Self = Self {
        n: 0,
        s: [(0.0, 0.0); MAX_MESH_SPANS],
    };

    /// Appends the span `lo..hi`.
    pub(super) const fn push(&mut self, lo: f64, hi: f64) {
        self.s[self.n] = (lo, hi);
        self.n += 1;
    }

    /// The spans, in order.
    pub(super) fn as_slice(&self) -> &[(f64, f64)] {
        &self.s[..self.n]
    }
}

#[cfg(test)]
#[test]
fn an_unbalanced_contact_uses_the_closed_mesh_winding_fallback() {
    let (vertices, triangles) = super::test_support::cube_parts(glam::DVec3::ZERO, 1.0);
    let mesh = MeshData::new(vertices, triangles);
    let line = Line::new([-2.0, 0.1, 0.3], [4.0, 0.0, 0.0]);
    let mut contacts = [
        Event {
            t: 0.25,
            crossing: 1,
            boundary: 0,
        },
        Event {
            t: 0.75,
            crossing: 0,
            boundary: 0,
        }, // lost exit vote
    ];
    assert!(sweep(&mut contacts).is_none());
    assert_eq!(
        resolve_events(&mesh, &line, &mut contacts).as_slice(),
        &[(0.25, 0.75)]
    );
}
