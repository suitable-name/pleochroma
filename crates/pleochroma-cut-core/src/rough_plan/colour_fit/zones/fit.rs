//! Primitive fits: 3D boundary points (from `locate_polyline`, in the mesh frame) to a
//! [`ZoneShape`], with the fit residual and a leave-one-view-out check.
//!
//! # Method (all deterministic)
//!
//! * **Plane**: PCA; the normal is the eigenvector of the smallest eigenvalue.
//! * **Slab**: the common normal is the smallest eigenvector of the summed scatter of the two
//!   point sets, each about its own centroid; the offsets are the mean projections.
//! * **Cylinder**: damped Gauss-Newton ([`least_squares`]) on the axis (a tilt `(a, b)` of a start
//!   direction plus a perpendicular shift `(s, t)` of the axis point) and the radius, with central
//!   differences. The start axis is each PCA direction in turn (largest variance first); the best
//!   of the three wins. With a fixed axis only the shift and the radius are free. Points that lie
//!   in one plane (the smallest PCA eigenvalue is at most 1 % of the middle one) cannot fix the
//!   tilt of the axis, so the axis is then the plane's normal, as if it had been given.
//! * **Coaxial prism**: the same unknowns plus the phase of the polygon. The residual is the
//!   polygon gauge `max_k w . n_k - apothem` (`w` the point's offset from the axis, perpendicular
//!   to it), which is zero on the whole polygon boundary. The start phase is a 36-point grid
//!   search over one period.
//! * **Sector**: an axis (fitted or fixed) and the angles of the two edge half-planes, from two
//!   point sets, each on one edge. A hint point inside the wedge picks which of the two
//!   complementary wedges is meant, otherwise the smaller one (at most half a turn).
//!
//! Each Gauss-Newton run has an iteration cap of 60 and stops when a step is below 1e-4 of the
//! difference step or the relative gain is below 1e-13. There is no RANSAC and no random start.
//!
//! # Leave-one-view-out
//!
//! The points of a [`BoundaryPoints`] are located from all the marked views. Optionally it also
//! carries, for each view, the points located WITHOUT that view's marks
//! ([`BoundaryPoints::locate`] builds them). The shape is refitted without each view in turn and
//! the residual of the full point set against that shape is measured:
//! [`FittedZoneShape::leave_one_view_out_rms`] is the root mean square over the views of those
//! residual RMS values (mm). A large value against `rms_mm` means one view drives the fit.

#![allow(
    clippy::too_many_lines,
    reason = "small dense numerics and index-parallel arrays read better as written"
)]

use std::{f64::consts::TAU, fmt};

use glam::{DQuat, DVec3};
use pleochroma::optics::zoning::{MAX_PRISM_SIDES, MIN_PRISM_SIDES, ZoneShape};

use super::geometry::{
    angle_in, axis_reference, canonical_dir, centroid, extent, least_squares, pca, rms, scatter,
    sym_eigen3,
};
use crate::rough_plan::locate::{
    LocateError, LocateOptions, LocatedPolyline, Scene, ViewPolyline, locate_polyline,
};

mod radial;

pub use radial::{RadialRole, fit_cylinder, fit_prism};

/// Why a primitive could not be fitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZoneFitError {
    /// Too few points for the primitive.
    TooFewPoints {
        /// The fewest points needed.
        needed: usize,
        /// The points given.
        found: usize,
    },
    /// A point is not finite.
    NotFinite,
    /// The points do not determine the primitive (collinear points, coincident planes, no radius).
    Degenerate(&'static str),
    /// The fixed axis is zero or not finite.
    BadAxis,
    /// The point that is to lie inside a wedge is not finite.
    BadHint,
    /// The side count of a prism is outside 3 to 12.
    BadSideCount(u32),
}

impl fmt::Display for ZoneFitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooFewPoints { needed, found } => {
                write!(
                    f,
                    "{found} points are not enough; this shape needs {needed}"
                )
            }
            Self::NotFinite => write!(f, "a boundary point is not a finite position"),
            Self::Degenerate(why) => write!(f, "the points do not determine the shape: {why}"),
            Self::BadAxis => write!(f, "the fixed axis is zero or not finite"),
            Self::BadHint => write!(f, "the point inside the wedge is not a finite position"),
            Self::BadSideCount(n) => write!(
                f,
                "a prism has {MIN_PRISM_SIDES} to {MAX_PRISM_SIDES} sides, not {n}"
            ),
        }
    }
}

impl std::error::Error for ZoneFitError {}

/// A fitted primitive with its quality.
#[derive(Debug, Clone, PartialEq)]
pub struct FittedZoneShape {
    /// The shape, in the mesh frame (use it with an identity zone frame).
    pub shape: ZoneShape,
    /// Root mean square of the residuals, mm.
    pub rms_mm: f64,
    /// The signed residual of every input point, mm: the distance from the fitted surface (plane
    /// distance, radial distance, polygon gauge) in the order the points were given; for the two
    /// point sets of a slab or sector, the first set then the second.
    pub per_point_residual: Vec<f64>,
    /// Root mean square over the views of the residual RMS of the full point set against the shape
    /// refitted without that view (module docs); `None` without left-out point sets.
    pub leave_one_view_out_rms: Option<f64>,
    /// Whether the iteration behind the shape stopped on its tolerance. `false` means the
    /// Gauss-Newton run hit its iteration cap (60) and the shape is the best point it reached; a
    /// plane or slab, which is solved in closed form, is always `true`.
    pub converged: bool,
}

/// The points that the same boundary gives when one view's marks are left out.
#[derive(Debug, Clone, PartialEq)]
pub struct LeftOutView {
    /// The rig view that was left out.
    pub view: usize,
    /// The located points without it (the same vertex order as the full set).
    pub points: Vec<DVec3>,
}

/// The 3D points of a boundary, in the mesh frame, mm.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BoundaryPoints {
    /// The points located from all views.
    pub points: Vec<DVec3>,
    /// The points located without one view, per view (empty when not available).
    pub left_out: Vec<LeftOutView>,
}

impl BoundaryPoints {
    /// Points without left-out sets.
    #[must_use]
    pub const fn from_points(points: Vec<DVec3>) -> Self {
        Self {
            points,
            left_out: Vec::new(),
        }
    }

    /// This set with the points located without `view`.
    #[must_use]
    pub fn with_left_out(mut self, view: usize, points: Vec<DVec3>) -> Self {
        self.left_out.push(LeftOutView { view, points });
        self
    }

    /// The vertices of a located polyline.
    #[must_use]
    pub fn from_located(polyline: &LocatedPolyline) -> Self {
        Self::from_points(
            polyline
                .vertices
                .iter()
                .map(crate::rough_plan::locate::triangulate::Located::point_vec)
                .collect(),
        )
    }

    /// Locates the polylines marked in the photos (all views), and again once per view with that
    /// view's marks left out when at least three views are marked. A left-out location that
    /// fails is skipped.
    ///
    /// # Errors
    ///
    /// The [`LocateError`] of the full location.
    pub fn locate(
        scene: &Scene<'_>,
        polylines: &[ViewPolyline],
        closed: bool,
        options: &LocateOptions,
    ) -> Result<Self, LocateError> {
        let full = locate_polyline(scene, polylines, closed, options)?;
        let mut out = Self::from_located(&full);
        if polylines.len() >= 3 {
            for skip in 0..polylines.len() {
                let rest: Vec<ViewPolyline> = polylines
                    .iter()
                    .enumerate()
                    .filter(|&(i, _)| i != skip)
                    .map(|(_, p)| p.clone())
                    .collect();
                if let Ok(without) = locate_polyline(scene, &rest, closed, options) {
                    let set = Self::from_located(&without);
                    out.left_out.push(LeftOutView {
                        view: polylines[skip].view,
                        points: set.points,
                    });
                }
            }
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------------------------

fn check_points(points: &[DVec3], needed: usize) -> Result<(), ZoneFitError> {
    if points.len() < needed {
        return Err(ZoneFitError::TooFewPoints {
            needed,
            found: points.len(),
        });
    }
    if points.iter().any(|p| !p.is_finite()) {
        return Err(ZoneFitError::NotFinite);
    }
    Ok(())
}

fn unit_axis(axis: Option<DVec3>) -> Result<Option<DVec3>, ZoneFitError> {
    axis.map_or(Ok(None), |a| {
        a.try_normalize().map(Some).ok_or(ZoneFitError::BadAxis)
    })
}

fn finish(
    shape: ZoneShape,
    residuals: Vec<f64>,
    lovo: Option<f64>,
    converged: bool,
) -> FittedZoneShape {
    FittedZoneShape {
        shape,
        rms_mm: rms(&residuals),
        per_point_residual: residuals,
        leave_one_view_out_rms: lovo,
        converged,
    }
}

type FitFn<'a> = dyn Fn(&[Vec<DVec3>]) -> Option<ZoneShape> + 'a;
type RmsFn<'a> = dyn Fn(&ZoneShape, &[Vec<DVec3>]) -> f64 + 'a;

/// The leave-one-view-out statistic (module docs). `fit` refits from point sets, `rms_of`
/// measures the residual RMS of point sets against a shape.
fn lovo_rms(full: &[&BoundaryPoints], fit: &FitFn<'_>, rms_of: &RmsFn<'_>) -> Option<f64> {
    let mut views: Vec<usize> = full
        .iter()
        .flat_map(|b| b.left_out.iter().map(|l| l.view))
        .collect();
    views.sort_unstable();
    views.dedup();
    let whole: Vec<Vec<DVec3>> = full.iter().map(|b| b.points.clone()).collect();
    let mut sum = 0.0;
    let mut count = 0_usize;
    for view in views {
        let sets: Vec<Vec<DVec3>> = full
            .iter()
            .map(|b| {
                b.left_out
                    .iter()
                    .find(|l| l.view == view)
                    .map_or_else(|| b.points.clone(), |l| l.points.clone())
            })
            .collect();
        let Some(shape) = fit(&sets) else {
            continue;
        };
        let r = rms_of(&shape, &whole);
        if r.is_finite() {
            sum += r * r;
            count += 1;
        }
    }
    if count == 0 {
        None
    } else {
        Some((sum / count as f64).sqrt())
    }
}

// ---------------------------------------------------------------------------------------------
// Plane and half space
// ---------------------------------------------------------------------------------------------

enum Orient {
    Canonical,
    Toward(DVec3),
    Along(DVec3),
}

struct PlaneFit {
    normal: DVec3,
    offset: f64,
}

fn plane_fit(points: &[DVec3], orient: &Orient) -> Result<PlaneFit, ZoneFitError> {
    check_points(points, 3)?;
    let p = pca(points);
    let [_, mid, hi] = p.values;
    if mid <= 1e-12 * hi || hi <= 0.0 {
        return Err(ZoneFitError::Degenerate("the points are collinear"));
    }
    let mut normal = canonical_dir(p.vectors[0]);
    match orient {
        Orient::Canonical => {}
        Orient::Toward(t) => {
            if (*t - p.centroid).dot(normal) < 0.0 {
                normal = -normal;
            }
        }
        Orient::Along(n) => {
            if n.dot(normal) < 0.0 {
                normal = -normal;
            }
        }
    }
    Ok(PlaneFit {
        normal,
        offset: normal.dot(p.centroid),
    })
}

/// Fits the half space `normal . p >= offset` whose plane contains the points.
///
/// The normal points toward `toward` when given (the zone lies on that side), otherwise it is
/// oriented by the largest-component-positive rule.
///
/// # Errors
///
/// [`ZoneFitError`] for fewer than 3 points, a non-finite point or collinear points.
pub fn fit_half_space(
    points: &BoundaryPoints,
    toward: Option<DVec3>,
) -> Result<FittedZoneShape, ZoneFitError> {
    let orient = toward.map_or(Orient::Canonical, Orient::Toward);
    let main = plane_fit(&points.points, &orient)?;
    let residuals: Vec<f64> = points
        .points
        .iter()
        .map(|p| main.normal.dot(*p) - main.offset)
        .collect();
    let along = main.normal;
    let fit = move |sets: &[Vec<DVec3>]| -> Option<ZoneShape> {
        plane_fit(&sets[0], &Orient::Along(along))
            .ok()
            .map(|f| ZoneShape::HalfSpace {
                normal: f.normal,
                offset: f.offset,
            })
    };
    let measure = |shape: &ZoneShape, sets: &[Vec<DVec3>]| -> f64 {
        match shape {
            ZoneShape::HalfSpace { normal, offset } => {
                let r: Vec<f64> = sets[0].iter().map(|p| normal.dot(*p) - offset).collect();
                rms(&r)
            }
            _ => f64::NAN,
        }
    };
    let lovo = lovo_rms(&[points], &fit, &measure);
    Ok(finish(
        ZoneShape::HalfSpace {
            normal: main.normal,
            offset: main.offset,
        },
        residuals,
        lovo,
        true,
    ))
}

// ---------------------------------------------------------------------------------------------
// Slab
// ---------------------------------------------------------------------------------------------

struct SlabFit {
    normal: DVec3,
    offset_a: f64,
    offset_b: f64,
}

fn slab_core(a: &[DVec3], b: &[DVec3]) -> Result<SlabFit, ZoneFitError> {
    check_points(a, 2)?;
    check_points(b, 2)?;
    let (ca, cb) = (centroid(a), centroid(b));
    let sa = scatter(a, ca);
    let sb = scatter(b, cb);
    let mut m = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            m[i][j] = sa[i][j] + sb[i][j];
        }
    }
    let (values, vectors) = sym_eigen3(m);
    if values[1] <= 1e-12 * values[2] || values[2] <= 0.0 {
        return Err(ZoneFitError::Degenerate(
            "the points of the two planes are collinear",
        ));
    }
    let normal = canonical_dir(vectors[0]);
    let offset_a = normal.dot(ca);
    let offset_b = normal.dot(cb);
    if (offset_a - offset_b).abs() < 1e-9 {
        return Err(ZoneFitError::Degenerate("the two planes coincide"));
    }
    Ok(SlabFit {
        normal,
        offset_a,
        offset_b,
    })
}

fn slab_distance(normal: DVec3, lo: f64, hi: f64, p: DVec3) -> f64 {
    let d1 = normal.dot(p) - lo;
    let d2 = normal.dot(p) - hi;
    if d1.abs() <= d2.abs() { d1 } else { d2 }
}

/// Fits two parallel planes from two point sets (one polyline on each) as a slab.
///
/// The residuals are the distances of the first set's points to its own plane, then the second
/// set's.
///
/// # Errors
///
/// [`ZoneFitError`] for fewer than 2 points in a set, collinear points, or coincident planes.
pub fn fit_slab(
    first: &BoundaryPoints,
    second: &BoundaryPoints,
) -> Result<FittedZoneShape, ZoneFitError> {
    let main = slab_core(&first.points, &second.points)?;
    let mut residuals: Vec<f64> = first
        .points
        .iter()
        .map(|p| main.normal.dot(*p) - main.offset_a)
        .collect();
    residuals.extend(
        second
            .points
            .iter()
            .map(|p| main.normal.dot(*p) - main.offset_b),
    );
    let shape_of = |f: &SlabFit| ZoneShape::Slab {
        normal: f.normal,
        offset_min: f.offset_a.min(f.offset_b),
        offset_max: f.offset_a.max(f.offset_b),
    };
    let fit = |sets: &[Vec<DVec3>]| slab_core(&sets[0], &sets[1]).ok().map(|f| shape_of(&f));
    let measure = |shape: &ZoneShape, sets: &[Vec<DVec3>]| -> f64 {
        match shape {
            ZoneShape::Slab {
                normal,
                offset_min,
                offset_max,
            } => {
                let r: Vec<f64> = sets
                    .iter()
                    .flatten()
                    .map(|p| slab_distance(*normal, *offset_min, *offset_max, *p))
                    .collect();
                rms(&r)
            }
            _ => f64::NAN,
        }
    };
    let lovo = lovo_rms(&[first, second], &fit, &measure);
    Ok(finish(shape_of(&main), residuals, lovo, true))
}

// ---------------------------------------------------------------------------------------------
// Sector
// ---------------------------------------------------------------------------------------------

struct SectorFit {
    axis_point: DVec3,
    axis_dir: DVec3,
    angle_from: f64,
    angle_to: f64,
    residuals: Vec<f64>,
    /// Whether the Gauss-Newton run stopped on its tolerance.
    converged: bool,
}

fn outer(u: DVec3, v: DVec3) -> glam::DMat3 {
    glam::DMat3::from_cols(u * v.x, u * v.y, u * v.z)
}

fn sector_core(
    a: &[DVec3],
    b: &[DVec3],
    fixed_axis: Option<DVec3>,
    hint: Option<DVec3>,
) -> Result<SectorFit, ZoneFitError> {
    check_points(a, 3)?;
    check_points(b, 3)?;
    let fixed = unit_axis(fixed_axis)?;
    if hint.is_some_and(|h| !h.is_finite()) {
        return Err(ZoneFitError::BadHint);
    }
    let pa = plane_fit(a, &Orient::Canonical)?;
    let pb = plane_fit(b, &Orient::Canonical)?;
    let d0 = if let Some(d) = fixed {
        d
    } else {
        let cross = pa.normal.cross(pb.normal);
        if cross.length() < 1e-3 {
            return Err(ZoneFitError::Degenerate(
                "the two edge planes are (nearly) parallel; give the axis",
            ));
        }
        canonical_dir(cross.normalize())
    };
    let all: Vec<DVec3> = a.iter().chain(b.iter()).copied().collect();
    let g = centroid(&all);
    // A start point on (near) the axis: least squares to both planes and to the plane through
    // the overall centroid perpendicular to the axis.
    let m = outer(pa.normal, pa.normal) + outer(pb.normal, pb.normal) + outer(d0, d0);
    let rhs = pa.normal * pa.offset + pb.normal * pb.offset + d0 * d0.dot(g);
    let det = m.determinant();
    let c0 = if det.is_finite() && det.abs() > 1e-12 {
        m.inverse() * rhs
    } else {
        g
    };
    let (e1, e2) = axis_reference(d0);
    let angle_of = |set: &[DVec3]| {
        let rel = centroid(set) - c0;
        rel.dot(e2).atan2(rel.dot(e1))
    };
    let scale = extent(&all).max(1e-9);
    let mut free: Vec<usize> = vec![0, 1];
    if fixed.is_none() {
        free.push(2);
        free.push(3);
    }
    free.push(4);
    free.push(5);
    let base = [0.0, 0.0, 0.0, 0.0, angle_of(a), angle_of(b)];
    let x0: Vec<f64> = free.iter().map(|&i| base[i]).collect();
    let steps: Vec<f64> = free
        .iter()
        .map(|&i| {
            if matches!(i, 0 | 1) {
                1e-6 * scale
            } else {
                1e-6
            }
        })
        .collect();
    let expand = |x: &[f64]| -> [f64; 6] {
        let mut full = base;
        for (k, &i) in free.iter().enumerate() {
            full[i] = x[k];
        }
        full
    };
    let frame = |full: &[f64; 6]| -> (DVec3, DVec3, DVec3, DVec3) {
        let d = (d0 + e1 * full[2] + e2 * full[3]).normalize();
        let c = c0 + e1 * full[0] + e2 * full[1];
        let rot = DQuat::from_rotation_arc(d0, d);
        (d, c, rot * e1, rot * e2)
    };
    let residuals = |x: &[f64], out: &mut Vec<f64>| {
        out.clear();
        let full = expand(x);
        let (_, c, f1, f2) = frame(&full);
        let na = f2 * full[4].cos() - f1 * full[4].sin();
        let nb = f2 * full[5].cos() - f1 * full[5].sin();
        for p in a {
            out.push(na.dot(*p - c));
        }
        for p in b {
            out.push(nb.dot(*p - c));
        }
    };
    let sol = least_squares(&x0, all.len(), &steps, 60, &residuals);
    let full = expand(&sol.x);
    let (d, c, f1, f2) = frame(&full);
    if !(d.is_finite() && c.is_finite()) {
        return Err(ZoneFitError::Degenerate("the sector fit diverged"));
    }
    let mut res = Vec::with_capacity(all.len());
    residuals(&sol.x, &mut res);
    let axis_dir = if fixed.is_some() { d } else { canonical_dir(d) };
    let axis_point = c + d * (g - c).dot(d);
    // The directions of the two edges (towards the side where the points lie), as angles in the
    // reference frame of the final axis.
    let (u, v) = axis_reference(axis_dir);
    let edge_angle = |theta: f64, set: &[DVec3]| -> f64 {
        let mut along = f1 * theta.cos() + f2 * theta.sin();
        let mean: f64 = set.iter().map(|p| along.dot(*p - c)).sum::<f64>() / set.len() as f64;
        if mean < 0.0 {
            along = -along;
        }
        angle_in(along, u, v)
    };
    let (theta_a, theta_b) = (edge_angle(full[4], a), edge_angle(full[5], b));
    let span_ab = (theta_b - theta_a).rem_euclid(TAU);
    if !(1e-6..=TAU - 1e-6).contains(&span_ab) {
        return Err(ZoneFitError::Degenerate("the two edges coincide"));
    }
    let shorter_arc = if span_ab <= std::f64::consts::PI {
        (theta_a, span_ab)
    } else {
        (theta_b, TAU - span_ab)
    };
    let (from, span) = hint.map_or(shorter_arc, |h| {
        let rel = h - axis_point;
        let theta_h = angle_in(rel, u, v);
        if (theta_h - theta_a).rem_euclid(TAU) <= span_ab {
            (theta_a, span_ab)
        } else {
            (theta_b, TAU - span_ab)
        }
    });
    Ok(SectorFit {
        axis_point,
        axis_dir,
        angle_from: from,
        angle_to: from + span,
        residuals: res,
        converged: sol.converged,
    })
}

fn sector_distance(shape: &ZoneShape, p: DVec3) -> f64 {
    match shape {
        ZoneShape::Sector {
            axis_point,
            axis_dir,
            angle_from,
            angle_to,
        } => {
            let (u, v) = axis_reference(*axis_dir);
            let q = p - *axis_point;
            let plane = |theta: f64| (v * theta.cos() - u * theta.sin()).dot(q);
            let (d1, d2) = (plane(*angle_from), plane(*angle_to));
            if d1.abs() <= d2.abs() { d1 } else { d2 }
        }
        _ => f64::NAN,
    }
}

/// Fits a wedge (ametrine, trapiche sector): an axis and two edge half-planes, from one point set
/// on each edge.
///
/// `fixed_axis` pins the axis direction (needed when the two edges are nearly coplanar).
/// `inside_hint`, a point inside the wedge, picks the wedge when the edges bound two (otherwise
/// the one spanning at most half a turn). The residuals are the plane distances of the first
/// set's points, then the second's.
///
/// # Errors
///
/// [`ZoneFitError`] for fewer than 3 points in a set, a bad axis or a point that is not finite
/// as `inside_hint`, parallel edge planes without a fixed axis, coincident edges, or a diverged
/// fit.
pub fn fit_sector(
    edge_a: &BoundaryPoints,
    edge_b: &BoundaryPoints,
    fixed_axis: Option<DVec3>,
    inside_hint: Option<DVec3>,
) -> Result<FittedZoneShape, ZoneFitError> {
    let main = sector_core(&edge_a.points, &edge_b.points, fixed_axis, inside_hint)?;
    let shape_of = |f: &SectorFit| ZoneShape::Sector {
        axis_point: f.axis_point,
        axis_dir: f.axis_dir,
        angle_from: f.angle_from,
        angle_to: f.angle_to,
    };
    let fit = move |sets: &[Vec<DVec3>]| -> Option<ZoneShape> {
        sector_core(&sets[0], &sets[1], fixed_axis, inside_hint)
            .ok()
            .map(|f| shape_of(&f))
    };
    let measure = |shape: &ZoneShape, sets: &[Vec<DVec3>]| -> f64 {
        let r: Vec<f64> = sets
            .iter()
            .flatten()
            .map(|p| sector_distance(shape, *p))
            .collect();
        rms(&r)
    };
    let lovo = lovo_rms(&[edge_a, edge_b], &fit, &measure);
    let shape = shape_of(&main);
    Ok(finish(shape, main.residuals, lovo, main.converged))
}
