//! Scenarios: the wheel over a dialog leaves the stone behind it alone.

use crate::scenarios::{
    Scenario,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
};
use crate::support::{Ctx, ElementHandle, app::pump};
use pleochroma_cut::{BatchModel, MainWindow, PreferencesModel, harness_support};
use slint::{ComponentHandle as _, LogicalPosition, platform::WindowEvent};
use uiprobe::AccessibleRole;

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "the_wheel_over_a_dialog_leaves_the_stone_alone",
        seed: existing_install,
        run: the_wheel_over_a_dialog_leaves_the_stone_alone,
    }]
}

fn turn(ui: &MainWindow, position: LogicalPosition, delta_y: f32) {
    ui.window().dispatch_event(WindowEvent::PointerScrolled {
        position,
        delta_x: 0.0,
        delta_y,
    });
    pump(10);
}

fn center(element: &ElementHandle) -> LogicalPosition {
    let (at, size) = (element.absolute_position(), element.size());
    LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0)
}

/// Turns the wheel beside the card, over its `title` and over its scrolled area `list`, also
/// past both ends of the area, and expects the camera distance to stay.
fn over_the_dialog(ctx: &mut Ctx<'_>, ui: &MainWindow, title: &str, list: &str) {
    let view = ctx.app.main_view();
    let heading = view.elements().into_iter().find(|element| {
        element.accessible_role() == Some(AccessibleRole::Text)
            && element.accessible_label().as_deref() == Some(title)
    });
    let rows = view.root.query_descendants().match_id(list).find_first();
    let (Some(heading), Some(rows)) = (heading, rows) else {
        ctx.expect(
            false,
            "wheel-dialog-shown",
            format!("{title}: the title or the list is not on screen"),
        );
        return;
    };
    let before = harness_support::camera_pose().2;
    turn(ui, LogicalPosition::new(20.0, 20.0), -30.0);
    turn(ui, center(&heading), -30.0);
    let at = center(&rows);
    turn(ui, at, -30.0);
    for delta_y in [-30.0, 30.0] {
        for _ in 0..61 {
            turn(ui, at, delta_y);
        }
    }
    pump(200);
    let after = harness_support::camera_pose().2;
    ctx.expect(
        (after - before).abs() < 1e-6,
        "wheel-behind-dialog",
        format!("{title}: the camera distance went from {before} to {after}"),
    );
}

fn the_wheel_over_a_dialog_leaves_the_stone_alone(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let preferences = ui.global::<PreferencesModel>();
    preferences.set_dialog_open(true);
    pump(300);
    over_the_dialog(ctx, &ui, "Preferences", "PreferencesDialog::pref-scroll");
    preferences.set_dialog_open(false);
    pump(200);

    let batch = ui.global::<BatchModel>();
    batch.set_preview_confirming(true);
    batch.set_preview_offer_count(2);
    batch.set_preview_visible(true);
    pump(300);
    over_the_dialog(
        ctx,
        &ui,
        "Generate Preview Images?",
        "PreviewBatchDialog::offer-scroll",
    );
    batch.set_preview_visible(false);
    pump(200);
}
