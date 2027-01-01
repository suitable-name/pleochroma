//! Self-checks of the rules that live in `main.rs`: the helper, duplicate-component, color, font
//! and wording rules each report their positive samples and none of their negative ones, and
//! the `.slint` views keep the shape of the text.

use pleochroma_rules::{Breach, FORBIDDEN_WORDS, Rules, WORDING, check_source};

use super::{
    Sample, assert_samples, color_breaches, duplicate_breaches, font_breaches, helper_breaches,
    parts_names, slint_views, walked,
};

#[test]
fn helper_rule_reports_its_samples() {
    let positives: &[Sample<'_>] = &[
        ("tests/a.rs", "fn t() { let d = std::env::temp_dir(); }"),
        ("tests/a.rs", "use std::env::temp_dir;"),
        ("tests/a.rs", "const FAST_LIVENESS: u8 = 1;"),
        ("src/x/tests.rs", "fn unique_dir(label: &str) -> u8 { 1 }"),
        ("src/x/tests.rs", "fn scene(w: u32) -> SceneState {\n}"),
        ("src/x/store_tests.rs", "pub fn wait_for() {}"),
        (
            "src/a.rs",
            "fn p() {}\n#[cfg(test)]\nmod tests {\n    fn tiny_scene() {}\n}",
        ),
        (
            "src/a.rs",
            "#[cfg(test)]\nmod tests {\n    fn f() { env::temp_dir(); }\n}",
        ),
    ];
    let negatives: &[Sample<'_>] = &[
        (
            "src/test_support/temp.rs",
            "fn t() { std::env::temp_dir(); }",
        ),
        ("src/test_support/server.rs", "pub fn wait_for() {}"),
        (
            "src/a.rs",
            "fn wait_for() {}\nfn q() { std::env::temp_dir(); }",
        ),
        ("src/a.rs", "#[cfg(test)]\nmod tests;\n\nfn wait_for() {}"),
        (
            "src/a.rs",
            "#[cfg(not(test))]\nmod m {\n    fn wait_for() {}\n}",
        ),
        ("src/x/tests.rs", "fn scene() -> u8 { 1 }"),
        ("src/x/tests.rs", "let dir = temp_dir();"),
        (
            "tests/a.rs",
            "// std::env::temp_dir() lives in the support module",
        ),
        (
            "tests/a.rs",
            "let s = \"fn wait_for\"; let t = \"env::temp_dir\";",
        ),
        ("tests/a.rs", "fn helper_of_this_test() {}"),
    ];
    assert_samples("helper rule", helper_breaches, positives, negatives);
}

#[test]
fn parts_names_are_found() {
    let files = walked();
    let names = parts_names(&files);
    for expected in ["Th", "DialogButton", "Modal", "Bar", "KindChip", "Stepper"] {
        assert!(
            names.iter().any(|n| n == expected),
            "parts.slint lost {expected}"
        );
    }
}

#[test]
fn duplicate_rule_reports_its_samples() {
    let names: Vec<String> = ["Th", "Bar", "Modal"].map(str::to_owned).to_vec();
    let rule = |path: &str, text: &str| duplicate_breaches(&names, path, text);
    let positives: &[Sample<'_>] = &[
        ("ui/a.slint", "export component Bar inherits Rectangle {\n}"),
        ("ui/a.slint", "component Th inherits Text {}"),
        ("ui/pages/b.slint", "export global Modal {\n}"),
    ];
    let negatives: &[Sample<'_>] = &[
        (
            "ui/parts.slint",
            "export component Bar inherits Rectangle {}",
        ),
        ("ui/a.slint", "import { Bar, Th } from \"parts.slint\";"),
        (
            "ui/a.slint",
            "export component BarChart inherits Rectangle {}",
        ),
        ("ui/a.slint", "// component Bar inherits Rectangle"),
        ("ui/a.slint", "Bar { width: 1px; }"),
    ];
    assert_samples("duplicate rule", rule, positives, negatives);
}

#[test]
fn color_rule_reports_its_samples() {
    let positives: &[Sample<'_>] = &[
        ("ui/a.slint", "Rectangle { background: #1a2b3c; }"),
        ("ui/a.slint", "color: #fff;"),
        ("ui/a.slint", "border-color: #12345678;"),
        ("ui/a.slint", "background: rgb(1, 2, 3);"),
        ("ui/a.slint", "background: rgba (1, 2, 3, 0.5);"),
        ("ui/a.slint", "background: hsl(10, 1, 1);"),
        ("ui/a.slint", "background: Colors.red;"),
    ];
    let negatives: &[Sample<'_>] = &[
        ("ui/a.slint", "color: Th.ink;"),
        ("ui/a.slint", "background: Th.accent.darker(10%);"),
        ("ui/a.slint", "// color: #fff"),
        ("ui/a.slint", "/* rgb(1, 2, 3) */ width: 1px;"),
        ("ui/a.slint", "text: \"#fff and Colors.red\";"),
        ("ui/a.slint", "property <int> rgba-count: 3;"),
        ("ui/a.slint", "Text { text: \"No. #1\"; }"),
    ];
    assert_samples("color rule", color_breaches, positives, negatives);
}

#[test]
fn font_rule_reports_its_samples() {
    let positives: &[Sample<'_>] = &[
        ("ui/a.slint", "font-family: \"Consolas\";"),
        (
            "ui/a.slint",
            "Text { font-size: 12px; font-family: \"Consolas\"; }",
        ),
        (
            "ui/a.slint",
            "font-family: root.mono ? \"Consolas\" : \"\";",
        ),
        ("ui/a.slint", "default-font-family: \"Segoe UI\";"),
    ];
    let negatives: &[Sample<'_>] = &[
        ("ui/a.slint", "font-family: Th.mono;"),
        ("ui/a.slint", "Text { font-family: Th.mono; text: \"x\"; }"),
        ("ui/a.slint", "// font-family: \"Consolas\";"),
        ("ui/a.slint", "text: \"font-family\";"),
        ("ui/a.slint", "font-size: 12px;"),
    ];
    assert_samples("font rule", font_breaches, positives, negatives);
}

/// The worker's wording check is the shared `WORDING` rule, which `worker_follows_the_general_rules`
/// applies to the whole tree: a forbidden word in a `.slint` string is a breach and in a
/// comment is not, and a non-physics term in a Rust string or doc comment is a breach. Fails
/// when the scan of the window stops reading its strings.
#[test]
fn wording_rule_reports_its_samples() {
    let wording = |path: &str, text: &str| -> Vec<Breach> {
        check_source(path, text.as_bytes(), &Rules::DEFAULT)
            .into_iter()
            .filter(|breach| breach.rule == WORDING)
            .collect()
    };
    for word in FORBIDDEN_WORDS {
        let string = format!("Text {{ text: @tr(\"Run the {word} now\"); }}\n");
        assert!(!wording("ui/a.slint", &string).is_empty(), "{string:?}");
        let comment = format!("// text: \"the {word}\"\n");
        assert!(wording("ui/a.slint", &comment).is_empty(), "{comment:?}");
    }
    let ident = format!("property <string> {}-name: \"\";\n", FORBIDDEN_WORDS[8]);
    assert!(wording("ui/a.slint", &ident).is_empty(), "{ident:?}");
    let doc = format!("/// About the {}.\nfn f() {{}}\n", FORBIDDEN_WORDS[8]);
    assert_eq!(wording("src/a.rs", &doc).len(), 1, "{doc:?}");
    let string = format!(
        "fn f() -> &'static str {{ \"the {}\" }}\n",
        FORBIDDEN_WORDS[7]
    );
    assert_eq!(wording("src/a.rs", &string).len(), 1, "{string:?}");
}

/// Parts are defined once and no `.slint` file holds a color literal or a
/// font family. Fails when one of the three rules stops reporting its samples.
#[test]
fn the_parts_and_theme_rules_report_their_samples() {
    duplicate_rule_reports_its_samples();
    color_rule_reports_its_samples();
    font_rule_reports_its_samples();
}

#[test]
fn slint_views_keep_the_shape_of_the_text() {
    let text = "a: \"x\\\"y\"; // c\n/* d\ne */ f: 1;\n";
    let views = slint_views(text);
    for view in [&views.code, &views.strings, &views.plain] {
        assert_eq!(view.chars().count(), text.chars().count());
        assert_eq!(view.lines().count(), text.lines().count());
    }
    assert!(views.strings.contains("x\\\"y"));
    assert!(!views.code.contains('x') && !views.code.contains('c'));
}
