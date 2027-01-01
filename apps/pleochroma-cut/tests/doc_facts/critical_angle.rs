//! Facts about the critical-angle margin bar.

use std::path::Path;

use pleochroma_cut_core::optics_hints::SAFE_MARGIN_DEG;
use pleochroma_cut_test_support::app_source::{app_root, folded_tree, source};
use pleochroma_rules::{Scan, SourceText};

const SHARED_BAR: &str = "../../crates/pleochroma-ui-kit/ui/components/kit/critical_angle_bar.slint";

/// The number of degrees the bar's texts name is the one the rule uses.
#[test]
fn the_margin_bar_states_the_limit_of_the_rule() {
    let file = source(SHARED_BAR);
    let literals: Vec<String> = file.literals().into_iter().map(|literal| literal.text).collect();
    assert!(literals.iter().all(|text| !text.contains("--")), "{literals:?}");

    let numbers: Vec<String> = literals
        .iter()
        .flat_map(|text| {
            let mut parts: Vec<&str> = text.split('\u{b0}').collect();
            // What follows the last degree sign names no number of degrees.
            parts.pop();
            parts.into_iter().filter_map(|before| {
                let trimmed = before.trim_end_matches(|ch: char| ch.is_ascii_digit());
                let digits = &before[trimmed.len()..];
                (!digits.is_empty()).then(|| digits.to_owned())
            })
        })
        .collect();
    let limit = format!("{SAFE_MARGIN_DEG:.0}");
    assert_eq!(numbers, vec![limit; 3]);

    let tree = folded_tree(&file);
    let verdict = tree
        .blocks()
        .iter()
        .position(|block| block.name == "verdict-text")
        .expect("the bar has its verdict text");
    assert!(
        tree.bindings(verdict)
            .iter()
            .any(|binding| binding.name == "text" && binding.value == "root.verdict")
    );
    let tooltip = tree
        .blocks()
        .iter()
        .position(|block| block.kind == "Tooltip")
        .expect("the bar has a tooltip");
    assert!(tree.text(tooltip).contains("root.detail"));
    // A hidden bar has no tooltip.
    assert_eq!(
        tree.condition(tooltip).as_deref(),
        Some("root.level >= 0")
    );
}

fn bar_declarations(source: &SourceText) -> usize {
    let code = source.code();
    let tokens: Vec<_> = code
        .split(|ch: char| !ch.is_alphanumeric() && ch != '_' && ch != '-')
        .filter(|token| !token.is_empty())
        .collect();
    tokens.windows(2).filter(|pair| *pair == ["component", "CriticalAngleBar"]).count()
}

#[test]
fn the_critical_angle_bar_has_one_declaration_in_the_kit() {
    let sample = SourceText::new(
        "sample.slint",
        r"
        // component CriticalAngleBar inherits Text { }
        component CriticalAngleBarUnit inherits Rectangle { }
        export component CriticalAngleBar inherits Rectangle { }
    ",
    )
    .expect("a Slint sample");
    assert_eq!(bar_declarations(&sample), 1);

    let root = app_root().join("../..");
    let files = Scan::new(root)
        .dir("apps")
        .dir("crates/pleochroma-ui-kit/ui")
        .walk()
        .expect("the application and kit sources read");
    let slint: Vec<_> = files
        .iter()
        .filter(|file| {
            Path::new(&file.path)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("slint"))
        })
        .collect();
    assert!(slint.len() > 20, "the application UI is included in the scan");
    let mut declarations = Vec::new();
    for file in slint {
        let text = file.text().unwrap_or_else(|| panic!("{}: invalid UTF-8", file.path));
        let input = SourceText::new(&file.path, text).expect("a Slint source");
        declarations.extend(std::iter::repeat_n(file.path.as_str(), bar_declarations(&input)));
    }
    assert_eq!(declarations, ["crates/pleochroma-ui-kit/ui/components/kit/critical_angle_bar.slint"]);
}
