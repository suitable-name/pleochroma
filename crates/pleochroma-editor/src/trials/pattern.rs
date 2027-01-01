//! "Measure the Pattern": the rock stack of one trial under the Grading tray, and of the
//! Baseline it is read against.
//!
//! [`measure_pattern`] traces one design; [`measured_pattern`] traces the trial first and then
//! the Baseline, each with the material at its own girdle width. Both are plain functions with no clock or thread of their own: the caller runs
//! them wherever it likes and passes the cancel flag in.

use super::{
    MeasuredPattern, Trial,
    keys::{Mismatch, axis_part, mismatch, with_axis_of},
    texts::NO_STONE_PATTERN_TEXT,
};
use crate::{material_lookup::StoneMaterial, stone_orientation::orientation_override};
use pleochroma::{
    cast::f64_to_f32,
    color::metrics::{
        PatternFigures, PatternRequest, PatternStack, evaluate_pattern_stack_finished,
        pattern_figures,
    },
    geometry::{
        GpuFacetPlane,
        meet_solver::SolvedTier,
        stone_metrics::{SolidStatus, build_solid_mesh},
    },
    optics::materials::GemMaterial,
    render_setup,
};
use pleochroma_cut_core::{
    AlignedMasts, Design, StoneRenderEffects, explore::SensedStone,
    material::pattern::follow_noted_pattern,
};

/// What a trial of another material or other optics is told instead of a measurement.
pub const RESCORE_FIRST_TEXT: &str = "This trial was scored in another material or with other \
    optics. Press Re-score Trials, then measure its pattern.";

/// The design "Measure the Pattern" traces for `trial`, with the design now keyed
/// `current_key` and carrying the effects `now`.
///
/// The pattern is traced under the material of the design now, so it describes the same stone
/// as the trial's figures. A trial filed under the Crystal Axis of the design now (kept under
/// it, or scored again under it) is traced in that axis; another keeps its own, the one its
/// figures were scored under.
///
/// # Errors
///
/// [`RESCORE_FIRST_TEXT`] for a trial whose figures were scored in another material or with
/// other optics.
pub fn pattern_subject(
    trial: &Trial,
    current_key: &str,
    now: &StoneRenderEffects,
) -> Result<Design, &'static str> {
    if matches!(
        mismatch(&trial.material_key, current_key),
        Some(Mismatch::Material | Mismatch::Optics)
    ) {
        return Err(RESCORE_FIRST_TEXT);
    }
    let mut design = trial.design.clone();
    if axis_part(&trial.material_key) == axis_part(current_key) {
        design.render_effects = with_axis_of(&design.render_effects, now);
    }
    Ok(design)
}

/// Why a design has no pattern figures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoPattern {
    /// The design does not solve or does not close into a stone.
    NoStone,
    /// The trace was cancelled.
    Cancelled,
}

impl NoPattern {
    /// The sentence to show for a measurement that was asked for; `None` for a cancelled one,
    /// which needs none.
    #[must_use]
    pub const fn problem(self) -> Option<&'static str> {
        match self {
            Self::NoStone => Some(NO_STONE_PATTERN_TEXT),
            Self::Cancelled => None,
        }
    }
}

/// `material` oriented and sized for the stone `design` makes with `planes`: the orientation
/// the design's render effects give it, sized for the design's girdle width and the stone's
/// faces, with zones that follow the Crystal Axis turned to it. This is the tailoring a
/// resolved selection receives before the pattern stack traces a stone.
fn rated_for_stone(
    material: &GemMaterial,
    design: &Design,
    planes: &[GpuFacetPlane],
) -> GemMaterial {
    let orientation = orientation_override(&design.render_effects, material);
    let width = design.girdle_diameter_mm.unwrap_or_default();
    let tracer_width = f64_to_f32(width);
    let mm = if tracer_width.is_finite() && tracer_width > 0.0 {
        width
    } else {
        0.0
    };
    let mut rated = render_setup::material_for_stone_oriented(
        material.clone(),
        f64_to_f32(mm),
        planes,
        orientation,
    );
    follow_noted_pattern(&mut rated);
    rated
}

/// The pattern figures of `design` under the Grading tray with `material`.
///
/// `solved` are the design's solved masts; without them the design is solved here.
///
/// # Errors
///
/// Why there are no figures, as [`measure_pattern_stack`] says.
pub fn measure_pattern(
    design: &Design,
    solved: Option<&[SolvedTier]>,
    material: &GemMaterial,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<PatternFigures, NoPattern> {
    measure_pattern_stack(design, solved, material, cancelled).map(|stack| pattern_figures(&stack))
}

/// The rock stack of `design` under the Grading tray with `material`, traced once so that
/// both its figures ([`pattern_figures`]) and its maps
/// ([`crate::compare_view::strip::pattern_maps`]) can be read from it.
///
/// `solved` are the design's solved masts; without them the design is solved here.
///
/// # Errors
///
/// [`NoPattern::NoStone`] for a design that does not solve, a mast list that does not match
/// the design's tiers or a design that does not close into a solid; [`NoPattern::Cancelled`]
/// for a cancelled trace.
pub fn measure_pattern_stack(
    design: &Design,
    solved: Option<&[SolvedTier]>,
    material: &GemMaterial,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<PatternStack, NoPattern> {
    let own;
    let solved: &[SolvedTier] = if let Some(masts) = solved {
        masts
    } else {
        own = design.solve().map_err(|_| NoPattern::NoStone)?;
        &own
    };
    let aligned = AlignedMasts::try_new(design, solved).map_err(|_| NoPattern::NoStone)?;
    let planes = design.planes_from_aligned(&aligned);
    if !matches!(build_solid_mesh(&planes), SolidStatus::Closed(_)) {
        return Err(NoPattern::NoStone);
    }
    let stone = SensedStone::of(design, solved, &planes);
    // Oriented and sized for this stone's own masts, in the orientation its design gives it.
    let material = rated_for_stone(material, design, stone.finished().geometry().planes);
    evaluate_pattern_stack_finished(
        stone.finished(),
        &material,
        &PatternRequest::rock(),
        None,
        cancelled,
    )
    .ok_or(NoPattern::Cancelled)
}

/// The Baseline a trial's pattern is read against.
#[derive(Debug, Clone, Copy)]
pub enum BaselinePattern<'a> {
    /// Nothing to trace: no Baseline, one that gives no stone, or figures of an earlier
    /// measurement.
    Known(Option<&'a PatternFigures>),
    /// Its design, with its masts when they are at hand.
    Trace(&'a Design, Option<&'a [SolvedTier]>),
}

/// `material` with its overrides sized for the girdle width of `design`.
#[must_use]
pub fn at_own_width(design: &Design, material: &StoneMaterial) -> GemMaterial {
    material.rendered(design.girdle_diameter_mm.unwrap_or_default())
}

/// The pattern figures of `design` with `material` at the design's own girdle width.
///
/// # Errors
///
/// As [`measure_pattern`].
pub fn measure_pattern_of(
    design: &Design,
    solved: Option<&[SolvedTier]>,
    material: &StoneMaterial,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<PatternFigures, NoPattern> {
    measure_pattern(design, solved, &at_own_width(design, material), cancelled)
}

/// The pattern figures of `trial` and, when it gave figures, of `baseline`.
///
/// The trial is traced first, then the Baseline. Every design is traced with the material at
/// its own girdle width.
///
/// # Errors
///
/// Why the trial gives no figures, or [`NoPattern::Cancelled`] when the trace was cancelled
/// before the figures are complete.
pub fn measured_pattern(
    trial: (&Design, Option<&[SolvedTier]>),
    baseline: BaselinePattern<'_>,
    material: &StoneMaterial,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<MeasuredPattern, NoPattern> {
    let trial = measure_pattern_of(trial.0, trial.1, material, cancelled)?;
    let baseline = match baseline {
        BaselinePattern::Known(figures) => figures.copied(),
        BaselinePattern::Trace(design, solved) => {
            measure_pattern_of(design, solved, material, cancelled).ok()
        }
    };
    finished(trial, baseline, cancelled())
}

/// The measurement of the figures traced; a cancel that came during the Baseline's trace gives
/// no half measurement.
pub(super) const fn finished(
    trial: PatternFigures,
    baseline: Option<PatternFigures>,
    cancelled: bool,
) -> Result<MeasuredPattern, NoPattern> {
    if cancelled {
        return Err(NoPattern::Cancelled);
    }
    Ok(MeasuredPattern { trial, baseline })
}
