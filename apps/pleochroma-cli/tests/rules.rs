//! The rules test of `pleochroma-cli`, in two parts.
//!
//! The whole tree (`src`, this folder, the README and the manifest) must have every `.rs` file
//! reached by a module declaration and be well encoded. The files of
//! `HELD_TO_EVERY_RULE` are held to file length, spelling, wording and encoding.
//! Existing lint attributes are a deferred owner cleanup, so this test does not cover them.

use std::path::Path;

use pleochroma_rules::{
    AllowFile, Breach, ENCODING, LINT_ATTRIBUTE, Scan, SourceText, UNWIRED_FILE, WORDING,
    assert_gcs_export_is_finished, flat, production_files, thread_starts,
};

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

/// The files of the whole app that name a term of the wording rule on purpose.
const WORDING_FILES: &[AllowFile] = &[
    entry(
        "src/args/types.rs",
        UV_LAMP,
        "A doc comment about the lamp presets that exist only in a physical-color build of the app.",
    ),
    entry(
        "src/commands/materials.rs",
        BETA,
        "The Greek-letter name of the middle ray of a biaxial crystal; not a release status.",
    ),
    entry(
        "src/commands/materials/tests.rs",
        FLUOR,
        "A test's list of the words that no material text may contain; the words are the subject of the check.",
    ),
];

/// Every string literal and doc comment of the app is held to the wording rule.
#[test]
fn the_app_sources_follow_the_wording_rule() {
    let breaches: Vec<Breach> = Scan::standard(Path::new(env!("CARGO_MANIFEST_DIR")))
        .check()
        .expect("the app sources can be read")
        .into_iter()
        .filter(|breach| breach.rule == WORDING)
        .collect();
    pleochroma_rules::assert_breaches_allowed_in_files(&breaches, &[], WORDING_FILES);
}

pleochroma_rules::path_attribute_test!(no_module_names_its_file_with_a_path_attribute);

/// A formula that looks like an id.
const fn formula(under: &'static str) -> pleochroma_rules::RealNames {
    pleochroma_rules::RealNames {
        under,
        words: &["F-2"],
        reason: "a formula",
    }
}

/// What the rules for ids, history and names read in this crate.
const COMMENT_RULES: pleochroma_rules::CommentRules = pleochroma_rules::CommentRules {
    dirs: &["docs", "../../scripts"],
    names: &[
        pleochroma_rules::RealNames {
            under: "src/commands/snap_meets",
            words: &["P3"],
            reason: "the code of a tier",
        },
        formula("src/commands/census/"),
        formula("README.md"),
        pleochroma_rules::RealNames {
            under: "../../scripts/",
            words: &["C3", "E0514", "PMC9863017"],
            reason: "a facet, the symmetry of a site, a compiler error and the number of a paper",
        },
    ],
    stays: &[pleochroma_rules::Allow {
        path: "README.md",
        rule: pleochroma_rules::HISTORY,
        text: concat!(
            "standard error when it ends, `info: Pleochroma 0.7.3 is available ",
            "(this is 0.7.2): <release"
        ),
        reason: "a line the program prints",
    }],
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

/// The files of this app that are held to every rule.
const HELD_TO_EVERY_RULE: &[&str] = &[
    "src/commands/info.rs",
    "src/materials.rs",
    "src/materials/tests.rs",
    "src/licenses.rs",
    "README.md",
];

#[test]
fn every_source_file_is_wired_and_well_encoded() {
    let scan = Scan::standard(Path::new(env!("CARGO_MANIFEST_DIR")));
    let breaches: Vec<Breach> = scan
        .check()
        .expect("the app sources can be read")
        .into_iter()
        .filter(|breach| breach.rule == UNWIRED_FILE || breach.rule == ENCODING)
        .collect();
    pleochroma_rules::assert_breaches_allowed(&breaches, &[]);
}

/// How the line about compiling shaders begins.
const SHADER_SENTENCE: &str = "Compiling the graphics card's shaders";

/// The string literals of `source` that hold the sentence about the shaders.
fn shader_sentences(source: &SourceText) -> usize {
    source
        .literals()
        .iter()
        .filter(|literal| literal.text.contains(SHADER_SENTENCE))
        .count()
}

/// Both programs say the sentence through `pleochroma`, which alone holds it.
#[test]
fn the_sentence_about_the_shaders_has_one_home() {
    let sample = SourceText::new(
        "a.rs",
        "const HINT: &str = \"Compiling the graphics card's shaders\";",
    )
    .expect("a source");
    assert_eq!(shader_sentences(&sample), 1);
    let cli = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = Vec::new();
    for app in [cli.to_path_buf(), cli.join("../pleochroma-worker")] {
        let files = production_files(&app, &[]).expect("the shipped files");
        assert!(files.len() > 40, "only {} files of {}", files.len(), app.display());
        for file in files {
            let text = file.text().expect("UTF-8");
            let source = SourceText::new(&file.path, text).expect("a source");
            if shader_sentences(&source) > 0 {
                found.push(format!("{}: {}", app.display(), file.path));
            }
        }
    }
    assert_eq!(found, [] as [String; 0]);
}

/// The program starts every thread through `pleochroma::share_out`, whose refusal is no panic.
#[test]
fn the_command_line_starts_every_thread_through_the_helper() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = Vec::new();
    for file in production_files(base, &[]).expect("the shipped files") {
        let text = file.text().expect("UTF-8");
        let source = SourceText::new(&file.path, text).expect("a source");
        for start in thread_starts(&source.without_test_items(&[])) {
            found.push(format!("{}:{}", file.path, start.line));
        }
    }
    assert_eq!(found, [] as [String; 0]);
}

/// Whether `text` holds the retired word as a whole word, in any letter case.
fn says_schedule(text: &str) -> bool {
    let part = |ch: Option<char>| ch.is_some_and(|ch| ch.is_alphanumeric() || ch == '_');
    let text = text.to_lowercase();
    text.match_indices("schedule").any(|(at, word)| {
        !part(text[..at].chars().next_back()) && !part(text[at + word.len()..].chars().next())
    })
}

/// The names the program has given up that `text` holds.
fn retired(text: &str) -> Vec<&'static str> {
    let lower = text.to_lowercase();
    let mut names: Vec<&'static str> =
        ["path traced", "ray traced", "remote worker", "stone width"]
            .into_iter()
            .filter(|name| lower.contains(name))
            .collect();
    if text.contains("path-traced renderer") {
        names.push("path-traced renderer");
    }
    if says_schedule(text) {
        names.push("schedule");
    }
    names
}

/// No text of the program or of its README calls a thing by a retired name.
#[test]
fn no_text_of_the_command_line_uses_a_retired_name() {
    for (sample, expected) in [
        ("Ray Traced", &["ray traced"] as &[&str]),
        ("a Remote Worker", &["remote worker"]),
        ("the path-traced renderer", &["path-traced renderer"]),
        ("Path-Traced renderer", &[]),
        ("coordinator", &[]),
        ("ray-traced", &[]),
        ("Schedule metadata", &["schedule"]),
        ("the converted schedule does not parse", &["schedule"]),
        ("the converted design does not parse", &[]),
        (
            "refractive index 1.54 from the schedule",
            &["schedule"],
        ),
        ("its schedule's index", &["schedule"]),
        ("mis-schedules the GPU kernel", &[]),
        ("scheduled", &[]),
        ("schedule_refractive_index", &[]),
        ("cutting instructions", &[]),
    ] {
        assert_eq!(retired(sample), expected, "{sample}");
    }
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = Vec::new();
    let files = production_files(base, &[]).expect("the shipped files");
    assert!(files.len() > 40, "only {} files", files.len());
    for file in &files {
        let text = file.text().expect("UTF-8");
        let source = SourceText::new(&file.path, text).expect("a source");
        for literal in source.without_test_items(&[]).literals() {
            if literal.import {
                continue;
            }
            for name in retired(&flat(&literal.text)) {
                found.push(format!("{}:{}: {name}", file.path, literal.line));
            }
        }
    }
    let readme = std::fs::read_to_string(base.join("README.md")).expect("the README");
    for name in retired(&flat(&readme)) {
        found.push(format!("README.md: {name}"));
    }
    assert_eq!(found, [] as [String; 0]);
}

/// Help, README, comments and tests of the program do not doubt the `.gcs` export.
#[test]
fn no_text_of_the_command_line_calls_the_gcs_export_unfinished() {
    assert_gcs_export_is_finished(&Scan::standard(Path::new(env!("CARGO_MANIFEST_DIR"))));
}

#[test]
fn the_listed_files_follow_every_rule() {
    let mut scan = Scan::new(Path::new(env!("CARGO_MANIFEST_DIR")));
    for file in HELD_TO_EVERY_RULE {
        scan = scan.file(file);
    }
    let breaches: Vec<Breach> = scan
        .check()
        .expect("the app sources can be read")
        .into_iter()
        .filter(|breach| breach.rule != LINT_ATTRIBUTE)
        .collect();
    pleochroma_rules::assert_breaches_allowed(&breaches, &[]);
}
