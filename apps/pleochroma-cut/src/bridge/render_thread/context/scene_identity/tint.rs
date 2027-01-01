//! The material a frame traces, built once per material generation.

use super::super::RenderContext;
use pleochroma::optics::materials::GemMaterial;
use std::sync::Arc;

impl RenderContext {
    /// The material a frame of the last [`Self::scene_generation`] call traces:
    /// [`Self::tinted_material_override`], else a copy of [`Self::base_material`], built once
    /// per [`Self::material_generation`] and shared from then on. `None` when the name
    /// resolves to nothing.
    pub(in crate::bridge::render_thread) fn frame_material(&mut self) -> Option<Arc<GemMaterial>> {
        let generation = self.material_generation();
        if let Some((built_for, material)) = &self.scene_identity.tinted
            && *built_for == generation
        {
            return material.clone();
        }
        let material = self
            .tinted_material_override()
            .or_else(|| self.base_material().cloned())
            .map(Arc::new);
        #[cfg(test)]
        {
            self.scene_identity.tint_builds += 1;
        }
        self.scene_identity.tinted = Some((generation, material.clone()));
        material
    }

    /// How many times [`Self::frame_material`] built the material.
    #[cfg(test)]
    pub(super) const fn tint_builds(&self) -> u32 {
        self.scene_identity.tint_builds
    }
}
