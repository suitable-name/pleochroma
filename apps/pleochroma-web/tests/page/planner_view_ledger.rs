//! The Rough Planner's 3D view through the pointer, the wheel and the keys, its header, the
//! shape cuts a shape offers and the lesson lock on Open in Editor.
//!
//! By callback: opening the planner and importing designs (see `planner_setup`), a new design,
//! the header's Help (the menu bar shares its label), Open in Editor under a lock, whose
//! dimmed button takes no click, and, as setup only, the inclusion kind and the time limit.

use pleochroma_web::{
    AppModel, LibraryModel, UserGuideModel,
    harness::{
        Browser, Page,
        database::{self, Hold, Key, Value},
    },
};
use pleochroma_web_core::{
    protocol::{FromWorker, ToWorker},
    solve::{
        SolveHooks, SolveRequest, SolveResponse, handle_solve_with,
        rough::{RoughAnswer, RoughJob},
    },
};
use slint::{ComponentHandle, Model};
use std::sync::atomic::AtomicBool;

use crate::{
    planner_hand_off::{OPEN, opened, planned, planned_with_axis, width},
    planner_ledger::{open_step, picture},
    planner_rough::load_scan,
    planner_setup::{
        answer_until, block, design, entry, finish, import, open_planner, planner, posted_plans,
        press_control, press_plan, type_into,
    },
};

mod keyboard;

/// The points the hover search tries along each side of the view.
const GRID: u8 = 20;

/// A point of the 3D view beside the rough and clear of the view's own controls.
fn beside_the_rough(page: &Page) -> (f32, f32) {
    let (x, y, _, height) = page.rect_of_id("FitView::view_area");
    (x + 8.0, y + height / 2.0)
}

fn view_centre(page: &Page) -> (f32, f32) {
    let (x, y, width, height) = page.rect_of_id("FitView::view_area");
    (x + width / 2.0, y + height / 2.0)
}

/// The view's picture once the camera has been still.
fn still(page: &Page) -> Vec<u8> {
    page.wait_ms(1_000);
    picture(page).0
}

/// Turns the view away from its pose with a drag across the rough.
fn turn(page: &Page) {
    let centre = view_centre(page);
    page.drag(centre, (centre.0 + 90.0, centre.1 + 40.0));
}

/// Moves the pointer over the view until the hover tooltip shows.
fn hover_something(page: &Page) {
    let (x, y, width, height) = page.rect_of_id("FitView::view_area");
    for row in 1..GRID {
        for column in 1..GRID {
            page.pointer_move(
                x + width * f32::from(column) / f32::from(GRID),
                y + height * f32::from(row) / f32::from(GRID),
            );
            if planner(page).get_hover_tip_visible() {
                return;
            }
        }
    }
    panic!("nothing in the view shows a tooltip");
}

/// A wheel turn over the view zooms it. Fails when the view passes no wheel turn on.
#[test]
fn the_wheel_zooms_the_view() {
    Browser::new().page(|page| {
        open_planner(page);
        block(page, "20");
        let before = still(page);

        let centre = view_centre(page);
        page.scroll(centre.0, centre.1, 0.0, -120.0);

        assert_ne!(before, still(page), "the wheel zooms");
    });
}

/// A double-click beside the rough brings the reset view back after a drag. Fails when the
/// double-click does nothing or leaves the camera turned.
#[test]
fn a_double_click_beside_the_rough_resets_the_view() {
    Browser::new().page(|page| {
        open_planner(page);
        block(page, "20");
        page.wait_ms(500);
        page.double_click_at(beside_the_rough(page));
        let reset = still(page);

        turn(page);
        assert_ne!(reset, still(page), "the drag orbits");
        page.double_click_at(beside_the_rough(page));

        assert_eq!(reset, still(page), "the double-click resets");
    });
}

/// After a click on the view each arrow key turns it and Home brings the reset view back.
/// Fails when the screen loses one of these keys.
#[test]
fn the_arrow_keys_turn_the_view_and_home_resets_it() {
    Browser::new().page(|page| {
        open_planner(page);
        block(page, "20");
        page.wait_ms(500);
        page.click_at(beside_the_rough(page));
        page.press("Home");
        let reset = still(page);

        for key in ["Left", "Right", "Up", "Down"] {
            page.press(key);
            assert_ne!(reset, still(page), "{key} turns the view");
            page.press("Home");
            assert_eq!(reset, still(page), "Home resets after {key}");
        }
    });
}

/// The pointer over an edge or corner of the rough shows what a click would cut, and leaving
/// the view takes the tooltip away. Fails when hovering picks nothing or the tooltip stays.
#[test]
fn hovering_the_rough_says_what_a_click_would_cut() {
    Browser::new().page(|page| {
        open_planner(page);
        block(page, "20");
        page.wait_ms(500);

        hover_something(page);
        let title = planner(page).get_hover_tip_title();
        assert!(title.starts_with("Click to cut the "), "{title}");
        assert!(planner(page).get_view_hint().starts_with("Click to cut "));

        page.pointer_move(2.0, 2.0);
        assert!(
            !planner(page).get_hover_tip_visible(),
            "gone with the pointer"
        );
    });
}

/// The pointer over a stone of a layout shows its weight. Fails when a result's stones are
/// not picked or the tooltip has no lines.
#[test]
fn hovering_a_stone_of_a_layout_shows_its_weight() {
    Browser::new().page(|page| {
        planned(page);
        press_control(page, "Layout #1");
        finish(page);
        page.wait_ms(500);
        assert_eq!(planner(page).get_view_mode(), 1, "the layout is shown");

        hover_something(page);

        let line = planner(page)
            .get_hover_tip_lines()
            .row_data(0)
            .expect("the tooltip's first line");
        assert!(line.contains(" ct"), "{line}");
    });
}

/// New Rough asks before layouts that were not saved are replaced: declined, they stay;
/// confirmed, the rough and the layouts are gone. Fails when it empties without asking or
/// keeps them after Replace.
#[test]
fn new_rough_asks_before_unsaved_layouts_are_replaced() {
    Browser::new().page(|page| {
        planned(page);
        page.click("New Rough");
        finish(page);
        assert!(planner(page).get_confirm_replace_open(), "it asks first");
        page.press("Escape");
        finish(page);
        assert!(planner(page).get_results().row_count() > 0, "declined");

        page.click("New Rough");
        finish(page);
        page.click("Replace");
        finish(page);
        assert_eq!(planner(page).get_results().row_count(), 0);
        assert_eq!(planner(page).get_rough_x(), "");
    });
}

/// Close leaves the planner and the next visit finds the rough as it was. Fails when the
/// button closes nothing or the model is dropped.
#[test]
fn close_hides_the_planner_which_keeps_its_rough() {
    Browser::new().page(|page| {
        open_planner(page);
        block(page, "20");
        press_control(page, "Close");
        page.settle();
        assert!(!planner(page).get_open());

        open_planner(page);
        assert_eq!(planner(page).get_rough_x(), "20");
    });
}

/// A new design takes the screen: the planner hides so the editor shows. Fails when the
/// planner stays over the new design.
#[test]
fn a_new_design_hides_the_planner() {
    Browser::new().page(|page| {
        open_planner(page);
        page.ui().global::<AppModel>().invoke_new_design(0);
        finish(page);

        assert!(!planner(page).get_open());
    });
}

/// The header's Help opens the User Guide over the planner. Fails when it opens nothing.
#[test]
fn the_planner_help_opens_the_user_guide() {
    Browser::new().page(|page| {
        open_planner(page);
        planner(page).invoke_open_help();
        page.settle();

        assert!(page.ui().global::<UserGuideModel>().get_open());
    });
}

/// A cylinder takes face cuts only: Edge and Corner are dimmed. Fails when they are offered
/// for a shape that cannot take them, or Face is dimmed with them.
#[test]
fn a_cylinder_offers_face_cuts_only() {
    Browser::new().page(|page| {
        open_planner(page);
        press_control(page, "Cylinder");
        finish(page);
        open_step(page, "Shape Cuts");

        assert_eq!(page.control_enabled("+Edge"), Some(false));
        assert_eq!(page.control_enabled("+Corner"), Some(false));
        assert_eq!(page.control_enabled("+Face"), Some(true));
    });
}

/// Escape ends a face pick that was armed. Fails when the pick stays armed, so that the next
/// click on the rough cuts it.
#[test]
fn escape_ends_an_armed_face_pick() {
    Browser::new().page(|page| {
        open_planner(page);
        block(page, "20");
        open_step(page, "Shape Cuts");
        press_control(page, "Face from View");
        page.settle();
        assert!(planner(page).get_face_from_view_armed());

        page.press("Escape");
        page.settle();

        assert!(!planner(page).get_face_from_view_armed());
    });
}

/// Find the Axis: Fit to Crystal Length lays the axis along the longest side, and Align to
/// Face takes it from the face clicked in the view. Fails when a menu item does nothing or
/// the click picks no face.
#[test]
fn find_the_axis_fits_the_length_and_aligns_to_a_clicked_face() {
    Browser::new().page(|page| {
        planned_with_axis(page);
        type_into(page, "Rough X (mm)", "40");
        finish(page);
        open_step(page, "Crystal Axis");

        press_control(page, "Find the Axis");
        page.click("Fit to Crystal Length");
        finish(page);
        let tilt: f64 = planner(page).get_axis_tilt().parse().expect("a tilt");
        assert!((tilt - 90.0).abs() < 1e-6, "along the length: {tilt}");

        press_control(page, "Find the Axis");
        page.click("Align to Face");
        page.settle();
        assert_eq!(planner(page).get_axis_pick(), 1, "waits for a face");
        page.click_at(view_centre(page));
        page.wait_ms(1_000);
        finish(page);
        assert_eq!(planner(page).get_axis_pick(), 0, "the face was taken");
    });
}

/// A 1 x 1 PNG.
const DOT_PNG: [u8; 70] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0x68, 0x70, 0x50, 0xf8,
    0x0f, 0x00, 0x04, 0x04, 0x01, 0xe0, 0x2d, 0xb5, 0x92, 0xe9, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// While a plan runs the list is the run's: reopening the planner shows none of the earlier
/// layouts, and Cancel brings them back.
#[test]
fn reopening_the_planner_during_a_plan_shows_no_old_layouts() {
    Browser::new().page(|page| {
        planned(page);
        let rows = planner(page).get_results().row_count();
        assert!(rows > 0);
        type_into(page, "Rough X (mm)", "30");
        press_plan(page);
        press_control(page, "Close");
        open_planner(page);
        assert!(planner(page).get_running());
        assert_eq!(planner(page).get_results().row_count(), 0);

        planner(page).invoke_cancel();
        finish(page);
        assert_eq!(planner(page).get_results().row_count(), rows);
    });
}

/// Pictures of the earlier layouts that arrive during a plan do not bring those back.
#[test]
fn late_pictures_do_not_bring_the_old_layouts_back() {
    Browser::new().page(|page| {
        import(page, "a.psdd", &design(1, 41.0, false));
        open_planner(page);
        block(page, "20");
        let design_id = entry(page, "a.psdd").design_id;
        let picture = Value::Record(vec![
            ("png".to_owned(), Value::Bytes(DOT_PNG.to_vec())),
            ("stamp".to_owned(), Value::Text("seeded".to_owned())),
        ]);
        database::seed("thumbs", &Key::Text(design_id.clone()), picture).expect("seeded");
        press_plan(page);
        answer_until(page, |page| !posted_plans(page).is_empty());
        page.storage().hold(Hold::Read(design_id));
        finish(page);

        press_plan(page);
        page.storage().release_all();
        page.settle();
        assert!(planner(page).get_running());
        assert_eq!(planner(page).get_results().row_count(), 0);

        finish(page);
        let group = planner(page)
            .get_results()
            .row_data(0)
            .and_then(|row| row.groups.row_data(0))
            .expect("a layout with a design");
        assert!(group.has_thumbnail);
    });
}

/// A design's name on a result card selects that design in the library (Show in Library is
/// what narrows the list). Fails when the link selects nothing or another design.
#[test]
fn a_design_name_on_a_result_shows_it_in_the_library() {
    Browser::new().page(|page| {
        planned(page);
        import(page, "b.psdd", &design(2, 43.0, false));
        let group = planner(page)
            .get_results()
            .row_data(0)
            .and_then(|row| row.groups.row_data(0))
            .expect("a layout with a design");
        let name = group.name;

        press_control(page, &format!("{} × {name}, Show in Library", group.count));
        finish(page);

        let library = page.ui().global::<LibraryModel>();
        assert!(library.get_open(), "the library shows: {:?}", page.toasts());
        let selected: Vec<_> = library
            .get_rows()
            .iter()
            .filter(|row| row.selected)
            .map(|row| row.title)
            .collect();
        assert_eq!(selected, [name], "the named design is the selected one");
    });
}

/// Answers the waiting plan job as a run the time limit stopped.
fn answer_plan_as_stopped(page: &Page) {
    let workers = page.workers();
    let _ = workers.boot();
    let (worker, job_id, request) = workers
        .alive()
        .iter()
        .flat_map(|worker| {
            workers
                .inbox(worker.id)
                .into_iter()
                .map(|message| (worker.id, message))
        })
        .find_map(|(worker, message)| match message {
            ToWorker::Solve {
                job_id,
                request: request @ SolveRequest::RoughPlanner(RoughJob::Plan(_)),
                ..
            } => Some((worker, job_id, request)),
            _ => None,
        })
        .expect("a plan job waits");
    let cancel = AtomicBool::new(false);
    let mut response = handle_solve_with("", &request, &SolveHooks::quiet(&cancel));
    let SolveResponse::RoughPlanner(RoughAnswer::Planned { run: Ok(run), .. }) = &mut response
    else {
        panic!("the plan job answers with a run");
    };
    run.stopped = true;
    workers.answer(
        worker,
        FromWorker::SolveResult {
            job_id,
            response: Box::new(response),
            elapsed_ms: 1.0,
        },
    );
    page.wait_ms(100);
}

/// After a plan stopped at the time limit, Plan Again with More Time plans with twice that
/// limit, and the field takes it when the plan starts, not when the question is asked. Fails
/// when the button plans with another limit or writes the field early.
#[test]
fn plan_again_with_more_time_doubles_the_limit() {
    Browser::new().page(|page| {
        open_planner(page);
        import(page, "a.psdd", &design(1, 41.0, false));
        block(page, "20");
        press_control(page, "Add an Inclusion");
        planner(page).set_inclusion_kind_index(1);
        page.settle();
        type_into(page, "Diameter (mm)", "3");
        press_control(page, "Add Inclusion");
        finish(page);
        planner(page).set_time_limit_secs("30".into());
        press_plan(page);
        answer_until(page, |page| !posted_plans(page).is_empty());
        answer_plan_as_stopped(page);
        assert!(planner(page).get_stopped_at_limit(), "{:?}", page.toasts());
        assert_eq!(planner(page).get_more_time_secs(), 60);

        // The field stands in the Plan Settings step, whose header the open Rough step pushes
        // out of view.
        planner(page).set_open_step(3);
        page.settle();
        type_into(page, "Scan Plan Time Limit (s)", "500");
        press_control(page, "Plan Again with More Time");
        assert!(planner(page).get_confirm_replace_open(), "it asks first");
        assert_eq!(planner(page).get_time_limit_secs(), "500");
        page.click("Replace");

        assert_eq!(planner(page).get_time_limit_secs(), "60");
        assert!(planner(page).get_running(), "it plans again");
        answer_until(page, |page| !posted_plans(page).is_empty());
        assert_eq!(posted_plans(page)[0].time_limit_secs, Some(60.0));
    });
}

/// The Top and Side buttons each give their own pose, again after another one. Fails when a
/// button leaves the camera where it is or both give the same pose.
#[test]
fn the_top_and_side_buttons_turn_the_view() {
    Browser::new().page(|page| {
        open_planner(page);
        block(page, "20");
        press_control(page, "Front");
        let front = still(page);

        press_control(page, "Top");
        let top = still(page);
        assert_ne!(front, top, "Top is another view");
        press_control(page, "Side");
        let side = still(page);
        assert_ne!(top, side, "Side is another view");
        press_control(page, "Top");
        assert_eq!(top, still(page), "Top again");
    });
}

/// The Saw and Stones switches take their layer out of the layout's picture and bring it
/// back. Fails when a switch changes nothing or does not restore it.
#[test]
fn the_saw_and_stones_switches_change_the_picture() {
    Browser::new().page(|page| {
        import(page, "a.psdd", &design(1, 41.0, false));
        open_planner(page);
        planner(page).set_max_stones(2);
        block(page, "40");
        press_plan(page);
        finish(page);
        press_control(page, "Layout #1");
        finish(page);

        for layer in ["Saw", "Stones"] {
            let shown = still(page);
            press_control(page, layer);
            assert_ne!(shown, still(page), "{layer} off");
            press_control(page, layer);
            assert_eq!(shown, still(page), "{layer} on again");
        }
    });
}

/// A 20 x 10 x 10 box with a small triangle missing from its top and a 2 mm cavity inside.
/// The cavity makes it no convex solid, whose outline would be the whole answer. The import
/// fills a hole only when its rim is at most 5 % of the bounding box diagonal (1.22 mm here;
/// this one is 1.02), so a whole missing face would leave the convex outline instead.
const PINHOLE_BOX: &str = "v 0 0 0\nv 20 0 0\nv 20 10 0\nv 0 10 0\n\
    v 0 0 10\nv 20 0 10\nv 20 10 10\nv 0 10 10\n\
    v 10 5 10\nv 10.3 5 10\nv 10 5.3 10\n\
    f 1 4 3\nf 1 3 2\nf 1 2 6\nf 1 6 5\nf 4 8 7\nf 4 7 3\n\
    f 1 5 8\nf 1 8 4\nf 2 3 7\nf 2 7 6\n\
    f 5 6 9\nf 6 10 9\nf 6 7 10\nf 7 11 10\nf 7 8 11\nf 8 9 11\nf 8 5 9\n\
    v 4 4 4\nv 6 4 4\nv 6 6 4\nv 4 6 4\nv 4 4 6\nv 6 4 6\nv 6 6 6\nv 4 6 6\n\
    f 12 14 15\nf 12 13 14\nf 12 17 13\nf 12 16 17\nf 15 18 19\nf 15 14 18\n\
    f 12 19 16\nf 12 15 19\nf 13 18 14\nf 13 17 18\nf 16 18 17\nf 16 19 18\n";

/// Facts of the pictures and lists that no other test reads: a plain hover (`TouchArea.moved`
/// fires only while a button is held) and a tier table row a screen reader can name.
#[test]
fn the_views_read_a_plain_hover_and_the_tier_rows_have_a_name() {
    for view in [
        include_str!("../../ui/views/render.slint"),
        include_str!("../../ui/views/diagram.slint"),
        include_str!("../../ui/views/solid.slint"),
    ] {
        assert!(view.contains("self.moved();"));
    }
    let row = include_str!("../../ui/editor/tier_table_row.slint");
    assert!(row.contains("accessible-role: AccessibleRole.list-item;"));
}

/// The import report says what became of a file: a repaired scan is planned on itself, a file
/// without faces on its outline, and a file that is no mesh is refused and changes no rough.
/// Fails when a finding or a verdict is lost, or a refused file replaces the rough.
#[test]
fn the_scan_report_says_what_became_of_each_file() {
    Browser::new().page(|page| {
        open_planner(page);
        load_scan(page, "box.obj", PINHOLE_BOX.as_bytes().to_vec());
        assert_eq!(planner(page).get_scan_verdict(), 0, "the scan itself");
        let found: Vec<_> = planner(page)
            .get_scan_findings()
            .iter()
            .map(|finding| (finding.level, finding.text))
            .collect();
        assert!(
            found.iter().any(|(level, _)| *level == 2),
            "the filled hole is reported: {found:?}"
        );

        let cloud = b"v 0 0 0\nv 20 0 0\nv 0 10 0\nv 0 0 10\n".to_vec();
        load_scan(page, "cloud.obj", cloud);
        assert_eq!(planner(page).get_scan_verdict(), 1, "its convex outline");
        assert!(
            planner(page)
                .get_scan_findings()
                .iter()
                .any(|finding| finding.text.contains("no faces")),
            "the reason is told"
        );

        let model = planner(page).get_model_text();
        load_scan(page, "bad.obj", b"not a mesh".to_vec());
        assert_eq!(planner(page).get_scan_verdict(), 1, "the report in use stays");
        assert_eq!(planner(page).get_scan_refusal_file(), "bad.obj", "refused");
        assert_ne!(planner(page).get_scan_refusal_text(), "");
        let error = planner(page).get_error_text();
        assert!(error.starts_with("Mesh import failed"), "{error}");
        assert_eq!(planner(page).get_model_text(), model, "the rough stays");
    });
}

/// A dismissed file picker changes nothing. Fails when it starts an import, empties the rough
/// or reports an error.
#[test]
fn a_cancelled_scan_picker_changes_nothing() {
    Browser::new().page(|page| {
        open_planner(page);
        block(page, "20");

        press_control(page, "3D Scan");
        finish(page);

        assert_eq!(page.picker_requests().len(), 1, "the picker was opened");
        assert_eq!(planner(page).get_base_kind(), 0);
        assert_eq!(planner(page).get_rough_x(), "20");
        assert_eq!(planner(page).get_scan_verdict(), -1);
        assert_eq!(planner(page).get_error_text(), "");
    });
}

/// Align to Edge waits for two ends on the rough and sets the axis along the line between
/// them. Fails when a click is not taken or the axis stays.
#[test]
fn align_to_edge_takes_two_clicks_on_the_rough() {
    Browser::new().page(|page| {
        planned_with_axis(page);
        open_step(page, "Crystal Axis");
        press_control(page, "Find the Axis");
        page.click("Align to Edge");
        page.settle();
        assert_eq!(planner(page).get_axis_pick(), 2, "waits for the first end");

        let centre = view_centre(page);
        page.click_at(centre);
        page.wait_ms(1_000);
        assert_eq!(planner(page).get_axis_pick(), 3, "waits for the second end");
        page.click_at((centre.0 + 40.0, centre.1));
        page.wait_ms(1_000);
        finish(page);

        assert_eq!(planner(page).get_axis_pick(), 0);
        assert_ne!(
            planner(page).get_axis_tilt(),
            "30",
            "the axis follows the line"
        );
    });
}

/// The probe positions of one direction: every 12 px from `first`, short of `end`.
fn probes(first: f32, end: f32) -> impl Iterator<Item = f32> {
    std::iter::successors(Some(first), |at| Some(at + 12.0)).take_while(move |&at| at < end)
}

/// Moves the pointer over the view until it is on the axis tip.
fn axis_tip(page: &Page) -> (f32, f32) {
    let (x, y, width, height) = page.rect_of_id("FitView::view_area");
    for py in probes(y + 6.0, y + height) {
        for px in probes(x + 6.0, x + width) {
            page.pointer_move(px, py);
            if planner(page).get_view_hint() == "Drag to turn the crystal axis" {
                return (px, py);
            }
        }
    }
    panic!(
        "the view shows no axis handle: view {} at {:?}, hint {:?}, {:?}",
        planner(page).get_view_mode(),
        (x, y, width, height),
        planner(page).get_view_hint(),
        page.toasts()
    );
}

/// Dragging the axis handle in the view turns the axis as one undo step. Fails when the drag
/// orbits the camera instead or leaves more than one step.
#[test]
fn dragging_the_axis_handle_turns_the_axis() {
    Browser::new().page(|page| {
        planned_with_axis(page);
        // The handle is on the rough's view; a finished plan shows the layout.
        page.click_nth_control("Rough", 0);
        page.wait_ms(500);
        let tip = axis_tip(page);
        let before = planner(page).get_axis_tilt();

        page.drag(tip, (tip.0 + 60.0, tip.1 + 40.0));
        finish(page);
        assert_ne!(planner(page).get_axis_tilt(), before, "the drag turns it");

        page.press("Ctrl+Z");
        finish(page);
        assert_eq!(planner(page).get_axis_tilt(), before, "one step");
    });
}

/// Deleting a design takes its cached measurement and its exclusion with it. Fails when a
/// side record or the excluded name stays behind.
#[test]
fn deleting_a_design_removes_its_stored_records() {
    Browser::new().page(|page| {
        import(page, "a.psdd", &design(1, 41.0, false));
        open_planner(page);
        block(page, "20");
        press_plan(page);
        finish(page);
        press_control(page, "Close");
        let id = i32::try_from(entry(page, "a.psdd").item.id).expect("a small id");
        let library = page.ui().global::<LibraryModel>();
        library.invoke_open_library();
        planner(page).invoke_select_design(id);
        finish(page);
        library.invoke_toggle_planner_excluded();
        finish(page);
        assert!(!page.storage().records("side").is_empty(), "measured");

        press_control(page, "Delete Design");
        page.click("Delete");
        finish(page);

        assert_eq!(page.storage().records("side").len(), 0);
        assert_eq!(planner(page).get_excluded_count(), 0);
    });
}

/// A lesson step that locks file work dims Open in Editor and its callback opens nothing; the
/// lesson's opening step opens the stone. Fails when the lock only dims the button, or the
/// open is refused while file work is allowed.
#[test]
fn a_lesson_step_that_locks_file_work_opens_nothing() {
    Browser::new().page(|page| {
        planned(page);
        page.enter_lesson_step("library-planner-open-in-editor", "Plan a Layout");
        assert_eq!(page.control_enabled(OPEN), Some(false), "dimmed");

        planner(page).invoke_open_in_editor(0, 0);
        finish(page);
        assert_eq!(opened(page), 0, "{:?}", page.toasts());
        assert_eq!(width(page), None);

        page.enter_lesson_step(
            "library-planner-open-in-editor",
            "Open a Stone in the Editor",
        );
        assert_eq!(page.control_enabled(OPEN), Some(true), "allowed");
        planner(page).invoke_open_in_editor(0, 0);
        finish(page);
        assert_eq!(opened(page), 1, "{:?}", page.toasts());
    });
}
