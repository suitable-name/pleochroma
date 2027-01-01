//! A matching row count alone cannot authorize an export or a measurement.

use super::{
    SheetDetails, SheetError, SheetLayout, SheetMaterials, SizeData, StoneSummary,
    cutting_sheet_document, cutting_sheet_html, cutting_sheet_pdf, cutting_sheet_text_with,
    diagram_export_png, render_cut_diagram, render_cut_views, render_vector_cut_views,
    tests::round_brilliant_design,
};
use crate::solve_policy::tests::over_the_plane_cap;
use pleochroma::geometry::meet_solver::{SolveStrategy, SolvedTier};
use pleochroma_cut_core::{Design, SolveMismatch};

fn assert_no_export(design: &Design, solved: &[SolvedTier], error: &SheetError) {
    let details = SheetDetails::default();
    assert_eq!(
        SheetLayout::build(design, solved, SheetMaterials::default(), &details)
            .err()
            .as_ref(),
        Some(error)
    );
    assert_eq!(
        cutting_sheet_text_with(design, solved, SheetMaterials::default(), &details)
            .as_ref()
            .err(),
        Some(error)
    );
    assert_eq!(
        cutting_sheet_document(design, solved, SheetMaterials::default())
            .as_ref()
            .err(),
        Some(error)
    );
    assert_eq!(
        cutting_sheet_html(design, solved, None, SheetMaterials::default())
            .as_ref()
            .err(),
        Some(error)
    );
    assert_eq!(
        cutting_sheet_pdf(design, solved, SheetMaterials::default())
            .as_ref()
            .err(),
        Some(error)
    );
    assert_eq!(diagram_export_png(design, solved), Err(error.to_string()));
    assert_eq!(
        render_vector_cut_views(design, solved, 160, 120, 1.0)
            .as_ref()
            .err(),
        Some(error)
    );
    assert!(render_cut_diagram(design, solved, 160, 120, 160.0).is_none());
    assert!(render_cut_views(design, solved, 160, 120, 160.0).is_none());
    assert_eq!(SizeData::measure(design, solved), SizeData::default());
}

#[test]
fn a_failed_mast_blocks_exports_and_sizes_even_when_its_number_is_correct() {
    let mut design = round_brilliant_design();
    design.girdle_diameter_mm = Some(8.0);
    let mut solved = design.solve().unwrap();
    let layout = SheetLayout::build(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .unwrap();
    assert!(layout.mm_per_unit.is_some());
    assert!(layout.summary.outline_mm.is_some());
    assert!(layout.sizes.volume_to_width_cubed.is_some());

    solved[0].strategy = SolveStrategy::Failed;
    assert_no_export(&design, &solved, &SheetError::Unresolved);
    assert_eq!(
        SheetError::Unresolved.to_string(),
        "Some tier depths are unavailable. Check the design and solve it before exporting."
    );
    let summary = StoneSummary::build(&design, &solved, &layout.sizes, None, None, 1.6, Some(2.0));
    assert_eq!(
        summary.width_mm, None,
        "the failed solve has no measured width"
    );
    assert_eq!(
        summary.girdle_diameter_mm,
        Some(8.0),
        "the stated girdle width is kept"
    );
    assert_eq!(summary.outline_mm, None);
    assert_eq!(summary.table_percent, None);
    assert_eq!(summary.girdle, None);
    assert_eq!(summary.depth_percent, None);
    assert_eq!(summary.crown_percent, None);
    assert_eq!(summary.pavilion_percent, None);
    assert_eq!(summary.carat_weight, None);
}

#[test]
fn exports_reject_nonfinite_masts_and_preserve_the_tier_count_error() {
    let design = round_brilliant_design();
    let mut solved = design.solve().unwrap();
    solved[0].mast = f64::NAN;
    assert_no_export(&design, &solved, &SheetError::Unresolved);
    solved.pop();
    let error = SheetError::Solve(SolveMismatch {
        expected_tiers: design.tiers.len(),
        got_tiers: design.tiers.len() - 1,
    });
    assert_no_export(&design, &solved, &error);
}

#[test]
fn an_over_limit_placeholder_cannot_reach_an_export_even_with_a_success_label() {
    let design = over_the_plane_cap();
    let solved = vec![
        SolvedTier {
            mast: 0.0,
            strategy: SolveStrategy::ScaleReference,
            detail: String::new(),
        };
        design.tiers.len()
    ];
    assert_no_export(&design, &solved, &SheetError::Unresolved);
}
