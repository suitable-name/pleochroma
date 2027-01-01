//! The rules test of `pleochroma-mobile-core`, in two parts.
//!
//! The whole tree (`src`, this folder, the README and the manifest) must have every `.rs` file
//! reached by a module declaration and be well encoded. The files listed here are held to
//! file length, spelling, wording and encoding. Existing lint attributes are a deferred owner
//! cleanup, so this test does not cover them.

use std::{collections::BTreeMap, path::Path};

use pleochroma_rules::{
    AllowFile, Breach, ENCODING, FORBIDDEN_WORDS, LINT_ATTRIBUTE, Rules, Scan, SourceText,
    UNWIRED_FILE, WORDING, check_source, problems, production_files, thread_starts,
};

const LAMP_REASON: &str = "The lamp presets are never offered on the phone: `lighting_rows` filters them out (src/design_props/lighting.rs:87), so these labels, descriptions and docs are stored-key names and notes about the physics-color inputs, not offered text.";
const PHYSICS_DOC: &str = "A doc comment about the physics-color inputs of a frame (the glow of a material), which the phone routes to the CPU tracer; no text shown to a user.";
const GREEK: &str =
    "The middle entry of a test list of three names (a fixture label); not a release status.";
const BETA: &str = concat!("be", "ta");
const FLUOR: &str = concat!("fluor", "esc");
const UV_LAMP: &str = concat!("uv", " lamp");

const fn entry(path: &'static str, term: &'static str, reason: &'static str) -> AllowFile {
    AllowFile {
        path,
        rule: WORDING,
        term,
        reason,
    }
}

/// The files of the whole crate that name a term of the wording rule on purpose.
const WORDING_FILES: &[AllowFile] = &[
    entry("src/design_props/lighting.rs", UV_LAMP, LAMP_REASON),
    entry("src/design_props/tests.rs", UV_LAMP, LAMP_REASON),
    entry("src/library/tests/fixtures.rs", BETA, GREEK),
    entry("src/render/backend.rs", FLUOR, PHYSICS_DOC),
    entry("src/render/scene.rs", FLUOR, PHYSICS_DOC),
];

/// Every string literal and doc comment of `src` is held to the wording rule.
#[test]
fn the_crate_sources_follow_the_wording_rule() {
    let breaches: Vec<Breach> = Scan::standard(Path::new(env!("CARGO_MANIFEST_DIR")))
        .check()
        .expect("the crate sources can be read")
        .into_iter()
        .filter(|breach| breach.rule == WORDING)
        .collect();
    pleochroma_rules::assert_breaches_allowed_in_files(&breaches, &[], WORDING_FILES);
}

/// The files of this crate that are held to every rule but the one on lint attributes.
const HELD_TO_EVERY_RULE: &[&str] = &[
    "src/viewport/frame.rs",
    "src/viewport/new_design_tests.rs",
    "src/viewport/state.rs",
    "src/viewport/tests.rs",
    "src/viewport/gesture_tests.rs",
    "src/viewport/handle_slice_tests.rs",
    "src/document.rs",
    "src/cutting/diagram.rs",
    "src/cutting/mode/diagram.rs",
];

#[test]
fn every_source_file_is_wired_and_well_encoded() {
    let scan = Scan::standard(Path::new(env!("CARGO_MANIFEST_DIR")));
    let breaches: Vec<Breach> = scan
        .check()
        .expect("the crate sources can be read")
        .into_iter()
        .filter(|breach| breach.rule == UNWIRED_FILE || breach.rule == ENCODING)
        .collect();
    pleochroma_rules::assert_breaches_allowed(&breaches, &[]);
}

// No module of the crate names its file with a path attribute.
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

/// Every Slint string of the Android app's `ui` (the mobile screens) is held to the
/// wording rule (all terms). Fails when a forbidden word is put into a Slint string there.
#[test]
fn the_mobile_app_ui_strings_follow_the_wording_rule() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/pleochroma-mobile-android");
    let scan = Scan::new(base).dir("ui");
    let files = scan.walk().expect("the ui folder can be walked");
    assert!(files.len() > 10, "the scan found {} files", files.len());
    let breaches: Vec<Breach> = scan
        .check()
        .expect("the ui sources can be read")
        .into_iter()
        .filter(|breach| breach.rule == WORDING)
        .collect();
    pleochroma_rules::assert_breaches_allowed(&breaches, &[]);
}

/// The wording scan of the mobile `ui` is not vacuous: a forbidden word in a Slint string is a
/// breach, in a comment it is not.
#[test]
fn a_forbidden_slint_string_is_a_wording_breach() {
    for word in FORBIDDEN_WORDS {
        let string = format!("Text {{ text: \"{word}\"; }}\n");
        let found = check_source("ui/a.slint", string.as_bytes(), &Rules::DEFAULT);
        assert!(found.iter().any(|b| b.rule == WORDING), "{string:?}");
        let comment = format!("// {word}\n");
        let found = check_source("ui/a.slint", comment.as_bytes(), &Rules::DEFAULT);
        assert!(found.iter().all(|b| b.rule != WORDING), "{comment:?}");
    }
}

/// The diagram and frame files hold no lint attribute (the test of the listed files filters the
/// rule out, so a returning `#[expect]` would fail nothing there).
#[test]
fn the_diagram_and_frame_files_hold_no_lint_attribute() {
    let mut scan = Scan::new(Path::new(env!("CARGO_MANIFEST_DIR")));
    for file in [
        "src/cutting/diagram.rs",
        "src/cutting/mode/diagram.rs",
        "src/viewport/frame.rs",
    ] {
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

/// The Solid view's narrowest aspect has one definition, in `pleochroma_solid`; the
/// mobile viewport imports it and holds no copy of its own.
#[test]
fn the_solid_min_aspect_is_defined_once_in_the_solid_crate() {
    let mut seen = 0;
    let mut files = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
    while let Some(path) = files.pop() {
        if path.is_dir() {
            let entries = std::fs::read_dir(&path).expect("a source folder can be read");
            files.extend(entries.map(|entry| entry.expect("a directory entry").path()));
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            seen += 1;
            let text = std::fs::read_to_string(&path).expect("a source file");
            assert!(
                !text.contains("const SOLID_MIN_ASPECT"),
                "{} defines its own SOLID_MIN_ASPECT",
                path.display()
            );
        }
    }
    assert!(seen > 10, "the walk found only {seen} files");
    for file in ["render_view.rs", "frame.rs"] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/viewport")
            .join(file);
        let text = std::fs::read_to_string(path).expect("a viewport source");
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            flat.contains("SOLID_MIN_ASPECT") && flat.contains("pleochroma_solid::"),
            "{file} does not use the solid crate's SOLID_MIN_ASPECT"
        );
    }
}

/// The shipped files that start a thread of their own, each with why a refusal is answered.
const MAY_START: &[(&str, &str)] = &[
    ("src/analysis.rs", "the request is refused with a sentence"),
    ("src/remote.rs", "there is one address less to dial"),
    (
        "src/render.rs",
        "the render says that its threads could not start; an abandoned queue is then dropped here",
    ),
    (
        "src/tasks.rs",
        "the jobs are kept: the start is tried again, and the spare thread does them",
    ),
    ("src/diagnostics/probe.rs", "the probe says so"),
    ("src/diagnostics/ticker.rs", "lines of the log are missing"),
    (
        "src/settings/store.rs",
        "the settings are written one by one on a queue",
    ),
    ("src/document/create.rs", "the cards are built on demand"),
];

/// Every other start of the crate goes through `pleochroma::share_out`, whose refusal is no panic.
#[test]
fn the_shared_phone_code_starts_no_thread_that_panics() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut starts = BTreeMap::new();
    for file in production_files(base, &[]).expect("the shipped files") {
        let text = file.text().expect("UTF-8");
        let source = SourceText::new(&file.path, text).expect("a source");
        let found = thread_starts(&source.without_test_items(&[])).len();
        if found > 0 {
            starts.insert(file.path, found);
        }
    }
    assert_eq!(problems(&starts, MAY_START), [] as [String; 0]);
}

/// Whether `literal` holds a name that the phone no longer uses.
///
/// "schedule" counts as a whole word, in any letter case; "cutting schedule" also in a longer one.
fn retired(literal: &str) -> bool {
    let part = |ch: Option<char>| ch.is_some_and(|ch| ch.is_alphanumeric() || ch == '_');
    let lower = literal.to_lowercase();
    let schedule = lower.match_indices("schedule").any(|(at, word)| {
        !part(lower[..at].chars().next_back()) && !part(lower[at + word.len()..].chars().next())
    });
    schedule
        || lower.contains("cutting schedule")
        || lower.contains("stone width")
        || lower.contains("environment map")
        || lower.contains("catalog order")
        || literal == "Observer"
}

/// No text of the phone, in the shared core or in the app, uses a retired name.
#[test]
fn no_text_of_the_phone_uses_a_retired_name() {
    for (text, expected) in [
        ("Catalog Order", true),
        ("Observer", true),
        ("Send the cutting schedule to another app", true),
        ("Cutting Schedules", true),
        ("Stone Width", true),
        ("Open an Environment Map", true),
        ("Open an HDR Map", false),
        ("Schedule metadata", true),
        ("the converted schedule does not parse", true),
        ("the converted design does not parse", false),
        ("Cannot write this schedule as .asc", true),
        ("author the schedule from scratch", true),
        ("its schedule's index", true),
        ("Library Order", false),
        ("Viewer", false),
        ("Observer angle", false),
        ("mis-schedules the GPU kernel", false),
        ("scheduled", false),
        ("schedule_refractive_index", false),
        ("cutting instructions", false),
    ] {
        assert_eq!(retired(text), expected, "{text}");
    }
    let core = Path::new(env!("CARGO_MANIFEST_DIR"));
    let app = core.join("../../apps/pleochroma-mobile-android");
    let mut files = Vec::new();
    for base in [core, app.as_path()] {
        files.extend(production_files(base, &[]).expect("the shipped files"));
    }
    let slint: Vec<_> = Scan::new(app)
        .dir("ui")
        .walk()
        .expect("the ui folder can be walked")
        .into_iter()
        .filter(|file| Path::new(&file.path).extension().is_some_and(|ending| ending == "slint"))
        .collect();
    assert!(slint.len() > 10, "only {} Slint files", slint.len());
    files.extend(slint);
    let mut found = Vec::new();
    for file in &files {
        let text = file.text().expect("UTF-8");
        let source = SourceText::new(&file.path, text).expect("a source");
        for literal in source.without_test_items(&[]).literals() {
            if !literal.import && retired(&literal.text) {
                found.push(format!("{}:{}: {}", file.path, literal.line, literal.text));
            }
        }
    }
    assert_eq!(found, [] as [String; 0]);
}

#[test]
fn the_listed_files_follow_every_rule() {
    let mut scan = Scan::new(Path::new(env!("CARGO_MANIFEST_DIR")));
    for file in HELD_TO_EVERY_RULE {
        scan = scan.file(file);
    }
    let breaches: Vec<Breach> = scan
        .check()
        .expect("the crate sources can be read")
        .into_iter()
        .filter(|breach| breach.rule != LINT_ATTRIBUTE)
        .collect();
    pleochroma_rules::assert_breaches_allowed(&breaches, &[]);
}
