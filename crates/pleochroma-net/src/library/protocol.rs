//! The request/response envelope of the read-only library-sync protocol:
//! [`LibraryRequest`] and its reply [`LibraryResponse`].

use serde::{Deserialize, Serialize};

#[cfg(doc)]
use super::limits::{
    MAX_ASC_TEXT_BYTES, MAX_ATTACHMENT_CONTENT_BYTES, MAX_ATTACHMENT_NAME_BYTES, MAX_FROSTED_TIERS,
    MAX_PERFORMANCE_FILTERS, MAX_REQUEST_TEXT_BYTES,
};
use super::{
    filter::{AttributeRangesWire, RangeFilterWire, SortOrderWire},
    record::{DesignRecord, DesignSummary, FrostedTierWire},
};
use crate::messages::ErrorMsg;

/// One request in the read-only library-sync protocol. Request/response, not streamed like
/// `RENDER`.
///
/// The serving side calls [`Self::validate`] before it uses a request: texts and filter
/// lists have size limits (see [`MAX_REQUEST_TEXT_BYTES`] and [`MAX_PERFORMANCE_FILTERS`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LibraryRequest {
    /// List/search designs -- mirrors
    /// `pleochroma_vault::db::sqlite::Database::search_diagrams_display`'s filters
    /// one-for-one: the sort order and tag chip are carried on this variant, not
    /// silently dropped. The reply carries at most the vault's `SEARCH_RESULT_CAP` (1000
    /// rows) and states how many designs match in all
    /// ([`LibraryResponse::SearchResults::matched_count`]); see [`Self::SearchPage`] for the
    /// paginated form a full-catalogue walk needs instead.
    ///
    /// # Deliberately NOT on the wire: `local_only`, `id_filter`
    ///
    /// `pleochroma_vault::db::sqlite::DisplayFilters` also carries a `local_only`
    /// ("My designs") flag and an `id_filter` (an explicit entry-id allowlist, used by
    /// a local batch action). Neither is meaningful against a remote catalogue:
    /// `local_only` names designs synced under *this* database's own `local://` import
    /// scheme, and `id_filter` names entry ids from *this* database's own rows -- both
    /// are per-database concepts specific to the client's own local vault, not
    /// something a remote worker's catalogue could answer. Sending them would either
    /// be silently ignored server-side or (worse) accidentally match unrelated rows
    /// that happen to share an id in the remote catalogue.
    Search {
        query: String,
        shape_filter: String,
        gear_filter: String,
        range: RangeFilterWire,
        /// Sort order for the results -- see [`SortOrderWire`].
        order: SortOrderWire,
        /// Restricts results to designs carrying this tag, by NAME (never an id: tag
        /// ids are assigned per-database, so an id minted by one catalogue is
        /// meaningless -- and could accidentally collide with an unrelated tag -- in
        /// another). `None` for no restriction. `pleochroma-worker` resolves the name
        /// to its own local tag id via `tag_id_by_name`; a name that worker has never
        /// seen resolves to no restriction, the same tolerance the app itself already
        /// has for an unknown tag.
        tag_filter: Option<String>,
    },
    /// Scalar catalogue facts a search UI needs for its filter controls -- distinct
    /// shapes, distinct gears, attribute range bounds -- mirroring
    /// `Database::get_unique_shapes`/`get_unique_gears`/`get_attribute_ranges`.
    FilterOptions,
    /// Fetch one design's entry + detail + angle settings + attachment metadata.
    FetchDesign { entry_id: i64 },
    /// Fetch one attachment's raw bytes by id -- see the module docs' "Attachments"
    /// section.
    FetchAttachment { attachment_id: i64 },
    /// Keyset-paginated counterpart of [`Self::Search`], for a caller that needs the
    /// WHOLE matching result set (mirrors `Database::search_diagrams_page`: the same
    /// filters as [`Self::Search`] except the sort order, which is by entry id, plus
    /// `cursor`).
    ///
    /// `cursor` is `None` for the first page, or `Some(entry_id)` of the last
    /// [`DesignSummary`] the previous page returned, to continue strictly after it. See
    /// [`LibraryResponse::SearchResultsPage`] for the stop condition and the rules a caller
    /// checks on every page.
    SearchPage {
        query: String,
        shape_filter: String,
        gear_filter: String,
        range: RangeFilterWire,
        cursor: Option<i64>,
        /// Restricts results to designs carrying this tag, by name, exactly as the
        /// `tag_filter` of [`Self::Search`] does. Appended last so every earlier field keeps
        /// its postcard position.
        tag_filter: Option<String>,
    },
    /// Fetch one design's original `.asc` cutting-instructions TEXT (its actual file
    /// bytes, decoded as UTF-8 -- see [`LibraryResponse::DesignSource`]), so a remote
    /// design can be loaded into the local cutting-design editor the same way a
    /// locally-attached `.asc` already is (`gui::editor::loading::design_from_full_record`
    /// on the client; the worker's `serve::library` design-source handler answers it).
    ///
    /// Distinct from [`Self::FetchDesign`]: that reply carries attachment METADATA only
    /// (see the module docs' "Attachments" section), never enough to reconstruct the
    /// design's own real mast values -- only a genuine `.asc` attachment's raw content
    /// has those. Appended here, after [`Self::SearchPage`], rather than inserted
    /// earlier in the enum, so postcard's index-based encoding of every existing variant
    /// is undisturbed.
    FetchDesignSource { entry_id: i64 },
    /// Fetch one design's self-contained native design file (`.psdd`), byte for byte.
    /// It is the only lossless carrier of a concave design: the `.asc` that
    /// [`Self::FetchDesignSource`] returns cannot represent concave tiers, so a client
    /// that wants the real stone loads this instead. Answered by
    /// [`LibraryResponse::DesignNative`], or [`LibraryResponse::DesignNativeNotAvailable`]
    /// for a design with no native attachment. Appended after
    /// [`Self::FetchDesignSource`] so every earlier variant keeps its postcard index.
    FetchDesignNative { entry_id: i64 },
}

/// A worker's reply to one [`LibraryRequest`].
///
/// A reply is read under [`super::MAX_LIBRARY_REPLY_LEN`], and the serving side calls
/// [`Self::validate`] before it writes one: rows, files, names and texts have size limits (the
/// `MAX_*` constants of this module). A client reads with
/// [`crate::client::recv_library_response`], which applies both.
///
/// `Design` is boxed to keep this enum's stack footprint close to its other, smaller
/// variants rather than every [`LibraryResponse`] paying for [`DesignRecord`]'s size;
/// serde boxes/unboxes it transparently, so the wire encoding is unaffected.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LibraryResponse {
    /// Reply to [`LibraryRequest::Search`]. `excluded_for_missing_curves` mirrors
    /// `pleochroma_vault::model::filter::PerformanceSearchResult::excluded_for_missing_curves`
    /// -- designs an active `range.performance` predicate excluded for having no stored
    /// tilt curve to test (not for failing it). `0` when no performance filter is
    /// active; drives the same "N designs hidden" notice `apps/pleochroma-cut` shows.
    SearchResults {
        items: Vec<DesignSummary>,
        excluded_for_missing_curves: u32,
        /// How many designs match the request. `items` holds the first of them, at most
        /// [`super::MAX_SEARCH_ROWS`].
        matched_count: u32,
    },
    FilterOptions {
        shapes: Vec<String>,
        gears: Vec<String>,
        ranges: AttributeRangesWire,
    },
    Design(Box<DesignRecord>),
    Attachment {
        name: String,
        content: Vec<u8>,
    },
    /// [`LibraryRequest::FetchDesign`]/[`FetchAttachment`] named an id this worker's
    /// catalogue has no row for.
    NotFound,
    /// A request-level failure this worker could still form a normal reply for (e.g. a
    /// malformed filter) -- distinct from a transport-level [`crate::messages::NetError`].
    /// Its `code` is from the same shared [`crate::messages::error_codes`] table as every
    /// other `ErrorMsg` (`LIBRARY_FAILED`, `LIBRARY_REQUEST_INVALID`, or
    /// `NO_RENDER_CAPACITY` on a joined worker's connection).
    Error(ErrorMsg),
    /// Reply to [`LibraryRequest::SearchPage`]. `next_cursor` is `Some(last_entry_id)`
    /// of `results`' last element when `results` came back a full page (re-request with
    /// `cursor: next_cursor`), or `None` on the final page (`results` may be empty). A
    /// caller loops until `None`.
    ///
    /// # What a caller checks on every page
    ///
    /// The server is not trusted to end the walk, so a caller that pages through a catalogue
    /// checks, and fails the walk when any of these does not hold:
    ///
    /// - every `entry_id` of `results` is above the request's `cursor` (every id, for the
    ///   first page) and the ids ascend strictly;
    /// - `next_cursor`, when `Some`, equals the last row's `entry_id`, so it is above the
    ///   cursor that was sent and the walk moves forward on every round trip (a page with a
    ///   `next_cursor` and no rows breaks this);
    /// - the rows collected so far stay within a cap the caller sets from what it can hold
    ///   (a second line of defence for a server that keeps every rule above and never ends).
    ///
    /// `excluded_for_missing_curves` has the same meaning as on [`Self::SearchResults`]. It is
    /// always `0` today because no caller pages through a performance-filtered search; the
    /// field is reserved so the layout need not change when one does.
    SearchResultsPage {
        results: Vec<DesignSummary>,
        next_cursor: Option<i64>,
        excluded_for_missing_curves: u32,
    },
    /// Reply to [`LibraryRequest::FetchDesignSource`]: `entry_id`'s real, attached `.asc`
    /// file, decoded as UTF-8 (lossily, same as the client's own local load path -- see
    /// `gui::editor::loading::design_from_full_record`). `file_name` is that attachment's
    /// bare file name, `asc_text` its exact original text. Both are bounded by
    /// [`Self::validate`]: `file_name` by [`MAX_ATTACHMENT_NAME_BYTES`], `asc_text` by
    /// [`MAX_ASC_TEXT_BYTES`], `frosting` by [`MAX_FROSTED_TIERS`] entries.
    ///
    /// `frosting` is what the design states as frosted, by tier position and facet
    /// slot of the schedule `asc_text` describes: `.asc` cannot carry it, so it travels
    /// beside the text (a client builds the design from `asc_text`, then applies it with
    /// `Design::apply_imported_frosting`). Appended last; empty for a design without frosting.
    DesignSource {
        entry_id: i64,
        file_name: String,
        asc_text: String,
        frosting: Vec<FrostedTierWire>,
    },
    /// `entry_id` names a real catalogue entry (unlike [`Self::NotFound`], reused when
    /// `entry_id` itself doesn't exist), but it has no attached `.asc` file to fetch --
    /// see `apps/pleochroma-worker`'s `serve::library::handle_request` for how it's
    /// distinguished from [`Self::NotFound`] server-side (this crate never depends on
    /// that binary, so it can't be linked from here). A remote design with only a
    /// reconstructed (placeholder, every mast `0.0`) schedule has nothing genuine here
    /// to send.
    DesignSourceNotAvailable,
    /// Reply to [`LibraryRequest::FetchDesignNative`]: `entry_id`'s native design file.
    /// `content` is the attachment's raw bytes, undecoded -- the client parses it with
    /// the same reader a local file goes through, so a design loads identically either
    /// way. `content` is bounded by [`MAX_ATTACHMENT_CONTENT_BYTES`] and `file_name` by
    /// [`MAX_ATTACHMENT_NAME_BYTES`], like [`Self::Attachment`] (see [`Self::validate`]).
    DesignNative {
        entry_id: i64,
        file_name: String,
        content: Vec<u8>,
    },
    /// `entry_id` names a real catalogue entry that has no native design-file
    /// attachment (the counterpart of [`Self::DesignSourceNotAvailable`]).
    DesignNativeNotAvailable,
    /// Reply to [`LibraryRequest::FetchDesign`] for a design with stored rows that do not
    /// decode: the record without them. `left_out` names each missing row. The record is for
    /// showing only: a client must never write a design from it, which is why it does not
    /// travel as [`Self::Design`]. Appended last; a sound design is answered with [`Self::Design`].
    IncompleteDesign {
        record: Box<DesignRecord>,
        left_out: Vec<String>,
    },
    /// Reply to [`LibraryRequest::FilterOptions`] when stored values that do not decode are
    /// left out of `ranges`. `left_out` names each of them. Appended last; the other fields are
    /// those of [`Self::FilterOptions`].
    IncompleteFilterOptions {
        shapes: Vec<String>,
        gears: Vec<String>,
        ranges: AttributeRangesWire,
        left_out: Vec<String>,
    },
}
