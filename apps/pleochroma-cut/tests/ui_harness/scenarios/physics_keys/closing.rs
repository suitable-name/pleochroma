//! Stop returns a result from the live color search; closing the Material Editor ends a new one.

use std::time::Duration;

use pleochroma::optics::chromophore::ChromophoreCatalogue;
use pleochroma_cut::{MainWindow, PhysicscolorModel, harness_routes::control::Control};
use slint::ComponentHandle;
use uiprobe::{AccessibleRole, targeting::scroll_into_view_plan};

use crate::support::{Ctx, app::pump, effects::Credit, waits::WORKER};

use super::stone_tab;

/// Presses the enabled button labelled exactly `label`, the topmost when there are several.
fn press(ctx: &Ctx<'_>, label: &str) -> bool {
    let controls = ctx.app.main_view().controls();
    let button = controls.iter().rev().find(|control| {
        control.role == AccessibleRole::Button && control.enabled && control.label == label
    });
    if let Some(button) = button {
        button.handle.invoke_accessible_default_action();
        pump(200);
    }
    button.is_some()
}

/// Opens the Material Editor on Ruby.
fn open_editor(ui: &MainWindow) {
    let opened = crate::support::material_editor::open_on(ui, "Ruby");
    assert!(opened, "the Material Editor did not open");
    pump(100);
}

/// Reveals the picker row while idle, before the search can finish during a scroll.
fn reveal_pick_row(ctx: &Ctx<'_>) -> bool {
    let pick = Control::named("Pick Color...")
        .role(AccessibleRole::Button)
        .inside_component("PickSection");
    for _ in 0..24 {
        let view = ctx.app.main_view();
        let controls = pick.find_all(&view);
        let [button] = controls.as_slice() else {
            return false;
        };
        let spot = view.spot(button);
        if spot.click_point().is_some() {
            return true;
        }
        let Some((container, delta)) = scroll_into_view_plan(&spot) else {
            return false;
        };
        let Some(scroller) = container.handle else {
            return false;
        };
        scroller.scroll(0.0, delta.clamp(-120.0, 120.0));
        pump(60);
    }
    false
}

fn stop_one_search(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    if !ctx.expect(reveal_pick_row(ctx), "color-picker-visible", "the Pick Color row is clipped") {
        return false;
    }
    let physics = ui.global::<PhysicscolorModel>();
    physics.invoke_pick_solve(slint::Color::from_rgb_u8(255, 0, 255));
    let view = ctx.app.main_view();
    let controls = Control::named("Stop")
        .role(AccessibleRole::Button)
        .inside_component("PickSection")
        .find_all(&view);
    let [button] = controls.as_slice() else {
        return ctx.expect(false, "color-stop-button", "expected one enabled Stop in the picker row");
    };
    if !ctx.expect(
        physics.get_solving() && physics.get_can_stop() && view.spot(button).click_point().is_some(),
        "color-search-running",
        "the live search ended early or its Stop button is clipped",
    ) {
        return false;
    }
    // No pump between starting the genuine search and issuing Stop. A normal result cannot be
    // delivered on the UI thread in the middle of this interaction.
    let credit = Credit::pressed(&view.root, button).drives("PhysicscolorModel.stop_solve");
    button.invoke_accessible_default_action();
    let stopping = ctx.expect(
        physics.get_solving()
            && !physics.get_can_stop()
            && physics.get_solve_progress().starts_with("Stopping..."),
        "color-stop-admitted",
        "Stop did not ask the running solver for its closest recipe",
    );
    let ended = ctx.wait_for("the stopped color worker answers", WORKER, || !physics.get_solving());
    let note = physics.get_note_text();
    let matched = physics.get_match_text();
    let editor_is_open = ctx.app.main_view().root.query_descendants()
        .match_inherits("MaterialEditorDialog").find_first().is_some();
    let retired = ctx.expect(
        ended
            && !physics.get_can_stop()
            && physics.get_solve_progress().is_empty()
            && (matched.ends_with(" \u{b7} search stopped")
                || note == "The search was stopped before it found a recipe.")
            && editor_is_open,
        "color-search-stopped",
        format!(
            "worker ended {ended}, editor open {editor_is_open}, match {matched:?}, note {note:?}",
        ),
    );
    let observed = stopping && retired;
    credit.judge(observed);
    observed
}

/// The search of a closed editor ends: nothing stays solving, the progress line is empty, the
/// readout of the match does not change any more, and the next opening is not solving.
pub(super) fn closing_the_material_editor_ends_the_color_search(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let ruby = ChromophoreCatalogue::global()
        .hosts
        .iter()
        .position(|host| host.id == "corundum")
        .and_then(|index| i32::try_from(index).ok());
    let Some(ruby) = ruby else {
        ctx.expect(false, "host", "the catalog has no corundum host");
        return;
    };
    open_editor(&ui);
    let physics = ui.global::<PhysicscolorModel>();
    physics.set_show_physics_section(true);
    physics.invoke_host_selected(ruby);
    physics.invoke_set_mode(true, 0);
    pump(200);
    physics.set_search_budget("0".into());
    physics.set_search_max_elements(8);
    if !stop_one_search(ctx, &ui) {
        return;
    }
    physics.invoke_pick_solve(slint::Color::from_rgb_u8(0, 255, 255));
    if !ctx.expect(physics.get_solving(), "searching", "no search runs") {
        return;
    }
    let pressed = press(ctx, "Cancel") && press(ctx, "Discard");
    if !ctx.expect(pressed, "closed", "the editor offered no Cancel and Discard") {
        return;
    }
    ctx.expect(
        !physics.get_solving() && physics.get_solve_progress().is_empty(),
        "search-ended",
        "the search goes on after the editor closed",
    );
    let shown = physics.get_match_text();
    let kept = crate::support::stays("the match readout stays", Duration::from_secs(1), || {
        physics.get_match_text() == shown
    });
    ctx.expect(kept.is_ok(), "no-late-answer", "an answer landed after closing");
    open_editor(&ui);
    ctx.expect(
        !physics.get_solving(),
        "reopened-idle",
        "the next opening is solving",
    );
    ctx.check_health("closing the material editor ends the color search");
}
