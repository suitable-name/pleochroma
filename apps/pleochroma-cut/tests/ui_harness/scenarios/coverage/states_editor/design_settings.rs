//! The Design settings sheet state: printed proportions typed through their chips.

use super::super::overlay_states::{
    edit_tab, open_with, press_until, shows, wait_solved,
};
use crate::support::{HarnessApp, app::pump, driving};
use pleochroma_cut::{EditorModel, ParametersModel, harness_routes::control::Control, harness_support};
use slint::{ComponentHandle, platform::Key};
use uiprobe::AccessibleRole;

/// The Design sheet (opened with "Edit Design Settings"): gear (Other), title and details and the
/// printed proportions typed (each field applies on Enter or when it is left, so there are no
/// Apply buttons), then the symmetry order picked, which shows its inline confirm with "Apply
/// Symmetry" and "Cancel Symmetry Change".
///
/// # Errors
///
/// A field, chip or button was not there or did not take effect.
pub(super) fn design_settings_edited(a: &HarnessApp) -> Result<(), String> {
    edit_tab(a);
    wait_solved(a)?;
    let editor = a.ui().global::<EditorModel>();
    // The sheet is a popup of the Design section: open it the way a user does.
    let close = Control::named("Close Design Settings").inside_component("DesignSheet");
    press_until(
        a,
        Control::named("Edit Design Settings"),
        "the Design sheet is open",
        || shows(a, close),
    )?;
    let other_gear = Control::named("Other").inside_labelled("Index Gear")
        .role(AccessibleRole::RadioButton);
    driving::scroll_to(a, "DesignSheet", other_gear)?;
    press_until(a, other_gear, "the typed gear field is shown", || {
        shows(a, sheet_field("Custom Gear Teeth"))
    })?;
    let typed = [
        ("Custom Gear Teeth", "100"),
        ("Design Title", "Harness title"),
        ("Extra Header Lines", "Harness note"),
        ("Footnotes", "Harness footnote"),
        ("Index offset (teeth)", "1"),
    ];
    for (label, text) in typed {
        type_in_sheet(a, label, text)?;
    }
    if editor.get_design_title() != "Harness title"
        || editor.get_design_extra_headers() != "Harness note"
        || editor.get_design_footnotes() != "Harness footnote"
        || !editor.get_design_gear_index_offset().parse::<f64>().is_ok_and(|value| (value - 1.0).abs() < 1e-6)
    {
        return Err("the typed title, header, footnote or index offset did not reach the design".to_owned());
    }
    let printed = [
        (
            "Printed Vol/W\u{b3}",
            "Printed Volume over Width Cubed",
            "0.5",
        ),
        ("Printed L/W", "Printed Length over Width", "1.1"),
        ("Printed C/W", "Printed Crown Height over Width", "0.3"),
        ("Printed P/W", "Printed Pavilion Height over Width", "0.4"),
        ("Printed H/W", "Printed Total Height over Width", "0.7"),
    ];
    for (chip, label, text) in printed {
        driving::scroll_to(a, "DesignSheet", Control::named(chip))?;
        press_until(a, Control::named(chip), "the printed field is open", || {
            shows(a, sheet_field(label))
        })?;
        type_in_sheet(a, label, text)?;
    }
    for (got, wanted) in [
        (editor.get_printed_vol_w3_text(), 0.5),
        (editor.get_printed_lw_text(), 1.1),
        (editor.get_printed_cw_text(), 0.3),
        (editor.get_printed_pw_text(), 0.4),
        (editor.get_printed_hw_text(), 0.7),
    ] {
        if !got.parse::<f64>().is_ok_and(|actual| (actual - wanted).abs() < 1e-6) {
            return Err(format!("the printed proportion reads {got:?}, expected {wanted}"));
        }
    }
    // The symmetry order "4" is a segment of the Symmetry Order group; the pick starts a change
    // that shows its inline confirm. Cancel first (the next press, Apply, rebuilds the design).
    check_symmetry_change(a)?;
    // The fields of the sheet apply themselves, so it has no Apply button.
    if shows(a, Control::named("Apply").inside_component("DesignSheet")) {
        return Err("the Design sheet shows an Apply button".to_owned());
    }
    check_material_links(a, close)
}

fn check_material_links(a: &HarnessApp, close: Control<'_>) -> Result<(), String> {
    let before = harness_support::editor_design().ok_or("no design for the Material links")?;
    let chip = Control::starting("Material: ")
        .role(AccessibleRole::Button)
        .inside_component("DesignSheet")
        .id("material-chip-l136");
    let edit = Control::named("Edit in Stone Tab").inside_component("DesignSheet");
    for link in [chip, edit] {
        driving::scroll_to(a, "DesignSheet", link)?;
        press_until(a, link, "the Material link opens Stone for the same design", || {
            !shows(a, close)
                && a.ui().global::<ParametersModel>().get_panel_tab() == 1
                && harness_support::editor_design()
                    .is_some_and(|design| design == before && design.tier_ids_eq(&before))
        })?;
        edit_tab(a);
        press_until(
            a,
            Control::named("Edit Design Settings"),
            "the Design sheet can be opened again",
            || shows(a, close),
        )?;
    }
    Ok(())
}

const fn sheet_field(label: &str) -> Control<'_> {
    Control::named(label).role(AccessibleRole::TextInput).inside_component("DesignSheet")
}

fn type_in_sheet(a: &HarnessApp, label: &str, text: &str) -> Result<(), String> {
    let field = sheet_field(label);
    driving::scroll_to(a, "DesignSheet", field)?;
    let typed = driving::type_into(a, field, text)?;
    let taken = driving::field_text(a, field).as_deref() == Some(text);
    typed.judge(taken);
    if !taken {
        return Err(format!("the Design Sheet field {label:?} did not read back the typed text"));
    }
    driving::stroke(a.ui().window(), Key::Tab);
    pump(200);
    Ok(())
}

fn check_symmetry_change(a: &HarnessApp) -> Result<(), String> {
    let editor = a.ui().global::<EditorModel>();
    let original = harness_support::editor_design_dump().ok_or("no design for the symmetry change")?;
    let four = Control::named("4").inside_labelled("Symmetry Order").role(AccessibleRole::RadioButton);
    let apply = Control::named("Apply Symmetry").inside_component("DesignSheet");
    driving::scroll_to(a, "DesignSheet", four)?;
    open_with(a, four, "Cancel Symmetry Change")?;
    press_until(
        a,
        Control::named("Cancel Symmetry Change"),
        "the change is cancelled",
        || !shows(a, apply) && harness_support::editor_design_dump().as_deref() == Some(original.as_str()),
    )?;
    open_with(a, four, "Apply Symmetry")?;
    press_until(a, apply, "fourfold symmetry is stored", || {
        !shows(a, apply) && editor.get_symmetry_order_text() == "4"
            && harness_support::editor_design_dump().as_deref().is_some_and(|design| design != original)
    })
}
