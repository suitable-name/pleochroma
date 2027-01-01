//! A preview started in the Paths window names the path in the main picture.

use super::{PAGE_WAIT, open_staged, pop_out};
use crate::support::{Ctx, SecondaryWindow, app::pump, driving, effects::Credit};
use pleochroma_cut::{PathsModel, SolidPreviewModel, harness_routes::control::Control};
use slint::ComponentHandle;

const LABEL: &str = "Preview: Culet facets";

fn press_preview(ctx: &mut Ctx<'_>, name: &str) -> Option<Credit> {
    driving::press(
        ctx.app,
        Control::named(name).in_window(SecondaryWindow::Paths),
    )
    .inspect_err(|why| {
        ctx.expect(false, "paths-window-preview-control", why.clone());
    })
    .ok()
}

pub(super) fn a_window_preview_names_the_path_in_the_main_picture(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 1) else {
        return;
    };
    let solid = ui.global::<SolidPreviewModel>();
    solid.set_view_mode(0);
    if pop_out(ctx, &ui).is_none() {
        return;
    }
    let paths = ui.global::<PathsModel>();
    let view = ctx.app.main_view();
    if !ctx.expect(
        paths.get_preview_label().is_empty() && !view.has(LABEL),
        "paths-window-preview-before",
        "the main picture shows a preview label before a preview starts",
    ) {
        return;
    }
    let Some(started) = press_preview(ctx, "Preview Culet facets") else {
        return;
    };
    let named = || {
        paths.get_preview_shown() && paths.get_preview_label().as_str() == LABEL && view.has(LABEL)
    };
    let drawn = ctx.wait_for("the preview in the main picture has its title", PAGE_WAIT, named);
    started.judge(drawn);
    if !drawn {
        return;
    }

    solid.set_view_mode(1);
    pump(200);
    let hidden = ctx.wait_for("the traced picture has no preview label", PAGE_WAIT, || {
        paths.get_previewed() == 0
            && !paths.get_preview_shown()
            && paths.get_preview_label().is_empty()
            && !view.has(LABEL)
    });
    solid.set_view_mode(0);
    if !hidden
        || !ctx.wait_for("the preview is named again in the Solid picture", PAGE_WAIT, named)
    {
        return;
    }
    let Some(ended) = press_preview(ctx, "Previewing Culet facets") else {
        return;
    };
    let cleared = ctx.wait_for("the preview ends and the title clears", PAGE_WAIT, || {
        paths.get_previewed() < 0 && paths.get_preview_label().is_empty() && !view.has(LABEL)
    });
    ended.judge(cleared);
    ctx.check_health("the main picture's Paths preview label");
}
