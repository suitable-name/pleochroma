//! The detail line of a job in the list.
//!
//! Every place that writes a row has the finished job file, so the line is made from it and
//! always describes what is stored.

use super::{
    capture_video::{VideoFacts, video_summary},
    convert,
};
use pleochroma::render_setup::StonePose;
use pleochroma_render_jobs::{
    JobKind, RenderJobFile,
    names::{lighting_name, still_summary},
};

/// The line that says what `job` renders.
#[must_use]
pub(super) fn job_summary(job: &RenderJobFile) -> String {
    let material = &job.scene.material.name;
    match &job.kind {
        JobKind::Still(still) => {
            still_summary(
                material,
                job.scene.width,
                job.scene.height,
                still.samples_per_pixel,
                job.scene.max_bounces,
                still.color_space.label(),
                &lighting_name(
                    job.scene.lighting_preset.title(),
                    job.hdr.as_ref().map(|hdr| hdr.path.as_str()),
                ),
            ) + &convert::adaptive_detail(still.accel.adaptive.as_ref())
                + &convert::path_cache_detail(still.accel.path_cache.as_ref())
                + &convert::stone_pose_detail(StonePose::from_array(job.scene.stone_pose))
        }
        JobKind::TiltVideo(video) => {
            video_summary(&VideoFacts {
                start_deg: video.start_deg,
                end_deg: video.end_deg,
                step_deg: video.step_deg,
                frames: video.total_frames as usize,
                fps: video.fps,
                width: job.scene.width,
                height: job.scene.height,
                samples: video.samples_per_pixel,
                material: material.clone(),
            }) + &convert::adaptive_detail(video.accel.adaptive.as_ref())
                + &convert::path_cache_detail(video.accel.path_cache.as_ref())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::render_jobs::{edit::tests_save::still_job, tests::video_job};
    use pleochroma::{
        color::ColorSpace,
        renderer::{accel::PathCacheSettings, adaptive::AdaptiveSettings},
    };

    /// A still of Sapphire, 1920 by 1080, 1024 samples and 12 bounces.
    fn sapphire_still() -> RenderJobFile {
        let mut job = still_job("line.png");
        job.scene.material.name = "Sapphire".to_owned();
        job.scene.width = 1920;
        job.scene.height = 1080;
        job.scene.max_bounces = 12;
        job.scene.stone_pose = [0.0; 3];
        if let JobKind::Still(still) = &mut job.kind {
            still.samples_per_pixel = 1024;
        }
        job
    }

    #[test]
    fn a_job_has_the_same_line_when_it_is_added_edited_and_updated() {
        let mut still = sapphire_still();
        let plain = format!(
            "Sapphire \u{b7} 1920 \u{d7} 1080 \u{b7} 1024 samples \u{b7} 12 bounces \u{b7} sRGB \u{b7} {}",
            still.scene.lighting_preset.title()
        );
        assert_eq!(job_summary(&still), plain);

        let mut posed = still.clone();
        posed.scene.stone_pose = [90.0, 30.0, 0.0];
        assert_eq!(
            job_summary(&posed),
            format!(
                "{plain} \u{b7} Stone Pose: tilt 90\u{b0}, turn 30\u{b0}, spin 0\u{b0}"
            )
        );

        let dir = tempfile::tempdir().expect("temp dir");
        let mut video = video_job(dir.path(), true);
        video.scene.material.name = "Sapphire".to_owned();
        let sweep = video_summary(&VideoFacts {
            start_deg: -2.0,
            end_deg: 2.0,
            step_deg: 2.0,
            frames: 3,
            fps: 30,
            width: 16,
            height: 16,
            samples: 1,
            material: "Sapphire".to_owned(),
        });
        assert_eq!(job_summary(&video), sweep);

        let adaptive = AdaptiveSettings::provisional(1024);
        let cache = PathCacheSettings::default();
        let added = format!(
            "{}{}",
            convert::adaptive_detail(Some(&adaptive)),
            convert::path_cache_detail(Some(&cache))
        );
        assert!(added.ends_with(" \u{b7} path cache"), "{added}");
        if let JobKind::Still(job) = &mut still.kind {
            job.accel.adaptive = Some(adaptive);
            job.accel.path_cache = Some(cache);
        }
        assert_eq!(job_summary(&still), format!("{plain}{added}"));
        if let JobKind::TiltVideo(job) = &mut video.kind {
            job.accel.adaptive = Some(adaptive);
            job.accel.path_cache = Some(cache);
        }
        assert_eq!(job_summary(&video), format!("{sweep}{added}"));
    }

    #[test]
    fn the_color_space_words_of_a_job_and_the_export_agree() {
        for (space, words) in [
            (ColorSpace::Srgb, "sRGB"),
            (ColorSpace::DisplayP3, "Display P3"),
            (ColorSpace::Rec2020, "Rec.2020"),
        ] {
            assert_eq!(space.label(), words);
            let held = convert::job_color_space(space).expect("a job can hold it");
            assert_eq!(held.label(), words);
        }
    }
}
