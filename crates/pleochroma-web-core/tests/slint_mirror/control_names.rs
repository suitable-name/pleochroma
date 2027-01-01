//! A standard value control has no name of its own: a person who uses a screen reader hears
//! one only when the element states `accessible-label`.

use super::parser::{Tree, parse};
use crate::common::sources;
use std::path::Path;

/// The standard widgets that hold a value.
const CONTROLS: &[&str] = &["ComboBox", "Slider", "SpinBox", "LineEdit", "TextEdit"];

/// The value controls of `tree`, each with whether it states a name.
fn controls(tree: &Tree) -> impl Iterator<Item = (&str, bool)> {
    tree.elements
        .iter()
        .filter(|element| CONTROLS.contains(&element.kind.as_str()))
        .map(|element| {
            let named = element
                .bindings
                .iter()
                .any(|binding| binding.name == "accessible-label");
            (element.kind.as_str(), named)
        })
}

/// Fails when a control without a name passes, or one with a name is reported.
#[test]
fn a_control_without_a_name_is_found() {
    let named = |body: &str| {
        let text = format!("component Form inherits Rectangle {{ {body} }}");
        controls(&parse(&text))
            .map(|(_, named)| named)
            .collect::<Vec<_>>()
    };
    assert_eq!(named("Slider { value: 1; }"), [false]);
    assert_eq!(
        named("if root.on: field := LineEdit { text: \"a\"; }"),
        [false]
    );
    assert_eq!(named("Slider { accessible-label: \"Depth\"; }"), [true]);
    assert_eq!(named("SpinBox { accessible_label: root.label; }"), [true]);
    // The name of a wrapper does not name the control in it.
    assert_eq!(
        named("Rectangle { accessible-label: \"Depth\"; ComboBox { } }"),
        [false]
    );
}

/// Every value control of the desktop, the browser, the worker and the shared kit states
/// a name.
#[test]
fn every_value_control_has_a_name() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for (folder, at_least) in [
        ("../../apps/pleochroma-cut", 150),
        ("../../apps/pleochroma-web", 65),
        ("../../apps/pleochroma-worker", 10),
        ("../pleochroma-ui-kit", 3),
    ] {
        let folder = root.join(folder);
        if !folder.join("ui").is_dir() {
            return;
        }
        let mut found = 0_usize;
        let mut unnamed = Vec::new();
        for (path, text) in sources(&folder, "ui", "slint") {
            for (kind, named) in controls(&parse(&text)) {
                found += 1;
                if !named {
                    unnamed.push(format!("{path}: {kind}"));
                }
            }
        }
        let app = folder.display();
        assert!(found >= at_least, "{app}: {found} controls");
        assert!(unnamed.is_empty(), "{app}:\n  {}", unnamed.join("\n  "));
    }
}
