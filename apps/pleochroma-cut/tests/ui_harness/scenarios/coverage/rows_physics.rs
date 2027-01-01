//! The direct-invoke rows of the Render Physics controls.
//!
//! The tier Surface Finish edits (`SurfaceModel`), the Faceting Machine preference
//! (`FacetingMachineModel`), the Stone tab's Inclusions, Play-of-Color and Abraded Edges groups
//! (`RenderEffectsModel`) and the Gem Material Editor's Inclusion Families and
//! Play-of-Color sections (`InclusionFamiliesModel`, `StructureParamsModel`).
//! `AxisCurvesModel`'s seed and readout callbacks have their rows in `rows_editor.rs`.
//!
//! A few rows are CHECKED (`rows_checked.rs` style): a material that offers the control is
//! given to the design first, so the handler reaches its success path and the row asserts what it
//! sets. The others are plain rows with the empty value of each parameter type: without a dialog
//! open or a stone that offers the control, the handlers answer "nothing here" and must neither
//! panic nor change the design; the passes of `states_physics.rs` drive the controls themselves.

use super::{
    common::design_on,
    table::{Invoke, Row, Setup},
};
use crate::support::{
    WindowView,
    app::{pump, wait_until},
    effects::Credit,
};
use pleochroma_cut::{harness_routes::control::Control, *};
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model};
use std::time::Duration;

// ---------------------------------------------------------------------------------------------
// Editor group, checked rows
// ---------------------------------------------------------------------------------------------

/// The first inclusion preset of a sapphire: the design takes it.
fn inclusion_preset(ui: &MainWindow) -> Result<(), String> {
    design_on(ui, "sapphire")?;
    let effects = ui.global::<RenderEffectsModel>();
    effects.invoke_refresh();
    if !wait_until(Duration::from_secs(10), || {
        effects.get_inclusion_preset_names().row_count() > 0
    }) {
        return Err("a sapphire offers no inclusion preset".to_owned());
    }
    let name = effects
        .get_inclusion_preset_names()
        .row_data(0)
        .unwrap_or_default();
    effects.invoke_inclusion_preset_chosen(name.clone());
    pump(300);
    if effects.get_inclusion_preset() != name {
        return Err(format!(
            "the preset {name} was not kept (the group shows {:?})",
            effects.get_inclusion_preset()
        ));
    }
    Ok(())
}

/// Reseed on a precious opal with Play-of-Color on: the seed changes and nothing else does.
fn structure_reseed(ui: &MainWindow) -> Result<(), String> {
    design_on(ui, "precious opal")?;
    let effects = ui.global::<RenderEffectsModel>();
    effects.invoke_refresh();
    if !wait_until(Duration::from_secs(10), || {
        effects.get_structure_available()
    }) {
        return Err("a precious opal offers no Play-of-Color group".to_owned());
    }
    effects.set_structure_on(true);
    effects.invoke_structure_edited();
    pump(300);
    // The card's and the Material Editor's pattern entries are the shared labels.
    let expected = ["Pinfire", "Harlequin", "Broad Flash"];
    for (place, labels) in [
        ("card", effects.get_structure_pattern_labels()),
        (
            "Material Editor",
            ui.global::<StructureParamsModel>().get_pattern_labels(),
        ),
    ] {
        let labels: Vec<String> = labels.iter().map(String::from).collect();
        if labels != expected {
            return Err(format!("the {place} lists the patterns {labels:?}"));
        }
    }
    let note = effects.get_structure_ray_traced_note();
    if note != "Ray-Traced ignores Play-of-Color. Switch to Path-Traced to see it." {
        return Err(format!("the Ray-Traced note reads {note:?}"));
    }
    let card = || {
        (
            effects.get_structure_on(),
            effects.get_structure_pattern(),
            effects.get_structure_low_nm(),
            effects.get_structure_high_nm(),
            effects.get_structure_purity(),
            effects.get_structure_coverage(),
        )
    };
    let kept = card();
    let before = effects.get_structure_seed();
    effects.invoke_structure_reseed();
    pump(300);
    if effects.get_structure_seed() == before {
        return Err(format!("Reseed left the seed at {before}"));
    }
    if card() != kept {
        return Err(format!(
            "Reseed changed the card from {kept:?} to {:?}",
            card()
        ));
    }
    Ok(())
}

/// "Wide" in the Faceting Machine preference: the sweep name follows.
fn sweep_preset(ui: &MainWindow) -> Result<(), String> {
    let machine = ui.global::<FacetingMachineModel>();
    machine.invoke_sweep_preset_chosen(2);
    pump(300);
    let preset = machine.get_sweep_preset();
    if preset != 2 {
        return Err(format!("the sweep name is {preset}, not 2 (Wide)"));
    }
    Ok(())
}

/// "Reset to the Plain Machine" after a mast to the side: the arm points at the lap centre again.
fn machine_reset(ui: &MainWindow) -> Result<(), String> {
    let machine = ui.global::<FacetingMachineModel>();
    machine.set_mast_distance_mm(30.0);
    machine.invoke_value_changed();
    pump(200);
    machine.invoke_reset_requested();
    pump(300);
    let mast = machine.get_mast_distance_mm();
    if mast.abs() > 0.01 {
        return Err(format!("the mast is still {mast} mm from the lap center"));
    }
    Ok(())
}

fn material_draft_survives_reference_preview(ui: &MainWindow) -> Result<(), String> {
    let viewport = ui.global::<ViewportModel>();
    let values = crate::support::material_editor::Values {
        ri: 1.77,
        dispersion: 0.02,
        birefringence: -0.008,
        system: 3,
        character: 2,
        gravity: 3.9,
        ..Default::default()
    };
    let fixture = |name| crate::support::material_editor::save_new(ui, name, &values);
    if !fixture("Harness Material A") || !fixture("Harness Material B") {
        return Err("The material fixtures were not saved".to_owned());
    }
    if !crate::support::material_editor::open_on(ui, "Harness Material A") {
        return Err("The material editor did not open".to_owned());
    }
    viewport.set_gem_data_care("Care edited on material A".into());
    let axis = ui.global::<CrystalAxisEditorModel>();
    axis.set_axis_mode(1);
    axis.set_tilt_deg(31);
    axis.set_azimuth_deg(47);
    let families = ui.global::<InclusionFamiliesModel>();
    families.invoke_add_family();
    viewport.invoke_preview_material_chosen("Harness Material B".into());
    viewport.invoke_selected_material_changed();
    if viewport.get_gem_data_care() != "Care edited on material A"
        || axis.get_tilt_deg() != 31
        || families.get_rows().row_count() != 1
    {
        return Err("Previewing material B replaced the open draft".to_owned());
    }
    viewport.invoke_material_name_edited("Copy under another name".into());
    let mark = harness_support::message_mark();
    if viewport.get_material_name_matches_source()
        || crate::support::save_custom_material(ui, |viewport| {
            viewport.invoke_delete_custom_material("Harness Material A".into());
        })
        || !viewport.get_material_editor_open()
    {
        return Err(
            "A pending rename allowed the draft to delete the original material".to_owned(),
        );
    }
    require_material_error(
        mark,
        "Delete removes the saved material this editor was opened on. Put its name back first.",
    )?;
    viewport.invoke_material_name_edited("   ".into());
    let mark = harness_support::message_mark();
    if save_material_draft(ui, "   ") || !viewport.get_material_editor_open() {
        return Err("A blank save was accepted or closed the material editor".to_owned());
    }
    require_material_error(mark, "A material name is required.")?;
    viewport.invoke_material_name_edited("Harness Material A".into());
    overwrite_material_draft(ui, "Harness Material A")?;
    if !crate::support::material_editor::open_on(ui, "Harness Material A") {
        return Err("The saved material did not open again".to_owned());
    }
    if viewport.get_gem_data_care() != "Care edited on material A"
        || axis.get_tilt_deg() != 31
        || families.get_rows().row_count() != 1
    {
        return Err(
            "The saved material did not retain the edits made before switching preview".to_owned(),
        );
    }
    Ok(())
}

fn require_material_error(mark: usize, sentence: &str) -> Result<(), String> {
    let messages = harness_support::messages_since(mark);
    let logged = matches!(messages.as_slice(), [only]
        if only.window == "MainWindow" && only.kind == "error" && only.text == sentence);
    let shown = harness_support::shown_problem()
        .is_some_and(|card| card.window == "MainWindow" && card.kind == "error" && card.text == sentence);
    if logged && shown && harness_support::dismiss_message(sentence) {
        Ok(())
    } else {
        Err(format!("Expected one visible material error {sentence:?}; logged {messages:?}"))
    }
}

/// Drives the save callback and leaves any overwrite question for the actual dialog button.
fn save_material_draft(ui: &MainWindow, name: &str) -> bool {
    crate::support::save_custom_material(ui, |viewport| {
        viewport.invoke_save_custom_material(name.into(), 1.77, 0.02, -0.008, 0, 3, 2, 0.0, 3.9, false);
    })
}

fn overwrite_material_draft(ui: &MainWindow, name: &str) -> Result<(), String> {
    let viewport = ui.global::<ViewportModel>();
    if save_material_draft(ui, name) || viewport.get_material_overwrite_asked() != name {
        return Err(format!("Saving {name:?} did not ask for overwrite before writing"));
    }
    let view = WindowView::of("MainWindow", ui);
    let buttons = Control::named("Overwrite")
        .inside_component("ConfirmActionDialog")
        .find_all(&view);
    let [button] = buttons.as_slice() else {
        return Err("The overwrite question did not show one enabled Overwrite button".to_owned());
    };
    let credit = Credit::pressed(&view.root, button);
    let saved = crate::support::save_custom_material(ui, |_| button.invoke_accessible_default_action());
    let closed = saved && wait_until(Duration::from_secs(10), || {
        viewport.get_material_overwrite_asked().is_empty() && !viewport.get_material_editor_open()
    });
    credit.judge(closed);
    if closed {
        Ok(())
    } else {
        Err(format!("Confirming overwrite did not save {name:?} and close the editor"))
    }
}

fn material_lch_result_keeps_its_rgb(ui: &MainWindow) -> Result<(), String> {
    const NAME: &str = "Harness LCh Result";
    if !crate::support::material_editor::open_on(ui, "") {
        return Err("The material editor did not open on a blank form".to_owned());
    }
    let physics = ui.global::<PhysicscolorModel>();
    physics.invoke_dialog_opened();
    physics.invoke_fixed_color_picked(0.18, 0.33, 0.67);
    ui.global::<ViewportModel>()
        .invoke_material_name_edited(NAME.into());
    if !crate::support::save_custom_material(ui, |viewport| {
        viewport.invoke_save_custom_material(
            NAME.into(),
            1.7,
            0.01,
            0.0,
            9,
            0,
            0,
            0.0,
            0.0,
            false,
        );
    }) {
        return Err("The picked color could not be saved".to_owned());
    }
    let stored = Database::new(harness_support::database_path().to_str())
        .and_then(|db| db.get_custom_materials())
        .map_err(|error| format!("the library cannot be read: {error:#}"))?
        .into_iter()
        .find(|row| row.name == NAME)
        .and_then(|row| row.color_recipe_json)
        .ok_or("The saved material holds no color")?;
    let json: serde_json::Value =
        serde_json::from_str(&stored).map_err(|error| error.to_string())?;
    let rgb: [f32; 3] =
        serde_json::from_value(json["fantasy_rgb"].clone()).map_err(|error| error.to_string())?;
    if rgb.map(f32::to_bits) != [0.18_f32, 0.33, 0.67].map(f32::to_bits) {
        return Err(format!("The accepted LCh result changed its RGB: {json}"));
    }
    Ok(())
}

/// Lets Tab bring the keyboard to a control or the root of the actual Material Editor.
fn material_editor_holds_keyboard(ui: &MainWindow) -> Result<(), String> {
    let window = ui.window();
    let held = || {
        WindowView::of("MainWindow", ui).root.query_descendants().match_inherits("MaterialEditorDialog")
            .find_first().is_some_and(|dialog| {
                harness_support::keyboard_holder(window) == KeyboardHolder::Control
                    && harness_support::focus_is_in(window, &dialog)
            })
    };
    let batch = ui.global::<BatchModel>();
    if !ui.global::<ViewportModel>().get_material_editor_open()
        || batch.get_preview_visible() || batch.get_preview_confirming()
        || harness_support::open_popup(window).is_some()
    {
        return Err(format!("The Material Editor is not the active dialog. Focus {:?}, preview visible {}, confirming {}",
            harness_support::focus_path(window), batch.get_preview_visible(), batch.get_preview_confirming()));
    }
    for _ in 0..80 {
        if held() {
            return Ok(());
        }
        uiprobe::view::press(window, "Tab").map_err(|error| format!("{error:?}"))?;
    }
    Err(format!(
        "Tab did not give the Material Editor its keys. Focus {:?}, holder {:?}",
        harness_support::focus_path(window),
        harness_support::keyboard_holder(window),
    ))
}

/// Owned values of the optics form, including the coefficients and both comparison baselines
/// restored with a recipe. Float bits make the comparison as exact as the stored draft.
#[derive(Debug, PartialEq, Eq)]
struct RecipeOptics {
    values: [u32; 5],
    choices: [i32; 9],
    coefficients: [String; 30],
    dispersion_left_at: Vec<u32>,
    axes_left_at: Vec<u32>,
}

impl RecipeOptics {
    fn read(physics: &PhysicscolorModel<'_>) -> Result<Self, String> {
        let values = physics.get_draft_values().iter().map(f32::to_bits).collect::<Vec<_>>();
        let choices = physics.get_draft_choices().iter().collect::<Vec<_>>();
        let coefficients = physics.get_draft_coefficients().iter()
            .map(|text| text.to_string()).collect::<Vec<_>>();
        let dispersion_left_at = physics.get_draft_dispersion_left_at().iter()
            .map(f32::to_bits).collect::<Vec<_>>();
        let axes_left_at = physics.get_draft_axes_left_at().iter()
            .map(f32::to_bits).collect::<Vec<_>>();
        if !matches!(dispersion_left_at.len(), 0 | 2) || !matches!(axes_left_at.len(), 0 | 5) {
            return Err("The draft has an incomplete optics comparison baseline".to_owned());
        }
        Ok(Self {
            values: values.try_into().map_err(|_| "The draft did not supply five optics values")?,
            choices: choices.try_into().map_err(|_| "The draft did not supply nine optics choices")?,
            coefficients: coefficients.try_into().map_err(|_| "The draft did not supply thirty coefficients")?,
            dispersion_left_at,
            axes_left_at,
        })
    }
}

/// A host and its optics as shown before the history actions.
struct RecipeDraft {
    host: i32,
    optics: RecipeOptics,
    can_undo: bool,
}

impl RecipeDraft {
    fn observe(physics: &PhysicscolorModel<'_>, host: i32) -> Result<Self, String> {
        if physics.get_host_index() != host || !physics.get_active() || physics.get_can_redo() {
            return Err(format!("Recipe host {host} is not active with an empty redo stack"));
        }
        Ok(Self {
            host,
            optics: RecipeOptics::read(physics)?,
            can_undo: physics.get_can_undo(),
        })
    }

    fn require(
        &self,
        physics: &PhysicscolorModel<'_>,
        action: &str,
        can_redo: bool,
        serial: i32,
    ) -> Result<(), String> {
        if wait_until(Duration::from_secs(5), || {
            physics.get_active() && physics.get_host_index() == self.host
                && physics.get_can_undo() == self.can_undo && physics.get_can_redo() == can_redo
                && physics.get_restore_serial() == serial
                && RecipeOptics::read(physics).as_ref() == Ok(&self.optics)
        }) {
            return Ok(());
        }
        Err(format!(
            "{action} did not restore host {} and its optics exactly once. Host {}, undo {}, redo {}, \
             restore serial {} (expected {serial}), optics {:?} (expected {:?})",
            self.host, physics.get_host_index(), physics.get_can_undo(), physics.get_can_redo(),
            physics.get_restore_serial(), RecipeOptics::read(physics), self.optics,
        ))
    }
}

fn press_recipe_redo_shortcuts(ui: &MainWindow, ruby: &RecipeDraft, garnet: &RecipeDraft) -> Result<(), String> {
    let physics = ui.global::<PhysicscolorModel>();
    let serial = physics.get_restore_serial();
    physics.invoke_undo();
    ruby.require(&physics, "Direct Undo", true, serial.wrapping_add(1))?;
    physics.invoke_redo();
    garnet.require(&physics, "Direct Redo", false, serial.wrapping_add(2))?;

    for (undo, redo) in [
        ("Ctrl+Z", "Ctrl+Shift+Z"),
        ("Meta+Z", "Meta+Shift+Z"),
        ("Ctrl+Z", "Ctrl+Y"),
        ("Meta+Z", "Meta+Y"),
    ] {
        recipe_shortcut(ui, &physics, undo, ruby, true)?;
        recipe_shortcut(ui, &physics, redo, garnet, false)?;
    }
    Ok(())
}

fn recipe_shortcut(
    ui: &MainWindow,
    physics: &PhysicscolorModel<'_>,
    shortcut: &str,
    expected: &RecipeDraft,
    can_redo: bool,
) -> Result<(), String> {
    material_editor_holds_keyboard(ui)?;
    if !physics.get_show_physics_section() {
        return Err(format!("The Physics section was hidden before {shortcut}"));
    }
    let serial = physics.get_restore_serial();
    uiprobe::view::press(ui.window(), shortcut).map_err(|error| format!("{error:?}"))?;
    expected.require(physics, shortcut, can_redo, serial.wrapping_add(1))
}

fn redo_material_recipe_shortcuts(ui: &MainWindow) -> Result<(), String> {
    let catalogue = pleochroma::optics::chromophore::ChromophoreCatalogue::global();
    let host = |name| {
        catalogue
            .hosts
            .iter()
            .position(|host| host.id == name)
            .and_then(|index| i32::try_from(index).ok())
            .ok_or_else(|| format!("No host {name}"))
    };
    let ruby = host("corundum")?;
    let garnet = host("garnet_pyralspite")?;
    let _section = harness_support::hold_physics_section();
    ui.set_active_tab(0);
    ui.invoke_active_tab_changed();
    let viewport = ui.global::<ViewportModel>();
    if !crate::support::material_editor::open_on(ui, "Ruby") {
        return Err("The material editor did not open on Ruby".to_owned());
    }
    let design_material = viewport.get_design_material_name();
    let design_before = harness_support::editor_design_dump();
    let physics = ui.global::<PhysicscolorModel>();
    physics.invoke_host_selected(ruby);
    physics.invoke_set_mode(true, 0);
    if !wait_until(Duration::from_secs(5), || {
        physics.get_host_index() == ruby && physics.get_active() && !physics.get_solving()
    }) {
        return Err("The Ruby recipe did not settle before the garnet host was selected".to_owned());
    }
    let ruby = RecipeDraft::observe(&physics, ruby)?;

    let prefill = physics.get_prefill_serial();
    physics.invoke_host_selected(garnet);
    if !wait_until(Duration::from_secs(5), || {
        physics.get_host_index() == garnet
            && physics.get_prefill_serial() == prefill.wrapping_add(1)
            && physics.get_can_undo()
            && RecipeOptics::read(&physics).is_ok_and(|draft| draft.values != ruby.optics.values)
    }) {
        return Err(format!(
            "Selecting garnet did not prefill distinct optics and create an Undo. Ruby {:?}, current {:?}",
            ruby.optics.values.map(f32::from_bits), RecipeOptics::read(&physics),
        ));
    }
    let garnet = RecipeDraft::observe(&physics, garnet)?;
    press_recipe_redo_shortcuts(ui, &ruby, &garnet)?;
    if viewport.get_design_material_name() != design_material
        || harness_support::editor_design_dump() != design_before
    {
        return Err("A material editor shortcut changed the underlying design".to_owned());
    }
    save_redone_recipe(ui, &physics, &garnet)
}

fn save_redone_recipe(
    ui: &MainWindow,
    physics: &PhysicscolorModel<'_>,
    garnet: &RecipeDraft,
) -> Result<(), String> {
    let name = "Harness Retained Garnet Optics";
    let viewport = ui.global::<ViewportModel>();
    let restored = RecipeOptics::read(physics)?;
    let [ri, dispersion, birefringence, gravity, delta] = restored.values.map(f32::from_bits);
    viewport.invoke_material_name_edited(name.into());
    if !crate::support::save_custom_material(ui, |viewport| {
        viewport.invoke_save_custom_material(
            name.into(), ri, dispersion, birefringence, 0, restored.choices[0],
            restored.choices[1], delta, gravity, false,
        );
    }) {
        return Err("The redone material recipe could not be saved".to_owned());
    }
    if !crate::support::material_editor::open_on(ui, name) {
        return Err("The saved recipe did not open again".to_owned());
    }
    let reopened = [
        viewport.get_selected_custom_material_ri(),
        viewport.get_selected_custom_material_dispersion(),
        viewport.get_selected_custom_material_birefringence(),
        viewport.get_selected_custom_material_specific_gravity(),
        viewport.get_selected_custom_material_biaxial_delta_beta_alpha(),
    ];
    let choices = [
        viewport.get_selected_custom_material_crystal_system_idx(),
        viewport.get_selected_custom_material_optical_character_idx(),
    ];
    if viewport.get_material_draft_source() != name || !viewport.get_selected_custom_material_valid()
        || physics.get_host_index() != garnet.host || !physics.get_active()
        || reopened.map(f32::to_bits) != garnet.optics.values
        || choices != garnet.optics.choices[..2]
    {
        return Err(format!(
            "The saved material did not reopen with the original garnet recipe and optics. \
             Host {}, optics {reopened:?}, choices {choices:?}; expected host {}, optics {:?}, choices {:?}",
            physics.get_host_index(), garnet.host, garnet.optics.values.map(f32::from_bits),
            &garnet.optics.choices[..2],
        ));
    }
    Ok(())
}

const PHYSICS_CHECKED: &[Row] = checked_rows!(Editor, true;
    PhysicscolorModel.redo => redo_material_recipe_shortcuts;
    ViewportModel.save_custom_material => material_draft_survives_reference_preview;
    PhysicscolorModel.fixed_color_picked => material_lch_result_keeps_its_rgb;
    RenderEffectsModel.inclusion_preset_chosen => inclusion_preset;
    RenderEffectsModel.structure_reseed => structure_reseed;
    FacetingMachineModel.sweep_preset_chosen => sweep_preset;
    FacetingMachineModel.reset_requested => machine_reset;
);

// ---------------------------------------------------------------------------------------------
// Editor group, plain rows
// ---------------------------------------------------------------------------------------------

/// Editor setup, Main window, shared state.
const PHYSICS_MAIN_SHARED: &[Row] = rows!(MainWindow, Main, Editor, false;
    SurfaceModel.invoke_grade_chosen(Default::default(), Default::default());
    SurfaceModel.invoke_controls_changed(Default::default());
    SurfaceModel.invoke_no_sweep_set(Default::default(), Default::default());
    SurfaceModel.invoke_facet_picked(Default::default(), Default::default());
    SurfaceModel.invoke_overlay_changed();
    FacetingMachineModel.invoke_value_changed();
    RenderEffectsModel.invoke_inclusions_edited();
    RenderEffectsModel.invoke_structure_edited();
    RenderEffectsModel.invoke_edges_edited();
    RenderEffectsModel.invoke_silk_toggled(Default::default());
    RenderEffectsModel.invoke_refresh();
    InclusionFamiliesModel.invoke_add_family();
    InclusionFamiliesModel.invoke_remove_family(Default::default());
    InclusionFamiliesModel.invoke_edit_family(Default::default(), Default::default(), Default::default());
    InclusionFamiliesModel.invoke_notes(slint::ModelRc::default(), Default::default());
    InclusionFamiliesModel.invoke_signature(slint::ModelRc::default());
    StructureParamsModel.invoke_load_defaults(Default::default());
    StructureParamsModel.invoke_reseed();
    Zoning.invoke_template_chosen(slint::SharedString::default());
);

/// Every row of this file, in run order.
pub fn rows() -> Vec<&'static Row> {
    [PHYSICS_MAIN_SHARED, PHYSICS_CHECKED]
        .into_iter()
        .flatten()
        .collect()
}
