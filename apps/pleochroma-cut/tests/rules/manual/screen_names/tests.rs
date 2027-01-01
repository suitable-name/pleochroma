//! Tests of the reader of the names on screen.

use pleochroma_rules::SourceText;

use super::{Found, ScreenNames};

const DRAWN: Found = Found::Drawn {
    advanced_only: false,
};
const ADVANCED: Found = Found::Drawn {
    advanced_only: true,
};
const SPOKEN: Found = Found::SpokenOnly;
const MISSING: Found = Found::Missing;

const COMPONENTS: &str = r#"
component Item {
    in property <string> text;
    in property <string> label: "Default";
    in property <string> hint;
    accessible-label: root.label;
    Text { text: root.text; }
    Tooltip { Text { text: root.hint; } }
}
component Row {
    in property <string> label;
    Text { text: "\{root.label}:"; }
}
component Card {
    in property <string> label;
    Item { label: root.label; }
}
"#;

fn source(path: &str, text: &str) -> SourceText {
    SourceText::new(path, text).unwrap_or_else(|| panic!("read {path}"))
}

fn names(slint: &[&str], rust: &str) -> ScreenNames {
    let slint: Vec<_> = slint.iter().map(|text| source("sample.slint", text)).collect();
    ScreenNames::from_sources(&slint, &[source("sample.rs", rust)])
}

const ITEM: &str =
    r#"Item { text: "Concave Tier"; label: "+ Add Concave Tier"; hint: "Opens a form."; }"#;

/// A line of Slint beside the components, a name, and what `find` says of it.
const FIND_CASES: &[(&str, &str, Found)] = &[
        (ITEM, "Concave Tier", DRAWN),
        (ITEM, "Concave  Tier", DRAWN),
        (ITEM, "+ Add Concave Tier", SPOKEN),
        (ITEM, "Opens a form.", MISSING),
        ("", "Default", SPOKEN),
        (r#"Row { label: "Alone"; }"#, "Alone", DRAWN),
        (r#"Card { label: "Start"; }"#, "Start", SPOKEN),
        (r#"Item { label: "Twice"; } Row { label: "Twice"; }"#, "Twice", DRAWN),
        (
            r#"Other { label: "Elsewhere"; reader_label: "Read"; action-hint: "Tip"; }"#,
            "Elsewhere",
            DRAWN,
        ),
        (r#"Other { reader_label: "Read"; }"#, "Read", SPOKEN),
        (r#"Other { action-hint: "Tip"; }"#, "Tip", MISSING),
        (
            r#"component W { in property <string> label; width: root.label == "" ? 0px : 9px; }
            W { label: "Sized"; }"#,
            "Sized",
            DRAWN,
        ),
        (
            r#"component Loop { in property <string> p; Loop { p: root.p; } }
            Loop { p: "Round"; }"#,
            "Round",
            DRAWN,
        ),
        (
            r#"Text { accessible-label: "Heard"; } Text { text: "Heard"; }"#,
            "Heard",
            DRAWN,
        ),
        (r#"Tooltip { Text { text: "In a Tip"; } }"#, "In a Tip", MISSING),
        (
            r#"TouchArea { clicked => { Model.status = "Saved Now"; } }"#,
            "Saved Now",
            DRAWN,
        ),
        (
            r#"for name[i] in ["General", "Network"]: Text { text: name; }"#,
            "Network",
            DRAWN,
        ),
        (r#"import { A } from "a.slint";"#, "a.slint", MISSING),
        (
            r#"if GuideModel.shows_advanced(): MenuItem { title: "Edit as Text..."; }"#,
            "Edit as Text\u{2026}",
            ADVANCED,
        ),
        (
            r#"if GuideModel.shows_advanced(): MenuItem { title: "Edit as Text..."; }
            MenuItem { title: "Edit as Text..."; }"#,
            "Edit as Text...",
            DRAWN,
        ),
        (r#"Text { text: "Angle:"; }"#, "Angle", DRAWN),
        ("", "Nowhere", MISSING),
];

/// Pins that `find` tells a drawn name from a spoken one and a hint by what the component does
/// with the property, and knows a control of the Advanced interface.
#[test]
fn the_reader_tells_drawn_spoken_hint_and_advanced_apart() {
    for &(line, name, expected) in FIND_CASES {
        assert_eq!(names(&[COMPONENTS, line], "").find(name), expected, "{line}: {name}");
    }
    let rust = names(
        &[COMPONENTS],
        r#"let a = "From Rust"; tracing::info!("Only Logged"); warn!("Logged {}", "Too"); show(format!("Shown"));"#,
    );
    for (name, expected) in [
        ("From Rust", DRAWN),
        ("Shown", DRAWN),
        ("Only Logged", MISSING),
        ("Too", MISSING),
    ] {
        assert_eq!(rust.find(name), expected, "{name}");
    }
}

const PART: &str = r#"component P inherits Rectangle { Text { text: "A"; } }"#;

/// Slint sources that draw `A`, and whether only the Advanced interface does.
const GATE_CASES: &[(&[&str], bool)] = &[
        (&[r#"if root.advanced && root.x: Text { text: "A"; }"#], true),
        (&[r#"if root.x || GuideModel.shows_advanced(): Text { text: "A"; }"#], false),
        (&[r#"if !GuideModel.shows_advanced(): Text { text: "A"; }"#], false),
        (&[r#"if (root.advanced) && root.x: Text { text: "A"; }"#], true),
        (&[r#"if (root.advanced || root.x) && root.y: Text { text: "A"; }"#], false),
        (&[r#"Rectangle { visible: root.advanced; Text { text: "A"; } }"#], true),
        (&[r#"Rectangle { visible: root.x; Text { text: "A"; } }"#], false),
        (&[r#"for row in root.rows: Text { text: "A"; }"#], false),
        (
            &[r#"component C {
                property <bool> a: GuideModel.shows_advanced();
                property <bool> b: self.a && self.x;
                if root.b: Text { text: "A"; }
            }"#],
            true,
        ),
        (
            &[r#"component P inherits Rectangle { Text { text: "A"; } }
            component H inherits P { }
            if root.advanced: H { }"#],
            true,
        ),
        (
            &[r#"component C { menu := PopupWindow {
                property <bool> shown: self.advanced && self.x;
                if menu.shown: Text { text: "A"; }
            } }"#],
            true,
        ),
        (
            &[r#"component C { menu := PopupWindow {
                property <bool> shown: self.x;
                if menu.shown: Text { text: "A"; }
            } }"#],
            false,
        ),
        (
            &[r#"if root.advanced: Rectangle { Rectangle { Rectangle { Text { text: "A"; } } } }"#],
            true,
        ),
        (&[PART, r"if root.advanced: P { }"], true),
        (&[PART, r"if root.advanced: P { } P { }"], false),
        (&[PART, r"component Q { P { } } if root.advanced: Q { }"], true),
        (
            &[r#"component Aa { Text { text: "A"; } Bb { } } component Bb { Aa { } }"#],
            false,
        ),
        (&[PART], false),
];

/// Pins that a control is Advanced only when every way to it goes through a gate.
#[test]
fn a_gate_is_followed_through_properties_and_components() {
    for &(slint, advanced_only) in GATE_CASES {
        assert_eq!(
            names(slint, "").find("A"),
            Found::Drawn { advanced_only },
            "{slint:?}"
        );
    }
    let both = names(&[r#"if root.advanced: Text { text: "A"; }"#], r#"let a = "A";"#);
    assert_eq!(both.find("A"), ADVANCED);
}

const JOINED: &str = r#"
Text { text: "Show " + root.n + " matching designs"; }
Text { text: "Tier \{root.n} of \{root.m}"; }
Text { text: root.ok ? "Solved" : "Not solved"; }
ComboBox { model: ["Low", "Medium", "High"]; }
Tooltip { Text { text: "Opens the form."; } }
Rectangle { accessible-label: "Library design: shown as " + root.m; }
"#;

const JOINED_RUST: &str = r#"
let a = format!("{shown} of {total} designs match");
let b = format!("This cut away {label}: all {} of its facets.", n);
let c = format!("{a}: {b}");
tracing::warn!("Only Logged");
"#;

/// Pins that `says` accepts the parts the program joins, and nothing that only shares a word
/// with them, and that a name with a placeholder is found by the role of its text.
#[test]
fn a_quote_matches_a_text_joined_at_run_time() {
    let names = names(&[JOINED], JOINED_RUST);
    for quote in [
        "Show 12 matching designs",
        "Show \u{2039}N\u{203a} matching designs",
        "Show ... matching designs",
        "Show matching designs",
        "Tier 3 of 9",
        "5 of 40 designs match",
        "Solved",
        "Not solved",
        "Medium",
        "Opens the form.",
        "This cut away P2: all 8 of its facets.",
        "Not solved.",
    ] {
        assert!(names.says(quote), "{quote}");
    }
    for quote in [
        "Show me",
        "matching designs Show",
        "Show",
        "of",
        "Low Medium High",
        "Only Logged",
        "Unsolved design",
        "P2: all",
        "12",
        "\u{2039}N\u{203a}",
        "",
    ] {
        assert!(!names.says(quote), "{quote}");
    }
    let spoken = "Library design: shown as \u{2039}material\u{203a}";
    for (name, expected) in [
        ("Show \u{2039}N\u{203a} matching designs", DRAWN),
        ("Show \u{2039}N\u{203a} me", MISSING),
        (spoken, SPOKEN),
        ("Opens the \u{2039}form\u{203a}.", MISSING),
    ] {
        assert_eq!(names.find(name), expected, "{name}");
    }
    assert!(names.says(spoken));
}

/// Pins that the error sentences of the shared crates are read: they reach the screen.
#[test]
fn the_reader_sees_the_sentences_of_every_crate() {
    let names = ScreenNames::read();
    for sentence in [
        "the cutting instructions have no tiers",
        "That is not a valid pairing code.",
        "The planes do not close the stone.",
        "Add a Table",
        "Using this design's saved lighting.",
    ] {
        assert!(names.says(sentence), "{sentence}");
    }
    assert!(!names.says("every angle above it is safe to grind today"));
    assert!(matches!(names.find("Solve"), Found::Drawn { .. }));
}

/// Pins the folders that are read: losing one would turn names into breaches or hide them.
#[test]
fn the_reader_reads_the_whole_screen() {
    let names = ScreenNames::read();
    assert!(names.drawn.len() > 2_000, "only {} drawn names", names.drawn.len());
    assert!(names.spoken.len() > 200, "only {} spoken names", names.spoken.len());
    assert!(names.phrases.len() > 1_000, "only {} phrases", names.phrases.len());
    for name in ["Deep Solve", "Retarget...", "Rutile Silk"] {
        assert!(matches!(names.find(name), Found::Drawn { .. }), "{name}");
    }
}

/// Pins that the phone's texts are read apart from the desktop's.
#[test]
fn the_texts_of_the_phone_are_kept_apart() {
    let name = "PAIR WITH A COMPUTER";
    assert_eq!(ScreenNames::read().find(name), MISSING);
    let others = ScreenNames::of_phone_and_web();
    assert!(matches!(others.find(name), Found::Drawn { .. }), "{name}");
}
