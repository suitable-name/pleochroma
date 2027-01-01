//! The render job file: what a job freezes, and the rules a job must satisfy.
//!
//! A job is [`pleochroma_net::SceneState`] (the fully resolved scene, the same type a
//! remote worker receives) plus the export settings and the output location. The remote
//! worker address, its certificates and the local CPU/GPU choice are machine settings,
//! not render content, so they are deliberately not part of a job.
//!
//! The rules live in the `validate` submodule, the overlay choice of a video in `overlay`.

use crate::{codec::JobFileError, paths::resolve};
use pleochroma::{
    optics::zoning::ZonedAbsorption,
    renderer::{accel::RenderAccel, engine::RayOptions},
};
use pleochroma_net::{SceneState, scene::material_inclusions::MaterialInclusions};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

mod overlay;
#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_accel;
#[cfg(test)]
mod tests_format;
#[cfg(test)]
mod tests_freeze;
#[cfg(test)]
mod tests_gate;
#[cfg(test)]
mod tests_pitch;
mod validate;

pub use crate::format::{JOB_FORMAT_VERSION, format_for};
pub use overlay::{OverlayMetric, OverlaySelection};
pub use validate::is_plain_name;

/// [`RenderJobFile::scene_backdrop_model`] of a legacy file: the backdrop is a card level that
/// only the camera ray saw.
pub const BACKDROP_MODEL_LEGACY_CARD: u32 = 0;
/// [`RenderJobFile::scene_backdrop_model`] of a file that carries the tray radiance at
/// exposure 1, as every writer writes it.
pub const BACKDROP_MODEL_TRAY: u32 = 1;
/// The Grey card level a legacy file holds. A literal, so a change to the renderer's
/// `BACKDROP_GREY` does not change how old files convert.
const LEGACY_CARD_GREY: f32 = 0.23;
/// The White card level a legacy file holds (a light box behind the stone).
const LEGACY_CARD_WHITE: f32 = 8.0;

/// Converts a legacy card level in `scene.backdrop` to the tray radiance, once.
///
/// The conversion runs under the scene's own lighting preset and light pose:
/// `0.0` (As Lit) stays `0.0`, `0.23` becomes the Grey tray, `8.0` the White tray, and any
/// other value is kept as a literal radiance.
///
/// Call it only on a scene read from a file whose
/// [`RenderJobFile::scene_backdrop_model`] is [`BACKDROP_MODEL_LEGACY_CARD`].
pub fn legacy_backdrop_to_tray(scene: &mut SceneState) {
    use pleochroma::render_setup::Backdrop;
    let bits = scene.backdrop.to_bits();
    let choice = if bits == LEGACY_CARD_GREY.to_bits() {
        Backdrop::Grey
    } else if bits == LEGACY_CARD_WHITE.to_bits() {
        Backdrop::White
    } else {
        return;
    };
    scene.backdrop = choice.resolve(scene.lighting_preset, scene.light_yaw, scene.light_pitch);
}

/// The optical diagnostic model version a job names.
///
/// A stored job that names model 1 keeps its layer switches: [`crate::codec::from_text`]
/// gives it this number, and the picture it draws is computed by the code that runs it. Any
/// other number is refused.
///
/// It must equal the renderer's `OPTICAL_MODEL_VERSION`. This crate cannot see the renderer,
/// so the two are kept equal by a test in the desktop app:
/// `diagnostic_presentation_survives_the_job_file`
/// (`apps/pleochroma-cut/src/gui/render_jobs/ui_tests.rs`).
pub const SUPPORTED_OPTICAL_MODEL_VERSION: u32 = 2;
/// The one other optical model a stored job may name; the reader re-stamps it.
pub(crate) const LEGACY_OPTICAL_MODEL_VERSION: u32 = 1;
/// The figure model the tilt curves of a video with an overlay must be measured with.
///
/// It must equal the figures' `FIGURE_MODEL_VERSION`. This crate cannot see the figures, so
/// the two are kept equal by a test in the desktop app: `the_jobs_curve_model_is_the_figure_model`
/// (`apps/pleochroma-cut/src/gui/render_jobs/ui_tests.rs`).
pub const TILT_CURVES_FIGURE_MODEL: u32 = 2;
/// The figure model of the curves of a file that does not name one.
pub(crate) const LEGACY_CURVES_FIGURE_MODEL: u32 = 1;

const fn legacy_curves_model() -> u32 {
    LEGACY_CURVES_FIGURE_MODEL
}
/// The suffix of a job file name.
pub const JOB_FILE_SUFFIX: &str = ".job.json";
/// The smallest picture side, in pixels.
pub const MIN_DIM: u32 = 16;
/// The largest picture side, in pixels.
pub const MAX_DIM: u32 = 8192;
/// The largest samples-per-pixel count.
pub const MAX_SPP: u32 = 32_768;
/// The largest bounce limit.
pub const MAX_BOUNCES: u32 = 128;
/// The largest number of frames of one tilt axis, per axis: 180 degrees at a step of 0.01
/// degrees, plus one. A video over several axes holds more than this in total.
pub const MAX_FRAMES: u32 = 18_001;
/// The finest tilt step a job may name, in degrees.
pub const MIN_STEP_DEG: f64 = 0.01;
/// The smallest tilt angle a video sweep may name, in degrees. The metric curves cover
/// [`MIN_TILT_DEG`] to [`MAX_TILT_DEG`] ([`CURVE_POINTS`] values, one per degree).
pub const MIN_TILT_DEG: f64 = -90.0;
/// The largest tilt angle a video sweep may name, in degrees.
pub const MAX_TILT_DEG: f64 = 90.0;
/// The number of tilt axes the stone has: the axis table of the metric profile.
pub const MAX_TILT_AXES: usize = pleochroma::color::metrics::PROFILE_AZIMUTHS_DEG.len();
/// The largest video frame rate.
pub const MAX_FPS: u32 = 120;
/// The number of values in each metric curve (one per degree from -90 to 90).
pub const CURVE_POINTS: usize = 181;

/// A frozen render job: everything needed to render one picture or one video.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderJobFile {
    /// The image-forming engine. Absent when it is the default engine.
    #[serde(
        default,
        skip_serializing_if = "pleochroma::renderer::engine::EngineSpec::is_default"
    )]
    pub engine: pleochroma::renderer::engine::EngineSpec,
    /// The job file format. Writers stamp the one [`format_for`] gives this job; a reader
    /// accepts any from the lowest the content needs up to [`JOB_FORMAT_VERSION`].
    pub format: u32,
    /// A random token of 32 lowercase hexadecimal characters, made when the job is added.
    pub token: String,
    /// The one-line name shown in the job list.
    pub label: String,
    /// When the job was added, in unix seconds. Informational.
    pub created_at: i64,
    /// Where the design came from. Informational.
    #[serde(default)]
    pub design: DesignInfo,
    /// The fully resolved scene: material, planes, lighting and camera.
    pub scene: SceneState,
    /// What `scene.backdrop` means: [`BACKDROP_MODEL_LEGACY_CARD`] (0, the default when the
    /// key is missing: a card level of `0.0`, `0.23` or `8.0` that only the camera ray saw)
    /// or [`BACKDROP_MODEL_TRAY`] (1, the tray radiance at exposure 1 of the surface below the
    /// girdle plane). Writers write 1; [`crate::codec::from_text`] converts a 0 once through
    /// [`RenderJobFile::upgrade_backdrop_model`].
    #[serde(default)]
    pub scene_backdrop_model: u32,
    /// The HDR map file, exactly when the scene is lit by one.
    #[serde(default)]
    pub hdr: Option<HdrSource>,
    /// Which computers render, and how their results travel.
    pub compute: JobCompute,
    /// A still: the PNG path. A video: the frame folder. A relative path is taken
    /// against the folder of the job file.
    pub output: String,
    /// What the job renders.
    pub kind: JobKind,
    /// Optional analytical diagnostics, kept outside the remote transport scene.
    ///
    /// Missing means clean output. The job format does not change with it, and the struct
    /// accepts unknown fields, so a reader that predates the field renders the job without
    /// the diagnostics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optical_diagnostics: Option<OpticalDiagnosticOptions>,
    /// The stone's color zones. The scene's material cannot carry them (its serde leaves them
    /// out), so they travel beside it. Missing means one color throughout. Written only when
    /// the stone has zones. A Path-Traced job is then format 5, so a format 4 reader refuses it
    /// instead of rendering the base color alone; a Ray-Traced job is format 10, because
    /// readers before that render the Ray-Traced engine without zones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoning: Option<ZonedAbsorption>,
}

/// Frozen presentation for the versioned analytical model. Missing means clean output.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct OpticalDiagnosticOptions {
    /// The analytical model version; it must be [`SUPPORTED_OPTICAL_MODEL_VERSION`].
    pub model_version: u32,
    /// Which layers are drawn: windowing, extinction, brilliance and dispersion potential.
    pub layers: [bool; 4],
    /// How strongly the layers are drawn, from 0 to 1.
    pub opacity: f32,
    /// Whether the layers are drawn as a map at full strength (the opacity is then ignored).
    pub map_mode: bool,
    /// Whether the layers use the high-contrast palette. Missing reads as off.
    #[serde(default)]
    pub high_contrast: bool,
    /// The scintillation layer, a fifth channel beside `layers`. Missing reads as off, and it
    /// is written only when on. It does not change [`SUPPORTED_OPTICAL_MODEL_VERSION`]: the
    /// four existing layers keep their meaning.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub scintillation: bool,
}

/// Informational facts about the design a job was made from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesignInfo {
    /// The design title.
    pub title: String,
    /// The designer.
    pub designer: String,
    /// The shape name.
    pub shape: String,
    /// The refractive index, as text.
    pub ri: String,
    /// The material name.
    pub material: String,
}

/// An HDR map file and the hash its bytes must have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HdrSource {
    /// The file path. A relative path is taken against the folder of the job file.
    pub path: String,
    /// The SHA-256 of the file bytes, as 64 lowercase hexadecimal characters.
    pub sha256_hex: String,
}

/// The frozen compute choices of a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobCompute {
    /// Which computers render.
    pub target: ComputeChoice,
    /// What a remote worker sends back.
    pub transfer: TransferChoice,
    /// With a final-picture transfer: whether this computer renders a share too.
    #[serde(default)]
    pub contribute_local: bool,
}

/// Which computers render a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComputeChoice {
    /// This computer only.
    Local,
    /// The remote worker only.
    Remote,
    /// This computer and the remote worker.
    Both,
}

impl ComputeChoice {
    /// The command-line word: `local`, `remote` or `both`.
    #[must_use]
    pub const fn cli_word(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Remote => "remote",
            Self::Both => "both",
        }
    }

    /// Reads a command-line word, ignoring ASCII case.
    #[must_use]
    pub fn from_cli_word(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "local" => Some(Self::Local),
            "remote" => Some(Self::Remote),
            "both" => Some(Self::Both),
            _ => None,
        }
    }
}

/// What a remote worker sends back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferChoice {
    /// The raw sample data, merged on this computer.
    FullData,
    /// The finished picture only.
    FinalPicture,
}

impl TransferChoice {
    /// The command-line word: `full` or `final`.
    #[must_use]
    pub const fn cli_word(self) -> &'static str {
        match self {
            Self::FullData => "full",
            Self::FinalPicture => "final",
        }
    }

    /// Reads a command-line word, ignoring ASCII case.
    #[must_use]
    pub fn from_cli_word(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "full" => Some(Self::FullData),
            "final" => Some(Self::FinalPicture),
            _ => None,
        }
    }
}

/// Which engines of this computer render. A machine setting, never stored in a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LocalEngines {
    /// The processor only.
    Cpu,
    /// The processor and the graphics card.
    #[default]
    CpuGpu,
    /// The graphics card only.
    Gpu,
}

impl LocalEngines {
    /// The command-line word: `cpu`, `cpu+gpu` or `gpu`.
    #[must_use]
    pub const fn cli_word(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::CpuGpu => "cpu+gpu",
            Self::Gpu => "gpu",
        }
    }

    /// Reads a command-line word, ignoring ASCII case. `cpugpu` and `cpu-gpu` are
    /// accepted as aliases of `cpu+gpu`.
    #[must_use]
    pub fn from_cli_word(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "cpu" => Some(Self::Cpu),
            "cpu+gpu" | "cpugpu" | "cpu-gpu" => Some(Self::CpuGpu),
            "gpu" => Some(Self::Gpu),
            _ => None,
        }
    }
}

/// The color space of the written picture or video frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobColorSpace {
    /// Standard sRGB.
    Srgb,
    /// Display P3.
    DisplayP3,
    /// Rec. 2020.
    Rec2020,
}

impl JobColorSpace {
    /// The name shown to people.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Srgb => pleochroma::color::ColorSpace::Srgb.label(),
            Self::DisplayP3 => pleochroma::color::ColorSpace::DisplayP3.label(),
            Self::Rec2020 => pleochroma::color::ColorSpace::Rec2020.label(),
        }
    }
}

/// What a job renders.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum JobKind {
    /// One still picture.
    Still(StillJob),
    /// A tilt performance video.
    TiltVideo(TiltVideoJob),
}

/// The settings of a still picture job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StillJob {
    /// Samples per pixel.
    pub samples_per_pixel: u32,
    /// The color space of the PNG.
    pub color_space: JobColorSpace,
    /// The lighting preset this picture was added with, if any. Informational.
    #[serde(default)]
    pub preset_label: String,
    /// Optional render accelerations. Missing reads as off; written only when something is on.
    #[serde(default, skip_serializing_if = "RenderAccel::is_off")]
    pub accel: RenderAccel,
}

/// The settings of a tilt video job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TiltVideoJob {
    /// The tilt axis, as the index the tilt section uses. With [`Self::more_axes`], the
    /// first of the video's axes.
    pub axis_index: u32,
    /// Further axes after `axis_index`, in the order the video shows them. Empty for a
    /// one-axis video, a single `start -> end` pass. With any, the video rocks each axis
    /// through face-up in turn, `0 -> end -> start -> 0`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more_axes: Vec<u32>,
    /// The first tilt angle, in degrees.
    pub start_deg: f64,
    /// The last tilt angle, in degrees.
    pub end_deg: f64,
    /// The angle between frames, in degrees.
    pub step_deg: f64,
    /// The number of frames.
    pub total_frames: u32,
    /// Video frames per second.
    pub fps: u32,
    /// Samples per pixel for each frame.
    pub samples_per_pixel: u32,
    /// The color space of the frames.
    pub color_space: JobColorSpace,
    /// Which metric overlays are drawn.
    #[serde(default)]
    pub overlay: OverlaySelection,
    /// The frozen metric curves, present when an overlay is selected. With
    /// [`Self::more_axes`], those of the first axis.
    #[serde(default)]
    pub curves: Option<MetricCurvesData>,
    /// The frozen metric curves of [`Self::more_axes`], one per axis in the same order;
    /// present when an overlay is selected.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more_curves: Vec<MetricCurvesData>,
    /// The figure model [`Self::curves`] and [`Self::more_curves`] were measured with. A file
    /// without the key reads 1. Written with [`Self::set_curves`].
    #[serde(default = "legacy_curves_model")]
    pub curves_model: u32,
    /// Whether the frames stay on disk after the video is made.
    #[serde(default)]
    pub keep_frames: bool,
    /// The name of the video file, without folder or extension.
    pub video_name: String,
    /// Optional render accelerations for every frame. Missing reads as off; written only when
    /// something is on.
    #[serde(default, skip_serializing_if = "RenderAccel::is_off")]
    pub accel: RenderAccel,
    /// Whether each frame's path cache is written to disk and kept after the video is made.
    /// Written only when on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_path_cache: bool,
}

impl TiltVideoJob {
    /// Every axis of the video in order: `axis_index`, then `more_axes`.
    pub fn axes_iter(&self) -> impl Iterator<Item = u32> + '_ {
        std::iter::once(self.axis_index).chain(self.more_axes.iter().copied())
    }

    /// Writes the curve sets of the video, one for each axis in the order of
    /// [`Self::axes_iter`], with the figure model they were measured with. No set removes the
    /// curves.
    pub fn set_curves(&mut self, sets: Vec<MetricCurvesData>, model: u32) {
        let mut sets = sets.into_iter();
        self.curves = sets.next();
        self.more_curves = sets.collect();
        self.curves_model = model;
    }

    /// Whether the video draws an overlay from curves of another figure model than
    /// [`TILT_CURVES_FIGURE_MODEL`], so that they must be measured again.
    #[must_use]
    pub fn curves_are_stale(&self) -> bool {
        self.overlay.count() > 0 && self.curves_model != TILT_CURVES_FIGURE_MODEL
    }
}

/// The three metric curves a tilt video overlay reads, one value per degree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetricCurvesData {
    /// The brilliance curve.
    pub brilliance: Vec<f32>,
    /// The windowing curve.
    pub windowing: Vec<f32>,
    /// The extinction curve.
    pub extinction: Vec<f32>,
}

impl RenderJobFile {
    /// The word the database stores as the job kind: `still` or `tilt_video`.
    #[must_use]
    pub const fn kind_word(&self) -> &'static str {
        match self.kind {
            JobKind::Still(_) => "still",
            JobKind::TiltVideo(_) => "tilt_video",
        }
    }

    /// The number of frames the job renders: 1 for a still.
    #[must_use]
    pub const fn frames_total(&self) -> u32 {
        match &self.kind {
            JobKind::Still(_) => 1,
            JobKind::TiltVideo(video) => video.total_frames,
        }
    }

    /// Moves the color zones the scene's material carries into [`Self::zoning`], where they
    /// survive the file, for either engine. Zones already in [`Self::zoning`] win, so the
    /// scene's material always ends without them. Recompute [`Self::format`] with
    /// [`format_for`] afterwards.
    pub fn move_scene_zoning_to_file(&mut self) {
        let zoning = self.scene.material.zoning.take();
        if self.zoning.is_none() {
            self.zoning = zoning;
        }
    }

    /// Gives the Ray options of a Path-Traced job their one canonical value,
    /// [`RayOptions::default`], in the job and in its scene.
    ///
    /// The Ray options mean nothing to a Path-Traced job, and the file cannot carry them: the
    /// job's `engine` key is left out for a Path-Traced job, so a reader gets the default
    /// options there, while the scene's own copy is written in full. A job that kept other
    /// options (the export dialog's 16 taps) would not read back as written, and its two
    /// copies would differ after the read. Every writer calls this before [`Self::validate`],
    /// and [`crate::codec::from_text`] calls it on a file that predates it. A Ray-Traced job is
    /// left as it is.
    pub fn normalise_engine(&mut self) {
        if !self.engine.is_ray() {
            self.engine.ray = RayOptions::default();
        }
        if !self.scene.engine.is_ray() {
            self.scene.engine.ray = RayOptions::default();
        }
    }

    /// Switches off the Stone Shadow and the Tray Reflection where the job's lighting cannot
    /// apply them, and says whether it switched one off
    /// ([`SceneState::drop_tray_options_out_of_scope`]). A job's [`Self::format`] is computed
    /// after it. It is for a preference that was carried into the job, not for an option that
    /// someone asks for: that one is refused by [`Self::validate`].
    pub fn normalise_tray_scope(&mut self) -> bool {
        self.scene.drop_tray_options_out_of_scope()
    }

    /// Gives a stored job that names the legacy optical model the supported one. Its layer
    /// switches keep their meaning.
    pub(crate) const fn upgrade_optical_model(&mut self) {
        if let Some(options) = &mut self.optical_diagnostics
            && options.model_version == LEGACY_OPTICAL_MODEL_VERSION
        {
            options.model_version = SUPPORTED_OPTICAL_MODEL_VERSION;
        }
    }

    /// Removes the legacy curves of a stored video that draws no overlay: nothing reads them.
    pub(crate) fn drop_unused_legacy_curves(&mut self) {
        if let JobKind::TiltVideo(video) = &mut self.kind
            && video.overlay.count() == 0
            && video.curves_model == LEGACY_CURVES_FIGURE_MODEL
        {
            video.set_curves(Vec::new(), TILT_CURVES_FIGURE_MODEL);
        }
    }

    /// Marks the tilt curves of a video with an overlay as stale, for a writer that gives the
    /// job another stone: they describe the one before, and the run measures them again
    /// ([`TiltVideoJob::curves_are_stale`]). A job without such curves is left as it is.
    pub fn outdate_curves(&mut self) {
        if let JobKind::TiltVideo(video) = &mut self.kind
            && video.overlay.count() > 0
        {
            video.curves_model = LEGACY_CURVES_FIGURE_MODEL;
        }
    }

    /// Clears the inclusion set the scene's material itself carries, where the job is frozen.
    ///
    /// The material's serde leaves that set out, so it would be lost by the file without a
    /// word. It travels in `scene.effects.material_inclusions`, which a worker applies to the
    /// material first. For a Path-Traced job this checks that the record carries exactly the
    /// set that is cleared; the Ray-Traced engine ignores inclusions, so its job only drops
    /// them.
    ///
    /// # Errors
    ///
    /// [`JobFileError::Invalid`] when the material holds a set that the effects do not carry.
    pub fn move_material_inclusions_to_effects(&mut self) -> Result<(), JobFileError> {
        if self.scene.material.oriented_inclusions().is_some() && !self.engine.is_ray() {
            let carried = MaterialInclusions::of_material(&self.scene.material);
            if carried.is_none() || carried != self.scene.effects.material_inclusions {
                return Err(validate::invalid(
                    "The material's inclusions (silk or play-of-color) cannot be stored in the job file, so the job would be rendered without them.",
                ));
            }
        }
        self.scene.material.inclusions = None;
        Ok(())
    }

    /// Converts a legacy backdrop card level to the tray radiance (see
    /// [`legacy_backdrop_to_tray`]) and marks the job as [`BACKDROP_MODEL_TRAY`]. Does nothing
    /// to a job that already carries the tray, so it is safe to call on any job.
    pub fn upgrade_backdrop_model(&mut self) {
        if self.scene_backdrop_model == BACKDROP_MODEL_LEGACY_CARD {
            legacy_backdrop_to_tray(&mut self.scene);
            self.scene_backdrop_model = BACKDROP_MODEL_TRAY;
        }
    }

    /// The tilt video settings, or `None` for a still.
    #[must_use]
    pub const fn video(&self) -> Option<&TiltVideoJob> {
        match &self.kind {
            JobKind::TiltVideo(video) => Some(video),
            JobKind::Still(_) => None,
        }
    }

    /// The samples per pixel of the picture, or of each frame of a video.
    #[must_use]
    pub const fn samples_per_pixel(&self) -> u32 {
        match &self.kind {
            JobKind::Still(still) => still.samples_per_pixel,
            JobKind::TiltVideo(video) => video.samples_per_pixel,
        }
    }

    /// Sets [`Self::samples_per_pixel`].
    pub const fn set_samples_per_pixel(&mut self, samples: u32) {
        match &mut self.kind {
            JobKind::Still(still) => still.samples_per_pixel = samples,
            JobKind::TiltVideo(video) => video.samples_per_pixel = samples,
        }
    }

    /// The render accelerations of the picture, or of each frame of a video.
    #[must_use]
    pub const fn accel(&self) -> &RenderAccel {
        match &self.kind {
            JobKind::Still(still) => &still.accel,
            JobKind::TiltVideo(video) => &video.accel,
        }
    }

    /// The color space of the picture or of the frames.
    #[must_use]
    pub const fn color_space(&self) -> JobColorSpace {
        match &self.kind {
            JobKind::Still(still) => still.color_space,
            JobKind::TiltVideo(video) => video.color_space,
        }
    }

    /// Sets [`Self::color_space`].
    pub const fn set_color_space(&mut self, space: JobColorSpace) {
        match &mut self.kind {
            JobKind::Still(still) => still.color_space = space,
            JobKind::TiltVideo(video) => video.color_space = space,
        }
    }

    /// The resolved output path (a PNG, or a frame folder).
    #[must_use]
    pub fn output_path(&self, base_dir: &Path) -> PathBuf {
        resolve(&self.output, base_dir)
    }

    /// The resolved HDR map path, when the job has one.
    #[must_use]
    pub fn hdr_path(&self, base_dir: &Path) -> Option<PathBuf> {
        self.hdr.as_ref().map(|hdr| resolve(&hdr.path, base_dir))
    }
}

/// A new random job token: 32 lowercase hexadecimal characters.
///
/// Built from two random hashers (`RandomState`, whose keys are random for each thread and
/// differ for every new state) mixed with the clock, so no random number crate is needed.
#[must_use]
pub fn new_job_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let mut first = std::collections::hash_map::RandomState::new().build_hasher();
    first.write_u128(nanos);
    let mut second = std::collections::hash_map::RandomState::new().build_hasher();
    second.write_u128(nanos.rotate_left(17) ^ 0x9e37_79b9_7f4a_7c15);
    format!("{:016x}{:016x}", first.finish(), second.finish())
}
