//! Reads the library panel's search and filter state off `ui`.
//!
//! It produces the plain values that the fetch and search paths consume.

use crate::{LibraryModel, MainWindow, PerformanceFilterRow};
use anyhow::{Result, anyhow};
use pleochroma_vault::{
    db::sqlite::{Database, DisplayFilters, SortOrder, filter_text},
    model::{
        filter::RangeFilter,
        performance::{
            PerformanceAggregate, PerformanceBound, PerformanceFilter, PerformanceMetric,
        },
    },
};
use slint::{ComponentHandle, Model, SharedString};

/// Rounds a facet-count slider bound to whole facets.
fn round_to_i64(value: f64) -> i64 {
    pleochroma::cast::f64_to_i64(value.round())
}

/// One side of a range filter as the panel states it: either no filter on this side, or an
/// explicit bound. A value type of its own, so "the slider sits on its
/// data edge" can never be confused with "the cutter chose this number": the decision is made in
/// [`range_end`] once, and every caller states in code which of the two it handles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RangeEnd {
    /// Not filtering on this side: `search_diagrams` skips the predicate, and rows with no value
    /// for that attribute stay visible, as with the "All" dropdown entries.
    NoFilter,
    /// The cutter moved this end off its data edge: rows outside it are filtered out.
    Bound(f64),
}

impl RangeEnd {
    /// The bound the query takes: `None` for [`Self::NoFilter`].
    #[must_use]
    pub const fn bound(self) -> Option<f64> {
        match self {
            Self::NoFilter => None,
            Self::Bound(value) => Some(value),
        }
    }
}

/// The range end a slider value states: [`RangeEnd::Bound`] when the cutter set the end
/// (`explicit`, even on the data edge: rows with no value for the attribute then drop out) or
/// when it sits off its data-bounds edge; [`RangeEnd::NoFilter`] for an untouched end on the
/// edge (within one part in a million) and for a value that is not a number, which states
/// nothing.
fn range_end(value: f32, bound_edge: f32, explicit: bool) -> RangeEnd {
    if !value.is_finite() {
        return RangeEnd::NoFilter;
    }
    if explicit || (value - bound_edge).abs() >= 1e-6 {
        return RangeEnd::Bound(f64::from(value));
    }
    RangeEnd::NoFilter
}

/// Both ends of one attribute's range as the panel states them: what the search and every bulk
/// operation that resolves the same filter carry, until the vault query turns each end into the
/// optional bound `RangeFilter` stores.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RangeEnds {
    /// The lowest value to keep.
    pub min: RangeEnd,
    /// The highest value to keep.
    pub max: RangeEnd,
}

impl RangeEnds {
    /// The ends of a slider pair: its `values`, the data `bounds` and whether the cutter set
    /// each end (`explicit`), all as `(min, max)`.
    fn of(values: (f32, f32), bounds: (f32, f32), explicit: (bool, bool)) -> Self {
        Self {
            min: range_end(values.0, bounds.0, explicit.0),
            max: range_end(values.1, bounds.1, explicit.1),
        }
    }
}

/// The RI Match band `(center, tolerance)`, or `None` when it cannot be a band: a center or a
/// tolerance that is not finite, a center that is not a refractive index (at most 0) or a
/// tolerance of at most 0. Center and tolerance are the cutter's own values, so they are checked
/// here: the filter is then off, never a band that matches nothing or everything by accident.
fn ri_band(center: f32, tolerance: f32) -> Option<(f64, f64)> {
    (center.is_finite() && tolerance.is_finite() && center > 0.0 && tolerance > 0.0)
        .then(|| (f64::from(center), f64::from(tolerance)))
}

/// Builds the `RangeFilter` to hand to `search_diagrams`.
///
/// Reads the four range-filter sliders' current min/max values, the RI centre+
/// tolerance filter, the "show ignored" toggle, and every active tilt-performance
/// filter row off `ui`. See [`range_end`] for what makes a min/max end a bound versus no
/// filter.
#[must_use]
pub fn read_range_filter(ui: &MainWindow) -> RangeFilter {
    let model = ui.global::<LibraryModel>();
    let ri = RangeEnds::of(
        (model.get_ri_filter_min(), model.get_ri_filter_max()),
        (model.get_ri_bounds_min(), model.get_ri_bounds_max()),
        (model.get_ri_min_explicit(), model.get_ri_max_explicit()),
    );
    let lw = RangeEnds::of(
        (model.get_lw_filter_min(), model.get_lw_filter_max()),
        (model.get_lw_bounds_min(), model.get_lw_bounds_max()),
        (model.get_lw_min_explicit(), model.get_lw_max_explicit()),
    );
    let volume = RangeEnds::of(
        (model.get_volume_filter_min(), model.get_volume_filter_max()),
        (model.get_volume_bounds_min(), model.get_volume_bounds_max()),
        (
            model.get_volume_min_explicit(),
            model.get_volume_max_explicit(),
        ),
    );
    let facets = RangeEnds::of(
        (model.get_facets_filter_min(), model.get_facets_filter_max()),
        (model.get_facets_bounds_min(), model.get_facets_bounds_max()),
        (
            model.get_facets_min_explicit(),
            model.get_facets_max_explicit(),
        ),
    );
    RangeFilter {
        ri_min: ri.min.bound(),
        ri_max: ri.max.bound(),
        lw_min: lw.min.bound(),
        lw_max: lw.max.bound(),
        volume_min: volume.min.bound(),
        volume_max: volume.max.bound(),
        facets_min: facets.min.bound().map(round_to_i64),
        facets_max: facets.max.bound().map(round_to_i64),
        // A separate RI band, `[center - tolerance, center + tolerance]`, composing
        // with `ri_min`/`ri_max` above by intersection -- see
        // `RangeFilter::ri_tolerance`'s doc comment. `None` whenever the panel's
        // toggle is off, same convention as `RangeEnd::NoFilter`.
        ri_tolerance: if ui.global::<LibraryModel>().get_ri_tolerance_enabled() {
            ri_band(
                ui.global::<LibraryModel>().get_ri_tolerance_center(),
                ui.global::<LibraryModel>().get_ri_tolerance_value(),
            )
        } else {
            None
        },
        performance: read_performance_filters(ui),
        include_ignored: ui.global::<LibraryModel>().get_show_ignored(),
        has_concave: None,
    }
}

/// Maps `LibraryModel.sort_order_index` (the header toolbar's sort selector) onto a
/// [`SortOrder`]. An out-of-range index falls back to [`SortOrder::CatalogueOrder`].
#[must_use]
pub fn read_sort_order(ui: &MainWindow) -> SortOrder {
    match ui.global::<LibraryModel>().get_sort_order_index() {
        1 => SortOrder::Title,
        2 => SortOrder::Newest,
        3 => SortOrder::RecentlyEdited,
        _ => SortOrder::CatalogueOrder,
    }
}

/// Reads the library panel's "My designs" toggle (`filter_panel.slint`) -- `true`
/// restricts the catalogue display to the cutter's own locally-imported designs.
#[must_use]
pub fn read_local_only(ui: &MainWindow) -> bool {
    ui.global::<LibraryModel>().get_local_only_filter()
}

/// Reads the library panel's tag chip filter (`filter_panel.slint`).
/// `LibraryModel.active_tag_filter_name` is `""` when no chip is selected.
///
/// Returns the tag's name, not its id. Resolving the name is a database read, so it is left
/// to `fetch_diagram_list_from_db`, where the database is open.
#[must_use]
pub fn read_tag_filter(ui: &MainWindow) -> Option<String> {
    let name = ui.global::<LibraryModel>().get_active_tag_filter_name();
    (!name.is_empty()).then(|| name.to_string())
}

/// Resolves the tag chip's name to the tag id a query filters on: `Ok(None)` is no tag filter,
/// `Ok(Some(id))` an explicit one.
///
/// A name that no longer resolves (the tag was deleted after the chip was read) or a lookup that
/// fails is an error, never "no restriction": widening to the whole catalogue would show, and
/// let a batch action act on, designs the cutter filtered out.
///
/// # Errors
///
/// A sentence naming the missing tag, or the database's own error.
pub fn resolve_tag_filter(db: &Database, name: Option<&str>) -> Result<Option<i64>> {
    let Some(name) = name else {
        return Ok(None);
    };
    db.tag_id_by_name(name)?
        .ok_or_else(|| {
            anyhow!(
                "The tag \"{name}\" no longer exists. Choose another tag or clear the tag filter."
            )
        })
        .map(Some)
}

/// Reads the "show these N" restriction that an import of several files or the Rough Planner sets.
///
/// It is `LibraryModel.recent_import_filter`, and an empty list means no restriction.
///
/// `gui::library::diagram_list::setup_search_and_filter_callbacks` clears it on the first
/// real search or filter change, so it does not outlive the view it was made for.
#[must_use]
pub fn read_id_filter(ui: &MainWindow) -> Option<Vec<i64>> {
    let model = ui.global::<LibraryModel>().get_recent_import_filter();
    if model.row_count() == 0 {
        return None;
    }
    Some(model.iter().map(i64::from).collect())
}

/// Builds the `Vec<PerformanceFilter>` for `read_range_filter` from the tilt-performance rows
/// (`LibraryModel.performance_filters`).
fn read_performance_filters(ui: &MainWindow) -> Vec<PerformanceFilter> {
    let rows = ui.global::<LibraryModel>().get_performance_filters();
    performance_filters(rows.iter()).0
}

/// The number of tilt-performance rows the panel holds that cannot be used.
#[must_use]
pub fn ignored_performance_filters(ui: &MainWindow) -> usize {
    let rows = ui.global::<LibraryModel>().get_performance_filters();
    performance_filters(rows.iter()).1
}

/// Maps the panel's rows onto filters and counts the rows that are no filter.
///
/// Each row goes through `PerformanceFilter::new`, the one boundary where a raw tilt radius
/// becomes a `PerformanceFilter`. A rejected row is dropped, never clamped into range.
fn performance_filters(
    rows: impl Iterator<Item = PerformanceFilterRow>,
) -> (Vec<PerformanceFilter>, usize) {
    let mut filters = Vec::new();
    let mut rejected = 0usize;
    for row in rows {
        let metric = match row.metric_index {
            0 => PerformanceMetric::Brilliance,
            1 => PerformanceMetric::Extinction,
            _ => PerformanceMetric::Windowing,
        };
        let bound = if row.bound_index == 0 {
            PerformanceBound::AtMost(row.threshold_pct)
        } else {
            PerformanceBound::AtLeast(row.threshold_pct)
        };
        let aggregate = if row.aggregate_index == 0 {
            PerformanceAggregate::Worst
        } else {
            PerformanceAggregate::Mean
        };
        match PerformanceFilter::new(metric, bound, row.tilt_radius_deg, aggregate) {
            Ok(filter) => filters.push(filter),
            Err(_) => rejected += 1,
        }
    }
    (filters, rejected)
}

/// The library panel's search and filter state as plain owned values.
///
/// It holds what [`resolve_filtered_entry_ids`] needs, captured on the UI thread so the query
/// can run on a worker.
///
/// Compared with `==` at apply time to tell whether the panel changed while the worker
/// was resolving (a changed snapshot means the resolved ids no longer describe what the
/// panel shows).
#[derive(Debug, Clone, PartialEq)]
pub struct FilterSnapshot {
    /// The search box text, as typed.
    pub search: String,
    /// The shape dropdown's text with the "All Shapes" label mapped to `"All"`.
    pub clean_shape: String,
    /// The gear dropdown's text with the "All Gears" label mapped to `"All"`.
    pub clean_gear: String,
    /// Every range, RI-band and tilt-performance filter.
    pub range: RangeFilter,
    /// The "My designs" toggle.
    pub local_only: bool,
    /// The active tag chip's NAME (resolved to an id by [`resolve_filtered_entry_ids`]).
    pub tag_filter_name: Option<String>,
    /// The "show these N" restriction: the ids the list is limited to.
    pub id_filter: Option<Vec<i64>>,
}

impl FilterSnapshot {
    /// Reads the panel's current filter state off `ui`.
    #[must_use]
    pub fn capture(ui: &MainWindow) -> Self {
        let library = ui.global::<LibraryModel>();
        let search = library.get_search_text();
        let clean_shape = selected_option(
            &library.get_shape_options(),
            library.get_selected_shape_index(),
            "All Shapes",
        );
        let clean_gear = selected_option(
            &library.get_gear_options(),
            library.get_selected_gear_index(),
            "All Gears",
        );
        Self {
            search: search.to_string(),
            clean_shape,
            clean_gear,
            range: read_range_filter(ui),
            local_only: read_local_only(ui),
            tag_filter_name: read_tag_filter(ui),
            id_filter: read_id_filter(ui),
        }
    }

    /// [`Self::capture`] for a run: a drop-down position past the end of its list is an error,
    /// never "no filter".
    ///
    /// # Errors
    ///
    /// Returns the message for the plan's error line.
    pub fn try_capture(ui: &MainWindow) -> Result<Self, String> {
        let library = ui.global::<LibraryModel>();
        try_selected_option(
            &library.get_shape_options(),
            library.get_selected_shape_index(),
            "All Shapes",
        )?;
        try_selected_option(
            &library.get_gear_options(),
            library.get_selected_gear_index(),
            "All Gears",
        )?;
        Ok(Self::capture(ui))
    }

    /// Whether the search text or a filter narrows the list, the restriction to certain ids
    /// aside. The "Show Ignored" toggle only widens the list, so it does not count.
    #[must_use]
    pub fn narrows_beside_ids(&self) -> bool {
        !self.search.trim().is_empty()
            || self.clean_shape != "All"
            || self.clean_gear != "All"
            || self.tag_filter_name.is_some()
            || self.local_only
            || range_narrows(&self.range)
    }
}

/// The text of entry `index` of a drop-down, or "All" for its `all_label` entry and for a
/// position outside the list.
fn selected_option(
    options: &impl Model<Data = SharedString>,
    index: i32,
    all_label: &str,
) -> String {
    try_selected_option(options, index, all_label).unwrap_or_else(|_| "All".to_string())
}

/// [`selected_option`] that reports an index past the end of the list instead of reading it
/// as "no filter": a run must not go unfiltered because the drop-down changed under its index.
/// A negative index is the drop-down's "nothing picked".
///
/// # Errors
///
/// Returns the message for the plan's error line.
fn try_selected_option(
    options: &impl Model<Data = SharedString>,
    index: i32,
    all_label: &str,
) -> Result<String, String> {
    let Ok(position) = usize::try_from(index) else {
        return Ok("All".to_string());
    };
    let text = options.row_data(position).ok_or_else(|| {
        "The library's shape or gear filter changed while the plan was being prepared. \
         Pick the filter again."
            .to_string()
    })?;
    Ok(if text.as_str() == all_label {
        "All".to_string()
    } else {
        text.to_string()
    })
}

/// Whether a search or a filter narrows the library list now.
///
/// This is what the library tutorial's "Put everything back" step reads. The "Show Ignored"
/// toggle only widens the list, so it does not count.
#[must_use]
pub fn library_is_narrowed(snapshot: &FilterSnapshot) -> bool {
    snapshot.narrows_beside_ids() || snapshot.id_filter.is_some()
}

/// Whether any range, RI-band, performance or concave filter narrows the list.
///
/// The "Show Ignored" toggle only widens it, so it is left out.
const fn range_narrows(filter: &RangeFilter) -> bool {
    filter.ri_min.is_some()
        || filter.ri_max.is_some()
        || filter.lw_min.is_some()
        || filter.lw_max.is_some()
        || filter.volume_min.is_some()
        || filter.volume_max.is_some()
        || filter.facets_min.is_some()
        || filter.facets_max.is_some()
        || filter.ri_tolerance.is_some()
        || !filter.performance.is_empty()
        || filter.has_concave.is_some()
}

/// Every entry id matching `snapshot` in `db`: the real, uncapped "filtered set".
///
/// Used by the batch actions that act on the filtered set. It covers the search text, the
/// shape and gear dropdowns, and every range, tag and local-only filter, via
/// [`Database::matching_entry_ids`].
///
/// Pure over `(db, snapshot)`, so it runs on any thread with any connection to the catalogue.
///
/// # Errors
///
/// Returns whatever [`Database::matching_entry_ids`] returns.
pub fn resolve_filtered_entry_ids(db: &Database, snapshot: &FilterSnapshot) -> Result<Vec<i64>> {
    let tag_filter = resolve_tag_filter(db, snapshot.tag_filter_name.as_deref())?;
    let filters = DisplayFilters {
        // `matching_entry_ids` always walks in `SortOrder::CatalogueOrder` internally
        // (see that method's own doc comment) -- this field is otherwise unused by it,
        // kept at the default purely because `DisplayFilters` has no other convenient
        // "don't care" spelling.
        order: SortOrder::CatalogueOrder,
        local_only: snapshot.local_only,
        tag_filter,
        id_filter: snapshot.id_filter.as_deref(),
    };
    db.matching_entry_ids(
        &snapshot.search,
        filter_text(&snapshot.clean_shape),
        filter_text(&snapshot.clean_gear),
        &snapshot.range,
        filters,
    )
}

#[cfg(test)]
mod row_tests;
#[cfg(test)]
mod tests;
