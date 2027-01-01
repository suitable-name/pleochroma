//! Welded half-space vertices before facet-ring construction.

use super::{
    BrepError, BrepLimits, DVec3, FEASIBILITY_GATE_WELDS, MAX_PLANES, UNIT_NORMAL_TOLERANCE,
    VERTEX_WELD_EPS_REL, WorkBudget, check_conditioning, check_feasible, enumerate_candidates,
    max_abs_offset, pow2_scale_norm,
};

/// One geometric corner and the input planes that bound it. Incidence is the union
/// of the complete weld component, including planes that contribute no facet ring.
#[derive(Debug)]
pub struct DistinctCorner {
    /// Position in the original half-space units.
    pub position: DVec3,
    /// Indices of all incident input planes, in ascending order.
    pub incident: Vec<usize>,
}

/// Enumerates distinct feasible vertices of a bounded half-space intersection.
///
/// The half-spaces are unit-normal `n · x <= m`, and the result keeps double precision.
/// Uses the same checked triples and connected-component weld as the B-rep.
/// Coincident and redundant supporting planes are kept for incidence diagnostics.
///
/// # Errors
///
/// Returns an error for invalid planes, an unbounded region, untrustworthy vertex
/// coordinates, or exhausted enumeration resources.
pub fn distinct_corners_checked(planes: &[(DVec3, f64)]) -> Result<Vec<DistinctCorner>, BrepError> {
    if planes.len() < 4 {
        return Err(BrepError::TooFewPlanes {
            count: planes.len(),
        });
    }
    if planes.len() > MAX_PLANES {
        return Err(BrepError::TooManyPlanes {
            count: planes.len(),
            limit: MAX_PLANES,
        });
    }
    for (index, &(normal, mast)) in planes.iter().enumerate() {
        if !normal.is_finite() || !mast.is_finite() {
            return Err(BrepError::NonFinitePlane { index });
        }
        let length = normal.length();
        if (length - 1.0).abs() > UNIT_NORMAL_TOLERANCE {
            return Err(BrepError::NonUnitNormal { index, length });
        }
    }
    let scale = pow2_scale_norm(max_abs_offset(planes));
    let halfspaces: Vec<_> = planes.iter().map(|&(n, m)| (n, m / scale)).collect();
    let limits = BrepLimits::default();
    let budget = WorkBudget::new(limits.enumeration_work);
    let points = enumerate_candidates(&halfspaces, limits.candidate_bytes, &budget, &|| false)?;
    let radius = VERTEX_WELD_EPS_REL * points.max_length();
    let (candidates, welded, _) = points.weld(radius, limits.weld_work, &|| false)?;
    check_conditioning(&candidates, &welded)?;
    let positions: Vec<_> = welded
        .iter()
        .map(|group| candidates[group.best].v)
        .collect();
    check_feasible(
        &halfspaces,
        &positions,
        FEASIBILITY_GATE_WELDS * radius,
        scale,
    )?;

    welded
        .into_iter()
        .zip(positions)
        .map(|(group, position)| {
            let v = position * scale;
            if !v.is_finite() {
                let [a, b, c] = candidates[group.best].planes;
                return Err(BrepError::NonFiniteVertex { a, b, c, vertex: v });
            }
            Ok(DistinctCorner {
                position: v,
                incident: group.incident,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube() -> [(DVec3, f64); 6] {
        [
            DVec3::X,
            DVec3::NEG_X,
            DVec3::Y,
            DVec3::NEG_Y,
            DVec3::Z,
            DVec3::NEG_Z,
        ]
        .map(|normal| (normal, 1.0))
    }

    #[test]
    fn corner_probe_rejects_empty_undersized_and_unbounded_arrangements() {
        let planes = cube();
        for count in 0..4 {
            assert!(matches!(
                distinct_corners_checked(&planes[..count]),
                Err(BrepError::TooFewPlanes { count: received }) if received == count
            ));
        }
        assert!(matches!(
            distinct_corners_checked(&planes[..5]),
            Err(BrepError::UnboundedRegion { .. })
        ));
        let corners = distinct_corners_checked(&planes).expect("a complete cube closes");
        assert_eq!(corners.len(), 8);
        assert!(corners.iter().all(|corner| corner.incident.len() == 3));
    }

    #[test]
    fn corner_probe_rejects_nonfinite_and_nonunit_planes_before_welding() {
        let mut planes = cube();
        planes[0].1 = f64::NAN;
        assert!(matches!(
            distinct_corners_checked(&planes),
            Err(BrepError::NonFinitePlane { index: 0 })
        ));
        planes[0] = (DVec3::splat(f64::INFINITY), 1.0);
        assert!(matches!(
            distinct_corners_checked(&planes),
            Err(BrepError::NonFinitePlane { index: 0 })
        ));
        planes[0] = (DVec3::ZERO, 1.0);
        assert!(matches!(
            distinct_corners_checked(&planes),
            Err(BrepError::NonUnitNormal { index: 0, .. })
        ));
        let too_many = vec![planes[1]; MAX_PLANES + 1];
        assert!(matches!(
            distinct_corners_checked(&too_many),
            Err(BrepError::TooManyPlanes { .. })
        ));
    }
}
