//! The search of `explore` with and without a thread of its own.

use super::{
    super::{outcome, run_streaming},
    args_from,
};
use crate::{outcome::EXIT_DESIGN, testing};
use std::{any::Any, collections::BTreeSet};

#[test]
fn a_search_without_a_thread_gives_the_same_result_and_its_lines() {
    let input = testing::write_design("explore-refused.psdd", &testing::template());
    let parts = [
        "explore", &input, "--budget", "quick", "--paths", "3", "--seed", "1", "--json",
    ];
    let streamed = |parts: &[&str]| {
        let mut lines = Vec::new();
        let report = run_streaming(&args_from(parts), &mut lines).expect("a report");
        (report.stdout, String::from_utf8(lines).expect("UTF-8"))
    };
    // Which lane reports first decides the counts a line shows, so the lines are compared
    // without them.
    let kinds = |lines: &str| -> BTreeSet<String> {
        lines
            .lines()
            .map(|line| line.chars().filter(|ch| !ch.is_ascii_digit()).collect())
            .collect()
    };
    let (report, lines) = streamed(&parts);

    let refused = pleochroma::share_out::refuse_helpers(0);
    let (alone, late) = streamed(&parts);
    assert!(refused.refused() > 0);
    assert_eq!(alone, report);
    let first = Some("explore: Looking at your design");
    assert_eq!((lines.lines().next(), late.lines().next()), (first, first));
    assert_eq!(kinds(&late), kinds(&lines));

    let quiet: Vec<&str> = parts.iter().copied().chain(["--quiet"]).collect();
    let (silent, none) = streamed(&quiet);
    assert_eq!(silent, report);
    assert_eq!(none, "");

    let boom = Box::new("boom") as Box<dyn Any + Send>;
    let error = outcome(Err(boom)).expect_err("a panic is an error");
    assert_eq!(error.code, EXIT_DESIGN);
    assert_eq!(error.message, "the exploration stopped unexpectedly");
}
