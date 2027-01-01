//! What adopting a planned stone does to the editor's render.
//!
//! `gui::editor::callbacks::tier_actions::planned_stone::apply_pending` applies the design's
//! material, girdle width and planned preform as ONE undoable design edit.
//! The editor's render is asked for first ([`prepare_render`]), then the material is written on
//! a worker. Only when the design took the edit is the new "<plan> - <design> color" material
//! put into the material list and the render pointed at it ([`RenderTarget::point_at`]). A
//! refused edit changes neither.
//!
//! The planner's two actions ("Use Color" and "Open in Editor", `gui::rough_plan`) stage the color
//! with `preview::stage_adopt`, which writes nothing, and load the design it was computed for into
//! the editor; `planned_stone` writes the material after the design landed and then comes here. The
//! main window registers its render context here when it is built ([`register_render_context`]).

use crate::bridge::render_thread::RenderContext;
use std::sync::{Arc, Mutex};

crate::gui::window_local::window_local! {
    /// The main window's render context, once the window is built.
    static RENDER_CONTEXT: Option<Arc<Mutex<RenderContext>>>, holds: Option::is_some;
}

/// The sentence a forced failure of the color setup gives (UI harness only).
#[cfg(feature = "ui-harness")]
pub const FORCED_FAILURE: &str =
    "The color of this stone could not be set up (forced by the harness).";

/// Remembers the main window's render context (called when the window is built).
pub fn register_render_context(render_ctx: &Arc<Mutex<RenderContext>>) {
    RENDER_CONTEXT.set(Some(Arc::clone(render_ctx)));
}

/// The editor's render, found before anything is changed (see [`prepare_render`]).
pub struct RenderTarget {
    /// The main window's render context.
    render_ctx: Arc<Mutex<RenderContext>>,
}

/// Finds the render an adopted material will be shown on. It changes nothing.
///
/// # Errors
///
/// A sentence when the editor is not ready (no render context registered).
pub fn prepare_render() -> Result<RenderTarget, String> {
    #[cfg(feature = "ui-harness")]
    if crate::harness_support::color_setup_forced_to_fail() {
        return Err(FORCED_FAILURE.to_owned());
    }
    let render_ctx = RENDER_CONTEXT.with(Clone::clone)
        .ok_or_else(|| "The editor is not ready yet.".to_owned())?;
    Ok(RenderTarget { render_ctx })
}

impl RenderTarget {
    /// Points the render at the adopted material `material_name`.
    ///
    /// The render context traces the material by name, like "Save and apply" in the material
    /// editor, so the caller has published the custom-material list that holds it first. It
    /// reads no library, starts no preview and edits no design.
    pub fn point_at(&self, material_name: &str) {
        let mut ctx = RenderContext::lock(&self.render_ctx);
        material_name.clone_into(&mut ctx.material_name);
        // `material_override` would win over the name just written; naming a real material by
        // hand is also the way out of a refusal (as in the material editor's apply).
        ctx.material_override = None;
        ctx.material_unresolved = None;
        ctx.dirty = true;
    }
}
