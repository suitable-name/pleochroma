//! Scenario: the angle column of the wired tier table answers a Ctrl+click and a right-click as
//! the rest of the row does.

use super::{
    Scenario,
    design_helpers::{click_tier_row, tier_row},
    editor::{Card, show_edit_tab, template_design, tier_count},
    existing_install,
    main_window::pointer_click_modified,
};
use crate::support::{
    Ctx, ElementHandle, HarnessApp, WindowView, app::pump, driving, effects::Credit, reach,
};
use pleochroma_cut::{
    EditorModel, MainWindow, PreferencesModel, harness_routes::control::Control, harness_support,
};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{Key, PointerEventButton, WindowEvent},
    private_unstable_api::re_exports::WindowInner,
};
use std::time::Duration;
use uiprobe::{AccessibleRole, view::geometry::Rect};

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_wired_row_answers_the_same",
            seed: existing_install,
            run: wired_row,
        },
        Scenario {
            name: "a_right_click_keeps_the_group_and_the_selection",
            seed: existing_install,
            run: right_click_keeps_the_group,
        },
        Scenario {
            name: "the_tier_menus_in_the_wired_app",
            seed: existing_install,
            run: menus_from_the_keyboard,
        },
        Scenario {
            name: "the_advanced_note_follows_undo",
            seed: existing_install,
            run: the_advanced_note_follows_undo,
        },
    ]
}

/// Opens a template design in a window tall enough for the rows of the tier table: a row below
/// the visible part of the list is not in the tree a lookup searches. `false` when the setup
/// failed.
fn tall_template(ctx: &mut Ctx<'_>) -> bool {
    ctx.app.set_size(1366, 1600);
    show_edit_tab(ctx.app);
    template_design(ctx, Card::First)
}

/// The ticked rows, 0-based, in order.
fn ticked(ui: &pleochroma_cut::MainWindow) -> Vec<i32> {
    ui.global::<EditorModel>()
        .get_tiers()
        .iter()
        .filter(|row| row.multi_selected)
        .map(|row| row.index)
        .collect()
}

/// Tier 1 selected, tiers 2 and 3 ticked: the menu of tier 2 takes it out of the group, the
/// menu of tier 5 adds it, and opening a menu changes neither the group nor the selection.
fn right_click_keeps_the_group(ctx: &mut Ctx<'_>) {
    if !tall_template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    editor.set_tier_table_collapsed(false);
    editor.set_inspector_collapsed(true);
    pump(600);
    if !ctx.expect(
        click_tier_row(ctx.app, 1),
        "row-click",
        "tier row 1 was not found",
    ) {
        return;
    }
    editor.invoke_toggle_multi_select(1);
    editor.invoke_toggle_multi_select(2);
    pump(400);
    for (number, item, after) in [
        (2, "Remove from Selection", vec![2]),
        (5, "Add to Selection", vec![2, 4]),
    ] {
        let Some(cell) = angle_cell(ctx.app, number) else {
            ctx.expect(false, "angle-cell", "a tier's angle cell is not shown");
            return;
        };
        let before = ticked(&ui);
        right_press(ctx.app, &cell);
        ctx.expect(
            editor.get_selected_tier_index() == 0 && ticked(&ui) == before,
            "menu-changes-nothing",
            format!(
                "with the menu of tier {number} open the selection is {} and {:?} are ticked",
                editor.get_selected_tier_index(),
                ticked(&ui)
            ),
        );
        let picked = driving::pointer_press(ctx.app, Control::named(item));
        pump(400);
        let taken = ticked(&ui) == after;
        let picked = picked.map(|credit| credit.judge(taken));
        ctx.expect(
            picked.is_ok(),
            "menu-item",
            format!("the menu of tier {number} has no selection item: {picked:?}"),
        );
        ctx.expect(
            ticked(&ui) == after && editor.get_selected_tier_index() == 0,
            "menu-tick",
            format!(
                "after the item of tier {number}, {:?} are ticked",
                ticked(&ui)
            ),
        );
    }
    ctx.check_health("the menu of a ticked row");
}

const MENU_WAIT: Duration = Duration::from_secs(5);

fn bounds(element: &ElementHandle) -> Rect {
    let origin = element.absolute_position();
    let size = element.size();
    Rect::new(origin.x, origin.y, size.width, size.height)
}

fn tier_list(view: &WindowView) -> Option<ElementHandle> {
    view.by_label("Tiers")
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::List))
}

fn dock_clip(view: &WindowView) -> Option<Rect> {
    let dock = view
        .root
        .query_descendants()
        .match_id("EditorView::dock-scroll")
        .find_first()?;
    bounds(&dock).intersect(&Rect::new(0.0, 0.0, view.size.0, view.size.1))
}

fn first_row_actions(view: &WindowView) -> Option<ElementHandle> {
    let list = tier_list(view)?;
    let clip = dock_clip(view)?.intersect(&bounds(&list))?;
    Control::named("Actions for Tier 1")
        .role(AccessibleRole::Button)
        .inside_component("TierTableRow")
        .find_all(view)
        .into_iter()
        .find(|element| {
            let item = bounds(element);
            !item.is_empty() && clip.contains(&item, 0.5)
        })
}

fn focus_first_row(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let view = ctx.app.main_view();
    let Some(list) = tier_list(&view) else {
        return ctx.expect(false, "row-click", "the live Tiers list is missing");
    };
    let Some(row) = tier_row(ctx.app, 1) else {
        return ctx.expect(false, "row-click", "Tier 1 is not mounted");
    };
    let row_rect = bounds(&row);
    let Some(dock) = dock_clip(&view) else {
        return ctx.expect(false, "row-click", "the editor dock is outside the window");
    };
    let Some(visible) = dock
        .intersect(&bounds(&list))
        .and_then(|clip| clip.intersect(&row_rect))
    else {
        return ctx.expect(
            false,
            "row-click",
            format!("Tier 1 at {row_rect:?} is clipped by {dock:?}"),
        );
    };
    // A real click on the number, away from the angle and menu controls, focuses the list.
    driving::click_at(
        ui.window(),
        visible.x + 12.0_f32.min(visible.w / 2.0),
        visible.center().1,
    );
    let editor = ui.global::<EditorModel>();
    let focused =
        editor.get_selected_tier_index() == 0 && harness_support::focus_is_in(ui.window(), &list);
    ctx.expect(
        focused,
        "row-click",
        format!(
            "Tier 1 row pointer press selected {}, focus {:?}",
            editor.get_selected_tier_index(),
            harness_support::focus_path(ui.window()),
        ),
    )
}

fn reveal_row_actions(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let view = ctx.app.main_view();
    if first_row_actions(&view).is_some() {
        return true;
    }
    let (Some(dock), Some(row)) = (dock_clip(&view), tier_row(ctx.app, 1)) else {
        return ctx.expect(false, "row-menu-visible", "the dock or Tier 1 disappeared");
    };
    let row_rect = bounds(&row);
    let overflow = row_rect.right() - dock.right();
    if overflow > 0.5 {
        // The Actions button is at the far end of this row; the outer dock's bar takes delta-x.
        let position = LogicalPosition::new(dock.center().0, dock.bottom() - 5.0);
        ui.window()
            .dispatch_event(WindowEvent::PointerMoved { position });
        ui.window().dispatch_event(WindowEvent::PointerScrolled {
            position,
            delta_x: -overflow - 4.0,
            delta_y: 0.0,
        });
        pump(60);
    }
    let now = ctx.app.main_view();
    ctx.expect(
        first_row_actions(&now).is_some(),
        "row-menu-visible",
        format!(
            "Tier 1 bounds {row_rect:?} to {:?}, dock {dock:?}, action bounds {:?}",
            tier_row(ctx.app, 1).as_ref().map(bounds),
            now.by_label("Actions for Tier 1")
                .iter()
                .map(bounds)
                .collect::<Vec<_>>(),
        ),
    )
}

fn tab_to_first_row_actions(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<ElementHandle> {
    let mut trace = Vec::new();
    for _ in 0..32 {
        driving::stroke(ui.window(), Key::Tab);
        let actions = first_row_actions(&ctx.app.main_view()).filter(|button| {
            button
                .query_descendants()
                .match_predicate(|item| item.id().is_some_and(|id| id.ends_with("::more-focus")))
                .find_first()
                .is_some_and(|scope| harness_support::focus_is_in(ui.window(), &scope))
        });
        if actions.is_some() {
            return actions;
        }
        trace.push(harness_support::focus_path(ui.window()));
    }
    ctx.expect(
        false,
        "tab-to-menu-button",
        format!(
            "Tab from the selected tier list did not focus Tier 1 Actions. Focus paths {trace:?}"
        ),
    );
    None
}

/// Tab reaches the first tier's Actions button. Space, End and Enter delete it, and Ctrl+Z
/// restores that same tier and the original order.
fn menus_from_the_keyboard(ctx: &mut Ctx<'_>) {
    if !tall_template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    editor.set_tier_table_collapsed(false);
    editor.set_inspector_collapsed(true);
    pump(600);
    if !focus_first_row(ctx, &ui) || !reveal_row_actions(ctx, &ui) {
        return;
    }
    let Some(button) = tab_to_first_row_actions(ctx, &ui) else {
        return;
    };
    let identities = || editor.get_tier_form_identities().iter().collect::<Vec<_>>();
    let before = identities();
    let [first, other_tiers @ ..] = before.as_slice() else {
        ctx.expect(false, "menu-delete-fixture", "Tier 1 has no identity");
        return;
    };
    if !ctx.expect(
        !first.is_empty() && before.len() == tier_count(&ui),
        "menu-delete-fixture",
        "the live tier table must name each tier",
    ) {
        return;
    }

    let app = &*ctx.app;
    let menu = Credit::pressed(&app.main_view().root, &button);
    driving::stroke(ui.window(), Key::Space);
    if let Err(why) = reach("Space opens Tier 1 Actions", MENU_WAIT, || {
        editor.get_row_menu_item().index == 0
            && !app.main_view().by_label("Tier Actions").is_empty()
    }) {
        menu.failed();
        ctx.expect(false, "menu-open-from-space", why);
        return;
    }
    driving::stroke(ui.window(), Key::End);
    let view = ctx.app.main_view();
    let delete = Control::named("Delete Tier")
        .role(AccessibleRole::Button)
        .inside_labelled("Tier Actions")
        .find_all(&view)
        .into_iter()
        .find(|item| harness_support::focus_is_in(ui.window(), item));
    let Some(delete) = delete else {
        menu.failed();
        ctx.expect(
            false,
            "menu-delete-focus",
            format!(
                "End in Tier 1 Actions did not focus Delete, focus {:?}",
                harness_support::focus_path(ui.window())
            ),
        );
        return;
    };

    let item = Credit::pressed(&view.root, &delete);
    driving::stroke(ui.window(), Key::Return);
    let removed = reach(
        "Enter removes only Tier 1 and closes the menu",
        MENU_WAIT,
        || {
            identities().as_slice() == other_tiers
                && tier_count(&ui) == other_tiers.len()
                && app.main_view().by_label("Tier Actions").is_empty()
        },
    );
    menu.judge(removed.is_ok());
    item.judge(removed.is_ok());
    if let Err(why) = removed {
        ctx.expect(false, "menu-delete", why);
        return;
    }
    driving::stroke_held(ui.window(), Key::Control, "z", driving::KEY_SETTLE_MS);
    if !ctx.wait_for(
        "Ctrl+Z restores the original tiers in order",
        MENU_WAIT,
        || identities() == before && tier_count(&ui) == before.len(),
    ) {
        return;
    }
    ctx.check_health("the tier menus from the keyboard");
}

/// Whether the main window shows the Simple interface's note.
fn note_shown(app: &HarnessApp) -> bool {
    const NOTE: &str = "Some advanced settings are in use. Switch to Advanced to see them.";
    app.main_view().elements().into_iter().any(|element| {
        element
            .accessible_label()
            .is_some_and(|label| label.as_str() == NOTE)
    })
}

/// Detach, then the Simple interface: the note goes with an Undo and comes back with a Redo.
fn the_advanced_note_follows_undo(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    editor.set_tier_table_collapsed(false);
    editor.set_inspector_collapsed(true);
    editor.invoke_toggle_detach(0);
    ui.global::<PreferencesModel>().set_simple_mode(true);
    pump(600);
    ctx.expect(note_shown(ctx.app), "detach-note", "no note after Detach");
    editor.invoke_undo();
    pump(600);
    ctx.expect(
        !note_shown(ctx.app),
        "detach-note-undo",
        "the note stayed after the Undo",
    );
    editor.invoke_redo();
    pump(600);
    ctx.expect(
        note_shown(ctx.app),
        "detach-note-redo",
        "the note did not come back with the Redo",
    );
    ctx.check_health("the note above the tier table");
}

/// The angle cell of tier `number` (1-based): the button that reads an angle within its row.
fn angle_cell(app: &HarnessApp, number: usize) -> Option<ElementHandle> {
    let prefix = format!("Tier {number},");
    let row = app.main_view().elements().into_iter().find(|element| {
        element.accessible_role() == Some(AccessibleRole::ListItem)
            && element
                .accessible_label()
                .is_some_and(|label| label.starts_with(&prefix))
    })?;
    let (top, height) = (row.absolute_position().y, row.size().height);
    app.main_view().elements().into_iter().find(|element| {
        let middle = element.absolute_position().y + element.size().height / 2.0;
        element.accessible_role() == Some(AccessibleRole::Button)
            && middle >= top
            && middle < top + height
            && element
                .accessible_label()
                .is_some_and(|label| label.starts_with("Angle "))
    })
}

fn right_press(app: &HarnessApp, element: &ElementHandle) {
    let window = app.ui().window();
    let (origin, size) = (element.absolute_position(), element.size());
    let position = LogicalPosition::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0);
    let button = PointerEventButton::Right;
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    pump(300);
}

/// Tier 1 selected, tiers 2 and 3 ticked: a Ctrl+click on the angle of tier 5 adds it, and a
/// right press on it opens the menu of that tier.
fn wired_row(ctx: &mut Ctx<'_>) {
    if !tall_template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    editor.set_tier_table_collapsed(false);
    editor.set_inspector_collapsed(true);
    pump(600);
    if !ctx.expect(
        click_tier_row(ctx.app, 1),
        "row-click",
        "tier row 1 was not found",
    ) {
        return;
    }
    editor.invoke_toggle_multi_select(1);
    editor.invoke_toggle_multi_select(2);
    pump(400);
    let Some(cell) = angle_cell(ctx.app, 5) else {
        ctx.expect(false, "angle-cell", "the angle cell of tier 5 is not shown");
        return;
    };
    pointer_click_modified(ctx.app, &cell, &[Key::Control]);
    pump(300);
    ctx.expect(
        editor.get_multi_selected_count() == 3,
        "ctrl-click-on-angle",
        format!(
            "after a Ctrl+click on the angle of tier 5, {} tiers are ticked",
            editor.get_multi_selected_count()
        ),
    );
    let Some(cell) = angle_cell(ctx.app, 5) else {
        ctx.expect(false, "angle-cell", "the angle cell of tier 5 is gone");
        return;
    };
    right_press(ctx.app, &cell);
    let popups = WindowInner::from_pub(ui.window()).active_popups().len();
    let index = editor.get_row_menu_item().index;
    ctx.expect(
        popups > 0 && index == 4,
        "right-click-on-angle",
        format!("a right press on the angle left {popups} popup(s), the menu's row is {index}"),
    );
    driving::stroke(ui.window(), Key::Escape);
    ctx.check_health("the angle column");
}
