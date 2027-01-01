//! Physical routes to rows and actions in the editor's virtualized tier table.

use super::{super::tier_count, press_for_setup};
use crate::support::{HarnessApp, app::pump, driving, effects::Credit, reach, waits::WORKER};
use pleochroma_cut::{
    EditorModel, MainWindow, ParametersModel, ViewportModel, harness_routes::control::Control,
};
use slint::{ComponentHandle, LogicalPosition, Model, SharedString, platform::WindowEvent};
use std::time::Duration;
use uiprobe::{AccessibleRole, ElementHandle, view::geometry::Rect};

const BACK_TO_EDIT: Control<'static> = Control::starting("Back to ")
    .role(AccessibleRole::Button)
    .inside_component("LibraryTiersView");

fn editable_tier_table_ready(app: &HarnessApp) -> bool {
    let ui = app.ui();
    let editor = ui.global::<EditorModel>();
    let viewport = ui.global::<ViewportModel>();
    let tiers = tier_count(ui);
    viewport.get_view_owner() == 1
        && viewport.get_view_only_reason() == 0
        && ui.get_active_tab() == 0
        && !ui.get_question_open()
        && ui.get_open_dialog().is_empty()
        && editor.get_has_design()
        && tiers > 0
        && editor.get_table_rows().row_count() > 0
        && editor.get_tier_form_identities().row_count() == tiers
        && !Control::component("EditorTierTable")
            .find_all(&app.main_view())
            .is_empty()
}

fn visible_back_to_edit(app: &HarnessApp) -> bool {
    let ui = app.ui();
    let viewport = ui.global::<ViewportModel>();
    if !matches!(viewport.get_view_owner(), 2 | 3)
        || viewport.get_view_only_reason() == 0
        || ui.get_question_open()
        || !ui.get_open_dialog().is_empty()
    {
        return false;
    }
    let view = app.main_view();
    BACK_TO_EDIT
        .find_all(&view)
        .iter()
        .any(|button| driving::center(ui.window(), button, view.size).is_some())
}

fn no_editor_to_return_to(ui: &MainWindow) -> bool {
    let viewport = ui.global::<ViewportModel>();
    viewport.get_view_owner() == 2
        && viewport.get_view_only_reason() == 3
        && !ui.global::<EditorModel>().get_has_design()
}

fn wait_for_editable_picture(app: &HarnessApp) -> Result<(), String> {
    let ui = app.ui();
    let viewport = ui.global::<ViewportModel>();
    let editor = ui.global::<EditorModel>();
    let ready = || editable_tier_table_ready(app);
    let diagnostics = || {
        format!(
            "view owner {}, view-only reason {}, editor design {}, visible Back to control {}",
            viewport.get_view_owner(),
            viewport.get_view_only_reason(),
            editor.get_has_design(),
            visible_back_to_edit(app),
        )
    };
    // A row's picture can land before the selection rests. The already-open row gives the
    // picture back itself; only a genuinely held view offers its own Back to button.
    reach(
        "the editor tier table or its visible Back to control",
        WORKER,
        || ready() || visible_back_to_edit(app) || no_editor_to_return_to(ui),
    )
    .map_err(|why| format!("{why}; {}", diagnostics()))?;
    if ready() {
        return Ok(());
    }
    if !visible_back_to_edit(app) {
        return Err(format!(
            "the Library picture cannot return to an editable design; {}",
            diagnostics()
        ));
    }
    press_for_setup(
        app,
        BACK_TO_EDIT,
        "the editor owns the Design picture and tier table",
        ready,
    )
    .map_err(|why| format!("{why}; {}", diagnostics()))
}

fn show_editable_tier_table(app: &HarnessApp) -> Result<(), String> {
    let ui = app.ui();
    if ui.get_question_open() || !ui.get_open_dialog().is_empty() {
        return Err(format!(
            "an open question or dialog {:?} covers the Design place",
            ui.get_open_dialog()
        ));
    }
    let editor = ui.global::<EditorModel>();
    let panel = ui.global::<ParametersModel>();
    if ui.get_active_tab() != 0 {
        press_for_setup(
            app,
            Control::named("Design").role(AccessibleRole::Tab),
            "the Design place",
            || ui.get_active_tab() == 0,
        )?;
    }
    if no_editor_to_return_to(ui) {
        return wait_for_editable_picture(app);
    }
    if editor.get_pane_shown() == 0 {
        let label = match panel.get_panel_tab() {
            0 => "Tier Editor",
            1 => "Stone",
            2 => "Lighting",
            _ => "Render",
        };
        press_for_setup(
            app,
            Control::named(label).inside_component("PaneSwitch"),
            "the side pane",
            || editor.get_pane_shown() == 1,
        )?;
    }
    if !panel.get_open() && editor.get_pane_shown() != 1 {
        press_for_setup(
            app,
            Control::named("Show the tiers").inside_component("DesignPanel"),
            "the Tiers panel unfolds",
            || panel.get_open() && panel.get_panel_tab() == 0,
        )?;
    } else if panel.get_panel_tab() != 0 {
        press_for_setup(
            app,
            Control::named("Tiers")
                .role(AccessibleRole::RadioButton)
                .inside_component("DesignPanel"),
            "the Tiers tab",
            || panel.get_panel_tab() == 0,
        )?;
    }
    wait_for_editable_picture(app)?;
    if editor.get_tier_table_collapsed() {
        let header = Control::starting("TIERS (")
            .role(AccessibleRole::Button)
            .inside_component("EditorTierTable");
        driving::scroll_to(app, "EditorView", header)?;
        press_for_setup(app, header, "the table expands", || {
            !editor.get_tier_table_collapsed()
        })?;
    }
    Ok(())
}

fn bounds(element: &ElementHandle) -> Rect {
    let at = element.absolute_position();
    let size = element.size();
    Rect::new(at.x, at.y, size.width, size.height)
}

// One slot of the editor's ListView, including block headings.
const TIER_ROW_HEIGHT: f32 = 52.0;

struct TierList {
    dock: Rect,
    list: ElementHandle,
}

impl TierList {
    fn shown(app: &HarnessApp) -> Option<Self> {
        let view = app.main_view();
        let dock = view
            .root
            .query_descendants()
            .match_id("EditorView::dock-scroll")
            .find_first()?;
        let window = Rect::new(0.0, 0.0, view.size.0, view.size.1);
        let list = view
            .by_label("Tiers")
            .into_iter()
            .find(|element| element.accessible_role() == Some(AccessibleRole::List))?;
        Some(Self {
            dock: window.intersect(&bounds(&dock))?,
            list,
        })
    }

    fn rows(&self) -> impl Iterator<Item = (usize, ElementHandle)> {
        self.list
            .query_descendants()
            .match_inherits("TierTableRow")
            .find_all()
            .into_iter()
            .filter_map(|row| {
                let label = row.accessible_label()?;
                let (number, _) = label.strip_prefix("Tier ")?.split_once(',')?;
                let index = number.parse::<usize>().ok()?.checked_sub(1)?;
                (row.accessible_role() == Some(AccessibleRole::ListItem)).then_some((index, row))
            })
    }

    fn row(&self, index: usize) -> Option<ElementHandle> {
        self.rows()
            .find(|(mounted, _)| *mounted == index)
            .map(|(_, row)| row)
    }

    fn fits(
        &self,
        app: &HarnessApp,
        index: usize,
        action: Option<Control<'_>>,
    ) -> Option<ElementHandle> {
        let clip = self.dock.intersect(&bounds(&self.list))?;
        if let Some(action) = action {
            return action
                .find_all(&app.main_view())
                .into_iter()
                .find(|button| {
                    let item = bounds(button);
                    !item.is_empty() && clip.contains(&item, 0.5)
                });
        }
        let row = self.row(index)?;
        let item = bounds(&row);
        let (x, y) = item.center();
        (row.accessible_enabled() != Some(false)
            && !item.is_empty()
            && clip.contains(&Rect::new(x, y, 0.0, 0.0), 0.0))
        .then_some(row)
    }

    /// The Actions button is at the row's right end. Slint may omit its handle until the
    /// outer dock scrolls far enough, while still exposing the partially visible row.
    fn show_row_end(&self, app: &HarnessApp, row: Rect) -> bool {
        let overflow = row.right() - self.dock.right();
        if overflow <= 0.5 {
            return false;
        }
        let (x, _) = self.dock.center();
        // The Fluent ScrollView's horizontal bar takes delta-x in its bottom 14 px.
        let bar_y = self.dock.bottom() - 5.0_f32.min(self.dock.h / 2.0);
        turn_wheel(app, LogicalPosition::new(x, bar_y), (-overflow - 4.0, 0.0));
        true
    }

    fn seek(&self, app: &HarnessApp, index: usize, action: Option<Control<'_>>, slot: i32) {
        let list = bounds(&self.list);
        let visible = self.dock.intersect(&list);
        let dock_edge = self.dock.right() - 5.0_f32.min(self.dock.w / 2.0);
        let dock_turn = |delta_y| {
            turn_wheel(
                app,
                LogicalPosition::new(dock_edge, self.dock.center().1),
                (0.0, delta_y),
            );
        };
        let Some(clip) = visible.filter(|clip| clip.h >= TIER_ROW_HEIGHT) else {
            // The dock's own scrollbar lies outside the nested tier list.
            dock_turn(self.dock.y + 4.0 - list.y);
            return;
        };
        let row = self.row(index);
        if action.is_some()
            && row
                .as_ref()
                .is_some_and(|row| self.show_row_end(app, bounds(row)))
        {
            return;
        }
        let mounted = action.map_or(row, |control| {
            control
                .find_all(&app.main_view())
                .into_iter()
                .find(|button| list.contains(&bounds(button), 0.5))
        });
        if let Some(item) = mounted {
            let (_, y) = bounds(&item).center();
            if action.is_some()
                || ((list.y..=list.bottom()).contains(&y) && !(clip.y..=clip.bottom()).contains(&y))
            {
                dock_turn(clip.center().1 - y);
                return;
            }
        }
        let editor = app.ui().global::<EditorModel>();
        let anchor = self.rows().find_map(|(index, row)| {
            let anchor_slot = editor.get_tiers().row_data(index)?.table_row;
            let position = bounds(&row);
            list.intersect(&position)?;
            let slot_delta = slot.checked_sub(anchor_slot)?;
            let distance = pleochroma::cast::f64_to_f32(f64::from(slot_delta)) * TIER_ROW_HEIGHT;
            Some(position.y + distance + TIER_ROW_HEIGHT / 2.0)
        });
        // Measure the intended slot from a live row, because block headings are also list slots.
        let at = LogicalPosition::new(0.7_f32.mul_add(clip.w, clip.x), clip.center().1);
        let delta = anchor.map_or(60_000.0, |row_center| clip.center().1 - row_center);
        turn_wheel(app, at, (0.0, delta));
    }
}

fn turn_wheel(app: &HarnessApp, at: LogicalPosition, (delta_x, delta_y): (f32, f32)) {
    let window = app.ui().window();
    window.dispatch_event(WindowEvent::PointerMoved { position: at });
    window.dispatch_event(WindowEvent::PointerScrolled {
        position: at,
        delta_x,
        delta_y,
    });
    pump(60);
}

fn tier_route_state(app: &HarnessApp, label: &str) -> String {
    let view = app.main_view();
    let editor = app.ui().global::<EditorModel>();
    let panel = app.ui().global::<ParametersModel>();
    let describe = |element: &ElementHandle| {
        format!(
            "{:?} {:?} enabled {:?} at {:?}",
            element.type_name(),
            element.id(),
            element.accessible_enabled(),
            bounds(element)
        )
    };
    let layout = TierList::shown(app).map_or_else(
        || "no mounted Tiers list or dock".to_owned(),
        |list| {
            let rows: Vec<_> = list
                .rows()
                .take(12)
                .map(|(index, row)| {
                    let slot = editor
                        .get_tiers()
                        .row_data(index)
                        .map(|tier| tier.table_row);
                    format!("tier {} slot {slot:?} at {:?}", index + 1, bounds(&row))
                })
                .collect();
            format!(
                "dock {:?}, list {}, rows {rows:?}",
                list.dock,
                describe(&list.list)
            )
        },
    );
    let controls: Vec<_> = view.by_label(label).iter().map(describe).collect();
    let menu: Vec<_> = view.by_label("Tier Actions").iter().map(describe).collect();
    format!(
        "window {:?}, panel open {} tab {} pane {}, selected {}, menu source {}, {layout}, matching controls {controls:?}, Tier Actions popup {menu:?}",
        view.size,
        panel.get_open(),
        panel.get_panel_tab(),
        editor.get_pane_shown(),
        editor.get_selected_tier_index(),
        editor.get_row_menu_item().index
    )
}

fn reach_tier_item(
    app: &HarnessApp,
    index: usize,
    action: Option<Control<'_>>,
) -> Result<ElementHandle, String> {
    let locate = || TierList::shown(app).and_then(|list| list.fits(app, index, action));
    if let Some(item) = locate() {
        return Ok(item);
    }
    let number = index + 1;
    let slot = app
        .ui()
        .global::<EditorModel>()
        .get_tiers()
        .row_data(index)
        .ok_or_else(|| format!("the table has no model row for Tier {number}"))?
        .table_row;
    let label = action.as_ref().map_or("Tiers", Control::label);
    let initial = tier_route_state(app, label);
    for _ in 0..5 {
        let Some(list) = TierList::shown(app) else {
            break;
        };
        if let Some(item) = list.fits(app, index, action) {
            return Ok(item);
        }
        list.seek(app, index, action, slot);
    }
    let mut item = None;
    let what = format!("the visible, enabled control for Tier {number}");
    reach(&what, Duration::from_secs(5), || {
        item = locate();
        item.is_some()
    })
    .map_err(|why| {
        format!(
            "{why}. Tier {number} slot {slot}. Initially {initial}. Now {}",
            tier_route_state(app, label)
        )
    })?;
    item.ok_or_else(|| {
        format!(
            "the control for Tier {number} disappeared: {}",
            tier_route_state(app, label)
        )
    })
}

/// Reveals the row at design index `index`, using its actual virtual table slot.
pub(in crate::scenarios) fn reach_tier_row(
    app: &HarnessApp,
    index: usize,
) -> Result<ElementHandle, String> {
    reach_tier_item(app, index, None)
}

fn inserted_after_first(before: &[SharedString], after: &[SharedString]) -> bool {
    match (before, after) {
        ([source, rest @ ..], [first, copy, following @ ..]) => {
            first == source && following == rest && !copy.is_empty() && !before.contains(copy)
        }
        _ => false,
    }
}

/// Adds a copy beside the first tier through the Actions menu of its visible row.
pub(in crate::scenarios) fn duplicate_first_tier(app: &HarnessApp) -> Result<(), String> {
    show_editable_tier_table(app)?;
    let ui = app.ui();
    let editor = ui.global::<EditorModel>();
    let action = Control::named("Actions for Tier 1")
        .role(AccessibleRole::Button)
        .inside_component("TierTableRow");
    let button = reach_tier_item(app, 0, Some(action))?;
    let tiers = tier_count(ui);
    let before: Vec<_> = editor.get_tier_form_identities().iter().collect();
    let menu = Credit::pressed(&app.main_view().root, &button);
    let (x, y) = bounds(&button).center();
    driving::click_at(ui.window(), x, y);
    let duplicate = Control::named("Duplicate this tier, inserted right after it (Ctrl+D).")
        .inside_labelled("Tier Actions");
    let popup = reach(
        "Tier Actions offers Duplicate",
        Duration::from_secs(5),
        || {
            let view = app.main_view();
            editor.get_row_menu_item().index == 0
                && duplicate
                    .find_all(&view)
                    .iter()
                    .any(|item| driving::center(ui.window(), item, view.size).is_some())
        },
    );
    let item = match popup.and_then(|()| driving::press(app, duplicate)) {
        Ok(item) => item,
        Err(why) => {
            menu.failed();
            return Err(format!(
                "{why}. {}",
                tier_route_state(app, duplicate.label())
            ));
        }
    };
    let added = reach(
        "one new tier is inserted immediately after the first tier",
        Duration::from_secs(5),
        || {
            let after: Vec<_> = editor.get_tier_form_identities().iter().collect();
            tier_count(ui) == tiers + 1
                && editor.get_selected_tier_index() == 1
                && inserted_after_first(&before, &after)
        },
    );
    menu.judge(added.is_ok());
    item.judge(added.is_ok());
    pump(100);
    added
}
