//! Source checks for the editor. The standard rules cover every crate root. Keep the
//! independent, exception-free checks for the handle files, cutting sheet and session.
//! The architectural checks read production code, including code after test items.

mod support;

use std::path::{Path, PathBuf};

use pleochroma_editor::crystal_axis::{AxisEditError, SECOND_AXIS_NOTE};
use pleochroma_rules::{AllowFile, Breach, FILE_LENGTH, LINT_ATTRIBUTE, Scan};

/// The files that carry a wording-rule term on purpose, one entry per file and term.
/// The banned words in tests are built with `concat!`, so no test line spells them; what is
/// left is the Greek-letter name of the middle ray of a biaxial crystal.
const WORDING_FILES: &[AllowFile] = &[
    greek("src/color_pattern/form.rs"),
    greek("src/material_editor/curves/tests.rs"),
    greek("src/material_reference/detail.rs"),
    greek("src/material_reference/detail/index.rs"),
    greek("src/material_reference/tests/detail.rs"),
];

/// The status word the Greek letter collides with, built so that this file does not hold it.
const BETA: &str = concat!("be", "ta");

const GREEK_REASON: &str = "The Greek-letter name of the middle ray (principal index) of a biaxial crystal, or a test label for it; not a release status.";

const fn greek(path: &'static str) -> AllowFile {
    AllowFile {
        path,
        rule: pleochroma_rules::WORDING,
        term: BETA,
        reason: GREEK_REASON,
    }
}

pleochroma_rules::path_attribute_test!(no_module_names_its_file_with_a_path_attribute);

/// A word of the files below `under` that looks like an id.
const fn tier_code(
    under: &'static str,
    words: &'static [&'static str],
) -> pleochroma_rules::RealNames {
    pleochroma_rules::RealNames {
        under,
        words,
        reason: "the code of a tier or of a weakness",
    }
}

/// What the rules for ids, history and names read in this crate.
const COMMENT_RULES: pleochroma_rules::CommentRules = pleochroma_rules::CommentRules {
    dirs: &[],
    names: &[
        tier_code("src/explore_view/", &["S1", "S11"]),
        tier_code("src/session/relations.rs", &["C3"]),
        tier_code("src/view_model/", &["G1"]),
        tier_code("src/raw_text/tests/", &["C2"]),
        pleochroma_rules::RealNames {
            under: "src/ri_range.rs",
            words: &["N0"],
            reason: "the refractive index in the name of a key",
        },
    ],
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

#[test]
fn the_editor_follows_all_standard_rules() {
    check_standard(Path::new(env!("CARGO_MANIFEST_DIR")), WORDING_FILES);
}

/// No source, lesson text or test of the editor doubts the export.
#[test]
fn no_text_of_the_editor_calls_the_gcs_export_unfinished() {
    pleochroma_rules::assert_gcs_export_is_finished(&Scan::standard(Path::new(env!(
        "CARGO_MANIFEST_DIR"
    ))));
}

/// The standard rules of the crate below `root`, with the file-scope exceptions `files`. The
/// synthetic crates of the guard tests pass none: an entry of [`WORDING_FILES`] matches no
/// breach there.
fn check_standard(root: &Path, files: &[AllowFile]) {
    let breaches = Scan::standard(root)
        .forbid_path_attribute()
        .check()
        .expect("all editor sources can be read");
    pleochroma_rules::assert_breaches_allowed_in_files(&breaches, &[], files);
}

/// The lines of `source` that open a `#[cfg(test)] use` item, with their 1-based line
/// numbers: an attribute line `#[cfg(test)]` directly followed by a line starting a `use`
/// item.
fn test_only_uses(source: &str) -> Vec<(usize, &str)> {
    let lines: Vec<&str> = source.lines().collect();
    lines
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| {
            let next = pair[1].trim_start();
            pair[0].trim() == "#[cfg(test)]"
                && (next.starts_with("use ") || next.starts_with("pub use "))
        })
        .map(|(index, pair)| (index + 1, pair[1].trim()))
        .collect()
}

/// Production modules carry no test-only import: the sweep's test files import what they
/// use from the sweep and its test support themselves.
#[test]
fn the_sweep_module_carries_no_test_only_use() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let source =
        std::fs::read_to_string(root.join("src/sweep.rs")).expect("the sweep module is readable");
    assert_eq!(
        test_only_uses(&source),
        Vec::<(usize, &str)>::new(),
        "src/sweep.rs has no #[cfg(test)] use: its test files import what they use"
    );
    assert_eq!(
        test_only_uses("#[cfg(test)]\nuse x;\n").len(),
        1,
        "a test-only import is detected"
    );
    assert_eq!(
        test_only_uses("#[cfg(test)]\nmod tests;\n"),
        [] as [(usize, &str); 0]
    );
}

#[test]
fn the_handle_sheet_and_offset_files_hold_no_lint_attribute() {
    let mut scan = Scan::new(Path::new(env!("CARGO_MANIFEST_DIR")));
    for &file in support::STRICT_LINT_FILES {
        scan = scan.file(file);
    }
    let breaches: Vec<Breach> = scan
        .check()
        .expect("the crate sources can be read")
        .into_iter()
        .filter(|breach| breach.rule == LINT_ATTRIBUTE)
        .collect();
    pleochroma_rules::assert_breaches_allowed(&breaches, &[]);
}

#[test]
fn the_cut_sheet_folder_has_no_lint_attribute_and_no_file_over_the_limit() {
    let breaches: Vec<Breach> = Scan::new(Path::new(env!("CARGO_MANIFEST_DIR")))
        .dir("src/cut_sheet")
        .check()
        .expect("the sheet sources can be read")
        .into_iter()
        .filter(|breach| breach.rule == LINT_ATTRIBUTE || breach.rule == FILE_LENGTH)
        .collect();
    pleochroma_rules::assert_breaches_allowed(&breaches, &[]);
}

#[test]
fn the_session_folder_has_no_file_over_the_limit() {
    let breaches: Vec<Breach> = Scan::new(Path::new(env!("CARGO_MANIFEST_DIR")))
        .dir("src/session")
        .check()
        .expect("the session sources can be read")
        .into_iter()
        .filter(|breach| breach.rule == FILE_LENGTH)
        .collect();
    pleochroma_rules::assert_breaches_allowed(&breaches, &[]);
}

#[test]
fn the_crate_has_one_tier_helper() {
    support::fixtures::check(Path::new(env!("CARGO_MANIFEST_DIR")));
}

#[test]
fn production_respects_the_editor_host_contract() {
    support::contract();
}

/// The validity code uses the same girdle-angle test as the solver.
#[test]
fn the_retarget_validity_code_asks_is_girdle_angle_and_keeps_no_threshold_copy() {
    support::validity();
}

/// The sheet's one call prepares its rows, drawing, scale and carat weight from one solid.
/// Measuring the rough and checking the fit would do extra work for two figures.
#[test]
fn the_sheet_layout_builds_no_whole_yield_report() {
    support::sheet();
}

/// Each refresh shares a single walk. The separate snap action solves its own design.
#[test]
fn the_verdict_and_the_view_model_do_not_build_a_walk_per_question() {
    support::refresh();
}

/// The module names declared by lines of the form `<prefix><name>;` in `source`.
fn declared_modules<'a>(source: &'a str, prefix: &str) -> Vec<&'a str> {
    source
        .lines()
        .filter_map(|line| {
            let name = line.trim().strip_prefix(prefix)?.strip_suffix(';')?;
            (!name.is_empty()
                && name
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '_'))
            .then_some(name)
        })
        .collect()
}

/// The modules declared in `source` whose link `` [`name`] `` is missing from its leading
/// `//!` module doc.
fn modules_without_doc_link<'a>(source: &'a str, prefix: &str) -> Vec<&'a str> {
    let doc: Vec<&str> = source
        .lines()
        .take_while(|line| line.starts_with("//!"))
        .collect();
    declared_modules(source, prefix)
        .into_iter()
        .filter(|module| {
            let link = format!("[`{module}`]");
            !doc.iter().any(|line| line.contains(&link))
        })
        .collect()
}

/// The view-model module doc names every module it declares, and the test module doc names
/// every test module.
#[test]
fn the_view_model_doc_names_every_module() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for (relative, prefix) in [
        ("src/view_model/mod.rs", "pub mod "),
        ("src/view_model/tests/mod.rs", "mod "),
    ] {
        let source = std::fs::read_to_string(root.join(relative))
            .unwrap_or_else(|error| panic!("{relative} is readable: {error}"));
        let modules = declared_modules(&source, prefix);
        assert!(!modules.is_empty(), "{relative} declares modules");
        assert_eq!(
            modules_without_doc_link(&source, prefix),
            Vec::<&str>::new(),
            "{relative}: the module doc names every declared module"
        );
    }

    let source = std::fs::read_to_string(root.join("src/view_model/mod.rs"))
        .expect("the view model module is readable");
    let without = source.replace("[`ri_hint`]", "ri_hint");
    assert_eq!(
        modules_without_doc_link(&without, "pub mod "),
        vec!["ri_hint"],
        "a module link removed from the doc is detected"
    );
}

/// Every `.rs` file below `dir`, in a stable order.
fn rust_sources(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut pending = vec![dir.to_path_buf()];
    let mut files = Vec::new();
    while let Some(folder) = pending.pop() {
        let entries = std::fs::read_dir(&folder)
            .unwrap_or_else(|error| panic!("{} is readable: {error}", folder.display()));
        for entry in entries {
            let path = entry.expect("a readable directory entry").path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension() == Some(std::ffi::OsStr::new("rs")) {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

// Pin the editor's limit independently of the shared scanner.
const FILE_LINE_LIMIT: usize = 800;

fn physical_line_count(source: &[u8]) -> usize {
    source.split_inclusive(|&byte| byte == b'\n').count()
}

fn editor_rust_files_over_the_limit(root: &Path) -> Vec<(PathBuf, usize)> {
    let mut over_limit = Vec::new();
    for directory in ["src", "tests", "benches"] {
        let files = rust_sources(&root.join(directory));
        assert!(!files.is_empty(), "{directory} has Rust files");
        for file in files {
            let bytes = std::fs::read(&file)
                .unwrap_or_else(|error| panic!("{} is readable: {error}", file.display()));
            let lines = physical_line_count(&bytes);
            if lines > FILE_LINE_LIMIT {
                let relative = file.strip_prefix(root).expect("editor source path");
                over_limit.push((relative.to_path_buf(), lines));
            }
        }
    }
    over_limit
}

#[test]
fn editor_rust_files_fit_the_physical_line_limit() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let over_limit = editor_rust_files_over_the_limit(root);
    assert!(
        over_limit.is_empty(),
        "Rust files over {FILE_LINE_LIMIT} physical lines\n{over_limit:#?}"
    );
}

/// The doc-comment lines of `source` that name a desktop or browser internal path or Slint
/// file, with their 1-based line numbers.
fn app_internal_doc_lines(source: &str) -> Vec<(usize, &str)> {
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| {
            let trimmed = line.trim_start();
            trimmed.starts_with("//!") || trimmed.starts_with("///")
        })
        .filter(|(_, line)| {
            [".slint", "view::", "auto_solve::", "EditorView"]
                .iter()
                .any(|needle| line.contains(needle))
        })
        .map(|(index, line)| (index + 1, line))
        .collect()
}

/// Doc comments under `src/view_model` describe callers by role: none names an app-internal
/// path or a Slint file.
#[test]
fn view_model_docs_name_no_app_internal_paths() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/view_model");
    let files = rust_sources(&root);
    assert!(files.len() > 10, "the view-model sources are scanned");
    let mut found = Vec::new();
    for file in &files {
        let source = std::fs::read_to_string(file)
            .unwrap_or_else(|error| panic!("{} is readable: {error}", file.display()));
        for (line, text) in app_internal_doc_lines(&source) {
            found.push(format!("{}:{line}: {text}", file.display()));
        }
    }
    assert!(
        found.is_empty(),
        "app-internal names in view-model docs: {found:#?}"
    );
    assert_eq!(
        app_internal_doc_lines("/// see `view::panel`\nfn x() {}\n").len(),
        1,
        "an app path in a doc line is detected"
    );
}

/// The `include_str!` paths of `source` that walk above the crate root, with their 1-based
/// line numbers. `relative_file` is the source's path relative to the crate root.
fn include_paths_leaving_crate(relative_file: &Path, source: &str) -> Vec<(usize, String)> {
    let depth = relative_file
        .parent()
        .map_or(0, |parent| parent.components().count());
    source
        .lines()
        .enumerate()
        .filter_map(|(index, line)| {
            const START: &str = "include_str!(\"";
            let start = line.find(START)? + START.len();
            let rest = &line[start..];
            let end = rest.find('"')?;
            let path = &rest[..end];
            let mut level = depth;
            let mut leaves = false;
            for component in Path::new(path).components() {
                match component {
                    std::path::Component::RootDir | std::path::Component::Prefix(_) => {
                        leaves = true;
                        break;
                    }
                    std::path::Component::ParentDir => {
                        if level == 0 {
                            leaves = true;
                            break;
                        }
                        level -= 1;
                    }
                    _ => {}
                }
            }
            if leaves {
                Some((index + 1, path.to_string()))
            } else {
                None
            }
        })
        .collect()
}

/// The one include that may leave the crate directory: the owner's own Pentalume Sapphire
/// fixture, an earlier girdle-level state kept in `pleochroma-cut-core`. It is not a
/// third-party published design, so the design-library rule does not apply to it.
const OWNER_FIXTURE_INCLUDE: &str =
    "../../../../pleochroma-cut-core/src/design/girdle_level/pentalume.asc";

/// No source below `src/` includes text from another crate's source tree, apart from the
/// owner's own earlier-state Pentalume fixture that pins the girdle-level reading: published
/// designs come from the design library at run time.
#[test]
fn no_test_reaches_into_another_crates_source_tree() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let files = rust_sources(&root.join("src"));
    assert!(files.len() > 10, "the crate sources are scanned");
    let mut found = Vec::new();
    for file in &files {
        let source = std::fs::read_to_string(file)
            .unwrap_or_else(|error| panic!("{} is readable: {error}", file.display()));
        let relative = file.strip_prefix(root).map_or(file.as_path(), |path| path);
        for (line, path) in include_paths_leaving_crate(relative, &source) {
            if path != OWNER_FIXTURE_INCLUDE {
                found.push(format!("{}:{line}: {path}", file.display()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "includes from outside the crate directory: {found:#?}"
    );
    let fixture_user = root.join("src/view_model/girdle_reading/tests.rs");
    let source = std::fs::read_to_string(&fixture_user)
        .unwrap_or_else(|error| panic!("{} is readable: {error}", fixture_user.display()));
    assert!(
        source.contains(OWNER_FIXTURE_INCLUDE),
        "the one allowed include is still used; drop the exception if not"
    );
    let below = Path::new("src/view_model/girdle_reading/tests.rs");
    assert_eq!(
        include_paths_leaving_crate(
            below,
            "const X: &str = include_str!(\"../../../../pleochroma-cut-core/src/x.asc\");\n"
        )
        .len(),
        1,
        "an include above the crate root is detected"
    );
    assert!(
        include_paths_leaving_crate(
            below,
            "const X: &str = include_str!(\"../yield_report.rs\");\n"
        )
        .is_empty(),
        "an include inside the crate is accepted"
    );
}

/// The history-wording phrase or ticket id in `line`, if it carries one: a phrase built
/// around `this fix` with `before` or `after` in front, or a ticket id (a `U`, digits and a
/// colon).
fn history_or_ticket_marker(line: &str) -> Option<&str> {
    let lower = line.to_ascii_lowercase();
    for phrase in [
        concat!("before ", "this fix"),
        concat!("after ", "this fix"),
    ] {
        if let Some(at) = lower.find(phrase) {
            return Some(&line[at..at + phrase.len()]);
        }
    }
    let bytes = line.as_bytes();
    for (index, &byte) in bytes.iter().enumerate() {
        if byte != b'U' {
            continue;
        }
        let starts_word =
            index == 0 || !bytes[index - 1].is_ascii_alphanumeric() && bytes[index - 1] != b'_';
        if !starts_word {
            continue;
        }
        let digits = index + 1;
        let mut end = digits;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        if end > digits && end < bytes.len() && bytes[end] == b':' {
            return Some(&line[index..=end]);
        }
    }
    None
}

/// View-model and material test sources carry no change history and no ticket ids.
#[test]
fn view_model_tests_carry_no_history_or_ticket_ids() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for directory in ["src/view_model", "src/material"] {
        let files = rust_sources(&root.join(directory));
        assert!(!files.is_empty(), "{directory} has sources");
        let mut found = Vec::new();
        for file in &files {
            let source = std::fs::read_to_string(file)
                .unwrap_or_else(|error| panic!("{} is readable: {error}", file.display()));
            for (index, line) in source.lines().enumerate() {
                if let Some(marker) = history_or_ticket_marker(line) {
                    found.push(format!("{}:{}: {marker}", file.display(), index + 1));
                }
            }
        }
        assert!(
            found.is_empty(),
            "history wording or ticket ids under {directory}: {found:#?}"
        );
    }
    let before = concat!("before ", "this fix");
    let after = concat!("after ", "this fix");
    let controls: [(String, Option<&str>); 4] = [
        (
            concat!("/// ", "U13", ": the closed-solid line").to_string(),
            Some(concat!("U", "13:")),
        ),
        (
            format!("assert!(ready, \"never offered {before}\");"),
            Some(before),
        ),
        (format!("/// {after} the row reads"), Some(after)),
        ("/// A quiet row".to_string(), None),
    ];
    for (line, expected) in &controls {
        assert_eq!(history_or_ticket_marker(line), *expected, "{line}");
    }
}

/// The crate doc at the top of `src/lib.rs` names every public module the crate declares.
#[test]
fn every_public_module_is_in_the_crate_doc() {
    let source = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs"))
        .expect("the crate root is readable");
    let modules = declared_modules(&source, "pub mod ");
    assert!(modules.len() > 30, "the crate declares its public modules");
    assert_eq!(
        modules_without_doc_link(&source, "pub mod "),
        Vec::<&str>::new(),
        "src/lib.rs: the crate doc names every public module"
    );
    let without = source.replace("[`live_deltas`]", "live_deltas");
    assert_eq!(
        modules_without_doc_link(&without, "pub mod "),
        vec!["live_deltas"],
        "a module link removed from the crate doc is detected"
    );
}

/// The length in bytes of a calendar date (`YYYY-MM-DD`) that starts at `start` in `bytes` as
/// a whole token, if one does.
fn calendar_date_at(bytes: &[u8], start: usize) -> Option<usize> {
    let digit = |index: usize| bytes.get(index).is_some_and(u8::is_ascii_digit);
    let after = start + 10;
    if start > 0 && (bytes[start - 1].is_ascii_digit() || bytes[start - 1] == b'-') {
        return None;
    }
    if bytes.get(after).is_some_and(u8::is_ascii_digit) {
        return None;
    }
    let shape = (start..start + 4).all(digit)
        && bytes.get(start + 4) == Some(&b'-')
        && (start + 5..start + 7).all(digit)
        && bytes.get(start + 7) == Some(&b'-')
        && (start + 8..start + 10).all(digit);
    shape.then_some(10)
}

/// The date (`YYYY-MM-DD`) or the words "server time" the comment of `line` carries (the text
/// after `//`), if any.
fn census_date_marker(line: &str) -> Option<&str> {
    let (_, comment) = line.split_once("//")?;
    let time = concat!("server", " time");
    if let Some(at) = comment.find(time) {
        return Some(&comment[at..at + time.len()]);
    }
    let bytes = comment.as_bytes();
    (0..bytes.len()).find_map(|start| {
        let len = calendar_date_at(bytes, start)?;
        Some(&comment[start..start + len])
    })
}

/// Comments below `src/retarget` state what the code does, not when a measurement ran: none
/// carries a calendar date or a clock reading.
#[test]
fn no_comment_carries_a_census_date() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let files = rust_sources(&root.join("src/retarget"));
    assert!(!files.is_empty(), "src/retarget has sources");
    let mut found = Vec::new();
    for file in &files {
        let source = std::fs::read_to_string(file)
            .unwrap_or_else(|error| panic!("{} is readable: {error}", file.display()));
        for (index, line) in source.lines().enumerate() {
            if let Some(marker) = census_date_marker(line) {
                found.push(format!("{}:{}: {marker}", file.display(), index + 1));
            }
        }
    }
    assert!(
        found.is_empty(),
        "a census date or server time in a retarget comment: {found:#?}"
    );
    let date = concat!("2026", "-11", "-27");
    let time = concat!("server", " time");
    for (line, expected) in [
        (
            concat!("/// Measured on ", "2026", "-11", "-27", ", 10:53"),
            Some(date),
        ),
        (concat!("// seen at ", "server", " time"), Some(time)),
        (
            "/// The girdle was thickened by 5 % so its corners keep it",
            None,
        ),
        ("let span = 1 - 2 - 3; // a subtraction, not a date", None),
    ] {
        assert_eq!(census_date_marker(line), expected, "{line}");
    }
}

/// The files of `sources` whose text contains `literal`.
fn files_naming_crystal_text(sources: &[(PathBuf, String)], literal: &str) -> Vec<PathBuf> {
    sources
        .iter()
        .filter(|(_, text)| text.contains(literal))
        .map(|(path, _)| path.clone())
        .collect()
}

/// A path with `/` separators between its components.
fn crystal_rule_path(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Every root that shows the shared stone texts: the editor crate, the three front ends with
/// their cores, and the text crate.
const CRYSTAL_AXIS_RULE_ROOTS: [&str; 7] = [
    "crates/pleochroma-editor",
    "crates/pleochroma-web-core",
    "apps/pleochroma-web",
    "crates/pleochroma-text",
    "apps/pleochroma-cut",
    "crates/pleochroma-mobile-core",
    "apps/pleochroma-mobile-android",
];

/// The Crystal Axis texts have one home: the note under the controls and the three refusal
/// sentences are spelled in exactly one `.rs` file of all front ends and their cores, the
/// editor's `crystal_axis` module. Fails when a front end or a lesson keeps its own copy.
#[test]
fn the_crystal_axis_texts_have_one_home() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut sources = Vec::new();
    for folder in CRYSTAL_AXIS_RULE_ROOTS {
        let start = root.join(folder);
        assert!(start.is_dir(), "{} exists", start.display());
        for path in rust_sources(&start) {
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("{} is readable: {error}", path.display()));
            sources.push((path, text));
        }
    }
    assert!(
        sources.len() > 100,
        "the scan read only {} sources",
        sources.len()
    );
    let texts = [
        ("note", SECOND_AXIS_NOTE),
        ("no axis", AxisEditError::NoAxis.message()),
        ("no width", AxisEditError::NoWidth.message()),
        ("unavailable", AxisEditError::Unavailable.message()),
    ];
    for (what, literal) in texts {
        let owners = files_naming_crystal_text(&sources, literal);
        let names: Vec<String> = owners.iter().map(|path| crystal_rule_path(path)).collect();
        assert_eq!(
            owners.len(),
            1,
            "the {what} text {literal:?} is spelled in {} files: {names:#?}",
            owners.len()
        );
        assert!(
            crystal_rule_path(&owners[0]).ends_with("crates/pleochroma-editor/src/crystal_axis.rs"),
            "the {what} text {literal:?} lives in {}",
            crystal_rule_path(&owners[0])
        );
    }
    // A second file that spells a text is detected.
    let duplicate = vec![
        (
            PathBuf::from("a.rs"),
            format!("const TEXT: &str = \"{SECOND_AXIS_NOTE}\";"),
        ),
        (
            PathBuf::from("b.rs"),
            format!("fn text() -> String {{ \"{SECOND_AXIS_NOTE}\".to_owned() }}"),
        ),
    ];
    assert_eq!(
        files_naming_crystal_text(&duplicate, SECOND_AXIS_NOTE).len(),
        2
    );
}

/// The Inclusions note has one home: the Cat's-Eye Silk note is spelled in exactly one `.rs`
/// file of all front ends and their cores, the editor's `inclusions` module. Fails when a
/// front end keeps its own copy.
#[test]
fn the_inclusion_notes_have_one_home() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut sources = Vec::new();
    for folder in CRYSTAL_AXIS_RULE_ROOTS {
        let start = root.join(folder);
        assert!(start.is_dir(), "{} exists", start.display());
        for path in rust_sources(&start) {
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("{} is readable: {error}", path.display()));
            sources.push((path, text));
        }
    }
    assert!(
        sources.len() > 100,
        "the scan read only {} sources",
        sources.len()
    );
    let note = pleochroma_editor::inclusions::NEEDS_SECOND_AXIS_NOTE;
    let owners = files_naming_crystal_text(&sources, note);
    let names: Vec<String> = owners.iter().map(|path| crystal_rule_path(path)).collect();
    assert_eq!(
        owners.len(),
        1,
        "the Cat's-Eye Silk note {note:?} is spelled in {} files: {names:#?}",
        owners.len()
    );
    assert!(
        crystal_rule_path(&owners[0]).ends_with("crates/pleochroma-editor/src/inclusions.rs"),
        "the Cat's-Eye Silk note lives in {}",
        crystal_rule_path(&owners[0])
    );
    // A second file that spells the note is detected.
    let duplicate = vec![
        (
            PathBuf::from("a.rs"),
            format!("const NOTE: &str = \"{note}\";"),
        ),
        (
            PathBuf::from("b.rs"),
            format!("fn note() -> String {{ \"{note}\".to_owned() }}"),
        ),
    ];
    assert_eq!(files_naming_crystal_text(&duplicate, note).len(), 2);
}
