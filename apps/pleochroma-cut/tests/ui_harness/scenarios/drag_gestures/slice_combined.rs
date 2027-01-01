//! Scenario: a facet drawn with the Slice tool in the combined view, where the render does not
//! have it until it is kept.

use super::{Scenario, design, move_to, press_at, release_at, stroke};
use crate::scenarios::tune_identity::small_trace_seed;
use crate::support::{Ctx, app::pump, settle_solid_view};
use pleochroma_cut::{MainWindow, ManipulateModel, SolidPreviewModel, ViewportModel, harness_support};
use slint::{ComponentHandle, platform::Key};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The line that says what the render lacks.
const LACKS: &str = "The render does not have the new facet yet. Keep it to render it.";
/// The view mode of Solid with Path-Traced.
const COMBINED: i32 = 2;
/// How long a step may take.
const BOUND: Duration = Duration::from_secs(30);

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "a_slice_in_the_combined_view",
        seed: small_trace_seed,
        run: slice_in_the_combined_view,
    }]
}

/// Whether the line about the missing facet is on screen.
fn line_shows(ctx: &Ctx<'_>) -> bool {
    ctx.app
        .main_view()
        .root
        .query_descendants()
        .match_accessible_role(AccessibleRole::Text)
        .find_all()
        .iter()
        .any(|text| text.accessible_label().is_some_and(|label| label.as_str() == LACKS))
}

/// Draws a line across the upper part of the stone.
fn draw_the_line(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let view = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("SolidViewportView")
        .find_first();
    let Some(view) = view else {
        return ctx.expect(false, "slice-viewport", "no viewport on screen");
    };
    let (at, size) = (view.absolute_position(), view.size());
    let model = ui.global::<ManipulateModel>();
    model.set_slice_mode(true);
    model.invoke_slice_toggled();
    pump(600);
    let Some((min_x, min_y, max_x, max_y)) = harness_support::solid_stone_bounds(ui) else {
        return ctx.expect(false, "slice-stone", "the stone has no bounds on screen");
    };
    let y = 0.32_f32.mul_add(max_y - min_y, at.y + min_y);
    let from = at.x + (max_x + 24.0).min(size.width - 4.0);
    let to = at.x + (min_x - 24.0).max(4.0);
    press_at(ui, from, y);
    move_to(ui, to, y);
    release_at(ui, to, y);
    ctx.wait_for("the line makes a facet", BOUND, || {
        model.get_provisional_active()
    })
}

/// Fails when the provisional facet is taken for a match, when no line says what the render
/// lacks, or when the line stays after the facet is discarded.
fn slice_in_the_combined_view(ctx: &mut Ctx<'_>) {
    let _trace = harness_support::allow_small_cpu_viewport_trace();
    if !design(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let preview = ui.global::<SolidPreviewModel>();
    let viewport = ui.global::<ViewportModel>();
    let previous = harness_support::render_generation();
    preview.set_view_mode(COMBINED);
    if !ctx.wait_for("the current editor beauty frame has eight samples", BOUND, || {
        viewport.get_view_owner() == 1
            && viewport.get_has_render()
            && viewport.get_render_samples_target() == 8
            && viewport.get_render_samples_done() == 8
            && harness_support::render_generation() > previous
            && harness_support::traced_picture_current()
            && preview.get_trace_matches_solid()
    }) {
        ctx.expect(
            false,
            "slice-combined-beauty",
            format!("samples {}/{}, stage {:?}, refusal {:?}, scenes {:?}",
                viewport.get_render_samples_done(),
                viewport.get_render_samples_target(),
                viewport.get_render_progress_stage(),
                viewport.get_trace_refusal(),
                harness_support::picture_scenes(),
            ),
        );
        return;
    }
    let settled = settle_solid_view(&ui);
    if !ctx.expect(
        settled.is_ok(),
        "slice-combined-settled",
        format!("the combined view did not settle: {settled:?}"),
    ) || !draw_the_line(ctx, &ui)
    {
        return;
    }
    let sliced = ctx.wait_for("the sliced frame lands beside the original render", BOUND, || {
        viewport.get_has_render() && preview.get_shows_provisional() && !preview.get_trace_matches_solid()
    });
    pump(300);
    let shown = line_shows(ctx);
    ctx.expect(sliced && shown, "slice-combined-line", "no line names the missing facet beside the original render");

    stroke(ui.window(), Key::Escape);
    ctx.wait_for("Escape discards the facet", BOUND, || {
        viewport.get_has_render() && !preview.get_shows_provisional() && preview.get_trace_matches_solid()
    });
    pump(300);
    let shown = line_shows(ctx);
    ctx.expect(!shown, "slice-combined-line-gone", "the line outlasts the facet");
    ctx.check_health("a slice in the combined view");
}
