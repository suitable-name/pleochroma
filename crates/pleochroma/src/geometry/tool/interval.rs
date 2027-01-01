//! Closed-form intervals of convex cutter pieces. The CPU keeps unrounded
//! parameters through the CSG walk, including positive gaps below one f32 ulp.

use glam::DVec3;

type Interval = (f64, f64);

/// Solve a local polynomial a t² + 2 b t + c. The product residuals decide
/// the discriminant when the leading products cancel at grazing incidence.
fn quadratic_roots(lead: f64, mid: f64, tail: f64) -> Option<Interval> {
    let square = mid * mid;
    let product = lead * tail;
    let disc = (square - product) + (mid.mul_add(mid, -square) - lead.mul_add(tail, -product));
    if disc <= 0.0 {
        return None;
    }
    let stable = -(mid + disc.sqrt().copysign(mid));
    let (first, second) = (stable / lead, tail / stable);
    Some((first.min(second), first.max(second)))
}

fn dot(x: DVec3, y: DVec3) -> f64 {
    x.x.mul_add(y.x, x.y.mul_add(y.y, x.z * y.z))
}

pub(super) const fn at(o: DVec3, dir: DVec3, t: f64) -> DVec3 {
    DVec3::new(
        dir.x.mul_add(t, o.x),
        dir.y.mul_add(t, o.y),
        dir.z.mul_add(t, o.z),
    )
}

fn sphere_gap(near: DVec3, radius: f64) -> f64 {
    let squared = near.length_squared();
    let gap = radius.mul_add(radius, -squared);
    if gap.abs() > 8.0 * f64::EPSILON * squared {
        return gap;
    }
    // Subtract the individual square residuals and use a compensated sum.
    // This resolves cancellation in the local radius comparison.
    let mut total = 0.0_f64;
    let mut residual = 0.0_f64;
    for (x, sign) in [
        (radius, 1.0),
        (near.x, -1.0),
        (near.y, -1.0),
        (near.z, -1.0),
    ] {
        let square = x * x;
        let term = sign * square;
        let sum = total + term;
        let over = sum - total;
        // Compensated sum: the square residual is rounded before it joins the running error.
        let square_error = sign * x.mul_add(x, -square);
        residual += (total - (sum - over)) + (term - over) + square_error;
        total = sum;
    }
    total + residual
}

pub(super) fn ball_interval(o: DVec3, dir: DVec3, radius: f32) -> Option<Interval> {
    let a = dot(dir, dir);
    if a == 0.0 {
        return None;
    }
    let offset = -dot(o, dir) / a;
    let near = at(o, dir, offset);
    let radius = f64::from(radius);
    let gap = sphere_gap(near, radius);
    if gap <= 0.0 {
        return None;
    }
    let half = (gap / a).sqrt();
    Some((offset - half, offset + half))
}

/// Range inside the axial slab. A small nonzero component can still cross it.
fn cap_range(z0: f64, dz: f64, hl: f64) -> Option<Interval> {
    if dz == 0.0 {
        return (z0.abs() <= hl).then_some((f64::NEG_INFINITY, f64::INFINITY));
    }
    let t1 = (-hl - z0) / dz;
    let t2 = (hl - z0) / dz;
    Some((t1.min(t2), t1.max(t2)))
}

fn clip(lo: f64, hi: f64, (s0, s1): Interval) -> Option<Interval> {
    let l = lo.max(s0);
    let h = hi.min(s1);
    (l < h).then_some((l, h))
}

fn radial_range(lead: f64, mid: f64, tail: f64, caps: Interval) -> Option<Interval> {
    if lead == 0.0 {
        if mid == 0.0 {
            return (tail < 0.0).then_some(caps);
        }
        let root = -tail / (2.0 * mid);
        return if mid > 0.0 {
            clip(f64::NEG_INFINITY, root, caps)
        } else {
            clip(root, f64::INFINITY, caps)
        };
    }
    let Some((lo, hi)) = quadratic_roots(lead, mid, tail) else {
        return (lead < 0.0).then_some(caps);
    };
    if lead > 0.0 {
        return clip(lo, hi, caps);
    }
    // Outside the roots of the double cone. The physical nappe is bounded
    // by the nonnegative end radii, so at most one open span survives.
    match (
        clip(f64::NEG_INFINITY, lo, caps),
        clip(hi, f64::INFINITY, caps),
    ) {
        (Some(below), Some(above)) => Some(if below.1 - below.0 >= above.1 - above.0 {
            below
        } else {
            above
        }),
        (below, above) => below.or(above),
    }
}

pub(super) fn frustum_interval(
    o: DVec3,
    dir: DVec3,
    axis: DVec3,
    hl: f64,
    r0: f32,
    r1: f32,
) -> Option<Interval> {
    let (r0, r1) = (f64::from(r0), f64::from(r1));
    let (z0, dz) = (dot(o, axis), dot(dir, axis));
    let (lo, hi) = cap_range(z0, dz, hl)?;
    let radial = at(o, axis, -z0);
    let motion = at(dir, axis, -dz);
    let speed_sq = dot(motion, motion);
    // Recenter inside the physical nappe, near the smallest radial coordinate.
    let offset = if speed_sq > 0.0 {
        (-dot(radial, motion) / speed_sq).clamp(lo, hi)
    } else if dz != 0.0 {
        -z0 / dz
    } else {
        0.0
    };
    let closest = at(radial, motion, offset);
    let local_z = dz.mul_add(offset, z0).clamp(-hl, hl);
    let slope = (r1 - r0) / (2.0 * hl);
    let radius = slope.mul_add(local_z, f64::midpoint(r0, r1));
    let rate = slope * dz;
    let lead = rate.mul_add(-rate, speed_sq);
    let mid = rate.mul_add(-radius, dot(closest, motion));
    let tail = radius.mul_add(-radius, dot(closest, closest));
    let (entry, exit) = radial_range(lead, mid, tail, (lo - offset, hi - offset))?;
    Some((entry + offset, exit + offset))
}

/// A wedge: the straight part of a stadium-section sweep, described by its frame
/// (centre, axis, sweep direction), half-length, half-stroke and the two end radii.
#[derive(Clone, Copy)]
pub(super) struct WedgeShape {
    pub axis: DVec3,
    pub dir: DVec3,
    pub half_length: f64,
    pub stroke: f64,
    pub r0: f32,
    pub r1: f32,
}

pub(super) fn wedge_interval(o: DVec3, ray_dir: DVec3, wedge: WedgeShape) -> Option<Interval> {
    let WedgeShape {
        axis,
        dir,
        half_length,
        stroke,
        r0,
        r1,
    } = wedge;
    let side_dir = axis.cross(dir);
    let (r0, r1) = (f64::from(r0), f64::from(r1));
    let slope = (r1 - r0) / (2.0 * half_length);
    let rm = f64::midpoint(r0, r1);
    // `(normal, offset)` with `normal . (x - c) + offset <= 0` inside; normals
    // are deliberately not normalised, the slab method only needs ratios.
    let faces = [
        (axis, -half_length),
        (-axis, -half_length),
        (dir, -stroke),
        (-dir, -stroke),
        (side_dir - axis * slope, -rm),
        (-side_dir - axis * slope, -rm),
    ];
    let mut t_near = f64::NEG_INFINITY;
    let mut t_far = f64::INFINITY;
    for (n, e) in faces {
        let denom = dot(n, ray_dir);
        let side = dot(n, o) + e;
        if denom != 0.0 {
            let t = -side / denom;
            if denom < 0.0 {
                t_near = t_near.max(t);
            } else {
                t_far = t_far.min(t);
            }
        } else if side > 0.0 {
            return None;
        }
    }
    (t_near < t_far).then_some((t_near, t_far))
}
