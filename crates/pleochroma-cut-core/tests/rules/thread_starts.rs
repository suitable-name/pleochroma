//! No shipped file of the crate starts a thread in a way that panics: `Scope::spawn` panics
//! when the system refuses a thread, so split calculations start theirs through
//! `pleochroma::share_out`.

use std::{collections::BTreeMap, path::Path};

use pleochroma_rules::{SourceText, problems, production_files, thread_starts};

/// The files that may start a thread, each with its reason.
const MAY_START: &[(&str, &str)] = &[(
    "src/rough_plan/parallel.rs",
    "a `Builder` whose refusal ends the plan or leaves fewer lanes",
)];

/// The features that only test builds turn on.
const OFF_FEATURES: &[&str] = &["test-fixtures"];

/// The thread starts of every shipped file that has some.
fn shipped_starts() -> BTreeMap<String, usize> {
    let files = production_files(Path::new(env!("CARGO_MANIFEST_DIR")), OFF_FEATURES)
        .unwrap_or_else(|error| panic!("cannot read the crate: {error}"));
    files
        .iter()
        .filter_map(|file| {
            let text = file
                .text()
                .unwrap_or_else(|| panic!("{} is not UTF-8", file.path));
            let source = SourceText::new(&file.path, text)?.without_test_items(OFF_FEATURES);
            let count = thread_starts(&source).len();
            (count > 0).then(|| (file.path.clone(), count))
        })
        .collect()
}

#[test]
fn a_split_calculation_starts_its_threads_through_the_helper() {
    let found = problems(&shipped_starts(), MAY_START);
    assert!(found.is_empty(), "{}", found.join("\n"));
}
