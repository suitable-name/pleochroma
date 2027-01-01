//! The commands that render and compare pictures: `render`, `tilt-video` and `image-compare`.

#[cfg(feature = "adaptive-sampling")]
use pleochroma::renderer::adaptive::{AdaptiveSettings, AdaptiveSettingsError, NoiseMetric};
use pleochroma::{
    color::HighlightRule,
    optics::tables::OpticsTables,
    renderer::accel::{CacheCompression, PathCacheSettings},
};
use pleochroma_render_jobs::{ComputeChoice, LocalEngines, TransferChoice};
use std::path::PathBuf;

/// Which of the two render commands a [`RenderJobArgs`] belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobCommandKind {
    /// `render`: a still picture.
    Render,
    /// `tilt-video`: a tilt performance video.
    TiltVideo,
}

impl JobCommandKind {
    /// The command word, which is also the word progress lines start with.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Render => "render",
            Self::TiltVideo => "tilt-video",
        }
    }
}

/// `render` and `tilt-video`.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each bool is an independent command-line switch (--contribute-local, --restart, --quiet, --verbose) mirrored one to one; two-variant enums would only rename them and ripple through every parser and runner"
)]
pub struct RenderJobArgs {
    /// Override the frozen Stone Shadow option (`--stone-shadow on|off`).
    pub stone_shadow: Option<bool>,
    /// Override the frozen Tray Reflection (`--tray-reflection PERCENT`): the tray's head-on
    /// reflectance as a fraction in `0.0..=1.0` (the flag takes percent, `0` switches it off).
    pub tray_reflection: Option<f32>,
    /// Override the frozen Stone Pose (`--stone-pose TILT,TURN[,SPIN]`): tilt, turn and spin in
    /// degrees, as given (the job clamps them into the pose's ranges).
    pub stone_pose: Option<[f32; 3]>,
    /// Override the frozen renderer (`--engine path|ray`).
    pub engine: Option<pleochroma::renderer::engine::RenderEngine>,
    /// Which command this is.
    pub kind: JobCommandKind,
    /// The job file.
    pub job: PathBuf,
    /// `--out` (`render`: the PNG to write) or `--out-dir` (`tilt-video`: the frame folder),
    /// instead of the job's own.
    pub out: Option<PathBuf>,
    /// The engines of this computer that render.
    pub local: LocalEngines,
    /// Replaces the job's compute choice.
    pub compute: Option<ComputeChoice>,
    /// Replaces the job's transfer choice.
    pub transfer: Option<TransferChoice>,
    /// The coordinator's `HOST:PORT`.
    pub remote: Option<String>,
    /// The folder with the coordinator's certificates.
    pub cert_dir: Option<PathBuf>,
    /// With a final-picture transfer: this computer renders a share too.
    pub contribute_local: bool,
    /// `tilt-video` only: start again from the first frame.
    pub restart: bool,
    /// No progress lines.
    pub quiet: bool,
    /// How over-bright colors are shown (`--highlights`); [`HighlightRule::KeepColor`], the rule
    /// every render uses, unless asked.
    pub highlights: HighlightRule,
    /// A built-in material to render the job's stone in instead of its own (`--material`, any
    /// letter case), sized for the job's girdle width as the app sizes a design's material.
    pub material: Option<String>,
    /// A built-in color variant of the job's material to render instead of its own color
    /// (`--color-variant`): a full key (`ruby.thai`) or the part after the dot (`thai`).
    pub color_variant: Option<String>,
    /// One of the typical color patterns of the job's material to render the stone in
    /// (`--color-pattern`), built on the material's own color as the Color Pattern window
    /// builds it: its label in any letter case, with or without spaces (`hexagonal-banding`).
    pub color_pattern: Option<String>,
    /// How the job's exposure is read: as written, or metered with `--meter`
    /// ([`Exposure::Metered`]).
    pub exposure: Exposure,
    /// `--raw-out`: write the finished linear image as `PLRAW1` here (`render`: a file;
    /// `tilt-video`: a folder that gets one `frame_NNNN.plraw` per rendered frame).
    pub raw_out: Option<PathBuf>,
    /// `--progress-raw` (`render` only): a folder that gets `spp_NNNNNN.plraw` snapshots of the
    /// linear image at every power of two from 16 samples per pixel on, and the final image.
    pub progress_raw: Option<PathBuf>,
    /// `--sample-offset`: the absolute index of the render's first sample; 0 is an ordinary
    /// render.
    pub sample_offset: u32,
    /// `--adaptive` and its companions: adaptive sampling as asked for on the command line (a
    /// build with the `adaptive-sampling` feature).
    #[cfg(feature = "adaptive-sampling")]
    pub adaptive: AdaptiveArgs,
    /// `--path-cache`, `--persist-cache` and `--cache-dir`: the path cache as asked for on the
    /// command line.
    pub path_cache: PathCacheArgs,
    /// `--optics-tables`: the optics lookup tables (the Fresnel amplitudes and the absorption
    /// exponential read from tables built per material) on every engine of this computer.
    pub optics_tables: OpticsTables,
    /// `--verbose`: print the renderer's debug log lines to standard error. Off prints nothing
    /// extra.
    pub verbose: bool,
}

/// `--path-cache`, `--persist-cache` and `--cache-dir`: the path cache as the command line asks
/// for it. The flags override the job's own `accel.path_cache`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathCacheArgs {
    /// The path cache is on: `--path-cache`, or `--persist-cache`, which implies it.
    pub enabled: bool,
    /// `--persist-cache`: keep the cache on disk for re-renders.
    pub persist: bool,
    /// `--cache-dir`: the folder kept caches live in; `None` is the app's `render_cache` folder.
    pub cache_dir: Option<PathBuf>,
}

impl PathCacheArgs {
    /// The settings the flags ask for; `None` when no flag turned the cache on (the job's own
    /// setting then applies).
    #[must_use]
    pub const fn settings(&self) -> Option<PathCacheSettings> {
        if self.enabled {
            Some(PathCacheSettings {
                persist: self.persist,
                compression: CacheCompression::Zstd,
            })
        } else {
            None
        }
    }
}

/// `--adaptive`, `--target-noise`, `--min-spp`, `--noise-metric` and `--gpu-convergence`:
/// adaptive sampling as the command line asks for it (a build with the `adaptive-sampling`
/// feature).
///
/// The values that are not given are filled in from [`AdaptiveSettings::provisional`] once the
/// job's samples per pixel are known ([`Self::settings`]).
#[cfg(feature = "adaptive-sampling")]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AdaptiveArgs {
    /// Adaptive sampling is on: `--adaptive`, or any of the three flags that imply it.
    pub enabled: bool,
    /// `--target-noise`: the error at which a tile stops, in the unit of the metric.
    pub target_noise: Option<f32>,
    /// `--min-spp`: no tile stops before this many samples per pixel.
    pub min_spp: Option<u32>,
    /// `--noise-metric`: how the target is measured.
    pub metric: Option<NoiseMetric>,
    /// `--gpu-convergence`: keep the sums on the GPU and measure the tiles there. Needs
    /// `--adaptive` (the parser refuses it alone) and implies nothing else.
    pub gpu_convergence: bool,
}

#[cfg(feature = "adaptive-sampling")]
impl AdaptiveArgs {
    /// The settings for a job of `max_spp` samples per pixel; `None` when adaptive sampling is
    /// off.
    ///
    /// # Errors
    ///
    /// The message of the rule the combination breaks: a target out of range for the metric, a
    /// minimum that is not a multiple of the 16-sample pass or above `max_spp`. Without
    /// `--target-noise` the metric's own default applies (`NoiseMetric::default_target`: 1 %
    /// relative, Delta E 1 absolute).
    pub fn settings(&self, max_spp: u32) -> Result<Option<AdaptiveSettings>, String> {
        if !self.enabled {
            return Ok(None);
        }
        let metric = self.metric.unwrap_or(NoiseMetric::RelativeLstar);
        let base = AdaptiveSettings::provisional(max_spp);
        let settings = AdaptiveSettings {
            target_noise: self.target_noise.unwrap_or_else(|| metric.default_target()),
            metric,
            min_spp: self.min_spp.unwrap_or(base.min_spp),
            ..base
        };
        settings
            .validate()
            .map_err(|e: AdaptiveSettingsError| format!("adaptive sampling: {e}"))?;
        Ok(Some(settings))
    }
}

/// How `render` and `tilt-video` read the job's exposure.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Exposure {
    /// The job's exposure as it was written (no `--meter`).
    #[default]
    AsJob,
    /// `--meter`: read the job's exposure as compensation on top of the lighting rig's light
    /// meter, as the app meters its live view
    /// (`pleochroma::optics::raytracer::metered_exposure`). A job lit by an HDR map keeps its
    /// exposure.
    Metered,
}

/// `image-compare`: two `PLRAW1` renders of the same scene, compared as a viewer would see them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageCompareArgs {
    /// The reference image (`PLRAW1`).
    pub reference: PathBuf,
    /// The image under test (`PLRAW1`).
    pub run: PathBuf,
    /// A second, independent reference of the same scene; gives the noise floor.
    pub ref2: Option<PathBuf>,
    /// A render job whose color space the images are tone-mapped for.
    pub tonemap_from: Option<PathBuf>,
    /// Write a false-color ΔE map here, as a PNG.
    pub error_png: Option<PathBuf>,
    /// Print JSON instead of text.
    pub json: bool,
    /// Write the report here instead of printing it.
    pub out: Option<PathBuf>,
}
