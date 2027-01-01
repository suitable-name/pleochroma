//! Every secondary window makes its "?" buttons work, and every help topic is opened somewhere.

use std::collections::BTreeSet;

use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::{SlintTree, SourceText};

const CREATES: &str = "Window::new()";
/// The windows that answer `HelpModel.open_topic` in their own way, and why.
const OWN_HANDLER: &[(&str, &str)] = &[
    ("MainWindow", "setup_help_callbacks opens the help window"),
    ("HelpWindow", "its topics move inside the window"),
];

const TOPIC_LIST: &str = "ui/models/help.slint";
const TOPIC_CONSTANTS: &str = "src/gui/help/topics.rs";

/// The secondary windows `code` creates.
fn secondary_windows(code: &str) -> Vec<String> {
    code.match_indices(CREATES)
        .map(|(at, _)| {
            let start = code[..at]
                .trim_end_matches(|c: char| c.is_alphanumeric() || c == '_')
                .len();
            code[start..at + "Window".len()].to_owned()
        })
        .filter(|name| !OWN_HANDLER.iter().any(|(own, _)| own == name))
        .collect()
}

/// The secondary windows `code` creates, when it does not wire their "?" buttons.
fn unwired_windows(code: &str) -> Vec<String> {
    if code.contains("wire_help_buttons(") {
        return Vec::new();
    }
    secondary_windows(code)
}

fn sample(path: &str, text: &str) -> SourceText {
    SourceText::new(path, text).unwrap_or_else(|| panic!("{path}: unsupported source"))
}

#[test]
fn every_secondary_window_hands_its_help_topics_on() {
    let samples: &[(&str, &[&str])] = &[
        ("let w = PathsWindow::new()?;", &["PathsWindow"]),
        (
            "let w = PathsWindow::new()?; help::wire_help_buttons(&w, &main);",
            &[],
        ),
        (
            "let w = PathsWindow::new()?; // wire_help_buttons(&w, &main);",
            &["PathsWindow"],
        ),
        ("let w = HelpWindow::new()?;", &[]),
        ("let ui = crate::MainWindow::new()?;", &[]),
        (
            "let a = RigWindow::new()?; let b = LocateWindow::new()?;",
            &["RigWindow", "LocateWindow"],
        ),
    ];
    for &(text, expected) in samples {
        assert_eq!(
            unwired_windows(&sample("src/gui/x.rs", text).code()),
            expected,
            "{text}"
        );
    }

    let mut breaches = Vec::new();
    let mut seen = BTreeSet::new();
    for file in production_sources() {
        if !file.path().starts_with("src/gui/") {
            continue;
        }
        let code = file.code();
        seen.extend(secondary_windows(&code));
        breaches.extend(
            unwired_windows(&code)
                .into_iter()
                .map(|name| (file.path().to_owned(), name)),
        );
    }
    assert!(
        breaches.is_empty(),
        "these windows never call `wire_help_buttons`: {breaches:?}"
    );
    assert!(seen.len() >= 8, "saw only {seen:?}");
}

/// The three photo windows have no manual page, so they offer no "?".
#[test]
fn the_photo_windows_have_no_help_button() {
    let has_button = |path: &str| source(path).code().contains("HelpButton");
    for path in [
        "ui/locate_window.slint",
        "ui/rig_window.slint",
        concat!("ui/rough_", "col", "our", "_window.slint"),
    ] {
        assert!(!has_button(path), "{path}");
    }
    assert!(has_button("ui/compare_window.slint"));
}

/// The names of the properties of `HelpTopics`.
fn declared_topics(list: &SourceText) -> Vec<String> {
    let tree = SlintTree::new(list);
    let global = tree
        .blocks()
        .iter()
        .position(|block| {
            block.parent.is_none() && block.component.as_deref() == Some("HelpTopics")
        })
        .unwrap_or_else(|| panic!("{TOPIC_LIST} has no `HelpTopics`"));
    tree.text(global)
        .split("out property <string> ")
        .skip(1)
        .filter_map(|rest| rest.split_once(':'))
        .map(|(name, _)| name.trim().to_owned())
        .collect()
}

/// Whether `code` holds `wanted` with no further character of a name right after it.
fn holds_name(code: &str, wanted: &str) -> bool {
    code.match_indices(wanted).any(|(at, _)| {
        !code[at + wanted.len()..]
            .chars()
            .next()
            .is_some_and(|next| next.is_alphanumeric() || next == '_' || next == '-')
    })
}

/// The topics that neither a component nor shipped Rust opens. The two lists of the topics
/// themselves do not count.
fn unused_topics(names: &[&str], ui: &[SourceText], shipped: &[SourceText]) -> Vec<String> {
    let ui: Vec<String> = ui
        .iter()
        .filter(|file| file.path() != TOPIC_LIST)
        .map(|file| file.code().replace('_', "-"))
        .collect();
    let shipped: Vec<String> = shipped
        .iter()
        .filter(|file| file.path() != TOPIC_CONSTANTS)
        .map(SourceText::code)
        .collect();
    names
        .iter()
        .filter(|name| {
            let property = format!("HelpTopics.{}", name.replace('_', "-"));
            let constant = format!("topics::{}", name.replace('-', "_").to_uppercase());
            !ui.iter().any(|code| holds_name(code, &property))
                && !shipped.iter().any(|code| holds_name(code, &constant))
        })
        .map(|name| (*name).to_owned())
        .collect()
}

#[test]
fn every_help_topic_is_opened_somewhere() {
    let samples: &[(&str, &str, bool)] = &[
        ("ui/a.slint", "component A { b: HelpTopics.tier-form; }", true),
        ("ui/a.slint", "component A { b: HelpTopics.tier_form; }", true),
        ("src/a.rs", "fn a() { open(topics::TIER_FORM); }", true),
        ("ui/a.slint", "// HelpTopics.tier-form", false),
        ("src/a.rs", "// topics::TIER_FORM", false),
        (TOPIC_LIST, "component A { b: HelpTopics.tier-form; }", false),
        ("ui/a.slint", "component A { b: HelpTopics.tier-form-old; }", false),
        (TOPIC_CONSTANTS, "fn a() { open(topics::TIER_FORM); }", false),
    ];
    for &(path, text, used) in samples {
        let one = [sample(path, text)];
        let is_slint = std::path::Path::new(path).extension().is_some_and(|ext| ext == "slint");
        let (ui, shipped): (&[SourceText], &[SourceText]) = if is_slint {
            (&one, &[])
        } else {
            (&[], &one)
        };
        assert_eq!(
            unused_topics(&["tier-form"], ui, shipped).is_empty(),
            used,
            "{path}: {text}"
        );
    }

    let topics = declared_topics(&source(TOPIC_LIST));
    assert!(topics.len() > 40, "read only {} topics", topics.len());
    let names: Vec<&str> = topics.iter().map(String::as_str).collect();
    let unused = unused_topics(&names, &sources("ui", "slint"), &production_sources());
    assert!(unused.is_empty(), "nothing opens {unused:?}");
}
