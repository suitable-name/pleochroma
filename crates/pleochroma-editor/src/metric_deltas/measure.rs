//! The measuring calls of the compare window and the tilt-average arithmetic: plain calls
//! into `pleochroma::color::metrics`; they hold no state.
//!
//! Every measurement runs under the canonical grading environment, so the caller cannot
//! pass another lighting. The tilt sweep runs on the core's scoped worker threads (an
//! inline loop on wasm), so a front end calls them off its UI thread.

use super::OpticalFigures;
use crate::{rating, sweep::TiltAverages};
use pleochroma::{
    color::metrics::{
        AxisProfile, FinishedStone, GemOpticalMetrics, SweepProgress, TILT_ANGLES_DEG,
        WorkerSpawnError,
    },
    geometry::{GpuFacetPlane, StoneGeometry},
    optics::materials::GemMaterial,
};

/// A figure that was traced keeps its value; one that was not (the placeholder of a stone
/// with no geometry, the neutral fire and scintillation of a Fire-less pass) becomes NaN, the
/// "no value" that [`super::judge`] and the tables leave out.
impl From<GemOpticalMetrics> for OpticalFigures {
    fn from(metrics: GemOpticalMetrics) -> Self {
        let traced = |value: f32, measured: bool| if measured { value } else { f32::NAN };
        Self {
            brilliance_pct: traced(metrics.brilliance_pct, metrics.measured),
            windowing_pct: traced(metrics.windowing_pct, metrics.measured),
            extinction_pct: traced(metrics.extinction_pct, metrics.measured),
            fire_index: traced(
                metrics.fire_index,
                metrics.measured && metrics.fire_and_scintillation_measured,
            ),
            scintillation_pct: traced(
                metrics.scintillation_pct,
                metrics.measured && metrics.fire_and_scintillation_measured,
            ),
            aset: metrics.aset,
        }
    }
}

/// Measures `planes` in `material` under the grading tray, looking straight down on the table.
#[must_use]
pub fn measure_table_up(planes: &[GpuFacetPlane], material: &GemMaterial) -> OpticalFigures {
    measure_table_up_geom(StoneGeometry::planes_only(planes), material)
}

/// [`measure_table_up`] for a stone that may carry concave tools (grooves, dimples).
///
/// With no tools this is bit-identical to [`measure_table_up`], which calls it. Every facet
/// is polished here; [`measure_table_up_finished`] takes the facet finishes too.
#[must_use]
pub fn measure_table_up_geom(geom: StoneGeometry<'_>, material: &GemMaterial) -> OpticalFigures {
    measure_table_up_finished(FinishedStone::polished(geom), material)
}

/// [`measure_table_up_geom`] for a stone with facet finishes (frosted facets, a frosted
/// girdle).
///
/// A frosted facet scatters the traced light the way the render does, so a frosted stone's
/// figures differ from its polished ones. Without a frosted facet in `stone.finishes` this is
/// [`measure_table_up_geom`], bit for bit.
#[must_use]
pub fn measure_table_up_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
) -> OpticalFigures {
    rating::table_up(stone, material).into()
}

/// The tilt performance of `planes` averaged over the four axes and 181 angles, or `None`
/// when `step` stopped the sweep.
///
/// `step` is called before each of the 721 evaluations and stops the sweep by answering `false`.
///
/// # Errors
///
/// [`WorkerSpawnError`] when a pose worker thread could not be started; no pose ran.
pub fn measure_tilt_average(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Result<Option<TiltAverages>, WorkerSpawnError> {
    measure_tilt_average_geom(StoneGeometry::planes_only(planes), material, step)
}

/// [`measure_tilt_average`] for a stone that may carry concave tools.
///
/// With no tools this is bit-identical to [`measure_tilt_average`], which calls it. Every
/// facet is polished here; [`measure_tilt_average_finished`] takes the facet finishes too.
///
/// # Errors
///
/// [`WorkerSpawnError`] when a pose worker thread could not be started; no pose ran.
pub fn measure_tilt_average_geom(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Result<Option<TiltAverages>, WorkerSpawnError> {
    measure_tilt_average_finished(FinishedStone::polished(geom), material, step)
}

/// [`measure_tilt_average_geom`] for a stone with facet finishes.
///
/// A frosted facet scatters the traced light, so the tilt curves of a frosted stone differ
/// from its polished ones. Without a frosted facet in `stone.finishes` this is
/// [`measure_tilt_average_geom`], bit for bit.
///
/// # Errors
///
/// [`WorkerSpawnError`] when a pose worker thread could not be started; no pose ran.
pub fn measure_tilt_average_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Result<Option<TiltAverages>, WorkerSpawnError> {
    Ok(measure_tilt_profiles_finished(stone, material, step)?
        .and_then(|axes| average_axis_profiles(&axes)))
}

/// Whether any of `axes` was traced. A stone with no geometry yields profiles that are all
/// unmeasured placeholders; nothing may be stored or scored from them.
#[must_use]
pub fn any_axis_profile_measured(axes: &[AxisProfile]) -> bool {
    axes.iter().any(|axis| axis.measured)
}

/// The range of the displayed tilt average when the user chose nothing: every tilt.
pub const DEFAULT_DISPLAY_TILT_WINDOW_DEG: u8 = 90;

/// The ranges the preference and the command line offer, in degrees from table up.
pub const DISPLAY_TILT_WINDOW_CHOICES_DEG: [u8; 6] = [15, 20, 30, 45, 60, 90];

/// `raw` when it is one of the choices, else 90.
///
/// The one rule a loaded, hand-edited, dialog-chosen or command-line value passes through.
#[must_use]
pub fn normalize_display_tilt_window_deg(raw: i64) -> u8 {
    DISPLAY_TILT_WINDOW_CHOICES_DEG
        .iter()
        .copied()
        .find(|choice| i64::from(*choice) == raw)
        .unwrap_or(DEFAULT_DISPLAY_TILT_WINDOW_DEG)
}

/// "to ±90°": the words after "Tilt average " in a caption.
#[must_use]
pub fn display_tilt_window_caption(window_deg: u8) -> String {
    format!("to \u{b1}{window_deg}\u{b0}")
}

/// "to 90°": the words inside a sentence ("tilted up to 90° each way").
#[must_use]
pub fn display_tilt_window_plain(window_deg: u8) -> String {
    format!("to {window_deg}\u{b0}")
}

/// The tilts kept on one axis for a window of `window_deg` each way: 181 at 90, 61 at 30.
#[must_use]
pub const fn tilt_angles_within(window_deg: u8) -> u16 {
    2 * window_deg as u16 + 1
}

/// How the sentence about the tilt averages begins: "Averaged over all tilts" at 90 and
/// "Averaged over tilts up to 30°" below it.
#[must_use]
pub fn tilt_sentence_lead(window_deg: u8) -> String {
    if window_deg >= DEFAULT_DISPLAY_TILT_WINDOW_DEG {
        "Averaged over all tilts".to_owned()
    } else {
        format!("Averaged over tilts up to {window_deg}\u{b0}")
    }
}

/// The four 181-point axis profiles of `stone`, or `None` when `step` stopped the sweep or
/// the stone has no geometry to trace (every profile unmeasured).
///
/// The caller keeps them and averages them again with [`average_axis_profiles_within`]
/// whenever the displayed range changes, so a change never traces a pose again.
///
/// # Errors
///
/// [`WorkerSpawnError`] when a pose worker thread could not be started; no pose ran.
pub fn measure_tilt_profiles_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Result<Option<Vec<AxisProfile>>, WorkerSpawnError> {
    Ok(rating::tilt_profiles(stone, material, None, step)?
        .filter(|axes| any_axis_profile_measured(axes)))
}

/// [`measure_tilt_average_finished`] over the tilts up to `max_tilt_deg` only.
///
/// The same 721 poses are traced; the mean keeps the entries with `|tilt| <= max_tilt_deg`
/// ([`average_axis_profiles_within`]). `step` can stop the sweep by answering `false`.
///
/// # Errors
///
/// [`WorkerSpawnError`] when a pose worker thread could not be started; no pose ran.
pub fn measure_tilt_average_within_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    max_tilt_deg: f32,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Result<Option<TiltAverages>, WorkerSpawnError> {
    Ok(measure_tilt_profiles_finished(stone, material, step)?
        .and_then(|axes| average_axis_profiles_within(&axes, max_tilt_deg)))
}

/// The mean of the `(brilliance, windowing, extinction)` points, in f64, narrowed once, or
/// `None` when there is no point.
fn mean_of_points(points: impl Iterator<Item = (f32, f32, f32)>) -> Option<TiltAverages> {
    let mut brilliance = 0.0_f64;
    let mut windowing = 0.0_f64;
    let mut extinction = 0.0_f64;
    let mut samples = 0_u32;
    for (b, w, e) in points {
        brilliance += f64::from(b);
        windowing += f64::from(w);
        extinction += f64::from(e);
        samples += 1;
    }
    if samples == 0 {
        return None;
    }
    let samples = f64::from(samples);
    let [brilliance_pct, windowing_pct, extinction_pct] = [
        brilliance / samples,
        windowing / samples,
        extinction / samples,
    ]
    .map(pleochroma::cast::f64_to_f32);
    Some(TiltAverages {
        brilliance_pct,
        windowing_pct,
        extinction_pct,
    })
}

/// The mean brilliance, windowing and extinction over the tilts of `axes` up to
/// `max_tilt_deg` from table up, both ways.
///
/// Each axis holds 181 points, one per degree from -90 to +90 (`TILT_ANGLES_DEG`). A window of
/// 30 degrees keeps 61 points on each of the four axes, 244 in all. No new pose is traced.
/// A profile with `measured == false` (a stone with no geometry) adds no point, so the
/// placeholder curves never enter a mean. `None` when no point is left: no axes, only
/// unmeasured ones, or a window that keeps no tilt.
#[must_use]
pub fn average_axis_profiles_within(
    axes: &[AxisProfile],
    max_tilt_deg: f32,
) -> Option<TiltAverages> {
    mean_of_points(axes.iter().filter(|axis| axis.measured).flat_map(|axis| {
        TILT_ANGLES_DEG
            .iter()
            .enumerate()
            .filter(move |(_, tilt)| tilt.abs() <= max_tilt_deg)
            .map(move |(index, _)| {
                (
                    axis.brilliance[index],
                    axis.windowing[index],
                    axis.extinction[index],
                )
            })
    }))
}

/// The mean brilliance, windowing and extinction over every point of `axes` (all tilts to
/// +-90 degrees).
///
/// Unmeasured profiles (`measured == false`) add no point, and `None` means no profile was
/// measured.
///
/// This is the score of Optimize, Angle Sweep, Retarget and Tune. The figure a person reads
/// for a design is [`average_axis_profiles_within`] with the displayed range, which is this
/// same mean at the default of [`DEFAULT_DISPLAY_TILT_WINDOW_DEG`].
#[must_use]
pub fn average_axis_profiles(axes: &[AxisProfile]) -> Option<TiltAverages> {
    mean_of_points(axes.iter().filter(|axis| axis.measured).flat_map(|axis| {
        axis.brilliance
            .iter()
            .zip(&axis.windowing)
            .zip(&axis.extinction)
            .map(|((b, w), e)| (*b, *w, *e))
    }))
}

#[cfg(test)]
mod tests;
