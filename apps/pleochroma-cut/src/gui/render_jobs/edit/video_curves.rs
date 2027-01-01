//! Measures a tilt video's metric curves from the job file alone, off the UI thread.
//!
//! The curves come from the job's own planes, tools, frosting and material, never from the stone
//! on screen. They run through the same sweep as the Tilt Performance chart
//! (`tilt_profile::sweep_all_axes_while`), under the same fixed tilt standard, so a measured curve
//! equals the chart's for the same stone whatever lighting the job renders with.

use crate::{
    MainWindow,
    gui::{
        background::{Lost, run_in_background},
        render_jobs::convert,
        tilt::tilt_profile::{AxisCurveRows, split_axes},
    },
};
use pleochroma::{
    color::metrics::{
        FIGURE_MODEL_VERSION, FinishedStone, PROFILE_AZIMUTHS_DEG, SweepProgress,
        evaluate_all_axes_profiles_stepped_finished_threaded,
        evaluate_selected_axes_profiles_stepped_finished_threaded,
    },
    geometry::tool::StoneGeometry,
};
use pleochroma_render_jobs::{
    JobKind, RenderJobFile,
    job::{CURVE_POINTS, MetricCurvesData},
};
use std::{
    borrow::Cow,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Why curves were not measured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gui) enum Unmeasured {
    /// The caller stopped the sweep.
    Stopped,
    /// The job cannot be measured; the sentence says why.
    Failed(String),
}

/// How the sentence of a measurement that never started begins.
pub(super) const UNMEASURED: &str = "The curves could not be measured";

/// Picks the curves of one axis out of the three row sets of `split_axes`.
///
/// The sweep's tuple is `(brilliance, extinction, windowing)`; `MetricCurvesData` names its
/// fields `{brilliance, windowing, extinction}`, so each row is taken by name.
fn curves_of_axis(
    brilliance: &AxisCurveRows,
    extinction: &AxisCurveRows,
    windowing: &AxisCurveRows,
    axis: usize,
) -> MetricCurvesData {
    MetricCurvesData {
        brilliance: brilliance[axis].to_vec(),
        windowing: windowing[axis].to_vec(),
        extinction: extinction[axis].to_vec(),
    }
}

/// Placeholder curves of the right shape, so an edit that needs curves applies before they exist.
pub(super) fn placeholder_curves(axes: usize) -> Vec<MetricCurvesData> {
    vec![
        MetricCurvesData {
            brilliance: vec![0.0; CURVE_POINTS],
            windowing: vec![0.0; CURVE_POINTS],
            extinction: vec![0.0; CURVE_POINTS],
        };
        axes
    ]
}

/// Whether the curves measured for `old` are those of `new`: the same stone, finishes, material
/// and axes. The light, the camera, the size and the renderer are no inputs.
///
/// These are the values the measurement below reads from a job.
pub(in crate::gui) fn same_curves(old: &RenderJobFile, new: &RenderJobFile) -> bool {
    let (before, after) = (&old.scene, &new.scene);
    before.planes == after.planes
        && before.tools == after.tools
        && before.frosted_planes == after.frosted_planes
        && before.girdle_frosted == after.girdle_frosted
        && before.material == after.material
        && old.zoning == new.zoning
        && match (old.video(), new.video()) {
            (Some(one), Some(other)) => one.axes_iter().eq(other.axes_iter()),
            (None, None) => true,
            _ => false,
        }
}

/// Measures the three curves of every axis in `axes` for the stone and material frozen in `job`.
///
/// The worker uses the same four-axis sweep as the chart, about 29.5 s on the 16-thread
/// Linux reference run. The result has one entry per requested axis in the order of `axes`,
/// with one value per degree from -90 to 90. An axis number of 4 or more returns an error.
#[cfg(test)]
pub(in crate::gui) fn measure_job_curves(
    job: &RenderJobFile,
    axes: &[u32],
) -> Result<Vec<MetricCurvesData>, String> {
    measure_job_curves_while(job, axes, &mut |_| true).map_err(|unmeasured| match unmeasured {
        Unmeasured::Stopped => UNMEASURED.to_owned(),
        Unmeasured::Failed(sentence) => sentence,
    })
}

/// The job as it renders: `job` itself, or a private copy with the curves of all its axes
/// measured again when they are stale. The stored job is not touched.
///
/// The curves are stamped with [`FIGURE_MODEL_VERSION`].
///
/// # Errors
///
/// [`Unmeasured::Failed`] when the job breaks a rule of a stored job or cannot be measured,
/// [`Unmeasured::Stopped`] when `keep_going` answered `false`.
pub(in crate::gui) fn with_current_curves<'a>(
    job: &'a RenderJobFile,
    keep_going: &mut dyn FnMut(SweepProgress) -> bool,
) -> Result<Cow<'a, RenderJobFile>, Unmeasured> {
    job.validate_stored()
        .map_err(|error| Unmeasured::Failed(error.to_string()))?;
    let Some(video) = job.video().filter(|video| video.curves_are_stale()) else {
        return Ok(Cow::Borrowed(job));
    };
    let axes: Vec<u32> = video.axes_iter().collect();
    let curves = measure_job_curves_while(job, &axes, keep_going)?;
    let mut current = job.clone();
    if let JobKind::TiltVideo(video) = &mut current.kind {
        video.set_curves(curves, FIGURE_MODEL_VERSION);
    }
    Ok(Cow::Owned(current))
}

/// [`measure_job_curves`] that asks `keep_going` before every evaluation.
pub(super) fn measure_job_curves_while(
    job: &RenderJobFile,
    axes: &[u32],
    keep_going: &mut dyn FnMut(SweepProgress) -> bool,
) -> Result<Vec<MetricCurvesData>, Unmeasured> {
    measure_curves(job, axes, CurveSweep::All, keep_going)
}

/// Measures just the axes played by a material copy, in video order.
pub(super) fn measure_copy_curves_while(
    job: &RenderJobFile,
    axes: &[u32],
    keep_going: &mut dyn FnMut(SweepProgress) -> bool,
) -> Result<Vec<MetricCurvesData>, Unmeasured> {
    measure_curves(job, axes, CurveSweep::Selected, keep_going)
}

#[derive(Clone, Copy)]
enum CurveSweep {
    All,
    Selected,
}

fn measure_curves(
    job: &RenderJobFile,
    axes: &[u32],
    sweep: CurveSweep,
    keep_going: &mut dyn FnMut(SweepProgress) -> bool,
) -> Result<Vec<MetricCurvesData>, Unmeasured> {
    let axis_count = PROFILE_AZIMUTHS_DEG.len();
    let mut picked = Vec::with_capacity(axes.len());
    for &axis in axes {
        let index = usize::try_from(axis)
            .ok()
            .filter(|index| *index < axis_count)
            .ok_or_else(|| {
                Unmeasured::Failed(format!(
                    "The tilt video has no axis {axis}; the axes are 0 to {}.",
                    axis_count - 1
                ))
            })?;
        picked.push(index);
    }
    // The curves are scored under the tilt standard, so the job's lighting and HDR map are not
    // read: a job whose map is missing still measures.
    let snapshot = convert::snapshot_from_job(job, None);
    let stone = FinishedStone::new(
        StoneGeometry {
            planes: &snapshot.active_planes,
            tools: &snapshot.tools,
        },
        &snapshot.facet_finishes,
    );
    let (swept, required_axes) = match sweep {
        CurveSweep::All => (
            evaluate_all_axes_profiles_stepped_finished_threaded(
                stone, &snapshot.material, None, keep_going,
            )
            .map_err(|error| Unmeasured::Failed(format!("{UNMEASURED}: {error}")))?,
            axis_count,
        ),
        CurveSweep::Selected => (
            evaluate_selected_axes_profiles_stepped_finished_threaded(
                stone, &snapshot.material, &picked, None, keep_going,
            )
            .map_err(|error| Unmeasured::Failed(format!("{UNMEASURED}: {error}")))?,
            picked.len(),
        ),
    };
    let (brilliance, extinction, windowing) = split_axes(swept.ok_or(Unmeasured::Stopped)?);
    if brilliance.len() != required_axes {
        return Err(Unmeasured::Failed(
            "The stone of this job has no geometry, so it has no curves to measure.".to_owned(),
        ));
    }
    Ok(picked
        .into_iter()
        .enumerate()
        .map(|(slot, axis)| {
            let index = match sweep {
                CurveSweep::All => axis,
                CurveSweep::Selected => slot,
            };
            curves_of_axis(&brilliance, &extinction, &windowing, index)
        })
        .collect())
}

/// What the caller of a measurement is told; `None` for a stopped one, whose caller no longer
/// waits.
fn landed(
    answer: Result<Result<Vec<MetricCurvesData>, Unmeasured>, Lost>,
) -> Option<Result<Vec<MetricCurvesData>, String>> {
    match answer {
        Ok(Ok(curves)) => Some(Ok(curves)),
        Ok(Err(Unmeasured::Stopped)) => None,
        Ok(Err(Unmeasured::Failed(sentence))) => Some(Err(sentence)),
        Err(lost) => Some(Err(lost.sentence(UNMEASURED))),
    }
}

/// Measures the curves of `job` on a worker thread and hands the result to `done` on the UI
/// thread.
///
/// Raising `stop` ends the sweep after the step it is in, and `done` is then dropped without a
/// call, as it is when the window is gone before the sweep ends. Every other ending, a refused
/// thread included, calls `done` once. Nothing is said here: the caller tells the person.
pub(in crate::gui) fn spawn_measure(
    ui: &MainWindow,
    job: RenderJobFile,
    axes: Vec<u32>,
    stop: Arc<AtomicBool>,
    done: impl FnOnce(&MainWindow, Result<Vec<MetricCurvesData>, String>) + 'static,
) {
    run_in_background(
        "job-curves",
        ui,
        move || measure_job_curves_while(&job, &axes, &mut |_| !stop.load(Ordering::Relaxed)),
        move |ui: &MainWindow, answer| {
            if let Some(result) = landed(answer) {
                done(ui, result);
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::{
        render_jobs::edit::fixtures::{Sweep, still, video, with_overlay},
        tilt::tilt_profile::{Swept, sweep_all_axes_while},
    };

    /// The rows of the chart's sweep, run to its end.
    fn chart_rows(
        stone: FinishedStone<'_>,
        material: &pleochroma::optics::materials::GemMaterial,
    ) -> (AxisCurveRows, AxisCurveRows, AxisCurveRows) {
        let Swept::Axes(axes) = sweep_all_axes_while(stone, material, &mut |_| true) else {
            panic!("nothing stops the sweep")
        };
        split_axes(axes)
    }

    #[test]
    fn curves_follow_the_axes_and_the_chart_sweep() {
        let job = still();
        let curves = measure_job_curves(&job, &[2, 0]).expect("the curves measure");
        assert_eq!(curves.len(), 2);
        for curve in &curves {
            assert_eq!(curve.brilliance.len(), 181);
            assert_eq!(curve.windowing.len(), 181);
            assert_eq!(curve.extinction.len(), 181);
        }

        let snapshot = convert::snapshot_from_job(&job, None);
        let stone = FinishedStone::new(
            StoneGeometry {
                planes: &snapshot.active_planes,
                tools: &snapshot.tools,
            },
            &snapshot.facet_finishes,
        );
        let (brilliance, extinction, windowing) = chart_rows(stone, &snapshot.material);
        for (curve, axis) in curves.iter().zip([2_usize, 0]) {
            assert_eq!(curve.brilliance, brilliance[axis].to_vec());
            assert_eq!(curve.windowing, windowing[axis].to_vec());
            assert_eq!(curve.extinction, extinction[axis].to_vec());
        }
    }

    /// A stone with no planes has no measured curve, so the sweep hands back no rows instead of
    /// the placeholder curves.
    #[test]
    fn a_stone_with_no_planes_has_no_swept_curves() {
        let stone = FinishedStone::new(
            StoneGeometry {
                planes: &[],
                tools: &[],
            },
            &[],
        );
        let (brilliance, extinction, windowing) = chart_rows(
            stone,
            &pleochroma::optics::materials::GemMaterial::diamond(),
        );
        assert!(brilliance.is_empty() && extinction.is_empty() && windowing.is_empty());
    }

    /// A video over the axes 0 and 1 with an overlay, holding made-up curves of the legacy
    /// figure model.
    fn stale_video() -> RenderJobFile {
        let sweep = Sweep {
            axes: vec![0, 1],
            ..Sweep::default()
        };
        with_overlay(video(sweep), 1)
    }

    /// Stale curves are measured for every axis on a private copy. A sweep stopped after the
    /// first axis gives no job, and the original keeps its bits. Fails when a partly measured
    /// job comes out or the original is changed.
    #[test]
    fn stale_curves_are_measured_on_a_copy_and_can_be_stopped() {
        let job = stale_video();
        let original = job.clone();
        let after_one_axis = with_current_curves(&job, &mut |progress| progress.axis == 0);
        assert_eq!(after_one_axis.err(), Some(Unmeasured::Stopped));
        assert_eq!(job, original);

        let current = with_current_curves(&job, &mut |_| true).expect("measured");
        assert_eq!(job, original);
        assert_eq!(current.validate(), Ok(()));
        let measured = measure_job_curves(&job, &[0, 1]).expect("the curves measure");
        let video = current.video().expect("a video");
        assert_eq!(video.curves.as_ref(), measured.first());
        assert_eq!(video.more_curves, measured[1..]);
        let again = with_current_curves(&current, &mut |_| panic!("nothing to measure"));
        assert!(matches!(again, Ok(Cow::Borrowed(_))));
    }

    /// A stored job that breaks a rule is refused before any sweep, with its sentence.
    #[test]
    fn a_malformed_job_is_refused_before_it_is_measured() {
        let mut job = stale_video();
        if let JobKind::TiltVideo(video) = &mut job.kind {
            video.curves_model = 3;
        }
        let refused = with_current_curves(&job, &mut |_| panic!("no sweep"));
        assert!(
            matches!(&refused, Err(Unmeasured::Failed(text)) if text.contains("figure model 3")),
            "{refused:?}"
        );
    }

    #[test]
    fn a_stopped_sweep_ends_after_the_step_it_is_in() {
        let job = still();
        let mut calls = 0_u32;
        let stopped = measure_job_curves_while(&job, &[0], &mut |_| {
            calls += 1;
            calls < 2
        });
        assert_eq!(stopped, Err(Unmeasured::Stopped));
        assert_eq!(calls, 2);
    }

    #[test]
    fn the_caller_of_a_measurement_hears_every_ending_but_a_stop() {
        let no_stone = "The stone of this job has no geometry, so it has no curves to measure.";
        assert_eq!(landed(Ok(Ok(Vec::new()))), Some(Ok(Vec::new())));
        assert_eq!(landed(Ok(Err(Unmeasured::Stopped))), None);
        assert_eq!(
            landed(Ok(Err(Unmeasured::Failed(no_stone.to_owned())))),
            Some(Err(no_stone.to_owned()))
        );
        assert_eq!(
            landed(Err(Lost::NotStarted("no room".to_owned()))),
            Some(Err(
                "The curves could not be measured: the worker thread could not be created (no room)."
                    .to_owned()
            ))
        );
        assert_eq!(
            landed(Err(Lost::Panicked)),
            Some(Err(Lost::Panicked.sentence(UNMEASURED)))
        );
    }

    #[test]
    fn the_light_is_no_input_of_the_curves() {
        let job = stale_video();
        let measured = measure_job_curves(&job, &[0]).expect("the curves measure");

        let mut relit = job.clone();
        relit.scene.lighting_preset = pleochroma::optics::raytracer::LightingPreset::Aset;
        relit.scene.exposure = 3.0;
        (relit.scene.width, relit.scene.height) = (32, 32);
        assert_eq!(measure_job_curves(&relit, &[0]), Ok(measured.clone()));
        assert!(same_curves(&job, &relit));

        let mut frosted = job.clone();
        frosted.scene.girdle_frosted = !job.scene.girdle_frosted;
        assert_ne!(measure_job_curves(&frosted, &[0]), Ok(measured));
        assert!(!same_curves(&job, &frosted));
    }

    #[test]
    fn an_axis_past_the_fourth_is_an_error() {
        let job = still();
        let message = measure_job_curves(&job, &[0, 4]).expect_err("axis 4 does not exist");
        assert!(message.contains("axis 4"), "{message}");
    }
}
