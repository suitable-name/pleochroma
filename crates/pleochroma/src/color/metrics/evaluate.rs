//! The pose entry points of the optical figures: each rates one view of a stone.
//!
//! An entry point rates under the sky and head that [`metric_sky`] gives its environment, on a
//! grid of [`FACE_GRID`] cells a side. Every ray of that grid is followed along every branch of
//! its light until the branch has left the stone or is too weak to matter, and the figures are
//! sums over the directions the light leaves in ([`evaluate_pose_figures`]). The canonical
//! environment is the rated standard: an even dome about the viewer with a head of 16 degrees.
//!
//! There are two sets. The full set holds every figure. The core set leaves out Fire,
//! Scintillation and the rock difference, which need four more views of the stone; its Fire and
//! Scintillation carry the neutral placeholder values, so a caller that shows them asks for the
//! full set.
//!
//! An environment that gives white paper no light has no figures: the observation is
//! unavailable for a missing reference and nothing is traced.
//!
//! The entry points with a tone ([`evaluate_gem_optical_metrics_with_tone`]) read the
//! [`FaceUpTone`] from the leaves of the same trace, under the lighting preset of the
//! environment.
//!
//! The screening entry points ([`evaluate_screening_metrics_finished`]) rate on the coarser grid
//! of [`SCREEN_GRID`](super::model::SCREEN_GRID) cells a side, for a search that ranks its
//! proposals.

use super::{
    finished::FinishedStone,
    ledger::{LightnessGrid, metric_sky},
    model::FACE_GRID,
    pose_figures::{
        evaluate_pose_figures, sum_pose_figures, tone_of_trace, trace_pose_set_prepared,
        traced_lightness_grid, unreferenced,
    },
    prepared::PreparedEval,
    tone::{FaceUpTone, ToneAccumulator, ToneIlluminant},
    types::{GemOpticalMetrics, ObservedOpticalMetrics},
};
use crate::{
    geometry::{plane::GpuFacetPlane, tool::StoneGeometry},
    observation::{Observation, ObservationReason, ObservationStatus},
    optics::{materials::GemMaterial, raytracer::EnvironmentSource},
};

mod screening;

pub use screening::{
    evaluate_screening_metrics_core_observed, evaluate_screening_metrics_finished,
    evaluate_screening_metrics_observed, evaluate_screening_metrics_with_tone_finished,
};

/// Which outputs of a pose evaluation the caller reads.
///
/// Fire and Scintillation cost more traces than the other figures together, so a caller that
/// reads neither, as the tilt sweep and the optimizer do, asks for
/// [`MetricsWanted::CONSUMED_ONLY`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MetricsWanted {
    /// Measure Fire, Scintillation and the rock difference.
    pub(super) fire_and_scintillation: bool,
}

impl MetricsWanted {
    /// Every figure.
    pub const ALL: Self = Self {
        fire_and_scintillation: true,
    };
    /// Every figure but Fire, Scintillation and the rock difference, which are not computed.
    pub const CONSUMED_ONLY: Self = Self {
        fire_and_scintillation: false,
    };
}

/// One view of `stone` under the sky and head of `environment`, on `grid` cells a side.
pub(super) fn observe_under(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    pose: (f32, f32),
    grid: u16,
    environment: EnvironmentSource<'_>,
    wanted: MetricsWanted,
) -> ObservedOpticalMetrics {
    metric_sky(&environment).map_or_else(
        || unreferenced(wanted),
        |(sky, head)| evaluate_pose_figures(stone, material, pose, grid, &sky, head, wanted),
    )
}

/// The figures and the tone of one view on the face grid.
fn pose_figures_with_tone(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    pose: (f32, f32),
    environment: EnvironmentSource<'_>,
    wanted: MetricsWanted,
) -> (GemOpticalMetrics, Observation<FaceUpTone>) {
    with_pose_tone_by(
        stone,
        material,
        pose,
        environment,
        wanted,
        ToneAccumulator::observe_returning,
    )
}

/// Why an observation without a value has none.
const fn reason_of(status: ObservationStatus) -> ObservationReason {
    match status {
        ObservationStatus::Measured => ObservationReason::NoSamples,
        ObservationStatus::Estimated(reason)
        | ObservationStatus::Unavailable(reason)
        | ObservationStatus::Cancelled(reason)
        | ObservationStatus::Failed(reason) => reason,
    }
}

/// The figures and the tone of one view from one preparation and one trace, with the step that
/// turns the filled accumulator into the tone as a parameter.
///
/// `observe` is also handed the returned fraction, the Brilliance of the same call over 100.
fn with_pose_tone_by(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    pose: (f32, f32),
    environment: EnvironmentSource<'_>,
    wanted: MetricsWanted,
    observe: impl FnOnce(&ToneAccumulator, &GemMaterial, ToneIlluminant, f32) -> Observation<FaceUpTone>,
) -> (GemOpticalMetrics, Observation<FaceUpTone>) {
    pose_tone_on(
        FACE_GRID,
        stone,
        material,
        pose,
        environment,
        wanted,
        observe,
    )
}

/// [`with_pose_tone_by`] on a grid of `grid` cells a side.
fn pose_tone_on(
    grid: u16,
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    pose: (f32, f32),
    environment: EnvironmentSource<'_>,
    wanted: MetricsWanted,
    observe: impl FnOnce(&ToneAccumulator, &GemMaterial, ToneIlluminant, f32) -> Observation<FaceUpTone>,
) -> (GemOpticalMetrics, Observation<FaceUpTone>) {
    let without_tone = |figures: ObservedOpticalMetrics| {
        let reason = reason_of(figures.d_line.coverage.status);
        (figures.into_display(), Observation::unavailable(reason, 1))
    };
    let Some((sky, head)) = metric_sky(&environment) else {
        return without_tone(unreferenced(wanted));
    };
    let Some(prepared) = PreparedEval::new_finished(stone, material) else {
        return (
            placeholder_metrics(),
            Observation::unavailable(ObservationReason::NoGeometry, 1),
        );
    };
    let trace = trace_pose_set_prepared(prepared.stone(), &prepared, pose, grid, wanted);
    let observed = sum_pose_figures(&trace, &sky, head);
    let collected = tone_of_trace(&trace, &sky, head, prepared.tone_accumulator());
    let (Some(figures), Some(accumulator)) = (observed.d_line.value, collected) else {
        return without_tone(observed);
    };
    let illuminant = ToneIlluminant::for_environment(environment);
    let returned_fraction = figures.brilliance_pct / 100.0;
    let tone = observe(&accumulator, material, illuminant, returned_fraction);
    (observed.into_display(), tone)
}

/// The figures of one view of a polished stone given by its `planes`: the full set.
///
/// The camera stands at `cam_yaw` and `cam_pitch` (radians) and the stone is rated under the
/// sky and head of `environment`. [`GemOpticalMetrics`] says what each figure is.
#[must_use]
pub fn evaluate_gem_optical_metrics(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> GemOpticalMetrics {
    evaluate_gem_optical_metrics_geom(
        StoneGeometry::planes_only(planes),
        material,
        cam_yaw,
        cam_pitch,
        environment,
    )
}

/// [`evaluate_gem_optical_metrics`] plus the [`FaceUpTone`] of the light the eye gets back.
///
/// The tone is read from the same trace (the figures are bit-identical to the plain entry
/// point), under the lighting preset of `environment` (see
/// [`ToneIlluminant::for_environment`]); its returned fraction is Brilliance over 100.
///
/// The tone is an [`Observation`]: `value` is `None` (status unavailable) where it could not
/// be taken, with no geometry ([`ObservationReason::NoGeometry`]), with a light that gives
/// white paper none ([`ObservationReason::MissingReference`]) or where the lighting preset's
/// spectrum is invalid ([`ObservationReason::NonFinite`]). A stone that returns no light at all
/// is a measured, black tone ([`FaceUpTone::NONE`] with `returned_fraction` 0).
#[must_use]
pub fn evaluate_gem_optical_metrics_with_tone(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> (GemOpticalMetrics, Observation<FaceUpTone>) {
    evaluate_gem_optical_metrics_with_tone_geom(
        StoneGeometry::planes_only(planes),
        material,
        cam_yaw,
        cam_pitch,
        environment,
    )
}

/// [`evaluate_gem_optical_metrics_with_tone`] for a stone with tools.
///
/// Every facet is polished; [`evaluate_gem_optical_metrics_with_tone_finished`] takes the
/// finishes too.
#[must_use]
pub fn evaluate_gem_optical_metrics_with_tone_geom(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> (GemOpticalMetrics, Observation<FaceUpTone>) {
    evaluate_gem_optical_metrics_with_tone_finished(
        FinishedStone::polished(geom),
        material,
        cam_yaw,
        cam_pitch,
        environment,
    )
}

/// [`evaluate_gem_optical_metrics_with_tone_geom`] for a stone with facet finishes.
///
/// A frosted facet scatters the traced light diffusely, the way the render tracer's frosted
/// bounce does, so the figures and the tone of a frosted design differ from its polished ones.
/// With no frosted facet in `stone.finishes` (including an empty list) this IS the polished
/// call, bit for bit. A frosted stone's figures are a Monte Carlo estimate, reproducible:
/// the draws are a pure function of each ray.
#[must_use]
pub fn evaluate_gem_optical_metrics_with_tone_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> (GemOpticalMetrics, Observation<FaceUpTone>) {
    pose_figures_with_tone(
        stone,
        material,
        (cam_yaw, cam_pitch),
        environment,
        MetricsWanted::ALL,
    )
}

/// [`evaluate_gem_optical_metrics_with_tone_geom`] without Fire and Scintillation.
///
/// Every other figure and the [`FaceUpTone`] are bit-identical to the full set's. `fire_index`
/// and `scintillation_pct` are NOT computed: they carry the neutral "no geometry" placeholders
/// (25 and 75), so a caller that displays them must use the full entry point.
#[must_use]
pub fn evaluate_gem_optical_metrics_with_tone_geom_core(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> (GemOpticalMetrics, Observation<FaceUpTone>) {
    evaluate_gem_optical_metrics_with_tone_finished_core(
        FinishedStone::polished(geom),
        material,
        cam_yaw,
        cam_pitch,
        environment,
    )
}

/// [`evaluate_gem_optical_metrics_with_tone_geom_core`] for a stone with facet finishes.
///
/// The core set of [`evaluate_gem_optical_metrics_with_tone_finished`]: the same figures and
/// tone, bit for bit, without Fire and Scintillation.
#[must_use]
pub fn evaluate_gem_optical_metrics_with_tone_finished_core(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> (GemOpticalMetrics, Observation<FaceUpTone>) {
    pose_figures_with_tone(
        stone,
        material,
        (cam_yaw, cam_pitch),
        environment,
        MetricsWanted::CONSUMED_ONLY,
    )
}

/// Display defaults for "no geometry loaded", not measurements: `measured` is `false`. Also
/// what the core set reports for Fire and Scintillation.
pub(super) const fn placeholder_metrics() -> GemOpticalMetrics {
    GemOpticalMetrics {
        brilliance_pct: 85.0,
        fire_index: 25.0,
        scintillation_pct: 75.0,
        windowing_pct: 5.0,
        extinction_pct: 5.0,
        doubling_arcmin: 0.0,
        aset: None,
        measured: false,
        fire_and_scintillation_measured: false,
        fire_measured: false,
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
        status: Some(ObservationStatus::Unavailable(
            ObservationReason::NoGeometry,
        )),
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
    }
}

impl ObservedOpticalMetrics {
    /// Adapts the observations for legacy numeric metric displays.
    /// The flags identify complete measurements and absent values use display defaults. The
    /// status and the four figure groups of the d-line observation are carried as they are.
    #[must_use]
    pub const fn into_display(self) -> GemOpticalMetrics {
        let mut metrics = placeholder_metrics();
        metrics.status = Some(self.d_line.coverage.status);
        if let Some(value) = self.d_line.value {
            metrics.brilliance_pct = value.brilliance_pct;
            metrics.extinction_pct = value.extinction_pct;
            metrics.windowing_pct = value.windowing_pct;
            metrics.doubling_arcmin = value.doubling_arcmin;
            metrics.aset = Some(value.aset);
            metrics.active_energy = value.active_energy;
            metrics.budget = value.budget;
            metrics.appearance = value.appearance;
            metrics.ladder = value.ladder;
            metrics.measured = self.d_line.coverage.is_measured();
        }
        if let Some(value) = self.fire_and_scintillation.value {
            let complete = self.fire_and_scintillation.coverage.is_measured();
            metrics.fire_index = value.fire_index;
            metrics.fire_measured = complete;
            metrics.fire_unpaired_pct = value.fire_unpaired_pct;
            metrics.fire_spread_deg = value.fire_spread_deg;
            metrics.rock_difference = value.rock_difference;
            if let Some(scintillation_pct) = value.scintillation_pct {
                metrics.scintillation_pct = scintillation_pct;
                metrics.fire_and_scintillation_measured = complete;
            }
        }
        metrics
    }
}

/// The lightness of every cell of one view, the values its Contrast is computed from.
///
/// [`LightnessGrid::contrast`] of the grid equals the Contrast of the pose figures for the same
/// pose and environment, bit for bit. `None` without geometry, for a light that gives white
/// paper none and for a camera angle that is no number.
#[must_use]
pub fn evaluate_aset_spot_grid_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> Option<LightnessGrid> {
    let (sky, head) = metric_sky(&environment)?;
    let prepared = PreparedEval::new_finished(stone, material)?;
    traced_lightness_grid(&prepared, (cam_yaw, cam_pitch), &sky, head)
}

/// [`evaluate_gem_optical_metrics`] for a stone with tools.
///
/// Every ray goes through the one stone intersector, so the tools are subtracted from
/// the polyhedron `geom.planes` define; with no tools the result is
/// [`evaluate_gem_optical_metrics`]'s, bit for bit.
///
/// Every facet is polished; [`evaluate_gem_optical_metrics_finished`] takes the finishes too.
#[must_use]
pub fn evaluate_gem_optical_metrics_geom(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> GemOpticalMetrics {
    evaluate_gem_optical_metrics_finished(
        FinishedStone::polished(geom),
        material,
        cam_yaw,
        cam_pitch,
        environment,
    )
}

/// [`evaluate_gem_optical_metrics_geom`] for a stone with facet finishes.
///
/// A frosted facet scatters the traced light diffusely, the way the render tracer's frosted
/// bounce does (see the private `frosted` module), so a frosted design's figures differ from
/// its polished ones. With no frosted facet in `stone.finishes` (including an empty list) this
/// IS the polished call, bit for bit. A frosted stone's figures are a Monte Carlo estimate,
/// reproducible: the draws are a pure function of each ray.
#[must_use]
pub fn evaluate_gem_optical_metrics_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> GemOpticalMetrics {
    evaluate_gem_optical_metrics_observed(stone, material, cam_yaw, cam_pitch, environment)
        .into_display()
}

/// Measures one finished stone pose, the full set, with coverage for the figures of the pose
/// and for Fire and Scintillation.
#[must_use]
pub fn evaluate_gem_optical_metrics_observed(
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
        FACE_GRID,
        environment,
        MetricsWanted::ALL,
    )
}

/// [`evaluate_gem_optical_metrics_observed`] for the core set: Fire and Scintillation are not
/// requested.
#[must_use]
pub fn evaluate_gem_optical_metrics_core_observed(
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
        FACE_GRID,
        environment,
        MetricsWanted::CONSUMED_ONLY,
    )
}

/// [`evaluate_gem_optical_metrics_geom`] without Fire and Scintillation.
///
/// Every other figure is bit-identical to the full set's. `fire_index` and `scintillation_pct`
/// are NOT computed: they carry the neutral placeholder values (25 and 75) the full set reports
/// for "no geometry"; anything that displays Fire or Scintillation uses
/// [`evaluate_gem_optical_metrics_geom`].
#[must_use]
pub fn evaluate_gem_optical_metrics_geom_core(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> GemOpticalMetrics {
    evaluate_gem_optical_metrics_finished_core(
        FinishedStone::polished(geom),
        material,
        cam_yaw,
        cam_pitch,
        environment,
    )
}

/// [`evaluate_gem_optical_metrics_geom_core`] for a stone with facet finishes.
///
/// The core set of [`evaluate_gem_optical_metrics_finished`]. With no frosted facet in
/// `stone.finishes` this IS the polished core call, bit for bit.
#[must_use]
pub fn evaluate_gem_optical_metrics_finished_core(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cam_yaw: f32,
    cam_pitch: f32,
    environment: EnvironmentSource<'_>,
) -> GemOpticalMetrics {
    evaluate_gem_optical_metrics_core_observed(stone, material, cam_yaw, cam_pitch, environment)
        .into_display()
}

/// The grading figures of [`evaluate_gem_optical_metrics_finished_core`], with cancellation
/// at the existing trace checkpoints. `None` means the evaluation was abandoned.
#[must_use]
pub fn evaluate_gem_optical_metrics_finished_core_while(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    pose: (f32, f32),
    environment: EnvironmentSource<'_>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<GemOpticalMetrics> {
    evaluate_finished_while(
        stone, material, pose, environment, MetricsWanted::CONSUMED_ONLY, cancelled,
    )
    .map(ObservedOpticalMetrics::into_display)
}

/// Measures the full grading set, including Fire and Scintillation, with cancellation.
/// A cancelled trace returns no figures.
#[must_use]
pub fn evaluate_gem_optical_metrics_finished_while(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    pose: (f32, f32),
    environment: EnvironmentSource<'_>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<GemOpticalMetrics> {
    evaluate_gem_optical_metrics_observed_while(stone, material, pose, environment, cancelled)
        .map(ObservedOpticalMetrics::into_display)
}

/// The full grading set with observed coverage and cancellation.
/// A cancelled trace returns no observation.
#[must_use]
pub fn evaluate_gem_optical_metrics_observed_while(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    pose: (f32, f32),
    environment: EnvironmentSource<'_>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<ObservedOpticalMetrics> {
    evaluate_finished_while(stone, material, pose, environment, MetricsWanted::ALL, cancelled)
}

fn evaluate_finished_while(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    pose: (f32, f32),
    environment: EnvironmentSource<'_>,
    wanted: MetricsWanted,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<ObservedOpticalMetrics> {
    use super::{sum_pose_figures_while, trace_pose_set_cancellable};

    if cancelled() {
        return None;
    }
    let Some((sky, head)) = metric_sky(&environment) else {
        return (!cancelled()).then(|| unreferenced(wanted));
    };
    let trace = trace_pose_set_cancellable(stone, material, pose, FACE_GRID, wanted, cancelled)?;
    sum_pose_figures_while(&trace, &sky, head, cancelled)
}

#[cfg(test)]
mod switch_tests;
#[cfg(test)]
mod tests;
