//! The page's rows of a library design: what `library_item` writes into each field.

use super::super::{
    shared::{clear_current_detail_display, library_item, settle_rename_before},
    target::DetailRequest,
};
use crate::{LibraryModel, MainWindow, gui::index_list};
use slint::ComponentHandle;
use std::{cell::RefCell, rc::Rc};

#[test]
fn a_title_typed_for_one_design_is_stored_before_another_is_loaded() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let calls = Rc::new(RefCell::new(Vec::new()));
        let (sink, weak) = (Rc::clone(&calls), ui.as_weak());
        ui.global::<LibraryModel>()
            .on_rename_diagram(move |id, title| {
                let requested = weak.unwrap().global::<LibraryModel>().get_requested_entry_id();
                sink.borrow_mut().push((id, title.to_string(), requested));
            });
        let model = ui.global::<LibraryModel>();
        let type_title = |id: i32, text: &str| {
            model.set_requested_entry_id(5);
            model.set_current_detail(crate::DiagramDetailData {
                id: 5,
                title: "Old".into(),
                ..crate::DiagramDetailData::default()
            });
            model.set_renaming_id(id);
            model.set_rename_text(text.into());
            calls.borrow_mut().clear();
        };
        let stored = vec![(5, "New".to_owned(), 5)];
        let closed = || model.get_renaming_id() == -1 && model.get_rename_text().is_empty();

        for (renaming, text, asked, expected) in [
            (5, "New", 7, stored.clone()),
            (5, "New", 5, Vec::new()),
            (-1, "", 7, Vec::new()),
            (5, "", 7, Vec::new()),
            (5, "Old", 7, Vec::new()),
        ] {
            type_title(renaming, text);
            settle_rename_before(&ui, asked);
            assert_eq!(*calls.borrow(), expected, "{renaming} {text:?} {asked}");
            assert_eq!(closed(), asked != renaming, "{renaming} {text:?} {asked}");
        }

        type_title(5, "New");
        DetailRequest::begin(&ui, 5);
        assert!(calls.borrow().is_empty());
        assert_eq!((model.get_renaming_id(), model.get_requested_entry_id()), (5, 5));
        assert_eq!(model.get_rename_text(), "New");

        type_title(5, "New");
        DetailRequest::begin(&ui, 7);
        assert_eq!(*calls.borrow(), stored);
        assert_eq!(model.get_requested_entry_id(), 7);
        assert!(closed());

        type_title(5, "New");
        clear_current_detail_display(&ui);
        assert_eq!(*calls.borrow(), stored);
        assert_eq!(model.get_current_detail().id, -1);
        assert!(model.get_current_detail().title.is_empty());
        assert!(closed());
    });
}

#[test]
fn a_file_row_carries_its_attachment_id() {
    let row = super::super::shared::file_item(
        5_000_000_000,
        "a.asc",
        "https://example.com/a.asc",
        2048,
    );
    assert_eq!(
        row,
        crate::FileItem {
            id: "5000000000".into(),
            name: "a.asc".into(),
            url: "https://example.com/a.asc".into(),
            size_str: "2.0 KB".into(),
        }
    );
    for loader in [
        "src/gui/library/detail/local_load.rs",
        "src/gui/library/detail/remote_load.rs",
    ] {
        let code = pleochroma_cut_test_support::app_source::source(loader).code();
        assert!(!code.contains("FileItem {"), "{loader} builds a file row itself");
    }
}

#[test]
fn a_file_size_reads_in_a_fitting_unit() {
    use super::super::shared::{file_item, file_size_text};

    for (bytes, expected) in [
        (0, "0 bytes"),
        (1, "1 byte"),
        (812, "812 bytes"),
        (1023, "1023 bytes"),
        (1024, "1.0 KB"),
        (12_595, "12.3 KB"),
        (1_048_575, "1024.0 KB"),
        (1_048_576, "1.0 MB"),
        (26_214_400, "25.0 MB"),
    ] {
        assert_eq!(file_size_text(bytes), expected, "{bytes}");
    }
    assert_eq!(file_item(1, "a", "", 26_214_400).size_str.as_str(), "25.0 MB");
}

#[test]
fn every_writer_of_a_row_fills_the_list() {
    for (index, count) in [
        ("96-08-16", 3),
        ("0, 24, 48, 72", 4),
        ("3-9", 1),
        ("", 0),
    ] {
        let item = library_item(
            3,
            -1,
            "P4",
            ("4", "-41.0", index, "note", Some("CYL  30")),
        );
        assert_eq!(item.order_idx, 3, "{index}");
        assert_eq!(item.side, -1, "{index}");
        assert_eq!(item.code.as_str(), "P4", "{index}");
        assert_eq!(item.facet.as_str(), "4", "{index}");
        assert_eq!(item.angle.as_str(), "41.0", "{index}");
        assert_eq!(item.index_val.as_str(), index);
        assert_eq!(item.notes.as_str(), "note", "{index}");
        assert_eq!(item.second_line.as_str(), "CYL  30", "{index}");
        assert_eq!(index_list::texts(&item.index_list).len(), count, "{index}");
    }

    let table = library_item(0, 1, "T", ("T", "0.0", "Table", "", None));
    assert_eq!(table.second_line.as_str(), "");
    assert_eq!(index_list::texts(&table.index_list), ["Table"]);
}
