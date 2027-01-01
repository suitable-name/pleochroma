//! The pictures of surfaces to look at by eye: tooltips, narrow and short views, high contrast
//! and focus or hover states. They are no assets: a run with `PLEOCHROMA_SCREENS_LOOK=1` takes
//! these instead of `SHOTS` and writes them to `work/screens/desktop`.
//!
//! Every picture starts from a fresh app on the library copy. A state no design reaches (six
//! segments of visible width, a card without figures to copy) is written to the card's model.

use crate::{
    ShotSpec, dialog_shots, editor_shots,
    frame::{Pane, ScreenRect, find_inherits, rect_of},
    kit::{
        NARROW_SIZE, SCALE, Sc, hover_over, narrow_on_picture, size_window,
        unfold_card,
    },
    library_shots::open_tilt,
    look_paths, manual_shots,
    nav::{FVS, GRADING_TRAY, LIGHT_TENT, STUDIO},
    ri_shots,
    support::{ElementHandle, WindowView, app::pump, driving},
    window_shots,
};
use pleochroma::color::metrics::{ActiveEnergy, HeadLadder, LightBudget};
use pleochroma_cut::{
    BaselineModel, CompareModel, EditorModel, LibraryModel, MainWindow, ManipulateModel,
    PleoLight, PleoLightState, PreferencesModel, SettingsModel, ViewportModel,
    gui::light_rows::pleo_light, harness_routes::control::Control, harness_support,
};
use pleochroma_cut_test_support::{
    screen_rect::Rect,
    screens_gate::{displayed_brilliance, editor_card_measured},
};
use pleochroma_editor::guide::viewing_events::LIGHTING_PRESET_CHOSEN;
use pleochroma_editor::rating::{MeasuredView, figure_readout};
use slint::{
    ComponentHandle, Model, SharedString,
    platform::Key,
    private_unstable_api::re_exports::{WindowInner, WindowKind},
};
use std::path::Path;
use uiprobe::{AccessibleRole, screenshot::Shot};

/// How long a tooltip takes to appear, with room to spare.
const TOOLTIP_MS: u64 = 1500;
/// How long the app may take to publish figures, in seconds.
const FIGURES_SECS: u64 = 180;
/// How long the figures of a card must stay the same to count as those of the view on screen,
/// in seconds: the card keeps the figures of the view before until the next ones are measured.
const STILL_SECS: u64 = 4;
/// How long the solid pictures of the comparison window may take, in seconds.
const PICTURE_SECS: u64 = 60;
/// How long the line about a selected tier's handles may take, in seconds.
const HINT_SECS: u64 = 3;
/// The smallest window's height of a view that is short but not narrow.
const SHORT_SIZE: (u32, u32) = (1280, 560);
/// The smallest width, and a height that leaves the figures card its room: at 640 x 480 the
/// toolbar's rows take it, and the view mounts no card.
/// A window in which the open view card shows all of its blocks.
const TALL_SIZE: (u32, u32) = (1920, 1800);
/// `ViewportModel.set_view` from the top.
const TOP_VIEW: i32 = 1;
/// The standard's ladder cell.
const STANDARD_CELL: &str = "16\u{b0} \u{b7} 30 cm ";

/// Every picture to look at, by file stem. The names without `look_` are shots of the
/// published set that show one of the surfaces.
pub const LOOK_SHOTS: [ShotSpec; 36] = shot_list![
    ("look_card_note_simple_640", card_note_simple_640),
    ("look_ray_chip_panel", ray_chip_panel),
    ("look_tilt_switches_640", tilt_switches_640),
    ("look_tilt_legend_640", tilt_legend_640),
    ("look_figures_card_640", figures_card_640),
    ("compare_tilt_640", ri_shots::compare_tilt_640),
    ("optimizer__compare_2", window_shots::compare_2),
    ("look_compare_window", compare_window),
    ("look_compare_window_640", compare_window_640),
    ("angle_sweep", manual_shots::angle_sweep),
    ("angle_sweep_two_tiers", dialog_shots::angle_sweep_two_tiers),
    ("look_paths_sensed_640", look_paths::sensed_640),
    ("look_paths_gallery_640", look_paths::gallery_640),
    ("look_paths_detail_640", look_paths::detail_640),
    ("look_paths_bar_640", look_paths::bar_640),
    ("look_view_card_tooltip", view_card_tooltip),
    ("look_edit_card_tooltip", edit_card_tooltip),
    ("look_ladder_tooltip", ladder_tooltip),
    ("look_light_budget", light_budget),
    ("look_light_budget_contrast", light_budget_contrast),
    ("look_view_card_short", view_card_short),
    ("look_budget_popover_640", budget_popover_640),
    ("look_budget_popover_640_block", budget_popover_640_block),
    ("look_edit_card_no_copy", edit_card_no_copy),
    ("look_head_shadow_tooltip", head_shadow_tooltip),
    ("look_stone_pose_grading", stone_pose_grading),
    ("look_stone_pose_tent", stone_pose_tent),
    ("look_product_shot_grading", product_shot_grading),
    ("look_product_shot_tent", product_shot_tent),
    ("look_product_shot_hdr", product_shot_hdr),
    ("look_hidden_handle", hidden_handle),
    ("look_planner_focus", planner_focus),
    ("look_planner_hover", planner_hover),
    ("retarget_dialog", editor_shots::retarget_dialog),
    ("retarget_dialog_1", editor_shots::retarget_dialog_1),
    ("retarget_dialog_ray", editor_shots::retarget_dialog_ray),
];

/// The first element whose accessible label is `start`, else the first whose label starts so.
fn labelled(view: &WindowView, start: &str) -> Result<ElementHandle, String> {
    let labels = view.labels();
    labels
        .iter()
        .find(|label| *label == start)
        .or_else(|| labels.iter().find(|label| label.starts_with(start)))
        .and_then(|label| view.by_label(label).into_iter().next())
        .ok_or_else(|| format!("nothing on screen is labelled {start:?}"))
}

/// Hovers `element` of the main window, waits for its tooltip and takes the whole window.
fn tooltip_shot(sc: &Sc<'_, '_>, element: &ElementHandle) -> Result<Shot, String> {
    hover_over(sc.ctx.app.ui().window(), element);
    pump(TOOLTIP_MS);
    sc.snap_main()
}

/// The Approximate chip of the Ray-Traced view with its panel open.
fn ray_chip_panel(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    sc.set_view_mode(4)?;
    sc.wait_live()?;
    let chip = labelled(&sc.view(), "Ray-Traced is approximate")?;
    tooltip_shot(sc, &chip)
}

/// The tilt dialog with all four switches on, in the smallest window.
fn tilt_with_switches(sc: &Sc<'_, '_>) -> Result<(), String> {
    sc.select_design(STUDIO)?;
    sc.show_design()?;
    open_tilt(sc)?;
    for label in [
        "Head Shadow %",
        "Compare Motions",
        "Compare Skies",
        "Table Only",
    ] {
        let found = dialog_shots::scroll_to_label(sc, "PerformanceGraphDialog", label)?;
        found.invoke_accessible_default_action();
        pump(300);
    }
    sc.small();
    pump(800);
    Ok(())
}

/// The switches of the tilt dialog at 640 x 480.
fn tilt_switches_640(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    tilt_with_switches(sc)?;
    dialog_shots::scroll_to_label(sc, "PerformanceGraphDialog", "Table Only")?;
    pump(500);
    sc.snap_main()
}

/// The legend under the chart of the same dialog.
fn tilt_legend_640(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    tilt_with_switches(sc)?;
    dialog_shots::scroll_to_label(sc, "PerformanceGraphDialog", "Head Shadow, table")?;
    pump(500);
    sc.snap_main()
}

/// The catalogue binding and editor revision of the FVS opened for this capture.
struct FvsCard {
    entry: i64,
    revision: (u64, u64),
}

impl FvsCard {
    fn brilliance(&self, ui: &MainWindow) -> Option<SharedString> {
        if ui.global::<ViewportModel>().get_view_owner() != 1
            || harness_support::editor_source_entry_id() != Some(self.entry)
            || harness_support::design_revision() != Some(self.revision)
        {
            return None;
        }
        let baseline = ui.global::<BaselineModel>();
        let row = baseline.get_card_open().iter().find(|row| row.name == "Brilliance")?;
        editor_card_measured(
            pleochroma_cut::gui::harness_baseline_at_rest(),
            baseline.get_stale(),
            baseline.get_card_compared(),
            row.value.as_str(),
            baseline.get_card_copy().as_str(),
        )
        .then_some(row.value)
    }

    fn is_visible(&self, sc: &Sc<'_, '_>) -> bool {
        let Some(value) = self.brilliance(&sc.ui()) else {
            return false;
        };
        let view = sc.view();
        let Some(card) = find_inherits(&view, "EditFigures") else {
            return false;
        };
        let window = Rect { x: 0.0, y: 0.0, w: view.size.0, h: view.size.1 };
        let rows = card.query_descendants().match_inherits("FigureRow").find_all();
        rows.iter().any(|row| {
            let rect = Rect::of(row);
            rect.w > 0.0 && rect.h > 0.0 && window.holds(rect) && Rect::of(&card).holds(rect)
                && row.accessible_label().is_some_and(|label| {
                    displayed_brilliance(value.as_str(), label.as_str())
                })
        })
    }
}

/// Opens `FVS` and waits for its own settled comparison with measured Brilliance.
fn editor_with_card(sc: &Sc<'_, '_>) -> Result<FvsCard, String> {
    sc.open_in_editor(FVS)?;
    sc.set_view_mode(0)?;
    let ui = sc.ui();
    let library = ui.global::<LibraryModel>();
    let entry = library.get_selected_entry_id();
    if entry < 0 || !library.get_current_detail().title.eq_ignore_ascii_case(FVS) {
        return Err("the selected library detail is not FVS".to_owned());
    }
    let revision = harness_support::design_revision().ok_or("FVS has no editor revision")?;
    let card = FvsCard { entry: i64::from(entry), revision };
    if Sc::wait(FIGURES_SECS, || card.brilliance(&ui).is_some()) {
        Ok(card)
    } else {
        Err("the editor's current FVS card holds no settled Brilliance reading".to_owned())
    }
}

/// The narrowest window with the Baseline figures card open on the picture.
fn figures_card_640(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    editor_with_card(sc)?;
    narrow_on_picture(sc, NARROW_SIZE);
    unfold_card(sc)?;
    sc.snap_main()
}

/// The Simple card in the narrowest window with a note long enough for two lines. The note is
/// written to the card's model.
fn card_note_simple_640(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    editor_with_card(sc)?;
    let ui = sc.ui();
    let preferences = ui.global::<PreferencesModel>();
    preferences.set_simple_mode(true);
    preferences.invoke_simple_mode_changed(true);
    narrow_on_picture(sc, NARROW_SIZE);
    unfold_card(sc)?;
    let baseline = ui.global::<BaselineModel>();
    baseline.set_note_names_baseline(false);
    baseline.set_note("The tilt averages were not measured. Solve the design first.".into());
    pump(500);
    sc.snap_main()
}

/// The comparison window of the design against its snapshot, at `size`.
fn compare_window_at(sc: &Sc<'_, '_>, size: (u32, u32)) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    let ui = sc.ui();
    let editor = ui.global::<EditorModel>();
    editor.invoke_snapshot_design();
    if !Sc::wait(30, || editor.get_has_snapshot()) {
        return Err("no snapshot was held".to_owned());
    }
    let pavilion = editor
        .get_tiers()
        .iter()
        .position(|tier| tier.name.starts_with('P'))
        .and_then(|row| i32::try_from(row).ok())
        .ok_or_else(|| "the design has no pavilion tier".to_owned())?;
    sc.nudge_tiers(&[(pavilion, 1.0)])?;
    ui.global::<CompareModel>().invoke_open_snapshot();
    let ready = Sc::wait(FIGURES_SECS, || {
        harness_support::compare_window().is_some_and(|window| {
            let model = window.global::<CompareModel>();
            !model.get_status().contains("Solving") && model.get_metric_rows().row_count() > 0
        })
    });
    let window = harness_support::compare_window()
        .filter(|_| ready)
        .ok_or_else(|| "the comparison window shows no figures".to_owned())?;
    size_window(&window, size);
    // Both pictures belong to the size of the window: they are drawn again after the resize.
    let model = window.global::<CompareModel>();
    let sides = || {
        [
            model.get_before_image().size(),
            model.get_after_image().size(),
        ]
    };
    let wanted = |extent: f32| pleochroma::cast::f32_to_u32((extent * SCALE).round());
    let drawn = Sc::wait(PICTURE_SECS, || {
        let (width, height) = (
            wanted(model.get_image_width()),
            wanted(model.get_image_height()),
        );
        sides()
            .iter()
            .all(|side| side.width.abs_diff(width) <= 1 && side.height.abs_diff(height) <= 1)
    });
    if !drawn {
        return Err(format!(
            "the comparison window shows no pictures of its size: {:?}, wanted {} x {} at scale {SCALE}, status {:?}",
            sides(),
            model.get_image_width(),
            model.get_image_height(),
            model.get_status()
        ));
    }
    pump(500);
    sc.snap_window("CompareWindow", &window)
}

/// The comparison window and its strip of figures.
fn compare_window(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    compare_window_at(sc, (1280, 820))
}

/// The same window at 640 x 480.
fn compare_window_640(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    compare_window_at(sc, (640, 480))
}

/// Waits until the percentages on screen have stopped changing (see [`STILL_SECS`]).
fn settle_figures(sc: &Sc<'_, '_>) -> Result<(), String> {
    let read = || {
        let mut labels = sc.view().labels();
        labels.retain(|label| label.ends_with(" %"));
        labels
    };
    let mut last = read();
    for _ in 0..FIGURES_SECS / STILL_SECS {
        if !Sc::wait(STILL_SECS, || read() != last) && !last.is_empty() {
            return Ok(());
        }
        last = read();
    }
    Err(format!("the figures keep changing: {last:?}"))
}

/// A library row shown view-only, with its view card open and measured.
fn view_card(sc: &Sc<'_, '_>) -> Result<(), String> {
    sc.show_view_only(FVS, STUDIO)?;
    sc.set_view_mode(0)?;
    let ui = sc.ui();
    let viewport = ui.global::<ViewportModel>();
    if !Sc::wait(FIGURES_SECS, || viewport.get_figures_measured()) {
        return Err("the view card was not measured".to_owned());
    }
    pump(1000);
    unfold_card(sc)?;
    settle_figures(sc)
}

/// The view card's tooltip.
fn view_card_tooltip(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    view_card(sc)?;
    let row = labelled(&sc.view(), "Brilliance ")?;
    tooltip_shot(sc, &row)
}

/// The editor card's tooltip.
fn edit_card_tooltip(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    editor_with_card(sc)?;
    unfold_card(sc)?;
    let row = labelled(&sc.view(), "Brilliance ")?;
    tooltip_shot(sc, &row)
}

/// The tooltip of "Brilliance by distance".
fn ladder_tooltip(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    view_card(sc)?;
    size_window(sc.ctx.app.ui(), TALL_SIZE);
    pump(600);
    let cell = labelled(&sc.view(), STANDARD_CELL)?;
    tooltip_shot(sc, &cell)
}

/// A block whose six shares all have a visible part of the bar, with the five distances.
fn six_shares() -> PleoLight {
    let budget = LightBudget {
        brilliance_pct: 38.0,
        glare_pct: 14.0,
        head_shadow_pct: 18.0,
        leak_pct: 13.0,
        dark_sky_pct: 10.0,
        unresolved_pct: 7.0,
        samples: 1,
    };
    let ladder = HeadLadder {
        brilliance: [50.0, 47.5, 44.0, 40.0, 33.0],
        glare: [14.0; 5],
        sky_brightness: [0.0; 3],
    };
    let active = ActiveEnergy {
        brilliance_pct: 38.0,
        glare_pct: 14.0,
        brightness_pct: 52.0,
        head_shadow_pct: 0.0,
        unresolved_pct: 0.0,
        samples: 1,
        unresolved_bounds_error: false,
    };
    pleo_light(
        &figure_readout(&MeasuredView {
            active: Some(&active),
            budget: Some(&budget),
            ladder: Some(&ladder),
            head_deg: Some(16.0),
            ..MeasuredView::default()
        })
        .light,
    )
}

/// The view card alone, in a tall window, with the six shares written to it.
fn budget_card(sc: &Sc<'_, '_>, high_contrast: bool) -> Result<Shot, String> {
    view_card(sc)?;
    let ui = sc.ui();
    if high_contrast {
        let preferences = ui.global::<PreferencesModel>();
        preferences.set_high_contrast(true);
        preferences.invoke_high_contrast_changed(true);
    }
    size_window(sc.ctx.app.ui(), TALL_SIZE);
    pump(1500);
    let viewport = ui.global::<ViewportModel>();
    viewport.set_figures_light(six_shares());
    pump(300);
    let light = viewport.get_figures_light();
    if light.state != PleoLightState::Budget || light.keys.row_count() != 6 {
        return Err("a measurement replaced the six shares before the picture".to_owned());
    }
    let shot = sc.snap_main()?;
    Ok(rect_of(&sc.view(), "LiveFigures")?.crop(&shot))
}

/// The six segments, the two-column legend and the five distance cells.
fn light_budget(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    budget_card(sc, false)
}

/// The same block in high contrast.
fn light_budget_contrast(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    budget_card(sc, true)
}

/// The Advanced view card in a view that is wide and short.
fn view_card_short(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    view_card(sc)?;
    size_window(sc.ctx.app.ui(), SHORT_SIZE);
    pump(1000);
    sc.snap_main()
}

/// The popover of the figures with its block, in the smallest window.
fn open_small_popover(sc: &Sc<'_, '_>) -> Result<(), String> {
    view_card(sc)?;
    sc.small_on_picture();
    sc.ui()
        .global::<ViewportModel>()
        .set_figures_help_open(true);
    pump(800);
    if find_inherits(&sc.view(), "FiguresHelp").is_none() {
        return Err("the popover did not open".to_owned());
    }
    Ok(())
}

/// The popover as it opens.
fn budget_popover_640(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    open_small_popover(sc)?;
    sc.snap_main()
}

/// The popover scrolled to "Where the light goes".
fn budget_popover_640_block(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    open_small_popover(sc)?;
    dialog_shots::scroll_to_label(sc, "FiguresHelp", "Where the light goes")?;
    pump(500);
    sc.snap_main()
}

/// The editor card with nothing to copy: no copy icon in its header.
fn edit_card_no_copy(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    editor_with_card(sc)?;
    unfold_card(sc)?;
    sc.ui().global::<BaselineModel>().set_card_copy("".into());
    pump(300);
    let shot = sc.snap_main()?;
    Ok(rect_of(&sc.view(), "EditFigures")?.crop(&shot))
}

fn active_rig(ui: &MainWindow) -> Option<pleochroma_cut::LightingRigRow> {
    let viewport = ui.global::<ViewportModel>();
    let index = usize::try_from(viewport.get_selected_lighting_index()).ok()?;
    viewport.get_lighting_rigs().row_data(index)
}

fn lighting_selected(ui: &MainWindow, light: &str, map: Option<&Path>) -> bool {
    active_rig(ui).is_some_and(|rig| rig.full_name.eq_ignore_ascii_case(light))
        && ui.global::<SettingsModel>().get_env_map_loaded() == map.is_some()
        && harness_support::active_environment().is_some_and(|environment| {
            environment.has_map == map.is_some()
                && environment.source.as_deref().map(Path::new) == map
        })
}

/// The Lighting tab of FVS under the rig actually selected from the gallery.
fn lighting_tab(sc: &Sc<'_, '_>, light: &str) -> Result<FvsCard, String> {
    let card = editor_with_card(sc)?;
    sc.show_panel(2);
    let change = Control::named("Lighting Rig").inside_component("LightingTab");
    driving::scroll_to(sc.ctx.app, "DesignPanel", change)?;
    let opened = driving::press(sc.ctx.app, change)?;
    let target = Control::named(light).role(AccessibleRole::RadioButton).inside_component("RigGallery");
    let shown = Sc::wait(15, || !target.find_all(&sc.view()).is_empty());
    opened.judge(shown);
    if !shown {
        return Err(format!("the Lighting Rig gallery did not offer {light}"));
    }
    let count = harness_support::tutorial_event_count(LIGHTING_PRESET_CHOSEN);
    let choice = driving::press(sc.ctx.app, target)?;
    let ui = sc.ui();
    let selected = Sc::wait(15, || {
        harness_support::tutorial_event_count(LIGHTING_PRESET_CHOSEN) == count + 1
            && find_inherits(&sc.view(), "RigGallery").is_none()
            && lighting_selected(&ui, light, None)
    });
    choice.judge(selected);
    if !selected {
        return Err(format!("the lighting did not change to {light} through the rig gallery"));
    }
    sc.settle_picture()?;
    unfold_card(sc)?;
    wait_lighting_card(sc, &card, light, None)?;
    Ok(card)
}

fn lighting_control(
    sc: &Sc<'_, '_>,
    label: &str,
    role: AccessibleRole,
) -> Result<ElementHandle, String> {
    let ui = sc.ui();
    let pane = Pane::largest_in(&ui, "MainWindow", "DesignPanel")?;
    let target = Control::named(label).role(role).inside_component("LightingTab");
    pane.discover(label, || {
        let controls = target.find_all(&sc.view());
        let [element] = controls.as_slice() else {
            return None;
        };
        let rect = Rect::of(element);
        (rect.w > 0.0 && rect.h > 0.0 && pane.rect().holds(rect)).then(|| element.clone())
    })
}

fn lighting_ready(sc: &Sc<'_, '_>, card: &FvsCard, light: &str, map: Option<&Path>) -> bool {
    lighting_selected(&sc.ui(), light, map) && card.is_visible(sc)
}

fn wait_lighting_card(sc: &Sc<'_, '_>, card: &FvsCard, light: &str, map: Option<&Path>) -> Result<(), String> {
    if Sc::wait(FIGURES_SECS, || lighting_ready(sc, card, light, map)) {
        Ok(())
    } else {
        Err(format!("the visible FVS comparison lacks its current Brilliance under {light}"))
    }
}

fn lighting_capture(sc: &Sc<'_, '_>, card: &FvsCard, light: &str, map: Option<&Path>) -> Result<Shot, String> {
    let shot = sc.snap_main()?;
    if lighting_ready(sc, card, light, map) {
        Ok(shot)
    } else {
        Err("the FVS comparison or lighting changed during capture".to_owned())
    }
}

fn lighting_tooltip(
    sc: &Sc<'_, '_>, card: &FvsCard, light: &str, map: Option<&Path>, element: &ElementHandle,
) -> Result<Shot, String> {
    let ui = sc.ui();
    hover_over(ui.window(), element);
    pump(TOOLTIP_MS);
    let tooltip_open = || WindowInner::from_pub(ui.window()).active_popups()
        .iter().any(|popup| matches!(popup.window_kind, WindowKind::ToolTip));
    if !tooltip_open() {
        return Err("the requested Lighting tooltip did not open".to_owned());
    }
    let shot = lighting_capture(sc, card, light, map)?;
    if tooltip_open() {
        Ok(shot)
    } else {
        Err("the requested Lighting tooltip disappeared before capture settled".to_owned())
    }
}

/// The tooltip of the Head Shadow slider.
fn head_shadow_tooltip(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    let card = lighting_tab(sc, GRADING_TRAY)?;
    let viewer = lighting_control(sc, "Viewer", AccessibleRole::Button)?;
    if viewer.accessible_expanded() != Some(true) {
        viewer.invoke_accessible_default_action();
    }
    let slider = lighting_control(sc, "Head Shadow", AccessibleRole::Slider)?;
    if !slider.accessible_description().is_some_and(|hint| hint.starts_with("How much of the sky")) {
        return Err("the Grading Head Shadow slider did not offer its supported hint".to_owned());
    }
    lighting_tooltip(sc, &card, GRADING_TRAY, None, &slider)
}

/// The Stone Pose block with its line under `light`.
fn stone_pose_at(sc: &Sc<'_, '_>, light: &str) -> Result<Shot, String> {
    let card = lighting_tab(sc, light)?;
    product_shot_button(sc, false)?;
    reveal_stone_pose(sc)?;
    lighting_capture(sc, &card, light, None)
}

/// The line with its tray sentence (the Grading tray).
fn stone_pose_grading(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    stone_pose_at(sc, GRADING_TRAY)
}

/// The line under the Light Tent.
fn stone_pose_tent(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    stone_pose_at(sc, LIGHT_TENT)
}

fn tray_available(ui: &MainWindow, hdr: bool) -> bool {
    !hdr && ui.global::<SettingsModel>().get_backdrop_index() != 0
        && active_rig(ui).is_some_and(|rig| rig.stone_shadow)
}

fn reveal_stone_pose(sc: &Sc<'_, '_>) -> Result<(), String> {
    const POSE: &str =
        "Design shows the posed stone too; the design, the Diagram, the metrics and the Tilt views stay as designed.";
    let ui = sc.ui();
    let note = if tray_available(&ui, false) {
        format!("The stone rests on the tray at its lowest point; the shadow and the reflection follow. {POSE}")
    } else {
        POSE.to_owned()
    };
    let pane = Pane::largest_in(&ui, "MainWindow", "DesignPanel")?;
    pane.discover("the complete Stone Pose heading, button and note", || {
        let view = sc.view();
        [("STONE POSE", AccessibleRole::Text), ("Product Shot", AccessibleRole::Button),
            (note.as_str(), AccessibleRole::Text)]
            .into_iter()
            .all(|(label, role)| {
                let found = Control::named(label).role(role).inside_component("LightingTab").find_all(&view);
                let [element] = found.as_slice() else { return false };
                let rect = Rect::of(element);
                rect.w > 0.0 && rect.h > 0.0 && pane.rect().holds(rect)
            })
            .then_some(())
    })
}

fn product_shot_button(sc: &Sc<'_, '_>, hdr: bool) -> Result<ElementHandle, String> {
    let button = lighting_control(sc, "Product Shot", AccessibleRole::Button)?;
    let ui = sc.ui();
    let ending = if tray_available(&ui, hdr) {
        "Lighting stays as it is; turn the Tray Reflection on for the mirror."
    } else if !hdr && active_rig(&ui).is_some_and(|rig| rig.stays_with_viewer) {
        "This light stays with you, and so does the tray: there is no mirror image."
    } else {
        "The Tray Reflection needs a studio light with a backdrop."
    };
    let hint = button.accessible_description().ok_or("the Product Shot hint is absent")?;
    if !hint.starts_with("One click for a product picture:") || !hint.ends_with(ending) {
        return Err("the Product Shot hint does not match the selected environment".to_owned());
    }
    Ok(button)
}

/// The note of the Product Shot button.
fn product_shot_note(sc: &Sc<'_, '_>, card: &FvsCard, light: &str, map: Option<&Path>) -> Result<Shot, String> {
    wait_lighting_card(sc, card, light, map)?;
    let button = product_shot_button(sc, map.is_some())?;
    lighting_tooltip(sc, card, light, map, &button)
}

/// The note under the Grading tray.
fn product_shot_grading(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    let card = lighting_tab(sc, GRADING_TRAY)?;
    product_shot_note(sc, &card, GRADING_TRAY, None)
}

/// The note under the Light Tent.
fn product_shot_tent(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    let card = lighting_tab(sc, LIGHT_TENT)?;
    product_shot_note(sc, &card, LIGHT_TENT, None)
}

/// The note with an HDR map loaded: a one-pixel grey map the shot writes.
fn product_shot_hdr(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    let card = lighting_tab(sc, LIGHT_TENT)?;
    let bytes = crate::support::one_pixel_hdr([0x80, 0x80, 0x80, 0x81]);
    let map = sc.ctx.scratch_file("studio.hdr");
    std::fs::write(&map, &bytes).map_err(|error| format!("cannot write the map: {error}"))?;
    let ui = sc.ui();
    crate::support::choose_hdr_map(&ui, &map);
    if !Sc::wait(60, || {
        lighting_selected(&ui, LIGHT_TENT, Some(&map))
            && harness_support::active_environment().is_some_and(|environment| {
                environment.bytes.as_deref().is_some_and(|loaded| loaded.as_slice() == bytes.as_slice())
            })
    }) {
        return Err("the capture's HDR map did not reach the live environment".to_owned());
    }
    sc.settle_picture()?;
    product_shot_note(sc, &card, LIGHT_TENT, Some(&map))
}

/// The table facet seen from the top with Larger Handles on: the depth handle is hidden and the
/// line under the toolbar says why.
fn hidden_handle(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    sc.set_view_mode(0)?;
    let ui = sc.ui();
    let preferences = ui.global::<PreferencesModel>();
    preferences.set_large_handles(true);
    preferences.invoke_large_handles_changed(true);
    ui.global::<ViewportModel>().invoke_set_view(TOP_VIEW);
    pump(1500);
    let editor = ui.global::<EditorModel>();
    let manipulate = ui.global::<ManipulateModel>();
    let mut hints = Vec::new();
    // The table is the last tier: it lies flat under a look from the top.
    for row in (0..editor.get_tiers().row_count()).rev() {
        editor.set_selected_tier_index(i32::try_from(row).unwrap_or(-1));
        // The handles follow the pose of the last frame a worker planned: the line changes in
        // real time.
        let hidden = || manipulate.get_hint_text().contains("D is hidden");
        if Sc::wait(HINT_SECS, hidden) {
            return sc.snap_main();
        }
        hints.push(manipulate.get_hint_text().to_string());
    }
    Err(format!(
        "no tier hides its depth handle when seen from the top; the hints were {hints:?}{}",
        harness_support::hover_diagnostic_snapshot()
            .frames
            .describe()
    ))
}

/// The Rough Planner with the keyboard focus moved in with Tab.
fn planner_focus(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    let window = window_shots::planner_with_block(sc)?;
    for _ in 0..3 {
        driving::stroke_for(window.window(), Key::Tab, 200);
    }
    window_shots::wait_planner_view(sc, &window)?;
    sc.snap_window("RoughPlannerWindow", &window)
}

/// The Rough Planner with the pointer on its Plan button.
fn planner_hover(sc: &mut Sc<'_, '_>) -> Result<Shot, String> {
    let window = window_shots::planner_with_block(sc)?;
    window_shots::wait_planner_view(sc, &window)?;
    let view = WindowView::of("RoughPlannerWindow", &window);
    let plan = labelled(&view, "Plan")?;
    hover_over(window.window(), &plan);
    pump(TOOLTIP_MS);
    sc.snap_window("RoughPlannerWindow", &window)
}
