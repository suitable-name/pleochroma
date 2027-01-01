//! The physics section in the wired dialog: the "+ Add" list in the smallest window, and the
//! room every control of the section has.

use pleochroma_cut::{MainWindow, PhysicscolorModel, harness_routes::control::Control, harness_support};
use pleochroma_cut_ui_units::element_holds_keyboard;
use slint::{ComponentHandle, Model, SharedString, platform::Key};
use std::time::Duration;
use uiprobe::AccessibleRole;

use super::{
    make_physics_material, material_editor_add_chip, open_add_popup, reopen_on_material,
    reveal_in_material_editor, stone_tab, stroke,
};
use crate::support::{Ctx, ElementHandle, HarnessApp, app::{pump, wait_until}, driving};

/// The name of the "+ Add" menu.
const LIST: &str = "Add an Element";
/// The room the dialog keeps at its right edge for the scroll bar.
const SCROLL_BAR: f32 = 14.0;

/// The largest scroll view of the Material Editor.
fn dialog_scroll_view(ctx: &Ctx<'_>) -> Option<ElementHandle> {
    ctx.app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("MaterialEditorDialog")
        .find_first()?
        .query_descendants()
        .match_inherits("ScrollView")
        .find_all()
        .into_iter()
        .max_by(|a, b| {
            let (sa, sb) = (a.size(), b.size());
            (sa.width * sa.height).total_cmp(&(sb.width * sb.height))
        })
}

fn add_list(app: &HarnessApp) -> Option<ElementHandle> {
    app.main_view()
        .root
        .query_descendants()
        .match_accessible_role(AccessibleRole::List)
        .match_accessible_label(LIST)
        .find_first()
}

/// Brings "+ Add" near the lower edge of a window `height` px high.
fn lower_the_add_chip(ctx: &Ctx<'_>, height: f32) -> bool {
    if !reveal_in_material_editor(ctx.app) {
        return false;
    }
    for _ in 0..20 {
        let low = material_editor_add_chip(ctx.app)
            .is_some_and(|chip| chip.absolute_position().y > height - 120.0);
        let Some(area) = dialog_scroll_view(ctx) else {
            return false;
        };
        if low {
            break;
        }
        area.scroll(0.0, 40.0);
        pump(200);
        if material_editor_add_chip(ctx.app).is_none() {
            area.scroll(0.0, -40.0);
            pump(200);
            break;
        }
    }
    material_editor_add_chip(ctx.app).is_some()
}

/// The ordered item identities of the current physics draft.
pub(super) fn recipe_ids(physics: &PhysicscolorModel<'_>) -> Vec<SharedString> {
    physics.get_rows().iter().map(|row| row.id).collect()
}

/// Uses the recipe's own Undo three times to get the independent saved fixture back.
fn restore_recipe(ctx: &mut Ctx<'_>, physics: &PhysicscolorModel<'_>, original: &[SharedString]) -> bool {
    if !ctx.expect(
        reveal_in_material_editor(ctx.app),
        "small-window-recipe-undo",
        "the recipe's Undo row could not be reached",
    ) {
        return false;
    }
    let undo = Control::named("Undo").inside_component("ElementsSection");
    for extra in (0..3).rev() {
        let pressed = match driving::press(ctx.app, undo) {
            Ok(credit) => credit,
            Err(why) => return ctx.expect(false, "small-window-recipe-undo", why),
        };
        let undone = ctx.wait_for("recipe Undo removes one addition", Duration::from_secs(10), || {
            physics.get_rows().row_count() == original.len() + extra
        });
        pressed.judge(undone);
        if !undone {
            return false;
        }
    }
    let restored = recipe_ids(physics);
    ctx.expect(
        restored == original,
        "small-window-original-recipe",
        format!("the saved recipe has {original:?}; after Undo it has {restored:?}"),
    )
}

fn enabled_offerings(physics: &PhysicscolorModel<'_>) -> Vec<(SharedString, SharedString)> {
    physics.get_add_options().iter()
        .filter(|option| option.enabled)
        .map(|option| (option.id, option.label))
        .collect()
}

fn visible_entry(app: &HarnessApp, popup: &ElementHandle, label: &str) -> Option<ElementHandle> {
    let edge = popup.absolute_position();
    let bounds = popup.size();
    app.main_view().root.query_descendants()
        .match_accessible_role(AccessibleRole::Button)
        .match_accessible_label(label)
        .find_all().into_iter()
        .find(|entry| {
            let at = entry.absolute_position();
            let size = entry.size();
            entry.accessible_enabled() == Some(true)
                && size.width > 0.0 && size.height > 0.0
                && at.x >= edge.x - 0.5 && at.x + size.width <= edge.x + bounds.width + 0.5
                && at.y >= edge.y - 0.5 && at.y + size.height <= edge.y + bounds.height + 0.5
        })
}

fn added_item(
    ctx: &mut Ctx<'_>, physics: &PhysicscolorModel<'_>, before: &[SharedString],
    picked: &SharedString, check: &str,
) -> bool {
    let mut expected = before.to_vec();
    expected.push(picked.clone());
    expected.sort();
    let read = || {
        let mut ids = recipe_ids(physics);
        ids.sort();
        ids
    };
    let added = wait_until(Duration::from_secs(5), || {
        read() == expected && add_list(ctx.app).is_none()
    });
    let actual = read();
    ctx.expect(
        added,
        check,
        format!("wanted {expected:?}, found {actual:?}; popup still open: {}", add_list(ctx.app).is_some()),
    )
}

/// Verifies End and Enter, an entry's default action, and the focus returned to "+ Add".
pub(super) fn list_in_a_small_window(ctx: &mut Ctx<'_>, ui: &MainWindow, original: &[SharedString]) {
    let physics = ui.global::<PhysicscolorModel>();
    if !restore_recipe(ctx, &physics, original) {
        return;
    }
    ctx.app.set_size(720, 480);
    physics.set_growth_on(true);
    physics.invoke_growth_chemistry_toggled(true);
    if !ctx.wait_for("the small-window recipe can add three items", Duration::from_secs(10), || {
        physics.get_growth_on() && !physics.get_solving() && enabled_offerings(&physics).len() >= 3
    }) {
        return;
    }
    let offerings = enabled_offerings(&physics);
    let Some((last_id, last_label)) = offerings.last() else { return; };
    if !ctx.expect(
        lower_the_add_chip(ctx, 480.0) && open_add_popup(ctx.app) && add_list(ctx.app).is_some(),
        "small-window-list-opened",
        "the + Add chip could not open the list in the small window",
    ) {
        return;
    }
    let inside = add_list(ctx.app).is_some_and(|list| {
        let top = list.absolute_position().y;
        top >= -0.5 && top + list.size().height <= 480.5
    });
    ctx.expect(inside, "small-window-list-inside", "the list leaves the window");
    stroke(ui.window(), Key::End);
    let last_visible = wait_until(Duration::from_secs(5), || {
        add_list(ctx.app).and_then(|list| visible_entry(ctx.app, &list, last_label)).is_some()
    });
    if !ctx.expect(
        last_visible,
        "small-window-end-reveals-element",
        format!("End did not reveal the enabled {last_label:?} button"),
    ) {
        return;
    }
    stroke(ui.window(), Key::Return);
    if !added_item(ctx, &physics, original, last_id, "small-window-end-adds") {
        return;
    }

    if reopen_with_return(ctx, ui, "small-window-reopen-after-end") {
        choose_the_reopened_entry(ctx, ui, &physics);
    }
}

/// Checks the returned keyboard focus and presses Enter without moving it.
fn reopen_with_return(ctx: &mut Ctx<'_>, ui: &MainWindow, check: &str) -> bool {
    let focused = wait_until(Duration::from_secs(2), || {
        material_editor_add_chip(ctx.app).is_some_and(|chip| element_holds_keyboard(ui, &chip))
    });
    let at = material_editor_add_chip(ctx.app).map(|chip| chip.absolute_position());
    let holder = harness_support::keyboard_holder(ui.window());
    stroke(ui.window(), Key::Return);
    let reopened = wait_until(Duration::from_secs(5), || add_list(ctx.app).is_some());
    ctx.expect(
        focused && reopened,
        check,
        format!("before Enter, + Add at {at:?}, focused {focused}, keyboard {holder:?}; reopened {reopened}"),
    )
}

fn choose_the_reopened_entry(ctx: &mut Ctx<'_>, ui: &MainWindow, physics: &PhysicscolorModel<'_>) {
    let offerings = enabled_offerings(physics);
    let Some((picked, label)) = offerings.first() else {
        ctx.expect(false, "small-window-enabled-entry", "the reopened list offers no enabled item");
        return;
    };
    let mut entry = None;
    let visible = wait_until(Duration::from_secs(5), || {
        entry = add_list(ctx.app).and_then(|list| visible_entry(ctx.app, &list, label));
        entry.is_some()
    });
    let Some(entry) = entry.filter(|_| visible) else {
        ctx.expect(
            false,
            "small-window-enabled-entry",
            format!("the reopened popup has no visible, enabled {label:?} button"),
        );
        return;
    };
    let before = recipe_ids(physics);
    entry.invoke_accessible_default_action();
    if !added_item(ctx, physics, &before, picked, "small-window-default-action-adds-and-closes") {
        return;
    }
    if reopen_with_return(ctx, ui, "small-window-focus-back") {
        stroke(ui.window(), Key::Escape);
    }
}

/// What is wrong with the controls of the section that are on screen: one that reaches past
/// `limit`, or two of one line that overlap.
fn misplaced(ctx: &Ctx<'_>, limit: f32) -> (usize, Vec<String>) {
    let Some(picker) = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("ChromophorePicker")
        .find_first()
    else {
        return (0, vec!["no physics section".to_owned()]);
    };
    let boxes: Vec<(String, f32, f32, f32)> = [AccessibleRole::Button, AccessibleRole::Slider]
        .into_iter()
        .flat_map(|role| {
            picker
                .query_descendants()
                .match_accessible_role(role)
                .find_all()
        })
        .map(|control| {
            let at = control.absolute_position();
            let size = control.size();
            let name = control
                .accessible_label()
                .map_or_else(String::new, |label| label.to_string());
            (name, at.x, at.x + size.width, at.y + size.height / 2.0)
        })
        .collect();
    let mut faults = Vec::new();
    for (index, (name, left, right, middle)) in boxes.iter().enumerate() {
        if *right > limit + 0.5 {
            faults.push(format!("{name} ends at {right}, beyond {limit}"));
        }
        for (other, other_left, other_right, other_middle) in boxes.iter().skip(index + 1) {
            if (middle - other_middle).abs() < 8.0
                && *left < other_right - 0.5
                && *other_left < right - 0.5
            {
                faults.push(format!("{name} and {other} overlap"));
            }
        }
    }
    (boxes.len(), faults)
}

/// Every button, slider and chip of the section, with growth chemistry on and iron and titanium
/// in the recipe, lies inside the visible width of the dialog, and none covers another.
pub(super) fn every_control_lies_inside_the_dialog(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let made = make_physics_material(ctx).is_some();
    if !ctx.expect(
        made,
        "physics-material-saved",
        "the Material Editor did not save a physics material",
    ) || !reopen_on_material(ctx, &ui)
    {
        return;
    }
    let physics = ui.global::<PhysicscolorModel>();
    let hold = harness_support::hold_physics_section();
    physics.set_show_physics_section(true);
    physics.set_growth_on(true);
    physics.invoke_growth_chemistry_toggled(true);
    pump(200);
    for element in ["Fe", "Ti"] {
        physics.invoke_add_item(element.into());
        pump(200);
    }
    let added = ["Fe", "Ti"]
        .iter()
        .all(|id| physics.get_rows().iter().any(|row| row.id == *id));
    ctx.expect(added, "iron-and-titanium", "iron and titanium are not in the recipe");

    let Some(area) = dialog_scroll_view(ctx) else {
        ctx.expect(false, "dialog-scroll-view", "the dialog has no scroll view");
        return;
    };
    area.scroll(0.0, 10_000.0);
    pump(200);
    let limit = area.absolute_position().x + area.size().width - SCROLL_BAR;
    let mut seen = 0;
    let mut faults = Vec::new();
    for _ in 0..24 {
        let (count, found) = misplaced(ctx, limit);
        seen += count;
        faults.extend(found);
        area.scroll(0.0, -200.0);
        pump(200);
    }
    faults.sort();
    faults.dedup();
    ctx.expect(
        seen > 0 && faults.is_empty(),
        "section-controls-inside",
        format!("{seen} controls read: {faults:?}"),
    );
    drop(hold);
    ctx.check_health("every control of the physics section lies inside the dialog");
}
