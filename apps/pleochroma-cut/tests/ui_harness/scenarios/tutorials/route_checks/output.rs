//! Files and render-job holds at the end of a lesson walk.

use super::{GEOMETRY, at_step, drive, goals_of, walk_lesson};
use crate::support::{
    Ctx,
    run::{ScenarioSetup, run_scenario},
};
use pleochroma_cut::harness_support;
use std::cell::Cell;
use uiprobe::report::Report;

/// Fails if a lesson cannot write its file because another lesson wrote one of the same name.
pub(super) fn two_lessons_with_the_same_file_name_both_pass(ctx: &mut Ctx<'_>) {
    for (nth, lesson) in ["output-save", "output-open", "output-save"]
        .into_iter()
        .enumerate()
    {
        if nth > 0 && !ctx.relaunch_seeded("the second lesson", |_| Ok(())) {
            return;
        }
        let walked = walk_lesson(ctx, lesson, false);
        ctx.expect(
            walked.as_ref().is_some_and(|(_, strict, _)| *strict),
            "tutorial-route-check",
            format!(
                "{lesson}: not a strict completion, got {:?}",
                walked.map(|(origins, ..)| origins)
            ),
        );
    }
}

/// Fails if a walk that ends with the queue running leaves the render job held.
pub(super) fn a_lesson_that_stops_with_the_queue_running_lets_the_job_go(ctx: &mut Ctx<'_>) {
    const QUEUE_LESSON: &str = "output-render-jobs-queue";
    let mut report = Report::new(ctx.scratch_file("stopped-with-the-queue-running"));
    let setup = ScenarioSetup {
        name: "tutorial:route_check_queue:walk",
        seed: ctx.seed.clone(),
        part: None,
        private_words: &[],
    };
    let held_inside = Cell::new(false);
    let end = run_scenario(
        &mut report,
        ctx.profile,
        ctx.app,
        &setup,
        &mut |inner| {
            if let Some(index) = at_step(inner, QUEUE_LESSON, "Start the queue") {
                let goals = goals_of(QUEUE_LESSON);
                drive::drive_to(
                    inner,
                    QUEUE_LESSON,
                    QUEUE_LESSON,
                    GEOMETRY,
                    Some(&goals),
                    index..index + 1,
                );
                held_inside.set(harness_support::render_jobs_held());
            }
            Ok(())
        },
        &mut |_, _| {},
    );
    let held_after = harness_support::render_jobs_held();
    ctx.expect(
        held_inside.get() && !held_after,
        "tutorial-route-check",
        format!(
            "the hold inside {}, afterwards {held_after}: {end:?}, {:?}",
            held_inside.get(),
            report.findings()
        ),
    );
    ctx.relaunch_seeded("after the stopped walk", |_| Ok(()));
}
