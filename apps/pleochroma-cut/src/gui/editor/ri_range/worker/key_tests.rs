//! Tests of the key of a design: what the worker answers about the design a waiter names, and how
//! the held range follows an edit that leaves it alone. Every key is one of a real editor.

use super::{
    tests::{brilliant, choose_estimate, edit_a_tier, editor_on, held_of, range_low},
    *,
};

/// A worker at `serial` that holds `held`, with one waiter for each key.
fn state_with_waiters(serial: u64, held: Held, keys: &[DesignKey]) -> State {
    let mut state = State::default();
    state.serial = serial;
    state.held = Some(held);
    for key in keys {
        state.waiting.push((key.clone(), Box::new(|_, _| {})));
    }
    state
}

/// A current trace that gave no range (no solve, panic, thread not started) still releases every
/// waiter of the design and leaves no range behind; a stale one touches nothing.
#[test]
fn a_trace_that_fails_still_ends_every_waiter() {
    let st = editor_on(brilliant());
    let now = DesignKey::of(&st);
    let mut state = state_with_waiters(4, held_of(&st), &vec![now.clone(); 3]);
    let waiters = take_settled(&mut state, 4, None).expect("the serial is current");
    assert_eq!(waiters.len(), 3, "every waiter is handed back to be told");
    assert!(state.waiting.is_empty());
    assert!(state.latest.is_none(), "a failure leaves no range");

    let mut state = state_with_waiters(5, held_of(&st), &vec![now; 2]);
    assert!(
        take_settled(&mut state, 4, None).is_none(),
        "a stale result"
    );
    assert_eq!(
        state.waiting.len(),
        2,
        "a newer change still owns its waiters"
    );
}

/// A waiter admitted after the trace of the current design failed ends as failed at once instead
/// of waiting for a range that will never come.
#[test]
fn a_waiter_after_a_failed_trace_does_not_wait_for_good() {
    let st = editor_on(brilliant());
    let now = DesignKey::of(&st);
    let other = DesignKey::of(&editor_on(brilliant()));
    let mut state = state_with_waiters(4, held_of(&st), std::slice::from_ref(&now));
    let served = take_settled(&mut state, 4, None).expect("the serial is current");
    assert_eq!(served.len(), 1, "the waiter present at the failure is told");
    assert!(
        matches!(admit(&state, &now), Admission::Ended),
        "a waiter for the failed design is not left waiting"
    );
    assert_eq!(
        wait_end(&state, &now),
        WaitEnd::Failed,
        "its waiter is told the trace failed, not that the design was replaced"
    );
    // A waiter of another document is ended as superseded, not failed.
    assert!(matches!(admit(&state, &other), Admission::Ended));
    assert_eq!(wait_end(&state, &other), WaitEnd::Superseded);
    // A newer change (a later serial) is traced again: its waiter waits.
    state.serial = 5;
    assert!(
        matches!(admit(&state, &now), Admission::Wait(WaitFor::Trace)),
        "the failure belongs to its own serial only"
    );
}

/// A current result is kept as the latest range and handed to the waiters of the design it was
/// traced for, and only to them: a waiter of a later edit keeps waiting.
#[test]
fn a_traced_range_reaches_the_waiters_of_its_design_and_becomes_the_latest() {
    let mut st = editor_on(brilliant());
    let now = DesignKey::of(&st);
    let held = held_of(&st);
    edit_a_tier(&mut st);
    let later = DesignKey::of(&st);
    let mut state = state_with_waiters(2, held, &[now.clone(), now, later]);
    let range = range_low(1.6);
    let waiters = take_settled(&mut state, 2, Some(&range)).expect("current");
    assert_eq!(waiters.len(), 2);
    assert_eq!(state.waiting.len(), 1, "the waiter of the later edit stays");
    assert_eq!(state.latest.as_deref(), Some(&*range));
}

/// After a change, the waiters of another document or of an older design end and those of the
/// design (or of a later edit) stay.
#[test]
fn waiters_of_another_design_end_and_those_of_the_open_one_stay() {
    let mut st = editor_on(brilliant());
    let old = DesignKey::of(&st);
    edit_a_tier(&mut st);
    let held = held_of(&st);
    let now = DesignKey::of(&st);
    edit_a_tier(&mut st);
    let later = DesignKey::of(&st);
    let other = DesignKey::of(&editor_on(brilliant()));
    let waiting = vec![
        (other, "other document"),
        (now.clone(), "this design"),
        (old, "older"),
        (later.clone(), "later edit"),
    ];
    let (keep, ended) = partition_waiters(waiting.clone(), Some(&held));
    assert_eq!(keep, vec![(now, "this design"), (later, "later edit")]);
    assert_eq!(ended, vec!["other document", "older"]);
    let (keep, ended) = partition_waiters(waiting, None);
    assert_eq!(keep.len(), 0);
    assert_eq!(ended.len(), 4);
}

/// The three answers of `standing` for every relation between the asked and the held design.
#[test]
fn a_waiter_stands_by_the_design_it_asked_about() {
    let mut st = editor_on(brilliant());
    let old = DesignKey::of(&st);
    edit_a_tier(&mut st);
    let held = held_of(&st);
    let now = DesignKey::of(&st);
    edit_a_tier(&mut st);
    let later = DesignKey::of(&st);
    let mut other = DesignKey::of(&editor_on(brilliant()));
    other.generation = 99;
    assert_eq!(standing(&now, Some(&held)), Standing::Current);
    assert_eq!(standing(&later, Some(&held)), Standing::Pending);
    assert_eq!(standing(&old, Some(&held)), Standing::Gone);
    assert_eq!(standing(&other, Some(&held)), Standing::Gone);
    assert_eq!(standing(&now, None), Standing::Gone, "no design");

    assert!(st.undo().expect("the undo replays").is_some());
    assert_eq!(
        standing(&DesignKey::of(&st), Some(&held)),
        Standing::Current,
        "the held design again, at a higher generation"
    );
}

/// `admit` and `wait_end` for each state of the worker.
#[test]
fn an_admission_names_what_it_waits_for() {
    let mut st = editor_on(brilliant());
    edit_a_tier(&mut st);
    let held = held_of(&st);
    let now = DesignKey::of(&st);
    edit_a_tier(&mut st);
    let later = DesignKey::of(&st);
    let other = DesignKey::of(&editor_on(brilliant()));
    let mut state = State::default();
    state.serial = 4;
    state.held = Some(held);

    state.latest = Some(range_low(1.6));
    assert!(matches!(
        admit(&state, &now),
        Admission::Ready(range) if range.n_low == Some(1.6)
    ));
    assert!(matches!(
        admit(&state, &later),
        Admission::Wait(WaitFor::Solve)
    ));
    assert!(matches!(admit(&state, &other), Admission::Ended));
    assert_eq!(wait_end(&state, &other), WaitEnd::Superseded);

    state.latest = None;
    assert!(matches!(
        admit(&state, &now),
        Admission::Wait(WaitFor::Trace)
    ));

    state.failed_serial = Some(4);
    assert!(matches!(admit(&state, &now), Admission::Ended));
    assert_eq!(wait_end(&state, &now), WaitEnd::Failed);
    assert!(matches!(
        admit(&state, &later),
        Admission::Wait(WaitFor::Solve)
    ));

    state.failed_serial = Some(3);
    assert!(matches!(
        admit(&state, &now),
        Admission::Wait(WaitFor::Trace)
    ));

    state.held = None;
    assert!(matches!(admit(&state, &now), Admission::Ended));
    assert_eq!(wait_end(&state, &now), WaitEnd::Unsolved);
}

/// A waiter for an edit that is not solved yet is served by the solve that comes after a further
/// change of the range choice; a waiter of another document ends.
#[test]
fn an_edit_of_a_tier_waits_for_its_solve_and_takes_its_waiter_along() {
    let mut st = editor_on(brilliant());
    let mut state = State::default();
    state.serial = 1;
    state.held = Some(held_of(&st));
    state.latest = Some(range_low(1.6));
    let held_generation = st.current_generation();

    edit_a_tier(&mut st);
    let edited = DesignKey::of(&st);
    assert!(matches!(
        admit(&state, &edited),
        Admission::Wait(WaitFor::Solve)
    ));
    let other = DesignKey::of(&editor_on(brilliant()));
    state.waiting.push((edited, Box::new(|_, _| {})));
    state.waiting.push((other.clone(), Box::new(|_, _| {})));

    let before = st.current_design_id();
    choose_estimate(&mut st);
    state.carry_over(&before, &st.session);
    assert_eq!(state.waiting[0].0, DesignKey::of(&st));
    assert_eq!(state.waiting[1].0, other);
    let held = state.held.as_ref().expect("a design is held");
    assert!(!held.basis.describes(&st.current_design_id()));
    assert!(!held.basis.describes(&before));
    assert_eq!(held.generation, held_generation);

    state.held = Some(held_of(&st));
    state.serial = 2;
    state.latest = None;
    let waiting = std::mem::take(&mut state.waiting);
    let (keep, ended) = partition_waiters(waiting, state.held.as_ref());
    state.waiting = keep;
    assert_eq!(ended.len(), 1);
    assert_eq!(state.waiting.len(), 1);
    let served = take_settled(&mut state, 2, Some(&range_low(1.7))).expect("current");
    assert_eq!(served.len(), 1);
    assert!(state.waiting.is_empty());
    assert_eq!(
        state.latest.as_ref().and_then(|range| range.n_low),
        Some(1.7)
    );
}

/// `State::carry_over` carries the held design and the waiters of the design before, and nothing
/// else.
#[test]
fn the_range_is_carried_only_from_the_design_it_describes() {
    // The held design is the one before the choice.
    let mut st = editor_on(brilliant());
    let mut state = State::default();
    state.held = Some(held_of(&st));
    state
        .waiting
        .push((DesignKey::of(&st), Box::new(|_, _| {})));
    let before = st.current_design_id();
    choose_estimate(&mut st);
    state.carry_over(&before, &st.session);
    let held = state.held.as_ref().expect("a design is held");
    assert!(held.basis.describes(&st.current_design_id()));
    assert!(held.basis.describes(&before));
    assert_eq!(held.generation, st.current_generation());
    assert_eq!(state.waiting[0].0, DesignKey::of(&st));
    // A second call with the same arguments changes nothing.
    let once = held.basis.clone();
    state.carry_over(&before, &st.session);
    let held = state.held.as_ref().expect("a design is held");
    assert_eq!(held.basis, once);
    assert_eq!(held.generation, st.current_generation());

    // The held design is older than the one before the choice.
    let mut st = editor_on(brilliant());
    let mut state = State::default();
    state.held = Some(held_of(&st));
    let old = DesignKey::of(&st);
    let held_generation = st.current_generation();
    edit_a_tier(&mut st);
    state.waiting.push((old.clone(), Box::new(|_, _| {})));
    state
        .waiting
        .push((DesignKey::of(&st), Box::new(|_, _| {})));
    let before = st.current_design_id();
    choose_estimate(&mut st);
    state.carry_over(&before, &st.session);
    let held = state.held.as_ref().expect("a design is held");
    assert!(!held.basis.describes(&st.current_design_id()));
    assert_eq!(held.generation, held_generation);
    assert_eq!(state.waiting[0].0, old);
    assert_eq!(state.waiting[1].0, DesignKey::of(&st));

    // Nothing is held: only the waiter moves.
    let mut st = editor_on(brilliant());
    let mut state = State::default();
    state
        .waiting
        .push((DesignKey::of(&st), Box::new(|_, _| {})));
    let before = st.current_design_id();
    choose_estimate(&mut st);
    state.carry_over(&before, &st.session);
    assert!(state.held.is_none());
    assert_eq!(state.waiting[0].0, DesignKey::of(&st));
}

/// While a solve waits for its hand-over, an admission that waits for the solve reads as one that
/// waits for the trace; every other admission stays.
#[test]
fn a_solve_on_its_way_counts_as_a_trace_to_come() {
    let solve = || Admission::Wait(WaitFor::Solve);
    let trace = || Admission::Wait(WaitFor::Trace);
    assert!(matches!(
        while_landing(solve(), true),
        Admission::Wait(WaitFor::Trace)
    ));
    assert!(matches!(
        while_landing(solve(), false),
        Admission::Wait(WaitFor::Solve)
    ));
    assert!(matches!(
        while_landing(trace(), true),
        Admission::Wait(WaitFor::Trace)
    ));
    assert!(matches!(
        while_landing(Admission::Ended, true),
        Admission::Ended
    ));
    assert!(matches!(
        while_landing(Admission::Ready(range_low(1.6)), true),
        Admission::Ready(range) if range.n_low == Some(1.6)
    ));
}
