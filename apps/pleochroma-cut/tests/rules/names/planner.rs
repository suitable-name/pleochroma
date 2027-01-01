//! The order of the parts of a file of the Rough Planner, what the tests of its mesh import
//! call, how its tests come by an opened plan, the words for a layout, the comments of its
//! saved plans and where the tests of the plan file stand.

use crate::settle;
use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::SourceText;

/// `line` without a leading `pub` or `pub(..)`.
fn without_visibility(line: &str) -> &str {
    let Some(rest) = line.strip_prefix("pub") else {
        return line;
    };
    let rest = rest
        .strip_prefix('(')
        .and_then(|scoped| scoped.split_once(')'))
        .map_or(rest, |(_, after)| after);
    rest.trim_start()
}

/// The lines at column 0 of `code` that stand in the wrong place: a `use` after the first item
/// and anything after `mod tests;`.
fn order_faults(code: &str) -> Vec<String> {
    let mut faults = Vec::new();
    let mut item_seen = false;
    let mut tests_seen = false;
    for line in code
        .lines()
        .filter(|line| line.starts_with(|c: char| !c.is_whitespace()))
    {
        let item = without_visibility(line);
        if tests_seen || (item_seen && item.starts_with("use ")) {
            faults.push(line.to_owned());
        }
        item_seen |= ["fn ", "struct ", "enum ", "impl ", "impl<"]
            .iter()
            .any(|kind| item.starts_with(kind));
        tests_seen |= item.starts_with("mod tests;");
    }
    faults
}

/// Whether `ch` can stand in a name.
fn in_name(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// The name of each `fn name(` in `code`, in the order of the text.
fn function_names(code: &str) -> Vec<&str> {
    code.match_indices("fn ")
        .filter(|&(at, _)| !code[..at].ends_with(in_name))
        .filter_map(|(at, found)| {
            let rest = &code[at + found.len()..];
            let end = rest.find(|ch: char| !in_name(ch))?;
            (end > 0 && rest[end..].starts_with('(')).then(|| &rest[..end])
        })
        .collect()
}

/// The functions `code` defines before its test module, without `mesh_base_of`, which only
/// wraps the core.
fn own_functions(code: &str) -> Vec<&str> {
    let product = code
        .split_once("mod tests")
        .map_or(code, |(before, _)| before);
    function_names(product)
        .into_iter()
        .filter(|name| *name != "mesh_base_of")
        .collect()
}

/// Whether `body` calls the function `name`; a method of the same name is another one.
fn calls(body: &str, name: &str) -> bool {
    body.match_indices(&format!("{name}("))
        .any(|(at, _)| !body[..at].ends_with(|ch: char| in_name(ch) || ch == '.'))
}

/// The `#[test]` functions of `file` that call none of the functions the file defines.
fn tests_of_another_crate(file: &SourceText) -> Vec<String> {
    let code = file.code();
    let own = own_functions(&code);
    code.split("#[test]")
        .skip(1)
        .filter_map(|after| function_names(after).first().copied())
        .filter(|test| {
            let body = settle::body(file, &format!("fn {test}(")).unwrap_or_default();
            !own.iter().any(|name| calls(&body, name))
        })
        .map(str::to_owned)
        .collect()
}

#[test]
fn every_test_of_the_import_calls_the_import() {
    let sample = "fn import_file() {}\nfn mesh_base_of() {}\nmod tests {\n\
                  #[test]\nfn core_only() { parse_obj_mesh(text); }\n\
                  #[test]\nfn wrapper_only() { mesh_base_of(text); }\n\
                  #[test]\nfn calls_it() { import_file(host); }\n}\n";
    let sample = SourceText::new("a.rs", sample).expect("a Rust sample");
    assert_eq!(
        tests_of_another_crate(&sample),
        ["core_only", "wrapper_only"]
    );

    let file = source("src/gui/rough_plan/obj_import.rs");
    let code = file.code();
    let own = own_functions(&code);
    for name in [
        "scan_from_file",
        "read_bytes_with",
        "read_bounded",
        "check_file_size",
        "import_file",
    ] {
        assert!(own.contains(&name), "{name} is not among {own:?}");
    }
    assert_eq!(tests_of_another_crate(&file), [] as [String; 0]);
}

/// The planner's `to_i32` turns an index into the number a window shows; no window of the
/// Locate folder has a copy of it.
#[test]
fn no_window_converts_an_index_by_itself() {
    let files = sources("src/gui/rough_plan/locate", "rs");
    assert!(!files.is_empty());
    for file in files {
        assert!(
            !file.code().contains("fn index_to_i32"),
            "{} converts an index by itself",
            file.path()
        );
    }
}

/// The stored shapes of an opened plan are bound in one place, and no test of saving writes
/// the source of a session by hand.
#[test]
fn no_test_imitates_an_opened_plan() {
    let built: Vec<String> = production_sources()
        .iter()
        .filter(|file| file.path().starts_with("src/gui/rough_plan"))
        .flat_map(|file| crate::hits("OPENED_PLAN", file, &["LoadedFingerprints {"]))
        .filter(|hit| !hit.text.starts_with("struct LoadedFingerprints"))
        .map(|hit| hit.path)
        .collect();
    assert_eq!(built, ["src/gui/rough_plan/saved/open.rs"]);

    for name in [
        "tests_replace.rs",
        "tests_save.rs",
        "tests_open.rs",
        "tests_handlers.rs",
    ] {
        let file = source(&format!("src/gui/rough_plan/saved/{name}"));
        for form in ["saved.source = Some(", "saved.loaded = Some("] {
            let found = crate::hits("OPENED_PLAN", &file, &[form]);
            assert!(found.is_empty(), "{name} writes `{form}`");
        }
    }
}

/// The number of functions of `code` that are compiled for tests only.
fn test_only_functions(code: &str) -> usize {
    let flat = pleochroma_rules::flat(code);
    flat.match_indices("#[cfg(test)]")
        .filter(|&(at, form)| {
            let after = flat[at + form.len()..].trim_start();
            after.starts_with("pub") && without_visibility(after).starts_with("fn ")
        })
        .count()
}

/// The tests of the saved plans run the code that ships: no test-only function stands in the
/// files of the table and of the stone choices, and the library offers no replacement by name.
#[test]
fn no_production_file_of_the_saved_plans_has_test_functions() {
    assert_eq!(test_only_functions("#[cfg(test)]\npub fn a() {}"), 1);
    assert_eq!(
        test_only_functions("#[cfg(test)]\npub(super) fn a() {}"),
        1
    );
    assert_eq!(test_only_functions("#[cfg(test)]\nmod tests;"), 0);

    for name in ["store.rs", "stone_choices.rs"] {
        let file = source(&format!("src/gui/rough_plan/saved/{name}"));
        assert_eq!(test_only_functions(&file.code()), 0, "{name}");
    }
    let removed = concat!("replace_saved_rough_", "plans_named");
    let vault = sources("../../crates/pleochroma-vault/src", "rs");
    let found: Vec<String> = production_sources()
        .iter()
        .chain(&vault)
        .filter(|file| file.code().contains(removed))
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(found, Vec::<String>::new());
}

/// Sentences that call a layout of the planner by another word.
const RESULT_PHRASES: [&str; 13] = [
    "unsaved result",
    "results to save",
    "results on screen",
    "of result #",
    "these results",
    "this result",
    "the results changed",
    "preparing the results",
    "show the results",
    "format the results",
    "the results it is producing",
    "on a result",
    "result {} cannot be read",
];

/// The entries of [`RESULT_PHRASES`] that stand in a text of `source`.
fn result_phrases(source: &SourceText) -> Vec<&'static str> {
    let texts: Vec<String> = source
        .literals()
        .into_iter()
        .map(|literal| literal.text.to_lowercase())
        .collect();
    RESULT_PHRASES
        .iter()
        .copied()
        .filter(|phrase| texts.iter().any(|text| text.contains(phrase)))
        .collect()
}

#[test]
fn no_text_of_the_planner_calls_a_layout_a_result() {
    let sample = |text: &str| {
        result_phrases(&SourceText::new("a.rs", text).expect("a Rust sample"))
    };
    assert_eq!(
        sample("const A: &str = \"These results have no rough color.\";"),
        ["these results"]
    );
    assert_eq!(
        sample("const A: &str = \"stone 2 of result #1\";"),
        ["of result #"]
    );
    assert_eq!(
        sample("const A: &str = \"opening stone {} of result {} (design #{})\";"),
        [] as [&str; 0]
    );
    assert_eq!(sample("// these results\n"), [] as [&str; 0]);

    let shipped = production_sources().into_iter().filter(|file| {
        let path = file.path();
        path.starts_with("src/gui/rough_plan/")
            || path == concat!("src/gui/rough_col", "our/preview.rs")
            || path.starts_with(concat!("src/gui/rough_col", "our/preview/"))
    });
    let shared = sources("../../crates/pleochroma-editor/src/rough_planner", "rs")
        .into_iter()
        .filter(|file| !file.path().ends_with("tests.rs"))
        .map(|file| file.without_test_items(&[]));
    let files: Vec<SourceText> = shipped
        .chain(sources("ui/components/rough_planner", "slint"))
        .chain(shared)
        .collect();
    assert!(files.len() >= 20, "only {} files were read", files.len());
    for file in &files {
        assert_eq!(result_phrases(file), [] as [&str; 0], "{}", file.path());
    }
}

/// The number of step numbers in `text`: a capital F, a digit, a dot and a digit in a row.
fn step_numbers(text: &str) -> usize {
    text.as_bytes()
        .windows(4)
        .filter(|window| {
            matches!(window, [b'F', whole, b'.', part]
                if whole.is_ascii_digit() && part.is_ascii_digit())
        })
        .count()
}

#[test]
fn no_comment_of_the_saved_plans_has_a_step_number() {
    assert_eq!(step_numbers("F4.7: x"), 1);
    assert_eq!(step_numbers("(F1.1)"), 1);
    assert_eq!(step_numbers("F16.0 mm"), 0);
    assert_eq!(step_numbers("0.7"), 0);

    for file in sources("src/gui/rough_plan/saved", "rs") {
        let found: usize = file
            .comments()
            .iter()
            .map(|comment| step_numbers(&comment.text))
            .sum();
        assert_eq!(found, 0, "{}", file.path());
    }
}

/// The tests of the plan file stand in the crate that owns the format, and no file of the
/// format is over the length limit (the app's own length rule does not read that crate).
#[test]
fn the_format_tests_stand_beside_the_format() {
    let app = sources("src/gui/rough_plan/saved", "rs");
    for gone in [
        "saved/tests.rs",
        "saved/tests_checks.rs",
        "saved/tests_analytic_inclusions.rs",
    ] {
        assert!(
            !app.iter().any(|file| file.path().ends_with(gone)),
            "{gone} is in the app"
        );
    }
    let core = sources("../../crates/pleochroma-cut-core/src/rough_plan/saved", "rs");
    for file in &core {
        assert!(file.text().lines().count() <= 800, "{}", file.path());
    }
    assert!(
        core.iter()
            .any(|file| file.path().ends_with("saved/tests/refusals.rs"))
    );
}

#[test]
fn the_color_link_starts_with_its_imports_and_ends_with_its_tests() {
    let late_use = "use a::B;\n\nfn f() {}\n\nuse c::D;\n";
    assert_eq!(order_faults(late_use).len(), 1);
    let after_tests = "use a::B;\n\n#[cfg(test)]\nmod tests;\npub(super) fn g() {}\n";
    assert_eq!(order_faults(after_tests).len(), 1);
    let ordered = "use a::B;\n\npub(in crate::gui) fn f() {}\n\n#[cfg(test)]\nmod tests;\n";
    assert_eq!(order_faults(ordered), [] as [String; 0]);

    let file = source(concat!("src/gui/rough_plan/col", "our_link.rs"));
    assert_eq!(order_faults(&file.code()), [] as [String; 0]);
}
