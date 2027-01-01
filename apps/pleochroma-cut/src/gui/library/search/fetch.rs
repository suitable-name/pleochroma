//! Converts a catalogue row into the Slint-facing `DiagramItem`, runs the local
//! `Database` read behind a search/filter, and applies the result onto `ui`.

use crate::{
    DiagramItem, LibraryModel, MainWindow,
    gui::{
        library::{
            detail::clear_current_detail_display, diagram_list::choices::FilterChoices,
            list_cursor::after_refresh, read_access::with_read_db,
        },
        messages::MessageKind,
        model_sync::{RowSync, push_rows, sync_rows},
        show_toast,
    },
};
use super::filters::{FilterSnapshot, resolve_tag_filter};
use anyhow::Result;
use pleochroma_library_mirror::browse;
use pleochroma_net::library::DesignSummary;
use pleochroma_vault::{
    db::sqlite::{Database, DisplayFilters, SortOrder, filter_text},
    local::is_local_url,
    model::{entry::DiagramListItem, filter::PerformanceSearchResult},
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, Mutex},
};
use tracing::warn;

/// Maps an out-of-range database id to the disabled selection sentinel.
pub(super) fn slint_id(id: i64) -> i32 {
    i32::try_from(id).ok().filter(|id| *id >= 0).unwrap_or(-1)
}

/// Converts a result count to the `i32` a Slint count property holds (saturating; the
/// counts are capped by the query and nowhere near `i32::MAX`).
pub(in crate::gui::library) fn slint_count(count: usize) -> i32 {
    i32::try_from(count).unwrap_or(i32::MAX)
}

/// Converts a remote [`DesignSummary`] to a list item. The ignored flag and `is_local` come
/// from the same fields a local row carries, so a remote row is classified the same way.
pub(super) fn to_diagram_item(item: &DesignSummary) -> DiagramItem {
    DiagramItem {
        id: slint_id(item.entry_id),
        row_url: item.url.clone().into(),
        row_revision: super::super::detail::target::remote_revision(&item.design_version).into(),
        title: item.title.clone().into(),
        shape: item.shape.clone().unwrap_or_default().into(),
        gear: item.index_gear.clone().unwrap_or_default().into(),
        facets: item.facets_count.clone().unwrap_or_default().into(),
        designer: item.designer_info.clone().unwrap_or_default().into(),
        lw_ratio: item.lw_ratio.clone().unwrap_or_default().into(),
        ri: item.refractive_index.clone().unwrap_or_default().into(),
        ignored: item.ignored,
        is_local: is_local_url(&item.url),
        // The planner mark and tags exist only in the local database, and the remote
        // protocol carries neither, so a remote row shows neither.
        planner_excluded: false,
        tags: ModelRc::new(VecModel::from(Vec::<slint::SharedString>::new())),
    }
}

/// One row `fetch_diagram_list_from_db` returns: the plain catalogue row plus whether it is
/// currently marked ignored.
pub struct DiagramListRow {
    pub item: DiagramListItem,
    /// `true` iff this row is a currently-ignored design being shown because
    /// `RangeFilter::include_ignored` is on. Always `false` while that toggle is off --
    /// an ignored row can't reach this struct in that case, since it's excluded by the
    /// query itself.
    pub ignored: bool,
    /// `true` iff the Rough Planner leaves this design out of its candidate set
    /// (`Database::planner_excluded_among`). Independent of `ignored`: an excluded
    /// design is listed and searchable like any other.
    pub planner_excluded: bool,
    /// This row's tag names. `fetch_diagram_list_from_db` fetches them for all
    /// rows in one query (`Database::tags_for_entries`).
    pub tags: Vec<String>,
}

/// The full result of `fetch_diagram_list_from_db`.
///
/// The rows, the real match count for the active search/filters (see
/// [`pleochroma_vault::db::sqlite::Database::count_matching_diagrams`], distinct from
/// `rows.len()`, which is capped), and how many otherwise-matching designs a
/// currently-active tilt-performance filter excluded for having no computed curves at
/// all -- see
/// `pleochroma_vault::model::filter::PerformanceSearchResult::excluded_for_missing_curves`'s
/// doc comment for what that count does and doesn't include.
pub struct FetchedDiagramList {
    pub rows: Vec<DiagramListRow>,
    pub matched_count: usize,
    pub excluded_for_missing_curves: usize,
    /// The tags or the planner marks of the rows could not be read.
    pub marks_lost: bool,
}

/// What one list request found, as the list shows it.
pub(in crate::gui::library) struct ListPage {
    pub rows: Vec<DiagramItem>,
    /// Every design that matches, also those the row limit left out.
    pub matched: usize,
    /// Matching designs a tilt filter left out because they have no current curves.
    pub excluded: usize,
}

/// The page of a local fetch. It is built on the window thread: a `DiagramItem` holds a
/// Slint model.
pub(super) fn local_page(fetched: FetchedDiagramList) -> ListPage {
    ListPage {
        rows: fetched.rows.into_iter().map(row_to_item).collect(),
        matched: fetched.matched_count,
        excluded: fetched.excluded_for_missing_curves,
    }
}

/// The page of an answer of a remote library, built on the window thread like
/// [`local_page`].
pub(super) fn remote_page(found: &browse::SearchResults) -> ListPage {
    ListPage {
        rows: found.items.iter().map(to_diagram_item).collect(),
        matched: found.matched,
        excluded: found.excluded_for_missing_curves,
    }
}

/// Reads one list from an already-open connection, with no locking of its own, so a caller
/// that holds its OWN dedicated connection never touches the shared `Mutex<Database>` at all.
/// Every query of the answer reads the same state of the library.
///
/// # Errors
///
/// Returns an error if the read cannot be started or
/// `Database::search_diagrams_display_with_count` fails (a bad filter combination, or the
/// connection itself).
pub(super) fn fetch_diagram_list_from_db(
    db: &Database,
    filters: &FilterSnapshot,
    order: SortOrder,
) -> Result<FetchedDiagramList> {
    fetch_in_snapshot(db, filters, order, || ())
}

/// [`fetch_diagram_list_from_db`], running `between` after the page is read and before its
/// marks are.
fn fetch_in_snapshot(
    db: &Database,
    filters: &FilterSnapshot,
    order: SortOrder,
    between: impl FnOnce(),
) -> Result<FetchedDiagramList> {
    db.in_read_snapshot(|db| {
        let (result, matched_count) = read_page(db, filters, order)?;
        between();
        let ids: Vec<i64> = result.items.iter().map(|item| item.id).collect();
        Ok(with_marks(result, matched_count, read_marks(db, &ids)))
    })?
}

/// The page of the list and the number of all matches.
fn read_page(
    db: &Database,
    filters: &FilterSnapshot,
    order: SortOrder,
) -> Result<(PerformanceSearchResult, usize)> {
    // A tag name that no longer resolves (deleted between the UI reading its chip and this
    // call) is an error, not "no restriction".
    let tag_filter = resolve_tag_filter(db, filters.tag_filter_name.as_deref())?;
    let display = DisplayFilters {
        order,
        local_only: filters.local_only,
        tag_filter,
        id_filter: filters.id_filter.as_deref(),
    };
    // One candidate walk gives both the page and the match count. Decoding the tilt
    // curves twice would cost time (see `Database::search_diagrams_display_with_count`).
    db.search_diagrams_display_with_count(
        &filters.search,
        filter_text(&filters.clean_shape),
        filter_text(&filters.clean_gear),
        &filters.range,
        display,
    )
}

/// The tags and planner marks of some designs.
#[derive(Default)]
struct Marks {
    tags: HashMap<i64, Vec<String>>,
    planner_excluded: BTreeSet<i64>,
    /// One of the two could not be read.
    lost: bool,
}

/// The marks of the designs `ids`, in one query each. A failed lookup is logged and gives
/// none of its kind, so the list stays usable; [`Marks::lost`] says so.
fn read_marks(db: &Database, ids: &[i64]) -> Marks {
    if ids.is_empty() {
        return Marks::default();
    }
    let mut lost = false;
    let tags = db.tags_for_entries(ids).unwrap_or_else(|e| {
        warn!("tags_for_entries failed: {e}");
        lost = true;
        HashMap::new()
    });
    let planner_excluded = db.planner_excluded_among(ids).unwrap_or_else(|e| {
        warn!("planner_excluded_among failed: {e}");
        lost = true;
        BTreeSet::new()
    });
    Marks {
        tags,
        planner_excluded,
        lost,
    }
}

/// The fetched list of a page and its marks.
fn with_marks(
    result: PerformanceSearchResult,
    matched_count: usize,
    mut marks: Marks,
) -> FetchedDiagramList {
    // `ignored` is read straight off the row (`DiagramListItem::ignored`).
    let rows: Vec<DiagramListRow> = result
        .items
        .into_iter()
        .map(|item| {
            let ignored = item.ignored;
            let planner_excluded = marks.planner_excluded.contains(&item.id);
            let tags = marks.tags.remove(&item.id).unwrap_or_default();
            DiagramListRow {
                item,
                ignored,
                planner_excluded,
                tags,
            }
        })
        .collect();

    FetchedDiagramList {
        rows,
        matched_count,
        excluded_for_missing_curves: result.excluded_for_missing_curves,
        marks_lost: marks.lost,
    }
}

/// What a refresh after a library write reads, over one read-only connection: what the panel can
/// offer, then the list for `filters`.
pub(in crate::gui::library) fn fetch_list_and_choices(
    db_mutex: &Arc<Mutex<Database>>,
    filters: &FilterSnapshot,
    order: SortOrder,
) -> (FilterChoices, Result<FetchedDiagramList>) {
    with_read_db(db_mutex, |db| choices_and_list(db, filters, order, || ()))
}

/// The choices and the list of one state of the library, running `between` after the choices
/// are read. When the read cannot be started, the controls keep what they show and the list's
/// line says why.
fn choices_and_list(
    db: &Database,
    filters: &FilterSnapshot,
    order: SortOrder,
    between: impl FnOnce(),
) -> (FilterChoices, Result<FetchedDiagramList>) {
    db.in_read_snapshot(|db| {
        let choices = FilterChoices::read(db);
        between();
        (choices, fetch_diagram_list_from_db(db, filters, order))
    })
    .unwrap_or_else(|error| (FilterChoices::default(), Err(error)))
}

/// The Slint-facing row for one fetched catalogue row.
fn row_to_item(row: DiagramListRow) -> DiagramItem {
    DiagramItem {
        id: slint_id(row.item.id),
        row_revision: super::super::detail::target::local_revision(row.item.updated_at).into(),
        row_url: row.item.url.clone().into(),
        title: row.item.title.into(),
        shape: row.item.shape.unwrap_or_default().into(),
        gear: row.item.index_gear.unwrap_or_default().into(),
        facets: row.item.facets_count.unwrap_or_default().into(),
        designer: row.item.designer_info.unwrap_or_default().into(),
        lw_ratio: row.item.lw_ratio.unwrap_or_default().into(),
        ri: row.item.refractive_index.unwrap_or_default().into(),
        ignored: row.ignored,
        is_local: is_local_url(&row.item.url),
        planner_excluded: row.planner_excluded,
        // This row's tag chips.
        tags: ModelRc::new(VecModel::from(
            row.tags
                .into_iter()
                .map(Into::into)
                .collect::<Vec<SharedString>>(),
        )),
    }
}

/// Gives each of `rows` the tag model of the shown row of the same design, brought up to
/// date in place. Two models are equal only as the same object, so a row with a model of
/// its own would count as changed at every refresh.
fn keep_tag_models(shown: &ModelRc<DiagramItem>, rows: &mut [DiagramItem]) {
    let mut old: HashMap<(i32, SharedString), ModelRc<SharedString>> = shown
        .iter()
        .map(|row| ((row.id, row.row_url), row.tags))
        .collect();
    for row in rows {
        let Some(kept) = old.remove(&(row.id, row.row_url.clone())) else {
            continue;
        };
        let wanted: Vec<SharedString> = row.tags.iter().collect();
        let mut tags = kept.clone();
        push_rows(&kept, wanted, |model| tags = model);
        row.tags = tags;
    }
}

/// Brings the shown list to `rows` in place: a design that stays keeps its row, and a row
/// that shows the same is not touched. `set` is reached only when `shown` cannot be changed.
pub(in crate::gui::library) fn show_rows(
    shown: &ModelRc<DiagramItem>,
    mut rows: Vec<DiagramItem>,
    set: impl FnOnce(ModelRc<DiagramItem>),
) -> RowSync {
    keep_tag_models(shown, &mut rows);
    sync_rows(shown, rows, |row| (row.id, row.row_url.clone()), set)
}

/// What happens to an open tag prompt when the list was refreshed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TagPrompt {
    Stays,
    Closes,
    ClosesAndTells,
}

/// The prompt for the design `entry` (negative for none) holding `text`, over the designs
/// `listed`.
fn tag_prompt_after(entry: i32, text: &str, listed: &[i32]) -> TagPrompt {
    if entry < 0 || listed.contains(&entry) {
        TagPrompt::Stays
    } else if text.trim().is_empty() {
        TagPrompt::Closes
    } else {
        TagPrompt::ClosesAndTells
    }
}

/// Drops an open tag prompt whose design is not among `listed`.
fn settle_tag_prompt(ui: &MainWindow, listed: &[i32]) {
    let model = ui.global::<LibraryModel>();
    let after = tag_prompt_after(model.get_tag_entry_id(), &model.get_tag_text(), listed);
    if after == TagPrompt::Stays {
        return;
    }
    model.set_tag_entry_id(-1);
    model.set_tag_text(SharedString::new());
    if after == TagPrompt::ClosesAndTells {
        show_toast(
            ui,
            "The tag was not added: the design is no longer in the list.",
            MessageKind::Warning,
        );
    }
}

/// Whether the detail pane shows an older state of the selected design than its row in `rows`.
///
/// `selected` is the design whose detail is shown (negative for none), `requested` the one
/// asked for last (different while another design loads) and `detail_revision` the stamp of
/// the detail, empty while no record is in the pane (also while the same design loads again).
fn detail_is_behind(
    selected: i32,
    requested: i32,
    detail_revision: &str,
    rows: &[DiagramItem],
) -> bool {
    selected >= 0
        && selected == requested
        && !detail_revision.is_empty()
        && rows
            .iter()
            .any(|row| row.id == selected && row.row_revision.as_str() != detail_revision)
}

/// Shows a page of the list, of a local or of a remote library, on the UI thread.
///
/// A selected design whose row is newer than its detail pane is selected again, which reloads
/// the pane.
///
/// A selected design that the page does not contain is deselected, and its detail pane is
/// cleared. The design still exists, so nothing else on screen should show it.
///
/// The rows are brought up to date in place (see [`show_rows`]), and the keyboard's cursor
/// stays on its design (see [`after_refresh`]). The match count and the excluded count are
/// always updated.
pub(in crate::gui::library) fn show_page(ui: &MainWindow, page: ListPage) {
    let selected_id = ui.global::<LibraryModel>().get_requested_entry_id();
    if selected_id >= 0 && !page.rows.iter().any(|row| row.id == selected_id) {
        clear_current_detail_display(ui);
    }
    // Answered before the rows move into the model.
    let model = ui.global::<LibraryModel>();
    let selected = model.get_selected_entry_id();
    let behind = detail_is_behind(
        selected,
        model.get_requested_entry_id(),
        &model.get_detail_revision(),
        &page.rows,
    );

    // The cursor's row is read before the rows change.
    let shown = model.get_diagram_list();
    let held = model.get_cursor_id();
    let old_row = shown.iter().position(|row| row.id == held);
    let ids: Vec<i32> = page.rows.iter().map(|row| row.id).collect();
    let sync = show_rows(&shown, page.rows, |new| model.set_diagram_list(new));
    model.set_cursor_id(after_refresh(held, old_row, &ids, sync.refilled));
    settle_tag_prompt(ui, &ids);
    ui.global::<LibraryModel>()
        .set_matched_count(slint_count(page.matched));
    ui.global::<LibraryModel>()
        .set_performance_excluded_count(slint_count(page.excluded));
    if behind {
        ui.global::<LibraryModel>().invoke_select_diagram(selected);
    }
}

/// Applies a locally fetched list to the window, on the UI thread: the page (see
/// [`show_page`]). The Rough Planner is told, so its count of the current filter follows.
pub fn apply_diagram_list_to_ui(ui: &MainWindow, fetched: FetchedDiagramList) {
    show_page(ui, local_page(fetched));
    crate::gui::rough_plan::library_list_changed();
    #[cfg(feature = "ui-harness")]
    crate::harness_support::note_search_landed(
        ui.global::<LibraryModel>().get_local_search_request(),
    );
}

#[cfg(test)]
mod detail_tests;

#[cfg(test)]
mod rows_tests;

#[cfg(test)]
mod snapshot_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DiagramDetailData, gui::window_local};
    use pleochroma_cut_ui_units::on_ui_thread;

    fn row(id: i64, title: &str, tags: &[&str]) -> DiagramListRow {
        DiagramListRow {
            item: DiagramListItem {
                id,
                title: title.to_string(),
                url: format!("local://{id}"),
                design_id: None,
                shape: Some("Round".to_string()),
                index_gear: None,
                facets_count: Some("57+8".to_string()),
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
            tags: tags.iter().map(|&tag| tag.to_string()).collect(),
        }
    }

    fn summary(id: i64, title: &str) -> DesignSummary {
        DesignSummary {
            entry_id: id,
            title: title.to_string(),
            url: "local://7".to_string(),
            design_id: None,
            shape: None,
            index_gear: None,
            facets_count: None,
            designer_info: None,
            lw_ratio: None,
            refractive_index: None,
            volume: None,
            competition_diagram: None,
            ignored: false,
            version: [0; 32],
            design_version: [0; 32],
            concave_tiers: 0,
        }
    }

    /// The "Mine" badge is decided by the vault's own `is_local_url` (the
    /// `local://` prefix, case-sensitive), for a local row and for a remote summary alike; the app
    /// holds no copy of the rule. A mixed-case URL is not a local design's.
    #[test]
    fn the_mine_badge_follows_the_vaults_case_sensitive_local_url_rule() {
        for (url, local) in [
            ("local://7", true),
            ("Local://7", false),
            ("LOCAL://7", false),
            ("https://example.test/7", false),
        ] {
            assert_eq!(is_local_url(url), local, "{url}");
            let mut with_url = row(7, "Seven", &[]);
            with_url.item.url = url.to_string();
            assert_eq!(row_to_item(with_url).is_local, local, "row {url}");
            let summary = DesignSummary {
                url: url.to_string(),
                ..summary(7, "Seven")
            };
            assert_eq!(to_diagram_item(&summary).is_local, local, "summary {url}");
        }
    }

    #[test]
    fn an_open_tag_prompt_after_a_refresh() {
        for (entry, text, listed, expected) in [
            (-1, "", &[1, 2][..], TagPrompt::Stays),
            (2, "opal", &[1, 2][..], TagPrompt::Stays),
            (3, "opal", &[1, 2][..], TagPrompt::ClosesAndTells),
            (3, "", &[1, 2][..], TagPrompt::Closes),
            (3, "opal", &[][..], TagPrompt::ClosesAndTells),
            (3, "  ", &[1][..], TagPrompt::Closes),
        ] {
            assert_eq!(
                tag_prompt_after(entry, text, listed),
                expected,
                "{entry} {text:?} {listed:?}"
            );
        }
    }

    #[test]
    fn a_remote_page_counts_every_match_and_not_only_its_rows() {
        let remote = remote_page(&browse::SearchResults {
            items: vec![summary(7, "Seven"), summary(8, "Eight")],
            matched: 12_000,
            excluded_for_missing_curves: 7,
            capped: true,
        });
        let local = local_page(FetchedDiagramList {
            rows: vec![row(1, "Alpha", &[])],
            matched_count: 12_000,
            excluded_for_missing_curves: 3,
            marks_lost: false,
        });
        let seen = |page: &ListPage| {
            let ids: Vec<i32> = page.rows.iter().map(|item| item.id).collect();
            let titles: Vec<String> = page
                .rows
                .iter()
                .map(|item| item.title.to_string())
                .collect();
            (ids, titles, page.matched, page.excluded)
        };
        assert_eq!(
            seen(&remote),
            (
                vec![7, 8],
                vec!["Seven".to_string(), "Eight".to_string()],
                12_000,
                7
            )
        );
        assert_eq!(
            seen(&local),
            (vec![1], vec!["Alpha".to_string()], 12_000, 3)
        );
    }

    #[test]
    fn a_selected_design_outside_the_page_is_let_go() {
        fn page(ids: &[i64], matched: usize) -> ListPage {
            ListPage {
                rows: ids.iter().map(|&id| row_to_item(row(id, "T", &[]))).collect(),
                matched,
                excluded: 0,
            }
        }
        fn select_seven(ui: &MainWindow) {
            let model = ui.global::<LibraryModel>();
            model.set_requested_entry_id(7);
            model.set_current_detail(DiagramDetailData {
                id: 7,
                title: "Seven".into(),
                ..DiagramDetailData::default()
            });
        }
        fn listed(ui: &MainWindow) -> Vec<i32> {
            let model = ui.global::<LibraryModel>();
            model.get_diagram_list().iter().map(|item| item.id).collect()
        }

        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<LibraryModel>();

            select_seven(&ui);
            show_page(&ui, page(&[1, 2], 2));
            assert_eq!(model.get_requested_entry_id(), -1);
            assert_eq!(model.get_current_detail().id, -1);

            select_seven(&ui);
            show_page(&ui, page(&[7, 8], 2));
            assert_eq!(model.get_requested_entry_id(), 7);
            assert_eq!(model.get_current_detail().id, 7);
            assert_eq!(listed(&ui), [7, 8]);

            select_seven(&ui);
            model.set_requested_entry_id(-1);
            show_page(&ui, page(&[], 0));
            assert_eq!(model.get_current_detail().id, 7);
            assert_eq!(listed(&ui), [] as [i32; 0]);
            assert_eq!(model.get_matched_count(), 0);

            show_page(&ui, page(&[7, 8], 2));
            select_seven(&ui);
            let before = model.get_diagram_list();
            show_page(&ui, page(&[7, 8], 9));
            assert!(model.get_diagram_list() == before, "the model stays");
            assert_eq!(model.get_matched_count(), 9);
            window_local::release_all();
        });
    }
}
