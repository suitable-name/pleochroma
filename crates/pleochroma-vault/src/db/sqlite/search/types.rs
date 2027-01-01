//! Small value types the search/display queries in [`super`] are parameterized over:
//! the sort order a caller can choose, and the argument-bundling structs that keep the
//! functions taking them under clippy's `too_many_arguments` lint.

/// Sort order for [`crate::db::sqlite::Database::search_diagrams_display`] -- the
/// library panel's sort selector (the tag/collection half is deliberately out of scope
/// here).
///
/// The one definition of the orders is [`crate::local::search::SortOrder`], which the in-memory
/// search sorts by too; this module only says how each is written in SQL. `#[default]` is
/// [`SortOrder::CatalogueOrder`], the `de.id ASC` order every other search in this module uses.
///
/// - `CatalogueOrder`: `de.id ASC`, insertion order.
/// - `Title`: A-Z by `sort_key(title)`, ignoring case (Unicode-aware) and the accents of Latin
///   letters.
/// - `Newest`: `diagram_entries.created_at` descending. A row that predates that column
///   (`NULL`) sorts last -- SQLite already orders `NULL` after every non-null value in `DESC`,
///   so no extra `CASE` is needed.
/// - `RecentlyEdited`: `diagram_entries.updated_at` descending, `NULL` last as well.
pub use crate::local::search::SortOrder;

impl SortOrder {
    /// The `ORDER BY` clause text for this order, appended directly after
    /// [`super::predicate::build_search_predicate`]'s `WHERE` clause -- every variant is
    /// a fixed literal, never built from caller input, so this is safe to interpolate.
    pub(super) const fn order_by_sql(self) -> &'static str {
        match self {
            Self::CatalogueOrder => " ORDER BY de.id ASC ",
            Self::Title => " ORDER BY sort_key(de.title) ASC, de.id ASC ",
            Self::Newest => " ORDER BY de.created_at DESC, de.id DESC ",
            Self::RecentlyEdited => " ORDER BY de.updated_at DESC, de.id DESC ",
        }
    }
}

/// [`crate::db::sqlite::Database::search_diagrams_display`]/
/// [`crate::db::sqlite::Database::count_matching_diagrams`]'s sort/restriction options.
///
/// Bundled into one value purely to keep those two public functions under clippy's
/// `too_many_arguments` lint -- same reasoning as [`DisplayPage`], which this
/// expands into once `offset`/`limit` are known for a given page.
#[derive(Debug, Clone, Copy, Default)]
pub struct DisplayFilters<'a> {
    /// Sort direction.
    pub order: SortOrder,
    /// "My designs" restriction.
    pub local_only: bool,
    /// Tag chip restriction, `None` for no restriction.
    pub tag_filter: Option<i64>,
    /// "Show these N" restriction to an explicit id set, `None`/empty for no restriction.
    pub id_filter: Option<&'a [i64]>,
}

/// One page of a keyset walk ([`crate::db::sqlite::Database::search_diagrams_keyset`]).
#[derive(Debug, Clone, Copy)]
pub struct KeysetPage {
    /// The last id of the previous page; `None` for the first page.
    pub after_id: Option<i64>,
    /// The page size.
    pub limit: i64,
    /// Restricts the walk to the designs carrying this tag id, `None` for no restriction.
    pub tag_filter: Option<i64>,
}

/// Maps a shape or gear choice as a front end holds it to the filter the search takes: the
/// the text is trimmed, then blank text and the literal `"All"` give `None`, any other text
/// `Some(trimmed)`.
///
/// The definition is [`crate::local::search::filter_text`], which is not gated by the `sqlite`
/// feature, so the in-memory search resolves its filter text with the very same function.
pub use crate::local::search::filter_text;

/// Bundles [`crate::db::sqlite::Database::search_diagrams_page_raw_ordered`]'s order,
/// restriction and size parameters, to keep that function under clippy's
/// `too_many_arguments` lint.
#[derive(Debug, Clone, Copy)]
pub(super) struct DisplayPage<'a> {
    pub(super) order: SortOrder,
    pub(super) local_only: bool,
    /// Restricts the page to designs carrying this tag id, `None` for no tag
    /// restriction. See [`super::predicate::build_search_predicate`]'s own doc
    /// comment for the predicate this adds.
    pub(super) tag_filter: Option<i64>,
    /// Restricts the page to exactly these entry ids (the "show
    /// these N" batch-import case), `None`/empty for no restriction. Borrowed, not
    /// owned: every caller already holds the id list (`imported_ids`, or a UI
    /// property read once per query) for at least as long as the query runs, so
    /// cloning it into every `DisplayPage` a multi-page performance-filter walk
    /// builds would be pure waste.
    pub(super) id_filter: Option<&'a [i64]>,
    pub(super) limit: i64,
}

/// Maximum rows [`crate::db::sqlite::Database::search_diagrams`] and friends will
/// return.
///
/// Also the default page size a mirror walking
/// [`crate::db::sqlite::Database::search_diagrams_page`] is sized around
/// (`apps/pleochroma-worker`'s `SearchPage` handler uses the same value).
///
/// [`crate::local::search::SEARCH_RESULT_CAP`] as the `i64` SQL's `LIMIT` takes: one value for
/// both searches.
///
/// Converted through the value's own bytes, so no `as` cast is needed in a `const`: the build
/// fails if the cap ever leaves the `i64` range (the two caps are pinned equal by
/// `the_result_cap_matches_the_sql_search` in `local::search::parity_tests`).
pub const SEARCH_RESULT_CAP: i64 = {
    let bytes = (crate::local::search::SEARCH_RESULT_CAP as u64).to_le_bytes();
    assert!(bytes[7] < 0x80, "the search result cap fits an i64");
    i64::from_le_bytes(bytes)
};
