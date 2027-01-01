//! What the module doc of the editor's file code states.

use pleochroma_cut_test_support::app_source;
use pleochroma_rules::module_doc;

const MAP: &str = "src/gui/editor/native_io/mod.rs";

/// The names `doc` links as [`name`], sorted.
fn linked_names(doc: &str) -> Vec<&str> {
    let mut names: Vec<&str> = doc
        .split("[`")
        .skip(1)
        .filter_map(|rest| rest.split_once("`]").map(|(name, _)| name))
        .collect();
    names.sort_unstable();
    names
}

/// The module a `mod name;` line declares, with or without a visibility.
fn declared_module(line: &str) -> Option<&str> {
    let (visibility, name) = line.trim().strip_suffix(';')?.rsplit_once("mod ")?;
    (visibility.is_empty() || visibility.starts_with("pub")).then_some(name)
}

#[test]
fn the_module_map_names_every_module() {
    let source = app_source::source(MAP);
    let doc = module_doc(source.text()).expect("the file has a module doc");
    let code = source.without_test_items(&[]).code();
    let mut modules: Vec<&str> = code.lines().filter_map(declared_module).collect();
    modules.sort_unstable();
    assert_eq!(linked_names(&doc), modules);
}
