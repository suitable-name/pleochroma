//! One iteration's inputs and what the first steps derive from them: the Stone Shadow map, the
//! Tray Reflection plane and who owns the displayed image.

use super::{
    super::{
        MaterialOverrides, RenderContext, apply_material_overrides,
        context::FrameInputs,
        frame_helpers::{
            resolve_remote_ownership, same_epoch_as_last_frame, should_combine_remote,
        },
        gpu_backend::BackendFrame,
        live_split,
        local_preview::RenderPhase,
        posed_stone, tray_shadow_worker,
    },
    state::{LiveLoop, SceneCaches, TrayMirrorPlan},
};
use crate::bridge::{frame_cache::girdle_finish::GirdleFinishCache, sample_cursor::LiveEpoch};
use pleochroma::render_setup::TrayLight;
use pleochroma::{
    geometry::{plane::GpuFacetPlane, tool::ToolPrimitive},
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            Camera, CameraError, DEFAULT_FOV_DEG, EnvironmentSource, FacetFinish,
            environment::{TrayMirror, tray_shadow::TrayShadowMap},
            surface::{FacetSurface, SurfaceScene},
        },
    },
};
use pleochroma_net::scene::effects::SceneEffects;
use std::{sync::Arc, time::Instant};

/// The finish of each of the frame's facets: the authored frosted planes and the frosted
/// girdle. `&[]` means all-polished, which is every design that frosts nothing.
///
/// One list for the picture and for the metrics, so the numbers describe the stone that is
/// drawn.
pub(super) fn frame_finishes<'c>(
    cache: &'c mut GirdleFinishCache,
    planes: &[GpuFacetPlane],
    girdle_frosted: bool,
    frosted: &[u32],
) -> &'c [FacetFinish] {
    if !frosted.is_empty() {
        cache.ensure_with_frosted(planes, girdle_frosted, frosted)
    } else if girdle_frosted {
        cache.ensure(planes)
    } else {
        &[]
    }
}

/// The effects the frame's engine traces with: the empty record for the Ray-Traced engine, which
/// ignores the design's silk, play-of-color, polish roughness, scratches and abraded edge (the
/// Ray-Traced notice names them), and the scene's own for the Path-Traced one. `none` is the
/// empty record the caller holds.
pub(super) fn traced_effects<'a>(inp: &'a FrameInputs, none: &'a SceneEffects) -> &'a SceneEffects {
    if inp.engine.is_ray() {
        none
    } else {
        inp.scene_effects.as_ref()
    }
}

/// The surface words the scene requests, whatever the engine: the Ray-Traced engine reads them
/// through `engine::ray_finishes`, where a ground word is a frosted facet.
pub(super) fn requested_words(inp: &FrameInputs) -> Vec<FacetSurface> {
    inp.scene_effects.surfaces()
}

/// What a frame of one pass is made of, besides the frame inputs.
pub(super) struct FrameParts<'a> {
    /// The picture size.
    pub(super) size: (u32, u32),
    /// The camera.
    pub(super) camera: &'a Camera,
    /// The posed planes.
    pub(super) planes: &'a [GpuFacetPlane],
    /// The posed tools.
    pub(super) tools: &'a [ToolPrimitive],
    /// The material's emitters.
    pub(super) fluorescence: &'a Fluorescence,
    /// The finish of each facet.
    pub(super) facet_finishes: &'a [FacetFinish],
    /// The surface input of the traced effects.
    pub(super) surface: SurfaceScene<'a>,
    /// [`requested_words`].
    pub(super) ray_surface_words: &'a [FacetSurface],
    /// The traced material.
    pub(super) material: &'a GemMaterial,
    /// The lighting.
    pub(super) environment: EnvironmentSource<'a>,
    /// The claimed sample count.
    pub(super) spp: u32,
    /// The claimed range's first absolute sample index.
    pub(super) sample_offset: u32,
}

/// The backend frame of one pass: the one place the live loop writes the literal.
pub(super) const fn backend_frame<'a>(
    inp: &FrameInputs,
    parts: &FrameParts<'a>,
) -> BackendFrame<'a> {
    BackendFrame {
        width: parts.size.0,
        height: parts.size.1,
        yaw: inp.yaw,
        pitch: inp.pitch,
        distance: inp.distance,
        camera: parts.camera,
        planes: parts.planes,
        tools: parts.tools,
        fluorescence: parts.fluorescence,
        facet_finishes: parts.facet_finishes,
        surface: parts.surface,
        ray_surface_words: parts.ray_surface_words,
        material: parts.material,
        max_bounces: inp.max_bounces,
        environment: parts.environment,
        spp: parts.spp,
        sample_offset: parts.sample_offset,
        scene_generation: Some(inp.scene_generation),
    }
}

/// The material and the facet finishes of a frame, resolved once for the metrics request and
/// the pass.
pub(super) struct FrameScene<'a> {
    /// The current gem material with the user's overrides applied.
    pub(super) material: &'a GemMaterial,
    /// The finish of each facet (`&[]` is all-polished).
    pub(super) finishes: &'a [FacetFinish],
}

/// The Stone Shadow of one frame.
pub(super) struct ShadowFrame {
    /// The map that lights the paper, when one is ready.
    pub(super) map: Option<Arc<TrayShadowMap>>,
    /// Whether the map changed since the last frame, which resets the accumulation.
    pub(super) reset: bool,
    /// Whether the lighting and the switches allow a shadow at all.
    pub(super) eligible: bool,
    /// What final samples need of the map and whether `map` gives it.
    pub(super) final_map: FinalMap,
}

/// Whether the final samples need the map of the exact scene, and whether there is one.
pub(super) struct FinalMap {
    /// Whether a remote render is involved, so that final samples need the map of the exact
    /// scene.
    pub(super) needed: bool,
    /// Whether [`ShadowFrame::map`] was built for exactly this scene.
    pub(super) exact: bool,
}

/// The Tray Reflection of one frame.
pub(super) struct TrayFrame {
    /// The plane and its head-on reflectance, when the reflection is on.
    pub(super) mirror: Option<TrayMirror>,
    /// Why a requested reflection is not available.
    pub(super) refusal: Option<&'static str>,
}

/// Who owns the displayed image this frame, after the release rules.
pub(super) struct RemoteView {
    /// Whether the remote worker owns the image (after `resolve_remote_ownership` and the
    /// scene check).
    pub(super) active: bool,
    /// The epoch this frame claims from and combines with; only while combining.
    pub(super) epoch: Option<Arc<LiveEpoch>>,
    /// The remote side's sample count, read once per iteration.
    pub(super) done_now: u32,
}

/// One iteration's snapshot of the context and the values every later step reads.
pub(super) struct Frame {
    /// The inputs read out of `RenderContext` under its lock. `live_epoch` has been moved
    /// into [`RemoteView::epoch`] when combining.
    pub(super) inp: FrameInputs,
    /// When the iteration began, for the pacing at its end.
    pub(super) started: Instant,
    /// The Stone Shadow.
    pub(super) shadow: ShadowFrame,
    /// The Tray Reflection.
    pub(super) tray: TrayFrame,
    /// The remote hand-off.
    pub(super) remote: RemoteView,
}

/// How far the stored light paths of a still Ray-Traced view can serve this frame.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LightPaths {
    /// Instant lighting does not apply: it is off, the view is not Ray-Traced, or a shadow, a
    /// reflection or a remote render is involved.
    Unavailable,
    /// They could be built for, and re-light, this view.
    Possible,
    /// They are held and hold exactly this pose.
    Held,
}

impl LightPaths {
    /// Whether the stored light paths could re-light this frame.
    pub(super) const fn possible(self) -> bool {
        !matches!(self, Self::Unavailable)
    }

    /// Whether a held light-path cache holds exactly this pose.
    pub(super) const fn held(self) -> bool {
        matches!(self, Self::Held)
    }
}

/// The phase a frame is drawn in and the sizes that follow from it.
pub(super) struct PhaseView {
    /// The stored light paths of a still Ray-Traced view.
    pub(super) light_paths: LightPaths,
    /// Camera motion, after a re-light took it away.
    pub(super) camera_moving: bool,
    /// Bootstrap, moving or final.
    pub(super) phase: RenderPhase,
    /// The traced width, after the preview scale.
    pub(super) width: u32,
    /// The traced height, after the preview scale.
    pub(super) height: u32,
    /// The samples the phase accumulates: one for a preview, else the target.
    pub(super) trace_target: u32,
    /// `dirty`, or a phase change, or a new shadow map.
    pub(super) dirty: bool,
    /// Whether the size changed.
    pub(super) dimensions_changed: bool,
}

impl PhaseView {
    /// `dirty` or a size change: the accumulation starts again.
    pub(super) const fn accumulation_reset(&self) -> bool {
        self.dirty || self.dimensions_changed
    }
}

/// What the accelerators of a still view want this frame.
pub(super) struct StillSync {
    /// Whether the adaptive run is engaged.
    pub(super) adaptive_on: bool,
    /// Whether the path cache is wanted.
    pub(super) cache_wanted: bool,
    /// Whether the stored light paths are due to be built.
    pub(super) relight_build_due: bool,
}

impl StillSync {
    /// Whether the light-path build has nothing to do this frame.
    pub(super) const fn background_idle(&self) -> bool {
        !self.relight_build_due
    }
}

/// The camera of a frame: the orbit pose with its roll and pan.
///
/// # Errors
///
/// [`CameraError`] when the orbit pose or distance does not make a camera.
pub(super) fn frame_camera(inp: &FrameInputs) -> Result<Camera, CameraError> {
    Ok(
        Camera::new(inp.yaw, inp.pitch, inp.distance, DEFAULT_FOV_DEG)?
            .with_roll(inp.camera_roll)
            .with_pan(inp.camera_pan),
    )
}

/// The material's own light sources, empty for every other material.
pub(super) fn frame_fluorescence(inp: &FrameInputs) -> &Fluorescence {
    inp.fluorescence
        .as_deref()
        .unwrap_or_else(|| Fluorescence::none())
}

/// The environment a frame is lit with: a loaded HDR panorama at its exposure, or the analytic
/// studio rig, with the Stone Shadow map and the Tray Reflection plane, turned for `camera`,
/// the camera of this frame ([`EnvironmentSource::for_viewer`]): the Grading tray and the
/// Contrast view stay with the viewer, every other lighting stays fixed to the stone.
///
/// The GPU megakernel has its own `env_mode` for `HdrMap` and renders it directly;
/// `accumulate_frame_samples_cancellable` still falls through to the CPU path on a decline,
/// but that is the same generic per-frame fallback every other scene gets, not an HDR-specific one.
pub(super) fn frame_environment<'a>(f: &'a Frame, camera: &Camera) -> EnvironmentSource<'a> {
    let inp = &f.inp;
    inp.env_map
        .as_deref()
        .map_or_else(
            || {
                inp.lighting_preset
                    .studio(inp.exposure, inp.light_yaw, inp.light_pitch)
                    .with_backdrop(inp.backdrop)
                    .with_surface_glare(inp.surface_glare)
                    .with_head_shadow(inp.head_shadow_deg)
            },
            |map| {
                EnvironmentSource::hdr_at(map, inp.exposure)
                    .with_hdr_rotation(inp.hdr_orientation.rotation_for(inp.yaw))
            },
        )
        .with_tray_shadow(f.shadow.map.as_deref())
        .with_tray_mirror(f.tray.mirror)
        .for_viewer(camera.forward)
}

impl SceneCaches {
    /// The frame's material with the user's overrides applied, `None` when the frame has
    /// none. Everything the resolution reads (the traced material, axes, sizes, the frozen
    /// absorption scale and the planes) is part of the material generation, so the stone and
    /// the material resolve once, whatever the camera and the light do.
    pub(super) fn material(&mut self, inp: &FrameInputs) -> Option<Arc<GemMaterial>> {
        let base = inp.material.as_ref()?;
        if let Some((memo, material)) = &self.material_memo
            && *memo == inp.material_generation
        {
            return Some(Arc::clone(material));
        }
        #[cfg(test)]
        {
            self.material_resolves += 1;
        }
        let material = Arc::new(self.resolve_material(inp, base));
        self.material_memo = Some((inp.material_generation, Arc::clone(&material)));
        Some(material)
    }

    fn resolve_material(&mut self, inp: &FrameInputs, base: &GemMaterial) -> GemMaterial {
        let material = apply_material_overrides(
            base.clone(),
            &MaterialOverrides {
                inclusion_sigma_s: inp.inclusion_sigma_s,
                c_axis_override: inp.c_axis_override,
                alpha_axis_override: inp.alpha_axis_override,
                edge_rounding_radius: inp.edge_rounding_radius,
                stone_width_mm: inp.stone_width_mm,
            },
            &inp.active_planes,
            &mut self.stone_width_cache,
        );
        if let Some(scale) = inp.frozen_absorption_scale {
            material.with_absorption_path_scale(scale)
        } else {
            material
        }
    }

    /// The shadow request of this scene generation: the material as traced and the stone as it
    /// stands on the tray, with the keys hashed once.
    fn planned_shadow(&mut self, inp: &FrameInputs) -> Option<tray_shadow_worker::Planned> {
        let material = self.material(inp)?;
        let material = inp.scene_effects.apply_to_material(&material).into_owned();
        // The shadow of the stone as it stands on the tray: the pose turns the planes,
        // tools and traced material after the material is resolved.
        let (planes, tools, material) = posed_stone::posed_shadow_stone(
            inp.stone_pose,
            &inp.active_planes,
            &inp.active_tools,
            material,
        );
        Some(tray_shadow_worker::Planned::new(
            tray_shadow_worker::Request {
                planes,
                tools,
                material,
                preset: inp.lighting_preset,
                yaw: inp.light_yaw,
                pitch: inp.light_pitch,
                backdrop: inp.backdrop,
                max_bounces: inp.max_bounces,
            },
        ))
    }

    /// Polls the Stone Shadow builder, before suspension and convergence exits, including
    /// remote-only views.
    ///
    /// The request (resolved material and both keys) is rebuilt only when the scene generation
    /// moves: every input of it is part of the scene key, so an idle or converged loop pays
    /// nothing for it.
    pub(super) fn shadow(&mut self, inp: &FrameInputs) -> ShadowFrame {
        if self
            .shadow_plan
            .as_ref()
            .is_none_or(|(generation, _)| *generation != inp.scene_generation)
        {
            let plan = (inp.switches.stone_shadow && inp.env_map.is_none())
                .then(|| self.planned_shadow(inp))
                .flatten();
            self.shadow_plan = Some((inp.scene_generation, plan));
        }
        let request = self
            .shadow_plan
            .as_ref()
            .and_then(|(_, plan)| plan.as_ref());
        // A hidden, paused, exporting or unresolved view traces nothing, so it starts no new
        // build either (the ready map stays). A remote render does not count: it needs the map.
        // A held pose drag starts none either, nor does the quarter second after its release;
        // the Tray Reflection has nothing to build and stays live.
        let pose_settled = self
            .pose_hold
            .builds_allowed(inp.holds.pose_held(), Instant::now());
        let builds_allowed = !(inp.activity.paused
            || !inp.activity.tab_visible
            || inp.export_active
            || inp.material_unresolved.is_some())
            && pose_settled;
        let needed = inp.activity.remote.active
            || inp.live_epoch.is_some()
            || matches!(
                inp.live_compute_target,
                crate::settings::model::LiveComputeTarget::RemoteOnly
            );
        let eligible = inp.switches.stone_shadow
            && TrayLight {
                hdr: inp.env_map.is_some(),
                preset: inp.lighting_preset,
                backdrop: inp.backdrop,
            }
            .is_lit();
        let ready = self.shadow_worker.update(request, builds_allowed);
        let exact = ready.as_ref().is_some_and(|ready| ready.exact);
        let map = ready.map(|ready| ready.map);
        let key = map.as_ref().map(|map| map.key());
        let reset = key != self.last_shadow_key;
        self.last_shadow_key = key;
        ShadowFrame {
            map,
            reset,
            eligible,
            final_map: FinalMap { needed, exact },
        }
    }

    /// The tray reflection: the plane under the stone, resolved when the scene generation
    /// moves (every input of it is part of the scene key). A scene outside the scope of
    /// `pleochroma::render_setup::tray_mirror_for` leaves it off with a note.
    ///
    /// The lighting that asks the scope is not turned for a camera: a tray belongs to a light
    /// fixed to the stone.
    pub(super) fn tray_mirror(&mut self, inp: &FrameInputs) -> TrayFrame {
        if self
            .mirror_plan
            .as_ref()
            .is_none_or(|plan| plan.generation != inp.scene_generation)
        {
            let scope = inp.env_map.as_deref().map_or_else(
                || {
                    inp.lighting_preset
                        .studio(inp.exposure, inp.light_yaw, inp.light_pitch)
                        .with_backdrop(inp.backdrop)
                },
                |map| {
                    EnvironmentSource::hdr_at(map, inp.exposure)
                        .with_hdr_rotation(inp.hdr_orientation.rotation_for(inp.yaw))
                },
            );
            // The plane follows the stone as it stands on the tray: its lowest vertex.
            let (mirror_planes, mirror_tools) =
                posed_stone::posed_geometry(inp.stone_pose, &inp.active_planes, &inp.active_tools);
            let (mirror, refusal) = match pleochroma::render_setup::tray_mirror_for(
                inp.tray_reflection,
                scope,
                pleochroma::geometry::tool::StoneGeometry {
                    planes: &mirror_planes,
                    tools: &mirror_tools,
                },
            ) {
                Ok(mirror) => (mirror, None),
                Err(reason) => (None, Some(reason.message())),
            };
            self.mirror_plan = Some(TrayMirrorPlan {
                generation: inp.scene_generation,
                mirror,
                refusal,
            });
        }
        let (mirror, refusal) = self
            .mirror_plan
            .as_ref()
            .map_or((None, None), |plan| (plan.mirror, plan.refusal));
        TrayFrame { mirror, refusal }
    }
}

impl LiveLoop {
    /// Reads the shadow, the reflection and the remote hand-off for a snapshot, in that order.
    pub(super) fn frame(&mut self, mut inp: FrameInputs, started: Instant) -> Frame {
        let shadow = self.scene.shadow(&inp);
        let tray = self.scene.tray_mirror(&inp);
        let remote = self.settle_remote(&mut inp);
        Frame {
            inp,
            started,
            shadow,
            tray,
            remote,
        }
    }

    /// Releases stale remote-image ownership the instant a fresh `dirty` arrives for a reason
    /// other than the handoff's own start -- see `resolve_remote_ownership` -- and picks the
    /// epoch this frame claims from.
    ///
    /// The resolved value rules the rest of the frame, so a release also resumes tracing THIS
    /// iteration.
    fn settle_remote(&mut self, inp: &mut FrameInputs) -> RemoteView {
        let snapshot = inp.activity.remote.active;
        // Ownership counts as held last frame only for THIS epoch: an epoch B installed over A
        // during a slow local pass brings its own `dirty`, which must not release B.
        let held_last_frame = same_epoch_as_last_frame(
            self.prev_remote_active,
            self.prev_remote_epoch.as_ref(),
            inp.live_epoch.as_ref(),
        );
        let released = resolve_remote_ownership(inp.loop_flags.dirty, snapshot, held_last_frame);
        // An epoch dispatched for a different scene than this frame traces (a scene change
        // raced the dispatch) is released too -- see `live_split::epoch_scene_mismatch`.
        let scene_mismatch = live_split::epoch_scene_mismatch(
            released,
            inp.live_epoch.as_deref().map(LiveEpoch::scene_generation),
            inp.scene_generation,
        );
        let active = released && !scene_mismatch;
        if active != snapshot {
            self.write_back_release(inp, scene_mismatch);
        }
        self.prev_remote_active = active;
        self.prev_remote_epoch = if active {
            inp.live_epoch.as_ref().map(Arc::downgrade)
        } else {
            None
        };

        // The epoch this frame claims from and combines with -- only while combining (`Both`
        // with a resolved `remote_active`); a release this very frame drops it immediately, so
        // local falls back to its own offsets.
        let epoch = if should_combine_remote(active, inp.live_compute_target) {
            inp.live_epoch.take()
        } else {
            None
        };
        // Read once per iteration (a cheap lock + `u32` read, never the full buffer -- that
        // happens at the display cadence). Used to decide whether this iteration can skip
        // tracing and as part of the combined image's true sample count.
        let done_now = epoch.as_ref().map_or(0, |epoch| epoch.remote_done());
        RemoteView {
            active,
            epoch,
            done_now,
        }
    }

    /// Writes the release back so other readers (the orchestrator's lane reconciliation)
    /// observe it promptly -- but only if the context still holds the epoch this frame judged
    /// (a newer settle may already have installed a fresh one, with its own `dirty`).
    ///
    /// A plain ownership release is the loop's own bookkeeping: it clears the epoch together
    /// with `remote_active` under `RenderContext::lock_for_loop`, without setting `dirty`
    /// again (see `RenderContext::clear_remote_state`), so the frame in work goes on. A scene
    /// mismatch makes this frame's samples unusable: it takes the cancelling lock and the full
    /// `release_remote`, which asks for a new accumulation, since this frame's `dirty` may not
    /// be set and local must not keep accumulating on top of indices claimed from the epoch.
    fn write_back_release(&self, inp: &FrameInputs, scene_mismatch: bool) {
        if scene_mismatch {
            let mut guard = RenderContext::lock(&self.ctx);
            if holds_epoch_of(&guard, inp) {
                guard.release_remote();
            }
        } else {
            let mut guard = RenderContext::lock_for_loop(&self.ctx);
            if holds_epoch_of(&guard, inp) {
                guard.clear_remote_state();
            }
        }
    }
}

/// Whether the context still holds the epoch the frame of `inp` judged.
fn holds_epoch_of(ctx: &RenderContext, inp: &FrameInputs) -> bool {
    ctx.live_epoch.as_ref().map(Arc::as_ptr) == inp.live_epoch.as_ref().map(Arc::as_ptr)
}

#[cfg(test)]
mod tests {
    use super::{super::test_support::plain_frame, *};
    use crate::bridge::render_thread::context::snapshot_frame_inputs;
    use glam::Vec3;
    use pleochroma::{optics::raytracer::LightingPreset, renderer::env_map::EnvironmentMap};
    use std::sync::Mutex;

    /// The frame of the context after `edit`, read as the loop reads it, without shadow,
    /// reflection or remote render.
    fn frame_after(
        ctx: &Arc<Mutex<RenderContext>>,
        edit: impl FnOnce(&mut RenderContext),
    ) -> Frame {
        edit(&mut RenderContext::lock(ctx));
        plain_frame(snapshot_frame_inputs(ctx))
    }

    /// Under the Grading tray and in the Contrast view the lighting's axis is the
    /// direction to the eye, `(cos p sin y, sin p, cos p cos y)` for the orbit camera, whatever
    /// the roll and pan; under the Light Tent and with a map it stays `+Y`. Fails when the live
    /// view keeps the lighting fixed to the stone or takes another camera.
    #[test]
    fn a_tilted_frame_is_lit_about_its_camera() {
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let (yaw, pitch) = (
            0.35_f32,
            std::f32::consts::FRAC_PI_2 - 40.0_f32.to_radians(),
        );
        let eye = Vec3::new(
            pitch.cos() * yaw.sin(),
            pitch.sin(),
            pitch.cos() * yaw.cos(),
        );
        for (preset, turns) in [
            (LightingPreset::IsoHemisphere, true),
            (LightingPreset::Aset, true),
            (LightingPreset::LightTent, false),
        ] {
            let frame = frame_after(&ctx, |held| {
                held.lighting_preset = preset;
                (held.yaw, held.pitch) = (yaw, pitch);
                held.camera_roll = 0.7;
                held.camera_pan = [0.4, -0.3];
            });
            let camera = frame_camera(&frame.inp).expect("a valid pose");
            let axis = frame_environment(&frame, &camera).sky_axis();
            if turns {
                assert!(
                    (axis - eye).length() < 1e-6,
                    "{preset:?}: {axis} against {eye}"
                );
            } else {
                assert_eq!(axis, Vec3::Y, "{preset:?}");
            }
        }
        let map = Arc::new(EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0]));
        let frame = frame_after(&ctx, |held| {
            held.lighting_preset = LightingPreset::IsoHemisphere;
            held.env_map = Some(map);
        });
        let camera = frame_camera(&frame.inp).expect("a valid pose");
        let environment = frame_environment(&frame, &camera);
        assert!(
            environment.hdr_map().is_some(),
            "test premise: a map lights the view"
        );
        assert_eq!(environment.sky_axis(), Vec3::Y);
    }

    /// A phase view of a final frame with the given invalidations.
    const fn view(dirty: bool, dimensions_changed: bool) -> PhaseView {
        PhaseView {
            light_paths: LightPaths::Unavailable,
            camera_moving: false,
            phase: RenderPhase::Final,
            width: 640,
            height: 480,
            trace_target: 64,
            dirty,
            dimensions_changed,
        }
    }

    /// The accumulation starts again on a dirty frame or a new size, and only then.
    #[test]
    fn a_dirty_frame_or_a_new_size_restarts_the_accumulation() {
        assert!(!view(false, false).accumulation_reset());
        assert!(view(true, false).accumulation_reset());
        assert!(view(false, true).accumulation_reset());
        assert!(view(true, true).accumulation_reset());
    }

    /// A held cache holds the pose and could re-light; a possible one could only be built;
    /// an unavailable one is neither.
    #[test]
    fn only_a_held_light_path_cache_holds_the_pose() {
        assert!(LightPaths::Held.held() && LightPaths::Held.possible());
        assert!(!LightPaths::Possible.held() && LightPaths::Possible.possible());
        assert!(!LightPaths::Unavailable.held() && !LightPaths::Unavailable.possible());
    }

    /// A pending light-path build is the only background job.
    #[test]
    fn a_light_path_build_is_a_background_job() {
        let idle = StillSync {
            adaptive_on: false,
            cache_wanted: false,
            relight_build_due: false,
        };
        let building = StillSync {
            relight_build_due: true,
            ..idle
        };
        assert!(StillSync::background_idle(&idle));
        assert!(!building.background_idle());
    }
}
