//! Cylinder and prism fits of the primitive fits.

use std::f64::consts::TAU;

use glam::{DQuat, DVec3};
use pleochroma::optics::zoning::{MAX_PRISM_SIDES, MIN_PRISM_SIDES, ZoneShape};

use super::{
    BoundaryPoints, FittedZoneShape, ZoneFitError, check_points, finish, lovo_rms, unit_axis,
};
use crate::rough_plan::colour_fit::zones::geometry::{
    angle_in, axis_reference, canonical_dir, extent, gauge, least_squares, pca, polygon_normals,
    rms,
};

// ---------------------------------------------------------------------------------------------
// Cylinder and prism
// ---------------------------------------------------------------------------------------------

/// Which side of the fitted boundary the zone lies on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RadialRole {
    /// The zone is inside the boundary: a rod (`r_in = 0`, `r_out` = the fitted radius).
    Core,
    /// The zone is outside the boundary: `r_in` = the fitted radius, `r_out` as given (it must
    /// exceed the fitted radius).
    Beyond {
        /// The outer radius, mm.
        r_out: f64,
    },
}

#[derive(Clone, Copy)]
enum Radial {
    Cylinder,
    Prism { sides: u32 },
}

struct RadialFit {
    axis_point: DVec3,
    axis_dir: DVec3,
    /// The radius of a cylinder or the apothem of a prism.
    radius: f64,
    /// The prism phase in the reference frame of `axis_dir` (0 for a cylinder).
    phase: f64,
    residuals: Vec<f64>,
    /// Whether the Gauss-Newton run stopped on its tolerance.
    converged: bool,
}

/// The phase (within one period) whose polygon gauge is the most constant over the points, and
/// the mean gauge there (a start apothem).
fn best_phase(
    points: &[DVec3],
    centre: DVec3,
    axis: DVec3,
    e1: DVec3,
    e2: DVec3,
    sides: u32,
) -> (f64, f64) {
    const GRID: usize = 36;
    let period = TAU / f64::from(sides);
    let mut best = (f64::INFINITY, 0.0, 0.0);
    for m in 0..GRID {
        let psi = period * m as f64 / GRID as f64;
        let normals = polygon_normals(sides, psi, e1, e2);
        let gauges: Vec<f64> = points
            .iter()
            .map(|p| {
                let q = *p - centre;
                gauge(&normals, q - axis * q.dot(axis))
            })
            .collect();
        let mean = gauges.iter().sum::<f64>() / gauges.len() as f64;
        let var: f64 = gauges.iter().map(|g| (g - mean) * (g - mean)).sum();
        if var < best.0 {
            best = (var, psi, mean);
        }
    }
    (best.1, best.2)
}

fn radial_from_start(
    points: &[DVec3],
    kind: Radial,
    d0: DVec3,
    axis_fixed: bool,
    c0: DVec3,
    scale: f64,
) -> Option<RadialFit> {
    let (e1, e2) = axis_reference(d0);
    let (psi0, radius0) = match kind {
        Radial::Cylinder => {
            let mut sum = 0.0;
            for p in points {
                let q = *p - c0;
                sum += (q - d0 * q.dot(d0)).length();
            }
            (0.0, sum / points.len() as f64)
        }
        Radial::Prism { sides } => best_phase(points, c0, d0, e1, e2, sides),
    };
    if !(radius0.is_finite() && radius0 > 1e-9 * scale) {
        return None;
    }
    let prism = matches!(kind, Radial::Prism { .. });
    let mut free: Vec<usize> = vec![0, 1];
    if !axis_fixed {
        free.push(2);
        free.push(3);
    }
    free.push(4);
    if prism {
        free.push(5);
    }
    // Parameters: shift s, t of the axis point along e1, e2; tilt a, b of the axis; radius; phase.
    let base = [0.0, 0.0, 0.0, 0.0, radius0, psi0];
    let x0: Vec<f64> = free.iter().map(|&i| base[i]).collect();
    let steps: Vec<f64> = free
        .iter()
        .map(|&i| {
            if matches!(i, 0 | 1 | 4) {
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
    let geometry = |full: &[f64; 6]| -> (DVec3, DVec3) {
        let d = (d0 + e1 * full[2] + e2 * full[3]).normalize();
        let c = c0 + e1 * full[0] + e2 * full[1];
        (d, c)
    };
    let residuals = |x: &[f64], out: &mut Vec<f64>| {
        out.clear();
        let full = expand(x);
        let (d, c) = geometry(&full);
        match kind {
            Radial::Cylinder => {
                for p in points {
                    let q = *p - c;
                    out.push((q - d * q.dot(d)).length() - full[4]);
                }
            }
            Radial::Prism { sides } => {
                let rot = DQuat::from_rotation_arc(d0, d);
                let normals = polygon_normals(sides, full[5], rot * e1, rot * e2);
                for p in points {
                    let q = *p - c;
                    out.push(gauge(&normals, q - d * q.dot(d)) - full[4]);
                }
            }
        }
    };
    let sol = least_squares(&x0, points.len(), &steps, 60, &residuals);
    let full = expand(&sol.x);
    let (d, c) = geometry(&full);
    let radius = full[4];
    if !(radius.is_finite() && radius > 1e-9 * scale && d.is_finite() && c.is_finite()) {
        return None;
    }
    let mut res = Vec::with_capacity(points.len());
    residuals(&sol.x, &mut res);
    let axis_dir = if axis_fixed { d } else { canonical_dir(d) };
    let axis_point = c + d * (c0 - c).dot(d);
    let phase = match kind {
        Radial::Cylinder => 0.0,
        Radial::Prism { sides } => {
            let rot = DQuat::from_rotation_arc(d0, d);
            let n0 = polygon_normals(sides, full[5], rot * e1, rot * e2)[0];
            let (u, v) = axis_reference(axis_dir);
            angle_in(n0, u, v).rem_euclid(TAU / f64::from(sides))
        }
    };
    Some(RadialFit {
        axis_point,
        axis_dir,
        radius,
        phase,
        residuals: res,
        converged: sol.converged,
    })
}

/// The smallest PCA eigenvalue of a point set, as a fraction of the middle one, below which the
/// points count as lying in one plane. Their spread out of the plane is then at most a tenth of
/// the spread within it, which is the size of a click's noise on a marked outline.
const COPLANAR_RATIO: f64 = 1e-2;

fn radial_fit(
    points: &[DVec3],
    kind: Radial,
    fixed_axis: Option<DVec3>,
) -> Result<RadialFit, ZoneFitError> {
    let fixed = unit_axis(fixed_axis)?;
    let free_axis_extra: usize = if fixed.is_some() { 4 } else { 6 };
    let needed = free_axis_extra + usize::from(matches!(kind, Radial::Prism { .. }));
    check_points(points, needed)?;
    let p = pca(points);
    let scale = extent(points).max(1e-9);
    // Points that lie in one plane do not determine the tilt of a free axis: the radial distance
    // depends on it only at second order, so the fit would take the tilt from the noise. The
    // axis is then the plane's normal, as if it had been given.
    let fixed =
        if fixed.is_none() && p.values[1] > 0.0 && p.values[0] <= COPLANAR_RATIO * p.values[1] {
            Some(canonical_dir(p.vectors[0]))
        } else {
            fixed
        };
    let starts: Vec<DVec3> = fixed.map_or_else(
        || vec![p.vectors[2], p.vectors[1], p.vectors[0]],
        |a| vec![a],
    );
    let mut best: Option<(f64, RadialFit)> = None;
    for d0 in starts {
        if let Some(fit) = radial_from_start(points, kind, d0, fixed.is_some(), p.centroid, scale) {
            let r = rms(&fit.residuals);
            if best.as_ref().is_none_or(|(b, _)| r < *b) {
                best = Some((r, fit));
            }
        }
    }
    best.map(|(_, f)| f).ok_or(ZoneFitError::Degenerate(
        "the fit did not reach a usable radius",
    ))
}

fn cylinder_shape(fit: &RadialFit, role: RadialRole) -> Result<ZoneShape, ZoneFitError> {
    let (r_in, r_out) = match role {
        RadialRole::Core => (0.0, fit.radius),
        RadialRole::Beyond { r_out } => {
            if !(r_out.is_finite() && r_out > fit.radius) {
                return Err(ZoneFitError::Degenerate(
                    "the outer radius must exceed the fitted radius",
                ));
            }
            (fit.radius, r_out)
        }
    };
    Ok(ZoneShape::CoaxialCylinder {
        axis_point: fit.axis_point,
        axis_dir: fit.axis_dir,
        r_in,
        r_out,
    })
}

fn prism_shape(fit: &RadialFit, sides: u32, role: RadialRole) -> Result<ZoneShape, ZoneFitError> {
    let (r_in, r_out) = match role {
        RadialRole::Core => (0.0, fit.radius),
        RadialRole::Beyond { r_out } => {
            if !(r_out.is_finite() && r_out > fit.radius) {
                return Err(ZoneFitError::Degenerate(
                    "the outer apothem must exceed the fitted apothem",
                ));
            }
            (fit.radius, r_out)
        }
    };
    Ok(ZoneShape::CoaxialPrism {
        axis_point: fit.axis_point,
        axis_dir: fit.axis_dir,
        n_sides: sides,
        r_in,
        r_out,
        phase: fit.phase,
    })
}

/// The residual of a point against the boundary a radial shape was fitted to (`r_out` for a
/// core, `r_in` for a zone beyond).
fn radial_residual(shape: &ZoneShape, core: bool, p: DVec3) -> f64 {
    match shape {
        ZoneShape::CoaxialCylinder {
            axis_point,
            axis_dir,
            r_in,
            r_out,
        } => {
            let q = p - *axis_point;
            (q - *axis_dir * q.dot(*axis_dir)).length() - if core { *r_out } else { *r_in }
        }
        ZoneShape::CoaxialPrism {
            axis_point,
            axis_dir,
            n_sides,
            r_in,
            r_out,
            phase,
        } => {
            let (u, v) = axis_reference(*axis_dir);
            let normals = polygon_normals(*n_sides, *phase, u, v);
            let q = p - *axis_point;
            gauge(&normals, q - *axis_dir * q.dot(*axis_dir)) - if core { *r_out } else { *r_in }
        }
        _ => f64::NAN,
    }
}

/// Fits a cylinder (round watermelon, rod or tube wall) to points on one of its surfaces.
///
/// With `fixed_axis` (for instance the crystal's c axis) only the axis position and the radius
/// are fitted. `role` says whether the zone is inside or outside the boundary the points mark.
/// Without it, points in one plane (an outline marked on one end face) give the axis along the
/// plane's normal; pass the crystal axis when it is known and the outline is not square to it.
///
/// # Errors
///
/// [`ZoneFitError`] for too few points (6, or 4 with a fixed axis), a bad axis, or a fit that does
/// not reach a positive radius.
pub fn fit_cylinder(
    points: &BoundaryPoints,
    fixed_axis: Option<DVec3>,
    role: RadialRole,
) -> Result<FittedZoneShape, ZoneFitError> {
    let main = radial_fit(&points.points, Radial::Cylinder, fixed_axis)?;
    let shape = cylinder_shape(&main, role)?;
    let core = matches!(role, RadialRole::Core);
    let fit = move |sets: &[Vec<DVec3>]| -> Option<ZoneShape> {
        radial_fit(&sets[0], Radial::Cylinder, fixed_axis)
            .ok()
            .and_then(|f| cylinder_shape(&f, role).ok())
    };
    let measure = move |shape: &ZoneShape, sets: &[Vec<DVec3>]| -> f64 {
        let r: Vec<f64> = sets[0]
            .iter()
            .map(|p| radial_residual(shape, core, *p))
            .collect();
        rms(&r)
    };
    let lovo = lovo_rms(&[points], &fit, &measure);
    Ok(finish(shape, main.residuals, lovo, main.converged))
}

/// Fits a regular prism around an axis (trigonal or hexagonal watermelon) to points on one of its
/// side faces: the apothem and the phase, and the axis unless it is fixed.
///
/// `sides` is 3 to 12 (3 or 6 by crystal habit). `phase` of the result is measured from the
/// axis reference direction of the kernels, reduced to one period. Without a fixed axis, points
/// in one plane give the axis along the plane's normal.
///
/// # Errors
///
/// [`ZoneFitError`] for a bad side count, too few points (7, or 5 with a fixed axis), a bad axis,
/// or a fit that does not reach a positive apothem.
pub fn fit_prism(
    points: &BoundaryPoints,
    sides: u32,
    fixed_axis: Option<DVec3>,
    role: RadialRole,
) -> Result<FittedZoneShape, ZoneFitError> {
    if !(MIN_PRISM_SIDES..=MAX_PRISM_SIDES).contains(&sides) {
        return Err(ZoneFitError::BadSideCount(sides));
    }
    let kind = Radial::Prism { sides };
    let main = radial_fit(&points.points, kind, fixed_axis)?;
    let shape = prism_shape(&main, sides, role)?;
    let core = matches!(role, RadialRole::Core);
    let fit = move |sets: &[Vec<DVec3>]| -> Option<ZoneShape> {
        radial_fit(&sets[0], kind, fixed_axis)
            .ok()
            .and_then(|f| prism_shape(&f, sides, role).ok())
    };
    let measure = move |shape: &ZoneShape, sets: &[Vec<DVec3>]| -> f64 {
        let r: Vec<f64> = sets[0]
            .iter()
            .map(|p| radial_residual(shape, core, *p))
            .collect();
        rms(&r)
    };
    let lovo = lovo_rms(&[points], &fit, &measure);
    Ok(finish(shape, main.residuals, lovo, main.converged))
}
