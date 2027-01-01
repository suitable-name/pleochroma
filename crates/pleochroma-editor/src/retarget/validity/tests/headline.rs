//! Tests of the validity sentences: who a reason speaks of, what a strategy promises and what
//! the headline and detail lines say.

use super::*;

/// A valid verdict with `figures`, no reasons and no warnings.
const fn valid(figures: ValidityFigures) -> RetargetValidity {
    RetargetValidity {
        look: None,
        status: ValidityStatus::Valid,
        reasons: Vec::new(),
        warnings: Vec::new(),
        figures,
        strategy: RetargetStrategy::Anchored,
    }
}

#[test]
fn the_unchecked_headline_speaks_of_the_current_design() {
    assert_eq!(
        RetargetValidity::unchecked(&InvalidReason::DoesNotSolve("no anchor.".into())).headline(),
        "Could not check this change. The current design has a problem: The design does not solve (no anchor)."
    );
    assert_eq!(
        RetargetValidity::unchecked(&InvalidReason::NotClosed).headline(),
        "Could not check this change. The current design has a problem: The facets do not enclose a stone."
    );
}

#[test]
fn a_retargeted_design_that_does_not_solve_keeps_one_period() {
    assert_eq!(
        InvalidReason::DoesNotSolve("no anchor.".into()).message(),
        "The retargeted design cannot be solved (no anchor)."
    );
}

#[test]
fn the_optimized_strategy_names_no_refit() {
    assert_eq!(
        RetargetStrategy::Optimized.label(),
        "The optimizer searched within your angle range for a change that preserves the original meets."
    );
}

/// A flat refit can adjust either flat. Its label makes no promise about every facet.
#[test]
fn an_anchored_refit_names_the_pinned_depths_and_the_table_or_culet() {
    assert_eq!(
        RetargetStrategy::AnchoredRefit.label(),
        "The retarget adjusts pinned depths and refits the table or culet."
    );
}

#[test]
fn the_thickened_girdle_line_speaks_of_the_thickening_alone() {
    let verdict = valid(ValidityFigures {
        ratio_was: Some(0.36),
        ratio_now: Some(0.35),
        girdle_thickened_percent: Some(5.0),
        ..ValidityFigures::default()
    });
    assert_eq!(
        verdict.detail_lines(),
        vec![
            "Crown-to-pavilion ratio 0.35 (was 0.36).".to_string(),
            "The girdle was thickened by 5 % so its corners keep their thickness; the thickening by itself leaves the plan view, the table and culet size and the crown-to-pavilion ratio as they were.".to_string(),
        ]
    );
}

#[test]
fn with_girdle_thickened_records_only_a_positive_fraction() {
    let verdict = || valid(ValidityFigures::default());
    assert_eq!(
        verdict()
            .with_girdle_thickened(Some(0.05))
            .figures
            .girdle_thickened_percent,
        Some(5.0)
    );
    for fraction in [None, Some(0.0), Some(-0.1), Some(f64::NAN)] {
        assert_eq!(
            verdict()
                .with_girdle_thickened(fraction)
                .figures
                .girdle_thickened_percent,
            None,
            "{fraction:?}"
        );
    }
}

#[test]
fn a_headline_drops_figures_that_neither_stone_has_and_names_one_that_went() {
    let with_table = |table_now: Option<f64>, table_was: Option<f64>| ValidityFigures {
        girdle_was: Some(5.9),
        girdle_now: Some(5.9),
        table_was,
        table_now,
        ..ValidityFigures::default()
    };
    assert_eq!(
        valid(with_table(None, None)).headline(),
        "Valid: girdle 5.9 % (was 5.9 %)"
    );
    let table_only = ValidityFigures {
        table_was: Some(56.0),
        table_now: Some(56.0),
        ..ValidityFigures::default()
    };
    assert_eq!(valid(table_only).headline(), "Valid: table 56 % (was 56 %)");
    assert_eq!(
        valid(with_table(None, Some(56.0))).headline(),
        "Valid: girdle 5.9 % (was 5.9 %), no table (was 56 %)"
    );
    assert_eq!(
        valid(with_table(Some(40.0), None)).headline(),
        "Valid: girdle 5.9 % (was 5.9 %), table 40 % (had none)"
    );
    assert_eq!(valid(ValidityFigures::default()).headline(), "Valid");
}

#[test]
fn the_headline_names_the_thinnest_point_only_when_it_differs_from_the_girdle_figure() {
    let mut figures = ValidityFigures {
        girdle_was: Some(5.9),
        girdle_now: Some(5.9),
        thinnest_was: Some(0.25),
        thinnest_now: Some(0.4),
        table_was: Some(56.0),
        table_now: Some(56.0),
        ..ValidityFigures::default()
    };
    assert_eq!(
        valid(figures).headline(),
        "Valid: girdle 5.9 % (was 5.9 %), thinnest point 0.40 % (was 0.25 %), table 56 % (was 56 %)"
    );

    // A thinnest point that is the girdle figure says nothing new.
    figures.thinnest_now = Some(5.93);
    assert_eq!(
        valid(figures).headline(),
        "Valid: girdle 5.9 % (was 5.9 %), table 56 % (was 56 %)"
    );
    // So does a stone with no measured thinnest point.
    figures.thinnest_now = None;
    assert_eq!(
        valid(figures).headline(),
        "Valid: girdle 5.9 % (was 5.9 %), table 56 % (was 56 %)"
    );
}

#[test]
fn the_headline_closes_with_the_depth_clause_only_when_both_depth_figures_are_known() {
    let mut figures = ValidityFigures {
        girdle_was: Some(2.3),
        girdle_now: Some(2.1),
        table_was: Some(56.0),
        table_now: Some(56.0),
        depth_was: Some(58.0),
        depth_now: Some(61.0),
        ..ValidityFigures::default()
    };
    assert_eq!(
        valid(figures).headline(),
        "Valid: girdle 2.1 % (was 2.3 %), table 56 % (was 56 %), depth 61 % (was 58 %)"
    );

    // The clause follows the thinnest-point clause and the table clause, in that order.
    figures.girdle_now = Some(5.9);
    figures.girdle_was = Some(5.9);
    figures.thinnest_was = Some(0.25);
    figures.thinnest_now = Some(0.4);
    assert_eq!(
        valid(figures).headline(),
        "Valid: girdle 5.9 % (was 5.9 %), thinnest point 0.40 % (was 0.25 %), table 56 % (was 56 %), depth 61 % (was 58 %)"
    );

    // One missing figure drops the clause and leaves the headline unchanged.
    figures.depth_now = None;
    assert_eq!(
        valid(figures).headline(),
        "Valid: girdle 5.9 % (was 5.9 %), thinnest point 0.40 % (was 0.25 %), table 56 % (was 56 %)"
    );
}

#[test]
fn the_detail_lines_quote_the_crown_to_pavilion_ratio_before_the_warnings() {
    let verdict = |status: ValidityStatus, figures: ValidityFigures| RetargetValidity {
        look: None,
        status,
        reasons: vec![InvalidReason::GirdleGone, InvalidReason::NotClosed],
        warnings: vec!["Careful.".to_string()],
        figures,
        strategy: RetargetStrategy::Anchored,
    };
    let with_ratio = ValidityFigures {
        ratio_was: Some(0.36),
        ratio_now: Some(0.351),
        ..ValidityFigures::default()
    };
    let valid_lines = verdict(ValidityStatus::Valid, with_ratio).detail_lines();
    assert_eq!(valid_lines.last().map(String::as_str), Some("Careful."));
    assert!(
        valid_lines
            .iter()
            .any(|line| line == "Crown-to-pavilion ratio 0.35 (was 0.36)."),
        "{valid_lines:?}"
    );
    let ratio_at = valid_lines
        .iter()
        .position(|line| line.starts_with("Crown-to"))
        .unwrap();
    assert_eq!(
        ratio_at + 2,
        valid_lines.len(),
        "the ratio comes just before the warnings"
    );

    let invalid = verdict(ValidityStatus::Invalid, with_ratio).detail_lines();
    assert_eq!(invalid[0], InvalidReason::NotClosed.message());
    assert!(
        invalid[1].starts_with("Crown-to-pavilion ratio"),
        "{invalid:?}"
    );

    // Without both ratios, or when unchecked, there is no ratio line.
    let without = verdict(ValidityStatus::Valid, ValidityFigures::default()).detail_lines();
    assert!(!without.iter().any(|line| line.starts_with("Crown-to")));
    let unchecked = verdict(ValidityStatus::Unchecked, with_ratio).detail_lines();
    assert_eq!(unchecked, vec!["Careful.".to_string()]);
}

#[test]
fn the_headline_quotes_the_figures_or_the_first_reason() {
    let valid_verdict = RetargetValidity {
        look: None,
        status: ValidityStatus::Valid,
        reasons: Vec::new(),
        warnings: Vec::new(),
        figures: ValidityFigures {
            girdle_was: Some(2.3),
            girdle_now: Some(2.1),
            table_was: Some(56.0),
            table_now: Some(56.0),
            ..ValidityFigures::default()
        },
        strategy: RetargetStrategy::Anchored,
    };
    assert_eq!(
        valid_verdict.headline(),
        "Valid: girdle 2.1 % (was 2.3 %), table 56 % (was 56 %)"
    );

    let invalid = RetargetValidity {
        look: None,
        status: ValidityStatus::Invalid,
        reasons: vec![
            InvalidReason::GirdleGone,
            InvalidReason::TierLost {
                tier_index: 1,
                tier_id: None,
                name: "Star".to_string(),
            },
        ],
        warnings: vec!["Careful.".to_string()],
        figures: ValidityFigures::default(),
        strategy: RetargetStrategy::Anchored,
    };
    assert_eq!(invalid.headline(), "Not valid: The girdle disappears.");
    assert_eq!(
        invalid.detail_lines(),
        vec![
            "Star: all its facets disappear.".to_string(),
            "Careful.".to_string()
        ]
    );
    assert!(!invalid.allows_apply());
    assert!(valid_verdict.allows_apply());
}
