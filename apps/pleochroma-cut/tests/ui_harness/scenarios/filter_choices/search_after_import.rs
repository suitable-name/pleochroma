//! The real keyboard search after a temporary import filter.

use super::{LIBRARY_BOUND, ensure_library_open, only_gear};
use crate::support::{Ctx, app::wait_until, driving, effects::Credit};
use pleochroma_cut::{BatchModel, LibraryModel, MainWindow, harness_routes::control::Control, harness_support};
use slint::{ComponentHandle, Model};
use uiprobe::{AccessibleRole, view::WindowView};

/// A real search change leaves the temporary import view and keeps the selected gear.
pub(super) fn search_after_import(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let batch = ui.global::<BatchModel>();
    if batch.get_preview_visible() && batch.get_preview_confirming() && batch.get_preview_offer_from_import() {
        let skip = Control::named("Skip").inside_component("PreviewBatchDialog");
        let credit = match driving::pointer_press(ctx.app, skip) {
            Ok(credit) => credit,
            Err(why) => return ctx.expect(false, "gear-import-preview-offer", why),
        };
        let closed = !batch.get_preview_visible() && !batch.get_preview_confirming();
        credit.judge(closed);
        if !ctx.expect(closed, "gear-import-preview-offer", "the import's preview offer stayed open") {
            return false;
        }
    }
    ensure_library_open(ctx);
    let library = ui.global::<LibraryModel>();
    if !ctx.expect(library.get_search_text().is_empty(), "library-search", "the import should leave the search text empty") {
        return false;
    }
    ctx.press("Ctrl+F");
    let focused = |view: &WindowView| {
        view.root.query_descendants().match_accessible_role(AccessibleRole::TextInput)
            .match_accessible_label("Search the Library").find_first()
            .filter(|field| harness_support::focus_is_in(ui.window(), field))
    };
    if !wait_until(LIBRARY_BOUND, || focused(&ctx.app.main_view()).is_some()) {
        return ctx.expect(false, "library-search-focus", format!("focus {:?}, question open {}, dialog {:?}",
            harness_support::focus_path(ui.window()), ui.get_question_open(), ui.get_open_dialog()));
    }
    let view = ctx.app.main_view();
    let Some(field) = focused(&view) else {
        return ctx.expect(false, "library-search", "the search field lost focus before typing");
    };
    let typed = Credit::touched(&view.root, &field);
    driving::type_text(ui.window(), "Gear");
    let filtered = ctx.wait_for("the search clears the import restriction and still matches gear 96", LIBRARY_BOUND, || {
        library.get_search_text() == "Gear"
            && library.get_recent_import_filter().row_count() == 0
            && library.get_selected_gear_index() == 2
            && only_gear(&library, "96")
    });
    typed.drives("LibraryModel.search_changed").judge(filtered);
    filtered
}
