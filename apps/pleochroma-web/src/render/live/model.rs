//! What the live view pushes into the render model.

use crate::{AppModel, RenderModel, app::Ctx, render::rgba_image};
use slint::ComponentHandle;

pub(super) fn set_frame(ctx: &Ctx, width: u32, height: u32, rgba: &[u8]) {
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<RenderModel>();
        model.set_frame(rgba_image(width, height, rgba));
        model.set_has_frame(true);
    }
}

pub(super) fn clear_frame(ctx: &Ctx) {
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<RenderModel>();
        model.set_frame(slint::Image::default());
        model.set_has_frame(false);
        model.set_progress_text(slint::SharedString::new());
    }
}

pub(super) fn set_overlay(ctx: &Ctx, text: &str) {
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<RenderModel>().set_overlay_text(text.into());
    }
}

pub(super) fn set_backend(ctx: &Ctx, text: &str) {
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<AppModel>().set_backend_text(text.into());
    }
}
