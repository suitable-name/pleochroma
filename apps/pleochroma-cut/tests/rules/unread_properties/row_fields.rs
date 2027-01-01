//! The fields of the row structs of the models: each is read by a component.

use std::collections::HashSet;

use pleochroma_rules::{Breach, SourceText};

use super::{Files, Token, app_files, borrowed, before, globals, slint_code, tokens, word};
use crate::known::assert_known;

pub(super) const UNREAD_ROW_FIELD: &str = "unread_row_field";

/// Fields no component reads on purpose, each with its reason.
pub(super) const NOT_DRAWN: &[(&str, &str)] = &[
    (
        "TuneTierRow.tier",
        "the tests of the tier list read the position a row had at the last look",
    ),
    (
        "ActivityItem.kind",
        "the tutorial videos and the screenshots wait for the end of one kind of work",
    ),
    (
        "TemplateCardData.designed_for",
        "the New Design gallery test checks the Oval card's material attribution and the blank card's empty attribution",
    ),
];

/// One field of an `export struct` of a model file.
struct Field {
    path: String,
    line: usize,
    row: String,
    name: String,
}

impl Field {
    fn label(&self) -> String {
        format!("{}.{}", self.row, self.name.replace('-', "_"))
    }
}

/// The fields of the exported structs in `tokens`.
///
/// The field `id` is left out: it is the key the lists are kept by and the argument of the
/// row's callbacks.
fn fields_of(path: &str, tokens: &[Token<'_>]) -> Vec<Field> {
    let mut found = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if token.text != "struct" || before(tokens, index, 1) != "export" {
            continue;
        }
        let row = word(tokens, index + 1);
        let mut at = index + 3;
        while at < tokens.len() && word(tokens, at) != "}" {
            let name = word(tokens, at);
            let declared = word(tokens, at + 1) == ":" && matches!(before(tokens, at, 1), "{" | ",");
            if declared && name != "id" {
                found.push(Field {
                    path: path.to_owned(),
                    line: tokens[at].line + 1,
                    row: row.to_owned(),
                    name: name.to_owned(),
                });
            }
            at += 1;
        }
    }
    found
}

/// The types a callback takes by value: Rust reads their fields, no component has to.
fn handed_to_rust(tokens: &[Token<'_>]) -> Vec<String> {
    let mut found = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if token.text != "callback" || word(tokens, index + 2) != "(" {
            continue;
        }
        let mut at = index + 3;
        while at < tokens.len() && word(tokens, at) != ")" {
            let alone = matches!(before(tokens, at, 1), "(" | "," | ":")
                && matches!(word(tokens, at + 1), "," | ")");
            if alone {
                found.push(word(tokens, at).to_owned());
            }
            at += 1;
        }
    }
    found
}

/// Whether the Slint file at `path` imports from the model file called `file`.
fn imports(path: &str, text: &str, file: &str) -> bool {
    SourceText::new(path, text)
        .unwrap_or_else(|| panic!("{path}: unsupported source"))
        .literals()
        .iter()
        .any(|literal| literal.import && literal.text.rsplit('/').next() == Some(file))
}

/// The names that stand behind a `.` in the code of one file.
///
/// A name right behind one of the `owners` is a member of that global, not a field.
fn accessed(path: &str, text: &str, owners: &HashSet<String>) -> HashSet<String> {
    let code = slint_code(path, text);
    let tokens = tokens(&code);
    (0..tokens.len())
        .filter(|&index| word(&tokens, index) == ".")
        .filter(|&index| {
            !(owners.contains(before(&tokens, index, 1)) && before(&tokens, index, 2) != ".")
        })
        .map(|index| word(&tokens, index + 1).to_owned())
        .collect()
}

/// The fields of the models' row structs that no component reads.
///
/// The model file and the files that import it are searched.
/// A field `f` counts as read where `.f` stands as a whole name in the code, also in an
/// assignment or an interpolation; `_` and `-` are equal. A name that another struct of an
/// importing file has too can hide a dead field (`PathsChip.label` behind
/// `PathsFigureRow.label`). A struct that a callback takes by value is left out.
fn unread_fields(models: &Files<'_>, ui: &Files<'_>) -> Vec<Breach> {
    let owners: HashSet<String> = models
        .iter()
        .flat_map(|&(path, text)| globals(path, text))
        .map(|global| global.name)
        .collect();
    let codes: Vec<String> = models
        .iter()
        .map(|&(path, text)| slint_code(path, text))
        .collect();
    let handed: HashSet<String> = codes
        .iter()
        .flat_map(|code| handed_to_rust(&tokens(code)))
        .collect();
    let mut found = Vec::new();
    for (&(path, text), code) in models.iter().zip(&codes) {
        let file = path.rsplit('/').next().unwrap_or(path);
        let mut read = accessed(path, text, &owners);
        for &(user, user_text) in models.iter().chain(ui) {
            if user != path && imports(user, user_text, file) {
                read.extend(accessed(user, user_text, &owners));
            }
        }
        for field in fields_of(path, &tokens(code)) {
            if handed.contains(&field.row) || read.contains(&field.name) {
                continue;
            }
            found.push(Breach {
                path: field.path.clone(),
                line: field.line,
                rule: UNREAD_ROW_FIELD,
                text: field.label(),
                words: Vec::new(),
            });
        }
    }
    found
}

/// The `hits` that `table` does not keep from the components.
fn without_kept(hits: Vec<Breach>, table: &[(&str, &str)]) -> Vec<Breach> {
    hits.into_iter()
        .filter(|hit| !table.iter().any(|&(label, _)| label == hit.text))
        .collect()
}

/// The entries of `table` that name no field nobody reads, or give no reason.
///
/// A member of a global that has the field's name does not count as reading it here.
pub(super) fn stale_fields(
    table: &[(&str, &str)],
    models: &Files<'_>,
    ui: &Files<'_>,
) -> Vec<String> {
    let unread: HashSet<String> = unread_fields(models, ui)
        .into_iter()
        .map(|hit| hit.text)
        .collect();
    table
        .iter()
        .filter(|&&(field, reason)| {
            !unread.contains(field) || reason.split_whitespace().count() < 3
        })
        .map(|&(field, _)| field.to_owned())
        .collect()
}

/// The labels reported for one model file and one component.
fn reported(model: &str, component: &str) -> Vec<String> {
    unread_fields(
        &[("ui/models/a.slint", model)],
        &[("ui/components/c.slint", component)],
    )
    .into_iter()
    .map(|hit| hit.text)
    .collect()
}

#[test]
fn every_field_of_a_model_row_is_read() {
    let model = "export struct Row { id: int, unit: string } \
                 export global A { in property <string> unit; }";
    let imported = r#"import { Row, A } from "../models/a.slint";"#;
    let cases: &[(&str, bool)] = &[
        ("X { text: A.unit; }", true),
        ("X { text: row.unit; }", false),
        ("X { text: root.A.unit; }", false),
        ("X { }", true),
        ("// row.unit\nX { }", true),
        (r#"X { text: "row.unit"; }"#, true),
        (r#"X { y: { unit: "g" }; }"#, true),
        ("X { text: row.unit_text; }", true),
    ];
    for &(body, expected) in cases {
        let component = format!("{imported}\n{body}");
        let found = reported(model, &component);
        assert_eq!(
            found.iter().any(|label| label == "Row.unit"),
            expected,
            "{body}: {found:?}"
        );
        assert!(!found.iter().any(|label| label == "Row.id"), "{body}");
    }
    assert_eq!(reported(model, "X { text: other.unit; }"), ["Row.unit"]);
    let own = "export struct Row { id: int, unit: string }\n\
        export global A { out property <string> x: root.current.unit; }";
    assert_eq!(reported(own, ""), [] as [String; 0]);
    let dashed = "export struct Row { id: int, my_unit: string }";
    let component = format!("{imported}\nX {{ text: row.my-unit; }}");
    assert_eq!(reported(dashed, &component), [] as [String; 0]);
    let by_value = "export struct Row { n: int }\n\
        export global A { pure callback ask(Row) -> bool; }";
    assert_eq!(reported(by_value, ""), [] as [String; 0]);
    let listed = "export struct Row { n: int }\n\
        export global A { pure callback ask([Row]) -> bool; }";
    assert_eq!(reported(listed, ""), ["Row.n"]);

    let sample = format!("{imported}\nX {{ }}");
    let unread = || {
        unread_fields(
            &[("ui/models/a.slint", model)],
            &[("ui/components/c.slint", sample.as_str())],
        )
    };
    let kept = without_kept(unread(), &[("Row.unit", "tests wait for it here")]);
    assert!(kept.iter().all(|hit| hit.text != "Row.unit"));
    let listed: Vec<String> = without_kept(unread(), &[])
        .into_iter()
        .map(|hit| hit.text)
        .collect();
    assert_eq!(listed, ["Row.unit"]);

    let app = app_files();
    let raw = unread_fields(&borrowed(&app.models), &borrowed(&app.ui));
    let current = without_kept(raw.clone(), NOT_DRAWN);
    assert_known(UNREAD_ROW_FIELD, &current);

    for field in ["ActivityItem.kind", "TemplateCardData.designed_for"] {
        let without_field: Vec<_> = NOT_DRAWN
            .iter()
            .copied()
            .filter(|&(name, _)| name != field)
            .collect();
        let exposed: Vec<_> = without_kept(raw.clone(), &without_field)
            .into_iter()
            .filter(|hit| !current.iter().any(|kept| kept.text == hit.text))
            .map(|hit| hit.text)
            .collect();
        assert_eq!(exposed, [field]);
    }
}
