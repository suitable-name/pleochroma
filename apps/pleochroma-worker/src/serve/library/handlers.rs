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
    db::sqlite::{Database, DisplayFilters, SEARCH_RESULT_CAP, SortOrder, filter_text},
    model::{entry::DiagramListItem, filter::RangeFilter, frosting::StoredTierFrosting},
};

use super::convert::{from_range_wire, to_frosting_wire, to_ranges_wire, to_summary};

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
/// with `Database::search_diagrams_display`, so sort order and tag filter match a local search.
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
        Err(resp) => return resp,
    };
    let tag_filter = match resolve_tag(db, tag_filter) {
        Ok(id) => id,
        Err(response) => return response,
    };
    let filters = DisplayFilters {
        order: sort_order_from_wire(order),
        local_only: false,
        tag_filter,
        id_filter: None,
    };
    match db.search_diagrams_display(
        query,
        filter_text(shape_filter),
        filter_text(gear_filter),
        &range,
        filters,
    ) {
        Ok(result) => LibraryResponse::SearchResults {
            items: result.items.iter().map(to_summary).collect(),
            // Capped at SEARCH_RESULT_CAP (1000), so the conversion never saturates.
            excluded_for_missing_curves: u32::try_from(result.excluded_for_missing_curves)
                .unwrap_or(u32::MAX),
        },
        Err(e) => db_error("search_diagrams_display", &e),
    }
}

/// Resolves a request's tag name to this database's tag id. An unknown name resolves to
/// `None` (no restriction), as does no name at all.
///
/// `Err` carries the ready-to-return reply of a failed lookup.
fn resolve_tag(db: &Database, tag_filter: Option<&str>) -> Result<Option<i64>, LibraryResponse> {
    match tag_filter.map(|name| db.tag_id_by_name(name)) {
        Some(Ok(id)) => Ok(id),
        Some(Err(e)) => Err(db_error("tag_id_by_name", &e)),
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
/// No size cap here: the reply is bounded by the transport-level
/// `pleochroma_net::framing::MAX_FRAME_LEN`, like every response.
pub(super) fn design_source(db: &Database, entry_id: i64) -> LibraryResponse {
    let meta = match db.get_diagram_full_meta(entry_id) {
        Ok(Some(meta)) => meta,
        Ok(None) => {
            tracing::debug!("FetchDesignSource: entry {entry_id} not found");
            return LibraryResponse::NotFound;
        }
        Err(e) => return db_error("get_diagram_full_meta", &e),
    };
    let Some((position, kind)) = pleochroma_vault::local::design_attachment_position(
        meta.attached_files.iter().map(|f| f.name.as_str()),
    ) else {
        tracing::debug!("FetchDesignSource: entry {entry_id} has no .asc/.gem/.gcs attachment");
        return LibraryResponse::DesignSourceNotAvailable;
    };
    let attachment = &meta.attached_files[position];
    match db.get_attachment_content(attachment.id) {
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
                "FetchDesignSource: entry {entry_id}'s .asc attachment {} vanished concurrently",
                attachment.id
            );
            LibraryResponse::DesignSourceNotAvailable
        }
        Err(e) => db_error("get_attachment_content", &e),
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
    let meta = match db.get_diagram_full_meta(entry_id) {
        Ok(Some(meta)) => meta,
        Ok(None) => {
            tracing::debug!("FetchDesignNative: entry {entry_id} not found");
            return LibraryResponse::NotFound;
        }
        Err(e) => return db_error("get_diagram_full_meta", &e),
    };
    let Some(position) = pleochroma_vault::local::native_design_attachment_position(
        meta.attached_files.iter().map(|f| f.name.as_str()),
    ) else {
        tracing::debug!("FetchDesignNative: entry {entry_id} has no .psdd attachment");
        return LibraryResponse::DesignNativeNotAvailable;
    };
    match db.get_attachment_content(meta.attached_files[position].id) {
        Ok(Some((file_name, content))) => LibraryResponse::DesignNative {
            entry_id,
            file_name,
            content,
        },
        Ok(None) => LibraryResponse::DesignNativeNotAvailable,
        Err(e) => db_error("get_attachment_content", &e),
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
    let converted = std::panic::catch_unwind(|| {
        pleochroma_vault::local::design_file_to_asc_text(name, kind, content)
    });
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
/// Pages hold at most [`SEARCH_RESULT_CAP`] rows. `next_cursor` is the last row's `entry_id`
/// when the page is full. A full final page can yield one extra empty page; that is cheaper
/// than a COUNT query.
///
/// `excluded_for_missing_curves` is always `0`: `Database` has no page-scoped form of
/// `search_diagrams_with_performance_exclusions`. Harmless today, because the only caller
/// (`library_mirror`'s full walk) sets no performance filter.
///
/// `tag_filter` is a tag name, resolved as in [`search`]; a known tag restricts the walk to the
/// designs carrying it ([`tagged_page`]).
pub(super) fn search_page(
    db: &Database,
    query: &str,
    shape_filter: &str,
    gear_filter: &str,
    range: &RangeFilterWire,
    cursor: Option<i64>,
    tag_filter: Option<&str>,
) -> LibraryResponse {
    let range = match from_range_wire(range) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    let tag_id = match resolve_tag(db, tag_filter) {
        Ok(id) => id,
        Err(response) => return response,
    };
    let page = tag_id.map_or_else(
        || {
            db.search_diagrams_page(
                query,
                filter_text(shape_filter),
                filter_text(gear_filter),
                &range,
                cursor,
                SEARCH_RESULT_CAP,
            )
        },
        |tag_id| {
            tagged_page(
                db,
                (query, shape_filter, gear_filter),
                &range,
                cursor,
                tag_id,
            )
        },
    );
    match page {
        Ok(items) => {
            let page_full = items.len() == usize::try_from(SEARCH_RESULT_CAP).unwrap_or(usize::MAX);
            let next_cursor = if page_full {
                items.last().map(|i| i.id)
            } else {
                None
            };
            LibraryResponse::SearchResultsPage {
                results: items.iter().map(to_summary).collect(),
                next_cursor,
                // See this function's own doc comment for why this is always `0`.
                excluded_for_missing_curves: 0,
            }
        }
        Err(e) => db_error("search_diagrams_page", &e),
    }
}

/// One keyset page of the designs that carry `tag_id` and match the filters: the first
/// [`SEARCH_RESULT_CAP`] matching ids above `cursor`, in id order, then their rows.
///
/// The vault pages without a tag, so the matching ids are listed first
/// ([`Database::matching_entry_ids`], which has no cap and rechecks the performance filters) and
/// the page's rows are read for exactly those ids.
fn tagged_page(
    db: &Database,
    (query, shape_filter, gear_filter): (&str, &str, &str),
    range: &RangeFilter,
    cursor: Option<i64>,
    tag_id: i64,
) -> anyhow::Result<Vec<DiagramListItem>> {
    let tagged = DisplayFilters {
        tag_filter: Some(tag_id),
        ..DisplayFilters::default()
    };
    let cap = usize::try_from(SEARCH_RESULT_CAP).unwrap_or(usize::MAX);
    let ids: Vec<i64> = db
        .matching_entry_ids(
            query,
            filter_text(shape_filter),
            filter_text(gear_filter),
            range,
            tagged,
        )?
        .into_iter()
        .filter(|id| cursor.is_none_or(|after| *id > after))
        .take(cap)
        .collect();
    // An empty `id_filter` means "no restriction" to the vault, so an empty page ends here.
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows = db.search_diagrams_display(
        query,
        filter_text(shape_filter),
        filter_text(gear_filter),
        range,
        DisplayFilters {
            id_filter: Some(&ids),
            ..tagged
        },
    )?;
    Ok(rows.items)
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
    LibraryResponse::FilterOptions {
        shapes,
        gears,
        ranges: to_ranges_wire(ranges),
    }
}

/// Logs the real reason server-side and returns a generic [`LibraryResponse::Error`] --
/// the peer never sees the underlying database error text.
pub(super) fn db_error(op: &str, e: &anyhow::Error) -> LibraryResponse {
    tracing::warn!("library request failed ({op}): {e:#}");
    server_error()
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
    LibraryResponse::Error(ErrorMsg {
        code: LIBRARY_ERROR_CODE,
        message: "internal error serving the design library".to_string(),
        // The library protocol has no request_id/epoch to be stale against.
        request_id: None,
    })
}
