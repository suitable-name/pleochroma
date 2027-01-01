//! Whether a form of the Variants view may open.

use super::super::actions::form_refusal;

#[test]
fn a_form_opens_only_when_nothing_runs_and_the_view_can_show_it() {
    const BUSY: &str = "Wait a moment. The last action is still being worked out.";
    for (busy, advanced, refusal) in [
        (false, true, None),
        (false, false, Some("Switch to the Advanced interface first.")),
        (true, true, Some(BUSY)),
        (true, false, Some(BUSY)),
    ] {
        assert_eq!(
            form_refusal(busy, advanced).as_deref(),
            refusal,
            "busy {busy}, advanced {advanced}"
        );
    }
}
