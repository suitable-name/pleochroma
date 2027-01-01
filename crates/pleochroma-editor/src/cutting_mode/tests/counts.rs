//! The counts behind the progress line, and the parts of a schedule row.

use super::{
    super::{
        display::{
            StepPage, angle_text, changed_line, done_line, index_cell, progress_line,
            progress_line_of,
        },
        progress::{Progress, StepCounts},
        tests_support::{plan_of, round_brilliant},
    },
    mark_done,
};
use pleochroma_cut_core::Design;

#[test]
fn one_pass_gives_the_counts_of_both_kinds() {
    let design = round_brilliant();
    let plan = plan_of(&design);
    let mut progress = Progress::default();
    assert_eq!(progress.counts(&plan.steps), StepCounts::default());
    mark_done(&mut progress, &plan, &[0, 1]);
    // Stored tier 5 is the pavilion main, the second step.
    let mut edited = design;
    edited.tiers[5].angle_deg = -40.5;
    let now = plan_of(&edited);

    let counts = progress.counts(&now.steps);
    assert_eq!(
        counts,
        StepCounts {
            done: 1,
            changed: 1
        }
    );
    assert_eq!(progress.done_count(&now.steps), counts.done);
    assert_eq!(progress.changed_count(&now.steps), counts.changed);
    let line = progress_line_of(counts, 8);
    assert_eq!(
        line,
        "1 of 8 steps done  ·  1 step changed since you marked it"
    );
    assert_eq!(line, progress_line(&now.steps, &progress));
    assert_eq!(progress.counts(&[]), StepCounts::default());
    assert_eq!(
        progress_line_of(
            StepCounts {
                done: 1,
                changed: 0
            },
            1
        ),
        "1 of 1 step done"
    );
    assert_eq!(
        progress_line_of(
            StepCounts {
                done: 0,
                changed: 2
            },
            8
        ),
        "0 of 8 steps done  ·  2 steps changed since you marked them"
    );
}

#[test]
fn the_two_parts_of_the_progress_line_stand_alone() {
    for (done, changed, total, said_done, said_changed) in [
        (4, 0, 8, "4 of 8 steps done", ""),
        (
            3,
            1,
            8,
            "3 of 8 steps done",
            "1 step changed since you marked it",
        ),
        (
            2,
            2,
            8,
            "2 of 8 steps done",
            "2 steps changed since you marked them",
        ),
        (1, 0, 1, "1 of 1 step done", ""),
        (0, 0, 0, "0 of 0 steps done", ""),
    ] {
        let counts = StepCounts { done, changed };
        assert_eq!(done_line(counts, total), said_done);
        assert_eq!(changed_line(counts), said_changed);
        let joined = if said_changed.is_empty() {
            said_done.to_owned()
        } else {
            format!("{said_done}  ·  {said_changed}")
        };
        assert_eq!(progress_line_of(counts, total), joined);
    }
}

#[test]
fn the_parts_of_a_row_equal_the_page() {
    let progress = Progress::default();
    let round = plan_of(&round_brilliant());
    for plan in [&round, &plan_of(&Design::concave_fixture())] {
        for (position, step) in plan.steps.iter().enumerate() {
            let page = StepPage::new(&plan.steps, position, &progress).expect("a page");
            assert_eq!(angle_text(step), page.angle, "{}", step.code);
            assert_eq!(index_cell(step), page.index_cell, "{}", step.code);
        }
    }
    let row = |plan: &super::super::CuttingPlan, code: &str| {
        let step = plan
            .steps
            .iter()
            .find(|step| step.code == code)
            .expect("a step with this code");
        (angle_text(step), index_cell(step))
    };
    assert_eq!(
        row(&round, "C2"),
        (
            "34.50°".to_owned(),
            "96, 12, 24, 36, 48, 60, 72, 84".to_owned()
        )
    );
    assert_eq!(row(&round, "T").1, "Table");
    assert_eq!(row(&round, "Culet").1, "-");

    let mut without_indices = round_brilliant();
    without_indices.tiers[1].indices.clear();
    assert_eq!(row(&plan_of(&without_indices), "C1").1, "-");
}
