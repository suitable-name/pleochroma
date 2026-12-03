//! Sensing: what is weak in a design, and the one measurement every scorer shares.
//!
//! [`sense_design`] measures the base design under the grading tray and runs the twelve detectors
//! S1 to S12 (blueprint 2.4) on the figures. The measurement itself is [`measure_stone`] plus
//! [`path_figures`]: the base, every finalist of a run and the render server's worker all call those
//! two, so a number means the same thing wherever it was traced.
//!
//! # Detectors are pure
//!
//! [`detect`] and [`weakness_severity`] read a [`SenseInputs`] and nothing else: no tracing, no
//! solve, no clock. They run on a fresh sensing, on a stored path ("Explore Further") and on the
//! figures a worker sent back. Only [`goal_severity`], the optimizer's pattern term, sees a pattern
//! stack, and it is handed a screening stack.
//!
//! # Severity
//!
//! A detector either fires or it does not. A fired weakness has a severity in 0..1: how far past its
//! threshold the figure is, in units of the detector's scale, never below
//! [`FIRED_SEVERITY_FLOOR`]. A detector that does not fire reads as 0.
//!
//! # Start values
//!
//! Every threshold, band and scale in this file is a start value until the owner's calibration
//! sessions. Where the blueprint names a number it is used; where it names none (a floor, a band, a
//! scale) the value is a placeholder chosen here and flagged in its doc line.

use super::{
    base::BaseAnalysis,
    types::{
        MaterialFacts, PathFigures, Region, SenseInputs, SenseResult, ShapeFigures, TableUpFigures,
        Weakness, WeaknessKind, WeaknessValue as Value,
    },
};
use crate::{
    design::{ConstraintTier, CutMeet, Design, ScheduleMeta},
    manufacturability::{DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, ManufacturabilityWarning},
    optimize::{PatternGoal, canonical_environment},
    preform::PreformSpec,
};
use glam::DVec3;
use pleochroma::{
    color::metrics::{
        FinishedStone, PatternFigures, PatternRequest, PatternStack, RegionFigures, TiltWindow,
        dark_pocket_pct, evaluate_gem_optical_metrics_finished, evaluate_pattern_stack_finished,
        evaluate_region_lightness_finished, evaluate_tilt_window_finished_threaded,
        pattern_figures, small_tilt_windowing, tilt_window_means,
    },
    geometry::{GpuFacetPlane, StoneGeometry, meet_solver::SolvedTier, tool::ToolPrimitive},
    optics::{
        materials::GemMaterial,
        raytracer::{EnvironmentSource, FacetFinish},
    },
};
use std::sync::atomic::AtomicBool;

// ---------------------------------------------------------------------------------------------
// Thresholds, bands and scales (start values)
// ---------------------------------------------------------------------------------------------

/// The poses of the rock stack the dark pocket's rule is stated for.
pub const ROCK_STACK_POSES: usize = 13;

/// A dark pocket is dark in at least this many of the [`ROCK_STACK_POSES`] poses (S6).
///
/// Start value until the calibration. A screening stack scales it with
/// [`dark_pocket_min_poses_for`].
pub const DARK_POCKET_MIN_POSES: usize = 10;

/// The least severity a fired detector reports, so a weakness just past its threshold still counts.
///
/// Start value until the calibration.
pub const FIRED_SEVERITY_FLOOR: f32 = 0.05;

/// S1: the center's share of viewer's reflection, in percent, from which it fires.
///
/// Start value until the calibration.
pub const S1_CENTER_OBSERVER_MIN_PCT: f32 = 20.0;
/// S1: the center's share must also be at least this many times the face's.
///
/// Start value until the calibration.
pub const S1_FACE_RATIO_MIN: f32 = 2.0;
/// S1: the excess, in percentage points, that reads as full severity.
///
/// Placeholder start value (the blueprint names none) until the calibration.
pub const S1_SEVERITY_SCALE_PCT: f32 = 30.0;

/// S2: the center's light mix below this (0 to 1) fires.
///
/// Start value until the calibration.
pub const S2_EVENNESS_MAX: f32 = 0.45;
/// S2: one zone with at least this share of the center's light, in percent, fires ...
///
/// Start value until the calibration.
pub const S2_ONE_ZONE_MIN_PCT: f32 = 70.0;
/// S2: ... when the center's dark share, in percent, is also below this.
///
/// Start value until the calibration.
pub const S2_DARK_MAX_PCT: f32 = 3.0;
/// S2: the light mix shortfall that reads as full severity.
///
/// Placeholder start value (the blueprint names none) until the calibration.
pub const S2_EVENNESS_SCALE: f32 = 0.3;
/// S2: the zone share excess, in percentage points, that reads as full severity.
///
/// Placeholder start value (the blueprint names none) until the calibration.
pub const S2_ONE_ZONE_SCALE_PCT: f32 = 30.0;

/// S3: the center's static area, in percent, from which it fires.
///
/// Start value until the calibration.
pub const S3_CENTER_MIN_PCT: f32 = 60.0;
/// S3: the face's static area, in percent, from which it fires.
///
/// Start value until the calibration.
pub const S3_FACE_MIN_PCT: f32 = 55.0;
/// S3: the excess, in percentage points, that reads as full severity.
///
/// Placeholder start value (the blueprint names none) until the calibration.
pub const S3_SEVERITY_SCALE_PCT: f32 = 30.0;

/// S4: the center's pattern size over the mid region's, from which it fires.
///
/// Start value until the calibration.
pub const S4_GRAIN_RATIO_MIN: f32 = 2.5;
/// S4: fewer virtual facets than this in the center fires.
///
/// Start value until the calibration.
pub const S4_MIN_VIRTUAL_FACETS: u32 = 12;
/// S4: the ratio excess that reads as full severity.
///
/// Placeholder start value (the blueprint names none) until the calibration.
pub const S4_RATIO_SCALE: f32 = 2.5;

/// S5: the windowing, in percent, at 5, 10 or 15 degrees of tilt from which the window "opens".
///
/// Start value until the calibration. It mirrors the editor's windowing Check at a tilt.
pub const S5_TILT_LIMIT_PCT: f32 = 15.0;
/// S5: it fires only while table-up windowing is below this, in percent.
///
/// Start value until the calibration. It mirrors the editor's table-up windowing Check.
pub const S5_TABLE_UP_LIMIT_PCT: f32 = 15.0;
/// S5: the windowing excess, in percentage points, that reads as full severity.
///
/// Placeholder start value (the blueprint names none) until the calibration.
pub const S5_SEVERITY_SCALE_PCT: f32 = 15.0;
/// The tilts, in degrees, of the four small-tilt readings (the 20 degree one is reported, not judged).
pub const SMALL_TILT_DEG: [f32; 4] = [5.0, 10.0, 15.0, 20.0];
/// How many of the small-tilt readings S5 judges: 5, 10 and 15 degrees.
const S5_JUDGED_READINGS: usize = 3;

/// S6: a dark pocket of at least this share of the face, in percent, fires.
///
/// Start value until the calibration.
pub const S6_MIN_POCKET_PCT: f32 = 3.0;
/// S6: the pocket excess, in percentage points of the face, that reads as full severity.
///
/// Placeholder start value (the blueprint names none) until the calibration.
pub const S6_SEVERITY_SCALE_PCT: f32 = 12.0;

/// S7: a face Contrast (0 to 100) below this fires.
///
/// Placeholder start value (the blueprint names "a floor" and no number) until the calibration.
pub const S7_CONTRAST_FLOOR: f32 = 6.0;

/// S8: the fire index fires below this fraction of the reference stone's in the same material.
///
/// Placeholder start value (the blueprint names "a fraction" and no number) until the calibration.
pub const S8_FIRE_FRACTION: f32 = 0.6;

/// S9: the face's lit-edge share ("Sparkle"), in percent, must be below this ...
///
/// Placeholder start value (the blueprint names "the lowest band") until the calibration.
pub const S9_EDGE_BAND_MAX_PCT: f32 = 5.0;
/// S9: ... and the face's flashes when rocked, in percent, below this.
///
/// Placeholder start value (the blueprint names "the lowest band") until the calibration.
pub const S9_FLIP_BAND_MAX_PCT: f32 = 10.0;

/// S10: a yield below this share of the preform, in percent, fires.
///
/// Placeholder start value (the blueprint names "a preform-relative floor") until the calibration.
pub const S10_YIELD_FLOOR_PCT: f32 = 25.0;
/// S10: a total depth below this share of the width, in percent, fires.
///
/// Placeholder start value (the blueprint names "a band") until the calibration.
pub const S10_DEPTH_MIN_PCT: f32 = 45.0;
/// S10: a total depth above this share of the width, in percent, fires.
///
/// Placeholder start value (the blueprint names "a band") until the calibration.
pub const S10_DEPTH_MAX_PCT: f32 = 80.0;
/// S10: the depth distance outside the band, in percentage points, that reads as full severity.
///
/// Placeholder start value (the blueprint names none) until the calibration.
pub const S10_DEPTH_SCALE_PCT: f32 = 20.0;

/// S11: the smallest facet reads as awkward below this many times the undersize floor.
///
/// Start value until the calibration (blueprint 5.4, guard 8: three times the floor).
pub const S11_SMALL_FACET_FACTOR: f64 = 3.0;
/// S11: more facets than this reads as awkward to cut.
///
/// Placeholder start value (the blueprint names "the facet count") until the calibration.
pub const S11_FACET_COUNT_MAX: usize = 150;
/// S11: the severity each cuttability issue adds.
///
/// Placeholder start value (the blueprint names none) until the calibration.
pub const S11_SEVERITY_PER_ISSUE: f32 = 0.25;

/// S12: a rim lighter than the center by more than this many L* points fires.
///
/// Placeholder start value (the blueprint names "a set step") until the calibration.
pub const S12_LIGHTNESS_STEP: f32 = 8.0;
/// S12: the step excess, in L* points, that reads as full severity.
///
/// Placeholder start value (the blueprint names none) until the calibration.
pub const S12_SEVERITY_SCALE: f32 = 20.0;

// ---------------------------------------------------------------------------------------------
// The one measurement
// ---------------------------------------------------------------------------------------------

/// What a scorer measures from a solved stone, on this computer or on a render server.
#[derive(Debug, Clone, PartialEq)]
pub struct MeasuredFigures {
    /// The table-up pose, full pass.
    pub table_up: TableUpFigures,
    /// The rock stack's figures on the reported grid (64).
    pub pattern: PatternFigures,
    /// The rock stack's figures on the grid shifted by half a cell (blueprint 5.4).
    pub pattern_second_grid: PatternFigures,
    /// The largest dark pocket of the first grid, percent of the face.
    pub dark_pocket_pct: f32,
    /// The tilt profile entries up to the rating range.
    pub tilt: TiltWindow,
    /// CIELAB lightness of the center, mid and rim at table-up (detector S12): traced for an
    /// absorbing material only, `None` otherwise. [`PathFigures`] does not hold it.
    pub region_lightness: Option<[f32; 3]>,
}

/// A solved design as the tracer takes it: planes, concave tools and facet finishes.
///
/// The same stone every optimizer score measures, so the base, the optimizer's pattern term and the
/// candidates of a run are rated on one stone.
pub struct SensedStone {
    planes: Vec<GpuFacetPlane>,
    tools: Vec<ToolPrimitive>,
    finishes: Vec<FacetFinish>,
}

impl SensedStone {
    /// The stone of `design` whose solved tiers are `solved` and whose flat plane arrangement is
    /// `planes` (`Design::planes_from_solved` of `solved`).
    #[must_use]
    pub fn of(design: &Design, solved: &[SolvedTier], planes: &[(DVec3, f64)]) -> Self {
        let gpu = to_gpu_planes(planes);
        let finishes = design.facet_finishes_from_solved(solved, &gpu);
        Self {
            tools: design.tools_for_scoring(planes),
            planes: gpu,
            finishes,
        }
    }

    /// The borrowed stone with its finishes, as every metrics entry point takes it.
    #[must_use]
    pub fn finished(&self) -> FinishedStone<'_> {
        FinishedStone::new(
            StoneGeometry {
                planes: &self.planes,
                tools: &self.tools,
            },
            &self.finishes,
        )
    }
}

/// The design's half-space planes (`n . x <= m`) as the tracer's `GpuFacetPlane`s.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the plane offset is narrowed to f32 for the raytracer, the GPU and storage precision"
)]
fn to_gpu_planes(planes: &[(DVec3, f64)]) -> Vec<GpuFacetPlane> {
    planes
        .iter()
        .map(|&(normal, offset)| GpuFacetPlane::new(normal.as_vec3(), -offset as f32))
        .collect()
}

/// The table-up full pass of `stone`, the pose every other tool reads (camera yaw 0, pitch 90).
fn table_up_figures(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
) -> TableUpFigures {
    TableUpFigures::from(evaluate_gem_optical_metrics_finished(
        stone,
        material,
        0.0,
        90.0_f32.to_radians(),
        environment,
    ))
}

/// The figures of one rock stack and its dark pocket, `None` only when cancelled.
fn rock_figures(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    request: &PatternRequest,
    max_threads: Option<usize>,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Option<(PatternFigures, f32)> {
    let stack = evaluate_pattern_stack_finished(
        stone,
        material,
        environment,
        request,
        max_threads,
        cancel,
    )?;
    Some((
        pattern_figures(&stack),
        dark_pocket_pct(&stack, DARK_POCKET_MIN_POSES),
    ))
}

/// Measures a solved stone under the grading tray.
///
/// That is the table-up full pass, the rock stack on both grids (the figures of both and the dark
/// pocket of the first) and the tilt window of the range, and, for an absorbing material, the
/// lightness of the center, mid and rim (S12).
///
/// `tilt_rating_range_deg` is the run's rating range, 30 or 90. `None` only when `cancel` stopped
/// the work. The hook is polled before each stage and between the poses of the rock stacks; the
/// tilt trace takes a flag instead of a hook and runs to its end, so a cancel that arrives during
/// it is seen when it finishes (about 241 poses at 30 degrees, 724 at 90).
#[must_use]
pub fn measure_stone(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    tilt_rating_range_deg: u16,
    max_threads: Option<usize>,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Option<MeasuredFigures> {
    if cancel() {
        return None;
    }
    let environment = canonical_environment();
    let table_up = table_up_figures(stone, material, environment);
    let (pattern, pocket) = rock_figures(
        stone,
        material,
        environment,
        &PatternRequest::rock(),
        max_threads,
        cancel,
    )?;
    let (pattern_second_grid, _) = rock_figures(
        stone,
        material,
        environment,
        &PatternRequest::second_grid(),
        max_threads,
        cancel,
    )?;
    if cancel() {
        return None;
    }
    let never = AtomicBool::new(false);
    let tilt = evaluate_tilt_window_finished_threaded(
        stone,
        material,
        environment,
        max_threads,
        tilt_rating_range_deg,
        &never,
    )?;
    let region_lightness = if MaterialFacts::of(material).absorbs {
        if cancel() {
            return None;
        }
        Some(evaluate_region_lightness_finished(
            stone,
            material,
            environment,
            max_threads,
            cancel,
        )?)
    } else {
        None
    };
    Some(MeasuredFigures {
        table_up,
        pattern,
        pattern_second_grid,
        dark_pocket_pct: pocket,
        tilt,
        region_lightness,
    })
}

/// Adds what is derived (the tilt means over the range, the small-tilt windowing) and the shape.
///
/// `shape` is the stone's [`ShapeFigures`], with its yield filled in by the caller when the yield
/// matters (`ShapeFigures::with_yield`).
#[must_use]
pub fn path_figures(measured: MeasuredFigures, shape: ShapeFigures) -> PathFigures {
    let tilt_means = tilt_window_means(&measured.tilt);
    let small_tilt_windowing_pct = small_tilt_windowing(&measured.tilt);
    let tilt_rating_range_deg = measured.tilt.max_tilt_deg;
    PathFigures {
        table_up: measured.table_up,
        pattern: measured.pattern,
        pattern_second_grid: measured.pattern_second_grid,
        dark_pocket_pct: measured.dark_pocket_pct,
        small_tilt_windowing_pct,
        tilt: measured.tilt,
        tilt_means,
        tilt_rating_range_deg,
        shape,
    }
}

/// The table-up fire index of the standard round brilliant in `material`, under the grading tray.
///
/// The yardstick of detector S8: fire scales with dispersion, so the floor is a fraction of what a
/// reference stone gives in the same material. About three units of tracing. `None` when the
/// reference does not solve or its fire was not measured.
#[must_use]
pub fn reference_fire_index(material: &GemMaterial) -> Option<f32> {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let solved = design.solve().ok()?;
    let planes = design.planes_from_solved(&solved);
    let stone = SensedStone::of(&design, &solved, &planes);
    let figures = table_up_figures(stone.finished(), material, canonical_environment());
    figures
        .fire_and_scintillation_measured
        .then_some(figures.fire_index)
}

/// Senses `design` in `material` under the grading tray (blueprint 4.1, step 1).
///
/// One geometry pass ([`BaseAnalysis::build`]), then [`measure_stone`] on the solved stone,
/// [`path_figures`], the reference stone's fire index for S8, and [`detect`]. The region lightness
/// of S12 comes from [`measure_stone`] (traced for an absorbing material only).
/// `material` is the material as the run rates it (sized as Optimize sizes it).
///
/// `None` when the design does not solve or its solid does not close, or when `cancel` stopped the
/// work.
#[must_use]
pub fn sense_design(
    design: &Design,
    material: &GemMaterial,
    tilt_rating_range_deg: u16,
    max_threads: Option<usize>,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Option<SenseResult> {
    let base = BaseAnalysis::build(design, material)?;
    let stone = SensedStone::of(&base.design, &base.solved, &base.planes);
    let mut measured = measure_stone(
        stone.finished(),
        material,
        tilt_rating_range_deg,
        max_threads,
        cancel,
    )?;
    if cancel() {
        return None;
    }
    let region_lightness = measured.region_lightness.take();
    let inputs = SenseInputs {
        figures: path_figures(measured, base.shape),
        warnings: base.warnings,
        cut_meets: base.cut_meets,
        girdle_level: base.girdle_level,
        yield_report: base.yield_report,
        material: base.material,
        reference_fire_index: reference_fire_index(material),
        region_lightness,
    };
    let weaknesses = detect(&inputs);
    Some(SenseResult { inputs, weaknesses })
}

// ---------------------------------------------------------------------------------------------
// The detectors' entry points
// ---------------------------------------------------------------------------------------------

/// The weaknesses of `inputs` that fire, S1 to S12, most severe first.
///
/// Equal severities keep the order of [`WeaknessKind`]. Reads the figures of the first grid.
#[must_use]
pub fn detect(inputs: &SenseInputs) -> Vec<Weakness> {
    let mut found: Vec<Weakness> = WeaknessKind::ALL
        .iter()
        .filter_map(|&kind| run_detector(kind, inputs, &inputs.figures.pattern))
        .collect();
    found.sort_by(|a, b| {
        b.severity
            .total_cmp(&a.severity)
            .then_with(|| a.kind.cmp(&b.kind))
    });
    found
}

/// The severity, 0 to 1, of detector `kind` on `inputs`: 0 when it does not fire.
///
/// It reads the figures of the first grid. A path's gain on a pattern figure counts only when it is
/// also there on the second grid (blueprint 5.4, guard 3): see [`weakness_severity_second_grid`].
#[must_use]
pub fn weakness_severity(kind: WeaknessKind, inputs: &SenseInputs) -> f32 {
    severity_of(run_detector(kind, inputs, &inputs.figures.pattern))
}

/// [`weakness_severity`] on the pattern figures of the grid shifted by half a cell.
///
/// Detectors that read no pattern figure (S5, S6, S8, S10, S11, S12) give the same number as
/// [`weakness_severity`].
#[must_use]
pub fn weakness_severity_second_grid(kind: WeaknessKind, inputs: &SenseInputs) -> f32 {
    severity_of(run_detector(
        kind,
        inputs,
        &inputs.figures.pattern_second_grid,
    ))
}

/// The severity (0..1) a pattern goal stands for, from one screening stack alone.
///
/// The small-tilt windowing is `None` when the caller did not trace it (then `SmallTiltWindow` is
/// 0). `figures` are the figures of `stack`. The goals read the detectors of the same name:
/// `CenterObserver` is S1, `CenterEvenness` S2, `CenterStatic` S3 (center or face), `FaceSparkle`
/// S9, `SmallTiltWindow` S5 without its table-up condition, `DarkPocket` S6 with the pose count
/// scaled to the stack, and `Lively` the mean of S1, S2, S3 and S9. A screening stack has five poses,
/// so its static and flash shares read higher than those of the rock stack.
#[must_use]
pub fn goal_severity(
    goal: PatternGoal,
    stack: &PatternStack,
    figures: &PatternFigures,
    small_tilt_window_pct: Option<[f32; 4]>,
) -> f32 {
    match goal {
        PatternGoal::CenterObserver => severity_of(viewer_reflection(figures)),
        PatternGoal::CenterEvenness => severity_of(one_note_center(figures)),
        PatternGoal::CenterStatic => severity_of(static_pattern(figures)),
        PatternGoal::FaceSparkle => severity_of(weak_sparkle(figures)),
        PatternGoal::SmallTiltWindow => small_tilt_window_pct
            .and_then(small_tilt_severity)
            .unwrap_or(0.0),
        PatternGoal::DarkPocket => {
            let pocket = dark_pocket_pct(stack, dark_pocket_min_poses_for(stack.poses.len()));
            pocket_severity(pocket).unwrap_or(0.0)
        }
        PatternGoal::Lively => lively_severity(figures),
    }
}

/// The poses a dark pocket must be dark in for a stack of `pose_count` poses.
///
/// [`DARK_POCKET_MIN_POSES`] of [`ROCK_STACK_POSES`], scaled to the stack and rounded up, never
/// below one: 10 for the rock stack, 4 for a screening stack of five poses.
#[must_use]
pub const fn dark_pocket_min_poses_for(pose_count: usize) -> usize {
    let scaled = (DARK_POCKET_MIN_POSES * pose_count).div_ceil(ROCK_STACK_POSES);
    if scaled == 0 { 1 } else { scaled }
}

/// The mean severity of S1, S2, S3 and S9 (blueprint 4.3, "Lively").
fn lively_severity(figures: &PatternFigures) -> f32 {
    let parts = [
        viewer_reflection(figures),
        one_note_center(figures),
        static_pattern(figures),
        weak_sparkle(figures),
    ];
    parts.into_iter().map(severity_of).sum::<f32>() / 4.0
}

/// The detector of `kind`, reading the pattern figures `pattern` in place of the stored ones.
fn run_detector(
    kind: WeaknessKind,
    inputs: &SenseInputs,
    pattern: &PatternFigures,
) -> Option<Weakness> {
    match kind {
        WeaknessKind::ViewerReflection => viewer_reflection(pattern),
        WeaknessKind::OneNoteCenter => one_note_center(pattern),
        WeaknessKind::Static => static_pattern(pattern),
        WeaknessKind::CoarseCenter => coarse_center(pattern),
        WeaknessKind::SmallTiltWindow => small_tilt_window(inputs),
        WeaknessKind::DarkPocket => dark_pocket(inputs),
        WeaknessKind::LowContrast => low_contrast(inputs, pattern),
        WeaknessKind::WeakFire => weak_fire(inputs),
        WeaknessKind::WeakSparkle => weak_sparkle(pattern),
        WeaknessKind::YieldOrDepth => yield_or_depth(inputs),
        WeaknessKind::Cuttability => cuttability(inputs),
        WeaknessKind::DarkCenter => dark_center(inputs),
    }
}

// ---------------------------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------------------------

/// How far `value` is above `limit`, in units of `scale`, clamped to 0..1.
const fn above(value: f32, limit: f32, scale: f32) -> f32 {
    ((value - limit) / scale).clamp(0.0, 1.0)
}

/// How far `value` is below `limit`, in units of `scale`, clamped to 0..1.
const fn below(value: f32, limit: f32, scale: f32) -> f32 {
    ((limit - value) / scale).clamp(0.0, 1.0)
}

/// The severity of a fired detector from its excess: clamped, and never below the floor.
const fn fired(excess: f32) -> f32 {
    excess.clamp(0.0, 1.0).max(FIRED_SEVERITY_FLOOR)
}

/// The severity of a detector's answer, 0 when it did not fire.
fn severity_of(answer: Option<Weakness>) -> f32 {
    answer.map_or(0.0, |found| found.severity)
}

/// A fired weakness with the severity of `excess`.
const fn weakness(
    kind: WeaknessKind,
    region: Region,
    excess: f32,
    values: Vec<(Value, f32)>,
) -> Weakness {
    Weakness {
        kind,
        region,
        severity: fired(excess),
        values,
    }
}

/// Whether a region holds any cell: its three shares at table-up add up to about 100.
const fn has_cells(region: &RegionFigures) -> bool {
    region.lit_pct + region.observer_pct + region.dark_pct > 0.0
}

/// `value` narrowed to the `f32` the figures hold.
#[expect(
    clippy::cast_possible_truncation,
    reason = "percentages and fractions read from f64 shape figures fit f32 easily"
)]
const fn narrow(value: f64) -> f32 {
    value as f32
}

// ---------------------------------------------------------------------------------------------
// S1 to S4, S9: the pattern detectors
// ---------------------------------------------------------------------------------------------

/// S1: the viewer's reflection fills the center.
///
/// The center share and the face share count together (blueprint 5.4, guard 6): the severity falls
/// when the face's share rises, so moving the reflection to the rim is no gain.
fn viewer_reflection(pattern: &PatternFigures) -> Option<Weakness> {
    let center = pattern.center.observer_pct;
    let face = pattern.face.observer_pct;
    let ratio_limit = S1_FACE_RATIO_MIN * face;
    if !has_cells(&pattern.center) || center < S1_CENTER_OBSERVER_MIN_PCT || center < ratio_limit {
        return None;
    }
    let past_floor = above(center, S1_CENTER_OBSERVER_MIN_PCT, S1_SEVERITY_SCALE_PCT);
    let past_ratio = above(center, ratio_limit, S1_SEVERITY_SCALE_PCT);
    Some(weakness(
        WeaknessKind::ViewerReflection,
        Region::Center,
        past_floor.min(past_ratio),
        vec![
            (Value::CenterObserverPct, center),
            (Value::FaceObserverPct, face),
        ],
    ))
}

/// S2: the center returns light from one direction only.
fn one_note_center(pattern: &PatternFigures) -> Option<Weakness> {
    let center = &pattern.center;
    if !has_cells(center) {
        return None;
    }
    let largest = center.zone_pct.iter().copied().fold(0.0_f32, f32::max);
    let uneven = center.zone_evenness < S2_EVENNESS_MAX;
    let single = largest >= S2_ONE_ZONE_MIN_PCT && center.dark_pct < S2_DARK_MAX_PCT;
    if !uneven && !single {
        return None;
    }
    let from_mix = if uneven {
        below(center.zone_evenness, S2_EVENNESS_MAX, S2_EVENNESS_SCALE)
    } else {
        0.0
    };
    let from_zone = if single {
        above(largest, S2_ONE_ZONE_MIN_PCT, S2_ONE_ZONE_SCALE_PCT)
    } else {
        0.0
    };
    Some(weakness(
        WeaknessKind::OneNoteCenter,
        Region::Center,
        from_mix.max(from_zone),
        vec![
            (Value::CenterZoneEvenness, center.zone_evenness),
            (Value::LargestZonePct, largest),
            (Value::CenterDarkPct, center.dark_pct),
        ],
    ))
}

/// S3: the center, or the whole face, changes little when the stone is rocked.
///
/// The region is the center when its clause fires, else the face; the more severe clause sets the
/// severity.
fn static_pattern(pattern: &PatternFigures) -> Option<Weakness> {
    let (center, face) = (&pattern.center, &pattern.face);
    let center_excess = (has_cells(center) && center.static_pct >= S3_CENTER_MIN_PCT).then_some(
        above(center.static_pct, S3_CENTER_MIN_PCT, S3_SEVERITY_SCALE_PCT),
    );
    let face_excess = (has_cells(face) && face.static_pct >= S3_FACE_MIN_PCT).then_some(above(
        face.static_pct,
        S3_FACE_MIN_PCT,
        S3_SEVERITY_SCALE_PCT,
    ));
    let (region, excess) = match (center_excess, face_excess) {
        (None, None) => return None,
        (None, Some(from_face)) => (Region::Face, from_face),
        (Some(from_center), Some(from_face)) if from_face > from_center => {
            (Region::Face, from_face)
        }
        (Some(from_center), None | Some(_)) => (Region::Center, from_center),
    };
    Some(weakness(
        WeaknessKind::Static,
        region,
        excess,
        vec![
            (Value::CenterStaticPct, center.static_pct),
            (Value::FaceStaticPct, face.static_pct),
        ],
    ))
}

/// S4: the center shows a few large reflections where the rest shows many small ones.
fn coarse_center(pattern: &PatternFigures) -> Option<Weakness> {
    let (center, mid) = (&pattern.center, &pattern.mid);
    if !has_cells(center) {
        return None;
    }
    let ratio_hit = has_cells(mid)
        && mid.grain_pct > 0.0
        && center.grain_pct >= S4_GRAIN_RATIO_MIN * mid.grain_pct;
    let few_hit = center.virtual_facets < S4_MIN_VIRTUAL_FACETS;
    if !ratio_hit && !few_hit {
        return None;
    }
    let from_ratio = if ratio_hit {
        above(
            center.grain_pct / mid.grain_pct,
            S4_GRAIN_RATIO_MIN,
            S4_RATIO_SCALE,
        )
    } else {
        0.0
    };
    let from_count = if few_hit {
        let minimum = S4_MIN_VIRTUAL_FACETS as f32;
        below(center.virtual_facets as f32, minimum, minimum)
    } else {
        0.0
    };
    Some(weakness(
        WeaknessKind::CoarseCenter,
        Region::Center,
        from_ratio.max(from_count),
        vec![
            (Value::CenterGrainPct, center.grain_pct),
            (Value::MidGrainPct, mid.grain_pct),
            (Value::CenterVirtualFacets, center.virtual_facets as f32),
        ],
    ))
}

/// S9: few facets switch on and off when the stone moves.
fn weak_sparkle(pattern: &PatternFigures) -> Option<Weakness> {
    let face = &pattern.face;
    if !has_cells(face)
        || face.edge_pct >= S9_EDGE_BAND_MAX_PCT
        || face.flip_pct >= S9_FLIP_BAND_MAX_PCT
    {
        return None;
    }
    let from_edge = below(face.edge_pct, S9_EDGE_BAND_MAX_PCT, S9_EDGE_BAND_MAX_PCT);
    let from_flip = below(face.flip_pct, S9_FLIP_BAND_MAX_PCT, S9_FLIP_BAND_MAX_PCT);
    Some(weakness(
        WeaknessKind::WeakSparkle,
        Region::Face,
        from_edge.min(from_flip),
        vec![
            (Value::FaceEdgePct, face.edge_pct),
            (Value::FaceFlipPct, face.flip_pct),
        ],
    ))
}

// ---------------------------------------------------------------------------------------------
// S5, S6: tilt and pocket
// ---------------------------------------------------------------------------------------------

/// The severity of the worst of the judged small-tilt readings, `None` when none reaches the limit.
fn small_tilt_severity(readings: [f32; 4]) -> Option<f32> {
    let (_, worst) = worst_small_tilt(readings);
    (worst >= S5_TILT_LIMIT_PCT).then_some(fired(above(
        worst,
        S5_TILT_LIMIT_PCT,
        S5_SEVERITY_SCALE_PCT,
    )))
}

/// The tilt and the windowing of the worst of the judged small-tilt readings.
fn worst_small_tilt(readings: [f32; 4]) -> (f32, f32) {
    SMALL_TILT_DEG
        .iter()
        .zip(readings)
        .take(S5_JUDGED_READINGS)
        .fold((0.0, f32::NEG_INFINITY), |best, (&tilt, value)| {
            if value > best.1 { (tilt, value) } else { best }
        })
}

/// S5: the window opens at a small tilt while table-up is still closed.
fn small_tilt_window(inputs: &SenseInputs) -> Option<Weakness> {
    let readings = inputs.figures.small_tilt_windowing_pct?;
    if inputs.figures.table_up.windowing_pct >= S5_TABLE_UP_LIMIT_PCT {
        return None;
    }
    let (tilt, worst) = worst_small_tilt(readings);
    if worst < S5_TILT_LIMIT_PCT {
        return None;
    }
    Some(weakness(
        WeaknessKind::SmallTiltWindow,
        Region::Face,
        above(worst, S5_TILT_LIMIT_PCT, S5_SEVERITY_SCALE_PCT),
        vec![
            (Value::TiltDegrees, tilt),
            (Value::SmallTiltWindowingPct, worst),
        ],
    ))
}

/// The severity of a dark pocket of `pocket` percent of the face, `None` when it is too small.
fn pocket_severity(pocket: f32) -> Option<f32> {
    (pocket >= S6_MIN_POCKET_PCT).then_some(fired(above(
        pocket,
        S6_MIN_POCKET_PCT,
        S6_SEVERITY_SCALE_PCT,
    )))
}

/// S6: a patch stays dark however the stone is rocked.
fn dark_pocket(inputs: &SenseInputs) -> Option<Weakness> {
    let pocket = inputs.figures.dark_pocket_pct;
    let severity = pocket_severity(pocket)?;
    Some(weakness(
        WeaknessKind::DarkPocket,
        Region::Face,
        severity,
        vec![(Value::DarkPocketPct, pocket)],
    ))
}

// ---------------------------------------------------------------------------------------------
// S7, S8: contrast and fire
// ---------------------------------------------------------------------------------------------

/// The region with the lowest overhead contrast among those that hold cells, and that contrast.
fn lowest_region_contrast(pattern: &PatternFigures) -> (Region, f32) {
    [
        (Region::Center, &pattern.center),
        (Region::Mid, &pattern.mid),
        (Region::Rim, &pattern.rim),
    ]
    .into_iter()
    .filter(|(_, figures)| has_cells(figures))
    .fold(
        None,
        |best: Option<(Region, f32)>, (region, figures)| match best {
            Some((_, held)) if held <= figures.overhead_contrast => best,
            _ => Some((region, figures.overhead_contrast)),
        },
    )
    .unwrap_or((Region::Face, pattern.face.overhead_contrast))
}

/// S7: light and dark are spread evenly; the pattern has little contrast.
fn low_contrast(inputs: &SenseInputs, pattern: &PatternFigures) -> Option<Weakness> {
    let contrast = inputs.figures.table_up.contrast()?;
    if !contrast.is_finite() || contrast >= S7_CONTRAST_FLOOR {
        return None;
    }
    let (region, regional) = lowest_region_contrast(pattern);
    Some(weakness(
        WeaknessKind::LowContrast,
        region,
        below(contrast, S7_CONTRAST_FLOOR, S7_CONTRAST_FLOOR),
        vec![
            (Value::FaceContrast, contrast),
            (Value::RegionContrast, regional),
        ],
    ))
}

/// S8: little colored fire for this material.
fn weak_fire(inputs: &SenseInputs) -> Option<Weakness> {
    let table_up = &inputs.figures.table_up;
    let reference = inputs.reference_fire_index?;
    if !table_up.fire_and_scintillation_measured || reference.is_nan() || reference <= 0.0 {
        return None;
    }
    let floor = S8_FIRE_FRACTION * reference;
    if table_up.fire_index.is_nan() || table_up.fire_index >= floor {
        return None;
    }
    Some(weakness(
        WeaknessKind::WeakFire,
        Region::Face,
        below(table_up.fire_index, floor, floor),
        vec![
            (Value::FireIndex, table_up.fire_index),
            (Value::FireFloor, floor),
        ],
    ))
}

// ---------------------------------------------------------------------------------------------
// S10 to S12: shape, cutting and depth
// ---------------------------------------------------------------------------------------------

/// S10: the stone keeps little of the preform, or its depth is awkward.
///
/// A design always has a preform, so the yield is judged whenever the report holds one.
fn yield_or_depth(inputs: &SenseInputs) -> Option<Weakness> {
    let shape = &inputs.figures.shape;
    let yield_pct = shape
        .volumetric_yield
        .or(inputs.yield_report.volumetric_yield)
        .map(|share| narrow(100.0 * share));
    let depth_pct = shape.depth_pct.map(narrow);
    let low_yield = yield_pct.filter(|share| *share < S10_YIELD_FLOOR_PCT);
    let odd_depth =
        depth_pct.filter(|depth| *depth < S10_DEPTH_MIN_PCT || *depth > S10_DEPTH_MAX_PCT);
    if low_yield.is_none() && odd_depth.is_none() {
        return None;
    }
    let from_yield = low_yield.map_or(0.0, |share| {
        below(share, S10_YIELD_FLOOR_PCT, S10_YIELD_FLOOR_PCT)
    });
    let from_depth = odd_depth.map_or(0.0, |depth| {
        if depth < S10_DEPTH_MIN_PCT {
            below(depth, S10_DEPTH_MIN_PCT, S10_DEPTH_SCALE_PCT)
        } else {
            above(depth, S10_DEPTH_MAX_PCT, S10_DEPTH_SCALE_PCT)
        }
    });
    let mut values = Vec::new();
    if let Some(share) = yield_pct {
        values.push((Value::YieldPct, share));
    }
    if let Some(depth) = depth_pct {
        values.push((Value::DepthPct, depth));
    }
    Some(weakness(
        WeaknessKind::YieldOrDepth,
        Region::Face,
        from_yield.max(from_depth),
        values,
    ))
}

/// Whether a warning is one of the cutting Checks S11 counts: vanished, undersized, off the gear or
/// out of order.
const fn is_cutting_check(warning: &ManufacturabilityWarning) -> bool {
    matches!(
        warning,
        ManufacturabilityWarning::VanishingFacet { .. }
            | ManufacturabilityWarning::UndersizedFacet { .. }
            | ManufacturabilityWarning::FractionalIndex { .. }
            | ManufacturabilityWarning::OutOfOrderMeet { .. }
    )
}

/// S11: the design has Checks about cutting, or an awkward facet size or count.
fn cuttability(inputs: &SenseInputs) -> Option<Weakness> {
    let shape = &inputs.figures.shape;
    let floating = inputs
        .cut_meets
        .tiers
        .iter()
        .filter(|meet| matches!(meet, CutMeet::Floats { .. }))
        .count();
    let not_level = inputs
        .girdle_level
        .as_ref()
        .is_some_and(|level| !level.is_level());
    let flagged = inputs
        .warnings
        .iter()
        .filter(|warning| is_cutting_check(warning))
        .count();
    let small_limit = DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2 * S11_SMALL_FACET_FACTOR;
    let small = shape
        .smallest_facet_area_w2
        .is_some_and(|fraction| fraction < small_limit);
    let many = shape.facet_count > S11_FACET_COUNT_MAX;
    let issues =
        floating + usize::from(not_level) + flagged + usize::from(small) + usize::from(many);
    if issues == 0 {
        return None;
    }
    let mut values = vec![(Value::Measured, issues as f32)];
    if let Some(fraction) = shape.smallest_facet_area_w2 {
        values.push((Value::SmallestFacetFraction, narrow(fraction)));
        values.push((Value::Limit, narrow(small_limit)));
    }
    values.push((Value::FacetCount, shape.facet_count as f32));
    Some(weakness(
        WeaknessKind::Cuttability,
        Region::Face,
        issues as f32 * S11_SEVERITY_PER_ISSUE,
        values,
    ))
}

/// S12: the center is darker than the rim because the light travels furthest there.
///
/// Only for an absorbing material, and only when the inputs hold the region lightness.
fn dark_center(inputs: &SenseInputs) -> Option<Weakness> {
    if !inputs.material.absorbs {
        return None;
    }
    let [center, _, rim] = inputs.region_lightness?;
    let step = rim - center;
    if step.is_nan() || step <= S12_LIGHTNESS_STEP {
        return None;
    }
    Some(weakness(
        WeaknessKind::DarkCenter,
        Region::Center,
        above(step, S12_LIGHTNESS_STEP, S12_SEVERITY_SCALE),
        vec![(Value::CenterLightness, center), (Value::RimLightness, rim)],
    ))
}
