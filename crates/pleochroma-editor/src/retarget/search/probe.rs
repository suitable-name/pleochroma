//! Timing one search step.
//!
//! A step of the search is a PROJECTED proposal: the proposal is pulled back onto the original
//! meet network by a damped least-squares loop that solves the design several times, and then the
//! stone is measured. The time the dialog quotes per step is therefore the time of one projection
//! plus one fast optical measurement, not of one bare solve.

use super::{SearchInputs, SearchSettings, bounds::prepared_search};
use crate::retarget::{
    RetargetPlan,
    anchors::fold_relations,
    metrics::{MetricColumn, measure_column_finished},
    validity::analyze,
};
use pleochroma::{geometry::meet_solver::MeetConstraint, optics::materials::GemMaterial};
use pleochroma_cut_core::{Design, optimize::project_preserved_design};

/// The common y stretch the probe's proposal asks for. Small, like the first proposals of the
/// search's axial family, so the projection has the same kind of work to do.
const PROBE_STRETCH: f64 = 1.001;

/// The timing probe measures the original stone and counts its independent angles.
#[derive(Debug, Default)]
pub struct ProbeOutcome {
    /// Measured only for a usable finished stone.
    pub column: Option<MetricColumn>,
    /// An unusable stone has no count. Zero is a known empty search.
    pub free_tiers: Option<usize>,
    /// Whether the original stone solved and closed.
    pub solved: bool,
    /// Whether the proposal reached projection, including a refused projection.
    pub projected: bool,
}

/// `design` stretched by [`PROBE_STRETCH`] along y: every free angle and every pinned depth
/// follows the stretch (the same transform as the search's axial proposals), and the tiers that
/// follow a relation take the angle their relation gives. `None` when the relations cannot be
/// satisfied afterwards.
fn stretched(design: &Design) -> Option<Design> {
    let mut candidate = design.clone();
    for (index, tier) in candidate.tiers.iter_mut().enumerate() {
        let angle = tier.angle_deg.abs().to_radians();
        let norm = angle.sin().hypot(angle.cos() / PROBE_STRETCH);
        if !design.is_tier_driven(index) {
            tier.angle_deg = angle
                .sin()
                .atan2(angle.cos() / PROBE_STRETCH)
                .to_degrees()
                .copysign(tier.angle_deg);
        }
        if let Some(mast) = crate::retarget::anchors::scale_reference_mast(design, index) {
            tier.constraint = MeetConstraint::ScaleReference(mast / norm);
        }
    }
    fold_relations(&mut candidate).ok()?;
    Some(candidate)
}

/// Projects a stretched proposal and measures the original stone once to time the work.
///
/// Supply `gem` already oriented and sized for `design`. The time also includes analysis and
/// capture of the original network, so it errs on the long side.
///
/// The probe and the optimizer use the same search settings. A later run counts again
/// against its own starting stone, which may have changed shape during Shift.
#[must_use]
pub fn probe_evaluation(
    design: &Design,
    gem: &GemMaterial,
    plan: &RetargetPlan,
    settings: &SearchSettings,
) -> ProbeOutcome {
    let Ok(analysis) = analyze(design, true) else {
        return ProbeOutcome::default();
    };
    let Ok(stone) = analysis.prepare_rating(design) else {
        return ProbeOutcome {
            solved: true,
            ..ProbeOutcome::default()
        };
    };
    let inputs = SearchInputs {
        design,
        plan,
        settings,
        current_gem: None,
        checked: None,
    };
    let (options, count) = prepared_search(&inputs, &analysis, design, &analysis);
    let projected = stretched(design).is_some_and(|proposal| {
        let _ = project_preserved_design(design, &proposal, &options, None);
        // Phase 1 counts projections. This analysis captured a fresh baseline.
        analysis
            .preservation
            .as_ref()
            .is_some_and(|baseline| baseline.diagnostics().phase_calls[1] > 0)
    });
    ProbeOutcome {
        column: measure_column_finished(stone.finished(), gem),
        free_tiers: Some(count),
        solved: true,
        projected,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{PAVILION_MAIN, brilliant_session, with_target};

    #[test]
    fn stretching_changes_only_the_real_mast_next_to_a_target() {
        let mut session = brilliant_session();
        with_target(
            &mut session,
            PAVILION_MAIN,
            pleochroma_cut_core::TierTarget::DepthMm(1.0),
        );
        let design = &mut session.design;
        // A nonzero dormant mast makes accidental scaling observable.
        design.tiers[PAVILION_MAIN].constraint = MeetConstraint::ScaleReference(0.7);
        let candidate = stretched(design).expect("no conflicting relations");
        assert_eq!(candidate.tier_targets, design.tier_targets);
        assert_eq!(
            candidate.tiers[PAVILION_MAIN].constraint,
            MeetConstraint::ScaleReference(0.7)
        );
        assert_ne!(candidate.tiers[2].constraint, design.tiers[2].constraint);
    }
}
