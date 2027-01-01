//! The list of given-up names that the whole workspace shares.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::{Breach, FORBIDDEN_NAMES, forbidden_names};

use super::NAMES;

/// The app reads the names of the whole workspace from the shared list and has no copy of one.
#[test]
fn the_app_reads_the_shared_list_of_names() {
    let shared: Vec<&str> = FORBIDDEN_NAMES.iter().map(|name| name.form).collect();
    assert_eq!(shared.len(), 1, "{shared:?}");
    assert!(
        NAMES.iter().all(|name| !shared.contains(&name.form)),
        "the app has a copy of a shared name"
    );
    let text = format!("// the {}", shared[0]);
    assert_eq!(forbidden_names("a.rs", &text, FORBIDDEN_NAMES).len(), 1);
    assert_eq!(forbidden_names("a.rs", &text, NAMES), [] as [Breach; 0]);
    let rules = source("tests/rules/main.rs").code();
    assert!(rules.contains("FORBIDDEN_NAMES"));
}
