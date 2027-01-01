//! Optical profiles over camera angle.
//!
//! [`evaluate_angular_profile_at_azimuth`] measures 19 elevations under the supplied
//! environment. [`evaluate_full_axis_profile_at_azimuth`] measures 181 tilts under the
//! grading standard.

use super::{
    evaluate::MetricsWanted,
    finished::FinishedStone,
    ledger::{Head, Sky, metric_sky},
    model::FACE_GRID,
    pose_batch::{RATING_POSE, UNSAMPLED, WorkerSpawnError, display_curves, display_values},
    pose_figures::evaluate_pose_figures_prepared,
    prepared::PreparedEval,
    stone_arena::StoneArena,
    sweep::{axis_readings, axis_readings_stepped},
    types::{ObservedOpticalMetrics, PROFILE_ANGLES_DEG},
};
use crate::{
    geometry::{plane::GpuFacetPlane, tool::StoneGeometry},
    observation::Observation,
    optics::{materials::GemMaterial, raytracer::EnvironmentSource},
};

/// Camera azimuths the Tilt Performance dialog sweeps a full tilt-elevation profile at,
/// in degrees.
///
/// `0.0` looks straight down whatever direction `RenderContext::yaw == 0.0` frames (for
/// an elongated outline -- marquise, emerald cut, pear -- conventionally the table's
/// long axis). Each further entry rotates the viewpoint another 45° around the
/// table-normal axis, so `90.0` looks down the perpendicular ("width") axis and `45.0`/
/// `135.0` bisect the two -- tilting toward a non-round stone's long vs. short axis
/// windows very differently, information a single azimuth-0 sweep hides.
pub const PROFILE_AZIMUTHS_DEG: [f32; 4] = [0.0, 45.0, 90.0, 135.0];

/// Measures Brilliance, Extinction and Windowing as three arrays of 19 values, in percent.
///
/// The samples follow [`PROFILE_ANGLES_DEG`] in ascending camera elevation. `cam_yaw` is in
/// radians. Entry 18 is the canonical table-up pose at yaw 0 for every azimuth. Each pose
/// uses the sky and head of `environment` on the face grid. An environment that gives white
/// paper no light yields the neutral placeholders and traces no poses.
#[must_use]
pub fn evaluate_angular_profile_at_azimuth(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    cam_yaw: f32,
    environment: EnvironmentSource<'_>,
) -> ([f32; 19], [f32; 19], [f32; 19]) {
    evaluate_angular_profile_at_azimuth_geom(
        StoneGeometry::planes_only(planes),
        material,
        cam_yaw,
        environment,
    )
}

/// [`evaluate_angular_profile_at_azimuth`] with tools and polished facets.
#[must_use]
pub fn evaluate_angular_profile_at_azimuth_geom(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    environment: EnvironmentSource<'_>,
) -> ([f32; 19], [f32; 19], [f32; 19]) {
    evaluate_angular_profile_at_azimuth_finished(
        FinishedStone::polished(geom),
        material,
        cam_yaw,
        environment,
    )
}

/// [`evaluate_angular_profile_at_azimuth_geom`] with the stone's facet finishes.
#[must_use]
pub fn evaluate_angular_profile_at_azimuth_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    environment: EnvironmentSource<'_>,
) -> ([f32; 19], [f32; 19], [f32; 19]) {
    sample_elevation_sweep(stone, material, cam_yaw, environment, &mut || true)
        .unwrap_or_else(|| display_values(UNSAMPLED).map(|value| [value; 19]).into())
}

/// [`evaluate_angular_profile_at_azimuth_geom`] with a hook before each of the 19 poses.
///
/// The hook is called in elevation order, including for unavailable poses. The first
/// `false` ends the profile with `None` before that pose is traced. A hook that always
/// returns `true` gives the same readings as the unstepped profile.
#[must_use]
pub fn evaluate_angular_profile_at_azimuth_geom_stepped(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    environment: EnvironmentSource<'_>,
    step: &mut dyn FnMut() -> bool,
) -> Option<([f32; 19], [f32; 19], [f32; 19])> {
    evaluate_angular_profile_at_azimuth_finished_stepped(
        FinishedStone::polished(geom),
        material,
        cam_yaw,
        environment,
        step,
    )
}

/// [`evaluate_angular_profile_at_azimuth_geom_stepped`] with the stone's facet finishes.
#[must_use]
pub fn evaluate_angular_profile_at_azimuth_finished_stepped(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    environment: EnvironmentSource<'_>,
    step: &mut dyn FnMut() -> bool,
) -> Option<([f32; 19], [f32; 19], [f32; 19])> {
    sample_elevation_sweep(stone, material, cam_yaw, environment, step)
}

/// [`evaluate_angular_profile_at_azimuth`] at camera yaw 0.
#[must_use]
pub fn evaluate_angular_profile(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
) -> ([f32; 19], [f32; 19], [f32; 19]) {
    evaluate_angular_profile_at_azimuth(planes, material, 0.0, environment)
}

/// [`evaluate_angular_profile`] with tools and polished facets.
#[must_use]
pub fn evaluate_angular_profile_geom(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
) -> ([f32; 19], [f32; 19], [f32; 19]) {
    evaluate_angular_profile_finished(FinishedStone::polished(geom), material, environment)
}

/// [`evaluate_angular_profile_geom`] with the stone's facet finishes.
#[must_use]
pub fn evaluate_angular_profile_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
) -> ([f32; 19], [f32; 19], [f32; 19]) {
    evaluate_angular_profile_at_azimuth_finished(stone, material, 0.0, environment)
}

/// [`evaluate_angular_profile_geom`] with the per-pose hook of
/// [`evaluate_angular_profile_at_azimuth_geom_stepped`].
#[must_use]
pub fn evaluate_angular_profile_geom_stepped(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    step: &mut dyn FnMut() -> bool,
) -> Option<([f32; 19], [f32; 19], [f32; 19])> {
    evaluate_angular_profile_finished_stepped(
        FinishedStone::polished(geom),
        material,
        environment,
        step,
    )
}

/// [`evaluate_angular_profile_geom_stepped`] with the stone's facet finishes.
#[must_use]
pub fn evaluate_angular_profile_finished_stepped(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    step: &mut dyn FnMut() -> bool,
) -> Option<([f32; 19], [f32; 19], [f32; 19])> {
    evaluate_angular_profile_at_azimuth_finished_stepped(stone, material, 0.0, environment, step)
}

/// The 19 poses of an elevation profile, evaluated as they are taken in elevation order.
fn angular_profile_figures_prepared<'a>(
    stone: StoneArena<'a>,
    eval: &'a PreparedEval<'_>,
    cam_yaw: f32,
    grid: u16,
    sky: &'a Sky,
    head: Head,
    wanted: MetricsWanted,
) -> impl Iterator<Item = ObservedOpticalMetrics> + 'a {
    PROFILE_ANGLES_DEG.iter().enumerate().map(move |(slot, &deg)| {
        let pose = if slot + 1 == PROFILE_ANGLES_DEG.len() {
            RATING_POSE
        } else {
            (cam_yaw, deg.to_radians())
        };
        evaluate_pose_figures_prepared(stone, eval, pose, grid, sky, head, wanted)
    })
}

/// The compact profile prepares the stone once and asks the gate before reading each pose.
fn sample_elevation_sweep(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    environment: EnvironmentSource<'_>,
    step: &mut dyn FnMut() -> bool,
) -> Option<([f32; 19], [f32; 19], [f32; 19])> {
    let light = metric_sky(&environment);
    let prepared = light.as_ref().and_then(|_| PreparedEval::new_finished(stone, material));
    let mut figures = light.as_ref().zip(prepared.as_ref()).map(|((sky, head), eval)| {
        angular_profile_figures_prepared(
            eval.stone(),
            eval,
            cam_yaw,
            FACE_GRID,
            sky,
            *head,
            MetricsWanted::CONSUMED_ONLY,
        )
    });
    let mut poses = [[0.0; 3]; PROFILE_ANGLES_DEG.len()];
    for values in &mut poses {
        if !step() {
            return None;
        }
        let reading = figures.as_mut().and_then(Iterator::next).map_or(UNSAMPLED, |figure| {
            let observed = figure.d_line;
            Observation::new(
                observed.value.map(|value| [
                    value.brilliance_pct,
                    value.extinction_pct,
                    value.windowing_pct,
                ]),
                observed.coverage,
            )
        });
        *values = display_values(reading);
    }
    let curves: [[f32; 19]; 3] =
        std::array::from_fn(|metric| std::array::from_fn(|slot| poses[slot][metric]));
    Some(curves.into())
}

/// Whether `geom` has planes for the profile functions to measure.
///
/// `false` for an empty plane set, whose
/// curves (the tuple-returning profile functions) are the neutral placeholders, a constant
/// 85 / 5 / 5, not measurements. A filter over those curves must skip such a stone;
/// [`AxisProfile`](super::AxisProfile) checks measurement coverage after tracing each pose.
/// Compact profiles also require an environment with a white reference.
#[must_use]
pub const fn profile_is_measured(geom: StoneGeometry<'_>) -> bool {
    !geom.planes.is_empty()
}

/// Pitch (camera-elevation) values `0..=89` degrees, ascending -- the per-half grid
/// [`evaluate_full_axis_profile_at_azimuth`] sweeps at each of the two azimuths it
/// combines. Excludes `90.0`: pitch `90` (table-up/face-up, the shared point -- see that
/// function's doc comment) is evaluated exactly once by the caller and stitched into
/// both halves, rather than swept twice only to throw one copy away.
const fn build_half_axis_pitch_deg() -> [f32; 90] {
    let mut out = [0.0f32; 90];
    let mut i = 0;
    while i < 90 {
        // out[i] = pitch i degrees: out[0] = 0.0, out[89] = 89.0.
        out[i] = i as f32;
        i += 1;
    }
    out
}
pub(super) const HALF_AXIS_PITCH_DEG: [f32; 90] = build_half_axis_pitch_deg();

const fn build_tilt_angles_deg() -> [f32; 181] {
    let mut out = [0.0f32; 181];
    let mut i = 0;
    while i < 181 {
        // i=0 -> -90.0, i=90 -> 0.0, i=180 -> 90.0.
        out[i] = i as f32 - 90.0;
        i += 1;
    }
    out
}

/// 181 full-axis tilt sample points in exact 1° steps, `-90..=90` inclusive.
///
/// The VALUE is tilt AWAY FROM TABLE-UP, in degrees -- NOT camera elevation/pitch (that
/// is what [`PROFILE_ANGLES_DEG`](super::PROFILE_ANGLES_DEG) is).
/// `TILT_ANGLES_DEG[90] == 0.0` is the shared
/// table-up/face-up pole (camera pitch 90°) every axis's curve passes through; `[0]`
/// and `[180]` are both edge-on/profile (camera pitch 0°), reached from the two
/// opposite azimuths of the axis pair -- see [`evaluate_full_axis_profile_at_azimuth`]'s
/// doc comment for the full geometry and the pose-to-index formula.
///
/// The shared centre is table-up, not edge-on: edge-on is approached from two distinct
/// azimuths, so a curve merged there would be discontinuous. Table-up is the one pose whose
/// camera position does not depend on the azimuth (see the next function's doc), which makes
/// sharing it between the two halves of one axis correct. The camera frame still turns with
/// the yaw there, so the pole is traced at yaw 0 for every axis, the rating's own pose:
/// `curve[90]` has the same bits on all of them.
///
/// # Why 1° and not coarser (measured)
///
/// Reconstruction error against the true 1°-resolution curve decays roughly linearly with
/// step size (measured against round-brilliant diamond down to 2°/91 pts: 3-5 percentage
/// points), since the curve carries genuine high-frequency structure (individual facets
/// flipping in and out of a fixed light as the stone tilts). That error is disqualifying
/// here since these curves back hard-threshold catalogue filters (e.g. "windowing never
/// exceeds 20% within ±45°"), where it can flip a design in or out of the result set. 1° is
/// also the natural ceiling: finer sampling would only resolve grid-sampling noise.
pub const TILT_ANGLES_DEG: [f32; 181] = build_tilt_angles_deg();

/// Calculates a full-axis, 181-point angular profile spanning the ENTIRE `-90°..=+90°`
/// TILT range for one axis of [`PROFILE_AZIMUTHS_DEG`].
///
/// Tilt is measured AWAY FROM TABLE-UP -- see [`TILT_ANGLES_DEG`]. Returns
/// (Brilliance %, Extinction %, Windowing %) at 1° resolution. It sweeps TILT AWAY FROM
/// TABLE-UP, switching between two opposite azimuths partway through.
///
/// # The tilt-to-pose formula
///
/// For tilt `t` (`-90..=+90°`) on the axis whose positive azimuth is `A =
/// positive_azimuth_deg`:
///
/// ```text
/// cam_pitch = (90 - |t|).to_radians()
/// cam_yaw   = A          when t >= 0
///             A + 180    when t <  0
/// ```
///
/// `t = 0` -> `cam_pitch = 90°`: table-up. `t = ±90` -> `cam_pitch = 0°`: edge-on,
/// approached from the two opposite azimuths. This is the relationship the catalogue's
/// performance filters are phrased against (e.g. "windowing never exceeds 20% within
/// ±45° [of table-up]").
///
/// # Why the negative half is a real sweep, not a mirror
///
/// An asymmetric outline (pear, heart, half-moon) is not 2-fold symmetric geometrically, and
/// the sampling grid of the two halves differs. So `positive_azimuth_deg + 180°` is
/// independently raytraced at every pitch, never derived by reflecting the positive half.
///
/// # Why table-up (not edge-on) is the point that's genuinely shared
///
/// `Camera::new` computes `origin = (d*cos(pitch)*sin(yaw), d*sin(pitch),
/// d*cos(pitch)*cos(yaw))`. At `pitch == 0°` (edge-on), `origin` depends on `yaw` -- the
/// two azimuths put the camera in different places. At `pitch == 90°` (table-up),
/// `origin ≈ (0, d, 0)` for every yaw -- one single camera position. Exactly at the pole
/// `Camera::new` takes `right` along the yaw circle's tangent, so `right`/`up` turn with
/// `yaw` there. Table-up is therefore the one pose in this sweep whose camera position is
/// azimuth-independent, and it is traced once, at yaw 0, and shared between the two halves of
/// every axis (see [`TILT_ANGLES_DEG`]).
///
/// Net cost: `90 + 1 + 90 = 181` raytrace evaluations per axis (the shared table-up
/// point is evaluated once, not twice).
#[must_use]
pub fn evaluate_full_axis_profile_at_azimuth(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    positive_azimuth_deg: f32,
) -> ([f32; 181], [f32; 181], [f32; 181]) {
    evaluate_full_axis_profile_at_azimuth_geom(
        StoneGeometry::planes_only(planes),
        material,
        positive_azimuth_deg,
    )
}

/// [`evaluate_full_axis_profile_at_azimuth`] for a stone with tools; bit-identical to it
/// when `geom.tools` is empty.
///
/// The 181 poses run in parallel on up to the machine's cores (at most 16); see
/// [`evaluate_full_axis_profile_at_azimuth_geom_threaded`] to cap that.
#[must_use]
pub fn evaluate_full_axis_profile_at_azimuth_geom(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    positive_azimuth_deg: f32,
) -> ([f32; 181], [f32; 181], [f32; 181]) {
    evaluate_full_axis_profile_at_azimuth_geom_threaded(geom, material, positive_azimuth_deg, None)
}

/// [`evaluate_full_axis_profile_at_azimuth_geom`] with an explicit worker cap.
///
/// `max_threads` of `None` uses the machine's parallelism (at most 16), `Some(1)` runs
/// serially on the calling thread; a caller that already parallelises across designs (the
/// batch tilt curves) passes its share so lanes x threads stays within the core count.
/// Every pose writes the curve slot it owns, so the result is bit-identical for any thread
/// count. `wasm32` always runs serially.
///
/// The stone is swept polished; [`evaluate_full_axis_profile_at_azimuth_finished_threaded`]
/// is the same sweep for a stone with frosted facets.
#[must_use]
pub fn evaluate_full_axis_profile_at_azimuth_geom_threaded(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    positive_azimuth_deg: f32,
    max_threads: Option<usize>,
) -> ([f32; 181], [f32; 181], [f32; 181]) {
    evaluate_full_axis_profile_at_azimuth_finished_threaded(
        FinishedStone::polished(geom),
        material,
        positive_azimuth_deg,
        max_threads,
    )
}

/// [`evaluate_full_axis_profile_at_azimuth_geom_threaded`] for a stone with facet finishes.
///
/// A frosted facet scatters light diffusely instead of reflecting and refracting it specularly,
/// the way the render tracer's frosted bounce does (see the private `frosted` module), so the
/// tilt curves of a frosted design differ from its polished ones.
///
/// With no frosted facet in `stone.finishes` (including an empty list) this IS the polished
/// sweep, bit for bit. A frosted stone's curves are a Monte Carlo estimate, reproducible:
/// the draws are a pure function of each ray, so they do not depend on the thread count.
#[must_use]
pub fn evaluate_full_axis_profile_at_azimuth_finished_threaded(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    positive_azimuth_deg: f32,
    max_threads: Option<usize>,
) -> ([f32; 181], [f32; 181], [f32; 181]) {
    let readings = axis_readings(stone, material, positive_azimuth_deg, max_threads);
    display_curves(&readings).into()
}

/// The brilliance, extinction and windowing curves of one axis, 181 tilt samples each.
pub type AxisCurveTriple = ([f32; 181], [f32; 181], [f32; 181]);

/// [`evaluate_full_axis_profile_at_azimuth`] with a hook before every evaluation.
///
/// `step` is called before each of the [`EVALUATIONS_PER_AXIS`] raytrace evaluations and
/// can stop the sweep by answering `false` (then `None`). Callers use it to report progress
/// and to honour cancel between points; with a `step` that
/// always answers `true` the result is bit-identical to
/// [`evaluate_full_axis_profile_at_azimuth`]'s.
///
/// # Errors
///
/// Returns [`WorkerSpawnError`] when a worker thread cannot be spawned.
pub fn evaluate_full_axis_profile_at_azimuth_stepped(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    positive_azimuth_deg: f32,
    step: &mut dyn FnMut() -> bool,
) -> Result<Option<AxisCurveTriple>, WorkerSpawnError> {
    evaluate_full_axis_profile_at_azimuth_stepped_geom(
        StoneGeometry::planes_only(planes),
        material,
        positive_azimuth_deg,
        step,
    )
}

/// [`evaluate_full_axis_profile_at_azimuth_stepped`] for a stone with tools;
/// bit-identical to it when `geom.tools` is empty.
///
/// # Errors
///
/// Returns [`WorkerSpawnError`] when a worker thread cannot be spawned.
pub fn evaluate_full_axis_profile_at_azimuth_stepped_geom(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    positive_azimuth_deg: f32,
    step: &mut dyn FnMut() -> bool,
) -> Result<Option<AxisCurveTriple>, WorkerSpawnError> {
    evaluate_full_axis_profile_at_azimuth_stepped_geom_threaded(
        geom,
        material,
        positive_azimuth_deg,
        None,
        step,
    )
}

/// [`evaluate_full_axis_profile_at_azimuth_stepped_geom`] with an explicit worker cap (see
/// [`evaluate_full_axis_profile_at_azimuth_geom_threaded`]).
///
/// `step` runs on the calling thread only, never concurrently, and is asked in evaluation
/// order; on a parallel run it is asked a few evaluations per worker ahead of the work (so
/// progress leads the finished poses by a few milliseconds) and the first `false` stops the
/// sweep before the next batch starts. Serial runs interleave ask and evaluate.
///
/// # Errors
///
/// Returns [`WorkerSpawnError`] when a worker thread cannot be spawned.
pub fn evaluate_full_axis_profile_at_azimuth_stepped_geom_threaded(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    positive_azimuth_deg: f32,
    max_threads: Option<usize>,
    step: &mut dyn FnMut() -> bool,
) -> Result<Option<AxisCurveTriple>, WorkerSpawnError> {
    evaluate_full_axis_profile_at_azimuth_stepped_finished_threaded(
        FinishedStone::polished(geom),
        material,
        positive_azimuth_deg,
        max_threads,
        step,
    )
}

/// [`evaluate_full_axis_profile_at_azimuth_stepped_geom_threaded`] for a stone with facet
/// finishes.
///
/// The hook and thread rules are those there; the curves are
/// [`evaluate_full_axis_profile_at_azimuth_finished_threaded`]'s, so a list with no frosted
/// facet gives the polished sweep bit for bit.
///
/// # Errors
///
/// Returns [`WorkerSpawnError`] when a worker thread cannot be spawned.
pub fn evaluate_full_axis_profile_at_azimuth_stepped_finished_threaded(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    positive_azimuth_deg: f32,
    max_threads: Option<usize>,
    step: &mut dyn FnMut() -> bool,
) -> Result<Option<AxisCurveTriple>, WorkerSpawnError> {
    let readings = axis_readings_stepped(stone, material, positive_azimuth_deg, max_threads, step)?;
    Ok(readings.map(|readings| display_curves(&readings).into()))
}

/// Raytrace evaluations one full-axis profile costs: the shared table-up pole, then 90
/// pitches (0..=89) at each of the two opposite azimuths.
pub const EVALUATIONS_PER_AXIS: usize = 181;

#[cfg(test)]
mod tests;
