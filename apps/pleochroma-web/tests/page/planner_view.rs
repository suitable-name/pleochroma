//! What counts as picking a result or a design, for the screen and for the lessons.
//!
//! The lesson keeps each event once for its current step, so a step is entered anew before
//! every action whose report is asked about.
//!
//! By callback: opening the planner and importing designs (see `planner_setup`), the plan
//! form's stone limit (setup), and the selections of rows that do not exist: no control can
//! send them, and what the callbacks do with them is the finding.

use pleochroma_editor::guide::viewing_events::{ROUGH_DESIGN_SELECTED, ROUGH_RESULT_SELECTED};
use pleochroma_web::harness::{Browser, Page};
use slint::Model;

use crate::{
    planner_ledger::open_step,
    planner_saved::{foreign, import_plan, payload},
    planner_setup::{
        block, design, entry, finish, import, open_planner, planner, press_control, press_plan,
        save_as,
    },
};

/// The hint over the handle of the crystal axis.
const HANDLE_HINT: &str = "Drag to turn the crystal axis";

/// The hint over a face while Face from View is armed.
const FACE_HINT: &str = "Click to cut this face flat";

/// How the hint of a waiting face pick starts.
const PICK_PREFIX: &str = "Click a face of the rough";

/// Opens a 20 mm sapphire block whose crystal axis is tilted 30 degrees from Y toward X.
fn sapphire_block(page: &Page) {
    open_planner(page);
    let model = planner(page);
    let sapphire = model
        .get_materials()
        .iter()
        .position(|material| material == "Sapphire")
        .expect("the planner offers Sapphire");
    model.set_material_index(i32::try_from(sapphire).expect("a short list"));
    model.invoke_base_field_committed();
    finish(page);
    block(page, "20");
    model.invoke_axis_make_set();
    model.invoke_axis_edit(0, "30".into());
    model.invoke_axis_edit(1, "0".into());
    finish(page);
    page.wait_ms(500);
}

/// The probe positions of one direction: every 12 px from `first`, short of `end`.
fn probes(first: f32, end: f32) -> impl Iterator<Item = f32> {
    std::iter::successors(Some(first), |at| Some(at + 12.0)).take_while(move |&at| at < end)
}

/// Moves the pointer over the view until the hint starts with `wanted`.
fn point_with_hint(page: &Page, wanted: &str) -> (f32, f32) {
    let (x, y, width, height) = page.rect_of_id("FitView::view_area");
    for py in probes(y + 6.0, y + height) {
        for px in probes(x + 6.0, x + width) {
            page.pointer_move(px, py);
            if planner(page).get_view_hint().starts_with(wanted) {
                return (px, py);
            }
        }
    }
    panic!("no point of the view hints {wanted:?}: {:?}", page.toasts());
}

/// Chooses Align to Face from the Find the Axis menu.
fn align_to_face(page: &Page) {
    press_control(page, "Find the Axis");
    page.click("Align to Face");
    page.settle();
    assert_eq!(planner(page).get_axis_pick(), 1, "waits for a face");
}

/// Fails when a handle of the view keeps the last spot's tooltip, or Escape or a finished pick
/// keep its hint until the pointer moves.
#[test]
fn a_handle_and_escape_clear_the_last_spot() {
    Browser::new().page(|page| {
        sapphire_block(page);
        let hint = || planner(page).get_view_hint().to_string();
        let edge = point_with_hint(page, "Click to cut edge ");
        let tip = point_with_hint(page, HANDLE_HINT);

        page.pointer_move(edge.0, edge.1);
        assert!(planner(page).get_hover_tip_visible());
        let title = planner(page).get_hover_tip_title();
        assert!(title.starts_with("Click to cut the edge "), "{title}");
        page.pointer_move(tip.0, tip.1);
        assert!(!planner(page).get_hover_tip_visible());
        assert_eq!(hint(), HANDLE_HINT);

        // A drag of the handle leaves everything as it is. The lookup is asked by callback: the
        // pointer of a held button drags instead.
        page.pointer_down(tip.0, tip.1);
        planner(page).set_view_hint("kept".into());
        planner(page).invoke_view_hover(edge.0, edge.1);
        assert_eq!(hint(), "kept");
        assert!(!planner(page).get_hover_tip_visible());
        page.pointer_up(tip.0, tip.1);
        finish(page);

        let (x, y, width, height) = page.rect_of_id("FitView::view_area");
        let centre = (x + width / 2.0, y + height / 2.0);
        open_step(page, "Shape Cuts");
        press_control(page, "Face from View");
        page.settle();
        page.pointer_move(centre.0, centre.1);
        assert_eq!(hint(), FACE_HINT);
        page.press("Escape");
        page.settle();
        assert!(!planner(page).get_face_from_view_armed());
        assert_ne!(hint(), FACE_HINT);

        open_step(page, "Crystal Axis");
        align_to_face(page);
        page.pointer_move(centre.0, centre.1);
        assert!(hint().starts_with(PICK_PREFIX), "{}", hint());
        page.press("Escape");
        page.settle();
        assert_eq!(planner(page).get_axis_pick(), 0);
        assert!(!hint().starts_with(PICK_PREFIX), "{}", hint());

        align_to_face(page);
        page.wait_ms(1_000);
        page.click_at(centre);
        page.wait_ms(1_000);
        finish(page);
        assert_eq!(planner(page).get_axis_pick(), 0, "the face was taken");
        assert!(!hint().starts_with(PICK_PREFIX), "{}", hint());

        align_to_face(page);
        page.pointer_move(2.0, 2.0);
        assert!(hint().starts_with(PICK_PREFIX), "{}", hint());
        page.press("Escape");
        page.settle();
        assert_eq!(hint(), "");

        // Cancelling when no pick waits changes no click, so nothing is looked up again.
        planner(page).set_view_hint("kept".into());
        planner(page).invoke_axis_pick_start(0);
        page.settle();
        assert_eq!(hint(), "kept");
    });
}

/// Fails when a pointer that stands still keeps the hint of the running plan after the plan was
/// cancelled or has ended.
#[test]
fn the_hint_at_a_still_pointer_follows_the_end_of_a_plan() {
    const LOCKED: &str = "Editing is locked while planning";
    Browser::new().page(|page| {
        import(page, "a.psdd", &design(1, 41.0, false));
        open_planner(page);
        planner(page).set_max_stones(1);
        block(page, "20");
        let _ = point_with_hint(page, "Click to cut edge ");
        let hint = || planner(page).get_view_hint().to_string();

        // By callback: a click on Plan would move the pointer.
        planner(page).invoke_plan();
        page.settle();
        assert_eq!(hint(), LOCKED);
        planner(page).invoke_cancel();
        finish(page);
        assert!(!planner(page).get_running());
        assert!(hint().starts_with("Click to cut edge "), "{}", hint());

        planner(page).invoke_plan();
        page.settle();
        assert_eq!(hint(), LOCKED);
        finish(page);
        assert!(!planner(page).get_running());
        assert_ne!(hint(), LOCKED);
    });
}

/// Plans a 20 mm block with one stone to a layout from one design.
fn planned(page: &Page) {
    import(page, "a.psdd", &design(1, 41.0, false));
    open_planner(page);
    planner(page).set_max_stones(1);
    block(page, "20");
    press_plan(page);
    finish(page);
}

/// Enters the results lesson's step `title` anew, which forgets what was reported before.
fn step(page: &Page, title: &str) {
    page.enter_lesson_step("library-planner-results", title);
}

fn reported(page: &Page, wanted: &str) -> bool {
    page.lesson_events().iter().any(|event| event == wanted)
}

/// The label of design row `index` of the first result.
fn design_row(page: &Page, index: usize) -> String {
    let group = planner(page)
        .get_results()
        .row_data(0)
        .and_then(|row| row.groups.row_data(index))
        .expect("a layout with that design row");
    format!("{} \u{00D7} {}", group.count, group.name)
}

/// Clicks the design card labelled `row` under its middle: the title line there is a link to
/// the library, which takes the click for itself.
fn click_card(page: &Page, row: &str) {
    page.scroll_into_view(row);
    let (x, y) = page.place_of(row);
    page.click_at((x, y + 10.0));
}

/// Only a design row that becomes selected is reported. A card
/// click selects, a second one clears without an event, a row that does not exist changes
/// nothing, and a click on the stone in the picture selects as the card does. A page that
/// judges by the sign of the clicked index reports the clearing and the missing row.
#[test]
fn only_a_newly_selected_design_is_reported() {
    Browser::new().page(|page| {
        planned(page);
        let row = design_row(page, 0);

        step(page, "Pick a Design");
        click_card(page, &row);
        page.settle();
        assert_eq!(planner(page).get_selected_group(), 0);
        assert!(reported(page, ROUGH_DESIGN_SELECTED));

        step(page, "Pick a Design");
        // Past the double-click interval, so this is a click of its own.
        page.wait_ms(1_000);
        click_card(page, &row);
        page.settle();
        assert_eq!(planner(page).get_selected_group(), -1);
        assert!(!reported(page, ROUGH_DESIGN_SELECTED));

        planner(page).invoke_select_group(0, 7);
        planner(page).invoke_select_group(9, 0);
        page.settle();
        assert_eq!(planner(page).get_selected_group(), -1);
        assert_eq!(planner(page).get_selected_result(), 0);
        assert!(!reported(page, ROUGH_DESIGN_SELECTED));

        page.scroll_into_view("Layout #1");
        let (x, y, width, height) = page.rect_of_id("FitView::view_area");
        let centre = (x + width / 2.0, y + height / 2.0);
        let click_stone = || {
            page.pointer_move(centre.0, centre.1);
            page.pointer_down(centre.0, centre.1);
            page.pointer_up(centre.0, centre.1);
            page.settle();
        };
        click_stone();
        assert_eq!(planner(page).get_selected_group(), 0);
        // Read at once: a step that is met moves on by itself and forgets its events.
        assert!(reported(page, ROUGH_DESIGN_SELECTED));

        step(page, "Pick a Design");
        // Past the double-click interval, so this is a click of its own.
        page.wait_ms(1_000);
        click_stone();
        assert_eq!(planner(page).get_selected_group(), 0);
        assert!(!reported(page, ROUGH_DESIGN_SELECTED));
    });
}

/// In a layout of two designs, selecting the first and then the
/// second reports each selection, and the second row is the selected one.
#[test]
fn a_second_design_of_a_layout_is_a_new_selection() {
    Browser::new().page(|page| {
        import(page, "a.psdd", &design(1, 41.0, false));
        open_planner(page);
        planner(page).set_max_stones(2);
        block(page, "40");
        press_plan(page);
        finish(page);
        let _ = save_as(page, "Own");
        let own = payload(page, "Own");
        // Only a plan from elsewhere holds two designs here for certain: one found, one gone.
        let local = entry(page, "a.psdd").item.id;
        import_plan(page, &foreign(own, local + 100, local + 200, false));
        assert_eq!(
            planner(page)
                .get_results()
                .row_data(0)
                .map(|row| row.groups.row_count()),
            Some(2)
        );
        let (first, second) = (design_row(page, 0), design_row(page, 1));
        // Tall enough for the plan's banner and both design cards of the layout.
        page.resize(1600, 2000);

        step(page, "Pick a Design");
        click_card(page, &first);
        page.settle();
        assert_eq!(planner(page).get_selected_group(), 0);
        assert!(reported(page, ROUGH_DESIGN_SELECTED));

        step(page, "Pick a Design");
        click_card(page, &second);
        page.settle();
        assert_eq!(planner(page).get_selected_group(), 1);
        assert!(reported(page, ROUGH_DESIGN_SELECTED));
    });
}

/// Picking a result is reported when the selection moves to a
/// result that exists, not for the selected one, a missing one or the rough.
#[test]
fn only_a_newly_selected_result_is_reported() {
    Browser::new().page(|page| {
        planned(page);
        step(page, "Pick a Layout");

        planner(page).invoke_select_result(0);
        planner(page).invoke_select_result(7);
        page.settle();
        assert_eq!(planner(page).get_selected_result(), 0);
        assert!(!reported(page, ROUGH_RESULT_SELECTED));

        // The view's segment and, in a layout, its layer switch both read "Rough"; the
        // segment is drawn first.
        page.click_nth_control("Rough", 0);
        page.settle();
        assert_eq!(planner(page).get_selected_result(), -1);
        assert!(!reported(page, ROUGH_RESULT_SELECTED));

        let header = page
            .labels()
            .into_iter()
            .find(|label| label.starts_with("Layout 1:"))
            .expect("the header of the first result card");
        press_control(page, &header);
        page.settle();
        assert_eq!(planner(page).get_selected_result(), 0);
        assert!(reported(page, ROUGH_RESULT_SELECTED));
    });
}
