//! The deny lists against the labels of the `.slint` sources.

use pleochroma_cut_test_support::app_source;
use pleochroma_rules::{SlintTree, SourceText};

use super::{COMMON_DENY, Denied, WHOLE_WINDOW_DENY};

/// The bindings whose strings are the labels of controls.
const LABEL_BINDINGS: &[&str] = &[
    "text",
    "label",
    "labels",
    "title",
    "accessible-label",
    "reader-label",
    "access-label",
    "alabel",
    "primary-label",
    "secondary-label",
    "tertiary-label",
];

/// The longest text that counts as a label. A sentence of a hint that happens to hold a rule's
/// text must not keep the rule of a renamed button alive.
const LONGEST: usize = 40;

/// Whether `rule` denies a control labelled `label`, compared as the engine compares.
fn hits(rule: &Denied, label: &str) -> bool {
    let (label, pattern) = (label.to_lowercase(), rule.label.to_lowercase());
    if rule.exact {
        label == pattern
    } else {
        label.contains(&pattern)
    }
}

/// The label texts of one Slint file.
fn labels_of(source: &SourceText) -> Vec<String> {
    let tree = SlintTree::new(source);
    (0..tree.blocks().len())
        .flat_map(|id| tree.bindings(id))
        .filter(|binding| LABEL_BINDINGS.contains(&binding.name.as_str()))
        .filter_map(|binding| SourceText::new("value.slint", &binding.value))
        .flat_map(|value| value.literals())
        .map(|literal| literal.text)
        .filter(|text| text.chars().count() <= LONGEST)
        .collect()
}

/// The labels of the controls of the app and of the kit.
fn control_labels() -> Vec<String> {
    let mut sources = app_source::sources("ui", "slint");
    sources.extend(app_source::sources("../../crates/pleochroma-ui-kit/ui", "slint"));
    let labels: Vec<String> = sources.iter().flat_map(labels_of).collect();
    assert!(labels.len() >= 500, "only {} control labels were read", labels.len());
    labels
}

#[test]
fn every_deny_rule_names_a_control_that_exists() {
    let pair = Denied { exact: true, label: "pair", why: "network" };
    assert!(hits(&pair, "Pair"));
    assert!(!hits(&pair, "Pairing..."));
    let queue = Denied { exact: false, label: "start queue", why: "long job" };
    assert!(hits(&queue, "Start Queue"));

    let labels = control_labels();
    for wanted in ["Start Queue", "Files & Downloads"] {
        assert!(labels.iter().any(|label| label == wanted), "{wanted} was not read");
    }
    assert!(labels.iter().all(|label| label.chars().count() <= LONGEST));

    let unused: Vec<&str> = COMMON_DENY
        .iter()
        .chain(WHOLE_WINDOW_DENY)
        .filter(|rule| !labels.iter().any(|label| hits(rule, label)))
        .map(|rule| rule.label)
        .collect();
    assert_eq!(unused, [] as [&str; 0]);
}

#[test]
fn long_and_network_controls_are_denied_and_tabs_are_not() {
    let labels = control_labels();
    let denied = |list: &[Denied], label: &str| list.iter().any(|rule| hits(rule, label));
    let exists = |wanted: &str| labels.iter().any(|label| label == wanted);

    for label in [
        "Start Queue",
        "Full Render",
        "Quick (Solid)",
        "Quick (Ray-Traced)",
        "Redeem",
        "Mirror Library to Local",
        "Pair",
        "Start Export",
        "Export",
        "Test Connection",
        "Check Now",
        "Check Daily",
    ] {
        assert!(exists(label), "{label} is not on screen");
        assert!(denied(COMMON_DENY, label), "{label} is pressed");
    }
    for label in ["Generate", "Delete", "Discard", "Restore All"] {
        assert!(exists(label), "{label} is not on screen");
        assert!(!denied(COMMON_DENY, label), "{label} is left out of every pass");
        assert!(denied(WHOLE_WINDOW_DENY, label), "{label} is pressed by a window pass");
    }
    for label in [
        "Tiers",
        "Stone",
        "Lighting",
        "Render",
        "Files & Downloads",
        "Design",
        "Cutting Instructions",
    ] {
        assert!(exists(label), "{label} is not on screen");
        assert!(!denied(COMMON_DENY, label), "{label} is denied");
        assert!(!denied(WHOLE_WINDOW_DENY, label), "{label} is denied");
    }
}
