//! Unit tests of [`crate::library_wait`], in virtual time.

use crate::{
    library_verdicts::{DetailSource, ExpectedPage},
    library_wait::{DetailFacts, LibraryProbe, PageFacts, Receipt, wait_detail, wait_page},
};
use std::time::Duration;

const TICK: Duration = Duration::from_millis(50);
const CAP: Duration = Duration::from_secs(10);

/// What the app shows from each moment on.
struct Fake {
    now: Duration,
    pages: Vec<(Duration, PageFacts)>,
    details: Vec<(Duration, DetailFacts)>,
}

impl Fake {
    fn at<T: Clone>(&self, shown: &[(Duration, T)]) -> T {
        shown
            .iter()
            .rev()
            .find(|(from, _)| *from <= self.now)
            .expect("something is shown from the start")
            .1
            .clone()
    }
}

impl LibraryProbe for Fake {
    fn page(&mut self) -> PageFacts {
        self.at(&self.pages)
    }

    fn detail(&mut self) -> DetailFacts {
        self.at(&self.details)
    }

    fn advance(&mut self) -> Duration {
        self.now += TICK;
        TICK
    }
}

const fn seconds(count: u64) -> Duration {
    Duration::from_secs(count)
}

fn page(request: i32, ids: &[i32]) -> PageFacts {
    PageFacts {
        source_epoch: 1,
        request,
        ids: ids.to_vec(),
        matched: i32::try_from(ids.len()).expect("a short page"),
        total: 9,
    }
}

fn expected(ids: &[i64]) -> ExpectedPage {
    ExpectedPage {
        ids: ids.to_vec(),
        matched: ids.len(),
        total: 9,
    }
}

fn pages(script: &[(u64, PageFacts)]) -> Fake {
    Fake {
        now: Duration::ZERO,
        pages: script
            .iter()
            .map(|(at, facts)| (seconds(*at), facts.clone()))
            .collect(),
        details: Vec::new(),
    }
}

/// The page before the query (same count, same first row), another
/// descending subset and the right rows of no new request are all refused until the exact page
/// of the new request arrives. Fails when a wait accepts a count, a first row or an order.
#[test]
fn only_the_exact_page_of_the_new_request_ends_the_wait() {
    let before = page(4, &[9, 6, 3]);
    let receipt = Receipt::before(&before);
    let other_source = PageFacts {
        source_epoch: 2,
        ..page(5, &[9, 7, 5])
    };
    let mut app = pages(&[
        (0, before),
        (1, page(5, &[9, 8, 2])),
        (2, page(4, &[9, 7, 5])),
        (3, other_source),
        (4, page(6, &[9, 7, 5])),
    ]);
    let wanted = expected(&[9, 7, 5]);
    assert_eq!(wait_page(&mut app, &wanted, Some(receipt), CAP), Ok(()));
    assert_eq!(app.now, seconds(4));
    let mut unchanged = pages(&[(0, page(4, &[9, 7, 5]))]);
    assert_eq!(wait_page(&mut unchanged, &wanted, None, CAP), Ok(()));
    assert_eq!(unchanged.now, Duration::ZERO);
}

/// An empty result is accepted when it arrives, and only as an empty list.
#[test]
fn an_empty_result_ends_the_wait_when_nothing_is_listed() {
    let before = page(1, &[3, 2]);
    let receipt = Receipt::before(&before);
    let mut app = pages(&[(0, before), (2, page(2, &[]))]);
    assert_eq!(
        wait_page(&mut app, &expected(&[]), Some(receipt), CAP),
        Ok(())
    );
    assert_eq!(app.now, seconds(2));
}

/// A page that never arrives ends at the cap with an error.
#[test]
fn a_page_that_never_arrives_ends_at_the_cap() {
    let mut app = pages(&[(0, page(1, &[9, 8, 2]))]);
    let error = wait_page(&mut app, &expected(&[9, 7, 5]), None, CAP)
        .expect_err("the wrong rows never end the wait");
    assert_eq!(
        error,
        "the page did not arrive in 10 s: expected 3 of 9 matched, shown 3 of 9 with 3 rows"
    );
    assert_eq!(app.now, CAP);
}

fn detail(url: &str, source_epoch: i32) -> DetailFacts {
    DetailFacts {
        id: 7,
        url: url.to_owned(),
        revision: "r1".to_owned(),
        source_epoch,
    }
}

/// A detail with the same number of another record or source is refused
/// until the clicked row's detail arrives; one that never arrives ends at the cap.
#[test]
fn only_the_clicked_rows_detail_ends_the_wait() {
    let wanted = DetailSource {
        id: 7,
        url: "local://seven.asc",
        revision: "r1",
        source_epoch: 1,
    };
    let shows = |details: Vec<(Duration, DetailFacts)>| Fake {
        now: Duration::ZERO,
        pages: Vec::new(),
        details,
    };
    let mut app = shows(vec![
        (seconds(0), detail("https://example.test/seven", 1)),
        (seconds(1), detail("local://seven.asc", 2)),
        (seconds(3), detail("local://seven.asc", 1)),
    ]);
    assert_eq!(wait_detail(&mut app, wanted, CAP), Ok(()));
    assert_eq!(app.now, seconds(3));
    let mut foreign = shows(vec![(seconds(0), detail("local://seven.asc", 2))]);
    assert!(wait_detail(&mut foreign, wanted, CAP).is_err());
    assert_eq!(foreign.now, CAP);
}
