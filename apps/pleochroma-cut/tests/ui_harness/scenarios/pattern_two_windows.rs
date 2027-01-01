//! Scenario: two main windows each open the Color Pattern editor, and each window's callbacks
//! reach its own editor (with an editor in thread-locals the window that opened
//! last owned them all).
//!
//! GAP: the second main window is a bare `MainWindow` on the first one's vault and render context
//! (`harness_support::PatternSide::second`), not a fully wired app window: the app keeps other
//! per-process state (the library, the render thread) that supports one wired window only. What
//! the scenario proves is that the editor state is per window.
//!
//! A second scenario opens the real Color Pattern window from the Material Editor, which then
//! names that window as what holds it.

use super::{Scenario, existing_install, pattern_presets::restart_seeded};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    effects::Credit,
    material_editor,
};
use pleochroma_cut::{
    ColorPatternModel, ViewportModel, Zoning,
    harness_support::{self, PatternSide},
};
use slint::ComponentHandle;
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The patterned material of the held editor scenario.
const HELD_MELON: &str = "Harness Melon";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "color_pattern_two_main_windows",
            seed: existing_install,
            run: color_pattern_two_main_windows,
        },
        Scenario {
            name: "an_open_pattern_window_is_named",
            seed: existing_install,
            run: an_open_pattern_window_is_named,
        },
    ]
}

/// Whether the X, Cancel and Delete of the Material Editor are off with `sentence`.
fn held_with(ctx: &Ctx<'_>, sentence: &str) -> bool {
    let controls = ctx.app.main_view().controls();
    [
        "Close the material editor. It asks first if there are unsaved edits.",
        "Cancel",
        "Delete",
    ]
    .into_iter()
    .all(|label| {
        controls
            .iter()
            .rev()
            .find(|control| control.role == AccessibleRole::Button && control.label == label)
            .is_some_and(|control| {
                !control.enabled
                    && control
                        .handle
                        .accessible_description()
                        .is_some_and(|said| said.as_str() == sentence)
            })
    })
}

/// Fails if the editor's close buttons are live, or say nothing, while its pattern window is
/// open, or if Escape does not close the editor afterwards.
fn an_open_pattern_window_is_named(ctx: &mut Ctx<'_>) {
    if !restart_seeded(ctx, || harness_support::seed_patterned_material(HELD_MELON)) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let viewport = ui.global::<ViewportModel>();
    let opened = material_editor::open_on(&ui, HELD_MELON);
    if !ctx.expect(opened, "held-editor-setup", "the Material Editor did not open") {
        return;
    }
    pump(100);
    viewport.invoke_material_name_edited(HELD_MELON.into());
    pump(200);
    ui.global::<Zoning>().invoke_edit_pattern();
    let shown = wait_until(Duration::from_secs(20), || {
        harness_support::color_pattern_window().is_some()
    });
    pump(500);
    let Some(window) = harness_support::color_pattern_window().filter(|_| shown) else {
        ctx.expect(false, "held-editor-window", "the Color Pattern window did not open");
        return;
    };
    ctx.expect(
        held_with(ctx, "Close the Color Pattern window first."),
        "held-editor-pattern",
        "the buttons do not name the open pattern window",
    );
    ctx.press("Escape");
    pump(300);
    ctx.expect(
        viewport.get_material_editor_open(),
        "held-editor-escape",
        "Escape closed the editor under its pattern window",
    );
    window.global::<ColorPatternModel>().invoke_cancel();
    let closed = wait_until(Duration::from_secs(10), || {
        harness_support::color_pattern_window().is_none()
    });
    pump(500);
    ctx.expect(closed, "held-editor-closes", "the pattern window stayed open");
    ctx.press("Escape");
    pump(300);
    ctx.expect(
        !viewport.get_material_editor_open(),
        "held-editor-freed",
        "Escape does not close the editor after the pattern window closed",
    );
    ctx.check_health("Material Editor held by its pattern window");
}

fn color_pattern_two_main_windows(ctx: &mut Ctx<'_>) {
    let (Some(first), Some(second)) = (PatternSide::first(), PatternSide::second()) else {
        ctx.expect(
            false,
            "pattern-two-windows-sides",
            "the app's window or the second main window could not be set up",
        );
        return;
    };
    first.open();
    second.open();
    let opened = wait_until(Duration::from_secs(10), || {
        first.window().is_some() && second.window().is_some()
    });
    ctx.expect(
        opened,
        "pattern-two-windows-open",
        "each main window did not get its own Color Pattern window",
    );
    let (Some(first_window), Some(second_window)) = (first.window(), second.window()) else {
        return;
    };

    // Callbacks of one window reach its own editor: the slice position is per window.
    let credit = Credit::callback("ColorPatternModel.slice_changed");
    first_window
        .global::<ColorPatternModel>()
        .invoke_slice_changed(0.2);
    second_window
        .global::<ColorPatternModel>()
        .invoke_slice_changed(0.8);
    pump(300);
    let (a, b) = (
        first_window.global::<ColorPatternModel>().get_slice_pos(),
        second_window.global::<ColorPatternModel>().get_slice_pos(),
    );
    let own = (a - 0.2).abs() < 1e-3 && (b - 0.8).abs() < 1e-3;
    ctx.expect(
        own,
        "pattern-two-windows-callbacks",
        format!("the slice positions were {a} and {b}, not 0.2 and 0.8"),
    );
    credit.judge(own);

    // Closing one editor leaves the other open.
    first.close();
    pump(300);
    ctx.expect(
        first.window().is_none() && second.window().is_some(),
        "pattern-two-windows-close",
        "closing the first window's editor did not leave exactly the second open",
    );
    second.close();
    pump(300);
    ctx.check_health("Color Pattern in two main windows");
}
