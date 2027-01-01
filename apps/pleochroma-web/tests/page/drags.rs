//! The rules a handle drag shares with the desktop and Android, through the pointer and the
//! keys on the Solid view. The desktop's scenarios for them are
//! `ui_harness/scenarios/shared_drag_rules.rs`.

use pleochroma_editor::guide::viewing_events::CRYSTAL_AXIS_DRAGGED;
use pleochroma_web::{
    AppModel, CrystalAxisModel, DesignSettingsModel, GuideModel, InspectorModel, ManipulateModel,
    NewDesignModel, StoneModel, TierTableModel,
    harness::{Browser, Page},
};
use slint::{ComponentHandle, Model};

use crate::designs::{center_points, design_text, open, rows, type_pavilion_angle};

/// Table rows of the center-point design.
const MEET_ROW: i32 = 1;
const PINNED_ROW: i32 = 3;

const MOVED: &str = "Something else changed the design during the drag, so the drag stopped. \
                     Use Undo to step back.";
const CANCELLED: &str = "Drag cancelled. The design is back the way it was.";
const CANCEL_SKIPPED: &str = "Something else changed the design during the drag, so the drag \
                              was not undone. Use Undo to step back.";
const OTHER_DESIGN: &str = "Another design was opened during the drag, so the drag stopped.";
const NEEDS_SOLVE: &str = "Solve the design first: a depth drag needs the tier's solved mast.";
const TOO_LARGE: &str = "This design is too large to preview a slice on this page. Add the \
                         tier from the tier table instead.";

/// Shows the Solid tab.
pub fn solid_tab(page: &Page) {
    let app = page.ui().global::<AppModel>();
    app.set_view_tab(1);
    app.invoke_view_tab_changed(1);
    page.wait_ms(300);
}

/// Turns the camera with the pill `pill` and selects the tier in table row `row`, whose
/// handles must come up.
pub fn show_tier(page: &Page, row: i32, pill: &str) {
    page.click_control(pill);
    page.ui().global::<TierTableModel>().invoke_select_tier(row);
    page.wait_ms(300);
    assert!(
        page.ui().global::<ManipulateModel>().get_handles_visible(),
        "row {row} has no handles"
    );
}

/// The center-point design on the Solid view with one tier's handles up.
fn start(page: &Page, row: i32, pill: &str) {
    open(page, &center_points(41.0));
    solid_tab(page);
    show_tier(page, row, pill);
}

/// The point `travel` pixels past `tip`, away from the handles' anchor.
fn past(page: &Page, tip: (f32, f32), travel: f32) -> (f32, f32) {
    let anchor = page.handle_anchor();
    let (dx, dy) = (tip.0 - anchor.0, tip.1 - anchor.1);
    let step = travel / dx.hypot(dy).max(1.0);
    (dx.mul_add(step, tip.0), dy.mul_add(step, tip.1))
}

/// What a gesture may leave behind.
#[derive(Debug, PartialEq)]
struct Marks {
    design: String,
    rows: Vec<(String, String)>,
    can_undo: bool,
    dirty: bool,
    toasts: usize,
}

fn marks(page: &Page) -> Marks {
    let app = page.ui().global::<AppModel>();
    Marks {
        design: design_text(page),
        rows: rows(page),
        can_undo: app.get_can_undo(),
        dirty: app.get_is_dirty(),
        toasts: page.toasts().len(),
    }
}

fn last_toast(page: &Page) -> String {
    page.toasts()
        .pop()
        .map_or_else(String::new, |toast| toast.message)
}

fn dragging(page: &Page) -> bool {
    page.ui().global::<ManipulateModel>().get_dragging()
}

fn hint(page: &Page) -> String {
    page.ui()
        .global::<ManipulateModel>()
        .get_hint_text()
        .to_string()
}

/// Holds the angle handle and pulls it 25 pixels; the value reaches the design.
fn hold_an_angle_pull(page: &Page) -> ((f32, f32), (f32, f32)) {
    let tip = page.angle_tip();
    let far = past(page, tip, 25.0);
    let before = design_text(page);
    page.hold_at(tip);
    assert!(dragging(page), "the angle handle is grabbed");
    page.drag_to(far);
    assert_ne!(design_text(page), before, "the pull changes the angle");
    (tip, far)
}

/// Rule 1. Fails when a click, or a wobble inside the dead zone, on the depth handle of a
/// meet tier pins the tier or leaves an undo step. The real pull is the control.
#[test]
fn a_click_or_wobble_on_a_meet_tiers_depth_handle_changes_nothing() {
    Browser::new().page(|page| {
        start(page, MEET_ROW, "Bottom");
        let before = marks(page);
        let tip = page.depth_tip();
        page.hold_at(tip);
        assert_eq!(
            page.ui().global::<ManipulateModel>().get_hovered_handle(),
            1,
            "the depth handle is grabbed"
        );
        page.release_at(tip);
        assert_eq!(marks(page), before, "a click");

        let wobble = past(page, tip, 1.0);
        page.hold_at(tip);
        page.drag_to(wobble);
        page.release_at(wobble);
        assert_eq!(marks(page), before, "a wobble");

        let pulled = past(page, tip, 40.0);
        page.hold_at(tip);
        page.drag_to(pulled);
        page.release_at(pulled);
        assert_ne!(design_text(page), before.design, "a pull pins the tier");
    });
}

/// Rule 2, angle. Fails when a drag that comes back to its start leaves an undo step, a
/// message or the unsaved mark, or when the form, table or picture do not show the start.
#[test]
fn an_angle_drag_that_comes_back_leaves_nothing_behind() {
    Browser::new().page(|page| {
        start(page, PINNED_ROW, "Top");
        let before = marks(page);
        let form = page.ui().global::<InspectorModel>();
        let angle = form.get_tier_angle();
        assert_eq!(angle.as_str(), "34.5");
        let (tip, _) = hold_an_angle_pull(page);
        assert_ne!(form.get_tier_angle(), angle);
        page.drag_to(tip);
        page.release_at(tip);
        page.wait_ms(300);
        page.workers().finish_solves();
        page.wait_ms(300);
        assert_eq!(marks(page), before);
        assert_eq!(form.get_tier_angle(), angle);
        let back = page.angle_tip();
        assert!(
            (back.0 - tip.0).hypot(back.1 - tip.1) < 0.5,
            "the picture shows the start: {back:?} against {tip:?}"
        );
    });
}

/// Rule 2, index. Fails when turning the index wheel out and back leaves a step, a message
/// or the unsaved mark.
#[test]
fn an_index_drag_that_comes_back_leaves_nothing_behind() {
    Browser::new().page(|page| {
        start(page, PINNED_ROW, "Top");
        let before = marks(page);
        let form = page.ui().global::<InspectorModel>();
        let indices = form.get_tier_indices();
        let tip = page.index_tip();
        let far = past(page, tip, 80.0);
        page.hold_at(tip);
        assert!(dragging(page), "the index handle is grabbed");
        page.drag_to(far);
        assert_ne!(design_text(page), before.design, "the pull turns the tier");
        page.drag_to(tip);
        page.release_at(tip);
        page.wait_ms(300);
        page.workers().finish_solves();
        page.wait_ms(300);
        assert_eq!(marks(page), before);
        assert_eq!(form.get_tier_indices(), indices);
    });
}

/// Rule 3. Fails when the hint shows the value the pointer asked for although the design
/// refused it (a follower would leave 0 to 90 degrees), when it does not say why, or when a
/// message pops up while the pointer is still down (the release tells it, once).
#[test]
fn a_refused_value_is_not_in_the_hint() {
    Browser::new().page(|page| {
        page.open_template("Simple Teaching Design");
        page.wait_ms(300);
        page.workers().finish_solves();
        page.ui().global::<TierTableModel>().invoke_generate_steps(
            "Step".into(),
            "30".into(),
            "4".into(),
            "3".into(),
            "0:12:96".into(),
            "".into(),
            true,
        );
        page.wait_ms(300);
        page.workers().finish_solves();
        solid_tab(page);
        let first = page
            .ui()
            .global::<TierTableModel>()
            .get_rows()
            .iter()
            .position(|row| row.name == "Step1")
            .expect("the first rung");
        show_tier(page, i32::try_from(first).expect("a small table"), "Top");
        let angle = || {
            let app = page.app();
            let state = app.design.as_ref().expect("a design is open");
            state.session.design.tiers[first].angle_deg
        };
        let start_angle = angle();
        let tip = page.angle_tip();
        let (small, far) = (past(page, tip, 10.0), past(page, tip, 4000.0));
        page.hold_at(tip);
        page.drag_to(small);
        assert_ne!(angle(), start_angle, "the small pull applies");
        page.drag_to(far);
        let toasts = page.toasts();
        assert!(toasts.iter().all(|toast| toast.kind != "error"), "{toasts:?}");
        let expected = format!("Step1 -> {:.1} deg", angle());
        let said = hint(page);
        assert!(said.starts_with(&expected), "{said}");
        let (_, reason) = said.split_once(". ").expect("the hint says why");
        assert!(!reason.is_empty(), "{said}");
        page.press("Escape");
    });
}

/// Rule 3, release. Fails when the message of a drag released on a refused value loses what
/// the drag did or why the last value was refused.
#[test]
fn a_release_on_a_refused_value_tells_what_was_set_and_why_not_more() {
    Browser::new().page(|page| {
        page.open_template("Simple Teaching Design");
        page.wait_ms(300);
        page.workers().finish_solves();
        page.ui().global::<TierTableModel>().invoke_generate_steps(
            "Step".into(),
            "30".into(),
            "4".into(),
            "3".into(),
            "0:12:96".into(),
            "".into(),
            true,
        );
        page.wait_ms(300);
        page.workers().finish_solves();
        solid_tab(page);
        let first = page
            .ui()
            .global::<TierTableModel>()
            .get_rows()
            .iter()
            .position(|row| row.name == "Step1")
            .expect("the first rung");
        show_tier(page, i32::try_from(first).expect("a small table"), "Top");
        let tip = page.angle_tip();
        let (small, far) = (past(page, tip, 10.0), past(page, tip, 4000.0));
        page.hold_at(tip);
        page.drag_to(small);
        page.drag_to(far);
        page.release_at(far);
        let said = page.toasts().last().cloned().expect("the release is told");
        assert_eq!(said.kind, "error", "{}", said.message);
        assert!(
            said.message.starts_with("Set Step1 to "),
            "{}",
            said.message
        );
        let (_, reason) = said
            .message
            .split_once(" deg. Undo restores the old angle. ")
            .expect("what was set, then why not more");
        assert!(!reason.is_empty(), "{}", said.message);
    });
}

/// Rule 4, next value. Fails when a drag keeps writing over an edit that is not its own.
#[test]
fn a_foreign_edit_stops_the_drag_at_the_next_value() {
    Browser::new().page(|page| {
        start(page, PINNED_ROW, "Top");
        let before = design_text(page);
        let (tip, far) = hold_an_angle_pull(page);
        page.ui().global::<AppModel>().invoke_undo();
        page.wait_ms(100);
        let further = past(page, tip, 45.0);
        assert_ne!(further, far);
        page.drag_to(further);
        assert!(!dragging(page));
        assert_eq!(last_toast(page), MOVED);
        assert_eq!(design_text(page), before);
        page.release_at(further);
    });
}

/// Rule 4, release. Fails when a release with nothing new to apply ends the gesture as if
/// the design were still its own.
#[test]
fn a_foreign_edit_is_reported_at_a_release_with_nothing_new() {
    Browser::new().page(|page| {
        start(page, PINNED_ROW, "Top");
        let before = design_text(page);
        let (_, far) = hold_an_angle_pull(page);
        page.ui().global::<AppModel>().invoke_undo();
        page.wait_ms(100);
        page.release_at(far);
        assert!(!dragging(page));
        assert_eq!(last_toast(page), MOVED);
        assert_eq!(design_text(page), before);
    });
}

/// Rule 5. Fails when a drag that was held while another design came in (Open, New) writes
/// its value into it.
#[test]
fn a_design_opened_or_created_mid_drag_is_left_alone() {
    for way in ["open", "new"] {
        Browser::new().page(|page| {
            start(page, PINNED_ROW, "Top");
            let old = design_text(page);
            let tip = page.angle_tip();
            let far = past(page, tip, 25.0);
            page.hold_at(tip);
            assert!(dragging(page));
            if way == "open" {
                page.open_design(&center_points(50.0));
            } else {
                page.press("Alt+N");
                page.ui().global::<NewDesignModel>().invoke_create();
            }
            page.wait_ms(300);
            page.workers().finish_solves();
            page.wait_ms(300);
            let new = design_text(page);
            assert_ne!(new, old, "{way}: another design is open");
            page.drag_to(far);
            page.release_at(far);
            assert_eq!(last_toast(page), OTHER_DESIGN, "{way}");
            assert!(!dragging(page), "{way}");
            assert_eq!(design_text(page), new, "{way}");
            assert!(!page.ui().global::<AppModel>().get_can_undo(), "{way}");
        });
    }
}

/// Draws a slice line across the middle of the Solid view with the Slice tool.
pub fn slice_a_line(page: &Page) {
    page.click_control("Slice");
    let (_, _, width, height) = page.rect_of_id("SolidView::touch");
    let from = page.view_point((width * 0.4, height * 0.5));
    let to = page.view_point((width * 0.65, height * 0.55));
    page.hold_at(from);
    page.drag_to(to);
    page.release_at(to);
    page.wait_ms(300);
}

/// Rule 6. Fails when a drag of the provisional Slice tier stops on its own steps (which
/// are in no history), or goes on after another document is opened.
#[test]
fn a_provisional_drag_stops_on_another_document_and_not_on_its_own_steps() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        solid_tab(page);
        page.click_control("Top");
        slice_a_line(page);
        let tools = page.ui().global::<ManipulateModel>();
        assert!(tools.get_provisional_active());
        assert!(tools.get_handles_visible());

        let tip = page.angle_tip();
        page.hold_at(tip);
        assert!(dragging(page));
        page.drag_to(past(page, tip, 20.0));
        page.drag_to(past(page, tip, 35.0));
        assert!(dragging(page), "its own steps do not stop it");

        page.open_design(&center_points(50.0));
        page.wait_ms(300);
        page.workers().finish_solves();
        page.wait_ms(300);
        let new = design_text(page);
        let further = past(page, tip, 50.0);
        page.drag_to(further);
        page.release_at(further);
        assert!(!dragging(page));
        assert!(!tools.get_provisional_active());
        assert_eq!(design_text(page), new);
        assert!(!page.ui().global::<AppModel>().get_can_undo());
    });
}

/// Changes the symmetry order, an edit after which this design's masts are only known once
/// the Worker has solved it (its tiers have targets). Nothing is computed yet.
fn make_the_solve_stale(page: &Page) {
    let settings = page.ui().global::<DesignSettingsModel>();
    settings.set_symmetry_order_text("2".into());
    settings.invoke_apply_symmetry();
    page.wait_ms(300);
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    assert_eq!(state.session.design.meta.symmetry_order, 2);
}

/// Rule 7. Fails when a depth drag starts from the masts of an earlier solve.
#[test]
fn a_depth_drag_waits_for_a_solve_of_this_design() {
    Browser::new().page(|page| {
        start(page, PINNED_ROW, "Top");
        // From straight above, this facet's depth handle reaches past the edge of the view:
        // the wheel zooms out, as a cutter would to get hold of it.
        let (left, top, width, height) = page.rect_of_id("SolidView::touch");
        page.scroll(
            width.mul_add(0.5, left),
            height.mul_add(0.5, top),
            0.0,
            -1000.0,
        );
        assert!(
            page.depth_tip().1 < top + height,
            "the handle is in the view"
        );
        make_the_solve_stale(page);
        let before = design_text(page);
        let tip = page.depth_tip();
        page.hold_at(tip);
        assert!(!dragging(page));
        assert_eq!(hint(page), NEEDS_SOLVE);
        page.release_at(tip);
        assert_eq!(design_text(page), before);

        page.workers().finish_solves();
        page.wait_ms(500);
        page.hold_at(page.depth_tip());
        assert!(dragging(page), "current masts start the drag");
        page.press("Escape");
    });
}

/// Rule 8, restored. Fails when Escape leaves the dragged value, an undo step or the
/// unsaved mark; and when Escape on a handle that applied nothing says or changes anything.
#[test]
fn escape_restores_and_says_nothing_when_nothing_was_applied() {
    Browser::new().page(|page| {
        start(page, PINNED_ROW, "Top");
        let before = marks(page);
        let tip = page.angle_tip();
        page.hold_at(tip);
        page.press("Escape");
        page.release_at(tip);
        assert_eq!(marks(page), before, "nothing applied");

        let (_, far) = hold_an_angle_pull(page);
        page.press("Escape");
        assert!(!dragging(page));
        assert_eq!(last_toast(page), CANCELLED);
        assert_eq!(design_text(page), before.design);
        assert!(!page.ui().global::<AppModel>().get_can_undo());
        page.release_at(far);
    });
}

/// Rule 8, skipped. Fails when Escape after a foreign edit undoes a step that is not the
/// drag's: here the angle typed before the drag.
#[test]
fn escape_after_a_foreign_edit_undoes_nothing() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        type_pavilion_angle(page, "41.5");
        page.workers().finish_solves();
        page.wait_ms(300);
        solid_tab(page);
        show_tier(page, PINNED_ROW, "Top");
        let typed = design_text(page);
        let (_, far) = hold_an_angle_pull(page);
        page.ui().global::<AppModel>().invoke_undo();
        page.wait_ms(100);
        assert_eq!(design_text(page), typed, "the drag's step is undone");
        page.press("Escape");
        assert_eq!(last_toast(page), CANCEL_SKIPPED);
        assert_eq!(design_text(page), typed);
        assert!(page.ui().global::<AppModel>().get_can_undo());
        page.release_at(far);
    });
}

/// Rule 9. Fails when a Crystal Axis drag of the lesson's drag step goes on after a foreign
/// edit, or is credited. The normal drag, Escape and a replaced document are in
/// `axis_overlay`.
#[test]
fn a_foreign_edit_stops_the_crystal_axis_drag_without_credit() {
    Browser::new().page(|page| {
        let guide = page.ui().global::<GuideModel>();
        guide.invoke_start_guide("materials-set-crystal-axis".into());
        page.wait_ms(500);
        page.workers().finish_solves();
        guide.invoke_next();
        page.wait_ms(300);
        let stone = page.ui().global::<StoneModel>();
        let sapphire = stone
            .get_material_options()
            .iter()
            .position(|entry| entry == "Sapphire")
            .expect("Sapphire is offered");
        stone.invoke_material_picked(i32::try_from(sapphire).expect("a short list"));
        page.wait_ms(2000);
        page.workers().finish_solves();
        solid_tab(page);
        page.click_control("Crystal Axis");
        page.wait_ms(2000);
        assert_eq!(guide.get_step_index(), 3, "drag the handle");

        let axis = page.ui().global::<CrystalAxisModel>();
        let line = axis.get_axis_line();
        let tip = page.view_point((line.x1, line.y1));
        let before = design_text(page);
        page.hold_at(tip);
        assert!(axis.get_dragging());
        page.drag_to((tip.0 + 40.0, tip.1 + 25.0));
        assert_ne!(design_text(page), before);
        page.ui().global::<AppModel>().invoke_undo();
        page.wait_ms(100);
        page.drag_to((tip.0 + 60.0, tip.1 + 40.0));
        assert!(!axis.get_dragging());
        assert_eq!(last_toast(page), MOVED);
        assert_eq!(design_text(page), before);
        page.release_at((tip.0 + 60.0, tip.1 + 40.0));
        assert!(
            page.lesson_events()
                .iter()
                .all(|event| event != CRYSTAL_AXIS_DRAGGED)
        );
    });
}

/// Rule 10. Fails when a Slice started over the masts of an earlier solve chains from them
/// and previews a stone that is not this design's. A current solve is the control.
#[test]
fn a_slice_over_an_older_solve_does_not_chain_from_it() {
    for stale in [false, true] {
        Browser::new().page(|page| {
            open(page, &center_points(41.0));
            solid_tab(page);
            page.click_control("Top");
            if stale {
                make_the_solve_stale(page);
            }
            slice_a_line(page);
            if stale {
                assert_eq!(hint(page), TOO_LARGE);
            } else {
                assert!(
                    page.ui()
                        .global::<ManipulateModel>()
                        .get_provisional_active()
                );
                assert_ne!(hint(page), TOO_LARGE);
            }
        });
    }
}
