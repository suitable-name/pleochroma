//! Scenarios answer and show what the cutter would: the recovery question is answered with its
//! buttons, and a window that cannot be shown is reported.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{Breach, SlintTree, SourceText};

use super::{Packed, breaches_in, sample};
use crate::hits;

/// A recovery question answered by its callback instead of its button.
const BEHIND: &str = "harness_answer-behind-button";
/// A window whose failed show nobody is told about.
const UNREPORTED: &str = "harness_unreported-show";

/// The calls of the answers of the recovery question, outside the coverage rows, which test the
/// callbacks themselves.
fn answers_behind_the_buttons(source: &SourceText) -> Vec<Breach> {
    if source.path().starts_with("tests/ui_harness/scenarios/coverage/") {
        return Vec::new();
    }
    hits(
        BEHIND,
        source,
        &[
            "invoke_startup_restore_accept(",
            "invoke_startup_restore_delete(",
            "invoke_startup_restore_dismiss(",
            "invoke_startup_restore_forget(",
        ],
    )
}

/// The places that pass over a window that was not shown.
fn unreported_shows(source: &SourceText) -> Vec<Breach> {
    hits(
        UNREPORTED,
        source,
        &["show().is_err()", "let _ = window.show()"],
    )
}

#[test]
fn no_scenario_answers_the_recovery_question_without_its_button() {
    const CALLS: &str = "editor.invoke_startup_restore_accept();\n\
                         editor.invoke_startup_restore_delete();\n\
                         editor.invoke_startup_restore_dismiss();\n\
                         editor.invoke_startup_restore_forget();";
    let found = answers_behind_the_buttons(&sample(CALLS));
    assert_eq!(found.len(), 4);
    assert!(found.iter().all(|hit| hit.rule == BEHIND));

    let coverage = SourceText::new("tests/ui_harness/scenarios/coverage/rows_editor.rs", CALLS)
        .expect("a Rust source sample");
    assert_eq!(answers_behind_the_buttons(&coverage), [] as [Breach; 0]);
    let inert = sample(
        "// editor.invoke_startup_restore_delete();\neditor.get_startup_restore_path();",
    );
    assert_eq!(answers_behind_the_buttons(&inert), [] as [Breach; 0]);

    assert_eq!(
        breaches_in("tests/ui_harness", answers_behind_the_buttons),
        [] as [Breach; 0]
    );
}

/// The literals in the body of `startup_restore_prompt` in the file that has it.
fn pressed_labels() -> Vec<String> {
    const HEAD: &str = "fn startup_restore_prompt(";
    let files = sources("tests/ui_harness/scenarios", "rs");
    let file = files
        .iter()
        .find(|file| file.code().contains(HEAD))
        .expect("the scenario of the recovery question");
    let code = file.code();
    let lines: Vec<&str> = code.lines().collect();
    let start = lines
        .iter()
        .position(|line| line.contains(HEAD))
        .expect("the head of the scenario");
    let end = lines
        .iter()
        .skip(start + 1)
        .position(|line| line.trim_start().starts_with("fn ") || line.contains(" fn "))
        .map_or(lines.len(), |offset| start + 1 + offset);
    file.literals()
        .into_iter()
        .filter(|literal| literal.line > start && literal.line <= end)
        .map(|literal| literal.text)
        .collect()
}

#[test]
fn the_recovery_question_shows_the_buttons_the_scenario_presses() {
    const CONDITION: &str = r#"EditorModel.startup_restore_path != """#;
    let mut questions = Vec::new();
    for path in [
        "ui/components/app/window_dialogs.slint",
        "ui/components/app/global_dialogs.slint",
    ] {
        let tree = SlintTree::new(&source(path));
        for (id, block) in tree.blocks().iter().enumerate() {
            if block.kind == "ConfirmActionDialog"
                && tree.condition(id).as_deref() == Some(CONDITION)
            {
                questions.push(tree.bindings(id));
            }
        }
    }
    assert_eq!(questions.len(), 1);
    let label = |name: &str| {
        questions[0]
            .iter()
            .find(|binding| binding.name == name)
            .map(|binding| binding.value.as_str())
    };
    assert_eq!(
        label("primary-label"),
        Some(r#"EditorModel.startup_restore_is_autosave ? "Recover" : "Reopen""#)
    );
    assert_eq!(label("cancel-label"), Some(r#""Not Now""#));
    assert_eq!(
        label("tertiary-label"),
        Some(r#"EditorModel.startup_restore_is_autosave ? "Delete" : "Discard""#)
    );

    let pressed = pressed_labels();
    for wanted in ["Recover", "Not Now", "Delete"] {
        assert!(pressed.iter().any(|text| text == wanted), "{wanted}: {pressed:?}");
    }
}

fn body_of<'a>(code: &'a Packed, name: &str) -> &'a str {
    let signature = format!("fn {name}(");
    let function = code
        .functions()
        .into_iter()
        .find(|function| code.text[function.start..].starts_with(signature.as_str()))
        .unwrap_or_else(|| panic!("missing harness function {name}"));
    &code.text[function.open + 1..function.end]
}

#[test]
fn the_seeded_library_pass_answers_the_preview_offer_before_opening_the_library() {
    let scenario = source("tests/ui_harness/scenarios/library/click_pass.rs");
    let scenario = Packed::new(&scenario);
    let setup = body_of(&scenario, "reseed_and_select");
    let (before_open, _) = setup
        .split_once("open_library(app)?;")
        .expect("the setup opens the library");
    let (_, after_launch) = before_open
        .split_once("relaunch_on_designs_with_offer(app,profile,seed,designs)?;")
        .expect("the setup must leave the offer for its button to answer");
    assert!(
        after_launch.contains("dialogs::close_preview_offer(app)?;"),
        "the dialog's own button must be pressed before the library is opened",
    );
    assert!(!setup.contains("relaunch_on_designs("));
    assert!(!setup.contains("invoke_preview_dismiss_offer("));

    let fixtures = source("src/harness_kit/fixtures.rs");
    let fixtures = Packed::new(&fixtures);
    let launch = body_of(&fixtures, "relaunch_on_designs_with_offer");
    assert!(launch.contains("wait_for_library(app,designs.len())"));
    assert!(!launch.contains("decline_the_startup_offer("));
    assert!(!launch.contains("invoke_preview_dismiss_offer("));

    let dialogs = source("tests/ui_harness/scenarios/dialogs/overlays.rs");
    let dialogs = Packed::pack(&dialogs.code_and_strings());
    let close = body_of(&dialogs, "close_preview_offer");
    assert!(close.contains(r#"Control::named("Not Now").inside_component("PreviewBatchDialog")"#));
    assert!(close.contains("driving::press(app,button)?"));
    assert!(!close.contains("invoke_preview_dismiss_offer("));
}

#[test]
fn a_window_that_is_not_shown_is_reported() {
    for (text, expected) in [
        ("if window.show().is_err() { return; }", 1),
        ("if window\n    .show()\n    .is_err() { return; }", 1),
        ("let _ = window.show();", 1),
        ("let shown = window.show(); ctx.expect(shown.is_ok(), \"x\", \"y\");", 0),
        ("// window.show().is_err()", 0),
    ] {
        let found = unreported_shows(&sample(text));
        assert_eq!(found.len(), expected, "{text}");
        assert!(found.iter().all(|hit| hit.rule == UNREPORTED), "{text}");
    }
    assert_eq!(
        breaches_in("tests/ui_harness", unreported_shows),
        [] as [Breach; 0]
    );
}
