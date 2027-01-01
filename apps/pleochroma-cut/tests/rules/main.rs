//! Whole-app source-tree rules, with one module per topic.

use std::{path::Path, sync::OnceLock};

use pleochroma_rules::{
    Breach, ENCODING, FILE_LENGTH, FORBIDDEN_NAMES, LINT_ATTRIBUTE, LINTS_TABLE, PATH_ATTRIBUTE,
    Rules, Scan, SourceFile, SourceText, UNWIRED_FILE, WORDING, assert_breaches_allowed,
    british_forms, check_source, doc_comment_wording, forbidden_names, history, work_item_ids,
};

mod advanced_notes;
mod build_paths;
mod captions;
mod center_card;
mod child_processes;
mod colors;
mod compare_docs;
mod components;
mod controls;
mod cutting_mode;
mod design_files;
mod editor_state;
mod export_dialog;
mod export_notes;
mod exports;
mod field_bindings;
mod file_dialogs;
mod fonts;
mod guide_hooks;
mod guide_stage;
mod harness;
mod harness_contract;
mod harness_judgements;
mod harness_rows;
mod harness_scenarios;
mod help_buttons;
mod hint_facts;
mod history;
mod icons;
mod identity_pins;
mod import_comments;
mod imports;
mod keyboard_home;
mod known;
mod landing;
mod library_batches;
mod library_comments;
mod library_session;
mod library_rows;
mod lighting;
mod long_jobs;
mod manual;
mod margin_bar;
mod materials;
mod menus;
mod messages;
mod model_comments;
mod module_docs;
mod names;
mod one_writer;
mod preview_pictures;
mod paths_texts;
mod picture;
mod pins;
mod planner_questions;
mod preform_counts;
mod publishing;
mod raw_text;
mod readers;
mod render_controls;
mod render_job_writes;
mod render_queue;
mod retarget_tables;
mod rough_planner;
mod row_models;
mod saving;
mod scene_wire;
mod screens;
mod screenshot_run;
mod settings;
mod settings_model;
mod settle;
mod size_edits;
mod skips;
mod slint_globals;
mod solid_clicks;
mod spelling;
mod split_files;
mod start_order;
mod threads;
mod temp_folders;
mod test_names;
mod theme;
mod tier_numbers;
mod trial_hooks;
mod tune_view;
mod ui_inventory;
mod ui_units;
mod unread_properties;
mod vault_access;
mod video_harness;
mod video_routes;
mod window_theme;
mod window_thread;
mod wiring;
mod wording;

// No source file of the app (src, tests, examples, build script) or of its test support crate
// carries a `#[path]` attribute; the module tree follows the folder tree.
pleochroma_rules::path_attribute_test!(
    no_module_of_the_app_is_declared_with_a_path_attribute,
    "test-support"
);

const KIT_UI: &str = "../../crates/pleochroma-ui-kit/ui";
const KIT_SRC: &str = "../../crates/pleochroma-ui-kit/src";
const LENGTH_EXTENSIONS: &[&str] = &["rs", "slint", "md", "ps1", "py"];

pub struct App {
    pub files: Vec<SourceFile>,
    pub breaches: Vec<Breach>,
}

/// The scanned files of the app and their breaches, read once.
///
/// # Panics
///
/// Panics if the app or the UI kit cannot be read.
pub fn app() -> &'static App {
    static ALL: OnceLock<App> = OnceLock::new();
    ALL.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let scan = Scan::standard(root)
            .dir("ui")
            .dir("docs")
            .dir("scripts")
            .dir("test-support")
            .module_root("test-support/src/lib.rs")
            .module_root("test-support/ui-units/src/lib.rs")
            .module_root("test-support/ui-units/build.rs")
            .with_extensions(&["ps1", "py", "sh"])
            .length_extensions(LENGTH_EXTENSIONS);
        let mut files = scan.walk().unwrap_or_else(|error| panic!("cannot read the app: {error}"));
        let kit = Scan::new(root)
            .dir(KIT_UI)
            .dir(KIT_SRC)
            .length_extensions(LENGTH_EXTENSIONS)
            .walk()
            .unwrap_or_else(|error| panic!("cannot read the UI kit: {error}"));
        files.extend(kit);
        files.sort_by(|first, second| first.path.cmp(&second.path));
        let mut breaches: Vec<_> = files.iter().flat_map(|file| breaches_of(&file.path, &file.bytes)).collect();
        let wired = scan.check().unwrap_or_else(|error| panic!("cannot check app wiring: {error}"));
        breaches.extend(wired.into_iter().filter(|hit| hit.rule == UNWIRED_FILE));
        breaches.sort();
        App { files, breaches }
    })
}

/// Every per-file breach. The app-relative path determines which rules apply.
#[must_use]
pub fn breaches_of(path: &str, bytes: &[u8]) -> Vec<Breach> {
    let kit_dir = |dir| path.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/'));
    let kit_ui = kit_dir(KIT_UI);
    let kit = kit_ui || kit_dir(KIT_SRC);
    let docs = path.starts_with("docs/") || path == "README.md";
    let rules = Rules {
        length_extensions: LENGTH_EXTENSIONS,
        thread_spawn: false,
        path_attribute: true,
    };
    let mut hits = check_source(path, bytes, &rules);
    if kit || docs {
        hits.retain(|hit| hit.rule != pleochroma_rules::SPELLING);
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return hits;
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let doc_hits = doc_comment_wording(path, text);
    hits.retain(|hit| hit.rule != WORDING || !doc_hits.iter().any(|doc| doc.line == hit.line));
    hits.extend(doc_hits);
    hits.extend(work_item_ids(path, text));
    if !kit_ui {
        hits.extend(history(path, text));
    }
    hits.extend(forbidden_names(path, text, FORBIDDEN_NAMES));
    hits.extend(forbidden_names(path, text, names::NAMES));
    if kit || spells(path) {
        hits.extend(british_forms(path, text));
    }
    hits
}

/// Whether the British forms are looked for in the app's file at `path`.
fn spells(path: &str) -> bool {
    path == "README.md"
        || ["docs/", "src/", "ui/", "scripts/", "examples/"]
            .iter()
            .any(|dir| path.starts_with(dir))
}

/// No list excuses a breach of these rules.
///
/// They are the file length, lint attributes, unwired files, encoding, lints tables and `#[path]`
/// attributes.
#[test]
fn the_rules_without_a_list_have_no_breach() {
    let long: Vec<String> = app()
        .breaches
        .iter()
        .filter(|hit| hit.rule == FILE_LENGTH)
        .map(|hit| format!("{}: {}", hit.path, hit.text))
        .collect();
    assert_eq!(
        long,
        [] as [String; 0],
        "\n{}\nsplit it by topic into the folder of the same name (see `ui/README.md` for Slint, \
         `docs/manual-authoring.md` for a chapter)",
        long.join("\n")
    );
    let rules = [
        FILE_LENGTH,
        LINT_ATTRIBUTE,
        UNWIRED_FILE,
        ENCODING,
        LINTS_TABLE,
        PATH_ATTRIBUTE,
    ];
    let breaches: Vec<_> = app().breaches.iter().filter(|hit| rules.contains(&hit.rule)).cloned().collect();
    assert_breaches_allowed(&breaches, &[]);
    for sample in [
        "#[expect(clippy::x)]", "#[allow(clippy::x)]", "#![allow(dead_code)]",
        "#[cfg_attr(test, allow(clippy::x))]",
    ] {
        assert!(breaches_of("a.rs", sample.as_bytes()).iter().any(|hit| hit.rule == LINT_ATTRIBUTE));
    }
}

#[test]
fn the_ui_kit_follows_the_rules_for_every_file() {
    let slint = format!("{KIT_UI}/a.slint");
    let rust = format!("{KIT_SRC}/a.rs");
    let long = "// a\n".repeat(801);
    let limit = "// a\n".repeat(800);
    let cases: &[(&str, &[u8], &[&str])] = &[
        (&slint, long.as_bytes(), &[FILE_LENGTH]),
        (&slint, limit.as_bytes(), &[]),
        (&slint, b"// caf\xE9\n", &[ENCODING]),
        (&rust, b"#[allow(dead_code)]\nfn sample() {}\n", &[LINT_ATTRIBUTE]),
        (&rust, b"// one line\n", &[]),
    ];
    for &(path, bytes, expected) in cases {
        let rules: Vec<_> = breaches_of(path, bytes).into_iter().map(|hit| hit.rule).collect();
        assert_eq!(rules, expected, "{path}");
    }
    assert!(app().files.iter().any(|file| file.path.starts_with(KIT_SRC)));
}

#[test]
fn the_scan_reads_every_part_of_the_app() {
    let files = &app().files;
    assert!(files.len() > 1_000, "only {} files were scanned", files.len());
    for dir in ["src/", "tests/", "examples/", "ui/", "docs/manual/", "scripts/", "test-support/src/", "test-support/ui-units/"] {
        assert!(files.iter().any(|file| file.path.starts_with(dir)), "no files from {dir}");
    }
    for path in ["README.md", "build.rs", "Cargo.toml", "docs/settings.md", "scripts/ui-screens.ps1"] {
        assert!(files.iter().any(|file| file.path == path), "missing {path}");
    }
    assert!(files.iter().filter(|file| file.path.starts_with(KIT_UI)).count() > 10, "missing UI kit");

    for path in [
        "src/harness_effects.rs",
        "src/harness_lessons.rs",
        "src/harness_privacy.rs",
        "tests/ui_static/main.rs",
    ] {
        assert!(files.iter().any(|file| file.path == path), "missing {path}");
    }
    for dir in ["src/harness_effects/", "src/harness_lessons/"] {
        assert!(files.iter().any(|file| file.path.starts_with(dir)), "no files from {dir}");
    }

    let named = concat!("the girdle ", "diameter");
    for path in ["README.md", "docs/manual/02-catalogue-and-viewing.md"] {
        let found = forbidden_names(path, named, FORBIDDEN_NAMES);
        assert_eq!(found.len(), 1, "{path}: {found:?}");
        assert!(found[0].text.ends_with("(say: girdle width)"), "{path}: {found:?}");
    }
    for (path, read) in [
        ("src/a.rs", true),
        ("ui/a.slint", true),
        ("docs/a.md", true),
        ("README.md", true),
        ("scripts/README-ui-screens.md", true),
        ("examples/live_render_bench.rs", true),
        ("tests/a.rs", false),
        ("build.rs", false),
    ] {
        assert_eq!(spells(path), read, "{path}");
    }
}

/// One breach for each form in code, ignoring whitespace and line breaks.
pub fn hits(rule: &'static str, source: &SourceText, forms: &[&str]) -> Vec<Breach> {
    let code = source.code();
    let mut compact = String::new();
    let mut starts = Vec::new();
    let mut line = 1;
    let mut previous = ' ';
    for ch in code.chars() {
        if ch == '\n' {
            line += 1;
        }
        if !ch.is_whitespace() {
            compact.push(ch);
            starts.extend(std::iter::repeat_n((line, name_character(previous)), ch.len_utf8()));
        }
        previous = ch;
    }
    let lines: Vec<_> = source.text().lines().map(str::trim).collect();
    let mut found = Vec::new();
    for form in forms {
        let form: String = form.chars().filter(|ch| !ch.is_whitespace()).collect();
        if form.is_empty() {
            continue;
        }
        let begins_with_name = form.starts_with(name_character);
        for (start, _) in compact.match_indices(&form) {
            let (line, previous_name) = starts[start];
            if !begins_with_name || !previous_name {
                found.push((start, Breach {
                    path: source.path().to_owned(),
                    line,
                    rule,
                    text: lines.get(line - 1).copied().unwrap_or_default().to_owned(),
                    words: Vec::new(),
                }));
            }
        }
    }
    found.sort_by_key(|(start, _)| *start);
    found.into_iter().map(|(_, hit)| hit).collect()
}

fn name_character(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

#[test]
fn calls_are_found_over_line_breaks() {
    let forms = ["fs::rename(", ".lock().unwrap("];
    let cases: &[(&str, &[usize])] = &[
        ("fs::rename(a, b);", &[1]),
        ("std::fs::rename(a, b)", &[1]),
        ("x\n    .lock()\n    .unwrap(\n    )", &[2]),
        ("fs::rename(a, b); fs::rename(c, d);", &[1, 1]),
        ("my_fs::rename(a)", &[]),
        ("// fs::rename(a)", &[]),
        (r#"let a = "fs::rename(";"#, &[]),
        ("fs::rename_all(a)", &[]),
        ("", &[]),
    ];
    for &(text, expected) in cases {
        let source = SourceText::new("a.rs", text).unwrap_or_else(|| panic!("read sample"));
        let found = hits("R", &source, &forms);
        assert_eq!(found.iter().map(|hit| hit.line).collect::<Vec<_>>(), expected, "{text}");
        for hit in found {
            assert_eq!(hit.path, "a.rs");
            assert_eq!(hit.rule, "R");
            assert_eq!(Some(hit.text.as_str()), text.lines().nth(hit.line - 1).map(str::trim));
        }
    }
    let source = SourceText::new("a.rs", "fs::rename(a, b)").unwrap_or_else(|| panic!("read sample"));
    assert_eq!(hits("R", &source, &[]), [] as [Breach; 0]);
}
