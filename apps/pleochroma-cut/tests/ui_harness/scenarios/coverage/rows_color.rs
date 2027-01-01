//! Hand-written rows of the direct-invoke table for the color variants.
//!
//! The callbacks of the Stone tab's color combo, the per-direction Custom color editor,
//! "Save as Variant...", the Color Variants section of the material editor and the picture's
//! Color popup, called from a state where they apply and with an asserted effect.
//!
//! A callback with a checked row has no generated row. The Editor group starts from the first
//! library fixture. The two native identity checks instead open their own file on Startup. The
//! throw-away profile's vault holds the saved variants and is wiped with every relaunch.
//!
//! The Color Pattern window has an instance of `ColorPatternModel` of its own, which no row of this
//! table reaches. The scenarios of `scenarios/secondary_windows/` drive its callbacks and record
//! them. A callback they do not drive is a finding of the coverage gate, unless `coverage_allow.rs`
//! gives a reason for it.

use super::{
    common::{at, design_on, effects_settled, library_view, require, save_probe},
    rows_checked::toast_error,
    table::{Invoke, Row, Setup},
};
use crate::support::{
    app::{pump, wait_until},
    material_editor, reach,
    waits::WORKER,
};
use pleochroma_cut::{
    harness_effects::judges::rows::{
        ZoningPress, design_problem, legacy_problem, option_named, traced_index_problem,
    },
    *,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

// ---------------------------------------------------------------------------------------------
// Helpers (the states of `states_color.rs` use them too)
// ---------------------------------------------------------------------------------------------

/// Asks to save the editor's colors as a variant called `name` and waits for the library's
/// answer; whether the colors were stored and used by the design.
pub(in crate::scenarios) fn save_variant(ui: &MainWindow, name: &str) -> bool {
    let colour = ui.global::<BodyColorEditorModel>();
    let before = colour.get_variants_saved();
    colour.invoke_save_variant_requested(name.into());
    wait_until(Duration::from_secs(30), || !colour.get_saving_variant())
        && colour.get_variants_saved() != before
}

/// The design on `material` with the color editor open on it (the Stone tab's Custom row opens it
/// the same way, with `open_requested`), once every direction's first solve landed.
///
/// # Errors
///
/// As [`design_on`], or the editor never finished its first solve.
pub(super) fn open_editor(ui: &MainWindow, material: &str) -> Result<(), String> {
    design_on(ui, material)?;
    let colour = ui.global::<BodyColorEditorModel>();
    colour.invoke_open_requested(ColorEditorHost::StoneTab);
    if wait_until(Duration::from_secs(30), || {
        colour.get_has_solution() && !colour.get_busy()
    }) {
        Ok(())
    } else {
        Err("the color editor never finished its first solve".to_owned())
    }
}

/// The design on a sapphire with a legacy single color, which the Stone tab reports as "Legacy
/// Color: No Pleochroism". The color is picked on a diamond (a stone that looks the same in every
/// direction lists the nine generic colors) and then goes to the sapphire with a material pick, as
/// the Stone tab's controls do.
///
/// # Errors
///
/// A step did not work: the diamond's list has no preset, the app has no sapphire, or the note
/// did not show.
pub(in crate::scenarios) fn legacy_on_sapphire(ui: &MainWindow) -> Result<(), String> {
    design_on(ui, "diamond")?;
    let editor = ui.global::<EditorModel>();
    // [Material Default, the nine generic colors, Custom]: the third color is the one to find.
    let presets = pleochroma_editor::material::body_color_options();
    let wanted = presets.get(3).ok_or("the editor knows no generic color")?;
    let row = editor
        .get_body_color_options()
        .iter()
        .position(|option| option.as_str() == wanted.as_str())
        .ok_or_else(|| format!("a diamond's Body Color list does not offer {wanted:?}"))?;
    let materials: Vec<String> = editor
        .get_material_combo_options()
        .iter()
        .map(String::from)
        .collect();
    let sapphire = option_named(&materials, "sapphire").ok_or("the Material list has no sapphire")?;
    editor.invoke_body_color_picked(at(row));
    if !wait_until(Duration::from_secs(5), || {
        editor.get_body_color_index() == at(row)
    }) {
        return Err(format!("a diamond did not take {wanted:?}"));
    }
    editor.invoke_material_picked(at(sapphire));
    if wait_until(Duration::from_secs(5), || {
        editor.get_body_color_legacy_note()
    }) {
        Ok(())
    } else {
        Err(format!(
            "{wanted:?} carried to a sapphire did not show the legacy color note"
        ))
    }
}

// ---------------------------------------------------------------------------------------------
// BodyColorEditorModel and EditorModel
// ---------------------------------------------------------------------------------------------

/// The color of a sapphire has two rows ("Along the Axis", "Across the Axis"), a tanzanite three:
/// choosing a row makes it the one the sliders edit; a row the stone lacks changes nothing.
fn axis_selected(ui: &MainWindow) -> Result<(), String> {
    open_editor(ui, "sapphire")?;
    let colour = ui.global::<BodyColorEditorModel>();
    let rows = colour.get_axis_labels().row_count();
    if rows != 2 {
        return Err(format!(
            "the editor of a sapphire lists {rows} direction row(s), not the 2 of a uniaxial stone"
        ));
    }
    colour.invoke_axis_selected(1);
    pump(100);
    if colour.get_axis_active() != 1 {
        return Err(format!(
            "choosing row 1 of a sapphire left row {} active",
            colour.get_axis_active()
        ));
    }
    colour.invoke_axis_selected(7);
    pump(100);
    if colour.get_axis_active() != 1 {
        return Err("a row past the list moved the active row".to_owned());
    }
    open_editor(ui, "tanzanite")?;
    let rows = colour.get_axis_labels().row_count();
    if rows != 3 {
        return Err(format!(
            "the editor of a tanzanite lists {rows} direction row(s), not the 3 of a biaxial stone"
        ));
    }
    colour.invoke_axis_selected(2);
    pump(100);
    if colour.get_axis_active() == 2 {
        Ok(())
    } else {
        Err(format!(
            "choosing row 2 of a tanzanite left row {} active",
            colour.get_axis_active()
        ))
    }
}

/// "Save as Variant..." starts its name field on a suggestion: never empty.
fn suggest_variant_name(ui: &MainWindow) -> Result<(), String> {
    let pending = harness_support::pending_picker_answers();
    if pending != super::DEFAULT_PICKER_CANCELS {
        return Err(format!("the ordinary name check received {pending} fallback picker answers"));
    }
    open_editor(ui, "sapphire")?;
    let colour = ui.global::<BodyColorEditorModel>();
    colour.set_naming(false);
    colour.set_variant_name("".into());
    colour.invoke_suggest_variant_name();
    if !wait_until(Duration::from_secs(5), || colour.get_naming()) {
        return Err("the variant name row did not open".to_owned());
    }
    if colour.get_variant_name().trim().is_empty() {
        Err("the suggested variant name is empty".to_owned())
    } else {
        Ok(())
    }
}

/// "Nearest Variant" on a design without an old single color answers with a sentence; on a
/// legacy color of a sapphire it replaces it by a variant of the material, and the note goes.
fn convert_to_nearest_variant(ui: &MainWindow) -> Result<(), String> {
    design_on(ui, "sapphire")?;
    let editor = ui.global::<EditorModel>();
    let mark = harness_support::message_mark();
    editor.invoke_convert_to_nearest_variant();
    pump(300);
    if toast_error(mark).is_none() {
        return Err(
            "Nearest Variant on a design with no legacy color raised no sentence".to_owned(),
        );
    }
    legacy_on_sapphire(ui)?;
    let mark = harness_support::message_mark();
    editor.invoke_convert_to_nearest_variant();
    if !wait_until(Duration::from_secs(5), || {
        !editor.get_body_color_legacy_note()
    }) {
        return Err("the legacy color note is still showing after Nearest Variant".to_owned());
    }
    toast_error(mark).map_or(Ok(()), |message| {
        Err(format!("Nearest Variant raised: {message}"))
    })
}

/// The custom material of [`resync_render_material`].
const PROBE: &str = "Harness Index Probe";

/// Saves [`PROBE`] with the refractive index `index` through the material editor opened on
/// `opened` ("" is the blank form) and leaves the editor closed.
fn saved_probe(ui: &MainWindow, opened: &str, index: f32) -> Result<(), String> {
    require(
        material_editor::open_on(ui, opened),
        "the material editor did not open",
    )?;
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_material_name_edited(PROBE.into());
    let saved = save_probe(ui, PROBE, index);
    if viewport.get_material_editor_open() {
        viewport.set_material_editor_open(false);
        viewport.invoke_material_editor_closed();
    }
    pump(100);
    require(saved, "the probe material was not saved")
}

/// A save of the custom material in use reaches the picture's traced index without editing the
/// design, and a resync of a picture that is in step changes nothing.
fn resync_render_material(ui: &MainWindow) -> Result<(), String> {
    saved_probe(ui, "", 1.77)?;
    design_on(ui, PROBE)?;
    if let Some(why) = traced_index_problem(1.77, harness_support::traced_refractive_index()) {
        return Err(why);
    }
    let design = harness_support::editor_design_dump();
    saved_probe(ui, PROBE, 1.60)?;
    reach(
        "the picture has the new numbers of the saved material",
        WORKER,
        || traced_index_problem(1.60, harness_support::traced_refractive_index()).is_none(),
    )?;
    let name = ui.global::<ViewportModel>().get_design_material_name();
    if name != PROBE {
        return Err(format!("the save gave the design the material {name:?}"));
    }
    let after_save = harness_support::editor_design_dump();
    if let Some(why) = design_problem(
        "a save of the material",
        design.as_deref(),
        after_save.as_deref(),
    ) {
        return Err(why);
    }
    let before = harness_support::render_material();
    ui.global::<EditorModel>().invoke_resync_render_material();
    pump(200);
    let after = harness_support::render_material();
    if after != before {
        return Err(format!(
            "a resync of a picture that is in step changed it from {before:?} to {after:?}"
        ));
    }
    an_edit_of_an_angle_replaces_no_color_list(ui)?;
    a_new_width_reaches_the_traced_stone_in_the_same_refresh(ui)
}

/// The row a tile pick hands back is a position in the list the Stone tab showed: on a sapphire
/// (Material Default, its variants, Custom) row 1 is a variant, and the design then shows that
/// row; row 0 gives the material's own color back. A typed refractive index keeps that row, and
/// with a typical pattern on the design it keeps the pattern too.
fn body_color_picked(ui: &MainWindow) -> Result<(), String> {
    design_on(ui, "sapphire")?;
    let editor = ui.global::<EditorModel>();
    let options: Vec<String> = editor
        .get_body_color_options()
        .iter()
        .map(String::from)
        .collect();
    if options.len() < 3 {
        return Err(format!(
            "a sapphire's Body Color list is {options:?}: expected Material Default, at least one variant and Custom"
        ));
    }
    for wanted in [1, 0] {
        editor.invoke_body_color_picked(wanted);
        if !wait_until(Duration::from_secs(5), || {
            editor.get_body_color_index() == wanted
        }) {
            return Err(format!(
                "applying row {wanted} of {options:?} left row {} chosen",
                editor.get_body_color_index()
            ));
        }
    }
    apply_with_the_combo_untouched(ui, &options)
}

/// Picks the first variant of the sapphire, then commits a typed refractive index: the tiles stay
/// on the variant (never "Material Default"), and after a typical pattern the stone still has its
/// pattern.
fn apply_with_the_combo_untouched(ui: &MainWindow, options: &[String]) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    editor.invoke_body_color_picked(1);
    if !wait_until(Duration::from_secs(5), || {
        editor.get_body_color_index() == 1
    }) {
        return Err("the first variant of the sapphire was not picked".to_owned());
    }
    let _ = editor.invoke_commit_ri_override("1.77".into());
    pump(400);
    let shown = usize::try_from(editor.get_body_color_index())
        .ok()
        .and_then(|row| options.get(row));
    if editor.get_body_color_index() != 1 || shown.is_some_and(|name| name == "Material Default") {
        return Err(format!(
            "an Apply with the combo untouched left row {} chosen, not the variant row 1",
            editor.get_body_color_index()
        ));
    }
    apply_typical(ui, 0)?;
    if !editor.get_design_material_is_zoned() {
        return Err("a typical pattern did not reach the design".to_owned());
    }
    let _ = editor.invoke_commit_ri_override("1.78".into());
    pump(400);
    if editor.get_design_material_is_zoned() {
        Ok(())
    } else {
        Err("an Apply of the material row dropped the stone's color pattern".to_owned())
    }
}

/// Whether a Slint color is not black (some channel above 30 of 255): a color editor that opens on
/// the stone's own color shows its rays, never black.
fn is_lit(color: slint::Color) -> bool {
    color.red().max(color.green()).max(color.blue()) > 30
}

/// Opening the editor on a plain sapphire seeds the sliders and the rows from the stone's own
/// colors (its Material Default read at the face-up path): the first row is not darker than L* 20
/// and its swatch is not black.
fn open_requested(ui: &MainWindow) -> Result<(), String> {
    open_editor(ui, "sapphire")?;
    let colour = ui.global::<BodyColorEditorModel>();
    if colour.get_tone() <= 20.0 {
        return Err(format!(
            "the editor of a plain sapphire opens on L* {}: black, not the stone's own color",
            colour.get_tone()
        ));
    }
    match colour.get_swatches().row_data(0) {
        Some(first) if is_lit(first) => Ok(()),
        other => Err(format!(
            "the first swatch of a plain sapphire's color editor is {other:?}"
        )),
    }
}

/// Closing the Stone tab's editor leaves no host with it.
fn close_requested(ui: &MainWindow) -> Result<(), String> {
    open_editor(ui, "sapphire")?;
    let colour = ui.global::<BodyColorEditorModel>();
    colour.invoke_close_requested(ColorEditorHost::StoneTab);
    if colour.get_open_host() == ColorEditorHost::None {
        Ok(())
    } else {
        Err(format!(
            "after Cancel the editor still belongs to {:?}",
            colour.get_open_host()
        ))
    }
}

/// Gives a sapphire a Custom Color: "Apply Color" on the untouched editor, until the design sits
/// on "Custom...".
///
/// # Errors
///
/// The editor never opened, or the Custom row did not become the design's.
pub(super) fn custom_color_on_sapphire(ui: &MainWindow) -> Result<(), String> {
    open_editor(ui, "sapphire")?;
    ui.global::<BodyColorEditorModel>()
        .invoke_apply_requested(ColorEditorHost::StoneTab);
    let editor = ui.global::<EditorModel>();
    let custom = pleochroma_editor::material::BODY_COLOR_CUSTOM_LABEL;
    let on_custom = || {
        usize::try_from(editor.get_body_color_index())
            .ok()
            .and_then(|row| editor.get_body_color_options().row_data(row))
            .is_some_and(|name| name.as_str() == custom)
    };
    if wait_until(Duration::from_secs(5), on_custom) {
        Ok(())
    } else {
        Err(format!(
            "after Apply Color the Body Color combo shows row {}, not {custom:?}",
            editor.get_body_color_index()
        ))
    }
}

/// "Apply Color" on the untouched editor of a plain sapphire stores a Custom Color: the Body Color
/// combo then sits on "Custom...", the readout names it, and the picture's Color dot is not black.
fn apply_requested(ui: &MainWindow) -> Result<(), String> {
    custom_color_on_sapphire(ui)?;
    let editor = ui.global::<EditorModel>();
    let readout = editor.get_body_color_readout();
    if !readout.as_str().contains("Custom") {
        return Err(format!(
            "the readout of an applied Custom Color is {readout:?}"
        ));
    }
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_render_color_refresh();
    pump(200);
    if viewport.get_render_color_has_swatch() && is_lit(viewport.get_render_color_current()) {
        Ok(())
    } else {
        Err("the picture's Color dot of the applied Custom Color is black".to_owned())
    }
}

// ---------------------------------------------------------------------------------------------
// Zoning: the stone's own pattern (Stone tab, the picture's Color popup)
// ---------------------------------------------------------------------------------------------

/// What the app said about a typical pattern that was pressed when `mark` was taken; `before` is
/// the design's revision read before the press.
///
/// # Errors
///
/// The app refused the zoning, or no answer came in time.
pub(super) fn typical_answer(
    ui: &MainWindow,
    mark: usize,
    before: Option<(u64, u64)>,
    index: i32,
) -> Result<(), String> {
    let zoning = ui.global::<Zoning>();
    let mut answer = None;
    reach("the typical zoning is matched", WORKER, || {
        // The card of a library view is read from the stone only when it is refreshed.
        if !zoning.get_typical_pattern_busy() {
            zoning.invoke_refresh_stone_pattern();
        }
        let messages: Vec<(String, String)> = harness_support::messages_since(mark)
            .into_iter()
            .map(|message| (message.kind, message.text))
            .collect();
        answer = ZoningPress {
            busy: zoning.get_typical_pattern_busy(),
            wanted: index,
            shown: zoning.get_typical_pattern_index(),
            messages: &messages,
        }
        .answer();
        answer.is_some()
    })?;
    match answer {
        Some(Err(text)) => Err(format!(
            "the app refused the typical zoning: \"{text}\" (design revision {before:?}, now {:?})",
            harness_support::design_revision()
        )),
        _ => Ok(()),
    }
}

/// Presses typical pattern `index` of the stone on view once and waits until the stone has it.
///
/// # Errors
///
/// A waiting edit did not land, or [`typical_answer`] says why the stone has no such pattern.
pub(super) fn apply_typical(ui: &MainWindow, index: i32) -> Result<(), String> {
    effects_settled(ui)?;
    let before = harness_support::design_revision();
    let mark = harness_support::message_mark();
    ui.global::<Zoning>().invoke_apply_typical_pattern(index);
    typical_answer(ui, mark, before, index)
}

/// The design on a sapphire with the first typical pattern of its species applied, so the stone
/// has a pattern of its own: the Stone tab offers "Reset to Material Pattern" and the picture's
/// color popup "Remove Zoning" (`Zoning.stone_pattern_overridden`). The states of
/// `states_color.rs` use it too.
///
/// # Errors
///
/// As [`design_on`], or the pattern never reached the design, or the stone is not listed as
/// overridden afterwards.
pub(super) fn zoned_sapphire(ui: &MainWindow) -> Result<(), String> {
    design_on(ui, "sapphire")?;
    apply_typical(ui, 0)?;
    let zoning = ui.global::<Zoning>();
    zoning.invoke_refresh_stone_pattern();
    pump(200);
    if zoning.get_stone_pattern_overridden() {
        Ok(())
    } else {
        Err("the stone with a typical pattern is not listed as having its own".to_owned())
    }
}

/// A library view shown as `wanted` (the pick "Show the Library Design As").
fn library_shown_as(ui: &MainWindow, wanted: &str) -> Result<(), String> {
    let viewport = ui.global::<ViewportModel>();
    let options: Vec<String> = viewport
        .get_material_options()
        .iter()
        .map(String::from)
        .collect();
    let name = option_named(&options, wanted)
        .and_then(|place| options.get(place))
        .ok_or_else(|| format!("the app offers no {wanted} to show a library design as"))?;
    viewport.invoke_library_material_chosen(name.as_str().into());
    let shown = format!("{name}|");
    reach(
        &format!("the picture shows the library design as {name}"),
        WORKER,
        || harness_support::render_material().is_some_and(|traced| traced.starts_with(&shown)),
    )
}

/// A library view of a sapphire that still has the single color picked for a diamond. A single
/// color picked while the stone was shown as a diamond stays when it is shown as a sapphire.
///
/// # Errors
///
/// No library row is held view-only, a material is not offered, a diamond offers no generic
/// color, the popup does not list the old color, or the open design changed.
pub(super) fn legacy_library_sapphire(ui: &MainWindow) -> Result<(), String> {
    library_view(ui)?;
    let before = harness_support::editor_design_dump();
    library_shown_as(ui, "Diamond")?;
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_render_color_refresh();
    pump(200);
    let first = viewport.get_render_color_preset_first();
    if first < 0 {
        return Err("a diamond's color popup offers no generic color".to_owned());
    }
    viewport.invoke_render_color_chosen(first + 2);
    library_shown_as(ui, "Sapphire")?;
    viewport.invoke_render_color_refresh();
    reach("the popup lists the old single color", WORKER, || {
        legacy_problem(
            viewport.get_render_color_legacy_index(),
            &viewport.get_render_color_legacy_note(),
        )
        .is_none()
    })?;
    let after = harness_support::editor_design_dump();
    design_problem(
        "the old single color of the library view",
        before.as_deref(),
        after.as_deref(),
    )
    .map_or(Ok(()), Err)
}

/// The picture shows a library design view-only, as a sapphire (the pick "Show the Library Design
/// As").
///
/// # Errors
///
/// No library row is held view-only, the app offers no sapphire, or the stone shown is not zonable
/// as one.
pub(super) fn library_sapphire(ui: &MainWindow) -> Result<(), String> {
    library_view(ui)?;
    library_shown_as(ui, "sapphire")?;
    ui.global::<ViewportModel>().invoke_render_color_refresh();
    let zoning = ui.global::<Zoning>();
    zoning.invoke_refresh_stone_pattern();
    pump(200);
    // The zoning state is read from the stone itself: a sapphire has typical patterns, a stone
    // that is not shown (or not resolved) is not enabled.
    if zoning.get_stone_pattern_enabled() && zoning.get_typical_pattern_labels().row_count() > 0 {
        Ok(())
    } else {
        Err(format!(
            "the library design shown as a sapphire offers no typical zoning ({})",
            zoning.get_stone_pattern_hint()
        ))
    }
}

/// [`library_sapphire`] with the sapphire's first typical zoning applied to the library view (a
/// view-only pattern: the Stone tab's pill lists it as the stone's own, so the popup offers "Edit
/// Zones..." and "Remove Zoning").
///
/// # Errors
///
/// As [`library_sapphire`], or the pattern never reached the view, or the stone is not listed as
/// having a pattern of its own afterwards, or the open design changed.
pub(super) fn zoned_library_sapphire(ui: &MainWindow) -> Result<(), String> {
    library_view(ui)?;
    let before = harness_support::editor_design_dump();
    library_sapphire(ui)?;
    apply_typical(ui, 0)?;
    let zoning = ui.global::<Zoning>();
    zoning.invoke_refresh_stone_pattern();
    pump(200);
    if !zoning.get_stone_pattern_overridden() {
        return Err("the library view took no typical pattern".to_owned());
    }
    let after = harness_support::editor_design_dump();
    design_problem(
        "the zoning of the library view",
        before.as_deref(),
        after.as_deref(),
    )
    .map_or(Ok(()), Err)
}

/// A typical pattern zones the stone: the design takes the zones and the stone is listed as
/// having a pattern of its own.
fn apply_typical_pattern(ui: &MainWindow) -> Result<(), String> {
    design_on(ui, "sapphire")?;
    if ui.global::<EditorModel>().get_design_material_is_zoned() {
        return Err("the plain sapphire is zoned before any pattern is applied".to_owned());
    }
    zoned_sapphire(ui)
}

/// "Reset to Material Pattern" / "Remove Zoning" takes the stone's own pattern away: the design is
/// not zoned any more, the stone is not listed as having a pattern of its own, and nothing warned.
fn reset_stone_pattern(ui: &MainWindow) -> Result<(), String> {
    zoned_sapphire(ui)?;
    let zoning = ui.global::<Zoning>();
    let editor = ui.global::<EditorModel>();
    let mark = harness_support::message_mark();
    zoning.invoke_reset_stone_pattern();
    if !wait_until(Duration::from_secs(5), || {
        !editor.get_design_material_is_zoned()
    }) {
        let toast = toast_error(mark).unwrap_or_else(|| "no toast".to_owned());
        return Err(format!(
            "the design is still zoned after the reset ({toast})"
        ));
    }
    zoning.invoke_refresh_stone_pattern();
    pump(200);
    if zoning.get_stone_pattern_overridden() {
        Err("the stone is still listed as having its own pattern after the reset".to_owned())
    } else {
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// ViewportModel: the picture's Color popup
// ---------------------------------------------------------------------------------------------

/// A row of the popup is a position in the list the popup showed: the first variant of a sapphire
/// is shown afterwards (never "Material Default"), and position 0 gives the material's own color
/// back.
fn render_color_chosen(ui: &MainWindow) -> Result<(), String> {
    design_on(ui, "sapphire")?;
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_render_color_refresh();
    pump(200);
    let Some(position) = viewport.get_render_color_row_indexes().row_data(1) else {
        return Err(
            "the popup lists no color variant of a sapphire after Material Default".to_owned(),
        );
    };
    viewport.invoke_render_color_chosen(position);
    if !wait_until(Duration::from_secs(5), || {
        viewport.get_render_color_index() == position
    }) {
        return Err(format!(
            "choosing position {position} left position {} shown",
            viewport.get_render_color_index()
        ));
    }
    if viewport.get_render_color_summary().as_str() == "Material Default" {
        return Err("a variant is shown as \"Material Default\"".to_owned());
    }
    viewport.invoke_render_color_chosen(0);
    if wait_until(Duration::from_secs(5), || {
        viewport.get_render_color_index() == 0
    }) {
        Ok(())
    } else {
        Err("position 0 did not give the material's own color back".to_owned())
    }
}

mod identity;
pub(super) mod variants_section;

use identity::{
    a_new_width_reaches_the_traced_stone_in_the_same_refresh,
    an_edit_of_an_angle_replaces_no_color_list, save_variant_requested, update_body_color_variant,
};

/// The rows that change the design: a fresh state for each.
const COLOR_EDITOR: &[Row] = checked_rows!(Editor, true;
    BodyColorEditorModel.axis_selected => axis_selected;
    BodyColorEditorModel.open_requested => open_requested;
    BodyColorEditorModel.close_requested => close_requested;
    BodyColorEditorModel.apply_requested => apply_requested;
    BodyColorEditorModel.suggest_variant_name => suggest_variant_name;
    EditorModel.convert_to_nearest_variant => convert_to_nearest_variant;
    EditorModel.body_color_picked => body_color_picked;
    EditorModel.resync_render_material => resync_render_material;
    ViewportModel.render_color_chosen => render_color_chosen;
    Zoning.apply_typical_pattern => apply_typical_pattern;
    Zoning.reset_stone_pattern => reset_stone_pattern;
);

/// These checks open their own native document before doing any color work.
const NATIVE_COLOR_IDENTITY: &[Row] = checked_rows!(Startup, true;
    BodyColorEditorModel.save_variant_requested => save_variant_requested;
    EditorModel.update_body_color_variant => update_body_color_variant;
);

/// The native color checks supply their own answers for each Open and Save As.
pub(super) fn owns_picker_answers(row: &Row) -> bool {
    row.setup == Setup::Startup
        && row.fresh
        && matches!(row.invoke, Invoke::Checked(_))
        && NATIVE_COLOR_IDENTITY
            .iter()
            .any(|native| row.model == native.model && row.callback == native.callback)
}

/// Every row of this file, in run order.
pub fn rows() -> Vec<&'static Row> {
    [variants_section::COLOR_VARIANTS_SECTION, COLOR_EDITOR, NATIVE_COLOR_IDENTITY]
        .into_iter()
        .flatten()
        .collect()
}
