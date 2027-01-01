//! The list's rows are brought up to date in place, and the cursor follows its design.

use super::*;
use crate::gui::{library::remote::retire_source, window_local};
use pleochroma_cut_ui_units::on_ui_thread;

fn row(id: i64) -> DiagramListRow {
    DiagramListRow {
        item: DiagramListItem {
            id,
            title: format!("T{id}"),
            url: format!("local://{id}"),
            design_id: None,
            shape: Some("Round".to_string()),
            index_gear: None,
            facets_count: None,
            designer_info: None,
            lw_ratio: None,
            refractive_index: None,
            volume: None,
            competition_diagram: None,
            ignored: false,
            updated_at: None,
            concave_tiers: 0,
        },
        ignored: false,
        planner_excluded: false,
        tags: Vec::new(),
    }
}

/// A thousand designs, the second tagged "keep".
fn thousand() -> Vec<DiagramListRow> {
    let mut rows: Vec<DiagramListRow> = (1..=1000).map(row).collect();
    rows[1].tags.push("keep".to_string());
    rows
}

fn items(rows: Vec<DiagramListRow>) -> Vec<DiagramItem> {
    rows.into_iter().map(row_to_item).collect()
}

/// Every field of a row, with the texts of its tags in place of their model.
fn plain(item: &DiagramItem) -> (DiagramItem, Vec<SharedString>) {
    let without_tags = DiagramItem {
        tags: ModelRc::default(),
        ..item.clone()
    };
    (without_tags, item.tags.iter().collect())
}

/// What `change` makes of the shown thousand, and the model before and after.
fn synced(
    change: impl Fn(&mut Vec<DiagramListRow>),
) -> (RowSync, ModelRc<DiagramItem>, ModelRc<SharedString>) {
    let shown = ModelRc::new(VecModel::from(items(thousand())));
    let tags = shown.row_data(1).expect("the second row").tags;
    let changed = || {
        let mut rows = thousand();
        change(&mut rows);
        items(rows)
    };
    let sync = show_rows(&shown, changed(), |_| panic!("the model stays"));
    let got: Vec<_> = shown.iter().map(|item| plain(&item)).collect();
    let wanted: Vec<_> = changed().iter().map(plain).collect();
    assert_eq!(got, wanted);
    (sync, shown, tags)
}

fn counts(written: usize, inserted: usize, removed: usize) -> RowSync {
    RowSync {
        written,
        inserted,
        removed,
        refilled: false,
    }
}

#[test]
fn one_changed_design_writes_one_row() {
    assert_eq!(synced(|_| ()).0, counts(0, 0, 0));
    assert_eq!(synced(|r| r[1].item.title = "Bravo II".into()).0, counts(1, 0, 0));
    assert_eq!(synced(|r| r[1].ignored = true).0, counts(1, 0, 0));
    assert_eq!(synced(|r| r[1].planner_excluded = true).0, counts(1, 0, 0));
    assert_eq!(synced(|r| r[1].item.updated_at = Some(5)).0, counts(1, 0, 0));

    let tag_changes: [fn(&mut Vec<DiagramListRow>); 3] = [
        |r| r[1].tags.push("new".into()),
        |r| r[1].tags = vec!["other".into()],
        |r| r[1].tags.clear(),
    ];
    for change in tag_changes {
        let (sync, shown, tags) = synced(change);
        assert_eq!(sync, counts(0, 0, 0));
        assert!(shown.row_data(1).expect("the second row").tags == tags, "the same model");
    }

    assert_eq!(synced(|r| drop(r.remove(4))).0, counts(0, 0, 1));
    assert_eq!(synced(|r| r.swap(9, 10)).0, counts(0, 1, 1));
    assert_eq!(synced(|r| r.insert(0, row(2000))).0, counts(0, 1, 0));
    assert_eq!(synced(|r| r[3].item.url = "local://other".into()).0, counts(0, 1, 1));
    assert!(synced(|r| *r = (2001..=3000).map(row).collect()).0.refilled);
}

#[test]
fn a_list_that_cannot_be_changed_is_replaced_once() {
    let mut replaced = None;
    let sync = show_rows(&ModelRc::default(), items(thousand()), |new| replaced = Some(new));
    assert!(sync.refilled);
    assert_eq!(replaced.expect("a new model").row_count(), 1000);
}

#[test]
fn a_page_moves_the_cursor_and_a_new_library_takes_it_away() {
    fn page(ids: &[i64]) -> ListPage {
        ListPage {
            rows: ids.iter().map(|&id| row_to_item(row(id))).collect(),
            matched: ids.len(),
            excluded: 0,
        }
    }
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<LibraryModel>();
        show_page(&ui, page(&[11, 12, 13]));
        let list = model.get_diagram_list();
        model.set_cursor_id(12);
        for (ids, cursor) in [(&[11, 13][..], 13), (&[11, 13], 13), (&[21, 22, 23], -1)] {
            show_page(&ui, page(ids));
            assert_eq!(model.get_cursor_id(), cursor, "{ids:?}");
            assert!(model.get_diagram_list() == list, "the model stays");
        }
        model.set_cursor_id(21);
        retire_source(&ui);
        assert_eq!(model.get_cursor_id(), -1);
        assert_eq!(model.get_diagram_list().row_count(), 0);
        assert!(model.get_diagram_list() == list, "the model stays");
        window_local::release_all();
    });
}
