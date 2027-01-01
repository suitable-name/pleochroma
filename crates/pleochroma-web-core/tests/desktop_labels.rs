//! Pins the browser's visible labels and hints to the desktop's for the dialogs and tabs that
//! have a desktop twin.
//!
//! The page is wasm32-only, so its Slint files are read as source here, element by element
//! (`slint_mirror`). The checks skip when the apps are not next to this crate.

mod common;
mod optimizer_views;
mod planner_columns;
mod results_column;
mod saved_plans;
mod slint_mirror;

use common::{sources, web_app};
use slint_mirror::{
    Except, assert_mirrored, desktop_app, live_literals, mirror_problems, text_literals,
};
use std::{collections::BTreeSet, fs, path::Path};

/// The field, property and callback names of a Slint model file, with each underscore turned
/// to the kebab case Slint spells: every field of its structs and every property and callback
/// of its global.
fn model_members(slint: &str) -> BTreeSet<String> {
    let mut members = BTreeSet::new();
    let mut in_struct = false;
    for raw in slint.lines() {
        let line = raw.trim();
        if line.starts_with("//") || line.is_empty() {
            continue;
        }
        if line.starts_with("export struct ") {
            in_struct = true;
            continue;
        }
        if in_struct {
            if line == "}" {
                in_struct = false;
            } else if let Some((name, _)) = line.split_once(':') {
                let name = name.trim();
                if !name.is_empty() {
                    members.insert(name.replace('_', "-"));
                }
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("callback ")
            && let Some((name, _)) = rest.split_once('(')
        {
            members.insert(name.trim().replace('_', "-"));
            continue;
        }
        if line.contains(" property ")
            && let Some((_, after)) = line.split_once('>')
        {
            let name = after.trim().trim_end_matches(';');
            let name = name.split(':').next().map_or("", str::trim);
            if !name.is_empty() {
                members.insert(name.replace('_', "-"));
            }
        }
    }
    members
}
/// The History tab's desktop words are the browser's: the Steps, Trials and Variants segments
/// and their hints, the heading and every label the browser's tap list draws, the current
/// row's Keep as Trial flag, and the row's save-variant button.
#[test]
fn the_browser_history_tab_mirrors_the_desktop() {
    let except = [
        // The browser's step list is a plain tap list: no thumbnails and no keyboard cursor.
        ("Drawing", "Drawing"),
        ("Does Not Solve", "Does Not Solve"),
        ("History Steps", "FocusScope"),
        // Nor has it the hints of a step, the parts of a step's spoken name or the sentence
        // about going back: it is the tap list.
        (
            r"Going to a step is switched off while the editor is\nbusy or the lesson has switched off Undo and Redo.",
            "Rectangle",
        ),
        ("The design stands at this step now.", "Rectangle"),
        (
            r"Go forward to this step, which you undid. It\nstays in the list until you make a new change.",
            "Rectangle",
        ),
        (
            "Go back to this step. The steps after it stay in the list, so you can come back.",
            "Rectangle",
        ),
        (", ", "Rectangle"),
        (", now", "Rectangle"),
        (
            "Click a step to go back to it. Undone steps stay here until you make a new change.",
            "Text",
        ),
    ]
    .map(|(text, control)| Except { text, control });
    assert_mirrored(
        &["components/editor_inspector/history_tab.slint"],
        &["editor/inspector_history.slint"],
        &except,
    );
}

/// The browser's Trials view carries every text, hint, label and reader name of the desktop's
/// Trials view: the buttons, the sort bar, the table rows and their stars, the note field, the
/// selected trial's figures and the Record Every Change switch.
#[test]
fn the_browser_trials_view_mirrors_the_desktop() {
    assert_mirrored(
        &["components/editor_inspector/trials_view.slint"],
        &["editor/trials_view.slint"],
        &[],
    );
}

/// The browser's Variants view carries every text, hint, label and reader name of the
/// desktop's Variants section: the cards, the "..." menu, the form, the empty texts and the
/// text comparison page.
#[test]
fn the_browser_variants_view_mirrors_the_desktop() {
    const FORM: &str = "components/editor_inspector/variants_section/form.slint";
    let (Some(desktop_app), Some(web_app)) = (desktop_app(), web_app()) else {
        return;
    };
    let read = |app: &Path, path: &str| {
        let file = app.join("ui").join(path);
        fs::read_to_string(&file)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", file.display()))
    };
    let desktop = [
        "components/editor_inspector/variants_section.slint",
        "components/editor_inspector/variants_section/variant_card.slint",
        FORM,
        "components/editor_inspector/variants_section/variant_diff_page.slint",
        "components/editor_inspector/variants_section/compare_card.slint",
    ]
    .map(|path| (path, read(&desktop_app, path)));
    let browser = ["editor/variants_section.slint", "editor/variant_pages.slint"]
        .map(|path| read(&web_app, path));
    let mut desktop = desktop.each_ref().map(|(path, text)| (*path, text.as_str()));
    let browser = browser.each_ref().map(String::as_str);
    let problems = mirror_problems(&desktop, &browser, &[]);
    assert!(
        problems.is_empty(),
        "the browser's Variants view lacks these texts:\n  {}",
        problems.join("\n  ")
    );

    let (_, form) = desktop
        .iter_mut()
        .find(|(path, _)| *path == FORM)
        .expect("the desktop mirror includes the Variants form");
    let changed_hint = "Close the variant form and leave the design as it was.";
    let changed_form = form.replacen(
        r#""Close this form without changing anything. Escape does the same.""#,
        &format!(r#""{changed_hint}""#),
        1,
    );
    *form = &changed_form;

    assert_eq!(
        mirror_problems(&desktop, &browser, &[]),
        [format!(r#"{FORM}: TipButton ["Cancel"]: hint "{changed_hint}""#)]
    );
}

/// Every field of the desktop Trials model's structs and every property and callback of its
/// global exists in the browser's `models/trials_model.slint` under its kebab-case name.
///
/// Except `selected-note`: the desktop's note field takes the kept note from it and lays its
/// own typed draft over it. In the browser Rust owns the draft, and `note-text` is already
/// the draft, else the kept note.
#[test]
fn the_browser_trials_model_mirrors_the_desktop() {
    let Some(web_app) = web_app() else {
        return;
    };
    let Some(desktop_app) = desktop_app() else {
        return;
    };
    let desktop = fs::read_to_string(desktop_app.join("ui/models/trials.slint"))
        .expect("the desktop trials model");
    let browser = fs::read_to_string(web_app.join("ui/models/trials_model.slint"))
        .expect("the browser trials model");
    let desktop_members = model_members(&desktop);
    for expected in ["change-text", "selected-label", "toggle-star", "keep-trial"] {
        assert!(
            desktop_members.contains(expected),
            "the model reader found no `{expected}` in the desktop trials model"
        );
    }
    let browser_members = model_members(&browser);
    let missing: Vec<&str> = desktop_members
        .iter()
        .map(String::as_str)
        .filter(|member| *member != "selected-note" && !browser_members.contains(*member))
        .collect();
    assert!(
        browser_members.contains("note-text"),
        "the browser trials model lacks the note field's text"
    );
    assert!(
        missing.is_empty(),
        "the browser trials model lacks these desktop members: {missing:?}"
    );
    assert!(
        browser.contains("export global TrialsModel"),
        "the browser model does not declare the TrialsModel global"
    );
}

/// The browser's Crystal Axis card, rule editor and stone rows carry every text and hint of the
/// desktop's `axis_panel.slint`, `rule_editor.slint` and `stone_rows.slint`, except the color-zone
/// entry point the browser does not offer; the Find the Axis menu and the card's labels are
/// present too.
#[test]
fn the_browser_crystal_axis_card_mirrors_the_desktop() {
    // The browser has no Rough Color, so From Color Zones is not offered.
    let zones = "From Color Zones";
    let except = [
        (zones, zones),
        (
            "Set the crystal axis along the axis of the color zone you accepted in Rough Color.",
            zones,
        ),
        (
            "Needs an accepted color zone that runs along the crystal (a cylinder or prism around its axis) in Rough Color.",
            zones,
        ),
        (
            "Find the crystal axis from the rough: click a face or an edge in the view, fit it to the crystal's length, or take it from a color zone.",
            "Find the Axis",
        ),
    ]
    .map(|(text, control)| Except { text, control });
    for entry in except.map(|except| except.text) {
        assert!(
            entry.contains("Color") || entry.contains("color zone"),
            "the except entry {entry:?} is not a color-zone item"
        );
    }
    assert_mirrored(
        &[
            "components/rough_planner/axis_panel.slint",
            "components/rough_planner/rule_editor.slint",
            "components/rough_planner/stone_rows.slint",
        ],
        &[
            "planner/axis_card.slint",
            "planner/rule_editor.slint",
            "planner/stone_rows.slint",
        ],
        &except,
    );
    let Some(web_app) = web_app() else {
        return;
    };
    let slint = sources(&web_app, "ui", "slint");
    let planner: Vec<String> = slint
        .iter()
        .filter(|(path, _)| path.starts_with("ui/planner/"))
        .flat_map(|(_, text)| live_literals(text))
        .collect();
    for label in [
        "Crystal Axis",
        "Unknown",
        "Known",
        "Find the Axis",
        "Fit to Crystal Length",
        "Align to Face",
        "Align to Edge",
        "Tilt",
        "Turn",
        "Orientation rule",
        "Change",
        "Default",
        "Ignore the Axis",
        "Set",
        "Preferred",
        "Required",
        "Tolerance",
        "Reason",
        "Done",
        "Pose",
        "Lock",
        "Locked",
        "Re-Fit",
        "Free Orientation",
        "Done Turning",
    ] {
        assert!(
            planner.iter().any(|text| text == label),
            "the browser planner lacks the label {label:?}"
        );
    }
}

/// The text of `source` from the `component <name>` declaration through the line before the
/// next `component` declaration, or to the end of the file.
fn component_source(source: &str, name: &str) -> String {
    let marker = format!("component {name}");
    let start = source
        .find(&marker)
        .unwrap_or_else(|| panic!("no {marker} in the source"));
    let rest = &source[start + marker.len()..];
    let next = rest
        .match_indices("\ncomponent ")
        .chain(rest.match_indices("\nexport component "))
        .map(|(at, _)| at + 1)
        .min()
        .unwrap_or(rest.len());
    format!("{marker}{}", &rest[..next])
}

/// The Baseline menu on the command bar says what the desktop's does: the button with its
/// chevron and hint, the caption and the three items, text for text.
#[test]
fn the_browser_baseline_menu_mirrors_the_desktop() {
    let Some(web_app) = web_app() else {
        return;
    };
    let Some(desktop_app) = desktop_app() else {
        return;
    };
    let desktop = fs::read_to_string(
        desktop_app.join("ui/components/editor_command_bar/analysis_groups.slint"),
    )
    .expect("the desktop analysis groups");
    let browser = fs::read_to_string(web_app.join("ui/editor/tier_table_commands.slint"))
        .expect("the browser command bar");
    assert!(
        browser.contains("if GuideModel.shows-advanced(): BaselineGroup {}"),
        "the Simple interface does not hide the Baseline menu"
    );
    let desktop_texts: Vec<String> = live_literals(&component_source(&desktop, "SnapshotGroup"))
        .into_iter()
        // The ids of the desktop's command table are no texts.
        .filter(|literal| !literal.is_empty() && !literal.starts_with("solve."))
        .collect();
    let browser_texts = live_literals(&component_source(&browser, "BaselineGroup"));
    for expected in [
        "Baseline",
        "Set as Baseline",
        "Compare...",
        "Measure Tilt",
        "Stop Measuring",
    ] {
        assert!(
            desktop_texts.iter().any(|text| text.as_str() == expected),
            "the desktop SnapshotGroup lacks {expected:?}"
        );
        assert!(
            browser_texts.iter().any(|text| text.as_str() == expected),
            "the browser BaselineGroup lacks {expected:?}"
        );
    }
    let missing: Vec<&String> = desktop_texts
        .iter()
        .filter(|text| !browser_texts.contains(text))
        .collect();
    assert!(
        missing.is_empty(),
        "the browser BaselineGroup lacks these texts of the desktop SnapshotGroup:\n  {missing:#?}"
    );
}

/// The Compare to Baseline panel says what the desktop's does, Compare Visually... included.
#[test]
fn the_compare_to_baseline_panel_mirrors_the_desktop() {
    assert_mirrored(
        &["components/retarget_dialog/baseline_compare.slint"],
        &["editor/baseline_compare.slint"],
        &[],
    );
}

/// The browser's compare view and optical-figures strip carry every text and hint of the
/// desktop's compare view and strip.
#[test]
fn the_browser_compare_view_mirrors_the_desktop() {
    assert_mirrored(
        &[
            "components/compare_view.slint",
            "components/compare_metrics_strip.slint",
        ],
        &[
            "components/compare_view.slint",
            "components/compare_metrics_strip.slint",
        ],
        &[],
    );
    // A view mounted over an open comparison reports its size once, as the desktop's does.
    let Some(web_app) = web_app() else {
        return;
    };
    let view = fs::read_to_string(web_app.join("ui/components/compare_view.slint"))
        .expect("the browser compare view");
    let init = view
        .split_once("init => {")
        .and_then(|(_, rest)| rest.split_once('}'))
        .map_or("", |(block, _)| block);
    assert!(init.contains("root.resize_pulse = 1;"), "{init}");
}

/// The browser's User Guide and README name the Baseline menu the way the desktop manual does;
/// neither says Snapshot Design or Compare to Snapshot... any more.
#[test]
fn the_user_guide_and_readme_say_baseline() {
    let Some(web_app) = web_app() else {
        return;
    };
    let guide = fs::read_to_string(web_app.join("ui/components/user_guide_dialog.slint"))
        .expect("the browser user guide");
    let readme = fs::read_to_string(web_app.join("README.md")).expect("the web README");
    for (name, text) in [("user_guide_dialog.slint", guide), ("README.md", readme)] {
        for old in ["Snapshot Design", "Compare to Snapshot..."] {
            assert!(!text.contains(old), "{name} still says {old:?}");
        }
        assert!(
            text.contains("the Baseline menu"),
            "{name} does not name the Baseline menu"
        );
    }
}

/// Compare to Baseline opens through `baseline::open_compare`; with no Baseline it says
/// "Press Set as Baseline first.", the panel is in `dialog-open`, and the Snapshot model is gone.
#[test]
fn the_compare_panel_says_press_set_as_baseline_first() {
    let Some(web_app) = web_app() else {
        return;
    };
    let compare = fs::read_to_string(web_app.join("src/editor/baseline/compare.rs"))
        .expect("the baseline compare module");
    assert!(compare.contains("pub fn open_compare(ctx: &Ctx)"));
    assert!(
        compare.contains("show_message(ctx, MessageKind::Info, NO_BASELINE)"),
        "open_compare does not show the menu's sentence with Info when there is no Baseline"
    );
    assert!(compare.contains("COMPARE_OPENED"));
    let app = fs::read_to_string(web_app.join("ui/app.slint")).expect("app.slint");
    assert!(
        app.contains("BaselineCompareModel.compare-open"),
        "dialog-open does not include the Compare to Baseline panel"
    );
    assert!(
        !app.contains("SnapshotModel"),
        "app.slint still names SnapshotModel"
    );
    assert!(
        !app.contains("Snapshot Design") && !app.contains("Compare to Snapshot"),
        "the Design menu still offers the Snapshot items"
    );
}

/// The Library menu offers the desktop planner items: opening the Rough Planner and the
/// selected design's exclusion toggle.
#[test]
fn the_browser_library_menu_mirrors_the_desktop_planner_items() {
    let Some(web_app) = web_app() else {
        return;
    };
    let app = fs::read_to_string(web_app.join("ui/app.slint")).expect("app.slint");
    let texts = live_literals(&app);
    for expected in ["Plan Rough...", "Exclude from or Include in Planner"] {
        assert!(
            texts.iter().any(|text| text == expected),
            "app.slint lacks {expected:?}"
        );
    }
}

/// The browser's Edit as Text dialog carries every text and hint of the desktop's dialog,
/// and the Edit menu offers the dialog under the desktop's title.
#[test]
fn the_browser_edit_as_text_mirrors_the_desktop() {
    // The browser's command is Save .asc.
    let command = Except {
        text: "These are the cutting instructions as .asc text, the same text Export Edited .asc writes. ",
        control: "Text",
    };
    // The browser's Close button also says that Escape closes.
    let close = Except {
        text: "Close Edit as Text. If the text has edits that were not applied, you are asked first.",
        control: "Close",
    };
    // The browser's dialog is no `ModalScope` with a title of its own, so why Apply is off
    // has no caption to be matched by. The sentences are asserted below instead.
    let apply_hints = [
        "Wait a moment: the cut depths are still being worked out.",
        "The instructions cannot be shown as text, so there is nothing to apply.",
        "Turn the text into the design. It is one change, and Undo takes it back.",
        "Nothing to apply yet: change the text so that the check below says it is fine, or fix the problem the check names.",
    ];
    let mut except = vec![command, close];
    except.extend(apply_hints.map(|text| Except {
        text,
        control: "ModalScope",
    }));
    assert_mirrored(
        &["components/raw_text_dialog.slint"],
        &["editor/raw_text_dialog.slint"],
        &except,
    );
    let Some(web_app) = web_app() else {
        return;
    };
    let slint = sources(&web_app, "ui", "slint");
    let dialog = slint
        .iter()
        .find(|(relative, _)| relative == "ui/editor/raw_text_dialog.slint")
        .map(|(_, text)| live_literals(text))
        .expect("the web app has the Edit as Text dialog");
    for hint in apply_hints {
        assert!(
            dialog.iter().any(|literal| literal == hint),
            "the browser dialog lacks the Apply hint {hint:?}"
        );
    }
    let app = slint
        .iter()
        .find(|(relative, _)| relative == "ui/app.slint")
        .map(|(_, text)| text.as_str())
        .expect("the web app has ui/app.slint");
    assert!(
        live_literals(app)
            .iter()
            .any(|literal| literal.as_str() == "Edit as Text..."),
        "app.slint lacks the \"Edit as Text...\" Edit menu item"
    );
}

/// The browser's Tune view carries every text and hint of the desktop's Tune tab, its chart and
/// its metric legend.
#[test]
fn the_browser_tune_view_mirrors_the_desktop() {
    assert_mirrored(
        &[
            "components/editor_inspector/tune_tab.slint",
            "components/editor_inspector/tune_metric_legend.slint",
        ],
        &[
            "editor/tune_angle_field.slint",
            "editor/tune_tab.slint",
            "editor/tune_chart.slint",
            "editor/tune_metric_legend.slint",
        ],
        &[],
    );
}
