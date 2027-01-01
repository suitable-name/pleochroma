//! The pure verdicts of the library demonstrations' waits.
//!
//! No window and no app state, so the crate's own unit tests judge them (`cargo test
//! --workspace`); the tutorial video harness (`tests/tutorial_videos`) calls them with what it
//! read from the app and with the entries it read from the library file itself.

use pleochroma_vault::local::search::SEARCH_RESULT_CAP;

/// One library entry, as read from the library file.
#[derive(Clone, Debug, Default)]
pub struct LibraryEntry {
    /// The entry id.
    pub id: i64,
    /// The title.
    pub title: String,
    /// The designer as printed.
    pub designer_info: String,
    /// The designer's name alone.
    pub designer: String,
    /// The design id of the source catalogue.
    pub design_id: String,
    /// The notes of the tiers.
    pub notes: String,
    /// The shape.
    pub shape: Option<String>,
    /// The index gear.
    pub gear: Option<String>,
    /// The refractive index.
    pub ri: Option<f64>,
    /// The creation time.
    pub created_at: Option<i64>,
    /// Whether the design is ignored.
    pub ignored: bool,
}

/// The search and filters of one query, as the lesson chose them.
#[derive(Clone, Debug, Default)]
pub struct LibraryFilter {
    /// The text of the search box.
    pub search: String,
    /// The chosen shape; `None` for all shapes.
    pub shape: Option<String>,
    /// The chosen gear; `None` for all gears.
    pub gear: Option<String>,
    /// The lowest refractive index to keep, when the handle left the data edge.
    pub ri_min: Option<f64>,
    /// The highest refractive index to keep, when the handle left the data edge.
    pub ri_max: Option<f64>,
    /// Sorted by creation time (newest first) instead of catalogue order.
    pub newest_first: bool,
    /// Ignored designs are listed too.
    pub include_ignored: bool,
}

/// The page a query has to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpectedPage {
    /// The ids of the listed rows, in order.
    pub ids: Vec<i64>,
    /// How many designs match, beyond the page too.
    pub matched: usize,
    /// How many designs the library holds.
    pub total: usize,
}

/// Lower case, with curly quotes and dashes written plainly (as the search folds text).
fn fold(text: &str) -> String {
    text.chars()
        .map(|ch| match ch {
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201c}' | '\u{201d}' => '"',
            '\u{2013}' | '\u{2014}' => '-',
            other => other,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

fn matches_search(entry: &LibraryEntry, search: &str) -> bool {
    let needle = search.trim();
    if needle.is_empty() {
        return true;
    }
    let folded = fold(needle);
    let plain = needle.to_ascii_lowercase();
    [&entry.title, &entry.designer_info, &entry.designer]
        .iter()
        .any(|text| fold(text).contains(&folded))
        || [&entry.design_id, &entry.notes]
            .iter()
            .any(|text| text.to_ascii_lowercase().contains(&plain))
}

fn matches_filter(entry: &LibraryEntry, filter: &LibraryFilter) -> bool {
    let chosen =
        |wanted: &Option<String>, held: &Option<String>| wanted.is_none() || wanted == held;
    let ri_inside = filter
        .ri_min
        .is_none_or(|min| entry.ri.is_some_and(|ri| ri >= min))
        && filter
            .ri_max
            .is_none_or(|max| entry.ri.is_some_and(|ri| ri <= max));
    matches_search(entry, &filter.search)
        && chosen(&filter.shape, &entry.shape)
        && chosen(&filter.gear, &entry.gear)
        && ri_inside
        && (filter.include_ignored || !entry.ignored)
}

/// The page `filter` has to show over `entries`.
///
/// The page ends at the size of a page of the vault's search.
#[must_use]
pub fn expected_page(entries: &[LibraryEntry], filter: &LibraryFilter) -> ExpectedPage {
    let mut listed: Vec<&LibraryEntry> = entries
        .iter()
        .filter(|entry| matches_filter(entry, filter))
        .collect();
    if filter.newest_first {
        // Newest first, ties by id descending, a missing time last.
        listed.sort_by_key(|entry| std::cmp::Reverse((entry.created_at, entry.id)));
    } else {
        listed.sort_by_key(|entry| entry.id);
    }
    ExpectedPage {
        matched: listed.len(),
        total: entries.len(),
        ids: listed.iter().take(SEARCH_RESULT_CAP).map(|entry| entry.id).collect(),
    }
}

/// Whether the list shows exactly `expected`: the same rows in the same order and the same
/// counts.
#[must_use]
pub fn page_shown(expected: &ExpectedPage, ids: &[i32], matched: i32, total: i32) -> bool {
    usize::try_from(matched) == Ok(expected.matched)
        && usize::try_from(total) == Ok(expected.total)
        && ids.len() == expected.ids.len()
        && ids
            .iter()
            .zip(&expected.ids)
            .all(|(shown, wanted)| i64::from(*shown) == *wanted)
}

/// Which record, of which source, a detail pane shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DetailSource<'a> {
    /// The entry id.
    pub id: i32,
    /// The record's url, which names its source.
    pub url: &'a str,
    /// The revision stamp.
    pub revision: &'a str,
    /// The library source epoch.
    pub source_epoch: i32,
}

/// Whether the detail pane has committed the detail of the requested row.
///
/// The same id alone is not enough: another source holds other records under the same numbers.
#[must_use]
pub fn detail_committed(wanted: DetailSource<'_>, shown: DetailSource<'_>) -> bool {
    !shown.revision.is_empty() && wanted == shown
}
