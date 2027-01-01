//! The length of the search test files.

/// The search tests, with their bulk and display tests in `tests/search/`, stay within the 800
/// line limit per file.
#[test]
fn the_search_test_files_stay_within_the_file_length_limit() {
    let files = [
        (
            "tests/search.rs",
            include_str!("../../src/db/sqlite/tests/search.rs"),
        ),
        (
            "tests/search/bulk.rs",
            include_str!("../../src/db/sqlite/tests/search/bulk.rs"),
        ),
        (
            "tests/search/display.rs",
            include_str!("../../src/db/sqlite/tests/search/display.rs"),
        ),
    ];
    for (name, text) in files {
        let lines = text.lines().count();
        assert!(lines <= 800, "{name} has {lines} lines, the limit is 800");
    }
}
