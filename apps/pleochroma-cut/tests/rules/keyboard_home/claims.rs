//! No text field claims the keyboard by hand: the runtime says where it stands.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{SourceText, flat};

/// The names with which a text field once claimed the keyboard, or asked for it back.
const CLAIM_NAMES: [&str; 6] = [
    concat!("Focus", "Model"),
    concat!("claim_", "probe"),
    concat!("claim_", "serial"),
    concat!("restore_focus_", "pulse"),
    concat!("focus_", "main"),
    concat!("text_", "focus"),
];

/// The claim names `source` uses as whole identifiers, in code. Slint reads `-` as `_`.
fn claim_names(source: &SourceText) -> Vec<&'static str> {
    let mut code = source.code().replace('-', "_");
    // A Rust module may be named after what it tests: its name in a declaration or before a
    // path is no claim. A module name starts in lower case; a type before a path is a use.
    for name in CLAIM_NAMES.iter().filter(|name| name.starts_with(char::is_lowercase)) {
        for module in [format!("mod {name};"), format!("{name}::")] {
            code = code.replace(&module, "");
        }
    }
    // The landing place of a solver run keeps a field of this name for what the runtime says.
    let landing = source.path().contains("solve_actions/optimize_outcome");
    CLAIM_NAMES
        .into_iter()
        .filter(|&name| !(landing && name == concat!("text_", "focus")))
        .filter(|&name| {
            code.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
                .any(|word| word == name)
        })
        .collect()
}

#[test]
fn no_field_claims_the_keyboard_on_the_desktop() {
    let files = sources("ui", "slint")
        .into_iter()
        .chain(sources("src", "rs"))
        .chain(sources("tests", "rs"));
    let found: Vec<_> = files
        .flat_map(|file| {
            claim_names(&file)
                .into_iter()
                .map(move |name| format!("{}: {name}", file.path()))
        })
        .collect();
    assert!(found.is_empty(), "{found:?}");
    let model = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/models/focus.slint");
    assert!(!model.exists(), "the claim model is still there");

    // What stays of the branches that once read a claim asks the runtime.
    let (path, condition) = (
        "ui/components/editor_tier_table/tier_angle_cell.slint",
        "if TierCellEdit.fresh || !KeyboardModel.typing() {",
    );
    assert!(flat(&source(path).code()).contains(condition), "{path}: {condition}");

    let sample = SourceText::new(
        "sample.slint",
        concat!("Focus", "Model.report(); // ", "claim_", "serial"),
    )
    .expect("a Slint sample");
    assert_eq!(claim_names(&sample), [concat!("Focus", "Model")]);
    let longer = SourceText::new("sample.rs", concat!("claim_", "probe_for_test();"))
        .expect("a Rust sample");
    assert_eq!(claim_names(&longer), [] as [&str; 0]);
    let module = SourceText::new(
        "mod.rs",
        concat!("mod text_", "focus;\nfn f() { text_", "focus::scenarios(); }"),
    )
    .expect("a Rust sample");
    assert_eq!(claim_names(&module), [] as [&str; 0]);
    let read = SourceText::new("read.rs", concat!("fn f() { model.text_", "focus = true; }"))
        .expect("a Rust sample");
    assert_eq!(claim_names(&read), [concat!("text_", "focus")]);
    let path = SourceText::new("path.rs", concat!("fn f() { Focus", "Model::get(&ui); }"))
        .expect("a Rust sample");
    assert_eq!(claim_names(&path), [concat!("Focus", "Model")]);
}
