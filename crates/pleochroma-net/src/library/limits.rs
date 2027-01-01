//! Size limits on the texts and lists a [`super::LibraryRequest`] carries, checked by
//! [`super::LibraryRequest::validate`] before the serving side uses the request, and on what a
//! [`super::LibraryResponse`] carries, checked by [`super::LibraryResponse::validate`] before the
//! serving side writes the reply and again by the client that reads it
//! ([`crate::client::recv_library_response`]).
//!
//! A request is bounded on the wire only by the control frame (1 MiB), which would let one
//! request carry tens of thousands of filters or a text of that size into a database query.
//! The limits sit far above what a front end sends: a search box, a shape, a gear and a tag
//! name are a few dozen bytes, and a search carries one performance filter per metric and
//! tilt radius a user adds by hand.
//!
//! # Replies
//!
//! A reply is read under [`MAX_LIBRARY_REPLY_LEN`] (the largest file plus one control frame of
//! everything around it), not under the 512 MiB frame cap, and postcard decodes a `Vec<u8>` into
//! a second copy, so the cap is what a client holds twice. Inside the frame every row count, file,
//! name and text has its own limit (the constants below). `FilterOptions`, `Design`, `Error` and
//! the unit variants have no limit of their own: they are small by construction and bounded by
//! the reply frame.

use super::{
    filter::{PerformanceBoundWire, RangeFilterWire},
    protocol::{LibraryRequest, LibraryResponse},
};
use crate::framing::MAX_CONTROL_FRAME_LEN;

/// The most bytes of file content one reply carries (`Attachment::content`,
/// `DesignNative::content`): 64 MiB, equal to `pleochroma_formats`' `MAX_ATTACHMENT_BYTES`
/// (pinned by a test of `apps/pleochroma-worker`).
pub const MAX_ATTACHMENT_CONTENT_BYTES: usize = 64 * 1024 * 1024;

/// The largest reply frame a client reads from the library: the largest file plus one control
/// frame for the names, ids and other fields around it.
pub const MAX_LIBRARY_REPLY_LEN: u32 = 64 * 1024 * 1024 + MAX_CONTROL_FRAME_LEN;

/// The most rows one search reply carries: the vault's `SEARCH_RESULT_CAP` (pinned equal by a
/// test of `apps/pleochroma-worker`).
pub const MAX_SEARCH_ROWS: usize = 1000;

/// The most bytes of a file name in a reply, equal to `pleochroma_formats`'
/// `MAX_ATTACHMENT_NAME_BYTES` (pinned by a test of `apps/pleochroma-worker`).
pub const MAX_ATTACHMENT_NAME_BYTES: usize = 255;

/// The most bytes of `.asc` text in `DesignSource::asc_text`: 16 MiB, the largest cutting
/// instructions text the editor reads.
pub const MAX_ASC_TEXT_BYTES: usize = 16 * 1024 * 1024;

/// The most entries `DesignSource::frosting` may have.
///
/// One per facet slot a scene can hold, equal to `crate::scene::MAX_PLANES` (pinned by a test
/// under the `render` feature, because the scene module is compiled only with it).
pub const MAX_FROSTED_TIERS: usize = 4096;

/// The most bytes any one text of a request (`query`, `shape_filter`, `gear_filter`,
/// `tag_filter`) may have.
pub const MAX_REQUEST_TEXT_BYTES: usize = 512;

/// The most entries [`RangeFilterWire::performance`] may have.
pub const MAX_PERFORMANCE_FILTERS: usize = 16;

/// Refuses `text` when it is longer than [`MAX_REQUEST_TEXT_BYTES`].
fn check_text(name: &str, text: &str) -> Result<(), String> {
    if text.len() > MAX_REQUEST_TEXT_BYTES {
        return Err(format!(
            "{name} is {} bytes, more than the {MAX_REQUEST_TEXT_BYTES} a library request allows",
            text.len()
        ));
    }
    Ok(())
}

impl RangeFilterWire {
    /// Checks the limits of the filter: at most [`MAX_PERFORMANCE_FILTERS`] performance
    /// predicates, each with a finite bound and a finite tilt radius.
    ///
    /// # Errors
    ///
    /// A message naming the limit that the filter breaks.
    pub fn validate(&self) -> Result<(), String> {
        if self.performance.len() > MAX_PERFORMANCE_FILTERS {
            return Err(format!(
                "range.performance has {} entries, more than the {MAX_PERFORMANCE_FILTERS} a library request allows",
                self.performance.len()
            ));
        }
        for (position, filter) in self.performance.iter().enumerate() {
            let (PerformanceBoundWire::AtMost(bound) | PerformanceBoundWire::AtLeast(bound)) =
                filter.bound;
            if !bound.is_finite() || !filter.tilt_radius_deg.is_finite() {
                return Err(format!(
                    "range.performance[{position}] has a bound or a tilt radius that is not finite"
                ));
            }
        }
        Ok(())
    }
}

/// The text fields and the range of a search request, in one shape for both search variants.
fn check_search(
    query: &str,
    shape_filter: &str,
    gear_filter: &str,
    range: &RangeFilterWire,
    tag_filter: Option<&str>,
) -> Result<(), String> {
    check_text("query", query)?;
    check_text("shape_filter", shape_filter)?;
    check_text("gear_filter", gear_filter)?;
    if let Some(tag) = tag_filter {
        check_text("tag_filter", tag)?;
    }
    range.validate()
}

impl LibraryRequest {
    /// Checks the size limits of the request: every text at most [`MAX_REQUEST_TEXT_BYTES`]
    /// bytes, and the range filter within [`RangeFilterWire::validate`]. The serving side
    /// calls it before it uses the request.
    ///
    /// # Errors
    ///
    /// A message naming the field that breaks a limit, for the `LIBRARY_REQUEST_INVALID`
    /// reply.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Search {
                query,
                shape_filter,
                gear_filter,
                range,
                tag_filter,
                ..
            }
            | Self::SearchPage {
                query,
                shape_filter,
                gear_filter,
                range,
                tag_filter,
                ..
            } => check_search(
                query,
                shape_filter,
                gear_filter,
                range,
                tag_filter.as_deref(),
            ),
            Self::FilterOptions
            | Self::FetchDesign { .. }
            | Self::FetchAttachment { .. }
            | Self::FetchDesignSource { .. }
            | Self::FetchDesignNative { .. } => Ok(()),
        }
    }
}

/// Refuses a reply field of `len` units when it is over `max`.
fn check_reply(field: &str, len: usize, max: usize, unit: &str) -> Result<(), String> {
    if len > max {
        return Err(format!(
            "{field} is {len} {unit}, more than the {max} a library reply allows"
        ));
    }
    Ok(())
}

impl LibraryResponse {
    /// Checks the size limits of the reply.
    ///
    /// Search rows are at most [`MAX_SEARCH_ROWS`], file content at most
    /// [`MAX_ATTACHMENT_CONTENT_BYTES`], file names at most [`MAX_ATTACHMENT_NAME_BYTES`], `.asc`
    /// text at most [`MAX_ASC_TEXT_BYTES`] and frosting at most [`MAX_FROSTED_TIERS`].
    /// `FilterOptions`, `Design`, their incomplete forms, `Error` and the unit variants have no
    /// limit of their own (see the module docs). The serving side calls it before it writes a reply, and
    /// [`crate::client::recv_library_response`] calls it on every reply it reads.
    ///
    /// # Errors
    ///
    /// A message naming the field that breaks a limit.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::SearchResults { items, .. } => {
                check_reply("SearchResults.items", items.len(), MAX_SEARCH_ROWS, "rows")
            }
            Self::SearchResultsPage { results, .. } => check_reply(
                "SearchResultsPage.results",
                results.len(),
                MAX_SEARCH_ROWS,
                "rows",
            ),
            Self::Attachment { name, content } => {
                check_reply(
                    "Attachment.name",
                    name.len(),
                    MAX_ATTACHMENT_NAME_BYTES,
                    "bytes",
                )?;
                check_reply(
                    "Attachment.content",
                    content.len(),
                    MAX_ATTACHMENT_CONTENT_BYTES,
                    "bytes",
                )
            }
            Self::DesignNative {
                file_name, content, ..
            } => {
                check_reply(
                    "DesignNative.file_name",
                    file_name.len(),
                    MAX_ATTACHMENT_NAME_BYTES,
                    "bytes",
                )?;
                check_reply(
                    "DesignNative.content",
                    content.len(),
                    MAX_ATTACHMENT_CONTENT_BYTES,
                    "bytes",
                )
            }
            Self::DesignSource {
                file_name,
                asc_text,
                frosting,
                ..
            } => {
                check_reply(
                    "DesignSource.file_name",
                    file_name.len(),
                    MAX_ATTACHMENT_NAME_BYTES,
                    "bytes",
                )?;
                check_reply(
                    "DesignSource.asc_text",
                    asc_text.len(),
                    MAX_ASC_TEXT_BYTES,
                    "bytes",
                )?;
                check_reply(
                    "DesignSource.frosting",
                    frosting.len(),
                    MAX_FROSTED_TIERS,
                    "entries",
                )
            }
            Self::FilterOptions { .. }
            | Self::Design(_)
            | Self::NotFound
            | Self::Error(_)
            | Self::DesignSourceNotAvailable
            | Self::DesignNativeNotAvailable
            | Self::IncompleteDesign { .. }
            | Self::IncompleteFilterOptions { .. } => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{
        DesignSummary, FrostedTierWire, PerformanceAggregateWire, PerformanceFilterWire,
        PerformanceMetricWire, SortOrderWire,
    };

    fn search(
        query: String,
        shape: String,
        gear: String,
        range: RangeFilterWire,
        tag: Option<String>,
    ) -> LibraryRequest {
        LibraryRequest::Search {
            query,
            shape_filter: shape,
            gear_filter: gear,
            range,
            order: SortOrderWire::default(),
            tag_filter: tag,
        }
    }

    fn page(
        query: String,
        shape: String,
        gear: String,
        range: RangeFilterWire,
        tag: Option<String>,
    ) -> LibraryRequest {
        LibraryRequest::SearchPage {
            query,
            shape_filter: shape,
            gear_filter: gear,
            range,
            cursor: None,
            tag_filter: tag,
        }
    }

    fn filter(bound: PerformanceBoundWire, tilt_radius_deg: f32) -> PerformanceFilterWire {
        PerformanceFilterWire {
            metric: PerformanceMetricWire::Brilliance,
            bound,
            tilt_radius_deg,
            aggregate: PerformanceAggregateWire::Mean,
        }
    }

    fn text(len: usize) -> String {
        "a".repeat(len)
    }

    #[test]
    fn a_request_at_every_limit_is_accepted() {
        let range = RangeFilterWire {
            performance: vec![filter(PerformanceBoundWire::AtLeast(50.0), 30.0); 16],
            ..RangeFilterWire::default()
        };
        let at = MAX_REQUEST_TEXT_BYTES;
        for request in [
            search(text(at), text(at), text(at), range.clone(), Some(text(at))),
            page(text(at), text(at), text(at), range, Some(text(at))),
            LibraryRequest::FilterOptions,
            LibraryRequest::FetchDesign { entry_id: 1 },
        ] {
            assert_eq!(request.validate(), Ok(()), "{request:?}");
        }
    }

    /// each text field, in both search variants, is refused one byte above the limit.
    #[test]
    fn every_text_is_limited_in_both_search_variants() {
        let over = MAX_REQUEST_TEXT_BYTES + 1;
        let none = RangeFilterWire::default;
        for (field, request, paged) in [
            (
                "query",
                search(text(over), String::new(), String::new(), none(), None),
                page(text(over), String::new(), String::new(), none(), None),
            ),
            (
                "shape_filter",
                search(String::new(), text(over), String::new(), none(), None),
                page(String::new(), text(over), String::new(), none(), None),
            ),
            (
                "gear_filter",
                search(String::new(), String::new(), text(over), none(), None),
                page(String::new(), String::new(), text(over), none(), None),
            ),
            (
                "tag_filter",
                search(
                    String::new(),
                    String::new(),
                    String::new(),
                    none(),
                    Some(text(over)),
                ),
                page(
                    String::new(),
                    String::new(),
                    String::new(),
                    none(),
                    Some(text(over)),
                ),
            ),
        ] {
            for request in [request, paged] {
                let message = request.validate().unwrap_err();
                assert!(message.starts_with(field), "{field}: {message}");
            }
        }
    }

    /// the list of performance filters is limited (about 95,000 would fit the control frame).
    #[test]
    fn the_number_of_performance_filters_is_limited() {
        let range = |count| RangeFilterWire {
            performance: vec![filter(PerformanceBoundWire::AtMost(10.0), 20.0); count],
            ..RangeFilterWire::default()
        };
        assert_eq!(range(MAX_PERFORMANCE_FILTERS).validate(), Ok(()));
        let message = range(MAX_PERFORMANCE_FILTERS + 1).validate().unwrap_err();
        assert!(message.starts_with("range.performance has 17"), "{message}");
        let request = page(String::new(), String::new(), String::new(), range(17), None);
        assert!(request.validate().is_err());
    }

    fn summary() -> DesignSummary {
        DesignSummary {
            entry_id: 1,
            title: String::new(),
            url: String::new(),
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

    fn frosted(count: usize) -> Vec<FrostedTierWire> {
        vec![
            FrostedTierWire {
                tier: 0,
                facets: Vec::new(),
            };
            count
        ]
    }

    /// Every reply that has a limit, built one unit above it.
    fn replies_over_the_limit() -> Vec<(&'static str, LibraryResponse)> {
        let over_name = "n".repeat(MAX_ATTACHMENT_NAME_BYTES + 1);
        vec![
            (
                "SearchResults.items",
                LibraryResponse::SearchResults {
                    items: vec![summary(); MAX_SEARCH_ROWS + 1],
                    excluded_for_missing_curves: 0,
                    matched_count: u32::try_from(MAX_SEARCH_ROWS + 1).unwrap(),
                },
            ),
            (
                "SearchResultsPage.results",
                LibraryResponse::SearchResultsPage {
                    results: vec![summary(); MAX_SEARCH_ROWS + 1],
                    next_cursor: None,
                    excluded_for_missing_curves: 0,
                },
            ),
            (
                "Attachment.name",
                LibraryResponse::Attachment {
                    name: over_name.clone(),
                    content: Vec::new(),
                },
            ),
            (
                "Attachment.content",
                LibraryResponse::Attachment {
                    name: String::new(),
                    content: vec![0; MAX_ATTACHMENT_CONTENT_BYTES + 1],
                },
            ),
            (
                "DesignNative.file_name",
                LibraryResponse::DesignNative {
                    entry_id: 1,
                    file_name: over_name.clone(),
                    content: Vec::new(),
                },
            ),
            (
                "DesignNative.content",
                LibraryResponse::DesignNative {
                    entry_id: 1,
                    file_name: String::new(),
                    content: vec![0; MAX_ATTACHMENT_CONTENT_BYTES + 1],
                },
            ),
            (
                "DesignSource.file_name",
                LibraryResponse::DesignSource {
                    entry_id: 1,
                    file_name: over_name,
                    asc_text: String::new(),
                    frosting: Vec::new(),
                },
            ),
            (
                "DesignSource.asc_text",
                LibraryResponse::DesignSource {
                    entry_id: 1,
                    file_name: String::new(),
                    asc_text: "a".repeat(MAX_ASC_TEXT_BYTES + 1),
                    frosting: Vec::new(),
                },
            ),
            (
                "DesignSource.frosting",
                LibraryResponse::DesignSource {
                    entry_id: 1,
                    file_name: String::new(),
                    asc_text: String::new(),
                    frosting: frosted(MAX_FROSTED_TIERS + 1),
                },
            ),
        ]
    }

    /// each reply field with a limit is refused one unit above it, and the message names
    /// the field.
    #[test]
    fn every_reply_field_is_limited() {
        for (field, reply) in replies_over_the_limit() {
            let message = reply.validate().unwrap_err();
            assert!(message.starts_with(field), "{field}: {message}");
        }
    }

    /// the limits are inclusive, and the variants without a limit of their own pass.
    #[test]
    fn a_reply_at_every_limit_is_accepted() {
        let name = "n".repeat(MAX_ATTACHMENT_NAME_BYTES);
        for reply in [
            LibraryResponse::SearchResults {
                items: vec![summary(); MAX_SEARCH_ROWS],
                excluded_for_missing_curves: 0,
                matched_count: u32::try_from(MAX_SEARCH_ROWS).unwrap(),
            },
            LibraryResponse::SearchResultsPage {
                results: vec![summary(); MAX_SEARCH_ROWS],
                next_cursor: Some(1),
                excluded_for_missing_curves: 0,
            },
            LibraryResponse::Attachment {
                name: name.clone(),
                content: vec![0; MAX_ATTACHMENT_CONTENT_BYTES],
            },
            LibraryResponse::DesignNative {
                entry_id: 1,
                file_name: name.clone(),
                content: vec![0; MAX_ATTACHMENT_CONTENT_BYTES],
            },
            LibraryResponse::DesignSource {
                entry_id: 1,
                file_name: name,
                asc_text: "a".repeat(MAX_ASC_TEXT_BYTES),
                frosting: frosted(MAX_FROSTED_TIERS),
            },
            LibraryResponse::NotFound,
            LibraryResponse::DesignSourceNotAvailable,
            LibraryResponse::DesignNativeNotAvailable,
        ] {
            assert_eq!(reply.validate(), Ok(()));
        }
    }

    /// a reply frame whose length prefix is over the reply limit is refused from the prefix
    /// alone: the stream holds no body, so reading it would fail with an I/O error instead.
    #[test]
    fn a_library_reply_frame_over_the_reply_limit_is_refused_before_its_body_is_read() {
        use crate::{client::ClientError, framing::FramingError, messages::NetError};
        let mut stream = std::io::Cursor::new((MAX_LIBRARY_REPLY_LEN + 1).to_le_bytes().to_vec());
        match crate::client::recv_library_response(&mut stream) {
            Err(ClientError::Net(NetError::Framing(FramingError::FrameTooLarge { len, max }))) => {
                assert_eq!(
                    (len, max),
                    (u64::from(MAX_LIBRARY_REPLY_LEN) + 1, MAX_LIBRARY_REPLY_LEN)
                );
            }
            other => panic!("expected FrameTooLarge, got {other:?}"),
        }
    }

    /// the reader accepts a reply above the control frame (a file) and turns a limit breach
    /// inside a frame that fits into an error instead of handing the reply on.
    #[test]
    fn recv_library_response_reads_a_file_reply_and_enforces_the_field_limits() {
        use crate::{client::ClientError, messages::NetError};
        let file = LibraryResponse::Attachment {
            name: "a.pdf".to_string(),
            content: vec![7; 2 * MAX_CONTROL_FRAME_LEN as usize],
        };
        let mut wire = Vec::new();
        crate::messages::write_message(&mut wire, &file).unwrap();
        let read = crate::client::recv_library_response(&mut std::io::Cursor::new(wire));
        assert_eq!(read.unwrap(), file);

        let (_, breach) = replies_over_the_limit().remove(2);
        let mut wire = Vec::new();
        crate::messages::write_message(&mut wire, &breach).unwrap();
        match crate::client::recv_library_response(&mut std::io::Cursor::new(wire)) {
            Err(ClientError::Net(NetError::LimitExceeded(message))) => {
                assert!(message.starts_with("Attachment.name"), "{message}");
            }
            other => panic!("expected LimitExceeded, got {other:?}"),
        }
    }

    /// the frosting limit equals the scene's plane limit.
    #[cfg(feature = "render")]
    #[test]
    fn the_frosting_limit_equals_the_scene_plane_limit() {
        assert_eq!(MAX_FROSTED_TIERS, crate::scene::MAX_PLANES);
    }

    #[test]
    fn performance_bounds_and_radii_must_be_finite() {
        for bad in [
            filter(PerformanceBoundWire::AtMost(f32::NAN), 20.0),
            filter(PerformanceBoundWire::AtLeast(f32::INFINITY), 20.0),
            filter(PerformanceBoundWire::AtLeast(5.0), f32::NAN),
            filter(PerformanceBoundWire::AtLeast(5.0), f32::NEG_INFINITY),
        ] {
            let range = RangeFilterWire {
                performance: vec![filter(PerformanceBoundWire::AtLeast(1.0), 1.0), bad],
                ..RangeFilterWire::default()
            };
            let message = range.validate().unwrap_err();
            assert!(message.contains("range.performance[1]"), "{message}");
        }
    }
}
