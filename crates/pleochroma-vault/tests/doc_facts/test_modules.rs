//! The list of test modules, pinned against the text it is about.

const SQLITE_TESTS_MOD: &str = include_str!("../../src/db/sqlite/tests/mod.rs");

/// Every module that `db/sqlite/tests/mod.rs` declares has a bullet in the doc
/// list at the top of that file, so a module added later without a bullet fails here.
#[test]
fn every_sqlite_test_module_has_a_bullet_in_the_doc_list() {
    let doc: String = SQLITE_TESTS_MOD
        .lines()
        .filter(|line| line.starts_with("//!"))
        .collect::<Vec<_>>()
        .join("\n");
    let modules: Vec<&str> = SQLITE_TESTS_MOD
        .lines()
        .filter_map(|line| {
            let rest = line
                .strip_prefix("pub mod ")
                .or_else(|| line.strip_prefix("mod "))?;
            rest.strip_suffix(';')
        })
        .collect();
    assert!(
        modules.len() > 30,
        "the module declarations were not found ({} read)",
        modules.len()
    );
    let missing: Vec<&&str> = modules
        .iter()
        .filter(|name| !doc.contains(&format!("[`{name}`]")))
        .collect();
    assert!(
        missing.is_empty(),
        "modules with no bullet in the doc list of tests/mod.rs: {missing:?}"
    );
}
