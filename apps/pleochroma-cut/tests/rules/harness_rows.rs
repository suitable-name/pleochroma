//! Source rules of the coverage rows and states of the UI harness.

use std::collections::{BTreeMap, BTreeSet};

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{Breach, SlintTree, SourceText, flat};

use super::hits;

const ROWS: &str = "tests/ui_harness/scenarios/coverage/";
/// The one file that applies a material by name.
const HELPERS: &str = "tests/ui_harness/scenarios/coverage/common.rs";
const COLOR_ROWS: &str = "tests/ui_harness/scenarios/coverage/rows_color.rs";
/// The files whose states are reached by clicks, never by writing whose stone is shown.
const COLOR_FILES: [&str; 4] = [
    HELPERS,
    COLOR_ROWS,
    "tests/ui_harness/scenarios/coverage/rows_library.rs",
    "tests/ui_harness/scenarios/coverage/states_color.rs",
];

/// Each place of a row or state that applies a material by name itself. The generated row, which
/// is written on the model's type name, does not count.
fn material_calls(sources: &[SourceText]) -> Vec<Breach> {
    sources
        .iter()
        .filter(|file| file.path().starts_with(ROWS) && file.path() != HELPERS)
        .flat_map(|file| {
            hits(
                "harness_material",
                file,
                &[".invoke_apply_named_material("],
            )
        })
        .filter(|hit| !hit.text.starts_with("EditorModel."))
        .collect()
}

/// Each press of a typical zoning after the first, and each loop of the two zoning helpers.
fn repeated_presses(source: &SourceText) -> Vec<Breach> {
    const RULE: &str = "harness_repeated-press";
    let mut found: Vec<Breach> = hits(RULE, source, &[".invoke_apply_typical_pattern("])
        .into_iter()
        .skip(1)
        .collect();
    let code = source.code();
    let mut inside = false;
    for (index, line) in code.lines().enumerate() {
        if line.contains("fn zoned_sapphire(") || line.contains("fn zoned_library_sapphire(") {
            inside = true;
        } else if line.starts_with('}') {
            inside = false;
        }
        if inside && line.contains("for ") {
            found.push(Breach {
                path: source.path().to_owned(),
                line: index + 1,
                rule: RULE,
                text: line.trim().to_owned(),
                words: Vec::new(),
            });
        }
    }
    found
}

/// Each place that writes whose stone is on the picture.
fn owner_writes(source: &SourceText) -> Vec<Breach> {
    hits(
        "harness_view-owner",
        source,
        &[".set_view_owner(", ".set_shows_editor_design("],
    )
}

/// Popups that lie in no component of their own; the harness takes the controls their button
/// added.
const NAMELESS_POPUPS: &[&str] = &["DesignActionsMenuPopup"];

/// The names after `Scope::Component(` and `Scope::Popup(`, each with whether it is a popup.
fn scope_names(source: &SourceText) -> Vec<(bool, String)> {
    let code: String = source.code_and_strings().split_whitespace().collect();
    let mut found = Vec::new();
    for (form, popup) in [("Scope::Component(\"", false), ("Scope::Popup(\"", true)] {
        for rest in code.split(form).skip(1) {
            if let Some((name, _)) = rest.split_once('"') {
                found.push((popup, name.to_owned()));
            }
        }
    }
    found
}

/// The scope names that are neither a component of `ui/` nor, for a popup, in `nameless`.
fn unknown_scopes(
    source: &SourceText,
    components: &BTreeSet<String>,
    nameless: &[&str],
) -> Vec<String> {
    scope_names(source)
        .into_iter()
        .filter(|(popup, name)| {
            !components.contains(name) && (!*popup || !nameless.contains(&name.as_str()))
        })
        .map(|(_, name)| name)
        .collect()
}

/// The state files whose every step answers with its error.
const ANSWERING_STATES: &[&str] = &[
    "tests/ui_harness/scenarios/coverage/states_color.rs",
    "tests/ui_harness/scenarios/coverage/states_axis.rs",
];

/// Each place that prints a failed step or drops the answer of one.
fn swallowed_steps(source: &SourceText) -> Vec<Breach> {
    const RULE: &str = "harness_swallowed-step";
    let mut found = hits(
        RULE,
        source,
        &["println!(", "effects::failure(", "let _ ="],
    );
    found.extend(dropped_presses(RULE, source));
    found
}

/// Each statement that is a `press(..)` whose answer nobody reads.
fn dropped_presses(rule: &'static str, source: &SourceText) -> Vec<Breach> {
    let mut code = String::new();
    let mut lines = Vec::new();
    for (index, line) in source.code().lines().enumerate() {
        for ch in line.chars().filter(|ch| !ch.is_whitespace()) {
            code.push(ch);
            lines.extend(std::iter::repeat_n(index + 1, ch.len_utf8()));
        }
    }
    let text: Vec<_> = source.text().lines().map(str::trim).collect();
    code.match_indices("press(")
        .filter(|&(at, form)| {
            // A path in front of the call (`driving::`) belongs to the call.
            let mut head = &code[..at];
            while let Some(path) = head.strip_suffix("::") {
                head = path.trim_end_matches(|ch: char| ch.is_alphanumeric() || ch == '_');
            }
            let begins = head
                .chars()
                .next_back()
                .is_none_or(|before| matches!(before, ';' | '{' | '}'));
            begins && after_call(&code[at + form.len()..]) == Some(';')
        })
        .map(|(at, _)| {
            let line = lines[at];
            Breach {
                path: source.path().to_owned(),
                line,
                rule,
                text: text.get(line - 1).copied().unwrap_or_default().to_owned(),
                words: Vec::new(),
            }
        })
        .collect()
}

/// The character behind the `)` that closes the call whose arguments `rest` starts with.
fn after_call(rest: &str) -> Option<char> {
    let mut depth = 1_usize;
    let mut chars = rest.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return chars.next();
                }
            }
            _ => {}
        }
    }
    None
}

/// The one file that raises the "Variant Changed" marker by hand: only an answer that comes
/// after the design changed can leave the marker on a design without a saved color.
const MARKER_LEFT_BEHIND: &str = "tests/ui_harness/scenarios/coverage/rows_color/identity.rs";

/// Each place that raises the "Variant Changed" marker itself.
fn raised_markers(sources: &[SourceText]) -> Vec<Breach> {
    sources
        .iter()
        .flat_map(|file| {
            hits(
                "harness_raised-marker",
                file,
                &[".set_body_color_variant_stale(true)"],
            )
        })
        .collect()
}

/// The keys (`Model.name`) of the generated and of the checked rows in one table file, with
/// their lines.
#[derive(Default)]
struct RowKeys {
    generated: Vec<(String, usize)>,
    checked: Vec<(String, usize)>,
}

/// The rows of a table file: a line that begins with `Model.name` and goes on with `(` is a
/// generated row, with `=>` a checked one.
fn row_keys(source: &SourceText) -> RowKeys {
    let in_name = |ch: char| ch.is_alphanumeric() || ch == '_';
    let mut keys = RowKeys::default();
    for (index, line) in source.code().lines().enumerate() {
        let Some((model, rest)) = line.trim_start().split_once('.') else {
            continue;
        };
        if !model.starts_with(|ch: char| ch.is_ascii_uppercase()) || !model.chars().all(in_name) {
            continue;
        }
        let end = rest.find(|ch| !in_name(ch)).unwrap_or(rest.len());
        let (name, after) = rest.split_at(end);
        let key = format!("{model}.{}", name.strip_prefix("invoke_").unwrap_or(name));
        let after = after.trim_start();
        if after.starts_with('(') {
            keys.generated.push((key, index + 1));
        } else if after.starts_with("=>") {
            keys.checked.push((key, index + 1));
        }
    }
    keys
}

/// One entry for each generated row whose key also has a checked row.
fn dead_rows(tables: &[(String, RowKeys)]) -> Vec<String> {
    let mut checked = BTreeMap::new();
    for (path, keys) in tables {
        for (key, line) in &keys.checked {
            checked.entry(key.as_str()).or_insert((path, *line));
        }
    }
    tables
        .iter()
        .flat_map(|(path, keys)| keys.generated.iter().map(move |row| (path, row)))
        .filter_map(|(path, (key, line))| {
            checked.get(key.as_str()).map(|(twin, at)| {
                format!("{key}: {path}:{line} never runs, {twin}:{at} is the checked row")
            })
        })
        .collect()
}

/// What a callback of the Color Pattern window's model is written after.
const PATTERN: &str = "ColorPatternModel.";

/// `text` when it is the name of a callback: small letters and `_`.
fn callback_name(text: &str) -> Option<&str> {
    let named = !text.is_empty() && text.chars().all(|ch| ch.is_ascii_lowercase() || ch == '_');
    named.then_some(text)
}

/// The `ColorPatternModel` callbacks that `coverage_allow.rs` excuses, and those the pattern
/// scenarios record.
fn pattern_callbacks(
    allow: &SourceText,
    scenarios: &[SourceText],
) -> (BTreeSet<String>, BTreeSet<String>) {
    let excused = allow
        .literals()
        .iter()
        .filter_map(|literal| literal.text.strip_prefix(PATTERN).and_then(callback_name))
        .map(str::to_owned)
        .collect();
    let mut recorded = BTreeSet::new();
    for file in scenarios.iter().filter(|file| !file.path().starts_with(ROWS)) {
        let code: String = file.code_and_strings().split_whitespace().collect();
        // The names of one `checked` call, up to the end of its list.
        for list in code.split("checked(ctx,&[").skip(1) {
            let names = list.split_once(']').map_or("", |(names, _)| names);
            recorded.extend(
                names
                    .split('"')
                    .filter_map(callback_name)
                    .map(str::to_owned),
            );
        }
        for form in [
            r#".drives("ColorPatternModel."#,
            r#"Credit::callback("ColorPatternModel."#,
            r#"record_callback("ColorPatternModel."#,
        ] {
            recorded.extend(
                code.split(form)
                    .skip(1)
                    .filter_map(|rest| rest.split_once('"'))
                    .filter_map(|(name, _)| callback_name(name))
                    .map(str::to_owned),
            );
        }
    }
    (excused, recorded)
}

fn sample(path: &str, text: &str) -> SourceText {
    SourceText::new(path, text).expect("a Rust source sample")
}

#[test]
fn an_excused_pattern_callback_is_not_a_driven_one() {
    let names =
        |names: &[&str]| -> BTreeSet<String> { names.iter().copied().map(str::to_owned).collect() };
    let allow = sample(
        "tests/ui_harness/coverage_allow.rs",
        r#"const ALLOW: &[(&str, &str)] = &[
    ("ColorPatternModel.save", "the same as ColorPatternModel.undo"),
    ("Zoning.save", "the same as ColorPatternModel.undo"),
];"#,
    );
    let scenario = sample(
        "tests/ui_harness/scenarios/pattern.rs",
        r#"fn run() {
    checked(ctx, &["undo", "open"], true, "a", "b");
    let credit = Credit::callback("ColorPatternModel.redo");
    coverage::record_callback("ColorPatternModel.cancel");
    // checked(ctx, &["save"], true, "a", "b")
}"#,
    );
    let (excused, recorded) = pattern_callbacks(&allow, &[scenario]);
    assert_eq!(excused, names(&["save"]));
    assert_eq!(recorded, names(&["cancel", "open", "redo", "undo"]));

    let (excused, recorded) = pattern_callbacks(
        &source("tests/ui_harness/coverage_allow.rs"),
        &sources("tests/ui_harness/scenarios", "rs"),
    );
    let shared: Vec<_> = excused.intersection(&recorded).collect();
    assert_eq!(shared, [] as [&String; 0]);
    let driven = names(&[
        "view_changed",
        "swap_views",
        "open_gallery",
        "toggle_layer",
        "reorder_layer",
        "variant_picked",
        "open_picker",
    ]);
    let missing: Vec<_> = driven.difference(&recorded).collect();
    assert_eq!(missing, [] as [&String; 0]);
}

#[test]
fn the_color_rows_name_no_excused_callback() {
    let comments: Vec<String> = source(COLOR_ROWS)
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    let prose = flat(&comments.join(" "));
    assert!(!prose.contains("allow list"), "{prose}");
    let named: Vec<_> = prose
        .split(PATTERN)
        .skip(1)
        .filter(|rest| rest.starts_with(|ch: char| ch.is_ascii_lowercase()))
        .collect();
    assert_eq!(named, [] as [&str; 0]);
    let rule = "The scenarios of `scenarios/secondary_windows/` drive its callbacks and record them.";
    assert!(prose.contains(rule), "{prose}");
}

#[test]
fn every_scope_of_a_state_is_a_component() {
    let known = BTreeSet::from(["StonePanel".to_owned()]);
    for (code, expected) in [
        (r#"Scope::Component("StonePanel")"#, &[][..]),
        (r#"Scope::Component("StonePopup")"#, &["StonePopup"][..]),
        (r#"Scope::Popup("LooseMenu")"#, &[][..]),
        (r#"Scope::Component("LooseMenu")"#, &["LooseMenu"][..]),
        ("Scope::Window", &[][..]),
        (r#"// Scope::Component("Gone")"#, &[][..]),
    ] {
        let found = unknown_scopes(&sample(COLOR_ROWS, code), &known, &["LooseMenu"]);
        assert_eq!(found, expected, "{code}");
    }

    let components: BTreeSet<String> = sources("ui", "slint")
        .iter()
        .flat_map(|file| {
            SlintTree::new(file)
                .blocks()
                .iter()
                .filter_map(|block| block.component.clone())
                .collect::<Vec<_>>()
        })
        .collect();
    let files = sources("tests/ui_harness/scenarios/coverage", "rs");
    for file in &files {
        let found = unknown_scopes(file, &components, NAMELESS_POPUPS);
        assert_eq!(found, [] as [String; 0], "{}", file.path());
    }
    for popup in NAMELESS_POPUPS {
        let used = files.iter().any(|file| {
            scope_names(file)
                .iter()
                .any(|(is_popup, name)| *is_popup && name == popup)
        });
        assert!(used, "no state uses {popup}");
    }
}

#[test]
fn a_state_file_swallows_no_step() {
    for (code, expected) in [
        (r#"println!("states: {message}");"#, 1),
        (r#"let _ = design_on(a.ui(), "x");"#, 1),
        (r#"press(a, "Rename", None);"#, 1),
        (r#"{ press(a, "Delete", None); }"#, 1),
        ("driving::press(a, control);", 1),
        ("let credit = driving::press(a, control)?;", 0),
        (r#"effects::failure("axis");"#, 1),
        ("press(a, control)?.verified();", 0),
        ("let credit = press(a, control)?;", 0),
        (r#"// println!("x")"#, 0),
        (r#"if press(a, "x", None) { y(); }"#, 0),
    ] {
        let found = swallowed_steps(&sample(COLOR_ROWS, code));
        assert_eq!(found.len(), expected, "{code}");
    }
    for path in ANSWERING_STATES {
        assert_eq!(swallowed_steps(&source(path)), [] as [Breach; 0], "{path}");
    }
}

#[test]
fn only_a_marker_left_behind_is_raised_by_hand() {
    for (code, expected) in [
        ("editor.set_body_color_variant_stale(true);", 1),
        (
            "editor\n    .set_body_color_variant_stale(\n        true);",
            1,
        ),
        ("editor.set_body_color_variant_stale(false);", 0),
        ("// editor.set_body_color_variant_stale(true);", 0),
    ] {
        let found = raised_markers(&[sample(COLOR_ROWS, code)]);
        assert_eq!(found.len(), expected, "{code}");
    }
    let found = raised_markers(&sources("tests", "rs"));
    let paths: Vec<_> = found.iter().map(|hit| hit.path.as_str()).collect();
    assert_eq!(paths, [MARKER_LEFT_BEHIND]);
}

#[test]
fn no_generated_row_has_a_checked_twin() {
    let tables: Vec<(String, RowKeys)> = sources("tests/ui_harness/scenarios/coverage", "rs")
        .iter()
        .filter(|file| {
            file.path()
                .strip_prefix(ROWS)
                .is_some_and(|rest| rest.starts_with("rows_"))
        })
        .map(|file| (file.path().to_owned(), row_keys(file)))
        .collect();
    assert_eq!(dead_rows(&tables), [] as [String; 0]);
    let generated: usize = tables.iter().map(|(_, keys)| keys.generated.len()).sum();
    let checked: usize = tables.iter().map(|(_, keys)| keys.checked.len()).sum();
    assert!(generated >= 500, "only {generated} generated rows were read");
    assert!(checked >= 90, "only {checked} checked rows were read");
}

#[test]
fn a_dead_row_is_found_in_both_ways_to_write_a_key() {
    let text = r"const A: &[Row] = rows!(MainWindow, Main, Editor, false;
    EditorModel.invoke_solve();
    EditorModel.invoke_save_tier(Default::default());
    SettingsModel.invoke_backdrop_changed(0);
    SettingsModel.invoke_backdrop_changed(1);
    ShortcutsModel.invoke_copy_markdown() => Captures::Copies;
    // EditorModel.invoke_undo();
);
const B: &[Row] = checked_rows!(Editor, true;
    EditorModel.invoke_save_tier => stale_revision;
    HelpModel.open => help_opens;
    HelpModel.open => help_opens_again;
);
fn f() { editor.invoke_solve(); match row { Invoke::Main(f) => f(ui) } }";
    let table = |path: &str, code: &str| (path.to_owned(), row_keys(&sample(path, code)));
    let first = table("a.rs", text);
    let keys = |rows: &[(String, usize)]| {
        rows.iter()
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        keys(&first.1.generated),
        [
            "EditorModel.solve",
            "EditorModel.save_tier",
            "SettingsModel.backdrop_changed",
            "SettingsModel.backdrop_changed",
            "ShortcutsModel.copy_markdown",
        ]
    );
    assert_eq!(
        keys(&first.1.checked),
        ["EditorModel.save_tier", "HelpModel.open", "HelpModel.open"]
    );

    let twin = concat!(
        "EditorModel.save_tier: a.rs:",
        "3 never runs, a.rs:",
        "10 is the checked row"
    );
    assert_eq!(dead_rows(std::slice::from_ref(&first)), [twin]);
    let tables = [first, table("b.rs", "    EditorModel.solve => solved;")];
    assert_eq!(
        dead_rows(&tables),
        [
            concat!(
                "EditorModel.solve: a.rs:",
                "2 never runs, b.rs:",
                "1 is the checked row"
            ),
            twin,
        ]
    );
}

#[test]
fn one_place_gives_the_design_a_material() {
    const ROW: &str = "tests/ui_harness/scenarios/coverage/a.rs";
    let call = "editor.invoke_apply_named_material(name, 0.0)";
    for (path, text, expected) in [
        (ROW, call, 1),
        (ROW, "editor\n    .invoke_apply_named_material(name, 0.0)", 1),
        (ROW, "// editor.invoke_apply_named_material(name, 0.0)", 0),
        (
            ROW,
            "EditorModel.invoke_apply_named_material(slint::SharedString::default(), \
             Default::default());",
            0,
        ),
        (HELPERS, call, 0),
        ("tests/ui_harness/scenarios/own_material.rs", call, 0),
    ] {
        let found = material_calls(&[sample(path, text)]);
        assert_eq!(found.len(), expected, "{path}: {text}");
    }
    let files = sources("tests/ui_harness/scenarios", "rs");
    assert_eq!(material_calls(&files), [] as [Breach; 0]);
}

#[test]
fn no_row_presses_a_typical_zoning_twice() {
    let press = "zoning.invoke_apply_typical_pattern(0);";
    for (text, expected) in [
        (press.to_owned(), 0),
        (format!("{press}\n{press}"), 1),
        (
            "fn zoned_sapphire(ui: &Ui) {\n    for _ in 0..2 {}\n}".to_owned(),
            1,
        ),
        (
            "fn zoned_sapphire(ui: &Ui) {\n}\nfn other() {\n    for _ in 0..2 {}\n}".to_owned(),
            0,
        ),
    ] {
        let found = repeated_presses(&sample(COLOR_ROWS, &text));
        assert_eq!(found.len(), expected, "{text}");
    }
    assert_eq!(repeated_presses(&source(COLOR_ROWS)), [] as [Breach; 0]);
}

#[test]
fn no_color_row_writes_whose_stone_is_shown() {
    for (text, expected) in [
        (
            "viewport.set_view_owner(2);\nviewport.set_shows_editor_design(false);",
            2,
        ),
        ("let owner = viewport.get_view_owner();", 0),
        ("// viewport.set_view_owner(2);", 0),
    ] {
        let found = owner_writes(&sample(COLOR_ROWS, text));
        assert_eq!(found.len(), expected, "{text}");
    }
    for path in COLOR_FILES {
        assert_eq!(owner_writes(&source(path)), [] as [Breach; 0], "{path}");
    }
}
