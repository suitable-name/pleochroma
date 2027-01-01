//! Per-[`LibraryRequest`](pleochroma_net::library::LibraryRequest)-variant handlers: search, filter
//! options, keyset-paginated search, and the `.asc` design-source lookup.
//!
//! [`super::handle_request`] dispatches to these; [`db_error`] is the shared "log in full, report
//! generically" helper every handler here uses on a database failure.

use pleochroma_net::{
    library::{LibraryResponse, RangeFilterWire, SortOrderWire},
    messages::{ErrorMsg, error_codes},
};
use pleochroma_vault::{
    db::sqlite::{Database, DisplayFilters, KeysetPage, SortOrder, filter_text},
    model::{
        damaged::{DamagedItem, DamagedRow, DamagedRows},
        frosting::StoredTierFrosting,
    },
};

use super::convert::{filter_options_reply, from_range_wire, to_frosting_wire, to_summary};

/// `LibraryResponse::Error` code for a library request refused before any database work,
/// currently an out-of-range `tilt_radius_deg` (see [`super::convert::from_range_wire`]).
///
/// An alias of [`error_codes::LIBRARY_REQUEST_INVALID`]. It differs from
/// [`LIBRARY_ERROR_CODE`] so a client can tell a malformed request from a server failure.
pub const LIBRARY_VALIDATION_ERROR_CODE: u32 = error_codes::LIBRARY_REQUEST_INVALID;

/// `LibraryResponse::Error` code for a `LibraryRequest` that failed on this server's side.
///
/// An alias of [`error_codes::LIBRARY_FAILED`], unique across the shared table (see
/// [`LIBRARY_VALIDATION_ERROR_CODE`]).
pub const LIBRARY_ERROR_CODE: u32 = error_codes::LIBRARY_FAILED;

/// Handles [`LibraryRequest::Search`](pleochroma_net::library::LibraryRequest::Search)
/// with `Database::search_diagrams_display_with_count`, so sort order, tag filter and match
/// count agree with a local search.
///
/// `tag_filter` is a tag name, not an id, since ids are local to each database. It is
/// resolved with [`Database::tag_id_by_name`]; an unknown name resolves to `None` (no
/// restriction) rather than an error.
///
/// `local_only` and `id_filter` on [`DisplayFilters`] are always `false`/`None` here:
/// they name client-local concepts that never cross the wire.
pub(super) fn search(
    db: &Database,
    query: &str,
    shape_filter: &str,
    gear_filter: &str,
    range: &RangeFilterWire,
    order: SortOrderWire,
    tag_filter: Option<&str>,
) -> LibraryResponse {
    let range = match from_range_wire(range) {
        Ok(r) => r,
        Err(error) => return LibraryResponse::Error(error),
    };
    let tag_filter = match resolve_tag(db, tag_filter) {
        Ok(id) => id,
        Err(error) => return LibraryResponse::Error(error),
    };
    let filters = DisplayFilters {
        order: sort_order_from_wire(order),
        local_only: false,
        tag_filter,
        id_filter: None,
    };
    match db.search_diagrams_display_with_count(
        query,
        filter_text(shape_filter),
        filter_text(gear_filter),
        &range,
        filters,
    ) {
        Ok((result, count)) => LibraryResponse::SearchResults {
            items: result.items.into_iter().map(to_summary).collect(),
            // An uncapped `COUNT(*)` of the designs left out; saturates rather than wraps.
            excluded_for_missing_curves: u32::try_from(result.excluded_for_missing_curves)
                .unwrap_or(u32::MAX),
            // Every match, those past the row limit included.
            matched_count: u32::try_from(count).unwrap_or(u32::MAX),
        },
        Err(e) => db_error("search_diagrams_display_with_count", &e),
    }
}

/// Resolves a request's tag name to this database's tag id. An unknown name resolves to
/// `None` (no restriction), as does no name at all.
///
/// `Err` carries the message of a failed lookup's [`LibraryResponse::Error`].
fn resolve_tag(db: &Database, tag_filter: Option<&str>) -> Result<Option<i64>, ErrorMsg> {
    match tag_filter.map(|name| db.tag_id_by_name(name)) {
        Some(Ok(id)) => Ok(id),
        Some(Err(e)) => Err(db_failure("tag_id_by_name", &e)),
        None => Ok(None),
    }
}

/// Maps a wire [`SortOrderWire`] onto the vault's local [`SortOrder`]. A plain
/// `match`, not a shared derive, since the two types deliberately live in different
/// crates -- see [`SortOrderWire`]'s own doc comment.
pub(super) const fn sort_order_from_wire(order: SortOrderWire) -> SortOrder {
    match order {
        SortOrderWire::CatalogueOrder => SortOrder::CatalogueOrder,
        SortOrderWire::Title => SortOrder::Title,
        SortOrderWire::Newest => SortOrder::Newest,
        SortOrderWire::RecentlyEdited => SortOrder::RecentlyEdited,
    }
}

/// Handles `LibraryRequest::FetchDesignSource`: returns the entry's design file as `.asc`
/// text ([`design_source_reply`]).
///
/// The file is chosen by `pleochroma_vault::local::design_attachment_position` (the first
/// `.asc`, else the first `.gem`, else the first `.gcs`), the same rule the client's local
/// load path uses, so a design loads identically from this worker or from a local file.
///
/// Outcomes:
/// - No such `entry_id` -> [`LibraryResponse::NotFound`], as for `FetchDesign`.
/// - No `.asc`/`.gem`/`.gcs` attachment -> [`LibraryResponse::DesignSourceNotAvailable`]
///   (a reconstructed placeholder schedule has no file bytes to send).
/// - An attachment exists -> [`LibraryResponse::DesignSource`], named `<stem>.asc` for a
///   `.gem`/`.gcs`, or [`LibraryResponse::Error`] when that file does not read.
///
/// A file over [`MAX_FILE_REPLY_BYTES`] is refused before it is loaded, with an error naming its
/// size ([`load_attachment_within`]).
pub(super) fn design_source(db: &Database, entry_id: i64) -> LibraryResponse {
    design_source_within(db, entry_id, MAX_FILE_REPLY_BYTES)
}

/// [`design_source`] with the file limit as a parameter, so a test can pin it with a small file.
pub(super) fn design_source_within(db: &Database, entry_id: i64, limit: u64) -> LibraryResponse {
    // The attachment names and the frosting are all this needs: the image BLOB is never loaded.
    let meta = match db.get_diagram_full_meta_lite(entry_id) {
        Ok(Some((meta, _has_image))) => meta,
        Ok(None) => {
            tracing::debug!("FetchDesignSource: entry {entry_id} not found");
            return LibraryResponse::NotFound;
        }
        Err(e) => return db_error("get_diagram_full_meta_lite", &e),
    };
    if let Some(refusal) = refuse_damaged_files(&meta.damaged) {
        return refusal;
    }
    let Some((position, kind)) = pleochroma_vault::local::design_attachment_position(
        meta.attached_files.iter().map(|f| f.name.as_str()),
    ) else {
        tracing::debug!("FetchDesignSource: entry {entry_id} has no .asc/.gem/.gcs attachment");
        return LibraryResponse::DesignSourceNotAvailable;
    };
    let attachment = &meta.attached_files[position];
    match load_attachment_within(db, attachment.id, limit) {
        Ok(Some((name, content))) => {
            tracing::debug!(
                "FetchDesignSource: entry {entry_id} serving attachment {} ('{name}', {} bytes)",
                attachment.id,
                content.len()
            );
            design_source_reply(entry_id, &name, kind, &content, &meta.frosting)
        }
        // The metadata query just found this attachment; content going missing here
        // would mean a concurrent delete raced this request -- treat it the same as
        // "no .asc attachment" rather than a hard error.
        Ok(None) => {
            tracing::debug!(
                "FetchDesignSource: entry {entry_id}'s design-file attachment {} vanished \
                 concurrently",
                attachment.id
            );
            LibraryResponse::DesignSourceNotAvailable
        }
        Err(error) => LibraryResponse::Error(error),
    }
}

/// Handing out a design file is a full read, so it is strict: the refusal for a design with an
/// attachment row that does not decode, since another file could be taken for its design file.
/// `None` when every attachment row reads.
pub(super) fn refuse_damaged_files(damaged: &[DamagedRow]) -> Option<LibraryResponse> {
    let rows: Vec<DamagedRow> = damaged
        .iter()
        .filter(|row| matches!(row.item, DamagedItem::Attachment { .. }))
        .cloned()
        .collect();
    if rows.is_empty() {
        return None;
    }
    let message = DamagedRows { rows }.to_string();
    tracing::warn!("library: a design file is not served: {message}");
    Some(LibraryResponse::Error(ErrorMsg {
        code: LIBRARY_ERROR_CODE,
        message,
        request_id: None,
    }))
}

/// The largest file one library reply carries: an attachment, a design's source text or its
/// native file. Far under the transport's `MAX_FRAME_LEN`, so a file over it is answered with an
/// error the peer can read instead of failing the frame write and closing the connection.
pub(super) const MAX_FILE_REPLY_BYTES: u64 = 64 * 1024 * 1024;

/// One attachment's name and bytes, refused BEFORE the BLOB is loaded when its stored size is
/// over `limit` ([`MAX_FILE_REPLY_BYTES`] in the handlers; checked with `length(content)`). The
/// limit is a parameter so a test can pin it with a small file.
///
/// `Ok(None)` for an attachment that does not exist; `Err` carries the message of the
/// [`LibraryResponse::Error`] for a database failure or a file over the cap (naming its size).
pub(super) fn load_attachment_within(
    db: &Database,
    attachment_id: i64,
    limit: u64,
) -> Result<Option<(String, Vec<u8>)>, ErrorMsg> {
    match db.attachment_size(attachment_id) {
        Ok(Some(size)) if size > limit => {
            tracing::warn!(
                "library: attachment {attachment_id} is {size} bytes, over the {limit}-byte \
                 reply limit"
            );
            return Err(ErrorMsg {
                code: LIBRARY_ERROR_CODE,
                message: format!(
                    "this file is {size} bytes, over the {limit}-byte limit for one library reply"
                ),
                request_id: None,
            });
        }
        Ok(Some(_)) => {}
        Ok(None) => return Ok(None),
        Err(e) => return Err(db_failure("attachment_size", &e)),
    }
    db.get_attachment_content(attachment_id)
        .map_err(|e| db_failure("get_attachment_content", &e))
}

/// Handles `LibraryRequest::FetchAttachment`: one attachment's name and bytes.
///
/// A design file (`.psdd`) is stored without the attachments its row holds as files of their
/// own, so it is served as the complete file again, assembled from the row
/// ([`pleochroma_vault::local::assembled_design_file`]); a design file that does not read is
/// served as stored. Any other file is served as stored. A reply over [`MAX_FILE_REPLY_BYTES`]
/// is refused with an error naming its size, the assembled file included. (`FetchDesignNative`
/// stays the raw stripped document, see [`design_native`].)
pub(super) fn fetch_attachment(db: &Database, attachment_id: i64) -> LibraryResponse {
    fetch_attachment_within(db, attachment_id, MAX_FILE_REPLY_BYTES)
}

/// [`fetch_attachment`] with the file limit as a parameter, so a test can pin it with a small file.
pub(super) fn fetch_attachment_within(
    db: &Database,
    attachment_id: i64,
    limit: u64,
) -> LibraryResponse {
    let (name, content) = match load_attachment_within(db, attachment_id, limit) {
        Ok(Some(file)) => file,
        Ok(None) => return LibraryResponse::NotFound,
        Err(error) => return LibraryResponse::Error(error),
    };
    if !pleochroma_vault::local::is_native_design_name(&name) {
        return LibraryResponse::Attachment { name, content };
    }
    let whole = match assembled_from_row(db, attachment_id, &content) {
        Ok(Some(whole)) => whole,
        Ok(None) => content,
        Err(error) => return LibraryResponse::Error(error),
    };
    let size = u64::try_from(whole.len()).unwrap_or(u64::MAX);
    if size > limit {
        tracing::warn!(
            "library: the assembled design file {attachment_id} is {size} bytes, over the \
             {limit}-byte reply limit"
        );
        return LibraryResponse::Error(ErrorMsg {
            code: LIBRARY_ERROR_CODE,
            message: format!(
                "this design file is {size} bytes with its attachments, over the {limit}-byte \
                 limit for one library reply"
            ),
            request_id: None,
        });
    }
    LibraryResponse::Attachment {
        name,
        content: whole,
    }
}

/// The complete design file of the stored design file `stored` (attachment `attachment_id`),
/// assembled from its design's row. `Ok(None)` when it cannot be assembled and is served as
/// stored (it does not read, or its design is gone); `Err` carries the message of the
/// [`LibraryResponse::Error`] for a database failure or attachments too large for a design file.
fn assembled_from_row(
    db: &Database,
    attachment_id: i64,
    stored: &[u8],
) -> Result<Option<Vec<u8>>, ErrorMsg> {
    let entry_id = match db.attachment_entry_id(attachment_id) {
        Ok(Some(id)) => id,
        Ok(None) => return Ok(None),
        Err(e) => return Err(db_failure("attachment_entry_id", &e)),
    };
    let full = match db.get_diagram_full(entry_id) {
        Ok(Some(full)) => full,
        Ok(None) => return Ok(None),
        Err(e) => return Err(db_failure("get_diagram_full", &e)),
    };
    let image = full
        .diagram_image_name
        .as_deref()
        .zip(full.diagram_image_data.as_deref());
    match pleochroma_vault::local::assembled_design_file(stored, &full.attached_files, image) {
        Ok(text) => Ok(Some(text.into_bytes())),
        Err(error @ pleochroma_vault::local::AssembleError::TooLarge { .. }) => {
            tracing::warn!("library: design file {attachment_id} is not assembled: {error}");
            Err(ErrorMsg {
                code: LIBRARY_ERROR_CODE,
                message: error.to_string(),
                request_id: None,
            })
        }
        Err(error) => {
            tracing::debug!("library: design file {attachment_id} is served as stored: {error}");
            Ok(None)
        }
    }
}

/// Handles `LibraryRequest::FetchDesignNative`: returns `entry_id`'s first self-contained
/// `.psdd` attachment as raw bytes.
///
/// The attachment is chosen by `pleochroma_vault::local::native_design_attachment_position`,
/// the rule the local loader uses. The bytes are never parsed or re-encoded, so a client
/// receives the concave tiers `.asc` cannot carry.
///
/// Same outcomes as [`design_source`]: no such entry -> `NotFound`; no native attachment
/// (or one that vanished mid-request) -> `DesignNativeNotAvailable`; else `DesignNative`.
pub(super) fn design_native(db: &Database, entry_id: i64) -> LibraryResponse {
    design_native_within(db, entry_id, MAX_FILE_REPLY_BYTES)
}

/// [`design_native`] with the file limit as a parameter, so a test can pin it with a small file.
pub(super) fn design_native_within(db: &Database, entry_id: i64, limit: u64) -> LibraryResponse {
    let meta = match db.get_diagram_full_meta_lite(entry_id) {
        Ok(Some((meta, _has_image))) => meta,
        Ok(None) => {
            tracing::debug!("FetchDesignNative: entry {entry_id} not found");
            return LibraryResponse::NotFound;
        }
        Err(e) => return db_error("get_diagram_full_meta_lite", &e),
    };
    if let Some(refusal) = refuse_damaged_files(&meta.damaged) {
        return refusal;
    }
    let Some(position) = pleochroma_vault::local::native_design_attachment_position(
        meta.attached_files.iter().map(|f| f.name.as_str()),
    ) else {
        tracing::debug!("FetchDesignNative: entry {entry_id} has no .psdd attachment");
        return LibraryResponse::DesignNativeNotAvailable;
    };
    match load_attachment_within(db, meta.attached_files[position].id, limit) {
        Ok(Some((file_name, content))) => LibraryResponse::DesignNative {
            entry_id,
            file_name,
            content,
        },
        Ok(None) => LibraryResponse::DesignNativeNotAvailable,
        Err(error) => LibraryResponse::Error(error),
    }
}

/// [`design_source`]'s reply for one design-file attachment's bytes: a `.asc` as
/// its own decoded text (Windows-1252 aware -- a legacy degree sign must reach the
/// viewer as `°`, not as U+FFFD), a `.gem`/`.gcs` converted to `.asc` cutting
/// instructions under `<stem>.asc` (`pleochroma_vault::local::design_file_to_asc_text`,
/// the same conversion the desktop editor's local record loader uses). The
/// conversion runs inside `catch_unwind`, so one malformed file is an error reply,
/// never a dead connection thread; a file that does not read is a
/// [`LibraryResponse::Error`] carrying the reader's message.
///
/// The reply carries the design's frosting beside the text, since `.asc` has no notation for
/// it: `stored` (the entry's `diagram_frosting` rows, what an import of a `.gcs` or a design
/// file recorded) when it has any, else what a converted `.gcs` attachment states itself.
fn design_source_reply(
    entry_id: i64,
    name: &str,
    kind: pleochroma_vault::local::DesignFileKind,
    content: &[u8],
    stored: &[StoredTierFrosting],
) -> LibraryResponse {
    converted_source_reply(entry_id, name, stored, || {
        pleochroma_vault::local::design_file_to_asc_text(name, kind, content)
    })
}

/// [`design_source_reply`] with the conversion as a parameter, so a test can make it fail or panic.
pub(super) fn converted_source_reply(
    entry_id: i64,
    name: &str,
    stored: &[StoredTierFrosting],
    convert: impl FnOnce() -> Result<
        pleochroma_vault::local::DesignFileText,
        pleochroma_vault::local::ConvertError,
    > + std::panic::UnwindSafe,
) -> LibraryResponse {
    let converted = std::panic::catch_unwind(convert);
    let failure = match converted {
        Ok(Ok(file)) => {
            let frosting = if stored.is_empty() {
                StoredTierFrosting::from_gcs(&file.frosting)
            } else {
                stored.to_vec()
            };
            return LibraryResponse::DesignSource {
                entry_id,
                file_name: file.asc_file_name,
                asc_text: file.asc_text,
                frosting: to_frosting_wire(&frosting),
            };
        }
        Ok(Err(e)) => format!("'{name}' could not be read: {e}"),
        Err(_) => format!("'{name}' could not be read: internal error"),
    };
    tracing::warn!("FetchDesignSource: entry {entry_id}: {failure}");
    LibraryResponse::Error(ErrorMsg {
        code: LIBRARY_ERROR_CODE,
        message: failure,
        request_id: None,
    })
}

/// Handles
/// [`LibraryRequest::SearchPage`](pleochroma_net::library::LibraryRequest::SearchPage):
/// one keyset-paginated page of `Database::search_diagrams_page`, converted to
/// [`LibraryResponse::SearchResultsPage`].
///
/// Where a [`search_page`] page starts and how long it may be.
#[derive(Clone, Copy)]
pub(super) struct PageWindow {
    /// The last `entry_id` of the previous page; `None` for the first page.
    pub cursor: Option<i64>,
    /// The most rows the page holds.
    pub limit: i64,
}

/// Pages hold at most `window.limit` rows (the dispatcher passes `SEARCH_RESULT_CAP`; a smaller `limit`
/// lets a test walk several pages of a few rows). `next_cursor` is the last row's `entry_id`
/// when the page is full. A full final page can yield one extra empty page; that is cheaper
/// than a COUNT query.
///
/// `excluded_for_missing_curves` is always `0`: `Database` has no page-scoped form of
/// `search_diagrams_with_performance_exclusions`. Harmless today, because the only caller
/// (`library_mirror`'s full walk) sets no performance filter.
///
/// `tag_filter` is a tag name, resolved as in [`search`]; a known tag restricts the walk to the
/// designs carrying it, in the same one-statement keyset page as an untagged walk
/// ([`Database::search_diagrams_keyset`]), so a full page is judged from the rows of that
/// statement and the cursor is the last of them.
pub(super) fn search_page(
    db: &Database,
    query: &str,
    shape_filter: &str,
    gear_filter: &str,
    range: &RangeFilterWire,
    window: PageWindow,
    tag_filter: Option<&str>,
) -> LibraryResponse {
    let PageWindow { cursor, limit } = window;
    let range = match from_range_wire(range) {
        Ok(r) => r,
        Err(error) => return LibraryResponse::Error(error),
    };
    let tag_id = match resolve_tag(db, tag_filter) {
        Ok(id) => id,
        Err(error) => return LibraryResponse::Error(error),
    };
    // One statement for both the tagged and the untagged walk: the page, its length and its last id
    // come from one snapshot, and a damaged row fails the page instead of shortening it.
    let page = db.search_diagrams_keyset(
        query,
        filter_text(shape_filter),
        filter_text(gear_filter),
        &range,
        KeysetPage {
            after_id: cursor,
            limit,
            tag_filter: tag_id,
        },
    );
    match page {
        Ok(items) => {
            let page_full = items.len() == usize::try_from(limit).unwrap_or(usize::MAX);
            let next_cursor = if page_full {
                items.last().map(|i| i.id)
            } else {
                None
            };
            LibraryResponse::SearchResultsPage {
                results: items.into_iter().map(to_summary).collect(),
                next_cursor,
                // See this function's own doc comment for why this is always `0`.
                excluded_for_missing_curves: 0,
            }
        }
        Err(e) => db_error("search_diagrams_page", &e),
    }
}

/// Handles
/// [`LibraryRequest::FilterOptions`](pleochroma_net::library::LibraryRequest::FilterOptions).
pub(super) fn filter_options(db: &Database) -> LibraryResponse {
    let shapes = match db.get_unique_shapes() {
        Ok(v) => v,
        Err(e) => return db_error("get_unique_shapes", &e),
    };
    let gears = match db.get_unique_gears() {
        Ok(v) => v,
        Err(e) => return db_error("get_unique_gears", &e),
    };
    let ranges = match db.get_attribute_ranges() {
        Ok(v) => v,
        Err(e) => return db_error("get_attribute_ranges", &e),
    };
    filter_options_reply(shapes, gears, &ranges)
}

/// Logs the real reason server-side and returns a generic [`LibraryResponse::Error`] --
/// the peer never sees the underlying database error text.
pub(super) fn db_error(op: &str, e: &anyhow::Error) -> LibraryResponse {
    LibraryResponse::Error(db_failure(op, e))
}

/// [`db_error`]'s message, for a step that hands its failure up.
fn db_failure(op: &str, e: &anyhow::Error) -> ErrorMsg {
    tracing::warn!("library request failed ({op}): {e:#}");
    server_failure()
}

/// The [`LibraryResponse::Error`] of a coordinator that runs without a design library.
///
/// It uses [`LIBRARY_ERROR_CODE`] (the library failed on this server's side) with a plain
/// sentence a client can show as it is.
pub(super) fn no_library() -> LibraryResponse {
    LibraryResponse::Error(ErrorMsg {
        code: LIBRARY_ERROR_CODE,
        message: "this coordinator has no design library".to_string(),
        request_id: None,
    })
}

/// The generic [`LibraryResponse::Error`] for a request this server could not serve:
/// it names no cause, so a caller that already logged the real reason (here
/// [`db_error`], and [`super::LibraryHandle`] for a database that would not open) can
/// reply with it as is.
pub(super) fn server_error() -> LibraryResponse {
    LibraryResponse::Error(server_failure())
}

/// [`server_error`]'s message.
fn server_failure() -> ErrorMsg {
    ErrorMsg {
        code: LIBRARY_ERROR_CODE,
        message: "internal error serving the design library".to_string(),
        // The library protocol has no request_id/epoch to be stale against.
        request_id: None,
    }
}
