//! Fixtures that show what the scan of the changed texts sees and what it leaves alone.

use super::{phrase_problems, rule_breaks, units::units};

const SPELLED: &str = concat!("colo", "ur");
const NAMED: &str = concat!("Gem", "Ray");
const LAMP: &str = concat!("U", "V");
const PHRASE: &str = "Table up under the tray.";

/// The rules `source`, read as the file `path`, breaks beside [`PHRASE`], or the count that
/// is wrong.
fn found(path: &str, source: &str, times: usize) -> Vec<String> {
    phrase_problems(&units(path, source), PHRASE, times)
}

/// Fails when a forbidden word on the second line of a joined label or message is not
/// seen, or when the lines are not read as one decoded unit.
#[test]
fn a_word_on_the_second_line_of_a_joined_text_is_seen() {
    let label = format!("Text {{ text: \"{PHRASE} \"\n    + \"A {SPELLED}.\"; }}\n");
    let continued = format!("let t = \"{PHRASE} \\\n     A {SPELLED}.\";\n");
    let concatenated = format!("const T: &str = concat!(\"{PHRASE}\", \" A {SPELLED}.\");\n");
    for (path, source) in [
        ("label.slint", label),
        ("continued.rs", continued),
        ("concatenated.rs", concatenated),
    ] {
        assert_eq!(units(path, &source), [format!("{PHRASE} A {SPELLED}.")]);
        assert_eq!(found(path, &source, 1).len(), 1, "{path}");
    }
    let marked = "Tooltip { text: @markdown(\"Rocked by 3\\u{b0}, \\\"as\\nwritten\\\".\"); }";
    assert_eq!(
        units("marked.slint", marked),
        ["Rocked by 3\u{b0}, \"as written\"."]
    );
    let entry = format!("- {PHRASE}\n  A {SPELLED}.\n");
    assert_eq!(found("entry.md", &entry, 1).len(), 1);
}

/// Fails when only the first of two units that hold a phrase is checked.
#[test]
fn a_word_in_a_repeated_entry_is_seen() {
    let source =
        format!("Text {{ text: \"{PHRASE}\"; }}\nText {{ text: \"{PHRASE} Unlike {NAMED}.\"; }}\n");
    assert_eq!(found("twice.slint", &source, 2).len(), 1);
    assert_eq!(found("twice.slint", &source, 1).len(), 2, "the count too");
}

/// Fails when a phrase that stands in a comment only is taken for a text, or when a
/// missing phrase passes.
#[test]
fn a_comment_is_no_text_and_a_missing_phrase_fails() {
    let slint = format!("// {PHRASE}\n/* {PHRASE} */\nText {{ text: \"Nothing\"; }}\n");
    let rust = format!("/// {PHRASE}\nconst A: &str = \"Nothing\";\n");
    let manual = format!("<!-- {PHRASE} -->\nNothing.\n");
    for (path, source) in [("a.slint", slint), ("a.rs", rust), ("a.md", manual)] {
        assert_eq!(found(path, &source, 1).len(), 1, "{path}");
    }
}

/// Fails when a forbidden word in a comment, the label of the lamps' group or another
/// unit of the same file is held against the checked text.
#[test]
fn comments_and_exempt_data_stay_allowed() {
    let slint = format!(
        "// The {LAMP} lamps and the {SPELLED}.\n\
         property <string> chip: root.group == 2 ? \"Analysis\" : \"{LAMP}\";\n\
         Text {{ text: \"{PHRASE}\"; }} // {NAMED}\n"
    );
    assert_eq!(found("exempt.slint", &slint, 1), [] as [String; 0]);
    let manual = format!("{PHRASE}\n\n- A {SPELLED}.\n| {LAMP} | {NAMED} |\n");
    assert_eq!(found("exempt.md", &manual, 1), [] as [String; 0]);
}

/// Fails when a message with a text inside `\{..}` is not read whole, or when an inner text is
/// no unit of its own.
#[test]
fn a_literal_inside_an_interpolation_is_a_unit_of_its_own() {
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "a.slint",
            r#"Text { text: "\{root.a ? "Table up" : "Table down"} now"; }"#,
            &[
                r#"{root.a ? "Table up" : "Table down"} now"#,
                "Table up",
                "Table down",
            ],
        ),
        (
            "a.slint",
            r#"Text { text: "\{root.a ? "one" : "two"} left" + " over"; }"#,
            &[r#"{root.a ? "one" : "two"} left over"#, "one", "two"],
        ),
        (
            "a.slint",
            r#"import { A } from "a.slint"; Text { text: "b"; }"#,
            &["b"],
        ),
        ("a.rs", r#"const A: char = '"'; const B: &str = "x";"#, &["x"]),
    ];
    for &(path, source, expected) in cases {
        assert_eq!(units(path, source), expected, "{source}");
    }
}

/// Fails when a word that tells of a change passes, or when an app label that holds
/// such a word is refused.
#[test]
fn words_of_a_change_are_refused_outside_labels() {
    for told in [
        "It is no longer lit.",
        "It works as before.",
        "A new figure.",
        "Now measured.",
        "Not rated yet.",
    ] {
        assert_eq!(rule_breaks(told).len(), 1, "{told}");
    }
    for kept in [
        "Choose **New Design** to start.",
        "The button \"Not yet\" closes it.",
        "Known renewal.",
    ] {
        assert_eq!(rule_breaks(kept), [] as [&str; 0], "{kept}");
    }
}
