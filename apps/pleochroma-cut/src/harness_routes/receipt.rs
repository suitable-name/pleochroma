//! Waiting for the event a success raises, with the app's refusal watched beside it.

use super::operator::Operator;
use crate::{harness_effects::route_rules::report_verdict, harness_privacy::Said, harness_support};
use std::time::Duration;

/// How long the app may still report the success after a refusal was seen: a design that opens
/// with a warning arrives a moment later.
const AFTER_REFUSAL: Duration = Duration::from_secs(2);

/// Whether the app reported `event` more than `before` times.
fn came(event: &str, before: usize) -> bool {
    harness_support::tutorial_event_count(event) > before
}

/// Waits until the app reported `event` more than `before` times, or `refused` gives its reason.
/// `what` names the action for the error.
pub(super) fn wait_reported(
    op: &mut dyn Operator,
    event: &str,
    before: usize,
    what: &str,
    refused: &mut dyn FnMut() -> Option<Said>,
) -> Result<(), String> {
    let limit = op.timeout();
    let mut reason = None;
    op.wait(limit, &mut || {
        if came(event, before) {
            return true;
        }
        reason = refused();
        reason.is_some()
    });
    if reason.is_some() && !came(event, before) {
        op.wait(AFTER_REFUSAL, &mut || came(event, before));
    }
    let reported = came(event, before);
    let reason = reason.map(|why| op.show(&why));
    report_verdict(what, reported, reason.as_deref())
}
