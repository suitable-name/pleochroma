//! Further offered-lesson wording checks: the Render Settings parked rows, the parked
//! "(Advanced)" marker and the History tab's Steps and Variants lines.

use super::*;

#[test]
fn the_render_settings_step_shows_the_parked_rows() {
    let step = web_step("viewing-live-render", "Render Settings");
    assert!(
        step.allow.contains(&Group::Advanced),
        "Render Settings must allow the Advanced group: {:?}",
        step.allow
    );
    assert!(
        step.actions.iter().any(|action| action
            .contains("The surface glare and head shadow rows are Advanced controls")),
        "{:?}",
        step.actions
    );
}

/// The browser's Simple interface parks the controls the desktop parks, so "(Advanced)" after a
/// control name is true in the browser too.
#[test]
fn parked_controls_may_say_advanced() {
    assert!(
        !DESKTOP_ONLY_PHRASES.contains(&"(Advanced)"),
        "(Advanced) is no longer a desktop-only phrase"
    );
}

/// The browser has the History tab's Variants view, so the history lesson keeps the desktop
/// line that sends the learner on to the Variants lesson.
#[test]
fn the_web_history_lesson_keeps_its_variants_line() {
    let step = web_step("solving-history", "A new change drops the undone steps");
    let line = "To keep a design for good before you try something risky, save it as a variant. The next lesson shows how.";
    assert_eq!(
        step.why, line,
        "the web history lesson keeps the catalogue's Variants line"
    );
}

/// The browser's History tab shows Steps alone, so the history lesson names Steps only.
#[test]
fn the_web_history_lesson_keeps_its_steps_view_line() {
    let step = web_step("solving-history", "Open the History tab");
    let line = "The tab shows Steps, the list of every edit.";
    assert_eq!(
        step.actions.get(1).map(String::as_str),
        Some(line),
        "{:?}",
        step.actions
    );
}
