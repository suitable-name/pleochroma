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

/// Maps a shape or gear choice as a front end holds it to the filter the search takes.
///
/// The empty text and the literal `"All"` mean "no filter" in a front end and give `None`; any
/// other text restricts and gives `Some(text)`. Inside the vault `None` is the only way to say
/// "no filter", so a shape that is itself named "All" is reachable only through a caller that does
/// not use this function.
#[must_use]
pub fn filter_text(text: &str) -> Option<&str> {
    (!text.is_empty() && text != "All").then_some(text)
}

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
#[expect(
    clippy::cast_possible_wrap,
    reason = "the cap is 1000, far inside the i64 range, and a const cannot use try_from"
)]
pub const SEARCH_RESULT_CAP: i64 = crate::local::search::SEARCH_RESULT_CAP as i64;
