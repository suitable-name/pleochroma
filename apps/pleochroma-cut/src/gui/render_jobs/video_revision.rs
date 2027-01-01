//! A frame's revision is derived from the effective frozen inputs. Database snapshots and
//! exported job files carry these same inputs, so relocating either the HDR asset or the
//! destination does not require updating a separate revision field.

use pleochroma::color::metrics::FIGURE_MODEL_VERSION;
use pleochroma_editor::figure_limits::{EXTINCTION_FLAG_PCT, WINDOWING_FLAG_PCT};
use pleochroma_net::messages::{content_hash, hash_hex};
use pleochroma_render_jobs::{
    RenderJobFile, TiltVideoJob,
    job::{OverlayMetric, TILT_CURVES_FIGURE_MODEL},
};

use crate::bridge::export_thread::RenderTaps;

/// The recipe version covers changes to frame rendering, overlays and numbered-frame semantics.
/// 3: the Grading tray and the Contrast view are lit about each frame's camera.
/// 4: the legend of a diagnostic video states where a light path stops; frames beside a
/// legend of another wording are drawn again.
/// 5: frames carry their color profile, and their texts are in the frame's own color space.
/// 6: the angle carries its unit, and the legend names the axis by its angle.
const FRAME_RECIPE_VERSION: u32 = 6;

// Recipe 6 records cutoffs for the overlays that use them. The original recipe 6
// tuple still identifies frames that only draw other overlays or have no overlay.
const FIRST_FLAGGED_OVERLAY_RECIPE: u32 = 6;

pub(super) fn frame_revision(
    job: &RenderJobFile,
    video: &TiltVideoJob,
    taps: &RenderTaps,
) -> serde_json::Result<String> {
    revision_of_recipe(FRAME_RECIPE_VERSION, job, video, taps)
}

/// [`frame_revision`] as the recipe `recipe` derives it.
pub(super) fn revision_of_recipe(
    recipe: u32,
    job: &RenderJobFile,
    video: &TiltVideoJob,
    taps: &RenderTaps,
) -> serde_json::Result<String> {
    revision_with_cutoffs(
        recipe,
        job,
        video,
        taps,
        (WINDOWING_FLAG_PCT, EXTINCTION_FLAG_PCT),
    )
}

fn revision_with_cutoffs(
    recipe: u32,
    job: &RenderJobFile,
    video: &TiltVideoJob,
    taps: &RenderTaps,
    (windowing, extinction): (f32, f32),
) -> serde_json::Result<String> {
    let source = (
        &job.engine,
        &job.scene,
        job.scene_backdrop_model,
        job.hdr.as_ref().map(|hdr| hdr.sha256_hex.as_str()),
        &job.zoning,
        &job.optical_diagnostics,
    );
    // Without an overlay nothing reads the curves, so they are no input of the frames.
    let shown = video.overlay.count() > 0;
    let curves_model = if shown {
        video.curves_model
    } else {
        TILT_CURVES_FIGURE_MODEL
    };
    let sweep = (
        video.axis_index,
        &video.more_axes,
        video.start_deg,
        video.end_deg,
        video.step_deg,
        video.total_frames,
        video.samples_per_pixel,
        &video.color_space,
        &video.overlay,
        video.curves.as_ref().filter(|_| shown),
        shown.then_some(&video.more_curves),
        curves_model,
    );
    let path_cache = taps.path_cache.map(|mut cache| {
        cache.persist = false;
        cache
    });
    let sampling = (
        taps.sample_offset,
        taps.adaptive,
        taps.gpu_convergence,
        path_cache,
        taps.cache_memory_cap_bytes,
        cfg!(feature = "adaptive-sampling"),
    );
    let renderer = (env!("CARGO_PKG_VERSION"), recipe, FIGURE_MODEL_VERSION);
    let active_cutoffs: Vec<_> = [
        (OverlayMetric::Windowing, windowing),
        (OverlayMetric::Extinction, extinction),
    ]
    .into_iter()
    .filter_map(|(metric, cutoff)| video.overlay.contains(metric).then_some((metric.key(), cutoff)))
    .collect();
    let bytes = if recipe >= FIRST_FLAGGED_OVERLAY_RECIPE && !active_cutoffs.is_empty() {
        serde_json::to_vec(&(renderer, source, sweep, sampling, active_cutoffs))?
    } else {
        serde_json::to_vec(&(renderer, source, sweep, sampling))?
    };
    let estimator = if job.engine.is_ray() {
        "ray"
    } else {
        job.scene.estimator.cli_word()
    };
    Ok(format!("{estimator}:{}", hash_hex(&content_hash(&bytes))))
}

/// Captures the bytes of the frame recipe before the overlay cutoffs entered the key.
#[cfg(test)]
pub(super) fn previous_frame_revision(
    recipe: u32,
    job: &RenderJobFile,
    video: &TiltVideoJob,
    taps: &RenderTaps,
) -> serde_json::Result<String> {
    let source = (
        &job.engine,
        &job.scene,
        job.scene_backdrop_model,
        job.hdr.as_ref().map(|hdr| hdr.sha256_hex.as_str()),
        &job.zoning,
        &job.optical_diagnostics,
    );
    // Without an overlay nothing reads the curves, so they are no input of the frames.
    let shown = video.overlay.count() > 0;
    let curves_model = if shown {
        video.curves_model
    } else {
        TILT_CURVES_FIGURE_MODEL
    };
    let sweep = (
        video.axis_index,
        &video.more_axes,
        video.start_deg,
        video.end_deg,
        video.step_deg,
        video.total_frames,
        video.samples_per_pixel,
        &video.color_space,
        &video.overlay,
        video.curves.as_ref().filter(|_| shown),
        shown.then_some(&video.more_curves),
        curves_model,
    );
    let path_cache = taps.path_cache.map(|mut cache| {
        cache.persist = false;
        cache
    });
    let sampling = (
        taps.sample_offset,
        taps.adaptive,
        taps.gpu_convergence,
        path_cache,
        taps.cache_memory_cap_bytes,
        cfg!(feature = "adaptive-sampling"),
    );
    let renderer = (env!("CARGO_PKG_VERSION"), recipe, FIGURE_MODEL_VERSION);
    let bytes = serde_json::to_vec(&(renderer, source, sweep, sampling))?;
    let estimator = if job.engine.is_ray() {
        "ray"
    } else {
        job.scene.estimator.cli_word()
    };
    Ok(format!("{estimator}:{}", hash_hex(&content_hash(&bytes))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_render_jobs::job::{
        DesignInfo, JobColorSpace, JobCompute, JobKind, MetricCurvesData, OverlaySelection,
    };

    fn job() -> RenderJobFile {
        let ctx = std::sync::Mutex::new(crate::bridge::render_thread::RenderContext::default());
        let scene = crate::bridge::export_thread::SceneSnapshot::capture(&ctx)
            .expect("the default material resolves");
        RenderJobFile {
            engine: pleochroma::renderer::engine::EngineSpec::default(),
            format: 1,
            token: "9f2c4a7d1e0b48c3a65d2f71c8e4b903".to_owned(),
            label: "revision".to_owned(),
            created_at: 0,
            design: DesignInfo::default(),
            scene: crate::gui::render_jobs::convert::scene_from_snapshot(&scene, 16, 16),
            scene_backdrop_model: pleochroma_render_jobs::job::BACKDROP_MODEL_TRAY,
            hdr: None,
            compute: JobCompute {
                target: pleochroma_render_jobs::ComputeChoice::Local,
                transfer: pleochroma_render_jobs::TransferChoice::FullData,
                contribute_local: false,
            },
            output: "frames".to_owned(),
            kind: JobKind::TiltVideo(TiltVideoJob {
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
                keep_frames: true,
                video_name: "clip".to_owned(),
                accel: pleochroma::renderer::accel::RenderAccel::default(),
                keep_path_cache: false,
            }),
            optical_diagnostics: None,
            zoning: None,
        }
    }

    /// A change to a job, with its name.
    type Change = (&'static str, fn(&mut RenderJobFile));

    fn revision(job: &RenderJobFile) -> String {
        let video = job.video().expect("a video");
        frame_revision(job, video, &RenderTaps::default()).expect("a revision")
    }

    #[test]
    fn a_stopped_wide_video_starts_a_new_set_of_frames() {
        let job = job();
        let video = job.video().expect("a video");
        let of = |recipe| {
            revision_of_recipe(recipe, &job, video, &RenderTaps::default()).expect("a revision")
        };
        assert_ne!(revision(&job), of(4));
        assert_ne!(revision(&job), of(5));
        assert_eq!(revision(&job), of(6));
    }

    #[test]
    fn revisions_depend_only_on_the_cutoffs_for_selected_overlays() {
        use OverlayMetric::{Angle, Brilliance, Extinction, TiltBrilliance, Windowing};

        let overlays: [&[OverlayMetric]; 5] = [
            &[],
            &[Brilliance, TiltBrilliance, Angle],
            &[Windowing],
            &[Extinction],
            &[Windowing, Extinction],
        ];
        for metrics in overlays {
            let mut job = job();
            let JobKind::TiltVideo(video) = &mut job.kind else {
                panic!("a video");
            };
            for &metric in metrics {
                video.overlay = video.overlay.with(metric, true);
            }
            let video = job.video().expect("a video");
            let taps = RenderTaps::default();
            let current = frame_revision(&job, video, &taps).expect("a revision");
            let previous = previous_frame_revision(6, &job, video, &taps).expect("old recipe 6");
            let windowing = metrics.contains(&Windowing);
            let extinction = metrics.contains(&Extinction);
            assert_eq!(current != previous, windowing || extinction, "{metrics:?}");
            assert_eq!(
                revision_of_recipe(5, &job, video, &taps).expect("recipe 5"),
                previous_frame_revision(5, &job, video, &taps).expect("old recipe 5"),
                "{metrics:?}",
            );
            let keyed = |cutoffs| {
                revision_with_cutoffs(6, &job, video, &taps, cutoffs).expect("cutoff revision")
            };
            assert_eq!(current, keyed((10.0, 9.0)), "{metrics:?}");
            assert_eq!(current != keyed((11.0, 9.0)), windowing, "{metrics:?}");
            assert_eq!(current != keyed((10.0, 12.0)), extinction, "{metrics:?}");
        }
    }

    /// The scene of the job decides which frames of a folder are kept; its label does not.
    #[test]
    fn another_light_or_camera_is_another_revision_of_the_frames() {
        let plain = revision(&job());
        let changes: [Change; 3] = [
            ("light", |job| job.scene.light_yaw += 0.4),
            ("exposure", |job| job.scene.exposure *= 1.5),
            ("camera", |job| job.scene.pitch += 0.1),
        ];
        for (name, change) in changes {
            let mut altered = job();
            change(&mut altered);
            assert_ne!(revision(&altered), plain, "{name}");
        }
        let mut renamed = job();
        "other".clone_into(&mut renamed.label);
        assert_eq!(revision(&renamed), plain);
    }

    /// The model of the curves is an input of the frames exactly when an overlay draws
    /// them. Fails when a stale stamp keeps the revision of an overlay, or curves nothing
    /// draws change it.
    #[test]
    fn curves_count_only_under_an_overlay() {
        let mut job = job();
        let plain = revision(&job);
        let flat = vec![0.5_f32; 181];
        let curves = vec![MetricCurvesData {
            brilliance: flat.clone(),
            windowing: flat.clone(),
            extinction: flat,
        }];
        let JobKind::TiltVideo(video) = &mut job.kind else {
            panic!("a video");
        };
        video.set_curves(curves, 1);
        assert_eq!(revision(&job), plain, "nothing draws these curves");
        let JobKind::TiltVideo(video) = &mut job.kind else {
            panic!("a video");
        };
        video.overlay = OverlaySelection::default().with(OverlayMetric::Brilliance, true);
        let old_model = revision(&job);
        assert_ne!(old_model, plain);
        let JobKind::TiltVideo(video) = &mut job.kind else {
            panic!("a video");
        };
        video.curves_model = TILT_CURVES_FIGURE_MODEL;
        assert_ne!(revision(&job), old_model);
    }
}
