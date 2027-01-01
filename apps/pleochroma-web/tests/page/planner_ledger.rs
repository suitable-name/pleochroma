//! What the Rough Planner does in the browser that no finding's test reaches: the links into
//! the library, the run's progress, the shortcuts, the rough's tools, the view, the result
//! card, the saved plans and Open in Editor.
//!
//! By callback: opening the planner and importing designs (see `planner_setup`), the plan
//! form's stone limit, the rough's Crystal Axis and the inclusion kind (setup only), and,
//! where no control of the page under test reaches it: the library menu's exclusion item,
//! the library selection, the re-fit of one of two stones and an open during a plan.

use pleochroma_web::{
    ConfirmModel, LibraryModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    protocol::{FromWorker, ToWorker},
    solve::{SolveRequest, rough::RoughJob},
};
use slint::{ComponentHandle, Model};

use crate::{
    planner_hand_off::{OPEN, opened, planned, planned_with_axis, refused, width},
    planner_setup::{
        block, design, entry, finish, import, open_planner, planner, posted_plans, press_control,
        press_plan, save_as, type_into,
    },
};

/// The link that unfolds the stone rows of the shown result.
const STONES: &str = "Stones and the Crystal Axis";

/// The name of the first design of the first layout.
fn first_design(page: &Page) -> String {
    planner(page)
        .get_results()
        .row_data(0)
        .and_then(|row| row.groups.row_data(0))
        .expect("a layout with a design")
        .name
        .to_string()
}

/// Opens the step card titled `title`, whatever its number is.
pub fn open_step(page: &Page, title: &str) {
    let header = page
        .labels()
        .into_iter()
        .find(|label| label.starts_with("Step ") && label.ends_with(title))
        .expect("the header of the step");
    press_control(page, &header);
    page.settle();
}

/// Types `text` over what the field `label` holds, without Return.
fn retype(page: &Page, label: &str, text: &str) {
    press_control(page, label);
    page.press("Ctrl+A");
    page.type_text(text);
    page.settle();
}

/// A 20 mm block with one corner cut, the Shape Cuts step open.
fn one_corner(page: &Page) {
    open_planner(page);
    block(page, "20");
    open_step(page, "Shape Cuts");
    press_control(page, "+Corner");
    finish(page);
}

#[test]
fn a_bad_cut_size_stops_the_next_cut_and_stays() {
    Browser::new().page(|page| {
        one_corner(page);
        let count = |page: &Page| planner(page).get_cuts().row_count();
        retype(page, "Setback A (mm)", "abc");
        press_control(page, "+Corner");
        page.settle();
        assert_eq!(count(page), 1);
        assert_eq!(page.value_of("Setback A (mm)"), "abc");
        assert!(
            page.toasts()
                .iter()
                .any(|toast| toast.message == "Cut 1: Setback A must be a number in mm.")
        );

        retype(page, "Setback A (mm)", "2");
        press_control(page, "+Corner");
        finish(page);
        assert_eq!(count(page), 2);
        let first = |page: &Page| planner(page).get_cuts().row_data(0).expect("the first cut");
        assert_eq!(first(page).a, "2");
        press_control(page, "Undo");
        finish(page);
        assert_eq!(count(page), 1);
        assert_eq!(first(page).a, "2");

        retype(page, "Setback A (mm)", "abc");
        let title = first(page).title;
        press_control(page, &format!("Delete Cut 1: {title}"));
        finish(page);
        assert_eq!(count(page), 0);
    });
}

#[test]
fn a_bad_cut_text_goes_back_in_the_same_pass() {
    Browser::new().page(|page| {
        one_corner(page);
        let kept = page.value_of("Setback A (mm)");
        retype(page, "Setback A (mm)", "abc");
        page.press("Return");
        page.settle();
        assert_eq!(page.value_of("Setback A (mm)"), kept);
        let row = planner(page).get_cuts().row_data(0).expect("the cut");
        assert_eq!(row.error, "");

        retype(page, "Setback A (mm)", "3");
        page.wait_ms(100);
        assert_eq!(page.value_of("Setback A (mm)"), "3");
    });
}

/// The pixels and the width of the 3D view's picture.
pub fn picture(page: &Page) -> (Vec<u8>, u32) {
    let image = planner(page).get_view_image();
    let pixels = image.to_rgba8().expect("the view is drawn");
    (pixels.as_bytes().to_vec(), image.size().width)
}

/// The middle of the 3D view.
fn view_centre(page: &Page) -> (f32, f32) {
    let (x, y, width, height) = page.rect_of_id("FitView::view_area");
    (x + width / 2.0, y + height / 2.0)
}

fn rough_x(page: &Page) -> f64 {
    planner(page).get_rough_x().parse().expect("a number")
}

/// The library screen's menu item leaves the selected design out and takes it back. Fails
/// when the item is not wired or the mark is not stored.
#[test]
fn the_library_menu_toggle_marks_a_design_and_takes_it_back() {
    Browser::new().page(|page| {
        import(page, "a.psdd", &design(1, 41.0, false));
        let id = i32::try_from(entry(page, "a.psdd").item.id).expect("a small id");
        planner(page).invoke_select_design(id);
        finish(page);

        let library = page.ui().global::<LibraryModel>();
        library.invoke_toggle_planner_excluded();
        finish(page);
        assert!(entry(page, "a.psdd").planner_excluded, "left out");

        library.invoke_toggle_planner_excluded();
        finish(page);
        assert!(!entry(page, "a.psdd").planner_excluded, "taken back");
    });
}

/// Show in Library: All Layouts lists the designs of the layouts alone, under a banner whose Clear
/// lists every design again. Fails when the ids do not narrow the list, the banner is missing
/// or Clear keeps the filter.
#[test]
fn show_all_in_library_lists_only_the_layouts_designs_until_cleared() {
    Browser::new().page(|page| {
        planned(page);
        import(page, "b.psdd", &design(2, 43.0, false));
        press_control(page, "Show in Library: All Layouts");
        finish(page);
        let library = page.ui().global::<LibraryModel>();
        assert_eq!(
            library.get_rows().row_count(),
            1,
            "the planned design alone"
        );
        assert_ne!(library.get_id_filter_label(), "");

        press_control(page, "Clear the Filter");
        finish(page);
        assert_eq!(library.get_rows().row_count(), 2);
        assert_eq!(library.get_id_filter_label(), "");
    });
}

/// Show in Library of one layout lists the designs of that layout alone. Fails when the link
/// is missing or does not narrow the list under the layout's banner.
#[test]
fn show_in_library_of_a_layout_lists_only_its_designs() {
    Browser::new().page(|page| {
        planned(page);
        import(page, "b.psdd", &design(2, 43.0, false));
        press_control(page, "Show in Library: Layout 1");
        finish(page);
        let library = page.ui().global::<LibraryModel>();
        assert_eq!(
            library.get_rows().row_count(),
            1,
            "the planned design alone"
        );
        assert_eq!(
            library.get_id_filter_label(),
            pleochroma_editor::rough_planner::library_link::label_for_result(None, 1, 1)
        );
    });
}

#[test]
fn the_design_link_is_spoken_as_it_is_drawn() {
    use pleochroma_web::{RoughPlanResult, RoughPlanStoneGroup};
    use slint::{ModelRc, VecModel};
    use uiprobe::prelude::WindowView;

    for (wanted, label) in [
        ("Oval", "3 × Oval, Show in Library"),
        ("Round", "1 × Round, Show in Library"),
    ] {
        Browser::new().page(|page| {
            let mut groups = Vec::new();
            for (file, title, count, number, angle) in [
                ("oval.psdd", "Oval", 3, 1, 41.0),
                ("round.psdd", "Round", 1, 2, 43.0),
            ] {
                let text = design(number, angle, false).replace(&format!("Planner test {number}"), title);
                import(page, file, &text);
                let stored = entry(page, file).item;
                assert_eq!(stored.title, title);
                groups.push(RoughPlanStoneGroup {
                    name: title.into(),
                    entry_id: i32::try_from(stored.id).expect("a small library id"),
                    count,
                    linkable: true,
                    ..RoughPlanStoneGroup::default()
                });
            }
            open_planner(page);
            let model = planner(page);
            model.set_results(ModelRc::new(VecModel::from(vec![RoughPlanResult {
                rank: 1,
                stone_count: 4,
                groups: ModelRc::new(VecModel::from(groups)),
                ..RoughPlanResult::default()
            }])));
            model.set_selected_result(0);
            model.set_links_enabled(true);
            page.settle();
            assert_eq!(page.control_enabled("3 × Oval, Show in Library"), Some(true));
            assert_eq!(page.control_enabled("1 × Round, Show in Library"), Some(true));

            page.scroll_into_view(label);
            let links = WindowView::of("AppWindow", page.ui()).by_label(label);
            let [link] = links.as_slice() else {
                panic!("expected one control named {label}");
            };
            link.invoke_accessible_default_action();
            finish(page);
            let library = page.ui().global::<LibraryModel>();
            assert!(library.get_open(), "{:?}", page.toasts());
            let titles: Vec<_> = library.get_rows().iter()
                .filter(|row| row.selected)
                .map(|row| row.title)
                .collect();
            assert_eq!(titles, [wanted]);
        });
    }
}

/// The screen shows what the planner Worker reports while a plan runs. Fails when the
/// progress is not passed to the model, or the bar and the Cancel button are missing.
#[test]
fn a_run_shows_the_workers_progress_on_the_screen() {
    Browser::new().page(|page| {
        import(page, "a.psdd", &design(1, 41.0, false));
        open_planner(page);
        block(page, "20");
        press_plan(page);
        assert_eq!(posted_plans(page).len(), 1, "one plan job is posted");
        let workers = page.workers();
        let (worker, job_id) = workers
            .alive()
            .into_iter()
            .find_map(|worker| {
                workers
                    .inbox(worker.id)
                    .into_iter()
                    .find_map(|message| match message {
                        ToWorker::Solve {
                            job_id,
                            request: SolveRequest::RoughPlanner(RoughJob::Plan(_)),
                            ..
                        } => Some((worker.id, job_id)),
                        _ => None,
                    })
            })
            .expect("the plan waits in a Worker");

        workers.answer(
            worker,
            FromWorker::Progress {
                job_id,
                message: "Measuring designs: 1 of 4".to_owned(),
                fraction: Some(0.25),
            },
        );

        assert_eq!(planner(page).get_stage(), "Measuring designs: 1 of 4");
        assert_eq!(page.value_of("Planning Progress"), "25 percent");
        assert!(page.has("Cancel the Plan"));
    });
}

/// Ctrl+Enter plans, Ctrl+S asks for a name and Ctrl+O shows the saved plans. Fails when the
/// screen's key handling loses one of them.
#[test]
fn the_planner_shortcuts_plan_save_and_show_the_saved_plans() {
    Browser::new().page(|page| {
        import(page, "a.psdd", &design(1, 41.0, false));
        open_planner(page);
        block(page, "20");

        page.press("Ctrl+Return");
        finish(page);
        assert!(
            planner(page).get_results().row_count() > 0,
            "Ctrl+Enter plans"
        );

        page.press("Ctrl+S");
        page.settle();
        assert!(page.has("Plan Name"), "Ctrl+S asks for the name");
        page.press("Escape");
        page.settle();

        page.press("Ctrl+O");
        page.settle();
        assert_eq!(
            planner(page).get_results_tab(),
            1,
            "Ctrl+O shows the saved plans"
        );
    });
}

/// Fit to Weight scales the rough to the typed weight as one undo step: eight times the
/// carat is twice every length. Fails when the button scales nothing, by another power, or in
/// more than one step.
#[test]
fn fit_to_weight_scales_the_rough_in_one_step() {
    Browser::new().page(|page| {
        open_planner(page);
        block(page, "20");
        let carat: f64 = planner(page)
            .get_weighed_ct()
            .parse()
            .expect("the model's carat");
        type_into(page, "Carat (ct)", &format!("{:.2}", carat * 8.0));
        finish(page);
        press_control(page, "Fit to Weight");
        finish(page);
        assert!((rough_x(page) - 40.0).abs() < 0.1, "{}", rough_x(page));

        press_control(page, "Undo");
        finish(page);
        assert!((rough_x(page) - 20.0).abs() < 1e-9, "{}", rough_x(page));
    });
}

/// The Shape Cuts step adds a corner cut and Undo takes it away. Fails when the button adds
/// nothing or the cut is no undo step.
#[test]
fn a_shape_cut_is_added_and_undone() {
    Browser::new().page(|page| {
        open_planner(page);
        block(page, "20");
        open_step(page, "Shape Cuts");
        press_control(page, "+Corner");
        finish(page);
        assert_eq!(planner(page).get_cuts().row_count(), 1);

        press_control(page, "Undo");
        finish(page);
        assert_eq!(planner(page).get_cuts().row_count(), 0);
    });
}

/// A typed sphere is added as an inclusion on the planner Worker and removed again. Fails
/// when the form sends nothing, or Remove leaves the row.
#[test]
fn a_typed_inclusion_is_added_and_removed() {
    Browser::new().page(|page| {
        open_planner(page);
        block(page, "20");
        press_control(page, "Add an Inclusion");
        planner(page).set_inclusion_kind_index(1);
        page.settle();
        type_into(page, "Diameter (mm)", "3");
        press_control(page, "Add Inclusion");
        finish(page);
        assert_eq!(
            planner(page).get_inclusion_rows().row_count(),
            1,
            "{}",
            planner(page).get_error_text()
        );

        press_control(page, "Remove");
        finish(page);
        assert_eq!(planner(page).get_inclusion_rows().row_count(), 0);
    });
}

/// A drag and the Front button each draw another picture, and a click on the block after
/// Face from View adds a cut. Fails when the pointer or the button does not move the camera,
/// or the pick adds nothing.
#[test]
fn the_view_turns_by_drag_and_buttons_and_picks_a_face_cut() {
    Browser::new().page(|page| {
        open_planner(page);
        block(page, "20");
        let (before, _) = picture(page);

        let centre = view_centre(page);
        page.drag(centre, (centre.0 + 90.0, centre.1 + 40.0));
        page.wait_ms(500);
        let (dragged, _) = picture(page);
        assert_ne!(before, dragged, "the drag orbits");

        press_control(page, "Front");
        page.wait_ms(500);
        let (front, _) = picture(page);
        assert_ne!(dragged, front, "Front is another view");

        page.press("-");
        page.wait_ms(500);
        let (zoomed, _) = picture(page);
        assert_ne!(front, zoomed, "Minus zooms");

        open_step(page, "Shape Cuts");
        press_control(page, "Face from View");
        let centre = view_centre(page);
        page.pointer_move(centre.0, centre.1);
        page.pointer_down(centre.0, centre.1);
        page.pointer_up(centre.0, centre.1);
        page.wait_ms(1_000);
        finish(page);
        assert_eq!(
            planner(page).get_cuts().row_count(),
            1,
            "the picked face is cut"
        );
    });
}

/// While a drag is held the picture is drawn at half size, and at full size after it. Fails
/// when a drag draws full frames, or the view stays small.
#[test]
fn a_held_drag_draws_at_half_size() {
    Browser::new().page(|page| {
        open_planner(page);
        block(page, "20");
        page.wait_ms(500);
        let (_, full) = picture(page);

        let centre = view_centre(page);
        page.pointer_move(centre.0, centre.1);
        page.pointer_down(centre.0, centre.1);
        page.pointer_move(centre.0 + 60.0, centre.1 + 20.0);
        page.wait_ms(50);
        let (_, held) = picture(page);
        assert!(held.abs_diff(full / 2) <= 1, "{held} is half of {full}");

        page.pointer_up(centre.0 + 60.0, centre.1 + 20.0);
        page.wait_ms(500);
        let (_, released) = picture(page);
        assert_eq!(released, full);
    });
}

/// The result card's menu leaves its design out of future plans, stored in the library. Fails
/// when the menu item does nothing or the planner's count does not follow.
#[test]
fn a_design_is_left_out_from_its_result_card() {
    Browser::new().page(|page| {
        planned(page);
        let name = first_design(page);
        press_control(page, &format!("Menu of {name}"));
        page.click(&format!("Exclude from Planner: {name}"));
        finish(page);

        assert_eq!(planner(page).get_excluded_count(), 1);
        assert!(entry(page, "a.psdd").planner_excluded);
    });
}

/// Cut Plan unfolds the cutting steps of the layout and All figures the table. Fails when a
/// button unfolds nothing or the steps are empty.
#[test]
fn the_cut_plan_and_the_figures_unfold() {
    Browser::new().page(|page| {
        planned(page);
        press_control(page, "Cut Plan");
        page.settle();
        assert_eq!(planner(page).get_expanded_index(), 0);
        let row = planner(page).get_results().row_data(0).expect("a layout");
        assert_ne!(row.cut_plan, "");

        press_control(page, "All figures");
        page.settle();
        assert!(page.has("Hide figures"));
    });
}

/// A saved plan takes a new name from its card and is deleted after the card's question.
/// Fails when the rename is not stored or Yes, Delete keeps the plan.
#[test]
fn a_saved_plan_is_renamed_and_deleted() {
    Browser::new().page(|page| {
        // Wide and tall enough to hold the whole Saved Plans tab.
        page.resize(1600, 2000);
        planned(page);
        let _ = save_as(page, "Kept");
        page.click_control("Saved Plans");
        press_control(page, "Menu of Kept");
        page.click("Rename");
        type_into(page, "New Name of Kept", "Renamed");
        finish(page);
        let names: Vec<String> = planner(page)
            .get_saved_plans()
            .iter()
            .map(|row| row.name.to_string())
            .collect();
        assert_eq!(names, ["Renamed"]);

        press_control(page, "Menu of Renamed");
        page.click("Delete");
        press_control(page, "Yes, Delete");
        finish(page);
        assert_eq!(planner(page).get_saved_plans().row_count(), 0);
        assert_eq!(page.storage().records("rough_plans").len(), 0);
    });
}

/// Cancelling a rename takes the focused field away. Fails when the planner's shortcuts are
/// dead afterwards.
#[test]
fn the_shortcuts_work_after_a_rename_is_cancelled() {
    Browser::new().page(|page| {
        page.resize(1600, 2000);
        planned(page);
        let _ = save_as(page, "Kept");
        page.click_control("Saved Plans");
        press_control(page, "Menu of Kept");
        page.click("Rename");
        page.click_control("New Name of Kept");
        page.click_control("Cancel");
        planner(page).set_results_tab(0);
        page.settle();

        page.press("Ctrl+O");

        assert_eq!(
            planner(page).get_results_tab(),
            1,
            "Ctrl+O shows the saved plans"
        );
    });
}

/// Escape closes a planner menu. Fails when the menu stays over the screen, where it takes
/// the next click, or the planner's shortcuts are dead once it is gone.
#[test]
fn escape_closes_a_planner_menu_and_leaves_the_shortcuts_alive() {
    Browser::new().page(|page| {
        planned(page);
        let name = first_design(page);
        press_control(page, &format!("Menu of {name}"));
        let entry = format!("Exclude from Planner: {name}");
        assert!(page.has(&entry));

        page.press("Escape");
        page.settle();
        assert!(!page.has(&entry), "the menu stays open");

        page.press("Ctrl+O");
        page.settle();
        assert_eq!(
            planner(page).get_results_tab(),
            1,
            "Ctrl+O shows the saved plans"
        );
    });
}

/// An entry of a planner menu and a click beside it give the keyboard back. Fails when the
/// planner's shortcuts are dead after either.
#[test]
fn a_planner_menu_that_was_used_leaves_the_shortcuts_alive() {
    Browser::new().page(|page| {
        planned(page);
        let name = first_design(page);
        let menu = format!("Menu of {name}");
        for by_entry in [true, false] {
            planner(page).set_results_tab(0);
            page.settle();
            press_control(page, &menu);
            if by_entry {
                page.click(&format!("Exclude from Planner: {name}"));
            } else {
                page.click_at((2.0, 2.0));
            }
            page.settle();
            assert!(!page.has("Orientation Rule..."), "the menu stays open");

            page.press("Ctrl+O");
            page.settle();
            assert_eq!(planner(page).get_results_tab(), 1, "by an entry: {by_entry}");
        }
    });
}

/// While a plan runs the first entry of a saved plan's menu is disabled. Fails when Escape
/// then stops the plan and leaves the menu open.
#[test]
fn escape_closes_a_menu_over_a_running_plan_and_the_plan_goes_on() {
    Browser::new().page(|page| {
        page.resize(1600, 2000);
        planned(page);
        let _ = save_as(page, "Kept");
        press_plan(page);
        page.click_control("Saved Plans");
        press_control(page, "Menu of Kept");
        assert_eq!(
            page.control_enabled("Rename"),
            Some(true),
            "the menu is open"
        );
        assert!(planner(page).get_running());

        page.press("Escape");
        page.settle();

        assert!(!page.has("Rename"), "the menu stays open");
        assert!(planner(page).get_running(), "the plan was stopped");
    });
}

/// Import refuses a file that is no rough plan, says so and stores nothing. Fails when the
/// file is stored unchecked or refused in silence.
#[test]
fn a_file_that_is_no_plan_is_refused() {
    Browser::new().page(|page| {
        open_planner(page);
        page.click_control("Saved Plans");
        page.pick_file("bad.psrd", b"not a plan".to_vec());
        press_control(page, "Import...");
        finish(page);

        let error = planner(page).get_error_text();
        assert!(error.contains("is not a usable rough plan"), "{error}");
        assert_eq!(page.storage().records("rough_plans").len(), 0);
    });
}

/// The design's orientation rule, set from the card's menu, is one undo step. Fails when the
/// menu opens no editor, the choice is not stored or Undo keeps it.
#[test]
fn a_design_rule_is_set_and_undone() {
    Browser::new().page(|page| {
        planned_with_axis(page);
        let name = first_design(page);
        press_control(page, &format!("Menu of {name}"));
        page.click("Orientation Rule...");
        page.settle();
        press_control(page, "Ignore the Axis");
        page.settle();
        assert_eq!(planner(page).get_design_rule_choice(), 1);

        press_control(page, "Undo");
        page.settle();
        assert_eq!(planner(page).get_design_rule_choice(), 0);
    });
}

/// A stone of a sawn layout offers Re-Fit, which asks the planner Worker to fit its piece
/// again. Fails when the row offers none or the action posts no job.
#[test]
fn a_re_fit_is_offered_and_asked_of_the_worker() {
    Browser::new().page(|page| {
        import(page, "a.psdd", &design(1, 41.0, false));
        open_planner(page);
        planner(page).set_max_stones(2);
        block(page, "40");
        // Stone rows exist for a rough with a known Crystal Axis only.
        planner(page).invoke_axis_make_set();
        finish(page);
        press_plan(page);
        finish(page);
        press_control(page, STONES);
        assert!(page.has("Re-Fit"));

        planner(page).invoke_stone_action(0, 2, "".into());
        page.settle();
        let workers = page.workers();
        let _ = workers.boot();
        let asked = workers.alive().into_iter().any(|worker| {
            workers.inbox(worker.id).iter().any(|message| {
                matches!(
                    message,
                    ToWorker::Solve {
                        request: SolveRequest::RoughPlanner(RoughJob::Refit { .. }),
                        ..
                    }
                )
            })
        });
        assert!(asked, "the re-fit job is posted");
    });
}

/// Opening a stone shows the editor, and the planner keeps its layouts for the next visit.
/// Fails when the planner stays over the editor or comes back empty.
#[test]
fn opening_a_stone_hides_the_planner_which_keeps_its_layouts() {
    Browser::new().page(|page| {
        planned(page);
        press_control(page, OPEN);
        finish(page);
        assert_eq!(opened(page), 1, "{:?}", page.toasts());
        assert!(!planner(page).get_open());

        open_planner(page);
        assert!(planner(page).get_results().row_count() > 0);
    });
}

/// With unsaved changes in the editor, Open in Editor asks first, and a declined question
/// opens nothing. Fails when the design is replaced without the question.
#[test]
fn a_declined_unsaved_question_opens_nothing() {
    Browser::new().page(|page| {
        planned(page);
        press_control(page, OPEN);
        finish(page);
        let before = width(page);
        open_planner(page);

        press_control(page, OPEN);
        finish(page);
        assert!(
            page.ui().global::<ConfirmModel>().get_open(),
            "it asks first"
        );
        page.press("Escape");
        finish(page);

        assert_eq!(opened(page), 1, "{:?}", page.toasts());
        assert!(planner(page).get_open());
        assert_eq!(width(page), before);
    });
}

/// While a plan runs nothing is opened, without a message. Fails when an open starts during
/// the run, which then opens or refuses it.
#[test]
fn a_running_plan_opens_nothing() {
    Browser::new().page(|page| {
        planned(page);
        press_plan(page);
        assert!(planner(page).get_running());
        planner(page).invoke_open_in_editor(0, 0);
        page.settle();

        assert!(!refused(page), "{:?}", page.toasts());
        finish(page);
        assert_eq!(opened(page), 0);
        assert_eq!(width(page), None);
    });
}
