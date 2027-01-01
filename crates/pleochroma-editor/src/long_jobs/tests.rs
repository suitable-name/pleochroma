use super::*;
use std::collections::HashSet;

/// Pins the rule over every pair of jobs, both exceptions included, and the groups.
#[test]
fn runs_on_the_design_exclude_each_other_in_both_directions() {
    use JobGroup::{DesignRun, Helper, Import, LibraryBatch};
    for running in LongJob::ALL {
        for wanted in LongJob::ALL {
            let expected = match (running.group(), wanted.group()) {
                (DesignRun, DesignRun) => {
                    let pair = [running, wanted];
                    !(pair.contains(&LongJob::RoughPlan) && pair.contains(&LongJob::Solve))
                }
                (DesignRun, Helper) => running != LongJob::RoughPlan,
                (Helper, Helper) | (LibraryBatch, LibraryBatch) | (Import, Import) => true,
                _ => false,
            };
            assert_eq!(
                blocks(running, wanted),
                expected,
                "{running:?} then {wanted:?}"
            );
        }
    }
    for (running, wanted) in [
        (LongJob::AngleSweep, LongJob::Optimize),
        (LongJob::Optimize, LongJob::AngleSweep),
        (LongJob::Solve, LongJob::Solve),
        (LongJob::RoughPlan, LongJob::RoughPlan),
        (LongJob::RoughPlan, LongJob::DeepSolve),
    ] {
        assert!(blocks(running, wanted), "{running:?} then {wanted:?}");
    }
    for (running, wanted) in [
        (LongJob::RoughPlan, LongJob::Solve),
        (LongJob::Solve, LongJob::RoughPlan),
        (LongJob::RiRangeBatch, LongJob::Solve),
        (LongJob::RoughPlan, LongJob::TuneSweep),
    ] {
        assert!(!blocks(running, wanted), "{running:?} then {wanted:?}");
    }
    let all: HashSet<LongJob> = LongJob::ALL.into_iter().collect();
    assert_eq!(all.len(), 16);
    for (group, count) in [(DesignRun, 10), (Helper, 2), (LibraryBatch, 3), (Import, 1)] {
        let found = LongJob::ALL.iter().filter(|job| job.group() == group);
        assert_eq!(found.count(), count, "{group:?}");
    }
}

/// Pins the names, the chip kinds and the three sentences.
#[test]
fn the_sentences_name_the_running_job() {
    assert_eq!(
        LongJob::DeepSolve.refusal(),
        "Deep Solve is running. Wait for it to finish or cancel it first."
    );
    assert_eq!(
        LongJob::AngleSweep.refusal(),
        "The Angle Sweep is running. Wait for it to finish or cancel it first."
    );
    assert_eq!(
        LongJob::Optimize.disabled_hint(),
        "Disabled while Optimize is running."
    );
    assert_eq!(
        LongJob::AngleSweep.wait_reason(),
        "Wait for the Angle Sweep to finish"
    );
    let names: HashSet<&str> = LongJob::ALL.iter().map(|job| job.name()).collect();
    let ids: HashSet<&str> = LongJob::ALL.iter().map(|job| job.id()).collect();
    assert_eq!((names.len(), ids.len()), (16, 16));
    let chip_kinds = [
        LongJob::Solve,
        LongJob::DeepSolve,
        LongJob::Optimize,
        LongJob::DesignPaths,
        LongJob::RetargetSearch,
    ]
    .map(LongJob::id);
    assert_eq!(
        chip_kinds,
        [
            "solve",
            "deep_solve",
            "optimize",
            "explore",
            "retarget_optimize"
        ]
    );
}

/// Pins the warning of every job, and that it starts with the same word as the refusal.
#[test]
fn the_warning_starts_with_a_capital_for_every_job() {
    for job in LongJob::ALL {
        let mut letters = job.name().chars();
        let first = letters.next().expect("a job has a name").to_uppercase();
        let name: String = first.chain(letters).collect();
        assert_eq!(
            job.cancel_warning(),
            format!(
                "{name} is running on this design. It ends without a result when you continue."
            ),
            "{job:?}"
        );
        assert!(
            job.refusal().starts_with(&format!("{name} is running.")),
            "{job:?}"
        );
    }
}

/// Pins the answers for the list the browser builds from its own models.
#[test]
fn the_first_run_in_the_way_is_named() {
    use LongJob::{DeepSolve, DesignPaths, Optimize, PatternMeasure, TrialScores, TuneSweep};
    assert_eq!(blocking(TrialScores, &[]), None);
    assert_eq!(blocking(TrialScores, &[DeepSolve]), Some(DeepSolve));
    assert_eq!(
        blocking(PatternMeasure, &[Optimize, DesignPaths]),
        Some(Optimize)
    );
    assert_eq!(blocking(TrialScores, &[TuneSweep]), None);
}

/// Pins `blocking`: none, harmless jobs only, and the first of several in start order.
#[test]
fn the_first_job_that_blocks_is_named() {
    assert_eq!(blocking(LongJob::Solve, &[]), None);
    assert_eq!(blocking(LongJob::Solve, &[LongJob::PreviewBatch]), None);
    assert_eq!(
        blocking(
            LongJob::Solve,
            &[LongJob::RoughPlan, LongJob::Optimize, LongJob::DeepSolve]
        ),
        Some(LongJob::Optimize)
    );
    assert_eq!(blocking(LongJob::TuneSweep, &[LongJob::RoughPlan]), None);
}
