//! Reading the lists of known breaches for the tests of the manual's chapters.

use pleochroma_cut_test_support::app_source::app_root;
use pleochroma_rules::Scan;

/// The rows of every known-breach list whose file is one of `pages`.
///
/// Panics when the lists cannot be read or there is none.
pub fn listed_rows(pages: &[&str]) -> Vec<String> {
    const FOLDER: &str = "tests/rules/known";
    let lists = Scan::new(app_root())
        .dir(FOLDER)
        .with_extensions(&["tsv"])
        .walk()
        .unwrap_or_else(|error| panic!("{FOLDER}: {error}"));
    assert!(!lists.is_empty(), "no list in {FOLDER}");
    lists
        .iter()
        .flat_map(|list| {
            let text = list
                .text()
                .unwrap_or_else(|| panic!("{} is not UTF-8", list.path));
            rows_for(text, pages)
        })
        .collect()
}

/// The rows of a known-breach list whose file is one of `pages`.
pub fn rows_for(list: &str, pages: &[&str]) -> Vec<String> {
    list.lines()
        .filter(|line| {
            line.split_once('\t')
                .is_some_and(|(file, _)| pages.contains(&file))
        })
        .map(ToOwned::to_owned)
        .collect()
}
