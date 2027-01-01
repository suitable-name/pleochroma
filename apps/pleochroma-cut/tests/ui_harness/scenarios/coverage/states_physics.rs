//! States of the click-through passes for the Render Physics controls: the Stone tab's Inclusions,
//! Play-of-Color and Abraded Edges groups, the Tier tab's Surface Finish section, the Show Surface
//! Finish overlay's toolbar pill, the Preferences dialog's Faceting Machine, path cache and Direct
//! Manipulation sections, the Stone tab's Lay Axis in Table Plane hint and the Gem Material
//! Editor's Per-Axis Curves, Inclusion Families and Play-of-Color sections.
//!
//! Proves: in each state every enabled button, tab, pill and check box of the scope is pressed
//! once and every field, slider and combo box touched (the engine of `overlays.rs`), after the state's
//! `open` function reached the page the way a user does: a material pick, a preset, a grade.
//!
//! Some controls exist only after a choice: the Inclusions controls need a chosen preset, the
//! Play-of-Color controls a precious opal or a labradorite with the group on, the Abraded Edges
//! wear a width, the Custom Surface Finish values the Custom grade, the Mast Position and the
//! Sweep radii a mast to the side and a custom sweep, and the material editor's curve fields,
//! family rows and structure controls their switch. The Stone tab and the dialogs are
//! `ScrollView`s whose scrolled-out controls are not enumerated, so they are reached with
//! `support::driving::scroll_to`.
//!
//! Not here: the tier table's right-click Surface Finish menu (native menu entries are not
//! elements of the window); its callbacks have direct-invoke rows in `rows_physics.rs`.

use super::{
    super::{Piece, existing_install, settle_typed::{pick_coefficients, pick_in_editor, sellmeier_fields}},
    common::{design_on, design_with_axis, require},
    overlay_states::{
        Base, DENY_UPDATE_CHECK, NONE, Scope, State, edit_tab, inspector, parameters_stone_open,
        press_until, seen, shows, slider, state, text_mark, to_mark,
    },
    state_pieces,
    states_dialogs::{DENY_COPY_FROM, material_open, saved_material},
};
use crate::support::{HarnessApp, app::pump, driving, reach};
use pleochroma_cut::{
    AxisCurvesModel, CrystalAxisModel, EditorModel, FacetingMachineModel, InclusionFamiliesModel,
    PreferencesModel, RenderEffectsModel, SettingsModel, StructureParamsModel, SurfaceModel,
    Zoning,
    harness_routes::control::Control, harness_support,
};
use pleochroma_cut_core::SurfaceGrade;
use slint::{ComponentHandle, Model, platform::Key};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The pieces of this file: one `overlay:reach-physics:<state>` piece per state.
pub fn pieces() -> Vec<Piece> {
    state_pieces("reach-physics", existing_install, physics_states)
}

// ---------------------------------------------------------------------------------------------
// Stone tab
// ---------------------------------------------------------------------------------------------

/// Chooses the first inclusion preset of the material on the viewport and widens the edge band, so
/// the Inclusions controls and the wear slider exist.
fn preset_and_edges(a: &HarnessApp) -> Result<(), String> {
    let effects = a.ui().global::<RenderEffectsModel>();
    effects.invoke_refresh();
    reach(
        "the inclusion presets are listed",
        Duration::from_secs(8),
        || effects.get_inclusion_preset_names().row_count() > 0,
    )?;
    let name = effects
        .get_inclusion_preset_names()
        .row_data(0)
        .ok_or("no inclusion preset is listed")?;
    effects.invoke_inclusion_preset_chosen(name);
    effects.set_edge_width(0.05);
    effects.invoke_edges_edited();
    pump(300);
    Ok(())
}

/// Turns the Play-of-Color / Schiller group on for the material on the viewport.
fn structure_on(a: &HarnessApp) -> Result<(), String> {
    let effects = a.ui().global::<RenderEffectsModel>();
    effects.invoke_refresh();
    reach("the material has a structure", Duration::from_secs(8), || {
        effects.get_structure_available()
    })?;
    effects.set_structure_on(true);
    effects.invoke_structure_edited();
    pump(300);
    Ok(())
}

/// [`preset_and_edges`] for a Chrysoberyl: its only preset, Cat's-Eye Silk, waits for a Second
/// Axis, so the axis override and the Second Axis are set first.
fn second_axis_then_preset(a: &HarnessApp) -> Result<(), String> {
    let settings = a.ui().global::<SettingsModel>();
    settings.set_c_axis_override_enabled(true);
    settings.invoke_c_axis_override_changed(true);
    pump(400);
    let axis = a.ui().global::<CrystalAxisModel>();
    axis.set_second_set(true);
    axis.set_second_deg(0.0);
    axis.invoke_second_axis_changed(true, 0.0);
    pump(400);
    preset_and_edges(a)
}

/// The side panel on the Stone tab for a design in the material containing `material`,
/// prepared by `prepare` once the panel shows, scrolled until `mark` is there.
fn stone_tab(
    a: &HarnessApp,
    material: &str,
    prepare: fn(&HarnessApp) -> Result<(), String>,
    mark: Control<'static>,
) -> Result<(), String> {
    to_mark(a, mark, |a| {
        edit_tab(a);
        // Not every material here has a Crystal Axis (an opal has none).
        design_on(a.ui(), material)?;
        parameters_stone_open(a)?;
        prepare(a)?;
        driving::scroll_to(a, "ParametersPanel", mark)
    })
}

// ---------------------------------------------------------------------------------------------
// Tier tab, overlay, Preferences
// ---------------------------------------------------------------------------------------------

/// The Tier tab with tier 0 on the Custom grade, a Custom Angle and a facet list: the Roughness,
/// Anisotropy and Angle sliders and the per-facet override exist.
fn custom_surface_finish(a: &HarnessApp) -> Result<(), String> {
    inspector(a, 0)?;
    let surface = a.ui().global::<SurfaceModel>();
    reach("the grades are listed", Duration::from_secs(8), || {
        surface.get_grade_names().row_count() > 0
    })?;
    let custom: i32 = surface
        .get_grade_names()
        .row_count()
        .saturating_sub(1)
        .try_into()
        .map_err(|error: std::num::TryFromIntError| error.to_string())?;
    surface.invoke_grade_chosen(0, custom);
    pump(300);
    surface.set_use_angle(true);
    surface.invoke_controls_changed(0);
    pump(300);
    Ok(())
}

/// A real Crown Main grade is stored and the viewport draws its surface marks.
fn surface_overlay_on(a: &HarnessApp) -> Result<(), String> {
    const GRADE: SurfaceGrade = SurfaceGrade::GroundFine;
    a.set_size(2400, 2400);
    inspector(a, 0)?;
    let ui = a.ui();
    let editor = ui.global::<EditorModel>();
    let crown = editor.get_tiers().iter().find(|row| row.name == "Crown Main")
        .ok_or("the template does not have a Crown Main tier")?;
    let row = usize::try_from(crown.index).map_err(|why| why.to_string())?;
    editor.set_selected_tier_index(crown.index);
    editor.invoke_selected_tier_changed(crown.index);
    let surface = ui.global::<SurfaceModel>();
    let grade = surface.get_grade_names().iter().position(|name| name == GRADE.label())
        .and_then(|index| i32::try_from(index).ok()).ok_or("Ground (Fine) is not offered")?;
    let finish = Control::named("Surface Finish Grade of This Tier")
        .role(AccessibleRole::Combobox)
        .inside_component("SurfaceFinishSection");
    driving::scroll_to(a, "EditorInspector", finish)?;
    let before = surface.get_tier_grade();
    let opened = driving::press(a, finish)?;
    let choices = Control::component("ListItem");
    let listed = reach("the tier's Surface Finish menu is open", Duration::from_secs(5), || shows(a, choices));
    opened.judge(listed.is_ok());
    listed?;
    let key = if grade < before { Key::UpArrow } else { Key::DownArrow };
    for _ in 0..grade.abs_diff(before) {
        driving::stroke(ui.window(), key);
    }
    driving::stroke(ui.window(), Key::Return);
    reach("Ground (Fine) is stored on the Crown Main tier", Duration::from_secs(8), || {
        surface.get_tier_grade() == grade && harness_support::editor_design().is_some_and(|design| {
            design.tier_surface(row).is_some_and(|finish| finish.finish.grade == GRADE)
        })
    })?;

    let pill = Control::named("Surface Finish").inside_component("SolidViewportToolbar");
    if surface.get_show_overlay() {
        press_until(a, pill, "the surface marks are turned off", || !surface.get_show_overlay())?;
    }
    press_until(a, pill, "the toolbar switch draws the Crown Main surface marks", || {
        surface.get_show_overlay() && surface.get_overlay_visible()
    })
}

/// The Preferences dialog scrolled until the switch whose name starts with `name` is there.
fn preferences_at(a: &HarnessApp, name: &str) -> Result<(), String> {
    let switch = Control::starting(name);
    to_mark(a, switch, |a| {
        a.ui().global::<PreferencesModel>().set_dialog_open(true);
        pump(250);
        driving::scroll_to(a, "PreferencesDialog", switch)
    })
}

/// A real Bicolor tourmaline pattern follows its crystal axis and can be reset to the material.
fn layers_across_axis(a: &HarnessApp) -> Result<(), String> {
    edit_tab(a);
    design_with_axis(a.ui(), "tourmaline")?;
    parameters_stone_open(a)?;
    put_axis_through_table(a)?;
    apply_bicolor(a)?;
    let lay = Control::named("Lay Axis in Table Plane").inside_component("PatternCard");
    let reset = Control::named("Reset to Material Pattern").inside_component("PatternCard");
    let zoning = a.ui().global::<Zoning>();
    let original = harness_support::editor_design().ok_or("no Bicolor design before turning its axis")?;
    driving::scroll_to(a, "ParametersPanel", lay)?;
    press_until(a, lay, "the pattern stays and its axis lies in the table plane", || {
        harness_support::editor_design().is_some_and(|design| {
            (design.render_effects.c_axis_tilt_deg - 90.0).abs() < 0.01
                && design.material.color_pattern_override == original.material.color_pattern_override
        }) && !shows(a, lay)
    })?;
    driving::scroll_to(a, "ParametersPanel", reset)?;
    press_until(a, reset, "the material pattern replaces the stone override", || {
        !zoning.get_stone_pattern_overridden()
            && harness_support::editor_design().is_some_and(|design| {
                design.material.color_pattern_override.is_none()
                    && (design.render_effects.c_axis_tilt_deg - 90.0).abs() < 0.01
            })
    })?;

    put_axis_through_table(a)?;
    apply_bicolor(a)?;
    driving::scroll_to(a, "ParametersPanel", lay)
}

fn put_axis_through_table(a: &HarnessApp) -> Result<(), String> {
    let through = Control::named("Through the Table").inside_component("CrystalAxisSection");
    driving::scroll_to(a, "ParametersPanel", through)?;
    press_until(a, through, "the stone's crystal axis is stored through the table", || {
        harness_support::editor_design().is_some_and(|design| {
            design.render_effects.c_axis_override_enabled && design.render_effects.c_axis_tilt_deg.abs() < 0.01
        })
    })
}

fn apply_bicolor(a: &HarnessApp) -> Result<(), String> {
    let zoning = a.ui().global::<Zoning>();
    let bicolor = Control::named("Bicolor").inside_component("PatternCard");
    driving::scroll_to(a, "ParametersPanel", bicolor)?;
    press_until(a, bicolor, "a Bicolor pattern with layers across the axis is stored", || {
        zoning.get_stone_pattern_overridden() && zoning.get_pattern_layers_across_axis()
            && harness_support::editor_design().is_some_and(|design| design.material.color_pattern_override.is_some())
    })
}

/// The Preferences dialog with the mast to the side and a custom sweep, scrolled to the Faceting
/// Machine section's last row.
fn faceting_machine(a: &HarnessApp) -> Result<(), String> {
    let reset = Control::named("Reset to the Plain Machine");
    to_mark(a, reset, |a| {
        a.ui().global::<PreferencesModel>().set_dialog_open(true);
        pump(250);
        let machine = a.ui().global::<FacetingMachineModel>();
        machine.set_mast_distance_mm(30.0);
        machine.invoke_value_changed();
        machine.invoke_sweep_preset_chosen(3);
        pump(250);
        driving::scroll_to(a, "PreferencesDialog", reset)?;
        seen(a, text_mark("Mast Position"))
    })
}

// ---------------------------------------------------------------------------------------------
// Material editor
// ---------------------------------------------------------------------------------------------

/// The Gem Material Editor over a saved anisotropic material with the Curves switch on, two
/// inclusion families and the Play-of-Color section on, scrolled to the end.
fn editor_sections(
    a: &HarnessApp,
    name: &str,
    crystal: i32,
    character: i32,
    delta: f32,
) -> Result<(), String> {
    let reset = Control::named("Reset To Defaults");
    to_mark(a, reset, |a| {
        saved_material(a, name, crystal, character, 0.01, delta, "")?;
        material_open(a)?;
        let switch = Control::named("Curves");
        driving::scroll_to(a, "MaterialEditorDialog", switch)?;
        let curves = a.ui().global::<AxisCurvesModel>();
        press_until(a, switch, "the curves are on", || curves.get_mode() == 1)?;
        if character == 1 {
            copy_extraordinary_curve(a, &curves)?;
        }
        let families = a.ui().global::<InclusionFamiliesModel>();
        families.invoke_add_family();
        families.invoke_add_family();
        let structure = a.ui().global::<StructureParamsModel>();
        structure.set_enabled(true);
        structure.invoke_load_defaults(1);
        pump(300);
        require(curves.get_mode() == 1, "the curves are off again")?;
        driving::scroll_to(a, "MaterialEditorDialog", reset)
    })
}

fn copy_extraordinary_curve(a: &HarnessApp, curves: &AxisCurvesModel<'_>) -> Result<(), String> {
    const OWNER: &str = "CurveEditor";
    const COPY: &str = "Copy This Ray's Coefficients from a Built-In Material";
    let kind = Control::named("Axis Curve Model").role(AccessibleRole::Combobox).inside_component(OWNER);
    driving::scroll_to(a, "MaterialEditorDialog", kind)?;
    let picked_kind = pick_in_editor(a, kind.label(), "Sellmeier, 3 Terms");
    require(picked_kind && curves.get_kinds().row_data(0) == Some(1), "the extraordinary ray did not take a three-term Sellmeier curve")?;

    let before: Vec<_> = curves.get_texts().iter().collect();
    let filled: Vec<_> = curves.get_filled_texts().iter().collect();
    let mut expected = before.clone();
    let ray = expected.get_mut(..6).ok_or("the extraordinary ray has fewer than six coefficients")?;
    for (index, field) in (0..6).zip(ray) {
        *field = curves.invoke_coefficient(0, 1, "Sapphire".into(), index);
    }
    require(before != expected, "Sapphire's extraordinary curve already matched the draft")?;
    let copy = Control::named(COPY).role(AccessibleRole::Combobox).inside_component(OWNER);
    let credit = pick_coefficients(a, copy, "Sapphire")?;
    let reset = curves.invoke_copy_options(0, 1).row_data(0).is_some_and(|prompt| {
        copy.find_all(&a.main_view()).iter().any(|combo| {
            combo.accessible_value().is_some_and(|value| value.as_str() == prompt.as_str())
        })
    });
    let fields = sellmeier_fields(a, "Axis Curve Coefficient", OWNER);
    let wanted: Vec<_> = expected[..6].iter().map(ToString::to_string).collect();
    let copied = reset
        && fields.as_ref().is_ok_and(|fields| fields == &wanted)
        && curves.get_texts().iter().eq(expected)
        && curves.get_filled_texts().iter().eq(filled);
    credit.judge(copied);
    require(copied, &format!("Sapphire's extraordinary coefficients read {fields:?}, expected {wanted:?}"))
}

fn physics_states() -> Vec<State> {
    let mut states = stone_tab_states();
    states.extend(dialog_and_surface_states());
    states
}

fn stone_tab_states() -> Vec<State> {
    vec![
        state(
            "Parameters: Stone, inclusions and edges of a sapphire",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| stone_tab(a, "sapphire", preset_and_edges, slider("Edge Wear")),
        ),
        state(
            "Parameters: Stone, inclusions and edges of a sapphire, end",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                let mark = Control::named("Show Silk Directions");
                stone_tab(a, "sapphire", preset_and_edges, mark)
            },
        ),
        state(
            "Parameters: Stone, cat's-eye of a chrysoberyl",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| {
                let mark = Control::named("Show Silk Directions");
                stone_tab(a, "chrysoberyl", second_axis_then_preset, mark)
            },
        ),
        state(
            "Parameters: Stone, play-of-color of a precious opal",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| stone_tab(a, "precious opal", structure_on, Control::named("Reseed")),
        ),
        state(
            "Parameters: Stone, schiller of a labradorite",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            |a| stone_tab(a, "labradorite", structure_on, Control::named("Reseed")),
        ),
        state(
            "Parameters: Stone, color layers across the Crystal Axis",
            Base::Design,
            Scope::Component("ParametersPanel"),
            NONE,
            layers_across_axis,
        ),
    ]
}

fn dialog_and_surface_states() -> Vec<State> {
    vec![
        state(
            "Preferences, rendering",
            Base::Startup,
            Scope::Component("PreferencesDialog"),
            DENY_UPDATE_CHECK,
            |a| {
                preferences_at(a, "Instant Lighting Changes in the Ray-Traced View")
            },
        ),
        state(
            "Preferences, direct manipulation",
            Base::Startup,
            Scope::Component("PreferencesDialog"),
            DENY_UPDATE_CHECK,
            |a| preferences_at(a, "Snap Angle and Depth When Dragging"),
        ),
        state(
            "Inspector: Tier, custom surface finish",
            Base::Design,
            Scope::Component("EditorInspector"),
            NONE,
            |a| {
                let angle = slider("Scratch Angle in Degrees");
                to_mark(a, angle, custom_surface_finish)
            },
        ),
        state(
            "Design place, surface finish drawn",
            Base::Design,
            Scope::Component("SolidViewportToolbar"),
            NONE,
            surface_overlay_on,
        ),
        state(
            "Preferences, faceting machine",
            Base::Startup,
            Scope::Component("PreferencesDialog"),
            DENY_UPDATE_CHECK,
            faceting_machine,
        ),
        state(
            "Material editor, curves, families and structure of a uniaxial material",
            Base::Design,
            Scope::Component("MaterialEditorDialog"),
            DENY_COPY_FROM,
            |a| editor_sections(a, "Harness Curves Uniaxial", 3, 1, 0.0),
        ),
        state(
            "Material editor, curves of a biaxial material",
            Base::Design,
            Scope::Component("MaterialEditorDialog"),
            DENY_COPY_FROM,
            |a| editor_sections(a, "Harness Curves Biaxial", 4, 3, 0.004),
        ),
    ]
}
