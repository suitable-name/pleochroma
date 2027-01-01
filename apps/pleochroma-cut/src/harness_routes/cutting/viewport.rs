//! Picking facets in the Solid and Diagram views.
//!
//! The pointer moves over the picture until the app's own hover reading names the wanted facet,
//! and that spot is clicked, the way a learner reads what is under the pointer before clicking.
//! A point that lies under an overlay never reaches the picture, so the app's reading does not
//! change there and the sweep passes it by.

use super::{CROWN_MAIN, drag::frame_current, tiers};
use crate::{
    EditorModel, MainWindow, ManipulateModel, ShowState, SolidPreviewModel, ViewportModel,
    harness_effects::route_rules::facet_callback,
    harness_routes::{
        control::Control,
        operator::{Operator, Rect},
        scroll::layout,
    },
    gui::view_modes::EditViewMode,
    harness_support::{self, HoverDiagnosticSnapshot},
};
use slint::{ComponentHandle, Model};
use std::time::{Duration, Instant};

/// The pointer surface of the Solid and Diagram views.
const SURFACE_ID: &str = "SolidViewportView::drag_area";

/// Prefer the middle but probe the sides too when a card covers the center.
const PROBE_FRACTIONS: [f32; 5] = [0.5, 0.25, 0.75, 0.125, 0.875];

/// Where the picture's pointer surface is.
///
/// # Errors
///
/// The Solid or Diagram picture is not on screen.
pub(super) fn surface(op: &mut dyn Operator) -> Result<Rect, String> {
    if let Some(area) = op.rect(Control::element(SURFACE_ID)) {
        return Ok(area);
    }
    let view = op.rect(Control::component("SolidViewportView"));
    Err(format!(
        "the viewport's pointer surface is not on screen: viewport at {view:?}, {}",
        layout(&op.ui())
    ))
}

/// Whether the Diagram view shows.
pub(in crate::harness_routes) fn is_diagram(ui: &MainWindow) -> bool {
    ui.global::<SolidPreviewModel>().get_view_mode() == EditViewMode::Diagram.raw()
}

/// Waits until the picture of the solved design is there; whether it is the Diagram.
///
/// # Errors
///
/// The Design place or its picture does not show in time.
pub(super) fn wait_for_picture(op: &mut dyn Operator) -> Result<bool, String> {
    op.design_place()?;
    let ui = op.ui();
    let preview = ui.global::<SolidPreviewModel>();
    let editor = ui.global::<EditorModel>();
    let diagram = is_diagram(&ui);
    let limit = op.timeout();
    if op.wait(limit, &mut || {
        !editor.get_solve_running()
            && if diagram {
                preview.get_has_diagram()
            } else {
                preview.get_has_solid()
            }
    }) {
        Ok(diagram)
    } else {
        Err(format!(
            "the picture did not become ready: view_mode={}, has_solid={}, has_diagram={}, solving={}",
            preview.get_view_mode(),
            preview.get_has_solid(),
            preview.get_has_diagram(),
            editor.get_solve_running()
        ))
    }
}

/// How often the view's hover callback ran.
const fn invocations(snapshot: &HoverDiagnosticSnapshot, diagram: bool) -> u64 {
    if diagram {
        snapshot.diagram_invocations
    } else {
        snapshot.solid_invocations
    }
}

/// Moves the pointer to `at` and returns the label of the facet under it; `None` when no facet
/// is there or the pointer did not reach the picture.
///
/// # Errors
///
/// The pointer cannot be moved.
pub(super) fn hover_at(
    op: &mut dyn Operator,
    at: (f32, f32),
    diagram: bool,
) -> Result<Option<String>, String> {
    let before = invocations(&harness_support::hover_diagnostic_snapshot(), diagram);
    op.pointer_move(None, at)?;
    let now = harness_support::hover_diagnostic_snapshot();
    if invocations(&now, diagram) <= before {
        return Ok(None);
    }
    let seen = if diagram { now.diagram } else { now.solid };
    // A miss in the Diagram still reads the clicked facet's label: only a hit counts.
    Ok(seen
        .map(|seen| seen.probe)
        .filter(|probe| probe.facet_id.is_some())
        .and_then(|probe| probe.resolved_label))
}

/// Whether a pointer move at `at` reaches the picture (nothing lies over that point).
///
/// # Errors
///
/// The pointer cannot be moved.
pub(super) fn reaches_picture(op: &mut dyn Operator, at: (f32, f32)) -> Result<bool, String> {
    let before = harness_support::hover_diagnostic_snapshot().solid_invocations;
    op.pointer_move(None, at)?;
    Ok(harness_support::hover_diagnostic_snapshot().solid_invocations > before)
}

/// Moves the pointer over the picture until the hover callback has run against a pick buffer
/// and a label table, i.e. until the frame that picking reads has landed.
fn wait_for_pick_buffer(op: &mut dyn Operator, area: Rect, diagram: bool) -> Result<(), String> {
    let guides = op.find(Control::component("GuidePanel"));
    let points: Vec<_> = PROBE_FRACTIONS.into_iter()
        .flat_map(|fy| PROBE_FRACTIONS.into_iter().map(move |fx| {
            (area.w.mul_add(fx, area.x), area.h.mul_add(fy, area.y))
        }))
        .filter(|&at| guides.iter().all(|guide| !guide.rect.contains(at)))
        .collect();
    let started = Instant::now();
    let mut jiggle = 0.0_f32;
    for &(x, y) in points.iter().cycle() {
        hover_at(op, (x + jiggle, y), diagram)?;
        let snapshot = harness_support::hover_diagnostic_snapshot();
        let seen = if diagram {
            snapshot.diagram.as_ref()
        } else {
            snapshot.solid.as_ref()
        };
        if seen.is_some_and(|seen| {
            seen.probe.pick_dimensions.is_some()
                && seen.probe.label_count.is_some_and(|count| count > 0)
        }) {
            return Ok(());
        }
        if started.elapsed() > op.timeout() {
            let detail = if diagram {
                snapshot.describe_diagram()
            } else {
                snapshot.describe_solid()
            };
            let owner = op.ui().global::<ViewportModel>().get_view_owner();
            return Err(format!(
                "the pick buffer never became ready: {detail}, view owner {owner}, \
                 surface {area:?}, guide bounds {:?}",
                guides.iter().map(|guide| guide.rect).collect::<Vec<_>>()
            ));
        }
        jiggle = 1.0 - jiggle;
        op.wait(Duration::from_millis(30), &mut || false);
    }
    Err(format!("the guide covers every pick probe in the visible picture {area:?}"))
}

/// Moves the pointer over the picture until the facet under it is `wanted` and returns that
/// point, without clicking; `what` names the facet for the error.
///
/// # Errors
///
/// The picture is not ready, or no point of it reads a wanted facet.
pub fn hover_facet(
    op: &mut dyn Operator,
    what: &str,
    wanted: &dyn Fn(&str) -> bool,
) -> Result<(f32, f32), String> {
    let diagram = wait_for_picture(op)?;
    let area = onscreen_surface(op)?;
    harness_support::clear_hover_diagnostics();
    wait_for_pick_buffer(op, area, diagram)?;
    // A coarse grid first (49 points), the fine one (361 points) only when it misses.
    for divisions in [8_u16, 20] {
        for row in 1..divisions {
            for col in 1..divisions {
                let at = (
                    area.w
                        .mul_add(f32::from(col) / f32::from(divisions), area.x),
                    area.h
                        .mul_add(f32::from(row) / f32::from(divisions), area.y),
                );
                if !hover_at(op, at, diagram)?.is_some_and(|label| wanted(&label)) {
                    continue;
                }
                // The last move answered may be one on the way: a second move at the point
                // itself has to name a wanted facet too.
                if diagram
                    || hover_at(op, (at.0 + 1.0, at.1), diagram)?
                        .is_some_and(|label| wanted(&label))
                {
                    return Ok(at);
                }
            }
        }
    }
    let snapshot = harness_support::hover_diagnostic_snapshot();
    let detail = if diagram {
        snapshot.describe_diagram()
    } else {
        snapshot.describe_solid()
    };
    Err(format!(
        "no {what} was found by hovering the picture: {detail}"
    ))
}

/// The part of the pointer surface inside the live window.
fn onscreen_surface(op: &mut dyn Operator) -> Result<Rect, String> {
    let area = surface(op)?;
    let ui = op.ui();
    let window = ui.window();
    let size = window.size().to_logical(window.scale_factor());
    let x = area.x.max(0.0);
    let y = area.y.max(0.0);
    let w = (area.x + area.w).min(size.width) - x;
    let h = (area.y + area.h).min(size.height) - y;
    if w >= 2.0 && h >= 2.0 {
        Ok(Rect { x, y, w, h })
    } else {
        Err(format!("the picture's pointer surface {area:?} is outside the window {size:?}"))
    }
}

/// Hovers and clicks a facet that is `wanted`, and returns the callback the click ends in.
fn click_facet(
    op: &mut dyn Operator,
    what: &str,
    wanted: &dyn Fn(&str) -> bool,
) -> Result<&'static str, String> {
    let at = hover_facet(op, what, wanted)?;
    let callback = facet_callback(is_diagram(&op.ui()));
    op.click_at(None, at)?;
    Ok(callback)
}

/// Clicks a facet of Crown Main and requires its row to be selected and the handles to show.
///
/// # Errors
///
/// No such facet is found, or the click did not select the tier with its handles.
pub fn pick_crown_facet(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let crown = tiers::row_of(&ui, CROWN_MAIN)?;
    // A new design's frame is drawn by a worker; until then the picture, and with it the pick
    // buffer, is still the stone before.
    let viewport = ui.global::<ViewportModel>();
    let show = ui.global::<ShowState>();
    let manipulate = ui.global::<ManipulateModel>();
    let limit = op.timeout();
    if !op.wait(limit, &mut || {
        viewport.get_shows_editor_design() && (show.get_tools() || is_diagram(&ui))
            && !manipulate.get_pick_mode() && !viewport.get_material_editor_open()
            && frame_current()
    }) {
        return Err(format!(
            "the design's own interactive Solid frame did not come: shows_editor_design={}, \
             tools={}, pick mode={}, material editor={}, frame_current={}",
            viewport.get_shows_editor_design(), show.get_tools(),
            manipulate.get_pick_mode(), viewport.get_material_editor_open(), frame_current()
        ));
    }
    let editor = ui.global::<EditorModel>();
    let before = editor.get_selected_tier_index();
    let callback = click_facet(op, "Crown Main facet", &|label| label.contains(CROWN_MAIN))?;
    let limit = op.timeout();
    if op.wait(limit, &mut || {
        editor.get_selected_tier_index() == crown && manipulate.get_handles_visible()
    }) {
        // A row selected before the click says nothing about the click.
        if before != crown {
            op.credit(callback);
        }
        Ok(())
    } else {
        Err(format!(
            "picking {CROWN_MAIN} did not select row {crown} and show handles: selected={}, handles_visible={} ({})",
            editor.get_selected_tier_index(),
            manipulate.get_handles_visible(),
            harness_support::handles_hidden_reason(&ui)
        ))
    }
}

/// Clicks a facet of a tier other than `current` and requires the selection to move.
///
/// # Errors
///
/// No such facet is found, or the selection did not move.
pub fn pick_other_tier_facet(op: &mut dyn Operator, current: &str) -> Result<(), String> {
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    let before = editor.get_selected_tier_index();
    let callback = click_facet(
        op,
        &format!("facet of a tier other than {current}"),
        &|label| !label.is_empty() && !label.contains(current),
    )?;
    let limit = op.timeout();
    if op.wait(limit, &mut || {
        editor.get_selected_tier_index() >= 0 && editor.get_selected_tier_index() != before
    }) {
        op.credit(callback);
        Ok(())
    } else {
        Err(format!(
            "clicking a facet of a tier other than {current} left the selection at row {} (was {before})",
            editor.get_selected_tier_index()
        ))
    }
}

/// A facet click: Crown Main, or another tier when Crown Main is selected already.
///
/// # Errors
///
/// As [`pick_crown_facet`] and [`pick_other_tier_facet`].
pub fn pick_a_facet(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    let selected = usize::try_from(editor.get_selected_tier_index())
        .ok()
        .and_then(|at| editor.get_tiers().row_data(at));
    if selected.is_some_and(|row| row.name.as_str() == CROWN_MAIN) {
        pick_other_tier_facet(op, CROWN_MAIN)
    } else {
        pick_crown_facet(op)
    }
}
