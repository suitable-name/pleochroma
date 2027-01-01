//! The folder of the build machine stays out of a shipped program, and no click asks the disk
//! for a folder.

use pleochroma_cut_test_support::app_source::{production_sources, source};
use pleochroma_rules::{SourceText, flat};

const EXTERNAL_LINKS: &str = "src/gui/external_links.rs";
const SOURCE_FOLDER: &str = "CARGO_MANIFEST_DIR";
const MANUAL_CONSTANT: &str = "const CHECKOUT_MANUAL:";
const CHECKOUT_FALLBACK: &str = r#"
const CHECKOUT_MANUAL: Option<&str> = if cfg!(any(test, debug_assertions, feature = "ui-harness")) {
    Some(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/manual/README.md"))
} else {
    None
};
"#;

/// The calls that ask the disk.
const DISK_CALLS: &[&str] = &[".is_dir()", ".is_file()", ".exists()", "create_dir_all("];

/// The click handlers that open a folder, each with the file it stands in.
const HANDLERS: &[(&str, &str)] = &[
    (EXTERNAL_LINKS, "on_open_exports_folder("),
    (EXTERNAL_LINKS, "on_reveal_last_saved_path("),
    ("src/gui/preferences/path_cache.rs", "on_open_path_cache_folder("),
    ("src/gui/help/viewer.rs", "on_open_manual_files("),
    ("src/gui/render_jobs/controller/commands.rs", "fn show_result("),
];

/// Count all references and any outside the exact guarded checkout manual fallback.
fn folder_uses(source: &SourceText) -> (usize, usize) {
    let view = source.code_and_strings();
    let found = view.matches(SOURCE_FOLDER).count();
    // Only the declaration at a real code line can qualify. The entire expression matters:
    // a broader condition, a path after it, or a path in the else branch cannot pass.
    let limited = source.path() == EXTERNAL_LINKS
        && source
            .code()
            .lines()
            .position(|line| line.trim_start().starts_with(MANUAL_CONSTANT))
            .is_some_and(|start| {
                let item: Vec<_> = view.lines().skip(start).collect();
                flat(&item.join(" ")).starts_with(&flat(CHECKOUT_FALLBACK))
            });
    (found, found.saturating_sub(usize::from(limited)))
}

fn disk_calls(code: &str) -> Vec<&'static str> {
    DISK_CALLS
        .iter()
        .copied()
        .filter(|call| code.contains(call))
        .collect()
}

#[test]
fn no_shipped_code_holds_the_folder_of_the_build_machine() {
    for (path, text, expected) in [
        (EXTERNAL_LINKS, CHECKOUT_FALLBACK.to_owned(), (1, 0)),
        ("sample.rs", CHECKOUT_FALLBACK.to_owned(), (1, 1)),
        (EXTERNAL_LINKS, CHECKOUT_FALLBACK.replace("ui-harness", "normal-release"), (1, 1)),
        (EXTERNAL_LINKS, CHECKOUT_FALLBACK.replace(")) {", ")) || true {"), (1, 1)),
        (
            EXTERNAL_LINKS,
            CHECKOUT_FALLBACK
                .replace(")) {\n    Some", ")) {\n    None\n} else {\n    Some")
                .replace("\n} else {\n    None\n};", "\n};"),
            (1, 1),
        ),
        (
            EXTERNAL_LINKS,
            format!("{CHECKOUT_FALLBACK}const LEAK: &str = env!(\"CARGO_MANIFEST_DIR\");"),
            (2, 1),
        ),
        (EXTERNAL_LINKS, format!("// {CHECKOUT_FALLBACK:?}"), (0, 0)),
    ] {
        let sample = SourceText::new(path, &text).expect("read sample");
        assert_eq!(folder_uses(&sample), expected, "{text}");
    }

    let found: Vec<(String, (usize, usize))> = production_sources()
        .iter()
        .map(|file| (file.path().to_owned(), folder_uses(file)))
        .filter(|(_, uses)| uses.0 > 0)
        .collect();
    assert_eq!(found, [(EXTERNAL_LINKS.to_owned(), (1, 0))]);
}

#[test]
fn no_click_asks_the_disk_for_a_folder() {
    assert_eq!(
        disk_calls("if a.is_dir() || b.exists() {}"),
        [".is_dir()", ".exists()"]
    );
    assert_eq!(disk_calls("first_exports_folder(&chosen)"), [] as [&str; 0]);

    let callers: Vec<String> = production_sources()
        .iter()
        .filter(|file| file.path() != EXTERNAL_LINKS && file.code().contains("open_local_path("))
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(callers, [] as [String; 0]);

    for &(path, head) in HANDLERS {
        let body = source(path)
            .block_after(head)
            .unwrap_or_else(|| panic!("{path}: no single block behind `{head}`"));
        assert_eq!(disk_calls(&body), [] as [&str; 0], "{path}: {head}");
    }
}
