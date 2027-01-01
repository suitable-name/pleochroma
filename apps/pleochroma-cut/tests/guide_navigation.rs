//! Guards the navigation of the guide panel (`ui/models/guide.slint` and
//! `ui/components/guide_panel.slint`):
//!
//! - every way into a step (start, Next and the automatic advance, Back) fires `step_entered`,
//!   which clears the events of the step before, keeps the original of a "Build this design"
//!   lesson for its compare step and re-checks the step's goal. Back must fire it too, or a
//!   revisited step shows "Waiting for" although its goal holds;
//! - after Back a step whose goal still holds stays on screen (`revisiting`) instead of moving
//!   on by itself after the short "Done" moment.
//!
//! The UI harness plays the lessons in the real window. This file holds the wiring that a
//! harness run cannot tell apart: which function a way into a step calls. It reads the Slint
//! tree, like `tests/rules/guide_hooks.rs`, so a comment satisfies nothing.

use pleochroma_cut_test_support::app_source::{folded_tree, source};
use pleochroma_rules::{SlintTree, SourceText, flat};

fn tree(path: &str) -> SlintTree {
    folded_tree(&source(path))
}

/// The flat text of the only handler called `name` (written with `-`).
///
/// # Panics
///
/// Panics with the name when there is no such handler or more than one.
fn handler(tree: &SlintTree, name: &str) -> String {
    let found: Vec<usize> = tree
        .blocks()
        .iter()
        .enumerate()
        .filter(|(_, block)| block.handler && block.name == name)
        .map(|(id, _)| id)
        .collect();
    let [id] = found[..] else {
        panic!("{} handlers called `{name}`, wanted one", found.len());
    };
    flat(tree.text(id))
}

fn component(tree: &SlintTree, name: &str) -> usize {
    tree.blocks()
        .iter()
        .position(|block| block.component.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no component {name}"))
}

/// Whether the block `id` has a handler `name` of its own whose text holds `call`.
fn has_handler(tree: &SlintTree, id: usize, name: &str, call: &str) -> bool {
    tree.descendants(id).into_iter().any(|child| {
        let block = &tree.blocks()[child];
        block.parent == Some(id)
            && block.handler
            && block.name == name
            && tree.text(child).contains(call)
    })
}

/// The value of the binding `name` of the block `id`, on one line.
fn bound(tree: &SlintTree, id: usize, name: &str) -> Option<String> {
    tree.bindings(id)
        .into_iter()
        .find(|binding| binding.name == name)
        .map(|binding| flat(&binding.value))
}

#[test]
fn every_way_into_a_step_fires_step_entered() {
    let guide = tree("ui/models/guide.slint");
    for name in ["begin", "next", "back"] {
        assert!(
            handler(&guide, name).contains("root.step-entered();"),
            "`{name}` does not call root.step_entered(): the step it lands on would not \
             clear its events, hold the original of a Build lesson or re-check its goal"
        );
    }
}

#[test]
fn back_marks_the_step_as_revisited_and_going_forward_clears_it() {
    let guide = tree("ui/models/guide.slint");
    assert!(handler(&guide, "back").contains("root.revisiting = true;"));
    for name in ["begin", "next", "close"] {
        assert!(
            handler(&guide, name).contains("root.revisiting = false;"),
            "`{name}` leaves the guide marked as revisiting"
        );
    }
}

#[test]
fn a_revisited_step_does_not_advance_by_itself_and_offers_next() {
    let panel = tree("ui/components/guide_panel.slint");
    let overlay = component(&panel, "GuideOverlayLayer");
    let timers: Vec<usize> = panel
        .descendants(overlay)
        .into_iter()
        .filter(|&id| {
            panel.blocks()[id].kind == "Timer"
                && has_handler(&panel, id, "triggered", "GuideModel.complete-advance();")
        })
        .collect();
    assert_eq!(timers.len(), 1, "exactly one advance timer");
    let running = bound(&panel, timers[0], "running")
        .expect("the advance timer must have a running condition");
    // Extra AND guards (such as the recorder's presentation hold) may join these.
    let guards: Vec<_> = running.split("&&").map(str::trim).collect();
    for required in [
        "GuideModel.step-done",
        "!GuideModel.revisiting",
        "!GuideModel.presentation-hold",
    ] {
        assert!(
            guards.contains(&required),
            "advance timer is missing {required}"
        );
    }
    let next = next_button(&panel);
    let enabled = bound(&panel, next, "enabled").expect("the Next button's enabled");
    assert!(
        enabled.contains("(!GuideModel.step-done || GuideModel.revisiting)"),
        "the Next button must stay usable on a revisited step that is done: {enabled}"
    );
    let guide_panel = component(&panel, "GuidePanel");
    assert!(
        panel.descendants(guide_panel).into_iter().any(|id| {
            bound(&panel, id, "text")
                .is_some_and(|text| text.starts_with("GuideModel.offers-next ?"))
        }),
        "the Next button's text follows offers_next"
    );
}

/// The block whose own `clicked` handler presses on to the next step.
fn next_button(panel: &SlintTree) -> usize {
    (0..panel.blocks().len())
        .find(|&id| has_handler(panel, id, "clicked", "GuideModel.go-on();"))
        .expect("the Next button")
}

/// Next on an unfinished step performs it where the app can (`perform`), and the button waits
/// while the recipe runs. Only a step the app cannot perform keeps the plain "Skip step".
#[test]
fn next_on_an_unfinished_step_performs_it_and_waits_for_the_result() {
    let guide = tree("ui/models/guide.slint");
    let press = handler(&guide, "go-on");
    assert!(press.contains("root.perform(root.step-index);"));
    assert!(press.contains("root.perform-busy = true;"));
    assert!(
        press.contains("root.next();"),
        "a step without a recipe still skips"
    );
    for name in ["begin", "next", "back", "close"] {
        assert!(
            handler(&guide, name).contains("root.reset-perform();"),
            "`{name}` leaves a recipe's progress behind for the next step"
        );
    }
    let panel = tree("ui/components/guide_panel.slint");
    let next = next_button(&panel);
    let enabled = bound(&panel, next, "enabled").expect("the Next button's enabled");
    assert!(enabled.contains("!GuideModel.perform-busy"), "{enabled}");
    let overlay = component(&panel, "GuideOverlayLayer");
    assert!(
        panel.descendants(overlay).into_iter().any(|id| {
            panel.blocks()[id].kind == "Timer"
                && bound(&panel, id, "running").as_deref() == Some("GuideModel.perform-busy")
        }),
        "the overlay layer ticks while a recipe waits for its goal"
    );
}

fn sample(text: &str) -> SlintTree {
    folded_tree(&SourceText::new("sample.slint", text).unwrap_or_else(|| panic!("read sample")))
}

/// A call that a line or block comment mentions does not satisfy the navigation checks.
#[test]
fn a_commented_out_step_entered_call_is_not_a_binding() {
    let tree = sample(
        "component G { back => {\n// root.step_entered();\n/* root.step_entered(); */\n\
         if root.x { root.go_on(); } } }",
    );
    assert_eq!(handler(&tree, "back"), "if root.x { root.go-on(); }");
}

#[test]
#[should_panic(expected = "back")]
fn a_missing_handler_fails_by_name() {
    let _ = handler(&sample("component G { next => { } }"), "back");
}

#[test]
#[should_panic(expected = "back")]
fn a_handler_that_stands_twice_fails_by_name() {
    let _ = handler(&sample("component G { back => { } back => { } }"), "back");
}
