//! The remote counterpart of the local search path: one `browse::search` against a worker,
//! whose reply carries the number of all matches, plus the local<->wire mappings a remote
//! search request needs.

use super::{
    dispatch::{SearchRequest, bump_search_seq, list_request},
    fetch::{remote_page, show_page},
    filters::{FilterSnapshot, ignored_performance_filters, read_sort_order},
};
use crate::{
    MainWindow,
    gui::{
        background::Lost,
        library::{
            remote::ask_remote,
            status::{self, ListState},
        },
    },
    settings::WorkerSettings,
};
use pleochroma_library_mirror::browse;
use pleochroma_net::library::{
    PerformanceAggregateWire, PerformanceBoundWire, PerformanceFilterWire, PerformanceMetricWire,
    RangeFilterWire, SortOrderWire,
};
use pleochroma_vault::{
    db::sqlite::SortOrder,
    model::{
        filter::RangeFilter,
        performance::{
            PerformanceAggregate, PerformanceBound, PerformanceFilter, PerformanceMetric,
        },
    },
};
use tracing::error;

/// The remote counterpart of `super::dispatch::refresh_diagram_list`.
///
/// It runs one `browse::search` with what the panel shows against `worker`, off the UI
/// thread. The rows are capped like the local query; the reply carries the number of all
/// matches. `pub(in crate::gui)` because
/// `gui::library::remote` calls it directly after a source switch, when it already has the
/// `WorkerSettings`.
///
/// The request takes the list over before it is built, and [`land_remote`] checks the reply
/// against it before any model write. Otherwise a slow reply could overwrite a newer list, or
/// the list of a library the cutter has since left. Stale remote entry ids there could be acted
/// on by the local-only actions in `local::organize`. A newer request ends this one, so the
/// worker does not work for an answer nobody wants.
pub(in crate::gui) fn refresh_diagram_list_remote(ui: &MainWindow, worker: WorkerSettings) {
    let request = bump_search_seq(ui);
    let cancel = list_request(&request);
    status::set_list(ui, &ListState::Searching);
    let ignored_filters = ignored_performance_filters(ui);
    let filters = FilterSnapshot::capture(ui);
    // The snapshot moves into the request, since the spec borrows its texts.
    let order = read_sort_order(ui);
    ask_remote(
        ui,
        worker,
        cancel,
        move |session| browse::search(session, &search_spec(&filters, order)),
        move |ui, answer| land_remote(ui, &request, ignored_filters, answer),
    );
}

/// The search the worker is asked for: what the panel shows.
///
/// The worker applies the sort order and the tag chip, so a remote search honors them like
/// the local one. `local_only` and `id_filter` name local ids and are not sent.
fn search_spec(filters: &FilterSnapshot, order: SortOrder) -> browse::SearchSpec<'_> {
    browse::SearchSpec {
        text: &filters.search,
        shape: &filters.clean_shape,
        gear: &filters.clean_gear,
        range: to_range_wire(&filters.range),
        order: to_sort_order_wire(order),
        tag: filters.tag_filter_name.as_deref(),
    }
}

/// Shows the answer to `request`. An answer that is no longer wanted changes nothing.
/// `ignored_filters` is the number of tilt filters the request could not use.
fn land_remote(
    ui: &MainWindow,
    request: &SearchRequest,
    ignored_filters: usize,
    answer: Result<Result<browse::SearchResults, String>, Lost>,
) {
    if !request.is_current(ui) {
        return;
    }
    match answer {
        Ok(Ok(found)) => {
            show_page(ui, remote_page(&found));
            // A remote list shows neither tags nor planner marks.
            status::set_list(
                ui,
                &ListState::Shown {
                    ignored_filters,
                    marks_lost: false,
                },
            );
        }
        Ok(Err(why)) => {
            error!("Remote search failed: {why}");
            status::set_list(ui, &ListState::Failed(why));
        }
        Err(lost) => {
            status::set_list(ui, &ListState::Failed(lost.sentence("Remote search failed")));
        }
    }
}

/// Maps a local [`RangeFilter`] onto the wire [`RangeFilterWire`] of a remote search.
///
/// The worker's `serve::library::from_range_wire` reverses it. This is not `const`, since
/// mapping `performance` needs an allocation.
fn to_range_wire(range: &RangeFilter) -> RangeFilterWire {
    RangeFilterWire {
        ri_min: range.ri_min,
        ri_max: range.ri_max,
        lw_min: range.lw_min,
        lw_max: range.lw_max,
        volume_min: range.volume_min,
        volume_max: range.volume_max,
        facets_min: range.facets_min,
        facets_max: range.facets_max,
        ri_tolerance: range.ri_tolerance,
        include_ignored: range.include_ignored,
        performance: range
            .performance
            .iter()
            .map(to_performance_filter_wire)
            .collect(),
    }
}

/// Maps a local [`SortOrder`] onto the wire [`SortOrderWire`] of a remote search.
///
/// The worker maps it back to a `SortOrder`.
const fn to_sort_order_wire(order: SortOrder) -> SortOrderWire {
    match order {
        SortOrder::CatalogueOrder => SortOrderWire::CatalogueOrder,
        SortOrder::Title => SortOrderWire::Title,
        SortOrder::Newest => SortOrderWire::Newest,
        SortOrder::RecentlyEdited => SortOrderWire::RecentlyEdited,
    }
}

const fn to_performance_filter_wire(filter: &PerformanceFilter) -> PerformanceFilterWire {
    let metric = match filter.metric {
        PerformanceMetric::Brilliance => PerformanceMetricWire::Brilliance,
        PerformanceMetric::Extinction => PerformanceMetricWire::Extinction,
        PerformanceMetric::Windowing => PerformanceMetricWire::Windowing,
    };
    let bound = match filter.bound {
        PerformanceBound::AtMost(t) => PerformanceBoundWire::AtMost(t),
        PerformanceBound::AtLeast(t) => PerformanceBoundWire::AtLeast(t),
    };
    let aggregate = match filter.aggregate {
        PerformanceAggregate::Worst => PerformanceAggregateWire::Worst,
        PerformanceAggregate::Mean => PerformanceAggregateWire::Mean,
    };
    PerformanceFilterWire {
        metric,
        bound,
        tilt_radius_deg: filter.tilt_radius_deg,
        aggregate,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DiagramItem, LibraryModel, gui::window_local};
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_library_mirror::testing::{FakeTransport, design_summary};
    use pleochroma_net::library::LibraryRequest;
    use slint::{ComponentHandle, Model, ModelRc, VecModel};

    fn plain() -> FilterSnapshot {
        FilterSnapshot {
            search: String::new(),
            clean_shape: "All".into(),
            clean_gear: "All".into(),
            range: RangeFilter::default(),
            local_only: false,
            tag_filter_name: None,
            id_filter: None,
        }
    }

    fn asked(transport: &FakeTransport, filters: &FilterSnapshot, order: SortOrder) -> LibraryRequest {
        browse::search(transport, &search_spec(filters, order)).expect("an answer");
        transport
            .last_search
            .borrow()
            .clone()
            .expect("a search was sent")
    }

    #[test]
    fn a_remote_search_asks_for_what_the_panel_shows() {
        let transport = FakeTransport::new(Vec::new(), Vec::new()).for_browse();
        let mut snapshot = FilterSnapshot {
            search: "oval".into(),
            clean_shape: "Oval".into(),
            clean_gear: "96".into(),
            tag_filter_name: Some("keep".into()),
            local_only: true,
            id_filter: Some(vec![3]),
            ..plain()
        };
        snapshot.range.ri_min = Some(1.6);
        snapshot.range.include_ignored = true;
        snapshot.range.performance.push(
            PerformanceFilter::new(
                PerformanceMetric::Brilliance,
                PerformanceBound::AtLeast(60.0),
                10.0,
                PerformanceAggregate::Worst,
            )
            .expect("a filter"),
        );

        let request = asked(&transport, &snapshot, SortOrder::Title);
        let range = to_range_wire(&snapshot.range);
        assert_eq!(range.performance.len(), 1);
        assert_eq!(range.ri_min, Some(1.6));
        assert!(range.include_ignored);
        assert_eq!(
            request,
            LibraryRequest::Search {
                query: "oval".into(),
                shape_filter: "Oval".into(),
                gear_filter: "96".into(),
                range,
                order: SortOrderWire::Title,
                tag_filter: Some("keep".into()),
            }
        );

        for (order, wire) in [
            (SortOrder::CatalogueOrder, SortOrderWire::CatalogueOrder),
            (SortOrder::Title, SortOrderWire::Title),
            (SortOrder::Newest, SortOrderWire::Newest),
            (SortOrder::RecentlyEdited, SortOrderWire::RecentlyEdited),
        ] {
            assert_eq!(
                asked(&transport, &plain(), order),
                LibraryRequest::Search {
                    query: String::new(),
                    shape_filter: "All".into(),
                    gear_filter: "All".into(),
                    range: to_range_wire(&RangeFilter::default()),
                    order: wire,
                    tag_filter: None,
                }
            );
        }
    }

    fn found() -> browse::SearchResults {
        browse::SearchResults {
            items: vec![
                design_summary(7, "Seven", "https://example.test/7", "v1"),
                design_summary(8, "Eight", "https://example.test/8", "v1"),
            ],
            matched: 12_000,
            excluded_for_missing_curves: 7,
            capped: true,
        }
    }

    /// A list of one design (id 1) of 77, while a request of library 2 is out; the request.
    fn waiting(ui: &MainWindow) -> SearchRequest {
        let model = ui.global::<LibraryModel>();
        model.set_source_epoch(2);
        model.set_diagram_list(ModelRc::new(VecModel::from(vec![DiagramItem {
            id: 1,
            ..DiagramItem::default()
        }])));
        model.set_matched_count(1);
        model.set_total_count(77);
        let request = bump_search_seq(ui);
        status::set_list(ui, &ListState::Searching);
        request
    }

    fn listed(ui: &MainWindow) -> Vec<i32> {
        let model = ui.global::<LibraryModel>();
        model.get_diagram_list().iter().map(|item| item.id).collect()
    }

    #[test]
    fn a_remote_answer_clears_the_failure_before_it() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<LibraryModel>();
            let request = waiting(&ui);
            let failure = "Could not reach the remote library: timeout";
            land_remote(&ui, &request, 0, Ok(Err(failure.to_owned())));
            assert_eq!(model.get_list_status().as_str(), failure);
            land_remote(&ui, &request, 0, Ok(Ok(found())));
            assert_eq!(model.get_list_status().as_str(), "");
            window_local::release_all();
        });
    }

    #[test]
    fn a_remote_answer_lands_only_while_it_is_wanted() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<LibraryModel>();

            let request = waiting(&ui);
            land_remote(&ui, &request, 0, Ok(Ok(found())));
            assert_eq!(listed(&ui), [7, 8]);
            assert_eq!(model.get_matched_count(), 12_000);
            assert_eq!(model.get_performance_excluded_count(), 7);
            assert_eq!(model.get_total_count(), 77);
            assert!(!model.get_searching());
            assert_eq!(model.get_list_status().as_str(), "");

            // A newer request of the list, and another library.
            for other_library in [false, true] {
                let request = waiting(&ui);
                if other_library {
                    model.set_source_epoch(1);
                } else {
                    let _newer = bump_search_seq(&ui);
                }
                land_remote(&ui, &request, 0, Ok(Ok(found())));
                assert_eq!(listed(&ui), [1], "{other_library}");
                assert_eq!(model.get_matched_count(), 1);
                assert!(model.get_searching());
            }

            let request = waiting(&ui);
            land_remote(&ui, &request, 0, Ok(Err("this file is 70000000 bytes".into())));
            assert_eq!(listed(&ui), [1]);
            assert_eq!(
                model.get_list_status().as_str(),
                "this file is 70000000 bytes"
            );
            assert!(!model.get_searching());

            let request = waiting(&ui);
            let lost = Lost::NotStarted("refused".into());
            land_remote(&ui, &request, 0, Err(lost));
            assert_eq!(
                model.get_list_status().as_str(),
                "Remote search failed: the worker thread could not be created (refused)."
            );
            assert!(!model.get_searching());
            window_local::release_all();
        });
    }
}
