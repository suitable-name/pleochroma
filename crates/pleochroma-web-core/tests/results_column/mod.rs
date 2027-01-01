//! The Rough Planner's results column: the browser's cards, design rows, menus and save rows
//! carry the desktop's texts.

use super::{Except, assert_mirrored, desktop_app, live_literals, text_literals, web_app};
use std::fs;

/// The browser's results column carries every text, hint, label and reader name of the desktop's
/// `results_panel.slint`, `result_card.slint` (with its design menu), `stone_rows.slint` and
/// `save_name_row.slint`, except the stored-rough-color controls the browser does not offer
/// (Best Color, Use Color, their reader names and their tooltips). The entries of the design
/// menu are in `result_card.slint` and those of the saved plan's menu in `saved_list.slint`.
#[test]
fn the_browser_results_column_mirrors_the_desktop() {
    let best = "Best Color";
    let apply = "Use Color";
    let except = [
        (best, best),
        (
            "Turn each stone to the box-symmetric pose that shows the most of the innermost color zone through the table.",
            best,
        ),
        (apply, apply),
        ("Use Color: ", apply),
        (
            "Make a material from the color this stone has in the rough, select it in the editor and set the stone size to the real size of this stone.",
            apply,
        ),
    ]
    .map(|(text, control)| Except { text, control });
    let except_texts = except.map(|except| except.text);
    for entry in except_texts {
        assert!(
            entry.contains("Color") || entry.contains("color"),
            "the except entry {entry:?} is not a color control"
        );
    }
    // The browser's save button gets its words from Rust (`RoughPlanModel.save-label`).
    let save = [" Starred...", "Save All..."].map(|text| Except {
        text,
        control: "KitButton",
    });
    let except: Vec<Except<'_>> = except.into_iter().chain(save).collect();
    assert_mirrored(
        &[
            "components/rough_planner/results_panel.slint",
            "components/rough_planner/result_card.slint",
            "components/rough_planner/stone_rows.slint",
            "components/rough_planner/save_name_row.slint",
        ],
        &[
            "planner/results_panel.slint",
            "planner/result_card.slint",
            "planner/stone_rows.slint",
            "planner/save_name_row.slint",
        ],
        &except,
    );
    let Some(desktop_app) = desktop_app() else {
        return;
    };
    let read = |name: &str| {
        let path = desktop_app.join("ui/components/rough_planner").join(name);
        fs::read_to_string(path).expect("the desktop file")
    };
    // The exclude and include choices are a ternary, so they are not a direct attribute
    // literal and are read from all the literals of the card.
    let card = live_literals(&read("result_card.slint"));
    let saved = text_literals(&read("saved_list.slint"));
    for (file, literals, expected) in [
        (
            "result_card.slint",
            &card,
            &[
                "Open in Editor",
                "Show in Library",
                "Exclude from Planner",
                "Include in Planner",
                "Orientation Rule...",
            ][..],
        ),
        (
            "saved_list.slint",
            &saved,
            &["Open", "Rename", "Export", "Delete"][..],
        ),
    ] {
        for text in expected {
            assert!(
                literals.iter().any(|literal| literal == text),
                "the desktop {file} lacks {text:?}"
            );
        }
    }
}

/// The card's and the design-row menu's Open in Editor buttons are dimmed while a plan runs
/// and follow the File menu's file-action lock, with their texts unchanged.
#[test]
fn the_open_in_editor_buttons_follow_the_file_action_lock() {
    let Some(web_app) = web_app() else {
        return;
    };
    let card = fs::read_to_string(web_app.join("ui/planner/result_card.slint"))
        .expect("the browser result card");
    assert!(
        card.contains("import { GuideModel } from \"../models/guide_model.slint\";"),
        "the result card uses GuideModel without importing it"
    );
    let buttons: Vec<&str> = card.split("text: \"Open in Editor\";").skip(1).collect();
    assert_eq!(buttons.len(), 2, "the design menu's entry and the button");
    for rest in buttons {
        let gate_at = rest
            .find("enabled:")
            .expect("Open in Editor has an enabled gate");
        let gate = rest[gate_at..].lines().next().unwrap_or_default();
        assert!(
            gate.contains("!RoughPlanModel.running"),
            "Open in Editor is not dimmed while a plan runs: {gate}"
        );
        assert!(
            gate.contains("GuideModel.allows-file-ops()"),
            "Open in Editor does not follow the file-action lock: {gate}"
        );
    }
}
