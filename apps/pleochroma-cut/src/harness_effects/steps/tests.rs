//! Unit tests of [`super`]: only demonstrated steps make a strict completion.

use super::{
    Done, StepKey, StepOrigin, StepProblem, StepResult, completion_note, lesson_manifest,
    strict_problems,
};

/// The request, spelled out here so it does not come from [`lesson_manifest`].
fn requested(steps: usize) -> Vec<StepKey> {
    (0..steps)
        .map(|step| StepKey {
            lesson: "welcome-tour".to_owned(),
            geometry: "lesson-start".to_owned(),
            step,
        })
        .collect()
}

fn demonstrated(keys: &[StepKey]) -> Vec<StepResult> {
    keys.iter()
        .map(|key| StepResult {
            key: key.clone(),
            origin: StepOrigin::Demonstrated,
        })
        .collect()
}

/// Fails when a step without a route, or a failed one, passes because the
/// panel showed Done (note-only handling), or when the counts alone decide.
#[test]
fn a_step_that_was_not_demonstrated_blocks_the_strict_completion() {
    let keys = requested(3);
    for (origin, problem) in [
        (
            StepOrigin::of(true, true, Done::ByControls),
            StepProblem::Unsupported,
        ),
        (
            StepOrigin::of(false, true, Done::ByControls),
            StepProblem::Failed,
        ),
    ] {
        let mut observed = demonstrated(&keys);
        observed[1].origin = origin;
        assert_eq!(
            strict_problems(&keys, &observed),
            [(problem, Some(keys[1].clone()))]
        );
    }
    // Control: a fully driven lesson.
    assert_eq!(strict_problems(&keys, &demonstrated(&keys)), []);
    assert_eq!(lesson_manifest("welcome-tour", "lesson-start", 3), keys);
}

/// Fails when equal step counts stand in for equal identities.
#[test]
fn another_geometry_with_as_many_steps_is_not_the_request() {
    let keys = requested(2);
    let mut observed = demonstrated(&keys);
    for result in &mut observed {
        result.key.geometry = "library-entry:7".to_owned();
    }
    let problems = strict_problems(&keys, &observed);
    let count = |wanted| problems.iter().filter(|(kind, _)| *kind == wanted).count();
    assert_eq!(count(StepProblem::Missing), 2);
    assert_eq!(count(StepProblem::NotRequested), 2);
}

/// Fails when a request beyond 128 steps is cut short, a step is counted
/// twice or an empty request passes.
#[test]
fn the_whole_request_is_reconciled() {
    let keys = requested(200);
    let observed = demonstrated(&keys[..128]);
    let problems = strict_problems(&keys, &observed);
    assert_eq!(problems.len(), 72);
    assert!(
        problems
            .iter()
            .all(|(kind, _)| *kind == StepProblem::Missing)
    );

    let one = requested(1);
    let mut twice = demonstrated(&one);
    twice.extend(demonstrated(&one));
    assert_eq!(
        strict_problems(&one, &twice),
        [(StepProblem::Repeated, Some(one[0].clone()))]
    );
    assert_eq!(strict_problems(&[], &[]), [(StepProblem::Empty, None)]);
}

#[test]
fn a_step_done_before_anybody_acted_is_no_strict_completion() {
    let keys = requested(3);
    let unannounced = Done::ByItself { announced: false };
    let announced = Done::ByItself { announced: true };
    let cases = [
        (false, false, Done::ByControls, None),
        (false, false, unannounced, Some(StepProblem::AlreadyMet)),
        (false, false, announced, None),
        (false, true, announced, Some(StepProblem::Failed)),
        (true, true, announced, Some(StepProblem::Unsupported)),
    ];
    for (unsupported, failed, done, problem) in cases {
        let mut observed = demonstrated(&keys);
        observed[1].origin = StepOrigin::of(unsupported, failed, done);
        let expected: Vec<_> = problem
            .map(|problem| (problem, Some(keys[1].clone())))
            .into_iter()
            .collect();
        assert_eq!(strict_problems(&keys, &observed), expected, "{done:?}");
    }
    assert_eq!(completion_note(0), "strict completion, every step demonstrated");
    assert_eq!(
        completion_note(2),
        "strict completion, every step demonstrated or finished by itself as its text says"
    );
}
