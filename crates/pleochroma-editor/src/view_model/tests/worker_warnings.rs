//! Manufacturability findings that a worker computes and the UI thread only displays.
//!
//! [`solved_manufacturability_warnings`], and [`tier_items_from_solved_with_warnings`] and
//! [`manufacturability_warnings_tagged_with`] given that pass, must show what the inline pass
//! shows. Without a pass, a design with concave tools shows only the mast-free findings,
//! tagged `"(tools not checked yet) "`.

use crate::{
    EditorSession,
    view_model::{TierRowKind, rows::*},
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolveStrategy};
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, History, ManufacturabilityWarning, PreformSpec,
};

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

/// Handing one pass to both builders changes no text and no count, also for a vanished facet
/// and for a mast that is no number.
#[test]
fn one_pass_gives_the_rows_and_the_list_of_two() {
    let brilliant = || {
        Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        )
    };
    let mut vanishing = brilliant();
    let star = vanishing
        .tiers
        .iter_mut()
        .find(|tier| tier.name == "Star")
        .expect("the brilliant has a Star tier");
    star.constraint = MeetConstraint::ScaleReference(2.0);
    let solve = |design: Design| {
        let solved = design.solve().expect("the design solves");
        (design, solved)
    };
    let (design, mut not_a_number) = solve(brilliant());
    not_a_number[0].mast = f64::NAN;
    for (design, solved) in [
        solve(brilliant()),
        solve(concave_fixture_with_a_fractional_index()),
        solve(vanishing),
        (design, not_a_number),
    ] {
        let n_d = design.effective_refractive_index();
        let findings = solved_manufacturability_warnings(&design, &solved);
        assert_eq!(
            tier_items_from_solved_with_warnings(&design, &solved, n_d, Some(&findings)),
            tier_items_from_solved(&design, &solved, n_d)
        );
        assert_eq!(
            manufacturability_warnings_counted_with(&design, &solved, Some(&findings)),
            manufacturability_warnings_counted(&design, Some(&solved))
        );
    }
}

/// Without a worker pass, a design with no concave tools uses the inline pass.
#[test]
fn without_a_worker_pass_a_planar_design_keeps_the_inline_findings() {
    let mut session = EditorSession::with_history(Design::concave_fixture(), History::default());
    while !session.design.concave_tiers.is_empty() {
        session
            .apply(Edit::RemoveConcaveTier { index: 0 })
            .expect("a concave tier can be removed");
    }
    let design = session.design;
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

/// The stoppable pass answers like the plain one, gives nothing when it is stopped, and runs
/// the mast-free checks for a solve that cannot be used.
#[test]
fn the_shared_pass_can_be_stopped_too() {
    for design in [
        crate::test_support::brilliant_session().design,
        concave_fixture_with_a_fractional_index(),
    ] {
        let solved = design.solve().expect("the design solves");
        assert_eq!(
            solved_manufacturability_warnings_until(&design, &solved, &|| false),
            Some(solved_manufacturability_warnings(&design, &solved))
        );
        assert_eq!(
            solved_manufacturability_warnings_until(&design, &solved, &|| true),
            None
        );
        let mut failed = solved;
        failed[0].strategy = SolveStrategy::Failed;
        assert_eq!(
            solved_manufacturability_warnings_until(&design, &failed, &|| false),
            Some(
                pleochroma_cut_core::manufacturability::check_manufacturability_available(
                    &design,
                    None,
                    pleochroma_cut_core::manufacturability::DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
                )
            )
        );
    }
}

/// The concave fixture with a fractional index on its second flat tier, set through
/// [`Edit::ModifyTier`], so a mast-free finding exists on a row.
fn concave_fixture_with_a_fractional_index() -> Design {
    let mut session = EditorSession::with_history(Design::concave_fixture(), History::default());
    let mut tier = session.design.tiers[1].clone();
    // A fractional index is a mast-free finding.
    tier.indices = vec![0.5, 4.0, 8.0, 12.0];
    session
        .apply(Edit::ModifyTier { index: 1, tier })
        .expect("the fractional indices apply to a flat tier");
    session.design
}

/// Without a worker pass, a solved design with concave tools shows the same mast-free
/// findings as the unsolved checks, tagged `(tools not checked yet)` instead of `(pre-solve)`.
#[test]
fn without_a_worker_pass_only_the_mast_free_findings_show_tagged() {
    let design = concave_fixture_with_a_fractional_index();
    let solved = design.solve().expect("the design solves");
    let n_d = design.effective_refractive_index();
    let pending = manufacturability_warnings_tagged_with(&design, &solved, None);
    let pre_solve = manufacturability_warnings_tagged(&design, None);
    assert!(!pending.is_empty(), "the fractional index raises a finding");
    assert_eq!(pending.len(), pre_solve.len());
    for ((row, pending_text), (pre_row, pre_text)) in pending.iter().zip(&pre_solve) {
        assert_eq!(row, pre_row);
        assert_eq!(
            pending_text.as_str(),
            format!(
                "(tools not checked yet) {}",
                pre_text
                    .strip_prefix("(pre-solve) ")
                    .expect("pre-solve tag")
            )
        );
    }
    let rows = tier_items_from_solved_with_warnings(&design, &solved, n_d, None);
    assert_eq!(rows.len(), design.tiers.len() + design.concave_tiers.len());
    assert!(
        rows[1].warning_text.starts_with("(tools not checked yet) "),
        "{:?}",
        rows[1].warning_text
    );
}

/// A solved design with concave tools and no worker pass yet says its tools are not checked:
/// every finding text carries `(tools not checked yet)` and none claims `(pre-solve)`.
#[test]
fn a_solved_concave_design_without_a_worker_pass_says_its_tools_are_not_checked() {
    let design = concave_fixture_with_a_fractional_index();
    let solved = design.solve().expect("the design solves");
    let n_d = design.effective_refractive_index();
    let tagged = manufacturability_warnings_tagged_with(&design, &solved, None);
    assert!(!tagged.is_empty(), "the fractional index raises a finding");
    assert!(
        tagged
            .iter()
            .all(|(_, text)| text.starts_with("(tools not checked yet) ")),
        "{tagged:?}"
    );
    assert!(
        tagged.iter().all(|(_, text)| !text.contains("(pre-solve)")),
        "{tagged:?}"
    );
    let rows = tier_items_from_solved_with_warnings(&design, &solved, n_d, None);
    assert_eq!(rows.len(), design.tiers.len() + design.concave_tiers.len());
    for row in rows.iter().take(design.tiers.len()) {
        assert!(
            !row.warning_text.contains("(pre-solve)"),
            "{}",
            row.warning_text
        );
    }
    assert!(
        rows[1].warning_text.starts_with("(tools not checked yet) "),
        "{:?}",
        rows[1].warning_text
    );
}

/// Without a solve the mast-free findings keep the `(pre-solve)` tag on a design with
/// concave tools.
#[test]
fn an_unsolved_design_keeps_the_pre_solve_tag() {
    let design = concave_fixture_with_a_fractional_index();
    let tagged = manufacturability_warnings_tagged(&design, None);
    assert!(!tagged.is_empty(), "the fractional index raises a finding");
    assert!(
        tagged
            .iter()
            .all(|(_, text)| text.starts_with("(pre-solve) ")),
        "{tagged:?}"
    );
    assert!(
        tagged
            .iter()
            .all(|(_, text)| !text.contains("(tools not checked yet)")),
        "{tagged:?}"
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

/// A fresh session over a block preform with two flat tiers: `P1`, whose fractional indices
/// `[0.5, 24.5]` raise the gear-quantization finding, and the flat table `T`.
fn session_with_a_fractional_tier() -> EditorSession {
    let mut session = EditorSession::with_history(
        Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62),
        History::default(),
    );
    let tiers = [
        ("P1", -41.0, vec![0.5, 24.5], 0.5),
        ("T", 0.0, Vec::new(), 0.3),
    ];
    for (index, (name, angle_deg, indices, mast)) in tiers.into_iter().enumerate() {
        session
            .apply(Edit::AddTier {
                index,
                tier: ConstraintTier {
                    angle_deg,
                    name: name.to_string(),
                    indices,
                    constraint: MeetConstraint::ScaleReference(mast),
                    imported_meet: None,
                    original_notes: None,
                    detached: Vec::new(),
                },
            })
            .unwrap();
    }
    session
}

fn fractional_finding_texts(warnings: &[ManufacturabilityWarning]) -> Vec<String> {
    warnings
        .iter()
        .filter(|warning| matches!(warning, ManufacturabilityWarning::FractionalIndex { .. }))
        .map(ToString::to_string)
        .collect()
}

/// A worker pass badges the tier its finding names by the tier's stable id, not by the
/// position it had when the pass ran: after `Edit::MoveTier` the fractional-index text lands
/// on the row of the moved tier and no other row carries a warning.
#[test]
fn a_worker_pass_badges_the_tier_it_names_after_a_move() {
    let mut session = session_with_a_fractional_tier();
    let a = session.design.clone();
    let solved = a.solve().expect("the design solves");
    let warnings = solved_manufacturability_warnings(&a, &solved);
    let fractional = fractional_finding_texts(&warnings);
    assert_eq!(fractional.len(), 2, "{warnings:?}");
    session
        .apply(Edit::MoveTier { from: 0, to: 1 })
        .expect("the move is in range");
    let b = session.design.clone();
    assert_eq!(b.tiers[1].name, "P1");
    let moved_solved = b.solve().expect("the moved design solves");
    let n_d = b.effective_refractive_index();
    let rows = tier_items_from_solved_with_warnings(&b, &moved_solved, n_d, Some(&warnings));
    assert_eq!(rows[0].name, "T");
    assert_eq!(rows[1].name, "P1");
    assert_eq!(rows[0].warning_text, "");
    assert!(
        rows[1]
            .warning_text
            .contains("does not land on a gear tooth"),
        "{:?}",
        rows[1].warning_text
    );
    for text in &fractional {
        assert!(
            rows[1].warning_text.contains(text.as_str()),
            "{:?}",
            rows[1].warning_text
        );
    }
}

/// A finding whose tier was removed after the pass is about the design as a whole: it still
/// counts and is listed with `NO_ROW`.
#[test]
fn a_finding_for_a_removed_tier_is_a_design_line() {
    let mut session = session_with_a_fractional_tier();
    let a = session.design.clone();
    let solved = a.solve().expect("the design solves");
    let warnings = solved_manufacturability_warnings(&a, &solved);
    assert!(
        !fractional_finding_texts(&warnings).is_empty(),
        "{warnings:?}"
    );
    session
        .apply(Edit::RemoveTier { index: 0 })
        .expect("the tier is in range");
    let c = session.design.clone();
    let remaining_solved = c.solve().expect("the remaining tier solves");
    let (listed, counts) =
        manufacturability_warnings_counted_with(&c, &remaining_solved, Some(&warnings));
    assert_eq!(counts.findings, warnings.len());
    assert!(!listed.is_empty(), "{listed:?}");
    assert!(listed.iter().all(|(row, _)| *row == NO_ROW), "{listed:?}");
    assert!(
        listed
            .iter()
            .any(|(row, text)| *row == NO_ROW && text.contains("does not land on a gear tooth")),
        "{listed:?}"
    );
}
