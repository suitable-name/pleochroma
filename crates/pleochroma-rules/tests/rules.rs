//! The rules test of this crate: its own source tree is held to the rules it checks.

use std::path::Path;

#[test]
fn source_tree_follows_the_rules() {
    pleochroma_rules::assert_crate_clean(Path::new(env!("CARGO_MANIFEST_DIR")), &[]);
}

pleochroma_rules::path_attribute_test!(no_module_names_its_file_with_a_path_attribute);

/// What the rules for ids, history and names read in this crate.
const COMMENT_RULES: pleochroma_rules::CommentRules = pleochroma_rules::CommentRules {
    dirs: &[],
    names: &[],
    stays: &[],
    ids: ("", 0),
    history: ("", 0),
    forbidden: ("", 0),
};

/// No comment, test name or file name carries the id of a board, no comment tells history and
/// none holds a name that is given up.
#[test]
fn comments_and_names_carry_no_ids_and_no_history() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    pleochroma_rules::assert_comment_rules(base, &COMMENT_RULES);
}

/// The crate names whose versions are checked.
const NAMES: [&str; 5] = ["wgpu-hal", "wgpu-core", "wgpu_hal", "wgpu", "naga"];

/// The places in `text` where one of [`NAMES`] is followed by a version whose major is not
/// `major` (`name 30`, `name-30`, `name@30.0.1`, `name = "30"`).
fn other_majors(text: &str, major: &str) -> Vec<String> {
    let mut found = Vec::new();
    for name in NAMES {
        for (at, _) in text.match_indices(name) {
            let part_of_a_word = text[..at]
                .chars()
                .next_back()
                .is_some_and(|before| before.is_alphanumeric() || before == '_' || before == '-');
            if part_of_a_word {
                continue;
            }
            let rest = &text[at + name.len()..];
            let after = rest.trim_start_matches([' ', '-', '@', '=', '"', 'v']);
            if after.len() == rest.len() {
                continue;
            }
            let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
            if !digits.is_empty() && digits != major {
                found.push(format!("{name} {digits}"));
            }
        }
    }
    found
}

/// The major of the wgpu version in the root manifest (`wgpu = { version = "31.0.1", ..`).
fn root_wgpu_major(workspace: &Path) -> String {
    let manifest =
        std::fs::read_to_string(workspace.join("Cargo.toml")).expect("the root manifest");
    let line = manifest
        .lines()
        .find(|line| line.starts_with("wgpu = {"))
        .expect("the root manifest names wgpu");
    let version = line
        .split("version = \"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("the wgpu line names a version");
    version
        .split('.')
        .next()
        .expect("a version has a major")
        .to_owned()
}

/// Files that hold old version texts on purpose: path samples of a log filter, and the
/// standalone numerical lockfile checks, which resolve their own older major.
const SAMPLE_FILES: [&str; 3] = [
    "apps/pleochroma-mobile-android/src/tracer_layer.rs",
    concat!("apps/pleochroma-train", "er/src/build_drift_tests.rs"),
    concat!("apps/pleochroma-train", "er/src/provenance.rs"),
];

/// No text names a wgpu, wgpu-hal, wgpu-core or naga version of another major than the
/// root manifest's wgpu (a comment about the old major after a bump is a wrong fact).
#[test]
fn no_text_names_a_wgpu_or_naga_version_of_another_major() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let major = root_wgpu_major(&workspace);
    let wrong = if major == "30" { "29" } else { "30" };
    // A sample per pattern, so a pattern that matches nothing cannot pass unnoticed.
    for name in NAMES {
        for sample in [
            format!("a {name} {wrong}.0.1 text"),
            format!("{name}-{wrong}"),
            format!("{name}@{wrong}"),
            format!("{name} = \"{wrong}\""),
        ] {
            assert_eq!(other_majors(&sample, &major).len(), 1, "{sample}");
        }
        assert_eq!(
            other_majors(&format!("a {name} {major}.0.1"), &major),
            [] as [String; 0]
        );
    }
    assert_eq!(
        other_majors("wgpu-types 27 and naga_oil 0.1", &major),
        [] as [String; 0]
    );

    let mut scanned = 0;
    let mut offenders = Vec::new();
    for dir in ["crates", "apps"] {
        let files = pleochroma_rules::Scan::new(&workspace)
            .dir(dir)
            .with_extensions(&["rs", "toml", "md"])
            .walk()
            .expect("the workspace sources are readable");
        assert!(!files.is_empty(), "no sources found in {dir}");
        for file in files {
            let path = file.path.as_str();
            if path.split('/').any(|part| part == "vendor") {
                continue;
            }
            let Some(text) = file.text() else {
                continue;
            };
            scanned += 1;
            if SAMPLE_FILES.contains(&path) {
                continue;
            }
            for hit in other_majors(text, &major) {
                offenders.push(format!("{path}: {hit}"));
            }
        }
    }
    assert!(scanned > 1000, "the scan read {scanned} files");
    assert!(
        offenders.is_empty(),
        "texts that name another wgpu major than {major}: {offenders:#?}"
    );
}
