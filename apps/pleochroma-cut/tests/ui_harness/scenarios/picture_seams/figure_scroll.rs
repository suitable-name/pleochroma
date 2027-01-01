//! Wheel input over the comparison's figures and its picture.

use super::{LONG_WORK, optimize_one_candidate, solved_template};
use crate::support::{Ctx, HarnessApp, app::pump, reach};
use pleochroma_cut::{
    CompareModel, EditorModel, MainWindow,
    harness_support::{self, CompareSurface, settled_compare_view},
};
use slint::{ComponentHandle, LogicalPosition, platform::WindowEvent};

/// The caption of the tilt averages at the default range.
const TILT_CAPTION: &str = "Tilt average to \u{b1}90\u{b0}";

/// Waits until the comparison pane shows its pictures and its tilt average.
fn comparison_at_rest(ctx: &mut Ctx<'_>, ui: &MainWindow, phase: &str) -> bool {
    let compare = ui.global::<CompareModel>();
    let settled = reach(phase, LONG_WORK, || {
        settled_compare_view(CompareSurface::Pane).is_ok()
            && !compare.get_tilt_running()
            && compare.get_tilt_done()
    });
    if let Err(why) = settled {
        return ctx.expect(
            false,
            "timeout",
            format!(
                "{why}. Picture {:?}, tilt running {}, tilt done {}, tilt progress {:.1}%",
                settled_compare_view(CompareSurface::Pane),
                compare.get_tilt_running(),
                compare.get_tilt_done(),
                compare.get_tilt_progress() * 100.0,
            ),
        );
    }
    true
}

fn tilt_caption_visible(app: &HarnessApp) -> bool {
    let view = app.main_view();
    view.by_label(TILT_CAPTION)
        .iter()
        .any(|element| view.spot(element).visible_rect().is_some_and(|rect| !rect.is_empty()))
}

/// Turns the wheel inside the clipped area of this exact scroller or picture.
fn wheel_on_compare(app: &HarnessApp, id: &str, at_edge: bool) -> bool {
    let view = app.main_view();
    let Some(rect) = view
        .root
        .query_descendants()
        .match_id(id)
        .find_first()
        .and_then(|handle| view.spot(&handle).visible_rect())
        .filter(|rect| !rect.is_empty())
    else {
        return false;
    };
    let (center_x, y) = rect.center();
    let x = if at_edge {
        rect.right() - 5.0_f32.min(rect.w / 2.0)
    } else {
        center_x
    };
    let position = LogicalPosition::new(x, y);
    let window = app.ui().window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerScrolled {
        position,
        delta_x: 0.0,
        delta_y: -100.0,
    });
    true
}

fn scroll_tilt_into_view(ctx: &mut Ctx<'_>) -> bool {
    if !ctx.expect(
        !tilt_caption_visible(ctx.app),
        "tilt-rows-need-scrolling",
        "the tilt caption already shows before a wheel event",
    ) {
        return false;
    }
    let before = settled_compare_view(CompareSurface::Pane);
    let mut turned_over_figures = false;
    for _ in 0..40 {
        let mut turned = false;
        for (id, figures) in [
            ("OptimizerComparePane::comparison-scroll", false),
            ("CompareMetricsStrip::narrow-scroll", true),
            ("CompareMetricsStrip::wide-scroll", true),
        ] {
            if !wheel_on_compare(ctx.app, id, true) {
                continue;
            }
            turned = true;
            turned_over_figures |= figures;
            pump(60);
            let after = settled_compare_view(CompareSurface::Pane);
            if !ctx.expect(
                after == before,
                "figures-wheel",
                format!("figure scroll changed the settled comparison from {before:?} to {after:?}"),
            ) {
                return false;
            }
            if turned_over_figures && tilt_caption_visible(ctx.app) {
                return true;
            }
        }
        if !ctx.expect(turned, "figures-wheel", "no comparison scroller was visible") {
            return false;
        }
    }
    ctx.expect(
        false,
        "tilt-rows-reached",
        format!(
            "after scrolling, tilt caption visible {}, wheel dispatched over the figures {turned_over_figures}",
            tilt_caption_visible(ctx.app),
        ),
    )
}

/// The wheel over the figures of the Optimize comparison is no camera move, the wheel over its
/// picture is one.
pub(super) fn scrolled_comparison(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    if !optimize_one_candidate(ctx, &ui, LONG_WORK) {
        return;
    }
    let compare = ui.global::<CompareModel>();
    compare.invoke_open_optimize();
    pump(300);
    if !ctx.expect(
        compare.get_optimizer_inline_open(),
        "optimize-compare-opens",
        "the Optimize comparison did not open",
    ) {
        return;
    }
    ctx.app.set_size(640, 480);
    editor.invoke_request_pane(0);
    pump(300);
    if !comparison_at_rest(ctx, &ui, "the short comparison and its tilt average settle")
        || !scroll_tilt_into_view(ctx)
    {
        return;
    }
    ctx.app.set_size(1920, 1152);
    pump(300);
    if !comparison_at_rest(ctx, &ui, "the enlarged comparison settles") {
        return;
    }
    let before = settled_compare_view(CompareSurface::Pane);
    if !ctx.expect(
        wheel_on_compare(ctx.app, "CompareView::image-area", false),
        "compare-pane",
        "the comparison picture is not visible",
    ) {
        return;
    }
    let zoomed = harness_support::comparison_unsettled();
    ctx.expect(
        zoomed.is_some(),
        "picture-wheel",
        "the wheel over the picture did not request another view",
    );
    if comparison_at_rest(ctx, &ui, "the zoomed comparison settles") {
        let after = settled_compare_view(CompareSurface::Pane);
        ctx.expect(
            matches!((&before, &after), (Ok(before), Ok(after))
                if before.session == after.session && before.pose != after.pose
                    && before.generation != after.generation),
            "picture-wheel",
            format!("the comparison camera did not move from {before:?} to {after:?}"),
        );
    }
}
