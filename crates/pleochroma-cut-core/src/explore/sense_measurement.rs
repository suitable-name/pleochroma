//! Trace one complete set of optical measurements for sensing or final scoring.

use super::{
    observations::{
        CANCELLED, INVALID_INPUT, NO_SAMPLES, RatedTilt, finite, observed_table_up, percentages,
        rated_tilt, required, validate_lightness, validate_pattern, validate_table_up,
    },
    sense::{DARK_POCKET_MIN_POSES, MeasuredFigures},
    types::{PathFigures, ShapeFigures, TableUpFigures},
};
use crate::optimize::canonical_environment;
use pleochroma::{
    color::metrics::{
        FinishedStone, PatternFigures, PatternRequest, StoneOutline, TiltWindow, dark_pocket_pct,
        evaluate_gem_optical_metrics_observed_while, evaluate_pattern_stack_finished,
        evaluate_region_lightness_finished, evaluate_tilt_window_observed_while, pattern_figures,
    },
    observation::ObservationStatus,
    optics::{
        materials::GemMaterial,
        raytracer::{EnvironmentSource, camera::FACE_UP_PITCH},
    },
};
pub(super) fn check_cancel(cancel: &(dyn Fn() -> bool + Sync)) -> Result<(), ObservationStatus> {
    if cancel() { Err(CANCELLED) } else { Ok(()) }
}

pub(super) fn require_trace<T>(
    value: Option<T>,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<T, ObservationStatus> {
    check_cancel(cancel)?;
    value.ok_or(NO_SAMPLES)
}

pub(super) fn table_up_figures(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<TableUpFigures, ObservationStatus> {
    let measured = evaluate_gem_optical_metrics_observed_while(
        stone, material, (0.0, FACE_UP_PITCH), environment, cancel,
    )
    .ok_or(CANCELLED)?;
    observed_table_up(&measured, true)
}

fn rock_figures(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    request: &PatternRequest,
    max_threads: Option<usize>,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<(PatternFigures, f32), ObservationStatus> {
    let stack = require_trace(
        evaluate_pattern_stack_finished(stone, material, request, max_threads, cancel),
        cancel,
    )?;
    let figures = pattern_figures(&stack);
    validate_pattern(&figures)?;
    Ok((figures, dark_pocket_pct(&stack, DARK_POCKET_MIN_POSES)))
}

pub(super) fn trace_tilt(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    max_threads: Option<usize>,
    range: u16,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<TiltWindow, ObservationStatus> {
    check_cancel(cancel)?;
    let window =
        evaluate_tilt_window_observed_while(stone, material, max_threads, range, cancel)
            .map_err(|coverage| coverage.status)?;
    check_cancel(cancel)?;
    required(window.means_within(range))?;
    Ok(window.into_display())
}

pub(super) fn trace_lightness(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    max_threads: Option<usize>,
    wanted: bool,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<Option<[f32; 3]>, ObservationStatus> {
    if !wanted {
        return Ok(None);
    }
    let readings = require_trace(
        evaluate_region_lightness_finished(stone, material, environment, max_threads, cancel),
        cancel,
    )?;
    finite(readings)?;
    Ok(Some(readings))
}

/// Measures a solved stone under the grading tray. Only complete measurements are returned.
#[must_use]
pub fn measure_stone(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    tilt_rating_range_deg: u16,
    max_threads: Option<usize>,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Option<MeasuredFigures> {
    measure_stone_observed(stone, material, tilt_rating_range_deg, max_threads, cancel).ok()
}

/// Measures the table-up pose, both rock grids, the tilt window and, when needed, region lightness.
///
/// # Errors
///
/// Returns the observation status of the first measurement that could not be completed.
pub fn measure_stone_observed(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    range: u16,
    max_threads: Option<usize>,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<MeasuredFigures, ObservationStatus> {
    check_cancel(cancel)?;
    let own = stone
        .outline()
        .is_none()
        .then(|| StoneOutline::measure(stone.geometry().planes));
    let stone = own
        .as_ref()
        .map_or(stone, |outline| stone.with_outline(outline));
    let environment = canonical_environment();
    let table_up = table_up_figures(stone, material, environment, cancel)?;
    let (pattern, pocket) = rock_figures(
        stone,
        material,
        &PatternRequest::rock(),
        max_threads,
        cancel,
    )?;
    let (pattern_second_grid, _) = rock_figures(
        stone,
        material,
        &PatternRequest::second_grid(),
        max_threads,
        cancel,
    )?;
    let tilt = trace_tilt(stone, material, max_threads, range, cancel)?;
    let region_lightness = trace_lightness(
        stone,
        material,
        environment,
        max_threads,
        material.absorbs(),
        cancel,
    )?;
    Ok(MeasuredFigures {
        table_up,
        pattern,
        pattern_second_grid,
        dark_pocket_pct: pocket,
        tilt,
        region_lightness,
    })
}

pub(super) fn validate_measurement(
    measured: &MeasuredFigures,
    range: u16,
    lightness_required: bool,
) -> Result<RatedTilt, ObservationStatus> {
    if measured.tilt.max_tilt_deg != range {
        return Err(INVALID_INPUT);
    }
    validate_table_up(&measured.table_up, true)?;
    validate_pattern(&measured.pattern)?;
    validate_pattern(&measured.pattern_second_grid)?;
    percentages([measured.dark_pocket_pct])?;
    validate_lightness(measured.region_lightness, lightness_required)?;
    rated_tilt(&measured.tilt, range)
}

/// Adds the derived tilt figures and shape to a complete measurement.
///
/// # Errors
///
/// Returns the status of an incomplete or invalid observation.
pub fn path_figures(
    measured: MeasuredFigures,
    shape: ShapeFigures,
) -> Result<PathFigures, ObservationStatus> {
    let range = measured.tilt.max_tilt_deg;
    let tilt = validate_measurement(&measured, range, false)?;
    Ok(PathFigures {
        table_up: measured.table_up,
        pattern: measured.pattern,
        pattern_second_grid: measured.pattern_second_grid,
        dark_pocket_pct: measured.dark_pocket_pct,
        small_tilt_windowing_pct: tilt.small_windowing_pct,
        tilt: measured.tilt,
        tilt_means: tilt.means,
        tilt_rating_range_deg: range,
        shape,
    })
}
