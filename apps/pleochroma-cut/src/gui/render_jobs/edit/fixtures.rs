//! The jobs and seeds the tests of the job editor share.
//!
//! A test sets the few fields it cares about on the result.

use super::seed::Seed;
use crate::{
    bridge::{
        export_thread::{ExportParams, RemoteSelection, SceneSnapshot},
        render_thread::RenderContext,
    },
    gui::render_jobs::convert::{self, StillJobInputs},
};
use pleochroma::{
    color::ColorSpace,
    renderer::{
        accel::RenderAccel,
        engine::{EngineSpec, RayOptions, RenderEngine},
    },
};
use pleochroma_render_jobs::{
    JobColorSpace, JobKind, RenderJobFile,
    job::{
        DesignInfo, MetricCurvesData, OverlayMetric, OverlaySelection, TILT_CURVES_FIGURE_MODEL,
        TiltVideoJob, format_for,
    },
    state::JobState,
    tilt,
};
use pleochroma_vault::db::sqlite::ExpectedRow;
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

/// The folder the fixtures of a copy write to: an absolute directory that is valid on the
/// operating system the tests run on. It is never created on disk.
pub(super) fn renders() -> PathBuf {
    if cfg!(windows) {
        PathBuf::from("D:/Renders")
    } else {
        PathBuf::from("/srv/renders")
    }
}

/// A path inside [`renders`], as the text a job stores.
pub(super) fn in_renders(name: &str) -> String {
    renders().join(name).to_string_lossy().into_owned()
}

/// A still of the stone `ctx` shows, Ray-Traced or Path-Traced, 16 by 16 pixels.
fn build(ctx: RenderContext, ray: bool, label: &str, output: &str, at: i64) -> RenderJobFile {
    let engine = if ray {
        EngineSpec {
            engine: RenderEngine::RayTraced,
            ray: RayOptions {
                aa_taps: 8,
                fire: true,
            },
        }
    } else {
        EngineSpec::default()
    };
    let mut scene = SceneSnapshot::capture_finished_for_engine(&Mutex::new(ctx), None, engine)
        .expect("the material resolves");
    scene.max_bounces = 4;
    let remote = RemoteSelection::local_only();
    convert::build_still_job(
        &StillJobInputs {
            scene: &scene,
            params: ExportParams {
                engine,
                width: 16,
                height: 16,
                samples_per_pixel: if ray { 8 } else { 2 },
                max_bounces: 4,
            },
            color_space: ColorSpace::Srgb,
            remote: &remote,
            output: Path::new(output),
            label: label.to_string(),
            design: DesignInfo::default(),
            preset_label: String::new(),
            adaptive: None,
            path_cache: None,
        },
        at,
    )
    .expect("the still job builds")
}

/// A still of the default stone: 2 samples, "Test", "out/a.png".
pub(super) fn still() -> RenderJobFile {
    build(RenderContext::default(), false, "Test", "out/a.png", 0)
}

/// A queued still of the stone `ctx` shows, "RB 57".
pub(super) fn still_of(ctx: RenderContext, ray: bool) -> RenderJobFile {
    build(ctx, ray, "RB 57", "job-test.png", 1_791_302_580)
}

/// The sweep of a tilt video fixture.
pub(super) struct Sweep {
    /// The axes in play order.
    pub axes: Vec<u32>,
    /// The first angle.
    pub start: f64,
    /// The last angle.
    pub end: f64,
    /// The step between frames.
    pub step: f64,
}

impl Default for Sweep {
    fn default() -> Self {
        Self {
            axes: vec![0],
            start: -2.0,
            end: 2.0,
            step: 2.0,
        }
    }
}

/// [`still`] as a tilt video of `sweep`, writing to "frames/clip".
pub(super) fn video(sweep: Sweep) -> RenderJobFile {
    let Sweep {
        axes,
        start,
        end,
        step,
    } = sweep;
    let (first, rest) = axes.split_first().expect("at least one axis");
    let total_frames =
        u32::try_from(tilt::pose_count(&axes, start, end, step)).expect("the sweep counts");
    let mut job = still();
    job.output = "frames/clip".to_string();
    job.kind = JobKind::TiltVideo(TiltVideoJob {
        axis_index: *first,
        more_axes: rest.to_vec(),
        start_deg: start,
        end_deg: end,
        step_deg: step,
        total_frames,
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
    });
    job.format = format_for(&job);
    job
}

/// The video `job` with Brilliance on and flat curves of `model` for each axis.
pub(super) fn with_overlay(mut job: RenderJobFile, model: u32) -> RenderJobFile {
    if let JobKind::TiltVideo(video) = &mut job.kind {
        let flat = MetricCurvesData {
            brilliance: vec![0.5; 181],
            windowing: vec![0.25; 181],
            extinction: vec![0.125; 181],
        };
        video.overlay = OverlaySelection::default().with(OverlayMetric::Brilliance, true);
        let axes = video.axes_iter().count();
        video.set_curves(vec![flat; axes], model);
    }
    job.format = format_for(&job);
    job
}

/// The dialog's seed of `job` as row 1 in `state`, with its own material in the list.
pub(super) fn seed_of(job: RenderJobFile, state: JobState) -> Seed {
    let name = job.scene.material.name.clone();
    let expected = ExpectedRow {
        state: convert::vault_state(state),
        frames_done: 0,
        revision: 0,
    };
    Seed::new(1, expected, state, job, vec![name])
}

#[cfg(test)]
mod tests {
    use super::{Sweep, seed_of, still, video, with_overlay};
    use crate::gui::render_jobs::edit::seed::controls_of;
    use pleochroma::color::metrics::FIGURE_MODEL_VERSION;
    use pleochroma_render_jobs::{state::JobState, tilt};

    #[test]
    fn the_fixtures_are_jobs_the_program_takes() {
        assert_eq!(still().validate(), Ok(()));

        let plain = video(Sweep::default());
        assert_eq!(plain.validate(), Ok(()));
        assert_eq!(plain.frames_total(), 3);

        let two = video(Sweep {
            axes: vec![2, 0],
            start: 0.0,
            end: 2.0,
            step: 2.0,
        });
        assert_eq!(two.validate(), Ok(()));
        let poses = tilt::pose_count(&[2, 0], 0.0, 2.0, 2.0);
        assert_eq!(u32::try_from(poses).ok(), Some(two.frames_total()));

        let current = with_overlay(video(Sweep::default()), FIGURE_MODEL_VERSION);
        assert_eq!(current.validate(), Ok(()));
        let stale = with_overlay(video(Sweep::default()), 1);
        assert_eq!(stale.validate_stored(), Ok(()));
        assert!(stale.validate().is_err());

        let seed = seed_of(still(), JobState::Done);
        assert_eq!(seed.state, JobState::Done);
        assert_eq!(seed.controls, controls_of(&seed.job, &seed.materials));
    }
}
