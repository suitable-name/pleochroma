//! The facts of the Rough Planner's chapters, compared with the program.

use pleochroma_cut_core::rough_plan::{
    RoughBase, RoughModel,
    mesh_io::{MeshUnit, units_hint},
    saved::{
        fixtures::{sample_layout_in, write},
        format::plan_summary,
    },
};
use pleochroma_cut_test_support::{
    app_source::{source, sources},
    markdown::Page,
};
use pleochroma_editor::{
    guide::GuideCatalog,
    rough_planner::{
        library_link::{label_for_all, label_for_result},
        saved_texts::saved_message,
    },
};
use pleochroma_rules::{SlintTree, flat};

#[test]
fn the_manual_names_the_moment_of_the_counts() {
    let planning = Page::topic("24-planning-results#planning");
    let chapter = pleochroma_cut_test_support::app_source::read("docs/manual/24-planning-results.md");
    let paragraph = chapter
        .split("\n\n")
        .find(|paragraph| paragraph.contains("The counts follow the library"))
        .expect("the paragraph on when candidate counts are refreshed");
    assert!(
        flat(paragraph).contains("when the library list has followed a change of its search or filters"),
        "{paragraph}"
    );
    assert!(!paragraph.contains("about a second"), "{paragraph}");

    let plan = source("ui/components/rough_planner/plan_form.slint");
    for label in ["Current Filter", "Whole Library"] {
        assert!(planning.contains(label), "{label}");
        assert!(plan.literals().iter().any(|literal| literal.text == label), "{label}");
    }
}

/// The chapter and the lesson say what the Plan button does: an error text on screen does not
/// switch it off.
#[test]
fn the_manual_does_not_call_an_error_a_reason_for_a_grey_plan_button() {
    let block = source("ui/components/rough_planner/plan_block.slint").code_and_strings();
    let section = Page::topic("15-planning-a-rough#the-plan-block");
    assert!(section.contains("waits for the scan"), "{section}");
    assert!(block.contains("waits for the scan"));
    assert!(!section.contains("with an error"), "{section}");

    let keys = Page::topic("15-planning-a-rough#keyboard-shortcuts");
    assert!(keys.contains("Plan (the same as **Plan**)"), "{keys}");

    let chapter = Page::topic("15-planning-a-rough");
    for gone in [
        "grayed out while the model is invalid",
        "grayed out until the model is valid",
    ] {
        assert!(!chapter.contains(gone), "{gone}");
    }

    assert!(!block.contains("fix the red step first"));
    assert!(!block.contains("model_error"));

    let lesson = source("../../crates/pleochroma-editor/src/guide/tutorials/viewing/library.rs")
        .code_and_strings();
    assert!(!lesson.contains("Plan is grayed out while the model is not valid"));
}

/// Chapters 24, 37 and 22 quote the texts the program writes for a layout: the line under a saved
/// plan, the confirmation of a save, the library banners and the title of the lesson.
#[test]
fn the_manual_quotes_the_words_of_the_program() {
    let pebble = RoughModel::new(
        RoughBase::Pebble {
            x_mm: 18.4,
            y_mm: 11.0,
            z_mm: 9.6,
        },
        Vec::new(),
    );
    let layout = sample_layout_in(&pebble);
    let summary = plan_summary(&write(&pebble, &[layout.clone(), layout.clone(), layout]));
    let saved = Page::topic("37-saved-rough-plans#the-saved-plans-tab");
    assert!(saved.contains(&summary), "{summary}: {saved}");

    let saving = Page::topic("37-saved-rough-plans#saving");
    let confirmation = saved_message(3, "...");
    assert!(saving.contains(&confirmation), "{confirmation}: {saving}");

    let chapter = Page::topic("24-planning-results");
    for banner in [
        label_for_result(None, 3, 4),
        label_for_all(None, 10, 17),
        label_for_result(Some("Aqua pebble"), 2, 3),
    ] {
        assert!(chapter.contains(&banner), "{banner}: {chapter}");
    }

    let title = GuideCatalog::new()
        .get("library-planner-results")
        .expect("the lesson on the layouts")
        .title
        .clone();
    let tutorials = Page::topic("22-tutorials");
    assert!(tutorials.contains(&title), "{title}: {tutorials}");
}

/// The chapter quotes the units hint as the program says it, and no text names a "unit box".
#[test]
fn the_manual_quotes_the_units_hint() {
    let page = Page::topic("15-planning-a-rough");
    let sentence = units_hint(0.034, MeshUnit::Millimetre);
    assert!(page.contains(&sentence), "{sentence}: {page}");
    assert!(!page.contains("unit box"), "{page}");
    for file in sources("ui", "slint") {
        for literal in file.literals() {
            assert!(
                !literal.text.contains("unit box"),
                "{}: {}",
                file.path(),
                literal.text
            );
        }
    }
}

/// A scan of a saved plan has no file: the chapter says what File units does then.
#[test]
fn the_manual_says_what_file_units_does_without_a_file() {
    let page = Page::topic("15-planning-a-rough");
    let sentence = "**Re-read** is off, and **File units** then only sets the unit of the inclusion \
                    files you add.";
    assert!(page.contains(sentence), "{page}");
    let card = source("ui/components/rough_planner/scan_card.slint");
    assert!(
        card.literals()
            .iter()
            .any(|literal| literal.text == "Re-read")
    );
}

/// The chapter says when the Layout switch can be pressed, and the switch does what it says.
#[test]
fn the_layout_switch_waits_for_a_plan() {
    let view = Page::topic("24-planning-results#the-3d-view");
    let sentence = "**Layout** is grayed out until there is a layout; press **Plan** first. It shows the \
                    selected layout, or the one you looked at last.";
    assert!(view.contains(sentence), "{view}");
    assert!(
        !view.contains("is grayed out until a layout is selected"),
        "{view}"
    );

    let tree = SlintTree::new(&source("ui/components/rough_planner/fit_view.slint"));
    let segment = (0..tree.blocks().len())
        .find(|&id| {
            tree.blocks()[id].kind == "KitSegment"
                && tree
                    .bindings(id)
                    .iter()
                    .any(|binding| binding.name == "text" && binding.value.contains("Layout #"))
        })
        .expect("the Layout segment");
    assert!(tree.bindings(segment).iter().any(|binding| {
        binding.name == "enabled" && binding.value == "RoughPlanModel.results.length > 0"
    }));
}

/// The chapter says when the folded line of the losses names the rough skin, and the form has
/// that part of the line.
#[test]
fn the_manual_says_when_the_skin_is_named() {
    let page = Page::topic("24-planning-results");
    let sentence = "The line names the rough skin too when it is not zero.";
    assert!(page.contains(sentence), "{page}");
    let form = source("ui/components/rough_planner/plan_form.slint");
    assert!(
        form.literals()
            .iter()
            .any(|literal| literal.text.ends_with("skin "))
    );
}

/// The chapter does not bind Fit to Weight to the chip of the weight check, and neither does
/// the button.
#[test]
fn the_manual_says_when_fit_to_weight_works() {
    let page = Page::topic("15-planning-a-rough");
    assert!(
        page.contains("**Fit to Weight** takes a weight you have just typed, without Enter."),
        "{page}"
    );
    assert!(!page.contains("The button is available while the chip shows"));
    let code = source("ui/components/rough_planner/rough_form.slint").code();
    let gated: Vec<&str> = code
        .lines()
        .filter(|line| line.contains("enabled:") && line.contains("weight_check_level"))
        .collect();
    assert!(gated.is_empty(), "{gated:?}");
}

/// The import report's section names the block of a refused file, and the card draws it with its
/// button.
#[test]
fn a_refused_file_has_a_block_of_its_own() {
    let section = Page::topic("15-planning-a-rough#the-import-report");
    for sentence in [
        "A file that cannot be used never replaces this report. It is named, with the reason, in \
         a block above the scan card; **Dismiss** closes it.",
        "Each scan has its own report; the card shows the one of the rough on screen.",
    ] {
        assert!(section.contains(sentence), "{section}");
    }
    assert!(!section.contains("**refused**"), "{section}");

    let card = source("ui/components/rough_planner/scan_card.slint");
    let literals: Vec<String> = card.literals().into_iter().map(|lit| lit.text).collect();
    for drawn in ["Dismiss", "This file was not used. The rough stays as it was."] {
        assert!(literals.iter().any(|text| text == drawn), "{drawn}");
    }
    assert!(!card.code().contains("scan_verdict == 2"));
}

/// The paragraph on the counts names the text of a count that failed, and when it is taken
/// again.
#[test]
fn the_manual_says_what_not_counted_means() {
    let page = Page::topic("24-planning-results");
    let literal = source("src/gui/rough_plan/counts.rs")
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .find(|text| text == "not counted")
        .expect("the text");
    for sentence in [
        format!("When the library cannot be read they read \"{literal}\"."),
        "They are counted again with the next search of the library, when the planner is \
         opened and when you plan."
            .to_string(),
    ] {
        assert!(page.contains(&sentence), "{sentence}: {page}");
    }
}

#[test]
fn the_manual_says_where_a_stone_answers() {
    let page = Page::topic("25-crystal-axis#overriding-the-planner");
    assert!(page.contains(
        "The row says under the buttons what the program is doing with the stone and how it ended."
    ));
}

#[test]
fn the_manual_names_the_pose_the_color_chose() {
    let page = Page::topic("25-crystal-axis#overriding-the-planner");
    assert!(page.contains(
        "With Stone Orientation on Best Color, the row shows the pose the color chose. Press \
         **1** to give this stone the planner's pose back."
    ));
}

/// Both places that speak of the double-click say that a face is cut by it only while Face from
/// View is on.
#[test]
fn a_face_is_cut_by_double_click_only_while_face_from_view_is_on() {
    let clicking = Page::topic("15-planning-a-rough#clicking-in-the-3d-view");
    let sentence = "a double-click on an edge or a corner adds the cut at once and leaves the camera \
                    where it is. With **Face from View** on, that holds for a face too.";
    assert!(clicking.contains(sentence), "{clicking}");

    let view = Page::topic("24-planning-results#the-3d-view");
    let row = "Double-click an edge or a corner, or a face while **Face from View** is on (rough \
               view only)";
    assert!(view.contains(row), "{view}");
    assert!(
        !view.contains("Double-click an edge, corner or face (rough view only)"),
        "{view}"
    );
}

/// The chapter names the plans the time limit applies to and quotes the line under the field as
/// the form has it.
#[test]
fn the_manual_says_which_plans_have_a_time_limit() {
    let section = Page::topic("15-planning-a-rough#non-convex-roughs");
    let form = source("ui/components/rough_planner/plan_form.slint");
    let literals = form.literals();
    let line = literals
        .iter()
        .find(|literal| literal.text.starts_with("Such plans"))
        .expect("the line under the field")
        .text
        .clone();
    assert_eq!(line, "Such plans use a coarser grid and every core.");
    for sentence in [
        format!("with the line \"{line}\""),
        "a rough with a scan or with inclusions, and any rough while a stone of the selected \
         layout is locked, shows **Scan Plan Time Limit**"
            .to_string(),
        "A solid or outline rough without inclusions and without a locked stone has no limit."
            .to_string(),
    ] {
        assert!(section.contains(&sentence), "{sentence}: {section}");
    }
    assert!(!section.contains("ignore the limit"), "{section}");
    let hint = "A plan of a scan, of a rough with inclusions or around locked stones stops after \
                this many seconds and shows the best layouts found so far. 0 means no limit.";
    assert!(literals.iter().any(|literal| literal.text == hint));
    assert!(flat(&form.code()).contains("if RoughPlanModel.time_limit_applies"));
}

/// The chapter names the case of a file that does not solve with the words of the summary line.
#[test]
fn the_manual_quotes_the_note_about_unsolved_files() {
    let section = Page::topic("24-planning-results#which-designs-are-skipped");
    let note = pleochroma_editor::rough_planner::texts::unresolved_note(2);
    assert!(
        section.contains("**Designs whose file cannot be solved.**"),
        "{section}"
    );
    assert!(section.contains(&note), "{note}: {section}");
}

/// The chapter quotes the note and the stage line of a cancel as the program writes them.
#[test]
fn the_manual_quotes_the_cancel_message() {
    let code = source("src/gui/rough_plan/run/mod.rs");
    let literal = |start: &str| {
        code.literals()
            .into_iter()
            .map(|literal| literal.text)
            .find(|text| text.starts_with(start))
            .expect("the text")
    };
    let section = Page::topic("24-planning-results#planning");
    assert_eq!(literal("Planning"), "Planning cancelled.");
    for sentence in [
        format!("a line above them that says \"{}\"", literal("Planning")),
        format!("the stage line reads \"{}\"", literal("Cancelling")),
        "The layouts from before come back as they were".to_string(),
    ] {
        assert!(section.contains(&sentence), "{sentence}: {section}");
    }
    assert!(
        !section.contains("returns the planner to idle with"),
        "{section}"
    );
}

/// The chapter names each library link where the window has it.
#[test]
fn the_library_links_of_the_manual_are_the_ones_on_screen() {
    let section = Page::topic("24-planning-results#library-links");
    for sentence in [
        "**Show in Library** in the open part of a layout narrows the library to the designs of that layout",
        "**Show in Library** in the ⋯ menu of its card does the same.",
    ] {
        assert!(section.contains(sentence), "{sentence}: {section}");
    }
    assert!(!section.contains("menu of a design card narrows"), "{section}");

    let card = source("ui/components/rough_planner/result_card.slint");
    assert!(flat(&card.code()).contains("RoughPlanModel.show_result_in_library(root.rank_index)"));
    assert!(
        card.literals()
            .iter()
            .any(|literal| literal.text == "Show in Library")
    );

    let code = flat(&card.code());
    let menu = code
        .split_once("component LayoutDetail")
        .map(|(card, _)| card)
        .expect("the design card stands before the layout detail");
    assert!(menu.contains("RoughPlanModel.select_design("));
    assert!(!menu.contains("show_result_in_library"));
}

/// The row of Esc names every rung of the window's Escape ladder, in its order.
#[test]
fn the_escape_row_tells_the_order_of_the_window() {
    let code = source("ui/rough_planner_window.slint").code();
    let ladder = code
        .split_once("Key.Escape")
        .and_then(|(_, rest)| rest.split_once("if KeyboardModel.chord"))
        .map(|(ladder, _)| ladder)
        .expect("the Escape branch before the first chord");
    let rising = |text: &str, names: &[&str]| {
        let places: Vec<usize> = names
            .iter()
            .map(|name| text.find(name).unwrap_or_else(|| panic!("{name}: {text}")))
            .collect();
        assert!(places.is_sorted(), "{names:?}: {places:?}");
    };
    rising(
        ladder,
        &[
            "confirm_replace_open",
            "RoughPlanModel.confirm_replace(false)",
            "confirm_overwrite_open",
            "RoughPlanModel.confirm_overwrite(false)",
            "save_name_open",
            "RoughPlanModel.save_name_open = false",
            "RoughUi.delete_id >= 0",
            "RoughUi.delete_id = -1",
            "face_from_view_armed",
            "RoughPlanModel.face_from_view_armed = false",
            "axis_pick",
            "RoughPlanModel.axis_pick_start(0)",
            "RoughPlanModel.running",
            "RoughPlanModel.cancel()",
            "root.close_window()",
        ],
    );
    assert_eq!(ladder.matches("return accept").count(), 8);
    assert!(
        ladder
            .split_whitespace()
            .collect::<Vec<_>>()
            .ends_with(&["root.close_window();", "return", "accept;", "}"]),
        "{ladder}"
    );
    let host = source("src/gui/rough_plan/host.rs").code();
    let kept_close = host
        .split_once("window.on_close_window")
        .and_then(|(_, rest)| rest.split_once("window.window().on_close_requested"))
        .map(|(kept_close, _)| kept_close)
        .expect("the planner's close callback");
    assert!(kept_close.contains("window_front::hide_kept(&window)"));

    let row = Page::open("docs/manual/15-planning-a-rough.md")
        .table("Keyboard Shortcuts")
        .iter()
        .map(|row| row.join(" | "))
        .find(|row| row.starts_with("Esc"))
        .expect("the row of Esc");
    rising(
        &row,
        &[
            "unsaved layouts",
            "Replace Saved Plan?",
            "name row",
            "delete question",
            "**Face from View**",
            "crystal axis",
            "running plan",
            "If none applies, hide the planner window and keep its session",
        ],
    );
}
