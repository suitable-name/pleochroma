use super::{
    InitialLibraryData, cancel_open_for_editing,
    choices::{self, FilterChoices, Filters},
    clear_recent_import_filter, land_loaded, load_filter_options_and_initial_list, loaded_line,
    ranges, reset_search_and_filter_ui_inputs, rest_then, show_library_size, show_loaded,
};
use crate::{
    LibraryModel, MainWindow,
    gui::{
        library::{
            search::{FetchedDiagramList, bump_search_seq, land_list},
            status::{self, StatusOwner},
        },
        window_local,
    },
    harness_support::refuse_next_thread,
};
use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_cut_ui_units::{on_ui_thread, pump};
use pleochroma_vault::{
    db::sqlite::Database,
    model::{
        damaged::{DamagedItem, DamagedRow},
        filter::AttributeRanges,
    },
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

#[test]
fn the_library_size_is_counted_where_it_changes() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window");
        let library = ui.global::<LibraryModel>();
        assert_eq!(library.get_total_count(), -1);
        show_library_size(&ui, &Ok(12));
        assert_eq!(library.get_total_count(), 12);
        let request = bump_search_seq(&ui);
        let page = FetchedDiagramList {
            rows: Vec::new(),
            matched_count: 3,
            excluded_for_missing_curves: 0,
            marks_lost: false,
        };
        land_list(&ui, &request, 0, Ok(page));
        assert_eq!(library.get_total_count(), 12);
        show_library_size(&ui, &Err("x".into()));
        assert_eq!(library.get_total_count(), 12);
        window_local::release_all();
    });
}

#[test]
fn an_empty_list_waits_for_the_load_of_the_library() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window");
        let library = ui.global::<LibraryModel>();
        let db = Arc::new(Mutex::new(
            Database::new(Some(":memory:")).expect("an in-memory library"),
        ));
        assert!(load_filter_options_and_initial_list(&ui, &db));
        assert!(library.get_searching());
        assert_eq!(library.get_list_status(), "");
        assert_eq!(library.get_bootstrap_status(), "Loading library...");

        let fault = refuse_next_thread("library-load");
        assert!(!load_filter_options_and_initial_list(&ui, &db));
        assert!(fault.reached());
        assert!(!library.get_searching());
        window_local::release_all();
    });
}

#[test]
fn a_filter_change_without_a_restriction_leaves_the_model_alone() {
    on_ui_thread(|| {
        type Clear = fn(&MainWindow);
        let ui = MainWindow::new().expect("the window");
        let library = ui.global::<LibraryModel>();
        let restrict = |ids: &[i32], label: &str| {
            library.set_recent_import_filter(ModelRc::new(VecModel::from(ids.to_vec())));
            library.set_id_filter_label(label.into());
        };
        let untouched = |clear: Clear| {
            let before = library.get_recent_import_filter();
            clear(&ui);
            assert_eq!(library.get_recent_import_filter(), before);
        };
        let emptied = |clear: Clear| {
            clear(&ui);
            assert_eq!(library.get_recent_import_filter().row_count(), 0);
            assert_eq!(library.get_id_filter_label(), "");
        };
        for clear in [
            clear_recent_import_filter as Clear,
            reset_search_and_filter_ui_inputs as Clear,
        ] {
            restrict(&[], "");
            untouched(clear);
            restrict(&[3, 5], "2 Imported Designs");
            emptied(clear);
        }
        restrict(&[], "x");
        emptied(clear_recent_import_filter);
    });
}

#[test]
fn the_docs_say_who_refreshes_and_who_restricts() {
    let helpers = pleochroma_rules::module_doc(include_str!("../local/helpers.rs"))
        .expect("the module doc of the helpers");
    assert!(
        helpers.contains("An export writes nothing to the library and does not."),
        "{helpers}"
    );
    let local = pleochroma_rules::module_doc(include_str!("../local/mod.rs"))
        .expect("the module doc of `local`");
    for doc in [&helpers, &local] {
        assert!(!doc.contains("all end with"), "{doc}");
        assert!(!doc.contains("after any write"), "{doc}");
    }
    for (text, item) in [
        (
            include_str!("../diagram_list.rs"),
            "fn clear_recent_import_filter(",
        ),
        (
            include_str!("../search/filters.rs"),
            "pub fn read_id_filter(",
        ),
    ] {
        let doc = pleochroma_rules::doc_block(text, item).expect("a doc");
        assert!(
            doc.contains("an import of several files or the Rough Planner sets"),
            "{doc}"
        );
    }
    for path in [
        "src/gui/library/local/export.rs",
        "src/gui/library/local/export_write.rs",
    ] {
        assert!(
            !source(path).code().contains("refresh_after_library_change"),
            "{path}"
        );
    }
}

fn ranges_up_to(volume: f64) -> AttributeRanges {
    AttributeRanges {
        ri: (1.5, 1.8),
        lw_ratio: (1.0, 2.0),
        volume: (1.0, volume),
        facets: (10, 90),
        left_out: vec![DamagedRow {
            entry_id: 5,
            item: DamagedItem::Value {
                column: "volume".to_owned(),
            },
        }],
    }
}

fn loaded(ranges: Option<AttributeRanges>, total_count: Result<usize, String>) -> InitialLibraryData {
    InitialLibraryData {
        choices: FilterChoices {
            shapes: Some(vec!["Oval".to_owned()]),
            gears: Some(vec!["96".to_owned()]),
            tags: Some(Vec::new()),
            ranges,
            designs: None,
        },
        total_count,
    }
}

#[test]
fn the_loaded_line_counts_designs() {
    for (count, expected) in [
        (Ok(0), "Library loaded: 0 designs."),
        (Ok(1), "Library loaded: 1 design."),
        (Ok(12), "Library loaded: 12 designs."),
        (
            Err("locked".to_owned()),
            "Library loaded, but its designs could not be counted.",
        ),
    ] {
        assert_eq!(loaded_line(&count), expected, "{count:?}");
    }
}

#[test]
fn the_start_up_line_follows_the_size_of_the_library() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window");
        let line = || status::get(&ui, StatusOwner::Bootstrap);

        show_library_size(&ui, &Ok(3000));
        assert_eq!(line(), "Library loaded: 3000 designs.");
        show_library_size(&ui, &Ok(1));
        assert_eq!(line(), "Library loaded: 1 design.");
        show_library_size(&ui, &Err("locked".into()));
        assert_eq!(
            line(),
            "Library loaded, but its designs could not be counted."
        );

        let counted = FilterChoices {
            designs: Some(12),
            ..FilterChoices::default()
        };
        let _ = choices::apply(&ui, &counted, Filters::Kept);
        assert_eq!(line(), "Library loaded: 12 designs.");
        let _ = choices::apply(&ui, &FilterChoices::default(), Filters::Kept);
        assert_eq!(line(), "Library loaded: 12 designs.");
    });
}

/// The end line comes whether or not a newer search owns the list; only a current load opens the
/// range filters again.
#[test]
fn a_finished_load_always_says_so() {
    on_ui_thread(|| {
        const NOTICE: &str =
            "Incomplete: 1 damaged row is left out (design 5, the volume value).";
        let ui = MainWindow::new().expect("the window");
        let library = ui.global::<LibraryModel>();
        let request = library.get_local_search_request();
        let end = "Library loaded: 5 designs.";

        for (is_current, filter_max) in [(false, 3.0), (true, 9.0)] {
            let unusable = ranges::apply(&ui, &ranges_up_to(9.0), Filters::Reset);
            assert!(unusable.is_empty(), "{unusable:?}");
            library.set_volume_filter_max(3.0);
            status::set(&ui, StatusOwner::Bootstrap, "Loading library...");
            let data = loaded(Some(ranges_up_to(9.0)), Ok(5));

            assert!(!show_loaded(&ui, &data, is_current));

            assert_eq!(library.get_bootstrap_status(), end, "{is_current}");
            assert_eq!(library.get_status_message(), format!("{end} {NOTICE}"));
            assert!(
                (library.get_volume_filter_max() - filter_max).abs() < f32::EPSILON,
                "{is_current}"
            );
        }

        let failed = loaded(Some(ranges_up_to(9.0)), Err("locked".into()));
        assert!(!show_loaded(&ui, &failed, true));
        assert_eq!(
            library.get_bootstrap_status(),
            "Library loaded, but its designs could not be counted."
        );
        assert_eq!(library.get_range_notice(), NOTICE);

        assert!(!show_loaded(&ui, &loaded(None, Ok(5)), true));
        assert_eq!(library.get_range_notice(), NOTICE);
        assert_eq!(library.get_local_search_request(), request);
    });
}

#[test]
fn a_load_says_when_a_chosen_filter_is_gone() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window");
        let library = ui.global::<LibraryModel>();
        let offered = FilterChoices {
            gears: Some(vec!["96".to_owned()]),
            ..FilterChoices::default()
        };
        let _ = choices::show(&ui, &offered, Filters::Reset);
        library.set_selected_gear_index(1);
        let data = InitialLibraryData {
            choices: FilterChoices {
                gears: Some(Vec::new()),
                ..FilterChoices::default()
            },
            total_count: Ok(0),
        };

        assert!(show_loaded(&ui, &data, false));
        assert_eq!(library.get_selected_gear_index(), 0);
        assert_eq!(
            ui.get_toast_message(),
            "No design has the gear 96 any more. The Gear filter is off again."
        );
        assert!(!show_loaded(&ui, &data, false));
    });
}

/// Notes the selected row when a rest opens it.
fn note(opened: &Rc<RefCell<Vec<i32>>>) -> impl FnOnce(&MainWindow) + 'static {
    let opened = Rc::clone(opened);
    move |ui: &MainWindow| {
        let selected = ui.global::<LibraryModel>().get_selected_entry_id();
        opened.borrow_mut().push(selected);
    }
}

#[test]
fn only_the_last_selected_row_opens_after_its_rest() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window");
        let library = ui.global::<LibraryModel>();
        let opened = Rc::new(RefCell::new(Vec::new()));

        library.set_selected_entry_id(1);
        rest_then(&ui, 1, note(&opened));
        pump(100);
        library.set_selected_entry_id(2);
        rest_then(&ui, 2, note(&opened));
        pump(249);
        assert!(opened.borrow().is_empty(), "{:?}", opened.borrow());
        pump(2);
        assert_eq!(*opened.borrow(), [2]);

        library.set_selected_entry_id(1);
        rest_then(&ui, 1, note(&opened));
        cancel_open_for_editing(&ui);
        pump(300);
        assert_eq!(*opened.borrow(), [2], "cancelled");

        rest_then(&ui, 1, note(&opened));
        library.set_selected_entry_id(3);
        pump(300);
        assert_eq!(*opened.borrow(), [2], "the selection moved on");

        library.set_selected_entry_id(1);
        rest_then(&ui, 1, note(&opened));
        drop(ui);
        pump(300);
        assert_eq!(*opened.borrow(), [2], "the window is gone");
    });
}

/// A finished start-up load with `gears` and five designs.
fn with_gears(gears: &[&str]) -> InitialLibraryData {
    InitialLibraryData {
        choices: FilterChoices {
            gears: Some(gears.iter().map(|&gear| gear.to_owned()).collect()),
            ..FilterChoices::default()
        },
        total_count: Ok(5),
    }
}

fn offered_gears(ui: &MainWindow) -> Vec<String> {
    ui.global::<LibraryModel>()
        .get_gear_options()
        .iter()
        .map(|gear| gear.to_string())
        .collect()
}

#[test]
fn a_late_start_up_load_leaves_the_other_library_alone() {
    on_ui_thread(|| {
        const END: &str = "Library loaded: 5 designs.";
        let ui = MainWindow::new().expect("the window");
        let library = ui.global::<LibraryModel>();
        let _ = choices::show(&ui, &with_gears(&["72"]).choices, Filters::Reset);
        status::set(&ui, StatusOwner::Bootstrap, "remote");

        let seq = bump_search_seq(&ui);
        library.set_source_epoch(library.get_source_epoch() + 1);
        assert!(!land_loaded(&ui, &seq, &with_gears(&["96"])));
        assert_eq!(offered_gears(&ui), ["All Gears", "72"]);
        assert_eq!(library.get_bootstrap_status(), "remote");

        let seq = bump_search_seq(&ui);
        let _newer = bump_search_seq(&ui);
        assert!(!land_loaded(&ui, &seq, &with_gears(&["96"])));
        assert_eq!(offered_gears(&ui), ["All Gears", "96"]);
        assert_eq!(library.get_bootstrap_status(), END);

        let seq = bump_search_seq(&ui);
        assert!(land_loaded(&ui, &seq, &with_gears(&["96"])));
        assert_eq!(offered_gears(&ui), ["All Gears", "96"]);
        assert_eq!(library.get_bootstrap_status(), END);

        library.set_selected_gear_index(1);
        let seq = bump_search_seq(&ui);
        let _newer = bump_search_seq(&ui);
        assert!(land_loaded(&ui, &seq, &with_gears(&["80"])));
        assert_eq!(library.get_selected_gear_index(), 0);
    });
}

#[test]
fn the_tests_of_the_library_measure_nothing_and_ignore_nothing() {
    let probe = concat!("perf_probe_", "refresh_after_library_change_cost");
    let scan = concat!(
        "the_filter_bounds_use_",
        "the_cast_helpers_and_no_thread_local"
    );
    for file in sources("src/gui/library", "rs") {
        let code = file.code();
        // The import probes are measurements of their own.
        if !file.path().ends_with("local/import/tests/perf.rs") {
            assert!(!code.contains("#[ignore"), "{}", file.path());
        }
        assert!(!code.contains(probe), "{}", file.path());
        assert!(!code.contains(scan), "{}", file.path());
    }

    // File, deletions, why the test needs them.
    let checked = [
        (
            "local/import/tests/approval.rs",
            1,
            "a file that is gone after the plan",
        ),
        (
            "local/import/tests/design_files.rs",
            1,
            "a file that is gone before the import",
        ),
        (
            "local/import/tests/mod.rs",
            1,
            "a file that is gone between the plan and its read",
        ),
        (
            "local/export_write/tests.rs",
            1,
            "the library file is replaced",
        ),
    ];
    let mut met = 0;
    for file in sources("src/gui/library/local", "rs") {
        let code = file.code();
        let found =
            code.matches("remove_dir_all(").count() + code.matches("remove_file(").count();
        let row = checked.iter().find(|row| file.path().ends_with(row.0));
        let (count, why) = row.map_or((0, "none"), |row| (row.1, row.2));
        met += usize::from(row.is_some());
        assert_eq!(found, count, "{}: {why}", file.path());
    }
    assert_eq!(met, checked.len());
}

/// No entry point is left that scans the library on the window thread, and the doc of the
/// function that shows the scale says where Reset Filters works.
#[test]
fn the_dead_range_functions_stay_deleted() {
    let dead = [
        concat!("sync_range_", "bounds_to_ui"),
        concat!("fetch_attribute_", "ranges"),
    ];
    for file in production_sources() {
        let code = file.code();
        for name in dead {
            assert!(!code.contains(name), "{}: {name}", file.path());
        }
    }
    let doc = pleochroma_rules::doc_block(
        include_str!("ranges.rs"),
        "pub(in crate::gui::library) fn apply(",
    )
    .expect("the doc of `apply`");
    assert!(
        doc.contains("Reset Filters works in Slint (`LibraryModel.reset_filters`)"),
        "{doc}"
    );
    assert!(!doc.contains("Reset button"), "{doc}");
}

