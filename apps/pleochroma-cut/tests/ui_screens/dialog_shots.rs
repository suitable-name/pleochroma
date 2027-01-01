//! The shots of the dialogs and overlays the user manual describes: New Design, the Gem Material
//! Editor (plain and with the zones of Ametrine), Preferences, the command palette, the
//! Angle Sweep dialog's Two Tiers mode and the Remote Coordinator dialog.
//!
//! Each dialog is opened the way a user reaches it (the model flag the menu item sets) over a
//! design that is open, and the shot is cropped to the dialog's card.

use crate::{
    frame::{Pane, ScreenRect, card_rect, find_inherits},
    kit::{NEUTRAL_RENDER_CACHE, Sc},
    nav::{CROWN_TIER, FVS, STUDIO},
    support::{ElementHandle, app::pump},
};
use pleochroma_cut::{
    CommandPaletteModel, EditorModel, PreferencesModel, RemoteAvailabilityItem, RemoteWorkerModel,
    SweepModel, TemplateGalleryModel, ViewportModel, WorkerItem,
};
use pleochroma_cut_test_support::screen_rect::Rect;
use slint::{ComponentHandle, Model};
use uiprobe::screenshot::Shot;

/// The built-in pattern note of the Color Pattern section (Ametrine), which marks the section.
const ZONE_NOTE: &str = "Built-in pattern. Save the material under a new name to change it.";
/// The heading of the material dialog's Color Pattern section.
const ZONES_HEADING: &str = "Color Pattern";
/// The heading that ends the Color Pattern section.
const BODY_COLOR_HEADING: &str = "Gem Body Color & Transmission:";
/// Room above the zone heading in the cropped picture, in logical pixels.
const ZONES_MARGIN: f32 = 12.0;
/// Height from the top of the Color Pattern section to the built-in note, in logical pixels.
const ZONES_ABOVE_NOTE: f32 = 48.0;
/// Accessible label of the first body color swatch, the end of the Color Pattern section when the
/// heading has no label.
const FIRST_SWATCH: &str = "Clear";
/// Room between the body color heading and the first swatch, in logical pixels.
const SWATCH_HEADING_ROOM: f32 = 30.0;
/// How far one wheel step scrolls a dialog, in logical pixels.
const WHEEL_STEP: f32 = 300.0;
/// What the Remote Coordinator dialog shows instead of a real machine.
const REMOTE_NAME: &str = "Render Box";
/// The address shown in the Remote Coordinator dialog.
const REMOTE_ADDRESS: &str = "render-box.local:7878";

/// Waits until the component `name` is on screen.
pub fn wait_component(sc: &Sc<'_, '_>, name: &str) -> Result<(), String> {
    if Sc::wait(15, || find_inherits(&sc.view(), name).is_some()) {
        pump(500);
        Ok(())
    } else {
        Err(format!("the dialog {name} did not open"))
    }
}

/// Captures the window and keeps the card of the dialog `name`.
pub fn card_shot(sc: &Sc<'_, '_>, name: &str) -> Result<Shot, String> {
    let shot = sc.snap_aside()?;
    Ok(card_rect(&sc.view(), name)?.crop(&shot))
}

/// Scrolls the scroll area of the dialog `component` with the wheel until a control labelled
/// `label` is on screen (a control scrolled out of a `ScrollView` is not), then returns it.
pub fn scroll_to_label(
    sc: &Sc<'_, '_>,
    component: &str,
    label: &str,
) -> Result<ElementHandle, String> {
    if let Some(found) = sc.view().try_find(label) {
        return Ok(found);
    }
    let ui = sc.ui();
    let pane = Pane::largest_in(&ui, "MainWindow", component)?;
    // Less than the height of the area, so nothing is passed over between two looks.
    let step = (pane.rect().h * 0.8).clamp(40.0, WHEEL_STEP);
    for _ in 0..40 {
        pane.wheel(step);
        if let Some(found) = sc.view().try_find(label) {
            return Ok(found);
        }
    }
    Err(format!("{label:?} did not come into view in {component}"))
}

/// Opens the Gem Material Editor over the Design place with `material` chosen.
pub fn open_material_editor(sc: &Sc<'_, '_>, material: &str) -> Result<(), String> {
    sc.select_design(STUDIO)?;
    sc.show_design()?;
    let name = sc.choose_material(material)?;
    let ui = sc.ui();
    let viewport = ui.global::<ViewportModel>();
    // The dialog fills its fields (and the color strip) from the material on the view.
    pump(600);
    viewport.invoke_open_material_editor();
    wait_component(sc, "MaterialEditorDialog")?;
    // A library row's planes load in the background and, when they land, put the row's own
    // material back on the viewport, which can be after the pick above. Keep re-picking until
    // the choice holds for a while; the selection change refills the dialog's color strip. The
    // editor's design keeps the material it was given, so only a library row is picked again.
    let mut held = 0;
    let kept = Sc::wait(10, || {
        pump(100);
        if viewport.get_traced_material_name().as_str() == name {
            held += 1;
        } else {
            held = 0;
            if viewport.get_view_owner() != 1 {
                viewport.invoke_library_material_chosen(name.as_str().into());
            }
        }
        held >= 15
    });
    pump(300);
    if kept && viewport.get_traced_material_name().as_str() == name {
        Ok(())
    } else {
        Err(format!("the viewport did not keep the material {name:?}"))
    }
}

/// `new_design_dialog.png`: the New Design dialog over the Design place.
///
/// # Errors
///
/// The design does not open, or the dialog does not appear.
pub fn new_design_dialog(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    let ui = sc.ui();
    ui.global::<EditorModel>().set_new_dialog_open(true);
    wait_component(sc, "NewDesignDialog")?;
    // The worker draws the cards' solid thumbnails after the dialog opens.
    let gallery = ui.global::<TemplateGalleryModel>();
    sc.until_done("the pictures of the New Design cards", || {
        let cards: Vec<_> = [gallery.get_shapes(), gallery.get_variants()]
            .iter()
            .flat_map(|cards| cards.iter())
            .collect();
        let drawn = cards.iter().filter(|card| card.has_thumbnail).count();
        (
            drawn == cards.len(),
            format!("{drawn} of {} cards with a picture", cards.len()),
        )
    })?;
    pump(300);
    card_shot(sc, "NewDesignDialog")
}

/// `material_editor.png`: the Gem Material Editor on a built-in material.
///
/// # Errors
///
/// The design or the material is missing, or the dialog does not appear.
pub fn material_editor(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    open_material_editor(sc, "Emerald")?;
    card_shot(sc, "MaterialEditorDialog")
}

/// `material_zones.png`: the material dialog scrolled to the Color Pattern section of the
/// built-in Ametrine.
///
/// # Errors
///
/// As [`material_editor`], or the Color Pattern section does not appear.
pub fn material_zones(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    open_material_editor(sc, "Ametrine")?;
    scroll_to_label(sc, "MaterialEditorDialog", ZONE_NOTE)?;
    // Scroll on in small steps while the zone heading above the note stays inside the
    // card, so the rows below it come into view too. A step that hides the note is
    // taken back.
    let step = WHEEL_STEP / 6.0;
    let ui = sc.ui();
    let pane = Pane::largest_in(&ui, "MainWindow", "MaterialEditorDialog")?;
    for _ in 0..8 {
        let view = sc.view();
        let card = card_rect(&view, "MaterialEditorDialog")?;
        let Some(check) = view
            .try_find(ZONE_NOTE)
            .map(|element| Rect::of(&element))
        else {
            break;
        };
        if check.y - ZONES_ABOVE_NOTE - step < card.y + ZONES_MARGIN {
            break;
        }
        pane.wheel(step);
        if sc.view().try_find(ZONE_NOTE).is_none() {
            pane.wheel(-step);
            break;
        }
    }
    // Only the Zones block: the dialog's name and optics fields above it are the editor's
    // new-material template, not Ametrine's values, and would mislabel the picture.
    let shot = sc.snap_aside()?;
    let view = sc.view();
    let card = card_rect(&view, "MaterialEditorDialog")?;
    let root = find_inherits(&view, "MaterialEditorDialog")
        .ok_or("the dialog MaterialEditorDialog is not on screen")?;
    let labelled = |label: &'static str| {
        root.query_descendants()
            .match_predicate(move |element| {
                element
                    .accessible_label()
                    .is_some_and(|text| text.as_str() == label)
            })
            .find_first()
            .map(|element| Rect::of(&element))
    };
    let top = labelled(ZONES_HEADING)
        .map_or_else(
            || {
                view.try_find(ZONE_NOTE)
                    .map(|element| Rect::of(&element))
                    .ok_or_else(|| {
                        format!("the Color Pattern section has no {ZONE_NOTE:?} note")
                    })
                    .map(|check| check.y - ZONES_ABOVE_NOTE)
            },
            |heading| Ok::<f32, String>(heading.y - ZONES_MARGIN),
        )?
        .max(card.y);
    let bottom = labelled(BODY_COLOR_HEADING)
        .map(|heading| heading.y)
        .or_else(|| labelled(FIRST_SWATCH).map(|swatch| swatch.y - SWATCH_HEADING_ROOM))
        .unwrap_or(card.y + card.h)
        .min(card.y + card.h);
    if bottom <= top {
        return Err("the Color Pattern section is not on screen".to_owned());
    }
    Ok(shot.crop_logical(card.x, top, card.w, bottom - top))
}

/// `preferences.png`: the Preferences dialog.
///
/// The path cache folder is set to [`NEUTRAL_RENDER_CACHE`]: the real one lies in the harness's
/// temp profile, which the private-text scan refuses.
///
/// # Errors
///
/// The design is missing, or the dialog does not appear.
pub fn preferences(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.select_design(STUDIO)?;
    let ui = sc.ui();
    let prefs = ui.global::<PreferencesModel>();
    prefs.set_path_cache_dir(NEUTRAL_RENDER_CACHE.into());
    prefs.set_dialog_open(true);
    wait_component(sc, "PreferencesDialog")?;
    card_shot(sc, "PreferencesDialog")
}

/// `command_palette.png`: the command palette with the query `export`.
///
/// # Errors
///
/// The design does not open, or the palette does not list the export commands.
pub fn command_palette(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    let ui = sc.ui();
    let palette = ui.global::<CommandPaletteModel>();
    palette.invoke_open_palette();
    wait_component(sc, "CommandPalette")?;
    palette.set_query("export".into());
    // The query's change handler asks Rust to rank the commands again.
    pump(300);
    // The best match comes first; before the new ranking arrives the list holds the recent
    // commands.
    let listed = Sc::wait(15, || {
        palette
            .get_rows()
            .row_data(0)
            .is_some_and(|row| row.title.to_lowercase().contains("export"))
    });
    if !listed {
        return Err("the palette did not list the export commands".to_owned());
    }
    pump(500);
    card_shot(sc, "CommandPalette")
}

/// How long the two-tier angle sweep may take, in seconds.
const TWO_TIER_SWEEP_SECS: u64 = 300;

/// `angle_sweep_two_tiers.png`: the Angle Sweep dialog in Two Tiers mode after a sweep of the
/// selected crown tier and a pavilion tier over their starting ranges, with one pair selected.
///
/// # Errors
///
/// The design does not open, or the sweep does not finish with results.
pub fn angle_sweep_two_tiers(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    sc.select_tier(CROWN_TIER)?;
    let ui = sc.ui();
    let sweep = ui.global::<SweepModel>();
    sweep.invoke_open_dialog();
    if !Sc::wait(30, || sweep.get_dialog_open()) {
        return Err("the Angle Sweep dialog did not open".to_owned());
    }
    pump(500);
    // The mode pill sets the mode and then asks Rust to fill the Two Tiers form.
    sweep.set_mode(1);
    sweep.invoke_mode_changed();
    pump(500);
    if !Sc::wait(30, || sweep.get_form_ok_2d()) {
        return Err(format!(
            "the Two Tiers form is not usable: {}",
            sweep.get_cells_summary()
        ));
    }
    sweep.invoke_run_2d();
    let done = Sc::wait(TWO_TIER_SWEEP_SECS, || {
        sweep.get_has_results_2d() && !sweep.get_running()
    });
    if !done {
        return Err(format!(
            "the two-tier sweep did not finish within {TWO_TIER_SWEEP_SECS} s"
        ));
    }
    // A click on the map selects the pair under the pointer.
    sweep.invoke_heat_pointer(0.7, 0.3, 1);
    pump(1000);
    let shot = sc.snap_aside()?;
    Ok(card_rect(&sc.view(), "SweepDialog")?.crop(&shot))
}

/// `remote_coordinator.png`: the Remote Coordinator dialog with an endpoint filled in. Only the
/// model is filled; nothing is saved and no connection is made.
///
/// # Errors
///
/// The dialog does not appear.
pub fn remote_coordinator(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.select_design(STUDIO)?;
    let ui = sc.ui();
    let remote = ui.global::<RemoteWorkerModel>();
    remote.invoke_open_dialog();
    remote.set_endpoint(WorkerItem {
        name: REMOTE_NAME.into(),
        address: REMOTE_ADDRESS.into(),
        cert_dir: "".into(),
        transfer_mode_index: 0,
        cadence_ms: 500,
        preview_scale_index: 3,
        preview_scale_percent: 50,
        export_transfer_index: 0,
    });
    remote.set_endpoint_name(REMOTE_NAME.into());
    remote.set_configured(true);
    remote.set_availability(RemoteAvailabilityItem {
        configured: true,
        reachable_render_capable: true,
    });
    pump(800);
    wait_component(sc, "RemoteWorkerDialog")?;
    card_shot(sc, "RemoteWorkerDialog")
}
