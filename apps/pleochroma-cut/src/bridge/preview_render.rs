//! Renders the two cached catalogue-preview images (front and top) of one design, and picks
//! which built-in [`GemMaterial`] preset to render it in.
//!
//! Storage lives in `pleochroma_vault::model::preview`, which stays `pleochroma`-free, so the
//! rendering and the `GemMaterial::built_in()` -> `RiPresetCandidate` adaptation live
//! here. `gui::batch::preview` is the one caller: it renders each [`PreviewView`] with
//! [`render_view`] or [`render_view_remote_checked`], then saves both views with
//! `Database::save_preview_images`.
//!
//! # Camera convention: front = pitch 0, top = pitch 90 degrees
//!
//! `Camera::new`'s origin is `(d*cos(p)*sin(y), d*sin(p), d*cos(p)*cos(y))`, so at
//! `pitch = 90 deg` the camera sits directly overhead (`origin = (0, d, 0)`) for any `yaw`,
//! and at `pitch = 0` it lies on the horizontal plane. [`PreviewView::pitch`] uses the same
//! table-up pole as `pleochroma::color::metrics::evaluate_full_axis_profile_at_azimuth`, so
//! "top" means table-up, face-up everywhere.
//!
//! # Sizing: the chosen default
//!
//! `settings::model::{DEFAULT_PREVIEW_SIZE, DEFAULT_PREVIEW_SPP}` are 160x160 at 256 spp:
//! about 1.1 s per image on 16 cores, small enough for a diagram-list card and clean at that
//! size. Both are settings (`AppSettings::preview_size`/`preview_spp`), since they trade
//! quality for time.
//!
//! # Render path
//!
//! A path-traced batch prepares each view on a producer thread (`prepare_view`) and hands it to
//! one GPU stream; the sums that come back are finished with [`finish_view`]. A view the card
//! declines is traced on the processor from the same [`ViewScene`]. [`render_view`] draws without
//! a card: the Ray-Traced previews, and every preview of a build without the `gpu` feature.
//! Cancellation ends a trace within one sample of each thread; panics are contained per view in
//! `gui::batch::preview`.

use crate::bridge::{
    StopCheck,
    export_thread::{self, SceneSnapshot, TrayOptions},
};
use glam::Vec3;
#[cfg(feature = "gpu")]
use pleochroma::{
    optics::raytracer::surface::SurfaceScene,
    renderer::{
        gpu::frame::{DeclineReason, PreparedPicture},
        gpu_backend::GpuSceneRef,
    },
};
use pleochroma::{
    geometry::{plane::GpuFacetPlane, tool::ToolPrimitive},
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            Camera, CameraError, DEFAULT_FOV_DEG, DEFAULT_POSE, FrameSolveReport, LightingPreset,
            transport::PreparedMaterialError,
        },
    },
    render_setup::Backdrop,
    renderer::tonemap::tonemap_to_rgba,
};
use pleochroma_net::scene::effects::SceneEffects;
use pleochroma_vault::model::material_match::RiPresetCandidate;
use std::{
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, AtomicI32, Ordering},
    },
};

mod cpu_permits;
mod fingerprint;
mod ray;
mod remote_view;
mod solid;
#[cfg(test)]
pub use ray::RayPoseError;
pub use ray::render_rgba_at_pose_ray;
#[cfg(test)]
use remote_view::{Step, classify, remote_snapshot};
pub use remote_view::{checked_preview_png, remote_batch_item, render_view_remote_checked};

pub use fingerprint::{
    AxisKey, CacheKind, EffectsKey, FingerprintMaterial, cache_fingerprint, cache_fingerprint_with,
    frosting_hash, untraceable_text, unusable_geometry_text,
};
pub use solid::{SolidPreviewError, StandIn, preview_distance};

/// Refractive index is conventionally quoted at the sodium D line -- see
/// `pleochroma_vault::model::material_match`'s module doc comment for why every
/// [`RiPresetCandidate`] built here must evaluate `GemMaterial::dispersion` at exactly
/// this wavelength to match the convention a design's own stored (scraped)
/// `refractive_index` already uses.
///
/// `pub` for `gui::material_quality`'s `on_material_changed` handler, which uses this exact
/// constant rather than a bare `589.3`.
pub const SODIUM_D_NM: f32 = 589.3;

/// Evaluates `material`'s refractive index at the sodium D line ([`SODIUM_D_NM`]) --
/// the per-material conversion [`ri_candidates`] applies to every built-in preset,
/// factored out for a caller that only needs one material's RI. Used by
/// `gui::material_quality`'s `on_material_changed` handler to default the
/// RI-tolerance filter's centre to the material currently loaded in the viewport.
#[must_use]
pub fn material_ri_at_sodium_d(material: &GemMaterial) -> f64 {
    f64::from(material.dispersion.evaluate(SODIUM_D_NM))
}

/// Yaw of every preview: the shared `DEFAULT_POSE`, not the live view's own default
/// (`DEFAULT_CAMERA_YAW`). Both views of a design use it.
const PREVIEW_YAW: f32 = DEFAULT_POSE.yaw;
/// The camera distance of a preview whose planes do not close a solid. Every other stone is
/// fitted into the picture (`solid::preview_distance`).
const PREVIEW_DISTANCE: f32 = DEFAULT_POSE.distance;
/// Light yaw of every preview and tilt sweep, in radians.
///
/// It is fixed, not the live viewport's light: a filter over stored curves, such as "windowing
/// stays under 20% within +/-45 degrees", only means the same thing if every design was swept under
/// the same light.
pub const PREVIEW_LIGHT_YAW: f32 = 0.85;
/// Light pitch of every preview and tilt sweep, in radians, fixed like [`PREVIEW_LIGHT_YAW`].
pub const PREVIEW_LIGHT_PITCH: f32 = 0.95;
/// The lighting preset a remote tilt request's `SceneState` carries.
///
/// The ISO hemisphere, the grading standard the optimizer's `CANONICAL_LIGHTING_PRESET` also
/// names. The sweep takes no lighting: a worker ignores it, and it is not part of the
/// tilt-curve cache fingerprint.
pub const BATCH_TILT_LIGHTING_PRESET: LightingPreset = LightingPreset::IsoHemisphere;
/// Exposure of every catalogue preview. Part of the preview fingerprint
/// (`fingerprint::cache_fingerprint`), so changing it renders the previews again.
const PREVIEW_EXPOSURE: f32 = 1.0;
/// The lighting rig every catalogue preview renders under: a bright WHITE surround
/// ([`LightingPreset::WhiteTray`]: perfectly uniform walls and a bright floor, D65, no
/// black cards and no spot), so a stone's body color reads at its swatch value and the
/// windows of the top view are white instead of black. Chosen over `ShopLights`, whose
/// floor is dark (0.05) and whose pinpoint spark would put hot spots into a catalogue
/// comparison.
///
/// This is a catalogue decision only. The live viewport's default rig is `LightTent`
/// (`DEFAULT_LIGHTING_RIG`, "Light tent + black cards"): a photo tent is the right model
/// for looking at one stone, a white surround the right one for comparing many stones'
/// colors side by side. The Compare window's Traced mode renders under this same rig, so
/// a compared stone still reads like a thumbnail of itself.
const PREVIEW_LIGHTING_PRESET: LightingPreset = LightingPreset::WhiteTray;
/// Radius in degrees of the observer's head shadow in a catalogue preview (the live view's
/// default is 16): smaller, so the shadow does not black out the table of a stone seen
/// from above. Part of the preview fingerprint.
const PREVIEW_HEAD_SHADOW_DEG: f32 = 8.0;
/// The tray every catalogue preview renders on: the user's Preview Backdrop
/// (`AppSettings::thumbnail_backdrop`, Grey by default, so a colorless stone stands apart
/// from it), as a [`Backdrop`] index. Held here, process-wide, so every preview path (local,
/// remote, Ray-Traced drafts, the Compare window) and the preview fingerprint read the same
/// choice; the settings wiring sets it at startup and on every change
/// ([`set_thumbnail_backdrop`]).
static THUMBNAIL_BACKDROP: AtomicBackdrop = AtomicBackdrop::new(Backdrop::Grey);

/// A [`Backdrop`] that every thread can read and set, kept as its index.
struct AtomicBackdrop(AtomicI32);

impl AtomicBackdrop {
    /// A store that starts with `backdrop`.
    const fn new(backdrop: Backdrop) -> Self {
        Self(AtomicI32::new(backdrop.index()))
    }

    /// Keeps `backdrop` in place of the one held.
    fn set(&self, backdrop: Backdrop) {
        self.0.store(backdrop.index(), Ordering::Relaxed);
    }

    /// The backdrop held.
    fn get(&self) -> Backdrop {
        Backdrop::from_index(self.0.load(Ordering::Relaxed))
    }
}

/// Sets the tray previews are drawn on. It is part of the preview fingerprint, so stored
/// previews become outdated.
pub fn set_thumbnail_backdrop(backdrop: Backdrop) {
    THUMBNAIL_BACKDROP.set(backdrop);
}

/// The Preview Backdrop as it is set now. A request reads it once, on the window thread, and
/// its worker resolves it with [`PreviewOptics::of`].
pub fn thumbnail_backdrop() -> Backdrop {
    THUMBNAIL_BACKDROP.get()
}

/// The name of the thumbnail tray in the preview fingerprint (with `TRAY_MODEL_VERSION`),
/// instead of a radiance, so a change of the light pose or the preview rig leaves the
/// fingerprint alone. A change of the tray model makes stored previews stale.
#[cfg(test)]
fn thumbnail_backdrop_name() -> &'static str {
    backdrop_name(thumbnail_backdrop())
}

/// The fingerprint name of `backdrop` (see `thumbnail_backdrop_name`).
const fn backdrop_name(backdrop: Backdrop) -> &'static str {
    match backdrop {
        Backdrop::AsLit => "as-lit",
        Backdrop::Grey => "grey",
        Backdrop::White => "white",
        Backdrop::Black => "black",
    }
}

/// The tray radiance every preview carries: the thumbnail tray resolved under
/// [`PREVIEW_LIGHTING_PRESET`] at the fixed preview light pose.
///
/// Every choice is resolved ONCE per process. The resolve integrates the rig's irradiance
/// (about 2-3 ms). The library keeps the last few values for all callers; the live view, the
/// exports and the preview workers ask for other lights, so a call per preview would push their
/// values out.
fn tray_radiance(backdrop: Backdrop) -> f32 {
    static TRAYS: LazyLock<[f32; 4]> = LazyLock::new(|| {
        [0, 1, 2, 3].map(|index| {
            Backdrop::from_index(index).resolve(
                PREVIEW_LIGHTING_PRESET,
                PREVIEW_LIGHT_YAW,
                PREVIEW_LIGHT_PITCH,
            )
        })
    });
    TRAYS[usize::try_from(backdrop.index()).unwrap_or(1)]
}

/// The preview optics that a job's pictures and its cache key share, resolved ONCE from the
/// process-wide Preview Backdrop: the tray choice and its radiance. A job carries one value
/// ([`PreviewJob::optics`]), so its two views, every backend (GPU, CPU, remote worker,
/// Ray-Traced) and the fingerprint it is stored under ([`cache_fingerprint_with`]) cannot see
/// two different backdrops when the setting changes while the job runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreviewOptics {
    backdrop: Backdrop,
    radiance: f32,
}

impl PreviewOptics {
    /// The optics of `backdrop`.
    #[must_use]
    pub fn of(backdrop: Backdrop) -> Self {
        Self {
            backdrop,
            radiance: tray_radiance(backdrop),
        }
    }

    /// The optics of the Preview Backdrop as it is set now: read it once per job.
    #[must_use]
    pub fn current() -> Self {
        Self::of(thumbnail_backdrop())
    }

    /// The tray radiance every picture of the job carries.
    #[must_use]
    pub const fn radiance(self) -> f32 {
        self.radiance
    }

    /// The backdrop choice.
    #[must_use]
    pub const fn backdrop(self) -> Backdrop {
        self.backdrop
    }
}

/// Surface glare of every preview (the live view's neutral value). Part of the preview
/// fingerprint, with the tray name: both decide pixels.
const PREVIEW_SURFACE_GLARE: f32 = 1.0;

/// Which of the two cached preview images a [`render_view`] call produces -- see this
/// module's doc comment for the pitch each maps to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewView {
    /// Edge-on / profile view: `pitch = 0`, on the horizontal plane.
    Front,
    /// Table-up / face-up view: `pitch = 90 degrees`, straight overhead.
    Top,
}

impl PreviewView {
    #[must_use]
    const fn pitch(self) -> f32 {
        match self {
            Self::Front => 0.0,
            Self::Top => pleochroma::optics::raytracer::camera::FACE_UP_PITCH,
        }
    }
}

/// Whether `material` carries no color zones.
const fn is_unzoned(material: &GemMaterial) -> bool {
    material.zoning.is_none()
}

/// Builds the `RiPresetCandidate` list `pleochroma_vault::model::material_match::
/// pick_ri_preset` matches a design's own refractive index against -- one candidate per
/// `GemMaterial::built_in()` entry, evaluated at the sodium D line (see
/// [`SODIUM_D_NM`]). The one place in this crate that performs this adaptation, since
/// `pleochroma_vault` is deliberately `pleochroma`-free.
///
/// A built-in with color zones (the zoned Ametrine) is left out: the pick is a
/// write-once guess for a design that names no material, and a bicolor guess would make every
/// preview and tilt curve of such a design two-colored.
#[must_use]
pub fn ri_candidates() -> Vec<RiPresetCandidate> {
    GemMaterial::built_in()
        .iter()
        .filter(|material| is_unzoned(material))
        .map(|material| {
            let refractive_index = material_ri_at_sodium_d(material);
            RiPresetCandidate {
                name: material.name.clone(),
                refractive_index,
            }
        })
        .collect()
}

/// Everything one [`render_view`] call needs about the design being rendered, bundled
/// so that function's signature stays short. `planes`/`material` are already fully
/// resolved by the caller (`gui::batch::preview`); this module only renders what it's
/// given.
pub struct PreviewJob<'a> {
    /// Image-forming engine, independent of local/remote compute.
    pub engine: pleochroma::renderer::engine::EngineSpec,
    /// Facet planes of the stone.
    pub planes: &'a [GpuFacetPlane],
    /// The concave tools cut into `planes` (grooves, dimples), empty for a planar design:
    /// the stone is rendered WITH them, as the Compare window and the exports render it
    /// (`gui::editor::CataloguePlanes::render_tools`). The GPU traces them with the planes
    /// (`GpuBackend::try_accumulate_geom`, up to `GPU_MAX_TOOL_PRIMITIVES`); beyond that the
    /// CPU tracer does.
    pub tools: &'a [ToolPrimitive],
    /// The planes the design frosts: ascending indices into `planes`
    /// (`gui::editor::resolve_catalogue_planes_with_frosting`), traced `Frosted` locally and
    /// on a remote worker, as the live viewport and the exports trace them. Empty for a
    /// polished design.
    pub frosted: &'a [u32],
    /// Whether the design frosts its girdle band (`render_effects.girdle_frosted`), traced
    /// `Frosted` in addition to `frosted`, locally and on a remote worker, as the live viewport and
    /// the exports trace it.
    pub girdle_frosted: bool,
    /// The design's render physics (inclusions, play-of-color, facet surface finish, abraded
    /// edge) with the user's faceting machine; the default record for a design that sets none.
    /// The Ray-Traced engine draws only its ground facets.
    pub effects: &'a SceneEffects,
    /// Gem material the stone is rendered with.
    pub material: &'a GemMaterial,
    /// The material's physics color data, as the viewport traces it; `None` without any. The
    /// picture is then traced on the CPU, and the Ray-Traced engine refuses it.
    pub physics_color: Option<&'a Arc<Fluorescence>>,
    /// Square render dimension in pixels: `AppSettings::preview_size` or a caller override.
    pub size: u32,
    /// Samples per pixel -- `AppSettings::preview_spp`.
    pub spp: u32,
    /// Bounce cap of the render. Fixed rather than a setting: see
    /// `gui::batch::preview::engine::PREVIEW_MAX_BOUNCES`.
    pub max_bounces: u32,
    /// The backdrop optics of the whole job, resolved once ([`PreviewOptics::current`] at the
    /// start of the job): both views and every backend read this, never the global setting.
    pub optics: PreviewOptics,
    /// The camera distance that fits the stone ([`preview_distance`]), one for both views.
    pub distance: f32,
}

/// The scene of a preview: `stone` in the previews' light and framing, seen from `pose`
/// (yaw, pitch, distance, roll).
fn studio_scene(
    stone: &PoseScene<'_>,
    (yaw, pitch, distance, roll): (f32, f32, f32, f32),
    max_bounces: u32,
    optics: PreviewOptics,
) -> SceneSnapshot {
    SceneSnapshot {
        camera_roll: roll,
        // Centred, whatever the live view's framing.
        camera_pan: [0.0, 0.0],
        // The stone as designed, whatever the Stone Pose.
        stone_pose: pleochroma::render_setup::StonePose::IDENTITY,
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        optical_diagnostics: None,
        yaw,
        pitch,
        distance,
        light_yaw: PREVIEW_LIGHT_YAW,
        light_pitch: PREVIEW_LIGHT_PITCH,
        material: stone.material.clone(),
        lighting_preset: PREVIEW_LIGHTING_PRESET,
        max_bounces,
        exposure: PREVIEW_EXPOSURE,
        backdrop: optics.radiance(),
        active_planes: stone.planes.to_vec(),
        // A concave design's grooves and dimples; empty for a planar one.
        tools: stone.tools.to_vec(),
        fluorescence: stone.physics_color.cloned().unwrap_or_default(),
        // The planes the design frosts and its girdle band, as the live viewport traces them.
        // Empty when nothing is frosted, which means every facet is Polished.
        facet_finishes: pleochroma::geometry::facet_finishes_with_frosted(
            stone.planes,
            stone.girdle_frosted,
            stone.frosted,
        ),
        // Previews use the analytic studio rig, never an HDR map: a batch must not depend
        // on whatever map the live viewport had loaded.
        env_map: None,
        hdr_orientation: pleochroma::renderer::env_map::HdrOrientation::default(),
        surface_glare: PREVIEW_SURFACE_GLARE,
        head_shadow_deg: PREVIEW_HEAD_SHADOW_DEG,
        tray: TrayOptions::NONE,
        effects: stone.effects.cloned().unwrap_or_default(),
    }
}

/// The camera `scene` is seen through.
fn scene_camera(scene: &SceneSnapshot) -> Result<Camera, CameraError> {
    Ok(
        Camera::new(scene.yaw, scene.pitch, scene.distance, DEFAULT_FOV_DEG)?
            .with_roll(scene.camera_roll)
            .with_pan(scene.camera_pan),
    )
}

/// One catalogue view's scene: the CPU tracer's snapshot and camera, and the source of the GPU request.
///
/// Built once per view by [`ViewScene::new`]. The GPU request borrows from it
/// ([`Self::with_gpu_scene`]), so the snapshot stays usable for the CPU tracer after the GPU copy
/// has been handed to a stream ([`prepare_view`]).
pub struct ViewScene {
    scene: SceneSnapshot,
    camera: Camera,
    size: u32,
    spp: u32,
}

impl ViewScene {
    /// The scene of `job`'s `view`, in the catalogue lighting and framing.
    ///
    /// # Errors
    ///
    /// [`CameraError`] when the view's pose does not make a camera.
    fn new(job: &PreviewJob<'_>, view: PreviewView) -> Result<Self, CameraError> {
        let pose = (PREVIEW_YAW, view.pitch(), job.distance, 0.0);
        let scene = studio_scene(&pose_scene_of(job), pose, job.max_bounces, job.optics);
        let camera = scene_camera(&scene)?;
        Ok(Self {
            scene,
            camera,
            size: job.size,
            spp: job.spp,
        })
    }

    /// Square picture size in pixels.
    #[cfg(feature = "gpu")]
    #[must_use]
    pub const fn size(&self) -> u32 {
        self.size
    }

    /// Samples per pixel of the picture.
    #[cfg(feature = "gpu")]
    #[must_use]
    pub const fn spp(&self) -> u32 {
        self.spp
    }

    /// The lighting of this view's picture: the studio light of its snapshot, turned for the
    /// view's camera, as the CPU batch takes it.
    #[cfg(any(feature = "gpu", test))]
    fn lighting(&self) -> pleochroma::optics::raytracer::EnvironmentSource<'_> {
        self.scene.lighting_for(&self.camera, self.scene.yaw)
    }

    /// Runs `f` with the GPU request of this view: the scene, and the surface input of its trace.
    ///
    /// The concave tools ride with the planes to the GPU (they are `self.scene.tools`, the
    /// job's own); a stone beyond the kernels' tool limit declines there and is traced on the
    /// CPU, which reads them too. The facet surfaces, machine and abraded edge travel with the
    /// request; the CPU fallback reads them from the scene.
    #[cfg(feature = "gpu")]
    fn with_gpu_scene<R>(&self, f: impl FnOnce(&GpuSceneRef<'_>, SurfaceScene<'_>) -> R) -> R {
        let environment = self.lighting();
        let traced = self.scene.traced_material();
        let gpu_scene = GpuSceneRef {
            interior_extent: None,
            camera: &self.camera,
            width: self.size,
            height: self.size,
            planes: &self.scene.active_planes,
            facet_finishes: &self.scene.facet_finishes,
            material: &traced,
            max_bounces: self.scene.max_bounces,
            environment,
            estimator: None,
        };
        let facet_surfaces = self.scene.facet_surfaces();
        let surface = self.scene.surface_scene(&facet_surfaces);
        f(&gpu_scene, surface)
    }

    /// Traces the whole picture on the CPU and returns its sums.
    ///
    /// Each fallback render takes its fair share of the core pool and spawns exactly that many
    /// threads (see `cpu_permits`).
    ///
    /// `None` when the view's material cannot be prepared (the view has no picture), or when
    /// `cancel` ended the trace.
    #[cfg(feature = "gpu")]
    #[must_use]
    pub fn trace_on_cpu(&self, cancel: &AtomicBool) -> Option<(Vec<Vec3>, FrameSolveReport)> {
        let mut accum = vec![Vec3::ZERO; (self.size as usize) * (self.size as usize)];
        let report = self.trace_on_cpu_into(&mut accum, cancel)?;
        Some((accum, report))
    }

    /// [`Self::trace_on_cpu`] into a zeroed `accum` of `size * size` sums.
    fn trace_on_cpu_into(
        &self,
        accum: &mut [Vec3],
        cancel: &AtomicBool,
    ) -> Option<FrameSolveReport> {
        let permits = cpu_permits::acquire_share();
        let report = export_thread::batch::render_batch_with_threads(
            (self.size, self.size),
            self.spp,
            0,
            &self.camera,
            &self.scene,
            accum,
            (permits.threads(), &|| cancel.load(Ordering::Relaxed)),
        )
        .inspect_err(|error| {
            tracing::warn!(%error, "preview: the view's material cannot be prepared; no picture");
        })
        .ok()?;
        (!cancel.load(Ordering::Relaxed)).then_some(report)
    }
}

/// A view prepared for the GPU stream: its CPU-built GPU copy, or why the GPU cannot take it.
///
/// `scene` stays with the caller for the CPU tracer, which takes the view when the stream
/// declines it or the device is lost.
#[cfg(feature = "gpu")]
pub struct PreparedView {
    /// The view's scene, for the CPU tracer.
    pub scene: ViewScene,
    /// The picture for `GpuStream::submit`, or the producer-side decline.
    pub picture: Result<PreparedPicture, DeclineReason>,
}

/// Why a view with physics color data is not the GPU's.
#[cfg(feature = "gpu")]
const PHYSICS_COLOR_ON_CPU: &str =
    "A material that glows under its own emission is traced on the CPU only";

/// Builds `job`'s `view` for the GPU stream: [`ViewScene`] plus its [`PreparedPicture`].
///
/// All CPU work of a GPU request, free of the device, so producer threads run it ahead of the
/// stream. The Ray-Traced engine has no GPU copy and never calls this.
///
/// # Errors
///
/// [`CameraError`] when the view's pose does not make a camera.
#[cfg(feature = "gpu")]
pub fn prepare_view(job: &PreviewJob<'_>, view: PreviewView) -> Result<PreparedView, CameraError> {
    let scene = ViewScene::new(job, view)?;
    // The GPU kernels draw no physics color data: such a view is the CPU tracer's.
    let picture = if scene.scene.fluorescence.is_empty() {
        scene.with_gpu_scene(|gpu_scene, surface| {
            PreparedPicture::build(gpu_scene, &scene.scene.tools, surface)
        })
    } else {
        Err(DeclineReason(PHYSICS_COLOR_ON_CPU))
    };
    Ok(PreparedView { scene, picture })
}

/// The one shared tone-map + PNG step: `accum` (`1.0 / spp` scale, untagged sRGB) as PNG bytes.
///
/// A remote worker's `BATCH_ITEM_DONE` calls the very same function, so a preview rendered
/// there is byte-identical to this one from the same sum. `None` when the encode fails.
#[must_use]
pub fn finish_view(size: u32, accum: &[Vec3], spp: u32) -> Option<Vec<u8>> {
    pleochroma::render_setup::encode_preview_png(size, size, accum, spp)
}

/// One picture without a graphics card: the Ray-Traced engine, or the path tracer on the
/// processor. The local lanes use it, and the stream's producers while no stream is open.
///
/// Beside the bytes comes what the picture lost to failed field solves, on the engine that
/// traced it (clean for a Ray-Traced picture, which solves no crystal field).
///
/// The PNG encode step can theoretically fail on an internal buffer-size mismatch;
/// that case returns `None` rather than panicking, and `gui::batch::preview` treats it
/// like a caught panic for this one view. A genuine panic inside the tracer itself is
/// not caught here: the caller catches it, one view at a time.
///
/// `cancel` ends a CPU trace within one sample of each thread; a cancelled view is `None`.
#[must_use]
pub fn render_view(
    job: &PreviewJob<'_>,
    view: PreviewView,
    cancel: &AtomicBool,
) -> Option<(Vec<u8>, FrameSolveReport)> {
    if job.engine.is_ray() {
        return ray::render_view_ray(job, view, cancel)
            .map(|png| (png, FrameSolveReport::default()));
    }
    // A view whose pose makes no camera has no picture.
    let scene = ViewScene::new(job, view).ok()?;
    let mut accum = vec![Vec3::ZERO; (job.size as usize) * (job.size as usize)];
    // A material the preparation refuses has no picture.
    let lost = scene.trace_on_cpu_into(&mut accum, cancel)?;
    finish_view(job.size, &accum, job.spp).map(|png| (png, lost))
}

/// Why [`render_rgba_at_pose`] drew nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PoseRenderError {
    /// The pose's angles or distance do not make a camera.
    Camera(CameraError),
    /// The material (or its zoning) cannot be prepared for spectral transport.
    Material(PreparedMaterialError),
    /// The caller's stop check ended the trace before the picture was whole.
    Cancelled,
}

impl std::fmt::Display for PoseRenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Camera(error) => write!(f, "the camera is not valid: {error}"),
            Self::Material(error) => write!(f, "the material cannot be prepared: {error}"),
            Self::Cancelled => f.write_str("the render was cancelled"),
        }
    }
}

impl std::error::Error for PoseRenderError {}

impl From<CameraError> for PoseRenderError {
    fn from(error: CameraError) -> Self {
        Self::Camera(error)
    }
}

impl From<PreparedMaterialError> for PoseRenderError {
    fn from(error: PreparedMaterialError) -> Self {
        Self::Material(error)
    }
}

/// The stone and material a pose render draws ([`render_rgba_at_pose`],
/// [`render_rgba_at_pose_ray`]): one value instead of a long argument list.
#[derive(Clone, Copy)]
pub struct PoseScene<'a> {
    /// Facet planes of the stone.
    pub planes: &'a [GpuFacetPlane],
    /// The concave tools cut into `planes`, empty for a planar stone.
    pub tools: &'a [ToolPrimitive],
    /// The planes the design frosts (ascending indices into `planes`), empty for none.
    pub frosted: &'a [u32],
    /// Whether the girdle band is frosted as well (`render_effects.girdle_frosted`).
    pub girdle_frosted: bool,
    /// Gem material the stone is rendered with.
    pub material: &'a GemMaterial,
    /// The design's render effects (inclusions, structure, surface finish, abraded edge);
    /// `None` for a plain stone. Ray-Traced draws only their ground facets.
    pub effects: Option<&'a SceneEffects>,
    /// The material's physics color data; Ray-Traced refuses a material that has some.
    pub physics_color: Option<&'a Arc<Fluorescence>>,
}

/// The stone of a job, as a pose render takes it.
const fn pose_scene_of<'a>(job: &PreviewJob<'a>) -> PoseScene<'a> {
    PoseScene {
        planes: job.planes,
        tools: job.tools,
        frosted: job.frosted,
        girdle_frosted: job.girdle_frosted,
        material: job.material,
        // As in the live Ray-Traced view: ground facets are drawn, the rest of the effects
        // is left out, and a material with physics color data is refused.
        effects: Some(job.effects),
        physics_color: job.physics_color,
    }
}

/// Renders `planes` minus the concave `tools` in `material` on the CPU at an arbitrary
/// orbit pose and rectangular size, and returns the tone-mapped RGBA8 buffer (row-major,
/// four bytes per pixel) instead of PNG bytes.
///
/// The visual compare window's "Traced" mode (`gui::editor::compare::render`) is the
/// caller: it needs the SAME lighting rig, backdrop, exposure, field of view and
/// tone-mapping every catalogue preview uses (so a compared stone reads like a
/// thumbnail of itself), but at the window's own shared camera pose rather than one
/// of the two fixed [`PreviewView`] poses, and straight into a `slint::Image`
/// rather than a PNG. `camera_pose` is `(yaw, pitch, distance, roll)` in exactly
/// `Camera::new`'s convention -- the same one the solid rasterizer projects with,
/// so a traced frame lines up with the solid frame rendered at the same pose.
///
/// CPU only ([`export_thread::batch::render_batch_with_threads`], the tracer [`render_view`]
/// runs): the compare window must never compete with the live viewport for
/// the shared GPU adapter. A zero `size` component returns an empty buffer. The picture stands
/// on the backdrop of `optics`.
/// `frosted` lists the planes the design frosts (indices into `planes`, ascending), traced
/// `Frosted` like the live viewport and the exports do; empty for a design without frosting.
/// `girdle_frosted` frosts the girdle band as well (the design's own
/// `render_effects.girdle_frosted`, as the live viewport and the exports read it).
///
/// # Errors
///
/// [`PoseRenderError::Camera`] when `camera_pose` does not make a camera,
/// [`PoseRenderError::Material`] when `material` cannot be prepared for the tracer,
/// [`PoseRenderError::Cancelled`] when `stop` (asked before every sample) said `true`.
pub fn render_rgba_at_pose(
    stone: &PoseScene<'_>,
    camera_pose: (f32, f32, f32, f32),
    size: (u32, u32),
    spp: u32,
    max_bounces: u32,
    optics: PreviewOptics,
    stop: StopCheck<'_>,
) -> Result<(Vec<u8>, FrameSolveReport), PoseRenderError> {
    let (width, height) = size;
    if width == 0 || height == 0 {
        return Ok((Vec::new(), FrameSolveReport::default()));
    }
    let spp = spp.max(1);
    let scene = studio_scene(stone, camera_pose, max_bounces, optics);
    let camera = scene_camera(&scene)?;
    let mut accum = vec![Vec3::ZERO; (width as usize) * (height as usize)];
    let threads = std::thread::available_parallelism().map_or(8, std::num::NonZero::get);
    let lost = export_thread::batch::render_batch_with_threads(
        (width, height),
        spp,
        0,
        &camera,
        &scene,
        &mut accum,
        (threads, stop),
    )?;
    if stop() {
        return Err(PoseRenderError::Cancelled);
    }
    Ok((tonemap_to_rgba(&accum, 1.0 / spp as f32), lost))
}

#[cfg(test)]
mod tests;
