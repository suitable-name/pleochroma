//! The stone rows: what a lock keeps through a re-plan, and what the lesson counts as a
//! Reason.
//!
//! By callback: opening the planner and importing designs (see `planner_setup`), the plan
//! form's stone limit, the lock that leaves one of two stones with a pose choice (setup
//! only), and, where the finding is what happens while no pointer or control is free for it:
//! the lock and Plan during a held drag, and a Reason while a plan runs.

use pleochroma_cut_core::rough_plan::{PlacedStone, saved::format::parse_and_validate_plan};
use pleochroma_editor::{
    guide::viewing_events::ROUGH_STONE_REASON_GIVEN,
    rough_planner::axis::stone::{ACTION_LOCK, ACTION_REASON},
};
use pleochroma_web::{
    ConfirmModel, GuideModel, RoughStoneRow,
    harness::{Browser, Page},
};
use pleochroma_web_core::solve::rough::PlanRequest;
use slint::{ComponentHandle, Model};

use crate::{
    planner_ledger::open_step,
    planner_setup::{
        answer_until, block, design, export, finish, import, open_planner, planner, posted_plans,
        press_control, press_plan, save_as, type_into,
    },
};

mod notes;

/// The link that unfolds the stone rows of the shown result.
const STONES: &str = "Stones and the Crystal Axis";

/// Plans a 20 mm block with at most `stones` stones and unfolds the stone rows.
fn planned(page: &Page, stones: i32) {
    import(page, "a.psdd", &design(1, 41.0, false));
    open_planner(page);
    planner(page).set_max_stones(stones);
    block(page, "20");
    // The stone rows are what the crystal axis says about each stone, so a rough with no
    // known axis has none.
    planner(page).invoke_axis_make_set();
    finish(page);
    press_plan(page);
    finish(page);
    press_control(page, STONES);
}

/// The first stone of the first layout as a save of the results writes it.
fn stored_stone(page: &Page, name: &str) -> PlacedStone {
    let _ = save_as(page, name);
    let text = export(page, name);
    planner(page).set_results_tab(0);
    page.settle();
    parse_and_validate_plan(&text)
        .expect("an exported plan opens")
        .layouts[0]
        .stones[0]
}

fn same_size(a: &PlacedStone, b: &PlacedStone) -> bool {
    a.piece_size_mm
        .iter()
        .zip(b.piece_size_mm)
        .all(|(a, b)| (a - b).abs() < 1e-6)
}

/// Turns the one stone of the shown exact fit by dragging it in the picture.
fn turn_stone(page: &Page) {
    press_control(page, "Free Orientation");
    finish(page);
    let (x, y, width, height) = page.rect_of_id("FitView::view_area");
    let centre = (x + width / 2.0, y + height / 2.0);
    page.drag(centre, (centre.0 + 70.0, centre.1 + 30.0));
    finish(page);
}

/// A stone turned by hand and locked is planned around as it sits,
/// and so is every layout of the re-plan; after Undo, and without a turn, the planned piece is
/// the one kept. A plan that reads the layouts as they were planned keeps the old piece.
#[test]
fn a_locked_turned_stone_is_kept_as_it_sits() {
    for undone in [false, true] {
        Browser::new().page(|page| {
            planned(page, 1);
            let before = stored_stone(page, "Before");
            turn_stone(page);
            let turned = stored_stone(page, "Turned");
            assert!(!same_size(&before, &turned), "the drag turned the stone");
            if undone {
                press_control(page, "Undo");
                page.settle();
            }
            let held = if undone { before } else { turned };

            press_control(page, "Lock");
            press_plan(page);
            answer_until(page, |page| !posted_plans(page).is_empty());
            let plans = posted_plans(page);
            assert_eq!(
                plans.len(),
                1,
                "running {}: {:?}",
                planner(page).get_running(),
                page.toasts()
            );
            assert_eq!(plans[0].job.locked.len(), 1);
            assert!(same_size(&plans[0].job.locked[0], &held), "{undone}");

            finish(page);
            let _ = save_as(page, "After");
            let text = export(page, "After");
            let layouts = parse_and_validate_plan(&text)
                .expect("an exported plan opens")
                .layouts;
            assert_ne!(layouts.len(), 0);
            for layout in layouts {
                let kept = layout.stones.last().expect("the locked stone");
                assert!(same_size(kept, &held), "{undone}");
            }
        });
    }
}

/// A block whose layout keeps a locked stone shows the time limit field and reads it: a wrong
/// text refuses Plan and a number is the limit the plan is posted with.
#[test]
fn a_plan_around_a_locked_stone_reads_the_time_limit_field() {
    Browser::new().page(|page| {
        planned(page, 2);
        assert!(!planner(page).get_time_limit_applies(), "a plain block");

        press_control(page, "Lock");
        page.settle();
        assert!(planner(page).get_time_limit_applies(), "a locked stone");

        planner(page).set_time_limit_secs("abc".into());
        press_plan(page);
        page.settle();
        assert_eq!(
            planner(page).get_error_text(),
            "Scan Plan Time Limit must be a whole number of seconds (0 = no limit)."
        );
        assert_eq!(posted_plans(page), [] as [PlanRequest; 0]);

        planner(page).set_time_limit_secs("600".into());
        press_plan(page);
        answer_until(page, |page| !posted_plans(page).is_empty());
        let plans = posted_plans(page);
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].job.locked.len(), 1);
        assert_eq!(plans[0].time_limit_secs, Some(600.0));
    });
}

/// Turns the one stone of the shown exact fit with the pointer still down; returns where it
/// is.
fn hold_turn(page: &Page) -> (f32, f32) {
    press_control(page, "Free Orientation");
    finish(page);
    let (x, y, width, height) = page.rect_of_id("FitView::view_area");
    let centre = (x + width / 2.0, y + height / 2.0);
    let at = (centre.0 + 70.0, centre.1 + 30.0);
    page.pointer_move(centre.0, centre.1);
    page.pointer_down(centre.0, centre.1);
    page.pointer_move(at.0, at.1);
    page.wait_ms(50);
    at
}

/// A stone locked and planned around while its drag is still held
/// is kept as it shows, and the release afterwards changes nothing in the plan job. A page
/// that drops the unfinished drag locks the stone as it sat before.
#[test]
fn a_stone_locked_during_a_held_drag_is_planned_around_as_it_shows() {
    // The same drag, released as usual, says what the stone looks like after it.
    let turned = Browser::new().page(|page| {
        planned(page, 1);
        let at = hold_turn(page);
        page.pointer_up(at.0, at.1);
        finish(page);
        stored_stone(page, "Turned")
    });
    Browser::new().page(move |page| {
        planned(page, 1);
        let before = stored_stone(page, "Before");
        assert!(!same_size(&before, &turned), "the drag turns the stone");

        let at = hold_turn(page);
        planner(page).invoke_stone_action(0, ACTION_LOCK, "".into());
        page.settle();
        planner(page).invoke_plan();
        page.settle();
        // The lock is unsaved, so Plan asks; its "Replace" is the second button.
        let confirm = page.ui().global::<ConfirmModel>();
        if confirm.get_open() {
            confirm.invoke_secondary();
            page.settle();
        }
        let plans = posted_plans(page);
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].job.locked.len(), 1);
        assert!(same_size(&plans[0].job.locked[0], &turned));

        page.pointer_up(at.0, at.1);
        page.settle();
        let after = posted_plans(page);
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].job, plans[0].job);

        finish(page);
        let kept = stored_stone(page, "After");
        assert!(same_size(&kept, &turned));
    });
}

/// Whether the lesson heard that a Reason was given since its step was entered.
fn reason_reported(page: &Page) -> bool {
    page.lesson_events()
        .iter()
        .any(|event| event == ROUGH_STONE_REASON_GIVEN)
}

/// The step whose goal is a Reason; entering it anew forgets what was reported before.
fn override_step(page: &Page) {
    page.enter_lesson_step("planning-override-orientation", "Override one stone");
}

/// Clicks the Reason field of the first stone and types `text` without Return.
fn type_reason(page: &Page, text: &str) {
    // The caption carries the same words, and the field below it can still be out of view
    // when the caption shows: the control itself is scrolled to.
    page.click_nth_control("Reason", 0);
    page.type_text(text);
    page.settle();
    assert_eq!(row_reason(page, 0), text, "the field took the text");
}

/// The row of stone `stone` of the layout. Locked stones are listed first, so a row's place in
/// the list is not its stone's number.
fn row_of(page: &Page, stone: i32) -> RoughStoneRow {
    planner(page)
        .get_stone_rows()
        .iter()
        .find(|row| row.stone == stone)
        .expect("the stone's row")
}

/// The Reason the row of stone `stone` shows.
fn row_reason(page: &Page, stone: i32) -> String {
    row_of(page, stone).reason.to_string()
}

#[test]
fn a_reason_typed_before_another_button_is_stored() {
    Browser::new().page(|page| {
        planned(page, 2);
        type_reason(page, "avoids the crack");
        planner(page).invoke_stone_action(1, ACTION_LOCK, "".into());
        page.settle();
        let locked = |page: &Page| row_of(page, 1).locked;
        assert_eq!(row_reason(page, 0), "avoids the crack");
        assert!(locked(page));

        press_control(page, "Undo");
        page.settle();
        assert!(!locked(page));
        assert_eq!(row_reason(page, 0), "avoids the crack");
        press_control(page, "Undo");
        page.settle();
        assert_eq!(row_reason(page, 0), "");
    });
}

#[test]
fn a_reason_typed_before_save_is_in_the_file() {
    Browser::new().page(|page| {
        planned(page, 1);
        override_step(page);
        type_reason(page, "avoids the crack");
        let _ = save_as(page, "Why");
        let text = export(page, "Why");
        let plan = parse_and_validate_plan(&text).expect("an exported plan opens");
        assert_eq!(plan.overrides.stones[&(0, 0)].reason, "avoids the crack");
        // The lesson heard the Reason: its step was met and moved on by itself, which
        // forgets the events of the step before.
        assert_eq!(
            page.ui().global::<GuideModel>().get_current().title,
            "Lock the stone and plan again"
        );
    });
}

/// Plans nothing yet: a design, a block and the axis as it is first set, with the Crystal Axis
/// step open and `text` typed over the tilt, without Return.
fn typed_tilt(page: &Page, text: &str) {
    import(page, "a.psdd", &design(1, 41.0, false));
    open_planner(page);
    block(page, "20");
    planner(page).invoke_axis_make_set();
    finish(page);
    open_step(page, "Crystal Axis");
    press_control(page, "Tilt (deg)");
    page.press("Ctrl+A");
    page.type_text(text);
    page.settle();
}

#[test]
fn a_typed_tilt_is_the_one_that_is_planned() {
    Browser::new().page(|page| {
        typed_tilt(page, "25");
        press_plan(page);
        answer_until(page, |page| !posted_plans(page).is_empty());
        let plans = posted_plans(page);
        assert_eq!(plans.len(), 1);
        let orientation = plans[0].job.model.orientation.expect("the axis is set");
        assert!((orientation.axis.tilt_deg() - 25.0).abs() < 1e-9);
        assert_eq!(planner(page).get_axis_tilt(), "25");
    });
    Browser::new().page(|page| {
        typed_tilt(page, "abc");
        press_plan(page);
        page.settle();
        assert_eq!(posted_plans(page), [] as [PlanRequest; 0]);
        assert!(
            page.toasts()
                .iter()
                .any(|toast| toast.message == "Tilt must be a number in degrees.")
        );
        assert_eq!(planner(page).get_refused_field(), "axis-tilt");

        press_control(page, "Undo");
        page.settle();
        assert!(planner(page).get_axis_set());
        assert_eq!(planner(page).get_axis_tilt(), "abc");
    });
}

/// A Reason the planner refuses, which it does while a plan runs,
/// reports nothing. (A Reason that is too long is not refused but cut: `with_reason`.)
#[test]
fn a_reason_refused_while_a_plan_runs_reports_nothing() {
    Browser::new().page(|page| {
        planned(page, 1);
        override_step(page);
        press_plan(page);
        assert!(planner(page).get_running());

        planner(page).invoke_stone_action(0, ACTION_REASON, "avoids the crack".into());
        page.settle();
        assert!(!reason_reported(page));

        finish(page);
        assert!(!reason_reported(page));
    });
}

/// Choosing another box pose is not giving a Reason. A page that
/// raises the event for a pose advances the step "Override one stone" without one.
#[test]
fn a_box_pose_alone_does_not_count_as_a_reason() {
    Browser::new().page(|page| {
        planned(page, 2);
        assert_eq!(planner(page).get_stone_rows().row_count(), 2);
        // The locked stone offers no pose, so one pose bar is left.
        planner(page).invoke_stone_action(0, ACTION_LOCK, "".into());
        page.settle();
        override_step(page);

        press_control(page, "2");
        page.settle();

        assert_eq!(
            planner(page)
                .get_stone_rows()
                .row_data(1)
                .map(|row| row.pose),
            Some(1)
        );
        assert!(!reason_reported(page));
    });
}

/// On a stone without box poses a blank Reason counts nothing, a
/// typed one counts, is stored, and typing it again counts nothing more.
#[test]
fn a_typed_reason_counts_once_and_is_stored() {
    Browser::new().page(|page| {
        planned(page, 1);
        override_step(page);

        type_into(page, "Reason", "   ");
        assert!(!reason_reported(page));
        type_into(page, "Reason", "avoids the crack");
        assert!(reason_reported(page));
        override_step(page);
        type_into(page, "Reason", "avoids the crack");
        assert!(!reason_reported(page));
        assert_eq!(
            planner(page)
                .get_stone_rows()
                .row_data(0)
                .map(|row| row.reason),
            Some("avoids the crack".into())
        );
    });
}
