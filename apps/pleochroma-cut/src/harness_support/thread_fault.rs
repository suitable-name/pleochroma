//! Refuses the next start of a named worker while its fault guard is armed.
//!
//! The UI harness shares refusals across the process. Unit tests keep a separate store for
//! each arming thread.

use super::fault_guard::{ArmedFault, OneShot};

#[cfg(not(test))]
fn refusals() -> &'static OneShot<&'static str> {
    static REFUSED: OneShot<&'static str> = OneShot::new();
    &REFUSED
}

#[cfg(test)]
fn refusals() -> &'static OneShot<&'static str> {
    thread_local! {
        static REFUSED: &'static OneShot<&'static str> = Box::leak(Box::new(OneShot::new()));
    }
    REFUSED.with(|refusals| *refusals)
}

/// Makes the next start of the worker thread `name` fail.
///
/// The guard disarms a refusal that no start reached and reports it. In a unit test, only the
/// arming test's thread can consume the refusal.
pub fn refuse_next_thread(name: &'static str) -> ArmedFault {
    refusals().arm(name, format!("the refused start of the thread {name:?}"))
}

/// Consumes the fault armed by [`refuse_next_thread`] when it matches `name`.
pub fn take_thread_refusal(name: &str) -> bool {
    refusals().take_if(|armed| *armed == name).is_some()
}

#[cfg(test)]
mod tests {
    use super::{refusals, refuse_next_thread, take_thread_refusal};
    use crate::harness_support::fault_guard::take_unreached;
    use std::{sync::{Barrier, mpsc}, thread};

    #[test]
    fn two_tests_that_refuse_the_same_name_do_not_see_each_other() {
        let phase = Barrier::new(2);
        let armed = Barrier::new(3);
        let (send_fault, receive_fault) = mpsc::channel();
        let (send_dropped, receive_dropped) = mpsc::channel();

        let (main, a, b) = thread::scope(|scope| {
            let (phase, armed) = (&phase, &armed);
            let a = scope.spawn(move || {
                let fault = refuse_next_thread("twin");
                armed.wait();
                armed.wait();
                phase.wait();
                let first = take_thread_refusal("twin");
                let second = take_thread_refusal("twin");
                phase.wait();
                phase.wait();
                let reached = fault.reached();
                phase.wait();

                let unused = refuse_next_thread("twin");
                phase.wait();
                drop(unused);
                phase.wait();

                let fault = refuse_next_thread("twin");
                send_fault.send(fault).expect("the other thread receives the guard");
                receive_dropped.recv().expect("the other thread dropped the guard");
                let after_drop = take_thread_refusal("twin");
                let _ = take_unreached();
                (refusals(), first, second, reached, after_drop)
            });
            let b = scope.spawn(move || {
                let fault = refuse_next_thread("twin");
                armed.wait();
                armed.wait();
                phase.wait();
                phase.wait();
                let before = fault.reached();
                let first = take_thread_refusal("twin");
                let second = take_thread_refusal("twin");
                phase.wait();
                let reached = fault.reached();
                phase.wait();

                let second_fault = refuse_next_thread("twin");
                phase.wait();
                phase.wait();
                let after_other_drop = take_thread_refusal("twin");
                let second_reached = second_fault.reached();

                drop(receive_fault.recv().expect("a guard from the other thread"));
                send_dropped.send(()).expect("the arming thread is listening");
                (refusals(), before, first, second, reached, after_other_drop, second_reached)
            });
            armed.wait();
            let main = take_thread_refusal("twin");
            armed.wait();
            (main, a.join(), b.join())
        });

        let (a_store, a_first, a_second, a_reached, a_after_drop) = a.expect("first test thread");
        let (b_store, b_before, b_first, b_second, b_reached, b_other_drop, b_second_reached) =
            b.expect("second test thread");
        assert!(!std::ptr::eq(a_store, b_store));
        assert!(!main);
        assert_eq!((a_first, a_second, a_reached, a_after_drop), (true, false, true, false));
        assert_eq!(
            (b_before, b_first, b_second, b_reached, b_other_drop, b_second_reached),
            (false, true, false, true, true, true)
        );

        let first = refuse_next_thread("twin");
        let second = refuse_next_thread("twin");
        assert!(take_thread_refusal("twin"));
        assert!(first.reached());
        assert!(!second.reached());
        assert!(take_thread_refusal("twin"));
        assert!(second.reached());
        assert!(!take_thread_refusal("twin"));
    }

    #[test]
    fn a_refused_thread_is_refused_once_and_only_by_its_name() {
        let fault = refuse_next_thread("t21-a");
        assert!(!take_thread_refusal("t21-b"));
        let other_thread = thread::spawn(|| take_thread_refusal("t21-a"));
        assert!(matches!(other_thread.join(), Ok(false)));
        assert!(take_thread_refusal("t21-a"));
        assert!(!take_thread_refusal("t21-a"));
        assert!(fault.reached());

        let fault = refuse_next_thread("t21-c");
        drop(fault);
        assert!(!take_thread_refusal("t21-c"));
        assert_eq!(
            take_unreached(),
            ["the refused start of the thread \"t21-c\""]
        );
    }
}
