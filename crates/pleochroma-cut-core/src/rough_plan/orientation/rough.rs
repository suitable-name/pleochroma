//! Defining the rough's crystal orientation.
//!
//! The orientation lives on `RoughModel::orientation` (`None` is Unknown) as a
//! [`CrystalOrientation`] in the ROUGH frame (mm): the tilt is measured from the rough's `+Y`
//! axis, the azimuth from `+X` toward `+Z`, the same convention as a stone's own axis. These
//! functions turn what the cutter points at into that orientation; the window stores it (one
//! undo step) with the rest of the model.
//!
//! - [`align_to_face`]: the normal of a face the cutter clicked.
//! - [`align_to_edge`]: the line through two points.
//! - [`fit_to_crystal_length`]: the principal axis of the rough's points (a crystal is usually
//!   longest along its axis), with how confident that is.
//! - [`orientation_from_color_zones`]: the axis of a coaxial color zone the rough color fit
//!   found (a cylinder or prism around the crystal axis).
//!
//! A line has no direction: the canonical axis keeps the upper hemisphere, so a face normal
//! and its opposite give the same orientation. The Second Axis turn, when given, is kept as it
//! is (a turn is relative to the material's own completion for the new axis).

use glam::DVec3;
use pleochroma::optics::zoning::{ZoneShape, ZonedAbsorption};

use crate::{
    crystal_axis::{CrystalAxis, CrystalOrientation},
    rough_plan::{RoughBase, RoughModel},
};

/// The orientation whose Crystal Axis runs along `direction`, `None` for a zero or non-finite
/// vector.
fn orientation_along(direction: DVec3, second_turn_deg: Option<f64>) -> Option<CrystalOrientation> {
    if !direction.is_finite() || direction.length_squared() <= 0.0 {
        return None;
    }
    let axis = CrystalAxis::from_direction(direction);
    Some(CrystalOrientation::from_angles(
        axis.tilt_deg(),
        axis.azimuth_deg(),
        second_turn_deg,
    ))
}

/// Align to Face: the Crystal Axis along the normal of a face (rough frame). `None` for a
/// normal that is zero or not finite.
#[must_use]
pub fn align_to_face(normal: [f64; 3], second_turn_deg: Option<f64>) -> Option<CrystalOrientation> {
    orientation_along(DVec3::from_array(normal), second_turn_deg)
}

/// Align to Edge: the Crystal Axis along the line from `from` to `to` (rough frame, mm). `None`
/// when the two points coincide or are not finite.
#[must_use]
pub fn align_to_edge(
    from: [f64; 3],
    to: [f64; 3],
    second_turn_deg: Option<f64>,
) -> Option<CrystalOrientation> {
    orientation_along(
        DVec3::from_array(to) - DVec3::from_array(from),
        second_turn_deg,
    )
}

/// The orientation a Fit to Crystal Length found and how far to trust it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrystalLengthFit {
    /// The orientation along the points' longest direction.
    pub orientation: CrystalOrientation,
    /// How much longer the longest direction is than the next, `0` (as long: no direction
    /// stands out) to `1` (a needle): `1 - second / first` of the variances.
    pub confidence: f64,
    /// The ratio of the spread (standard deviation) along the longest direction to the spread
    /// along the next, at least `1`.
    pub elongation: f64,
}

/// The eigenvalues (descending) and unit eigenvectors of the symmetric matrix `source`, by
/// Jacobi rotations (fixed sweeps, no randomness: the same input gives the same answer).
fn eigen_symmetric(source: [[f64; 3]; 3]) -> ([f64; 3], [DVec3; 3]) {
    let mut matrix = source;
    let mut vectors = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let scale =
        (matrix[0][0].abs() + matrix[1][1].abs() + matrix[2][2].abs()).max(f64::MIN_POSITIVE);
    for _ in 0..64 {
        let (mut row_p, mut row_q, mut largest) = (0, 1, matrix[0][1].abs());
        if matrix[0][2].abs() > largest {
            (row_p, row_q, largest) = (0, 2, matrix[0][2].abs());
        }
        if matrix[1][2].abs() > largest {
            (row_p, row_q, largest) = (1, 2, matrix[1][2].abs());
        }
        if largest <= 1e-15 * scale {
            break;
        }
        let theta = (matrix[row_q][row_q] - matrix[row_p][row_p]) / (2.0 * matrix[row_p][row_q]);
        let tangent = theta.signum() / (theta.abs() + theta.mul_add(theta, 1.0).sqrt());
        let cosine = 1.0 / tangent.mul_add(tangent, 1.0).sqrt();
        let sine = tangent * cosine;
        let (app, aqq, apq) = (
            matrix[row_p][row_p],
            matrix[row_q][row_q],
            matrix[row_p][row_q],
        );
        matrix[row_p][row_p] = tangent.mul_add(-apq, app);
        matrix[row_q][row_q] = tangent.mul_add(apq, aqq);
        matrix[row_p][row_q] = 0.0;
        matrix[row_q][row_p] = 0.0;
        let other = 3 - row_p - row_q;
        let (arp, arq) = (matrix[other][row_p], matrix[other][row_q]);
        matrix[other][row_p] = sine.mul_add(-arq, cosine * arp);
        matrix[row_p][other] = matrix[other][row_p];
        matrix[other][row_q] = cosine.mul_add(arq, sine * arp);
        matrix[row_q][other] = matrix[other][row_q];
        for row in &mut vectors {
            let (vp, vq) = (row[row_p], row[row_q]);
            row[row_p] = sine.mul_add(-vq, cosine * vp);
            row[row_q] = cosine.mul_add(vq, sine * vp);
        }
    }
    let mut pairs: Vec<(f64, DVec3)> = (0..3)
        .map(|index| {
            (
                matrix[index][index],
                DVec3::new(vectors[0][index], vectors[1][index], vectors[2][index]),
            )
        })
        .collect();
    // Descending by eigenvalue; equal values keep their order (a stable sort).
    pairs.sort_by(|left, right| right.0.total_cmp(&left.0));
    (
        [pairs[0].0, pairs[1].0, pairs[2].0],
        [pairs[0].1, pairs[1].1, pairs[2].1],
    )
}

/// Fit to Crystal Length: the principal axis of `points`, with its confidence.
///
/// The points are the rough's corners or its mesh vertices, in the rough frame. `None` for fewer
/// than two points, a point that is not finite, or points with no spread.
#[must_use]
pub fn fit_to_crystal_length(
    points: &[DVec3],
    second_turn_deg: Option<f64>,
) -> Option<CrystalLengthFit> {
    if points.len() < 2 || points.iter().any(|p| !p.is_finite()) {
        return None;
    }
    let count = points.len() as f64;
    let centre = points.iter().copied().sum::<DVec3>() / count;
    let mut covariance = [[0.0_f64; 3]; 3];
    for point in points {
        let d = (*point - centre).to_array();
        for (i, row) in covariance.iter_mut().enumerate() {
            for (j, cell) in row.iter_mut().enumerate() {
                *cell = d[i].mul_add(d[j], *cell);
            }
        }
    }
    for row in &mut covariance {
        for cell in row {
            *cell /= count;
        }
    }
    crystal_length_of_covariance(covariance, second_turn_deg)
}

/// Fit to Crystal Length of a closed surface: the principal axis of the surface's second moments
/// over its triangles, each weighted by its area.
///
/// A scan has more vertices where its surface is detailed; weighting by area makes the axis
/// follow the shape. `None` for no triangles, a vertex that is not finite, or a surface with no
/// area or spread.
#[must_use]
pub fn fit_to_crystal_length_of_surface(
    vertices: &[DVec3],
    triangles: &[[u32; 3]],
    second_turn_deg: Option<f64>,
) -> Option<CrystalLengthFit> {
    let corners = |tri: &[u32; 3]| -> Option<[DVec3; 3]> {
        let get = |i: u32| vertices.get(i as usize).copied().filter(|p| p.is_finite());
        Some([get(tri[0])?, get(tri[1])?, get(tri[2])?])
    };
    let mut area_sum = 0.0;
    let mut first_moment = DVec3::ZERO;
    for tri in triangles {
        let [a, b, c] = corners(tri)?;
        let area = 0.5 * (b - a).cross(c - a).length();
        area_sum += area;
        first_moment += (a + b + c) * (area / 3.0);
    }
    if !(area_sum.is_finite() && area_sum > 0.0) {
        return None;
    }
    let centre = first_moment / area_sum;
    // The integral of d d^T over a triangle with corners d_i (relative to the centre) is
    // `area / 12 * (sum d_i d_i^T + s s^T)` with `s = sum d_i`.
    let mut covariance = [[0.0_f64; 3]; 3];
    for tri in triangles {
        let [a, b, c] = corners(tri)?.map(|p| (p - centre).to_array());
        let area = 0.5
            * (DVec3::from(b) - DVec3::from(a))
                .cross(DVec3::from(c) - DVec3::from(a))
                .length();
        let sum = [a[0] + b[0] + c[0], a[1] + b[1] + c[1], a[2] + b[2] + c[2]];
        for (i, row) in covariance.iter_mut().enumerate() {
            for (j, cell) in row.iter_mut().enumerate() {
                let moment = a[i].mul_add(
                    a[j],
                    b[i].mul_add(b[j], c[i].mul_add(c[j], sum[i] * sum[j])),
                );
                *cell = (area / 12.0).mul_add(moment, *cell);
            }
        }
    }
    for row in &mut covariance {
        for cell in row {
            *cell /= area_sum;
        }
    }
    crystal_length_of_covariance(covariance, second_turn_deg)
}

/// The fit of the principal axis of `covariance`.
fn crystal_length_of_covariance(
    covariance: [[f64; 3]; 3],
    second_turn_deg: Option<f64>,
) -> Option<CrystalLengthFit> {
    let (values, vectors) = eigen_symmetric(covariance);
    if !(values[0].is_finite() && values[0] > 1e-18) {
        return None;
    }
    let second = values[1].max(0.0);
    let orientation = orientation_along(vectors[0], second_turn_deg)?;
    Some(CrystalLengthFit {
        orientation,
        confidence: (1.0 - second / values[0]).clamp(0.0, 1.0),
        elongation: if second > 0.0 {
            (values[0] / second).sqrt()
        } else {
            f64::INFINITY
        },
    })
}

/// [`fit_to_crystal_length`] for a rough model.
///
/// Uses the vertices of an imported mesh (the true outline, never the vertices of an inclusion
/// inside it), else the corners of the base before the cuts. A block, cylinder or pebble uses
/// its base corners with or without inclusions, so adding one does not move the fitted axis.
/// `None` when it has no usable points.
#[must_use]
pub fn fit_to_crystal_length_of(
    model: &RoughModel,
    second_turn_deg: Option<f64>,
) -> Option<CrystalLengthFit> {
    if let RoughBase::Hull { .. } = model.base
        && let Some(mesh) = model.mesh()
    {
        return fit_to_crystal_length_of_surface(
            mesh.outer_vertices(),
            mesh.outer_triangles(),
            second_turn_deg,
        );
    }
    let corners = model.base.vertices(false).ok()?;
    fit_to_crystal_length(&corners, second_turn_deg)
}

/// From Color Zones: the axis of the first coaxial cylinder or prism zone of `zoned`.
///
/// The zones are those of the plan's stored rough color, in the rough frame; the axis is the
/// direction a crystal's color zoning runs along. `None` when the zoning has no such zone.
#[must_use]
pub fn orientation_from_color_zones(
    zoned: &ZonedAbsorption,
    second_turn_deg: Option<f64>,
) -> Option<CrystalOrientation> {
    zoned
        .zones
        .iter()
        .find_map(|zone| match &zone.shape {
            ZoneShape::CoaxialCylinder { axis_dir, .. }
            | ZoneShape::CoaxialPrism { axis_dir, .. } => Some(*axis_dir),
            _ => None,
        })
        .and_then(|direction| orientation_along(direction, second_turn_deg))
}
