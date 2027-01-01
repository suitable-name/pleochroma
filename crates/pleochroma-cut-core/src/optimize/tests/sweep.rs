//! A search that works out several decisions of a sweep at once ends exactly where the search
//! that takes them one by one ends, and counts exactly the same work.

use super::{
    super::{
        OptimizeConfig, OptimizeOptions, OptimizeResult, SearchHooks, optimize_design_with,
        search::sweep::seam,
    },
    fixtures::rbc_445,
    stand_ins::{meet_derived, on_each},
};
use crate::design::Design;
use pleochroma::optics::materials::GemMaterial;

/// One run of the round brilliant with a small budget and no polish stage, every descent
/// working out up to `most` decisions at once.
fn run(design: &Design, most: usize) -> OptimizeResult {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            seam::force(None);
        }
    }
    seam::force(Some(most));
    let _reset = Reset;
    let config = OptimizeConfig {
        max_evaluations: 60,
        polish_start_step_deg: None,
        ..OptimizeConfig::default()
    };
    optimize_design_with(
        design,
        &GemMaterial::diamond(),
        &config,
        &OptimizeOptions::default(),
        &SearchHooks::default(),
    )
    .expect("the round brilliant optimizes")
}

/// The counts of the run's own telemetry: calls per phase, projection iterations, rejections.
fn counts(result: &OptimizeResult) -> Option<([u64; 7], u64, u64)> {
    result.outcome.provenance.as_ref().map(|found| {
        let diagnostics = &found.diagnostics;
        (
            diagnostics.phase_calls,
            diagnostics.iterations,
            diagnostics.rejected,
        )
    })
}

#[test]
fn decisions_made_ahead_change_neither_the_result_nor_the_counts() {
    on_each(meet_derived(), rbc_445(), check_decisions_made_ahead);
}

fn check_decisions_made_ahead(design: &Design) {
    let alone = run(design, 1);
    assert!(
        alone.outcome.evaluations > 0,
        "premise: the search evaluated candidates"
    );
    assert!(
        counts(&alone).is_some(),
        "premise: the run counted its work"
    );
    for most in [2, 5] {
        let ahead = run(design, most);
        assert_eq!(
            ahead.outcome.evaluations, alone.outcome.evaluations,
            "{most} at once: the evaluations are those of the decisions read"
        );
        assert_eq!(
            ahead.outcome.changes, alone.outcome.changes,
            "{most} at once"
        );
        assert_eq!(
            ahead.outcome.after_score.to_bits(),
            alone.outcome.after_score.to_bits(),
            "{most} at once"
        );
        assert_eq!(ahead.mast_changes, alone.mast_changes, "{most} at once");
        assert_eq!(
            ahead.candidates.len(),
            alone.candidates.len(),
            "{most} at once"
        );
        for (a, b) in ahead.candidates.iter().zip(&alone.candidates) {
            assert_eq!(a.changes, b.changes, "{most} at once");
            assert_eq!(a.mast_changes, b.mast_changes, "{most} at once");
        }
        assert_eq!(
            counts(&ahead),
            counts(&alone),
            "{most} at once: a decision thrown away counts for nothing"
        );
    }
}
