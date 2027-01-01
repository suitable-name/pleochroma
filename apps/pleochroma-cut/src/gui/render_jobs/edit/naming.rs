//! Names for edited and copied jobs: reserving an output, renaming from the template, and the automatic label.

use super::save::deps;
use crate::{
    bridge::export_thread::filename_template::{TemplateContext, resolve_export_name},
    gui::{
        render_jobs::capture_video::video_label,
        tilt::video_export::template::{
            DEFAULT_VIDEO_TEMPLATE, VideoTemplateExtras, resolve_folder_name,
        },
    },
    settings::model::AppSettings,
};
use pleochroma_vault::db::sqlite::Database;
use pleochroma::color::metrics::PROFILE_AZIMUTHS_DEG;
use pleochroma_render_jobs::{
    JobKind, RenderJobFile,
    names::{lighting_name, still_label},
    paths::{reserve_unique_file, reserve_unique_folder},
};
use std::path::{Path, PathBuf};

/// Whether a job's output is a picture file or a frame folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui) enum JobKindTag {
    /// One still picture: the output is a PNG file.
    Still,
    /// A tilt video: the output is a frame folder.
    TiltVideo,
}

impl JobKindTag {
    /// The kind of `job`.
    #[must_use]
    pub(in crate::gui) const fn of(job: &RenderJobFile) -> Self {
        match job.kind {
            JobKind::Still(_) => Self::Still,
            JobKind::TiltVideo(_) => Self::TiltVideo,
        }
    }
}

/// `wanted`, or the first free variant of it, against `taken` and `exists`.
pub(in crate::gui::render_jobs) fn reserve_in(
    wanted: &Path,
    kind: JobKindTag,
    taken: &[PathBuf],
    exists: &dyn Fn(&Path) -> bool,
) -> PathBuf {
    match kind {
        JobKindTag::Still => reserve_unique_file(wanted, taken, exists),
        JobKindTag::TiltVideo => reserve_unique_folder(wanted, taken, exists),
    }
}

/// The outputs of every job in the queue, except `own` when given.
///
/// # Errors
///
/// The sentence that the queue cannot be read.
pub(super) fn queued_outputs(db: &Database, own: Option<&Path>) -> Result<Vec<PathBuf>, String> {
    let paths = db
        .render_job_output_paths()
        .map_err(|error| format!("The render job list could not be read: {error}"))?;
    Ok(paths
        .into_iter()
        .map(PathBuf::from)
        .filter(|path| own.is_none_or(|own| path.as_path() != own))
        .collect())
}

/// "Rename from Template": the file name from the current template and the job's own context.
///
/// A still takes the export file name template and ends in `.png`. A video takes the tilt
/// video's template, without an extension.
///
/// # Errors
///
/// A sentence when the settings are not available.
pub(in crate::gui) fn name_from_template(job: &RenderJobFile) -> Result<String, String> {
    let deps = deps().ok_or_else(|| "The settings are not available.".to_string())?;
    Ok(NameTemplates::of(&deps.settings_store.snapshot().settings).name_of(job))
}

/// The name templates of the settings, as a value a worker can hold.
#[derive(Debug, Clone)]
pub(in crate::gui) struct NameTemplates {
    /// The template of a picture's file name.
    pub(in crate::gui) still: String,
    /// The template of a video's name; empty for the default one.
    pub(in crate::gui) video: String,
}

impl NameTemplates {
    /// The templates of `settings`.
    #[must_use]
    pub(in crate::gui) fn of(settings: &AppSettings) -> Self {
        Self {
            still: settings.export_filename_template.clone(),
            video: settings.output.tilt_video.filename_template.clone(),
        }
    }

    /// The name of `job` from its template.
    #[must_use]
    pub(in crate::gui) fn name_of(&self, job: &RenderJobFile) -> String {
        resolve_job_name(job, &self.still, &self.video)
    }
}

pub(in crate::gui::render_jobs) fn resolve_job_name(
    job: &RenderJobFile,
    still_template: &str,
    video_template: &str,
) -> String {
    let (samples, color_space, preset) = match &job.kind {
        JobKind::Still(still) => (
            still.samples_per_pixel,
            still.color_space,
            still.preset_label.clone(),
        ),
        JobKind::TiltVideo(video) => (video.samples_per_pixel, video.color_space, String::new()),
    };
    let context = TemplateContext {
        design: job.design.title.clone(),
        designer: job.design.designer.clone(),
        shape: job.design.shape.clone(),
        material: job.scene.material.name.clone(),
        ri: job.design.ri.clone(),
        width: job.scene.width,
        height: job.scene.height,
        spp: samples,
        bounces: job.scene.max_bounces,
        colorspace: color_space.label().to_string(),
        preset,
        lighting: lighting_name(
            job.scene.lighting_preset.label(),
            job.hdr.as_ref().map(|hdr| hdr.path.as_str()),
        ),
        yaw_deg: job.scene.yaw.to_degrees(),
        pitch_deg: job.scene.pitch.to_degrees(),
        distance: job.scene.distance,
        exposure: job.scene.exposure,
    };
    match &job.kind {
        JobKind::Still(_) => resolve_export_name(still_template, &context),
        JobKind::TiltVideo(video) => {
            let template = if video_template.is_empty() {
                DEFAULT_VIDEO_TEMPLATE
            } else {
                video_template
            };
            resolve_folder_name(template, &context, &VideoTemplateExtras::from_job(video))
        }
    }
}

/// The automatic label of a job (for the label rule of the edit dialog).
#[must_use]
pub(in crate::gui) fn automatic_label(job: &RenderJobFile) -> String {
    match &job.kind {
        JobKind::Still(still) => still_label(
            &job.design.title,
            &still.preset_label,
            job.scene.width,
            job.scene.height,
        ),
        JobKind::TiltVideo(video) => {
            let angles: Vec<f32> = video
                .axes_iter()
                .map(|axis| {
                    PROFILE_AZIMUTHS_DEG
                        .get(axis as usize)
                        .copied()
                        .unwrap_or(0.0)
                })
                .collect();
            video_label(&job.design.title, &angles)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{tests_material::still_job, tests_save::video_job},
        *,
    };

    #[test]
    fn the_two_templates_name_a_picture_and_a_video() {
        let mut settings = AppSettings {
            export_filename_template: "{material}".into(),
            ..AppSettings::default()
        };
        settings.output.tilt_video.filename_template = "v_{fps}".into();
        let names = NameTemplates::of(&settings);
        let still = still_job("Quartz", false);
        let video = video_job("clip");

        assert_eq!(names.name_of(&still), "Quartz.png");
        assert_eq!(names.name_of(&video), "v_30");

        settings.output.tilt_video.filename_template.clear();
        assert_eq!(
            NameTemplates::of(&settings).name_of(&video),
            resolve_job_name(&video, "", DEFAULT_VIDEO_TEMPLATE)
        );

        // A thread of its own has no edit handles.
        let without_handles = std::thread::scope(|scope| {
            scope
                .spawn(|| name_from_template(&still))
                .join()
                .expect("the thread ends")
        });
        assert_eq!(
            without_handles,
            Err("The settings are not available.".to_string())
        );
    }
}
