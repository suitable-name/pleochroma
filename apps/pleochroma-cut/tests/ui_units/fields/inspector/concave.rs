//! The concave form: the shared notices, the stroke and the picture of the tool.

use pleochroma_cut_ui_units::{
    AccessibleRole, ConcaveFormData, ConcaveToolPicture, ElementHandle, TierDraft, click, exists,
    find, on_ui_thread, pump,
};
use slint::ComponentHandle;
use std::{cell::RefCell, rc::Rc};

use super::{
    ANGLE, EditorInspectorUnit, EditorModel, blank_unit, empty_unit, enter, field, notice_up, pick,
    press,
};

const DIAMETER: &str = "D/W, Tool Diameter over Girdle Width";

fn buttons(ui: &EditorInspectorUnit, label: &str) -> usize {
    ElementHandle::find_by_accessible_label(ui, label)
        .filter(|element| element.accessible_role() == Some(AccessibleRole::Button))
        .count()
}

fn reseed(ui: &EditorInspectorUnit) {
    let model = ui.global::<EditorModel>();
    model.set_form_reseed_tier_count_changed(false);
    model.set_form_reseed_pulse(model.get_form_reseed_pulse() + 1);
    pump(0);
}

#[test]
fn the_concave_fields_explain_their_units_and_purpose() {
    on_ui_thread(|| {
        let (ui, tiers) = empty_unit();
        tiers.push_concave(&ui, "-42");
        pump(0);
        pick(&ui, 0);
        for (label, words) in [
            ("Facet Name", "may not reuse"),
            ("Angle in Degrees", "girdle plane"),
            ("Index Positions", "One tool placement"),
            ("Note, Cutting Instructions", "cutting sheet"),
            ("Turn, Tool Azimuth in Degrees", "Azimuth"),
            (DIAMETER, "over girdle width"),
            ("Position X, Tool Displacement", "along X"),
            ("Position Y, Tool Displacement", "along Y"),
            ("Position Z, Tool Displacement", "along Z"),
        ] {
            let field = find(&ui, AccessibleRole::TextInput, label);
            let said = field.accessible_description().unwrap_or_default();
            assert!(said.contains(words), "{label}: {said}");
        }
    });
}

#[test]
fn the_concave_form_shows_the_shared_draft_notice() {
    on_ui_thread(|| {
        let (ui, tiers) = empty_unit();
        tiers.push_flat(&ui, "41");
        tiers.push_concave(&ui, "-42");
        pump(0);

        pick(&ui, 1);
        enter(&ui, DIAMETER, "");
        pick(&ui, 0);
        assert_eq!(buttons(&ui, "Keep Draft"), 1);
        assert_eq!(buttons(&ui, "Discard Draft, Load #1"), 1);
        press(&ui, "Keep Draft");
        assert!(!notice_up(&ui));
        assert_eq!(field(&ui, DIAMETER), "");

        // The table goes back to the drafted row and away again.
        pick(&ui, 1);
        pick(&ui, 0);
        press(&ui, "Discard Draft, Load #1");
        assert_eq!(field(&ui, ANGLE), "41");
        assert!(!exists(&ui, "Edit Concave Tier #2"));

        pick(&ui, 1);
        enter(&ui, "Facet Name", "Mine");
        for (answer, angle, name) in [
            ("Keep Draft", "-40", "Mine"),
            ("Reload From Design", "-38", ""),
        ] {
            tiers.set_angle(&ui, 1, angle);
            reseed(&ui);
            assert_eq!(buttons(&ui, "Reload From Design"), 1);
            assert_eq!(buttons(&ui, "Keep Draft"), 1);
            press(&ui, answer);
            assert_eq!(field(&ui, "Facet Name"), name);
        }
        assert_eq!(field(&ui, ANGLE), "-38");
    });
}

#[test]
fn the_stroke_is_a_group_of_two_choices() {
    on_ui_thread(|| {
        let (ui, _tiers) = blank_unit();
        ui.global::<EditorModel>().invoke_begin_new_tier(true);
        pump(0);

        let group = find(&ui, AccessibleRole::Groupbox, "Stroke");
        assert_eq!(
            group.accessible_description().as_deref(),
            Some(
                "Back and Forth strokes the tool along its axis (reciprocating on the cutting sheet). One Way plunges it straight in."
            )
        );
        let draft = ui.global::<TierDraft>();
        click(&find(&ui, AccessibleRole::RadioButton, "Back and Forth"));
        pump(0);
        assert!(draft.get_c_reciprocating());
        click(&find(&ui, AccessibleRole::RadioButton, "One Way"));
        pump(0);
        assert!(!draft.get_c_reciprocating());
    });
}

fn description(ui: &EditorInspectorUnit) -> String {
    find(ui, AccessibleRole::Image, "Tool on the Stone")
        .accessible_description()
        .map_or_default(String::from)
}

#[test]
fn the_form_draws_the_picture_of_its_fields_or_the_reason() {
    on_ui_thread(|| {
        let (ui, _tiers) = blank_unit();
        let calls: Rc<RefCell<Vec<ConcaveFormData>>> = Rc::default();
        let seen = Rc::clone(&calls);
        ui.global::<TierDraft>()
            .on_concave_tool_picture(move |data, _teeth| {
                seen.borrow_mut().push(data.clone());
                let typed = !data.angle_deg.is_empty() || !data.x.is_empty();
                ConcaveToolPicture {
                    note: if typed && data.diameter_ratio.is_empty() {
                        "D/W is required.".into()
                    } else {
                        "".into()
                    },
                    side_tool: data.tool,
                    ..ConcaveToolPicture::default()
                }
            });
        ui.global::<EditorModel>().invoke_begin_new_tier(true);
        pump(0);
        assert_eq!(description(&ui), "turn 0°  ·  D/W -  ·  at X 0, Y 0, Z 0");

        enter(&ui, ANGLE, "-42");
        enter(&ui, DIAMETER, "0.3");
        enter(&ui, "Turn, Tool Azimuth in Degrees", "15");
        enter(&ui, "Position X, Tool Displacement", "0.1");
        click(&find(&ui, AccessibleRole::RadioButton, "Sphere (SPH)"));
        pump(0);
        assert_eq!(
            description(&ui),
            "turn 15°  ·  D/W 0.3  ·  at X 0.1, Y 0, Z 0"
        );
        {
            let last = calls
                .borrow()
                .last()
                .cloned()
                .expect("the picture was asked for");
            assert_eq!(last.angle_deg, "-42");
            assert_eq!(last.diameter_ratio, "0.3");
            assert_eq!(last.tool_azimuth_deg, "15");
            assert_eq!(last.x, "0.1");
            assert_eq!(last.tool, "SPH");
        }

        enter(&ui, DIAMETER, "");
        assert_eq!(description(&ui), "D/W is required.");

        // The drawn captions are silent, so the file is read for them.
        let source = include_str!("../../../../ui/components/editor_inspector/tool_picture.slint");
        for caption in ["\"From the Side\"", "\"On the Facet\""] {
            assert!(source.contains(caption), "{caption}");
        }
    });
}
