//! The three-panel faceting diagram with one tier highlighted, for the Cut page.
//!
//! [`diagram_job`] copies the design and its solve out of the state; the [`DiagramJob`] is
//! `Send` and [`DiagramJob::render`] draws on any thread.

use pleochroma::geometry::{
    meet_solver::SolvedTier,
    stone_metrics::{SolidStatus, build_solid_mesh_owned},
};
use pleochroma_cut_core::{AlignedMasts, Design};
use pleochroma_solid::{
    diagram2d::{self, DiagramConfig, DiagramFrame, DiagramStyle},
    facet_map::FacetMap,
    mesh_cache::CachedMesh,
};

use super::{NotSolved, plan};
use crate::app_state::AppState;

/// A diagram to draw: the design, its solve, the tier to highlight and the frame size.
#[derive(Debug, Clone)]
pub struct DiagramJob {
    design: Design,
    solved: Vec<SolvedTier>,
    /// The flat tier (its position in `design.tiers`) to highlight; `None` highlights none.
    tier: Option<usize>,
    width: u32,
    height: u32,
    /// The display scale factor the picture is shown at (`1.0`: one device pixel per logical
    /// pixel); every text of the diagram is sized for it.
    display_scale: f32,
}

impl DiagramJob {
    /// This job drawing its text for a display of scale factor `display_scale` (the density
    /// of the screen the picture is shown on). A value that is not a positive number counts
    /// as `1.0`.
    #[must_use]
    pub const fn with_display_scale(mut self, display_scale: f32) -> Self {
        self.display_scale = display_scale;
        self
    }

    /// Draws the diagram. `None` when the design does not close to a solid.
    #[must_use]
    pub fn render(&self) -> Option<DiagramFrame> {
        render_highlighted(
            &self.design,
            &self.solved,
            self.tier,
            (self.width, self.height),
            self.display_scale,
        )
    }
}

/// Copies what the diagram of the open design with `tier` highlighted needs.
///
/// # Errors
/// [`NotSolved`] when the design has no solve of its current generation (or no tiers).
pub fn diagram_job(
    state: &AppState,
    tier: Option<usize>,
    width: u32,
    height: u32,
) -> Result<DiagramJob, NotSolved> {
    let _plan = plan(state)?;
    let solved = state
        .solve
        .current_tiers(state.session.current_generation())
        .ok_or(NotSolved)?
        .to_vec();
    Ok(DiagramJob {
        design: state.session.design.clone(),
        solved,
        tier,
        width,
        height,
        display_scale: 1.0,
    })
}

/// Draws `design`'s three-panel diagram with the facets of flat tier `tier` highlighted.
///
/// The radial line to the tier's index on the wheel is drawn too, and the texts are sized
/// for the display scale factor `display_scale`. `size` is `(width, height)` in pixels.
///
/// `None` when `solved` does not have one entry per tier, or the design does not close to
/// a solid.
#[must_use]
pub fn render_highlighted(
    design: &Design,
    solved: &[SolvedTier],
    tier: Option<usize>,
    (width, height): (u32, u32),
    display_scale: f32,
) -> Option<DiagramFrame> {
    let masts = AlignedMasts::new(design, solved)?;
    let planes = design.planes_from_aligned(&masts);
    // A cut plane in a preform wall owns that face, as the facet map reads it.
    let SolidStatus::Closed(mesh) = build_solid_mesh_owned(&planes, design.preform.plane_count())
    else {
        return None;
    };
    let config = DiagramConfig {
        width,
        height,
        gear_teeth: design.meta.gear_teeth_abs(),
        gear_index_offset: design.meta.gear_index_offset,
        symmetry_order: design.meta.symmetry_order,
        mirror: design.meta.mirror,
    };
    let map = FacetMap::from_design(design, &masts);
    let mut style = DiagramStyle {
        facet_labels: (0..map.facet_count())
            .map(|id| map.facet_label(id))
            .collect(),
        display_scale,
        ..DiagramStyle::default()
    };
    if let Some(tier) = tier {
        let facets = map.facets_of_tier(tier);
        let mut selected = vec![false; map.facet_count()];
        for &facet in facets {
            if let Some(flag) = selected.get_mut(facet as usize) {
                *flag = true;
            }
        }
        style.selected = selected;
        style.selected_facet = facets.first().copied();
        style.facet_index_on_gear = (0..map.facet_count())
            .map(|id| map.index_on_gear(id))
            .collect();
    }
    // The mesh moves into its cache: no clone of it.
    diagram2d::try_render_diagram_prepared(&CachedMesh::from_mesh(mesh).ok()?, &config, &style).ok()
}
