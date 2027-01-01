//! Walks the remote catalogue's own paginated listing to exhaustion.

use crate::transport::LibraryTransport;
use pleochroma_net::library::{DesignSummary, LibraryRequest, LibraryResponse, RangeFilterWire};

/// The most designs one walk collects. A worker that keeps every paging rule and still never
/// ends the walk is stopped here, so a hostile or broken worker cannot make the phone or the
/// desktop collect rows without end.
const MAX_CATALOGUE_ROWS: usize = 500_000;

/// Walks [`LibraryRequest::SearchPage`] to exhaustion, concatenating every page's
/// [`DesignSummary`] list into one `Vec` -- the
/// WHOLE remote catalogue matching the (currently always empty/unfiltered) query, not
/// just its first page. It uses a keyset cursor: `cursor: None` first, then each reply's
/// `next_cursor`, until it is `None`. Rows added on the remote during the walk are never skipped
/// or repeated.
///
/// The worker is not trusted to end the walk. Every page is checked against the paging rules of
/// [`LibraryResponse::SearchResultsPage`]: the ids are above the cursor that was sent and ascend
/// strictly, and `next_cursor`, when there is one, is the last id of the page. A page that breaks
/// a rule, or a walk that collects more than [`MAX_CATALOGUE_ROWS`] designs, ends the sync.
///
/// The error is the reason the sync failed: a request that failed, a reply other than
/// [`LibraryResponse::SearchResultsPage`], or a broken paging rule. Nothing is written locally
/// here, so the database is left unchanged.
pub(super) fn enumerate_remote_catalogue<T: LibraryTransport>(
    transport: &T,
) -> Result<Vec<DesignSummary>, String> {
    walk_catalogue(transport, MAX_CATALOGUE_ROWS)
}

/// [`enumerate_remote_catalogue`] with the row cap as a parameter.
fn walk_catalogue<T: LibraryTransport>(
    transport: &T,
    row_cap: usize,
) -> Result<Vec<DesignSummary>, String> {
    let mut summaries: Vec<DesignSummary> = Vec::new();
    let mut cursor: Option<i64> = None;
    loop {
        let request = LibraryRequest::SearchPage {
            query: String::new(),
            shape_filter: "All".to_string(),
            gear_filter: "All".to_string(),
            range: RangeFilterWire::default(),
            cursor,
            tag_filter: None,
        };
        match transport.request(&request) {
            Ok(LibraryResponse::SearchResultsPage {
                results,
                next_cursor,
                // The unfiltered walk sets no `range.performance`, so the worker sends `0` here.
                excluded_for_missing_curves: _,
            }) => {
                if let Err(rule) = check_page(&results, next_cursor, cursor) {
                    return Err(format!("remote worker sent a bad catalogue page: {rule}"));
                }
                if summaries.len().saturating_add(results.len()) > row_cap {
                    return Err(format!(
                        "remote worker's catalogue is larger than the {row_cap} designs a sync collects"
                    ));
                }
                summaries.extend(results);
                match next_cursor {
                    Some(c) => cursor = Some(c),
                    None => return Ok(summaries),
                }
            }
            Ok(other) => {
                return Err(format!(
                    "remote worker replied to SearchPage with an unexpected message: {other:?}"
                ));
            }
            Err(e) => {
                return Err(format!("could not list the remote library: {e}"));
            }
        }
    }
}

/// Checks one reply against the rules of [`LibraryResponse::SearchResultsPage`]: `sent` is the
/// cursor of the request it answers.
///
/// Every id of `results` must be above `sent` (every id, for the first page) and the ids must
/// ascend strictly. A `next_cursor` must equal the last id of `results`, so that it is above
/// `sent` too and the walk moves forward on every round trip; a page with a `next_cursor` and no
/// rows breaks this.
fn check_page(
    results: &[DesignSummary],
    next_cursor: Option<i64>,
    sent: Option<i64>,
) -> Result<(), &'static str> {
    let mut previous = sent;
    for row in results {
        if previous.is_some_and(|floor| row.entry_id <= floor) {
            return Err("its ids are not above the cursor and ascending");
        }
        previous = Some(row.entry_id);
    }
    match next_cursor {
        Some(next) if results.last().map(|row| row.entry_id) != Some(next) => {
            Err("its next cursor is not the id of its last design")
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{testing::design_summary, transport::Failure};
    use std::{cell::RefCell, collections::VecDeque};

    /// A transport that answers every `SearchPage` with the next scripted reply (and records the
    /// cursor it was asked for), then fails the request when the script is used up.
    struct Pages {
        replies: RefCell<VecDeque<LibraryResponse>>,
        cursors: RefCell<Vec<Option<i64>>>,
    }

    impl Pages {
        fn new(replies: Vec<LibraryResponse>) -> Self {
            Self {
                replies: RefCell::new(replies.into()),
                cursors: RefCell::new(Vec::new()),
            }
        }
    }

    impl LibraryTransport for Pages {
        type Error = String;

        fn failure(_error: &String) -> Failure {
            Failure::Request
        }

        fn request(&self, req: &LibraryRequest) -> Result<LibraryResponse, String> {
            if let LibraryRequest::SearchPage { cursor, .. } = req {
                self.cursors.borrow_mut().push(*cursor);
            }
            self.replies
                .borrow_mut()
                .pop_front()
                .ok_or_else(|| "the script is used up".to_owned())
        }
    }

    fn page(ids: &[i64], next_cursor: Option<i64>) -> LibraryResponse {
        LibraryResponse::SearchResultsPage {
            results: ids
                .iter()
                .map(|id| {
                    design_summary(*id, "Design", &format!("https://example.test/{id}"), "v1")
                })
                .collect(),
            next_cursor,
            excluded_for_missing_curves: 0,
        }
    }

    fn failure(outcome: Result<Vec<DesignSummary>, String>) -> String {
        outcome.expect_err("expected a failed walk")
    }

    /// a server that keeps every paging rule still gets all its pages walked.
    #[test]
    fn a_walk_that_keeps_the_rules_collects_every_page() {
        let transport = Pages::new(vec![
            page(&[1, 2], Some(2)),
            page(&[5, 9], Some(9)),
            page(&[12], None),
        ]);
        let summaries = walk_catalogue(&transport, 10).unwrap();
        let ids: Vec<i64> = summaries.iter().map(|s| s.entry_id).collect();
        assert_eq!(ids, [1, 2, 5, 9, 12]);
        assert_eq!(*transport.cursors.borrow(), [None, Some(2), Some(9)]);
    }

    /// a server that answers every request with the same full page fails the walk.
    #[test]
    fn a_transport_that_repeats_a_page_fails_the_walk() {
        // The same full page forever: the second reply holds ids that are not above the cursor.
        let transport = Pages::new(vec![
            page(&[1, 2], Some(2)),
            page(&[1, 2], Some(2)),
            page(&[1, 2], Some(2)),
        ]);
        let message = failure(walk_catalogue(&transport, 100));
        assert!(message.contains("bad catalogue page"), "{message}");
        assert_eq!(
            transport.cursors.borrow().len(),
            2,
            "the walk stops at the first repeated page"
        );
    }

    /// ids that do not ascend, or are not above the cursor, fail the walk.
    #[test]
    fn ids_that_do_not_ascend_fail_the_walk() {
        let message = failure(walk_catalogue(&Pages::new(vec![page(&[3, 2], None)]), 100));
        assert!(message.contains("ascending"), "{message}");
        let message = failure(walk_catalogue(&Pages::new(vec![page(&[3, 3], None)]), 100));
        assert!(message.contains("ascending"), "{message}");
        // The first id of a later page must be above the cursor, not only above zero.
        let transport = Pages::new(vec![page(&[4, 6], Some(6)), page(&[6, 7], None)]);
        let message = failure(walk_catalogue(&transport, 100));
        assert!(message.contains("above the cursor"), "{message}");
    }

    /// a `next_cursor` that is not the last id of its page fails the walk.
    #[test]
    fn a_next_cursor_that_is_not_the_last_id_fails_the_walk() {
        let message = failure(walk_catalogue(
            &Pages::new(vec![page(&[1, 2], Some(1))]),
            100,
        ));
        assert!(message.contains("next cursor"), "{message}");
        let message = failure(walk_catalogue(
            &Pages::new(vec![page(&[1, 2], Some(40))]),
            100,
        ));
        assert!(message.contains("next cursor"), "{message}");
    }

    /// an empty page that still names a `next_cursor` fails the walk (no progress).
    #[test]
    fn an_empty_page_with_a_next_cursor_fails_the_walk() {
        let transport = Pages::new(vec![page(&[1, 2], Some(2)), page(&[], Some(2))]);
        let message = failure(walk_catalogue(&transport, 100));
        assert!(message.contains("next cursor"), "{message}");
        // An empty last page is the legitimate end after a full page.
        let transport = Pages::new(vec![page(&[1, 2], Some(2)), page(&[], None)]);
        assert_eq!(walk_catalogue(&transport, 100).unwrap().len(), 2);
    }

    /// every page request of the walk is the unfiltered listing. The worker
    /// reads "All" (shape and gear), an empty query and no tag as no filter at all (the vault's
    /// `filter_text` maps "All" and empty text to `None`; that half is held by the vault lane), so
    /// the walk collects the whole catalogue and not a filtered part of it.
    #[test]
    fn every_page_request_asks_for_the_unfiltered_listing() {
        /// The query, shape, gear and tag filter of one page request.
        type Filters = (String, String, String, Option<String>);
        struct Recorder(RefCell<Vec<Filters>>);
        impl LibraryTransport for Recorder {
            type Error = String;

            fn failure(_error: &String) -> Failure {
                Failure::Request
            }

            fn request(&self, req: &LibraryRequest) -> Result<LibraryResponse, String> {
                let LibraryRequest::SearchPage {
                    query,
                    shape_filter,
                    gear_filter,
                    tag_filter,
                    cursor,
                    ..
                } = req
                else {
                    return Err("only SearchPage is expected".to_owned());
                };
                self.0.borrow_mut().push((
                    query.clone(),
                    shape_filter.clone(),
                    gear_filter.clone(),
                    tag_filter.clone(),
                ));
                Ok(match cursor {
                    None => page(&[1], Some(1)),
                    Some(_) => page(&[2], None),
                })
            }
        }
        let recorder = Recorder(RefCell::new(Vec::new()));
        assert_eq!(walk_catalogue(&recorder, 10).unwrap().len(), 2);
        let seen = recorder.0.borrow();
        assert_eq!(seen.len(), 2, "both pages were asked for");
        for (query, shape, gear, tag) in seen.iter() {
            assert_eq!(query, "");
            assert_eq!(shape, "All");
            assert_eq!(gear, "All");
            assert_eq!(*tag, None);
        }
    }

    /// a walk that keeps the rules but never ends is stopped by the row cap.
    #[test]
    fn a_walk_that_never_ends_is_stopped_by_the_row_cap() {
        let transport = Pages::new(vec![
            page(&[1, 2], Some(2)),
            page(&[3, 4], Some(4)),
            page(&[5, 6], Some(6)),
        ]);
        let message = failure(walk_catalogue(&transport, 3));
        assert!(message.contains("larger than"), "{message}");
        assert_eq!(transport.cursors.borrow().len(), 2);
    }
}
