//! Files and export: Save, the cutting sheet, the diagram, `.asc` and `.gcs`, each through the
//! File menu, with the native file dialog answered after the press that opens it.

use super::{
    control::Control,
    operator::{Operator, Pause, Rect},
    scroll,
    solving::show_editor,
    table::{Route, Step, event},
};
use crate::{
    EditorModel, GuideModel, MainWindow, ParametersModel, ViewportModel,
    harness_effects::route_rules::{Access, press_taken},
    harness_kit::said,
    harness_support,
};
use pleochroma_editor::guide::viewing_events::{
    ASC_EXPORTED, DESIGN_SAVED, DIAGRAM_EXPORTED, GCS_EXPORTED, SHEET_EXPORTED,
};
use slint::{
    ComponentHandle,
    private_unstable_api::re_exports::{AccessibleStringProperty, ItemRc, WindowInner},
};
use std::{ops::ControlFlow, path::Path, time::Duration};
use uiprobe::AccessibleRole;

/// How long the first press of a menu item is given to open the file dialog.
const FIRST_PRESS: Duration = Duration::from_secs(6);
const FILE_BUTTON: Control<'static> = Control::named("File")
    .role(AccessibleRole::Button)
    .inside_component("EditorCommandBar");
const FILE_MENU: Control<'static> = Control::named("File Menu")
    .role(AccessibleRole::List)
    .id("FileMenu::list");

/// The file the Save step of a lesson writes, which File > Open reads back.
pub const SAVED_DESIGN: &str = "tutorial-design.psdd";
/// The file the Export step of the import lesson writes, which Import reads.
pub const EXPORTED_ASC: &str = "edited.asc";

/// The routes of this group.
pub const ROUTES: &[Route] = &[
    event(DESIGN_SAVED, save),
    event(SHEET_EXPORTED, sheet),
    event(DIAGRAM_EXPORTED, diagram),
    event(ASC_EXPORTED, asc),
    event(GCS_EXPORTED, gcs),
];

fn save(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    file_menu(op, "Save", SAVED_DESIGN, "EditorModel.save_native")
}

fn sheet(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    file_menu(
        op,
        "Export Cutting Sheet (HTML)...",
        "cutting-sheet.html",
        "EditorModel.export_cutting_sheet",
    )
}

fn diagram(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    file_menu(
        op,
        "Export Diagram (PNG)...",
        "diagram.png",
        "EditorModel.export_diagram",
    )
}

fn asc(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    op.design_place()?;
    file_menu(op, "Export Edited .asc", EXPORTED_ASC, "EditorModel.export_asc")
}

fn gcs(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    file_menu(
        op,
        "Export as Gem Cut Studio (.gcs)...",
        "edited.gcs",
        "EditorModel.export_gcs",
    )
}

/// Presses the File menu item `item` and lets the file dialog answer with `file`, then waits
/// for the file, which credits `callback`.
fn file_menu(
    op: &mut dyn Operator,
    item: &str,
    file: &str,
    callback: &'static str,
) -> Result<(), String> {
    let path = op.output_file(file)?;
    if path.exists() {
        return Err(format!(
            "{item}: output already exists before the click: {}",
            op.redact(&path.display().to_string(), "the written path")
        ));
    }
    if item == "Save" {
        op.design_place()?;
        if !op.ui().global::<EditorModel>().get_has_design() {
            return Err("File > Save requires an open design".into());
        }
    }
    // Resolve the real command before queuing a picker answer. A disabled menu item has
    // no picker to answer.
    let ui = op.ui();
    ready_file_item(op, &ui, file_entry(item))?;
    op.answer_picker(&path);
    press_file_item(op, item, &path, Access::Writes)?;
    written(op, item, &path, callback)
}

/// Opens the File menu and presses `item` until the file dialog took its answer for `path`,
/// which the item reads or writes (`access`).
pub(super) fn press_file_item(
    op: &mut dyn Operator,
    item: &str,
    path: &Path,
    access: Access,
) -> Result<(), String> {
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    let entry = file_entry(item);
    // Retry an unhandled press only while the original picker answer is still pending.
    for attempt in 1..=2 {
        ready_file_item(op, &ui, entry)?;
        op.press(entry)?;
        let slice = if attempt == 1 {
            FIRST_PRESS
        } else {
            op.timeout()
        };
        let started = op.wait(slice, &mut || {
            press_taken(
                access,
                harness_support::pending_picker_answers() == 0,
                path.exists(),
                editor.get_write_confirm_open(),
            )
        });
        if started {
            return Ok(());
        }
    }
    let failures = said::picker_failures()
        .iter()
        .map(|failure| op.show(failure))
        .collect::<Vec<_>>()
        .join("; ");
    Err(format!(
        "{item}: the menu item did not open the native picker (queued answers={}, picker failures={failures}, toast={}, file {})",
        harness_support::pending_picker_answers(),
        said::toast(&ui).map_or_else(String::new, |toast| op.show(&toast)),
        op.redact(&path.display().to_string(), "the written path")
    ))
}

const fn file_entry(item: &str) -> Control<'_> {
    Control::named(item).role(AccessibleRole::Button).inside_labelled("File Menu")
}

fn ready_file_item(
    op: &mut dyn Operator, ui: &MainWindow, entry: Control<'_>,
) -> Result<(), String> {
    if !native_file_menu(ui) || !op.shows(FILE_MENU) {
        open_file_popup(op, FILE_BUTTON, FILE_MENU)?;
    }
    let label = entry.label();
    let view = uiprobe::view::WindowView::of("MainWindow", ui);
    let disabled = FILE_MENU.find_all(&view).into_iter().flat_map(|list| {
        list.query_descendants().match_accessible_label(label).find_all()
    }).find(|item| {
        item.accessible_role() == Some(AccessibleRole::Button)
            && item.accessible_enabled() == Some(false)
    });
    if let Some(item) = disabled {
        let detail = item.accessible_description().unwrap_or_default();
        let reason = op.redact(detail.as_str(), "File Menu refusal");
        return Err(format!("File > {label} is disabled: {reason}"));
    }
    // The popup is outside the dock. If clipped, turn the wheel in that popup's own list.
    if !op.rect(FILE_MENU).zip(op.rect(entry)).is_some_and(|(bounds, item)| bounds.covers(&item)) {
        scroll::reveal(op, entry, scroll::Area::Element("FileMenu::list"))?;
    }
    Ok(())
}

/// The File button sits at the command bar's trailing edge. The editor dock also scrolls
/// horizontally when the column is narrower than its contents.
fn open_file_popup(op: &mut dyn Operator, file: Control<'_>, menu: Control<'_>) -> Result<(), String> {
    const WHEEL_TURNS: usize = 2;
    let ui = op.ui();
    let panel = ui.global::<ParametersModel>();
    if !panel.get_open() {
        op.press(Control::named("Show the tiers").inside_component("PanelRail"))?;
    }
    let viewport = ui.global::<ViewportModel>();
    if !panel.get_tiers_shown() || matches!(viewport.get_view_owner(), 2 | 3) {
        show_editor(op)?;
    }

    let area = Control::element("EditorView::dock_scroll");
    for _ in 0..WHEEL_TURNS {
        let dock = op.rect(area).ok_or("the editor dock did not mount for File")?;
        if op.rect(file).is_some_and(|button| exposed_file_point(dock, button).is_some()) {
            break;
        }
        scroll::turn_dock_to_trailing_top(op, dock)?;
    }
    let dock = op.rect(area).ok_or("the editor dock did not mount for File")?;
    let button = op.rect(file).ok_or("the File button did not mount under the editor command bar")?;
    let hit = exposed_file_point(dock, button)
        .ok_or_else(|| format!("File's center is clipped by the dock: button {button:?}, dock {dock:?}"))?;
    clear_file_hit(op, &ui, button, hit)?;
    op.press(file)?;
    op.pause(Pause::Menu)?;
    let mounted = op.wait(FIRST_PRESS, &mut || native_file_menu(&ui));
    let view = uiprobe::view::WindowView::of("MainWindow", &ui);
    let expanded = file.find_all(&view).iter().any(|entry| entry.accessible_expanded() == Some(true));
    if mounted && expanded && op.shows(menu) {
        return Ok(());
    }
    let state = file_popup_state(&ui);
    let guide = op.rect(Control::component("GuidePanel"));
    Err(format!(
        "the File press did not expose File Menu: button {button:?}, dock {dock:?}, press {hit:?}, guide {guide:?}, expanded {expanded}, {state}"
    ))
}

/// Move the floating lesson card through its real drag handle if it covers File.
fn clear_file_hit(
    op: &mut dyn Operator,
    ui: &MainWindow,
    button: Rect,
    hit: (f32, f32),
) -> Result<(), String> {
    let guide = ui.global::<GuideModel>();
    if !guide.get_open() {
        return Ok(());
    }
    let panel = Control::named("Guide Panel")
        .role(AccessibleRole::Groupbox)
        .inside_component("GuideOverlayLayer");
    let Some(bounds) = op.rect(panel).filter(|bounds| bounds.contains(hit)) else {
        return Ok(());
    };
    let header = Control::element("GuidePanel::header-drag").inside_component("GuideOverlayLayer");
    let grip = op.rect(header).ok_or_else(|| {
        format!("the guide covers File at {hit:?} but its floating header is unavailable; guide {bounds:?}")
    })?;
    let window = ui.window();
    let size = window.size().to_logical(window.scale_factor());
    let place = guide_clearance(bounds, button, (size.width, size.height))
        .ok_or_else(|| format!("the floating guide {bounds:?} cannot clear File {button:?}"))?;
    let lesson = guide.get_guide_id();
    let step = guide.get_step_index();
    let from = grip.center();
    op.drag(None, from, (from.0 + place.0 - bounds.x, from.1 + place.1 - bounds.y))?;
    let moved = op.rect(panel);
    if !guide.get_open() || guide.get_guide_id() != lesson || guide.get_step_index() != step
        || moved.is_none_or(|visible| visible == bounds || visible.contains(hit))
    {
        return Err(format!("dragging the guide did not clear File on the same step: {bounds:?} to {moved:?}, hit {hit:?}"));
    }
    Ok(())
}

fn guide_clearance(panel: Rect, button: Rect, window: (f32, f32)) -> Option<(f32, f32)> {
    const GAP: f32 = 12.0;
    [
        (button.x - panel.w - GAP, panel.y),
        (panel.x, button.y - panel.h - GAP),
        (button.x + button.w + GAP, panel.y),
        (panel.x, button.y + button.h + GAP),
    ].into_iter().find(|&(x, y)| {
        x >= GAP && y >= GAP && x + panel.w <= window.0 - GAP && y + panel.h <= window.1 - GAP
    })
}

fn native_file_menu(ui: &MainWindow) -> bool {
    WindowInner::from_pub(ui.window()).active_popups().iter().any(|popup| {
        ItemRc::new_root(popup.component.clone()).visit_descendants(|item| {
            if item.accessible_role() == AccessibleRole::List
                && item.accessible_string_property(AccessibleStringProperty::Label).as_deref() == Some("File Menu")
            {
                return ControlFlow::Break(());
            }
            ControlFlow::Continue(())
        }).is_some()
    })
}

fn file_popup_state(ui: &MainWindow) -> String {
    let editor = ui.global::<EditorModel>();
    let window = ui.window();
    let inner = WindowInner::from_pub(window);
    let popups = inner.active_popups();
    let mut list_roles = Vec::new();
    for popup in popups.iter() {
        let _ = ItemRc::new_root(popup.component.clone()).visit_descendants(|item| {
            if item.accessible_role() == AccessibleRole::List {
                let label = item.accessible_string_property(AccessibleStringProperty::Label);
                list_roles.push(if label.as_deref() == Some("File Menu") { "List File Menu" } else { "List (other)" });
            }
            ControlFlow::<()>::Continue(())
        });
    }
    format!(
        "native popups {} {list_roles:?}, top {:?}, focus {:?}, question {}, startup restore {}, unsaved {}, write confirmation {}",
        popups.len(),
        harness_support::open_popup(window),
        harness_support::focus_path(window),
        ui.get_question_open(),
        !editor.get_startup_restore_path().is_empty(),
        editor.get_unsaved_dialog_open(),
        editor.get_write_confirm_open(),
    )
}

/// The labelled press targets the button's center. It must clear both scrollbar gutters.
const fn exposed_file_point(dock: Rect, button: Rect) -> Option<(f32, f32)> {
    let scrollbar = scroll::DOCK_SCROLLBAR;
    let area = Rect { w: dock.w - scrollbar, h: dock.h - scrollbar, ..dock };
    let point = button.center();
    if area.contains(point) { Some(point) } else { None }
}

/// Waits for the file at `path`, which exists when this returns `Ok`; a write confirmation the
/// lesson does not expect is an error. The written file credits `callback`.
fn written(
    op: &mut dyn Operator,
    item: &str,
    path: &Path,
    callback: &'static str,
) -> Result<(), String> {
    let ui = op.ui();
    let editor = ui.global::<EditorModel>();
    let limit = op.timeout();
    if !op.wait(limit, &mut || {
        path.metadata().is_ok_and(|file| file.is_file() && file.len() > 0) || editor.get_write_confirm_open()
    }) {
        return Err(format!(
            "{item}: native picker answered but no nonempty file reached {} (queued answers={}, toast={}, write_confirm_open={})",
            op.redact(&path.display().to_string(), "the written path"),
            harness_support::pending_picker_answers(),
            said::toast(&ui).map_or_else(String::new, |toast| op.show(&toast)),
            editor.get_write_confirm_open()
        ));
    }
    if harness_support::pending_picker_answers() != 0 {
        return Err(format!(
            "{item}: native picker did not consume its queued path"
        ));
    }
    if editor.get_write_confirm_open() {
        let heading = editor.get_write_confirm_heading();
        let message = editor.get_write_confirm_message();
        op.pause(Pause::Result)?;
        return Err(format!(
            "{item}: the app requires a visible write confirmation and no expected confirmation is declared for this lesson; heading={heading:?}, message={message:?}"
        ));
    }
    op.credit(callback);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Rect, exposed_file_point, guide_clearance};
    #[test]
    fn the_floating_guide_moves_clear_of_the_file_hit_in_the_stacked_dock() {
        let file = Rect { x: 1259.0, y: 432.0, w: 57.0, h: 32.0 };
        let guide = Rect { x: 1086.0, y: 408.0, w: 260.0, h: 310.0 };
        assert!(guide.contains(file.center()));
        let (x, y) = guide_clearance(guide, file, (1366.0, 768.0)).expect("there is room left of File");
        let moved = Rect { x, y, ..guide };
        assert!(moved.x + moved.w < file.x);
        assert!(moved.x >= 12.0 && moved.y >= 12.0 && moved.y + moved.h <= 756.0);
    }


    #[test]
    fn the_file_press_uses_the_exposed_button_clear_of_the_scrollbar() {
        let dock = Rect { x: 364.0, y: 420.0, w: 990.0, h: 302.0 };
        let file = Rect { x: 1259.0, y: 432.0, w: 57.0, h: 32.0 };
        assert_eq!(exposed_file_point(dock, file), Some((1287.5, 448.0)));

        let behind_bar = Rect { x: 1331.0, ..file };
        assert!(exposed_file_point(dock, behind_bar).is_none());
    }
}
