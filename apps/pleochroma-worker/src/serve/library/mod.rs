//! Serves `pleochroma_net::library`'s read-only design-library protocol.
//!
//! Backed by a `pleochroma_vault::db::sqlite::Database` -- the shared handler both a
//! library-only build and a `worker` build call for `ClientMessage::Library`.
//!
//! [`handle_request`] is the one entry point: given one `LibraryRequest` and an open
//! `Database`, it returns exactly one `LibraryResponse` (request/response, never
//! streamed). It never panics on a database error or an unknown id: a query failure
//! becomes `LibraryResponse::Error` (logged in full server-side, reported to the peer
//! only as a generic message), and a `FetchDesign`/`FetchAttachment` for an unmatched id
//! becomes `LibraryResponse::NotFound`.
//!
//! A connection reaches it through its [`LibraryHandle`], which opens the connection's
//! own read-only `Database` on the first library request (so a connection that never
//! asks the library never opens it, and one whose database cannot be opened gets
//! `LibraryResponse::Error` for that request only).
//!
//! # Versioning: a content hash and a revision token, computed here
//!
//! `DesignSummary::version` is a SHA-256 hash computed at response time (see
//! [`convert::to_summary`], backed by [`version_hash`]) over exactly the fields a search
//! row carries except `entry_id` (the database's row number, not part of the design), in
//! a fixed order, each length-prefixed so adjacent fields can never collide, and each
//! `Option` tagged present/absent before its value.
//!
//! An edit to the angle table, notes, attachments or ratios leaves that hash unchanged,
//! and hashing the full record for every search row would cost up to a thousand record
//! loads per page. So `DesignSummary::design_version` and `DesignRecord::version` are
//! instead one revision token ([`version_hash::revision_token`]): a hash of the design's
//! url and `diagram_entries.updated_at`, the stamp every write that replaces or edits a
//! design bumps. It costs no query of its own: the list statement selects the stamp and the
//! concave tier count with the rest of each row, so a reply is one snapshot. It is a version
//! token, not a content hash -- it says "changed since I fetched", not what changed. A
//! `FetchDesign` reads the stamp, the record, the preview material and the concave counts inside
//! one read transaction (`Database::read_design_snapshot`), so the token always belongs to the
//! content it came with. Every write that changes what a `DesignRecord` carries (the design, its
//! frosting, its preview material) moves the stamp in the same transaction as the data (see
//! `Database::save_design_with_frosting`, `set_diagram_frosting`, `set_preview_material`), so a
//! token taken before such a write never validates after it.
//!
//! # Module layout
//!
//! - [`handle`]: [`LibraryHandle`], one connection's lazily opened database.
//! - [`handlers`]: the database-backed request handlers, the shared
//!   [`handlers::db_error`] helper, and the two error codes this module owns.
//! - [`convert`]: wire conversions in both directions between `pleochroma_net::library`
//!   and `pleochroma_vault`'s local storage-layer types.
//! - [`version_hash`]: the summary hash and the revision token backing the version
//!   fields of `DesignSummary`/`DesignRecord`.

use pleochroma_net::library::{LibraryRequest, LibraryResponse};
use pleochroma_vault::db::sqlite::{Database, SEARCH_RESULT_CAP};

mod convert;
mod handle;
mod handlers;
#[cfg(test)]
mod tests;
mod version_hash;

pub use handle::LibraryHandle;
pub use handlers::{LIBRARY_ERROR_CODE, LIBRARY_VALIDATION_ERROR_CODE};

/// Handles one [`LibraryRequest`] against `db`, producing exactly one [`LibraryResponse`].
/// See the module doc comment.
///
/// The reply is checked against [`LibraryResponse::validate`] before it is returned: a reply
/// over a limit (a client refuses it) is logged in full and answered with the generic
/// [`LibraryResponse::Error`] (code [`LIBRARY_ERROR_CODE`]), so the connection stays usable.
#[must_use]
pub fn handle_request(request: &LibraryRequest, db: &Database) -> LibraryResponse {
    if let Err(message) = request.validate() {
        return LibraryResponse::Error(pleochroma_net::messages::ErrorMsg {
            code: handlers::LIBRARY_VALIDATION_ERROR_CODE,
            message,
            request_id: None,
        });
    }
    let response = dispatch(request, db);
    match response.validate() {
        Ok(()) => response,
        Err(reason) => {
            tracing::warn!("library reply refused before it was written: {reason}");
            handlers::server_error()
        }
    }
}

/// Routes one validated request to its handler.
fn dispatch(request: &LibraryRequest, db: &Database) -> LibraryResponse {
    match request {
        LibraryRequest::Search {
            query,
            shape_filter,
            gear_filter,
            range,
            order,
            tag_filter,
        } => handlers::search(
            db,
            query,
            shape_filter,
            gear_filter,
            range,
            *order,
            tag_filter.as_deref(),
        ),
        LibraryRequest::FilterOptions => handlers::filter_options(db),
        LibraryRequest::FetchDesign { entry_id } => fetch_design(db, *entry_id),
        LibraryRequest::FetchAttachment { attachment_id } => {
            handlers::fetch_attachment(db, *attachment_id)
        }
        LibraryRequest::SearchPage {
            query,
            shape_filter,
            gear_filter,
            range,
            cursor,
            tag_filter,
        } => handlers::search_page(
            db,
            query,
            shape_filter,
            gear_filter,
            range,
            handlers::PageWindow {
                cursor: *cursor,
                limit: SEARCH_RESULT_CAP,
            },
            tag_filter.as_deref(),
        ),
        LibraryRequest::FetchDesignSource { entry_id } => handlers::design_source(db, *entry_id),
        LibraryRequest::FetchDesignNative { entry_id } => handlers::design_native(db, *entry_id),
    }
}

/// Handles [`LibraryRequest::FetchDesign`]: the full record of `entry_id`, or
/// [`LibraryResponse::NotFound`].
fn fetch_design(db: &Database, entry_id: i64) -> LibraryResponse {
    // The record, its stamp, its preview material and its concave counts come from ONE read
    // transaction, so the token always belongs to the content it is sent with. A failed preview
    // material or counts lookup degrades to `None` / planar rather than failing the whole fetch;
    // worst case is the re-render offer not appearing.
    match db.read_design_snapshot(entry_id) {
        Ok(Some(snapshot)) => convert::design_reply(snapshot),
        Ok(None) => LibraryResponse::NotFound,
        Err(e) => handlers::db_error("read_design_snapshot", &e),
    }
}
