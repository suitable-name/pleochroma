//! The Angle Sweep, Paths, Optimize and optimizer compare surfaces carry the desktop's texts.

use super::{
    Except, assert_mirrored, desktop_app, live_literals, model_members, text_literals, web_app,
};
use std::fs;

/// The browser's Angle Sweep dialog (One Tier) carries every text and hint of the desktop's
/// dialog, its form, its table and its chart.
#[test]
fn the_browser_angle_sweep_mirrors_the_desktop_one_tier() {
    assert_mirrored(
        &[
            "components/sweep_dialog.slint",
            "components/sweep_dialog/sweep_form.slint",
            "components/sweep_dialog/sweep_table.slint",
            "components/sweep_dialog/sweep_chart.slint",
        ],
        &[
            "editor/sweep_dialog.slint",
            "editor/sweep_dialog/sweep_button.slint",
            "editor/sweep_dialog/sweep_chart.slint",
            "editor/sweep_dialog/sweep_form.slint",
            "editor/sweep_dialog/sweep_style.slint",
            "editor/sweep_dialog/sweep_table.slint",
        ],
        &[],
    );
}

/// The browser's Angle Sweep dialog (Two Tiers) carries every text and hint of the desktop's
/// Two Tiers form and heat map.
#[test]
fn the_browser_two_tiers_mode_mirrors_the_desktop() {
    assert_mirrored(
        &[
            "components/sweep_dialog/sweep_two_tier.slint",
            "components/sweep_dialog/sweep_heatmap.slint",
        ],
        &[
            "editor/sweep_dialog/sweep_button.slint",
            "editor/sweep_dialog/sweep_chart.slint",
            "editor/sweep_dialog/sweep_form.slint",
            "editor/sweep_dialog/sweep_heatmap.slint",
            "editor/sweep_dialog/sweep_style.slint",
            "editor/sweep_dialog/sweep_table.slint",
            "editor/sweep_dialog/sweep_two_tier.slint",
        ],
        &[],
    );
}

/// The browser's Paths view carries every text and hint of the desktop's Paths view, except the
/// "Show in Path-Traced" hints of the weakness rows: the browser has no Optical Diagnostics
/// layers to switch on.
#[test]
fn the_browser_paths_view_mirrors_the_desktop() {
    // The ": " joins the parts of the spoken name of the link that shows a layer.
    let except = [
        "Show the Path-Traced view with this layer of Optical Diagnostics switched on.",
        ": ",
    ]
    .map(|text| Except {
        text,
        control: "R3Link",
    });
    assert_mirrored(
        &["components/editor_inspector/paths_view.slint"],
        &["editor/paths_view.slint"],
        &except,
    );
}

/// Neither app types a design count into a size tile: the model's default is empty and the
/// browser pushes the shared crate's list.
#[test]
fn the_browser_tiles_hold_no_typed_count() {
    let Some(web_app) = web_app() else {
        return;
    };
    let desktop_app = desktop_app().expect("the desktop app stands beside the web app");
    for file in [
        web_app.join("ui/editor/paths_model.slint"),
        desktop_app.join("ui/models/paths.slint"),
    ] {
        let text = fs::read_to_string(&file).expect("a paths model");
        assert!(
            !live_literals(&text)
                .iter()
                .any(|literal| literal.starts_with("About ")),
            "{} types a design count",
            file.display()
        );
    }
    let glue = fs::read_to_string(web_app.join("src/editor/paths/mod.rs"))
        .expect("the browser's Paths glue");
    let body_of = |head: &str| {
        glue.split(head)
            .nth(1)
            .and_then(|rest| rest.split("\n}").next())
            .unwrap_or_else(|| panic!("the Paths glue has no {head:?}"))
    };
    assert!(
        body_of("pub fn wire(").contains("set_fixed_texts(&model);"),
        "wire does not set the fixed texts"
    );
    let fixed = body_of("fn set_fixed_texts(");
    assert!(
        fixed.contains("size_details()") && fixed.contains("model.set_size_details("),
        "the fixed texts do not push the list"
    );
}

/// The browser's run card types no number but the seed's 0: an empty field shows the size's own.
#[test]
fn the_browser_run_card_holds_no_typed_number() {
    let Some(web_app) = web_app() else {
        return;
    };
    let view = fs::read_to_string(web_app.join("ui/editor/paths_view.slint"))
        .expect("the browser's Paths view");
    let placeholders: Vec<&str> = view
        .lines()
        .filter(|line| line.contains("placeholder-text:"))
        .map(str::trim)
        .collect();
    assert_eq!(
        placeholders,
        [
            "placeholder-text: PathsModel.own-seeds;",
            "placeholder-text: PathsModel.own-refine;",
            "placeholder-text: PathsModel.own-steps;",
            "placeholder-text: \"0\";",
        ]
    );
    let push = fs::read_to_string(web_app.join("src/editor/paths/push.rs"))
        .expect("the browser's Paths push");
    assert!(push.contains("apply_own(&model, &own_counts(values.size))"));
}

/// The browser's Design Paths gallery, cards and detail page carry every text and hint of the
/// desktop's three files, except the pop-out / dock controls and the manual button: the browser
/// has no separate Paths window and no manual.
#[test]
fn the_browser_paths_gallery_mirrors_the_desktop() {
    let except = [
        ("Pop Out", "Pop Out"),
        (
            "Move the gallery into its own window. The picture shows the stone again.",
            "Pop Out",
        ),
        ("Dock", "Dock"),
        ("Bring the gallery back into the main window.", "Dock"),
        ("Open the manual page on Design Paths", "HelpButton"),
    ]
    .map(|(text, control)| Except { text, control });
    assert_mirrored(
        &[
            "components/paths_gallery.slint",
            "components/path_card.slint",
            "components/path_detail.slint",
        ],
        &[
            "editor/paths_gallery.slint",
            "editor/path_card.slint",
            "editor/path_detail.slint",
        ],
        &except,
    );
    let (Some(web_app), Some(desktop_app)) = (web_app(), desktop_app()) else {
        return;
    };
    for file in [
        desktop_app.join("ui/components/paths_gallery.slint"),
        web_app.join("ui/editor/paths_gallery.slint"),
    ] {
        assert_scrolls_by_row(&file);
    }
    // The mirror reads the sentences, not what chooses them.
    let card = fs::read_to_string(web_app.join("ui/editor/path_card.slint"))
        .expect("the browser path card");
    for chosen in [
        "AppModel.view-tab != 0 ? \"The path is in the picture.",
        "GuideModel.shows-advanced() ? \"Apply this path as one undoable step. Your design stays",
    ] {
        assert!(card.contains(chosen), "the browser path card lacks {chosen:?}");
    }
}

/// The gallery asks its list for a row by number and gives a row no height of its own, so the
/// last row is as tall as its text.
fn assert_scrolls_by_row(file: &std::path::Path) {
    let text = fs::read_to_string(file).expect("a paths gallery");
    let flat = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('_', "-");
    let name = file.display();
    assert!(flat.contains("ensure-row-visible("), "{name}");
    let row = flat
        .split("for row in PathsModel.grid-rows:")
        .nth(1)
        .and_then(|rest| rest.split("if row.kind").next())
        .unwrap_or_else(|| panic!("{name} has no row delegate"));
    assert!(!row.contains("height:"), "{name}: {row}");
}

/// The browser's Optimize tab carries the desktop's Search | Tune | Paths segment and its
/// Simple "Explore Paths..." button: the three segment texts and hints, and the button's text
/// and hint, from the desktop `optimize_tab.slint`, found in the browser's
/// `editor/optimize_tab.slint`.
#[test]
fn the_browser_optimize_views_mirror_the_desktop() {
    let Some(web_app) = web_app() else {
        return;
    };
    let desktop_app = desktop_app().expect("the desktop app stands beside the web app");
    let desktop =
        fs::read_to_string(desktop_app.join("ui/components/editor_inspector/optimize_tab.slint"))
            .expect("the desktop optimize tab");
    let browser = fs::read_to_string(web_app.join("ui/editor/optimize_tab.slint"))
        .expect("the browser optimize tab");
    let desktop_texts = text_literals(&desktop);
    let browser_texts = live_literals(&browser);
    for expected in [
        "Search",
        "Let Optimize search for better angles and rank the candidates.",
        "Tune",
        "Paths",
        "Explore Paths...",
        "Tries structural changes the Optimize search cannot make, and keeps the ones that can be cut.",
    ] {
        assert!(
            desktop_texts.iter().any(|text| text == expected),
            "the desktop optimize tab lacks {expected:?}"
        );
        assert!(
            browser_texts.iter().any(|text| text == expected),
            "the browser optimize tab lacks {expected:?}"
        );
    }
    for prefix in [
        "Take the tiers one at a time",
        "Look for ways forward that Optimize cannot take",
    ] {
        let expected = desktop_texts
            .iter()
            .find(|text| text.starts_with(prefix))
            .unwrap_or_else(|| panic!("the desktop optimize tab lacks the hint {prefix:?}"));
        assert!(
            browser_texts.contains(expected),
            "the browser optimize tab lacks the hint {expected:?}"
        );
    }
}

/// The browser's Optimize comparison pane carries every text and hint of the desktop's
/// `optimizer_compare_pane.slint`; the Optimize tab offers the desktop's "Compare..." entry,
/// the main area mounts the pane while `optimizer-inline-open`, the Retarget dialog embeds
/// the compare view while `embedded-open`, and the compare model carries the desktop's
/// members for both surfaces.
#[test]
fn the_browser_optimizer_compare_pane_mirrors_the_desktop() {
    assert_mirrored(
        &["components/optimizer_compare_pane.slint"],
        &["editor/optimizer_compare_pane.slint"],
        &[],
    );
    let Some(web_app) = web_app() else {
        return;
    };
    let Some(desktop_app) = desktop_app() else {
        return;
    };
    let desktop_tab = fs::read_to_string(
        desktop_app.join("ui/components/editor_inspector/optimize_tab/results.slint"),
    )
    .expect("the desktop optimize results");
    let browser_tab = fs::read_to_string(web_app.join("ui/editor/optimize_tab.slint"))
        .expect("the browser optimize tab");
    let desktop_texts = text_literals(&desktop_tab);
    let browser_texts = live_literals(&browser_tab);
    for expected in [
        "Compare...",
        "Compare this candidate in the editor: side by side, with a split\\nslider, or as an overlay, with optical figures and tilt averages.",
    ] {
        assert!(
            desktop_texts.iter().any(|text| text == expected),
            "the desktop optimize tab lacks {expected:?}"
        );
        assert!(
            browser_texts.iter().any(|text| text == expected),
            "the browser optimize tab lacks {expected:?}"
        );
    }
    assert!(
        browser_tab.contains("CompareModel.open-optimize()"),
        "the browser optimize tab's Compare... button does not open the Optimize comparison"
    );
    let main_area = fs::read_to_string(web_app.join("ui/views/main_area.slint"))
        .expect("the browser main area");
    let flat_main = main_area.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        flat_main.contains("if root.inline-compare: OptimizerComparePane {"),
        "the main area does not mount the Optimize comparison pane while optimizer-inline-open"
    );
    assert!(
        flat_main.contains("AppModel.has-design && CompareModel.optimizer-inline-open"),
        "the main area does not follow CompareModel.optimizer-inline-open"
    );
    let retarget = fs::read_to_string(web_app.join("ui/editor/retarget_dialog.slint"))
        .expect("the browser retarget dialog");
    let flat_retarget = retarget.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        flat_retarget.contains("CompareModel.embedded-open"),
        "the Retarget dialog does not embed the compare view while embedded-open"
    );
    assert!(
        flat_retarget.contains("CompareView {"),
        "the Retarget dialog does not draw the embedded CompareView"
    );
    let desktop_model = fs::read_to_string(desktop_app.join("ui/models/compare.slint"))
        .expect("the desktop compare model");
    let browser_model = fs::read_to_string(web_app.join("ui/models/compare_model.slint"))
        .expect("the browser compare model");
    let desktop_members = model_members(&desktop_model);
    let browser_members = model_members(&browser_model);
    // The desktop's Retarget dialog mounts its embedded view while the dialog itself is open
    // and keeps no flag for it in the compare model; the browser's model says whether its
    // embedded session stands.
    let desktop_retarget =
        fs::read_to_string(desktop_app.join("ui/components/retarget_dialog.slint"))
            .expect("the desktop retarget dialog");
    let flat_desktop = desktop_retarget
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        flat_desktop.contains("if RetargetModel.is_open && !card.narrow: CompareView {"),
        "the desktop Retarget dialog does not embed the compare view"
    );
    assert!(
        browser_members.contains("embedded-open"),
        "the browser compare model lacks \"embedded-open\""
    );
    for member in [
        "optimizer-inline-open",
        "after-waiting",
        "before-unavailable",
        "open-optimize",
        "open-retarget-embedded",
        "close-embedded",
        "inline-visibility-changed",
    ] {
        assert!(
            desktop_members.contains(member),
            "the desktop compare model lacks {member:?}"
        );
        assert!(
            browser_members.contains(member),
            "the browser compare model lacks {member:?}"
        );
    }
}
