//! The shots of Design Paths: the Paths view before and after "Look at This Design", the gallery,
//! the detail page, the Simple interface's way in, the pop-out window, the live layers of Optical
//! Diagnostics, the manual commands' window, the preview bar and the Optimize tab's "Lively" aim.
//!
//! Every figure on these pictures is real: the shots of a result (the gallery, the detail page,
//! the preview bar and the pop-out window) show a Quick run, the shot of the look and the one of
//! the live layers show a look, both of which `paths_real` puts on the bench at both sizes. The
//! pop-out shots show the program's own window.
//!
//! Each shot comes in two sizes, 1440 x 900 and 640 x 480 (the `_640` file). At 640 x 480 the
//! Design place shows one pane: a shot of the inspector scrolls the side panel to the
//! inspector's header and shows the whole window.

use crate::{
    frame::{Pane, ScreenRect, find_inherits, heading},
    kit::{
        DOCK_SCROLL, INSPECTOR_SCROLL, SMALL_SIZE, Sc, WIDE_SIZE, click_first, inspector_crop,
        inspector_shot, size_window, sized_shots,
    },
    nav::FVS,
    paths_real,
    support::{app::pump, driving, reach},
};
use pleochroma_cut::{
    EditorModel, OpticalModel, OptimizeModel, PathBuilderModel, PathsModel, PreferencesModel,
    SolidPreviewModel, SolverState, VerdictModel, ViewportModel, harness_kit::said,
    harness_privacy::Said, harness_routes::control::Control, harness_support,
};
use pleochroma_cut_test_support::{
    screen_rect::Rect,
    shot_rules::{LiveLayerGeometry, LiveLayerWarning, first_layer, layer_drawn},
};
use slint::{ComponentHandle, Model, Rgba8Pixel, SharedPixelBuffer};
use std::time::Duration;
use uiprobe::{AccessibleRole, ElementHandle, screenshot::Shot};

/// The place of "Lively" among the Optimize tab's aims (`optimize_view::LIVELY_PRESET_INDEX`).
const LIVELY_INDEX: i32 = 7;
/// The Simple interface's button below the Optimize button.
const EXPLORE_BUTTON: &str = "Explore Paths...";
/// How long the manual command's first stone may take: the base analysis runs on a worker.
const COMMAND_SECS: u64 = 120;
/// How long the look and the layers of Optical Diagnostics may take, in seconds.
const LAYER_SECS: u64 = 120;
/// The check box of the first of the two rock layers in the Optical Diagnostics panel.
const STATIC_LAYER: &str = "Static when rocked layer";
/// The check box of the other rock layer.
const REFLECTION_LAYER: &str = "Viewer's reflection layer";

// ---------------------------------------------------------------------------------------------
// Getting there
// ---------------------------------------------------------------------------------------------

/// Sizes the main window: 640 x 480 for the `_640` shots, 1440 x 900 otherwise.
fn size_main(sc: &Sc<'_, '_>, small: bool) {
    if small {
        sc.small();
    } else {
        size_window(sc.ctx.app.ui(), WIDE_SIZE);
    }
}

/// The Optimize tab of the design `FVS`, in the window size of the shot.
///
/// # Errors
///
/// The design does not open.
pub fn optimize_tab(sc: &Sc<'_, '_>, small: bool) -> Result<(), String> {
    sc.open_in_editor(FVS)?;
    sc.set_inspector_tab(2);
    size_main(sc, small);
    pump(400);
    Ok(())
}

/// Scrolls the dock of the Tiers tab until the inspector's header is at the top of its visible part.
fn inspector_to_top(sc: &Sc<'_, '_>) -> Result<(), String> {
    let ui = sc.ui();
    let dock = Pane::by_id(&ui, "MainWindow", DOCK_SCROLL)?;
    dock.bring_to_top("the inspector", |view| find_inherits(view, "EditorInspector"))?;
    Ok(())
}

/// The whole window with the inspector's first rows under the status strip (the `_640` picture).
///
/// A strip is never a picture: an inspector that shows too little is an error.
fn pane_shot(sc: &Sc<'_, '_>) -> Result<Shot, String> {
    inspector_to_top(sc)?;
    inspector_crop(sc)?;
    sc.snap_main()
}

/// The inspector's shot: the crop of the inspector at the wide size, the whole window with the
/// inspector's first rows at 640 x 480.
///
/// # Errors
///
/// The inspector does not show, or the capture fails.
pub fn inspector_view(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    if small {
        pane_shot(sc)
    } else {
        inspector_shot(sc)
    }
}

/// Scrolls the inspector's body, then the dock, until a control labelled `label` is in the tree (a
/// control scrolled out of a `ScrollView` is not); whether it is.
fn show_label(sc: &Sc<'_, '_>, label: &str) -> bool {
    let ui = sc.ui();
    let shown_in = |id: &str| {
        Pane::by_id(&ui, "MainWindow", id)
            .is_ok_and(|pane| pane.bring_to_top(label, heading(label)).is_ok())
    };
    shown_in(INSPECTOR_SCROLL) || shown_in(DOCK_SCROLL) || sc.view().try_find(label).is_some()
}

// ---------------------------------------------------------------------------------------------
// The shots
// ---------------------------------------------------------------------------------------------

/// `paths_1_idle.png`: the Paths view before the first look, in the Advanced interface.
fn idle_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    optimize_tab(sc, small)?;
    sc.open_paths();
    sc.expand_inspector();
    inspector_view(sc, small)
}

sized_shots!(
    "The Paths view before the first look.",
    paths_1_idle,
    paths_1_idle_640,
    idle_at
);

/// `paths_2_sensed.png`: the Paths view after "Look at This Design", with what the look found.
fn sensed_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    paths_real::create_design(sc)?;
    size_main(sc, small);
    sc.set_inspector_tab(2);
    sc.open_paths();
    paths_real::look_at_design(sc)?;
    sc.expand_inspector();
    inspector_view(sc, small)
}

sized_shots!(
    "The Paths view after the look.",
    paths_2_sensed,
    paths_2_sensed_640,
    sensed_at
);

/// Shrinks the window with a result to 640 x 480 and waits for the pictures at the new size.
fn shrink_result(sc: &Sc<'_, '_>) -> Result<(), String> {
    sc.small();
    let ui = sc.ui();
    paths_real::wait_for_pictures(sc, &ui.global::<PathsModel>())
}

/// `paths_3_gallery.png`: the gallery over the 3D view's slot, with the compact list in the
/// inspector.
fn gallery_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    paths_real::result(sc)?;
    if small {
        shrink_result(sc)?;
    }
    sc.snap_main()
}

sized_shots!(
    "The gallery of paths.",
    paths_3_gallery,
    paths_3_gallery_640,
    gallery_at
);

/// `paths_4_detail.png`: the detail page of the first path.
fn detail_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    paths_real::result(sc)?;
    if small {
        shrink_result(sc)?;
    }
    paths_real::open_detail(sc)?;
    sc.snap_main()
}

sized_shots!(
    "The detail page of a path.",
    paths_4_detail,
    paths_4_detail_640,
    detail_at
);

/// `paths_5_simple.png`: the Simple interface; "Explore Paths..." under the Optimize button opens the
/// Paths view with its link "‹ Back to Optimize".
fn simple_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    optimize_tab(sc, small)?;
    let ui = sc.ui();
    let preferences = ui.global::<PreferencesModel>();
    preferences.set_simple_mode(true);
    preferences.invoke_simple_mode_changed(true);
    pump(500);
    sc.expand_inspector();
    if small {
        inspector_to_top(sc)?;
    }
    if !show_label(sc, EXPLORE_BUTTON) || !click_first(&sc.view(), EXPLORE_BUTTON) {
        return Err(
            "the Simple interface's Optimize tab has no \"Explore Paths...\" button".to_owned(),
        );
    }
    pump(500);
    if !ui.global::<PathsModel>().get_active() {
        return Err("the button \"Explore Paths...\" did not open the Paths view".to_owned());
    }
    inspector_view(sc, small)
}

sized_shots!(
    "The Simple interface's way into the Paths view.",
    paths_5_simple,
    paths_5_simple_640,
    simple_at
);

/// `paths_6_popout.png`: the gallery in the program's own window, after a real run at both sizes.
fn popout_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    paths_real::result(sc)?;
    let size = if small {
        SMALL_SIZE
    } else {
        paths_real::POPOUT_SIZE
    };
    paths_real::popout(sc, size)
}

sized_shots!(
    "The gallery in its own window.",
    paths_6_popout,
    paths_6_popout_640,
    popout_at
);

const fn rock_layer_control(label: &str) -> Control<'_> {
    Control::named(label)
        .role(AccessibleRole::Checkbox)
        .inside_component("OpticalPanel")
}

/// The live Path-Traced pane must have come up from the Paths action itself.
fn check_live_pane(sc: &Sc<'_, '_>, small: bool) -> Result<(), String> {
    let ui = sc.ui();
    let editor = ui.global::<EditorModel>();
    let optical = ui.global::<OpticalModel>();
    let solid = ui.global::<SolidPreviewModel>();
    let viewport = ui.global::<ViewportModel>();
    let view = sc.view();
    let (width, height) = view.size;
    let pane = editor.get_pane_shown();
    if ui.get_active_tab() == 0
        && solid.get_view_mode() == 1
        && viewport.get_shows_editor_design()
        && optical.get_panel_open()
        && (!small || (pane == 0 && (width - 640.0).abs() < 0.5 && (height - 480.0).abs() < 0.5))
        && find_inherits(&view, "SolidViewportView").is_some()
    {
        return Ok(());
    }
    Err(format!(
        "Paths did not reveal the live design and diagnostics at {width}x{height}: \
         place {}, pane {pane}, mode {}, own design {}, diagnostics open {}",
        ui.get_active_tab(),
        solid.get_view_mode(),
        viewport.get_shows_editor_design(),
        optical.get_panel_open(),
    ))
}

/// The conditional overlay component, scoped to this viewport rather than the whole window.
fn live_component(parent: &ElementHandle, name: &str) -> Result<Option<ElementHandle>, String> {
    let mut found = parent
        .query_descendants()
        .match_inherits(name)
        .find_all()
        .into_iter();
    let first = found.next();
    if found.next().is_some() {
        return Err(format!("{name} occurs twice in the live-layer shot"));
    }
    Ok(first)
}

fn live_rect(element: &ElementHandle) -> Result<Rect, String> {
    let opacity = element.computed_opacity();
    if !opacity.is_finite() || opacity <= 0.0 {
        return Err(format!(
            "a live-layer component is mounted but invisible: {:?}",
            element.type_name()
        ));
    }
    Ok(Rect::of(element))
}

fn warning_actions(banner: &ElementHandle) -> Result<Vec<(String, Rect)>, String> {
    banner
        .query_descendants()
        .match_accessible_role(AccessibleRole::Button)
        .find_all()
        .iter()
        .map(|button| {
            let label = button.accessible_label().unwrap_or_default();
            Ok((label.to_string(), live_rect(button)?))
        })
        .collect()
}

fn live_warning_required(ui: &pleochroma_cut::MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    let verdict = ui.global::<VerdictModel>();
    !ui.global::<ViewportModel>().get_view_only()
        && editor.get_enabled()
        && !editor.get_solve_running()
        && !verdict.get_problem_banner_hidden()
        && (editor.get_solve_state() == SolverState::Failed
            || (verdict.get_level() == 2 && !verdict.get_stale()))
}

fn check_live_layer_geometry(sc: &Sc<'_, '_>) -> Result<(), String> {
    let view = sc.view();
    let viewport = live_component(&view.root, "SolidViewportView")?
        .ok_or("SolidViewportView is missing from the live-layer shot")?;
    let component_rect = |name| {
        live_component(&viewport, name)?
            .as_ref()
            .map(live_rect)
            .transpose()
    };
    let banner = live_component(&viewport, "EditProblemBanner")?;
    let actions = banner
        .as_ref()
        .map(warning_actions)
        .transpose()?
        .unwrap_or_default();
    let warning = if let Some(banner) = &banner {
        let slot = viewport
            .query_descendants()
            .match_id("DesignOverlays::banners")
            .find_first()
            .ok_or("the EditProblemBanner has no DesignBanners slot")?;
        Some(LiveLayerWarning {
            slot: live_rect(&slot)?,
            bounds: live_rect(banner)?,
            actions: &actions,
        })
    } else {
        None
    };
    let figures = component_rect("EditFigures")?;
    let (w, h) = view.size;
    LiveLayerGeometry {
        window: Rect { x: 0.0, y: 0.0, w, h },
        viewport: live_rect(&viewport)?,
        diagnostics: component_rect("OpticalPanel")?,
        status: component_rect("StatusPill")?,
        warning,
        figures,
    }
    .check(live_warning_required(&sc.ui()))
}

/// Both layer checkboxes must be completely in the scroll viewport together for this shot.
fn visible_layer_pair(
    sc: &Sc<'_, '_>,
    pane: &Pane<'_, pleochroma_cut::MainWindow>,
    checked: [bool; 2],
) -> bool {
    let view = sc.view();
    [STATIC_LAYER, REFLECTION_LAYER]
        .into_iter()
        .zip(checked)
        .all(|(label, on)| {
            rock_layer_control(label)
                .find_all(&view)
                .first()
                .is_some_and(|handle| {
                    let rect = Rect::of(handle);
                    handle.accessible_checked() == Some(on)
                        && pane
                            .visible(rect)
                            .is_some_and(|part| part.w >= rect.w - 0.5 && part.h >= rect.h - 0.5)
                })
        })
}

/// Presses the remaining real rock-layer checkbox and verifies its effect on the painted map.
fn switch_on_other_layer(
    sc: &Sc<'_, '_>,
    layer: i32,
    before: &SharedPixelBuffer<Rgba8Pixel>,
) -> Result<(), String> {
    let ui = sc.ui();
    let optical = ui.global::<OpticalModel>();
    let other = if layer == 1 {
        STATIC_LAYER
    } else {
        REFLECTION_LAYER
    };
    let scene = harness_support::picture_scenes().ok_or("the live picture has no scene")?;
    let credit = driving::press(sc.ctx.app, rock_layer_control(other))?;
    let on = reach(
        "the repainted pair of rock layers",
        Duration::from_secs(LAYER_SECS),
        || {
            optical.get_viewer_reflection()
                && optical.get_static_when_rocked()
                && optical.get_pattern_ready()
                && harness_support::picture_scenes() == Some(scene)
                && optical.get_pattern_image().to_rgba8().is_some_and(|after| {
                    after.width() == before.width()
                        && after.height() == before.height()
                        && after.as_bytes() != before.as_bytes()
                })
        },
    );
    credit.judge(on.is_ok());
    on
}

/// `paths_7_live_layers.png`: the Path-Traced picture with both rock layers of Optical
/// Diagnostics drawn over it.
fn live_layers_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    paths_real::create_design(sc)?;
    size_main(sc, small);
    sc.set_inspector_tab(2);
    sc.open_paths();
    paths_real::look_at_design(sc)?;
    let ui = sc.ui();
    let paths = ui.global::<PathsModel>();
    let row_codes: Vec<i32> = paths.get_weaknesses().iter().map(|row| row.layer).collect();
    let layer = first_layer(&row_codes)?;
    // The link sets the view mode itself, so the quality is raised before it.
    sc.publish_quality();
    paths.invoke_show_in_live_render(layer);
    let optical = ui.global::<OpticalModel>();
    reach(
        "the layer of the weakness",
        Duration::from_secs(LAYER_SECS),
        || {
            let row_on = if layer == 1 {
                optical.get_viewer_reflection()
            } else {
                optical.get_static_when_rocked()
            };
            optical.get_enabled() && optical.get_pattern_sensed() && row_on
        },
    )?;
    check_live_pane(sc, small)?;
    let pane = Pane::by_id(&ui, "MainWindow", "OpticalPanel::controls-scroll")?;
    pane.bring_to_top("the check box of the first layer", heading(STATIC_LAYER))?;
    if !visible_layer_pair(sc, &pane, [layer == 2, layer == 1]) {
        return Err(
            "both diagnostics checkboxes must be fully visible with only the link's layer on"
                .into(),
        );
    }
    sc.wait_live()?;
    reach("the painted layer of the weakness", Duration::from_secs(LAYER_SECS), || {
        optical.get_pattern_ready() && optical.get_pattern_image().size().width > 0
    })?;
    let first = optical
        .get_pattern_image()
        .to_rgba8()
        .ok_or("the first layer has no RGBA map")?;
    switch_on_other_layer(sc, layer, &first)?;
    sc.wait_live()?;
    let mut drawn = Ok(false);
    reach("the drawn layers", Duration::from_secs(LAYER_SECS), || {
        drawn = layer_drawn(
            optical.get_pattern_sensed(),
            optical.get_pattern_ready(),
            optical.get_pattern_image().size().width,
            &optical.get_pattern_note(),
        );
        drawn != Ok(false)
    })?;
    drawn?;
    check_live_pane(sc, small)?;
    if !visible_layer_pair(sc, &pane, [true, true]) {
        return Err("both diagnostics checkboxes must stay fully visible and checked".into());
    }
    let shot = sc.snap_main()?;
    check_live_layer_geometry(sc)?;
    Ok(shot)
}

sized_shots!(
    "The rock layers of Optical Diagnostics.",
    paths_7_live_layers,
    paths_7_live_layers_640,
    live_layers_at
);

/// `paths_8_manual_commands.png`: the window of "Add Culet Facets" over the tier table.
///
/// The command builds the base analysis on a worker, which takes seconds: the shot waits (real
/// time) until the window holds a stone or a reason, or says what the app answered instead.
fn manual_commands_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    size_main(sc, small);
    sc.show_tiers()?;
    pump(400);
    sc.ctx.app.clear_notice();
    let ui = sc.ui();
    let builder = ui.global::<PathBuilderModel>();
    builder.invoke_builder_open(1, -1);
    let mut said: Option<Said> = None;
    let answered = Sc::wait(COMMAND_SECS, || {
        if matches!(builder.get_builder_status(), 2 | 3) {
            return true;
        }
        if let Some(text) = said::toast(&ui) {
            said = Some(text);
            return true;
        }
        false
    });
    if !answered || builder.get_builder_kind() != 1 {
        return Err(said.map_or_else(
            || format!("\"Add Culet Facets\" gave no stone and no reason within {COMMAND_SECS} s"),
            |said| {
                format!(
                    "\"Add Culet Facets\" opened no window; the app said: {}",
                    said.safe(&sc.cfg.private_words)
                )
            },
        ));
    }
    pump(800);
    sc.snap_main()
}

sized_shots!(
    "The manual commands' window.",
    paths_8_manual_commands,
    paths_8_manual_commands_640,
    manual_commands_at
);

/// `paths_9_preview_bar.png`: the viewport alone under the preview bar of the first path.
fn preview_bar_at(sc: &mut Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    paths_real::result(sc)?;
    if small {
        shrink_result(sc)?;
    }
    paths_real::start_preview(sc)?;
    sc.snap_main()
}

sized_shots!(
    "The preview bar.",
    paths_9_preview_bar,
    paths_9_preview_bar_640,
    preview_bar_at
);

/// `optimize_lively.png`: the Optimize tab with the "Lively" aim picked.
fn lively_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    optimize_tab(sc, small)?;
    let ui = sc.ui();
    let optimize = ui.global::<OptimizeModel>();
    optimize.set_preset_index(LIVELY_INDEX);
    optimize.invoke_preset_changed(LIVELY_INDEX);
    pump(600);
    sc.expand_inspector();
    inspector_view(sc, small)
}

sized_shots!(
    "The Optimize tab with the Lively aim.",
    optimize_lively,
    optimize_lively_640,
    lively_at
);
