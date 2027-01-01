//! Desktop-mirror checks of the Rough Planner screen and the figures card; the other
//! screens are in `desktop_labels.rs`.

use super::{Except, assert_mirrored, desktop_app, live_literals, web_app};
use std::fs;

/// The desktop files of the Rough Planner frame and Plan block.
pub const FRAME_DESKTOP: &[&str] = &[
    "rough_planner_window.slint",
    "components/rough_planner/step_card.slint",
    "components/rough_planner/plan_form.slint",
    "components/rough_planner/plan_block.slint",
    "components/rough_planner/fields.slint",
    "components/rough_planner/right_column.slint",
];

/// The browser files of the Rough Planner frame and Plan block.
pub const FRAME_WEB: &[&str] = &[
    "planner/rough_planner_screen.slint",
    "planner/rough_planner_header.slint",
    "planner/rough_planner_left.slint",
    "planner/results_panel.slint",
    "planner/step_card.slint",
    "planner/plan_form.slint",
    "planner/plan_block.slint",
    "planner/fields.slint",
    "planner/parts.slint",
];

/// The desktop's planner is a window with a title of its own. The browser's planner is a screen
/// of the page, which keeps the page's window title and names the screen in its header.
pub const FRAME_EXCEPT: &[Except<'static>] = &[
    Except {
        text: r"Rough Planner \u{2014} Pleochroma Cut",
        control: "Window",
    },
    // The browser asks before unsaved layouts go, so its New Rough says that instead.
    Except {
        text: "Start again with an empty rough model and no cuts. The layouts on screen stay, and Undo brings the model back.",
        control: "New Rough",
    },
];

/// The browser's Rough Planner frame and Plan block carry every text, hint, label and reader
/// name of the desktop's planner window, step card, plan form, plan block and field helpers.
/// The planner window's Layouts | Saved Plans tabs live in the browser's results panel.
#[test]
fn the_browser_planner_frame_and_plan_block_mirror_the_desktop() {
    assert_mirrored(FRAME_DESKTOP, FRAME_WEB, FRAME_EXCEPT);
}

/// The browser's Rough card and Shape Cuts carry every text, hint, label and reader name of
/// the desktop's rough form, field helpers, scan card and cut list, except the photo-based
/// controls the browser does not offer.
#[test]
fn the_browser_rough_card_mirrors_the_desktop() {
    // Photo-based entry points are not offered in the browser.
    let locate = "Locate from Photos...";
    let color = "Rough Color...";
    let photo = [
        (locate, locate),
        ("Locate Inclusion from Photos...", locate),
        (
            "Find an inclusion from photos of the rough taken on a fixed camera rig. Light from the inclusion bends at the surface, so the position is worked out through the mesh.",
            locate,
        ),
        (color, color),
        (
            "Work out the color of the stone, and of color zones inside it, from photos of the rough on a backlit rig.",
            color,
        ),
        // Why those buttons wait: the browser has neither of them.
        (
            "Not while a plan is running. Wait for it to finish, or cancel it.",
            locate,
        ),
        ("Wait for the mesh to finish loading.", locate),
        ("Not while a plan is running or a mesh is loading.", color),
    ]
    .map(|(text, control)| Except { text, control });
    for entry in photo.map(|except| except.control) {
        assert!(
            entry.contains("Photo")
                || entry.contains("Color")
                || entry.contains("photos")
                || entry.contains("color"),
            "the except entry {entry:?} is not a photo or color control"
        );
    }
    assert_mirrored(
        &[
            "components/rough_planner/rough_form.slint",
            "components/rough_planner/fields.slint",
            "components/rough_planner/scan_card.slint",
            "components/rough_planner/cut_list.slint",
        ],
        &[
            "planner/rough_card.slint",
            "planner/inclusion_section.slint",
            "planner/cut_list.slint",
        ],
        &photo,
    );
}

/// The browser's figures card carries every text of the desktop's `edit_figures.slint`: the
/// titles, Keep as Trial, the tilt caption, the copy tooltip and the outline name.
#[test]
fn the_browser_figures_card_mirrors_the_desktop() {
    // The browser's editor has no second card for the crystal axis under the figures.
    let except = [
        ("CRYSTAL AXIS", "KitFigures"),
        ("Doubling in this view", "KitFigures"),
    ]
    .map(|(text, control)| Except { text, control });
    assert_mirrored(
        &["components/solid_viewport/edit_figures.slint"],
        &["views/edit_figures.slint"],
        &except,
    );
    let (Some(web_app), Some(desktop_app)) = (web_app(), desktop_app()) else {
        return;
    };
    let browser =
        fs::read_to_string(web_app.join("ui/views/edit_figures.slint")).expect("the browser card");
    let texts = live_literals(&browser);
    for expected in [
        "VS BASELINE",
        "FIGURES",
        "FACE-UP",
        "Keep as Trial",
        "Tilt average ",
    ] {
        assert!(
            texts.iter().any(|text| text == expected),
            "the browser figures card lacks {expected:?}"
        );
    }
    // The outline name stands in an `if` condition, which is no text of an element.
    assert!(
        browser.contains("if GuideModel.highlight-target == \"keep_trial_button\": Rectangle {"),
        "the browser figures card does not outline keep_trial_button"
    );
    let desktop =
        fs::read_to_string(desktop_app.join("ui/components/solid_viewport/edit_figures.slint"))
            .expect("the desktop figures card");
    let tooltip = live_literals(&desktop)
        .into_iter()
        .find(|text| text.starts_with("Click to copy these figures."))
        .expect("the desktop card has its copy tooltip");
    assert!(
        texts.contains(&tooltip),
        "the browser card lacks the copy tooltip"
    );
}

#[test]
fn the_browser_planner_view_mirrors_the_desktop() {
    let desktop = ["components/rough_planner/fit_view.slint"];
    let browser = ["planner/fit_view.slint"];
    assert_mirrored(&desktop, &browser, &[]);
}

/// The text of the Slint file at `path` with its white space put together and `_` for `-`.
fn folded(path: &std::path::Path) -> String {
    let text = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('-', "_")
}

/// The desktop and the browser folded texts of the planner files named `desktop` and `web`, or
/// `None` without the workspace around this crate.
fn both(desktop: &str, web: &str) -> Option<[String; 2]> {
    let (web_app, desktop_app) = (web_app()?, desktop_app()?);
    Some([
        folded(&desktop_app.join("ui/components/rough_planner").join(desktop)),
        folded(&web_app.join("ui/planner").join(web)),
    ])
}

#[test]
fn both_planners_offer_an_edge_only_on_a_block() {
    let Some(views) = both("fit_view.slint", "fit_view.slint") else {
        return;
    };
    for text in views {
        let at = text
            .find("\"Click an edge to cut it")
            .expect("the hint of a block");
        let start = text[..at]
            .char_indices()
            .rev()
            .nth(199)
            .map_or(0, |(index, _)| index);
        let before = &text[start..at];
        assert!(
            before.contains("RoughPlanModel.base_kind != 0 ?"),
            "{before}"
        );
        assert!(!text.contains("RoughPlanModel.base_kind == 3 ? \"Drag to orbit"));
    }
}

#[test]
fn both_planners_show_the_answer_of_a_pick() {
    let (Some(cards), Some(views)) = (
        both("axis_panel.slint", "axis_card.slint"),
        both("fit_view.slint", "fit_view.slint"),
    ) else {
        return;
    };
    for card in cards {
        assert!(card.contains(
            "RoughPlanModel.axis_note != \"\" && (RoughPlanModel.axis_pick == 0 || \
             RoughPlanModel.axis_note_level > 0)"
        ));
    }
    for view in views {
        assert!(view.contains("RoughPlanModel.axis_note + \" Escape cancels.\""));
    }
}
