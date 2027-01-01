//! Tests of the filter reader: the drop-downs and ranges as they are read, the snapshot and the
//! query over it.

use super::{
    FilterSnapshot, library_is_narrowed, resolve_filtered_entry_ids, resolve_tag_filter,
    ri_band, round_to_i64, selected_option, try_selected_option,
};
use crate::{LibraryModel, MainWindow};
use pleochroma_cut_test_support::app_source::production_sources;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

#[test]
fn a_panel_state_is_read_in_one_place() {
    let shapes = VecModel::from(vec![
        SharedString::from("All Shapes"),
        SharedString::from("Oval"),
    ]);
    for (index, expected) in [(0, "All"), (1, "Oval"), (-1, "All"), (2, "All")] {
        assert_eq!(selected_option(&shapes, index, "All Shapes"), expected);
    }
    let gears = VecModel::from(vec![
        SharedString::from("All Gears"),
        SharedString::from("96"),
    ]);
    assert_eq!(selected_option(&gears, 0, "All Gears"), "All");
}

#[test]
fn a_filter_position_past_its_list_is_refused_for_a_run() {
    let options = VecModel::from(vec![
        SharedString::from("All Shapes"),
        SharedString::from("Oval"),
    ]);
    for (index, expected) in [(0, "All"), (1, "Oval"), (-1, "All")] {
        assert_eq!(
            try_selected_option(&options, index, "All Shapes"),
            Ok(expected.to_string())
        );
    }
    assert!(try_selected_option(&options, 5, "All Shapes").is_err());
    assert_eq!(selected_option(&options, 5, "All Shapes"), "All");

    pleochroma_cut_ui_units::on_ui_thread(|| {
        const CHANGED: &str = "The library's shape or gear filter changed while the plan \
                               was being prepared. Pick the filter again.";
        let ui = MainWindow::new().expect("the window is built");
        let library = ui.global::<LibraryModel>();
        let options = |names: [&str; 2]| {
            let names: Vec<SharedString> = names.into_iter().map(Into::into).collect();
            ModelRc::new(VecModel::from(names))
        };
        library.set_shape_options(options(["All Shapes", "Oval"]));
        library.set_gear_options(options(["All Gears", "96"]));
        for ((shape, gear), expected) in [
            ((1, 1), Ok(("Oval", "96"))),
            ((5, 0), Err(CHANGED)),
            ((0, 5), Err(CHANGED)),
            ((-1, -1), Ok(("All", "All"))),
        ] {
            library.set_selected_shape_index(shape);
            library.set_selected_gear_index(gear);
            let tried = FilterSnapshot::try_capture(&ui);
            let got = tried
                .as_ref()
                .map(|snapshot| {
                    (snapshot.clean_shape.as_str(), snapshot.clean_gear.as_str())
                })
                .map_err(String::as_str);
            assert_eq!(got, expected, "{shape} {gear}");
        }
        library.set_selected_shape_index(5);
        library.set_selected_gear_index(5);
        let shown = FilterSnapshot::capture(&ui);
        assert_eq!(
            (shown.clean_shape.as_str(), shown.clean_gear.as_str()),
            ("All", "All")
        );
    });
}

#[test]
fn the_ids_alone_do_not_count_as_another_filter() {
    let with = |change: fn(&mut FilterSnapshot)| {
        let mut filters = snapshot("");
        change(&mut filters);
        filters
    };
    let performance = |filters: &mut FilterSnapshot| {
        use pleochroma_vault::model::performance::{
            PerformanceAggregate, PerformanceBound, PerformanceFilter, PerformanceMetric,
        };
        filters.range.performance = vec![
            PerformanceFilter::new(
                PerformanceMetric::Windowing,
                PerformanceBound::AtMost(20.0),
                20.0,
                PerformanceAggregate::Worst,
            )
            .expect("a filter"),
        ];
    };
    let rows = [
        (with(|_| {}), (false, false)),
        (with(|f| f.search = "  ".into()), (false, false)),
        (with(|f| f.search = "oval".into()), (true, true)),
        (with(|f| f.clean_shape = "Round".into()), (true, true)),
        (with(|f| f.clean_gear = "96".into()), (true, true)),
        (with(|f| f.tag_filter_name = Some("keep".into())), (true, true)),
        (with(|f| f.local_only = true), (true, true)),
        (with(|f| f.range.ri_min = Some(1.5)), (true, true)),
        (
            with(|f| f.range.ri_tolerance = Some((1.7, 0.02))),
            (true, true),
        ),
        (with(performance), (true, true)),
        (with(|f| f.range.include_ignored = true), (false, false)),
        (with(|f| f.id_filter = Some(vec![1, 2])), (false, true)),
        (
            with(|f| {
                f.id_filter = Some(vec![1, 2]);
                f.search = "oval".into();
            }),
            (true, true),
        ),
    ];
    for (filters, expected) in rows {
        assert_eq!(
            (filters.narrows_beside_ids(), library_is_narrowed(&filters)),
            expected,
            "{filters:?}"
        );
    }
}

#[test]
fn the_app_has_one_filter_snapshot() {
    let mut types = 0;
    let mut readers = Vec::new();
    for file in production_sources() {
        let code = file.code();
        types += code.matches("struct FilterSnapshot").count();
        if code.contains("get_selected_shape_index(")
            || code.contains("get_selected_gear_index(")
        {
            readers.push(file.path().to_owned());
        }
    }
    readers.sort_unstable();
    assert_eq!(types, 1);
    assert_eq!(
        readers,
        [
            "src/gui/library/diagram_list/choices.rs",
            "src/gui/library/search/filters.rs",
        ]
    );
}

/// A15 lint cleanup: the facet bound rounds through `pleochroma::cast` (no `#[expect]`),
/// halves away from zero and saturates.
#[test]
fn facet_bounds_round_to_whole_facets_without_a_cast_attribute() {
    assert_eq!(round_to_i64(57.4), 57);
    assert_eq!(round_to_i64(57.5), 58);
    assert_eq!(round_to_i64(f64::NAN), 0);
    assert_eq!(round_to_i64(1e30), i64::MAX);
}
use pleochroma_vault::{
    db::sqlite::{Database, DisplayFilters, SortOrder},
    model::{entry::FacetingDiagramEntry, filter::RangeFilter},
};

/// An RI Match band is only built from a finite, positive center
/// and tolerance; a degenerate state turns the filter off instead of searching with it.
#[test]
fn a_degenerate_ri_match_is_no_band() {
    assert_eq!(
        ri_band(1.76, 0.02),
        Some((f64::from(1.76_f32), f64::from(0.02_f32)))
    );
    for (center, tolerance) in [
        (f32::NAN, 0.02),
        (1.76, f32::INFINITY),
        (0.0, 0.02),
        (-1.0, 0.02),
        (1.76, 0.0),
        (1.76, -0.01),
    ] {
        assert_eq!(ri_band(center, tolerance), None, "{center} {tolerance}");
    }
}

/// An untouched end on its data edge (or not a number) is
/// `NoFilter`, an end off the edge is a `Bound`, and an end the cutter deliberately set ON the
/// edge is a `Bound` too (it drops the rows that have no value): the explicit flag, not the
/// value, tells them apart.
#[test]
fn an_edge_value_is_no_filter_and_a_moved_end_is_an_explicit_bound() {
    use super::{RangeEnd, RangeEnds, range_end};
    assert_eq!(range_end(1.5, 1.5, false), RangeEnd::NoFilter);
    assert_eq!(range_end(1.5 + 2e-7, 1.5, false), RangeEnd::NoFilter);
    assert_eq!(range_end(f32::NAN, 1.5, false), RangeEnd::NoFilter);
    assert_eq!(range_end(f32::NAN, 1.5, true), RangeEnd::NoFilter);
    assert_eq!(
        range_end(1.6, 1.5, false),
        RangeEnd::Bound(f64::from(1.6_f32))
    );
    assert_eq!(
        range_end(1.4, 1.5, false),
        RangeEnd::Bound(f64::from(1.4_f32))
    );
    assert_eq!(
        range_end(1.5, 1.5, true),
        RangeEnd::Bound(f64::from(1.5_f32))
    );
    assert_eq!(RangeEnd::NoFilter.bound(), None);
    let ends = RangeEnds::of((1.5, 3.0), (1.5, 3.0), (true, false));
    assert_eq!(ends.min, RangeEnd::Bound(1.5));
    assert_eq!(ends.max, RangeEnd::NoFilter);
}

fn snapshot(search: &str) -> FilterSnapshot {
    FilterSnapshot {
        search: search.to_string(),
        clean_shape: "All".to_string(),
        clean_gear: "All".to_string(),
        range: RangeFilter::default(),
        local_only: false,
        tag_filter_name: None,
        id_filter: None,
    }
}

fn seeded_db() -> Database {
    let db = Database::new(Some(":memory:")).expect("an in-memory database opens");
    for (title, url) in [
        ("Round Alpha", "local://round-alpha.asc"),
        ("Round Bravo", "local://round-bravo.asc"),
        ("Oval Gamma", "local://oval-gamma.asc"),
    ] {
        db.save_diagram_entry(
            &FacetingDiagramEntry {
                title: title.to_string(),
                url: url.to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("the entry saves");
    }
    db
}

#[test]
fn resolve_matches_the_direct_database_query_in_the_same_order() {
    let db = seeded_db();
    let snap = snapshot("round");
    let resolved = resolve_filtered_entry_ids(&db, &snap).expect("the query runs");
    let direct = db
        .matching_entry_ids(
            "round",
            None,
            None,
            &RangeFilter::default(),
            DisplayFilters {
                order: SortOrder::CatalogueOrder,
                local_only: false,
                tag_filter: None,
                id_filter: None,
            },
        )
        .expect("the direct query runs");
    assert_eq!(resolved.len(), 2, "two of the three designs match 'round'");
    assert_eq!(resolved, direct);
}

/// No chip is no filter, but a chip whose tag does not exist is an
/// error that names it: turned into "no restriction" it would list every
/// design, and the batch actions then acted on all of them.
#[test]
fn an_unresolved_tag_is_an_error_and_never_no_restriction() {
    let db = seeded_db();
    assert_eq!(resolve_tag_filter(&db, None).expect("no chip"), None);
    let error = resolve_tag_filter(&db, Some("Deleted Tag")).expect_err("unknown tag");
    assert!(error.to_string().contains("Deleted Tag"), "{error}");
    let mut snap = snapshot("");
    snap.tag_filter_name = Some("Deleted Tag".to_string());
    assert!(resolve_filtered_entry_ids(&db, &snap).is_err());
}

/// The "All" entries, a value and a position outside the list, read off the panel.
#[test]
fn the_panel_is_read_in_one_place_when_the_pause_ends() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let library = ui.global::<LibraryModel>();
        let options = |names: [&str; 2]| {
            let names: Vec<SharedString> = names.into_iter().map(Into::into).collect();
            ModelRc::new(VecModel::from(names))
        };
        library.set_shape_options(options(["All Shapes", "Oval"]));
        library.set_gear_options(options(["All Gears", "96"]));
        for ((shape, gear), expected, narrowed) in [
            ((0, 0), ("All", "All"), false),
            ((1, 1), ("Oval", "96"), true),
            ((-1, 9), ("All", "All"), false),
        ] {
            library.set_selected_shape_index(shape);
            library.set_selected_gear_index(gear);
            library.set_search_text("round".into());
            library.set_active_tag_filter_name("keep".into());
            let captured = FilterSnapshot::capture(&ui);
            assert_eq!(
                (captured.clean_shape.as_str(), captured.clean_gear.as_str()),
                expected
            );
            assert_eq!(captured.search, "round");
            assert_eq!(captured.tag_filter_name.as_deref(), Some("keep"));

            library.set_search_text(SharedString::new());
            library.set_active_tag_filter_name(SharedString::new());
            let captured = FilterSnapshot::capture(&ui);
            assert_eq!(library_is_narrowed(&captured), narrowed, "{shape} {gear}");
        }
    });
}

#[test]
fn snapshots_of_equal_values_compare_equal_and_a_changed_search_does_not() {
    assert_eq!(snapshot("round"), snapshot("round"));
    assert_ne!(snapshot("round"), snapshot("oval"));
}
