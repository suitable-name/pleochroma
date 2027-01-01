//! Shared parts of the render-effects lessons (`surface_finish.rs` and `render_effects.rs`).
//!
//! They hold the groups these lessons unlock and the goals that read the design's surface
//! finish, inclusions and play-of-color. The steps the materials lessons share live in
//! `viewing.rs`.
//!
//! What these lessons wait for is in the design, so the goals are [`check`]s on it: every route
//! to the result counts (the tier table's menu, the inspector, the Stone tab, Undo), and no new
//! UI event is needed. A choice that only changes the view (Show Surface Finish, the Faceting
//! Machine in Preferences) leaves no trace in the design, so the lessons keep those as reading
//! steps.

use super::tier_row;
use crate::guide::{GoalContext, Group};
use pleochroma::optics::inclusions::bragg::{DEFAULT_SEED, StructurePattern, StructureSpec};
use pleochroma_cut_core::{Design, StructureEffects, SurfaceGrade, TierSurface};

/// The tier table, the Tier tab of the inspector (its Surface Finish section is an Advanced
/// control, which the Simple interface hides unless a step unlocks the group) and Undo.
pub(super) const SURFACE: &[Group] = &[
    Group::TierForm,
    Group::TierTable,
    Group::Advanced,
    Group::History,
];

// --- Surface finish ---------------------------------------------------------------------

/// The surface finish stored for the tier called `name`, `None` for an ideal tier.
pub(super) fn tier_surface_of<'a>(design: &'a Design, name: &str) -> Option<&'a TierSurface> {
    design.tier_surface(tier_row(design, name)?)
}

/// The grade of the tier called `name`; `None` when it has no finish (the ideal polish).
pub(super) fn grade_of(design: &Design, name: &str) -> Option<SurfaceGrade> {
    tier_surface_of(design, name).map(|surface| surface.finish.grade)
}

/// Crown Main has the Commercial grade.
pub(super) fn crown_commercial(ctx: &GoalContext<'_>) -> bool {
    grade_of(ctx.design, "Crown Main") == Some(SurfaceGrade::Commercial)
}

/// Crown Main has the Prepolish grade.
pub(super) fn crown_prepolish(ctx: &GoalContext<'_>) -> bool {
    grade_of(ctx.design, "Crown Main") == Some(SurfaceGrade::Prepolish)
}

/// Crown Main is a perfect polish again.
pub(super) fn crown_ideal(ctx: &GoalContext<'_>) -> bool {
    grade_of(ctx.design, "Crown Main").is_none_or(|grade| grade == SurfaceGrade::Ideal)
}

/// Pavilion Main has the Prepolish grade.
pub(super) fn pavilion_prepolish(ctx: &GoalContext<'_>) -> bool {
    grade_of(ctx.design, "Pavilion Main") == Some(SurfaceGrade::Prepolish)
}

/// Pavilion Main has a Custom Angle of its own.
pub(super) fn pavilion_angle_fixed(ctx: &GoalContext<'_>) -> bool {
    tier_surface_of(ctx.design, "Pavilion Main")
        .is_some_and(|surface| surface.finish.lap_deg.is_some())
}

// --- Inclusions -------------------------------------------------------------------------

/// The design has an inclusion preset.
pub(super) const fn inclusions_chosen(ctx: &GoalContext<'_>) -> bool {
    ctx.design.render_effects.inclusions.is_some()
}

/// How far a drag must move Silk Turn from 0 degrees before the turn counts: the switch writes
/// 0 degrees, a drag moves it.
const SILK_TURN_SLACK_DEG: f64 = 0.5;

/// The Silk Turn was dragged away from 0 degrees.
pub(super) fn silk_dragged(ctx: &GoalContext<'_>) -> bool {
    ctx.design
        .render_effects
        .inclusions
        .and_then(|inclusions| inclusions.turn_deg)
        .is_some_and(|turn| turn.abs() > SILK_TURN_SLACK_DEG)
}

/// The design has the Cat's-Eye Silk preset.
pub(super) fn cats_eye_chosen(ctx: &GoalContext<'_>) -> bool {
    ctx.design
        .render_effects
        .inclusions
        .is_some_and(|inclusions| inclusions.preset == "Cat's-Eye Silk")
}

// --- Play-of-color ----------------------------------------------------------------------

/// The design's play-of-color choice and the material's own default for it, judged by `moved`.
fn structure_against_default(
    ctx: &GoalContext<'_>,
    moved: fn(&StructureEffects, &StructureEffects) -> bool,
) -> bool {
    let Some(own) = ctx.design.render_effects.structure else {
        return false;
    };
    let Some(name) = ctx.design.material.name.as_deref() else {
        return false;
    };
    StructureSpec::default_for(name)
        .is_some_and(|spec| moved(&own, &StructureEffects::from_spec(&spec)))
}

/// The pattern is Pinfire.
pub(super) fn pattern_pinfire(ctx: &GoalContext<'_>) -> bool {
    ctx.design
        .render_effects
        .structure
        .is_some_and(|structure| structure.pattern == StructurePattern::Pinfire)
}

/// The Color Range differs from the material's own default.
pub(super) fn range_moved(ctx: &GoalContext<'_>) -> bool {
    structure_against_default(ctx, |own, default| {
        (own.color_low_nm - default.color_low_nm).abs() > 0.5
            || (own.color_high_nm - default.color_high_nm).abs() > 0.5
    })
}

/// The Coverage differs from the material's own default.
pub(super) fn coverage_moved(ctx: &GoalContext<'_>) -> bool {
    structure_against_default(ctx, |own, default| {
        (own.coverage - default.coverage).abs() > 0.005
    })
}

/// The patches use a seed other than the default.
pub(super) fn reseeded(ctx: &GoalContext<'_>) -> bool {
    ctx.design
        .render_effects
        .structure
        .is_some_and(|structure| structure.seed != DEFAULT_SEED)
}
