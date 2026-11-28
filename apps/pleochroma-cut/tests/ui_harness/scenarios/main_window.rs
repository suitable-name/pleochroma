//! Scenarios: the main window's tabs and docks, the Simple/Advanced interface mode,
//! click-everything per top tab and toast dismissal.
//!
//! This file is also the home of the few driving helpers the other scenario files of this lane
//! share (`click`, `pointer_click`, `select_top_tab`, `select_render_view`): they never panic,
//! so one missing label ends a step with a finding instead of ending the whole scenario.

use super::{
    Piece, Scenario,
    editor::{Card, create_template, show_edit_tab},
    existing_install,
};
use crate::support::{
    Ctx, HarnessApp, WindowView,
    app::{pump, wait_until},
    query::is_clickable_role,
};
use pleochroma_cut::{
    ParametersModel, PreferencesModel, RawTextModel, SolidPreviewModel, ViewportModel,
};
use slint::{
    ComponentHandle, LogicalPosition,
    platform::{PointerEventButton, WindowEvent},
};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The three places: the place segment's accessible label, and a name for findings. The first
/// place of the segment is "Design" (the stone, its side panel and its picture).
pub(super) const TOP_TABS: [(&str, &str); 3] = [
    // The segments' accessible labels (`tab_pill_row.slint`, `PlaceSeg`); the "(1)".."(3)"
    // shortcut hints are only drawn text, not part of the label.
    ("Design", "Design"),
    ("Cutting Instructions", "Cutting Instructions"),
    ("Files & Downloads", "Files and Downloads"),
];

/// How a tab was reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    /// A pointer click on the tab pill selected it.
    Pointer,
    /// The pill carries no queryable label here; the model was driven instead.
    ModelOnly,
    /// The pill was clicked but the selected tab did not follow (the model was driven instead).
    Broken,
}

/// Activates the first clickable element (button, tab, radio button, list item ...) labelled
/// `label` in `view`. Plain `Text` elements with the same label are skipped. Returns whether one
/// was found.
pub(super) fn click_in(view: &WindowView, label: &str) -> bool {
    let target = view
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role().is_some_and(is_clickable_role));
    target.is_some_and(|element| {
        element.invoke_accessible_default_action();
        true
    })
}

/// Activates the first radio button labelled `label` (a segment of the side panel's tab bar).
/// For a label another control shares: a button and a segment can carry the same name, and only
/// the radio button selects a tab. Returns whether a radio button was found.
fn click_radio(app: &HarnessApp, label: &str) -> bool {
    let target = app
        .main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::RadioButton));
    target.is_some_and(|element| {
        element.invoke_accessible_default_action();
        pump(80);
        true
    })
}

/// [`click_in`] over the main window, then lets the app react. Returns whether a control was
/// found and activated.
pub(super) fn click(app: &HarnessApp, label: &str) -> bool {
    let found = click_in(&app.main_view(), label);
    if found {
        pump(80);
    }
    found
}

/// Clicks with the pointer in the middle of the first visible element labelled `label` (a
/// real press and release through the window, so the touch area under it is exercised, not an
/// accessibility action). Returns whether such an element was found.
pub(super) fn pointer_click(app: &HarnessApp, label: &str) -> bool {
    let view = app.main_view();
    let target = view.by_label(label).into_iter().find(|e| {
        let size = e.size();
        size.width > 0.0 && size.height > 0.0
    });
    let Some(element) = target else {
        return false;
    };
    let origin = element.absolute_position();
    let size = element.size();
    let at = LogicalPosition::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0);
    let window = app.ui().window();
    window.dispatch_event(WindowEvent::PointerMoved { position: at });
    window.dispatch_event(WindowEvent::PointerPressed {
        position: at,
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position: at,
        button: PointerEventButton::Left,
    });
    pump(80);
    true
}

/// Selects top tab `tab` (0 3D, 1 Cutting Instructions, 2 Files) through the model, exactly as
/// the tab pill does: sets the property and fires the changed callback.
pub(super) fn select_top_tab_model(app: &HarnessApp, tab: i32) {
    let ui = app.ui();
    ui.set_active_tab(tab);
    ui.invoke_active_tab_changed(tab);
    pump(100);
}

/// Selects top tab `tab` by clicking its pill; falls back to the model when the pill cannot be
/// found or the click did not take.
pub(super) fn select_top_tab(app: &HarnessApp, tab: i32) -> Reach {
    let index = usize::try_from(tab).unwrap_or(0).min(TOP_TABS.len() - 1);
    let clicked = pointer_click(app, TOP_TABS[index].0);
    if clicked && app.ui().get_active_tab() == tab {
        return Reach::Pointer;
    }
    select_top_tab_model(app, tab);
    if clicked {
        Reach::Broken
    } else {
        Reach::ModelOnly
    }
}

/// Shows the Design place through the model, as the place segment does, and settles. `view` 0
/// leaves the picture's owner alone; `view` 1 hands the picture back to the editor's design
/// (`MainWindow.edit_view_entered`, as "Back to My Design" does) and shows the side panel's Tiers
/// tab, the editor's own dock.
pub(super) fn select_render_view(app: &HarnessApp, view: i32) {
    let ui = app.ui();
    if ui.get_active_tab() != 0 {
        ui.set_active_tab(0);
        ui.invoke_active_tab_changed(0);
    }
    if view == 1 {
        ui.invoke_edit_view_entered();
        ui.global::<ParametersModel>().invoke_show_panel(0);
    }
    pump(150);
}

/// The pieces of this file; the click-everything pass is one piece per top tab.
pub fn pieces() -> Vec<Piece> {
    let mut all: Vec<Piece> = vec![
        Scenario {
            name: "tabs_and_views",
            seed: existing_install,
            run: tabs_and_views,
        }
        .into(),
        Scenario {
            name: "ui_mode_simple_and_advanced",
            seed: existing_install,
            run: ui_mode_simple_and_advanced,
        }
        .into(),
    ];
    for (index, (_, name)) in TOP_TABS.iter().enumerate() {
        all.push(Piece::new(
            format!("click_everything_per_tab:{name}"),
            existing_install,
            move |ctx| click_everything_on_tab(ctx, index),
        ));
    }
    all.push(
        Scenario {
            name: "toasts_dismiss",
            seed: existing_install,
            run: toasts_dismiss,
        }
        .into(),
    );
    all
}

/// Walks every place, every tab of the Design place's side panel and the picture's view modes 1-5.
/// Proves each selection is followed by the matching model property and that every screen
/// reached sweeps clean.
fn tabs_and_views(ctx: &mut Ctx<'_>) {
    top_tabs(ctx);
    side_panel_tabs(ctx);
    solid_view_modes(ctx);
}

/// Each top tab by pill click; the selected-tab property must follow.
fn top_tabs(ctx: &mut Ctx<'_>) {
    for (index, (_, name)) in TOP_TABS.iter().enumerate() {
        let tab = i32::try_from(index).unwrap_or(0);
        match select_top_tab(ctx.app, tab) {
            Reach::Pointer => {}
            Reach::ModelOnly => ctx.report.note(format!(
                "top tab {name}: the pill has no queryable label here, the model was driven"
            )),
            Reach::Broken => {
                ctx.expect(
                    false,
                    "top-tab-click",
                    format!("clicking the {name} pill did not select tab {tab}"),
                );
            }
        }
        let active = ctx.app.ui().get_active_tab();
        ctx.expect(
            active == tab,
            "top-tab-selected",
            format!("{name}: active_tab is {active}, expected {tab}"),
        );
        ctx.check_health(&format!("top tab {name}"));
        ctx.sweep_main_at_sizes(&format!("top tab: {name}"));
    }
    select_top_tab(ctx.app, 0);
}

/// The side panel's `(open, panel_tab)` (0 Tiers, 1 Stone, 2 Lighting, 3 Render), read in a short
/// scope so no borrow of the context outlives the read.
fn panel_state(ctx: &Ctx<'_>) -> (bool, i32) {
    let panel = ctx.app.ui().global::<ParametersModel>();
    (panel.get_open(), panel.get_panel_tab())
}

/// The folded panel's rail opens the panel on each of its four tabs; the tab bar then reaches
/// every tab; the fold button folds the panel back to its rail.
fn side_panel_tabs(ctx: &mut Ctx<'_>) {
    const BUTTONS: [(&str, &str, i32); 4] = [
        ("Show the tiers", "Tiers", 0),
        ("Show the stone properties", "Stone", 1),
        ("Show the lighting and environment", "Lighting", 2),
        ("Show the render and output settings", "Render", 3),
    ];
    select_top_tab(ctx.app, 0);
    select_render_view(ctx.app, 0);
    ctx.app.ui().global::<ParametersModel>().set_open(false);
    pump(100);
    for (label, _, tab) in BUTTONS {
        let found = click(ctx.app, label);
        let (open, shown) = panel_state(ctx);
        ctx.expect(
            found && open && shown == tab,
            "side-panel-rail",
            format!("{label}: found={found}, open={open}, panel_tab={shown}, expected open and tab {tab}"),
        );
        for (_, tab_label, selected) in BUTTONS {
            let found = click_radio(ctx.app, tab_label);
            let (open, shown) = panel_state(ctx);
            ctx.expect(
                found && open && shown == selected,
                "side-panel-tab",
                format!("{tab_label}: the visible panel tab could not be selected"),
            );
        }
        ctx.check_health(&format!("Side panel {label}"));
        ctx.sweep_main_at_sizes(&format!("Side panel: {label}"));
        let closed = click(
            ctx.app,
            "Fold the panel away to its rail: the picture takes the room",
        );
        let (open, _) = panel_state(ctx);
        ctx.expect(
            closed && !open,
            "side-panel-fold",
            "the panel's fold button did not restore the rail",
        );
    }
}

/// Waits until the picture belongs to the editor's design (`ViewportModel.view_owner == 1`):
/// the Diagram view is offered only then. Returns whether it did.
pub(super) fn wait_for_editor_picture(app: &HarnessApp) -> bool {
    let ui = app.ui().clone_strong();
    wait_until(Duration::from_secs(10), || {
        ui.global::<ViewportModel>().get_view_owner() == 1
    })
}

/// The picture's view modes 1-5 by the digit keys (the global shortcut); the view mode property
/// must follow. Needs keyboard focus on the shortcut scope.
fn solid_view_modes(ctx: &mut Ctx<'_>) {
    select_top_tab(ctx.app, 0);
    show_edit_tab(ctx.app);
    let created = create_template(ctx.app, Card::First);
    if !ctx.expect(
        created,
        "template-design",
        "no design could be created from a template for the view modes",
    ) {
        return;
    }
    if !ctx.expect(
        wait_for_editor_picture(ctx.app),
        "editor-picture",
        "the picture did not become the editor's design within 10 s (key 4, the Diagram, needs it)",
    ) {
        return;
    }
    for key in 1..=5_i32 {
        ctx.press(&key.to_string());
        // The mode is written by a handler that Slint runs on the next event-loop pass, so the
        // value is read only after the loop has had its turns (not straight after the key).
        let ui = ctx.app.ui().clone_strong();
        let _ = wait_until(Duration::from_secs(3), || {
            ui.global::<SolidPreviewModel>().get_view_mode() == key - 1
        });
        let mode = ui.global::<SolidPreviewModel>().get_view_mode();
        if !ctx.expect(
            mode == key - 1,
            "solid-view-mode-key",
            format!(
                "key {key}: view_mode is {mode}, expected {} (keyboard focus not on the shortcut scope?)",
                key - 1
            ),
        ) {
            ctx.app
                .ui()
                .global::<SolidPreviewModel>()
                .set_view_mode(key - 1);
            pump(100);
        }
        ctx.check_health(&format!("Solid view mode {key}"));
        ctx.sweep_main_at_sizes(&format!("Design place, view mode {key}"));
    }
    solid_view_mode_toggles(ctx);
}

/// The toolbar's layer toggles: each row of `TOGGLES` gives the mode after the click, indexed
/// by the mode before it.
fn solid_view_mode_toggles(ctx: &mut Ctx<'_>) {
    const TOGGLES: [(&str, [i32; 6]); 3] = [
        ("Solid", [0, 2, 1, 0, 5, 4]),
        ("Path-Traced", [2, 1, 0, 1, 1, 2]),
        ("Ray-Traced", [5, 4, 5, 4, 4, 0]),
    ];
    let ui = ctx.app.ui().clone_strong();
    let solid = ui.global::<SolidPreviewModel>();
    ctx.expect(
        ctx.app.main_view().by_label("Both").is_empty(),
        "solid-view-no-both-button",
        "the obsolete Both button is still present",
    );
    for (label, expected_modes) in TOGGLES {
        for (before, expected) in expected_modes.into_iter().enumerate() {
            solid.set_view_mode(i32::try_from(before).expect("small mode"));
            pump(40);
            let found = click(ctx.app, label);
            let after = solid.get_view_mode();
            ctx.expect(
                found && after == expected,
                "solid-view-layer-toggle",
                format!(
                    "{label} from mode {before}: found={found}, mode={after}, expected {expected}"
                ),
            );
            ctx.expect(
                solid.get_solid_selected() == matches!(expected, 0 | 2 | 5)
                    && solid.get_path_selected() == matches!(expected, 1 | 2)
                    && solid.get_ray_selected() == matches!(expected, 4 | 5),
                "solid-view-selected-layers",
                format!("mode {after}: selected layers disagree with the visible mode"),
            );
        }
    }
    for before in 0..=5 {
        solid.set_view_mode(before);
        pump(40);
        let found = click(ctx.app, "Diagram");
        ctx.expect(
            found
                && solid.get_view_mode() == 3
                && !solid.get_solid_selected()
                && !solid.get_path_selected()
                && !solid.get_ray_selected(),
            "solid-view-exclusive-diagram",
            format!("Diagram from mode {before} did not clear the stone layers"),
        );
    }
    solid.set_view_mode(0);
    pump(80);
}

/// Switches Simple <-> Advanced by the header pill. Proves the advanced-only command bar
/// buttons (Deep Solve, the Baseline menu, Tilt Curves) disappear in Simple and return in
/// Advanced. Set Baseline is an item inside the Baseline menu, so the menu button stands for it.
fn ui_mode_simple_and_advanced(ctx: &mut Ctx<'_>) {
    const ADVANCED_ONLY: [&str; 3] = ["Deep Solve", "Baseline", "Tilt Curves"];
    show_edit_tab(ctx.app);
    let created = create_template(ctx.app, Card::First);
    if !ctx.expect(
        created,
        "template-design",
        "no design could be created from a template for the interface-mode scenario",
    ) {
        return;
    }
    check_mode(ctx, false, &ADVANCED_ONLY);
    for (label, simple) in [("Simple Interface", true), ("Advanced Interface", false)] {
        let clicked = click(ctx.app, label);
        ctx.expect(
            clicked,
            "mode-pill",
            format!("the {label} pill was not found in the header"),
        );
        if !clicked {
            let ui = ctx.app.ui();
            let prefs = ui.global::<PreferencesModel>();
            prefs.set_simple_mode(simple);
            prefs.invoke_simple_mode_changed(simple);
            pump(150);
        }
        check_mode(ctx, simple, &ADVANCED_ONLY);
    }
}

/// Expects the interface to be in `simple` mode: the property says so and the advanced-only
/// controls in `advanced_only` are present exactly when it is not; sweeps the state.
fn check_mode(ctx: &mut Ctx<'_>, simple: bool, advanced_only: &[&str]) {
    let name = if simple { "Simple" } else { "Advanced" };
    let actual = ctx.app.ui().global::<PreferencesModel>().get_simple_mode();
    ctx.expect(
        actual == simple,
        "ui-mode-property",
        format!("{name}: simple_mode is {actual}"),
    );
    let view = ctx.app.main_view();
    for label in advanced_only {
        let present = view.has(label);
        ctx.expect(
            present != simple,
            "ui-mode-controls",
            format!(
                "{name} mode: control {label:?} present={present}, expected {}",
                !simple
            ),
        );
    }
    ctx.check_health(&format!("{name} mode"));
    ctx.sweep_main_at_sizes(&format!("Design place, {name} mode"));
}

/// The click-everything pass over top tab `index` (the Design place for tab 0).
fn click_everything_on_tab(ctx: &mut Ctx<'_>, index: usize) {
    let name = TOP_TABS[index].1;
    let tab = i32::try_from(index).unwrap_or(0);
    let _stats = ctx.smoke_main(&format!("top tab {name}"), &mut |app: &mut HarnessApp| {
        select_top_tab_model(app, tab);
    });
    ctx.check_health(&format!("click-everything on {name}"));
}

/// Raises a harmless info toast (Edit as Text with no design) and proves it stays for the
/// 3.5 s display time and is gone right after (mock time).
fn toasts_dismiss(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<RawTextModel>().invoke_open();
    pump(100);
    let shown = ui.get_toast_visible();
    ctx.expect(shown, "toast-shown", "the toast did not appear");
    let message = ui.get_toast_message().to_string();
    ctx.expect(
        message.contains("design"),
        "toast-text",
        format!("unexpected toast text {message:?}"),
    );
    ctx.check_health("toast raised");
    ctx.sweep_main_at_sizes("toast visible");
    pump(2800);
    ctx.expect(
        ui.get_toast_visible(),
        "toast-stays",
        "the toast vanished before its 3.5 s display time",
    );
    pump(1000);
    ctx.expect(
        !ui.get_toast_visible(),
        "toast-dismissed",
        "the toast is still showing 3.5 s after it appeared",
    );
    ctx.check_health("toast dismissed");
}
