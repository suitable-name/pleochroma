//! Typed text counts for every action: the saved file, the question before a design goes and
//! the guard before the page is left.

use pleochroma_cut_core::native::{LoadedDesign, design_from_str};
use pleochroma_web::{
    AppModel, ConfirmModel, DesignSettingsModel, InspectorModel, StoneModel, TierTableModel,
    harness::{Browser, Page},
};
use slint::ComponentHandle;

use crate::{
    designs::{
        center_points, center_points_design, design_text, file_text, open, type_pavilion_angle,
    },
    document_material::{download, text_of},
};

/// The row of the first pavilion tier.
const P1: usize = 1;
/// The inspector tabs.
const TIER_TAB: i32 = 0;
const PREFORM_TAB: i32 = 1;
const STONE_TAB: i32 = 5;

/// A fresh page in the Advanced interface with `design` open and P1 selected on the Tier tab.
fn with_design(design: &str, run: impl FnOnce(&Page) + Send) {
    Browser::new().page(|page| {
        page.resize(1600, 2400);
        page.click("Advanced Interface");
        open(page, design);
        select(page, P1);
        show_tab(page, TIER_TAB);
        run(page);
    });
}

fn with_teaching_design(run: impl FnOnce(&Page) + Send) {
    with_design(&center_points(41.0), run);
}

fn select(page: &Page, row: usize) {
    let row = i32::try_from(row).expect("a small table");
    page.ui().global::<TierTableModel>().invoke_select_tier(row);
    page.wait_ms(300);
}

fn show_tab(page: &Page, tab: i32) {
    page.show_inspector_tab(tab);
    page.settle();
}

/// Clicks the Tier tab's Angle field and replaces its text, without Enter.
fn type_angle_field(page: &Page, text: &str) {
    page.click_id("TierFormTab::angle-edit");
    page.press("Ctrl+A");
    page.type_text(text);
}

/// Opens P1's angle cell and types, without Enter.
fn type_angle_cell(page: &Page, text: &str) {
    page.double_click_nth_id("TierTableRow::angle-cell", P1);
    page.type_text(text);
}

fn type_control(page: &Page, label: &str, text: &str) {
    page.click_control(label);
    page.press("Ctrl+A");
    page.type_text(text);
}

/// The file Ctrl+S downloads.
fn saved(page: &Page) -> LoadedDesign {
    let text = text_of(&download(page, || page.press("Ctrl+S")));
    design_from_str(&text).expect("a readable design file")
}

fn angle(page: &Page, row: usize) -> f64 {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.design.tiers[row].angle_deg
}

fn assert_angle(found: f64, wanted: f64) {
    assert!((found - wanted).abs() < 1e-9, "{found} is not {wanted}");
}

fn undo_steps(page: &Page) -> usize {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.history().len_undo()
}

fn tier_count(page: &Page) -> usize {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.design.tiers.len()
}

fn is_dirty(page: &Page) -> bool {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.is_dirty()
}

fn has_error_toast(page: &Page) -> bool {
    page.toasts().iter().any(|toast| toast.kind == "error")
}

#[test]
fn what_is_typed_in_the_tier_tab_is_in_the_saved_file() {
    // (a) The Angle field.
    with_teaching_design(|page| {
        type_angle_field(page, "43");
        assert_angle(saved(page).design.tiers[P1].angle_deg, -43.0);
        assert!(!is_dirty(page));
        assert_eq!(undo_steps(page), 1);
    });
    // (b) The angle cell.
    with_teaching_design(|page| {
        type_angle_cell(page, "43");
        assert_angle(saved(page).design.tiers[P1].angle_deg, -43.0);
        assert!(!is_dirty(page));
        assert_eq!(undo_steps(page), 1);
    });
    // (c) A note goes to the tier it was typed for.
    with_teaching_design(|page| {
        let model = page.ui().global::<InspectorModel>();
        model.set_note_text("check".into());
        model.invoke_note_typed("check".into());
        select(page, P1 + 1);
        {
            let app = page.app();
            let state = app.design.as_ref().expect("a design is open");
            assert_eq!(state.session.design.tier_note(P1), Some("check"));
            assert_eq!(state.session.design.tier_note(P1 + 1), None);
        }
        assert_eq!(model.get_note_text(), "");
    });
    // (d) A refused text stops the save.
    with_teaching_design(|page| {
        let before = design_text(page);
        type_angle_field(page, "abc");
        let downloads = page.downloads().len();
        page.press("Ctrl+S");
        page.wait_ms(300);
        assert_eq!(page.downloads().len(), downloads);
        assert!(has_error_toast(page));
        assert_eq!(page.ui().global::<InspectorModel>().get_tier_angle(), "abc");
        assert_eq!(design_text(page), before);
    });
    // (e) An action on the tiers takes the form first, in its own undo step.
    with_teaching_design(|page| {
        type_angle_field(page, "43");
        let count = tier_count(page);
        page.ui()
            .global::<TierTableModel>()
            .invoke_duplicate_tier(2);
        page.wait_ms(300);
        assert_angle(angle(page, P1), -43.0);
        assert_eq!(tier_count(page), count + 1);
        page.ui().global::<AppModel>().invoke_undo();
        page.wait_ms(300);
        assert_eq!(tier_count(page), count);
        page.ui().global::<AppModel>().invoke_undo();
        page.wait_ms(300);
        assert_angle(angle(page, P1), -41.0);
    });
    // (f) A waiting nudge.
    with_teaching_design(|page| {
        page.ui().global::<TierTableModel>().invoke_nudge(1, 0.1);
        assert!((saved(page).design.tiers[P1].angle_deg + 41.1).abs() < 1e-6);
    });
    // (g) A new tier's form is a proposal of its own.
    with_teaching_design(|page| {
        let count = tier_count(page);
        let model = page.ui().global::<InspectorModel>();
        model.invoke_new_tier();
        page.wait_ms(300);
        model.set_tier_name("P9".into());
        assert_eq!(saved(page).design.tiers.len(), count);
        assert_eq!(model.get_tier_name(), "P9");
    });
    // (h) Another tab does not save the form.
    with_teaching_design(|page| {
        let before = design_text(page);
        type_angle_field(page, "43");
        show_tab(page, PREFORM_TAB);
        show_tab(page, TIER_TAB);
        assert_eq!(design_text(page), before);
        assert_eq!(page.ui().global::<InspectorModel>().get_tier_angle(), "43");
    });
}

#[test]
fn a_typed_width_and_title_are_in_the_saved_file() {
    // (a) The Preform tab's width.
    with_teaching_design(|page| {
        show_tab(page, PREFORM_TAB);
        type_control(page, "Girdle Width (mm)", "8");
        assert_eq!(saved(page).design.girdle_diameter_mm, Some(8.0));
        assert_eq!(undo_steps(page), 1);
        assert!(!page.has("Apply Yield Inputs *"));
    });
    // (b) The Stone tab's width.
    with_teaching_design(|page| {
        show_tab(page, STONE_TAB);
        type_control(page, "Girdle Width in Millimeters", "8");
        assert_eq!(saved(page).design.girdle_diameter_mm, Some(8.0));
        assert_eq!(undo_steps(page), 1);
    });
    // (c) A refused width stops the save.
    with_teaching_design(|page| {
        show_tab(page, PREFORM_TAB);
        type_control(page, "Girdle Width (mm)", "x");
        let downloads = page.downloads().len();
        page.press("Ctrl+S");
        page.wait_ms(300);
        assert_eq!(page.downloads().len(), downloads);
        assert!(has_error_toast(page));
        assert_eq!(
            page.ui().global::<InspectorModel>().get_girdle_diameter_mm(),
            "x"
        );
    });
    // (d) Save Design over the open dialog.
    with_teaching_design(|page| {
        let settings = page.ui().global::<DesignSettingsModel>();
        settings.set_open(true);
        page.settle();
        settings.set_title("Star".into());
        let text = text_of(&download(page, || {
            page.ui().global::<AppModel>().invoke_save_design();
            page.settle();
        }));
        let loaded = design_from_str(&text).expect("a readable design file");
        assert_eq!(loaded.design.meta.headers.first().map(String::as_str), Some("Star"));
        assert_eq!(undo_steps(page), 1);
    });
    // (e) Closing the dialog applies what was typed.
    with_teaching_design(|page| {
        let settings = page.ui().global::<DesignSettingsModel>();
        settings.set_open(true);
        page.settle();
        settings.set_title("Star".into());
        page.press("Escape");
        page.wait_ms(300);
        assert!(!settings.get_open());
        let app = page.app();
        let state = app.design.as_ref().expect("a design is open");
        assert_eq!(
            state.session.design.meta.headers.first().map(String::as_str),
            Some("Star")
        );
        assert_eq!(state.session.history().len_undo(), 1);
    });
    // (f) A printed figure, without a success message.
    with_teaching_design(|page| {
        let settings = page.ui().global::<DesignSettingsModel>();
        settings.set_open(true);
        page.settle();
        settings.set_printed_lw("1.2".into());
        // Opening the design said so; closing the dialog must add no success message.
        let successes = || page.toasts().iter().filter(|toast| toast.kind == "success").count();
        let before = successes();
        page.press("Escape");
        page.wait_ms(300);
        assert_eq!(successes(), before, "{:?}", page.toasts());
        {
            let app = page.app();
            let state = app.design.as_ref().expect("a design is open");
            let lw = state.session.printed_proportions().and_then(|p| p.lw);
            assert_eq!(lw, Some(1.2));
        }
        let text = text_of(&download(page, || page.press("Ctrl+S")));
        assert!(text.contains("1.2"), "{text}");
    });
    // (g) Visiting the width field never rounds it.
    let mut design = center_points_design(41.0);
    design.girdle_diameter_mm = Some(7.123_456);
    with_design(&file_text(&design), |page| {
        show_tab(page, STONE_TAB);
        assert!(page.ui().global::<StoneModel>().get_design_color().alpha() > 0);
        page.click_control("Girdle Width in Millimeters");
        page.press("Tab");
        let app = page.app();
        let state = app.design.as_ref().expect("a design is open");
        assert_eq!(
            state.session.design.girdle_diameter_mm.map(f64::to_bits),
            Some(7.123_456_f64.to_bits())
        );
        assert_eq!(state.session.history().len_undo(), 0);
    });
}

fn message(page: &Page) -> String {
    page.ui().global::<ConfirmModel>().get_message().to_string()
}

fn asks(page: &Page) -> bool {
    page.ui().global::<ConfirmModel>().get_open()
}

/// Asserts the question about a form alone: its sentence and no Save button.
fn assert_form_question(page: &Page, sentence: &str) {
    assert!(asks(page));
    assert_eq!(page.ui().global::<ConfirmModel>().get_primary_label(), "");
    assert_eq!(message(page), format!("{sentence} Go on without it?"));
}

fn fill_preform(page: &Page) {
    let model = page.ui().global::<InspectorModel>();
    model.set_preform_half_width("2".into());
    model.set_preform_pending(true);
}

fn start_new_tier(page: &Page) {
    let model = page.ui().global::<InspectorModel>();
    model.invoke_new_tier();
    page.wait_ms(300);
    model.set_tier_name("P9".into());
}

fn open_other(page: &Page) {
    page.open_design(&center_points(39.0));
    page.wait_ms(300);
}

#[test]
fn opening_a_design_asks_about_a_filled_form() {
    use pleochroma_editor::unapplied::{NEW_TIER, PREFORM, SCHEDULE};

    // (a) Nothing filled in.
    with_teaching_design(|page| {
        open_other(page);
        assert!(!asks(page));
        assert_angle(angle(page, P1), -39.0);
    });
    // (b) The Preform tab.
    with_teaching_design(|page| {
        fill_preform(page);
        open_other(page);
        assert_form_question(page, PREFORM);
    });
    // (c) A new tier's form, cancelled and then discarded.
    with_teaching_design(|page| {
        start_new_tier(page);
        open_other(page);
        assert_form_question(page, NEW_TIER);
        page.press("Escape");
        assert!(!asks(page));
        assert_angle(angle(page, P1), -41.0);
        let model = page.ui().global::<InspectorModel>();
        assert_eq!(model.get_tier_name(), "P9");
        open_other(page);
        page.click("Discard");
        page.wait_ms(300);
        assert_angle(angle(page, P1), -39.0);
        assert_ne!(model.get_tier_name(), "P9");
    });
    // (d) A typed symmetry.
    with_teaching_design(|page| {
        let settings = page.ui().global::<DesignSettingsModel>();
        settings.set_symmetry_order_text("6".into());
        settings.set_symmetry_pending(true);
        open_other(page);
        assert_form_question(page, SCHEDULE);
    });
    // (e) With unsaved changes too, Save stays.
    with_teaching_design(|page| {
        type_pavilion_angle(page, "43");
        page.workers().finish_solves();
        fill_preform(page);
        open_other(page);
        assert!(asks(page));
        assert_eq!(page.ui().global::<ConfirmModel>().get_primary_label(), "Save");
        assert!(message(page).contains("has unsaved changes."));
        assert!(message(page).contains(PREFORM));
    });
}

#[test]
fn leaving_the_page_counts_typed_text() {
    const LEAVE: Option<&str> = Some("This design has unsaved changes.");

    with_teaching_design(|page| {
        assert_eq!(page.try_to_leave(), None);
        type_angle_cell(page, "43");
        assert_eq!(page.try_to_leave(), LEAVE);
        assert_angle(angle(page, P1), -43.0);
    });
    with_teaching_design(|page| {
        let before = design_text(page);
        type_angle_cell(page, "abc");
        assert_eq!(page.try_to_leave(), LEAVE);
        assert_eq!(design_text(page), before);
    });
    with_teaching_design(|page| {
        start_new_tier(page);
        assert_eq!(page.try_to_leave(), LEAVE);
    });
}
