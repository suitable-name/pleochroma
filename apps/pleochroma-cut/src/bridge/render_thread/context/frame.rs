//! Loading an HDR environment map, and snapshotting one frame's worth of
//! [`RenderContext`] fields out from under its lock.

use super::{
    Holds, PictureSwitches, RenderContext, ViewOptions, materials::unknown_material_sentence,
};
use crate::{
    bridge::sample_cursor::LiveEpoch,
    settings::model::{LiveComputeTarget, LocalComputeTarget, LocalPreviewScale},
};
use glam::Vec3;
use pleochroma::{
    geometry::{plane::GpuFacetPlane, tool::ToolPrimitive},
    optics::{fluorescence::Fluorescence, materials::GemMaterial, raytracer::LightingPreset},
    render_setup::StonePose,
    renderer::env_map::{EnvironmentMap, HdrOrientation},
};
use pleochroma_net::scene::effects::SceneEffects;
use std::sync::{Arc, Mutex, atomic::AtomicBool};

/// Decodes a Radiance `.hdr` file at `path` into an [`EnvironmentMap`], wrapped in the `Arc` that
/// `RenderContext::env_map` stores.
///
/// On `Err` the caller leaves `env_map` untouched, so the previous environment stays active.
///
/// Decodes through `bridge::remote::hdr_asset::load_hdr_file`, which also registers the
/// map as a content-addressed asset so an HDR-capable remote receives its exact bytes.
///
/// # Errors
///
/// Returns `Err` with a human-readable message if `path` cannot be read or does not
/// decode as a valid Radiance HDR image.
pub fn load_env_map(path: &str) -> Result<Arc<EnvironmentMap>, String> {
    crate::bridge::remote::hdr_asset::load_hdr_file(std::path::Path::new(path)).map(|(map, _)| map)
}

/// The render loop's own control flags: [`RenderContext::running`], [`RenderContext::dirty`]
/// (read and cleared in the snapshot) and [`RenderContext::redisplay_requested`] (the same).
/// They stay fields of the context, so this is only the snapshot's copy.
#[derive(Clone, Copy)]
pub(in crate::bridge::render_thread) struct LoopFlags {
    pub(in crate::bridge::render_thread) running: bool,
    pub(in crate::bridge::render_thread) dirty: bool,
    /// See [`RenderContext::redisplay_requested`].
    pub(in crate::bridge::render_thread) redisplay_requested: bool,
}

/// What a remote render says about this view: `remote.active` and `remote.answered`.
#[derive(Clone, Copy)]
pub(in crate::bridge::render_thread) struct RemoteActivity {
    pub(in crate::bridge::render_thread) active: bool,
    pub(in crate::bridge::render_thread) answered: bool,
}

/// What suspends or hands over the render: [`RenderContext::effective_paused`],
/// `suspend.tab_visible` and `remote.active`.
#[derive(Clone, Copy)]
pub(in crate::bridge::render_thread) struct ViewActivity {
    pub(in crate::bridge::render_thread) paused: bool,
    pub(in crate::bridge::render_thread) tab_visible: bool,
    pub(in crate::bridge::render_thread) remote: RemoteActivity,
}

/// One frame's worth of inputs read out of `RenderContext` under its lock, copied out
/// so the mutex guard can be dropped immediately.
pub(in crate::bridge::render_thread) struct FrameInputs {
    /// Invalidated by scene/activity edits, shared with asynchronous display work.
    pub(in crate::bridge::render_thread) cancel: Arc<AtomicBool>,
    pub(in crate::bridge::render_thread) engine: pleochroma::renderer::engine::EngineSpec,
    pub(in crate::bridge::render_thread) width: u32,
    pub(in crate::bridge::render_thread) height: u32,
    pub(in crate::bridge::render_thread) yaw: f32,
    pub(in crate::bridge::render_thread) pitch: f32,
    pub(in crate::bridge::render_thread) camera_roll: f32,
    /// [`RenderContext::view_pan`]: the cutter's pan plus the app's framing shift.
    pub(in crate::bridge::render_thread) camera_pan: [f32; 2],
    pub(in crate::bridge::render_thread) distance: f32,
    pub(in crate::bridge::render_thread) light_yaw: f32,
    pub(in crate::bridge::render_thread) light_pitch: f32,
    /// The material the frame traces ([`RenderContext::frame_material`]); `None` when the
    /// name resolves to nothing.
    pub(in crate::bridge::render_thread) material: Option<Arc<GemMaterial>>,
    /// [`RenderContext::material_generation`] of the same snapshot.
    pub(in crate::bridge::render_thread) material_generation: u64,
    /// See [`RenderContext::material_unresolved`].
    pub(in crate::bridge::render_thread) material_unresolved: Option<String>,
    pub(in crate::bridge::render_thread) lighting_preset: LightingPreset,
    pub(in crate::bridge::render_thread) backdrop: f32,
    pub(in crate::bridge::render_thread) surface_glare: f32,
    pub(in crate::bridge::render_thread) head_shadow_deg: f32,
    /// The snapshot of [`RenderContext::tray_reflection`], still subject to the lighting
    /// declining it.
    pub(in crate::bridge::render_thread) tray_reflection: f32,
    /// The snapshot of [`RenderContext::effective_stone_pose`].
    pub(in crate::bridge::render_thread) stone_pose: StonePose,
    pub(in crate::bridge::render_thread) target_samples: u32,
    pub(in crate::bridge::render_thread) max_bounces: u32,
    pub(in crate::bridge::render_thread) exposure: f32,
    pub(in crate::bridge::render_thread) inclusion_sigma_s: f32,
    pub(in crate::bridge::render_thread) c_axis_override: Option<Vec3>,
    /// See [`RenderContext::alpha_axis_override`].
    pub(in crate::bridge::render_thread) alpha_axis_override: Option<Vec3>,
    pub(in crate::bridge::render_thread) edge_rounding_radius: f32,
    /// See [`RenderContext::scene_effects`]; an immutable snapshot shared across idle frames.
    pub(in crate::bridge::render_thread) scene_effects: Arc<SceneEffects>,
    pub(in crate::bridge::render_thread) stone_width_mm: f32,
    pub(in crate::bridge::render_thread) frozen_absorption_scale: Option<f32>,
    pub(in crate::bridge::render_thread) active_planes: Arc<Vec<GpuFacetPlane>>,
    /// See [`RenderContext::active_frosted`].
    pub(in crate::bridge::render_thread) active_frosted: Arc<Vec<u32>>,
    /// The shown library design's own material ([`RenderContext::shown_own_material`]).
    pub(in crate::bridge::render_thread) own_material: Option<Arc<str>>,
    /// See [`RenderContext::active_tools`].
    pub(in crate::bridge::render_thread) active_tools: Arc<Vec<ToolPrimitive>>,
    /// See [`RenderContext::active_fluorescence`]; `None` is a material without light sources.
    pub(in crate::bridge::render_thread) fluorescence: Option<Arc<Fluorescence>>,
    pub(in crate::bridge::render_thread) loop_flags: LoopFlags,
    pub(in crate::bridge::render_thread) activity: ViewActivity,
    /// See [`RenderContext::live_epoch`].
    pub(in crate::bridge::render_thread) live_epoch: Option<Arc<LiveEpoch>>,
    pub(in crate::bridge::render_thread) export_active: bool,
    pub(in crate::bridge::render_thread) live_compute_target: LiveComputeTarget,
    pub(in crate::bridge::render_thread) local_compute_target: LocalComputeTarget,
    pub(in crate::bridge::render_thread) local_preview_scale: LocalPreviewScale,
    pub(in crate::bridge::render_thread) options: ViewOptions,
    pub(in crate::bridge::render_thread) holds: Holds,
    pub(in crate::bridge::render_thread) switches: PictureSwitches,
    pub(in crate::bridge::render_thread) env_map: Option<Arc<EnvironmentMap>>,
    /// The file [`Self::env_map`] was decoded from, read under the same lock: the figures
    /// card names the map it scored.
    pub(in crate::bridge::render_thread) env_map_source: Option<Arc<str>>,
    /// The snapshot of [`RenderContext::hdr_orientation`]; read only with an `env_map`.
    pub(in crate::bridge::render_thread) hdr_orientation: HdrOrientation,
    /// [`RenderContext::scene_generation`] of exactly the fields in this snapshot
    /// (read under the same lock) -- compared against the live epoch's own
    /// generation so a frame never claims from or merges with an epoch that was
    /// dispatched for a different scene.
    pub(in crate::bridge::render_thread) scene_generation: u64,
    /// [`RenderContext::pose_generation`] of the same snapshot: unchanged by a lighting edit.
    pub(in crate::bridge::render_thread) pose_generation: u64,
}

impl RenderContext {
    /// The pan the live picture is drawn with: the cutter's [`Self::camera_pan`] with the app's
    /// framing shift ([`Self::frame_shift`]) added.
    ///
    /// `Camera::with_pan` moves the stone by `-pan` along the image's up axis (a pan drag
    /// downward lowers `pan[1]`), so a stone shifted down has a smaller `y`. Only the on-screen
    /// views use this; exports, render jobs and saved state keep `camera_pan`.
    #[must_use]
    pub const fn view_pan(&self) -> [f32; 2] {
        [self.camera_pan[0], self.camera_pan[1] - self.frame_shift]
    }

    /// The manual pause belongs to Path-Traced; Ray-Traced has no pause control.
    /// Preserve the stored value so returning to Path-Traced restores its pause.
    pub const fn effective_paused(&self) -> bool {
        self.suspend.paused && !self.engine.is_ray()
    }
}

/// Why the frame cannot be traced, the first of: what a writer refused, a material that
/// resolves to nothing, what the engine declines.
fn refusal_of(ctx: &RenderContext, has_material: bool) -> Option<String> {
    ctx.material_unresolved
        .clone()
        .or_else(|| (!has_material).then(|| unknown_material_sentence(&ctx.material_name)))
        .or_else(|| {
            super::super::engine::decline_message(
                ctx.engine,
                ctx.env_map.is_none().then_some(ctx.lighting_preset),
                ctx.active_fluorescence().as_deref(),
            )
            .map(str::to_owned)
        })
}

/// Snapshots every field the render loop needs for one frame out of `RenderContext`,
/// clearing `dirty` in the same locked section so a `dirty` set by a callback between
/// the read and the clear is never lost.
pub(in crate::bridge::render_thread) fn snapshot_frame_inputs(
    ctx: &Arc<Mutex<RenderContext>>,
) -> FrameInputs {
    // Recovers from a poisoned lock like every other `RenderContext` lock. A panic here
    // would stop rendering while the window keeps answering, which looks like a hang.
    // A poisoning writer can only leave a stale but valid frame, replaced next tick.
    let mut ctx = RenderContext::lock_for_loop(ctx);
    // Asked before `dirty` is read: it drops a stale view pattern, which sets `dirty` for
    // this very frame.
    let scene_generation = ctx.scene_generation();
    // With the picture toolbar's view-only color applied while one is in force; shared, not
    // copied, while the stone and the material stand.
    let material = ctx.frame_material();
    let material_unresolved = refusal_of(&ctx, material.is_some());
    let dirty = ctx.dirty;
    let cancel = ctx.frame_cancellation();
    ctx.dirty = false;
    // Read and cleared with `dirty` in this one locked section, so a request set in
    // between is not lost.
    let redisplay_requested = ctx.redisplay_requested;
    ctx.redisplay_requested = false;
    let target_samples = ctx.engine.target_samples(ctx.target_samples);
    if let Some(epoch) = ctx.live_epoch.as_ref()
        && epoch.scene_generation() == scene_generation
        && epoch.dimensions() == (ctx.width, ctx.height)
    {
        // Both lanes retain the same cursor and sums across a target-only edit.
        // Existing claims remain owned until committed or returned on cancellation.
        epoch.set_target_samples(target_samples);
    }
    FrameInputs {
        cancel,
        engine: ctx.engine,
        width: ctx.width,
        height: ctx.height,
        yaw: ctx.yaw,
        pitch: ctx.pitch,
        camera_roll: ctx.camera_roll,
        camera_pan: ctx.view_pan(),
        distance: ctx.distance,
        light_yaw: ctx.light_yaw,
        light_pitch: ctx.light_pitch,
        material,
        material_generation: ctx.material_generation(),
        material_unresolved,
        lighting_preset: ctx.lighting_preset,
        backdrop: ctx.effective_backdrop(),
        surface_glare: ctx.surface_glare,
        head_shadow_deg: ctx.head_shadow_deg,
        tray_reflection: ctx.tray_reflection,
        stone_pose: ctx.effective_stone_pose(),
        target_samples,
        max_bounces: ctx.max_bounces,
        exposure: ctx.effective_exposure(),
        inclusion_sigma_s: ctx.inclusion_sigma_s,
        c_axis_override: ctx.c_axis_override,
        alpha_axis_override: ctx.alpha_axis_override,
        edge_rounding_radius: ctx.edge_rounding_radius,
        scene_effects: ctx.shared_scene_effects(),
        stone_width_mm: ctx.stone_width_mm,
        frozen_absorption_scale: ctx.frozen_absorption_scale(),
        // `Arc::clone`, not a deep copy -- see `RenderContext::active_planes`'s doc
        // comment.
        active_planes: Arc::clone(&ctx.active_planes),
        active_frosted: Arc::clone(&ctx.active_frosted),
        own_material: ctx.shown_own_material(),
        // `Arc::clone`, like the planes beside it.
        active_tools: Arc::clone(&ctx.active_tools),
        // `Arc::clone` of the active material's emitters, `None` for the common case.
        fluorescence: ctx.active_fluorescence(),
        loop_flags: LoopFlags {
            running: ctx.running,
            dirty,
            redisplay_requested,
        },
        activity: ViewActivity {
            paused: ctx.effective_paused(),
            tab_visible: ctx.suspend.tab_visible,
            remote: RemoteActivity {
                active: ctx.remote.active,
                answered: ctx.remote.answered,
            },
        },
        // `Arc::clone`, not a deep copy -- see `live_epoch`'s doc comment.
        live_epoch: ctx.live_epoch.clone(),
        export_active: ctx.export_active(),
        // The EFFECTIVE target: a final-picture epoch behaves as `RemoteOnly`.
        live_compute_target: if super::super::remote_allowed(ctx.engine) {
            ctx.effective_live_target()
        } else {
            LiveComputeTarget::LocalOnly
        },
        local_compute_target: ctx.local_compute_target,
        local_preview_scale: ctx.local_preview_scale,
        options: ctx.options,
        // A held drag enters preview as soon as the pose moves, before the handoff
        // timer's tick -- but a press that never moves stays Final.
        holds: ctx.holds,
        switches: PictureSwitches {
            denoise_enabled: ctx.switches.denoise_enabled && ctx.engine.denoises(),
            ..ctx.switches
        },
        // `Arc::clone`, not a deep copy of the decoded panorama -- see `env_map`'s doc comment.
        env_map: ctx.env_map.clone(),
        env_map_source: ctx.env_map_source.clone(),
        hdr_orientation: ctx.hdr_orientation(),
        scene_generation,
        pose_generation: ctx.pose_generation(),
    }
}

#[cfg(test)]
mod tests {
    use super::{super::Suspension, *};
    use pleochroma::renderer::{engine::RenderEngine, whitted::WhittedDecline};
    use pleochroma_dispatch::SampleRange;
    use pleochroma_editor::material_lookup::MaterialProblem;

    #[test]
    fn an_unknown_material_is_refused_and_never_traced_as_diamond() {
        const UNKNOWN: &str = "Material No Such Stone is not in the library. Pick a material in \
                               the Stone tab, or save the custom material again.";
        const BLANK: &str = "Pick a target material.";
        const SAID: &str = "The design says no.";
        assert_eq!(
            UNKNOWN,
            MaterialProblem::NotInCatalog("No Such Stone".to_owned()).sentence()
        );
        let uv = WhittedDecline::UvLamp.message();
        // (name, a Sapphire override, the writers' refusal, Ray-Traced under UV,
        //  the traced name, the refusal)
        for (name, sapphire, refused, ray_uv, traced, refusal) in [
            ("No Such Stone", false, None, false, None, Some(UNKNOWN)),
            ("", false, None, false, None, Some(BLANK)),
            ("  ", false, None, false, None, Some(BLANK)),
            ("No Such Stone", false, Some(SAID), false, None, Some(SAID)),
            ("No Such Stone", true, None, false, Some("Sapphire"), None),
            ("Diamond", false, None, false, Some("Diamond"), None),
            ("Diamond", false, None, true, Some("Diamond"), Some(uv)),
            ("No Such Stone", false, None, true, None, Some(UNKNOWN)),
        ] {
            let mut state = RenderContext {
                material_name: name.to_owned(),
                material_override: sapphire.then(GemMaterial::sapphire),
                material_unresolved: refused.map(str::to_owned),
                ..RenderContext::default()
            };
            if ray_uv {
                state.engine.engine = RenderEngine::RayTraced;
                state.lighting_preset = LightingPreset::UvLamp365;
            }
            let inp = snapshot_frame_inputs(&Arc::new(Mutex::new(state)));
            let got = inp.material.as_ref().map(|m| m.name.as_str());
            assert_eq!(got, traced, "{name:?} {sapphire} {ray_uv}");
            assert_eq!(
                inp.material_unresolved.as_deref(),
                refusal,
                "{name:?} {sapphire} {ray_uv}"
            );
        }
    }

    #[test]
    fn target_changes_keep_the_shared_epoch_and_resume_after_committed_samples() {
        let mut state = RenderContext {
            width: 1,
            height: 1,
            target_samples: 128,
            ..RenderContext::default()
        };
        let generation = state.scene_generation();
        let epoch = Arc::new(LiveEpoch::new(1, 1, 128).for_scene(generation));
        state.live_epoch = Some(Arc::clone(&epoch));
        let ctx = Arc::new(Mutex::new(state));
        snapshot_frame_inputs(&ctx);
        let range = |first, samples| SampleRange::new(first, samples);
        assert_eq!(epoch.claim_local(128), range(0, 128));
        RenderContext::lock(&ctx).target_samples = 1024;
        let raised = snapshot_frame_inputs(&ctx);
        assert!(!raised.loop_flags.dirty);
        assert_eq!(raised.scene_generation, generation);
        assert!(Arc::ptr_eq(raised.live_epoch.as_ref().unwrap(), &epoch));
        assert_eq!(epoch.claim_local(4), range(128, 4));
        RenderContext::lock(&ctx).target_samples = 8;
        snapshot_frame_inputs(&ctx);
        // The cancelled pass's complete range remains recoverable after shrinking.
        epoch.return_to_local(range(128, 4).unwrap());
        assert_eq!(epoch.claim_local(4), None);
        RenderContext::lock(&ctx).target_samples = 1024;
        snapshot_frame_inputs(&ctx);
        assert_eq!(epoch.claim_local(4), range(128, 4));
        assert_eq!(epoch.claim_local(4), range(132, 4));
    }

    #[test]
    fn ray_snapshots_ignore_manual_path_pause_and_restore_it_on_return() {
        let ctx = Arc::new(Mutex::new(RenderContext {
            suspend: Suspension {
                paused: true,
                ..Suspension::default()
            },
            ..RenderContext::default()
        }));
        assert!(snapshot_frame_inputs(&ctx).activity.paused);
        RenderContext::lock(&ctx).engine.engine = RenderEngine::RayTraced;
        assert!(!snapshot_frame_inputs(&ctx).activity.paused);
        assert!(
            RenderContext::lock(&ctx).suspend.paused,
            "keep the Path-Traced preference"
        );
        RenderContext::lock(&ctx).engine.engine = RenderEngine::PathTraced;
        assert!(snapshot_frame_inputs(&ctx).activity.paused);
    }

    /// A new input of the tracer does not compile here until it is sorted into the scene key
    /// or out of it.
    #[test]
    fn every_field_of_a_frame_is_accounted_for() {
        let inp = snapshot_frame_inputs(&Arc::new(Mutex::new(RenderContext::default())));
        assert_eq!(inp.scene_generation, 1);
        let FrameInputs {
            // In the scene key.
            engine: _,
            width: _,
            height: _,
            yaw: _,
            pitch: _,
            camera_roll: _,
            camera_pan: _,
            distance: _,
            light_yaw: _,
            light_pitch: _,
            material: _,
            lighting_preset: _,
            backdrop: _,
            surface_glare: _,
            head_shadow_deg: _,
            tray_reflection: _,
            stone_pose: _,
            max_bounces: _,
            exposure: _,
            inclusion_sigma_s: _,
            c_axis_override: _,
            alpha_axis_override: _,
            edge_rounding_radius: _,
            scene_effects: _,
            stone_width_mm: _,
            frozen_absorption_scale: _,
            active_planes: _,
            active_frosted: _,
            active_tools: _,
            fluorescence: _,
            switches: _,
            env_map: _,
            hdr_orientation: _,
            // Not a value of the picture.
            cancel: _,
            loop_flags: _,
            activity: _,
            live_epoch: _,
            export_active: _,
            live_compute_target: _,
            local_compute_target: _,
            local_preview_scale: _,
            options: _,
            holds: _,
            target_samples: _,
            material_unresolved: _,
            own_material: _,
            env_map_source: _,
            scene_generation: _,
            pose_generation: _,
            material_generation: _,
        } = inp;
    }

    /// A snapshot copies pointers: the material and the map's file name are shared while
    /// nothing they are made of changes.
    #[test]
    fn two_frames_of_one_material_share_it() {
        let mut state = RenderContext::default();
        state.set_env_map(
            Arc::new(EnvironmentMap::uniform(2, 2, [1.0; 3])),
            "C:/hdr/a.hdr",
        );
        let ctx = Arc::new(Mutex::new(state));
        let first = snapshot_frame_inputs(&ctx);
        RenderContext::lock(&ctx).yaw += 0.1;
        let second = snapshot_frame_inputs(&ctx);
        RenderContext::lock(&ctx).material_name = "Spinel".to_owned();
        let third = snapshot_frame_inputs(&ctx);

        let material = |inp: &FrameInputs| Arc::clone(inp.material.as_ref().expect("a material"));
        let source =
            |inp: &FrameInputs| Arc::clone(inp.env_map_source.as_ref().expect("a map file"));
        assert!(Arc::ptr_eq(&material(&first), &material(&second)));
        assert!(Arc::ptr_eq(&source(&first), &source(&second)));
        assert_eq!(first.material_generation, second.material_generation);
        assert_eq!(first.env_map_source.as_deref(), Some("C:/hdr/a.hdr"));
        assert!(!Arc::ptr_eq(&material(&second), &material(&third)));
        assert_eq!(material(&third).name, "Spinel");
        assert_ne!(second.material_generation, third.material_generation);
    }

    /// An idle frame snapshot shares the immutable scene-effects record
    /// with the previous snapshot instead of deep-copying its `Vec`s; an edit builds a new
    /// record that the next snapshot carries.
    #[test]
    fn an_idle_frame_snapshot_shares_the_scene_effects_record() {
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let first = snapshot_frame_inputs(&ctx);
        let second = snapshot_frame_inputs(&ctx);
        assert!(
            Arc::ptr_eq(&first.scene_effects, &second.scene_effects),
            "an unchanged effects record is shared, not deep-copied again"
        );
        assert_eq!(first.scene_effects.facet_surfaces, [] as [u32; 0]);

        RenderContext::lock(&ctx).scene_effects.facet_surfaces = vec![3, 5];
        let edited = snapshot_frame_inputs(&ctx);
        assert!(
            !Arc::ptr_eq(&first.scene_effects, &edited.scene_effects),
            "an edited effects record is a new snapshot"
        );
        assert_eq!(edited.scene_effects.facet_surfaces, vec![3, 5]);
        let again = snapshot_frame_inputs(&ctx);
        assert!(
            Arc::ptr_eq(&edited.scene_effects, &again.scene_effects),
            "the edited record is shared from then on"
        );

        RenderContext::lock(&ctx)
            .scene_effects
            .facet_surfaces
            .clear();
        let cleared = snapshot_frame_inputs(&ctx);
        assert_eq!(cleared.scene_effects.facet_surfaces, [] as [u32; 0]);
        assert!(!Arc::ptr_eq(&edited.scene_effects, &cleared.scene_effects));
    }
}
