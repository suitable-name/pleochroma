//! Scenarios never go on with a replacement that nobody hears about, and the library's click
//! pass builds its state through the kit.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::{Breach, SourceText};

use super::sample;
use crate::{hits, settle};

/// A control that is missing and replaced without a finding.
const SILENT_REPLACEMENT: &str = "harness_silent-replacement";
/// A library pass that replaces the app itself or only prints what failed.
const LIBRARY_PASS: &str = "harness_library-pass";

/// The files in which every replacement of a control is reported.
const REPORTING: [&str; 7] = [
    "tests/ui_harness/scenarios/library.rs",
    "tests/ui_harness/scenarios/library/click_pass.rs",
    "tests/ui_harness/scenarios/library/search.rs",
    "tests/ui_harness/scenarios/main_window.rs",
    "tests/ui_harness/scenarios/material_reference.rs",
    "tests/ui_harness/scenarios/material_reference/stone_card.rs",
    "tests/ui_harness/scenarios/material_reference/table_checks.rs",
];

const PASS_FORMS: [&str; 5] = [
    "HarnessApp::launch(",
    "*app =",
    "eprintln!(",
    "let _ = select_row(",
    "let _ = wait_until",
];

/// The places where a control that is not there is replaced in silence.
fn silent_replacements(source: &SourceText) -> Vec<Breach> {
    hits(
        SILENT_REPLACEMENT,
        source,
        &["if !click(", "if !press(", "Reach::ModelOnly"],
    )
}

#[test]
fn the_library_and_reference_scenarios_replace_no_control_silently() {
    let cases = [
        ("fn f() { if !click(ctx.app, \"Clear Search\") { x(); } }", 1),
        ("fn f() { if !click(\nctx.app, \"X\") {} }", 1),
        ("fn f() { if !press(&view, \"X\") {} }", 1),
        ("fn f() { match r { Reach::ModelOnly => {} } }", 1),
        ("// if !click(ctx.app, \"X\")", 0),
        ("fn f() { let text = \"if !click(\"; }", 0),
        ("fn f() { let found = click(ctx.app, \"X\"); }", 0),
        ("fn f() { let credit = ctx.press_or_drive(control, |app| x(app)); }", 0),
    ];
    for (text, expected) in cases {
        assert_eq!(silent_replacements(&sample(text)).len(), expected, "{text}");
    }
    for path in REPORTING {
        assert_eq!(
            silent_replacements(&source(path)),
            [] as [Breach; 0],
            "{path}"
        );
    }
}

/// The code of `text` without white space.
fn packed(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_whitespace()).collect()
}

#[test]
fn the_library_pass_launches_only_through_the_kit() {
    let each = sample(
        "fn f() { HarnessApp::launch(); *app = fresh; eprintln!(\"x\"); \
         let _ = select_row(app, 0); let _ = wait_until(t, c); }",
    );
    assert_eq!(hits(LIBRARY_PASS, &each, &PASS_FORMS).len(), PASS_FORMS.len());
    let comment = sample(
        "// HarnessApp::launch( *app = eprintln!( let _ = select_row( let _ = wait_until",
    );
    assert_eq!(
        hits(LIBRARY_PASS, &comment, &PASS_FORMS),
        [] as [Breach; 0]
    );
    for path in [
        "tests/ui_harness/scenarios/library.rs",
        "tests/ui_harness/scenarios/library/click_pass.rs",
    ] {
        assert_eq!(
            hits(LIBRARY_PASS, &source(path), &PASS_FORMS),
            [] as [Breach; 0],
            "{path}"
        );
    }

    let kit = source("src/harness_kit/ctx.rs");
    let code = packed(&kit.code());
    let handed = code
        .split_once("reach_state(")
        .and_then(|(_, rest)| {
            let mut depth = 1_usize;
            rest.char_indices()
                .find(|&(_, ch)| {
                    match ch {
                        '(' => depth += 1,
                        ')' => depth -= 1,
                        _ => {}
                    }
                    depth == 0
                })
                .map(|(end, _)| &rest[..end])
        })
        .unwrap_or_default();
    assert!(handed.contains("self.relaunch"), "{handed}");
    for (function, passed) in [
        ("fn smoke_main_with(", "smoke_main_inner(smoke,true,"),
        ("fn smoke_main_launching(", "smoke_main_inner(smoke,false,"),
    ] {
        let body = packed(&settle::body(&kit, function).unwrap_or_default());
        assert!(body.contains(passed), "{function}: {body}");
    }
}
