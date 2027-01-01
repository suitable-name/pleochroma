//! The gear list stands in Rust alone: no Slint file lists the gears.

use pleochroma_cut_test_support::app_source::sources;
use pleochroma_rules::SourceText;

/// Whether `text` names both 77 and 120 teeth, as whole strings or as bare numbers.
fn lists_gears(text: &SourceText) -> bool {
    let code = text.code();
    ["77", "120"].into_iter().all(|gear| {
        text.literals().iter().any(|literal| literal.text == gear) || bare_number(&code, gear)
    })
}

/// Whether `code` holds `number` as a number of its own, `number.0` too: no letter or `%` behind
/// it and no other digits after a point.
fn bare_number(code: &str, number: &str) -> bool {
    code.match_indices(number).any(|(at, _)| {
        let before = code[..at]
            .chars()
            .next_back()
            .is_some_and(|ch| ch.is_alphanumeric() || ch == '_' || ch == '.' || ch == '-');
        let rest = &code[at + number.len()..];
        let rest = rest.strip_prefix(".0").unwrap_or(rest);
        let behind = rest
            .chars()
            .next()
            .is_some_and(|ch| ch.is_alphanumeric() || ch == '_' || ch == '%');
        let fraction = rest
            .strip_prefix('.')
            .is_some_and(|digits| digits.starts_with(|ch: char| ch.is_ascii_digit()));
        !before && !behind && !fraction
    })
}

/// Whether `folded` names the property `name` as a whole name.
fn names_property(folded: &str, name: &str) -> bool {
    let part = |ch: char| ch.is_alphanumeric() || ch == '-' || ch == '_';
    folded.match_indices(name).any(|(at, _)| {
        !folded[..at].ends_with(part) && !folded[at + name.len()..].starts_with(part)
    })
}

#[test]
fn no_slint_file_lists_the_gears() {
    let sample = |text: &str| {
        lists_gears(&SourceText::new("a.slint", text).expect("a Slint sample"))
    };
    assert!(sample("t: i == 2 ? 77.0 : (i == 5 ? 120.0 : 0.0);"));
    assert!(sample(r#"model: ["77", "120"];"#));
    assert!(!sample("width: 120px; height: 77%;"));
    assert!(!sample(r#"model: ["120"];"#));
    assert!(!sample("a: 1200; b: 77;"));
    assert!(!sample("// 77 and 120 teeth\n"));

    let ui = sources("ui", "slint");
    let listed: Vec<_> = ui
        .iter()
        .filter(|file| lists_gears(file))
        .map(|file| file.path().to_owned())
        .collect();
    assert!(listed.is_empty(), "{listed:?}");
    for file in &ui {
        let folded = file.folded();
        assert!(
            !names_property(&folded, "EditorModel.gear-index"),
            "{}",
            file.path()
        );
        if file.path() == "ui/models/editor.slint" {
            assert!(!folded.contains("property <int> gear-index:"), "{}", file.path());
        }
    }
}
