//! Scenarios: what the header and the banner of the library list say in the real window.

use super::{ensure_library_open, list_len, nudge_layout};
use crate::support::{Ctx, app::pump, library_designs};
use pleochroma_cut::{BatchModel, LibraryModel, MainWindow, harness_support};
use slint::ComponentHandle;
use std::{path::PathBuf, time::Duration};

/// How long an import or a list refresh may take.
const BOUND: Duration = Duration::from_secs(60);

const SCHEDULE: &str = "GemCad 5.0\ng 96 0.0\ny 6 y\nI 1.72\nH Harness Banner\n\
    a -41.000000 0.64991234 92 n 1 84 76 68 60\na 41.000000 0.5 92 n T\n";

/// The label of the main window that starts with `start`.
fn label_from(ctx: &Ctx<'_>, start: &str) -> Option<String> {
    ctx.app
        .main_view()
        .labels()
        .into_iter()
        .find(|label| label.starts_with(start))
}

/// The header of the list counts a library of two designs, and a search without a match says so.
pub(super) fn the_library_header_counts_in_the_window(ctx: &mut Ctx<'_>) {
    let designs = library_designs();
    if !ctx.relaunch_with_library(&designs[..2]) {
        return;
    }
    ensure_library_open(ctx);
    nudge_layout(ctx.app);
    let header = label_from(ctx, "Library (");
    ctx.expect(
        header.as_deref() == Some("Library (2 of 2)"),
        "library-header",
        format!("the header reads {header:?}"),
    );
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    library.set_search_text("qqqqqqqq".into());
    library.invoke_search_changed("qqqqqqqq".into());
    if !ctx.wait_for("a search without a match empties the list", BOUND, || {
        list_len(&ui) == 0
    }) {
        return;
    }
    ensure_library_open(ctx);
    nudge_layout(ctx.app);
    ctx.expect(
        ctx.app.main_view().has("No designs found"),
        "library-empty-text",
        "the empty list does not say \"No designs found\"",
    );
}

/// A folder of the scratch directory holding two designs.
fn two_designs(ctx: &Ctx<'_>) -> Option<PathBuf> {
    let dir = ctx.scratch_file("banner_pick");
    std::fs::create_dir_all(&dir).ok()?;
    let other = SCHEDULE.replace("84 76 68 60", "84 76 68 12");
    std::fs::write(dir.join("first.asc"), SCHEDULE).ok()?;
    std::fs::write(dir.join("second.asc"), other).ok()?;
    Some(dir)
}

fn import(ui: &MainWindow, dir: PathBuf) {
    harness_support::queue_picker_path(dir);
    ui.global::<LibraryModel>().invoke_pick_asc_folder(false);
}

/// An import of two files limits the list to them, and the banner counts them.
pub(super) fn the_filter_banner_counts_in_words_in_the_window(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let Some(dir) = two_designs(ctx) else {
        ctx.expect(false, "banner-folder", "the folder could not be written");
        return;
    };
    let ui = ctx.app.ui().clone_strong();
    import(&ui, dir);
    let batch = ui.global::<BatchModel>();
    if !ctx.wait_for("the import ends with its preview offer", BOUND, || {
        batch.get_preview_visible() && !ui.global::<LibraryModel>().get_is_busy()
    }) {
        return;
    }
    batch.invoke_preview_dismiss_offer();
    pump(500);
    ensure_library_open(ctx);
    nudge_layout(ctx.app);
    let banner = label_from(ctx, "Showing ");
    ctx.expect(
        banner.as_deref() == Some("Showing 2 designs you just imported."),
        "filter-banner",
        format!("the banner reads {banner:?}"),
    );
}
