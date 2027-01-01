//! The shots of the Render Physics controls: the Stone tab's Inclusions, Abraded Edges and
//! Play-of-Color / Schiller groups, the Tier tab's Surface Finish section, the Show Surface
//! Finish overlay, the Preferences dialog's Faceting Machine section and the Gem Material
//! Editor's Per-Axis Curves, Inclusion Families and Play-of-Color sections. Each drives the real
//! app through the model calls its controls make.
//!
//! Not here: the tier table's right-click Surface Finish menu. The harness cannot right-click,
//! and the menu items are native, not window elements; the UI harness's
//! `scenarios/coverage/rows_physics.rs` drives its callbacks instead.

use crate::{
    dialog_shots::{card_shot, open_material_editor, wait_component},
    frame::{Pane, ScreenRect, card_rect, find_inherits, heading, rect_of, stone_card_to_top},
    kit::{INSPECTOR_SCROLL, Sc, click_first},
    nav::{CROWN_TIER, FVS, STUDIO},
    support::{ElementHandle, WindowView, app::pump},
};
use pleochroma_cut::{
    EditorModel, FacetingMachineModel, ParametersModel, PhysicscolorModel, PreferencesModel,
    RenderEffectsModel, SurfaceModel,
};
use pleochroma_cut_test_support::shot_rules::holds_row;
use slint::{ComponentHandle, Model};
use uiprobe::screenshot::Shot;

/// The edge band these shots set, in model units, and its wear.
const SHOWN_EDGE: (f32, f32) = (0.05, 0.4);
/// The grade index the surface shots give the selected tier (2 is Fine).
const SHOWN_GRADE: i32 = 2;

// ---------------------------------------------------------------------------------------------
// Stone tab
// ---------------------------------------------------------------------------------------------

/// Chooses the first inclusion preset of the material on the viewport.
fn choose_first_preset(sc: &Sc<'_, '_>) -> Result<(), String> {
    let ui = sc.ui();
    let effects = ui.global::<RenderEffectsModel>();
    effects.invoke_refresh();
    if !Sc::wait(15, || effects.get_inclusion_preset_names().row_count() > 0) {
        return Err("the material offers no inclusion preset".to_owned());
    }
    let name = effects
        .get_inclusion_preset_names()
        .row_data(0)
        .unwrap_or_default();
    effects.invoke_inclusion_preset_chosen(name);
    pump(800);
    Ok(())
}

/// Widens the edge band so the wear slider shows.
fn widen_edges(sc: &Sc<'_, '_>) {
    let ui = sc.ui();
    let effects = ui.global::<RenderEffectsModel>();
    effects.set_edge_width(SHOWN_EDGE.0);
    effects.set_edge_wear(SHOWN_EDGE.1);
    effects.invoke_edges_edited();
    pump(800);
}

/// Turns the Play-of-Color / Schiller group on.
fn structure_on(sc: &Sc<'_, '_>) -> Result<(), String> {
    let ui = sc.ui();
    let effects = ui.global::<RenderEffectsModel>();
    effects.invoke_refresh();
    if !Sc::wait(15, || effects.get_structure_available()) {
        return Err("the material offers no Play-of-Color group".to_owned());
    }
    effects.set_structure_on(true);
    effects.invoke_structure_edited();
    pump(800);
    Ok(())
}

/// The Stone tab of a design in `material`, prepared by `prepare`, scrolled to the card `card`
/// (`None`: the Play-of-Color card, whose title follows the material), cropped to the side panel.
fn stone_group(
    sc: &Sc<'_, '_>,
    material: &str,
    card: Option<&str>,
    prepare: impl Fn(&Sc<'_, '_>) -> Result<(), String>,
) -> Result<Shot, String> {
    sc.select_design(STUDIO)?;
    sc.show_design()?;
    sc.choose_material(material)?;
    // The Stone tab's folding cards (Crystal Axis, Girdle & Edges, Clarity, Play-of-Color) are read
    // when the tab mounts: open them all, then mount the tab again through another one.
    let ui = sc.ui();
    let dock = ui.global::<ParametersModel>();
    dock.set_stone_folds(15);
    dock.invoke_show_tab(1);
    pump(300);
    dock.invoke_show_tab(0);
    pump(1000);
    prepare(sc)?;
    pump(1000);
    let card = card.map_or_else(
        || {
            ui.global::<RenderEffectsModel>()
                .get_structure_title()
                .to_string()
        },
        str::to_owned,
    );
    let (panel, title) = stone_card_to_top(sc, &card)?;
    holds_row(&format!("the heading {card:?}"), panel, Some(title))?;
    let shot = sc.snap_aside()?;
    Ok(panel.crop(&shot))
}

/// `physics_stone_inclusions.png`: the Stone tab of a sapphire with its first inclusion preset on.
///
/// # Errors
///
/// The design or the material is missing, or the section is not on screen.
pub fn stone_inclusions(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    stone_group(sc, "Sapphire", Some("Clarity"), choose_first_preset)
}

/// `physics_stone_edges.png`: the Stone tab's Abraded Edges group with a band and its wear.
///
/// # Errors
///
/// As [`stone_inclusions`].
pub fn stone_edges(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    stone_group(sc, "Sapphire", Some("Girdle & Edges"), |sc| {
        widen_edges(sc);
        Ok(())
    })
}

/// `physics_stone_play_of_color.png`: the Stone tab of a precious opal with Play-of-Color on.
///
/// # Errors
///
/// As [`stone_inclusions`], or the material has no Play-of-Color group.
pub fn stone_play_of_color(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    stone_group(sc, "Precious Opal (White)", None, structure_on)
}

/// `physics_stone_schiller.png`: the Stone tab of a labradorite with Schiller on.
///
/// # Errors
///
/// As [`stone_play_of_color`].
pub fn stone_schiller(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    stone_group(sc, "Labradorite", None, structure_on)
}

// ---------------------------------------------------------------------------------------------
// Tier tab and overlay
// ---------------------------------------------------------------------------------------------

/// Gives the selected tier the grade `SHOWN_GRADE` and waits for the section to show it.
fn grade_selected_tier(sc: &Sc<'_, '_>) -> Result<(), String> {
    let ui = sc.ui();
    let surface = ui.global::<SurfaceModel>();
    if !Sc::wait(15, || surface.get_grade_names().row_count() > 2) {
        return Err("the Surface Finish grades were not listed".to_owned());
    }
    let tier = ui.global::<EditorModel>().get_selected_tier_index();
    surface.invoke_grade_chosen(tier, SHOWN_GRADE);
    pump(1000);
    Ok(())
}

/// `physics_surface_inspector.png`: the Tier tab's Surface Finish section of a crown tier with the
/// Fine grade.
///
/// # Errors
///
/// The design is missing, or the section is not on screen.
pub fn surface_inspector(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    sc.select_tier(CROWN_TIER)?;
    sc.set_inspector_tab(0);
    sc.expand_inspector();
    grade_selected_tier(sc)?;
    let ui = sc.ui();
    let pane = Pane::by_id(&ui, "MainWindow", INSPECTOR_SCROLL)?;
    let section = pane.bring_to_top("the Surface Finish section", |view| {
        find_inherits(view, "SurfaceFinishSection")
    })?;
    pump(300);
    let shot = sc.snap_aside()?;
    let shown = pane
        .visible(section)
        .ok_or_else(|| "the Surface Finish section is not in the picture".to_owned())?;
    Ok(shown.crop(&shot))
}

/// `physics_surface_overlay.png`: the Design place in Solid shading with Show Surface Finish on.
///
/// # Errors
///
/// The design is missing, or the overlay is not drawn.
pub fn surface_overlay(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    sc.select_tier(CROWN_TIER)?;
    grade_selected_tier(sc)?;
    sc.set_view_mode(0)?;
    let ui = sc.ui();
    let surface = ui.global::<SurfaceModel>();
    surface.set_show_overlay(true);
    surface.invoke_overlay_changed();
    if !Sc::wait(30, || surface.get_overlay_visible()) {
        return Err("the surface finish was not drawn over the stone".to_owned());
    }
    pump(1500);
    let shot = sc.snap_main()?;
    let viewport = rect_of(&sc.view(), "SolidViewportView")?;
    Ok(viewport.crop(&shot))
}

// ---------------------------------------------------------------------------------------------
// Dialogs
// ---------------------------------------------------------------------------------------------

/// `physics_faceting_machine.png`: the Preferences dialog scrolled to the Faceting Machine section
/// with the mast to the side.
///
/// # Errors
///
/// The design is missing, or the section does not come into view.
pub fn faceting_machine(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.select_design(STUDIO)?;
    let ui = sc.ui();
    ui.global::<PreferencesModel>().set_dialog_open(true);
    wait_component(sc, "PreferencesDialog")?;
    let machine = ui.global::<FacetingMachineModel>();
    machine.set_mast_distance_mm(35.0);
    machine.invoke_value_changed();
    pump(500);
    let pane = Pane::largest_in(&ui, "MainWindow", "PreferencesDialog")?;
    let title = pane.bring_to_top("the Faceting Machine heading", heading("Faceting Machine"))?;
    pump(300);
    let card = card_rect(&sc.view(), "PreferencesDialog")?;
    holds_row("the heading \"Faceting Machine\"", card, Some(title))?;
    card_shot(sc, "PreferencesDialog")
}

/// The Gem Material Editor on a sapphire with the heading `name` (found by `title`) at the top of
/// its scroll area; `then` runs once the heading is on screen.
fn material_section(
    sc: &Sc<'_, '_>,
    name: &str,
    title: impl Fn(&WindowView) -> Option<ElementHandle>,
    then: impl FnOnce(&Sc<'_, '_>) -> Result<(), String>,
) -> Result<Shot, String> {
    open_material_editor(sc, "Sapphire")?;
    let ui = sc.ui();
    let pane = Pane::largest_in(&ui, "MainWindow", "MaterialEditorDialog")?;
    pane.bring_to_top(name, &title)?;
    then(sc)?;
    let row = pane.bring_to_top(name, &title)?;
    pump(300);
    let card = card_rect(&sc.view(), "MaterialEditorDialog")?;
    holds_row(&format!("the heading {name:?}"), card, Some(row))?;
    card_shot(sc, "MaterialEditorDialog")
}

/// Presses the control labelled `label` and lets the dialog follow.
fn press(sc: &Sc<'_, '_>, label: &str) -> Result<(), String> {
    if !click_first(&sc.view(), label) {
        return Err(format!("there is no {label:?} control to press"));
    }
    pump(500);
    Ok(())
}

/// Prefill a doubly refracting sapphire so the Per-Axis Curves section is visible.
/// The editor's initial isotropic character hides the section.
fn propose_sapphire_optics(sc: &Sc<'_, '_>) {
    let ui = sc.ui();
    let physics = ui.global::<PhysicscolorModel>();
    physics.set_prefill_ri(1.77);
    physics.set_prefill_dispersion(0.018);
    physics.set_prefill_birefringence(-0.008);
    physics.set_prefill_sg(4.0);
    // The crystal system list is Cubic, Tetragonal, Hexagonal, Trigonal ...; the optical character
    // list is Isotropic, Uniaxial (+), Uniaxial (-), Biaxial (+), Biaxial (-).
    physics.set_prefill_crystal_system_idx(3);
    physics.set_prefill_optical_character_idx(2);
    physics.set_prefill_biaxial_delta(0.0);
    physics.set_prefill_serial(physics.get_prefill_serial() + 1);
    pump(500);
}

/// `physics_material_curves.png`: the Gem Material Editor's Per-Axis Curves section on a sapphire
/// with the Curves switch on.
///
/// # Errors
///
/// The design or the material is missing, or the section does not come into view.
pub fn material_curves(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    open_material_editor(sc, "Sapphire")?;
    propose_sapphire_optics(sc);
    let ui = sc.ui();
    let pane = Pane::largest_in(&ui, "MainWindow", "MaterialEditorDialog")?;
    let name = "Per-Axis Curves:";
    pane.bring_to_top(name, heading("Per-Axis Curves:"))?;
    press(sc, "Curves")?;
    let title = pane.bring_to_top(name, heading("Per-Axis Curves:"))?;
    pump(300);
    let card = card_rect(&sc.view(), "MaterialEditorDialog")?;
    holds_row("the heading \"Per-Axis Curves:\"", card, Some(title))?;
    card_shot(sc, "MaterialEditorDialog")
}

/// `physics_material_families.png`: the Inclusion Families section with two families added.
///
/// # Errors
///
/// As [`material_curves`].
pub fn material_families(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    material_section(
        sc,
        "Inclusion Families:",
        heading("Inclusion Families:"),
        |sc| {
            press(sc, "Add Family")?;
            press(sc, "Add Family")
        },
    )
}

/// `physics_material_structure.png`: the Play-of-Color section with the switch on.
///
/// # Errors
///
/// As [`material_curves`].
pub fn material_structure(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    material_section(sc, "Play-of-Color", heading("Play-of-Color"), |sc| {
        press(sc, "Play-of-Color")
    })
}
