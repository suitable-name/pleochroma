//! Scoring: the final-scoring seam, the cheap screening score and the robustness test.
//!
//! # The final-scoring seam
//!
//! Only the full measurement of a finalist goes through [`FinalScorer`]. [`LocalScorer`] measures on
//! this computer with [`measure_stone_observed`]; a remote scorer (the app's render-server lane) sends the
//! solved stone to a worker. Screening, refinement and the robustness pair of guard 4 are always
//! measured here, on this computer. The one-place rule is the search's: the first
//! [`ScoreFailure::Unavailable`] makes it call [`FinalScorer::gave_up`] once, throw away every
//! figure that scorer gave and score the whole final stage with [`LocalScorer`]. A stone that no
//! scorer can measure ([`ScoreFailure::InvalidStone`]) drops out alone; the scorer stays.
//!
//! # The screening score
//!
//! A screening score is a cheap measurement of a gated seed, built into the same [`PathFigures`] and
//! [`SenseInputs`] the detectors read at full fidelity, so the screening utility and the final
//! utility come from the same detector code. It traces, under the grading tray:
//!
//! - the table-up core pass (1 unit; the full pass, 3 units, when a fire or contrast weakness is in
//!   play, see [`ScreenKind`]), on the screening grid;
//! - the screening stack, grid 40 and five poses (table-up and the 4 degree rock on two axes):
//!   5 units, giving the pattern figures and the dark pocket;
//! - eight small-tilt poses, the 10 and 20 degree tilts toward the positive side of the four profile
//!   axes, on the screening grid: 8 units, giving the windowing at those tilts and a tilt mean over
//!   those poses and table-up;
//! - for an absorbing material, when the base's dark center fired, the region lightness (1 unit).
//!
//! That is 14 units ([`super::plan::SCREEN_UNITS`]). Its limits are stated where the figures are
//! built: the pattern figures come from five poses, so their static and flash shares read higher than
//! the rock stack's; the small-tilt windowing at 5 and 15 degrees is read from the 10 and 20 degree
//! poses ([`ScreenFigures::path_figures`]); the tilt means are a mean over nine poses. A screening
//! score is therefore only compared with the base's screening score, never with a full one.
//! Every figure that is shown, stored or compared with the base's own figures comes from the full
//! measurement on the face-up grid.
//!
//! # Robustness (guard 4)
//!
//! [`perturbed_design`] moves the changed tiers' angles by plus and minus
//! [`ROBUSTNESS_STEP_DEG`]; [`gain_survives`] holds the target gain of both to
//! [`ROBUSTNESS_KEEP_FRACTION`] of the unmoved one.

use super::{
    base::read_stone,
    helpers::{angle_is_safe, settle_relations},
    observations::{
        CANCELLED, INVALID_INPUT, finite, observed_table_up, percentages, required,
        validate_pattern,
    },
    sense::{
        MeasuredFigures, SensedStone, dark_pocket_min_poses_for, measure_stone_observed,
        path_figures,
    },
    sense_measurement::{check_cancel, require_trace, trace_lightness},
    types::{GatedStone, PathFigures, ScoredOn, SenseInputs, ShapeFigures, TableUpFigures},
};
use crate::{
    design::{AlignedMasts, CutMeets, Design, girdle_level::GirdleLevel},
    manufacturability::{
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, ManufacturabilityWarning,
        check_manufacturability_flat_with_geometry,
    },
    optimize::{angle_is_variable, canonical_environment},
    yield_metrics::YieldReport,
};
use pleochroma::{
    color::metrics::{
        FinishedStone, PROFILE_AZIMUTHS_DEG, PatternFigures, PatternRequest, StoneOutline,
        TiltMeans, TiltWindow, dark_pocket_pct, evaluate_pattern_stack_finished,
        evaluate_screening_metrics_core_observed, evaluate_screening_metrics_observed,
        pattern_figures, small_tilt::small_tilt_camera,
    },
    geometry::meet_solver::{SolveStrategy, SolvedTier},
    observation::ObservationStatus,
    optics::{
        materials::GemMaterial,
        raytracer::{EnvironmentSource, camera::FACE_UP_PITCH},
    },
};
use std::collections::BTreeSet;

// ---------------------------------------------------------------------------------------------
// The final-scoring seam
// ---------------------------------------------------------------------------------------------

/// Why a scorer gave no figures for a stone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScoreFailure {
    /// The cancel hook stopped the measurement.
    Cancelled,
    /// The scorer cannot measure now (a render server that did not answer after its retry). The
    /// search then scores the whole final stage on this computer.
    Unavailable,
    /// The stone itself cannot be measured, here or on a server: its solve does not give valid
    /// planes. The search drops it and keeps the scorer.
    InvalidStone,
    /// A required observation could not be used, with its status and reason.
    Observation(ObservationStatus),
}

/// Where the full measurement of a finalist happens.
///
/// `measure` is called from several lanes at once. The retry of a failed remote request belongs
/// inside the scorer, not in the search.
pub trait FinalScorer: Sync {
    /// The full measurement of one gated finalist under the grading tray, at the requested range.
    ///
    /// # Errors
    ///
    /// Returns why a required observation could not be measured.
    fn measure(
        &self,
        stone: &GatedStone,
        material: &GemMaterial,
        tilt_rating_range_deg: u16,
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<MeasuredFigures, ScoreFailure>;

    /// Where this scorer measures; it becomes [`super::types::ExploreResult::scored_on`].
    fn place(&self) -> ScoredOn;

    /// Called once when the search gives this scorer up. Default: nothing.
    fn gave_up(&self) {}

    /// [`Self::measure`] with a cap on the threads one measurement may use, which the search sets
    /// to a lane's share of the cores. The default ignores the cap, as a remote scorer does.
    ///
    /// # Errors
    ///
    /// As [`Self::measure`].
    fn measure_with_threads(
        &self,
        stone: &GatedStone,
        material: &GemMaterial,
        tilt_rating_range_deg: u16,
        _max_threads: Option<usize>,
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<MeasuredFigures, ScoreFailure> {
        self.measure(stone, material, tilt_rating_range_deg, cancel)
    }
}

/// The scorer that measures on this computer; it is never unavailable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LocalScorer;

/// Measures the planes, tools and finishes of a solved stone on this computer.
///
/// # Errors
///
/// Returns cancellation, a stone that cannot be measured, or the status of an incomplete
/// observation.
pub fn measure_local(
    stone: &GatedStone,
    material: &GemMaterial,
    tilt_rating_range_deg: u16,
    max_threads: Option<usize>,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<MeasuredFigures, ScoreFailure> {
    check_cancel(cancel).map_err(|_| ScoreFailure::Cancelled)?;
    let sensed = SensedStone::of_gated(stone).map_err(|_| ScoreFailure::InvalidStone)?;
    measure_stone_observed(
        sensed.finished(),
        material,
        tilt_rating_range_deg,
        max_threads,
        cancel,
    )
    .map_err(|status| {
        if status == CANCELLED {
            ScoreFailure::Cancelled
        } else {
            ScoreFailure::Observation(status)
        }
    })
}

impl FinalScorer for LocalScorer {
    fn measure(
        &self,
        stone: &GatedStone,
        material: &GemMaterial,
        tilt_rating_range_deg: u16,
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<MeasuredFigures, ScoreFailure> {
        measure_local(stone, material, tilt_rating_range_deg, None, cancel)
    }

    fn place(&self) -> ScoredOn {
        ScoredOn::ThisComputer
    }

    fn measure_with_threads(
        &self,
        stone: &GatedStone,
        material: &GemMaterial,
        tilt_rating_range_deg: u16,
        max_threads: Option<usize>,
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<MeasuredFigures, ScoreFailure> {
        measure_local(stone, material, tilt_rating_range_deg, max_threads, cancel)
    }
}

// ---------------------------------------------------------------------------------------------
// What a candidate carries besides its optics
// ---------------------------------------------------------------------------------------------

/// The geometric facts of a gated candidate that the detectors read, beside its optics.
#[derive(Debug, Clone, PartialEq)]
pub struct CandidateFacts {
    /// The flat manufacturability warnings of the candidate.
    pub warnings: Vec<ManufacturabilityWarning>,
    /// The girdle level reading, `None` for a design without a girdle tier.
    pub girdle_level: Option<GirdleLevel>,
    /// The yield report.
    pub yield_report: YieldReport,
    /// The shape figures, the yield filled in.
    pub shape: ShapeFigures,
}

/// The facts of a gated candidate: one mesh of its solved stone, no optics. The carat estimate
/// is made at `specific_gravity`.
///
/// `None` when the solid does not close, which the gate has ruled out for a gated stone.
#[must_use]
pub fn candidate_facts(
    stone: &GatedStone,
    specific_gravity: Option<f64>,
) -> Option<CandidateFacts> {
    let reading = read_stone(&stone.design, &stone.solved)?;
    let warnings = check_manufacturability_flat_with_geometry(
        &stone.design,
        &stone.solved,
        Some(&reading.mesh),
        Some(&reading.metrics),
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    );
    let girdle_level = stone.design.girdle_level_in(
        &stone.solved,
        &reading.planes,
        &reading.mesh,
        &reading.metrics,
    );
    let yield_report = stone
        .design
        .yield_report_at(&stone.solved, specific_gravity);
    let shape = stone.gated.shape.with_yield(&yield_report);
    Some(CandidateFacts {
        warnings,
        girdle_level,
        yield_report,
        shape,
    })
}

/// The inputs of the detectors for a candidate whose measured `figures` are known.
///
/// `template` is the base's inputs: the material facts and the reference fire index are per
/// material and carried over. `region_lightness` is the candidate's own (never the base's).
#[must_use]
pub fn candidate_inputs(
    template: &SenseInputs,
    cut_meets: &CutMeets,
    facts: &CandidateFacts,
    figures: PathFigures,
    region_lightness: Option<[f32; 3]>,
) -> SenseInputs {
    SenseInputs {
        figures,
        warnings: facts.warnings.clone(),
        cut_meets: cut_meets.clone(),
        girdle_level: facts.girdle_level.clone(),
        yield_report: facts.yield_report.clone(),
        material: template.material.clone(),
        reference_fire_index: template.reference_fire_index,
        region_lightness,
    }
}

/// The figures of a full measurement as the path keeps them, and the region lightness the
/// detectors read beside them.
///
/// # Errors
///
/// Returns the status of an incomplete or invalid observation.
pub fn final_figures(
    measured: MeasuredFigures,
    facts: &CandidateFacts,
) -> Result<(PathFigures, Option<[f32; 3]>), ObservationStatus> {
    let region_lightness = measured.region_lightness;
    Ok((path_figures(measured, facts.shape)?, region_lightness))
}

// ---------------------------------------------------------------------------------------------
// The screening score
// ---------------------------------------------------------------------------------------------

/// The tilts, in degrees, of the small-tilt poses a screening score traces.
pub const SCREEN_TILTS_DEG: [f32; 2] = [10.0, 20.0];

/// What a screening score has to trace, decided once per run from the base's weaknesses.
///
/// The base and every candidate are screened the same way, or the comparison is not one. A weakness
/// that the cheap pass cannot see (S7 contrast and S8 fire need the full table-up pass, S12 the
/// region lightness) is only judged when its measurement is part of the screening.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScreenKind {
    /// Trace the table-up full pass (fire and the zone shares) instead of the core pass.
    pub full_table_up: bool,
    /// Trace the lightness of the center, mid and rim regions.
    pub region_lightness: bool,
}

/// What one screening score measured.
#[derive(Debug, Clone, PartialEq)]
pub struct ScreenFigures {
    /// The table-up figures: the core pass, or the full pass when [`ScreenKind::full_table_up`].
    pub table_up: TableUpFigures,
    /// The pattern figures of the screening stack (five poses, grid 40).
    pub pattern: PatternFigures,
    /// The largest dark pocket of the screening stack, percent of the face.
    pub dark_pocket_pct: f32,
    /// The windowing at 5, 10, 15 and 20 degrees as read from the 10 and 20 degree poses.
    pub small_tilt_windowing_pct: [f32; 4],
    /// The mean brilliance, windowing and extinction over table-up and the eight small-tilt poses.
    pub tilt_means: TiltMeans,
    /// The region lightness, when [`ScreenKind::region_lightness`] asked for it.
    pub region_lightness: Option<[f32; 3]>,
}

impl ScreenFigures {
    /// These figures in the shape the detectors read, with `shape` and the run's rating `range_deg`.
    ///
    /// The pattern figures stand for both grids (a screening score has one grid). The windowing at 10
    /// and 20 degrees was traced; 5 degrees takes the 10 degree value and 15 degrees the midpoint of
    /// the two, so detector S5 judges the larger of the 10 degree value and that midpoint. The tilt
    /// window holds no entries: the means are the screening's own.
    #[must_use]
    pub const fn path_figures(&self, shape: ShapeFigures, range_deg: u16) -> PathFigures {
        PathFigures {
            table_up: self.table_up,
            pattern: self.pattern,
            pattern_second_grid: self.pattern,
            dark_pocket_pct: self.dark_pocket_pct,
            small_tilt_windowing_pct: Some(self.small_tilt_windowing_pct),
            tilt: TiltWindow {
                max_tilt_deg: range_deg,
                axes: Vec::new(),
            },
            tilt_means: self.tilt_means,
            tilt_rating_range_deg: range_deg,
            shape,
        }
    }
}

/// The detector inputs of a screened stone: its screening figures with its facts.
///
/// `template` is the base's inputs; the region lightness is the screening's own.
#[must_use]
pub fn screening_inputs(
    template: &SenseInputs,
    cut_meets: &CutMeets,
    facts: &CandidateFacts,
    screen: &ScreenFigures,
    range_deg: u16,
) -> SenseInputs {
    candidate_inputs(
        template,
        cut_meets,
        facts,
        screen.path_figures(facts.shape, range_deg),
        screen.region_lightness,
    )
}

/// What the small-tilt poses of a screening score gave.
struct TiltReading {
    /// The mean windowing at each of [`SCREEN_TILTS_DEG`].
    windowing_by_tilt: [f32; 2],
    /// The mean over table-up and every pose.
    means: TiltMeans,
}

/// Traces the positive side of every profile axis at each screening tilt.
fn trace_small_tilts(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    table_up: &TableUpFigures,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<TiltReading, ObservationStatus> {
    let table_up = [
        table_up.brilliance_pct,
        table_up.windowing_pct,
        table_up.extinction_pct,
    ];
    reduce_small_tilts(table_up, |azimuth, tilt| {
        check_cancel(cancel)?;
        small_tilt_pose(stone, material, environment, azimuth, tilt)
    })
}

/// The brilliance, windowing and extinction of the pose `tilt_deg` degrees toward `azimuth_deg`,
/// on the screening grid.
pub(super) fn small_tilt_pose(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    azimuth_deg: f32,
    tilt_deg: f32,
) -> Result<[f32; 3], ObservationStatus> {
    let (yaw, pitch) = small_tilt_camera(azimuth_deg, tilt_deg);
    let pose = evaluate_screening_metrics_core_observed(stone, material, yaw, pitch, environment);
    let reading = required(pose.d_line)?;
    Ok([
        reading.brilliance_pct,
        reading.windowing_pct,
        reading.extinction_pct,
    ])
}

fn reduce_small_tilts(
    table_up: [f32; 3],
    mut trace: impl FnMut(f32, f32) -> Result<[f32; 3], ObservationStatus>,
) -> Result<TiltReading, ObservationStatus> {
    let [mut brilliance, mut windowing, mut extinction] = table_up;
    let mut poses = 1.0_f32;
    let mut windowing_by_tilt = [0.0_f32; 2];
    for (reading, &tilt) in windowing_by_tilt.iter_mut().zip(&SCREEN_TILTS_DEG) {
        let mut at_tilt = 0.0_f32;
        let mut at_tilt_poses = 0.0_f32;
        for &azimuth in &PROFILE_AZIMUTHS_DEG {
            let values = trace(azimuth, tilt)?;
            percentages(values)?;
            let [pose_brilliance, pose_windowing, pose_extinction] = values;
            brilliance += pose_brilliance;
            windowing += pose_windowing;
            extinction += pose_extinction;
            at_tilt += pose_windowing;
            at_tilt_poses += 1.0;
            poses += 1.0;
        }
        *reading = at_tilt / at_tilt_poses;
    }
    finite([brilliance, windowing, extinction])?;
    finite(windowing_by_tilt)?;
    Ok(TiltReading {
        windowing_by_tilt,
        means: TiltMeans {
            brilliance: brilliance / poses,
            windowing: windowing / poses,
            extinction: extinction / poses,
        },
    })
}

/// The screening score of the solved design `design` (14 units, see the module docs).
///
/// Returns figures only after screening completes with eligible observations.
#[must_use]
pub fn screen_design(
    design: &Design,
    solved: &[SolvedTier],
    material: &GemMaterial,
    kind: ScreenKind,
    max_threads: Option<usize>,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Option<ScreenFigures> {
    screen_design_observed(design, solved, material, kind, max_threads, cancel).ok()
}

pub(super) fn screen_design_observed(
    design: &Design,
    solved: &[SolvedTier],
    material: &GemMaterial,
    kind: ScreenKind,
    max_threads: Option<usize>,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<ScreenFigures, ObservationStatus> {
    check_cancel(cancel)?;
    let masts = AlignedMasts::new(design, solved).ok_or(INVALID_INPUT)?;
    let planes = design.planes_from_aligned(&masts);
    let sensed = SensedStone::of(design, masts.as_slice(), &planes);
    screen_sensed(&sensed, material, kind, max_threads, cancel)
}

/// The screening score of an already sensed stone; [`screen_design`] senses the stone first.
///
pub(crate) fn screen_sensed(
    sensed: &SensedStone,
    material: &GemMaterial,
    kind: ScreenKind,
    max_threads: Option<usize>,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<ScreenFigures, ObservationStatus> {
    check_cancel(cancel)?;
    // The table-up pass, the screening stack, the small-tilt poses and the lightness score one
    // stone: its outline is measured once.
    let stone = sensed.finished();
    let outline = StoneOutline::measure(stone.geometry().planes);
    let stone = stone.with_outline(&outline);
    let environment = canonical_environment();
    let pitch = FACE_UP_PITCH;
    let pass = if kind.full_table_up {
        evaluate_screening_metrics_observed(stone, material, 0.0, pitch, environment)
    } else {
        evaluate_screening_metrics_core_observed(stone, material, 0.0, pitch, environment)
    };
    let table_up = observed_table_up(&pass, kind.full_table_up)?;
    let stack = require_trace(
        evaluate_pattern_stack_finished(
            stone,
            material,
            &PatternRequest::screening(),
            max_threads,
            cancel,
        ),
        cancel,
    )?;
    let pattern = pattern_figures(&stack);
    validate_pattern(&pattern)?;
    let tilts = trace_small_tilts(stone, material, environment, &table_up, cancel)?;
    let region_lightness = trace_lightness(
        stone,
        material,
        environment,
        max_threads,
        kind.region_lightness,
        cancel,
    )?;
    check_cancel(cancel)?;
    let dark_pocket_pct = dark_pocket_pct(&stack, dark_pocket_min_poses_for(stack.poses.len()));
    percentages([dark_pocket_pct])?;
    let [at_ten, at_twenty] = tilts.windowing_by_tilt;
    Ok(ScreenFigures {
        table_up,
        pattern,
        dark_pocket_pct,
        small_tilt_windowing_pct: [at_ten, at_ten, f32::midpoint(at_ten, at_twenty), at_twenty],
        tilt_means: tilts.means,
        region_lightness,
    })
}

// ---------------------------------------------------------------------------------------------
// Robustness to cutting error (guard 4)
// ---------------------------------------------------------------------------------------------

/// The angle error, in degrees, a path must survive: its changed tiers are moved by plus and minus
/// this much, all together.
///
/// Start value until the calibration .
pub const ROBUSTNESS_STEP_DEG: f64 = 0.3;

/// The share of the target gain that must remain at each of the two moved angles.
///
/// Start value until the calibration ("at least half its size").
pub const ROBUSTNESS_KEEP_FRACTION: f32 = 0.5;

/// A design with the changed tiers' angles moved, or why there is none.
#[derive(Debug, Clone, PartialEq)]
pub enum Perturbed {
    /// No changed tier has an angle that can move (a table, a culet, a girdle): nothing to test.
    NoVariableTier,
    /// The moved design.
    Design(Box<Design>),
    /// The moved angles leave the safe range, or the relations do not settle at them.
    Unsettled,
}

/// `design` with the angle magnitude of each of `tiers` changed by `step_deg`.
///
/// A positive step makes the tier steeper, a negative one shallower; the side of the girdle (the
/// sign of the angle) is kept. Tiers whose angle cannot vary ([`angle_is_variable`]) are left
/// alone. The relations are settled afterwards.
#[must_use]
pub fn perturbed_design(design: &Design, tiers: &BTreeSet<usize>, step_deg: f64) -> Perturbed {
    let mut moved = design.clone();
    let mut changed = false;
    for &tier in tiers {
        let Some(held) = moved.tiers.get_mut(tier) else {
            return Perturbed::Unsettled;
        };
        if !angle_is_variable(held.angle_deg) {
            continue;
        }
        let original = held.angle_deg;
        let sign = if original < 0.0 { -1.0 } else { 1.0 };
        held.angle_deg = sign * (original.abs() + step_deg);
        if !angle_is_safe(original, held.angle_deg) {
            return Perturbed::Unsettled;
        }
        changed = true;
    }
    if !changed {
        return Perturbed::NoVariableTier;
    }
    if settle_relations(&mut moved) {
        Perturbed::Design(Box::new(moved))
    } else {
        Perturbed::Unsettled
    }
}

/// Solves `design` and returns the solve when every tier solved and the solid closes.
#[must_use]
pub fn solve_closed(design: &Design) -> Option<Vec<SolvedTier>> {
    let solved = design.solve().ok()?;
    if solved.len() != design.tiers.len()
        || solved
            .iter()
            .any(|tier| tier.strategy == SolveStrategy::Failed)
    {
        return None;
    }
    read_stone(design, &solved)?;
    Some(solved)
}

/// Whether a target `gain` survives the two moved angles: each of `moved_gains` keeps at least
/// [`ROBUSTNESS_KEEP_FRACTION`] of it. A gain of zero or less has nothing to keep.
#[must_use]
pub fn gain_survives(gain: f32, moved_gains: &[f32]) -> bool {
    if gain <= 0.0 {
        return true;
    }
    moved_gains
        .iter()
        .all(|&moved| moved >= ROBUSTNESS_KEEP_FRACTION * gain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::observation::ObservationReason;

    #[test]
    fn screening_averages_complete_measured_zero_poses() {
        let tilts = reduce_small_tilts([9.0, 0.0, 0.0], |_, _| Ok([0.0; 3]))
            .expect("zero is a measured value");
        assert_eq!(tilts.windowing_by_tilt, [0.0; 2]);
        assert_eq!(tilts.means.brilliance.to_bits(), 1.0_f32.to_bits());
        assert_eq!(tilts.means.windowing.to_bits(), 0.0_f32.to_bits());
    }

    #[test]
    fn screening_rejects_missing_partial_cancelled_and_non_finite_poses() {
        for status in [
            ObservationStatus::Estimated(ObservationReason::PartialCoverage),
            ObservationStatus::Unavailable(ObservationReason::NoSamples),
            CANCELLED,
        ] {
            let tilts = reduce_small_tilts([9.0, 0.0, 0.0], |_, tilt| {
                if tilt >= SCREEN_TILTS_DEG[1] {
                    Err(status)
                } else {
                    Ok([0.0; 3])
                }
            });
            assert!(matches!(tilts, Err(actual) if actual == status));
        }
        let tilts = reduce_small_tilts([9.0, 0.0, 0.0], |_, _| Ok([0.0, f32::NAN, 0.0]));
        assert!(matches!(
            tilts,
            Err(ObservationStatus::Failed(ObservationReason::NonFinite))
        ));
    }
}
