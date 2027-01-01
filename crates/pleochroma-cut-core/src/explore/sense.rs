//! Sensing: what is weak in a design, and the one measurement every scorer shares.
//!
//! [`sense_design`] measures the base design under the grading tray and runs the twelve detectors
//! S1 to S12 on the figures. The measurement itself is [`measure_stone`] plus
//! [`path_figures`]. Local and remote finalists must satisfy the same eligibility rules.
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
//! The thresholds are in `sense/thresholds.rs`, the detectors in `sense/detectors.rs`.

mod detectors;
mod gated_stone;
mod thresholds;

pub use super::sense_measurement::{measure_stone, measure_stone_observed, path_figures};
pub use gated_stone::StoneFault;
pub use thresholds::*;

use super::{
    base::BaseAnalysis,
    sense_measurement::{check_cancel, table_up_figures},
    types::{SenseInputs, SenseResult, TableUpFigures, Weakness, WeaknessKind},
};
use crate::{
    design::{ConstraintTier, Design, ScheduleMeta},
    optimize::{PatternGoal, canonical_environment},
    preform::PreformSpec,
};
use detectors::{
    center_reflection, coarse_center, cuttability, dark_center, dark_pocket, low_contrast,
    one_note_center, pocket_severity, small_tilt_severity, small_tilt_window, static_pattern,
    viewer_reflection, weak_fire, weak_sparkle, yield_or_depth,
};
use glam::DVec3;
use pleochroma::{
    color::metrics::{FinishedStone, PatternFigures, PatternStack, TiltWindow, dark_pocket_pct},
    geometry::{GpuFacetPlane, StoneGeometry, meet_solver::SolvedTier, tool::ToolPrimitive},
    observation::{ObservationReason, ObservationStatus},
    optics::{materials::GemMaterial, raytracer::FacetFinish},
};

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
    /// The rock stack's figures on the grid shifted by half a cell.
    pub pattern_second_grid: PatternFigures,
    /// The largest dark pocket of the first grid, percent of the face.
    pub dark_pocket_pct: f32,
    /// The tilt profile entries up to the rating range.
    pub tilt: TiltWindow,
    /// CIELAB lightness of the center, mid and rim at table-up (detector S12): traced for an
    /// absorbing material only, `None` otherwise. [`super::types::PathFigures`] does not hold it.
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

    /// A stone with no planes, tools or finishes: the stone of the placeholder paths.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn without_geometry() -> Self {
        Self {
            planes: Vec::new(),
            tools: Vec::new(),
            finishes: Vec::new(),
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
///
/// All or none: a plane the typed entry refuses gives the empty list, the stone with no geometry
/// that every scorer reads as "no measurement".
fn to_gpu_planes(planes: &[(DVec3, f64)]) -> Vec<GpuFacetPlane> {
    gated_stone::checked_planes(planes).unwrap_or_default()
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
    let masts = design.solve_aligned().ok()?;
    let planes = design.planes_from_aligned(&masts);
    let stone = SensedStone::of(&design, masts.as_slice(), &planes);
    let figures = table_up_figures(stone.finished(), material, canonical_environment(), &|| false).ok()?;
    Some(figures.fire_index)
}

/// Senses `design` in `material` under the grading tray.
///
/// One geometry pass ([`BaseAnalysis::build`]), then [`measure_stone`] on the solved stone,
/// [`path_figures`], the reference stone's fire index for S8, and [`detect`]. The region lightness
/// of S12 comes from [`measure_stone`] (traced for an absorbing material only).
/// `material` is the material as the run rates it (sized as Optimize sizes it);
/// `specific_gravity` is that material's, for the carat estimate.
///
/// Returns figures only after sensing completes with eligible observations.
#[must_use]
pub fn sense_design(
    design: &Design,
    material: &GemMaterial,
    specific_gravity: Option<f64>,
    tilt_rating_range_deg: u16,
    max_threads: Option<usize>,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Option<SenseResult> {
    sense_design_observed(
        design,
        material,
        specific_gravity,
        tilt_rating_range_deg,
        max_threads,
        cancel,
    )
    .ok()
}

/// Senses a design and retains the reason when it cannot be rated.
///
/// # Errors
///
/// Returns the observation status for cancellation, invalid geometry or incomplete measurements.
pub fn sense_design_observed(
    design: &Design,
    material: &GemMaterial,
    specific_gravity: Option<f64>,
    tilt_rating_range_deg: u16,
    max_threads: Option<usize>,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<SenseResult, ObservationStatus> {
    check_cancel(cancel)?;
    let base = BaseAnalysis::build(design, material, specific_gravity)
        .ok_or(ObservationStatus::Failed(ObservationReason::SolverFailed))?;
    let stone = SensedStone::of(&base.design, &base.solved, &base.planes);
    let measured = measure_stone_observed(
        stone.finished(),
        material,
        tilt_rating_range_deg,
        max_threads,
        cancel,
    )?;
    check_cancel(cancel)?;
    let region_lightness = measured.region_lightness;
    let inputs = SenseInputs {
        figures: path_figures(measured, base.shape)?,
        warnings: base.warnings,
        cut_meets: base.cut_meets,
        girdle_level: base.girdle_level,
        yield_report: base.yield_report,
        material: base.material,
        reference_fire_index: reference_fire_index(material),
        region_lightness,
    };
    let weaknesses = detect(&inputs);
    Ok(SenseResult { inputs, weaknesses })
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
        .map(|mut weakness| {
            weakness.severity = weakness.severity.min(1.0);
            weakness
        })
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
/// also there on the second grid: see [`weakness_severity_second_grid`].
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

/// How far past its threshold detector `kind` reads on `inputs`, in units of full severity: the
/// severity without its upper limit of 1, 0 when it does not fire.
///
/// A gain is measured on this, so that an improvement counts while the severity is still full.
#[must_use]
pub(super) fn weakness_excess(kind: WeaknessKind, inputs: &SenseInputs) -> f32 {
    excess_of(run_detector(kind, inputs, &inputs.figures.pattern))
}

/// [`weakness_excess`] on the pattern figures of the grid shifted by half a cell.
#[must_use]
pub(super) fn weakness_excess_second_grid(kind: WeaknessKind, inputs: &SenseInputs) -> f32 {
    excess_of(run_detector(
        kind,
        inputs,
        &inputs.figures.pattern_second_grid,
    ))
}

/// Whether the center condition of S1 holds on `inputs`.
#[must_use]
pub(super) fn reflection_fills_center(inputs: &SenseInputs) -> bool {
    center_reflection(&inputs.figures.pattern).is_some()
}

/// The severity (0..1) a pattern goal stands for, from one screening stack alone.
///
/// The small-tilt windowing is `None` when the caller did not trace it (then `SmallTiltWindow` is
/// 0). `figures` are the figures of `stack`. The goals read the detectors of the same name:
/// `CenterObserver` is the center condition of S1, `CenterEvenness` S2, `CenterStatic` S3 (center
/// or face), `FaceSparkle` S9, `SmallTiltWindow` S5 without its table-up condition, `DarkPocket` S6
/// with the pose count scaled to the stack, and `Lively` the mean of S1, S2, S3 and S9. A screening
/// stack has five poses, so its static and flash shares read higher than those of the rock stack.
#[must_use]
pub fn goal_severity(
    goal: PatternGoal,
    stack: &PatternStack,
    figures: &PatternFigures,
    small_tilt_window_pct: Option<[f32; 4]>,
) -> f32 {
    match goal {
        PatternGoal::CenterObserver => severity_of(center_reflection(figures)),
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

/// The mean severity of S1, S2, S3 and S9 ("Lively").
fn lively_severity(figures: &PatternFigures) -> f32 {
    let parts = [
        center_reflection(figures),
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

/// The severity of a detector's answer, 0 when it did not fire.
fn severity_of(answer: Option<Weakness>) -> f32 {
    excess_of(answer).min(1.0)
}

/// The excess of a detector's answer, 0 when it did not fire.
fn excess_of(answer: Option<Weakness>) -> f32 {
    answer.map_or(0.0, |found| found.severity)
}

#[cfg(test)]
mod gpu_plane_tests {
    use super::to_gpu_planes;
    use glam::DVec3;

    /// A degenerate plane makes the sensed stone empty instead of handing
    /// the tracer a plane with a NaN normal.
    #[test]
    fn a_degenerate_plane_gives_no_geometry_not_a_nan_plane() {
        let good = (DVec3::Y, 1.0);
        assert_eq!(to_gpu_planes(&[good]).len(), 1);
        assert_eq!(to_gpu_planes(&[good, (DVec3::ZERO, 1.0)]).len(), 0);
        assert_eq!(
            to_gpu_planes(&[good, (DVec3::new(f64::NAN, 0.0, 0.0), 1.0)]).len(),
            0
        );
    }
}
