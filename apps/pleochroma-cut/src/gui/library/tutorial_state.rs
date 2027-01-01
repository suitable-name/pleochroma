//! What the library tutorials wait for: the search box holding text or being emptied, the
//! Shape and Gear drop-downs chosen, the sort order changed, a range slider changed or
//! another filter changed.
//!
//! The range sliders, the sort order and the other filters all report through the filter
//! panel's one change callback, so [`filter_event`] tells them apart by comparing the panel's
//! state before and after the change.

use super::search::{read_range_filter, read_sort_order};
use crate::MainWindow;
use pleochroma_editor::guide::viewing_events as events;
use pleochroma_vault::{db::sqlite::SortOrder, model::filter::RangeFilter};

/// The filter panel's four numeric range slider bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
struct NumericBounds {
    ri: (Option<f64>, Option<f64>),
    lw: (Option<f64>, Option<f64>),
    volume: (Option<f64>, Option<f64>),
    facets: (Option<i64>, Option<i64>),
}

impl NumericBounds {
    /// The four sliders' bounds in `filter`. The RI Match band, the tilt-performance rows and
    /// "Show ignored" are filters of their own, not slider bounds.
    const fn of(filter: &RangeFilter) -> Self {
        Self {
            ri: (filter.ri_min, filter.ri_max),
            lw: (filter.lw_min, filter.lw_max),
            volume: (filter.volume_min, filter.volume_max),
            facets: (filter.facets_min, filter.facets_max),
        }
    }
}

/// What the filter panel showed after its last reported change: the sort order and the range
/// sliders' bounds, so the one change callback can tell those apart from the other filters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct PanelState {
    sort: SortOrder,
    bounds: NumericBounds,
}

impl PanelState {
    /// Reads the panel's sort order and range slider bounds off `ui`.
    pub(super) fn capture(ui: &MainWindow) -> Self {
        let filter = read_range_filter(ui);
        Self {
            sort: read_sort_order(ui),
            bounds: NumericBounds::of(&filter),
        }
    }
}

/// The tutorial event for a filter-panel change from `before` to `after`: the sort order
/// changed, a range slider bound changed, or another filter changed.
pub(super) fn filter_event(before: &PanelState, after: &PanelState) -> &'static str {
    if before.sort != after.sort {
        events::LIBRARY_SORTED
    } else if before.bounds != after.bounds {
        events::LIBRARY_RANGE_SET
    } else {
        events::LIBRARY_FILTERED
    }
}

/// The tutorial event for an edit of the search box that left `search` in it: the search box
/// holds text, or it was emptied.
pub(super) fn search_event(search: &str) -> &'static str {
    if search.trim().is_empty() {
        events::LIBRARY_SEARCH_CLEARED
    } else {
        events::LIBRARY_SEARCHED
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(sort: SortOrder, filter: &RangeFilter) -> PanelState {
        PanelState {
            sort,
            bounds: NumericBounds::of(filter),
        }
    }

    #[test]
    fn an_emptied_box_reports_a_cleared_search_and_a_box_with_text_a_search() {
        assert_eq!(search_event("rbc"), events::LIBRARY_SEARCHED);
        assert_eq!(search_event(" r "), events::LIBRARY_SEARCHED);
        assert_eq!(search_event(""), events::LIBRARY_SEARCH_CLEARED);
        assert_eq!(search_event("  "), events::LIBRARY_SEARCH_CLEARED);
    }

    #[test]
    fn a_sort_change_a_range_change_and_another_filter_each_report_their_event() {
        let base = panel(SortOrder::CatalogueOrder, &RangeFilter::default());
        let sorted = panel(SortOrder::Newest, &RangeFilter::default());
        assert_eq!(filter_event(&base, &sorted), events::LIBRARY_SORTED);

        let slider = RangeFilter {
            ri_min: Some(1.6),
            ..RangeFilter::default()
        };
        assert_eq!(
            filter_event(&base, &panel(SortOrder::CatalogueOrder, &slider)),
            events::LIBRARY_RANGE_SET
        );

        // The RI Match band, a tilt-performance row and another tag are filters of their own.
        let ri_match = RangeFilter {
            ri_tolerance: Some((1.76, 0.02)),
            include_ignored: true,
            ..RangeFilter::default()
        };
        assert_eq!(
            filter_event(&base, &panel(SortOrder::CatalogueOrder, &ri_match)),
            events::LIBRARY_FILTERED
        );
        assert_eq!(
            filter_event(&sorted, &sorted),
            events::LIBRARY_FILTERED,
            "a tag or other filter change leaves sort and ranges as they were"
        );
    }
}
