//! Refuses the next showing of a named window while its fault guard is armed.
//!
//! The UI harness shares refusals across the process. Unit tests keep a separate store for
//! each arming thread, so a test never takes the refusal of another one.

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

/// Makes the next showing of a window of the type `name` (`"CompareWindow"`) fail once.
///
/// In a unit test, only the arming test's thread can consume the refusal.
pub fn refuse_next_window(name: &'static str) -> ArmedFault {
    refusals().arm(name, format!("the refused window {name:?}"))
}

/// Consumes the fault armed by [`refuse_next_window`] when it matches `name`.
pub fn take_window_refusal(name: &str) -> bool {
    refusals().take_if(|armed| *armed == name).is_some()
}

#[cfg(test)]
mod tests {
    use super::{refuse_next_window, take_window_refusal};
    use crate::harness_support::fault_guard::take_unreached;

    #[test]
    fn a_refused_window_is_one_refusal() {
        let fault = refuse_next_window("CompareWindow");
        assert!(!take_window_refusal("HelpWindow"));
        assert!(take_window_refusal("CompareWindow"));
        assert!(!take_window_refusal("CompareWindow"));
        assert!(fault.reached());

        drop(refuse_next_window("CompareWindow"));
        assert!(!take_window_refusal("CompareWindow"));
        assert_eq!(take_unreached(), ["the refused window \"CompareWindow\""]);
    }
}
