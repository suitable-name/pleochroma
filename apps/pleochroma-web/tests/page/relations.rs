//! Linked ladders through the real controls, and a tier whose angle follows a relation on the
//! Solid view.

use pleochroma_web::{
    AppModel, InspectorModel, ManipulateModel, TierTableModel,
    harness::{Browser, Page},
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{center_points, center_points_design, design_text, file_text, open},
    drags::{show_tier, solid_tab},
};

/// Opens the teaching design in Advanced and fills the ladder generator for the rungs
/// `Step1..Step3` from 30 degrees in steps of 4, without pressing Generate.
pub fn fill_ladder(page: &Page) {
    page.click("Advanced Interface");
    page.open_template("Simple Teaching Design");
    page.wait_ms(300);
    page.workers().finish_solves();
    page.click("Steps / Mirror");
    for (field, text) in [
        ("Name", "Step"),
        ("start\u{b0}", "30"),
        ("step\u{b0}", "4"),
        ("N", "3"),
        ("indices", "0:12:96"),
    ] {
        page.click_control(field);
        page.type_text(text);
    }
}

pub fn generate(page: &Page) {
    page.click("Generate");
    page.wait_ms(300);
    page.workers().finish_solves();
    page.wait_ms(300);
}

/// The table position and the angle text of the tier called `name`.
fn tier_row(page: &Page, name: &str) -> (usize, String) {
    page.ui()
        .global::<TierTableModel>()
        .get_rows()
        .iter()
        .enumerate()
        .find(|(_, row)| row.name == name)
        .map_or_else(
            || panic!("no row is named {name}"),
            |(at, row)| (at, row.angle_deg.to_string()),
        )
}

/// The relation the document holds for the tier called `name`.
pub fn relation_of(page: &Page, name: &str) -> Option<String> {
    let (at, _) = tier_row(page, name);
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.design.relation_text(at)
}

pub fn select(page: &Page, name: &str) {
    let (at, _) = tier_row(page, name);
    let at = i32::try_from(at).expect("a small table");
    page.ui().global::<TierTableModel>().invoke_select_tier(at);
    page.wait_ms(300);
}

fn last_toast(page: &Page) -> String {
    page.toasts()
        .pop()
        .map_or_else(String::new, |toast| toast.message)
}

fn remove_relation(page: &Page) {
    page.scroll_into_view("Remove Relation");
    page.click("Remove Relation");
    page.wait_ms(300);
}

/// Fails when Generate drops the Keep Linked switch, when the Tier form is seeded
/// with a plain angle (Save Tier would then end the relation), when Remove Relation clears
/// another row, and when it overwrites a form the cutter is typing in.
#[test]
fn a_linked_ladder_survives_save_tier_and_remove_relation_keeps_the_angle() {
    Browser::new().page(|page| {
        fill_ladder(page);
        page.click_control("Keep Linked");
        assert!(page.ui().global::<TierTableModel>().get_steps_linked());
        generate(page);
        assert_eq!(last_toast(page), "Generated 3 tiers, linked to the first.");
        assert_eq!(relation_of(page, "Step1"), None);
        assert_eq!(relation_of(page, "Step2").as_deref(), Some("Step1 + 4"));
        assert_eq!(relation_of(page, "Step3").as_deref(), Some("Step1 + 8"));
        for (name, angle) in [("Step1", "30.00"), ("Step2", "34.00"), ("Step3", "38.00")] {
            assert_eq!(tier_row(page, name).1, angle);
        }

        select(page, "Step2");
        let form = page.ui().global::<InspectorModel>();
        assert_eq!(form.get_tier_angle().as_str(), "=Step1 + 4");
        assert_eq!(
            form.get_loaded_relation_note().as_str(),
            "Follows a relation. The angle is now 34.00\u{b0}."
        );

        // An unrelated field saved through the form leaves the relation alone.
        form.set_tier_name("Middle".into());
        page.click("Save Tier");
        page.wait_ms(300);
        page.workers().finish_solves();
        page.wait_ms(300);
        assert_eq!(relation_of(page, "Middle").as_deref(), Some("Step1 + 4"));
        let linked = design_text(page);

        // Clean form: it takes the plain angle the tier keeps.
        remove_relation(page);
        assert_eq!(
            last_toast(page),
            "Middle no longer follows a relation. It keeps its angle."
        );
        assert_eq!(relation_of(page, "Middle"), None);
        assert_eq!(relation_of(page, "Step3").as_deref(), Some("Step1 + 8"));
        assert_eq!(tier_row(page, "Middle").1, "34.00");
        assert_eq!(form.get_tier_angle().as_str(), "34");
        assert!(!page.has("Remove Relation"));

        page.ui().global::<AppModel>().invoke_undo();
        page.wait_ms(300);
        assert_eq!(design_text(page), linked);
        assert_eq!(relation_of(page, "Middle").as_deref(), Some("Step1 + 4"));

        // Changed form: it is saved first.
        select(page, "Middle");
        form.set_tier_name("Draft".into());
        page.wait_ms(100);
        remove_relation(page);
        assert_eq!(relation_of(page, "Draft"), None);
        assert_eq!(form.get_tier_name().as_str(), "Draft");
    });
}

/// The control. Fails when a ladder generated with Keep Linked off links its rungs or
/// offers Remove Relation.
#[test]
fn an_unticked_ladder_has_three_independent_angles() {
    Browser::new().page(|page| {
        fill_ladder(page);
        assert!(!page.ui().global::<TierTableModel>().get_steps_linked());
        generate(page);
        assert_eq!(last_toast(page), "Generated 3 tiers.");
        for (name, angle) in [("Step1", "30.00"), ("Step2", "34.00"), ("Step3", "38.00")] {
            assert_eq!(relation_of(page, name), None);
            assert_eq!(tier_row(page, name).1, angle);
        }
        select(page, "Step2");
        assert_eq!(
            page.ui()
                .global::<InspectorModel>()
                .get_tier_angle()
                .as_str(),
            "34"
        );
        assert!(!page.has("Remove Relation"));
    });
}

/// Fails when the Name field of a new tier does not ask for the margin bar again: the typed
/// pavilion name moves the angle from the crown side to the pavilion side.
#[test]
fn a_typed_name_moves_the_bar_to_the_pavilion() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        page.open_template("Simple Teaching Design");
        page.wait_ms(300);
        page.workers().finish_solves();
        let form = page.ui().global::<InspectorModel>();
        form.invoke_new_tier();
        page.wait_ms(300);
        form.set_tier_angle("41.5".into());
        form.invoke_angle_edited();
        assert!(form.get_angle_margin_is_estimate());
        assert!(!form.get_angle_margin_text().is_empty());

        page.click_control("Name");
        page.type_text("P9");
        assert!(!form.get_angle_margin_is_estimate());
        assert!(!form.get_angle_margin_text().is_empty());
    });
}

/// The center-point design with the second pavilion tier following the first (`P1 + 1`).
fn driven_design() -> String {
    let mut design = center_points_design(41.0);
    let relation = design.parse_relation("P1 + 1").expect("the relation reads");
    design.tier_relations.insert(design.tier_ids[2], relation);
    file_text(&design)
}

/// The top view looks straight at the table (row 4), so its depth handle cannot be dragged.
/// Fails when it is drawn all the same, or grabbed. The pavilion tier beside it is the
/// control.
#[test]
fn a_facet_seen_head_on_has_no_depth_handle_on_the_stone() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        solid_tab(page);
        show_tier(page, 1, "Bottom");
        let tools = page.ui().global::<ManipulateModel>();
        assert!(tools.get_depth_visible());
        let letters = page.count("D");

        show_tier(page, 4, "Top");
        assert!(!tools.get_depth_visible());
        assert!(tools.get_angle_visible(), "the angle handle stays");
        assert_eq!(page.count("D") + 1, letters, "the D marker is not drawn");
        let before = design_text(page);
        let tip = page.depth_tip();
        page.hold_at(tip);
        assert!(!tools.get_dragging());
        page.drag_to((tip.0 + 40.0, tip.1));
        page.release_at((tip.0 + 40.0, tip.1));
        assert_eq!(design_text(page), before);
    });
}

/// Fails when a tier that follows a relation still has an angle handle drawn or grabbable,
/// or gets no reason for the missing one. The free tier beside it is the control.
#[test]
fn a_tier_that_follows_a_relation_has_no_angle_handle_on_the_stone() {
    Browser::new().page(|page| {
        open(page, &driven_design());
        solid_tab(page);
        show_tier(page, 2, "Bottom");
        let tools = page.ui().global::<ManipulateModel>();
        assert!(!tools.get_angle_visible());
        assert_eq!(
            tools.get_hint_text().as_str(),
            "P2 follows a relation (P2 = P1 + 1), so it has no angle handle. Tilt the tier \
             it follows, or edit the relation in the Tier form."
        );
        let before = design_text(page);
        let tip = page.angle_tip();
        page.hold_at(tip);
        assert!(!tools.get_dragging());
        page.drag_to((tip.0, tip.1 - 40.0));
        page.release_at((tip.0, tip.1 - 40.0));
        assert_eq!(design_text(page), before);

        show_tier(page, 1, "Bottom");
        assert!(tools.get_angle_visible());
        page.hold_at(page.angle_tip());
        assert!(tools.get_dragging(), "a free tier's angle tip is grabbed");
        page.press("Escape");
        assert!(!tools.get_dragging());
    });
}
