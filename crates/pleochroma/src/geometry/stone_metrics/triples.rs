//! Bounded enumeration of individual plane intersections for preservation topology.

use super::{
    MIN_TRIPLE_DET, TripleWalkFailure, max_abs_offset, pow2_scale_norm, walk_feasible_triples,
};
use crate::geometry::{
    brep::MAX_PLANES,
    meet_solver::SolveControl,
    predicates::{CANDIDATE_BYTE_LIMIT, ENUMERATION_LIMIT, WorkBudget},
};
use glam::DVec3;

/// The three plane indices and their intersection in the input's own units.
pub type FeasiblePlaneTriple = ([usize; 3], DVec3);

/// Why the complete set of feasible plane triples could not be returned.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FeasibleTripleError {
    /// A well-conditioned feasible vertex reached the bounding blank.
    Unbounded,
    /// The caller stopped the enumeration.
    Cancelled,
    /// An input, work, output storage or allocation limit was reached.
    ResourceLimit,
}

impl std::fmt::Display for FeasibleTripleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unbounded => "the planes do not enclose a finite stone",
            Self::Cancelled => "plane intersection enumeration was cancelled",
            Self::ResourceLimit => "plane intersection enumeration reached its resource limit",
        })
    }
}

impl std::error::Error for FeasibleTripleError {}

/// Enumerates the feasible plane triples using the default resource limits.
///
/// Returns `None` if the arrangement is unbounded or a resource limit is reached.
/// Use [`feasible_plane_triples_checked`] to distinguish these outcomes or cancel the walk.
#[must_use]
pub fn feasible_plane_triples(
    planes: &[(DVec3, f64)],
    scale_floor: f64,
) -> Option<Vec<FeasiblePlaneTriple>> {
    feasible_plane_triples_checked(planes, scale_floor, &SolveControl::default()).ok()
}

/// Enumerates every feasible triple of unit-normal half-spaces in lexicographic order.
///
/// Equal intersection points retain each of their defining triples. Diagnostics use a
/// bounding blank, whose planes do not appear in the output.
///
/// `scale_floor` is the minimum offset magnitude used to choose the power-of-two
/// normalisation scale. Use zero to derive it entirely from the input offsets. The
/// feasibility slack is applied in normalised coordinates, and the points are returned
/// in the input's own units.
///
/// Work is bounded by the plane cap and by charges for candidate and feasibility work. The
/// returned triples also have a separate storage cap. No prefix is returned on refusal.
///
/// # Errors
///
/// Returns [`FeasibleTripleError`] for an unbounded arrangement, cancellation or exhausted
/// resources.
pub fn feasible_plane_triples_checked(
    planes: &[(DVec3, f64)],
    scale_floor: f64,
    control: &SolveControl<'_>,
) -> Result<Vec<FeasiblePlaneTriple>, FeasibleTripleError> {
    enumerate(
        planes,
        scale_floor,
        control,
        ENUMERATION_LIMIT,
        CANDIDATE_BYTE_LIMIT,
    )
}

fn enumerate(
    planes: &[(DVec3, f64)],
    scale_floor: f64,
    control: &SolveControl<'_>,
    work_limit: usize,
    output_bytes: usize,
) -> Result<Vec<FeasiblePlaneTriple>, FeasibleTripleError> {
    use FeasibleTripleError::{Cancelled, ResourceLimit, Unbounded};

    if control.is_cancelled() {
        return Err(Cancelled);
    }
    if planes.len() > MAX_PLANES {
        return Err(ResourceLimit);
    }
    let floor = if scale_floor.is_finite() {
        scale_floor
    } else {
        0.0
    };
    let scale = pow2_scale_norm(max_abs_offset(planes).max(floor));
    let mut normalised = Vec::new();
    normalised
        .try_reserve_exact(planes.len())
        .map_err(|_| ResourceLimit)?;
    normalised.extend(planes.iter().map(|&(n, m)| (n, m / scale)));

    let work = WorkBudget::new(work_limit);
    let cancel_stride = 256;
    let mut next_poll = cancel_stride;
    let mut triples = Vec::new();
    let max_triples = output_bytes / std::mem::size_of::<FeasiblePlaneTriple>();
    walk_feasible_triples(
        &normalised,
        MIN_TRIPLE_DET,
        true,
        || ResourceLimit,
        |cost| {
            work.charge(cost).ok_or(ResourceLimit)?;
            if work.used() >= next_poll {
                if control.is_cancelled() {
                    return Err(Cancelled);
                }
                next_poll = work.used().saturating_add(cancel_stride);
            }
            Ok(())
        },
        |triple, _, point| {
            if triple[2] < planes.len() {
                work.charge(1).ok_or(ResourceLimit)?;
                push_triple(&mut triples, (triple, point * scale), max_triples)?;
            }
            Ok(())
        },
    )
    .map_err(|failure| match failure {
        TripleWalkFailure::Unbounded => Unbounded,
        TripleWalkFailure::Interrupted(error) => error,
    })?;
    if control.is_cancelled() {
        return Err(Cancelled);
    }
    Ok(triples)
}

fn push_triple(
    out: &mut Vec<FeasiblePlaneTriple>,
    triple: FeasiblePlaneTriple,
    limit: usize,
) -> Result<(), FeasibleTripleError> {
    use FeasibleTripleError::ResourceLimit;

    if out.len() >= limit {
        return Err(ResourceLimit);
    }
    if out.len() == out.capacity() {
        let target = out.len().saturating_mul(2).max(8).min(limit);
        out.try_reserve_exact(target - out.len())
            .map_err(|_| ResourceLimit)?;
        if out.capacity() > limit {
            return Err(ResourceLimit);
        }
    }
    out.push(triple);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn cube(radius: f64) -> [(DVec3, f64); 6] {
        [
            DVec3::X,
            DVec3::NEG_X,
            DVec3::Y,
            DVec3::NEG_Y,
            DVec3::Z,
            DVec3::NEG_Z,
        ]
        .map(|normal| (normal, radius))
    }

    #[test]
    fn checked_triples_keep_lexicographic_order_scale_and_multiplicity() {
        let mut planes = cube(128.0).to_vec();
        planes.push(planes[0]);
        let floor = 256.0;
        let scale = pow2_scale_norm(floor);
        let normalised: Vec<_> = planes.iter().map(|&(n, m)| (n, m / scale)).collect();
        let mut expected = Vec::new();
        super::super::for_each_feasible_triple(
            &normalised,
            MIN_TRIPLE_DET,
            true,
            |triple, _, point| {
                if triple[2] < planes.len() {
                    expected.push((triple, point * scale));
                }
            },
        )
        .expect("closed cube");
        let actual = feasible_plane_triples_checked(&planes, floor, &SolveControl::default())
            .expect("closed cube");
        assert_eq!(actual, expected);
        assert_eq!(actual.len(), 12);
        assert!(actual.windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert_eq!(
            actual
                .iter()
                .filter(|(_, point)| *point == DVec3::splat(128.0))
                .count(),
            2
        );
    }

    #[test]
    fn checked_triples_refuse_work_output_and_plane_limits() {
        let planes = cube(1.0);
        let control = SolveControl::default();
        for (work, bytes) in [
            (1, CANDIDATE_BYTE_LIMIT),
            (
                ENUMERATION_LIMIT,
                std::mem::size_of::<FeasiblePlaneTriple>(),
            ),
        ] {
            assert_eq!(
                enumerate(&planes, 0.0, &control, work, bytes),
                Err(FeasibleTripleError::ResourceLimit)
            );
        }
        let repeated = vec![planes[0]; MAX_PLANES + 1];
        assert_eq!(
            feasible_plane_triples_checked(&repeated, 0.0, &control),
            Err(FeasibleTripleError::ResourceLimit)
        );
        assert!(feasible_plane_triples(&repeated, 0.0).is_none());
    }

    #[test]
    fn cancellation_and_an_unbounded_arrangement_are_distinct() {
        let planes = cube(1.0);
        let polls = Cell::new(0);
        let stop = || {
            polls.set(polls.get() + 1);
            polls.get() > 1
        };
        let dense = planes.repeat(4);
        let work = 384;
        assert_eq!(
            enumerate(
                &dense,
                0.0,
                &SolveControl::default(),
                work,
                CANDIDATE_BYTE_LIMIT
            ),
            Err(FeasibleTripleError::ResourceLimit)
        );
        assert_eq!(
            enumerate(
                &dense,
                0.0,
                &SolveControl::with_stop(&stop),
                work,
                CANDIDATE_BYTE_LIMIT
            ),
            Err(FeasibleTripleError::Cancelled)
        );
        assert_eq!(
            feasible_plane_triples_checked(&planes[..5], 0.0, &SolveControl::default()),
            Err(FeasibleTripleError::Unbounded)
        );
    }
}
