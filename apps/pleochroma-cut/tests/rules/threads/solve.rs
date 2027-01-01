//! The banner of the background solve has no thread: the solve starts one and no more.

use pleochroma_cut_test_support::app_source::{production_sources, sources};

use super::thread_names;

#[test]
fn a_solve_starts_one_thread() {
    // Put together here, so that this file does not hold it.
    let banner_thread = concat!("\"solve-", "progress\"");
    for folder in ["src/", "tests/"] {
        for file in sources(folder, "rs") {
            assert!(!file.code_and_strings().contains(banner_thread), "{}", file.path());
        }
    }
    let started: Vec<String> = production_sources()
        .iter()
        .filter(|file| file.path().starts_with("src/gui/editor/auto_solve/"))
        .flat_map(thread_names)
        .collect();
    assert_eq!(started, ["solve-background"]);
}
