//! The rule editor of the planner reads the rules in place and keeps its list.

use pleochroma_cut_test_support::app_source::source;

/// A sync neither copies the rules of the plan nor builds a new kind list.
#[test]
fn a_sync_copies_no_rules() {
    // The unit tests of the file copy the rules to compare them, so only the shipped part counts.
    let code = source("src/gui/rough_plan/axis/rules.rs")
        .without_test_items(&[])
        .code();
    for form in ["overrides.clone()", "ModelRc::new"] {
        assert!(!code.contains(form), "rules.rs holds {form}");
    }
}
