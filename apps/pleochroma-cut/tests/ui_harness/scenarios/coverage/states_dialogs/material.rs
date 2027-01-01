//! The states of the material editor, and the helpers that open and fill it for the other state
//! tables.

use super::super::overlay_states::{
    Base, NONE, Scope, State, deny, edit_tab, field, press_until, seen, shows,
    state, to_mark,
};
use crate::support::{
    HarnessApp,
    app::pump,
    driving, material_editor, reach,
    smoke::{DenyMatch, DenyRule},
};
use pleochroma::optics::dispersion::DispersionModel;
use pleochroma_cut::{BodyColorEditorModel, ViewportModel, harness_routes::control::Control, harness_support};
use pleochroma_cut_core::native::dispersion_model_to_json;
use pleochroma_vault::db::sqlite::{CustomMaterialParams, Database};
use slint::{ComponentHandle, Model};
use std::time::Duration;

pub(super) const ZONED_MATERIAL: &str = "Harness Stored Color Zones";

/// The "Copy From" lists of the material editor fill the fields and show their first entry again,
/// so a pick of them can never show a change.
pub(in super::super) const DENY_COPY_FROM: &[DenyRule] = &[deny(
    DenyMatch::Contains,
    "coefficients from a built-in material",
    "a list of actions: it fills the fields and shows its first entry again",
)];

/// Opens the Gem Material Editor over the Design place.
///
/// # Errors
///
/// The editor did not open.
pub(in super::super) fn material_open(a: &HarnessApp) -> Result<(), String> {
    edit_tab(a);
    if !crate::support::material_editor::open_on_design(a.ui()) {
        return Err("the material editor did not open".to_owned());
    }
    pump(300);
    seen(a, Control::component("MaterialEditorDialog"))
}

/// Writes the color recipe `json` into the stored row of `name`: the editor saves only the
/// recipe its own controls hold, and an aged one cannot be made there.
fn store_recipe(name: &str, json: &str) -> Result<(), String> {
    let path = harness_support::database_path();
    let db = Database::new(path.to_str()).map_err(|error| format!("{error:#}"))?;
    let mut row = db
        .get_custom_material(name)
        .map_err(|error| format!("{error:#}"))?
        .ok_or_else(|| format!("no material {name:?} is stored"))?;
    row.color_recipe_json = Some(json.to_owned());
    db.save_custom_material(&CustomMaterialParams::from(&row))
        .map(drop)
        .map_err(|error| format!("{error:#}"))
}

/// Saves a custom material through the editor's own callback ("Save & Apply") and selects it, so
/// the dialog opens on it: Delete is enabled and the optics fields hold its values.
///
/// # Errors
///
/// The material was not saved, never appeared in the list or was not selected.
pub(in super::super) fn saved_material(
    a: &HarnessApp,
    name: &str,
    crystal: i32,
    character: i32,
    birefringence: f32,
    delta: f32,
    color_json: &str,
) -> Result<(), String> {
    edit_tab(a);
    let viewport = a.ui().global::<ViewportModel>();
    let values = crate::support::material_editor::Values {
        ri: 1.9,
        dispersion: 0.02,
        birefringence,
        system: crystal,
        character,
        delta,
        gravity: 3.5,
        apply: true,
        ..Default::default()
    };
    if !crate::support::material_editor::save_new(a.ui(), name, &values) {
        return Err(format!("the material {name:?} was not saved"));
    }
    if !color_json.is_empty() {
        store_recipe(name, color_json)?;
    }
    reach("the material is in the list", Duration::from_secs(10), || {
        viewport
            .get_material_options()
            .iter()
            .any(|option| option.as_str() == name)
    })?;
    if viewport.get_traced_material_name().as_str() != name {
        if viewport.get_shows_editor_design() {
            viewport.invoke_preview_material_chosen(name.into());
        } else {
            viewport.invoke_library_material_chosen(name.into());
        }
    }
    pump(200);
    // The editor fills its fields from the material on the view when it opens.
    reach(
        "the saved material is on the view",
        Duration::from_secs(5),
        || viewport.get_view_material_name().as_str() == name,
    )
}

/// A saved biaxial material: Delete (the name is an existing custom one), the Overwrite question
/// behind both Save buttons and the "Biaxial n 2 - n 1" slider exist.
fn biaxial_material(a: &HarnessApp) -> Result<(), String> {
    let delete = Control::named("Delete").inside_component("MaterialEditorDialog");
    to_mark(a, delete, |a| {
        // Orthorhombic, Biaxial (+), birefringence 0.01, n_beta - n_alpha 0.004.
        saved_material(a, "Harness Biaxial", 4, 3, 0.01, 0.004, "")?;
        material_open(a)
    })
}

/// The Dispersion section opens on the saved material's curve and shows the field `mark`.
fn coefficients(a: &HarnessApp, curve: &DispersionModel, mark: &str) -> Result<(), String> {
    to_mark(a, field(mark), |a| {
        edit_tab(a);
        let name = format!("Harness {mark}");
        let values = material_editor::Values {
            ri: curve.n_d(),
            dispersion: curve.delta_f_c(),
            ..material_editor::Values::default()
        };
        if !material_editor::save_new(a.ui(), &name, &values) {
            return Err(format!("the material {name:?} was not saved"));
        }
        let path = harness_support::database_path();
        let file = path.to_str().ok_or("the harness library path is not UTF-8")?;
        let db = Database::new(Some(file)).map_err(|why| format!("{why:#}"))?;
        let mut row = db
            .get_custom_material(&name)
            .map_err(|why| format!("{why:#}"))?
            .ok_or("the material for the coefficient fields is missing")?;
        row.dispersion_model_json = Some(dispersion_model_to_json(curve));
        db.save_custom_material(&CustomMaterialParams::from(&row))
            .map_err(|why| format!("{why:#}"))?;
        if !material_editor::open_on(a.ui(), &name) {
            return Err("the material editor did not open on the saved curve".to_owned());
        }
        driving::scroll_to(a, "MaterialEditorDialog", field(mark))
    })
}

/// The body-color editor ("Pick...") with its hue / saturation / brightness picker open ("Use
/// Picker..."); the plain editor is covered by `states_reach.rs`. Apply Color needs the first
/// solve of the background thread, so the state waits for it.
fn lch_editor(a: &HarnessApp) -> Result<(), String> {
    let hide = Control::named("Hide Picker");
    to_mark(a, hide, |a| {
        material_open(a)?;
        let colour = a.ui().global::<BodyColorEditorModel>();
        press_until(a, Control::named("Pick..."), "the color editor is open", || {
            shows(a, Control::named("Use Picker..."))
        })?;
        reach(
            "the color editor has its first solution",
            Duration::from_secs(15),
            || colour.get_has_solution() && !colour.get_busy(),
        )?;
        // The pressed element is the TipButton's inner Button, whose id is not the site's: record
        // the site once the press took.
        press_until(a, Control::named("Use Picker..."), "the picker is open", || {
            shows(a, hide)
        })?;
        crate::support::coverage::record_site_id("LchEditor::tip-button-picker-open");
        pump(250);
        Ok(())
    })
}

/// The physics color section the way a user meets "Update to Current Data" and "Redo": a saved
/// material whose recipe was built with older catalogue data is opened (the badge comes from
/// `ColorMode::data_outdated`, nobody sets it), one edit is made and undone. The edit updates the
/// recipe to the current data version, so the undo, which restores the stored recipe exactly, is
/// what brings the badge back; it is also the last action, so Redo stays enabled.
#[cfg(feature = "physical-color")]
mod physics {
    use super::{
        ComponentHandle, Control, Duration, HarnessApp, Model, material_open, press_until, pump,
        reach, saved_material, to_mark,
    };
    use crate::scenarios::coverage::overlay_states::slider;
    use crate::support::waits::WORKER;
    use pleochroma::optics::chromophore::{
        ChromophoreCatalogue, ColorRecipe, ResolvedBands, resolve,
    };
    use pleochroma_cut::PhysicscolorModel;
    use pleochroma_cut_core::material::ColorMode;

    /// A stored recipe for a ruby-like corundum, built with the data of the version before.
    fn aged_recipe() -> Result<String, String> {
        let catalogue = ChromophoreCatalogue::global();
        let mut recipe = ColorRecipe::new("corundum", catalogue.data_version);
        recipe.set_amount("Cr", 0.3);
        if let Ok((tensor, _)) = resolve(&recipe, catalogue) {
            recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
        }
        recipe.data_version = catalogue.data_version.saturating_sub(1);
        ColorMode::physics(recipe, [0.0; 3])
            .try_to_json()
            .map_err(|error| format!("the harness recipe does not serialise: {error}"))
    }

    fn settled(model: &PhysicscolorModel<'_>, what: &str, fact: impl Fn() -> bool) -> Result<(), String> {
        reach(what, WORKER, || fact() && !model.get_solving())
    }

    /// Presses the chip or button `label` once `fact` holds.
    fn press_when(
        a: &HarnessApp,
        model: &PhysicscolorModel<'_>,
        label: &str,
        what: &str,
        fact: impl Fn() -> bool,
        after: impl Fn() -> bool,
    ) -> Result<(), String> {
        settled(model, what, fact)?;
        let chip = Control::named(label).inside_component("MaterialEditorDialog");
        press_until(a, chip, label, || after() && !model.get_solving())
    }

    /// The edits and the Undo and Redo presses, which must stay the last two.
    fn edit_recipe(a: &HarnessApp) -> Result<(), String> {
        let model = a.ui().global::<PhysicscolorModel>();
        // The dialog's own open rebuilds the state from the selected material; wait for its push.
        reach("the stored recipe is outdated", Duration::from_secs(10), || {
            model.get_active() && model.get_data_updated()
        })?;
        // 1. The badge's button recomputes the color from the current data.
        press_until(
            a,
            Control::named("Update to Current Data"),
            "the recipe is current",
            || !model.get_data_updated() && !model.get_solving(),
        )?;
        // 1b. Growth chemistry on with a fixed Fermi level, so the Growth Chemistry controls (the
        // choices, the Fermi level slider, the chart and the crystal check) exist for the pass.
        model.invoke_growth_chemistry_toggled(true);
        settled(&model, "growth chemistry is on", || model.get_growth_on())?;
        model.invoke_fermi_mode_chosen(true);
        pump(250);
        // 2. Iron and titanium make a corundum offer its treatments.
        for id in ["Fe", "Ti"] {
            let option = model
                .get_add_options()
                .iter()
                .find(|option| option.enabled && option.id.as_str() == id)
                .ok_or_else(|| format!("no enabled add option {id:?}"))?;
            model.invoke_add_item(option.id);
            settled(&model, "the dopant is in the recipe", || {
                model.get_rows().iter().any(|row| row.id.as_str() == id)
            })?;
        }
        settled(&model, "a treatment is offered", || {
            model.get_treatments().row_count() > 0
        })?;
        let treatment = model
            .get_treatments()
            .row_data(0)
            .ok_or("no treatment is offered")?;
        press_when(
            a,
            &model,
            &treatment.name,
            "the treatment chip",
            || true,
            || model.get_can_undo(),
        )?;
        // 3. Undo; nothing between it and the Redo below may push a new edit.
        press_when(
            a,
            &model,
            "Undo",
            "an edit can be undone",
            || model.get_can_undo(),
            || model.get_can_redo(),
        )?;
        // 4. Redo, pressed here too: the host's one field-touch pass edits the recipe after this
        // function, which empties the redo stack before the pass lists its controls.
        press_when(
            a,
            &model,
            "Redo",
            "an edit can be redone",
            || model.get_can_redo(),
            || model.get_can_undo(),
        )?;
        pump(250);
        Ok(())
    }

    pub(super) fn physics_recipe(a: &HarnessApp) -> Result<(), String> {
        to_mark(a, slider("Fermi Level in Electron Volts"), |a| {
            let json = aged_recipe()?;
            // Trigonal, uniaxial negative.
            saved_material(a, "Harness Aged Recipe", 3, 2, -0.008, 0.0, &json)?;
            material_open(a)?;
            edit_recipe(a)
        })
    }
}

const RELATIVE_ZONES_MATERIAL: &str = "Harness Stored Relative Zones";

/// Seeds the legacy zoned record used by the relative checkbox without a competing pattern.
pub(super) fn seed_zones_without_pattern() -> Result<(), String> {
    let name = RELATIVE_ZONES_MATERIAL;
    harness_support::seed_relative_zoned_material(name)?;
    let path = harness_support::database_path();
    let file = path.to_str().ok_or("the fixture database path is not UTF-8")?;
    let db = Database::new(Some(file)).map_err(|why| why.to_string())?;
    let zones = db.load_material_zoning(name).map_err(|why| why.to_string())?
        .ok_or("the seeded relative material has no zoning")?;
    db.delete_material_pattern_and_zoning(name).map_err(|why| why.to_string())?;
    db.save_material_zoning(&zones).map_err(|why| why.to_string())
}

/// One actual persisted appearance, including the legacy zones as well as an editable pattern.
#[derive(PartialEq, Eq)]
struct StoredAppearance {
    bands: Option<String>,
    pattern: Option<String>,
    zones: pleochroma_vault::model::zoning::MaterialZoningRow,
}

fn stored_appearance(name: &'static str) -> Result<StoredAppearance, String> {
    let path = harness_support::database_path();
    let lookup = std::thread::Builder::new().name("zoned-material-read".into()).spawn(move || {
        let file = path.to_str().ok_or("the fixture database path is not UTF-8")?;
        let db = Database::open_read_only(file).map_err(|why| why.to_string())?;
        let bands = db.get_custom_material(name).map_err(|why| why.to_string())?
            .ok_or("the material is no longer stored")?.absorption_bands_json;
        let pattern = db.load_material_pattern(name).map_err(|why| why.to_string())?
            .map(|row| row.pattern_json);
        let zones = db.load_material_zoning(name).map_err(|why| why.to_string())?
            .ok_or("the material's zones are no longer stored")?;
        Ok(StoredAppearance { bands, pattern, zones })
    }).map_err(|why| why.to_string())?;
    reach("the material appearance read finishes off the window thread", Duration::from_secs(10), || {
        lookup.is_finished()
    })?;
    lookup.join().map_err(|_| "the material appearance reader panicked".to_owned())?
}

const MATERIAL_DIALOG: &str = "MaterialEditorDialog";

fn open_zoned_material(a: &HarnessApp, name: &str, relative_only: bool) -> Result<(), String> {
    let viewport = a.ui().global::<ViewportModel>();
    if !material_editor::open_on(a.ui(), name) {
        return Err(format!("the seeded material {name:?} did not open in the editor"));
    }
    let zoning = a.ui().global::<pleochroma_cut::Zoning>();
    // The dialog consumes the requested source on mount. Read the actual name field.
    let material_name = Control::named("Material Name").inside_component(MATERIAL_DIALOG);
    let shown = reach("the editor shows the named material's stored appearance", Duration::from_secs(10), || {
        viewport.get_material_editor_open() && driving::field_text(a, material_name).as_deref() == Some(name)
            && zoning.get_pattern_state() == 1 && zoning.get_pattern_can_remove()
            && zoning.get_material_relative_stored() && zoning.get_pattern_swatches().row_count() > 0
            && zoning.get_show_relative_to_stone() == relative_only
    });
    shown.map_err(|why| format!(
        "{name}: {why}; open {}, field {:?}, state {}, Remove {}, stored relative {}, swatches {}, checkbox offered {} (expected {relative_only})",
        viewport.get_material_editor_open(), driving::field_text(a, material_name),
        zoning.get_pattern_state(), zoning.get_pattern_can_remove(), zoning.get_material_relative_stored(),
        zoning.get_pattern_swatches().row_count(), zoning.get_show_relative_to_stone(),
    ))
}

/// The legacy checkbox round-trips the proposed setting, leaving the saved zones exactly as read.
fn exercise_relative_zones(a: &HarnessApp) -> Result<(), String> {
    use uiprobe::AccessibleRole;
    let name = RELATIVE_ZONES_MATERIAL;
    let stored = stored_appearance(name)?;
    if stored.pattern.is_some() || !stored.zones.relative_to_stone {
        return Err("the relative fixture must have only stored zones, scaled to the stone".to_owned());
    }
    open_zoned_material(a, name, true)?;
    let zoning = a.ui().global::<pleochroma_cut::Zoning>();
    let tick = Control::named("Zone Geometry Relative to Stone Size")
        .role(AccessibleRole::Checkbox).inside_component("ColorPatternSection");
    let checked = || tick.find_all(&a.main_view()).iter().any(|entry| entry.accessible_checked() == Some(true));
    driving::scroll_to(a, MATERIAL_DIALOG, tick)?;
    if !checked() {
        return Err("the stored relative zones did not check the box".to_owned());
    }
    press_until(a, tick, "clearing the checkbox proposes fixed zone geometry", || {
        !zoning.get_material_relative_to_stone() && !checked() && zoning.get_material_relative_stored()
    })?;
    press_until(a, tick, "restoring the checkbox returns to stored relative geometry", || {
        zoning.get_material_relative_to_stone() && checked()
    })?;
    if stored_appearance(name)? != stored {
        return Err("toggling the draft changed the stored zones".to_owned());
    }
    driving::stroke(a.ui().window(), slint::platform::Key::Escape);
    reach("the restored legacy draft closes without a save", Duration::from_secs(5), || {
        !a.ui().global::<ViewportModel>().get_material_editor_open()
    })
}

/// The saved pattern has its own sizing control. Its real Remove action asks about this
/// material and Escape leaves its exact pattern, zones, and base color intact.
fn cancel_remove_pattern(a: &HarnessApp) -> Result<(), String> {
    let name = ZONED_MATERIAL;
    let stored = stored_appearance(name)?;
    if stored.pattern.is_none() {
        return Err("the removal fixture has no stored editable pattern".to_owned());
    }
    open_zoned_material(a, name, false)?;
    let zoning = a.ui().global::<pleochroma_cut::Zoning>();
    let remove = Control::named("Remove Pattern").inside_component("ColorPatternSection");
    driving::scroll_to(a, MATERIAL_DIALOG, remove)?;
    let editor = a.ui().global::<pleochroma_cut::EditorModel>();
    let question = format!("Remove the color pattern of '{name}'? The material keeps its base color.");
    press_until(a, remove, "Remove Pattern asks about the seeded material", || {
        editor.get_write_confirm_open() && a.main_view().has(&question)
    })?;
    driving::stroke(a.ui().window(), slint::platform::Key::Escape);
    reach("Escape dismisses the removal question", Duration::from_secs(5), || !editor.get_write_confirm_open())?;
    if !zoning.get_pattern_can_remove() || !zoning.get_material_relative_stored() || stored_appearance(name)? != stored {
        return Err("dismissing the question changed the seeded material's appearance".to_owned());
    }
    Ok(())
}

pub(super) fn exercise_zoned_material(a: &HarnessApp) -> Result<(), String> {
    edit_tab(a);
    exercise_relative_zones(a)?;
    cancel_remove_pattern(a)
}


pub(super) fn material_editor_states() -> Vec<State> {
    let scope = Scope::Component("MaterialEditorDialog");
    vec![
        state(
            "Material editor, saved biaxial material",
            Base::Design,
            scope,
            NONE,
            biaxial_material,
        ),
        state(
            "Material editor, Sellmeier 3-term coefficients",
            Base::Design,
            scope,
            DENY_COPY_FROM,
            |a| {
                coefficients(
                    a,
                    &DispersionModel::Sellmeier3 {
                        b: [0.696_166_3, 0.407_942_6, 0.897_479_4],
                        c: [0.004_679_1, 0.013_512_1, 97.934],
                    },
                    "Coefficient B3",
                )
            },
        ),
        state(
            "Material editor, Sellmeier 1-term coefficients",
            Base::Design,
            scope,
            DENY_COPY_FROM,
            |a| {
                coefficients(
                    a,
                    &DispersionModel::Sellmeier1 { b1: 1.0, c1: 0.01 },
                    "Coefficient B1",
                )?;
                if shows(a, field("Coefficient B2")) {
                    return Err("the 1-term form shows a second term".to_owned());
                }
                Ok(())
            },
        ),
        state(
            "Material editor, Cauchy coefficients",
            Base::Design,
            scope,
            DENY_COPY_FROM,
            |a| {
                coefficients(
                    a,
                    &DispersionModel::Cauchy { a: 1.70, b: 0.01, c: 0.0 },
                    "Coefficient A",
                )
            },
        ),
        state(
            "Material editor, body-color editor with the picker",
            Base::Design,
            scope,
            NONE,
            lch_editor,
        ),
        #[cfg(feature = "physical-color")]
        state(
            "Material editor, physics color recipe",
            Base::Design,
            scope,
            NONE,
            physics::physics_recipe,
        ),
    ]
}
