//! The shots of the library side: the main screen, the Design place in Solid shading, the cutting
//! instructions, the three look tabs of the side panel, the Tilt Performance and Export dialogs,
//! and the "Build This Design" lesson.
//!
//! A click on a library row opens the design for editing, so the Design place shows the selected
//! design as the editor's design.

use crate::{
    dialog_shots::scroll_to_label,
    frame::{Pane, ScreenRect, card_rect, find_inherits, heading, panel_rect, rect_of},
    kit::{Sc, hover_over},
    nav::{FVS, STUDIO},
    support::{ElementHandle, WindowView, app::pump, reach},
};
use pleochroma_cut::{
    BuildDesignModel, ExportModel, GuideModel, LibraryModel, RemoteWorkerModel, SettingsModel,
    TiltModel,
};
use pleochroma_cut_test_support::{
    screen_rect::Rect,
    screens_gate::StudioOwner,
    shot_rules::{default_quality_shown, holds_row},
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::{AccessibleRole, screenshot::Shot};

/// What the Export dialog's Output Location shows instead of the real folder (the Edit Render Job
/// dialog's shots use it too).
pub const NEUTRAL_FOLDER: &str = "D:\\Renders";
/// Library list row labels of the card menu, top to bottom.
const CARD_MENU_ITEMS: [&str; 7] = [
    "Generate Previews",
    "Compute Tilt Curves",
    "Ignore",
    "Exclude from Planner",
    "Build This Design",
    "Add Tag",
    "Delete",
];

fn shown_in(parent: Rect, element: &ElementHandle) -> bool {
    let bounds = Rect::of(element);
    let alpha = element.computed_opacity();
    alpha.is_finite() && alpha > 0.0 && bounds.w > 0.0 && bounds.h > 0.0 && parent.holds(bounds)
}

/// Reads the visible primary figures card under this studio viewport.
///
/// # Errors
///
/// The card is absent or its fold state is ambiguous.
pub fn studio_card(view: &WindowView, owner: StudioOwner) -> Result<(bool, Vec<String>), String> {
    let viewport =
        find_inherits(view, "SolidViewportView").ok_or("the studio viewport is hidden")?;
    let wrapper = match owner {
        StudioOwner::Editor => "EditFigures",
        StudioOwner::Library => "LiveFigures",
    };
    let card = viewport
        .query_descendants()
        .match_inherits(wrapper)
        .find_first()
        .and_then(|root| {
            root.query_descendants()
                .match_accessible_label("Copy the Figures")
                .find_first()
        })
        .filter(|card| shown_in(Rect::of(&viewport), card))
        .ok_or_else(|| format!("the studio viewport has no visible {wrapper} card"))?;

    let bounds = Rect::of(&card);
    let labels: Vec<String> = card
        .query_descendants()
        .find_all()
        .iter()
        .filter(|node| shown_in(bounds, node))
        .filter_map(ElementHandle::accessible_label)
        .map(|label| label.to_string())
        .collect();
    let folded = labels
        .iter()
        .filter(|label| *label == "Show Figures")
        .count();
    let open = labels
        .iter()
        .filter(|label| *label == "Fold Figures")
        .count();
    match (folded, open) {
        (1, 0) => Ok((true, labels)),
        (0, 1) => Ok((false, labels)),
        _ => Err("the studio card has no clear folded or open state".into()),
    }
}

/// `main.png`: the Design place with the library's design selected and opened, Path-Traced,
/// settled.
///
/// # Errors
///
/// The design is missing or the capture fails.
pub fn main_window(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    let design = sc.select_design(STUDIO)?;
    sc.show_design()?;
    let owner = sc.studio_look()?;
    sc.set_view_mode(1)?;
    sc.wait_live()?;
    let figures = sc.wait_studio_figures(owner, design.id, 1)?;
    let shot = sc.snap_main()?;
    sc.check_studio_look(owner)?;
    sc.check_studio_figures(&figures)?;
    Ok(shot)
}

/// `solid_rendering.png`: the Design place's picture in Solid shading.
///
/// # Errors
///
/// The design is missing or the capture fails.
pub fn solid_rendering(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    let design = sc.select_design(STUDIO)?;
    sc.show_design()?;
    let owner = sc.studio_look()?;
    sc.set_view_mode(0)?;
    // Framed again for the Solid picture, which has its own shape; the capture waits for the
    // picture drawn at the viewport's full pixel size.
    sc.fit_camera()?;
    let figures = sc.wait_studio_figures(owner, design.id, 0)?;
    let shot = sc.snap_main()?;
    sc.check_studio_look(owner)?;
    sc.check_studio_figures(&figures)?;
    let panel = rect_of(&sc.view(), "SolidViewportView")?;
    Ok(panel.crop(&shot))
}

/// `cutting_instructions.png`: the design header, the tabs and the table, All Steps.
///
/// # Errors
///
/// The design is missing or the capture fails.
pub fn cutting_instructions(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.select_design(STUDIO)?;
    sc.show_tab(1);
    let ui = sc.ui();
    let library = ui.global::<LibraryModel>();
    let loaded = Sc::wait(30, || library.get_current_angles().row_count() > 0);
    if !loaded {
        return Err("the cutting instructions did not load".to_owned());
    }
    pump(800);
    let shot = sc.snap_aside()?;
    let view = sc.view();
    let area = rect_of(&view, "DetailHeaderView")?.union(rect_of(&view, "CuttingTableView")?);
    Ok(area.crop(&shot))
}

/// Opens the Tilt Performance dialog and waits for all four axes.
pub fn open_tilt(sc: &Sc<'_, '_>) -> Result<(), String> {
    let ui = sc.ui();
    let tilt = ui.global::<TiltModel>();
    if !tilt.get_dialog_open() {
        tilt.invoke_toggle_dialog();
    }
    pump(500);
    if !tilt.get_dialog_open() {
        return Err("the Tilt Performance dialog did not open".to_owned());
    }
    let ready = Sc::wait(300, || {
        tilt.get_graph_brilliance_extra_axes().row_count() >= 4 && !tilt.get_extra_axes_loading()
    });
    if !ready {
        return Err("the tilt curves were not computed within 300 s".to_owned());
    }
    pump(1500);
    Ok(())
}

/// `tilt_performance.png`: the dialog for a library design in Spinel, curve computed.
///
/// # Errors
///
/// The design or the material is missing, or the curve is not computed.
pub fn tilt_performance(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.select_design(STUDIO)?;
    sc.show_design()?;
    sc.choose_material("Spinel")?;
    open_tilt(sc)?;
    let shot = sc.snap_aside()?;
    Ok(card_rect(&sc.view(), "PerformanceGraphDialog")?.crop(&shot))
}

/// `tilt_performance_export.png`: the same dialog with Export Tilt Video unfolded.
///
/// # Errors
///
/// As [`tilt_performance`], or the section is not found.
pub fn tilt_performance_export(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.select_design(STUDIO)?;
    sc.show_design()?;
    sc.choose_material("Spinel")?;
    open_tilt(sc)?;
    let section = scroll_to_label(sc, "PerformanceGraphDialog", "Export Tilt Video")?;
    section.invoke_accessible_default_action();
    pump(800);
    let ui = sc.ui();
    let pane = Pane::largest_in(&ui, "MainWindow", "PerformanceGraphDialog")?;
    let title = pane.bring_to_top(
        "the Export Tilt Video heading",
        heading("Export Tilt Video"),
    )?;
    pump(300);
    let shot = sc.snap_aside()?;
    let card = card_rect(&sc.view(), "PerformanceGraphDialog")?;
    holds_row("the heading \"Export Tilt Video\"", card, Some(title))?;
    Ok(card.crop(&shot))
}

/// `tilt_performance_cad.png`: the dialog opened from the Design place's Diagram view. The dialog
/// is an overlay of the main window, so the window is captured whole.
///
/// # Errors
///
/// The design does not open in the editor, or the curve is not computed.
pub fn tilt_performance_cad(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    sc.set_view_mode(3)?;
    sc.set_inspector_tab(0);
    open_tilt(sc)?;
    sc.snap_main()
}

/// `emerald_export_settings_4k.png`: the Export dialog, 4K, Rec.2020, Emerald, Path-Traced,
/// Local Only.
///
/// # Errors
///
/// The design or the material is missing, or the dialog does not open.
pub fn emerald_export_settings_4k(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.select_design(FVS)?;
    sc.show_design()?;
    sc.choose_material("Emerald")?;
    let ui = sc.ui();
    let export = ui.global::<ExportModel>();
    export.set_is_open(true);
    pump(1000);
    if !export.get_is_open() {
        return Err("the Export dialog did not open".to_owned());
    }
    // The dialog seeds its choices from the settings file when it opens; these are set after.
    export.set_selected_size_preset(1);
    export.set_selected_color_space_index(2);
    export.set_compute_target_index(0);
    export.set_engine_index(0);
    export.set_directory(NEUTRAL_FOLDER.into());
    // The dialog probes the coordinator when it opens; until the answer lands it says "Looking
    // for the coordinator...". The probe of an unreachable host can take several seconds.
    let remote = ui.global::<RemoteWorkerModel>();
    reach(
        "the answer of the remote probe",
        Duration::from_secs(30),
        || {
            !export.get_remote_unavailable_reason().is_empty()
                || remote.get_availability().reachable_render_capable
        },
    )?;
    pump(1000);
    let shot = sc.snap_aside()?;
    Ok(card_rect(&sc.view(), "ExportDialog")?.crop(&shot))
}

/// One look tab of the side panel (1 Stone, 2 Lighting, 3 Render), cropped to the panel with its
/// tab row.
fn parameters(sc: &Sc<'_, '_>, tab: i32) -> Result<Shot, String> {
    sc.select_design(STUDIO)?;
    sc.show_design()?;
    sc.show_panel(tab);
    pump(1500);
    if tab == 3 {
        let ui = sc.ui();
        let settings = ui.global::<SettingsModel>();
        default_quality_shown(
            settings.get_quality_preset_index(),
            settings.get_target_samples_count(),
            [sc.first_resolution.get(), settings.get_resolution_index()],
        )?;
    }
    let shot = sc.snap_aside()?;
    Ok(panel_rect(&sc.view())?.crop(&shot))
}

/// `parameters_stone.png`: the Stone tab.
///
/// # Errors
///
/// The design is missing, the panel is not on screen, or the capture fails.
pub fn parameters_stone(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    parameters(sc, 1)
}

/// `parameters_lighting.png`: the Lighting tab.
///
/// # Errors
///
/// As [`parameters_stone`].
pub fn parameters_lighting(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    parameters(sc, 2)
}

/// `parameters_render.png`: the Render tab.
///
/// # Errors
///
/// As [`parameters_stone`].
pub fn parameters_render(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    parameters(sc, 3)
}

/// `tutorial_from_design.png`: the card menu of the design with Build This Design hovered.
///
/// # Errors
///
/// The design or its card is missing, or the menu does not open.
pub fn tutorial_from_design(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    let design = sc.select_design(FVS)?;
    sc.show_design()?;
    // The library can be folded onto its rail where the window is narrow; the card menu needs the
    // list open, as a user opens it from the rail.
    let library = sc.ctx.app.ui().global::<LibraryModel>();
    library.set_panel_collapsed(false);
    pump(300);
    let find_card = |view: &WindowView| -> Option<ElementHandle> {
        view.elements().into_iter().find(|element| {
            element.accessible_role() == Some(AccessibleRole::ListItem)
                && element
                    .accessible_label()
                    .is_some_and(|label| label.starts_with(design.title.as_str()))
        })
    };
    reach("the card of the design", Duration::from_secs(10), || {
        find_card(&sc.view()).is_some()
    })?;
    // The card sits further down the first page than the list shows. It goes up to the top of
    // the list, so the menu that opens below it is not clipped by the list's bottom edge.
    let ui = sc.ui();
    let pane = Pane::largest_in(&ui, "MainWindow", "DiagramListView")?;
    pane.bring_to_top(&format!("the card of {:?}", design.title), find_card)
        .map_err(|error| {
            format!(
                "{error} (library folded: {})",
                library.get_panel_collapsed()
            )
        })?;
    pump(300);
    let card = find_card(&sc.view()).ok_or_else(|| {
        format!(
            "the card of {:?} left the visible list while scrolling it up",
            design.title
        )
    })?;
    // The three-dots button exists only while the pointer is over the card.
    let window = sc.ctx.app.ui().window();
    hover_over(window, &card);
    let kebab = sc
        .view()
        .try_find(&format!("More Actions for {}", design.title))
        .ok_or_else(|| "the card shows no more-actions button".to_owned())?;
    kebab.invoke_accessible_default_action();
    pump(500);
    let card_area = Rect::of(&card);
    let view = sc.view();
    let mut area = card_area;
    let mut build = None;
    for label in CARD_MENU_ITEMS {
        for item in view.by_label(label) {
            let rect = Rect::of(&item);
            let beside = rect.x >= card_area.x - 80.0
                && rect.right() <= card_area.right() + 80.0
                && rect.y >= card_area.y - 4.0
                && rect.y <= card_area.bottom() + 320.0;
            if beside {
                area = area.union(rect);
                if label == "Build This Design" {
                    build = Some(item);
                }
            }
        }
    }
    let build = build.ok_or_else(|| "the card menu does not list Build This Design".to_owned())?;
    hover_over(sc.ctx.app.ui().window(), &build);
    let shot = sc.snap_aside()?;
    Ok(area.grow(8.0).crop(&shot))
}

/// Starts the lesson for the design and waits for the guide to open.
fn start_lesson(sc: &Sc<'_, '_>) -> Result<(), String> {
    let design = sc.select_design(FVS)?;
    sc.show_design()?;
    let ui = sc.ui();
    ui.global::<BuildDesignModel>().invoke_start(design.id);
    let guide = ui.global::<GuideModel>();
    let opened = Sc::wait(180, || {
        guide.get_open() && guide.get_guide_id().starts_with("build:")
    });
    if !opened {
        return Err(format!("the lesson for {:?} did not open", design.title));
    }
    pump(1500);
    Ok(())
}

/// `tutorial_from_design_2.png`: the guide panel at step 1.
///
/// # Errors
///
/// The lesson does not open.
pub fn tutorial_from_design_2(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    start_lesson(sc)?;
    let shot = sc.snap_aside()?;
    Ok(rect_of(&sc.view(), "GuidePanel")?.crop(&shot))
}

/// `tutorial_from_design_3.png`: the guide panel at step 2 (Add G1) with the tier table beside it.
///
/// # Errors
///
/// The lesson does not open or does not reach its second step.
pub fn tutorial_from_design_3(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    start_lesson(sc)?;
    let ui = sc.ui();
    let guide = ui.global::<GuideModel>();
    if guide.get_current_is_manual() {
        guide.invoke_next();
    } else {
        guide.invoke_go_on();
    }
    reach("the lesson's step", Duration::from_secs(90), || {
        guide.get_step_index() >= 1 || guide.get_step_done()
    })?;
    if guide.get_step_index() < 1 && guide.get_step_done() {
        guide.invoke_next();
    }
    let second = Sc::wait(60, || guide.get_step_index() >= 1);
    if !second {
        return Err("the lesson did not reach step 2".to_owned());
    }
    pump(1500);
    let shot = sc.snap_main()?;
    let view = sc.view();
    let panel = rect_of(&view, "GuidePanel")?;
    let area =
        find_inherits(&view, "EditorView").map_or(panel, |editor| panel.union(Rect::of(&editor)));
    Ok(area.crop(&shot))
}
