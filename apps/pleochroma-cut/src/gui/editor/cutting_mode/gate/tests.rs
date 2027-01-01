use super::*;

fn watch(uuid: &str, generation: u64, epoch: u64) -> Watch {
    Watch {
        uuid: uuid.to_owned(),
        generation,
        epoch,
    }
}

const A: &str = "0b9e6a4e-5f1d-4c7a-9a52-1e3f7d8c2b10";
const B: &str = "7c3d2f19-8a64-4e0b-b1d5-9f2a6c4e8d73";

/// A mark or reset runs only while the open design is exactly the one
/// the steps were built from; another UUID, epoch or revision, a design that is gone (an absent
/// UUID) and a screen without steps are all stale, and a busy editor makes it wait.
#[test]
fn an_action_runs_only_on_the_design_its_steps_were_built_from() {
    let built = watch(A, 4, 1);
    assert_eq!(
        judge(Some(&built), &Observed::Now(built.clone())),
        Verdict::Go
    );
    for other in [watch(A, 5, 1), watch(A, 4, 2), watch(B, 4, 1)] {
        assert_eq!(judge(Some(&built), &Observed::Now(other)), Verdict::Stale);
    }
    assert_eq!(judge(Some(&built), &Observed::Absent), Verdict::Stale);
    assert_eq!(judge(None, &Observed::Now(built.clone())), Verdict::Stale);
    assert_eq!(judge(Some(&built), &Observed::Busy), Verdict::Unknown);
}

/// A rebuild stays on the step showing only for the same document; another design never
/// inherits the key (a resume key is scoped to its UUID and epoch).
#[test]
fn a_resume_key_is_never_carried_to_another_design() {
    let built = watch(A, 4, 1);
    let key = || Some("Crown Main".to_owned());
    assert_eq!(
        resume_key_for(Some(&built), &watch(A, 9, 1), key()),
        key(),
        "an edit of the same document keeps its place"
    );
    assert_eq!(resume_key_for(Some(&built), &watch(B, 4, 1), key()), None);
    assert_eq!(resume_key_for(Some(&built), &watch(A, 4, 2), key()), None);
    assert_eq!(resume_key_for(None, &watch(A, 4, 1), key()), None);
}

/// A failing rebuild is tried a bounded number of times for the design it failed on, and
/// again once the design changes or the steps are built.
#[test]
fn a_failing_rebuild_is_retried_a_bounded_number_of_times() {
    let design = watch(A, 4, 1);
    let mut gate = RetryGate::default();
    assert!(gate.allows(&design), "nothing failed yet");
    for _ in 0..MAX_REBUILD_ATTEMPTS {
        assert!(gate.allows(&design));
        gate.note_failure(&design, Again::Later);
    }
    assert!(!gate.allows(&design), "capped for this design");
    assert!(gate.allows(&watch(A, 5, 1)), "an edit starts afresh");
    gate.note_failure(&watch(A, 5, 1), Again::Later);
    assert!(
        gate.allows(&watch(A, 5, 1)),
        "the count follows the new design"
    );
    assert!(gate.allows(&design), "the old failure was replaced");
    gate.reset();
    assert!(gate.allows(&design));
}

#[test]
fn a_moved_design_rebuilds_waits_or_clears() {
    let fresh = RetryGate::default();
    let mut shut = RetryGate::default();
    shut.note_failure(&watch(A, 4, 1), Again::WhenTheDesignChanges);
    let built = watch(A, 4, 1);
    let now = |uuid, generation| Observed::Now(watch(uuid, generation, 1));
    for (built_from, seen, gate, expected) in [
        (None, now(A, 4), &fresh, Tick::Rebuild(watch(A, 4, 1))),
        (None, now(A, 4), &shut, Tick::Nothing),
        (None, now(A, 5), &shut, Tick::Rebuild(watch(A, 5, 1))),
        (None, Observed::Absent, &fresh, Tick::Nothing),
        (None, Observed::Busy, &fresh, Tick::Later),
        (Some(&built), now(A, 4), &fresh, Tick::Nothing),
        (Some(&built), now(A, 5), &fresh, Tick::Rebuild(watch(A, 5, 1))),
        (Some(&built), now(B, 4), &fresh, Tick::Rebuild(watch(B, 4, 1))),
        (Some(&built), Observed::Absent, &fresh, Tick::Gone),
        (Some(&built), Observed::Busy, &fresh, Tick::Later),
    ] {
        assert_eq!(
            tick(built_from, seen.clone(), gate),
            expected,
            "{built_from:?} {seen:?}"
        );
    }
}

#[test]
fn a_design_that_cannot_be_cut_is_solved_once() {
    let design = watch(A, 4, 1);
    let other = watch(B, 4, 1);
    let mut gate = RetryGate::default();
    gate.note_failure(&design, Again::WhenTheDesignChanges);
    assert!(!gate.allows(&design));
    assert!(gate.allows(&watch(A, 5, 1)));

    let mut gate = RetryGate::default();
    for allowed in [true, true, false] {
        gate.note_failure(&design, Again::Later);
        assert_eq!(gate.allows(&design), allowed);
    }

    let mut gate = RetryGate::default();
    gate.note_failure(&design, Again::Later);
    gate.note_failure(&design, Again::WhenTheDesignChanges);
    assert!(!gate.allows(&design));
    gate.note_failure(&other, Again::Later);
    assert!(gate.allows(&design), "another design took the note");
    assert!(gate.allows(&other));
    gate.reset();
    assert!(gate.allows(&design) && gate.allows(&other));
}
