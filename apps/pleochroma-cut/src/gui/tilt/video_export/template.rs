//! Resolves the video export's folder-name template into a sanitised folder name.
//!
//! The template uses `{design}`, `{material}`, `{axis}`, `{fps}` and so on. The video-only
//! variables are handled by `substitute_video_only`.
//!
//! Still export's `filename_template::resolve_export_name` appends `.png` to a picture
//! filename. A video needs a folder name (the
//! parent of the numbered frames and the muxed video). This module reuses the public
//! `filename_template::render` and `TemplateContext` for the variables both share,
//! substitutes the video-only variables first, and makes the folder name safe with the
//! shared stem rule.

use crate::bridge::export_thread::filename_template::{self, NameClock, TemplateContext};
use pleochroma_formats::native::design::{MAX_FILE_STEM_CHARS, portable_file_stem};
use pleochroma_render_jobs::job::TiltVideoJob;

/// The default folder-name template for a tilt video export.
///
/// The Slint default (`TiltVideoExportModel.filename_template`) and the settings default
/// (`DEFAULT_TILT_VIDEO_FILENAME_TEMPLATE`) repeat this string, because a Slint property
/// default cannot reference a Rust constant. Keep all three equal.
pub const DEFAULT_VIDEO_TEMPLATE: &str =
    "tilt_video_{design}_{material}_axis{axis}_{width}x{height}_{timestamp}";

/// Video-only template variables, which `filename_template::render` does not know. They
/// are substituted first, and the result goes to `render` for the shared variables.
#[derive(Debug, Clone)]
pub struct VideoTemplateExtras {
    /// `{axis}`: the axes' label, as `axes_label` builds it (e.g. `"45"` or `"0+90"`).
    pub axis_label: String,
    pub fps: u32,
    pub step_deg: f64,
    pub start_deg: f64,
    pub end_deg: f64,
    pub total_frames: usize,
}

impl VideoTemplateExtras {
    /// The template values captured with a queued video.
    pub(crate) fn from_job(video: &TiltVideoJob) -> Self {
        let axes: Vec<usize> = video.axes_iter().map(|axis| axis as usize).collect();
        Self {
            axis_label: super::axes_label(&axes),
            fps: video.fps,
            step_deg: video.step_deg,
            start_deg: video.start_deg,
            end_deg: video.end_deg,
            total_frames: video.total_frames as usize,
        }
    }
}

/// A step as a folder name shows it: to a millionth of a degree, without trailing zeros, with
/// one decimal at least.
fn step_in_a_name(step_deg: f64) -> String {
    let text = ((step_deg * 1e6).round() / 1e6).to_string();
    if text.contains('.') {
        text
    } else {
        format!("{text}.0")
    }
}

fn substitute_video_only(template: &str, extras: &VideoTemplateExtras) -> String {
    template
        .replace("{axis}", &extras.axis_label)
        .replace("{fps}", &extras.fps.to_string())
        .replace("{step}", &step_in_a_name(extras.step_deg))
        .replace("{start}", &format!("{:.1}", extras.start_deg))
        .replace("{end}", &format!("{:.1}", extras.end_deg))
        .replace("{frames}", &extras.total_frames.to_string())
}

/// Renders and sanitises `template` against `ctx` and `extras`, without checking for
/// existing folders.
///
/// The export claims a unique folder when it starts. The dialog's live "Resolves to"
/// preview shows only the candidate name.
#[must_use]
pub fn resolve_folder_name(
    template: &str,
    ctx: &TemplateContext,
    extras: &VideoTemplateExtras,
) -> String {
    let pre_substituted = substitute_video_only(template, extras);
    let rendered = filename_template::render(&pre_substituted, ctx, NameClock::now());
    let name = portable_file_stem(&rendered, MAX_FILE_STEM_CHARS);
    if name.is_empty() {
        "tilt_video".to_string()
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_time::{self, WallClock};
    use pleochroma::renderer::accel::RenderAccel;
    use pleochroma_render_jobs::{
        JobColorSpace,
        job::{OverlaySelection, TILT_CURVES_FIGURE_MODEL},
    };

    fn sample_ctx() -> TemplateContext {
        TemplateContext {
            design: "Round Brilliant".to_string(),
            designer: String::new(),
            shape: "Round".to_string(),
            material: "Diamond".to_string(),
            ri: "2.42".to_string(),
            width: 512,
            height: 512,
            spp: 64,
            bounces: 12,
            colorspace: "sRGB".to_string(),
            preset: String::new(),
            lighting: "Gem Studio Ring Lights".to_string(),
            yaw_deg: 0.0,
            pitch_deg: 90.0,
            distance: 2.4,
            exposure: 1.0,
        }
    }

    fn sample_extras() -> VideoTemplateExtras {
        VideoTemplateExtras {
            axis_label: "45".to_string(),
            fps: 30,
            step_deg: 1.0,
            start_deg: -90.0,
            end_deg: 90.0,
            total_frames: 181,
        }
    }

    #[test]
    fn resolve_folder_name_substitutes_both_shared_and_video_only_variables() {
        let name = resolve_folder_name(
            "{design}_{material}_axis{axis}_{width}x{height}_{fps}fps",
            &sample_ctx(),
            &sample_extras(),
        );
        assert_eq!(name, "Round Brilliant_Diamond_axis45_512x512_30fps");
    }

    #[test]
    fn a_folder_name_shows_the_step_that_was_typed() {
        for (step_deg, shown) in [
            (0.125, "0.125"),
            (0.12, "0.12"),
            (0.1, "0.1"),
            (f64::from(0.1_f32), "0.1"),
            (1.0, "1.0"),
            (5.0, "5.0"),
            (0.01, "0.01"),
            (3.333_333, "3.333333"),
        ] {
            let extras = VideoTemplateExtras {
                step_deg,
                ..sample_extras()
            };
            assert_eq!(substitute_video_only("{step}", &extras), shown, "{step_deg}");
        }
        let extras = VideoTemplateExtras {
            step_deg: 0.125,
            ..sample_extras()
        };
        assert_eq!(
            resolve_folder_name("clip_{step}", &sample_ctx(), &extras),
            "clip_0.125"
        );
    }

    #[test]
    fn a_stored_job_is_named_by_its_own_step() {
        let mut video = TiltVideoJob {
            axis_index: 0,
            more_axes: Vec::new(),
            start_deg: -2.0,
            end_deg: 2.0,
            step_deg: 2.0,
            total_frames: 3,
            fps: 30,
            samples_per_pixel: 1,
            color_space: JobColorSpace::Srgb,
            overlay: OverlaySelection::default(),
            curves: None,
            more_curves: Vec::new(),
            curves_model: TILT_CURVES_FIGURE_MODEL,
            keep_frames: false,
            video_name: "clip".to_string(),
            accel: RenderAccel::default(),
            keep_path_cache: false,
        };
        for (step_deg, shown) in [(10.0, "10.0"), (0.100_000_001_490_116_12, "0.1")] {
            video.step_deg = step_deg;
            let extras = VideoTemplateExtras::from_job(&video);
            assert_eq!(
                resolve_folder_name("{step}", &sample_ctx(), &extras),
                shown,
                "{step_deg}"
            );
        }
    }

    #[test]
    fn resolve_folder_name_strips_forbidden_characters() {
        let mut ctx = sample_ctx();
        ctx.design = "A/B:C".to_string();
        let name = resolve_folder_name("{design}", &ctx, &sample_extras());
        assert_eq!(name, "A_B_C");
    }

    #[test]
    fn resolve_folder_name_never_returns_empty() {
        let mut ctx = sample_ctx();
        ctx.design.clear();
        let name = resolve_folder_name("", &ctx, &sample_extras());
        assert_eq!(name, "tilt_video");
    }

    /// DT10-3: fails when a video folder is named after a Windows device or a long title is
    /// not cut to 120 characters.
    #[test]
    fn resolve_folder_name_uses_the_shared_stem_rule() {
        let mut ctx = sample_ctx();
        ctx.design = "CON".to_string();
        let name = resolve_folder_name("{design}", &ctx, &sample_extras());
        assert_eq!(name, "_CON");
        ctx.design = "x".repeat(300);
        let long = resolve_folder_name("{design}", &ctx, &sample_extras());
        assert_eq!(long, "x".repeat(120));
    }

    #[test]
    fn resolve_folder_name_leaves_an_unrecognised_placeholder_literal() {
        let name = resolve_folder_name("{nonsense}", &sample_ctx(), &sample_extras());
        assert_eq!(name, "{nonsense}");
    }

    #[test]
    fn a_folder_name_follows_the_clock_of_the_computer() {
        for offset in [43_200, -43_200] {
            let name = local_time::with_test_offset(offset, || {
                resolve_folder_name(
                    "{timestamp}_{date}_{time}",
                    &sample_ctx(),
                    &sample_extras(),
                )
            });
            let seconds: i64 = name
                .split('_')
                .next()
                .and_then(|first| first.parse().ok())
                .expect("the count leads the name");
            let (year, month, day, hour, minute, second) =
                WallClock::with_offset(seconds, offset).civil();
            assert_eq!(
                name,
                format!(
                    "{seconds}_{year:04}-{month:02}-{day:02}_{hour:02}-{minute:02}-{second:02}"
                )
            );
        }
    }

    #[test]
    fn unique_folder_path_appends_a_counter_on_collision() {
        let dir =
            std::env::temp_dir().join(format!("tilt_video_template_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir(dir.join("clip")).unwrap();

        let resolved =
            super::super::ownership::VideoFolder::acquire_unique(&dir.join("clip"), "direct", &[])
                .unwrap();
        assert_eq!(resolved.root(), dir.join("clip (2)"));
        assert!(dir.join("clip").is_dir());
        drop(resolved);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
