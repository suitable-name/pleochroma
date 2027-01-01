//! The picture Cutting Mode shows beside the numerals.
//!
//! One panel of the faceting diagram (crown, pavilion or profile, whichever shows the step),
//! enlarged, with the tier being cut highlighted and labelled.
//!
//! [`DiagramScene`] holds everything that does not change from step to step (the solid
//! mesh, the facet map and the labels), so stepping through a design only redraws. It is
//! plain data and `Send + Sync`: build it on the UI thread from the current solve, hand it
//! to a background thread and render there. The pixels come back as RGBA8
//! ([`DiagramPixels`]); the app turns them into a Slint image.

use pleochroma::geometry::{
    meet_solver::SolvedTier,
    stone_metrics::{SolidStatus, build_solid_mesh_owned},
};
use pleochroma_cut_core::{AlignedMasts, Design};
use pleochroma_editor::cutting_mode::StepSide;
use pleochroma_solid::{
    diagram2d::{self, DiagramConfig, DiagramStyle, PanelKind},
    facet_map::FacetMap,
    mesh_cache::CachedMesh,
};
use std::sync::Arc;

/// The highlight color of the tier being cut (RGB): a vivid orange that reads on the
/// diagram's dark background and next to the default light facet fill.
const STEP_COLOR: [u8; 3] = [255, 159, 28];

/// The panel that shows a step best: the crown from above for a crown step, the pavilion
/// from below for a pavilion step, the side profile for a girdle step.
#[must_use]
pub const fn panel_for(side: StepSide) -> PanelKind {
    match side {
        StepSide::Crown => PanelKind::Crown,
        StepSide::Pavilion => PanelKind::Pavilion,
        StepSide::Girdle => PanelKind::Profile,
    }
}

/// A rendered diagram: RGBA8, row-major, `width * height * 4` bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagramPixels {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Packed RGBA8 pixels.
    pub rgba: Vec<u8>,
}

/// The step-independent part of the diagram of one solved design.
#[derive(Debug, Clone)]
pub struct DiagramScene {
    /// The solid with its prepared rings, built once and shared by every clone of the scene,
    /// so each step only draws.
    mesh: Arc<CachedMesh>,
    facet_map: FacetMap,
    labels: Vec<String>,
    index_on_gear: Vec<Option<f64>>,
    gear_teeth: u32,
    gear_index_offset: f64,
    symmetry_order: u32,
    mirror: bool,
    /// The display scale factor the picture is shown at; every text of the diagram is sized
    /// for it.
    display_scale: f32,
}

impl DiagramScene {
    /// This scene drawing its text for a display of scale factor `display_scale` (the density
    /// of the screen the picture is shown on). A value that is not a positive number counts
    /// as `1.0`.
    #[must_use]
    pub const fn with_display_scale(mut self, display_scale: f32) -> Self {
        self.display_scale = display_scale;
        self
    }

    /// The scene of `design` at its solved masts `solved` (one per flat tier).
    ///
    /// `None` when `solved` does not fit the design's tiers, or the planes do not close
    /// to a real solid: there is no diagram to draw for a stone that is not closed.
    #[must_use]
    pub fn build(design: &Design, solved: &[SolvedTier]) -> Option<Self> {
        let masts = AlignedMasts::new(design, solved)?;
        let planes = design.planes_from_aligned(&masts);
        // A cut plane in a preform wall owns that face, as the facet map reads it.
        let SolidStatus::Closed(mesh) =
            build_solid_mesh_owned(&planes, design.preform.plane_count())
        else {
            return None;
        };
        let facet_map = FacetMap::from_design(design, &masts);
        let count = facet_map.facet_count();
        let labels = (0..count).map(|id| facet_map.facet_label(id)).collect();
        let index_on_gear = (0..count).map(|id| facet_map.index_on_gear(id)).collect();
        Some(Self {
            mesh: Arc::new(CachedMesh::from_mesh(mesh).ok()?),
            facet_map,
            labels,
            index_on_gear,
            gear_teeth: design.meta.gear_teeth_abs(),
            gear_index_offset: design.meta.gear_index_offset,
            symmetry_order: design.meta.symmetry_order,
            mirror: design.meta.mirror,
            display_scale: 1.0,
        })
    }

    /// Draws one panel of the diagram, enlarged to fill `width` x `height` pixels, with
    /// the facets of flat tier `tier` (an index into `design.tiers`) highlighted; no
    /// highlight for `None` or for a tier the diagram has no facet for (a concave tier).
    /// A cutter sees one panel at a time: [`panel_for`] picks the one that shows a step.
    ///
    /// # Errors
    ///
    /// [`pleochroma_solid::raster::FrameSizeError`] when `width x height` is over the frame limit;
    /// nothing is drawn.
    pub fn render(
        &self,
        tier: Option<usize>,
        panel: PanelKind,
        width: u32,
        height: u32,
    ) -> Result<DiagramPixels, pleochroma_solid::raster::FrameSizeError> {
        let config = DiagramConfig {
            width,
            height,
            gear_teeth: self.gear_teeth,
            gear_index_offset: self.gear_index_offset,
            symmetry_order: self.symmetry_order,
            mirror: self.mirror,
        };
        let mut style = DiagramStyle {
            selected_color: STEP_COLOR,
            facet_labels: self.labels.clone(),
            facet_index_on_gear: self.index_on_gear.clone(),
            display_scale: self.display_scale,
            ..DiagramStyle::default()
        };
        if let Some(tier) = tier {
            let mut selected = vec![false; self.facet_map.facet_count()];
            for &facet in self.facet_map.facets_of_tier(tier) {
                if let Some(flag) = selected.get_mut(facet as usize) {
                    *flag = true;
                }
            }
            style.selected = selected;
        }
        let frame = diagram2d::try_render_diagram_single_panel_prepared(
            &self.mesh, &config, &style, panel,
        )?;
        Ok(DiagramPixels {
            width: frame.width(),
            height: frame.height(),
            rgba: frame.into_color(),
        })
    }
}
