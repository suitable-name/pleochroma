//! The `RenderContext`/`FrameInputs` state: the shared, live-mutated render
//! configuration the GUI writes into and the render loop reads a per-frame snapshot
//! from ([`frame`]), plus material resolution
//! ([`materials`]).

mod cancellation;
mod defaults;
mod effects;
mod env_map;
pub mod flags;
mod frame;
mod job_stone;
mod light;
mod materials;
mod planes_owner;
mod relative_zones;
mod row_material;
pub mod scene_identity;
mod scene_queries;
#[cfg(test)]
mod tests;
mod view_color;
mod view_pattern;
pub mod wake;

pub use cancellation::RenderContextGuard;
pub use effects::faceting_machine_of;
pub use flags::{
    Holds, PictureSwitches, PoseHolds, RemoteFlags, Suspension, ViewFollows, ViewOptions,
};
pub use frame::load_env_map;
pub(super) use frame::{FrameInputs, snapshot_frame_inputs};
pub use job_stone::{DesignNames, JobStone};
pub use light::LightStamp;
use light::LightWatch;
pub use materials::{
    MaterialOverrides, apply_material_overrides, apply_optics_overrides,
};
pub use planes_owner::{MaterialStash, PlanesOwner};
pub use relative_zones::RelativeZones;
pub use row_material::{DesignFileMaterial, RowMaterial};
use scene_identity::SceneIdentity;
pub use scene_queries::PhysicsColors;
pub use view_color::{ColorTarget, ViewColor};
pub use view_pattern::ViewColorPattern;

use crate::{
    bridge::sample_cursor::LiveEpoch,
    settings::model::{LiveComputeTarget, LocalComputeTarget, LocalPreviewScale},
};
use glam::Vec3;
use pleochroma::{
    geometry::{plane::GpuFacetPlane, tool::ToolPrimitive},
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{LightingPreset, surface::FacetingMachine},
    },
    render_setup::StonePose,
    renderer::env_map::EnvironmentMap,
};
use pleochroma_net::scene::effects::SceneEffects;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64},
};

/// Everything the render thread needs to draw one frame.
///
/// The independent switches live in the groups of [`flags`] (`suspend`, `remote`, `holds`,
/// `options`, `switches`, `follows`); the render loop's own control flags
/// (`running`, `dirty`, `redisplay_requested`) stay on the struct.
pub struct RenderContext {
    /// Image renderer and deterministic anti-aliasing options, separate from compute.
    pub engine: pleochroma::renderer::engine::EngineSpec,
    /// Live render resolution, set by the side panel's resolution pills
    /// (`gui::render::quality`). Limited to fixed choices (640x480 ... 1920x1080) because
    /// Slint cannot report a widget's rendered size to Rust. This is always the configured
    /// resolution: `local_preview_scale` and `holds.camera_moving` shadow a reduced copy per frame
    /// (see `local_preview::effective_dimensions`) and never change it, so export and remote
    /// sizing ignore preview scaling. A change resets accumulation on the next frame.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// Camera yaw.
    pub yaw: f32,
    /// Camera pitch.
    pub pitch: f32,
    /// Clockwise rotation of the image plane, radians; independent of orbit/zoom.
    pub camera_roll: f32,
    /// Where the stone sits in the picture, `[x, y]` in image half-heights (x right, y up,
    /// in the picture's axes after the roll); `[0.0, 0.0]` is centred. Applied with
    /// `Camera::with_pan` after the roll.
    pub camera_pan: [f32; 2],
    /// How far the app's own framing (Fit, the framing on load, the startup framing) moved the
    /// stone down in the picture, in image half-heights, so it sits in the free band the
    /// overlays leave over the picture. Not the cutter's pan: it is never persisted and never
    /// reaches an export, a render job, a snapshot or a wire scene. The live picture and what
    /// lies over it draw with [`Self::view_pan`].
    pub frame_shift: f32,
    /// Camera distance from the stone.
    pub distance: f32,
    /// Light yaw.
    pub light_yaw: f32,
    /// Light pitch.
    pub light_pitch: f32,
    /// Name of the selected material.
    pub material_name: String,
    /// A fully-resolved material that, when set, takes priority over `material_name` in
    /// [`Self::base_material`]. A by-name lookup cannot represent a design with
    /// no material name or unlisted RI overrides. The writer is
    /// `gui::editor::view::inspector::sync_viewport_material_link`. `None` (default) means
    /// by-name resolution only.
    pub material_override: Option<GemMaterial>,
    /// The picture toolbar's view-only body color ([`ViewColor`]: an absorption triple, see
    /// `GemMaterial::with_body_color`, plus the L*C*h editor's seven-band rows when it came
    /// from there); `None` is "Material default". Only applies while
    /// the view is NOT showing the linked open design -- there the design's own color
    /// override rides in [`Self::material_override`] and this stays dormant. Never written
    /// to a design. Read through [`Self::effective_view_body_color`] and
    /// [`Self::tinted_material_override`]; written by `gui::render::render_body_color`.
    pub view_body_color: Option<ViewColor>,
    /// The current preview stone's color pattern, scoped to its geometry owner and material.
    /// Use [`Self::set_view_color_pattern`] to change it; it is never written to a material.
    pub view_color_pattern: Option<ViewColorPattern>,
    /// What the viewport follows: the design's material and the camera (HDR map).
    pub follows: ViewFollows,
    /// Lighting preset the render uses.
    pub lighting_preset: LightingPreset,
    /// The tray the stone lies on -- `AppSettings::backdrop`; resolved with
    /// `Backdrop::resolve` at `lighting_preset` and the light pose wherever it is used.
    pub backdrop: crate::settings::model::Backdrop,
    /// Surface-glare scale, `0.0..=1.0` (`AppSettings::surface_glare`): `1.0` is the
    /// unscaled render, `0.0` hides the mirror image of the light on the table (first
    /// surface event only). Analytic presets only -- an HDR map ignores it. Scene
    /// identity includes it, so a change restarts accumulation (local and remote).
    pub surface_glare: f32,
    /// Head-shadow radius in degrees, `0.0..=30.0` (`AppSettings::head_shadow_deg`, `0.0` = off,
    /// default `16.0`): the viewer's head hiding the sky on the lit presets. An HDR map and the
    /// product-photography presets ignore it. Scene identity includes it, so a change restarts
    /// accumulation (local and remote).
    pub head_shadow_deg: f32,
    /// The picture's independent switches: the stone shadow, the frosted girdle and the
    /// denoiser (see [`PictureSwitches`]).
    pub switches: PictureSwitches,
    /// Head-on reflectance of the glossy tray under the stone, `0.0..=1.0`
    /// (`AppSettings::tray_reflection`, `0.0` = off). Studio lights with a backdrop only;
    /// other lighting declines it with a note. Scene identity includes it, so a change
    /// restarts accumulation (local and remote); the plane is cheap and resolved once per scene
    /// generation (`TrayMirrorPlan` in the render worker).
    pub tray_reflection: f32,
    /// The stone's pose on the tray (`AppSettings::stone_pose`): tilt, turn and spin in degrees,
    /// the identity being the stone as designed. Part of the camera pose of the Design
    /// picture and read through [`Self::effective_stone_pose`]; the render loop applies
    /// it to the planes, tools and material it traces, the Solid raster shows it as the camera
    /// turned by the inverse pose (`gui::render::pose_camera::solid_camera`), and the exports
    /// and render jobs carry it as it is (`SceneSnapshot::stone_pose`).
    pub stone_pose: StonePose,
    /// What the camera and the pose are doing (see [`Holds`]). Not scene fields:
    /// `scene_identity` ignores them.
    pub holds: Holds,
    /// Progressive-accumulation target for the live image. The render loop stops once local
    /// plus (while combining) the live epoch's remote samples reach it, and a settled
    /// epoch's shared cursor covers exactly `[0, target_samples)`. Passed through
    /// `EngineSpec::target_samples` each frame.
    pub target_samples: u32,
    /// Maximum number of ray bounces per path.
    pub max_bounces: u32,
    /// Exposure multiplier applied when tone-mapping.
    pub exposure: f32,
    /// Inclusion/subsurface scattering amount, applied via
    /// `GemMaterial::with_scattering_amount`. `0.0` (default) is off; useful range is
    /// `0.05` (barely perceptible) to `3.0` (milky) -- see `scattering_sigma_s`.
    pub inclusion_sigma_s: f32,
    /// Crystal-axis orientation override: `Some(axis)` replaces the resolved
    /// material's `c_axis` (skipped for isotropic materials); `None` (default, "as
    /// cut") leaves it untouched. Already resolved to a `Vec3` --
    /// `gui::optics::c_axis::angles_to_c_axis` converts the side panel's
    /// tilt/azimuth sliders here.
    pub c_axis_override: Option<Vec3>,
    /// The Second Axis (the alpha direction of a biaxial stone) that goes with
    /// [`Self::c_axis_override`]: `Some(alpha)` replaces a biaxial material's own alpha axis
    /// (skipped for uniaxial and isotropic ones); `None` (default) leaves it untouched. Set
    /// from the design's stone effects together with the Crystal Axis
    /// (`pleochroma_editor::stone_orientation::orientation_override`); part of the scene
    /// identity, so a change restarts accumulation (local and remote).
    pub alpha_axis_override: Option<Vec3>,
    /// Facet edge (meet-point) rounding radius, via `GemMaterial::with_edge_rounding`.
    /// `0.0` (default) is off (sharp edges). See `edge_rounding_radius` in
    /// `crates/pleochroma/src/optics/materials/mod.rs` for units/range.
    pub edge_rounding_radius: f32,
    /// The render physics (inclusions, play-of-color, facet surfaces, abraded edge); the
    /// default record is "none" and adds nothing to the render. See `context::effects`.
    pub scene_effects: SceneEffects,
    /// The whole stone's non-ideal facet surfaces, by plane ([`Self::claim_active_surfaces`]).
    pub surface_table: Vec<(GpuFacetPlane, u32)>,
    /// The user's faceting machine (`AppSettings::faceting_machine`), written into
    /// [`Self::scene_effects`] while the stone has a surface finish.
    pub faceting_machine: FacetingMachine,
    /// Physical stone size: girdle width in mm for absorption/scattering. `0.0`
    /// (default) is off. When positive, scales by typed mm divided by the design's
    /// measured girdle width, so the value persists across `active_planes` owner
    /// changes (catalogue browse, editor solve completion) and can scale for a
    /// different stone. See [`Self::claim_active_planes`], which logs this case.
    pub stone_width_mm: f32,
    /// The active design's facet planes.
    ///
    /// `Arc<Vec<..>>`, not a bare `Vec`: `snapshot_frame_inputs` reads them out of this
    /// struct on every render-loop iteration (~every 16ms), so a deep clone would be work
    /// repeated 60x/second for data that is usually unchanged frame to frame. An `Arc`
    /// clone there is one atomic increment instead.
    pub active_planes: Arc<Vec<GpuFacetPlane>>,
    /// The frosted facet planes of the active design: indices into [`Self::active_planes`],
    /// ascending (`Design::frosted_planes_from_solved`). Empty for every design without
    /// frosting, which keeps its render exactly as it was; the girdle toggle
    /// (`switches.girdle_frosted`) is independent and adds to it.
    ///
    /// Cleared by every claim of the planes ([`Self::claim_active_geometry`]), so a writer
    /// that knows nothing of frosting shows a polished stone; a writer that does follows its
    /// claim with [`Self::claim_active_frosted`]. An `Arc` for the same reason `active_planes`
    /// is one.
    pub active_frosted: Arc<Vec<u32>>,
    /// The concave tools that cut into [`Self::active_planes`], in cutting order; empty
    /// for every planar design (the overwhelmingly common case, so the default and every
    /// writer that knows nothing about tools leave the stone convex).
    ///
    /// Lives beside the planes rather than inside them because the planes are the convex
    /// polyhedron the tools are subtracted from, and the GPU, the guide pass and the
    /// stone-width measurement all want that polyhedron alone. Written only through
    /// [`Self::claim_active_geometry`] (or [`Self::claim_active_planes`], which clears
    /// it) so the two can never describe different stones. An `Arc` for the same reason
    /// `active_planes` is one: it is cloned into every frame's inputs.
    pub active_tools: Arc<Vec<ToolPrimitive>>,
    /// `(concave tier, placement)` of each of [`Self::active_tools`], parallel to it:
    /// bookkeeping the solid preview needs to name a tool's facet when a camera drag
    /// re-issues the geometry (`gui::render::camera_lighting`). Not scene-defining, so
    /// it is not part of the scene identity.
    pub active_placements: Vec<(usize, usize)>,
    /// How many of [`Self::active_planes`] (the leading ones) are the rough's own preform
    /// planes; `0` only for a stone that truly has no preform (the built-in placeholder cut,
    /// a planes-only claim).
    ///
    /// The solid preview builds the stone's mesh with it, so a cut plane that lies in a
    /// preform wall owns that face. Written only together with the planes, by
    /// [`Self::claim_active_geometry`] (and the writer that restores a saved stone). Not
    /// scene-defining for the traced picture, so it is not part of the scene identity.
    pub active_preform_planes: usize,
    /// The gear tooth count and index offset (in teeth) of the design whose planes are in
    /// `active_planes`. Writers set it together with the planes.
    ///
    /// A camera-drag `Reproject` request carries no `Design`, so it takes the gear info
    /// from here. Without it the solid preview would reuse the gear info of its last
    /// replan, which may belong to another design. `None` leaves the solid preview's
    /// last gear info untouched, as for the built-in placeholder cut.
    pub design_gear: Option<(u32, f64)>,
    /// Which writer last claimed the `active_planes` slot. Arbitration uses it, see
    /// [`Self::may_claim_active_planes`]. Writes go through [`Self::claim_active_planes`].
    pub planes_owner: PlanesOwner,
    /// The editor's design generation counter (`EditorState` keeps the one `Arc` for its whole
    /// life), registered by the editor's setup; `None` before that.
    pub editor_generation: Option<Arc<AtomicU64>>,
    /// Which design the editor holds, registered by the editor's setup; `None` before that.
    pub editor_document: Option<pleochroma_editor::DesignWatch>,
    /// The editor generation that was current when a Library selection or a job view last
    /// claimed the slot; `None` while anything else owns it. Also `None` when the row that
    /// claimed is the design the editor has just opened, and once the cutter has asked for the
    /// editor's design back: the editor's next solve then takes the slot. See
    /// [`Self::library_took_over_since`].
    pub catalogue_over_generation: Option<u64>,
    /// The material the shown library row resolves to as its own (the design file's, the
    /// stored one, or the one its refractive index names). Read through
    /// [`Self::shown_own_material`], which ignores it under any other owner.
    pub catalogue_own_material: Option<Arc<str>>,
    /// What that row says about its material; like the field above, only for a library row.
    pub catalogue_row: Option<Arc<RowMaterial>>,
    /// This window's optical diagnostics overlay: its controller and the facet names registered
    /// for the geometry above. Per window and per context, never a global.
    pub optical_overlay: crate::bridge::optical_overlay::OverlayState,
    /// The names of the design of the job whose stone shows while [`Self::planes_owner`] is
    /// [`PlanesOwner::Job`]; `None` under every other owner.
    pub job_design: Option<DesignNames>,
    /// Emitters resolved when the job was saved, including an explicit empty set.
    pub job_fluorescence: Option<Arc<Fluorescence>>,
    /// The displayed size of the job material, whose scale is already applied.
    pub job_material_width: Option<f32>,
    /// Exact saved light values behind the approximate viewport controls.
    pub job_light: Option<scene_queries::JobLight>,
    /// Why the design cannot be traced honestly, as a cutter-facing message. `None` when
    /// tracing is valid. Set when a design has no material name and its refractive index
    /// matches no built-in preset, or when it names a material that is neither a built-in
    /// nor a saved custom material. The render is refused rather than substituting Diamond.
    /// Shown in the viewport banner (`ViewportModel.trace_refusal`). `SceneSnapshot::capture`,
    /// the remote dispatch tick and the tilt-video export also refuse while this is set.
    pub material_unresolved: Option<String>,
    /// The editor's viewport material, kept while a library row or a job's stone shows and
    /// given back by the first claim of the planes slot that is neither. Without it, a row
    /// with no material would leave its refusal in [`Self::material_unresolved`] and
    /// tracing suspended.
    pub editor_material_stash: Option<MaterialStash>,
    /// User-defined gem materials.
    ///
    /// Shared with the background jobs. A writer changes it with
    /// `Arc::make_mut`, which copies the list only while a job still holds it. Not a scene
    /// field: the scene follows the one material that is traced.
    pub custom_materials: Arc<Vec<GemMaterial>>,
    /// The zones, as stored, of the materials of [`Self::custom_materials`] that scale with the
    /// stone, and the width the list is sized for. Not a scene field.
    pub relative_zones: RelativeZones,
    /// The Stone tab's color-named presets for its buttons and clicks. Not a scene field.
    pub color_presets: pleochroma_cut_core::crystal_axis::ColorPresetMemo,
    /// Name -> specific gravity for custom catalogue materials. A side channel to
    /// [`Self::custom_materials`], not on `GemMaterial`, since SG does not affect optical
    /// tracing. Kept in lock-step by `gui::optics::custom_materials` and the startup load.
    /// `Arc<Vec<..>>` for cheap cloning into per-frame snapshots.
    pub custom_material_specific_gravity: Arc<Vec<(String, f64)>>,
    /// Name -> the entered crystal system, hardness, toughness, cleavage, fracture, care and
    /// source for a custom material. A side channel to [`Self::custom_materials`] like the
    /// specific gravity above: the Stone tab's Gem Data card and the Material Reference read
    /// it. Only materials with at least one entered value are listed. Kept in lock-step by
    /// `gui::optics::custom_materials` and the startup load.
    pub custom_material_gem_data:
        Arc<Vec<(String, pleochroma_editor::material_reference::CustomGemData)>>,
    /// Names of the custom materials whose active color mode is Physics (a recipe renders
    /// them). A side channel to [`Self::custom_materials`] like the specific gravity above,
    /// since `GemMaterial` has no color-mode field. Kept in lock-step by
    /// `gui::optics::custom_materials`. Read through [`Self::physics_color`].
    pub custom_material_physics: Arc<Vec<String>>,
    /// The own light sources of the custom materials whose color mode is Physics,
    /// resolved from their recipes (`ColorMode::fluorescence`). A side channel beside
    /// [`Self::custom_material_physics`], never inside `GemMaterial`, so every other
    /// material renders unchanged. Only materials with at least one source are listed.
    /// Read through [`Self::active_fluorescence`].
    pub custom_material_fluorescence: Arc<Vec<(String, Arc<Fluorescence>)>>,
    /// A native file whose top-level color was edited while its physics recipe was still
    /// stored: the material the recipe would restore, held until the user picks "keep
    /// physics recipe" or "use edited color" (`PhysicscolorModel.color_conflict_*`).
    /// The recipe's own light sources ride along (see [`Self::custom_material_fluorescence`]).
    pub pending_color_choice: Option<(String, GemMaterial, Fluorescence)>,
    /// Shutdown signal for the render thread. Setting this `false` ends the loop
    /// *permanently* -- never reuse this as a pause mechanism; see `suspend.paused`.
    pub running: bool,
    /// Whether the context changed since the last render.
    pub dirty: bool,
    /// What suspends rendering besides `running`: the cutter's pause and the hidden picture
    /// (see [`Suspension`]).
    pub suspend: Suspension,
    /// Asks for one display cycle of the samples that are there, without a new accumulation.
    /// Set by the guard of `RenderContext::lock` after every edit that cancels a pass, because
    /// the cancelled pass may have held the picture that was due, and by the denoise switch.
    /// Read and cleared with `dirty` in `snapshot_frame_inputs`. Does nothing on its own
    /// while `RenderContext::effective_live_target` is `RemoteOnly`, since that mode
    /// suspends this loop entirely -- see the toggle callback's own doc comment for
    /// how that case redraws instead (`orchestrator::tick::update::redraw_from_epoch`,
    /// called directly from the callback).
    pub redisplay_requested: bool,
    /// Whether a settled epoch's remote work owns the displayed image, and whether that epoch
    /// is a final-picture one (see [`RemoteFlags`]).
    pub remote: RemoteFlags,
    /// The current settle's shared sample budget and merged remote contribution --
    /// see `bridge::sample_cursor::live`. Set together with `remote.active`/`dirty`
    /// in one locked mutation by the orchestrator's `start_remote_render`; cleared
    /// together with `remote.active` by [`Self::release_remote`]. Never carried from
    /// one epoch into the next: a new settle always installs a fresh one.
    ///
    /// `Arc`: the same instance the orchestrator's remote lane merges finished chunks
    /// into; the render thread only claims ranges from it and reads its sums.
    pub live_epoch: Option<Arc<LiveEpoch>>,
    /// A COUNT, not a `bool`, of the high-resolution render jobs currently in flight --
    /// the batch preview, the batch tilt-curve sweep, and a fanned-out hi-res export
    /// queue each increment this on start and decrement it on every exit path (success,
    /// error, cancel, or an unwinding `Drop` guard). A single shared `bool` would
    /// let one job's own cleanup re-enable local tracing while a SECOND job (e.g. a
    /// tilt batch finishing mid-export) is still running. Suspends local tracing like
    /// `suspend.paused`/`suspend.tab_visible`/`remote.active` (and contending for `GpuBackend`'s shared
    /// `Mutex`) whenever this is above zero -- see [`Self::export_active`] for the
    /// `bool` view every read site still wants. Must never be observable as a
    /// user-visible pause -- flipping `suspend.paused` instead would corrupt its restore.
    pub export_active_count: u32,
    /// Live rendering's Local/Remote/Local+Remote choice -- see
    /// `LiveComputeTarget`. Read fresh by `orchestrator::poll_tick` at every settle
    /// (so a change applies on the NEXT settle) and every frame by the render loop.
    pub live_compute_target: LiveComputeTarget,
    /// Local live-rendering CPU/CPU+GPU/GPU choice -- see `LocalComputeTarget`. Read
    /// fresh every frame by `accumulate_frame_samples_cancellable`, so a settings change applies
    /// immediately with no restart. `CpuGpu` (default) is the hybrid
    /// behaviour -- see that function's doc comment for how.
    pub local_compute_target: LocalComputeTarget,
    /// Local preview-then-settle rendering: resolution reduction while the camera is
    /// moving. `Off` (default) makes `local_preview::effective_dimensions` return
    /// `width`/`height` unchanged regardless of `holds.camera_moving`.
    pub local_preview_scale: LocalPreviewScale,
    /// The still-view options of the viewport (see [`ViewOptions`]).
    pub options: ViewOptions,
    /// HDR environment maps: `Some(map)` replaces the analytic studio rig with a loaded
    /// Radiance `.hdr` panorama as the render loop's `EnvironmentSource` (see
    /// `pleochroma::renderer::env_map`). `None` (default) is the studio rig.
    ///
    /// `Arc`, not a bare `EnvironmentMap`: `snapshot_frame_inputs` clones this field every
    /// frame, and a decoded panorama can be tens of megabytes.
    /// Written by the environment-map load and clear callbacks and by the lighting presets.
    pub env_map: Option<Arc<EnvironmentMap>>,
    /// The file [`Self::env_map`] was decoded from: the map actually in use, which a saved
    /// lighting, a design's lighting and a render job's view store. Always written with
    /// `env_map` ([`Self::set_env_map`], [`Self::clear_env_map`]), so it names the shown map
    /// and never a path the cutter only typed.
    pub env_map_source: Option<Arc<str>>,
    /// The saved map the startup reload is still decoding on the HDR worker. While it is in
    /// flight no map is shown yet, but the saved source is the cutter's map, so a lighting saved
    /// meanwhile records it ([`Self::loaded_env_source`]). Set only
    /// while the normal lighting is on screen: behind another lighting the wait is kept with
    /// the remembered normal lighting ([`Self::take_saved_env_reload`]).
    pub env_map_pending: Option<String>,
    /// Yaw of the HDR map in radians, `0..TAU` (`0.0` is the map as loaded). Read only
    /// while [`Self::env_map`] is `Some`; the light controls turn it then. Written by
    /// `gui::render::camera_lighting`, the map loader (which resets it) and the settings.
    pub hdr_yaw: f32,
    /// The content-derived scene generation counter behind
    /// [`Self::scene_generation`] -- see [`scene_identity`]. Never written directly;
    /// `Default::default()` is the only sensible initial value.
    pub scene_identity: SceneIdentity,
    /// The latest locally completed final pass for the screenshot proof.
    #[cfg(feature = "ui-harness")]
    pub(crate) optical_pass: Option<crate::harness_support::optical_pose::OpticalPass>,
    /// Cancellation shared by render and display work for the current scene/activity.
    /// Snapshots reuse it until invalidated; a cancelled token is never reset.
    pub frame_cancel: Arc<AtomicBool>,
    /// The window accepted Close. This token survives render-loop recreation and is never reset.
    pub view_closed: Arc<AtomicBool>,
    /// Woken by every committed edit of this context, the stop of the loop included; the
    /// render loop waits on it when it backs off after a failed pass.
    pub wake: Arc<wake::LoopWake>,
    /// Told by the edit lock when an edit changed the light.
    pub light_watch: LightWatch,
}

impl RenderContext {
    /// [`Self::stone_pose`] clamped to its ranges, on both tabs.
    ///
    /// The traced picture, the shadow, the mirror, the Solid view's camera and the scene identity
    /// read this, not the raw field.
    #[must_use]
    pub fn effective_stone_pose(&self) -> StonePose {
        self.stone_pose.clamped()
    }

    /// [`Self::catalogue_own_material`] while a library row owns the viewport, else `None`:
    /// a render job's stone has no material of its own to differ from.
    #[must_use]
    pub fn shown_own_material(&self) -> Option<Arc<str>> {
        matches!(self.planes_owner, PlanesOwner::Catalogue { .. })
            .then(|| self.catalogue_own_material.clone())
            .flatten()
    }

    /// The immutable snapshot of [`Self::scene_effects`] that frames share: rebuilt only when
    /// the record differs from the cached snapshot, so an idle frame snapshot clones an `Arc`
    /// instead of the record's `Vec`s and `String`.
    pub(super) fn shared_scene_effects(&mut self) -> Arc<SceneEffects> {
        self.scene_identity.effects_snapshot(&self.scene_effects)
    }

    /// Whether ANY high-resolution render job currently suspends local tracing -- the
    /// `bool` view of [`Self::export_active_count`] every existing reader wants.
    #[must_use]
    pub const fn export_active(&self) -> bool {
        self.export_active_count > 0
    }

    /// Releases every piece of live remote state together -- `remote.active` and the
    /// epoch (its cursor, remote sums and in-flight chunk accumulator all live inside
    /// [`LiveEpoch`]) -- and marks the frame `dirty` so local tracing restarts from a
    /// clean buffer. The one function every discard path calls (drag, a failure in
    /// `RemoteOnly`, a live-compute-target change): local samples claimed from the
    /// released epoch's cursor are not a prefix, so continuing to accumulate on top of
    /// them with the plain `accum_samples` offset would re-trace indices.
    pub fn release_remote(&mut self) {
        self.clear_remote_state();
        self.dirty = true;
    }

    /// [`Self::release_remote`] without touching `dirty` -- for the render loop's own
    /// release, which happens on a frame that is ALREADY resetting its accumulation
    /// because of the `dirty` it just consumed (setting it again would throw away one
    /// more frame for nothing, and clearing it could swallow a callback's fresh one).
    /// The loop calls it through `lock_for_loop`, so the frame in work goes on.
    pub fn clear_remote_state(&mut self) {
        self.remote.active = false;
        self.live_epoch = None;
        self.remote.display_only = false;
        self.remote.answered = false;
    }

    /// Releases the epoch of a failed remote picture. A Remote Only view that was still tracing
    /// here goes on; one that had stopped starts again.
    pub fn release_failed_remote(&mut self) {
        let stopped = self.remote.answered;
        self.clear_remote_state();
        if stopped {
            self.dirty = true;
        }
    }

    /// The live compute target the render loop and the orchestrator actually act on:
    /// [`Self::live_compute_target`], except that a final-picture epoch
    /// (`remote.display_only`) turns `Both` into `RemoteOnly` -- local tracing
    /// pauses after the handoff and the remote's display frames are the image.
    #[must_use]
    pub const fn effective_live_target(&self) -> LiveComputeTarget {
        effective_live_target(self.live_compute_target, self.remote.display_only)
    }
}

/// [`RenderContext::effective_live_target`]'s pure rule: a final-picture epoch
/// (`display_only`) cannot combine 8-bit remote frames with local samples, so `Both`
/// acts as `RemoteOnly`; every other combination is unchanged.
#[must_use]
pub const fn effective_live_target(
    target: LiveComputeTarget,
    display_only: bool,
) -> LiveComputeTarget {
    match (target, display_only) {
        (LiveComputeTarget::Both, true) => LiveComputeTarget::RemoteOnly,
        (other, _) => other,
    }
}
