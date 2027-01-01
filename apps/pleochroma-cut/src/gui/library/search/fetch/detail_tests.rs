//! Tests of the reload of a detail pane that is older than the card of its design.

use super::{ListPage, detail_is_behind, show_page};
use crate::{DiagramItem, LibraryModel, MainWindow, gui::window_local};
use pleochroma_cut_ui_units::{Calls, on_ui_thread};
use slint::ComponentHandle;

/// The rows 1 and 2 at the revisions "r1" and "r2".
fn revised() -> Vec<DiagramItem> {
    [(1, "r1"), (2, "r2")]
        .map(|(id, revision)| DiagramItem {
            id,
            row_revision: revision.into(),
            ..DiagramItem::default()
        })
        .into()
}

#[test]
fn a_detail_older_than_its_card_is_reloaded_once() {
    let rows = revised();
    let none: &[DiagramItem] = &[];
    for (selected, requested, detail, listed, expected) in [
        (2, 2, "old", rows.as_slice(), true),
        (2, 2, "r2", rows.as_slice(), false),
        (-1, -1, "", rows.as_slice(), false),
        // The same design is loading again: its load is not started over.
        (2, 2, "", rows.as_slice(), false),
        (2, 3, "old", rows.as_slice(), false),
        (9, 9, "old", rows.as_slice(), false),
        (2, 2, "old", none, false),
    ] {
        assert_eq!(
            detail_is_behind(selected, requested, detail, listed),
            expected,
            "{selected} {requested} {detail:?} over {} rows",
            listed.len()
        );
    }
}

#[test]
fn a_page_with_a_newer_card_asks_for_the_detail_again() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<LibraryModel>();
        let calls: Calls<i32> = Calls::default();
        let sink = calls.sink();
        let weak = ui.as_weak();
        model.on_select_diagram(move |id| {
            sink(id);
            if let Some(ui) = weak.upgrade() {
                ui.global::<LibraryModel>().set_detail_revision("r2".into());
            }
        });
        model.set_selected_entry_id(2);
        model.set_requested_entry_id(2);
        model.set_detail_revision("old".into());
        let page = || ListPage {
            rows: revised(),
            matched: 2,
            excluded: 0,
        };

        show_page(&ui, page());
        assert_eq!(calls.take(), [2]);
        show_page(&ui, page());
        assert_eq!(calls.take(), [] as [i32; 0]);
        window_local::release_all();
    });
}
