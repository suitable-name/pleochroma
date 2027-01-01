//! The changed tiers on the page of one design path.

use pleochroma_web_ui_units::{
    AccessibleRole, ElementHandle, PathsModel, PathsSheetRow, WebPathDetailUnit, find, on_ui_thread,
    resize,
};
use slint::{ComponentHandle, ModelRc, VecModel};

// The test font breaks a text only at its line breaks: the texts bring them, and that the line
// wraps at its words is read from the source (`the_browser_never_cuts_an_index_list`).
const FROM: &str = "41.00\u{b0} 96-\u{200b}6-\u{200b}12\n18-\u{200b}24-\u{200b}30\n36-\u{200b}42";
const TO: &str = "41.50\u{b0} 96-\u{200b}6-\u{200b}12\n18-\u{200b}24-\u{200b}30\n36-\u{200b}42";
const MEETS: &str = "Meets Crown Main and Girdle Facets\nat the Girdle Line, Level.";
const NEW: &str = "43.00\u{b0} 96";

/// The changed tier and the new one, the first with `from`.
fn rows(from: &str) -> ModelRc<PathsSheetRow> {
    ModelRc::new(VecModel::from(vec![
        PathsSheetRow {
            tag: "Changed".into(),
            order: 4,
            code: "P4".into(),
            name: "Pavilion Main".into(),
            from: from.into(),
            to: TO.into(),
            meets: MEETS.into(),
        },
        PathsSheetRow {
            tag: "New".into(),
            order: 5,
            code: "P5".into(),
            name: "Break".into(),
            to: NEW.into(),
            ..PathsSheetRow::default()
        },
    ]))
}

/// Gives the unit this width and lets the page follow.
fn sized(ui: &WebPathDetailUnit, width: f32) {
    resize!(ui, width, 2400.0);
}

/// The top and the height of the line that shows `text`.
fn line(ui: &WebPathDetailUnit, text: &str) -> (f32, f32) {
    let element = find(ui, AccessibleRole::Text, text);
    (element.absolute_position().y, element.size().height)
}

#[test]
fn every_index_of_a_changed_tier_is_on_the_page() {
    on_ui_thread(|| {
        let ui = WebPathDetailUnit::new().expect("the unit is built");
        let model = ui.global::<PathsModel>();
        model.set_detail_figures_open(false);
        model.set_detail_regions_open(false);
        model.set_detail_maps_open(false);
        model.set_detail_sheet_open(true);
        model.set_detail_sheet(rows(FROM));

        for width in [700.0, 1800.0] {
            sized(&ui, width);
            let lines = [FROM, TO, MEETS, NEW].map(|text| line(&ui, text));
            for (_, height) in &lines[..3] {
                assert!(*height > 20.0, "{width}: {lines:?}");
            }
            assert!(lines[3].1 < 20.0, "{width}: {lines:?}");
            for pair in lines.windows(2) {
                assert!(pair[1].0 >= pair[0].0 + pair[0].1 - 0.5, "{width}: {lines:?}");
            }
            // The new tier has its To line only.
            for (caption, count) in [("From", 1), ("To", 2), ("Meets", 1)] {
                assert_eq!(
                    ElementHandle::find_by_accessible_label(&ui, caption).count(),
                    count,
                    "{width}: {caption}"
                );
            }
        }

        // A list without a break does not push the page wider than the window.
        let long = "41.00\u{b0} 96-6-12-18-24-30-36-42-48-54-60-66-72-78-84-90".repeat(3);
        model.set_detail_sheet(rows(&long));
        sized(&ui, 700.0);
        let element = find(&ui, AccessibleRole::Text, &long);
        let right = element.absolute_position().x + element.size().width;
        assert!(right <= 700.0, "{right}");
    });
}
