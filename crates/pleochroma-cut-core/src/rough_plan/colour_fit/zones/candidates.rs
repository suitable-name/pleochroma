//! The candidate shapes of one pair of clusters: the fits behind a zone suggestion (module docs
//! of [`super::suggest`], step 4).
//!
//! A half space (with the plane most points agree on as a second try), a cylinder and prisms are
//! fitted to the boundary points of a pair, trimmed of outliers, scored, and dropped when they
//! only follow the stone's skin.

use glam::DVec3;
use pleochroma::optics::zoning::{ZoneShape, axis_reference};

use super::{
    fit::{
        BoundaryPoints, FittedZoneShape, RadialRole, ZoneFitError, fit_cylinder, fit_half_space,
        fit_prism,
    },
    geometry::polygon_normals,
    suggest::{BackProjection, SuggestOptions},
};

/// The cosine of the angle below which the normal of a boundary surface and the normal of the
/// mesh surface at the same point count as the same direction.
const SKIN_COSINE: f64 = 0.95;

/// The share of a candidate's inlier points that must lie where its surface is tangent to the
/// mesh surface for the candidate to count as the stone's skin.
const SKIN_SHARE: f64 = 0.5;

/// The most boundary points whose triples [`consensus_plane`] tries as planes: 32 points are
/// 4960 planes.
const CONSENSUS_SAMPLE: usize = 32;

/// The slack of [`consensus_plane`]'s dividing rule: one surface point in this many.
///
/// A plane is compared by its boundary points only when it puts at most that share more of the
/// clusters' surface points on the wrong side than the best plane does (at least one point).
const DIVIDE_SLACK_DIVISOR: usize = 50;

/// A boundary point of one view, with the mesh normal where its ray entered.
pub(super) struct BoundaryPoint {
    pub(super) point: DVec3,
    pub(super) view: usize,
    pub(super) normal: DVec3,
}

/// A fit and which input points it kept.
struct Trimmed {
    fitted: FittedZoneShape,
    kept: Vec<bool>,
}

type FitCall<'a> = dyn Fn(&BoundaryPoints) -> Result<FittedZoneShape, ZoneFitError> + 'a;

/// Fits, drops the points farther than `max(2.5 tol, 2 rms)` and fits again once.
fn fit_trimmed(points: &[BoundaryPoint], tol: f64, fit: &FitCall<'_>) -> Option<Trimmed> {
    let all = BoundaryPoints::from_points(points.iter().map(|p| p.point).collect());
    let first = fit(&all).ok()?;
    let threshold = (2.5 * tol).max(2.0 * first.rms_mm);
    let kept: Vec<bool> = first
        .per_point_residual
        .iter()
        .map(|r| r.abs() <= threshold)
        .collect();
    let count = kept.iter().filter(|k| **k).count();
    if count == points.len() || count < 6 {
        return Some(Trimmed {
            fitted: first,
            kept,
        });
    }
    let reduced = BoundaryPoints::from_points(
        points
            .iter()
            .zip(&kept)
            .filter(|(_, k)| **k)
            .map(|(p, _)| p.point)
            .collect(),
    );
    let second = fit(&reduced).ok()?;
    Some(Trimmed {
        fitted: second,
        kept,
    })
}

/// How many of the surface points of two clusters the plane `normal . p = offset` puts on the
/// side of their own cluster, for the better of the two ways round.
fn divides(normal: DVec3, offset: f64, sides: (&[DVec3], &[DVec3])) -> usize {
    let above = |points: &[DVec3]| points.iter().filter(|p| normal.dot(**p) > offset).count();
    let (first, second) = (above(sides.0), above(sides.1));
    let one_way = first + (sides.1.len() - second);
    let other_way = (sides.0.len() - first) + second;
    one_way.max(other_way)
}

/// The half space fitted to the plane that most of `points` agree on, among the planes that
/// divide the two clusters, with those points as the ones it keeps.
///
/// A boundary seen from several sides gives points in one plane. Color steps that belong to
/// no boundary (a stone with flat faces shows its other half in the faces near its rim) add
/// points elsewhere, and a least-squares plane through all of them follows neither. Every plane
/// through three of at most [`CONSENSUS_SAMPLE`] points, taken evenly from the list, is tried
/// in a fixed order.
///
/// The stray points of such faces lie in lines of their own, and a plane through one of those
/// lines and a part of the boundary can hold nearly as many points as the boundary's plane, or
/// more. It does not divide the stone the way the two clusters do, though. So a plane counts
/// only when at least `least` points lie within `tol` of it and it puts the surface points of
/// the clusters (`sides`, from `cluster_surface_points` in the suggestion module) on their own
/// sides about as well as the best plane tried ([`divides`], within one point in
/// [`DIVIDE_SLACK_DIVISOR`]); of those the one with the most points wins, the first of equals,
/// so the same points give the same plane.
/// Without surface points every plane divides equally well and the count alone decides.
/// `fit` then fits the half space to the points of the winner alone.
///
/// `None` when fewer than `least` points agree on any plane (or fewer than 3), when all of them
/// agree on the winner (the plain fit is that plane), or when the fit fails.
fn consensus_plane(
    points: &[BoundaryPoint],
    sides: (&[DVec3], &[DVec3]),
    tol: f64,
    least: usize,
    fit: &FitCall<'_>,
) -> Option<Trimmed> {
    let step = points.len().div_ceil(CONSENSUS_SAMPLE).max(1);
    let sample: Vec<DVec3> = points.iter().step_by(step).map(|p| p.point).collect();
    let within =
        |normal: DVec3, offset: f64, p: &BoundaryPoint| (normal.dot(p.point) - offset).abs() <= tol;
    let least = least.max(3);
    // Every plane enough points agree on: its points, how many surface points it puts on their
    // own side, and the plane.
    let mut planes: Vec<(usize, usize, DVec3, f64)> = Vec::new();
    for (i, first) in sample.iter().enumerate() {
        for (j, second) in sample.iter().enumerate().skip(i + 1) {
            for third in &sample[j + 1..] {
                let Some(normal) = (*second - *first).cross(*third - *first).try_normalize() else {
                    continue;
                };
                let offset = normal.dot(*first);
                let count = points.iter().filter(|&p| within(normal, offset, p)).count();
                if count >= least {
                    planes.push((count, divides(normal, offset, sides), normal, offset));
                }
            }
        }
    }
    let best_divide = planes.iter().map(|plane| plane.1).max()?;
    let slack = ((sides.0.len() + sides.1.len()) / DIVIDE_SLACK_DIVISOR).max(1);
    let mut best: Option<(usize, DVec3, f64)> = None;
    for &(count, divide, normal, offset) in &planes {
        if divide + slack >= best_divide && best.is_none_or(|(most, _, _)| count > most) {
            best = Some((count, normal, offset));
        }
    }
    let (count, normal, offset) = best?;
    if count == points.len() {
        return None;
    }
    let kept: Vec<bool> = points.iter().map(|p| within(normal, offset, p)).collect();
    let agreed = BoundaryPoints::from_points(
        points
            .iter()
            .zip(&kept)
            .filter(|(_, k)| **k)
            .map(|(p, _)| p.point)
            .collect(),
    );
    let fitted = fit(&agreed).ok()?;
    Some(Trimmed { fitted, kept })
}

/// The score of a candidate that kept the points flagged in `kept` (one flag for every boundary
/// point): see [`super::suggest::ZoneSuggestion::score`].
pub(super) fn candidate_score(kept: &[bool], rms: f64, tol: f64, prior: f64) -> f64 {
    let inliers = kept.iter().filter(|k| **k).count();
    let inlier_fraction = inliers as f64 / kept.len() as f64;
    // The square is named so that the sum below stays a plain add (no fused multiply-add: the
    // scores are the same bits as before).
    let ratio_squared = (rms / tol).powi(2);
    inlier_fraction / (1.0 + ratio_squared) * prior
}

/// The half space of a pair of clusters: its shape, the residual RMS of the points it keeps
/// (mm) and which points those are.
///
/// It is the half space through all the points, fitted and trimmed once ([`fit_trimmed`]). When
/// that plane fits worse than `tol`, the plane most of the points agree on is fitted as well
/// ([`consensus_plane`], which needs `least` points and reads the surface points of the two
/// clusters, `sides`), and the one with the better score is returned. `toward` is a point on the
/// zone's side of the boundary.
pub(super) fn half_space_candidate(
    points: &[BoundaryPoint],
    toward: Option<DVec3>,
    sides: (&[DVec3], &[DVec3]),
    tol: f64,
    least: usize,
) -> Option<(ZoneShape, f64, Vec<bool>)> {
    let half_space = |bp: &BoundaryPoints| fit_half_space(bp, toward);
    let plain = fit_trimmed(points, tol, &half_space);
    let agreed = if plain.as_ref().is_some_and(|t| t.fitted.rms_mm <= tol) {
        None
    } else {
        consensus_plane(points, sides, tol, least, &half_space)
    };
    let score = |t: &Trimmed| candidate_score(&t.kept, t.fitted.rms_mm, tol, 1.0);
    let chosen = match (plain, agreed) {
        (Some(all), Some(most)) => Some(if score(&most) > score(&all) {
            most
        } else {
            all
        }),
        (all, most) => all.or(most),
    };
    chosen.map(|t| (t.fitted.shape, t.fitted.rms_mm, t.kept))
}

fn mean_point(points: &[DVec3]) -> Option<DVec3> {
    if points.is_empty() {
        return None;
    }
    let mut sum = DVec3::ZERO;
    for p in points {
        sum += *p;
    }
    Some(sum / points.len() as f64)
}

/// The mean distance of `points` from the axis of a cylinder or prism, if `shape` is one.
fn mean_axis_distance(shape: &ZoneShape, points: &[DVec3]) -> Option<(f64, f64)> {
    let (axis_point, axis_dir, radius) = match shape {
        ZoneShape::CoaxialCylinder {
            axis_point,
            axis_dir,
            r_out,
            ..
        }
        | ZoneShape::CoaxialPrism {
            axis_point,
            axis_dir,
            r_out,
            ..
        } => (*axis_point, *axis_dir, *r_out),
        _ => return None,
    };
    if points.is_empty() {
        return None;
    }
    let mean = points
        .iter()
        .map(|p| {
            let q = *p - axis_point;
            (q - axis_dir * q.dot(axis_dir)).length()
        })
        .sum::<f64>()
        / points.len() as f64;
    Some((mean, radius))
}

/// The unit normal of the boundary surface of `shape` through `p`, for the shapes a suggestion
/// can have.
fn boundary_normal(shape: &ZoneShape, p: DVec3) -> Option<DVec3> {
    match shape {
        ZoneShape::HalfSpace { normal, .. } => Some(*normal),
        ZoneShape::CoaxialCylinder {
            axis_point,
            axis_dir,
            ..
        } => {
            let q = p - *axis_point;
            (q - *axis_dir * q.dot(*axis_dir)).try_normalize()
        }
        ZoneShape::CoaxialPrism {
            axis_point,
            axis_dir,
            n_sides,
            phase,
            ..
        } => {
            let q = p - *axis_point;
            let across = q - *axis_dir * q.dot(*axis_dir);
            let (u, v) = axis_reference(*axis_dir);
            polygon_normals(*n_sides, *phase, u, v)
                .into_iter()
                .max_by(|a, b| across.dot(*a).total_cmp(&across.dot(*b)))
        }
        _ => None,
    }
}

/// Whether the boundary surface of `shape` is tangent to the mesh surface at most of the points
/// it kept: the boundary then follows the stone's skin instead of dividing the inside.
pub(super) fn lies_in_skin(shape: &ZoneShape, points: &[BoundaryPoint], kept: &[bool]) -> bool {
    let mut inliers = 0_usize;
    let mut tangent = 0_usize;
    for (p, keep) in points.iter().zip(kept) {
        if !*keep {
            continue;
        }
        inliers += 1;
        if boundary_normal(shape, p.point).is_some_and(|n| n.dot(p.normal).abs() >= SKIN_COSINE) {
            tangent += 1;
        }
    }
    inliers > 0 && tangent as f64 > SKIN_SHARE * inliers as f64
}

pub(super) struct Candidate {
    pub(super) shape: ZoneShape,
    pub(super) rms: f64,
    pub(super) kept: Vec<bool>,
    pub(super) prior: f64,
}

/// The candidate shapes of one pair of clusters. `surface` holds the surface points of the two
/// clusters, the target's first.
pub(super) fn candidates(
    points: &[BoundaryPoint],
    surface: (&[DVec3], &[DVec3]),
    mesh_scale: f64,
    tol: f64,
    options: &SuggestOptions,
) -> Vec<Candidate> {
    let mut out = Vec::new();
    let target_points = surface.0;
    let toward = mean_point(target_points);
    if let Some((shape, rms, kept)) =
        half_space_candidate(points, toward, surface, tol, options.min_boundary_points)
    {
        out.push(Candidate {
            shape,
            rms,
            kept,
            prior: 1.0,
        });
    }
    let radial = |sides: Option<u32>, prior: f64, out: &mut Vec<Candidate>| {
        let fit_with = |role: RadialRole| {
            move |bp: &BoundaryPoints| {
                sides.map_or_else(
                    || fit_cylinder(bp, options.c_axis, role),
                    |n| fit_prism(bp, n, options.c_axis, role),
                )
            }
        };
        let all = BoundaryPoints::from_points(points.iter().map(|p| p.point).collect());
        let Ok(first) = fit_with(RadialRole::Core)(&all) else {
            return;
        };
        let Some((mean_distance, radius)) = mean_axis_distance(&first.shape, target_points) else {
            return;
        };
        if !(radius.is_finite() && radius < 20.0 * mesh_scale) {
            return;
        }
        let margin = 2.0 * mesh_scale;
        let role = if mean_distance <= radius {
            RadialRole::Core
        } else {
            RadialRole::Beyond {
                r_out: radius + margin,
            }
        };
        let fit = fit_with(role);
        if let Some(t) = fit_trimmed(points, tol, &fit) {
            out.push(Candidate {
                shape: t.fitted.shape,
                rms: t.fitted.rms_mm,
                kept: t.kept,
                prior,
            });
        }
    };
    if options.try_cylinder {
        radial(None, 0.9, &mut out);
    }
    for &n in &options.prism_sides {
        radial(Some(n), 0.85, &mut out);
    }
    // Surface-entry points lie on the mesh by construction, so a boundary that is tangent to the
    // mesh there only describes the skin. (A leg midpoint lies inside the stone: no such test.)
    if options.back_projection == BackProjection::SurfaceEntry {
        out.retain(|c| !lies_in_skin(&c.shape, points, &c.kept));
    }
    out
}
