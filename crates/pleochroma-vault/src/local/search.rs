//! A pure search/filter/sort engine over in-memory library summary records.
//!
//! It has the same semantics as the SQLite search (`db::sqlite::search`, built by its
//! `build_search_predicate`), without `rusqlite`, threads or the filesystem, so it builds for
//! `wasm32-unknown-unknown` and runs over whatever a browser store holds. The pieces:
//!
//! - [`SearchRecord`]: the fields the filters read, with [`SearchRecord::from_parts`] and
//!   `From<&FullDiagramRecord>` to build one from the vault model types.
//! - [`fold`] and [`sort_key`]: the case, curly-quote and dash folding the free-text title and
//!   designer match goes through, and the key the title sort and the tag lists order by. The
//!   SQLite store registers them as its `fold()` and `sort_key()` SQL functions, so there is one
//!   definition of each.
//! - [`SortOrder`] and [`SEARCH_RESULT_CAP`]: the sort orders and the page size of both
//!   searches (the SQLite store re-exports the sort order and states the cap as an `i64`).
//! - [`search`] and [`matching_ids`]: the filtered, sorted, capped page and the uncapped id
//!   walk.
//!
//! # Semantics shared with the SQL search
//!
//! - Free text is a literal substring match (`%`, `_` and `\` are ordinary characters). The
//!   title, the designer text and the split designer name compare through [`fold`]; the design
//!   id and each tier's notes compare ASCII-case-insensitively only, like a plain SQLite `LIKE`.
//! - The shape filter is an exact, case-sensitive comparison. The gear filter compares numbers.
//! - A range bound on an attribute a record does not have excludes the record.
//! - Ignored designs are excluded unless [`RangeFilter::include_ignored`].
//! - "My designs" is a `local://` url prefix, case-sensitive like the SQL `GLOB` and the
//!   url column's `BINARY` collation.
//!
//! # Differences from the SQL search
//!
//! - The engine holds no tilt curves. A non-empty
//!   [`RangeFilter::performance`] therefore matches nothing, and
//!   [`SearchOutcome::excluded_for_missing_curves`] counts the designs that passed every other
//!   filter, exactly what the SQL search reports for a library without curves.
//! - A numeric attribute whose stored text is not a number reads as absent
//!   ([`SearchRecord::from_parts`]); SQLite would keep the text and order it after every number.
//! - The gear filter reads whole-number text (`"96"`, `"96.0"`): SQLite compares through column
//!   affinity, so `"1e2"` matches a gear of 100 there and matches nothing here.
//! - Tags are matched by name (ASCII-case-insensitive, the `tags.name` collation), not by id.
//! - A record built from a [`FullDiagramRecord`] counts its concave tiers from the tool rows of
//!   its angle table; the SQL search reads the stored column.
//! - Numbers are parsed here from the stored text; SQLite holds them as `REAL`, so a value
//!   exactly on a range bound can fall on the other side by the last bit.

use crate::model::{
    angle::AngleSetting,
    detail::FacetingDiagramDetail,
    entry::{FacetingDiagramEntry, FullDiagramRecord},
    facets::parse_facets_count,
    filter::RangeFilter,
};
use std::cmp::Ordering;

mod filter;
#[cfg(all(test, feature = "sqlite"))]
mod parity_tests;
#[cfg(test)]
mod tests;

pub use filter::filter_text;
use filter::{Filter, parse_integer, parse_real};

/// The most records [`search`] returns in [`SearchOutcome::items`].
///
/// The SQL search's `SEARCH_RESULT_CAP` is this value as an `i64`.
pub const SEARCH_RESULT_CAP: usize = 1000;

/// The url scheme every locally imported design carries (`local://<file name>`).
const LOCAL_URL_PREFIX: &str = "local://";

/// Sort order of a [`search`] result, and of the SQL search (`db::sqlite::SortOrder` is this
/// type).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortOrder {
    /// Entry id ascending (insertion order), the default.
    #[default]
    CatalogueOrder,
    /// Title A-Z by [`sort_key`] (case-insensitive, Unicode-aware, and ignoring the accents of
    /// Latin letters: "Émeraude" sorts as "Emeraude"), then id.
    Title,
    /// Most recently created first; a record without `created_at` sorts last.
    Newest,
    /// Most recently edited first; a record without `updated_at` sorts last.
    RecentlyEdited,
}

/// The sort and restriction options of a [`search`] call.
///
/// Mirrors the SQL search's `DisplayFilters`, except that the tag is named, not numbered.
#[derive(Debug, Clone, Copy, Default)]
pub struct SearchOptions<'a> {
    /// Sort order.
    pub order: SortOrder,
    /// Keep only designs whose url starts with `local://` ("My designs").
    pub local_only: bool,
    /// Keep only designs carrying this tag (compared ASCII-case-insensitively); `None` for no
    /// restriction.
    pub tag_filter: Option<&'a str>,
    /// Keep only these entry ids; `None` or empty for no restriction.
    pub id_filter: Option<&'a [i64]>,
}

/// One design as the search reads it: identity, the filterable attributes and its side data.
///
/// Numeric attributes are parsed numbers (the SQL columns are numeric); `None` means the
/// design does not state the attribute. A design with no detail row is a record with every
/// attribute `None` (`SearchRecord::default()` plus an id, title and url).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SearchRecord {
    /// The entry id (`diagram_entries.id`, or the browser store's key).
    pub id: i64,
    /// The display title.
    pub title: String,
    /// The identity url (`local://<file name>` for a local design).
    pub url: String,
    /// The scraped source's design-id text.
    pub design_id: Option<String>,
    /// The shape name.
    pub shape: Option<String>,
    /// The gear-tooth count.
    pub index_gear: Option<i64>,
    /// The main facet count (the part of `"55+6"` before the girdle count).
    pub facets: Option<i64>,
    /// The refractive index.
    pub refractive_index: Option<f64>,
    /// The length/width ratio.
    pub lw_ratio: Option<f64>,
    /// The volume.
    pub volume: Option<f64>,
    /// The free-text `"Designer; citation"` string.
    pub designer_info: Option<String>,
    /// The designer name alone.
    pub designer: Option<String>,
    /// How many tiers are concave (tool-cut); `0` for a planar design.
    pub concave_tiers: u32,
    /// The owner marked the design ignored.
    pub ignored: bool,
    /// Each tier's free-text notes.
    pub notes: Vec<String>,
    /// The names of the tags the design carries.
    pub tags: Vec<String>,
    /// Creation time (any monotonic unit; seconds in the SQL store), `None` if unknown.
    pub created_at: Option<i64>,
    /// Last-edit time, `None` if unknown.
    pub updated_at: Option<i64>,
}

/// The text fields of a detail row, borrowed, for [`SearchRecord::assemble`].
struct DetailText<'a> {
    shape: Option<&'a str>,
    designer_info: Option<&'a str>,
    designer: Option<&'a str>,
    refractive_index: Option<&'a str>,
    lw_ratio: Option<&'a str>,
    volume: Option<&'a str>,
    index_gear: Option<&'a str>,
    facets_count: Option<&'a str>,
    angle_settings: &'a [AngleSetting],
    concave_tiers: u32,
}

impl SearchRecord {
    /// A record for entry `id` from its `entry` and `detail` rows.
    ///
    /// The numeric text fields are parsed like the SQL columns read them: surrounding
    /// whitespace is ignored, text that is not a number (a European `"1,76"`) is absent, the
    /// facet count is the main part of `"55+6"` ([`parse_facets_count`]), and a gear written
    /// `"96.0"` is 96. `ignored`, tags and timestamps start empty; set them with
    /// [`Self::with_ignored`], [`Self::with_tags`] and [`Self::with_timestamps`].
    #[must_use]
    pub fn from_parts(
        id: i64,
        entry: &FacetingDiagramEntry,
        detail: &FacetingDiagramDetail,
    ) -> Self {
        Self::assemble(
            id,
            &entry.title,
            &entry.url,
            Some(entry.design_id.as_str()),
            &DetailText {
                shape: detail.shape.as_deref(),
                designer_info: detail.designer_info.as_deref(),
                designer: detail.designer.as_deref(),
                refractive_index: detail.refractive_index.as_deref(),
                lw_ratio: detail.lw_ratio.as_deref(),
                volume: detail.volume.as_deref(),
                index_gear: detail.index_gear.as_deref(),
                facets_count: detail.facets_count.as_deref(),
                angle_settings: &detail.angle_settings_table,
                concave_tiers: detail.concave_tiers,
            },
        )
    }

    /// This record marked ignored (or not).
    #[must_use]
    pub const fn with_ignored(mut self, ignored: bool) -> Self {
        self.ignored = ignored;
        self
    }

    /// This record carrying the tags `tags` (names).
    #[must_use]
    pub fn with_tags<S: AsRef<str>>(mut self, tags: &[S]) -> Self {
        self.tags = tags.iter().map(|t| t.as_ref().to_owned()).collect();
        self
    }

    /// This record with its creation and last-edit times.
    #[must_use]
    pub const fn with_timestamps(
        mut self,
        created_at: Option<i64>,
        updated_at: Option<i64>,
    ) -> Self {
        self.created_at = created_at;
        self.updated_at = updated_at;
        self
    }

    fn assemble(
        id: i64,
        title: &str,
        url: &str,
        design_id: Option<&str>,
        detail: &DetailText<'_>,
    ) -> Self {
        Self {
            id,
            title: title.to_owned(),
            url: url.to_owned(),
            design_id: design_id.filter(|d| !d.is_empty()).map(str::to_owned),
            shape: detail.shape.map(str::to_owned),
            index_gear: detail.index_gear.and_then(parse_integer),
            facets: parse_facets_count(detail.facets_count).0,
            refractive_index: parse_real(detail.refractive_index),
            lw_ratio: parse_real(detail.lw_ratio),
            volume: parse_real(detail.volume),
            designer_info: detail.designer_info.map(str::to_owned),
            designer: detail.designer.map(str::to_owned),
            concave_tiers: detail.concave_tiers,
            ignored: false,
            notes: detail
                .angle_settings
                .iter()
                .map(|a| a.notes.clone())
                .collect(),
            tags: Vec::new(),
            created_at: None,
            updated_at: None,
        }
    }
}

/// A record from a full record read back from the store.
///
/// A full record does not carry its concave tier count, so it is the number of tiers with a
/// tool; ignored, tags and timestamps start empty, like [`SearchRecord::from_parts`].
impl From<&FullDiagramRecord> for SearchRecord {
    fn from(record: &FullDiagramRecord) -> Self {
        let concave = record
            .angle_settings
            .iter()
            .filter(|a| a.tool.is_some())
            .count();
        Self::assemble(
            record.entry_id,
            &record.title,
            &record.url,
            record.design_id.as_deref(),
            &DetailText {
                shape: record.shape.as_deref(),
                designer_info: record.designer_info.as_deref(),
                designer: record.designer.as_deref(),
                refractive_index: record.refractive_index.as_deref(),
                lw_ratio: record.lw_ratio.as_deref(),
                volume: record.volume.as_deref(),
                index_gear: record.index_gear.as_deref(),
                facets_count: record.facets_count.as_deref(),
                angle_settings: &record.angle_settings,
                concave_tiers: u32::try_from(concave).unwrap_or(u32::MAX),
            },
        )
    }
}

/// The result of a [`search`].
#[derive(Debug, Clone)]
pub struct SearchOutcome<'a> {
    /// The matching records in the requested order, at most [`SEARCH_RESULT_CAP`].
    pub items: Vec<&'a SearchRecord>,
    /// How many records match in total, uncapped.
    pub total: usize,
    /// How many records matched every filter except [`RangeFilter::performance`] but were
    /// dropped because a performance filter is active and no curves exist; `0` otherwise.
    pub excluded_for_missing_curves: usize,
}

/// Folds `text` for a typography- and case-insensitive substring comparison.
///
/// It lowercases (Unicode-aware) and maps the curly quotes U+2018/U+2019 to `'`, U+201C/U+201D
/// to `"` and the en and em dashes U+2013/U+2014 to `-`. Not a normalization: the list is a
/// small fixed one, and `%`, `_` and `\` pass through unchanged (so the `LIKE` wildcards and
/// the `ESCAPE '\'` character of the SQL search survive folding). The SQLite store registers
/// this function as its `fold()` SQL function.
#[must_use]
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    push_folded(text, &mut out);
    out
}

/// [`fold`] into a reused buffer: `out` is cleared and holds the folded `text`.
fn fold_into(text: &str, out: &mut String) {
    out.clear();
    push_folded(text, out);
}

fn push_folded(text: &str, out: &mut String) {
    out.extend(folded_chars(text));
}

/// The characters of `text` as [`fold`] gives them, one by one.
fn folded_chars(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars().flat_map(|ch| {
        let mapped = match ch {
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201c}' | '\u{201d}' => '"',
            '\u{2013}' | '\u{2014}' => '-',
            other => other,
        };
        mapped.to_lowercase()
    })
}

/// The text a title or tag name is ordered by.
///
/// The text is [`fold`]ed, with every accented Latin letter replaced by its base letter, so
/// "Émeraude" sorts between "Diamond" and "Fancy" and not after "Zircon". Letters outside the
/// table keep their folded code point.
///
/// The SQLite store registers this function as its `sort_key()` SQL function, so the SQL title
/// sort and the sort of [`search`] order by the same key.
#[must_use]
pub fn sort_key(text: &str) -> String {
    folded_chars(text).map(base_letter).collect()
}

/// The unaccented lower-case letter for an accented Latin lower-case letter of Latin-1
/// Supplement or Latin Extended-A, `ch` itself for anything else.
const fn base_letter(ch: char) -> char {
    match ch {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
        'ĺ' | 'ļ' | 'ľ' | 'ł' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' => 's',
        'ţ' | 'ť' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        other => other,
    }
}

/// Whether `url` is a locally imported design's (`local://` prefix, case-sensitive).
#[must_use]
pub fn is_local_url(url: &str) -> bool {
    url.starts_with(LOCAL_URL_PREFIX)
}

/// The records matching the filters, sorted and capped.
///
/// `query` is trimmed; empty means no text filter. `shape_filter` and `gear_filter` are
/// ignored when empty or `"All"`. See the module docs for the semantics.
#[must_use]
pub fn search<'a>(
    records: &'a [SearchRecord],
    query: &str,
    shape_filter: &str,
    gear_filter: &str,
    range: &RangeFilter,
    options: SearchOptions<'_>,
) -> SearchOutcome<'a> {
    let filter = Filter::new(query, shape_filter, gear_filter, range, options);
    let mut scratch = String::new();
    let mut matches: Vec<&SearchRecord> = records
        .iter()
        .filter(|r| filter.accepts(r, &mut scratch))
        .collect();
    if !range.performance.is_empty() {
        return SearchOutcome {
            items: Vec::new(),
            total: 0,
            excluded_for_missing_curves: matches.len(),
        };
    }
    let total = matches.len();
    keep_first_sorted(&mut matches, options.order, SEARCH_RESULT_CAP);
    SearchOutcome {
        items: matches,
        total,
        excluded_for_missing_curves: 0,
    }
}

/// Every matching entry id in catalogue order, with no [`SEARCH_RESULT_CAP`] truncation.
///
/// The sort in `options` is ignored, like the SQL search's id walk. Empty when a performance
/// filter is active.
#[must_use]
pub fn matching_ids(
    records: &[SearchRecord],
    query: &str,
    shape_filter: &str,
    gear_filter: &str,
    range: &RangeFilter,
    options: SearchOptions<'_>,
) -> Vec<i64> {
    if !range.performance.is_empty() {
        return Vec::new();
    }
    let filter = Filter::new(query, shape_filter, gear_filter, range, options);
    let mut scratch = String::new();
    let mut ids: Vec<i64> = records
        .iter()
        .filter(|r| filter.accepts(r, &mut scratch))
        .map(|r| r.id)
        .collect();
    ids.sort_unstable();
    ids
}

/// The order `order` puts two records in; every order ends in the id, so it is total.
fn compare(order: SortOrder, a: &SearchRecord, b: &SearchRecord) -> Ordering {
    match order {
        SortOrder::CatalogueOrder => a.id.cmp(&b.id),
        // The SQL search orders by `sort_key(title)`, a text compared by UTF-8 bytes, which is
        // the order of the code points compared here, without building either key.
        SortOrder::Title => folded_chars(&a.title)
            .map(base_letter)
            .cmp(folded_chars(&b.title).map(base_letter))
            .then_with(|| a.id.cmp(&b.id)),
        // `None < Some`, so the reversed comparison puts a missing time last, like SQL `DESC`.
        SortOrder::Newest => b
            .created_at
            .cmp(&a.created_at)
            .then_with(|| b.id.cmp(&a.id)),
        SortOrder::RecentlyEdited => b
            .updated_at
            .cmp(&a.updated_at)
            .then_with(|| b.id.cmp(&a.id)),
    }
}

/// Cuts `matches` down to its first `keep` records in `order` and sorts those.
///
/// The records past `keep` are separated out first (an average linear pass), so a library
/// larger than the cap does not pay for sorting every match.
fn keep_first_sorted(matches: &mut Vec<&SearchRecord>, order: SortOrder, keep: usize) {
    if keep > 0 && matches.len() > keep {
        matches.select_nth_unstable_by(keep - 1, |a, b| compare(order, a, b));
    }
    matches.truncate(keep);
    matches.sort_by(|a, b| compare(order, a, b));
}
