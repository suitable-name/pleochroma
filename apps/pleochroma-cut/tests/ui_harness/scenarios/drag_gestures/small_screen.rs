//! The whole window on a small screen: the narrow layout is shown, never stored, and a layout
//! the cutter chose stays as it is.

use super::first_start::{let_the_writer_finish, stored_flag, stored_number};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{EditorModel, MainWindow, harness_support};
use slint::ComponentHandle;

/// A window height below the limit of the small-screen layout.
const SMALL_HEIGHT: f32 = 780.0;
/// The dock width of the small-screen layout.
const NARROW_DOCK: f32 = 600.0;
/// The dock width of a fresh profile.
const DEFAULT_DOCK: f32 = 640.0;
/// The inspector height of a first start.
const FIRST_HEIGHT: f32 = 380.0;

/// The inspector fold, the dock width and the inspector height the window shows.
fn shown(ui: &MainWindow) -> (bool, f32, f32) {
    let editor = ui.global::<EditorModel>();
    (
        editor.get_inspector_collapsed(),
        editor.get_dock_width(),
        editor.get_inspector_height(),
    )
}

fn near(value: f32, expected: f32) -> bool {
    (value - expected).abs() < 0.5
}

pub(super) fn a_layout_of_the_cutter_is_kept_on_a_small_screen(ctx: &mut Ctx<'_>) {
    let (collapsed, width, _) = {
        let ui = ctx.app.ui();
        harness_support::small_screen_layout(ui, false, SMALL_HEIGHT);
        pump(300);
        shown(ui)
    };
    ctx.expect(
        collapsed && near(width, NARROW_DOCK),
        "small-screen-shown",
        format!("folded {collapsed}, the dock is {width} wide"),
    );
    let_the_writer_finish();
    let stored_width = stored_number("editor_dock_width");
    ctx.expect(
        !stored_flag("editor_layout_touched")
            && !stored_flag("editor_inspector_collapsed")
            && stored_width.is_none_or(|w| (w - f64::from(DEFAULT_DOCK)).abs() < 0.5),
        "small-screen-not-stored",
        format!("the file holds the width {stored_width:?}"),
    );

    if !ctx.restart("larger monitor", || Ok(())) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    pump(300);
    let (collapsed, width, height) = shown(&ui);
    ctx.expect(
        !collapsed && near(width, DEFAULT_DOCK) && near(height, FIRST_HEIGHT),
        "small-screen-next-start",
        format!("folded {collapsed}, the dock is {width} wide, the inspector {height} high"),
    );

    let before = shown(&ui);
    harness_support::small_screen_layout(&ui, true, SMALL_HEIGHT);
    pump(300);
    let after = shown(&ui);
    ctx.expect(
        after == before,
        "small-screen-chosen-layout",
        format!("a chosen layout changed from {before:?} to {after:?}"),
    );
    ctx.check_health("small-screen layout");
}
