//! The Render & Output tab's persisted and shared values: the output defaults of the still
//! export and the tilt-video export ([`OutputSettings`], `AppSettings::output`), the one
//! bounce ladder, the named sample ranges, and [`RemoteAvailability`].
//!
//! Pure data and logic (no Slint). The UI reads these constants through a model property,
//! so no Slint file keeps its own copy.

use super::{
    normalization::{Corrections, set},
    remote_endpoint::{ExportTransfer, TiltVideoCompute},
};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------------------
// The one bounce ladder.
// ---------------------------------------------------------------------------------------

/// Smallest still export dimension in pixels.
pub const MIN_EXPORT_DIM: u32 = 16;
/// Largest still or video export dimension in pixels.
pub const MAX_EXPORT_DIM: u32 = 8192;
/// Smallest custom tilt video dimension in pixels.
pub const MIN_VIDEO_DIM: u32 = 128;
/// Tilt video's Custom resolution entry, after its fixed sizes.
pub const CUSTOM_VIDEO_RESOLUTION_INDEX: i32 = 12;

pub fn video_dimension(dim: u32) -> u32 {
    dim.clamp(MIN_VIDEO_DIM, MAX_EXPORT_DIM) & !1
}

/// The one verdict on an output size, shared by the direct still export and the job editor.
///
/// `None` when `width` x `height` is allowed; otherwise the sentence that says why. A video is
/// held to the larger video minimum ([`MIN_VIDEO_DIM`]), a still to [`MIN_EXPORT_DIM`]; both
/// stop at [`MAX_EXPORT_DIM`]. The Slint size fields take their bounds from the same constants
/// (`SettingsModel`), so a field and this verdict never disagree.
#[must_use]
pub fn output_size_problem(width: u32, height: u32, video: bool) -> Option<String> {
    let minimum = if video { MIN_VIDEO_DIM } else { MIN_EXPORT_DIM };
    if width < minimum || height < minimum {
        let what = if video { "video" } else { "export" };
        return Some(format!("Minimum {what} size is {minimum}x{minimum} px."));
    }
    if width > MAX_EXPORT_DIM || height > MAX_EXPORT_DIM {
        return Some(format!(
            "Maximum export size is {MAX_EXPORT_DIM}x{MAX_EXPORT_DIM} px (requested {width}x{height})."
        ));
    }
    None
}
/// Smallest accepted ray bounce cap.
pub const MIN_EXPORT_BOUNCES: u32 = 1;
/// Largest useful ray bounce cap.
pub const MAX_EXPORT_BOUNCES: u32 = 128;

/// The bounce-count rungs of every bounce picker (live view, still export, tilt video), in
/// pill order.
pub const BOUNCE_LADDER: [u32; 6] = [4, 8, 12, 24, 64, 128];

/// The index of the rung nearest to `bounces`.
///
/// Exact matches map directly; anything else (such as 16, or a hand-edited value) picks the nearest
/// rung by absolute distance, the lower rung on a tie. It never clamps the stored value itself.
#[must_use]
pub const fn bounce_index(bounces: u32) -> usize {
    let mut best_idx = 0usize;
    let mut best_dist = u32::MAX;
    let mut i = 0usize;
    while i < BOUNCE_LADDER.len() {
        let dist = BOUNCE_LADDER[i].abs_diff(bounces);
        if dist < best_dist {
            best_dist = dist;
            best_idx = i;
        }
        i += 1;
    }
    best_idx
}

/// The exact picker index, with -1 reserved for the displayed custom value.
#[must_use]
pub fn exact_bounce_index(value: u32) -> i32 {
    BOUNCE_LADDER
        .iter()
        .position(|&bounce| bounce == value)
        .and_then(|index| i32::try_from(index).ok())
        .unwrap_or(-1)
}

pub fn displayed_bounce_cap(index: i32, custom: i32) -> u32 {
    if index == -1 {
        u32::try_from(custom)
            .unwrap_or_default()
            .clamp(MIN_EXPORT_BOUNCES, MAX_EXPORT_BOUNCES)
    } else {
        nearest_bounce_cap(index)
    }
}

/// The rung value at pill `index`, an out-of-range index limited to the ends (a negative
/// Slint index selects the first rung).
#[must_use]
pub const fn nearest_bounce_cap(index: i32) -> u32 {
    if index <= 0 {
        BOUNCE_LADDER[0]
    } else if index.cast_unsigned() as usize >= BOUNCE_LADDER.len() {
        BOUNCE_LADDER[BOUNCE_LADDER.len() - 1]
    } else {
        BOUNCE_LADDER[index.cast_unsigned() as usize]
    }
}

// ---------------------------------------------------------------------------------------
// Sample ranges, one per purpose.
// ---------------------------------------------------------------------------------------

/// The live view's target samples, as the power-of-two exponent range of the slider:
/// 2^3 = 8 up to 2^10 = 1024.
pub const LIVE_SAMPLES_EXPONENT_RANGE: (u32, u32) = (3, 10);

/// The still export's and tilt video's samples, as the exponent range of their sliders:
/// 2^3 = 8 up to 2^15 = 32768.
pub const EXPORT_SAMPLES_EXPONENT_RANGE: (u32, u32) = (3, 15);

/// The library thumbnails' samples per pixel (`AppSettings::preview_spp`), slider step 32.
pub const PREVIEW_SAMPLES_RANGE: (u32, u32) = (32, 512);

/// The library thumbnails' square size in pixels (`AppSettings::preview_size`), slider step 16.
pub const PREVIEW_SIZE_RANGE: (u32, u32) = (96, 256);

/// `exponent` limited to `range` (an inclusive exponent range from above).
#[must_use]
pub const fn clamp_exponent(exponent: u32, range: (u32, u32)) -> u32 {
    if exponent < range.0 {
        range.0
    } else if exponent > range.1 {
        range.1
    } else {
        exponent
    }
}

// ---------------------------------------------------------------------------------------
// Remote availability.
// ---------------------------------------------------------------------------------------

/// What a remote choice says while no coordinator is set up.
pub const SET_UP_COORDINATOR: &str = "Set up a coordinator in File > Remote Rendering... first.";

/// What the app knows about the coordinator.
///
/// Pickers that only need a target to exist (live compute, the tilt-video pill, job scripts)
/// read [`Self::configured`]. The still export probes before it starts, so it also requires
/// [`Self::reachable_render_capable`]; see [`Self::disabled_reason`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RemoteAvailability {
    /// A coordinator is set up in the settings.
    pub configured: bool,
    /// The last probe found the coordinator reachable AND render-capable (not library-only).
    /// Meaningless (and `false`) while nothing is configured.
    pub reachable_render_capable: bool,
}

impl RemoteAvailability {
    /// No coordinator at all.
    pub const NONE: Self = Self {
        configured: false,
        reachable_render_capable: false,
    };

    /// A configured coordinator whose probe has not found it usable (yet).
    #[must_use]
    pub const fn configured_only() -> Self {
        Self {
            configured: true,
            reachable_render_capable: false,
        }
    }

    /// Why a remote choice is greyed out; `None` when it is offered.
    #[must_use]
    pub const fn disabled_reason(self) -> Option<&'static str> {
        if self.configured {
            None
        } else {
            Some(SET_UP_COORDINATOR)
        }
    }
}

// ---------------------------------------------------------------------------------------
// Output defaults.
// ---------------------------------------------------------------------------------------

/// The fixed sizes of the still export, by `StillOutput::size_preset`; any other index is the
/// custom size.
pub const STILL_SIZES: [(u32, u32); 2] = [(1920, 1080), (3840, 2160)];

/// The picture size of the size preset `preset`, with `custom` as the custom size.
#[must_use]
pub fn still_size(preset: i32, custom: (u32, u32)) -> (u32, u32) {
    usize::try_from(preset)
        .ok()
        .and_then(|at| STILL_SIZES.get(at))
        .copied()
        .unwrap_or(custom)
}

/// The index of `size` in [`STILL_SIZES`], or the table's length for a custom size.
#[must_use]
pub fn still_size_preset(size: (u32, u32)) -> i32 {
    let at = STILL_SIZES
        .iter()
        .position(|&fixed| fixed == size)
        .unwrap_or(STILL_SIZES.len());
    i32::try_from(at).unwrap_or(i32::MAX)
}

/// Samples per pixel of a still: the anti-aliasing taps of a Ray-Traced picture, else 2 to the
/// power of `exponent`.
///
/// The exponent is cut at 30.
#[must_use]
pub fn still_samples(engine: pleochroma::renderer::engine::EngineSpec, exponent: u32) -> u32 {
    if engine.is_ray() {
        u32::from(engine.ray.sanitized().aa_taps)
    } else {
        1 << exponent.min(30)
    }
}

/// The still export dialog's persisted values: it seeds its controls from them when it
/// opens and writes the values back when an export starts and when the dialog closes ("last
/// used").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StillOutput {
    /// Image-forming renderer; missing settings keep the spectral path tracer.
    pub engine: pleochroma::renderer::engine::EngineSpec,
    /// `ExportModel.selected_size_preset`: 0 = 1080p, 1 = 4K, 2 = custom.
    pub size_preset: i32,
    /// Custom width in pixels (used when `size_preset == 2`).
    pub custom_width: u32,
    /// Custom height in pixels.
    pub custom_height: u32,
    /// Samples as a power-of-two exponent, within [`EXPORT_SAMPLES_EXPONENT_RANGE`].
    pub sample_exponent: u32,
    /// Maximum ray bounces (a [`BOUNCE_LADDER`] rung value).
    pub bounces: u32,
    /// `ExportModel.selected_color_space_index`: 0 = sRGB, 1 = Display P3, 2 = Rec.2020.
    pub color_space_index: i32,
    /// Compute pill (local / remote / local + remote). Without a usable remote the export
    /// renders locally whatever this holds.
    pub compute: TiltVideoCompute,
    /// Transfer choice; `None` follows the remote endpoint's own `export_transfer`.
    pub transfer: Option<ExportTransfer>,
    /// "Adaptive Sampling" check box (`ExportModel.adaptive_sampling`).
    pub adaptive_sampling: bool,
    /// "Target Noise" combo (`ExportModel.target_noise_index`): an index into
    /// `pleochroma::renderer::adaptive::TARGET_NOISE_PRESETS` (Fine, Standard, Draft).
    pub target_noise_index: i32,
    /// "Path Cache" check box (`ExportModel.path_cache`).
    pub path_cache: bool,
    /// "Keep for Re-Renders" check box (`ExportModel.keep_path_cache`): write the cache to disk.
    pub keep_path_cache: bool,
}

impl Default for StillOutput {
    fn default() -> Self {
        Self {
            engine: pleochroma::renderer::engine::EngineSpec {
                ray: pleochroma::renderer::engine::RayOptions {
                    aa_taps: 16,
                    fire: true,
                },
                ..Default::default()
            },
            size_preset: 0,
            custom_width: 1920,
            custom_height: 1080,
            sample_exponent: 10,
            bounces: BOUNCE_LADDER[2],
            color_space_index: 0,
            compute: TiltVideoCompute::Both,
            transfer: None,
            adaptive_sampling: false,
            target_noise_index: default_target_noise_index(),
            path_cache: false,
            keep_path_cache: false,
        }
    }
}

impl StillOutput {
    /// Width and height of the picture in pixels.
    #[must_use]
    pub fn picture_size(&self) -> (u32, u32) {
        still_size(self.size_preset, (self.custom_width, self.custom_height))
    }

    /// Samples per pixel of the picture ([`still_samples`]).
    #[must_use]
    pub fn picture_samples(&self) -> u32 {
        still_samples(self.engine, self.sample_exponent)
    }
}

/// The "Target Noise" index a fresh install starts with: Standard.
#[must_use]
pub fn default_target_noise_index() -> i32 {
    i32::try_from(pleochroma::renderer::adaptive::DEFAULT_TARGET_NOISE_PRESET).unwrap_or(0)
}

/// `index` limited to the "Target Noise" choices (a hand-edited value cannot select a fourth).
#[must_use]
pub fn clamp_target_noise_index(index: i32) -> i32 {
    let last =
        i32::try_from(pleochroma::renderer::adaptive::TARGET_NOISE_PRESETS.len() - 1).unwrap_or(0);
    index.clamp(0, last)
}

/// The tilt-video export section's persisted values (same seed-and-write-back rule: a video
/// that starts or is added to the queue, and closing the Tilt Performance dialog, write them).
/// The compute pill is NOT repeated here: it already persists as
/// `AppSettings::tilt_video_compute_target`.
///
/// The switches sit in three groups ([`TiltVideoLabels`], [`TiltVideoMetrics`],
/// [`TiltVideoAccel`]) that are `#[serde(flatten)]`ed into the table, so every key stays where
/// the file has always held it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TiltVideoOutput {
    /// Image-forming renderer; missing settings keep the spectral path tracer.
    pub engine: pleochroma::renderer::engine::EngineSpec,
    /// `TiltVideoExportModel.resolution_preset` (an index into
    /// `gui::tilt::video_export::params::RESOLUTION_PRESETS`, or the custom index).
    pub resolution_preset: i32,
    /// Custom width in pixels.
    pub custom_width: u32,
    /// Custom height in pixels.
    pub custom_height: u32,
    /// Samples as a power-of-two exponent, within [`EXPORT_SAMPLES_EXPONENT_RANGE`]; lower
    /// than the still default because it is multiplied by the frame count.
    pub sample_exponent: u32,
    /// Maximum ray bounces (a [`BOUNCE_LADDER`] rung value).
    pub bounces: u32,
    /// Color space index, as for [`StillOutput::color_space_index`].
    pub color_space_index: i32,
    /// Transfer choice; `None` follows the remote endpoint's own `export_transfer`.
    pub transfer: Option<ExportTransfer>,
    /// The output folder-name template (`TiltVideoExportModel.filename_template`).
    pub filename_template: String,
    /// The sweep's Start angle in degrees (`TiltVideoExportModel.start_angle_deg`), -90..=90.
    pub start_angle_deg: i32,
    /// The sweep's End angle in degrees, -90..=90.
    pub end_angle_deg: i32,
    /// The step between frames in whole millionths of a degree. `None`: not stored yet. Whole
    /// numbers keep these settings `Eq` and read a typed step back exactly.
    pub step_millionths_deg: Option<u32>,
    /// The step in hundredths of a degree, as a file without the key above holds it. Read,
    /// never written.
    #[serde(rename = "step_hundredths_deg", skip_serializing)]
    pub step_in_hundredths: Option<u32>,
    /// `TiltVideoExportModel.fps_index`: 0 = 24, 1 = 30, 2 = 60 frames per second.
    pub fps_index: i32,
    /// The chosen axis chips, as indices into `PROFILE_AZIMUTHS_DEG`, in the order the video
    /// plays them. Empty means the axis selected in the chart, alone.
    pub axes: Vec<u8>,
    /// What every frame says about the picture (stored flat in the table).
    #[serde(flatten)]
    pub labels: TiltVideoLabels,
    /// The readings among the shown values (stored flat in the table).
    #[serde(flatten)]
    pub metrics: TiltVideoMetrics,
    /// "Keep PNG Frames After Muxing".
    pub keep_frames: bool,
    /// "Stone Shadow" in every frame (`TiltVideoExportModel.stone_shadow`). Off by default and in
    /// a settings file written before the option existed.
    pub stone_shadow: bool,
    /// "Tray Reflection" in every frame (`TiltVideoExportModel.tray_reflection`). Off by default
    /// and in a settings file written before the option existed.
    pub tray_reflection: bool,
    /// "Target Noise" combo, as [`StillOutput::target_noise_index`].
    pub target_noise_index: i32,
    /// The sampling and path cache boxes (stored flat in the table).
    #[serde(flatten)]
    pub accel: TiltVideoAccel,
}

/// The picture labels of a tilt video: stored as the flat keys `quarter_turn` and `show_values`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TiltVideoLabels {
    /// "Turn Stone 90°": every frame turned a quarter turn, so a long stone lies the other way
    /// in the picture.
    pub quarter_turn: bool,
    /// "Show Performance Values" on every frame.
    pub show_values: bool,
}

/// The readings among the values a tilt video shows: stored as the flat `metric_*` keys.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TiltVideoMetrics {
    /// The readings of one pose (stored flat in the table).
    #[serde(flatten)]
    pub pose: TiltPoseMetrics,
    /// The readings of the sweep (stored flat in the table).
    #[serde(flatten)]
    pub sweep: TiltSweepMetrics,
}

/// The per-pose readings among the values a tilt video shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TiltPoseMetrics {
    /// The brilliance reading among the shown values.
    pub metric_brilliance: bool,
    /// The windowing reading among the shown values.
    pub metric_windowing: bool,
    /// The extinction reading among the shown values.
    pub metric_extinction: bool,
}

impl Default for TiltPoseMetrics {
    fn default() -> Self {
        Self {
            metric_brilliance: true,
            metric_windowing: true,
            metric_extinction: true,
        }
    }
}

/// The sweep readings among the values a tilt video shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TiltSweepMetrics {
    /// The tilt brilliance score among the shown values.
    pub metric_tilt_brilliance: bool,
    /// The tilt angle among the shown values.
    pub metric_angle: bool,
}

impl Default for TiltSweepMetrics {
    fn default() -> Self {
        Self {
            metric_tilt_brilliance: false,
            metric_angle: true,
        }
    }
}

/// The sampling and path cache boxes of a tilt video: stored as the flat keys
/// `adaptive_sampling`, `path_cache` and `keep_video_cache`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TiltVideoAccel {
    /// "Adaptive Sampling" check box (`TiltVideoExportModel.adaptive_sampling`).
    pub adaptive_sampling: bool,
    /// "Path Cache" check box (`TiltVideoExportModel.path_cache`).
    pub path_cache: bool,
    /// "Keep Path Cache for This Video" check box (`TiltVideoExportModel.keep_video_cache`).
    pub keep_video_cache: bool,
}

/// The tilt video's step field limits in millionths of a degree (0.01..=5.0 degrees, the
/// field's own `gui::tilt::video_export::params` range).
pub const TILT_STEP_MILLIONTHS_RANGE: (u32, u32) = (10_000, 5_000_000);

/// The step of a file that holds neither step key: 1 degree.
const DEFAULT_STEP_MILLIONTHS: u32 = 1_000_000;

impl TiltVideoOutput {
    /// The stored step in millionths of a degree, inside [`TILT_STEP_MILLIONTHS_RANGE`]: the
    /// key in millionths, else the key in hundredths, else 1 degree.
    #[must_use]
    pub fn step_millionths(&self) -> u32 {
        self.step_millionths_deg
            .or_else(|| {
                self.step_in_hundredths
                    .map(|step| step.saturating_mul(10_000))
            })
            .unwrap_or(DEFAULT_STEP_MILLIONTHS)
            .clamp(TILT_STEP_MILLIONTHS_RANGE.0, TILT_STEP_MILLIONTHS_RANGE.1)
    }
}

/// The tilt-video folder-name template a fresh install starts with.
pub const DEFAULT_TILT_VIDEO_FILENAME_TEMPLATE: &str =
    "tilt_video_{design}_{material}_axis{axis}_{width}x{height}_{timestamp}";

impl Default for TiltVideoOutput {
    fn default() -> Self {
        Self {
            engine: pleochroma::renderer::engine::EngineSpec {
                ray: pleochroma::renderer::engine::RayOptions {
                    aa_taps: 16,
                    fire: true,
                },
                ..Default::default()
            },
            resolution_preset: 8,
            custom_width: 512,
            custom_height: 512,
            sample_exponent: 6,
            bounces: BOUNCE_LADDER[2],
            color_space_index: 0,
            transfer: None,
            filename_template: DEFAULT_TILT_VIDEO_FILENAME_TEMPLATE.to_string(),
            start_angle_deg: -90,
            end_angle_deg: 90,
            step_millionths_deg: None,
            step_in_hundredths: None,
            fps_index: 1,
            axes: Vec::new(),
            labels: TiltVideoLabels::default(),
            metrics: TiltVideoMetrics::default(),
            keep_frames: false,
            stone_shadow: false,
            tray_reflection: false,
            target_noise_index: default_target_noise_index(),
            accel: TiltVideoAccel::default(),
        }
    }
}

/// `AppSettings::output`: the persisted output defaults. A settings file without the
/// table loads the defaults above (every struct and field is `serde(default)`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputSettings {
    /// The still export's defaults.
    pub still: StillOutput,
    /// The tilt video's defaults.
    pub tilt_video: TiltVideoOutput,
}

impl OutputSettings {
    /// Limits every value to what its control allows, so a hand-edited file cannot seed a
    /// dialog with an impossible slider position.
    #[must_use]
    pub fn sanitised(mut self) -> Self {
        self.sanitise(&mut Corrections::default());
        self
    }

    /// [`Self::sanitised`] in place, naming in `report` each value it changed.
    pub(super) fn sanitise(&mut self, report: &mut Corrections) {
        limit_still(&mut self.still, report);
        limit_tilt_video(&mut self.tilt_video, report);
    }
}

/// `engine` with a supported tap count.
const fn limited_engine(
    engine: pleochroma::renderer::engine::EngineSpec,
) -> pleochroma::renderer::engine::EngineSpec {
    pleochroma::renderer::engine::EngineSpec {
        ray: engine.ray.sanitized(),
        ..engine
    }
}

/// The limits of the still export's values.
fn limit_still(still: &mut StillOutput, report: &mut Corrections) {
    let prefix = "settings.output.still.";
    let image_dim = |v: u32| v.clamp(MIN_EXPORT_DIM, MAX_EXPORT_DIM);
    set!(report, prefix, still.engine, limited_engine(still.engine));
    set!(report, prefix, still.size_preset, still.size_preset.clamp(0, 2));
    set!(report, prefix, still.custom_width, image_dim(still.custom_width));
    set!(
        report,
        prefix,
        still.custom_height,
        image_dim(still.custom_height)
    );
    set!(
        report,
        prefix,
        still.sample_exponent,
        clamp_exponent(still.sample_exponent, EXPORT_SAMPLES_EXPONENT_RANGE)
    );
    set!(
        report,
        prefix,
        still.bounces,
        still.bounces.clamp(MIN_EXPORT_BOUNCES, MAX_EXPORT_BOUNCES)
    );
    set!(
        report,
        prefix,
        still.color_space_index,
        still.color_space_index.clamp(0, 2)
    );
    set!(
        report,
        prefix,
        still.target_noise_index,
        clamp_target_noise_index(still.target_noise_index)
    );
}

/// The limits of the tilt video's values.
fn limit_tilt_video(video: &mut TiltVideoOutput, report: &mut Corrections) {
    let prefix = "settings.output.tilt_video.";
    set!(report, prefix, video.engine, limited_engine(video.engine));
    set!(
        report,
        prefix,
        video.resolution_preset,
        video
            .resolution_preset
            .clamp(0, CUSTOM_VIDEO_RESOLUTION_INDEX)
    );
    set!(
        report,
        prefix,
        video.custom_width,
        video_dimension(video.custom_width)
    );
    set!(
        report,
        prefix,
        video.custom_height,
        video_dimension(video.custom_height)
    );
    set!(
        report,
        prefix,
        video.sample_exponent,
        clamp_exponent(video.sample_exponent, EXPORT_SAMPLES_EXPONENT_RANGE)
    );
    set!(
        report,
        prefix,
        video.bounces,
        video.bounces.clamp(MIN_EXPORT_BOUNCES, MAX_EXPORT_BOUNCES)
    );
    set!(
        report,
        prefix,
        video.color_space_index,
        video.color_space_index.clamp(0, 2)
    );
    let template = if video.filename_template.trim().is_empty() {
        DEFAULT_TILT_VIDEO_FILENAME_TEMPLATE.to_string()
    } else {
        video.filename_template.clone()
    };
    set!(report, prefix, video.filename_template, template);
    set!(
        report,
        prefix,
        video.start_angle_deg,
        video.start_angle_deg.clamp(-90, 90)
    );
    set!(
        report,
        prefix,
        video.end_angle_deg,
        video.end_angle_deg.clamp(-90, 90)
    );
    let step = video
        .step_millionths_deg
        .map(|step| step.clamp(TILT_STEP_MILLIONTHS_RANGE.0, TILT_STEP_MILLIONTHS_RANGE.1));
    set!(report, prefix, video.step_millionths_deg, step);
    set!(report, prefix, video.fps_index, video.fps_index.clamp(0, 2));
    let axis_count = pleochroma::color::metrics::PROFILE_AZIMUTHS_DEG.len();
    let mut axes: Vec<u8> = video
        .axes
        .iter()
        .copied()
        .filter(|&axis| usize::from(axis) < axis_count)
        .collect();
    axes.sort_unstable();
    axes.dedup();
    set!(report, prefix, video.axes, axes);
    set!(
        report,
        prefix,
        video.target_noise_index,
        clamp_target_noise_index(video.target_noise_index)
    );
}

#[cfg(test)]
mod tests;
