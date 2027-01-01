//! The short and tall Optical Diagnostics panel, its live first checkbox and the bottom row.

use super::{Card, select_top_tab_model, show_edit_tab, template_design};
use crate::{
    scenarios::picture_overlays::diagnostic_geometry,
    support::{
        Ctx, HarnessApp,
        app::{pump, wait_until},
        driving,
    },
};
use pleochroma_cut::{
    EditorModel, MainWindow, OpticalModel, SolidPreviewModel, SolverState, ViewportModel,
    harness_routes::control::Control, harness_support,
};
use pleochroma_editor::guide::viewing_events::OPTICAL_DIAGNOSTICS_ENABLED;
use slint::ComponentHandle;
use std::time::Duration;
use uiprobe::{AccessibleRole, ElementHandle, view::{WindowView, geometry::Rect}};

const FIRST: Control<'static> = Control::named("Enable Optical Diagnostics")
    .role(AccessibleRole::Checkbox)
    .inside_component("OpticalPanel");
const PANEL: Control<'static> = Control::component("OpticalPanel");

/// The short viewport must leave the entire measured first control usable while the panel is
/// under 160 px. A taller viewport can show a larger panel and its legend at the same time.
pub(super) fn diagnostics_panel_stays_above_the_bottom_row(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    if !ctx.wait_for("the first design solves", Duration::from_secs(30), || {
        editor.get_solve_state() == SolverState::Solved
            && !editor.get_solve_running()
            && ui.global::<ViewportModel>().get_view_owner() == 1
            && harness_support::solved_masts_match_design()
    }) {
        return;
    }
    select_top_tab_model(ctx.app, 0);
    let optical = ui.global::<OpticalModel>();
    ui.global::<SolidPreviewModel>().set_view_mode(1);
    optical.set_panel_open(true);
    for (width, height) in [(1100, 480), (1366, 1000)] {
        ctx.app.set_size(width, height);
        pump(400);
        let short = height == 480;
        let case = format!("{width} x {height}");
        if !inspect(ctx, &case, short, false) || !change_checkbox(ctx, &ui, &case, true) {
            break;
        }
        let measured = inspect(ctx, &case, short, true);
        let restored = change_checkbox(ctx, &ui, &case, false);
        if !measured || !restored || !inspect(ctx, &case, short, false) {
            break;
        }
    }

    optical.set_panel_open(false);
    pump(150);
    ctx.check_health("the Optical Diagnostics panel at both heights");
}

fn one_control(view: &WindowView, control: Control<'_>) -> Result<ElementHandle, String> {
    let found = control.find_all(view);
    if let [handle] = found.as_slice() {
        Ok(handle.clone())
    } else {
        Err(format!("expected one visible {:?}, found {}", control.label(), found.len()))
    }
}

fn bounds(view: &WindowView, control: Control<'_>) -> Result<Rect, String> {
    let handle = one_control(view, control)?;
    let rect = view.spot(&handle).rect();
    if rect.is_empty() {
        Err(format!("the {:?} has no drawn area", control.label()))
    } else {
        Ok(rect)
    }
}

fn inspect(ctx: &mut Ctx<'_>, case: &str, short: bool, enabled: bool) -> bool {
    match inspect_current(ctx.app, short, enabled) {
        Ok(()) => true,
        Err((check, why)) => ctx.expect(
            false,
            check,
            format!(
                "{case}, enabled {enabled}: {why}. {}",
                diagnostic_geometry(&ctx.app.main_view()),
            ),
        ),
    }
}

fn inspect_current(app: &HarnessApp, short: bool, enabled: bool) -> Result<(), (&'static str, String)> {
    let view = app.main_view();
    let window = Rect::new(0.0, 0.0, view.size.0, view.size.1);
    let structure = |why| ("diagnostics-panel-open", why);
    let panel = bounds(&view, PANEL).map_err(structure)?;
    let viewport = bounds(&view, Control::component("SolidViewportView")).map_err(structure)?;
    let scroll = bounds(&view, Control::element("OpticalPanel::controls-scroll")).map_err(structure)?;
    let row = bounds(&view, Control::element("SolidViewportToolbar::right-group")).map_err(structure)?;
    let pill = bounds(&view, Control::element("SolidViewportToolbar::status-pill")).map_err(structure)?;
    let check = one_control(&view, FIRST).map_err(structure)?;
    let spot = view.spot(&check);
    let first = spot.rect();
    let visible = spot.visible_rect();

    if (panel.h < 160.0) != short {
        return Err(("diagnostics-panel-has-no-160-floor", format!("measured panel: {panel:?}")));
    }
    if !window.contains(&panel, 0.5) || !viewport.contains(&panel, 0.5)
        || panel.bottom() + 16.0 > row.y + 0.5 || panel.bottom() > pill.y + 0.5
    {
        return Err(("diagnostics-panel-above-the-bottom-row", format!(
            "panel {panel:?}, viewport {viewport:?}, bottom row {row:?}, status pill {pill:?}"
        )));
    }
    if first.is_empty() || !scroll.contains(&first, 0.5) || !panel.contains(&first, 0.5)
        || visible.is_none_or(|clip| !clip.contains(&first, 0.5))
        || check.accessible_checked() != Some(enabled)
    {
        return Err(("diagnostics-panel-first-control", format!(
            "whole checkbox {first:?}, visible bounds {visible:?}, scroller {scroll:?}, checked {:?}",
            check.accessible_checked(),
        )));
    }
    let strips: Vec<_> = Control::component("OpticalStrip").find_all(&view).iter()
        .map(|handle| view.spot(handle).rect())
        .filter(|bounds| !bounds.is_empty())
        .collect();
    if strips.len() != usize::from(enabled && !short)
        || strips.iter().any(|strip| panel.bottom() > strip.y + 0.5)
    {
        return Err(("diagnostics-panel-legend-room", format!("panel {panel:?}, legend {strips:?}")));
    }
    Ok(())
}

fn change_checkbox(ctx: &mut Ctx<'_>, ui: &MainWindow, case: &str, enabled: bool) -> bool {
    let optical = ui.global::<OpticalModel>();
    let mark = harness_support::tutorial_event_count(OPTICAL_DIAGNOSTICS_ENABLED);
    let expected = mark + usize::from(enabled);
    let credit = match driving::pointer_press(ctx.app, FIRST) {
        Ok(credit) => credit,
        Err(why) => {
            return ctx.expect(
                false,
                "diagnostics-panel-first-control-press",
                format!("{case}: {why}. {}", diagnostic_geometry(&ctx.app.main_view())),
            );
        }
    };
    let app = &*ctx.app;
    let changed = wait_until(Duration::from_secs(5), || {
        optical.get_panel_open() && optical.get_enabled() == enabled
            && one_control(&app.main_view(), FIRST).is_ok_and(|handle| handle.accessible_checked() == Some(enabled))
            && harness_support::tutorial_event_count(OPTICAL_DIAGNOSTICS_ENABLED) == expected
    });
    credit.judge(changed);
    changed || ctx.expect(false, "diagnostics-panel-first-control-press", format!(
        "{case}: expected checked {enabled} and event count {expected}. Panel open {}, enabled {}, event count {}. {}",
        optical.get_panel_open(), optical.get_enabled(),
        harness_support::tutorial_event_count(OPTICAL_DIAGNOSTICS_ENABLED),
        diagnostic_geometry(&ctx.app.main_view()),
    ))
}
