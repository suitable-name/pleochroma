//! The finished stone of a solved design: what a tracer is handed to measure it.

use crate::solve_policy::design_to_gpu_planes_from_solved;
use glam::DVec3;
use pleochroma::{
    color::metrics::FinishedStone,
    geometry::{GpuFacetPlane, StoneGeometry, ToolPrimitive, meet_solver::SolvedTier},
    optics::raytracer::FacetFinish,
};
use pleochroma_cut_core::{AlignedMasts, Design};

/// The finished stone of a solved design as the tracer takes it: facets, concave tools, finishes.
pub struct SolvedStone {
    planes: Vec<(DVec3, f64)>,
    gpu_planes: Vec<GpuFacetPlane>,
    tools: Vec<ToolPrimitive>,
    finishes: Vec<FacetFinish>,
}

impl SolvedStone {
    /// The stone of `design` with the masts `solved`, or `None` when there is no finished stone.
    ///
    /// That is when `solved` has not one entry per tier of `design`, or when a concave tool
    /// cannot be placed: the flat stone is not the finished one. A flat stone that does not
    /// close is built all the same.
    #[must_use]
    pub fn new(design: &Design, solved: &[SolvedTier]) -> Option<Self> {
        let masts = AlignedMasts::try_new(design, solved).ok()?;
        let planes = design.planes_from_aligned(&masts);
        let gpu_planes = design_to_gpu_planes_from_solved(design, solved);
        let (tools, _) = design.concave_tools_from_planes(&planes).ok()?;
        let finishes = design.facet_finishes_from_solved(solved, &gpu_planes);
        Some(Self {
            planes,
            gpu_planes,
            tools,
            finishes,
        })
    }

    /// The stone as a measurement takes it: the tracer's planes, the tools and the finishes.
    #[must_use]
    pub fn finished(&self) -> FinishedStone<'_> {
        FinishedStone::new(
            StoneGeometry {
                planes: &self.gpu_planes,
                tools: &self.tools,
            },
            &self.finishes,
        )
    }

    /// The facet planes in the design's own convention.
    #[must_use]
    pub fn planes(&self) -> &[(DVec3, f64)] {
        &self.planes
    }

    /// The facet planes in the tracer's format.
    #[must_use]
    pub fn gpu_planes(&self) -> &[GpuFacetPlane] {
        &self.gpu_planes
    }

    /// The concave tools cut out of the planes; empty for a flat design.
    #[must_use]
    pub fn tools(&self) -> &[ToolPrimitive] {
        &self.tools
    }

    /// The finish of each plane; empty when nothing is frosted.
    #[must_use]
    pub fn finishes(&self) -> &[FacetFinish] {
        &self.finishes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::{
        ConstraintTier, Edit, PreformSpec, ScheduleMeta, design::TierFrosting,
    };

    #[test]
    fn tools_that_cannot_be_placed_leave_no_finished_stone() {
        let mut design = Design::concave_fixture();
        let solved = design.solve().expect("the fixture solves");
        assert!(SolvedStone::new(&design, &solved).is_some());
        design.concave_tiers[1].diameter_ratio = 0.0;
        assert!(SolvedStone::new(&design, &solved).is_none());
    }

    #[test]
    fn a_solved_stone_has_its_tools_and_finishes() {
        let mut design = Design::concave_fixture();
        let index = design
            .tiers
            .iter()
            .position(|tier| tier.angle_deg < 0.0)
            .expect("the fixture has a pavilion tier");
        design
            .apply_edit(Edit::SetTierFrosting {
                index,
                frosting: Some(TierFrosting::Tier),
            })
            .expect("the tier frosts");
        let solved = design.solve().expect("the fixture solves");
        let stone = SolvedStone::new(&design, &solved).expect("one mast per tier");
        assert_eq!(
            stone.gpu_planes(),
            design_to_gpu_planes_from_solved(&design, &solved).as_slice()
        );
        assert_eq!(stone.planes(), design.planes_from_solved(&solved).as_slice());
        assert_ne!(stone.finished().geometry().tools, &[]);
        assert!(stone.finished().finishes().contains(&FacetFinish::Frosted));
        assert!(SolvedStone::new(&design, &solved[..solved.len() - 1]).is_none());

        let brilliant = Design::new(
            PreformSpec::block(2.0, 1.0, 4.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let solved = brilliant.solve().expect("every tier is pinned");
        let stone = SolvedStone::new(&brilliant, &solved).expect("one mast per tier");
        assert_eq!(stone.tools(), &[]);
        assert!(!stone.finishes().contains(&FacetFinish::Frosted));
    }
}
