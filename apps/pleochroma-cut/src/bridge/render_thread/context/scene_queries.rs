//! The read-only answers the renderers take from a [`RenderContext`] (the traced material, its
//! color mode and own light sources, the exposure, the HDR orientation) and the writes of the custom
//! material lists they read.

use super::RenderContext;
use pleochroma::{
    optics::fluorescence::Fluorescence,
    renderer::env_map::HdrOrientation,
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobLight {
    preset: pleochroma::optics::raytracer::LightingPreset,
    pose: [u32; 2],
    /// The control's exposure and the frozen one, as bit patterns.
    exposure: [u32; 2],
    backdrop: crate::settings::model::Backdrop,
    /// The frozen tray value, as a bit pattern.
    radiance: u32,
    hdr: bool,
}

impl JobLight {
    fn same_rig(self, ctx: &RenderContext) -> bool {
        self.preset == ctx.lighting_preset
            && self.pose == [ctx.light_yaw.to_bits(), ctx.light_pitch.to_bits()]
    }
}

/// The custom materials' physics color data, looked up by the name of the material traced.
///
/// A clone shares the catalogue's lists, so a consumer that traces another material than the
/// viewport's (Design Paths, Compare) takes that material's own data, never the viewport's.
#[derive(Debug, Clone, Default)]
pub struct PhysicsColors {
    /// The custom materials whose color mode is Physics.
    pub recipes: Arc<Vec<String>>,
    /// The data of each material that has some.
    pub emitters: Arc<Vec<(String, Arc<Fluorescence>)>>,
}

impl PhysicsColors {
    /// The data of the material `name`; `None` for a material that is not a physics recipe or
    /// has none.
    #[must_use]
    pub fn of(&self, name: &str) -> Option<Arc<Fluorescence>> {
        self.recipes
            .iter()
            .any(|recipe| recipe.eq_ignore_ascii_case(name))
            .then(|| {
                self.emitters
                    .iter()
                    .find(|(n, _)| n.eq_ignore_ascii_case(name))
                    .map(|(_, data)| Arc::clone(data))
            })
            .flatten()
    }
}

impl RenderContext {
    /// The custom materials' physics color data.
    #[must_use]
    pub fn physics_colors(&self) -> PhysicsColors {
        PhysicsColors {
            recipes: Arc::clone(&self.custom_material_physics),
            emitters: Arc::clone(&self.custom_material_fluorescence),
        }
    }

    /// Looks up `name`'s specific gravity in [`Self::custom_material_specific_gravity`],
    /// ignoring ASCII case like the other name lookups (see `pleochroma::render_setup::find_material`). `None`
    /// when no custom material by that name has a recorded SG.
    #[must_use]
    pub fn custom_specific_gravity(&self, name: &str) -> Option<f64> {
        self.custom_material_specific_gravity
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, sg)| *sg)
    }

    /// Looks up `name`'s entered gem data in [`Self::custom_material_gem_data`], ignoring ASCII
    /// case like the other name lookups. `None` when no custom material by that name has any.
    #[must_use]
    pub fn custom_gem_data(
        &self,
        name: &str,
    ) -> Option<&pleochroma_editor::material_reference::CustomGemData> {
        self.custom_material_gem_data
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, data)| data)
    }

    /// Whether the material being traced (the editor's override when set, else the selected
    /// name) is a custom material whose active color mode is Physics. It is read from the
    /// explicit [`Self::custom_material_physics`] list, not from the material's bands (a
    /// pure-host recipe has none). The render thread, export and the remote scene all use
    /// this answer. It also selects the default stone width (`effective_stone_width_mm`).
    #[must_use]
    pub fn physics_color(&self) -> bool {
        if let Some(frozen) = self.job_fluorescence.as_ref() {
            return !frozen.is_empty();
        }
        let active = self
            .material_override
            .as_ref()
            .map_or(self.material_name.as_str(), |m| m.name.as_str());
        self.custom_material_physics
            .iter()
            .any(|n| n.eq_ignore_ascii_case(active))
    }

    /// The `n_d` of the material being traced (the override when set, else the by-name
    /// lookup), or `0.0` when it does not resolve. The denoiser's path signature refracts at
    /// it, so every guide-buffer key carries it. Read-only: the view tint and the material
    /// overrides never change the dispersion model.
    #[must_use]
    pub fn active_n_d(&self) -> f32 {
        self.base_material().map_or(0.0, |material| material.dispersion.n_d())
    }

    /// The exposure the renderers get: [`Self::exposure`] (the cutter's compensation) on top of
    /// the incident-light meter of the lighting rig at the light pose
    /// (`pleochroma::optics::raytracer::metered_exposure`), so every rig shows white paper at the
    /// same level. A loaded HDR map is its own light, unmetered: the plain exposure scales its
    /// radiance (`EnvironmentSource::HdrMap::exposure`). The live frame, exports, render jobs,
    /// the remote scene and the file name placeholder `{exposure}` all read this one value.
    #[must_use]
    pub fn effective_exposure(&self) -> f32 {
        if let Some(light) = self.job_light
            && light.same_rig(self)
            && light.hdr == self.env_map.is_some()
            && light.exposure[0] == self.exposure.to_bits()
        {
            return f32::from_bits(light.exposure[1]);
        }
        if self.env_map.is_some() {
            self.exposure
        } else {
            pleochroma::optics::raytracer::metered_exposure(
                self.exposure,
                self.lighting_preset,
                self.light_yaw,
                self.light_pitch,
            )
        }
    }

    /// The displayed option resolves to the saved tray while its controls match.
    #[must_use]
    pub fn effective_backdrop(&self) -> f32 {
        if let Some(light) = self.job_light
            && light.same_rig(self)
            && light.backdrop == self.backdrop
        {
            return f32::from_bits(light.radiance);
        }
        self.backdrop
            .resolve(self.lighting_preset, self.light_yaw, self.light_pitch)
    }

    /// The baseline against which explicit lighting edits are compared.
    pub const fn freeze_job_light(&mut self, exposure: f32, radiance: f32, hdr: bool) {
        self.job_light = Some(JobLight {
            preset: self.lighting_preset,
            pose: [self.light_yaw.to_bits(), self.light_pitch.to_bits()],
            exposure: [self.exposure.to_bits(), exposure.to_bits()],
            backdrop: self.backdrop,
            radiance: radiance.to_bits(),
            hdr,
        });
    }

    /// A frozen material already carries the scale represented by its size control.
    #[must_use]
    pub fn frozen_absorption_scale(&self) -> Option<f32> {
        if self
            .job_material_width
            .is_some_and(|width| width.to_bits() == self.stone_width_mm.to_bits())
        {
            self.material_override
                .as_ref()
                .map(|material| material.absorption_path_scale)
        } else {
            None
        }
    }

    /// How the loaded HDR map is turned: [`Self::hdr_yaw`] and `follows.hdr_follows_camera`
    /// as the one value the renderers take (`HdrOrientation::rotation_for` at the camera
    /// yaw gives the rotation). Meaningless without a map.
    #[must_use]
    pub const fn hdr_orientation(&self) -> HdrOrientation {
        HdrOrientation {
            yaw: self.hdr_yaw,
            follows_camera: self.follows.hdr_follows_camera,
        }
    }

    /// The own light sources of the material being traced, taken from its physics recipe, or
    /// `None` for every other material (built-in, fantasy, or a recipe without emitters). The
    /// render thread, export, the remote scene and the tilt sweeps all read this one answer
    /// beside `physics_color()`; `None` is `Fluorescence::none()` and changes nothing.
    #[must_use]
    pub fn active_fluorescence(&self) -> Option<Arc<Fluorescence>> {
        if let Some(frozen) = self.job_fluorescence.as_ref() {
            return (!frozen.is_empty()).then(|| Arc::clone(frozen));
        }
        let active = self
            .material_override
            .as_ref()
            .map_or(self.material_name.as_str(), |m| m.name.as_str());
        self.physics_colors().of(active)
    }

    /// Records the light sources of the custom material `name` (an empty set removes the
    /// entry): the companion of [`Self::set_custom_material_physics`].
    pub fn set_custom_material_fluorescence(&mut self, name: &str, fluorescence: Fluorescence) {
        let list = Arc::make_mut(&mut self.custom_material_fluorescence);
        list.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
        if !fluorescence.is_empty() {
            list.push((name.to_string(), Arc::new(fluorescence)));
        }
    }

    /// Records whether the custom material `name` renders from a physics recipe.
    pub fn set_custom_material_physics(&mut self, name: &str, physics: bool) {
        let list = Arc::make_mut(&mut self.custom_material_physics);
        list.retain(|n| !n.eq_ignore_ascii_case(name));
        if physics {
            list.push(name.to_string());
        }
    }
}
