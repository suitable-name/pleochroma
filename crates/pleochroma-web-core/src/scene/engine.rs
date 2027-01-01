//! Engine state deliberately rides beside the unchanged wire `SceneSpec`.

use pleochroma::{
    geometry::{GpuFacetPlane, tool::ToolPrimitive},
    optics::{materials::GemMaterial, raytracer::surface::SurfaceScene},
    renderer::{
        engine::EngineSpec,
        whitted::{WhittedDecline, WhittedPrep, approximation_notice, approximations},
    },
};

use super::{EffectsSpec, OwnedScene, SceneSpec, resolve_scene_material};

/// The one-sentence notice of what the Ray-Traced engine leaves out of a scene; `None` for the
/// Path-Traced engine or when nothing is left out.
///
/// `traced` is the material with the scene's effects applied and `surface` the requested
/// surface scene. The web page calls this with plain inputs, because it holds no
/// [`OwnedScene`] on its main thread; [`OwnedScene::ray_approximation_notice`] is the same
/// call over a scene.
#[must_use]
pub fn ray_approximation_notice_for(
    engine: EngineSpec,
    traced: &GemMaterial,
    surface: &SurfaceScene<'_>,
) -> Option<String> {
    if !engine.is_ray() {
        return None;
    }
    approximation_notice(&approximations(traced, surface))
}

/// [`ray_approximation_notice_for`] for the scene `spec` describes with `effects` applied: the
/// material is resolved as [`OwnedScene::build`] resolves it, then the effects go into it.
///
/// `None` for the Path-Traced engine, for a material that does not resolve, or when nothing is
/// left out.
#[must_use]
pub fn ray_approximation_notice_of_spec(
    engine: EngineSpec,
    spec: &SceneSpec,
    effects: &EffectsSpec,
) -> Option<String> {
    if !engine.is_ray() {
        return None;
    }
    let planes: Vec<GpuFacetPlane> = spec.planes.iter().copied().map(Into::into).collect();
    let base = resolve_scene_material(&spec.material, &planes).ok()?;
    let traced = effects.apply_to_material(&base);
    let words = effects.surfaces();
    ray_approximation_notice_for(engine, &traced, &effects.surface_scene(&words))
}

/// Where a page puts a scene it renders: the render pool and the message area.
pub trait SceneTarget {
    /// Replaces the scene the renderer traces.
    fn set_scene(
        &self,
        spec: SceneSpec,
        tools: Vec<ToolPrimitive>,
        engine: EngineSpec,
        effects: EffectsSpec,
    );
    /// Says what the scene just set leaves out; `None` when nothing is, so that a sentence
    /// about an earlier scene is dropped.
    fn show_notice(&self, sentence: Option<&str>);
}

/// Hands a scene to `target`, then says what the Ray-Traced engine leaves out of it
/// ([`ray_approximation_notice_of_spec`]).
///
/// The one delivery of the page's renderers (the live view, the PNG export, the compare view
/// and the Color Pattern stage), so a scene cannot reach the renderer without its notice.
pub fn deliver_scene(
    target: &impl SceneTarget,
    spec: SceneSpec,
    tools: Vec<ToolPrimitive>,
    engine: EngineSpec,
    effects: EffectsSpec,
) {
    let notice = ray_approximation_notice_of_spec(engine, &spec, &effects);
    target.set_scene(spec, tools, engine, effects);
    target.show_notice(notice.as_deref());
}

impl OwnedScene {
    /// The one-sentence notice of what the Ray-Traced engine leaves out of this scene; `None`
    /// for the Path-Traced engine or when nothing is left out.
    #[must_use]
    pub fn ray_approximation_notice(&self) -> Option<String> {
        ray_approximation_notice_for(self.engine, &self.material, &self.surface_scene())
    }

    /// Selected renderer and deterministic tap options.
    #[must_use]
    pub const fn engine(&self) -> EngineSpec {
        self.engine
    }

    /// Selects an engine and prepares expensive Ray-Traced inputs once.
    ///
    /// # Errors
    /// Fluorescence and its lamps require the spectral renderer.
    pub fn set_engine(&mut self, mut engine: EngineSpec) -> Result<(), WhittedDecline> {
        engine.ray = engine.ray.sanitized();
        if self.engine != engine {
            self.ray_prep.take();
            self.engine = engine;
        }
        if engine.is_ray() {
            self.whitted_prep()?;
        }
        Ok(())
    }

    /// Prepared tint, lighting and frost; reused across every tap and chunk.
    ///
    /// # Errors
    /// Fluorescence and its lamps require the spectral renderer.
    pub fn whitted_prep(&self) -> Result<&WhittedPrep<'static>, WhittedDecline> {
        self.ray_prep
            .get_or_init(|| {
                WhittedPrep::new(
                    &self.ray_frame_scene(),
                    self.fluorescence(),
                    self.engine.ray,
                )
                .map(|prep| {
                    prep.into_owned_with_hdr(match &self.environment {
                        super::OwnedEnvironment::Hdr(map, _, _) => Some(std::sync::Arc::clone(map)),
                        super::OwnedEnvironment::Studio(_) => None,
                    })
                })
            })
            .as_ref()
            .map_err(|error| *error)
    }
}

#[cfg(test)]
mod ray_notice_tests;
