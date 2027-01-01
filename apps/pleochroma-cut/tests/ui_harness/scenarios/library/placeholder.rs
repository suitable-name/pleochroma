//! The two texts over the Design place while a design is on its way.

use crate::support::Ctx;
use pleochroma_cut::{LibraryModel, MainWindow};
use slint::{ComponentHandle as _, Model as _};

/// Selects the first design, which must not be the selected one, and reads the placeholder in
/// the same turn: the load lands only when the event loop turns.
pub(super) fn check(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let library = ui.global::<LibraryModel>();
    let Some(row) = library.get_diagram_list().row_data(0) else {
        ctx.expect(false, "library-placeholder", "the library list is empty");
        return;
    };
    library.invoke_select_diagram(row.id);
    let loading = library.get_detail_placeholder();
    library.set_detail_geometry_failed(true);
    let failed = library.get_detail_placeholder();
    ctx.expect(
        loading == "Loading design preview...",
        "library-placeholder",
        format!("on the way it reads {loading:?}"),
    );
    ctx.expect(
        failed == "No preview is available for the current selection.",
        "library-placeholder",
        format!("without a picture it reads {failed:?}"),
    );
}
