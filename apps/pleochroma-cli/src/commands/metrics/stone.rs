//! The one stone `metrics` scores: its facet planes, concave tools, finishes, outline and
//! material, and the light the command views it in.

use crate::{materials::Scoring, outcome::CliError};
use glam::DVec3;
use pleochroma::{
    color::metrics::{FinishedStone, StoneOutline},
    geometry::{StoneGeometry, meet_solver::SolvedTier, plane::GpuFacetPlane, tool::ToolPrimitive},
    optics::{
        LightingPreset,
        materials::GemMaterial,
        raytracer::{EnvironmentSource, FacetFinish},
    },
};
use pleochroma_cut_core::{
    AlignedMasts, Design,
    optimize::{CANONICAL_LIGHT_PITCH, CANONICAL_LIGHT_YAW},
};
use pleochroma_editor::solve_policy::design_to_gpu_planes_from_solved;

/// The stone of a design as the figures see it.
pub(in crate::commands) struct ScoredStone {
    planes_gpu: Vec<GpuFacetPlane>,
    /// The flat stone's planes, for its solid.
    pub(super) planes: Vec<(DVec3, f64)>,
    /// The concave tools of the design (none for a flat design), placed on the flat stone.
    pub(super) tools: Vec<ToolPrimitive>,
    finishes: Vec<FacetFinish>,
    outline: StoneOutline,
    /// The material, sized by the design's girdle width, like the render and `optimize`.
    pub(in crate::commands) gem: GemMaterial,
}

impl ScoredStone {
    /// The stone of `design`, whose solve is `solved`, in the material of `scoring`.
    ///
    /// # Errors
    ///
    /// [`CliError`] when the solve does not fit the design.
    pub(super) fn of(
        design: &Design,
        solved: &[SolvedTier],
        scoring: &Scoring,
    ) -> Result<Self, CliError> {
        Self::with_gem(design, solved, |planes| scoring.sized_gem(design, planes))
    }

    /// [`Self::of`] with the material `gem` gives for the stone's planes.
    ///
    /// # Errors
    ///
    /// [`CliError`] when the solve does not fit the design.
    pub(in crate::commands) fn with_gem(
        design: &Design,
        solved: &[SolvedTier],
        gem: impl FnOnce(&[GpuFacetPlane]) -> GemMaterial,
    ) -> Result<Self, CliError> {
        let masts = AlignedMasts::try_new(design, solved)
            .map_err(|mismatch| CliError::design(mismatch.to_string()))?;
        let planes_gpu = design_to_gpu_planes_from_solved(design, solved);
        let planes = design.planes_from_aligned(&masts);
        let tools = design.tools_for_scoring(&planes);
        let finishes = design.facet_finishes_from_solved(solved, &planes_gpu);
        // Every trace of the command scores this one stone: its outline is measured once.
        let outline = StoneOutline::measure(&planes_gpu);
        let gem = gem(&planes_gpu);
        Ok(Self {
            planes_gpu,
            planes,
            tools,
            finishes,
            outline,
            gem,
        })
    }

    /// The stone as the figure functions take it.
    pub(in crate::commands) fn finished(&self) -> FinishedStone<'_> {
        FinishedStone::new(
            StoneGeometry {
                planes: &self.planes_gpu,
                tools: &self.tools,
            },
            &self.finishes,
        )
        .with_outline(&self.outline)
    }
}

/// The light of `--lighting` at the canonical light pose.
pub(super) const fn view_environment(lighting: LightingPreset) -> EnvironmentSource<'static> {
    lighting.studio(1.0, CANONICAL_LIGHT_YAW, CANONICAL_LIGHT_PITCH)
}
