//! The finished stone's planes with the tier that owns each one, for the cut walk.

use crate::{design::Design, manufacturability::facet_plane_boundaries};
use glam::DVec3;
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_formats::asc::AscSchedule;

/// Planes as `(outward normal, offset)` pairs: one tier's facets, or the planes that close the
/// stone cut so far.
pub(super) type Planes = Vec<(DVec3, f64)>;

/// The finished stone's planes with their owners and the schedule they were built from: what
/// [`owned_planes`] gives.
pub(super) struct OwnedPlanes {
    /// [`Design::planes_from_solved`]: the preform's planes first, then each tier's facets.
    pub(super) planes: Planes,
    /// The tier owning each plane, `None` for a preform plane.
    pub(super) owner: Vec<Option<usize>>,
    /// The schedule the facet planes were built from.
    pub(super) schedule: AscSchedule,
}

/// The finished stone's planes ([`Design::planes_from_solved`]: the preform's first, then each
/// tier's facets) and the tier owning each one, `None` for a preform plane, with the schedule
/// they were built from. Each face goes to the tier that cut it the way
/// [`Design::tier_for_plane_index`] gives it.
///
/// `solved` must be aligned with `design.tiers` (the caller checks it).
pub(super) fn owned_planes(design: &Design, solved: &[SolvedTier]) -> OwnedPlanes {
    let (planes, schedule) = design.planes_and_schedule_from_solved(solved);
    let preform_len = design.preform.plane_count().min(planes.len());
    let boundaries = facet_plane_boundaries(design, &schedule);
    let owner = (0..planes.len())
        .map(|plane| {
            let local = plane.checked_sub(preform_len)?;
            let tier = boundaries.partition_point(|&end| end <= local);
            (tier < boundaries.len()).then_some(tier)
        })
        .collect();
    OwnedPlanes {
        planes,
        owner,
        schedule,
    }
}

/// `planes` split by `owner` ([`owned_planes`]): the planes no tier owns (the preform's), and
/// each of `tier_count` tiers' facet planes, in plane order.
pub(super) fn split_planes(
    planes: &[(DVec3, f64)],
    owner: &[Option<usize>],
    tier_count: usize,
) -> (Planes, Vec<Planes>) {
    let mut closing = Vec::new();
    let mut facets: Vec<Planes> = vec![Vec::new(); tier_count];
    for (&plane, &tier) in planes.iter().zip(owner) {
        tier.and_then(|tier| facets.get_mut(tier))
            .unwrap_or(&mut closing)
            .push(plane);
    }
    (closing, facets)
}
