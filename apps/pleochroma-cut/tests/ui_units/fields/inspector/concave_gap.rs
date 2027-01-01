//! The concave form: the width of the position row, the note and the button that follow the
//! parser's answer, and the tool tiles.

use pleochroma_cut_ui_units::{
    AccessibleRole, ConcaveFormGap, GuideModel, PreferencesModel, TierDraft, click, exists, find,
    find_id, on_ui_thread, pump,
};
use slint::ComponentHandle;

use super::{ANGLE, EditorInspectorUnit, EditorModel, empty_unit, enter, pick, press, refuse};

const DIAMETER: &str = "D/W, Tool Diameter over Girdle Width";
const TOOL_ANGLE: &str = "Tool Angle, Included Angle in Degrees";

fn start_concave(ui: &EditorInspectorUnit) {
    ui.global::<EditorModel>().invoke_begin_new_tier(true);
    pump(0);
}

#[test]
fn the_three_position_fields_share_the_row() {
    on_ui_thread(|| {
        let (ui, _tiers) = empty_unit();
        ui.global::<PreferencesModel>().set_simple_mode(false);
        pump(0);
        start_concave(&ui);
        for width in [490.0, 576.0, 1000.0] {
            pleochroma_cut_ui_units::resize!(ui, width, 1400.0);
            pump(0);
            let inspector = find_id(&ui, "EditorInspectorUnit::inspector");
            let edge = inspector.absolute_position().x + inspector.size().width;
            let boxes: Vec<(f32, f32)> = ["X", "Y", "Z"]
                .iter()
                .map(|axis| {
                    let label = format!("Position {axis}, Tool Displacement");
                    let element = find(&ui, AccessibleRole::TextInput, &label);
                    (element.absolute_position().x, element.size().width)
                })
                .collect();
            let (z_left, z_width) = boxes[2];
            assert!(z_left + z_width <= edge - 24.0, "{width}: {boxes:?}, {edge}");
            for pair in boxes.windows(2) {
                assert!((pair[0].1 - pair[1].1).abs() <= 1.0, "{width}: {boxes:?}");
                assert!(pair[0].0 + pair[0].1 <= pair[1].0, "{width}: {boxes:?}");
            }
            if width < 500.0 {
                assert!(boxes.iter().all(|(_, own)| *own >= 60.0), "{boxes:?}");
            }
        }
    });
}

fn gap(field: &str, blank: bool, text: &str) -> ConcaveFormGap {
    ConcaveFormGap {
        field: field.into(),
        blank,
        text: text.into(),
    }
}

/// The parser's answer for the few drafts these tests type.
fn answer_gaps(ui: &EditorInspectorUnit) {
    ui.global::<TierDraft>().on_concave_form_gap(|data, _teeth| {
        if data.angle_deg.is_empty() {
            gap("angle", true, "Angle is required.")
        } else if data.diameter_ratio.is_empty() {
            gap("diameter", true, "D/W is required.")
        } else if data.diameter_ratio == "0" {
            gap("diameter", false, "D/W must be more than 0.")
        } else {
            ConcaveFormGap::default()
        }
    });
}

/// Whether the button `label` is on, and what it is described by.
fn button(ui: &EditorInspectorUnit, label: &str) -> (Option<bool>, String) {
    let element = find(ui, AccessibleRole::Button, label);
    (
        element.accessible_enabled(),
        element
            .accessible_description()
            .map_or_default(String::from),
    )
}

#[test]
fn a_concave_form_is_ready_only_when_the_parser_takes_it() {
    on_ui_thread(|| {
        let add = "Add Concave Tier";
        let missing = "Not ready to add: D/W is required.";
        let (ui, _tiers) = empty_unit();
        answer_gaps(&ui);
        pump(0);
        start_concave(&ui);
        enter(&ui, ANGLE, "-42");
        assert_eq!(button(&ui, add), (Some(false), missing.to_owned()));
        assert!(exists(&ui, missing));

        enter(&ui, DIAMETER, "0.25");
        let hint = "Add the tier in the form to the design. It is one Undo step.";
        assert_eq!(button(&ui, add), (Some(true), hint.to_owned()));
        assert!(!exists(&ui, missing));

        enter(&ui, DIAMETER, "0");
        let refused = "Not ready to add: D/W must be more than 0.";
        assert_eq!(button(&ui, add), (Some(false), refused.to_owned()));
        assert!(exists(&ui, refused));

        // A refused save shows its own text alone.
        enter(&ui, DIAMETER, "");
        let taken = "Name: Another tier is already named 'Table'.";
        refuse(&ui, taken, "name");
        pump(0);
        assert!(exists(&ui, taken));
        assert!(!exists(&ui, missing));

        // A saved tier.
        let (ui, tiers) = empty_unit();
        answer_gaps(&ui);
        tiers.push_concave(&ui, "-42");
        pump(0);
        pick(&ui, 0);
        enter(&ui, ANGLE, "");
        let unsaved = "Not ready to save: Angle is required.";
        assert_eq!(
            button(&ui, "Save Concave Tier"),
            (Some(false), unsaved.to_owned())
        );

        // The guide lock.
        let (ui, tiers) = empty_unit();
        answer_gaps(&ui);
        tiers.push_concave(&ui, "-42");
        pump(0);
        pick(&ui, 0);
        let guide = ui.global::<GuideModel>();
        guide.set_open(true);
        pump(0);
        assert_eq!(
            button(&ui, "Save Concave Tier"),
            (Some(false), String::from(guide.get_locked_hint()))
        );
    });
}

#[test]
fn each_tool_tile_saves_its_own_code() {
    on_ui_thread(|| {
        for (tile, code, takes_angle) in [
            ("Cylinder (CYL)", "CYL", false),
            ("Cone (CON)", "CON", true),
            ("Circle (CIR)", "CIR", false),
            ("Disc (DSC)", "DSC", true),
            ("Sphere (SPH)", "SPH", false),
        ] {
            let (ui, tiers) = empty_unit();
            pump(0);
            start_concave(&ui);
            enter(&ui, ANGLE, "-42");
            enter(&ui, "Index Positions", "0, 24");
            enter(&ui, DIAMETER, "0.25");
            click(&find(&ui, AccessibleRole::RadioButton, tile));
            pump(0);
            if takes_angle {
                enter(&ui, TOOL_ANGLE, "60");
            }
            press(&ui, "Add Concave Tier");
            let data = ui.global::<EditorModel>().invoke_concave_form_data(0);
            assert_eq!(data.tool, code);

            tiers.push_flat(&ui, "41");
            pump(0);
            pick(&ui, 1);
            pick(&ui, 0);
            let checked = find(&ui, AccessibleRole::RadioButton, tile).accessible_checked();
            assert_eq!(checked, Some(true), "{tile}");
            let angle_field = find(&ui, AccessibleRole::TextInput, TOOL_ANGLE);
            assert_eq!(
                angle_field.accessible_enabled().unwrap_or(true),
                takes_angle,
                "{tile}"
            );
        }
    });
}
