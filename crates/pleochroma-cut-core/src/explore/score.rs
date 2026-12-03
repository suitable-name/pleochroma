//! Scoring: the final-scoring seam, the cheap screening score and the robustness test.
//!
//! # The final-scoring seam (blueprint 7.4)
//!
//! Only the full measurement of a finalist goes through [`FinalScorer`]. [`LocalScorer`] measures on
//! this computer with [`measure_stone`]; a remote scorer (the app's render-server lane) sends the
//! solved stone to a worker. Screening, refinement and the robustness pair of guard 4 are always
//! measured here, on this computer. The one-place rule is the search's: the first
//! [`ScoreFailure::Unavailable`] makes it call [`FinalScorer::gave_up`] once, throw away every
//! figure that scorer gave and score the whole final stage with [`LocalScorer`].
//!
//! # The screening score
//!
//! A screening score is a cheap measurement of a gated seed, built into the same [`PathFigures`] and
//! [`SenseInputs`] the detectors read at full fidelity, so the screening utility and the final
//! utility come from the same detector code. It traces, under the grading tray:
//!
//! - the table-up core pass (1 unit; the full pass, 3 units, when a fire or contrast weakness is in
//!   play, see [`ScreenKind`]);
//! - the screening stack, grid 40 and five poses (table-up and the 4 degree rock on two axes):
//!   5 units, giving the pattern figures and the dark pocket;
//! - eight small-tilt poses, the 10 and 20 degree tilts toward the positive side of the four profile
//!   axes: 8 units, giving the windowing at those tilts and a tilt mean over those poses and
//!   table-up;
//! - for an absorbing material, when the base's dark center fired, the region lightness (1 unit).
//!
//! That is 14 units ([`super::plan::SCREEN_UNITS`]). Its limits are stated where the figures are
//! built: the pattern figures come from five poses, so their static and flash shares read higher than
//! the rock stack's; the small-tilt windowing at 5 and 15 degrees is read from the 10 and 20 degree
//! poses ([`ScreenFigures::path_figures`]); the tilt means are a mean over nine poses. A screening
//! score is therefore only compared with the base's screening score, never with a full one.
//!
//! # Robustness (guard 4)
//!
//! [`perturbed_design`] moves the changed tiers' angles by plus and minus
//! [`ROBUSTNESS_STEP_DEG`]; [`gain_survives`] holds the target gain of both to
//! [`ROBUSTNESS_KEEP_FRACTION`] of the unmoved one.

use super::{
    base::read_stone,
    helpers::{angle_is_safe, settle_relations},
    sense::{MeasuredFigures, SensedStone, dark_pocket_min_poses_for, measure_stone, path_figures},
    types::{GatedStone, PathFigures, ScoredOn, SenseInputs, ShapeFigures, TableUpFigures},
};
use crate::{
    design::{CutMeets, Design, girdle_level::GirdleLevel},
    manufacturability::{
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, ManufacturabilityWarning,
        check_manufacturability_flat_with_geometry,
    },
    optimize::{angle_is_variable, canonical_environment},
    yield_metrics::YieldReport,
};
use pleochroma::{
    color::metrics::{
        FinishedStone, PROFILE_AZIMUTHS_DEG, PatternFigures, PatternRequest, TiltMeans, TiltWindow,
        dark_pocket_pct, evaluate_gem_optical_metrics_finished,
        evaluate_gem_optical_metrics_finished_core, evaluate_pattern_stack_finished,
        evaluate_region_lightness_finished, pattern_figures, small_tilt::small_tilt_camera,
    },
    geometry::meet_solver::{SolveStrategy, SolvedTier},
    optics::{materials::GemMaterial, raytracer::EnvironmentSource},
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
}

/// Where the full measurement of a finalist happens.
///
/// `measure` is called from several lanes at once. The retry of a failed remote request belongs
/// inside the scorer, not in the search.
pub trait FinalScorer: Sync {
    /// The full measurement of one gated finalist (what [`measure_stone`] returns), under the grading
    /// tray, with the tilt traced over `tilt_rating_range_deg`.
    ///
    /// # Errors
    ///
    /// [`ScoreFailure::Cancelled`] when `cancel` stopped it, [`ScoreFailure::Unavailable`] when the
    /// scorer cannot measure at all.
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

/// Measures `stone` on this computer: [`measure_stone`] on its planes, tools and finishes.
///
/// # Errors
///
/// [`ScoreFailure::Cancelled`] when `cancel` stopped the measurement.
pub fn measure_local(
    stone: &GatedStone,
    material: &GemMaterial,
    tilt_rating_range_deg: u16,
    max_threads: Option<usize>,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<MeasuredFigures, ScoreFailure> {
    let planes = stone.design.planes_from_solved(&stone.solved);
    let sensed = SensedStone::of(&stone.design, &stone.solved, &planes);
    measure_stone(
        sensed.finished(),
        material,
        tilt_rating_range_deg,
        max_threads,
        cancel,
    )
    .ok_or(ScoreFailure::Cancelled)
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

/// The facts of a gated candidate: one mesh of its solved stone, no optics.
///
/// `None` when the solid does not close, which the gate has ruled out for a gated stone.
#[must_use]
pub fn candidate_facts(stone: &GatedStone) -> Option<CandidateFacts> {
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
    let yield_report = stone.design.yield_report(&stone.solved);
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
#[must_use]
pub fn final_figures(
    measured: MeasuredFigures,
    facts: &CandidateFacts,
) -> (PathFigures, Option<[f32; 3]>) {
    let region_lightness = measured.region_lightness;
    (path_figures(measured, facts.shape), region_lightness)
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

/// Traces the small-tilt poses of a screening score: each of [`SCREEN_TILTS_DEG`] toward the
/// positive side of every profile axis. `None` when `cancel` stopped it.
fn trace_small_tilts(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    table_up: &TableUpFigures,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Option<TiltReading> {
    let mut brilliance = table_up.brilliance_pct;
    let mut windowing = table_up.windowing_pct;
    let mut extinction = table_up.extinction_pct;
    let mut poses = 1.0_f32;
    let mut windowing_by_tilt = [0.0_f32; 2];
    for (slot, &tilt) in SCREEN_TILTS_DEG.iter().enumerate() {
        let mut at_tilt = 0.0_f32;
        for &azimuth in &PROFILE_AZIMUTHS_DEG {
            if cancel() {
                return None;
            }
            let (yaw, pitch) = small_tilt_camera(azimuth, tilt);
            let pose = evaluate_gem_optical_metrics_finished_core(
                stone,
                material,
                yaw,
                pitch,
                environment,
            );
            brilliance += pose.brilliance_pct;
            windowing += pose.windowing_pct;
            extinction += pose.extinction_pct;
            at_tilt += pose.windowing_pct;
            poses += 1.0;
        }
        windowing_by_tilt[slot] = at_tilt / PROFILE_AZIMUTHS_DEG.len() as f32;
    }
    Some(TiltReading {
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
/// `None` only when `cancel` stopped it. `max_threads` caps the threads of the pattern stack.
#[must_use]
pub fn screen_design(
    design: &Design,
    solved: &[SolvedTier],
    material: &GemMaterial,
    kind: ScreenKind,
    max_threads: Option<usize>,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Option<ScreenFigures> {
    if cancel() {
        return None;
    }
    let planes = design.planes_from_solved(solved);
    let sensed = SensedStone::of(design, solved, &planes);
    let stone = sensed.finished();
    let environment = canonical_environment();
    let pitch = 90.0_f32.to_radians();
    let pass = if kind.full_table_up {
        evaluate_gem_optical_metrics_finished(stone, material, 0.0, pitch, environment)
    } else {
        evaluate_gem_optical_metrics_finished_core(stone, material, 0.0, pitch, environment)
    };
    let table_up = TableUpFigures::from(pass);
    let stack = evaluate_pattern_stack_finished(
        stone,
        material,
        environment,
        &PatternRequest::screening(),
        max_threads,
        cancel,
    )?;
    let tilts = trace_small_tilts(stone, material, environment, &table_up, cancel)?;
    let region_lightness = if kind.region_lightness {
        evaluate_region_lightness_finished(stone, material, environment, max_threads, cancel)
    } else {
        None
    };
    let [at_ten, at_twenty] = tilts.windowing_by_tilt;
    Some(ScreenFigures {
        table_up,
        pattern: pattern_figures(&stack),
        dark_pocket_pct: dark_pocket_pct(&stack, dark_pocket_min_poses_for(stack.poses.len())),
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
/// Start value until the calibration (blueprint 5.4, guard 4).
pub const ROBUSTNESS_STEP_DEG: f64 = 0.3;

/// The share of the target gain that must remain at each of the two moved angles.
///
/// Start value until the calibration (blueprint 5.4, guard 4: "at least half its size").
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
