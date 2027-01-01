//! The pose entry points on the screening grid: what a search ranks its proposals with.
//!
//! A screening figure is a figure of a pose on a grid of [`SCREEN_GRID`] cells a side. It is
//! for ranking the proposals of a search among themselves. A figure that is shown, stored or
//! compared with a stone's own figure comes from the entry points on the face-up grid.

use super::{FaceUpTone, MetricsWanted, observe_under, pose_tone_on};
use crate::{
    color::metrics::{
        finished::FinishedStone,
        model::SCREEN_GRID,
        tone::ToneAccumulator,
        types::{GemOpticalMetrics, ObservedOpticalMetrics},
    },
    observation::Observation,
    optics::{materials::GemMaterial, raytracer::EnvironmentSource},
};

/// The core figures of one view of `stone` on the screening grid.
///
/// The camera stands at `cam_yaw` and `cam_pitch` (radians) and the stone is rated under the sky
/// and head of `environment`.
#[must_use]
pub fn evaluate_screening_metrics_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> GemOpticalMetrics {
    evaluate_screening_metrics_core_observed(stone, material, cam_yaw, cam_pitch, environment)
        .into_display()
}

/// [`evaluate_screening_metrics_finished`] plus the [`FaceUpTone`] of the same trace.
#[must_use]
pub fn evaluate_screening_metrics_with_tone_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> (GemOpticalMetrics, Observation<FaceUpTone>) {
    pose_tone_on(
        SCREEN_GRID,
        stone,
        material,
        (cam_yaw, cam_pitch),
        environment,
        MetricsWanted::CONSUMED_ONLY,
        ToneAccumulator::observe_returning,
    )
}

/// The full set of one view of `stone` on the screening grid, with coverage.
///
/// The screening twin of
/// [`evaluate_gem_optical_metrics_observed`](super::evaluate_gem_optical_metrics_observed), for
/// a search that ranks proposals on Fire and Scintillation too.
#[must_use]
pub fn evaluate_screening_metrics_observed(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> ObservedOpticalMetrics {
    observe_under(
        stone,
        material,
        (cam_yaw, cam_pitch),
        SCREEN_GRID,
        environment,
        MetricsWanted::ALL,
    )
}

/// [`evaluate_screening_metrics_observed`] for the core set: Fire and Scintillation are not
/// requested.
#[must_use]
pub fn evaluate_screening_metrics_core_observed(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> ObservedOpticalMetrics {
    observe_under(
        stone,
        material,
        (cam_yaw, cam_pitch),
        SCREEN_GRID,
        environment,
        MetricsWanted::CONSUMED_ONLY,
    )
}

#[cfg(test)]
mod tests;
