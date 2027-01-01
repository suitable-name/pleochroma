//! Verifies saved colors against authored spectra, including the native document's actual key.

use super::super::super::dialogs::nudge_first_tier;
use super::super::common::{at, design_on, fixture_design, open_fixture, save_design, settle_design};
use super::variants_section::rename_saved;
use super::{open_editor, pump, save_variant, toast_error, zoned_sapphire};
use crate::support::{effects, reach, waits::WORKER};
use pleochroma::optics::materials::{
    AbsorptionUnit,
    variants::{MATERIAL_DEFAULT_LABEL, VariantTensorRows},
};
use pleochroma_cut::{
    BodyColorEditorModel, ColorEditorHost, EditorModel, MainWindow, harness_support,
};
use pleochroma_cut_core::{
    material::MaterialSelection,
    native::{DesignExtras, design_from_str, design_to_string},
};
use pleochroma_vault::{db::sqlite::Database, model::zoning::MaterialColorVariantRow};
use slint::{Color, ComponentHandle, Model};
use std::{path::Path, time::Duration};

mod reference;

use reference::{
    BLUE, FIT_CHANNEL_TOLERANCE, RED, Reference, WIDTH_MM, check_channels, check_rgb, hue_of,
    spectrum_rgb, typed_rgb,
};

const TYPED_NAME: &str = "Harness Typed Variant";

/// Opens the built-in cut as the first document of the fresh startup state.
fn open_identity_fixture(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    if editor.get_has_design() || harness_support::restart_design_file().is_some() {
        return Err(format!("the native color fixture needs an empty editor; open design {:?}", ui.get_loaded_design_name()));
    }
    let mut design = fixture_design()?;
    design.girdle_diameter_mm = Some(f64::from(WIDTH_MM));
    let name = "identity-reference.psdd";
    let path = std::env::current_dir().map_err(|why| why.to_string())?.join(name);
    let text = design_to_string(&design, None, &DesignExtras::default())
        .map_err(|why| why.to_string())?;
    std::fs::write(&path, text).map_err(|why| format!("cannot write {name}: {why}"))?;
    open_fixture(ui, &path)?;
    settle_design(ui)?;
    if editor.get_status_is_problem() {
        return Err(format!("{name} did not open as a closed solid. {}", editor.get_status_text()));
    }
    Ok(())
}

fn vault() -> Result<Database, String> {
    let path = harness_support::database_path();
    let path = path.to_str().ok_or("the library path is not valid UTF-8")?;
    Database::new(Some(path)).map_err(|error| format!("the library cannot be opened: {error:#}"))
}

fn stored_pair() -> Result<Vec<MaterialColorVariantRow>, String> {
    let db = vault()?;
    db.in_read_snapshot(|db| {
        let mut rows = Vec::new();
        for host in [BLUE.host, RED.host] {
            rows.extend(
                db.load_color_variants_of_material(host)
                    .map_err(|error| error.to_string())?,
            );
        }
        rows.sort_by(|first, second| first.key.cmp(&second.key));
        Ok(rows)
    })
    .map_err(|error| format!("the variant rows cannot be read in one snapshot: {error:#}"))?
}

fn store(reference: Reference) -> Result<(), String> {
    vault()?.save_color_variant(&MaterialColorVariantRow {
        key: reference.key.to_owned(),
        material_name: reference.host.to_owned(),
        label: reference.label.to_owned(),
        version: 1,
        variant_json: reference.json(),
        created_utc: String::new(),
        updated_utc: String::new(),
    }).map_err(|error| error.to_string())
}

fn row_for(
    rows: &[MaterialColorVariantRow],
    reference: Reference,
) -> Result<&MaterialColorVariantRow, String> {
    let mut found = rows
        .iter()
        .filter(|row| row.material_name == reference.host)
        .filter(|row| row.label == reference.label);
    let row = found
        .next()
        .ok_or_else(|| format!("{} has no {:?}", reference.host, reference.label))?;
    if found.next().is_some() {
        return Err(format!("{} lists {:?} twice", reference.host, reference.label));
    }
    if row.key != reference.key {
        return Err(format!("{} key mismatch: {:?} instead of {:?}", reference.host, row.key, reference.key));
    }
    if row.version != 1 || row.variant_json != reference.json() {
        return Err(format!("{} has another stored payload for {:?}", reference.host, reference.label));
    }
    Ok(row)
}

fn selected_name(editor: &EditorModel<'_>) -> Option<String> {
    usize::try_from(editor.get_body_color_index())
        .ok()
        .and_then(|row| editor.get_body_color_options().row_data(row))
        .map(|name| name.to_string())
}

fn list_row(editor: &EditorModel<'_>, name: &str) -> Option<usize> {
    editor.get_body_color_options().iter().position(|label| label.as_str() == name)
}

fn set_reference_width(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let error = editor.invoke_commit_stone_width("7".into());
    if !error.is_empty() {
        return Err(format!("the reference width was refused: {error}"));
    }
    settle_design(ui)
}

fn pick(ui: &MainWindow, reference: Reference) -> Result<(), String> {
    design_on(ui, reference.host)?;
    set_reference_width(ui)?;
    let editor = ui.global::<EditorModel>();
    reach("the saved variant is listed", WORKER, || list_row(&editor, reference.label).is_some())?;
    let row = list_row(&editor, reference.label).ok_or("the saved variant disappeared")?;
    editor.invoke_body_color_picked(at(row));
    reach("the saved variant is selected", WORKER, || selected_name(&editor).as_deref() == Some(reference.label))
}

fn displayed(ui: &MainWindow, reference: Reference) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    if selected_name(&editor).as_deref() != Some(reference.label) {
        return Err(format!("the design does not select {:?}", reference.label));
    }
    let row = usize::try_from(editor.get_body_color_index()).map_err(|error| error.to_string())?;
    let tensor = reference.choice().absorption;
    let rays = [tensor.o_ray.as_slice(), tensor.e_ray.as_slice()];
    let face_up = if reference.axis_in_table { &rays[..] } else { &rays[..1] };
    let expected = spectrum_rgb(face_up);
    let shown = editor.get_body_color_swatches().row_data(row).ok_or("no face-up row swatch")?;
    check_rgb("the face-up row", shown, expected)?;
    check_rgb("the design swatch", editor.get_design_color_swatch(), expected)?;
    let across = editor.get_body_color_swatches_across().row_data(row).ok_or("no ordinary row swatch")?;
    check_rgb("the ordinary row", across, spectrum_rgb(&rays[..1]))
}

fn native_material(ui: &MainWindow, file: &str) -> Result<MaterialSelection, String> {
    settle_design(ui)?;
    let path = save_design(ui, file)?;
    saved_material(&path)
}

fn saved_material(path: &Path) -> Result<MaterialSelection, String> {
    let source = std::fs::read_to_string(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    let loaded = design_from_str(&source)
        .map_err(|error| format!("could not parse {}: {error}", path.display()))?;
    if loaded.draft {
        return Err(format!("{} was saved as a draft", path.display()));
    }
    if loaded.design.girdle_diameter_mm.is_none_or(|width| (width - f64::from(WIDTH_MM)).abs() > 1e-6) {
        return Err(format!("{} did not store the 7 mm Girdle Width", path.display()));
    }
    Ok(loaded.design.material)
}

fn selected_material(actual: &MaterialSelection, reference: Reference) -> Result<(), String> {
    if actual.name.as_deref() != Some(reference.host) {
        return Err(format!("host mismatch: {:?} instead of {}", actual.name, reference.host));
    }
    let actual = actual.color_variant_override.as_ref().ok_or("the native design holds no variant")?;
    let expected = reference.choice();
    if actual.key != expected.key {
        return Err(format!("key mismatch: {:?} instead of {:?}", actual.key, expected.key));
    }
    if actual != &expected {
        return Err(format!("{} holds a different label, spectral tensor, unit or reference width", expected.key));
    }
    Ok(())
}

fn wait_for_axes(colour: &BodyColorEditorModel<'_>) -> Result<(), String> {
    reach("the color editor finished both directions", Duration::from_secs(30), || {
        colour.get_has_solution() && !colour.get_busy() && colour.get_axis_swatches().row_count() == 2
    })
}

fn check_axis_chips(colour: &BodyColorEditorModel<'_>, expected: [[u8; 3]; 2]) -> Result<(), String> {
    for (row, rgb) in expected.into_iter().enumerate() {
        let shown = colour.get_axis_swatches().row_data(row).ok_or("a directional chip is missing")?;
        check_channels(&format!("direction {row} chip"), shown, rgb, FIT_CHANNEL_TOLERANCE)?;
    }
    Ok(())
}

fn close_stone_editor(colour: &BodyColorEditorModel<'_>) -> Result<(), String> {
    if colour.get_open_host() == ColorEditorHost::StoneTab {
        colour.invoke_close_requested(ColorEditorHost::StoneTab);
    }
    reach("the color editor closed", WORKER, || colour.get_open_host() == ColorEditorHost::None)
}

fn check_directions(colour: &BodyColorEditorModel<'_>, reference: Reference) -> Result<(), String> {
    wait_for_axes(colour)?;
    let tensor = reference.choice().absorption;
    // The editor seeds rows from the ordinary ray first and the extraordinary ray second.
    let expected = [spectrum_rgb(&[&tensor.o_ray]), spectrum_rgb(&[&tensor.e_ray])];
    check_axis_chips(colour, expected)?;
    for (row, rgb) in expected.into_iter().enumerate() {
        colour.invoke_axis_selected(at(row));
        if colour.get_axis_active() != at(row) {
            return Err(format!("{} did not select direction {row}", reference.host));
        }
        check_rgb("the direction's edit target", colour.get_edited_color(), rgb)?;
    }
    let active = colour.get_axis_active();
    let target = colour.get_edited_color();
    let swatches = colour.get_axis_swatches().iter().collect::<Vec<_>>();
    colour.invoke_axis_selected(999);
    pump(200);
    if colour.get_axis_active() != active
        || colour.get_edited_color() != target
        || !colour.get_axis_swatches().iter().eq(swatches)
    {
        return Err("an invalid direction changed the color editor".to_owned());
    }
    Ok(())
}

fn directions_are(ui: &MainWindow, reference: Reference) -> Result<(), String> {
    let colour = ui.global::<BodyColorEditorModel>();
    colour.invoke_open_requested(ColorEditorHost::StoneTab);
    let checked = check_directions(&colour, reference);
    let closed = close_stone_editor(&colour);
    checked.and(closed)
}

/// Opens a new document before reading the saved one and checks what the reopened selection writes.
fn reopen(ui: &MainWindow, reference: Reference) -> Result<MaterialSelection, String> {
    settle_design(ui)?;
    let kept = save_design(ui, "identity_kept.psdd")?;
    selected_material(&saved_material(&kept)?, reference)?;
    design_on(ui, "diamond")?;
    let other = native_material(ui, "identity_other.psdd")?;
    if other.name.as_deref() != Some("Diamond") {
        return Err("the intervening document did not take the Diamond host".to_owned());
    }
    open_fixture(ui, &kept)?;
    settle_design(ui)?;
    let editor = ui.global::<EditorModel>();
    reach("the reopened design is on its saved color", WORKER, || {
        selected_name(&editor).as_deref() == Some(reference.label)
    })?;
    displayed(ui, reference)?;
    let material = native_material(ui, "identity_reopened.psdd")?;
    selected_material(&material, reference)?;
    directions_are(ui, reference)?;
    Ok(material)
}

/// Types two distinct in-gamut targets while preserving the original hue order.
fn type_axes(colour: &BodyColorEditorModel<'_>, reference: Reference) -> Result<[[u8; 3]; 2], String> {
    let hues = if reference.axis_in_table { [20.0, 80.0] } else { [270.0, 210.0] };
    let rows = hues.map(|hue| [58.0, 24.0, hue]);
    let expected = rows.map(typed_rgb);
    wait_for_axes(colour)?;
    for (row, [tone, chroma, hue]) in rows.into_iter().enumerate() {
        colour.invoke_axis_selected(at(row));
        if colour.get_axis_active() != at(row) {
            return Err(format!("Save As did not reach direction {row}"));
        }
        colour.set_tone(tone);
        colour.set_chroma(chroma);
        colour.set_hue(hue);
        colour.invoke_lch_edited(tone, chroma, hue);
        pump(200);
        wait_for_axes(colour)?;
        check_rgb("the typed direction", colour.get_edited_color(), expected[row])?;
    }
    check_axis_chips(colour, expected)?;
    Ok(expected)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedChoicePayload {
    unit: String,
    reference_path_mm: f32,
    absorption: VariantTensorRows,
}

fn check_saved_choice(
    material: MaterialSelection,
    reference: Reference,
    name: &str,
    expected: [[u8; 3]; 2],
) -> Result<(), String> {
    let choice = material.color_variant_override.ok_or("Save As selected no variant")?;
    let row = vault()?.load_color_variant(&choice.key).map_err(|error| error.to_string())?
        .ok_or("Save As did not persist its selected key")?;
    let payload: SavedChoicePayload =
        serde_json::from_str(&row.variant_json).map_err(|error| error.to_string())?;
    if material.name.as_deref() != Some(reference.host)
        || row.material_name != reference.host
        || row.key != choice.key
        || row.label != name
        || choice.label != name
        || choice.unit != AbsorptionUnit::PerMm
        || (choice.reference_path_mm - WIDTH_MM).abs() > f32::EPSILON
        || row.version != 1
        || payload.unit != "per_mm"
        || (payload.reference_path_mm - WIDTH_MM).abs() > f32::EPSILON
        || payload.absorption != VariantTensorRows::from_tensor(&choice.absorption)
    {
        return Err("Save As wrote or selected a different host, label or payload".to_owned());
    }
    let rays = [&choice.absorption.o_ray, &choice.absorption.e_ray];
    for (row, (ray, wanted)) in rays.into_iter().zip(expected).enumerate() {
        let got = spectrum_rgb(&[ray]);
        check_channels(
            &format!("saved direction {row}"),
            Color::from_rgb_u8(got[0], got[1], got[2]),
            wanted,
            FIT_CHANNEL_TOLERANCE,
        )?;
    }
    Ok(())
}

fn save_ui_variant(ui: &MainWindow, reference: Reference, name: &str) -> Result<(), String> {
    design_on(ui, reference.host)?;
    set_reference_width(ui)?;
    open_editor(ui, reference.host)?;
    let colour = ui.global::<BodyColorEditorModel>();
    let expected = type_axes(&colour, reference)?;
    let mark = harness_support::message_mark();
    if !save_variant(ui, name) {
        let toast = toast_error(mark).unwrap_or_else(|| "no toast".to_owned());
        return Err(format!("the color was not saved as {name:?} ({toast})"));
    }
    close_stone_editor(&colour)?;
    let editor = ui.global::<EditorModel>();
    reach("the saved color is selected", WORKER, || selected_name(&editor).as_deref() == Some(name))?;
    check_saved_choice(native_material(ui, "identity_save_as.psdd")?, reference, name, expected)
}

fn list_length(ui: &MainWindow, reference: Reference) -> Result<usize, String> {
    design_on(ui, reference.host)?;
    let editor = ui.global::<EditorModel>();
    reach("the reference is visible in the list", WORKER, || list_row(&editor, reference.label).is_some())?;
    Ok(editor.get_body_color_options().row_count())
}

fn even_the_lists(ui: &MainWindow) -> Result<(), String> {
    let (blue, red) = (list_length(ui, BLUE)?, list_length(ui, RED)?);
    let (blue_missing, red_missing) = effects::rows_to_even(blue, red);
    let (shorter, missing) = if blue_missing > 0 { (BLUE, blue_missing) } else { (RED, red_missing) };
    for number in 1..=missing {
        save_ui_variant(ui, shorter, &format!("Harness Pad {number}"))?;
    }
    if list_length(ui, BLUE)? != list_length(ui, RED)? {
        return Err("the two hosts do not have equally long color lists".to_owned());
    }
    Ok(())
}

fn check_invalid_selection(ui: &MainWindow, reference: Reference) -> Result<(), String> {
    let before = native_material(ui, "identity_before_invalid.psdd")?;
    selected_material(&before, reference)?;
    let editor = ui.global::<EditorModel>();
    let selected = editor.get_body_color_index();
    editor.invoke_body_color_picked(999);
    pump(200);
    displayed(ui, reference)?;
    if editor.get_body_color_index() != selected
        || native_material(ui, "identity_after_invalid.psdd")? != before
    {
        return Err("an invalid Body Color row changed the selected variant".to_owned());
    }
    Ok(())
}

/// Challenge the same predicates used by the live check, with one channel or just the key changed.
fn wrong_channel_and_wrong_key_are_seen(actual: &MaterialSelection) -> Result<(), String> {
    let across = Color::from_rgb_u8(55, 155, 185);
    let along = Color::from_rgb_u8(50, 95, 190);
    let changed = Color::from_rgb_u8(50, 95, 173);
    if !(hue_of(along) > hue_of(across) && hue_of(changed) > hue_of(across)) {
        return Err("the single-channel control did not preserve the hue order".to_owned());
    }
    check_rgb("the direction", along, [50, 95, 190])?;
    if !check_rgb("the direction", changed, [50, 95, 190])
        .is_err_and(|reason| reason.contains("RGB mismatch"))
    {
        return Err("the directional check missed a one-channel change".to_owned());
    }

    selected_material(actual, BLUE)?;
    let mut substitute = actual.clone();
    let choice = substitute
        .color_variant_override
        .as_mut()
        .ok_or_else(|| "the wrong-key control needs a selected color variant".to_owned())?;
    "user.harness_identity_substitute".clone_into(&mut choice.key);
    if !selected_material(&substitute, BLUE)
        .is_err_and(|reason| reason.starts_with("key mismatch:"))
    {
        return Err("the native check credited another key with the same label and spectrum".to_owned());
    }
    Ok(())
}

/// The vault must distinguish the same label and spectrum after its stored key is replaced.
fn substituted_library_key_is_seen() -> Result<(), String> {
    let probe = Reference {
        key: "user.harness_identity_probe",
        label: "Harness Key Probe",
        ..BLUE
    };
    let substitute = Reference {
        key: "user.harness_identity_substitute",
        ..probe
    };
    store(probe)?;
    row_for(&stored_pair()?, probe)?;
    let db = vault()?;
    if db.delete_color_variant(probe.key).map_err(|error| error.to_string())? != 1 {
        return Err("the key probe was not removed".to_owned());
    }
    store(substitute)?;
    let rows = stored_pair()?;
    let problem = row_for(&rows, probe);
    db.delete_color_variant(substitute.key).map_err(|error| error.to_string())?;
    row_for(&rows, substitute)?;
    if !problem.is_err_and(|reason| reason.contains("key mismatch:")) {
        return Err("the fresh library read credited a substituted key".to_owned());
    }
    Ok(())
}

/// An edit of an angle keeps the model objects of the color lists and of the New Design list;
/// another material writes other colors into the same objects.
pub(super) fn an_edit_of_an_angle_replaces_no_color_list(ui: &MainWindow) -> Result<(), String> {
    design_on(ui, "sapphire")?;
    settle_design(ui)?;
    let editor = ui.global::<EditorModel>();
    let lists = || {
        (
            editor.get_body_color_swatches(),
            editor.get_body_color_swatches_across(),
            editor.get_body_color_tips(),
            editor.get_new_material_options(),
        )
    };
    let swatches = || {
        editor
            .get_body_color_swatches()
            .iter()
            .collect::<Vec<Color>>()
    };
    let kept = lists();
    let sapphire = swatches();
    if !nudge_first_tier(ui) {
        return Err("the nudge changed nothing".to_owned());
    }
    settle_design(ui)?;
    if lists() != kept {
        return Err("an edit of an angle replaced a list".to_owned());
    }
    design_on(ui, "ruby")?;
    settle_design(ui)?;
    if lists() != kept {
        return Err("another material replaced a list".to_owned());
    }
    if swatches() == sapphire {
        return Err("a ruby shows the colors of a sapphire".to_owned());
    }
    Ok(())
}

/// Commits `width` as the Girdle Width, waits, and returns what the view then traces.
fn traced_at(ui: &MainWindow, width: &str) -> Result<String, String> {
    let answer = ui
        .global::<EditorModel>()
        .invoke_commit_stone_width(width.into());
    if !answer.is_empty() {
        return Err(format!("the width {width} was refused: {answer}"));
    }
    settle_design(ui)?;
    harness_support::render_material().ok_or_else(|| "there is no render context".to_owned())
}

/// A zoned stone made wider is traced at the new scale at once: deriving the material again
/// afterwards changes nothing.
pub(super) fn a_new_width_reaches_the_traced_stone_in_the_same_refresh(
    ui: &MainWindow,
) -> Result<(), String> {
    zoned_sapphire(ui)?;
    let narrow = traced_at(ui, "6")?;
    let wide = traced_at(ui, "12")?;
    if wide == narrow {
        return Err("the traced stone did not follow the new width".to_owned());
    }
    ui.global::<EditorModel>().invoke_resync_render_material();
    pump(200);
    if harness_support::render_material().as_deref() == Some(wide.as_str()) {
        Ok(())
    } else {
        Err("one refresh did not bring the traced stone to the new width".to_owned())
    }
}

/// Refuses a blank name, runs Save As, then switches between independently authored variants.
pub(super) fn save_variant_requested(ui: &MainWindow) -> Result<(), String> {
    open_identity_fixture(ui)?;
    design_on(ui, BLUE.host)?;
    set_reference_width(ui)?;
    open_editor(ui, BLUE.host)?;
    let mark = harness_support::message_mark();
    let blank = save_variant(ui, "   ");
    let answer = toast_error(mark);
    close_stone_editor(&ui.global::<BodyColorEditorModel>())?;
    if blank || answer.as_deref() != Some("Give the variant a name before saving it") {
        return Err(format!("the blank name returned saved {blank}, error {answer:?}"));
    }
    store(BLUE)?;
    store(RED)?;
    // A real save invalidates the window's saved-variant cache after inserting the references.
    save_ui_variant(ui, BLUE, TYPED_NAME)?;
    save_ui_variant(ui, RED, TYPED_NAME)?;
    even_the_lists(ui)?;
    let before = stored_pair()?;
    row_for(&before, BLUE)?;
    row_for(&before, RED)?;

    for reference in [BLUE, RED, BLUE] {
        pick(ui, reference)?;
        check_invalid_selection(ui, reference)?;
        let material = reopen(ui, reference)?;
        if reference.key == BLUE.key {
            wrong_channel_and_wrong_key_are_seen(&material)?;
        }
        if stored_pair()? != before {
            return Err("switching, an invalid pick or reopening rewrote the vault rows".to_owned());
        }
    }
    substituted_library_key_is_seen()?;
    if stored_pair()? != before {
        return Err("the key probe changed another saved variant".to_owned());
    }
    Ok(())
}

fn update(ui: &MainWindow) -> Result<String, String> {
    let mark = harness_support::message_mark();
    ui.global::<EditorModel>().invoke_update_body_color_variant();
    reach("Update answered", WORKER, || !harness_support::messages_since(mark).is_empty())?;
    if let Some(message) = toast_error(mark) {
        return Err(format!("Update raised: {message}"));
    }
    harness_support::messages_since(mark)
        .pop()
        .map(|message| message.text)
        .ok_or_else(|| "Update's answer was not recorded".to_owned())
}

fn check_empty_update(ui: &MainWindow) -> Result<(), String> {
    design_on(ui, "diamond")?;
    set_reference_width(ui)?;
    let editor = ui.global::<EditorModel>();
    let default = list_row(&editor, MATERIAL_DEFAULT_LABEL).ok_or("no Material Default row")?;
    editor.invoke_body_color_picked(at(default));
    if native_material(ui, "identity_empty_update.psdd")?.color_variant_override.is_some() {
        return Err("the no-variant control still holds a color variant".to_owned());
    }
    // A reply already in flight can leave the marker on this state.
    editor.set_body_color_variant_stale(true);
    let mark = harness_support::message_mark();
    editor.invoke_update_body_color_variant();
    pump(300);
    if editor.get_body_color_variant_stale() {
        return Err("Update with no saved variant left the stale marker set".to_owned());
    }
    if let Some(message) = toast_error(mark) {
        return Err(format!("Update with no saved variant raised: {message}"));
    }
    Ok(())
}

fn change_library_row(
    ui: &MainWindow,
    before: &[MaterialColorVariantRow],
    original: Reference,
    updated: Reference,
) -> Result<Vec<MaterialColorVariantRow>, String> {
    // Change the spectrum outside the window. An in-window rename then refreshes its lists.
    store(Reference { label: original.label, ..updated })?;
    rename_saved(ui, original.label, updated.label)?;
    let ready = stored_pair()?;
    let old = row_for(before, original)?;
    let new = row_for(&ready, updated)?;
    let mut expected = before.to_vec();
    let target = expected.iter_mut().find(|row| row.key == original.key)
        .ok_or("the expected update row is absent")?;
    updated.label.clone_into(&mut target.label);
    target.variant_json = updated.json();
    // The setup writes generate a new modified date. Update itself must preserve it.
    target.updated_utc.clone_from(&new.updated_utc);
    if new.created_utc != old.created_utc || ready != expected {
        return Err("editing the reference rewrote fields or rows outside the intended change".to_owned());
    }
    Ok(ready)
}

/// Update adopts the known replacement into this design while leaving all vault rows alone.
pub(super) fn update_body_color_variant(ui: &MainWindow) -> Result<(), String> {
    open_identity_fixture(ui)?;
    check_empty_update(ui)?;
    let original = Reference {
        key: "user.harness_update_blue",
        label: "Harness Blue",
        ..BLUE
    };
    let other = Reference {
        key: "user.harness_update_red",
        label: "Harness Red",
        ..RED
    };
    store(original)?;
    store(other)?;
    save_ui_variant(ui, original, "Harness Update Cache")?;
    pick(ui, original)?;
    displayed(ui, original)?;
    let held = native_material(ui, "identity_before_update.psdd")?;
    selected_material(&held, original)?;
    let before = stored_pair()?;
    row_for(&before, original)?;
    row_for(&before, other)?;

    let answer = update(ui)?;
    if answer != "This design already has the current numbers of 'Harness Blue'."
        || ui.global::<EditorModel>().get_body_color_variant_stale()
        || native_material(ui, "identity_unchanged_update.psdd")? != held
        || stored_pair()? != before
    {
        return Err(format!("Update of an unchanged variant changed something or said: {answer}"));
    }

    let updated = Reference {
        label: "Harness Blue 2",
        rays: other.rays,
        ..original
    };
    let waiting = change_library_row(ui, &before, original, updated)?;
    let editor = ui.global::<EditorModel>();
    reach("the Stone tab says that the variant changed", WORKER, || editor.get_body_color_variant_stale())?;
    if native_material(ui, "identity_stale_update.psdd")? != held {
        return Err("changing the library prematurely changed the design's copy".to_owned());
    }
    let answer = update(ui)?;
    if answer != "Updated this design to the saved color 'Harness Blue 2'." {
        return Err(format!("Update of the replacement variant said {answer:?}"));
    }
    reach("Update clears the stale marker and selects the renamed row", WORKER, || {
        !editor.get_body_color_variant_stale() && selected_name(&editor).as_deref() == Some(updated.label)
    })?;
    let reopened = reopen(ui, updated)?;
    let expected = held.with_color_variant(Some(updated.choice()));
    if reopened != expected || stored_pair()? != waiting {
        return Err("Update changed more than the intended variant in the document".to_owned());
    }
    Ok(())
}
