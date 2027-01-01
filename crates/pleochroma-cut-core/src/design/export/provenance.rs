//! The plane arrangement of a [`Design`] with where every plane came from, and the proof
//! that a mast list belongs to the design it is used with.
//!
//! [`Design::planes_with_provenance`] is the one place that decides the order of the planes
//! a design bounds: the preform's own planes first, then one plane per surviving
//! (tier, index) pair in tier order, each rotated by its tier's cheater offset.
//! [`Design::planes_from_solved`] is that list without the provenance, so the order cannot
//! be re-derived (and drift) anywhere else: the facet map reads the provenance instead of
//! repeating the construction.

use super::planes::cheater_rotation;
use crate::design::{Design, DesignSolveError, FacetSide, SolveMismatch, is_horizontal_angle};
use glam::{DMat3, DVec3};
use pleochroma::geometry::{
    GpuFacetPlane,
    cuts::{AscPlanes, StandardGemCuts},
    meet_solver::SolvedTier,
};
use pleochroma_formats::asc::AscSchedule;
use std::borrow::Cow;

/// A mast list that has one entry per tier of the design it was checked against.
///
/// The plane builders index the masts by tier, so a list that is too short, or empty for a
/// design with tiers, would build a wrong stone (or panic). An `AlignedMasts` cannot be
/// built from such a list: [`Self::new`] returns `None` and [`Self::try_new`] the
/// [`SolveMismatch`]; [`Design::solve_aligned`] returns one from a successful solve.
///
/// What it proves is the length, and nothing else. That is a limit of the data, not a
/// shortcut: a [`SolvedTier`] is a mast, a strategy and a prose detail, with no identity of
/// the design it was solved for, and the same masts legitimately serve every design that
/// [`Design::solves_like`] the one they were solved for (the preview, the sliders and the
/// optimizer reuse them that way). A design identity could be checked only by solving the
/// design again, which is what holding masts avoids; a check on the pinned tiers alone
/// would refuse good lists (a tier with a target is authored as a placeholder pin, and an
/// adjusted anchor is not its constraint). So a list of the right length that was solved for
/// a design which does not solve like this one is NOT refused: keeping it apart is the
/// caller's duty, and [`Design::solves_like`] is the test to ask first.
#[derive(Debug, Clone)]
pub struct AlignedMasts<'a> {
    masts: Cow<'a, [SolvedTier]>,
}

impl<'a> AlignedMasts<'a> {
    /// The masts `solved` as aligned with `design`, or `None` when `solved` does not have
    /// one entry per tier of `design`.
    #[must_use]
    pub fn new(design: &Design, solved: &'a [SolvedTier]) -> Option<Self> {
        Self::try_new(design, solved).ok()
    }

    /// [`Self::new`] with the mismatch as the error.
    ///
    /// # Errors
    ///
    /// [`SolveMismatch`] when `solved.len() != design.tiers.len()`.
    pub fn try_new(design: &Design, solved: &'a [SolvedTier]) -> Result<Self, SolveMismatch> {
        check_len(design, solved.len())?;
        Ok(Self {
            masts: Cow::Borrowed(solved),
        })
    }

    /// [`Self::try_new`] for a list the result owns.
    ///
    /// # Errors
    ///
    /// [`SolveMismatch`] when `solved.len() != design.tiers.len()`.
    pub fn from_vec(
        design: &Design,
        solved: Vec<SolvedTier>,
    ) -> Result<AlignedMasts<'static>, SolveMismatch> {
        check_len(design, solved.len())?;
        Ok(AlignedMasts {
            masts: Cow::Owned(solved),
        })
    }

    /// The masts, one per tier of the design, in tier order.
    #[must_use]
    pub fn as_slice(&self) -> &[SolvedTier] {
        &self.masts
    }

    /// The same masts, owned, so the proof can outlive the list it was made from.
    #[must_use]
    pub fn into_owned(self) -> AlignedMasts<'static> {
        AlignedMasts {
            masts: Cow::Owned(self.masts.into_owned()),
        }
    }
}

const fn check_len(design: &Design, got: usize) -> Result<(), SolveMismatch> {
    if got == design.tiers.len() {
        Ok(())
    } else {
        Err(SolveMismatch {
            expected_tiers: design.tiers.len(),
            got_tiers: got,
        })
    }
}

/// Where a plane of the arrangement came from, for a plane that is not the rough's own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CutPlane {
    /// Index of the tier that owns the plane ([`Design::tiers`]). When several authored
    /// facets give the same plane, the first one owns it.
    pub tier: usize,
    /// Position of the owning facet in that tier's `indices` (`0` for a tier without any).
    pub slot: usize,
    /// The authored index-wheel position, exactly as the tier lists it (a fractional index
    /// stays fractional, a negative one stays negative). `None` for a tier that has no
    /// position: the table, the culet, and a tier without listed indices.
    pub index_on_gear: Option<f64>,
    /// Which side of the girdle the plane faces.
    pub side: FacetSide,
    /// The cheater offset (degrees) the plane was rotated by, `0.0` for none.
    pub cheater_offset_deg: f64,
}

/// Whether a plane is one of the rough's own or a cut.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlaneSource {
    /// One of the preform's bounding planes.
    Preform,
    /// A plane of a tier of the design.
    Cut(CutPlane),
}

/// One plane of the arrangement as it is drawn, with its provenance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProvenancedPlane {
    /// The outward normal of the plane as drawn: the cheater offset is applied.
    pub normal: DVec3,
    /// The offset `m` of `n . x <= m`.
    pub offset: f64,
    /// Where the plane came from.
    pub source: PlaneSource,
}

impl ProvenancedPlane {
    /// The plane as `planes_from_solved` lists it: `(normal, offset)`.
    #[must_use]
    pub const fn halfspace(&self) -> (DVec3, f64) {
        (self.normal, self.offset)
    }

    /// The cut this plane came from, `None` for a preform plane.
    #[must_use]
    pub const fn cut(&self) -> Option<&CutPlane> {
        match &self.source {
            PlaneSource::Preform => None,
            PlaneSource::Cut(cut) => Some(cut),
        }
    }
}

/// The planes a design bounds in drawn order (the preform's first), each with its
/// provenance. See [`Design::planes_with_provenance`].
#[derive(Debug, Clone, PartialEq)]
pub struct DesignPlanes {
    planes: Vec<ProvenancedPlane>,
    preform_count: usize,
}

impl DesignPlanes {
    /// Every plane, in the order of [`Design::planes_from_solved`].
    #[must_use]
    pub fn as_slice(&self) -> &[ProvenancedPlane] {
        &self.planes
    }

    /// The number of planes.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.planes.len()
    }

    /// Whether there is no plane.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.planes.is_empty()
    }

    /// How many leading planes are the rough's own.
    #[must_use]
    pub const fn preform_count(&self) -> usize {
        self.preform_count
    }

    /// The planes as `(normal, offset)`, the list [`Design::planes_from_solved`] returns.
    #[must_use]
    pub fn halfspaces(&self) -> Vec<(DVec3, f64)> {
        self.planes
            .iter()
            .map(ProvenancedPlane::halfspace)
            .collect()
    }

    /// [`Self::halfspaces`] consuming the list.
    #[must_use]
    pub fn into_halfspaces(self) -> Vec<(DVec3, f64)> {
        self.planes
            .into_iter()
            .map(|p| (p.normal, p.offset))
            .collect()
    }
}

impl Design {
    /// A successful [`Self::solve`] together with the proof that its masts belong to the
    /// tiers of this design.
    ///
    /// # Errors
    ///
    /// As [`Self::solve`]; [`DesignSolveError::Mismatch`] if the solver ever returned a
    /// list of another length.
    pub fn solve_aligned(&self) -> Result<AlignedMasts<'static>, DesignSolveError> {
        let solved = self.solve()?;
        Ok(AlignedMasts::from_vec(self, solved)?)
    }

    /// The full plane arrangement of this design with every plane's provenance: the
    /// preform's planes (shifted by [`Self::preform_y_offset`]) and then one plane per
    /// surviving authored facet in tier order, with the cheater offsets applied.
    ///
    /// This is the one construction of the arrangement: [`Self::planes_from_solved`] is
    /// [`DesignPlanes::halfspaces`] of it, bit for bit, so a plane index means the same in
    /// both. A facet that repeats an earlier plane adds none (the first one owns it).
    #[must_use]
    pub fn planes_with_provenance(&self, masts: &AlignedMasts<'_>) -> DesignPlanes {
        let schedule = self.geometry_schedule_from_solved(masts.as_slice());
        self.planes_with_provenance_from_schedule(&schedule)
    }

    /// The planes `schedule` builds with the alias table and owners of the production dedup,
    /// which runs on the planes as drawn: a plane repeats an earlier one when the TURNED planes
    /// coincide (two tiers with the same angle, mast and index but different cheater offsets
    /// are two planes). Every reader of the provenance table or of the tier boundaries takes
    /// them from here, so none of them can dedup unturned.
    pub(crate) fn turned_asc_planes(&self, schedule: &AscSchedule) -> AscPlanes {
        self.turned_asc_planes_with_turn(schedule).0
    }

    /// [`Self::turned_asc_planes`] with the plane turn it used: `turn(tier, normal)`.
    fn turned_asc_planes_with_turn(
        &self,
        schedule: &AscSchedule,
    ) -> (AscPlanes, impl Fn(usize, DVec3) -> DVec3) {
        let rotations: Vec<Option<DMat3>> = (0..schedule.tiers.len())
            .map(|tier| cheater_rotation(self, tier))
            .collect();
        let turn = move |tier: usize, normal: DVec3| {
            rotations
                .get(tier)
                .copied()
                .flatten()
                .map_or(normal, |rotation| rotation * normal)
        };
        let built = StandardGemCuts::asc_planes_with_provenance_turned(schedule, &turn);
        (built, turn)
    }

    /// How many facet planes `schedule.tiers[0..=i]` place, for every `i`, under the turned
    /// dedup of [`Self::turned_asc_planes`]; the caller adds the preform's plane count.
    pub(crate) fn turned_tier_plane_boundaries(&self, schedule: &AscSchedule) -> Vec<usize> {
        let mut ends = vec![0usize; schedule.tiers.len()];
        for owner in &self.turned_asc_planes(schedule).owners {
            if let Some(count) = ends.get_mut(owner.tier) {
                *count += 1;
            }
        }
        let mut total = 0;
        for end in &mut ends {
            total += *end;
            *end = total;
        }
        ends
    }

    /// [`Self::planes_with_provenance`] from the schedule it builds; `schedule` must be this
    /// design's own ([`Self::to_asc_schedule_from_solved`]).
    pub(crate) fn planes_with_provenance_from_schedule(
        &self,
        schedule: &AscSchedule,
    ) -> DesignPlanes {
        let (built, turn) = self.turned_asc_planes_with_turn(schedule);
        let drawn: Vec<(DVec3, f64)> = built
            .planes
            .iter()
            .copied()
            .map(GpuFacetPlane::to_halfspace_f64)
            .zip(&built.owners)
            .map(|((normal, offset), owner)| (turn(owner.tier, normal), offset))
            .collect();

        let mut planes: Vec<ProvenancedPlane> = self
            .preform
            .planes_offset(self.preform_y_offset)
            .into_iter()
            .map(|(normal, offset)| ProvenancedPlane {
                normal,
                offset,
                source: PlaneSource::Preform,
            })
            .collect();
        let preform_count = planes.len();
        for ((normal, offset), owner) in drawn.into_iter().zip(&built.owners) {
            let tier = self.tiers.get(owner.tier);
            let angle_deg = tier.map_or(0.0, |t| t.angle_deg);
            planes.push(ProvenancedPlane {
                normal,
                offset,
                source: PlaneSource::Cut(CutPlane {
                    tier: owner.tier,
                    slot: owner.slot,
                    index_on_gear: tier
                        .filter(|_| !is_horizontal_angle(angle_deg))
                        .and_then(|t| t.indices.get(owner.slot).copied()),
                    side: FacetSide::of_angle_deg(angle_deg),
                    cheater_offset_deg: self.cheater_offset_deg(owner.tier).unwrap_or(0.0),
                }),
            });
        }
        DesignPlanes {
            planes,
            preform_count,
        }
    }
}

#[cfg(test)]
mod tests;
