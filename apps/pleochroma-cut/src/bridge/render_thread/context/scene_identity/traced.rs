//! The plane arrangement each scene generation was made with, and the traced and solid frames
//! on screen: what a frame shows is looked up from its submission, never read from the
//! live `active_planes` at delivery.

use super::{GpuFacetPlane, RenderContext};
use std::sync::Arc;

impl RenderContext {
    /// The plane arrangement scene `generation` was made with, or `None` when it is older than
    /// the generations kept.
    #[must_use]
    pub fn planes_of_scene(&self, generation: u64) -> Option<Arc<Vec<GpuFacetPlane>>> {
        self.scene_identity
            .scene_planes
            .iter()
            .find(|(kept, _)| *kept == generation)
            .map(|(_, planes)| Arc::clone(planes))
    }

    /// Records the path-traced frame of scene `generation` as the one on screen: what it
    /// was traced with is the arrangement of that generation, taken from the submission and not
    /// from the live `active_planes`. A generation no longer kept counts as an arrangement of
    /// its own, which agrees with no solid frame.
    pub fn note_traced_scene(&mut self, generation: u64) {
        let planes = self
            .planes_of_scene(generation)
            .unwrap_or_else(|| Arc::new(Vec::new()));
        self.scene_identity.traced = Some(planes);
    }

    /// Admits the path-traced frame of scene `generation` for display:
    /// a frame older than the newest one already shown, from the local or the remote path, is
    /// refused and records nothing, so a late callback never replaces a newer picture. A frame
    /// of the same or a newer generation is recorded like [`Self::note_traced_scene`].
    pub fn admit_traced_scene(&mut self, generation: u64) -> bool {
        if generation < self.scene_identity.traced_generation {
            return false;
        }
        self.scene_identity.traced_generation = generation;
        self.note_traced_scene(generation);
        true
    }

    /// Whether the newest traced frame shown is one of the current scene, for the harnesses. A
    /// change nobody has asked the generation for yet counts.
    #[cfg(feature = "ui-harness")]
    #[must_use]
    pub fn traced_picture_is_current(&self) -> bool {
        !self.scene_moved_since(self.scene_identity.traced_generation)
    }

    /// The generation of the scene as it is now and that of the newest traced frame shown.
    #[cfg(feature = "ui-harness")]
    #[must_use]
    pub fn picture_scenes(&mut self) -> (u64, u64) {
        let current = self.scene_generation();
        (current, self.scene_identity.traced_generation)
    }

    /// The number of planes of the solid-preview frame on screen, for the UI harness.
    #[cfg(feature = "ui-harness")]
    #[must_use]
    pub fn solid_plane_count(&self) -> Option<usize> {
        self.scene_identity.solid.as_ref().map(|planes| planes.len())
    }

    /// Records `planes` as the arrangement the solid frame on screen was drawn from (`None`: the
    /// tracer refuses it).
    pub fn note_solid_planes(&mut self, planes: Option<Arc<Vec<GpuFacetPlane>>>) {
        self.scene_identity.solid = planes;
    }

    /// Whether the traced and the solid frame on screen were made from the same arrangement, by
    /// `Arc` identity (two designs can solve to equal planes). `true` while either side has no
    /// frame yet, as `SolidPreviewModel.trace_matches_solid` defaults.
    #[must_use]
    pub fn traced_matches_solid(&self) -> bool {
        match (&self.scene_identity.traced, &self.scene_identity.solid) {
            (Some(traced), Some(solid)) => Arc::ptr_eq(traced, solid),
            _ => true,
        }
    }
}
