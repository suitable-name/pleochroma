//! [`SceneSnapshot`]: a read-only capture of everything a render needs, taken out of the
//! live `RenderContext` under one short lock.

use crate::bridge::{
    frame_cache::stone_width::StoneWidthCache,
    render_effects::words_for_planes,
    render_thread::{
        MaterialOverrides, RenderContext, apply_material_overrides,
    },
};
use pleochroma::render_setup::{TrayLight, find_material};
use pleochroma::{
    geometry::{
        facet_finishes_with_frosted, girdle_facet_finishes,
        plane::GpuFacetPlane,
        tool::ToolPrimitive,
    },
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            Camera, EnvironmentSource, FacetFinish, LightingPreset,
            surface::{FacetSurface, ScratchBasis, SurfaceScene},
        },
    },
    render_setup::{StonePose, pose_stone},
    renderer::env_map::{EnvironmentMap, HdrOrientation},
};
use pleochroma_net::scene::{
    effects::{MachineSpec, SceneEffects},
    material_inclusions::MaterialInclusions,
};
use pleochroma_solid::preview::StoneGeometryBuf;
use std::{
    borrow::Cow,
    sync::{Arc, Mutex},
};

mod tray_options;
pub use tray_options::{StoneLook, TrayOptions};

/// A read-only snapshot of everything a render needs, captured out of the live `RenderContext`
/// under one short lock.
///
/// It excludes `width`/`height` and the accumulation buffer: the export worker sizes its own buffer
/// from the requested export dimensions.
///
/// `Clone`: a preset fan-out clones one capture and overlays each preset's light, camera and
/// env-map fields (`apply_preset_to_scene` in `gui::render::render_export`). All fanned-out
/// renders then share one material, geometry and bounce cap.
#[derive(Clone)]
pub struct SceneSnapshot {
    /// Frozen renderer and its deterministic options.
    pub engine: pleochroma::renderer::engine::EngineSpec,
    /// Explicit opt-in, frozen at export start; absent for clean renders/thumbnails.
    pub optical_diagnostics: Option<pleochroma::renderer::optical_overlay::OpticalPresentation>,
    /// Camera yaw.
    pub yaw: f32,
    /// Camera pitch.
    pub pitch: f32,
    /// Clockwise image-plane roll, frozen with the viewport pose.
    pub camera_roll: f32,
    /// Where the stone sits in the picture (`RenderContext::camera_pan`, image half-heights in the
    /// picture's axes), frozen with the viewport pose; `[0.0, 0.0]` is centred.
    pub camera_pan: [f32; 2],
    /// The stone's pose on the tray (`RenderContext::stone_pose`, clamped, whichever tab the
    /// capture is made from): the identity is the stone as designed. The planes,
    /// tools and material of this snapshot stay as designed; the local tracer turns them with
    /// [`Self::posed`], and a remote worker or a job file receives the pose beside them.
    pub stone_pose: StonePose,
    /// Camera distance from the stone.
    pub distance: f32,
    /// Light yaw.
    pub light_yaw: f32,
    /// Light pitch.
    pub light_pitch: f32,
    /// Gem material the stone is rendered with.
    pub material: GemMaterial,
    /// Lighting preset the render uses.
    pub lighting_preset: LightingPreset,
    /// Maximum number of ray bounces per path.
    pub max_bounces: u32,
    /// Exposure multiplier the renderer applies: `RenderContext::effective_exposure`, the
    /// cutter's exposure on top of the rig's metered reading; an HDR map is lit at the plain one.
    pub exposure: f32,
    /// Tray radiance at exposure 1 (`0.0` = As Lit) -- `RenderContext::backdrop` resolved
    /// through `Backdrop::resolve` at this snapshot's own lighting preset and light pose.
    /// Seen by every escape from the stone and by the camera alike; every pass-through
    /// (remote scene state, jobs, overlay, tilt preview) carries this value unchanged.
    pub backdrop: f32,
    /// Surface-glare scale (`RenderContext::surface_glare`, `0.0..=1.0`): exports follow
    /// the viewport's value the way they follow its lighting preset. Analytic presets
    /// only; an HDR map ignores it.
    pub surface_glare: f32,
    /// Head-shadow radius in degrees (`RenderContext::head_shadow_deg`, `0.0` = off): exports
    /// follow the viewport's value. Lit analytic presets only; an HDR map ignores it.
    pub head_shadow_deg: f32,
    /// The spectral Stone Shadow on the backdrop paper and the head-on reflectance of the
    /// glossy tray under the stone (`RenderContext::tray_reflection`, `0.0..=1.0`, `0.0` =
    /// off), with whether the stone is a closed solid, so that the tray plane under it exists.
    /// Exports follow the viewport's values. A stone that is not closed renders its local part
    /// matte, and the scenes handed to a remote worker, a joined worker or a job carry the
    /// shadow off and the reflection `0` (see [`Self::remote_stone_shadow`]). Studio lights
    /// with a backdrop only; see [`Self::effective_tray_reflection`].
    pub tray: TrayOptions,
    /// Facet planes of the active design.
    pub active_planes: Vec<GpuFacetPlane>,
    /// The concave tools cut out of `active_planes` (`RenderContext::active_tools`);
    /// empty for a planar design. A tool-bearing scene is traced by the GPU kernels with its
    /// tools (`scene_routes_to_gpu_with_tools`, up to `GPU_MAX_TOOL_PRIMITIVES`; beyond that on
    /// the CPU) and sent to a remote worker as `SceneState::tools`.
    pub tools: Vec<ToolPrimitive>,
    /// The material's own light sources (`RenderContext::active_fluorescence`, resolved from the
    /// physics recipe), empty for every other material. A scene with such sources is traced on
    /// the CPU alone and sent to a remote worker as `SceneState::fluorescence`. An `Arc` so a
    /// fan-out's clones share the sampling tables the first trace builds.
    pub fluorescence: Arc<Fluorescence>,
    /// Frosted girdle and authored frosting: `girdle_facet_finishes(&active_planes)` when
    /// `RenderContext::switches.girdle_frosted` was on at capture time, with the planes the design
    /// frosts (`RenderContext::active_frosted`, or the finished stone's own) marked `Frosted`
    /// too; empty when neither applies -- already resolved here (rather than a bare `bool`
    /// re-classified per batch) since `active_planes` never changes mid-export.
    /// `pleochroma::geometry::finishes_wire_form` splits it back into the pieces a remote
    /// `SceneState` carries.
    pub facet_finishes: Vec<FacetFinish>,
    /// A loaded HDR environment map, captured from `RenderContext::env_map` as the live
    /// viewport reads it. `None` means the analytic studio rig. The map is lit at
    /// [`Self::exposure`], as in `render_thread`, and the GPU traces it like any environment.
    ///
    /// `Arc`, not a bare `EnvironmentMap`: a decoded panorama can be tens of megabytes, and
    /// this snapshot is cloned once per fanned-out preset render.
    pub env_map: Option<Arc<EnvironmentMap>>,
    /// How [`Self::env_map`] is turned (`RenderContext::hdr_orientation`): its yaw and whether it
    /// turns with the camera. Captured only with a map and the default (unturned) otherwise, so a
    /// studio scene never carries a stale value. Every export, remote scene, job file and tilt
    /// frame reads it through [`Self::lighting_for`], the way the live view does.
    pub hdr_orientation: HdrOrientation,
    /// The design's render physics (inclusions, play-of-color, facet surface finish, abraded
    /// edge) with the capturing user's faceting machine; the default record when the design
    /// sets none, which changes nothing in the render. Local tracers take [`Self::traced_material`]
    /// and [`Self::surface_scene`]; a remote worker is sent the record as it is
    /// (`SceneState::effects`) and applies it to [`Self::material`] itself. A Ray-Traced scene
    /// carries only the ground facet words, which that engine draws frosted; it ignores the
    /// rest of the physics.
    pub effects: SceneEffects,
}

impl SceneSnapshot {
    /// The lighting of a picture seen through `camera`: [`Self::environment_at`] `cam_yaw`,
    /// turned for that camera ([`EnvironmentSource::for_viewer`]). Every traced picture of
    /// this scene takes it, each frame of an animation with its own camera and yaw.
    pub(in crate::bridge) fn lighting_for(&self, camera: &Camera, cam_yaw: f32) -> EnvironmentSource<'_> {
        self.environment_at(cam_yaw).for_viewer(camera.forward)
    }

    /// The frozen lighting fixed to the stone, with the backdrop resolved at the captured
    /// light pose, for the camera yaw `cam_yaw`: an HDR map is turned by
    /// [`Self::hdr_orientation`] (its yaw, plus `cam_yaw` when it turns with the camera), so a
    /// tilt frame or an axis that orbits the stone gets its own rotation. A picture takes
    /// [`Self::lighting_for`].
    pub(in crate::bridge) fn environment_at(&self, cam_yaw: f32) -> EnvironmentSource<'_> {
        self.env_map.as_deref().map_or_else(
            || {
                self.lighting_preset
                    .studio(self.exposure, self.light_yaw, self.light_pitch)
                    .with_backdrop(self.backdrop)
                    .with_surface_glare(self.surface_glare)
                    .with_head_shadow(self.head_shadow_deg)
            },
            |map| {
                EnvironmentSource::hdr_at(map, self.exposure)
                    .with_hdr_rotation(self.hdr_orientation.rotation_for(cam_yaw))
            },
        )
    }

    const fn tray_light(&self) -> TrayLight {
        TrayLight {
            hdr: self.env_map.is_some(),
            preset: self.lighting_preset,
            backdrop: self.backdrop,
        }
    }

    /// Whether this lighting can apply its saved Stone Shadow preference to the paper.
    #[must_use]
    pub const fn stone_shadow_enabled(&self) -> bool {
        self.tray.stone_shadow() && self.tray_light().is_lit()
    }

    /// The tray reflectance this lighting can apply: the one of [`Self::tray`] on an analytic
    /// light with a lit backdrop under a preset [`LightingPreset::tray_options_apply`] accepts,
    /// otherwise `0.0`. [`Self::remote_tray_reflection`] is what the remote scenes carry.
    #[must_use]
    pub fn effective_tray_reflection(&self) -> f32 {
        let reflection = self.tray.reflection();
        if reflection > 0.0 && self.tray_light().is_lit() {
            reflection
        } else {
            0.0
        }
    }

    /// Whether this lighting applies a tray reflection at all
    /// ([`Self::effective_tray_reflection`] above zero).
    #[must_use]
    pub fn tray_reflection_applies(&self) -> bool {
        self.effective_tray_reflection() > 0.0
    }

    /// The Stone Shadow flag every scene that leaves the program carries (remote worker,
    /// coordinator, joined worker, job file): [`Self::stone_shadow_enabled`] for a closed stone,
    /// off for a stone that is not closed, which the worker would refuse.
    #[must_use]
    pub const fn remote_stone_shadow(&self) -> bool {
        self.tray.stone_closed() && self.stone_shadow_enabled()
    }

    /// The tray reflectance every scene that leaves the program carries:
    /// [`Self::effective_tray_reflection`] for a closed stone, `0.0` for a stone that is not
    /// closed, which the worker would refuse.
    #[must_use]
    pub fn remote_tray_reflection(&self) -> f32 {
        if self.tray.stone_closed() {
            self.effective_tray_reflection()
        } else {
            0.0
        }
    }

    /// Changes the two tray options and looks at the stone again.
    pub fn set_tray_options(&mut self, stone_shadow: bool, reflection: f32) {
        self.tray = TrayOptions::of(stone_shadow, reflection, &self.active_planes, &self.tools);
    }

    /// This scene with its stone turned into [`Self::stone_pose`], the scene every local tracer,
    /// the stone shadow and the tray mirror read: the planes and tools rotated (the `d` values
    /// kept), [`Self::material`] replaced by the posed traced material (crystal axes, color zones
    /// and the inclusions, which then ride in the material), the effects that would apply an
    /// unrotated inclusion set cleared, and the scratch directions of the surface finish turned
    /// with the stone. The finishes are index-based and stay as captured, and the pose of the
    /// result is the identity, so nothing turns the stone twice.
    ///
    /// Borrowed and untouched for the identity pose, so a stone as designed is traced with its
    /// own numbers. A remote worker takes the pose from the original scene instead (the
    /// inclusions would not survive the wire, and the worker poses its own scene).
    #[must_use]
    pub fn posed(&self) -> Cow<'_, Self> {
        if self.stone_pose.is_identity() {
            return Cow::Borrowed(self);
        }
        let posed = pose_stone(
            self.stone_pose,
            &self.active_planes,
            &self.tools,
            &self.traced_material(),
        );
        let mut scene = self.clone();
        scene.active_planes = posed.planes;
        scene.tools = posed.tools;
        scene.material = posed.material;
        scene.effects.inclusions = None;
        scene.effects.inclusion_second_axis = None;
        scene.effects.structure = None;
        scene.effects.material_inclusions = None;
        scene.effects.scratch = ScratchBasis::new(posed.up, posed.side);
        scene.stone_pose = StonePose::IDENTITY;
        Cow::Owned(scene)
    }

    /// Clears [`Self::stone_pose`]: the scene of a tilt view, tilt curve or tilt video, which
    /// measure and show the stone as designed.
    pub const fn clear_stone_pose(&mut self) {
        self.stone_pose = StonePose::IDENTITY;
    }

    /// The material the tracer traces: [`Self::material`] with the design's inclusions and
    /// play-of-color applied (borrowed and untouched without them).
    #[must_use]
    pub fn traced_material(&self) -> Cow<'_, GemMaterial> {
        self.effects.apply_to_material(&self.material)
    }

    /// The facet surfaces of [`Self::effects`] as the tracer's list, parallel to the planes;
    /// empty for a stone without a surface finish. Pair with [`Self::surface_scene`].
    #[must_use]
    pub fn facet_surfaces(&self) -> Vec<FacetSurface> {
        self.effects.surfaces()
    }

    /// The surface input of a trace over `surfaces` ([`Self::facet_surfaces`], which the caller
    /// keeps alive): the ideal scene for a stone without a surface finish.
    #[must_use]
    pub fn surface_scene<'a>(&self, surfaces: &'a [FacetSurface]) -> SurfaceScene<'a> {
        self.effects.surface_scene(surfaces)
    }

    /// The scene of `ctx` as the viewport shows it, for the tests.
    ///
    /// # Errors
    ///
    /// The refusals of [`Self::capture_finished`].
    #[cfg(test)]
    pub fn capture(ctx: &Mutex<RenderContext>) -> Result<Self, String> {
        Self::capture_finished(ctx, None)
    }

    /// The scene of the live remote view: the pan is the picture's
    /// ([`RenderContext::view_pan`], the cutter's pan plus the app's framing shift), so the remote
    /// image lies where the local one is drawn. Exports and render jobs use
    /// [`Self::capture_finished`], which keeps the cutter's own pan.
    ///
    /// # Errors
    ///
    /// The same refusals as [`Self::capture_finished`].
    pub fn capture_live(ctx: &Mutex<RenderContext>) -> Result<LiveScene, String> {
        // One lock, so that the scene, its pan and its generation belong to one moment.
        let (captured, pan, generation) = {
            let mut guard = ctx
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let captured = Captured::copy(&guard, None, None)?;
            (captured, guard.view_pan(), guard.scene_generation())
        };
        let mut snapshot = captured.finish()?;
        snapshot.camera_pan = pan;
        Ok(LiveScene {
            snapshot,
            generation,
        })
    }

    /// A scene that leaves the program (the high-resolution export, the tilt video, the tilt
    /// curves): `finished` is the whole stone to draw in place of the planes and concave tools
    /// the context holds, which follow the Cut slider.
    ///
    /// `None` -- and an empty `finished`, which would draw nothing -- keeps the context's
    /// own stone, for a caller that wants what the viewport shows. The substitute is applied
    /// before anything is derived from the planes (the stone-width scale of the material, the
    /// frosted-girdle classification), so the whole scene describes one stone.
    ///
    /// # Errors
    ///
    /// Refuses, with the sentence for the cutter, rather than capturing a scene that would
    /// trace as the wrong stone: when `RenderContext::material_unresolved` is set, when the
    /// material's name resolves to nothing, or when the tracer cannot prepare the material
    /// (`PreparedMaterial::validate_for_transport`). Every caller ends the export, dispatch or
    /// video with it and never puts a default material in its place.
    pub fn capture_finished(
        ctx: &Mutex<RenderContext>,
        finished: Option<&StoneGeometryBuf>,
    ) -> Result<Self, String> {
        Self::capture_with_engine(ctx, finished, None)
    }

    /// [`Self::capture_finished`] for a scene that will be rendered with `engine`, which can
    /// differ from the engine the view shows: the render physics (inclusions, silk,
    /// play-of-color, facet surfaces, abraded edge, machine) are captured when `engine` reads
    /// them (Path-Traced) and reduced to the ground facet words when it does not (Ray-Traced),
    /// whatever the view uses.
    /// The snapshot carries `engine`.
    ///
    /// # Errors
    ///
    /// The same refusals as [`Self::capture_finished`].
    pub fn capture_finished_for_engine(
        ctx: &Mutex<RenderContext>,
        finished: Option<&StoneGeometryBuf>,
        engine: pleochroma::renderer::engine::EngineSpec,
    ) -> Result<Self, String> {
        Self::capture_with_engine(ctx, finished, Some(engine))
    }

    /// The capture behind [`Self::capture_finished`] (`engine` is `None`: the view's) and
    /// [`Self::capture_finished_for_engine`].
    fn capture_with_engine(
        ctx: &Mutex<RenderContext>,
        finished: Option<&StoneGeometryBuf>,
        engine: Option<pleochroma::renderer::engine::EngineSpec>,
    ) -> Result<Self, String> {
        let captured = {
            let guard = ctx
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            Captured::copy(&guard, finished, engine)?
        };
        captured.finish()
    }
}

/// The scene the live view shows, and the generation it has in the same moment.
pub struct LiveScene {
    /// The scene, with the picture's pan.
    pub snapshot: SceneSnapshot,
    /// The context's scene generation when the scene was copied.
    pub generation: u64,
}

/// What a capture copies out of the context under its lock.
struct Captured {
    /// The scene as copied: the resolved material before the overrides, no facet finishes and
    /// no tray options yet.
    scene: SceneSnapshot,
    overrides: MaterialOverrides,
    frozen_scale: Option<f32>,
    frosted: Vec<u32>,
    girdle_frosted: bool,
    /// Whether the material's own inclusion set still has to join the effects.
    takes_material_set: bool,
    stone_shadow: bool,
    tray_reflection: f32,
}

impl Captured {
    /// Copies what the scene needs out of the context, with the refusals the context alone
    /// decides. Nothing here measures the stone.
    fn copy(
        ctx: &RenderContext,
        finished: Option<&StoneGeometryBuf>,
        engine: Option<pleochroma::renderer::engine::EngineSpec>,
    ) -> Result<Self, String> {
        let finished = finished.filter(|stone| !stone.planes.is_empty());
        if let Some(reason) = &ctx.material_unresolved {
            return Err(reason.clone());
        }
        let engine = engine.unwrap_or(ctx.engine);
        // Use the live viewport's material, including the picture toolbar's view color.
        let Some(material) = ctx
            .tinted_material_override()
            .or_else(|| find_material(&ctx.custom_materials, &ctx.material_name).cloned())
        else {
            return Err(format!(
                "'{}' is not a built-in preset or a saved custom material -- nothing to \
                 export.",
                ctx.material_name
            ));
        };
        // `active_planes`/`tools` are the stone the scene draws, the one the overrides measure.
        // The copy here is the one deep copy `capture` makes.
        let (active_planes, tools, frosted) = stone_drawn(ctx, finished);
        // The render physics follow the engine the scene is rendered with, not the view's.
        let (effects, takes_material_set) =
            effects_for(ctx, engine, finished.is_some(), &active_planes);
        let scene = SceneSnapshot {
            engine,
            optical_diagnostics: None,
            yaw: ctx.yaw,
            pitch: ctx.pitch,
            camera_roll: ctx.camera_roll,
            camera_pan: ctx.camera_pan,
            // The clamped pose, the one both tabs show: an export or a queued job shows what the
            // viewport shows.
            stone_pose: ctx.stone_pose.clamped(),
            distance: ctx.distance,
            light_yaw: ctx.light_yaw,
            light_pitch: ctx.light_pitch,
            material,
            lighting_preset: ctx.lighting_preset,
            max_bounces: ctx.max_bounces,
            // The metered exposure the live view renders with, so an export, a render job and
            // the remote scene show what the viewport shows.
            exposure: ctx.effective_exposure(),
            backdrop: ctx.effective_backdrop(),
            surface_glare: ctx.surface_glare,
            head_shadow_deg: ctx.head_shadow_deg,
            tray: TrayOptions::NONE,
            active_planes,
            tools,
            fluorescence: ctx.active_fluorescence().unwrap_or_default(),
            facet_finishes: Vec::new(),
            // `Arc::clone`, not a deep copy of the decoded panorama.
            env_map: ctx.env_map.clone(),
            // Only a loaded map is turned; a studio scene carries the default.
            hdr_orientation: if ctx.env_map.is_some() {
                ctx.hdr_orientation()
            } else {
                HdrOrientation::default()
            },
            effects,
        };
        Ok(Self {
            scene,
            overrides: MaterialOverrides {
                inclusion_sigma_s: ctx.inclusion_sigma_s,
                c_axis_override: ctx.c_axis_override,
                alpha_axis_override: ctx.alpha_axis_override,
                edge_rounding_radius: ctx.edge_rounding_radius,
                stone_width_mm: ctx.stone_width_mm,
            },
            frozen_scale: ctx.frozen_absorption_scale(),
            frosted,
            girdle_frosted: ctx.switches.girdle_frosted,
            takes_material_set,
            stone_shadow: ctx.switches.stone_shadow,
            tray_reflection: ctx.tray_reflection,
        })
    }

    /// The stone's measures, finishes, checks and tray, without the context.
    fn finish(self) -> Result<SceneSnapshot, String> {
        let mut scene = self.scene;
        // The sliders and toggles are part of what the user sees, so the export carries them.
        // They are applied here, not in the shared `find_material`, so an export with
        // nothing dialled in stays identical to a plain by-name resolve. The width is
        // measured for every capture, because a capture has no cache to keep it in, and that
        // is why it happens without the lock.
        let material = apply_material_overrides(
            scene.material,
            &self.overrides,
            &scene.active_planes,
            &mut StoneWidthCache::new(),
        );
        scene.material = if let Some(scale) = self.frozen_scale {
            material.with_absorption_path_scale(scale)
        } else {
            material
        };
        scene.facet_finishes =
            facet_finishes_for(&scene.active_planes, &self.frosted, self.girdle_frosted);
        // The material's own inclusions are not in its serde bytes, so they ride in the record.
        // A set the wire cannot represent is left out, and the remote guard keeps the render
        // local.
        if self.takes_material_set {
            scene.effects.material_inclusions = MaterialInclusions::of_material(&scene.material);
        }
        let traced = scene.traced_material();
        pleochroma::optics::raytracer::transport::PreparedMaterial::validate_for_transport(&traced)
            .map_err(|error| {
                crate::bridge::render_thread::material_refusal(&scene.material.name, error)
            })?;
        drop(traced);
        scene.set_tray_options(self.stone_shadow, self.tray_reflection);
        Ok(scene)
    }
}

/// The planes, concave tools and frosted plane indices the scene draws: the finished stone's
/// when the caller passed one, else the context's own.
fn stone_drawn(
    ctx: &RenderContext,
    finished: Option<&StoneGeometryBuf>,
) -> (Vec<GpuFacetPlane>, Vec<ToolPrimitive>, Vec<u32>) {
    finished.map_or_else(
        || {
            (
                ctx.active_planes.to_vec(),
                ctx.active_tools.to_vec(),
                ctx.active_frosted.to_vec(),
            )
        },
        |stone| {
            (
                stone.planes.clone(),
                stone.tools.clone(),
                stone.frosted.clone(),
            )
        },
    )
}

/// The finish of every facet. An empty `Vec` is the off position: `trace_spectral_ray_with_finish`
/// treats it as `trace_spectral_ray`, since every facet reads `FacetFinish::default()`.
#[must_use]
pub fn facet_finishes_for(
    active_planes: &[GpuFacetPlane],
    frosted: &[u32],
    girdle_frosted: bool,
) -> Vec<FacetFinish> {
    if !frosted.is_empty() {
        facet_finishes_with_frosted(active_planes, girdle_frosted, frosted)
    } else if girdle_frosted {
        girdle_facet_finishes(active_planes)
    } else {
        Vec::new()
    }
}

/// The render physics for a scene rendered with `engine`; `substituted` is whether the stone is
/// the finished one, whose planes have their own facet words from the whole-stone table.
/// A Ray-Traced scene keeps the ground facet words alone ([`ground_words`]).
///
/// The second value is whether the material's own inclusion set still has to be added to the
/// record: for a path-traced scene that does not show a job's planes.
fn effects_for(
    ctx: &RenderContext,
    engine: pleochroma::renderer::engine::EngineSpec,
    substituted: bool,
    active_planes: &[GpuFacetPlane],
) -> (SceneEffects, bool) {
    if engine.is_ray() {
        let words = if substituted {
            words_for_planes(&ctx.surface_table, active_planes)
        } else {
            ctx.scene_effects.facet_surfaces.clone()
        };
        let record = SceneEffects {
            facet_surfaces: ground_words(words),
            ..SceneEffects::default()
        };
        return (record, false);
    }
    let mut effects = ctx.scene_effects.clone();
    if !substituted
        && matches!(
            ctx.planes_owner,
            crate::bridge::render_thread::PlanesOwner::Job { .. }
        )
    {
        return (effects, false);
    }
    if substituted {
        effects.facet_surfaces = words_for_planes(&ctx.surface_table, active_planes);
    }
    effects.machine = if effects.has_surface() {
        MachineSpec::from_machine(&ctx.faceting_machine)
    } else {
        MachineSpec::default()
    };
    effects.material_inclusions = None;
    (effects, true)
}

/// `words` with every word that is no ground facet made ideal; empty when no facet is ground.
/// It is all the Ray-Traced engine reads of a surface finish: a ground facet is drawn frosted.
fn ground_words(words: Vec<u32>) -> Vec<u32> {
    let ideal = FacetSurface::IDEAL.packed();
    let kept: Vec<u32> = words
        .into_iter()
        .map(|word| {
            if FacetSurface::from_packed(word).is_ground() {
                word
            } else {
                ideal
            }
        })
        .collect();
    if kept.iter().all(|word| *word == ideal) {
        Vec::new()
    } else {
        kept
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod effects_tests;
