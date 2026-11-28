//! The depth a snap moves one tier to ([`snap_offset`]).

use super::Target;
use glam::DVec3;

/// The offset (a plane's distance from the origin along its normal) that puts every one of
/// `facets` within `tolerance` of a target, the closest such offset to the facets' own, when it
/// is positive and at most `max_move` away; else `None`.
///
/// Every facet of a tier has the same offset (the tier's mast), so the candidates are the
/// offsets that put some facet exactly through some target. They are tried closest first (the
/// larger offset, which removes less, first among equals), and the first that works for every
/// facet wins.
pub(super) fn snap_offset(
    facets: &[(DVec3, f64)],
    targets: &[Target],
    tolerance: f64,
    max_move: f64,
) -> Option<f64> {
    let &(_, current) = facets.first()?;
    let projections: Vec<Vec<f64>> = facets
        .iter()
        .map(|&(normal, _)| {
            let mut along: Vec<f64> = targets
                .iter()
                .map(|target| normal.dot(target.point))
                .collect();
            along.sort_by(f64::total_cmp);
            along
        })
        .collect();
    let mut candidates: Vec<f64> = projections
        .iter()
        .flatten()
        .copied()
        .filter(|&offset| offset > 0.0 && (offset - current).abs() <= max_move)
        .collect();
    candidates.sort_by(|a, b| {
        (a - current)
            .abs()
            .total_cmp(&(b - current).abs())
            .then_with(|| b.total_cmp(a))
    });
    candidates.into_iter().find(|&offset| {
        projections.iter().all(|along| {
            let first = along.partition_point(|&value| value < offset - tolerance);
            along
                .get(first)
                .is_some_and(|&value| value <= offset + tolerance)
        })
    })
}
