//! States of the click-through passes for the color variants.
//!
//! The Stone tab's Body Color group on a sapphire (variants, no generic colors), with the
//! per-direction Custom editor open (two rows on a sapphire, three on a tanzanite, with the
//! "Save as Variant..." name row), with an old single color (the legacy note, "Convert..." and
//! "Nearest Variant") and with a saved variant that changed (the "Update" line); the material
//! editor's Color Variants section with a saved copy (plain, renaming, asking before a delete);
//! and the Color pill's popup on a library design shown as a sapphire: plain, with an old single
//! color, and with a typical zoning of its own ("Edit Zones..." and "Remove Zoning" are
//! offered). The Stone tab is also shown on a sapphire design with a typical zoning, where
//! "Reset to Material Pattern" is offered.
//!
//! Proves: in each state every enabled button, chip and field of the scope is pressed once and
//! every field touched (the engine of `overlays.rs`), after the state's `open` function reached
//! the page the way a user does: the Stone tab's material pick, then the Custom row, a name or a
//! click on the control that reveals the next row. A control that only exists after another press
//! (the name row's Save and Cancel, the rename row, the delete question) is shown by the state's
//! own press, because the engine presses each control once per restore.

use super::{
    super::{Piece, existing_install},
    common::design_on,
    overlay_states::{Base, NONE, Scope, State, design_tab, edit_tab, parameters},
    rows_color::{
        legacy_library_sapphire, legacy_on_sapphire, library_sapphire, open_editor, save_variant,
        variants_section::rename_saved, zoned_library_sapphire, zoned_sapphire,
    },
    state_pieces,
    states_dialogs::material_open,
};
use crate::support::{HarnessApp, app::pump, driving, reach, waits::WORKER};
use pleochroma_cut::{
    BodyColorEditorModel, ColorVariantsModel, EditorModel, ViewportModel,
    harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The material editor's section that lists the color variants.
const SECTION: &str = "MaterialColorVariantsSection";

/// The pieces of this file: one `overlay:reach-color:<state>` piece per state.
pub fn pieces() -> Vec<Piece> {
    state_pieces("reach-color", existing_install, color_states)
}

/// Waits (real time, up to 30 s) until the color editor has a solution and is not busy.
fn editor_solved(a: &HarnessApp) -> Result<(), String> {
    let colour = a.ui().global::<BodyColorEditorModel>();
    reach(
        "the color editor has finished its solve",
        Duration::from_secs(30),
        || colour.get_has_solution() && !colour.get_busy(),
    )
}

/// Presses `control` and waits until `seen` holds.
fn press_for(
    a: &HarnessApp,
    control: Control<'_>,
    what: &str,
    seen: impl FnMut() -> bool,
) -> Result<(), String> {
    let credit = driving::press(a, control)?;
    let answer = reach(what, WORKER, seen);
    credit.judge(answer.is_ok());
    answer
}

/// The design on `material`, shown in the Design place with the side panel on its Stone tab. A
/// step that fails is the state's error; `overlays.rs` reports it and the pass ends.
pub(super) fn stone_tab(a: &HarnessApp, material: &str) -> Result<(), String> {
    design_on(a.ui(), material)?;
    parameters(a, 0);
    Ok(())
}

/// The Stone tab with the editor open on the Custom tile (the last entry of the Body Color tiles),
/// the way a user opens it: the tile is pressed and opens the editor under the tiles.
fn custom_editor(a: &HarnessApp, material: &str) -> Result<(), String> {
    stone_tab(a, material)?;
    let editor = a.ui().global::<EditorModel>();
    let options = editor.get_body_color_options();
    let last = options.row_count().saturating_sub(1);
    let tile = options
        .row_data(last)
        .map_or_default(|name| name.to_string());
    let credit = driving::press(a, Control::named(&tile))?;
    let solved = editor_solved(a);
    credit.judge(solved.is_ok());
    solved?;
    pump(250);
    Ok(())
}

/// The Custom color of a sapphire with its name row (the field, Save and Cancel) open on the
/// suggested name.
fn custom_name_row(a: &HarnessApp) -> Result<(), String> {
    custom_editor(a, "sapphire")?;
    let colour = a.ui().global::<BodyColorEditorModel>();
    press_for(
        a,
        Control::named("Save as Variant..."),
        "the variant name row opens",
        || colour.get_naming(),
    )?;
    pump(250);
    Ok(())
}

/// The design on a sapphire whose stone has a typical zoning of its own (the Stone tab's "Reset to
/// Material Pattern" and the color popup's "Remove Zoning" are offered). A step that fails is the
/// state's error; `overlays.rs` reports it and the pass ends.
fn zoned_stone(a: &HarnessApp) -> Result<(), String> {
    zoned_sapphire(a.ui())?;
    parameters(a, 0);
    Ok(())
}

/// The design on a sapphire that holds a saved variant of its own (made in the editor without the
/// Stone tab, so the tab's editor is closed afterwards), shown on the Stone tab.
fn saved_variant(a: &HarnessApp, name: &str) -> Result<(), String> {
    open_editor(a.ui(), "sapphire")?;
    if !save_variant(a.ui(), name) {
        return Err(format!("the variant {name:?} was not saved"));
    }
    pump(400);
    parameters(a, 0);
    Ok(())
}

/// The Stone tab of a design whose saved variant was renamed after the design took it, so the
/// program itself shows "Variant Changed".
fn changed_variant(a: &HarnessApp) -> Result<(), String> {
    saved_variant(a, "Harness Variant")?;
    rename_saved(a.ui(), "Harness Variant", "Harness Variant 2")?;
    parameters(a, 0);
    let update = Control::named("Update")
        .role(AccessibleRole::Button)
        .inside_component("StoneColorSection");
    wait_for_variant_update(a, update)?;
    accept_variant_rename(a, update)?;
    // The sweep still starts with a genuinely stale variant.
    rename_saved(a.ui(), "Harness Variant 2", "Harness Variant 3")?;
    wait_for_variant_update(a, update)
}

fn wait_for_variant_update(a: &HarnessApp, update: Control<'_>) -> Result<(), String> {
    let editor = a.ui().global::<EditorModel>();
    reach("the Stone tab says that the variant changed", WORKER, || {
        editor.get_body_color_variant_stale()
    })?;
    driving::scroll_to(a, "ParametersPanel", update)
}

fn accept_variant_rename(a: &HarnessApp, update: Control<'_>) -> Result<(), String> {
    let mut expected = harness_support::editor_design().ok_or("no design for Update")?;
    let choice = expected.material.color_variant_override.as_mut()
        .ok_or("the stale design has no saved variant")?;
    if choice.label != "Harness Variant" {
        return Err(format!("the stale design already holds {:?}", choice.label));
    }
    "Harness Variant 2".clone_into(&mut choice.label);
    let mark = harness_support::message_mark();
    let editor = a.ui().global::<EditorModel>();
    press_for(a, update, "Update stores the same color and key under its renamed label", || {
        !editor.get_body_color_variant_stale()
            && harness_support::editor_design()
                .is_some_and(|design| design == expected && design.tier_ids_eq(&expected))
            && harness_support::messages_since(mark).iter().any(|message| {
                message.text == "Updated this design to the saved color 'Harness Variant 2'."
            })
    })
}

/// The material editor, scrolled to its end where the Color Variants section is, with a saved copy
/// of the first variant of Sapphire in it (so Rename and Delete are offered).
fn variants_section(a: &HarnessApp) -> Result<(), String> {
    edit_tab(a);
    design_on(a.ui(), "sapphire")?;
    material_open(a)?;
    let colors = a.ui().global::<ColorVariantsModel>();
    // The section opens on the material of the picture; make sure it is the sapphire.
    colors.invoke_opened("Sapphire".into());
    reach("the variants are read", Duration::from_secs(15), || {
        !colors.get_reading()
    })?;
    // Row 0 is the material's own color, row 1 the first variant of the data file.
    let first_variant = usize::from(colors.get_rows().row_count() > 1);
    let row = colors
        .get_rows()
        .row_data(first_variant)
        .ok_or("the color list has no row to copy")?;
    colors.invoke_duplicate_requested(row.key);
    reach("the copy is saved", Duration::from_secs(15), || {
        !colors.get_saving()
    })?;
    let rename = Control::named("Rename").inside_component(SECTION);
    driving::scroll_to(a, "MaterialEditorDialog", rename)
}

/// [`variants_section`] with the rename row of a saved copy open.
fn renaming_copy(a: &HarnessApp) -> Result<(), String> {
    variants_section(a)?;
    press_for(
        a,
        Control::named("Rename").inside_component(SECTION),
        "the field \"New Variant Name\" opens",
        || {
            !Control::named("New Variant Name")
                .role(AccessibleRole::TextInput)
                .find_all(&a.main_view())
                .is_empty()
        },
    )?;
    pump(250);
    Ok(())
}

/// [`variants_section`] with the delete question of a saved copy open.
fn asking_to_delete(a: &HarnessApp) -> Result<(), String> {
    variants_section(a)?;
    // The "Delete" of the saved row, not the dialog's own in the footer.
    press_for(
        a,
        Control::named("Delete").inside_component(SECTION),
        "the delete question shows \"Keep\"",
        || !Control::named("Keep").find_all(&a.main_view()).is_empty(),
    )?;
    pump(250);
    Ok(())
}

/// The other section headings of the material editor: none may stand between "Color Variants"
/// and "Gem Data".
const OTHER_HEADINGS: [&str; 5] = [
    "Color Pattern",
    "Gem Body Color & Transmission:",
    "Per-Axis Curves:",
    "Inclusion Families:",
    "Play-of-Color",
];

/// The top of the first element labelled `label` in the main window, when it is on screen.
fn top_of(a: &HarnessApp, label: &str) -> Option<f32> {
    a.main_view()
        .try_find(label)
        .map(|element| element.absolute_position().y)
}

/// The Gem Data section follows the Color Variants section directly: the screenshot of the
/// variants is cut from the one heading to the other.
fn gem_data_follows_variants(a: &HarnessApp) -> Result<(), String> {
    // A heading is plain text: without the role only controls that take a press are found.
    let heading = Control::named("Color Variants").role(AccessibleRole::Text);
    driving::scroll_to(a, "MaterialEditorDialog", heading)?;
    for _ in 0..40 {
        if top_of(a, "Gem Data").is_some() {
            break;
        }
        driving::wheel_in(a, "MaterialEditorDialog", -100.0)?;
    }
    let variants = top_of(a, "Color Variants")
        .ok_or_else(|| "the Color Variants heading left the view".to_owned())?;
    let gem = top_of(a, "Gem Data").ok_or_else(|| "no Gem Data heading".to_owned())?;
    if gem <= variants {
        return Err(format!("Gem Data at {gem} is not below Color Variants at {variants}"));
    }
    let between = OTHER_HEADINGS
        .into_iter()
        .find(|label| top_of(a, label).is_some_and(|top| top > variants && top < gem));
    between.map_or(Ok(()), |label| {
        Err(format!("{label:?} stands between Color Variants and Gem Data"))
    })
}

/// [`variants_section`], after the check of the order of the sections.
fn variants_section_in_order(a: &HarnessApp) -> Result<(), String> {
    variants_section(a)?;
    gem_data_follows_variants(a)?;
    let rename = Control::named("Rename").inside_component(SECTION);
    driving::scroll_to(a, "MaterialEditorDialog", rename)
}

/// The Stone tab of a design on a sapphire with an old single color.
fn legacy_stone_tab(a: &HarnessApp) -> Result<(), String> {
    edit_tab(a);
    legacy_on_sapphire(a.ui())?;
    parameters(a, 0);
    Ok(())
}

/// A library design shown as a sapphire that kept the single color picked for a diamond, with the
/// Color pill's popup open.
fn legacy_popup(a: &HarnessApp) -> Result<(), String> {
    legacy_library_sapphire(a.ui())?;
    // The click on the library row can change the panel.
    parameters(a, 0);
    open_color_pill(a)
}

/// The Stone tab of a library design shown as a sapphire (zoned with its first typical pattern
/// when `zoned`) with the Color pill's popup open. The pill is the Stone tab's color control of a
/// library design (and of a material preview): a design in the editor has the Body Color group
/// instead, so the picture of such a design has no pill to press.
///
/// The testing backend hangs an open popup under the element that declares it, so the component
/// `RenderColorControl` holds the pill and the popup's rows.
fn library_popup(a: &HarnessApp, zoned: bool) -> Result<(), String> {
    if zoned {
        zoned_library_sapphire(a.ui())?;
    } else {
        library_sapphire(a.ui())?;
    }
    // The click on the library row can change the panel.
    parameters(a, 0);
    open_color_pill(a)
}

/// Whether a row of the Color popup labelled `label` stands under the control that holds the
/// popup, enabled or not (a zoned stone's colors are off).
fn popup_shows(a: &HarnessApp, label: &str) -> bool {
    a.main_view()
        .root
        .query_descendants()
        .match_inherits("RenderColorControl")
        .find_all()
        .iter()
        .any(|control| {
            control
                .query_descendants()
                .find_all()
                .iter()
                .any(|element| {
                    element
                        .accessible_label()
                        .is_some_and(|own| own.as_str() == label)
                })
        })
}

/// The Design place with the Color pill's popup open.
fn open_color_pill(a: &HarnessApp) -> Result<(), String> {
    design_tab(a);
    let viewport = a.ui().global::<ViewportModel>();
    viewport.invoke_render_color_refresh();
    pump(300);
    let label = format!("Color: {}", viewport.get_render_color_summary());
    let first_row = viewport
        .get_render_color_row_labels()
        .row_data(0)
        .ok_or("the Color popup lists no color")?;
    press_for(a, Control::named(&label), "the Color popup is open", || {
        popup_shows(a, &first_row)
    })?;
    pump(300);
    Ok(())
}

fn color_states() -> Vec<State> {
    let mut states = stone_tab_states();
    states.extend(editor_and_popup_states());
    states
}

/// The Stone tab of a design in the editor: its Body Color group in every shape.
fn stone_tab_states() -> Vec<State> {
    vec![
        State {
            name: "Parameters: Stone, color variants of a sapphire",
            base: Base::Design,
            scope: Scope::Component("ParametersPanel"),
            deny: NONE,
            expects: &[],
            open: |a| stone_tab(a, "sapphire"),
        },
        State {
            name: "Parameters: Stone, generic colors of a diamond",
            base: Base::Design,
            scope: Scope::Component("ParametersPanel"),
            deny: NONE,
            expects: &[],
            open: |a| stone_tab(a, "diamond"),
        },
        State {
            name: "Parameters: Stone, Custom color of a sapphire, name row",
            base: Base::Design,
            scope: Scope::Component("ParametersPanel"),
            deny: NONE,
            expects: &[],
            open: custom_name_row,
        },
        State {
            name: "Parameters: Stone, Custom color of a tanzanite",
            base: Base::Design,
            scope: Scope::Component("ParametersPanel"),
            deny: NONE,
            expects: &[],
            open: |a| custom_editor(a, "tanzanite"),
        },
        State {
            name: "Parameters: Stone, legacy color on a sapphire",
            base: Base::Design,
            scope: Scope::Component("ParametersPanel"),
            deny: NONE,
            expects: &[],
            open: legacy_stone_tab,
        },
        State {
            // A typical zoning on the stone: "Reset to Material Pattern" is offered (each control is
            // pressed in a fresh restore, so the Color Pattern window the neighbouring button
            // opens does not disable it).
            name: "Parameters: Stone, sapphire with its own zoning",
            base: Base::Design,
            scope: Scope::Component("ParametersPanel"),
            deny: NONE,
            expects: &[],
            open: zoned_stone,
        },
        State {
            name: "Parameters: Stone, saved variant changed",
            base: Base::Design,
            scope: Scope::Component("ParametersPanel"),
            deny: NONE,
            expects: &[],
            open: changed_variant,
        },
    ]
}

/// The Gem Material Editor's Color Variants section and the picture's Color popup.
fn editor_and_popup_states() -> Vec<State> {
    vec![
        State {
            name: "Material editor: Color Variants of a sapphire, end",
            base: Base::Design,
            scope: Scope::Component("MaterialEditorDialog"),
            deny: NONE,
            expects: &[],
            open: variants_section_in_order,
        },
        State {
            name: "Material editor: Color Variants, renaming a saved copy",
            base: Base::Design,
            scope: Scope::Component("MaterialEditorDialog"),
            deny: NONE,
            expects: &[],
            open: renaming_copy,
        },
        State {
            name: "Material editor: Color Variants, delete question",
            base: Base::Design,
            scope: Scope::Component("MaterialEditorDialog"),
            deny: NONE,
            expects: &[],
            open: asking_to_delete,
        },
        State {
            name: "Picture color popup of a sapphire",
            base: Base::Library,
            scope: Scope::Component("RenderColorControl"),
            deny: NONE,
            expects: &[],
            open: |a| library_popup(a, false),
        },
        State {
            name: "Picture color popup, legacy color on a sapphire",
            base: Base::Library,
            scope: Scope::Component("RenderColorControl"),
            deny: NONE,
            expects: &[],
            open: legacy_popup,
        },
        State {
            // Color Zoning of a zoned stone: the typical patterns, "Edit Zones..." and "Remove
            // Zoning" (offered only while the stone has a pattern of its own).
            name: "Picture color popup, sapphire with its own zoning",
            base: Base::Library,
            scope: Scope::Component("RenderColorControl"),
            deny: NONE,
            expects: &[],
            open: |a| library_popup(a, true),
        },
    ]
}
