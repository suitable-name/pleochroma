//! Every name a Slint file imports is used by that file.

use std::{collections::HashSet, path::Path};

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::{Breach, SourceText};

use super::{KIT_UI, app, known::assert_known};

const UNUSED_IMPORT: &str = "unused_import";

/// A character of a Slint name, after `_` is written `-`.
fn name_character(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '-'
}

/// The whole words of `code`. A name never starts with `-`, so a leading one is a minus sign.
fn words(code: &str) -> impl Iterator<Item = &str> {
    code.split(|ch: char| !name_character(ch))
        .map(|word| word.trim_start_matches('-'))
}

/// The names the import statements of `code` bind (the one after `as`, if there is one), and
/// `code` without those statements.
fn split_imports(code: &str) -> (Vec<&str>, String) {
    const KEYWORD: &str = "import";
    let mut names = Vec::new();
    let mut rest = String::new();
    let mut kept = 0;
    for (at, _) in code.match_indices(KEYWORD) {
        if at < kept || code[..at].chars().next_back().is_some_and(name_character) {
            continue;
        }
        let Some(list) = code[at + KEYWORD.len()..].trim_start().strip_prefix('{') else {
            continue;
        };
        let Some((list, after)) = list.split_once('}') else {
            continue;
        };
        names.extend(list.split(',').filter_map(|part| part.split_whitespace().next_back()));
        rest.push_str(&code[kept..at]);
        rest.push(' ');
        kept = code.len() - after.len() + after.find(';').map_or(after.len(), |semi| semi + 1);
    }
    rest.push_str(&code[kept..]);
    (names, rest)
}

/// The imported names that occur nowhere outside the import statements, with `_` written `-`.
pub fn unused_imports(text: &SourceText) -> Vec<String> {
    let code = text.code().replace('_', "-");
    let (names, rest) = split_imports(&code);
    let used: HashSet<&str> = words(&rest).collect();
    names
        .into_iter()
        .filter(|name| !used.contains(name))
        .map(str::to_owned)
        .collect()
}

/// One breach for each unused import of one file, at the line that names it.
fn breaches_in(path: &str, content: &str) -> Vec<Breach> {
    let source = SourceText::new(path, content)
        .unwrap_or_else(|| panic!("{path}: unsupported source"));
    let code = source.code().replace('_', "-");
    unused_imports(&source)
        .into_iter()
        .map(|name| {
            let above = code.lines().take_while(|line| !words(line).any(|word| word == name));
            Breach {
                path: path.to_owned(),
                line: above.count() + 1,
                rule: UNUSED_IMPORT,
                text: name,
                words: Vec::new(),
            }
        })
        .collect()
}

/// The unused imports of the app's Slint files; the UI kit is not part of the app.
fn app_breaches() -> Vec<Breach> {
    app()
        .files
        .iter()
        .filter(|file| {
            Path::new(&file.path).extension().is_some_and(|extension| extension == "slint")
                && !file.path.starts_with(KIT_UI)
        })
        .flat_map(|file| {
            let content = std::str::from_utf8(&file.bytes)
                .unwrap_or_else(|error| panic!("{}: {error}", file.path));
            breaches_in(&file.path, content)
        })
        .collect()
}

/// The Slint files of the tilt chart, the Paths gallery, the preferences and the batch dialog.
const SCREEN_FILES: [&str; 12] = [
    "ui/components/paths_gallery.slint",
    "ui/components/pattern_map_pair.slint",
    "ui/components/performance_graph/tilt_curve_chart.slint",
    "ui/components/performance_graph/tilt_overlay_controls.slint",
    "ui/components/performance_graph/tilt_video_export_section.slint",
    "ui/components/performance_graph/tilt_video_frame_options.slint",
    "ui/components/performance_graph/tilt_video_quality.slint",
    "ui/components/performance_graph_dialog.slint",
    "ui/components/pill_button.slint",
    "ui/components/preferences_dialog.slint",
    "ui/components/preview_batch_dialog.slint",
    "ui/components/proportion_verdicts.slint",
];

#[test]
fn the_gallery_uses_what_it_imports() {
    for path in SCREEN_FILES {
        assert_eq!(unused_imports(&source(path)), [] as [String; 0], "{path}");
    }
}

#[test]
fn every_slint_import_is_used() {
    let cases: &[(&str, &[&str])] = &[
        (r#"import { A } from "a.slint"; component X { a := A {} }"#, &[]),
        (r#"import { A } from "a.slint"; // A is not used"#, &["A"]),
        (r#"import { Row } from "a.slint"; property <RowItem> r;"#, &["Row"]),
        (r#"import { EditorModel } from "a.slint"; x: BodyColorEditorModel.y;"#, &["EditorModel"]),
        (r#"import { A } from "a.slint"; text: "\{A.n} mm";"#, &[]),
        (r#"import { A } from "a.slint"; export { A }"#, &[]),
        (r#"export { A } from "a.slint";"#, &[]),
        (r#"import { A as B } from "a.slint"; b := B {}"#, &[]),
        (r#"import { A as B } from "a.slint"; a := A {}"#, &["B"]),
        ("import {\n    A,\n    B,\n} from \"a.slint\";\nb := B {}", &["A"]),
        (r#"import "font.ttf";"#, &[]),
        (r#"import { my-part } from "a.slint"; p := my_part {}"#, &[]),
        (r#"import { A } from "a.slint"; text: "A";"#, &["A"]),
        (r#"import { A, B } from "a.slint";"#, &["A", "B"]),
        (r#"import { A } from "a.slint"; x: -A.n;"#, &[]),
    ];
    for &(text, expected) in cases {
        let source = SourceText::new("a.slint", text).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(unused_imports(&source), expected, "{text}");
    }

    assert_known(UNUSED_IMPORT, &app_breaches());

    let path = "ui/components/material_editor/lch_editor.slint";
    let with_import = format!(
        "import {{ EditorModel }} from \"../../models/editor.slint\";\n{}",
        source(path).text()
    );
    let found: Vec<_> = breaches_in(path, &with_import)
        .into_iter()
        .map(|hit| (hit.line, hit.text))
        .collect();
    assert_eq!(found, [(1, "EditorModel".to_owned())]);
}

#[test]
fn a_name_inside_a_longer_name_is_no_use() {
    let cases: &[(&str, &[&str])] = &[
        (
            r#"import { EditorModel } from "a.slint"; X { y: BodyColorEditorModel.tone; }"#,
            &["EditorModel"],
        ),
        (
            r#"import { EditorModel } from "a.slint"; X { y: EditorModel.tone; }"#,
            &[],
        ),
        (
            r#"import { EditorModel } from "a.slint"; // EditorModel.tone"#,
            &["EditorModel"],
        ),
        (
            r#"import { EditorModel } from "a.slint"; export { EditorModel }"#,
            &[],
        ),
    ];
    for &(text, expected) in cases {
        let sample = SourceText::new("a.slint", text).expect("a Slint sample");
        assert_eq!(unused_imports(&sample), expected, "{text}");
    }
}
