//! What the corpus probe example counts, tested on the code the example calls.

use super::*;
use crate::design::{MissingAnchor, SolveMismatch};

fn missing_anchor() -> DesignSolveError {
    DesignSolveError::MissingAnchor(MissingAnchor { blocks: Vec::new() })
}

fn other_error() -> DesignSolveError {
    DesignSolveError::Mismatch(SolveMismatch {
        expected_tiers: 2,
        got_tiers: 1,
    })
}

/// A missing anchor and any other solve error go to two different counters (every error
/// counted as a missing anchor before), and a solve hands its solution on.
#[test]
fn a_missing_anchor_and_another_solve_error_are_counted_apart() {
    let mut tally = SolveTally::default();
    assert_eq!(tally.solve::<u8>(Err(missing_anchor())), None);
    assert_eq!(tally.solve::<u8>(Err(other_error())), None);
    assert_eq!(tally.solve::<u8>(Err(other_error())), None);
    assert_eq!(tally.solve::<u8>(Ok(7)), Some(7));
    assert_eq!(
        (
            tally.missing_anchor,
            tally.other_solve_error,
            tally.solved_ok
        ),
        (1, 2, 1)
    );
}

/// Three solves and one file that did not parse average over three.
#[test]
fn the_time_per_design_divides_by_the_designs_that_parsed() {
    let mut tally = SolveTally::default();
    for parsed in [true, false, true, true] {
        tally.file(parsed);
    }
    assert_eq!((tally.attempted, tally.parse_failed), (3, 1));
    let per_design = tally.seconds_per_design(Duration::from_secs(6));
    assert!((per_design - 2.0).abs() < 1e-12, "{per_design}");
    // No design parsed: no division by zero.
    assert!(
        SolveTally::default()
            .seconds_per_design(Duration::ZERO)
            .abs()
            < 1e-12
    );
}

/// "of those" divides by the designs that have the property, not by the parsed ones.
#[test]
fn the_out_of_order_share_divides_by_the_designs_with_a_named_meet() {
    let tally = MeetTally {
        parsed: 10,
        with_named: 4,
        with_out_of_order: 1,
    };
    assert!((tally.named_pct() - 40.0).abs() < 1e-12);
    assert!((tally.out_of_order_pct() - 25.0).abs() < 1e-12);
    assert!(MeetTally::default().out_of_order_pct().abs() < 1e-12);
}

/// A given path wins, then the environment, then the default places; no catalogue is an
/// error to report, not a panic.
#[test]
fn the_catalogue_is_found_by_argument_then_environment_then_default_or_reported_missing() {
    let nowhere = |_: &str| false;
    assert_eq!(
        catalogue_path(None, None, nowhere),
        Err(CatalogueError::NotFound)
    );
    assert_eq!(
        catalogue_path(Some("given.sqlite".into()), None, nowhere),
        Err(CatalogueError::Missing("given.sqlite".into()))
    );
    let everywhere = |_: &str| true;
    assert_eq!(
        catalogue_path(
            Some("arg.sqlite".into()),
            Some("env.sqlite".into()),
            everywhere
        ),
        Ok("arg.sqlite".into())
    );
    assert_eq!(
        catalogue_path(None, Some("env.sqlite".into()), everywhere),
        Ok("env.sqlite".into())
    );
    let two_parents_up = |path: &str| path == "../../facet_diagrams.sqlite";
    assert_eq!(
        catalogue_path(None, None, two_parents_up),
        Ok("../../facet_diagrams.sqlite".into())
    );
    assert!(
        CatalogueError::NotFound
            .to_string()
            .contains("FACET_DIAGRAMS_DB")
    );
}
