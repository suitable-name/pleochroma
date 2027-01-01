//! What the engine gets from the plain deny lists, and the settings every pass starts from.

use super::{
    COMMON_DENY, DenyField, DenyMatch, DenyRule, WHOLE_WINDOW_DENY, deny_rules, pleochroma_smoke,
};
use crate::harness_effects::denied::Denied;

#[test]
fn the_engine_gets_every_rule_as_written() {
    let rules = deny_rules(&[
        Denied { exact: true, label: "pair", why: "network" },
        Denied { exact: false, label: "delete", why: "destroys data" },
    ]);
    let read: Vec<_> = rules
        .iter()
        .map(|rule| (rule.field, rule.mode, rule.pattern.as_ref(), rule.reason.as_ref()))
        .collect();
    assert_eq!(
        read,
        [
            (DenyField::Label, DenyMatch::Exact, "pair", "network"),
            (DenyField::Label, DenyMatch::Contains, "delete", "destroys data"),
        ]
    );
    assert_eq!(deny_rules(&[]), [] as [DenyRule; 0]);

    let smoke = pleochroma_smoke("x");
    assert_eq!(smoke.deny.len(), COMMON_DENY.len() + WHOLE_WINDOW_DENY.len());
    assert_eq!(smoke.deny[0].pattern.as_ref(), COMMON_DENY[0].label);
}

#[test]
fn a_whole_window_pass_leaves_covered_controls_out() {
    let smoke = pleochroma_smoke("x");
    assert!(smoke.skip_blocked);
    assert_eq!(smoke.settle_ms, 60);
    assert!(!smoke.scope_may_close);
}
