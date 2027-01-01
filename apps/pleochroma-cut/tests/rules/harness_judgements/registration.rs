//! Every scenario file is registered, and every scenario name stands once.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{SourceText, squeezed};

use super::sample;

const SCENARIOS: &str = "tests/ui_harness/scenarios";

/// Whether `code` holds `call` as a whole path, not as the end of a longer name.
fn called(code: &str, call: &str) -> bool {
    code.match_indices(call).any(|(at, _)| {
        !code[..at].ends_with(|before: char| before.is_ascii_alphanumeric() || before == '_')
    })
}

/// The files with a `pub fn scenarios(` or a `pub fn pieces(` that `mod_code` never calls.
///
/// `files` are `(stem, code)` pairs.
fn unregistered(mod_code: &str, files: &[(String, String)]) -> Vec<String> {
    let calls = squeezed(mod_code);
    files
        .iter()
        .filter(|(stem, code)| {
            (code.contains("pub fn scenarios(") || code.contains("pub fn pieces("))
                && !["scenarios", "pieces"]
                    .iter()
                    .any(|function| called(&calls, &format!("{stem}::{function}(")))
        })
        .map(|(stem, _)| stem.clone())
        .collect()
}

/// The names of the `Scenario { name: ".." }` literals of a file.
fn scenario_names(source: &SourceText) -> Vec<String> {
    let mut from = 0;
    source
        .literals()
        .into_iter()
        .filter_map(|literal| {
            let before = squeezed(&source.code_in(from..literal.span.start));
            from = literal.span.end;
            before.ends_with("Scenario{name:").then_some(literal.text)
        })
        .collect()
}

#[test]
fn the_same_scenarios_are_registered_after_the_split() {
    let entry = |stem: &str, code: &str| (stem.to_owned(), code.to_owned());
    let samples = [
        entry("a", "pub fn scenarios() -> Vec<Scenario> {}"),
        entry("b", "pub fn pieces() -> Vec<Piece> {}"),
        entry("c", "fn helper() {}"),
    ];
    let one = "all.extend(a::scenarios().into_iter());";
    assert_eq!(unregistered(one, &samples), ["b"]);
    assert_eq!(
        unregistered(&format!("{one} b\n::pieces()"), &samples),
        [] as [String; 0]
    );
    assert_eq!(unregistered("", &samples), ["a", "b"]);

    let two = "Scenario { name: \"x\", seed: s, run: r }, Scenario {\nname: \"y\",";
    assert_eq!(scenario_names(&sample("a.rs", two)), ["x", "y"]);
    assert_eq!(
        scenario_names(&sample("a.rs", "// Scenario { name: \"z\" }")),
        [] as [String; 0]
    );

    let files = sources(SCENARIOS, "rs");
    let direct: Vec<(String, String)> = files
        .iter()
        .filter_map(|source| {
            let name = source.path().strip_prefix(SCENARIOS)?.strip_prefix('/')?;
            let stem = name.strip_suffix(".rs")?;
            (!stem.contains('/') && stem != "mod").then(|| (stem.to_owned(), source.code()))
        })
        .collect();
    let registry = source(&format!("{SCENARIOS}/mod.rs")).code();
    assert_eq!(unregistered(&registry, &direct), [] as [String; 0]);

    let mut names: Vec<String> = files.iter().flat_map(scenario_names).collect();
    names.sort();
    let twice: Vec<&String> = names
        .windows(2)
        .filter(|pair| pair[0] == pair[1])
        .map(|pair| &pair[0])
        .collect();
    assert_eq!(twice, [] as [&String; 0]);
    for wanted in [
        "raw_text_revert_asks",
        "raw_text_close_while_check_pending",
        "raw_text_valid_edit_dismissal_routes",
        "raw_text_header_close_and_stale_verdict",
        "figures_fold_follows_the_preference",
        "text_focus_keeps_the_design_keys",
    ] {
        assert!(names.iter().any(|found| found == wanted), "{wanted}");
    }
    let prefixed: Vec<&String> = names
        .iter()
        .filter(|name| name.starts_with("modal_navigation_"))
        .collect();
    assert_eq!(prefixed, [] as [&String; 0]);
}
