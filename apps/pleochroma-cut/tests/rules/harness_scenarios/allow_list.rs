//! The accepted gaps of the coverage gate (`tests/ui_harness/coverage_allow.rs`): no wildcard
//! hides a control that is added later, a callback that is driven is not listed, and every name a
//! reason puts in backticks exists.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::SourceText;
use std::{
    collections::{HashMap, HashSet},
    panic::{AssertUnwindSafe, catch_unwind},
};

use crate::name_character;

/// The list of accepted gaps.
const LIST: &str = "tests/ui_harness/coverage_allow.rs";

/// One entry of the list.
struct AllowEntry {
    key: String,
    reason: String,
    /// The feature whose absence the entry is compiled for.
    gate: Option<String>,
    line: usize,
}

/// A key that waits for its reason.
struct Key {
    name: String,
    gate: Option<String>,
    line: usize,
}

/// The entries of `coverage_allow.rs`: its string literals in pairs, with the feature of the
/// `#[cfg(..)]` before a pair.
fn allow_entries(source: &SourceText) -> Vec<AllowEntry> {
    let code = source.code();
    let lines: Vec<String> = code
        .lines()
        .map(|line| line.split_whitespace().collect())
        .collect();
    let mut entries = Vec::new();
    let mut gate = None;
    let mut key: Option<Key> = None;
    for literal in source.literals() {
        let code_line = lines.get(literal.line - 1).map_or("", String::as_str);
        if code_line.starts_with("#[cfg(") {
            if code_line.starts_with("#[cfg(not(feature=") {
                gate = Some(literal.text);
            }
            continue;
        }
        match key.take() {
            None => {
                key = Some(Key {
                    name: literal.text,
                    gate: gate.take(),
                    line: literal.line,
                });
            }
            Some(open) => entries.push(AllowEntry {
                key: open.name,
                reason: literal.text,
                gate: open.gate,
                line: open.line,
            }),
        }
    }
    let lonely = key.map(|open| open.line);
    assert!(lonely.is_none(), "a key without a reason: line {lonely:?}");
    entries
}

/// Every wildcard together with the absent feature that makes it necessary.
fn wildcards(entries: &[AllowEntry]) -> Vec<(&str, Option<&str>)> {
    let mut keys: Vec<_> = entries
        .iter()
        .filter(|entry| entry.key.ends_with('*'))
        .map(|entry| (entry.key.as_str(), entry.gate.as_deref()))
        .collect();
    keys.sort_unstable();
    keys
}

fn sample(text: &str) -> SourceText {
    SourceText::new(LIST, text).expect("a Rust source sample")
}

/// The names a reason may put in backticks, read from the sources.
struct Names {
    /// The words of the Rust code of `src/` and of the harness, without the list itself.
    words: HashSet<String>,
    /// The whole string literals of the same files, which name the scenarios.
    literals: HashSet<String>,
    /// Each global of `ui/models/` with the words of its file, `-` written as `_`.
    globals: HashMap<String, HashSet<String>>,
}

impl Names {
    fn read() -> Self {
        let mut words = HashSet::new();
        let mut literals = HashSet::new();
        let mut rust = sources("src", "rs");
        rust.extend(sources("tests/ui_harness", "rs"));
        // The list is left out, or every reason would prove itself.
        for file in rust.iter().filter(|file| file.path() != LIST) {
            words.extend(
                file.code()
                    .split(|ch: char| !name_character(ch))
                    .filter(|word| !word.is_empty())
                    .map(str::to_owned),
            );
            literals.extend(file.literals().into_iter().map(|literal| literal.text));
        }
        let mut globals: HashMap<String, HashSet<String>> = HashMap::new();
        for file in sources("ui/models", "slint") {
            let found: Vec<String> = file
                .code()
                .split(|ch: char| !(name_character(ch) || ch == '-'))
                .filter(|word| !word.is_empty())
                .map(|word| word.replace('-', "_"))
                .collect();
            for pair in found.windows(2).filter(|pair| pair[0] == "global") {
                globals
                    .entry(pair[1].clone())
                    .or_default()
                    .extend(found.iter().cloned());
            }
        }
        Self {
            words,
            literals,
            globals,
        }
    }

    /// Whether the code holds `name`: `Model.member`, `module::item`, or a single word or
    /// scenario name.
    fn exists(&self, name: &str) -> bool {
        if let Some((_, item)) = name.rsplit_once("::") {
            self.words.contains(item)
        } else if let Some((model, member)) = name.split_once('.') {
            self.globals
                .get(model)
                .is_some_and(|words| words.contains(member))
        } else {
            self.words.contains(name) || self.literals.contains(name)
        }
    }
}

/// What is wrong with the names the reasons of `entries` put in backticks.
fn reason_problems(entries: &[AllowEntry], exists: &dyn Fn(&str) -> bool) -> Vec<String> {
    let mut problems = Vec::new();
    for entry in entries {
        let quoted: Vec<&str> = entry.reason.split('`').skip(1).step_by(2).collect();
        if quoted.is_empty() {
            problems.push(format!("{}: the reason names no code", entry.key));
        }
        for unknown in quoted.into_iter().filter(|text| !exists(text)) {
            problems.push(format!("{}: {unknown} does not exist", entry.key));
        }
    }
    problems
}

#[test]
fn every_name_in_an_allow_reason_exists() {
    let made = |reason: &str| {
        [AllowEntry {
            key: "K".to_owned(),
            reason: reason.to_owned(),
            gate: None,
            line: 1,
        }]
    };
    let known = |name: &str| name == "Model.a" || name == "gone_by";
    let cases: [(&str, &[&str]); 6] = [
        ("drives `Model.a`", &[]),
        ("see `Model.a` and `gone_by`", &[]),
        ("long job", &["K: the reason names no code"]),
        ("see `Model.b`", &["K: Model.b does not exist"]),
        (
            "see `Model.b` and `x::y`",
            &["K: Model.b does not exist", "K: x::y does not exist"],
        ),
        ("", &["K: the reason names no code"]),
    ];
    for (reason, expected) in cases {
        assert_eq!(reason_problems(&made(reason), &known), expected, "{reason}");
    }

    let real = Names::read();
    for (name, expected) in [
        ("EditorModel.solve", true),
        ("EditorModel.optimize_candidates", false),
        ("states_paths::DENY_PATHS", true),
        ("planner_export_import_psrd", true),
        ("planner_steps_and_tabs", false),
        ("NoSuchModel.solve", false),
    ] {
        assert_eq!(real.exists(name), expected, "{name}");
    }

    let entries = allow_entries(&source(LIST));
    assert_eq!(
        reason_problems(&entries, &|name| real.exists(name)),
        [] as [String; 0]
    );
}

#[test]
fn only_files_of_absent_features_have_a_wildcard() {
    let entries = allow_entries(&sample(
        r#"pub const ALLOW: &[(&str, &str)] = &[
    ("Model.a", "why a"),
    // ("Model.no", "a comment"),
    ("new_window.slint|*", "why b"),
    #[cfg(not(feature = "physical-color"))]
    ("picker.slint|*", "why c"),
    #[cfg(feature = "gpu")]
    ("gpu.slint|*", "why d"),
    ("Model.e", "why e"),
];
"#,
    ));
    let read: Vec<_> = entries
        .iter()
        .map(|entry| {
            (
                entry.key.as_str(),
                entry.reason.as_str(),
                entry.gate.as_deref(),
                entry.line,
            )
        })
        .collect();
    assert_eq!(
        read,
        [
            ("Model.a", "why a", None, 2),
            ("new_window.slint|*", "why b", None, 4),
            ("picker.slint|*", "why c", Some("physical-color"), 6),
            ("gpu.slint|*", "why d", None, 8),
            ("Model.e", "why e", None, 9),
        ]
    );
    assert_eq!(
        wildcards(&entries),
        [
            ("gpu.slint|*", None),
            ("new_window.slint|*", None),
            ("picker.slint|*", Some("physical-color")),
        ]
    );

    let empty = sample("pub const ALLOW: &[(&str, &str)] = &[];\n");
    assert_eq!(allow_entries(&empty).len(), 0);
    let lonely = sample("pub const ALLOW: &[(&str, &str)] = &[\n    (\"Model.a\",),\n];\n");
    let panic = catch_unwind(AssertUnwindSafe(|| allow_entries(&lonely).len()))
        .expect_err("a key without a reason panics");
    let message = panic.downcast_ref::<String>().map_or("", String::as_str);
    assert!(message.contains("line Some(2)"), "{message}");

    let file = source(LIST);
    let accepted = allow_entries(&file);
    // A changed form of the list must not empty the rule.
    assert!(
        accepted.len() >= 30,
        "only {} entries were read",
        accepted.len()
    );
    assert_eq!(
        wildcards(&accepted),
        [
            (
                "components/export_dialog/adaptive_sampling.slint|*",
                Some("adaptive-sampling"),
            ),
            (
                "components/material_editor/chromophore_picker.slint|*",
                Some("physical-color"),
            ),
            (
                "components/material_editor/chromophore_picker/elements_section.slint|*",
                Some("physical-color"),
            ),
            (
                "components/material_editor/chromophore_picker/growth_section.slint|*",
                Some("physical-color"),
            ),
            (
                "components/material_editor/chromophore_picker/pick_section.slint|*",
                Some("physical-color"),
            ),
            (
                "components/material_editor/chromophore_picker/recipe_row.slint|*",
                Some("physical-color"),
            ),
        ],
        "wildcards must be limited to the reviewed feature-gated files"
    );
}

#[test]
fn a_callback_that_is_driven_is_no_accepted_gap() {
    const DRIVEN: [&str; 10] = [
        "ColorPatternModel.size_changed",
        "ColorPatternModel.param_changed",
        "ColorPatternModel.shape_changed",
        "ColorPatternModel.axis_changed",
        "ColorPatternModel.tilt_turn_changed",
        "ColorPatternModel.scale_mode_changed",
        "ColorPatternModel.softness_changed",
        "Zoning.remove_pattern",
        "MaterialReferenceModel.duplicate_as_custom",
        "MaterialReferenceModel.edit_material",
    ];
    let entries = allow_entries(&source(LIST));
    let listed = |wanted: &str| entries.iter().any(|entry| entry.key == wanted);
    let back: Vec<&str> = DRIVEN.into_iter().filter(|key| listed(key)).collect();
    assert_eq!(back, [] as [&str; 0]);
    // The right file was read.
    assert!(listed("ColorPatternModel.drain_inbox"));
}
