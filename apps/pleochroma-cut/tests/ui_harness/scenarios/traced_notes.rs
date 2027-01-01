//! Scenario: the Ray-Traced notice goes the whole way to the window.
//!
//! The design's material, the real render loop and the note chip. A harness run traces nothing,
//! but the loop still makes its notes.

use super::{
    Scenario,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
};
use crate::support::Ctx;
use pleochroma_cut::{EditorModel, MainWindow, SolidPreviewModel};
use slint::ComponentHandle;
use std::time::Duration;
use uiprobe::view::WindowView;

/// The chip's label for a doubly refractive stone.
const NOTICE: &str = "Note: Ray-Traced leaves out double refraction. Path-Traced shows it.";
/// The general caveat of the status line, which steps back for a note.
const CAVEAT: &str = "Ray-Traced: approximate color and frost.";
const WAIT: Duration = Duration::from_secs(60);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "the_ray_traced_notice_reaches_the_window",
        seed: existing_install,
        run: notice,
    }]
}

fn has(ui: &MainWindow, label: &str) -> bool {
    WindowView::of("MainWindow", ui).has(label)
}

/// Sets the material and waits for the solve it starts.
fn use_material(ctx: &mut Ctx<'_>, ui: &MainWindow, name: &str) {
    let editor = ui.global::<EditorModel>();
    editor.invoke_set_material_from_guess(name.into());
    ctx.wait_for("the solve after the material change ends", WAIT, || {
        !editor.get_solve_running()
    });
}

/// The notice shows in the Ray-Traced views and only there, and the general caveat gives way
/// to it.
fn notice(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for("the new design's first solve ends", WAIT, || {
        !editor.get_solve_running()
    });
    use_material(ctx, &ui, "Quartz");
    for (mode, wanted) in [(4, true), (1, false), (5, true), (0, false), (4, true)] {
        ui.global::<SolidPreviewModel>().set_view_mode(mode);
        let step = format!("view mode {mode}: the notice is shown: {wanted}");
        ctx.wait_for(&step, WAIT, || has(&ui, NOTICE) == wanted);
    }
    ctx.expect(
        !has(&ui, CAVEAT),
        "traced-note",
        "the general caveat is drawn beside the notice",
    );

    use_material(ctx, &ui, "Diamond");
    ctx.wait_for("the notice goes for a clear stone", WAIT, || {
        !has(&ui, NOTICE)
    });
    ctx.wait_for("the general caveat is back", WAIT, || has(&ui, CAVEAT));
    ctx.check_health("the Ray-Traced notice");
}
