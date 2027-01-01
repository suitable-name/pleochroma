//! The leave-the-page guard: while the design has unsaved changes, closing or reloading
//! the tab makes the browser ask first (`beforeunload`).
//!
//! The autosave (`super::persist`: `sessionStorage` for a reload, `IndexedDB` two seconds
//! after the last change for a restart) is a safety net, not a save: it can lag the last
//! edit, and the browser may evict it. A downloaded file is the only copy that is surely
//! kept, so the guard asks whenever the design is dirty, not only when closing. It applies
//! typed text first, so what is still in a field counts.

use super::{Ctx, diagnostics::console_warn};
use crate::platform::page;

/// Whether leaving would lose something: changes no save has captured, a refused text or a
/// filled form. `false` when the state happens to be borrowed (the event then asks nothing
/// rather than panicking).
fn has_unsaved_changes(ctx: &Ctx) -> bool {
    if ctx.state.try_borrow_mut().is_err() {
        return false;
    }
    // A refused text is still in its field.
    if !crate::editor::settle_typed(ctx) {
        return true;
    }
    let dirty = ctx
        .state
        .borrow()
        .design
        .as_ref()
        .is_some_and(|d| d.session.is_dirty());
    dirty || crate::editor::unsaved::form_waits(ctx)
}

/// Installs the `beforeunload` listener once, for the page's lifetime.
pub fn install(ctx: &Ctx) {
    let ctx = ctx.clone();
    let installed = page::on_unload(move || {
        has_unsaved_changes(&ctx).then_some("This design has unsaved changes.")
    });
    if installed.is_err() {
        console_warn("could not install the unsaved-changes guard");
    }
}
