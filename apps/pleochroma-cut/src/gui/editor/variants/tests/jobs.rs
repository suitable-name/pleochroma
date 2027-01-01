//! How a job's answer comes home through `landing`, and the weak handle of the other views.

use super::{super::{VariantsHandle, jobs::landing}, deps_for_test};
use crate::gui::{background::Lost, editor::state::EditorState};
use std::{cell::RefCell, rc::Rc};

const WHAT: &str = "The variant could not be saved";

#[test]
fn an_answer_reaches_only_a_living_owner_and_a_lost_job_is_a_sentence() {
    let seen: Rc<RefCell<Vec<Result<u32, String>>>> = Rc::default();
    let owner = Rc::new(String::from("state"));
    let make = |owner: &Rc<String>| {
        let seen = Rc::clone(&seen);
        landing(owner, WHAT, move |(): &(), _: &Rc<String>, answer| {
            seen.borrow_mut().push(answer);
        })
    };
    let done = make(&owner);
    assert_eq!(Rc::strong_count(&owner), 1, "the owner is held weakly");
    done(&(), Ok(Ok(3)));
    make(&owner)(&(), Ok(Err("The library is full.".into())));
    make(&owner)(&(), Err(Lost::Panicked));
    make(&owner)(&(), Err(Lost::NotStarted("no thread".into())));
    make(&owner)(&(), Err(Lost::Closed));
    {
        let answers = seen.borrow();
        assert_eq!(answers.len(), 5);
        assert_eq!(answers[0], Ok(3));
        assert_eq!(answers[1], Err("The library is full.".to_owned()));
        assert_eq!(
            answers[2],
            Err(format!(
                "{WHAT}: the work stopped because of an internal error."
            ))
        );
        assert!(
            answers[3].as_ref().is_err_and(|reason| reason.starts_with(
                "The variant could not be saved: the worker thread could not be created (no thread)"
            )),
            "{:?}",
            answers[3]
        );
        assert_eq!(
            answers[4],
            Err(format!("{WHAT}: the work was stopped before it ended."))
        );
    }
    let late = make(&owner);
    drop(owner);
    late(&(), Ok(Ok(3)));
    assert_eq!(seen.borrow().len(), 5, "a released owner gets nothing");
}

#[test]
fn a_handle_of_no_window_reaches_no_state() {
    assert!(VariantsHandle::default().upgrade().is_none());
    let deps = deps_for_test(EditorState::fresh());
    let handle = VariantsHandle {
        deps: Rc::downgrade(&deps),
    };
    assert!(handle.upgrade().is_some());
    drop(deps);
    assert!(handle.upgrade().is_none());
}
