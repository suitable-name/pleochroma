//! In the browser, while the tier table's angle
//! editor is open, Up, Down and the wheel change its text and never the design, or Enter commits
//! the text the nudge made stale. The step itself is
//! `pleochroma_editor::slider_ranges::stepped_angle_text`, which its own tests cover.
//!
//! The page is wasm32-only, so its Slint files are checked as text here. The test skips when the
//! web app is not next to this crate.

mod common;

use common::{sources, web_app};

/// `text` with its `//` comments dropped and every run of whitespace folded to one space.
fn code(text: &str) -> String {
    text.lines()
        .map(|line| line.split_once("//").map_or(line, |(code, _)| code))
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether the design is nudged from one place only, the branch of `step-by` that runs with the
/// editor closed, and the keys and the wheel both go through `step-by`.
fn steps_the_text_while_open(cell: &str) -> bool {
    let cell = code(cell);
    cell.matches("root.nudge(").count() == 1
        && cell.contains("} else if root.relation == \"\" { root.nudge(root.index, delta); }")
        && cell.contains("function step-by(delta: float) { if root.editing {")
        && cell.contains("root.step-by(event.delta-y > 0 ? 0.1 : -0.1);")
        && cell.contains("root.step-by(sign * 0.1);")
}

#[test]
fn the_open_angle_editor_steps_its_text_and_not_the_design() {
    let old = "function step(sign: float) { root.nudge(root.index, sign * 0.1); }\n\
               scroll-event(event) => { root.nudge(root.index, event.delta-y > 0 ? 0.1 : -0.1); }";
    assert!(!steps_the_text_while_open(old), "the rule's failing sample");

    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let cell = slint
        .iter()
        .find(|(name, _)| name.ends_with("tier_table_angle_cell.slint"))
        .map(|(_, text)| text.as_str())
        .expect("the tier table's angle cell");
    assert!(steps_the_text_while_open(cell));
}

/// The Tier form's Angle field steps by the same shared function, so a
/// relation stays as typed. Fails on the form's own arithmetic, which turned it into a number.
#[test]
fn the_tier_forms_angle_field_steps_by_the_shared_function() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let form = slint
        .iter()
        .find(|(name, _)| name.ends_with("inspector_tier.slint"))
        .map(|(_, text)| code(text))
        .expect("the Tier form");
    assert!(form.contains("TierTableModel.stepped-angle-text(current,"));
    assert!(!form.contains("current.to-float()"));
}
