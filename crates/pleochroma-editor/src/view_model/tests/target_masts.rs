//! Every tier-table entry point must distinguish an unresolved target from a real zero.

use crate::{
    cut_sheet::SheetMaterials,
    solve_policy::{
        design_to_gpu_planes_from_solved, solve_cancellably, tests::over_the_plane_cap,
    },
    view_model::{
        CuttingRow, TierRow, TierRowKind, girdle_reading::GirdleReading, rows::*, solid_status::*,
        yield_report::*,
    },
};
use pleochroma::geometry::{
    GpuFacetPlane,
    meet_solver::{MeetConstraint, SolveStrategy, SolvedTier},
};
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, ManufacturabilityWarning, PreformSpec, TierTarget,
};
use std::{collections::BTreeSet, sync::atomic::AtomicBool};

const CAP_REASON: &str = "The solver cannot resolve this target above the plane limit. Reduce symmetry or split the design.";

fn target_design() -> Design {
    let mut design = Design::fresh(PreformSpec::block(2.0, 2.0, 2.0), 96, 4, 1.6);
    let tier = |name: &str, angle_deg, indices, mast| ConstraintTier {
        name: name.to_string(),
        angle_deg,
        indices,
        constraint: MeetConstraint::ScaleReference(mast),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    design.tiers.extend([
        tier("Table", 0.0, vec![0.0], 0.0),
        tier("Girdle", 90.0, vec![0.0, 24.0, 48.0, 72.0], 1.0),
    ]);
    design.ensure_tier_ids();
    design.girdle_diameter_mm = Some(8.0);
    design
        .tier_targets
        .insert(design.tier_ids[0], TierTarget::DepthMm(2.0));
    design
}

fn assert_unavailable(row: &TierRow, reason: &str) {
    assert_eq!(row.constraint_kind, 3);
    assert_eq!(row.constraint_text, "2");
    assert_eq!(row.mast, "-");
    assert_eq!(row.mast_mm, "");
    assert_eq!(row.mast_full, "");
    assert!(row.strategy_is_uncertain);
    assert_eq!(row.strategy_detail, reason);
}

fn assert_supplied_rows(design: &Design, solved: &[SolvedTier], reason: &str) {
    let held = Ok(solved.to_vec());
    for rows in [
        tier_items_from_result(design, &held, 1.6),
        tier_items_from_solved(design, solved, 1.6),
        tier_items_from_solved_with_warnings(design, solved, 1.6, Some(&[])),
        tier_items_from_solved_with_warnings(design, solved, 1.6, None),
    ] {
        assert_unavailable(&rows[0], reason);
        assert_eq!(rows[0].strategy, "FAILED (untrusted)");
        assert!(rows.iter().all(|row| row.mast_mm.is_empty()));
        assert_eq!(rows[design.tiers.len() - 1].mast, "1.0000");
    }
}

fn cached(design: &Design, solved: &[SolvedTier], dirty: &[usize]) -> Vec<TierRow> {
    let dirty = dirty.iter().copied().collect::<BTreeSet<_>>();
    let last = LastSolve::new(design, solved.to_vec());
    tier_items_stale_with_last_solved(design, 1.6, last.as_ref(), &dirty)
}

#[test]
fn the_plane_limit_hides_a_target_in_direct_and_supplied_rows_regardless_of_detail() {
    let design = over_the_plane_cap();
    let direct = tier_items(&design, 1.6);
    assert_unavailable(&direct[0], CAP_REASON);
    assert_eq!(direct[2].mast, "1.0000");
    let mut solved = solve_cancellably(&design, &AtomicBool::new(false)).unwrap();
    assert_supplied_rows(&design, &solved, CAP_REASON);
    for detail in ["", "übersetzter Text"] {
        for tier in &mut solved {
            tier.strategy = SolveStrategy::ScaleReference;
            tier.detail = detail.to_string();
        }
        solved[0].mast = 0.0;
        assert_supplied_rows(&design, &solved, CAP_REASON);
        assert_eq!(
            design_to_gpu_planes_from_solved(&design, &solved),
            [] as [GpuFacetPlane; 0]
        );
    }
    assert_eq!(design_to_gpu_planes(&design), [] as [GpuFacetPlane; 0]);
    assert_eq!(design_to_gpu_geometry(&design).0, [] as [GpuFacetPlane; 0]);
    assert_eq!(preform_mm_texts(&design), (String::new(), String::new()));
    assert_eq!(proportions_texts(&design).3, "-");
    assert_eq!(yield_report_texts(&design, SheetMaterials::default()).0, "");
}

#[test]
fn a_clean_cached_target_never_exposes_a_failed_zero_or_an_over_limit_placeholder() {
    let over = over_the_plane_cap();
    let mut raw = over.solve().unwrap();
    raw[0].strategy = SolveStrategy::ScaleReference;
    raw[0].mast = 0.0;
    raw[0].detail.clear();
    let rows = cached(&over, &raw, &[]);
    assert_unavailable(&rows[0], CAP_REASON);
    assert_eq!(rows[0].strategy, "stale (FAILED (untrusted))");
    assert_eq!(rows[2].mast, "1.0000");

    let design = target_design();
    let mut solved = design.solve().unwrap();
    solved[0].strategy = SolveStrategy::Failed;
    solved[0].mast = 0.0;
    solved[0].detail = "Ziel nicht erreicht.".to_string();
    let rows = cached(&design, &solved, &[]);
    assert_unavailable(&rows[0], "Ziel nicht erreicht.");
    assert_eq!(rows[1].mast, "1.0000");
    assert_eq!(rows[1].mast_mm, "");
    let dirty = cached(&design, &solved, &[0]);
    assert_unavailable(&dirty[0], "");
    assert_eq!(dirty[0].strategy, "not solved");
}

#[test]
fn a_failed_zero_below_the_limit_keeps_its_reason_but_no_mast_or_scale() {
    let design = target_design();
    let mut solved = design.solve().unwrap();
    solved[0].strategy = SolveStrategy::Failed;
    solved[0].mast = 0.0;
    solved[0].detail = "Ziel nicht erreicht.".to_string();
    assert_supplied_rows(&design, &solved, "Ziel nicht erreicht.");
    solved[0].detail.clear();
    assert_supplied_rows(
        &design,
        &solved,
        "The solver could not resolve this target. Check the target.",
    );
}

#[test]
fn the_effective_target_hides_raw_meet_partners_and_owns_the_solve_cost() {
    let mut design = target_design();
    design
        .apply_edit(Edit::SetConstraint {
            index: 0,
            constraint: MeetConstraint::MeetNamed(vec!["Girdle".to_string()]),
        })
        .expect("the table can meet the girdle");
    let rows = tier_items_stale(&design, 1.6);
    assert_eq!(rows[0].constraint_kind, 3);
    assert_eq!(rows[0].meet_partners_text, "");
    let cost = crate::solve_policy::SolveCostEstimate::of(&design);
    assert_eq!(cost.meet_derived_tiers, 0);
    assert!(cost.has_tier_targets);
    design.tier_targets.clear();
    let rows = tier_items_stale(&design, 1.6);
    assert_ne!(rows[0].meet_partners_text, "");
    assert_eq!(
        crate::solve_policy::SolveCostEstimate::of(&design).meet_derived_tiers,
        1
    );
}

#[test]
fn a_target_error_keeps_the_solver_remedy_across_synchronous_and_background_rows() {
    let mut design = target_design();
    design.girdle_diameter_mm = None;
    let result = solve_cancellably(&design, &AtomicBool::new(false));
    let reason = result.as_ref().unwrap_err().to_string();
    assert!(reason.contains("girdle width"));
    for rows in [
        tier_items(&design, 1.6),
        tier_items_from_result(&design, &result, 1.6),
    ] {
        assert_unavailable(&rows[0], &reason);
    }
}

#[test]
fn a_resolved_target_and_an_ordinary_zero_keep_their_readings() {
    let mut design = target_design();
    let solved = solve_cancellably(&design, &AtomicBool::new(false)).unwrap();
    for rows in [
        tier_items(&design, 1.6),
        tier_items_from_solved(&design, &solved, 1.6),
        cached(&design, &solved, &[]),
    ] {
        assert_eq!(rows[0].constraint_kind, 3);
        assert_eq!(rows[0].mast_mm, "2.000 mm");
        // Two model units across the square girdle correspond to 8 mm.
        assert_eq!(rows[0].mast, "0.5000");
        assert!(rows[0].mast_full.parse::<f64>().unwrap() > 0.0);
        assert_eq!(rows[1].mast_mm, "4.000 mm");
    }
    design.tier_targets.clear();
    let solved = design.solve().unwrap();
    for rows in [tier_items(&design, 1.6), cached(&design, &solved, &[])] {
        assert_eq!(rows[0].constraint_kind, 2);
        assert_eq!(rows[0].mast, "0.0000");
        assert_eq!(rows[0].mast_full, "0");
    }
}

#[test]
fn a_failed_strategy_blocks_every_measurement_even_with_the_original_mast() {
    let design = target_design();
    let mut solved = design.solve().unwrap();
    let proportions = design.stone_proportions(&solved).unwrap();
    assert!(!status_text_and_is_problem_from_solved(&design, &solved).1);
    assert_ne!(preform_mm_texts_from_solved(&design, &solved).0, "");
    assert_ne!(
        cutting_instructions_rows(&design, &solved),
        [] as [CuttingRow; 0]
    );
    solved[0].strategy = SolveStrategy::Failed;
    solved[0].detail = "This target could not be resolved.".to_string();
    assert_supplied_rows(&design, &solved, "This target could not be resolved.");
    assert!(
        cached(&design, &solved, &[])
            .iter()
            .all(|row| row.mast_mm.is_empty())
    );
    assert_eq!(
        status_text_and_is_problem_from_solved(&design, &solved),
        ("This target could not be resolved.".to_string(), true)
    );
    assert_eq!(
        design_to_gpu_planes_from_solved(&design, &solved),
        [] as [GpuFacetPlane; 0]
    );
    assert_eq!(
        cutting_instructions_rows(&design, &solved),
        [] as [CuttingRow; 0]
    );
    let blank = String::new;
    let dash = || "-".to_string();
    assert_eq!(
        preform_mm_texts_from_solved(&design, &solved),
        (blank(), blank())
    );
    assert_eq!(
        yield_report_texts_from_solved(&design, &solved, SheetMaterials::default()),
        (blank(), blank(), blank(), blank())
    );
    assert_eq!(
        proportions_texts_from_solved(&design, &solved),
        (dash(), dash(), dash(), dash(), dash())
    );
    assert_eq!(
        girdle_and_ratio_texts_from_solved(&design, &solved),
        (dash(), dash(), dash(), dash())
    );
    assert_eq!(GirdleReading::of(&design, &solved, &proportions), None);
    let verdicts = proportion_verdicts(&design, &solved, &proportions, 1.6);
    assert_eq!(verdicts.table_pct.level, -1);
    assert_eq!(verdicts.crown_angle.level, -1);
    assert_eq!(verdicts.pavilion_angle.level, -1);
    assert_eq!(verdicts.total_depth_pct.level, -1);
    assert_eq!(verdicts.girdle_pct.level, -1);
}

#[test]
fn a_short_or_failed_list_cannot_supply_mesh_warnings_or_displace_tool_rows() {
    let design = Design::concave_fixture();
    let mut solved = design.solve().unwrap();
    let fake = [ManufacturabilityWarning::ToolEnclosed {
        tier: 0,
        placement: 0,
    }];
    let unsolved = tier_items_stale(&design, 1.6);
    let short = &solved[..solved.len() - 1];
    assert_eq!(tier_items_from_solved(&design, short, 1.6), unsolved);
    assert_eq!(
        tier_items_from_solved_with_warnings(&design, short, 1.6, Some(&fake)),
        unsolved
    );
    solved[0].strategy = SolveStrategy::Failed;
    let rows = tier_items_from_solved_with_warnings(&design, &solved, 1.6, Some(&fake));
    let tool = design.tiers.len();
    assert_eq!(rows[tool].kind, TierRowKind::Concave);
    assert_eq!(&rows[tool..], &unsolved[tool..]);
    assert_eq!(
        manufacturability_warnings_counted_with(&design, &solved, Some(&fake)),
        manufacturability_warnings_counted(&design, None)
    );
    assert_eq!(
        manufacturability_warnings_tagged(&design, Some(&solved)),
        manufacturability_warnings_tagged(&design, None)
    );
}
