//! A control that a run, a delete or a saved page removes may hold the keyboard. The window,
//! or the dialog, has it afterwards, so a key pressed then still acts.

use pleochroma_web::{
    AppModel, CuttingModeModel, GuideModel, InspectorModel, LibraryModel, OptimizeModel, PathsModel, ShortcutsModel,
    VariantsModel,
    harness::{Browser, Page},
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{center_points, design_text, open, type_pavilion_angle},
    paths::{go_to_paths, press_button, rich_text},
    paths_stills::open_gallery_of_a_run,
    planner_setup::{block, design, finish, import, open_planner, planner},
    still_queue::{FIRST_EDGE, add_job, jobs, open_jobs, set_yaw},
    still_queue_menu::menu,
    trials::{click_row, open_trials},
};

/// Presses Tab until the control labelled `label` has the keyboard.
fn tab_to(page: &Page, label: &str) {
    for _ in 0..400 {
        if page.focused_label().as_deref() == Some(label) {
            return;
        }
        page.press("Tab");
    }
    panic!("Tab never reaches {label:?}");
}

/// Tab, Space and Return work an inspector tab, the library button and a section heading; a
/// locked control is passed and says why.
#[test]
fn the_keyboard_opens_a_section_a_tab_and_the_library() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));

        tab_to(page, "Preform");
        page.press("Space");
        page.settle();
        assert_eq!(page.ui().global::<InspectorModel>().get_tab(), 1);

        tab_to(page, "Library");
        page.press("Return");
        page.settle();
        assert!(page.ui().global::<LibraryModel>().get_open());
    });
    Browser::new().page(|page| {
        // The page of a path is part of the gallery.
        open_gallery_of_a_run(page);
        page.wait_ms(500);
        let model = page.ui().global::<PathsModel>();
        model.invoke_open_detail(0);
        page.settle();

        tab_to(page, "FIGURES");
        assert_eq!(page.description_of("FIGURES"), "Fold this section.");
        page.press("Space");
        page.settle();
        assert!(!model.get_detail_figures_open());
        assert_eq!(page.description_of("FIGURES"), "Open this section.");
        page.press("Return");
        page.settle();
        assert!(model.get_detail_figures_open());
    });
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.enter_lesson_step("tiers-add-a-tier", "What a tier is");
        let locked = page.ui().global::<GuideModel>().get_locked_hint();

        tab_to(page, "Tier");
        page.press("Tab");
        assert_eq!(page.focused_label().as_deref(), Some("Stone"));
        assert_eq!(page.description_of("Preform"), locked.as_str());
        // The menu bar's Library shares the button's words; only the button says why.
        let reasons = page.descriptions_of("Library");
        assert!(
            reasons.iter().any(|reason| reason == locked.as_str()),
            "{reasons:?}"
        );
        for _ in 0..400 {
            page.press("Tab");
            let focused = page.focused_label().unwrap_or_default();
            assert!(
                focused != "Preform" && focused != "Library",
                "{focused}"
            );
        }
    });
}

#[test]
fn gallery_selection_reaches_offscreen_paths_without_previewing_them() {
    Browser::new().page(|page| {
        let count = open_gallery_of_a_run(page);
        assert!(count >= 2, "the result must have distinct first and last cards");
        page.resize(740, 700);
        page.settle();
        let model = page.ui().global::<PathsModel>();
        let last = i32::try_from(count - 1).expect("a path index");
        let previewed = model.get_previewed();
        assert_eq!(previewed, -1);

        tab_to(page, "Path Selection");
        assert_eq!(page.control_counts(&["Path Selection"]), [(1, 1)]);
        page.press("Home");
        page.settle();
        assert_eq!(model.get_selected(), 0);
        let home_scroll = model.get_grid_scroll();

        page.press("End");
        page.settle();
        assert_eq!(model.get_selected(), last);
        assert!(model.get_grid_scroll() < home_scroll, "the last card was offscreen");
        assert_eq!(page.focused_label().as_deref(), Some("Path Selection"));
        page.press("Right");
        page.settle();
        assert_eq!(model.get_selected(), last, "selection stops at the last card");
        page.press("Left");
        page.settle();
        assert_eq!(model.get_selected(), last - 1);
        page.press("Home");
        page.settle();
        page.press("Left");
        page.press("Return");
        page.press("Space");
        page.settle();
        assert_eq!(model.get_selected(), 0, "the base tile is outside selection");
        assert_eq!(model.get_previewed(), previewed);
        assert!(model.get_gallery_open());
    });
}

/// The keyboard goes from Cancel back to Explore Paths when the run ends.
#[test]
fn the_end_of_a_paths_run_gives_the_keyboard_to_explore() {
    Browser::new().page(|page| {
        page.open_design(&rich_text());
        page.workers().finish_solves();
        go_to_paths(page);
        page.workers().finish_solves();
        press_button(page, "Explore Paths");

        tab_to(page, "Cancel");
        page.workers().finish_solves();
        page.wait_ms(500);

        assert_eq!(page.focused_label().as_deref(), Some("Explore Paths"));
    });
}

/// Explore Paths keeps a keyboard it already has when the run ends.
#[test]
fn the_end_of_a_paths_run_leaves_explore_its_keyboard() {
    Browser::new().page(|page| {
        page.open_design(&rich_text());
        page.workers().finish_solves();
        go_to_paths(page);
        page.workers().finish_solves();

        tab_to(page, "Explore Paths");
        page.press("Return");
        page.workers().finish_solves();
        page.wait_ms(500);

        assert_eq!(page.focused_label().as_deref(), Some("Explore Paths"));
    });
}

/// A list that grows takes no control away: the button that added the row keeps the keyboard.
#[test]
fn keeping_a_trial_leaves_its_button_the_keyboard() {
    Browser::new().page(|page| {
        open_trials(page, &center_points(41.0));

        tab_to(page, "Keep as Trial");
        page.press("Return");
        page.workers().finish_solves();
        page.wait_ms(1000);

        assert_eq!(page.focused_label().as_deref(), Some("Keep as Trial"));
    });
}

/// A canceled delete question returns to no card: a list that shrinks later pulls the keyboard
/// onto none.
#[test]
fn a_canceled_variant_delete_is_forgotten() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        open(page, &center_points(41.0));
        page.show_inspector_tab(4);
        page.ui().global::<InspectorModel>().set_history_view(1);
        page.settle();
        let model = page.ui().global::<VariantsModel>();
        for name in ["First", "Second"] {
            model.invoke_begin_save(-1);
            page.settle();
            model.set_form_name(name.into());
            model.invoke_submit_form();
            page.wait_ms(500);
        }
        let first = model.get_rows().row_data(0).expect("a saved variant");
        let other = model.get_rows().row_data(1).expect("a second variant");
        let start = format!("{},", first.name);
        let card = page
            .labels()
            .into_iter()
            .find(|label| label.starts_with(&start))
            .expect("the card of the variant");
        page.click(&card);
        page.press("Delete");
        page.settle();
        page.click_control("Cancel");
        page.wait_ms(500);

        tab_to(page, "Save as Variant...");
        model.invoke_begin_delete(other.key);
        page.settle();
        model.invoke_submit_form();
        page.wait_ms(500);

        assert_eq!(model.get_rows().row_count(), 1);
        let focused = page.focused_label().unwrap_or_default();
        assert!(!focused.starts_with(&start), "{focused}");
    });
}

/// The keyboard goes from Cancel back to Optimize when the search ends.
#[test]
fn the_end_of_a_search_gives_the_keyboard_to_optimize() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.click("Optimize");
        page.ui().global::<OptimizeModel>().invoke_run();
        page.settle();

        tab_to(page, "Cancel");
        page.workers().finish_solves();
        page.wait_ms(500);

        assert_eq!(page.focused_label().as_deref(), Some("Optimize"));
    });
}

/// Plan and Cancel hand the keyboard to each other.
#[test]
fn plan_and_cancel_hand_the_keyboard_to_each_other() {
    Browser::new().page(|page| {
        import(page, "a.psdd", &design(1, 41.0, false));
        open_planner(page);
        planner(page).set_max_stones(1);
        block(page, "20");

        tab_to(page, "Plan");
        page.press("Return");
        page.wait_ms(100);
        assert_eq!(page.focused_label().as_deref(), Some("Cancel the Plan"));

        finish(page);
        page.wait_ms(500);
        assert_eq!(page.focused_label().as_deref(), Some("Plan"));
    });
}

/// Delete takes its button and its row away: the row that is left takes the keyboard.
#[test]
fn a_deleted_trial_hands_the_keyboard_to_the_next_row() {
    Browser::new().page(|page| {
        open_trials(page, &center_points(41.0));
        page.press("Ctrl+Shift+K");
        type_pavilion_angle(page, "43");
        page.press("Ctrl+Shift+K");
        page.workers().finish_solves();
        page.wait_ms(1000);
        page.workers().finish_solves();
        click_row(page, 1);
        page.workers().finish_solves();

        // The tier table has a Delete button of its own, drawn before the Trials view's.
        page.click_nth_control("Delete", 1);
        page.wait_ms(500);

        let focused = page.focused_label().expect("something has the keyboard");
        assert!(focused.starts_with("Trial 2,"), "{focused}");
    });
}

/// The Delete key on a card: the card that is left takes the keyboard.
#[test]
fn a_deleted_variant_hands_the_keyboard_to_the_next_card() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        open(page, &center_points(41.0));
        page.show_inspector_tab(4);
        page.ui().global::<InspectorModel>().set_history_view(1);
        page.settle();
        let model = page.ui().global::<VariantsModel>();
        for name in ["First", "Second"] {
            model.invoke_begin_save(-1);
            page.settle();
            model.set_form_name(name.into());
            model.invoke_submit_form();
            page.wait_ms(500);
        }
        let first = model.get_rows().row_data(0).expect("a saved variant").name;
        let next = model.get_rows().row_data(1).expect("a second variant").name;
        let start = format!("{first},");
        let card = page
            .labels()
            .into_iter()
            .find(|label| label.starts_with(&start))
            .expect("the card of the variant");
        page.click(&card);
        page.press("Delete");
        page.settle();
        model.invoke_submit_form();
        page.wait_ms(500);

        let focused = page.focused_label().expect("something has the keyboard");
        assert!(focused.starts_with(&format!("{next},")), "{focused}");
    });
}

/// Presses "?", which the window's own key handler answers with the shortcut list.
fn the_window_answers_a_key(page: &Page) -> bool {
    page.press("?");
    page.ui().global::<ShortcutsModel>().get_open()
}

/// Space changes the view, and Return on the row "Start" goes back to the opened design.
#[test]
fn the_keyboard_solves_changes_the_view_and_goes_back_a_step() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        let opened = design_text(page);
        type_pavilion_angle(page, "42");
        page.workers().finish_solves();
        assert_ne!(design_text(page), opened, "the angle was changed");
        page.show_inspector_tab(4);

        tab_to(page, "Solid");
        page.press("Space");
        page.settle();
        assert_eq!(page.ui().global::<AppModel>().get_view_tab(), 1);

        tab_to(page, "Start");
        page.press("Return");
        page.wait_ms(300);
        page.workers().finish_solves();
        assert_eq!(design_text(page), opened);
    });
}

/// The cross of a message and the cross of the guide go when they are pressed.
#[test]
fn a_message_closed_by_key_leaves_the_window_its_keys() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        let app = page.ui().global::<AppModel>();
        app.set_message("Saved.".into());
        app.set_toast_visible(true);
        page.settle();

        tab_to(page, "Dismiss the message");
        page.press("Return");
        page.settle();
        assert!(!page.ui().global::<AppModel>().get_toast_visible());
        assert!(the_window_answers_a_key(page));
    });
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.enter_lesson_step("tiers-add-a-tier", "What a tier is");
        // A lesson is entered folded to its pill; the cross is on the open panel.
        page.ui().global::<GuideModel>().set_collapsed(false);
        page.settle();

        tab_to(page, "Close the Guide");
        page.press("Return");
        page.settle();
        assert!(!page.ui().global::<GuideModel>().get_open());
        assert!(the_window_answers_a_key(page));
    });
}

/// Tab walks the buttons and index chips of Cutting Mode and stays on the screen. A ticked chip
/// keeps the keyboard, and a step with another number of chips gives it to the screen.
#[test]
fn the_controls_of_cutting_mode_are_reached_with_tab() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.press("Alt+C");
        page.workers().finish_solves();
        page.settle();
        let model = page.ui().global::<CuttingModeModel>();
        assert!(model.get_open(), "{}", model.get_error());
        let first = model.get_chips().row_data(0).expect("the step has indices");
        let chip = format!("Index {}", first.text);

        tab_to(page, &chip);
        page.press("Return");
        page.settle();
        assert!(model.get_chips().row_data(0).is_some_and(|row| row.ticked));
        assert_eq!(page.focused_label().as_deref(), Some(chip.as_str()));

        // Around the screen: nothing of the editor underneath is reached, in either direction.
        let mut seen = Vec::new();
        for key in ["Tab", "Shift+Tab"] {
            for _ in 0..60 {
                page.press(key);
                page.settle();
                seen.extend(page.focused_label());
            }
        }
        for inside in ["Close", "Next", "Mark Step Done"] {
            assert!(seen.iter().any(|label| label == inside), "{inside}: {seen:?}");
        }
        for outside in ["Solid", "Solve", "Library"] {
            assert!(!seen.iter().any(|label| label == outside), "{outside}");
        }

        // Through every step with a chip held: the keys work at each one.
        for step in 1..model.get_step_count() {
            if let Some(row) = model.get_chips().row_data(0) {
                tab_to(page, &format!("Index {}", row.text));
            }
            page.press("Right");
            page.settle();
            assert_eq!(model.get_step_index(), step);
        }
        page.press("Escape");
        page.settle();
        assert!(!model.get_open());
    });
}

/// The size tile takes the keyboard when clicked, and the run removes it with the form.
#[test]
fn a_paths_run_leaves_the_window_its_keys() {
    Browser::new().page(|page| {
        page.open_design(&rich_text());
        page.workers().finish_solves();
        go_to_paths(page);
        page.workers().finish_solves();

        press_button(page, "Explore Paths");
        assert!(page.ui().global::<PathsModel>().get_running());
        assert!(the_window_answers_a_key(page));
    });
}

/// The card of a saved variant takes the keyboard when clicked, and the delete removes it.
#[test]
fn a_deleted_variant_leaves_the_window_its_keys() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        open(page, &center_points(41.0));
        page.show_inspector_tab(4);
        page.ui().global::<InspectorModel>().set_history_view(1);
        page.settle();
        let model = page.ui().global::<VariantsModel>();
        model.invoke_begin_save(-1);
        page.settle();
        model.invoke_submit_form();
        page.wait_ms(500);

        let name = model.get_rows().row_data(0).expect("a saved variant").name;
        let start = format!("{name},");
        let card = page
            .labels()
            .into_iter()
            .find(|label| label.starts_with(&start))
            .expect("the card of the variant");
        page.click(&card);
        page.click_control(&format!("More for {name}"));
        page.click(&format!("Delete {name}"));
        page.settle();
        // By callback: the form's button shares its word with the tier toolbar, and a button
        // press moves no keyboard.
        model.invoke_submit_form();
        page.wait_ms(500);

        assert_eq!(model.get_rows().row_count(), 0);
        assert!(the_window_answers_a_key(page));
    });
}

/// The file name field of a still's edit page holds the keyboard, and Save removes the page.
#[test]
fn a_saved_still_edit_page_leaves_the_dialog_its_escape() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        set_yaw(page, 0.2);
        add_job(page, FIRST_EDGE);
        open_jobs(page);
        menu(page, 1, "Edit job 1");
        page.scroll_into_view("Job File Name");
        page.click_control("Job File Name");
        assert_eq!(page.focused_label().as_deref(), Some("Job File Name"));

        page.scroll_into_view("Save job 1");
        page.click_control("Save job 1");
        page.wait_ms(500);
        assert_eq!(jobs(page).get_menu_mode(), 0);

        page.press("Escape");
        assert!(!jobs(page).get_open(), "Escape closes the dialog");
    });
}
