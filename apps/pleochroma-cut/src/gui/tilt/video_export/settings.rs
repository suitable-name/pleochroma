//! What the video section is set to, read in one place for the folder name and the export.

use super::params::{self, TiltSweep};
use crate::{MainWindow, TiltVideoExportModel};
use pleochroma::{
    cast::f32_to_u32,
    color::{ColorSpace, metrics::PROFILE_AZIMUTHS_DEG},
    renderer::engine::EngineSpec,
};
use pleochroma_render_jobs::tilt;
use slint::{ComponentHandle, Model};

/// What the video section is set to, resolved to the values the video has.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct VideoSettings {
    /// The chart axes the video shows, in the order it plays them.
    pub axes: Vec<usize>,
    /// The angles and the step.
    pub sweep: TiltSweep,
    /// How many frames the video has; 0 for an empty range.
    pub total_frames: usize,
    /// Frames per second.
    pub fps: u32,
    /// The picture width in pixels.
    pub width: u32,
    /// The picture height in pixels.
    pub height: u32,
    /// The renderer of every frame.
    pub engine: EngineSpec,
    /// The samples per pixel of every frame.
    pub samples_per_pixel: u32,
    /// The bounce cap of every frame.
    pub max_bounces: u32,
    /// The color space of the frames.
    pub color_space: ColorSpace,
}

impl VideoSettings {
    /// Reads the section off the window; `chart_axis` is the chart's selected axis, the video's
    /// own only while no axis chip is chosen.
    ///
    /// # Errors
    ///
    /// The sentence that names the range, for a step field that holds no step.
    pub(super) fn from_model(ui: &MainWindow, chart_axis: i32) -> Result<Self, String> {
        let model = ui.global::<TiltVideoExportModel>();
        let sweep = model_sweep(&model)?;
        let axes = selected_axes(ui, chart_axis);
        let total_frames = tilt::pose_count(
            &axes,
            sweep.start_deg,
            sweep.end_deg,
            sweep.step.degrees(),
        );
        let (width, height) = params::resolve_resolution(
            model.get_resolution_preset(),
            model.get_custom_width(),
            model.get_custom_height(),
        );
        let engine = crate::gui::render::output_defaults::tilt_engine(ui);
        Ok(Self {
            axes,
            sweep,
            total_frames,
            fps: params::resolve_fps(model.get_fps_index()),
            width,
            height,
            engine,
            samples_per_pixel: samples_of(engine, model.get_sample_exponent_raw()),
            max_bounces: params::resolve_displayed_bounces(
                model.get_selected_bounce_index(),
                model.get_custom_bounces(),
            ),
            color_space: crate::gui::color_space_from_index(
                model.get_selected_color_space_index(),
            ),
        })
    }
}

/// The samples per pixel a video renders with: the slider's count, or the anti-aliasing taps of
/// the Ray-Traced renderer.
fn samples_of(engine: EngineSpec, exponent: f32) -> u32 {
    engine.target_samples(samples_per_pixel_from_exponent(exponent))
}

/// The samples-per-pixel count behind the dialog's log2 slider (`2^round(exponent)`).
fn samples_per_pixel_from_exponent(exponent: f32) -> u32 {
    // The slider exponent is small and non-negative: 2^exponent is a positive integer far below
    // `u32::MAX`.
    f32_to_u32(exponent.round().exp2().round())
}

/// The sweep the section holds now: the angles limited, the step as the number that was typed.
/// (The angles are `int` in Slint, and their `SpinBox` bounds keep them in range already.)
///
/// # Errors
///
/// The sentence that names the range, for a step field that holds no step.
pub(super) fn model_sweep(model: &TiltVideoExportModel<'_>) -> Result<TiltSweep, String> {
    Ok(TiltSweep::of(
        f64::from(model.get_start_angle_deg()),
        f64::from(model.get_end_angle_deg()),
        params::step_of_text(&model.get_step_text())?,
    ))
}

/// The video's axes in the order it plays them, from the section's axis chips (`video_axes`,
/// chart-axis indices in the order they were chosen): the chosen ones, or the chart's
/// `fallback_axis` alone when none is chosen.
pub(super) fn selected_axes(ui: &MainWindow, fallback_axis: i32) -> Vec<usize> {
    let axes = axis_order(ui.global::<TiltVideoExportModel>().get_video_axes().iter());
    if axes.is_empty() {
        vec![chart_axis(fallback_axis)]
    } else {
        axes
    }
}

/// The chart's axis as an index into `PROFILE_AZIMUTHS_DEG`, clamped into it.
fn chart_axis(axis: i32) -> usize {
    usize::try_from(axis).map_or(0, |axis| axis.min(PROFILE_AZIMUTHS_DEG.len() - 1))
}

/// The chips' play order from `video_axes`: the valid chart-axis indices, each once (its first
/// place counts), in the order given.
pub(super) fn axis_order(chosen: impl IntoIterator<Item = i32>) -> Vec<usize> {
    let mut order: Vec<usize> = Vec::new();
    for axis in chosen {
        if let Ok(axis) = usize::try_from(axis)
            && axis < PROFILE_AZIMUTHS_DEG.len()
            && !order.contains(&axis)
        {
            order.push(axis);
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use super::super::{NamedScene, build_video_template_context, template};
    use super::*;
    use crate::bridge::{
        export_thread::SceneSnapshot,
        render_thread::{DesignNames, RenderContext},
    };
    use pleochroma::renderer::engine::{RayOptions, RenderEngine};
    use std::sync::Mutex;

    #[test]
    fn the_previewed_name_has_the_samples_the_export_writes() {
        let ray = EngineSpec {
            engine: RenderEngine::RayTraced,
            ray: RayOptions {
                aa_taps: 16,
                fire: true,
            },
        };
        assert_eq!(samples_of(ray, 6.0), 16);
        assert_eq!(samples_of(EngineSpec::default(), 6.0), 64);

        let video = VideoSettings {
            axes: vec![0],
            sweep: TiltSweep::of(-90.0, 90.0, params::TiltStep::DEFAULT),
            total_frames: 181,
            fps: 30,
            width: 1920,
            height: 1080,
            engine: ray,
            samples_per_pixel: samples_of(ray, 6.0),
            max_bounces: 12,
            color_space: ColorSpace::Srgb,
        };
        let scene =
            SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
        let names = DesignNames {
            title: "Stone".into(),
            designer: String::new(),
            shape: "Round".into(),
            ri: "2.42".into(),
        };
        let facts = NamedScene::of_snapshot(&scene);
        let (ctx, extras) = build_video_template_context(&names, &facts, &video, 0.0);
        assert_eq!(template::resolve_folder_name("{spp}", &ctx, &extras), "16");
    }
}
