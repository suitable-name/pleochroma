//! Manufacturability findings that a worker computes and the UI thread only displays.
//!
//! [`solved_manufacturability_warnings`], [`tier_items_from_solved_with_warnings`] and
//! [`manufacturability_warnings_tagged_with`] must show what the inline pass shows.

use crate::view_model::{TierRowKind, rows::*};
use pleochroma_cut_core::{Design, ManufacturabilityWarning};

#[test]
fn precomputed_findings_give_the_rows_and_banner_the_inline_pass_gives() {
    for design in [
        Design::concave_fixture(),
        crate::EditorSession::fresh().design,
    ] {
        let solved = design.solve().expect("the design solves");
        let n_d = design.effective_refractive_index();
        let warnings = solved_manufacturability_warnings(&design, &solved);
        assert_eq!(
            tier_items_from_solved_with_warnings(&design, &solved, n_d, Some(&warnings)),
            tier_items_from_solved(&design, &solved, n_d)
        );
        assert_eq!(
            manufacturability_warnings_tagged_with(&design, &solved, Some(&warnings)),
            manufacturability_warnings_tagged(&design, Some(&solved))
        );
    }
}

/// Without a worker pass, a design with no concave tools uses the inline pass.
#[test]
fn without_a_worker_pass_a_planar_design_keeps_the_inline_findings() {
    let mut design = Design::concave_fixture();
    design.concave_tiers.clear();
    design.concave_tier_ids.clear();
    let solved = design.solve().expect("the design solves");
    let n_d = design.effective_refractive_index();
    assert_eq!(
        tier_items_from_solved_with_warnings(&design, &solved, n_d, None),
        tier_items_from_solved(&design, &solved, n_d)
    );
    assert_eq!(
        manufacturability_warnings_tagged_with(&design, &solved, None),
        manufacturability_warnings_tagged(&design, Some(&solved))
    );
}

/// Without a worker pass, the rows of a design with concave tools show only the mast-free
/// findings, tagged `(pre-solve)`, and match `manufacturability_warnings_tagged(&design, None)`.
#[test]
fn without_a_worker_pass_only_the_mast_free_findings_show_tagged() {
    let mut design = Design::concave_fixture();
    // A fractional index is a mast-free finding.
    design.tiers[1].indices = vec![0.5, 4.0, 8.0, 12.0];
    let solved = design.solve().expect("the design solves");
    let n_d = design.effective_refractive_index();
    let tagged = manufacturability_warnings_tagged_with(&design, &solved, None);
    assert_eq!(tagged, manufacturability_warnings_tagged(&design, None));
    assert!(
        tagged
            .iter()
            .all(|(_, text)| text.starts_with("(pre-solve) ")),
        "{tagged:?}"
    );
    let rows = tier_items_from_solved_with_warnings(&design, &solved, n_d, None);
    assert_eq!(rows.len(), design.tiers.len() + design.concave_tiers.len());
    assert!(
        rows[1].warning_text.starts_with("(pre-solve) "),
        "{:?}",
        rows[1].warning_text
    );
}

/// A worker's concave finding lands on its own concave row, not on a flat row, and the flat
/// rows keep theirs.
#[test]
fn a_worker_finding_about_a_concave_tool_badges_its_concave_row() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the design solves");
    let n_d = design.effective_refractive_index();
    let findings = [
        ManufacturabilityWarning::ToolEnclosed {
            tier: 1,
            placement: 0,
        },
        ManufacturabilityWarning::ToolsOverlap { a: 0, b: 1 },
    ];
    let rows = tier_items_from_solved_with_warnings(&design, &solved, n_d, Some(&findings));
    let (flat, concave) = rows.split_at(design.tiers.len());
    assert!(
        concave[1].warning_text.contains("inside the stone"),
        "{concave:?}"
    );
    assert_eq!(concave[0].warning_text, "");
    assert!(flat.iter().all(|row| row.warning_text.is_empty()));
    assert!(concave.iter().all(|row| row.kind == TierRowKind::Concave));
    // The overlap names no tier, so it is the banner's, not a row's.
    assert_eq!(
        manufacturability_warnings_tagged_with(&design, &solved, Some(&findings)),
        [] as [(usize, String); 0]
    );
}

/// "(M facets)" counts facets: one vanishing finding that cuts away a tier's whole orbit of 8
/// facets is one warning and 8 facets, and an undersized facet is one of each.
#[test]
fn the_facet_count_counts_real_facets_not_findings() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the design solves");
    let findings = [
        ManufacturabilityWarning::VanishingFacet {
            tier_index: 0,
            tier_id: pleochroma_cut_core::TierId(0),
            tier_name: "P1".to_string(),
            vanished: 8,
            total: 8,
        },
        ManufacturabilityWarning::UndersizedFacet {
            tier_index: 1,
            tier_id: pleochroma_cut_core::TierId(1),
            tier_name: "P2".to_string(),
            facet_plane_index: 3,
            area: 0.001,
            threshold: 0.01,
            width_axis: 1.0,
        },
    ];
    let (_, counts) = manufacturability_warnings_counted_with(&design, &solved, Some(&findings));
    assert_eq!(
        counts,
        WarningCounts {
            findings: 2,
            problem_facets: 9
        }
    );
}

/// The strip's count includes the findings about concave tools and the whole design, which the
/// flat rows drop, the Log's list holds every one of them (the concave one on its own table row,
/// the design-wide one on none), and the problem-facet count is the Baseline figure's.
#[test]
fn the_counts_include_concave_and_design_findings_and_match_the_baseline_figure() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the design solves");
    let findings = [
        ManufacturabilityWarning::ToolEnclosed {
            tier: 1,
            placement: 0,
        },
        ManufacturabilityWarning::ToolsOverlap { a: 0, b: 1 },
    ];
    let (tagged, counts) =
        manufacturability_warnings_counted_with(&design, &solved, Some(&findings));
    assert_eq!(tagged.len(), 2, "the list holds every finding: {tagged:?}");
    assert_eq!(
        tagged[0].0,
        design.tiers.len() + 1,
        "the concave tool's row"
    );
    assert_eq!(tagged[1].0, NO_ROW, "the overlap names no tier");
    assert_eq!(
        log_row_index(tagged[0].0),
        1 + i32::try_from(design.tiers.len()).expect("small")
    );
    assert_eq!(log_row_index(NO_ROW), -1);
    assert_eq!(
        tagged.len(),
        manufacturability_warnings_counted_with(&design, &solved, Some(&findings))
            .1
            .findings
    );
    assert_eq!(
        counts,
        WarningCounts {
            findings: 2,
            problem_facets: 0
        }
    );
    for design in [design, crate::EditorSession::fresh().design] {
        let solved = design.solve().expect("the design solves");
        let warnings = solved_manufacturability_warnings(&design, &solved);
        let (tagged, counts) =
            manufacturability_warnings_counted_with(&design, &solved, Some(&warnings));
        assert_eq!(counts.findings, warnings.len());
        // What `sweep::count_warnings` returns for the same findings: real facets.
        let baseline_figure: usize = warnings
            .iter()
            .map(ManufacturabilityWarning::problem_facets)
            .sum();
        assert_eq!(counts.problem_facets, baseline_figure);
        assert_eq!(
            tagged.len(),
            counts.findings,
            "the Log lists what the strip counts"
        );
        let flat_only: Vec<(usize, String)> = tagged
            .into_iter()
            .filter(|(row, _)| *row < design.tiers.len())
            .collect();
        assert_eq!(
            flat_only,
            manufacturability_warnings_tagged(&design, Some(&solved))
        );
    }
}
