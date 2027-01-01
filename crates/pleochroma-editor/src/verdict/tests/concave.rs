//! The concave-tool guard of the fixes: a candidate that gives a concave tool a new finding
//! is refused, and the guard is silent for a design without concave tiers.

use super::{brilliant, fixes::position_of};
use crate::{
    retarget::{anchors::anchored_candidate_for, validity::analyze},
    verdict::{FixAction, fix_guard::new_tool_findings, plan_fix, steep_target_deg},
};
use pleochroma::geometry::meet_solver::Block;
use pleochroma_cut_core::{
    DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, Design, ManufacturabilityWarning,
    check_manufacturability, is_horizontal_angle, optics_hints::MAX_RETARGET_ANGLE_DEG,
};

/// The tool findings of `design` solved as `solved`, straight from the checker.
fn tool_findings(
    design: &Design,
    solved: &[pleochroma::geometry::meet_solver::SolvedTier],
) -> Vec<ManufacturabilityWarning> {
    check_manufacturability(design, solved, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2)
        .into_iter()
        .filter(|warning| {
            warning.concave_tier().is_some()
                || matches!(
                    warning,
                    ManufacturabilityWarning::ToolsOverlap { .. }
                        | ManufacturabilityWarning::ConcaveSliver { .. }
                )
        })
        .collect()
}

#[test]
fn a_candidate_with_a_new_tool_finding_is_caught() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture solves");
    // A design is not its own new candidate.
    assert!(
        new_tool_findings(&design, &solved, &design, &solved).is_empty(),
        "the fixture compared with itself has no new tool finding"
    );

    // The dimples are moved three stone widths off their facets, clear of the stone: a tool
    // finding the fixture does not have.
    let mut candidate = design.clone();
    candidate.concave_tiers[1].displacement = [3.0, 0.0, 0.0];
    let candidate_solved = candidate.solve().expect("the design still solves");
    let before = tool_findings(&design, &solved);
    let after = tool_findings(&candidate, &candidate_solved);
    assert!(
        after
            .iter()
            .any(|warning| matches!(warning, ManufacturabilityWarning::ToolMissesStone { .. })),
        "precondition: the moved dimples miss the stone: {after:?}"
    );
    assert!(
        !before
            .iter()
            .any(|warning| matches!(warning, ManufacturabilityWarning::ToolMissesStone { .. })),
        "precondition: every tool of the fixture cuts: {before:?}"
    );
    let caught = new_tool_findings(&design, &solved, &candidate, &candidate_solved);
    let missed = after
        .iter()
        .filter(|warning| matches!(warning, ManufacturabilityWarning::ToolMissesStone { .. }))
        .count();
    assert_eq!(missed, 4, "the four dimple placements miss the stone");
    assert_eq!(
        caught
            .iter()
            .filter(|warning| matches!(warning, ManufacturabilityWarning::ToolMissesStone { .. }))
            .count(),
        missed,
        "every missed placement is caught: {caught:?}"
    );
}

#[test]
fn the_tool_guard_is_silent_for_a_design_without_concave_tiers() {
    let design = brilliant();
    let solved = design.solve().expect("the brilliant solves");
    let original = analyze(&design, true).expect("the brilliant closes");
    let main = position_of(&design, "Pavilion Main");
    let target = steep_target_deg(1.5);
    let (steeper, _) = anchored_candidate_for(&design, &[(main, -target)], &original)
        .expect("the pavilion main re-anchors");
    let steeper_solved = steeper.solve().expect("the steepened design solves");
    assert!(
        new_tool_findings(&design, &solved, &steeper, &steeper_solved).is_empty(),
        "a design without concave tiers never reports a tool finding"
    );
}

/// The concave fixture with the groove tool moved by `displacement`.
fn groove_fixture(displacement: [f64; 3]) -> Design {
    let mut design = Design::concave_fixture();
    design.concave_tiers[0].displacement = displacement;
    design
}

/// A pavilion steepening of `design` at one of the refractive indices `n_values` whose
/// candidate gives a concave tool a new finding, as `(tier, n_d)`; the search is deterministic.
fn first_new_tool_fix(design: &Design, n_values: &[f64]) -> Option<(usize, f64)> {
    let original = analyze(design, true).ok()?;
    let blocks = pleochroma::geometry::meet_solver::classify_blocks(&design.meet_tier_inputs());
    for tier in 0..design.tiers.len() {
        let angle = design.tiers[tier].angle_deg;
        if blocks.get(tier) != Some(&Block::Pavilion) || is_horizontal_angle(angle) || angle >= 0.0
        {
            continue;
        }
        for &n_d in n_values {
            let target = steep_target_deg(n_d);
            if target > MAX_RETARGET_ANGLE_DEG || angle.abs() >= target {
                continue;
            }
            let new_angle = target.copysign(angle);
            let Ok((candidate, _)) =
                anchored_candidate_for(design, &[(tier, new_angle)], &original)
            else {
                continue;
            };
            let analysis = analyze(&candidate, false);
            let Ok(after) = &analysis else {
                continue;
            };
            if !new_tool_findings(design, &original.solved, &candidate, &after.solved).is_empty() {
                return Some((tier, n_d));
            }
        }
    }
    None
}

#[test]
fn a_fix_that_makes_a_tool_miss_is_refused() {
    let all_indices = [
        1.54_f64, 1.5, 1.45, 1.4, 1.35, 1.3, 1.25, 1.2, 1.15, 1.1, 1.05, 1.03, 1.02,
    ];
    let few_indices = [1.54_f64, 1.45, 1.3, 1.15, 1.03];
    let variants: [(Design, &[f64]); 5] = [
        (Design::concave_fixture(), &all_indices),
        (groove_fixture([0.0, 0.15, 0.12]), &few_indices),
        (groove_fixture([0.0, 0.0, 0.03]), &few_indices),
        (groove_fixture([0.0, 0.3, 0.03]), &few_indices),
        (groove_fixture([0.15, 0.15, 0.03]), &few_indices),
    ];
    let mut found = None;
    for (design, n_values) in variants {
        if let Some((tier, n_d)) = first_new_tool_fix(&design, n_values) {
            found = Some((design, tier, n_d));
            break;
        }
    }
    let Some((design, tier, n_d)) = found else {
        panic!("some steepening changes how a concave tool sits on the stone");
    };
    // The precondition holds: this steepening gives a concave tool a new finding.
    let refusal = plan_fix(&design, &FixAction::SteepenPavilion { tier }, n_d)
        .expect_err("the candidate changes how a concave tool sits on the stone");
    assert!(refusal.contains("concave tool"), "{refusal}");
    assert!(refusal.ends_with("Change it by hand."), "{refusal}");
}
