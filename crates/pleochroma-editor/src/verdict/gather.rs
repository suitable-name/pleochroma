//! Reading the verdict's inputs off a design and the solve that goes with it.
//!
//! [`gather`] does no solve of its own: the caller hands in the mast list it already has
//! (or `None` when the design did not solve). It builds a stone walk for the meet facts.
//! Callers that also need the Meet Point rows can give [`gather_with`] the same walk.

use super::{
    ProportionFact, SolveFacts, TierWindowing, VerdictInputs,
    fix::{has_table, live_planes, steep_target_deg, vanished_positions_in},
    meets::{girdle_fact, meet_facts},
};
use crate::{
    solve_policy::{SolvedWalk, mast_failure, usable_geometry},
    view_model::{
        girdle_reading::GirdleReading, row_format::representative_crown_and_pavilion_angles_deg,
        yield_report::proportion_verdicts_with_girdle,
    },
};
use pleochroma::{
    geometry::{
        meet_solver::{Block, MeetConstraint, MeetTierInput, SolvedTier, classify_blocks},
        stone_metrics::{SolidMesh, SolidStatus, StoneProportions, build_solid_mesh_and_measure},
    },
    render_setup::anchor_width_of,
};
use pleochroma_cut_core::{
    DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, Design, ManufacturabilityWarning, Risk,
    critical_angle_deg, crown_window_margin_deg, crown_windowing_risk,
    design::tier_plane_ranges_aligned, is_horizontal_angle,
    manufacturability::check_manufacturability_available, mm_per_unit,
    optics_hints::MAX_RETARGET_ANGLE_DEG, tier_margin_deg, windowing_risk,
};

/// Said when the design does not solve and the caller has no better sentence.
const GENERIC_FAILURE: &str = "the facets could not be solved.";

/// Said when the mast list does not belong to the design (it changed under the caller).
const OUT_OF_DATE: &str = "the design changed while it was being checked.";

/// The verdict's inputs for `design`.
///
/// `solved` is the mast list of `design`'s solve, or `None` when it did not solve (then
/// `failure` is the solver's sentence, if the caller has one). `n_d` is the design's
/// effective refractive index (`Design::effective_refractive_index_with`; the value the tier
/// table's margins use). The optical figures
/// are left out ([`VerdictInputs::optics`] is `None`); a caller measures them separately and
/// adds them with [`VerdictInputs::with_optics`].
#[must_use]
pub fn gather(
    design: &Design,
    solved: Option<&[SolvedTier]>,
    n_d: f64,
    failure: Option<&str>,
) -> VerdictInputs {
    let walk = solved.and_then(|list| SolvedWalk::new(design, list));
    gather_with(design, solved, n_d, failure, walk.as_ref())
}

/// Validate the solve before any mesh or measurement. A caller's specific
/// error takes precedence over a failed tier's detail.
fn checked_solve<'a>(
    design: &Design,
    solved: Option<&'a [SolvedTier]>,
    failure: Option<&'a str>,
) -> (Option<&'a [SolvedTier]>, Option<&'a str>) {
    let Some(list) = solved else {
        return (None, failure);
    };
    if list.len() != design.tiers.len() {
        return (None, Some(OUT_OF_DATE));
    }
    if usable_geometry(design, list) {
        return (Some(list), failure);
    }
    let reason = failure.or_else(|| {
        let over_cap = design.exceeds_plane_cap();
        list.iter()
            .enumerate()
            .find_map(|(index, tier)| mast_failure(design, index, tier, over_cap))
    });
    (None, reason)
}

/// Which block each tier of `design` belongs to: crown, pavilion or girdle.
///
/// [`classify_blocks`] reads nothing but each tier's angle, so the inputs carry the angles and
/// nothing else; [`Design::meet_tier_inputs`] would resolve every tier's indices, names and
/// picked corner only to be dropped again.
pub(super) fn blocks_of(design: &Design) -> Vec<Block> {
    let angles: Vec<MeetTierInput> = design
        .tiers
        .iter()
        .map(|tier| MeetTierInput {
            angle_deg: tier.angle_deg,
            indices: Vec::new(),
            constraint: MeetConstraint::MeetExisting,
            names: Vec::new(),
            pick: None,
        })
        .collect();
    classify_blocks(&angles)
}

/// [`gather`] with the walk over the design's stone given by the caller.
///
/// A refresh can use [`SolvedWalk::new`] once for the verdict and the Meet Point rows.
/// An absent walk or one built with different inputs supplies no meet facts.
#[must_use]
pub fn gather_with(
    design: &Design,
    solved: Option<&[SolvedTier]>,
    n_d: f64,
    failure: Option<&str>,
    walk: Option<&SolvedWalk<'_>>,
) -> VerdictInputs {
    if design.tiers.is_empty() {
        return VerdictInputs::default();
    }
    let (solved, failure) = checked_solve(design, solved, failure);
    let blocks = blocks_of(design);
    let mut inputs = VerdictInputs {
        warnings: check_manufacturability_available(
            design,
            solved,
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        ),
        windowing: windowing_of(design, &blocks, n_d),
        missing_table: missing_table(design, &blocks),
        tier_names: crate::retarget::plan::tier_display_names(design),
        ..VerdictInputs::default()
    };
    if let Some(reason) = inputs
        .warnings
        .iter()
        .find_map(ManufacturabilityWarning::incomplete_geometry_reason)
    {
        inputs.solve = SolveFacts::Incomplete(reason);
        return inputs;
    }
    let Some(solved) = solved else {
        inputs.solve = SolveFacts::DoesNotSolve(failure.unwrap_or(GENERIC_FAILURE).to_string());
        return inputs;
    };

    let Some(masts) = pleochroma_cut_core::AlignedMasts::new(design, solved) else {
        inputs.solve = SolveFacts::DoesNotSolve(OUT_OF_DATE.to_string());
        return inputs;
    };
    let planes = design.planes_from_aligned(&masts);
    let (status, metrics) = build_solid_mesh_and_measure(&planes);
    let mesh = match checked_mesh(status) {
        Ok(mesh) => mesh,
        Err(fact) => {
            inputs.solve = fact;
            return inputs;
        }
    };
    inputs.solve = SolveFacts::Closed;

    let ranges = tier_plane_ranges_aligned(design, &masts);
    let live = live_planes(&mesh);
    for warning in &inputs.warnings {
        if let ManufacturabilityWarning::VanishingFacet {
            tier_index,
            vanished,
            total,
            ..
        } = warning
            && vanished < total
            && vanished_positions_in(design, &ranges, &live, *tier_index).is_some()
        {
            inputs.partial_vanish_fixable.insert(*tier_index);
        }
    }

    // Millimetres as the yield report has them: the stated girdle width over the caliper width.
    inputs.mm_per_unit = design
        .girdle_diameter_mm
        .zip(metrics.as_ref().and_then(anchor_width_of))
        .and_then(|(girdle_mm, width)| mm_per_unit(girdle_mm, width));
    // The cutting checks the finished stone does not show: a tier with no point to cut to when
    // it is cut, and a girdle that tiers cut into.
    let meets = walk
        .and_then(|walk| walk.for_solve(design, solved))
        .map(|walk| meet_facts(design, &walk.cut_meets(), Some(walk), &inputs.tier_names));
    inputs.meets = meets;
    let girdle_level = design.girdle_level(solved);
    inputs.girdle_level = girdle_level
        .as_ref()
        .and_then(|level| girdle_fact(design, level));
    if let Some(metrics) = metrics {
        let proportions = StoneProportions::from_solid(&metrics, &mesh, &planes);
        // The girdle is judged at its line, like every girdle figure a person reads.
        let girdle = GirdleReading::from_level(girdle_level.as_ref(), &proportions);
        let verdicts = proportion_verdicts_with_girdle(design, &proportions, girdle, n_d);
        inputs.proportions = [
            ("The table width", verdicts.table_pct),
            ("The crown angle", verdicts.crown_angle),
            ("The pavilion angle", verdicts.pavilion_angle),
            ("The total depth", verdicts.total_depth_pct),
            ("The girdle thickness", verdicts.girdle_pct),
        ]
        .into_iter()
        .map(|(label, verdict)| ProportionFact {
            label,
            level: verdict.level,
            reason: verdict.reason,
        })
        .collect();
    }
    inputs
}

fn checked_mesh(status: SolidStatus) -> Result<SolidMesh, SolveFacts> {
    match status {
        SolidStatus::Closed(mesh) => Ok(mesh),
        SolidStatus::Incomplete { reason } => Err(SolveFacts::Incomplete(reason)),
        SolidStatus::Unbounded { escaping } => {
            Err(SolveFacts::NotClosed(escaping_text(escaping.len())))
        }
        SolidStatus::Degenerate { .. } => Err(SolveFacts::NotClosed(
            "the facets enclose no usable volume.".to_string(),
        )),
    }
}

/// How the reason words the facets that run off: one facet reads singular.
pub(super) fn escaping_text(count: usize) -> String {
    if count == 1 {
        "1 of the facets runs off without closing the stone.".to_string()
    } else {
        format!("{count} of the facets run off without closing the stone.")
    }
}

/// The tiers that let light out, for a material of index `n_d`.
///
/// A pavilion tier counts when its angle is below the critical angle (the tier table's
/// "Windows" badge); a crown tier when the crown-aware estimate against the design's main
/// pavilion angle says it does. Flat facets (the table, the culet) and girdle facets are not
/// judged.
fn windowing_of(design: &Design, blocks: &[Block], n_d: f64) -> Vec<TierWindowing> {
    if !(n_d.is_finite() && n_d > 1.0) {
        return Vec::new();
    }
    let critical = critical_angle_deg(n_d);
    let (_, pavilion_partner) = representative_crown_and_pavilion_angles_deg(design);
    let steepest_fixable = steep_target_deg(n_d) <= MAX_RETARGET_ANGLE_DEG;
    let mut found = Vec::new();
    for (index, (tier, block)) in design.tiers.iter().zip(blocks).enumerate() {
        if is_horizontal_angle(tier.angle_deg) {
            continue;
        }
        match block {
            Block::Pavilion if windowing_risk(tier.angle_deg, n_d) == Risk::Windows => {
                found.push(TierWindowing {
                    tier: index,
                    name: tier.name.clone(),
                    angle_deg: tier.angle_deg.abs(),
                    critical_deg: critical,
                    margin_deg: tier_margin_deg(tier.angle_deg, n_d),
                    crown_estimate: false,
                    fixable: steepest_fixable && !design.is_tier_driven(index),
                });
            }
            Block::Crown => {
                let Some(partner) = pavilion_partner else {
                    continue;
                };
                if crown_windowing_risk(partner, tier.angle_deg, n_d) == Risk::Windows {
                    found.push(TierWindowing {
                        tier: index,
                        name: tier.name.clone(),
                        angle_deg: tier.angle_deg.abs(),
                        critical_deg: critical,
                        margin_deg: crown_window_margin_deg(partner, tier.angle_deg, n_d),
                        crown_estimate: true,
                        fixable: false,
                    });
                }
            }
            Block::Pavilion | Block::Girdle => {}
        }
    }
    found
}

/// Whether the design has a crown (a sloping crown-block tier) but no table.
fn missing_table(design: &Design, blocks: &[Block]) -> bool {
    let has_crown = design
        .tiers
        .iter()
        .zip(blocks)
        .any(|(tier, block)| *block == Block::Crown && !is_horizontal_angle(tier.angle_deg));
    has_crown && !has_table(design)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::verdict::{Level, ReasonKind, evaluate};
    use pleochroma::geometry::stone_metrics::SolidIncompleteReason;

    #[test]
    fn incomplete_geometry_yields_its_own_problem_reason() {
        let why = SolidIncompleteReason::ResourceLimit;
        let solve =
            checked_mesh(SolidStatus::Incomplete { reason: why }).expect_err("no usable mesh");
        assert_eq!(solve, SolveFacts::Incomplete(why));

        let verdict = evaluate(&VerdictInputs {
            solve,
            warnings: vec![ManufacturabilityWarning::GeometryIncomplete { reason: why }],
            ..VerdictInputs::default()
        });
        assert_eq!(verdict.level, Level::Problem);
        assert_eq!(verdict.reasons.len(), 1);
        assert_eq!(verdict.reasons[0].kind, ReasonKind::IncompleteSolid);
        assert!(
            verdict.headline.contains(&why.to_string()),
            "{}",
            verdict.headline
        );
    }

    /// The angle-only inputs give the same blocks as the full meet inputs of the same design.
    #[test]
    fn blocks_from_the_angles_match_the_full_classification() {
        let design = Design::new(
            pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 4.0),
            pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
            pleochroma_cut_core::ConstraintTier::standard_round_brilliant(),
        );
        assert_eq!(
            blocks_of(&design),
            classify_blocks(&design.meet_tier_inputs())
        );
    }
}
