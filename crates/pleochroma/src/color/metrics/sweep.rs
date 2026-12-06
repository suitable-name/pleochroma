//! The tilt sweep: the full-axis profile of every [`PROFILE_AZIMUTHS_DEG`] axis, from
//! [`super::profile::evaluate_full_axis_profile_at_azimuth`].
//!
//! [`evaluate_all_axes_profiles_stepped`] is the same sweep with a progress and cancel hook
//! between the evaluations, for callers that report progress or cancel.

use std::sync::atomic::{AtomicBool, Ordering};

use super::{
    finished::FinishedStone,
    pose_batch::{AxesSweep, resolve_threads, run_poses, sweep_axes, sweep_axes_gated},
    prepared::PreparedEval,
    profile::{EVALUATIONS_PER_AXIS, PROFILE_AZIMUTHS_DEG, TILT_ANGLES_DEG},
    small_tilt::{SMALL_TILT_POSE_COUNT, small_tilt_camera, small_tilt_mean, small_tilt_poses},
};
use crate::{
    geometry::{plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{materials::GemMaterial, raytracer::EnvironmentSource},
};

/// One axis's three curves, each `TILT_ANGLES_DEG`-indexed (181 points, -90 to +90 degrees).
#[derive(Debug, Clone, PartialEq)]
pub struct AxisProfile {
    /// Brilliance %.
    pub brilliance: [f32; 181],
    /// Extinction %.
    pub extinction: [f32; 181],
    /// Windowing %.
    pub windowing: [f32; 181],
    /// `false` when the stone had no planes and the curves are the neutral placeholders
    /// (a constant 85 / 5 / 5), not measurements. A filter that tests a curve against a limit
    /// must skip a profile with this `false`.
    pub measured: bool,
}

impl From<([f32; 181], [f32; 181], [f32; 181])> for AxisProfile {
    /// A profile built from three curves counts as measured.
    fn from((brilliance, extinction, windowing): ([f32; 181], [f32; 181], [f32; 181])) -> Self {
        Self {
            brilliance,
            extinction,
            windowing,
            measured: true,
        }
    }
}

/// Where a running sweep is, reported before each raytrace evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SweepProgress {
    /// The axis being swept, an index into [`PROFILE_AZIMUTHS_DEG`].
    pub axis: usize,
    /// Evaluations finished so far, over all axes.
    pub done: usize,
    /// Evaluations the whole sweep takes ([`total_evaluations`]).
    pub total: usize,
}

impl AxisProfile {
    /// The profiles of a finished sweep, each carrying the sweep's `measured` flag.
    fn from_sweep(sweep: AxesSweep) -> Vec<Self> {
        let measured = sweep.measured;
        sweep
            .axes
            .into_iter()
            .map(|[brilliance, extinction, windowing]| Self {
                brilliance,
                extinction,
                windowing,
                measured,
            })
            .collect()
    }
}

/// Raytrace evaluations the whole sweep takes: 181 per axis, four axes (724).
#[must_use]
pub const fn total_evaluations() -> usize {
    PROFILE_AZIMUTHS_DEG.len() * EVALUATIONS_PER_AXIS
}

/// Sweeps every [`PROFILE_AZIMUTHS_DEG`] axis, each a full 181-point +-90 degree profile,
/// in axis order.
///
/// Axis 0 is swept too, rather than reusing the live render's own value: that one covers
/// only the positive half and cannot supply the negative half a full-axis sweep needs.
/// About 724 raytrace evaluations; ~1.4 s on one core, spread over the machine's cores
/// (at most 16).
#[must_use]
pub fn evaluate_all_axes_profiles(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
) -> Vec<AxisProfile> {
    evaluate_all_axes_profiles_geom(StoneGeometry::planes_only(planes), material, environment)
}

/// [`evaluate_all_axes_profiles`] for a stone with tools; bit-identical to it when
/// `geom.tools` is empty.
#[must_use]
pub fn evaluate_all_axes_profiles_geom(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
) -> Vec<AxisProfile> {
    evaluate_all_axes_profiles_geom_threaded(geom, material, environment, None)
}

/// [`evaluate_all_axes_profiles_geom`] with an explicit worker cap.
///
/// All 724 poses share one prepared stone and run as one parallel batch. `max_threads` of
/// `None` uses the machine's parallelism (at most 16); a caller that already parallelises
/// across designs (the batch tilt curves) passes its share, `Some(1)` being the serial
/// sweep on the calling thread. Each pose writes the curve slot it owns, so the curves are
/// bit-identical for any thread count, and the callers' serial f64 means over them are
/// untouched.
#[must_use]
pub fn evaluate_all_axes_profiles_geom_threaded(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    max_threads: Option<usize>,
) -> Vec<AxisProfile> {
    evaluate_all_axes_profiles_finished_threaded(
        FinishedStone::polished(geom),
        material,
        environment,
        max_threads,
    )
}

/// [`evaluate_all_axes_profiles_geom_threaded`] for a stone with facet finishes.
///
/// A frosted facet scatters light diffusely, so a frosted design's tilt curves differ from its
/// polished ones (see [`evaluate_full_axis_profile_at_azimuth_finished_threaded`]). Without a
/// frosted facet in `stone.finishes` this is the polished sweep, bit for bit.
///
/// [`evaluate_full_axis_profile_at_azimuth_finished_threaded`]: super::profile::evaluate_full_axis_profile_at_azimuth_finished_threaded
#[must_use]
pub fn evaluate_all_axes_profiles_finished_threaded(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    max_threads: Option<usize>,
) -> Vec<AxisProfile> {
    AxisProfile::from_sweep(sweep_axes(
        stone,
        material,
        environment,
        &PROFILE_AZIMUTHS_DEG,
        max_threads,
    ))
}

/// [`evaluate_all_axes_profiles`] with a hook before every evaluation.
///
/// `step` is called with the sweep's [`SweepProgress`] and can stop the sweep by
/// answering `false`, which returns `None`. When it never does, the curves are
/// bit-identical to [`evaluate_all_axes_profiles`]'s.
#[must_use]
pub fn evaluate_all_axes_profiles_stepped(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Option<Vec<AxisProfile>> {
    evaluate_all_axes_profiles_stepped_geom(
        StoneGeometry::planes_only(planes),
        material,
        environment,
        step,
    )
}

/// [`evaluate_all_axes_profiles_stepped`] for a stone with tools; bit-identical to it
/// when `geom.tools` is empty.
#[must_use]
pub fn evaluate_all_axes_profiles_stepped_geom(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Option<Vec<AxisProfile>> {
    evaluate_all_axes_profiles_stepped_geom_threaded(geom, material, environment, None, step)
}

/// [`evaluate_all_axes_profiles_stepped_geom`] with an explicit worker cap (see
/// [`evaluate_all_axes_profiles_geom_threaded`]).
///
/// `step` runs on the calling thread only, never concurrently, in evaluation order. On a
/// parallel run it is asked a few evaluations per worker ahead of the work, so a reported
/// `done` leads the finished poses by a few milliseconds; the first `false` stops the
/// sweep before the next batch starts. Serial runs (`Some(1)`, `wasm32`) interleave ask and
/// evaluate exactly as the pre-parallel sweep did.
#[must_use]
pub fn evaluate_all_axes_profiles_stepped_geom_threaded(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    max_threads: Option<usize>,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Option<Vec<AxisProfile>> {
    evaluate_all_axes_profiles_stepped_finished_threaded(
        FinishedStone::polished(geom),
        material,
        environment,
        max_threads,
        step,
    )
}

/// [`evaluate_all_axes_profiles_stepped_geom_threaded`] for a stone with facet finishes.
///
/// See [`evaluate_all_axes_profiles_finished_threaded`]. Without a frosted facet in
/// `stone.finishes` this is the polished stepped sweep, bit for bit.
#[must_use]
pub fn evaluate_all_axes_profiles_stepped_finished_threaded(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    max_threads: Option<usize>,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Option<Vec<AxisProfile>> {
    let total = total_evaluations();
    let mut done = 0usize;
    let sweep = sweep_axes_gated(
        stone,
        material,
        environment,
        &PROFILE_AZIMUTHS_DEG,
        max_threads,
        &mut |axis| {
            let go = step(SweepProgress { axis, done, total });
            done += 1;
            go
        },
    )?;
    Some(AxisProfile::from_sweep(sweep))
}

/// The rating range of a Design Paths run, in degrees from table-up, when the run sets none.
///
/// This is a start value until the owner's calibration sessions.
pub const PATHS_TILT_RATING_DEFAULT_DEG: u16 = 30;

/// The index of table-up (tilt 0) in the 181-point curves.
const FULL_TILT_DEG_INDEX: usize = 90;

/// The largest tilt of the profile, in degrees: the range at which a window is the whole profile.
const FULL_TILT_DEG: u16 = 90;

/// The tilts, in degrees, at which [`small_tilt_windowing`] reads the windowing.
const SMALL_TILT_READ_DEG: [f32; 4] = [5.0, 10.0, 15.0, 20.0];

/// Window poses asked ahead of one cancel check, per worker thread.
const WINDOW_CHUNK_PER_THREAD: usize = 4;

/// The tilt profile cut to the tilts within a range, on the four profile axes.
///
/// `axes` holds one [`AxisProfile`] per entry of [`PROFILE_AZIMUTHS_DEG`], each with its
/// 181-point curves indexed like [`TILT_ANGLES_DEG`]. Only the entries with
/// `|tilt| <= max_tilt_deg` are measured; the others are `0.0` and are never read by the
/// functions of this module. The table-up entry (index 90) is traced once and is the same value
/// on all four axes.
#[derive(Debug, Clone, PartialEq)]
pub struct TiltWindow {
    /// The range in degrees from table-up, at most 90.
    pub max_tilt_deg: u16,
    /// The four axes, in the order of [`PROFILE_AZIMUTHS_DEG`].
    pub axes: Vec<AxisProfile>,
}

/// The mean brilliance, windowing and extinction over a tilt range, in percent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TiltMeans {
    /// Mean brilliance %.
    pub brilliance: f32,
    /// Mean windowing %.
    pub windowing: f32,
    /// Mean extinction %.
    pub extinction: f32,
}

/// The poses of a window and the `(axis, entry)` slot of each pose but the first.
type WindowPoses = (Vec<(f32, f32)>, Vec<(usize, usize)>);

/// The distinct poses of a window of `max_tilt_deg` (below 90) and where each lands.
///
/// The first pose is the shared table-up pole. Then, per axis in order, the tilts `-1` to
/// `-max` and `1` to `max` (a pair per degree). Every camera comes from
/// [`small_tilt_camera`], the tilt-to-pose formula of the whole profile. The slots are
/// `(axis, entry)` for every pose but the first.
fn window_poses(max_tilt_deg: u16) -> WindowPoses {
    let reach = usize::from(max_tilt_deg);
    let mut poses = Vec::with_capacity(1 + 2 * reach * PROFILE_AZIMUTHS_DEG.len());
    let mut slots = Vec::with_capacity(2 * reach * PROFILE_AZIMUTHS_DEG.len());
    poses.push(small_tilt_camera(PROFILE_AZIMUTHS_DEG[0], 0.0));
    for (axis, &azimuth) in PROFILE_AZIMUTHS_DEG.iter().enumerate() {
        for degrees in 1..=reach {
            let tilt = degrees as f32;
            poses.push(small_tilt_camera(azimuth, -tilt));
            slots.push((axis, FULL_TILT_DEG_INDEX - degrees));
            poses.push(small_tilt_camera(azimuth, tilt));
            slots.push((axis, FULL_TILT_DEG_INDEX + degrees));
        }
    }
    (poses, slots)
}

/// Traces the tilt profile up to `max_tilt_deg` degrees from table-up, both ways, on all axes.
///
/// Every entry is the very pose of entry `90 +- tilt` of
/// [`evaluate_all_axes_profiles_finished_threaded`], so a value is the same number whichever
/// function traced it, except entry 90 (table-up) of every axis but the first: table-up is
/// traced once and written to all four axes, so those take axis 0's pole and differ from the
/// whole profile's by grid quantisation (`TILT_ANGLES_DEG`, see `profile.rs`). At 30 degrees that
/// is 244 entries from 241 poses. From 90 degrees up it is the whole profile. `max_threads` is
/// as in the whole-profile function. `cancel` is read between small batches of poses (and
/// before each batch of the whole profile); `None` is returned only when it was set.
#[must_use]
pub fn evaluate_tilt_window_finished_threaded(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    max_threads: Option<usize>,
    max_tilt_deg: u16,
    cancel: &AtomicBool,
) -> Option<TiltWindow> {
    if max_tilt_deg >= FULL_TILT_DEG {
        let axes = evaluate_all_axes_profiles_stepped_finished_threaded(
            stone,
            material,
            environment,
            max_threads,
            &mut |_| !cancel.load(Ordering::Relaxed),
        )?;
        return Some(TiltWindow {
            max_tilt_deg: FULL_TILT_DEG,
            axes,
        });
    }
    let prepared = PreparedEval::new_finished(stone.geom, stone.finishes, material, environment);
    let threads = resolve_threads(max_threads);
    let (poses, slots) = window_poses(max_tilt_deg);
    let chunk = (threads * WINDOW_CHUNK_PER_THREAD).max(1);
    let mut triples: Vec<[f32; 3]> = Vec::with_capacity(poses.len());
    for batch in poses.chunks(chunk) {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        triples.extend(run_poses(prepared.as_ref(), batch, threads));
    }
    let mut axes = vec![
        AxisProfile {
            brilliance: [0.0; EVALUATIONS_PER_AXIS],
            extinction: [0.0; EVALUATIONS_PER_AXIS],
            windowing: [0.0; EVALUATIONS_PER_AXIS],
            measured: prepared.is_some(),
        };
        PROFILE_AZIMUTHS_DEG.len()
    ];
    let (pole, others) = triples.split_first()?;
    for axis in &mut axes {
        axis.brilliance[FULL_TILT_DEG_INDEX] = pole[0];
        axis.extinction[FULL_TILT_DEG_INDEX] = pole[1];
        axis.windowing[FULL_TILT_DEG_INDEX] = pole[2];
    }
    for (&(axis, entry), triple) in slots.iter().zip(others) {
        axes[axis].brilliance[entry] = triple[0];
        axes[axis].extinction[entry] = triple[1];
        axes[axis].windowing[entry] = triple[2];
    }
    Some(TiltWindow { max_tilt_deg, axes })
}

/// The mean over the entries of `axes` with `|tilt| <= max_tilt_deg`, in the order and with the
/// arithmetic of the editor crate's `average_axis_profiles_within`.
fn mean_within(axes: &[AxisProfile], max_tilt_deg: f32) -> TiltMeans {
    let mut brilliance = 0.0_f64;
    let mut windowing = 0.0_f64;
    let mut extinction = 0.0_f64;
    let mut samples = 0_u32;
    for axis in axes {
        for (index, tilt) in TILT_ANGLES_DEG.iter().enumerate() {
            if tilt.abs() <= max_tilt_deg {
                brilliance += f64::from(axis.brilliance[index]);
                windowing += f64::from(axis.windowing[index]);
                extinction += f64::from(axis.extinction[index]);
                samples += 1;
            }
        }
    }
    let samples = f64::from(samples.max(1));
    #[expect(
        clippy::cast_possible_truncation,
        reason = "f32 is the UI/storage precision; the means are percentages in 0..=100"
    )]
    let [brilliance, windowing, extinction] = [
        brilliance / samples,
        windowing / samples,
        extinction / samples,
    ]
    .map(|mean| mean as f32);
    TiltMeans {
        brilliance,
        windowing,
        extinction,
    }
}

/// The mean brilliance, windowing and extinction over the whole window.
///
/// Over a window of 90 degrees this equals the editor crate's `average_axis_profiles`; over a
/// narrower one, its `average_axis_profiles_within` with the same range.
#[must_use]
pub fn tilt_window_means(window: &TiltWindow) -> TiltMeans {
    mean_within(&window.axes, f32::from(window.max_tilt_deg))
}

/// The mean over the tilts up to `max_tilt_deg`, or `None` when the window is narrower than that.
///
/// It equals the editor crate's `average_axis_profiles_within` over the same entries.
#[must_use]
pub fn tilt_window_means_within(window: &TiltWindow, max_tilt_deg: u16) -> Option<TiltMeans> {
    (max_tilt_deg <= window.max_tilt_deg)
        .then(|| mean_within(&window.axes, f32::from(max_tilt_deg)))
}

/// The windowing at 5, 10, 15 and 20 degrees of tilt, read from the window.
///
/// Each value is [`small_tilt_mean`] of the eight [`small_tilt_poses`] of that tilt, taken from
/// the entries that hold those poses. `None` when the window is narrower than 20 degrees or
/// does not hold the four axes.
#[must_use]
pub fn small_tilt_windowing(window: &TiltWindow) -> Option<[f32; 4]> {
    if window.max_tilt_deg < 20 || window.axes.len() < PROFILE_AZIMUTHS_DEG.len() {
        return None;
    }
    let mut readings = [0.0_f32; 4];
    for (reading, &tilt) in readings.iter_mut().zip(&SMALL_TILT_READ_DEG) {
        let mut values = [0.0_f32; SMALL_TILT_POSE_COUNT];
        for (pose, (value, &(_, signed))) in
            values.iter_mut().zip(&small_tilt_poses(tilt)).enumerate()
        {
            let entry = TILT_ANGLES_DEG.iter().position(|&angle| angle == signed)?;
            *value = window.axes[pose / 2].windowing[entry];
        }
        *reading = small_tilt_mean(&values);
    }
    Some(readings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        color::metrics::{
            TILT_ANGLES_DEG, evaluate_full_axis_profile_at_azimuth,
            evaluate_full_axis_profile_at_azimuth_stepped, evaluate_gem_optical_metrics,
        },
        geometry::cuts::StandardGemCuts,
        optics::raytracer::LightingPreset,
    };

    /// The light pose the sweep tests run under.
    const fn studio() -> EnvironmentSource<'static> {
        LightingPreset::RingLights.studio(1.0, 0.85, 0.95)
    }

    fn bits(curves: &([f32; 181], [f32; 181], [f32; 181])) -> Vec<u32> {
        curves
            .0
            .iter()
            .chain(&curves.1)
            .chain(&curves.2)
            .map(|v| v.to_bits())
            .collect()
    }

    /// The full-axis function, re-derived from the metric it is built on (tilt `t` looks
    /// from pitch `90 - |t|`, at the axis azimuth for `t >= 0` and its opposite for
    /// `t < 0`), and the stepped variant: bit-identical, one gate call per evaluation.
    #[test]
    fn a_full_axis_profile_is_the_metric_at_each_tilt_pose_and_the_stepped_one_matches() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let plain = evaluate_full_axis_profile_at_azimuth(&planes, &material, 45.0, studio());
        for &index in &[0usize, 37, 90, 101, 180] {
            let tilt = TILT_ANGLES_DEG[index];
            let azimuth = if tilt >= 0.0 { 45.0f32 } else { 225.0 };
            let m = evaluate_gem_optical_metrics(
                &planes,
                &material,
                azimuth.to_radians(),
                (90.0 - tilt.abs()).to_radians(),
                studio(),
            );
            assert_eq!(plain.0[index].to_bits(), m.brilliance_pct.to_bits());
            assert_eq!(plain.1[index].to_bits(), m.extinction_pct.to_bits());
            assert_eq!(plain.2[index].to_bits(), m.windowing_pct.to_bits());
        }
        let mut gate_calls = 0usize;
        let stepped = evaluate_full_axis_profile_at_azimuth_stepped(
            &planes,
            &material,
            45.0,
            studio(),
            &mut || {
                gate_calls += 1;
                true
            },
        )
        .expect("never stopped");
        assert_eq!(bits(&stepped), bits(&plain));
        assert_eq!(gate_calls, EVALUATIONS_PER_AXIS);
    }

    /// An empty plane set sweeps to constant placeholder curves that a "windowing below X"
    /// filter would pass; every profile of it is marked not measured, the tuple functions'
    /// stone check says the same, and a stepped sweep carries the flag too.
    #[test]
    fn an_empty_plane_set_is_not_a_measured_profile() {
        let material = GemMaterial::diamond();
        let profiles = evaluate_all_axes_profiles(&[], &material, studio());
        assert_eq!(profiles.len(), PROFILE_AZIMUTHS_DEG.len());
        for profile in &profiles {
            assert!(profile.windowing.iter().all(|&w| w < 20.0));
            assert!(!profile.measured);
        }
        let passing = profiles
            .iter()
            .filter(|profile| profile.measured && profile.windowing.iter().all(|&w| w < 20.0))
            .count();
        assert_eq!(
            passing, 0,
            "a filter that skips unmeasured results passes none"
        );
        let stepped = evaluate_all_axes_profiles_stepped(&[], &material, studio(), &mut |_| true)
            .expect("never stopped");
        assert!(stepped.iter().all(|profile| !profile.measured));
        assert!(!crate::color::metrics::profile_is_measured(
            StoneGeometry::planes_only(&[])
        ));
        let planes = StandardGemCuts::standard_round_brilliant();
        assert!(crate::color::metrics::profile_is_measured(
            StoneGeometry::planes_only(&planes)
        ));
    }

    #[test]
    fn the_stepped_sweep_reports_every_evaluation_and_stops_when_told() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let mut seen = Vec::new();
        let stopped = evaluate_all_axes_profiles_stepped(&planes, &material, studio(), &mut |p| {
            seen.push(p);
            seen.len() < 190
        });
        assert!(stopped.is_none());
        assert_eq!(seen.len(), 190, "nothing is asked for after the refusal");
        let first = SweepProgress {
            axis: 0,
            done: 0,
            total: 724,
        };
        assert_eq!(seen[0], first);
        assert_eq!(seen[180].axis, 0);
        assert_eq!(
            seen[181].axis, 1,
            "the second axis starts after 181 evaluations"
        );
        assert_eq!(seen[181].done, 181);
        assert_eq!(total_evaluations(), 724);
    }

    fn window_of(max_tilt_deg: u16) -> TiltWindow {
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        evaluate_tilt_window_finished_threaded(
            FinishedStone::polished(StoneGeometry::planes_only(&planes)),
            &material,
            studio(),
            None,
            max_tilt_deg,
            &AtomicBool::new(false),
        )
        .expect("not cancelled")
    }

    /// A window of 30 degrees is 244 entries from 241 poses.
    #[test]
    fn a_window_of_thirty_degrees_traces_241_poses_for_244_entries() {
        let (poses, slots) = window_poses(30);
        assert_eq!(poses.len(), 241);
        assert_eq!(slots.len(), 240);
        let mut entries: Vec<(usize, usize)> = slots;
        entries.extend((0..4).map(|axis| (axis, 90)));
        entries.sort_unstable();
        entries.dedup();
        assert_eq!(entries.len(), 244);
    }

    /// Each entry of a window is bit-equal to the entry of the whole profile; at 90 it is the
    /// whole profile; the means of a whole profile are the means of its window of 90.
    #[test]
    fn a_window_holds_the_entries_of_the_whole_profile() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let whole = evaluate_all_axes_profiles_finished_threaded(
            FinishedStone::polished(StoneGeometry::planes_only(&planes)),
            &material,
            studio(),
            None,
        );
        let window = window_of(30);
        assert_eq!(window.max_tilt_deg, 30);
        assert_eq!(window.axes.len(), 4);
        for (axis, (cut, full)) in window.axes.iter().zip(&whole).enumerate() {
            for (index, tilt) in TILT_ANGLES_DEG.iter().enumerate() {
                if tilt.abs() > 30.0 || (index == 90 && axis > 0) {
                    continue;
                }
                assert_eq!(
                    cut.brilliance[index].to_bits(),
                    full.brilliance[index].to_bits()
                );
                assert_eq!(
                    cut.extinction[index].to_bits(),
                    full.extinction[index].to_bits()
                );
                assert_eq!(
                    cut.windowing[index].to_bits(),
                    full.windowing[index].to_bits()
                );
            }
            assert_eq!(
                cut.windowing[90].to_bits(),
                window.axes[0].windowing[90].to_bits()
            );
            assert!(cut.measured);
        }
        let full_window = window_of(90);
        assert_eq!(full_window.axes, whole);
        let means = tilt_window_means(&full_window);
        let within = tilt_window_means_within(&full_window, 90).expect("inside the window");
        assert_eq!(means, within);
        let inner = tilt_window_means_within(&full_window, 30).expect("inside the window");
        let own = tilt_window_means(&window);
        assert!((inner.windowing - own.windowing).abs() < 1e-3);
        assert!(tilt_window_means_within(&window, 45).is_none());
    }

    /// The small-tilt windowing is the mean of the eight entries of each tilt, and a window
    /// narrower than 20 degrees has none.
    #[test]
    fn the_small_tilt_windowing_reads_the_eight_entries() {
        let window = window_of(20);
        let readings = small_tilt_windowing(&window).expect("20 degrees are inside");
        for (reading, &tilt) in readings.iter().zip(&SMALL_TILT_READ_DEG) {
            let mut values = [0.0_f32; SMALL_TILT_POSE_COUNT];
            for (pose, value) in values.iter_mut().enumerate() {
                let signed = if pose % 2 == 0 { -tilt } else { tilt };
                let entry = TILT_ANGLES_DEG
                    .iter()
                    .position(|&a| a == signed)
                    .expect("entry");
                *value = window.axes[pose / 2].windowing[entry];
            }
            assert_eq!(reading.to_bits(), small_tilt_mean(&values).to_bits());
        }
        assert!(small_tilt_windowing(&window_of(15)).is_none());
    }

    /// A set flag stops the trace before any pose and gives `None`, in a window and at 90.
    #[test]
    fn a_cancelled_trace_gives_none() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let cancelled = AtomicBool::new(true);
        for range in [30u16, 90] {
            assert!(
                evaluate_tilt_window_finished_threaded(
                    FinishedStone::polished(StoneGeometry::planes_only(&planes)),
                    &material,
                    studio(),
                    Some(1),
                    range,
                    &cancelled,
                )
                .is_none()
            );
        }
    }

    /// A flag set while the trace runs (a few milliseconds in, long before any of these traces
    /// could finish) stops it too: the flag is read between batches in a window and at every
    /// evaluation of a whole profile.
    #[test]
    fn a_flag_set_mid_trace_gives_none() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        for range in [30u16, 90] {
            let cancelled = AtomicBool::new(false);
            let window = std::thread::scope(|scope| {
                scope.spawn(|| {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    cancelled.store(true, Ordering::Relaxed);
                });
                evaluate_tilt_window_finished_threaded(
                    FinishedStone::polished(StoneGeometry::planes_only(&planes)),
                    &material,
                    studio(),
                    Some(1),
                    range,
                    &cancelled,
                )
            });
            assert!(window.is_none(), "range {range}");
        }
    }
}
