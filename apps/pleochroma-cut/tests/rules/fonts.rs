//! Fixed-width text takes its face from the theme: no Slint file of the app names a font for a
//! text, so the columns line up on every system.

use pleochroma_cut_test_support::app_source::{parts, sources};
use pleochroma_rules::{Breach, SlintTree, SourceText};

const NAMED_FONT: &str = "named-font";

/// The places of `source` where a text names its font: a binding `font-family` whose value holds
/// a string.
fn named_fonts(source: &SourceText) -> Vec<Breach> {
    let tree = SlintTree::new(source);
    (0..tree.blocks().len())
        .flat_map(|id| tree.bindings(id))
        .filter(|binding| binding.name == "font-family" && binding.value.contains('"'))
        .map(|binding| Breach {
            path: source.path().to_owned(),
            line: binding.line,
            rule: NAMED_FONT,
            text: binding.value,
            words: Vec::new(),
        })
        .collect()
}

#[test]
fn every_fixed_width_text_takes_its_face_from_the_theme() {
    let cases: &[(&str, usize)] = &[
        (r#"font-family: "Menlo";"#, 1),
        (r#"font-family: root.mono ? "Menlo" : Theme.font-mono;"#, 1),
        ("font-family: Theme.font-mono;", 0),
        (r#"default-font-family: "Segoe UI";"#, 0),
        (r#"// font-family: "Menlo";"#, 0),
    ];
    for &(line, expected) in cases {
        let text = format!("component A {{ Text {{\n{line}\n}} }}");
        let sample = SourceText::new("sample.slint", &text).expect("a Slint sample");
        assert_eq!(named_fonts(&sample).len(), expected, "{line}");
    }
    let breaches: Vec<Breach> = sources("ui", "slint").iter().flat_map(named_fonts).collect();
    assert!(breaches.is_empty(), "{breaches:?}");
    // The three texts of a row of the variants' text comparison.
    let rows = values_of(
        "ui/components/editor_inspector/variants_section.slint",
        "font-family",
    );
    assert_eq!(rows, ["Theme.font-mono"; 3]);
}

/// The values of every binding called `name` in the file at `path`.
fn values_of(path: &str, name: &str) -> Vec<String> {
    parts(path)
        .iter()
        .flat_map(|part| {
            let tree = SlintTree::new(part);
            (0..tree.blocks().len())
                .flat_map(|id| tree.bindings(id))
                .filter(|binding| binding.name == name)
                .map(|binding| binding.value)
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn the_text_and_its_comparison_share_one_face() {
    let faces = values_of("ui/components/raw_text_dialog.slint", "font-family");
    assert_eq!(faces, ["Theme.font-mono"; 4]);
    let theme = values_of("../../crates/pleochroma-ui-kit/ui/theme.slint", "font-mono");
    assert_eq!(theme.len(), 1, "{theme:?}");
    for face in ["\"Consolas\"", "\"Menlo\"", "\"monospace\""] {
        assert!(theme[0].contains(face), "{face} is missing: {}", theme[0]);
    }
}
