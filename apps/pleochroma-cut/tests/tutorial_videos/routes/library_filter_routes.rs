//! The video's checks around the shared library routes: the list they leave must be the exact
//! page the profile's library file gives for the search and filters in force.

use super::{
    library_verdicts::{DetailSource, LibraryEntry, LibraryFilter, expected_page},
    library_wait::{DetailFacts, LibraryProbe, PageFacts, Receipt, wait_detail, wait_page},
};
use crate::{director::Film, pacing, support::app::pump};
use pleochroma_cut::{
    LibraryModel,
    harness_routes::{
        library::put_filters_back,
        table::{Route, Step},
    },
    harness_support::{self, library_rows::library_rows},
};
use slint::{ComponentHandle, Model};
use std::time::{Duration, Instant};

/// How long the page of a filter or sort change is given to arrive.
const PAGE_TIMEOUT: Duration = Duration::from_secs(10);

impl Film<'_> {
    /// Runs the shared route of UI event `name` and, for an event of the library list, checks
    /// the list it left.
    pub(super) fn film_event_route(
        &mut self,
        name: &str,
        route: &Route,
        step: Step<'_>,
    ) -> Result<(), String> {
        let library = self.ui.global::<LibraryModel>();
        let receipt = receipt(&library);
        let before = usize::try_from(library.get_matched_count()).unwrap_or_default();
        let shape = library.get_selected_shape_index();
        let sort = library.get_sort_order_index();
        let source_epoch = library.get_source_epoch();
        (route.run)(self, step)?;
        let checked = match name {
            "library_searched" => wait_narrowed_page(&library, receipt, before),
            "library_search_cleared" => check_full_page(&library, Some(receipt)),
            "library_shape_or_gear_chosen" => check_page(
                &library,
                (shape != library.get_selected_shape_index()).then_some(receipt),
            ),
            "library_range_set" => check_page(&library, None),
            "library_sorted" => check_page(&library, (sort != 2).then_some(receipt)),
            "library_design_selected" => wait_selected_detail(&library, source_epoch),
            _ => Ok(()),
        };
        checked.map_err(|why| format!("{name}: {why}"))
    }

    /// Step "Put everything back": the shared route, then the whole catalog listed again.
    pub(crate) fn film_library_filters_put_back(&mut self) -> Result<(), String> {
        let library = self.ui.global::<LibraryModel>();
        let before = receipt(&library);
        put_filters_back(self)?;
        check_full_page(&library, Some(before))
            .map_err(|why| format!("the whole catalog after the reset: {why}"))
    }
}

/// Waits for the exact page of the search and filters in force; with `after`, the answer to a
/// later request.
fn check_page(library: &LibraryModel<'_>, after: Option<Receipt>) -> Result<(), String> {
    let expected = expected_page(&library_entries()?, &library_filter(library)?);
    wait_page(
        &mut LiveLibrary::new(library),
        &expected,
        after,
        PAGE_TIMEOUT,
    )
}

/// [`check_page`] that also requires every design of the library to match.
fn check_full_page(library: &LibraryModel<'_>, after: Option<Receipt>) -> Result<(), String> {
    let expected = expected_page(&library_entries()?, &library_filter(library)?);
    if expected.matched != expected.total {
        return Err(format!(
            "the list is not the full catalog: {} of {} designs match",
            expected.matched, expected.total
        ));
    }
    wait_page(
        &mut LiveLibrary::new(library),
        &expected,
        after,
        PAGE_TIMEOUT,
    )
}

/// Waits until the detail pane has committed the record of the selected row, of the library
/// source `source_epoch`.
///
/// # Errors
///
/// The selected row is not listed, or its detail never committed.
pub(super) fn wait_selected_detail(
    library: &LibraryModel<'_>,
    source_epoch: i32,
) -> Result<(), String> {
    let id = library.get_selected_entry_id();
    let row = library
        .get_diagram_list()
        .iter()
        .find(|row| row.id == id)
        .ok_or_else(|| format!("the selected entry {id} is not listed"))?;
    wait_detail(
        &mut LiveLibrary::new(library),
        DetailSource {
            id,
            url: row.row_url.as_str(),
            revision: row.row_revision.as_str(),
            source_epoch,
        },
        Duration::from_secs(5),
    )
    .map_err(|why| format!("library row id {id}: {why}"))
}

/// The live library panel as the waits see it: mock time is pumped with the real time that
/// passes, so the waits are a cut in a video.
pub(super) struct LiveLibrary<'a, 'ui> {
    library: &'a LibraryModel<'ui>,
    last: Instant,
}

impl<'a, 'ui> LiveLibrary<'a, 'ui> {
    pub(super) fn new(library: &'a LibraryModel<'ui>) -> Self {
        Self {
            library,
            last: Instant::now(),
        }
    }
}

impl LibraryProbe for LiveLibrary<'_, '_> {
    fn page(&mut self) -> PageFacts {
        PageFacts {
            source_epoch: self.library.get_source_epoch(),
            request: harness_support::search_landed(),
            ids: self
                .library
                .get_diagram_list()
                .iter()
                .map(|row| row.id)
                .collect(),
            matched: self.library.get_matched_count(),
            total: self.library.get_total_count(),
        }
    }

    fn detail(&mut self) -> DetailFacts {
        let detail = self.library.get_current_detail();
        DetailFacts {
            id: detail.id,
            url: detail.url.to_string(),
            revision: self.library.get_detail_revision().to_string(),
            source_epoch: self.library.get_source_epoch(),
        }
    }

    fn advance(&mut self) -> Duration {
        std::thread::sleep(Duration::from_millis(5));
        let now = Instant::now();
        let passed = now.duration_since(self.last).max(Duration::from_millis(5));
        self.last = now;
        pump(u64::try_from(passed.as_millis()).unwrap_or(100).min(100));
        passed
    }
}

/// The receipt of the list as it stands before an action.
pub fn receipt(library: &LibraryModel<'_>) -> Receipt {
    Receipt::before(&LiveLibrary::new(library).page())
}

/// Waits for the exact page of the search and filters now in force, which must list fewer
/// designs than the `before` of the earlier result, and some.
///
/// # Errors
///
/// The page does not narrow the list, or it did not arrive.
pub fn wait_narrowed_page(
    library: &LibraryModel<'_>,
    receipt: Receipt,
    before: usize,
) -> Result<(), String> {
    let expected = expected_page(&library_entries()?, &library_filter(library)?);
    if expected.matched == 0 || expected.matched >= before {
        return Err(format!(
            "the list is not narrowed: {} match, {before} before",
            expected.matched
        ));
    }
    wait_page(
        &mut LiveLibrary::new(library),
        &expected,
        Some(receipt),
        pacing::STEP_TIMEOUT,
    )
}

/// The search and filters the panel states. The lessons use the search box, the Shape and Gear
/// drop-downs, the Refractive Index slider and the sort order; a tag or "My designs" filter
/// is an error, since no page can be derived for it here.
fn library_filter(library: &LibraryModel<'_>) -> Result<LibraryFilter, String> {
    if library.get_local_only_filter() || !library.get_active_tag_filter_name().is_empty() {
        return Err("a tag or My designs filter is on; the lessons do not use one".into());
    }
    let chosen = |options: slint::ModelRc<slint::SharedString>, index: i32| {
        usize::try_from(index)
            .ok()
            .filter(|index| *index > 0)
            .and_then(|index| options.row_data(index))
            .map(|option| option.to_string())
    };
    let bound = |value: f32, edge: f32, explicit: bool| {
        (value.is_finite() && (explicit || (value - edge).abs() >= 1e-6)).then(|| f64::from(value))
    };
    Ok(LibraryFilter {
        search: library.get_search_text().to_string(),
        shape: chosen(
            library.get_shape_options(),
            library.get_selected_shape_index(),
        ),
        gear: chosen(
            library.get_gear_options(),
            library.get_selected_gear_index(),
        ),
        ri_min: bound(
            library.get_ri_filter_min(),
            library.get_ri_bounds_min(),
            library.get_ri_min_explicit(),
        ),
        ri_max: bound(
            library.get_ri_filter_max(),
            library.get_ri_bounds_max(),
            library.get_ri_max_explicit(),
        ),
        newest_first: library.get_sort_order_index() == 2,
        include_ignored: library.get_show_ignored(),
    })
}

/// Every entry of the profile's library copy, read over one read-only connection of its own.
fn library_entries() -> Result<Vec<LibraryEntry>, String> {
    let rows = library_rows(&pleochroma_cut::harness_support::database_path())?;
    Ok(rows
        .into_iter()
        .map(|row| LibraryEntry {
            id: row.id,
            title: row.title,
            designer_info: row.designer_info,
            designer: row.designer,
            design_id: row.design_id,
            notes: row.notes,
            shape: row.shape,
            gear: row.gear,
            ri: row.ri,
            created_at: row.created_at,
            ignored: row.ignored,
        })
        .collect())
}
