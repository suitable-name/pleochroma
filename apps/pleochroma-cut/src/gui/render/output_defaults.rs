//! The output defaults of the Render & Output tab: seeding the Export and Tilt Video dialogs
//! from `AppSettings::output`, and writing back the values a run used ("last used").
//!
//! The dialogs remember values on start, queue or close after applying the output bounds.

use crate::{
    ExportModel, MainWindow, OpticalModel, SettingsModel, TiltVideoExportModel,
    gui::tilt::video_export::params,
    settings::{
        ExportTransfer, SettingsPersister, TiltVideoCompute,
        model::{
            AppSettings, EXPORT_SAMPLES_EXPONENT_RANGE, OutputSettings, StillOutput,
            TiltPoseMetrics, TiltSweepMetrics, TiltVideoAccel, TiltVideoLabels, TiltVideoMetrics,
            TiltVideoOutput, clamp_exponent, clamp_target_noise_index, displayed_bounce_cap,
            exact_bounce_index,
        },
    },
};
use pleochroma::color::metrics::PROFILE_AZIMUTHS_DEG;

mod accelerators;
use accelerators::accelerators_available;
#[cfg(all(test, feature = "adaptive-sampling"))]
use accelerators::adaptive_choice;
#[cfg(test)]
use accelerators::path_cache_choice_with;
pub(in crate::gui) use accelerators::{
    still_adaptive, still_path_cache, tilt_adaptive, tilt_path_cache,
};
#[cfg(test)]
use pleochroma::optics::raytracer::Estimator;
use slint::{ComponentHandle, Model as _, ModelRc, VecModel};

/// The remote endpoint's own default transfer (what an export follows until a choice was made).
fn endpoint_transfer(settings: &AppSettings) -> ExportTransfer {
    settings
        .remote
        .as_ref()
        .map_or(ExportTransfer::FullData, |remote| remote.export_transfer)
}

fn as_i32(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

fn as_u32(value: i32) -> u32 {
    u32::try_from(value).unwrap_or(0)
}

/// The rounded slider exponent as a settings value, inside the export range.
pub(in crate::gui) fn exponent_of(raw: f32) -> u32 {
    clamp_exponent(
        pleochroma::cast::f32_to_u32(raw.round().max(0.0)),
        EXPORT_SAMPLES_EXPONENT_RANGE,
    )
}

/// The section's `video_axes` for the remembered `axes`: the chart-axis indices in the order the
/// video plays them, each once; empty when no axis was chosen, which the section reads as "the
/// axis selected in the chart".
fn axis_list(axes: &[u8]) -> Vec<i32> {
    let mut list: Vec<i32> = Vec::new();
    for &axis in axes {
        if usize::from(axis) < PROFILE_AZIMUTHS_DEG.len() && !list.contains(&i32::from(axis)) {
            list.push(i32::from(axis));
        }
    }
    list
}
/// The chosen axes of the section's chips, in the order the video plays them.
fn axes_of(list: &[i32]) -> Vec<u8> {
    let mut axes: Vec<u8> = Vec::new();
    for &axis in list {
        if let Ok(axis) = u8::try_from(axis)
            && usize::from(axis) < PROFILE_AZIMUTHS_DEG.len()
            && !axes.contains(&axis)
        {
            axes.push(axis);
        }
    }
    axes
}

/// The name of the color space behind a remembered pill index, sRGB outside the pills.
const fn color_space_name(index: i32) -> &'static str {
    crate::gui::color_space_from_index(index).label()
}

const fn compute_name(compute: TiltVideoCompute) -> &'static str {
    match compute {
        TiltVideoCompute::Local => "local only",
        TiltVideoCompute::Remote => "remote only",
        TiltVideoCompute::Both => "local + remote",
    }
}
/// One line describing the still export's remembered values.
#[must_use]
pub(in crate::gui) fn still_summary(still: &StillOutput) -> String {
    let (width, height) = still.picture_size();
    let size = format!("{width}x{height}");
    if still.engine.is_ray() {
        return format!(
            "{size}, Ray-Traced, {} AA taps, Fire {}, {}, {}",
            still.picture_samples(),
            if still.engine.ray.fire { "on" } else { "off" },
            color_space_name(still.color_space_index),
            compute_name(still.compute)
        );
    }
    format!(
        "{size}, {} samples, {} bounces, {}, {}",
        still.picture_samples(),
        still.bounces,
        color_space_name(still.color_space_index),
        compute_name(still.compute),
    )
}
/// One line describing the tilt video's remembered values.
#[must_use]
pub(in crate::gui) fn tilt_summary(video: &TiltVideoOutput, compute: TiltVideoCompute) -> String {
    let (width, height) = params::resolve_resolution(
        video.resolution_preset,
        as_i32(video.custom_width),
        as_i32(video.custom_height),
    );
    if video.engine.is_ray() {
        return format!(
            "{width}x{height}, Ray-Traced, {} AA taps, Fire {}, {}, {}",
            video.engine.ray.sanitized().aa_taps,
            if video.engine.ray.fire { "on" } else { "off" },
            color_space_name(video.color_space_index),
            compute_name(compute)
        );
    }
    format!(
        "{width}x{height}, {} samples, {} bounces, {}, {}",
        1u64 << video.sample_exponent.min(40),
        video.bounces,
        color_space_name(video.color_space_index),
        compute_name(compute),
    )
}
/// Shows the remembered values as the two summary lines of the Render & Output tab.
pub(in crate::gui) fn publish_summaries(
    ui: &MainWindow,
    output: &OutputSettings,
    tilt_compute: TiltVideoCompute,
) {
    let settings = ui.global::<SettingsModel>();
    settings.set_still_output_summary(still_summary(&output.still).into());
    settings.set_tilt_output_summary(tilt_summary(&output.tilt_video, tilt_compute).into());
}
/// The still export dialog's controls as plain values: what seeding sets and what a run reads
/// back. Kept apart from `ExportModel` so the mapping can be tested without a window.
#[derive(Debug, Clone, PartialEq)]
struct StillControls {
    engine: pleochroma::renderer::engine::EngineSpec,
    size_preset: i32,
    custom_width: i32,
    custom_height: i32,
    sample_exponent_raw: f32,
    color_space_index: i32,
    compute_target_index: i32,
    bounce_index: i32,
    custom_bounces: i32,
    transfer_index: i32,
    adaptive_sampling: bool,
    target_noise_index: i32,
    path_cache: bool,
    keep_path_cache: bool,
}
/// The tilt-video section's controls as plain values (see [`StillControls`]).
#[derive(Debug, Clone, PartialEq)]
struct TiltControls {
    engine: pleochroma::renderer::engine::EngineSpec,
    resolution_preset: i32,
    custom_width: i32,
    custom_height: i32,
    sample_exponent_raw: f32,
    bounce_index: i32,
    custom_bounces: i32,
    color_space_index: i32,
    compute_target_index: i32,
    transfer_index: i32,
    filename_template: String,
    start_angle_deg: i32,
    end_angle_deg: i32,
    /// The step field's text.
    step_text: String,
    fps_index: i32,
    /// The axis chips in play order (`TiltVideoExportModel.video_axes`).
    video_axes: Vec<i32>,
    /// The picture labels ("Turn Stone 90°", "Show Performance Values").
    labels: TiltVideoLabels,
    /// The readings shown on the frames and in the sweep.
    metrics: TiltVideoMetrics,
    /// "Keep PNG Frames After Muxing".
    keep_frames: bool,
    /// "Stone Shadow" in every frame.
    stone_shadow: bool,
    /// "Tray Reflection" in every frame.
    tray_reflection: bool,
    /// "Target Noise" combo.
    target_noise_index: i32,
    /// The sampling and path cache boxes.
    accel: TiltVideoAccel,
}
/// What the still export dialog shows when it opens: the remembered values, limited to what
/// the controls allow. A transfer nobody chose follows the remote endpoint's own default.
fn still_controls(settings: &AppSettings) -> StillControls {
    let still = settings.output.clone().sanitised().still;
    StillControls {
        engine: still.engine,
        size_preset: still.size_preset,
        custom_width: as_i32(still.custom_width),
        custom_height: as_i32(still.custom_height),
        sample_exponent_raw: still.sample_exponent as f32,
        color_space_index: still.color_space_index,
        compute_target_index: still.compute.index(),
        bounce_index: exact_bounce_index(still.bounces),
        custom_bounces: as_i32(still.bounces),
        transfer_index: still
            .transfer
            .unwrap_or_else(|| endpoint_transfer(settings))
            .index(),
        adaptive_sampling: still.adaptive_sampling,
        target_noise_index: still.target_noise_index,
        path_cache: still.path_cache,
        keep_path_cache: still.keep_path_cache,
    }
}
/// The values a still export run remembers. The transfer counts only when the run sends work
/// to the remote (`uses_remote`); otherwise the earlier choice, or none, stays.
fn still_from_controls(
    controls: &StillControls,
    previous_transfer: Option<ExportTransfer>,
    uses_remote: bool,
) -> StillOutput {
    StillOutput {
        engine: controls.engine,
        size_preset: controls.size_preset,
        custom_width: as_u32(controls.custom_width),
        custom_height: as_u32(controls.custom_height),
        sample_exponent: exponent_of(controls.sample_exponent_raw),
        bounces: displayed_bounce_cap(controls.bounce_index, controls.custom_bounces),
        color_space_index: controls.color_space_index,
        compute: TiltVideoCompute::from_index(controls.compute_target_index),
        transfer: if uses_remote {
            Some(ExportTransfer::from_index(controls.transfer_index))
        } else {
            previous_transfer
        },
        adaptive_sampling: controls.adaptive_sampling,
        target_noise_index: clamp_target_noise_index(controls.target_noise_index),
        path_cache: controls.path_cache,
        keep_path_cache: controls.keep_path_cache,
    }
}
/// What the tilt-video section shows at start-up and after a tab reset. The compute pill is
/// the standing `tilt_video_compute_target`, not part of [`TiltVideoOutput`].
fn tilt_controls(settings: &AppSettings) -> TiltControls {
    let video = settings.output.clone().sanitised().tilt_video;
    TiltControls {
        engine: video.engine,
        resolution_preset: video.resolution_preset.min(params::CUSTOM_RESOLUTION_INDEX),
        custom_width: as_i32(video.custom_width),
        custom_height: as_i32(video.custom_height),
        sample_exponent_raw: video.sample_exponent as f32,
        bounce_index: exact_bounce_index(video.bounces),
        custom_bounces: as_i32(video.bounces),
        color_space_index: video.color_space_index,
        compute_target_index: settings.tilt_video_compute_target.index(),
        transfer_index: video
            .transfer
            .unwrap_or_else(|| endpoint_transfer(settings))
            .index(),
        // Read before the template moves out of `video`.
        step_text: params::step_text(f64::from(video.step_millionths()) / 1e6),
        filename_template: video.filename_template,
        start_angle_deg: video.start_angle_deg,
        end_angle_deg: video.end_angle_deg,
        fps_index: video.fps_index,
        video_axes: axis_list(&video.axes),
        labels: video.labels,
        metrics: video.metrics,
        keep_frames: video.keep_frames,
        stone_shadow: video.stone_shadow,
        tray_reflection: video.tray_reflection,
        target_noise_index: video.target_noise_index,
        accel: video.accel,
    }
}
/// The values a tilt video run remembers (see [`still_from_controls`] for `uses_remote`).
/// `previous` holds what stays when the controls have nothing to say: the transfer of a run
/// without the remote, and the step while the field holds no step.
fn tilt_from_controls(
    controls: &TiltControls,
    previous: &TiltVideoOutput,
    uses_remote: bool,
) -> TiltVideoOutput {
    TiltVideoOutput {
        engine: controls.engine,
        resolution_preset: controls.resolution_preset,
        custom_width: as_u32(controls.custom_width),
        custom_height: as_u32(controls.custom_height),
        sample_exponent: exponent_of(controls.sample_exponent_raw),
        bounces: displayed_bounce_cap(controls.bounce_index, controls.custom_bounces),
        color_space_index: controls.color_space_index,
        transfer: if uses_remote {
            Some(ExportTransfer::from_index(controls.transfer_index))
        } else {
            previous.transfer
        },
        filename_template: controls.filename_template.clone(),
        start_angle_deg: controls.start_angle_deg,
        end_angle_deg: controls.end_angle_deg,
        step_millionths_deg: Some(
            params::step_of_text(&controls.step_text)
                .map_or_else(|_| previous.step_millionths(), params::TiltStep::millionths),
        ),
        step_in_hundredths: None,
        fps_index: controls.fps_index,
        axes: axes_of(&controls.video_axes),
        labels: controls.labels.clone(),
        metrics: controls.metrics.clone(),
        keep_frames: controls.keep_frames,
        stone_shadow: controls.stone_shadow,
        tray_reflection: controls.tray_reflection,
        target_noise_index: clamp_target_noise_index(controls.target_noise_index),
        accel: controls.accel.clone(),
    }
}
/// Seeds the still export dialog's controls from the remembered values. Called every time the
/// dialog opens.
pub(in crate::gui) fn seed_still_dialog(ui: &MainWindow, settings: &AppSettings) {
    let controls = still_controls(settings);
    let model = ui.global::<ExportModel>();
    model.set_engine_index(i32::from(controls.engine.engine.index()));
    model.set_ray_taps(i32::from(controls.engine.ray.sanitized().aa_taps));
    model.set_ray_fire(controls.engine.ray.fire);
    model.set_selected_size_preset(controls.size_preset);
    model.set_custom_width(controls.custom_width);
    model.set_custom_height(controls.custom_height);
    model.set_sample_exponent_raw(controls.sample_exponent_raw);
    model.set_selected_color_space_index(controls.color_space_index);
    model.set_compute_target_index(controls.compute_target_index);
    model.set_bounce_index(controls.bounce_index);
    model.set_custom_bounces(controls.custom_bounces);
    model.set_transfer_index(controls.transfer_index);
    model.set_adaptive_sampling(controls.adaptive_sampling);
    model.set_target_noise_index(controls.target_noise_index);
    model.set_path_cache(controls.path_cache);
    model.set_keep_path_cache(controls.keep_path_cache);
    model.set_path_cache_available(accelerators_available());
}
/// Seeds the tilt-video section's controls from the remembered values, and the export folder
/// it shows (shared with the still export). Called at start-up and after a tab reset.
pub(in crate::gui) fn seed_tilt_dialog(ui: &MainWindow, settings: &AppSettings) {
    let controls = tilt_controls(settings);
    let model = ui.global::<TiltVideoExportModel>();
    model.set_engine_index(i32::from(controls.engine.engine.index()));
    model.set_ray_taps(i32::from(controls.engine.ray.sanitized().aa_taps));
    model.set_ray_fire(controls.engine.ray.fire);
    model.set_resolution_preset(controls.resolution_preset);
    model.set_custom_width(controls.custom_width);
    model.set_custom_height(controls.custom_height);
    model.set_sample_exponent_raw(controls.sample_exponent_raw);
    model.set_selected_bounce_index(controls.bounce_index);
    model.set_custom_bounces(controls.custom_bounces);
    model.set_selected_color_space_index(controls.color_space_index);
    model.set_compute_target_index(controls.compute_target_index);
    model.set_transfer_index(controls.transfer_index);
    model.set_filename_template(controls.filename_template.into());
    model.set_start_angle_deg(controls.start_angle_deg);
    model.set_end_angle_deg(controls.end_angle_deg);
    model.set_step_text(controls.step_text.as_str().into());
    model.set_fps_index(controls.fps_index);
    model.set_video_axes(ModelRc::new(VecModel::from(controls.video_axes)));
    model.set_quarter_turn(controls.labels.quarter_turn);
    model.set_show_values(controls.labels.show_values);
    model.set_metric_brilliance(controls.metrics.pose.metric_brilliance);
    model.set_metric_windowing(controls.metrics.pose.metric_windowing);
    model.set_metric_extinction(controls.metrics.pose.metric_extinction);
    model.set_metric_tilt_brilliance(controls.metrics.sweep.metric_tilt_brilliance);
    model.set_metric_angle(controls.metrics.sweep.metric_angle);
    model.set_keep_frames(controls.keep_frames);
    model.set_stone_shadow(controls.stone_shadow);
    model.set_tray_reflection(controls.tray_reflection);
    model.set_adaptive_sampling(controls.accel.adaptive_sampling);
    model.set_target_noise_index(controls.target_noise_index);
    model.set_path_cache(controls.accel.path_cache);
    model.set_keep_video_cache(controls.accel.keep_video_cache);
    model.set_path_cache_available(accelerators_available());
    ui.global::<ExportModel>()
        .set_directory(settings.export_directory.clone().into());
}
/// When the remote endpoint changes, a tilt video that has never made its own transfer choice
/// follows the endpoint's default again. Called after the remote is saved or removed.
pub(in crate::gui) fn follow_remote_default_for_tilt(ui: &MainWindow, settings: &AppSettings) {
    if settings.output.tilt_video.transfer.is_none() {
        ui.global::<TiltVideoExportModel>()
            .set_transfer_index(endpoint_transfer(settings).index());
    }
}
/// Remembers the values of the still export dialog: an export starting, or the dialog closing.
/// `uses_remote` says whether the run sends work to the remote: only then does the transfer
/// choice count, so a run without a remote (or a dialog closed without a run) does not pin
/// the transfer to "full data" for later.
pub(in crate::gui) fn remember_still(
    ui: &MainWindow,
    settings_store: &SettingsPersister,
    uses_remote: bool,
) {
    let model = ui.global::<ExportModel>();
    let controls = StillControls {
        engine: still_engine(ui),
        size_preset: model.get_selected_size_preset(),
        custom_width: model.get_custom_width(),
        custom_height: model.get_custom_height(),
        sample_exponent_raw: model.get_sample_exponent_raw(),
        color_space_index: model.get_selected_color_space_index(),
        compute_target_index: model.get_compute_target_index(),
        bounce_index: model.get_bounce_index(),
        custom_bounces: model.get_custom_bounces(),
        transfer_index: model.get_transfer_index(),
        adaptive_sampling: model.get_adaptive_sampling(),
        target_noise_index: model.get_target_noise_index(),
        path_cache: model.get_path_cache(),
        keep_path_cache: model.get_keep_path_cache(),
    };
    if let Some((output, compute)) = change_output(settings_store, |output| {
        output.still = still_from_controls(&controls, output.still.transfer, uses_remote);
    }) {
        publish_summaries(ui, &output, compute);
    }
}
/// Remembers the values of the tilt-video section: a run starting or being queued, or the
/// dialog closing (see [`remember_still`] for `uses_remote`; closing passes `false`).
pub(in crate::gui) fn remember_tilt(
    ui: &MainWindow,
    settings_store: &SettingsPersister,
    uses_remote: bool,
) {
    let controls = read_tilt_controls(ui);
    if let Some((output, compute)) = change_output(settings_store, |output| {
        output.tilt_video = tilt_from_controls(&controls, &output.tilt_video, uses_remote);
    }) {
        publish_summaries(ui, &output, compute);
    }
}

/// Names every setting of the tilt video section and the chart's axis: two runs with the same key are the same run.
pub(in crate::gui) fn tilt_run_key(ui: &MainWindow, chart_axis: i32) -> String {
    let diagnostics = ui.global::<OpticalModel>().get_include_video();
    format!("{:?}|{chart_axis}|{diagnostics}", read_tilt_controls(ui))
}

/// Every setting of the tilt-video section, as its controls hold it now.
fn read_tilt_controls(ui: &MainWindow) -> TiltControls {
    let model = ui.global::<TiltVideoExportModel>();
    TiltControls {
        engine: tilt_engine(ui),
        resolution_preset: model.get_resolution_preset(),
        custom_width: model.get_custom_width(),
        custom_height: model.get_custom_height(),
        sample_exponent_raw: model.get_sample_exponent_raw(),
        bounce_index: model.get_selected_bounce_index(),
        custom_bounces: model.get_custom_bounces(),
        color_space_index: model.get_selected_color_space_index(),
        compute_target_index: model.get_compute_target_index(),
        transfer_index: model.get_transfer_index(),
        filename_template: model.get_filename_template().to_string(),
        start_angle_deg: model.get_start_angle_deg(),
        end_angle_deg: model.get_end_angle_deg(),
        step_text: model.get_step_text().to_string(),
        fps_index: model.get_fps_index(),
        video_axes: model.get_video_axes().iter().collect(),
        labels: TiltVideoLabels {
            quarter_turn: model.get_quarter_turn(),
            show_values: model.get_show_values(),
        },
        metrics: TiltVideoMetrics {
            pose: TiltPoseMetrics {
                metric_brilliance: model.get_metric_brilliance(),
                metric_windowing: model.get_metric_windowing(),
                metric_extinction: model.get_metric_extinction(),
            },
            sweep: TiltSweepMetrics {
                metric_tilt_brilliance: model.get_metric_tilt_brilliance(),
                metric_angle: model.get_metric_angle(),
            },
        },
        keep_frames: model.get_keep_frames(),
        stone_shadow: model.get_stone_shadow(),
        tray_reflection: model.get_tray_reflection(),
        target_noise_index: model.get_target_noise_index(),
        accel: TiltVideoAccel {
            adaptive_sampling: model.get_adaptive_sampling(),
            path_cache: model.get_path_cache(),
            keep_video_cache: model.get_keep_video_cache(),
        },
    }
}

/// Changes the output defaults in one step and returns them as stored, with the video's compute
/// choice. `None` when the settings are closing.
///
/// `change` runs while the store is locked: it must not read a Slint property.
fn change_output(
    store: &SettingsPersister,
    change: impl FnOnce(&mut OutputSettings),
) -> Option<(OutputSettings, TiltVideoCompute)> {
    let mut stored = None;
    store.update(|file| {
        change(&mut file.settings.output);
        file.settings.output = std::mem::take(&mut file.settings.output).sanitised();
        stored = Some((
            file.settings.output.clone(),
            file.settings.tilt_video_compute_target,
        ));
    });
    stored
}
/// The still dialog's renderer, read without changing its callback signature.
pub(in crate::gui) fn still_engine(ui: &MainWindow) -> pleochroma::renderer::engine::EngineSpec {
    let model = ui.global::<ExportModel>();
    output_engine(
        model.get_engine_index(),
        model.get_ray_taps(),
        model.get_ray_fire(),
    )
}
/// The tilt dialog's renderer, frozen when its run is captured.
pub(in crate::gui) fn tilt_engine(ui: &MainWindow) -> pleochroma::renderer::engine::EngineSpec {
    let model = ui.global::<TiltVideoExportModel>();
    output_engine(
        model.get_engine_index(),
        model.get_ray_taps(),
        model.get_ray_fire(),
    )
}

pub(in crate::gui) fn output_engine(
    index: i32,
    taps: i32,
    fire: bool,
) -> pleochroma::renderer::engine::EngineSpec {
    use pleochroma::renderer::engine::{EngineSpec, RayOptions, RenderEngine};
    EngineSpec {
        engine: RenderEngine::from_index(u8::try_from(index).unwrap_or_default()),
        ray: RayOptions {
            aa_taps: u8::try_from(taps).unwrap_or(16),
            fire,
        }
        .sanitized(),
    }
}

#[cfg(test)]
mod tests;
