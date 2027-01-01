//! The ends of the trace job: what its answer lands as, how it starts, and what its cache keeps.

use super::*;
use pleochroma_cut_ui_units::on_ui_thread;
use std::{cell::RefCell, rc::Rc};

#[test]
fn the_answer_of_a_trace_becomes_a_landing() {
    let lost = landing_of(Err(Lost::NotStarted("x".into())));
    assert!(matches!(lost, (None, Storing::NotAsked)));
    let panicked = landing_of(Err(Lost::Panicked));
    assert!(matches!(panicked, (None, Storing::NotAsked)));
    assert!(matches!(landing_of(Ok(None)), (None, Storing::NotAsked)));

    let unsaved = landing_of(Ok(Some((range_low(1.6), Storing::NotAsked))));
    assert!(matches!(unsaved, (Some(_), Storing::NotAsked)));
    let stored = landing_of(Ok(Some((range_low(1.6), Storing::Stored))));
    assert!(matches!(stored, (Some(_), Storing::Stored)));
    let refused = landing_of(Ok(Some((range_low(1.6), Storing::Refused(STORE_FAILED)))));
    assert!(matches!(
        refused,
        (Some(_), Storing::Refused(sentence))
            if sentence == "The RI range could not be stored in the library."
    ));
}

#[test]
fn a_changed_library_design_is_named_as_one() {
    assert_eq!(
        ENTRY_CHANGED,
        "The RI range was not stored in the library: the design there was changed or removed \
         after this one was loaded or saved. Load it from the library again, or save it anew if \
         it is gone."
    );
}

#[test]
fn the_trace_starts_through_the_shared_helper() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let st = editor_on(brilliant());
        let snapshot = held_of(&st).snapshot;

        let fault = crate::harness_support::refuse_next_thread("ri-range");
        start(&ui.as_weak(), 1, Arc::clone(&snapshot));
        assert!(fault.reached());

        hold(&st, None);
        let told = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&told);
        STATE.with_mut(|state| {
            state.serial = 1;
            state.waiting.push((
                DesignKey::of(&st),
                Box::new(move |_, settled| {
                    let failed = matches!(settled, Settled::Ended(WaitEnd::Failed));
                    seen.borrow_mut().push(failed);
                }),
            ));
        });
        // What the job's landing calls after the loss.
        landed(&ui, 1, None);
        assert_eq!(*told.borrow(), [true]);
        assert_eq!(STATE.with(|state| state.failed_serial), Some(1));

        let gone = MainWindow::new().expect("the window is built").as_weak();
        let fault = crate::harness_support::refuse_next_thread("ri-range");
        start(&gone, 1, snapshot);
        assert!(!fault.reached(), "a closed window starts nothing");
        drop(fault);
    });
}

/// Nothing held is its own answer: the design has no solve, it was not replaced.
#[test]
fn a_wait_without_a_solved_design_ends_as_unsolved() {
    let st = editor_on(brilliant());
    let now = DesignKey::of(&st);
    let other = DesignKey::of(&editor_on(brilliant()));

    let empty = State::default();
    assert_eq!(wait_end(&empty, &now), WaitEnd::Unsolved);

    let mut replaced = State::default();
    replaced.held = Some(held_of(&st));
    assert_eq!(wait_end(&replaced, &other), WaitEnd::Superseded);

    let mut failed = State::default();
    failed.serial = 3;
    failed.failed_serial = Some(3);
    failed.held = Some(held_of(&st));
    assert_eq!(wait_end(&failed, &now), WaitEnd::Failed);

    assert_eq!(end_without_range(None), WaitEnd::Unsolved);
    assert_eq!(end_without_range(Some(&held_of(&st))), WaitEnd::Superseded);
}

#[test]
fn waiters_of_a_design_that_lost_its_solve_are_told_so() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let st = editor_on(brilliant());
        let told = Rc::new(RefCell::new(Vec::new()));
        let wait_for_now = || {
            let seen = Rc::clone(&told);
            STATE.with_mut(|state| {
                state.waiting.push((
                    DesignKey::of(&st),
                    Box::new(move |_, settled| {
                        let end = match settled {
                            Settled::Ended(end) => Some(end),
                            Settled::Ready(_) => None,
                        };
                        seen.borrow_mut().push(end);
                    }),
                ));
            });
        };

        hold(&st, None);
        wait_for_now();
        design_cleared(&ui);
        assert_eq!(*told.borrow(), [Some(WaitEnd::Unsolved)]);

        wait_for_now();
        let another = held_of(&editor_on(brilliant()));
        STATE.with_mut(|state| state.held = Some(another));
        design_changed(&ui);
        assert_eq!(
            *told.borrow(),
            [Some(WaitEnd::Unsolved), Some(WaitEnd::Superseded)]
        );
        crate::gui::window_local::release_all();
    });
}

#[test]
fn an_index_within_a_ten_thousandth_takes_the_cached_range() {
    let design = brilliant();
    let solved = design.solve().expect("every tier is pinned");
    let trace_at = |n0| {
        trace(&design, &solved, n0, None, &AtomicBool::new(false))
            .expect("traced")
            .0
    };
    // No other test traces at these indices: the cache is one for the whole test program.
    let first = trace_at(1.913_70);
    let second = trace_at(1.913_72);
    let third = trace_at(1.913_9);
    assert!(Arc::ptr_eq(&first, &second));
    assert!(!Arc::ptr_eq(&first, &third));
}
