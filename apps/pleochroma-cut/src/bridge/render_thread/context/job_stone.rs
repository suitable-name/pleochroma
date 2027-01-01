//! What a render job puts on the viewport: the arguments of
//! [`RenderContext::claim_job_geometry`](super::RenderContext::claim_job_geometry).

use pleochroma::geometry::{plane::GpuFacetPlane, tool::ToolPrimitive};
use pleochroma_net::scene::effects::SceneEffects;
use std::sync::Arc;

/// The names of a design as export file names and render jobs use them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DesignNames {
    /// The design title.
    pub title: String,
    /// The designer.
    pub designer: String,
    /// The shape name.
    pub shape: String,
    /// The refractive index, as text.
    pub ri: String,
}

impl DesignNames {
    /// The names of a design that nothing names: the title "Untitled design", the rest empty.
    #[must_use]
    pub fn untitled() -> Self {
        Self {
            title: "Untitled design".to_string(),
            ..Self::default()
        }
    }
}

/// Everything [`RenderContext::claim_job_geometry`](super::RenderContext::claim_job_geometry)
/// puts on the viewport for a render job.
pub struct JobStone {
    /// The job's facet planes.
    pub planes: Arc<Vec<GpuFacetPlane>>,
    /// The job's concave tools, empty for a planar stone.
    pub tools: Arc<Vec<ToolPrimitive>>,
    /// `(concave tier, placement)` of each tool, parallel to `tools`.
    pub placements: Vec<(usize, usize)>,
    /// How many leading entries of `planes` are the job's rough (see
    /// [`RenderContext::active_preform_planes`](super::RenderContext::active_preform_planes)).
    pub preform_planes: usize,
    /// The frosted planes, indices into `planes`, ascending.
    pub frosted: Vec<u32>,
    /// The job's render effects (inclusions, play-of-color, facet surfaces, abraded edge).
    pub effects: SceneEffects,
    /// The names of the job's design.
    pub design: DesignNames,
}
