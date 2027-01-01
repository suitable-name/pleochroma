//! The one way a gesture's hold on the view is changed.

use crate::{
    MainWindow,
    bridge::render_thread::{Holds, RenderContext, progress::set_camera_drag},
};
use std::sync::Mutex;

/// Changes one gesture's hold and tells the progress bar whether anything is still held.
pub(super) fn change(
    ui: &MainWindow,
    render_ctx: &Mutex<RenderContext>,
    edit: impl FnOnce(&mut Holds),
) {
    let held = {
        let mut ctx = RenderContext::lock(render_ctx);
        edit(&mut ctx.holds);
        ctx.holds.view_held()
    };
    set_camera_drag(ui, held);
}
