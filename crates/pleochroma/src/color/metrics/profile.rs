//! Angular-profile sweeps built on [`super::evaluate::evaluate_gem_optical_metrics`]:
//! the fixed-azimuth elevation sweep ([`evaluate_angular_profile_at_azimuth`],
//! [`evaluate_angular_profile`]) and the full `-90..=90°` tilt-away-from-table-up
//! sweep ([`evaluate_full_axis_profile_at_azimuth`]).

use super::{
    finished::FinishedStone,
    pose_batch::{AxisCurves, run_poses, sweep_axes, sweep_axes_gated},
    prepared::PreparedEval,
    types::PROFILE_ANGLES_DEG,
};
use crate::{
    geometry::{plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{materials::GemMaterial, raytracer::EnvironmentSource},
};

/// Camera azimuths the Tilt Performance dialog sweeps a full tilt-elevation profile at,
/// in degrees -- see [`evaluate_angular_profile_at_azimuth`].
///
/// `0.0` looks straight down whatever direction `RenderContext::yaw == 0.0` frames (for
/// an elongated outline -- marquise, emerald cut, pear -- conventionally the table's
/// long axis). Each further entry rotates the viewpoint another 45° around the
/// table-normal axis, so `90.0` looks down the perpendicular ("width") axis and `45.0`/
/// `135.0` bisect the two -- tilting toward a non-round stone's long vs. short axis
/// windows very differently, information a single azimuth-0 sweep hides.
pub const PROFILE_AZIMUTHS_DEG: [f32; 4] = [0.0, 45.0, 90.0, 135.0];

/// Calculates a 19-point angular profile of (Brilliance %, Extinction %, Windowing %)
/// at an explicit camera azimuth.
///
/// Sampled over `PoV` tilt elevation in exact 5° steps
/// (see [`PROFILE_ANGLES_DEG`]). `cam_yaw` is in radians, matching
/// `evaluate_gem_optical_metrics`'s own convention -- see [`PROFILE_AZIMUTHS_DEG`] for
/// the four-azimuth convention the Tilt Performance dialog's axis switcher uses.
/// [`evaluate_angular_profile`] is just this function called at `cam_yaw: 0.0`.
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

/// [`evaluate_angular_profile_at_azimuth`] for a stone with tools; bit-identical to it
/// when `geom.tools` is empty.
///
/// Every facet is polished; [`evaluate_angular_profile_at_azimuth_finished`] takes the
/// finishes too.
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

/// [`evaluate_angular_profile_at_azimuth_geom`] for a stone with facet finishes.
///
/// A frosted facet scatters light diffusely, the way the render tracer's frosted bounce does,
/// so the curves of a frosted design differ from its polished ones. With no frosted facet in
/// `stone.finishes` (including an empty list) this IS the polished profile, bit for bit; a
/// frosted stone's curves are reproducible Monte Carlo estimates.
#[must_use]
pub fn evaluate_angular_profile_at_azimuth_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    environment: EnvironmentSource<'_>,
) -> ([f32; 19], [f32; 19], [f32; 19]) {
    sample_elevation_sweep(
        stone,
        material,
        cam_yaw,
        &PROFILE_ANGLES_DEG,
        environment,
        None,
    )
    // Without a `step` hook the sweep is never stopped, so this is always `Some`; the
    // all-placeholder curves keep the function total without a panic path.
    .unwrap_or(([0.0; 19], [0.0; 19], [0.0; 19]))
}

/// [`evaluate_angular_profile_at_azimuth_geom`] with a hook before every pose.
///
/// `step` is called before each of the 19 pose evaluations, in order, and can stop the
/// sweep by answering `false` (then `None`, nothing further is evaluated). The live
/// metrics worker uses it to abandon a profile whose inputs were superseded; with a `step`
/// that always answers `true` the result is bit-identical to the plain function's (same
/// per-pose evaluations, same order). `cam_yaw` is in radians, as there.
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

/// [`evaluate_angular_profile_at_azimuth_geom_stepped`] for a stone with facet finishes.
///
/// The hook rules are those there; the curves are
/// [`evaluate_angular_profile_at_azimuth_finished`]'s.
#[must_use]
pub fn evaluate_angular_profile_at_azimuth_finished_stepped(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    environment: EnvironmentSource<'_>,
    step: &mut dyn FnMut() -> bool,
) -> Option<([f32; 19], [f32; 19], [f32; 19])> {
    sample_elevation_sweep(
        stone,
        material,
        cam_yaw,
        &PROFILE_ANGLES_DEG,
        environment,
        Some(step),
    )
}

/// The per-angle sampling loop behind [`evaluate_angular_profile_at_azimuth`] (called with
/// `&PROFILE_ANGLES_DEG`, 19 points / 5° steps). Reads only brilliance, extinction and
/// windowing, so it runs the Fire-less pass (bit-identical for those three) on one prepared
/// stone. Serial on purpose: 19 poses are too few to repay the cost of spawning threads.
/// Const-generic over `N` so one body serves any grid without a `Vec` allocation per sweep.
///
/// With `step: Some(..)` the hook is asked before each pose and the first `false` returns
/// `None`; with `None` every pose runs and the result is always `Some`. Both modes call
/// the same per-pose evaluation in the same order, so the curves are bit-identical.
fn sample_elevation_sweep<const N: usize>(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    angles_deg: &[f32; N],
    environment: EnvironmentSource<'_>,
    step: Option<&mut dyn FnMut() -> bool>,
) -> Option<([f32; N], [f32; N], [f32; N])> {
    let prepared = PreparedEval::new_finished(stone.geom, stone.finishes, material, environment);
    let poses = angles_deg.map(|deg| (cam_yaw, deg.to_radians()));
    let triples = match step {
        None => run_poses(prepared.as_ref(), &poses, 1),
        Some(step) => {
            let mut triples = Vec::with_capacity(N);
            for pose in &poses {
                if !step() {
                    return None;
                }
                triples.extend(run_poses(prepared.as_ref(), std::slice::from_ref(pose), 1));
            }
            triples
        }
    };

    let mut brilliance_curve = [0.0f32; N];
    let mut extinction_curve = [0.0f32; N];
    let mut windowing_curve = [0.0f32; N];
    for (i, [brilliance, extinction, windowing]) in triples.into_iter().enumerate() {
        brilliance_curve[i] = brilliance;
        extinction_curve[i] = extinction;
        windowing_curve[i] = windowing;
    }

    Some((brilliance_curve, extinction_curve, windowing_curve))
}

/// Whether the profile functions measure `geom`.
///
/// `false` for an empty plane set, whose
/// curves (the tuple-returning profile functions) are the neutral placeholders, a constant
/// 85 / 5 / 5, not measurements. A filter over those curves must skip such a stone;
/// [`AxisProfile`](super::AxisProfile) carries the same fact as its `measured` field.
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
/// is what [`PROFILE_ANGLES_DEG`] is). `TILT_ANGLES_DEG[90] == 0.0` is the shared
/// table-up/face-up pole (camera pitch 90°) every axis's curve passes through; `[0]`
/// and `[180]` are both edge-on/profile (camera pitch 0°), reached from the two
/// opposite azimuths of the axis pair -- see [`evaluate_full_axis_profile_at_azimuth`]'s
/// doc comment for the full geometry and the pose-to-index formula.
///
/// The shared centre is table-up, not edge-on: edge-on is approached from two distinct
/// azimuths, so a curve merged there would be discontinuous. Table-up is the one pose whose
/// camera position does not depend on the azimuth (see the next function's doc), which makes
/// sharing it between the two halves of one axis correct. The camera frame still turns with
/// the yaw there, so the grid of one axis is turned by that axis's azimuth: the shared pole
/// value of axes 0 and 90 degrees is sampled with one set of grid points, that of axes 45
/// and 135 degrees with another, and `curve[90]` differs between axes by grid quantisation.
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
/// (Brilliance %, Extinction %, Windowing %) at 1° resolution. A different
/// parameterisation of the same [`evaluate_gem_optical_metrics`] machinery, not a
/// replacement for [`evaluate_angular_profile_at_azimuth`] (which sweeps camera
/// ELEVATION at a single fixed azimuth): this one sweeps TILT AWAY FROM TABLE-UP,
/// switching between two opposite azimuths partway through. Do not "unify"
/// the two -- they answer different questions.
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
/// [`evaluate_gem_optical_metrics`] takes a FIXED environment (for the studio rigs, one
/// light pose). Tilting toward vs. away from the light gives genuinely different
/// brilliance, extinction and windowing, even for a symmetric round brilliant, and an
/// asymmetric outline (pear, heart, half-moon) is not 2-fold symmetric geometrically either. So
/// `positive_azimuth_deg + 180°` is independently raytraced at every pitch, never
/// derived by reflecting the positive half.
///
/// # Why table-up (not edge-on) is the point that's genuinely shared
///
/// `Camera::new` computes `origin = (d*cos(pitch)*sin(yaw), d*sin(pitch),
/// d*cos(pitch)*cos(yaw))`. At `pitch == 0°` (edge-on), `origin` depends on `yaw` -- the
/// two azimuths put the camera in different places. At `pitch == 90°` (table-up),
/// `origin ≈ (0, d, 0)` for every yaw -- one single camera position. Exactly at the pole
/// `Camera::new` takes `right` along the yaw circle's tangent, so `right`/`up` turn with
/// `yaw` there. Table-up is therefore the one pose in this sweep whose camera position is
/// azimuth-independent, and the grid and the aperture bundle are symmetric under 180
/// degrees, which is what makes evaluating it once and sharing it between the two halves of
/// one axis correct rather than merely convenient (see [`TILT_ANGLES_DEG`]).
///
/// Net cost: `90 + 1 + 90 = 181` raytrace evaluations per axis (the shared table-up
/// point is evaluated once, not twice).
#[must_use]
pub fn evaluate_full_axis_profile_at_azimuth(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    positive_azimuth_deg: f32,
    environment: EnvironmentSource<'_>,
) -> ([f32; 181], [f32; 181], [f32; 181]) {
    evaluate_full_axis_profile_at_azimuth_geom(
        StoneGeometry::planes_only(planes),
        material,
        positive_azimuth_deg,
        environment,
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
    environment: EnvironmentSource<'_>,
) -> ([f32; 181], [f32; 181], [f32; 181]) {
    evaluate_full_axis_profile_at_azimuth_geom_threaded(
        geom,
        material,
        positive_azimuth_deg,
        environment,
        None,
    )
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
    environment: EnvironmentSource<'_>,
    max_threads: Option<usize>,
) -> ([f32; 181], [f32; 181], [f32; 181]) {
    evaluate_full_axis_profile_at_azimuth_finished_threaded(
        FinishedStone::polished(geom),
        material,
        positive_azimuth_deg,
        environment,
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
/// sweep, bit for bit. A frosted stone's curves are a Monte Carlo estimate over the fan's
/// rays, reproducible: the draws are a pure function of each ray, so they do not depend on
/// the thread count.
#[must_use]
pub fn evaluate_full_axis_profile_at_azimuth_finished_threaded(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    positive_azimuth_deg: f32,
    environment: EnvironmentSource<'_>,
    max_threads: Option<usize>,
) -> ([f32; 181], [f32; 181], [f32; 181]) {
    let [curves]: [AxisCurves; 1] = sweep_axes(
        stone,
        material,
        environment,
        &[positive_azimuth_deg],
        max_threads,
    )
    .axes
    .try_into()
    // An ungated sweep returns one curve set per azimuth; the all-placeholder set keeps
    // this total without a panic path.
    .unwrap_or([[[0.0; 181]; 3]]);
    curves.into()
}

/// [`evaluate_full_axis_profile_at_azimuth`] with a hook before every evaluation.
///
/// `step` is called before each of the [`EVALUATIONS_PER_AXIS`] raytrace evaluations and
/// can stop the sweep by answering `false` (then `None`). Callers use it to report progress
/// and to honour cancel between points; with a `step` that
/// always answers `true` the result is bit-identical to
/// [`evaluate_full_axis_profile_at_azimuth`]'s.
#[must_use]
pub fn evaluate_full_axis_profile_at_azimuth_stepped(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    positive_azimuth_deg: f32,
    environment: EnvironmentSource<'_>,
    step: &mut dyn FnMut() -> bool,
) -> Option<([f32; 181], [f32; 181], [f32; 181])> {
    evaluate_full_axis_profile_at_azimuth_stepped_geom(
        StoneGeometry::planes_only(planes),
        material,
        positive_azimuth_deg,
        environment,
        step,
    )
}

/// [`evaluate_full_axis_profile_at_azimuth_stepped`] for a stone with tools;
/// bit-identical to it when `geom.tools` is empty.
#[must_use]
pub fn evaluate_full_axis_profile_at_azimuth_stepped_geom(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    positive_azimuth_deg: f32,
    environment: EnvironmentSource<'_>,
    step: &mut dyn FnMut() -> bool,
) -> Option<([f32; 181], [f32; 181], [f32; 181])> {
    evaluate_full_axis_profile_at_azimuth_stepped_geom_threaded(
        geom,
        material,
        positive_azimuth_deg,
        environment,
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
#[must_use]
pub fn evaluate_full_axis_profile_at_azimuth_stepped_geom_threaded(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    positive_azimuth_deg: f32,
    environment: EnvironmentSource<'_>,
    max_threads: Option<usize>,
    step: &mut dyn FnMut() -> bool,
) -> Option<([f32; 181], [f32; 181], [f32; 181])> {
    evaluate_full_axis_profile_at_azimuth_stepped_finished_threaded(
        FinishedStone::polished(geom),
        material,
        positive_azimuth_deg,
        environment,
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
#[must_use]
pub fn evaluate_full_axis_profile_at_azimuth_stepped_finished_threaded(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    positive_azimuth_deg: f32,
    environment: EnvironmentSource<'_>,
    max_threads: Option<usize>,
    step: &mut dyn FnMut() -> bool,
) -> Option<([f32; 181], [f32; 181], [f32; 181])> {
    let sweep = sweep_axes_gated(
        stone,
        material,
        environment,
        &[positive_azimuth_deg],
        max_threads,
        &mut |_axis| step(),
    )?;
    let [curves]: [AxisCurves; 1] = sweep.axes.try_into().ok()?;
    Some(curves.into())
}

/// Raytrace evaluations one full-axis profile costs: the shared table-up pole, then 90
/// pitches (0..=89) at each of the two opposite azimuths.
pub const EVALUATIONS_PER_AXIS: usize = 181;

/// Calculates a 19-point angular profile of (Brilliance %, Extinction %, Windowing %)
/// at the canonical (0°) camera azimuth.
///
/// See [`evaluate_angular_profile_at_azimuth`] for the general form this delegates to,
/// and [`PROFILE_AZIMUTHS_DEG`] for what the other three azimuths mean. Sampled over
/// `PoV` tilt elevation angles in exact 5° steps: [0°, 5°, 10°, 15°, 20°, 25°, 30°,
/// 35°, 40°, 45°, 50°, 55°, 60°, 65°, 70°, 75°, 80°, 85°, 90°].
#[must_use]
pub fn evaluate_angular_profile(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
) -> ([f32; 19], [f32; 19], [f32; 19]) {
    evaluate_angular_profile_at_azimuth(planes, material, 0.0, environment)
}

/// [`evaluate_angular_profile`] for a stone with tools; bit-identical to it when
/// `geom.tools` is empty.
#[must_use]
pub fn evaluate_angular_profile_geom(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
) -> ([f32; 19], [f32; 19], [f32; 19]) {
    evaluate_angular_profile_finished(FinishedStone::polished(geom), material, environment)
}

/// [`evaluate_angular_profile_geom`] for a stone with facet finishes; see
/// [`evaluate_angular_profile_at_azimuth_finished`].
#[must_use]
pub fn evaluate_angular_profile_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
) -> ([f32; 19], [f32; 19], [f32; 19]) {
    evaluate_angular_profile_at_azimuth_finished(stone, material, 0.0, environment)
}

/// [`evaluate_angular_profile_geom`] with a hook before every pose; see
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

/// [`evaluate_angular_profile_geom_stepped`] for a stone with facet finishes; see
/// [`evaluate_angular_profile_at_azimuth_finished_stepped`].
#[must_use]
pub fn evaluate_angular_profile_finished_stepped(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    step: &mut dyn FnMut() -> bool,
) -> Option<([f32; 19], [f32; 19], [f32; 19])> {
    evaluate_angular_profile_at_azimuth_finished_stepped(stone, material, 0.0, environment, step)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{geometry::cuts::StandardGemCuts, optics::raytracer::LightingPreset};

    fn bits(curves: &([f32; 19], [f32; 19], [f32; 19])) -> Vec<u32> {
        curves
            .0
            .iter()
            .chain(&curves.1)
            .chain(&curves.2)
            .map(|value| value.to_bits())
            .collect()
    }

    /// A hook that always agrees leaves the sweep bit-identical to the plain one, and is
    /// asked exactly once per pose.
    #[test]
    fn the_stepped_profile_equals_the_plain_profile() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
        let geom = StoneGeometry::planes_only(&planes);

        let plain = evaluate_angular_profile_geom(geom, &material, environment);
        let mut asked = 0;
        let stepped =
            evaluate_angular_profile_geom_stepped(geom, &material, environment, &mut || {
                asked += 1;
                true
            })
            .expect("a hook that never refuses completes the sweep");

        assert_eq!(asked, 19);
        assert_eq!(bits(&plain), bits(&stepped));
        assert_eq!(bits(&plain).len(), 57);
    }

    /// The first refusal stops the sweep: `None`, and no pose after the refused one runs.
    #[test]
    fn a_refusing_hook_stops_the_profile_sweep() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = GemMaterial::diamond();
        let environment = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
        let geom = StoneGeometry::planes_only(&planes);

        let mut asked = 0;
        let stopped =
            evaluate_angular_profile_geom_stepped(geom, &material, environment, &mut || {
                asked += 1;
                asked < 5
            });

        assert!(stopped.is_none());
        assert_eq!(asked, 5, "four approved poses, then the fifth ask refuses");
    }
}
