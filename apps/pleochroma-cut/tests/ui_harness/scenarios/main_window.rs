//! Scenarios: the main window's tabs and docks, the Simple/Advanced interface mode,
//! click-everything per top tab and toast dismissal.
//!
//! This file is also the home of the few driving helpers other scenario files share
//! (`select_top_tab`, `select_top_tab_model`, `select_render_view`, `pointer_click_modified`,
//! `wait_for_editor_picture`): they never panic, so what is missing does not end the whole
//! scenario.

use super::{
    Piece, Scenario,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
};
use crate::support::{
    Ctx, HarnessApp, ProfileExt, SettingsSeed,
    app::{DEFAULT_SIZE, pump, wait_until},
    driving::{self, center, send_modifiers, send_pointer},
    effects::Credit,
};
use pleochroma_cut::{
    ExportModel, ParametersModel, PreferencesModel, RawTextModel, RenderJobsModel,
    SolidPreviewModel, ViewportModel, harness_effects::judges::places::place_problem,
    harness_routes::control::Control,
};
use slint::ComponentHandle;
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

/// Judges the press, when there was one, by what the check after it saw.
fn judged(credit: Option<Credit>, seen: bool) {
    if let Some(credit) = credit {
        credit.judge(seen);
    }
}

/// Clicks the middle of `element` with the pointer while the modifier keys `modifiers` (for
/// instance `Key::Control`, `Key::Shift`) are held: they are pressed first and released last, so
/// the press carries them as a user's Ctrl- or Shift-click does.
pub(super) fn pointer_click_modified(
    app: &HarnessApp,
    element: &uiprobe::ElementHandle,
    modifiers: &[slint::platform::Key],
) {
    let window = app.ui().window();
    let size = app.main_view().size;
    send_modifiers(window, modifiers, true);
    if let Some(at) = center(window, element, size) {
        send_pointer(window, at, None);
        send_pointer(window, at, Some(true));
        send_pointer(window, at, Some(false));
    }
    send_modifiers(window, modifiers, false);
    pump(120);
}

/// Selects top tab `tab` (0 3D, 1 Cutting Instructions, 2 Files) through the model, exactly as
/// the tab pill does: sets the property and fires the changed callback.
pub(super) fn select_top_tab_model(app: &HarnessApp, tab: i32) {
    let ui = app.ui();
    ui.set_active_tab(tab);
    ui.invoke_active_tab_changed();
    pump(100);
}

/// Selects top tab `tab` by clicking its place segment. A segment that is missing or does not
/// open its place is a finding; the model then selects the place, so the later checks still
/// mean something. Returns whether the segment did it.
pub(super) fn select_top_tab(ctx: &mut Ctx<'_>, tab: i32) -> bool {
    let index = usize::try_from(tab).unwrap_or(0).min(TOP_TABS.len() - 1);
    let (label, name) = TOP_TABS[index];
    // The role keeps the segment apart from a table of the same name.
    let segment = Control::named(label).role(AccessibleRole::Tab);
    let pressed = driving::pointer_press(ctx.app, segment);
    let problem = place_problem(
        name,
        pressed.as_ref().map(|_| ()).map_err(String::as_str),
        ctx.app.ui().get_active_tab(),
        tab,
    );
    if let Ok(credit) = pressed {
        credit.judge(problem.is_none());
    }
    let Some(problem) = problem else {
        return true;
    };
    ctx.expect(false, "top-tab-click", problem);
    select_top_tab_model(ctx.app, tab);
    false
}

/// Shows the Design place through the model, as the place segment does, and settles. `view` 0
/// leaves the picture's owner alone; `view` 1 hands the picture back to the editor's design
/// (`MainWindow.edit_view_entered`, as "Back to My Design" does) and shows the side panel's Tiers
/// tab, the editor's own dock.
pub(super) fn select_render_view(app: &HarnessApp, view: i32) {
    let ui = app.ui();
    if ui.get_active_tab() != 0 {
        ui.set_active_tab(0);
        ui.invoke_active_tab_changed();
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
            name: "the_program_opens_in_solid_whatever_view_is_stored",
            seed: existing_install,
            run: the_program_opens_in_solid_whatever_view_is_stored,
        }
        .into(),
    );
    all.push(
        Scenario {
            name: "the_switch_can_be_pressed_beside_both_chips",
            seed: existing_install,
            run: the_switch_can_be_pressed_beside_both_chips,
        }
        .into(),
    );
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

/// The place and size of the topmost visible element labelled `label`, as
/// `(left, top, right)`.
fn header_place(app: &HarnessApp, label: &str) -> Option<(f32, f32, f32)> {
    app.main_view()
        .by_label(label)
        .into_iter()
        .filter(|element| element.size().width > 0.0)
        .map(|element| {
            let at = element.absolute_position();
            (at.x, at.y, at.x + element.size().width)
        })
        .min_by(|first, second| first.1.total_cmp(&second.1))
}

/// The header's controls at one window width, with the chips that are switched on. Returns
/// whether the header has one row, when its controls were found.
fn check_header_places(ctx: &mut Ctx<'_>, width: u16, jobs: bool, export: bool) -> Option<bool> {
    const CHIP_TEXT: &str = "Rendering 2 of 5 \u{b7} 42%";
    ctx.app.set_size(u32::from(width), 900);
    pump(120);
    let state = format!("width {width}, jobs {jobs}, export {export}");
    let switch = header_place(ctx.app, "Advanced Interface");
    let search = header_place(ctx.app, "Search the Library");
    let shape = header_place(ctx.app, "Shape Filter");
    let import = header_place(ctx.app, "Import");
    let (Some(switch), Some(search), Some(shape), Some(import)) = (switch, search, shape, import)
    else {
        ctx.expect(
            false,
            "header-controls",
            format!("{state}: a control of the header was not found"),
        );
        return None;
    };
    let one_row = (shape.1 - switch.1).abs() < 20.0;
    ctx.expect(
        !one_row || switch.2 <= search.0 + 0.5,
        "header-overlap",
        format!("{state}: the switch ends at {}, the search box starts at {}", switch.2, search.0),
    );
    let mut ends = vec![("Import", Some(import))];
    if jobs {
        ends.push((CHIP_TEXT, header_place(ctx.app, CHIP_TEXT)));
    }
    if export {
        ends.push((
            "Cancel the Export",
            header_place(ctx.app, "Cancel the Export"),
        ));
    }
    for (label, place) in ends {
        ctx.expect(
            place.is_some_and(|place| place.2 <= f32::from(width)),
            "header-inside",
            format!("{state}: {label} does not end inside the window ({place:?})"),
        );
    }
    Some(one_row)
}

/// With the Jobs chip and the export chip in the header, the controls never lie over the
/// Simple | Advanced switch, and a press on it still switches.
fn the_switch_can_be_pressed_beside_both_chips(ctx: &mut Ctx<'_>) {
    const WIDTHS: [u16; 8] = [720, 1159, 1160, 1200, 1280, 1366, 1440, 1600];
    let ui = ctx.app.ui().clone_strong();
    let queue = ui.global::<RenderJobsModel>();
    queue.set_chip_text("Rendering 2 of 5 \u{b7} 42%".into());
    for (jobs, export) in [(false, false), (true, false), (false, true), (true, true)] {
        queue.set_chip_visible(jobs);
        ui.global::<ExportModel>().set_is_exporting(export);
        for width in WIDTHS {
            let one_row = check_header_places(ctx, width, jobs, export);
            let wanted = match (jobs, export, width) {
                (false, false, 1159) | (true, true, 1160) => Some(false),
                (true, true, 1600) => Some(true),
                _ => None,
            };
            if let Some(wanted) = wanted {
                ctx.expect(
                    one_row == Some(wanted),
                    "header-rows",
                    format!("width {width}, jobs {jobs}: one row is {one_row:?}"),
                );
            }
        }
    }
    ctx.app.set_size(1280, 900);
    pump(120);
    let credit = driving::press(ctx.app, Control::named("Simple Interface")).ok();
    let simple = credit.is_some();
    let pressed = driving::pointer_press(ctx.app, Control::named("Advanced Interface"));
    let mode = ui.global::<PreferencesModel>().get_simple_mode();
    let press = pressed.as_ref().map_or_else(String::as_str, |_| "done");
    let switched = ctx.expect(
        simple && pressed.is_ok() && !mode,
        "header-switch-press",
        format!("Simple {simple}, press {press}, simple_mode afterwards {mode}"),
    );
    judged(pressed.ok(), switched);
    judged(credit, switched);
    queue.set_chip_visible(false);
    ui.global::<ExportModel>().set_is_exporting(false);
    ctx.app.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
    pump(120);
}

/// The program opens in Solid, whatever view the settings file holds.
fn the_program_opens_in_solid_whatever_view_is_stored(ctx: &mut Ctx<'_>) {
    let stored = SettingsSeed::Raw(
        "[settings]\nsolid_view_mode = 1\n\n[settings.update_check]\nenabled = false\n".to_owned(),
    );
    if !ctx.relaunch_seeded("a stored view", |profile| {
        profile.seed_settings(&stored);
        Ok(())
    }) {
        return;
    }
    let mode = ctx.app.ui().global::<SolidPreviewModel>().get_view_mode();
    ctx.expect(
        mode == 0,
        "stored-view-shown",
        format!("the view after the start is {mode}, expected 0 (Solid)"),
    );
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
        select_top_tab(ctx, tab);
        let active = ctx.app.ui().get_active_tab();
        ctx.expect(
            active == tab,
            "top-tab-selected",
            format!("{name}: active_tab is {active}, expected {tab}"),
        );
        ctx.check_health(&format!("top tab {name}"));
        ctx.sweep_main_at_sizes(&format!("top tab: {name}"));
    }
    select_top_tab(ctx, 0);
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
    select_top_tab(ctx, 0);
    select_render_view(ctx.app, 0);
    ctx.app.ui().global::<ParametersModel>().set_open(false);
    pump(100);
    for (label, _, tab) in BUTTONS {
        let credit = driving::press(ctx.app, Control::named(label)).ok();
        let found = credit.is_some();
        let (open, shown) = panel_state(ctx);
        let opened = ctx.expect(
            found && open && shown == tab,
            "side-panel-rail",
            format!("{label}: found={found}, open={open}, panel_tab={shown}, expected open and tab {tab}"),
        );
        judged(credit, opened);
        for (_, tab_label, selected) in BUTTONS {
            let segment = Control::named(tab_label).role(AccessibleRole::RadioButton);
            let pressed = driving::press(ctx.app, segment);
            let (open, shown) = panel_state(ctx);
            let missing = pressed.as_ref().err().cloned();
            let reached = ctx.expect(
                missing.is_none() && open && shown == selected,
                "side-panel-tab",
                missing.unwrap_or_else(|| {
                    format!("{tab_label}: the visible panel tab could not be selected")
                }),
            );
            judged(pressed.ok(), reached);
        }
        ctx.check_health(&format!("Side panel {label}"));
        ctx.sweep_main_at_sizes(&format!("Side panel: {label}"));
        let fold = Control::named("Fold the panel away to its rail: the picture takes the room");
        let credit = driving::press(ctx.app, fold).ok();
        let closed = credit.is_some();
        let (open, _) = panel_state(ctx);
        let folded = ctx.expect(
            closed && !open,
            "side-panel-fold",
            "the panel's fold button did not restore the rail",
        );
        judged(credit, folded);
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
    select_top_tab(ctx, 0);
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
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
        let followed = wait_until(Duration::from_secs(3), || {
            ui.global::<SolidPreviewModel>().get_view_mode() == key - 1
        });
        let mode = ui.global::<SolidPreviewModel>().get_view_mode();
        if !ctx.expect(
            followed,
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
        "the toolbar has a Both button; the layers are switched one by one",
    );
    for (label, expected_modes) in TOGGLES {
        for (before, expected) in expected_modes.into_iter().enumerate() {
            solid.set_view_mode(i32::try_from(before).expect("small mode"));
            pump(40);
            let credit = driving::press(ctx.app, Control::named(label)).ok();
            let found = credit.is_some();
            let after = solid.get_view_mode();
            let toggled = ctx.expect(
                found && after == expected,
                "solid-view-layer-toggle",
                format!(
                    "{label} from mode {before}: found={found}, mode={after}, expected {expected}"
                ),
            );
            judged(credit, toggled);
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
        let credit = driving::press(ctx.app, Control::named("Diagram")).ok();
        let found = credit.is_some();
        let cleared = ctx.expect(
            found
                && solid.get_view_mode() == 3
                && !solid.get_solid_selected()
                && !solid.get_path_selected()
                && !solid.get_ray_selected(),
            "solid-view-exclusive-diagram",
            format!("Diagram from mode {before} did not clear the stone layers"),
        );
        judged(credit, cleared);
    }
    solid.set_view_mode(0);
    pump(80);
}

/// Switches Simple <-> Advanced by the header pill. Proves the advanced-only command bar
/// buttons (Deep Solve, the Baseline menu, Tilt Batch) disappear in Simple and return in
/// Advanced. Set as Baseline is an item inside the Baseline menu, so the menu button stands for it.
fn ui_mode_simple_and_advanced(ctx: &mut Ctx<'_>) {
    const ADVANCED_ONLY: [&str; 3] = ["Deep Solve", "Baseline", "Tilt Batch..."];
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    check_mode(ctx, false, &ADVANCED_ONLY);
    for (label, simple) in [("Simple Interface", true), ("Advanced Interface", false)] {
        let credit = driving::press(ctx.app, Control::named(label)).ok();
        let clicked = credit.is_some();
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
        let switched = ctx.app.ui().global::<PreferencesModel>().get_simple_mode() == simple;
        judged(credit, switched);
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
    ctx.smoke_main(&format!("top tab {name}"), &mut |app: &mut HarnessApp| {
        select_top_tab_model(app, tab);
        place_problem(name, Ok(()), app.ui().get_active_tab(), tab).map_or(Ok(()), Err)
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
