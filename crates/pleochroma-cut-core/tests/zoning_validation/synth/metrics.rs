//! The boundary error metrics of the zoning validation: fitted planes and prisms against the truth.

use std::f64::consts::{PI, TAU};

use glam::{DVec2, DVec3};

use super::WATERMELON_APOTHEM_MM;

// ---------------------------------------------------------------------------------------------
// Boundary error metrics
// ---------------------------------------------------------------------------------------------

/// The largest distance, over a grid of points of the TRUE plane `normal . p = offset` inside
/// the stone (`extent_mm` half width), from the fitted half space. Millimetres.
#[must_use]
pub fn plane_error_mm(
    fitted_normal: DVec3,
    fitted_offset: f64,
    true_normal: DVec3,
    true_offset: f64,
    extent_mm: f64,
) -> f64 {
    let normal = true_normal.normalize();
    let axis_a = normal.any_orthonormal_vector();
    let axis_b = normal.cross(axis_a);
    let fitted = fitted_normal.normalize();
    let mut worst = 0.0_f64;
    for i in -2..=2 {
        for j in -2..=2 {
            let point = normal * true_offset
                + axis_a * (extent_mm * f64::from(i) / 2.0)
                + axis_b * (extent_mm * f64::from(j) / 2.0);
            worst = worst.max((fitted.dot(point) - fitted_offset).abs());
        }
    }
    worst
}

/// The distance of `p` from the segment `a` to `b`.
fn segment_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_squared().max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// The largest distance of points of the three true faces of the trigonal prism (axis Z,
/// apothem [`WATERMELON_APOTHEM_MM`], phase 0) from the outline of the fitted regular prism: the
/// finite sides of its cross-section, not the planes extended past its corners. `axis_point`,
/// `axis_dir`, `r_out` and `phase` are the fitted parameters, `sides` its side count; the angle
/// reference is the kernels' rule (X, or Y when the axis is within 0.9 of X). Millimetres.
#[must_use]
pub fn prism_error_mm(
    axis_point: DVec3,
    axis_dir: DVec3,
    sides: u32,
    r_out: f64,
    phase: f64,
    extent_z_mm: f64,
) -> f64 {
    let axis = axis_dir.normalize();
    let reference = if axis.x.abs() > 0.9 {
        DVec3::Y
    } else {
        DVec3::X
    };
    let tangent_u = (reference - axis * reference.dot(axis)).normalize();
    let tangent_v = axis.cross(tangent_u);
    // The sides' normals are at `phase + 2 pi k / n` with the apothem `r_out`, so the corners lie
    // between them at the circumradius `r_out / cos(pi / n)`.
    let corner_radius = r_out / (PI / f64::from(sides)).cos();
    let corners: Vec<DVec2> = (0..sides)
        .map(|k| {
            let angle = phase + TAU * (f64::from(k) + 0.5) / f64::from(sides);
            DVec2::new(angle.cos(), angle.sin()) * corner_radius
        })
        .collect();
    let in_section = |point: DVec3| {
        let q = point - axis_point;
        DVec2::new(q.dot(tangent_u), q.dot(tangent_v))
    };
    let mut worst = 0.0_f64;
    for k in 0..3 {
        let angle = TAU * f64::from(k) / 3.0;
        let normal = DVec3::X * angle.cos() + DVec3::Y * angle.sin();
        let tangent = DVec3::Z.cross(normal);
        for i in -2..=2 {
            for j in -2..=2 {
                let point = normal * WATERMELON_APOTHEM_MM
                    + tangent * (0.5 * f64::from(i))
                    + DVec3::Z * (extent_z_mm * f64::from(j) / 2.0);
                let p = in_section(point);
                let nearest = (0..corners.len())
                    .map(|c| segment_distance(p, corners[c], corners[(c + 1) % corners.len()]))
                    .fold(f64::INFINITY, f64::min);
                worst = worst.max(nearest);
            }
        }
    }
    worst
}
