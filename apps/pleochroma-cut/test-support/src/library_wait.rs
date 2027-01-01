//! The library demonstrations' waits: for the exact page of a query and for the detail of the
//! clicked row.
//!
//! They act through [`LibraryProbe`], so the unit tests run them in virtual time and the film
//! runs them on the live window.

use crate::library_verdicts::{DetailSource, ExpectedPage, detail_committed, page_shown};
use std::time::Duration;

/// What the library panel shows.
#[derive(Clone, Debug, Default)]
pub struct PageFacts {
    /// The library source epoch.
    pub source_epoch: i32,
    /// The number of the last answered search request.
    pub request: i32,
    /// The ids of the listed rows, in order.
    pub ids: Vec<i32>,
    /// The matched count.
    pub matched: i32,
    /// The total count.
    pub total: i32,
}

/// What the detail pane shows.
#[derive(Clone, Debug, Default)]
pub struct DetailFacts {
    /// The entry id.
    pub id: i32,
    /// The record's url.
    pub url: String,
    /// The revision stamp.
    pub revision: String,
    /// The library source epoch.
    pub source_epoch: i32,
}

/// The app as the library waits see it.
pub trait LibraryProbe {
    /// The list as it stands.
    fn page(&mut self) -> PageFacts;

    /// The detail pane as it stands.
    fn detail(&mut self) -> DetailFacts;

    /// Lets the app run for a moment and returns how much time passed.
    fn advance(&mut self) -> Duration;
}

/// The query counters read before an action: its page is the one of a later request of the
/// same library source.
#[derive(Clone, Copy, Debug)]
pub struct Receipt {
    source_epoch: i32,
    request: i32,
}

impl Receipt {
    /// The receipt of what `facts` shows.
    #[must_use]
    pub const fn before(facts: &PageFacts) -> Self {
        Self {
            source_epoch: facts.source_epoch,
            request: facts.request,
        }
    }

    const fn answered(self, facts: &PageFacts) -> bool {
        facts.source_epoch == self.source_epoch && facts.request != self.request
    }
}

/// Waits until the list shows exactly `expected`.
///
/// With `after`, the list must also be the answer to a later request of the same source;
/// `None` is for an action that sends no new request.
///
/// # Errors
///
/// The page did not arrive within `cap`.
pub fn wait_page(
    probe: &mut impl LibraryProbe,
    expected: &ExpectedPage,
    after: Option<Receipt>,
    cap: Duration,
) -> Result<(), String> {
    let mut waited = Duration::ZERO;
    loop {
        let facts = probe.page();
        let answered = after.is_none_or(|receipt| receipt.answered(&facts));
        if answered && page_shown(expected, &facts.ids, facts.matched, facts.total) {
            return Ok(());
        }
        if waited >= cap {
            return Err(format!(
                "the page did not arrive in {} s: expected {} of {} matched, shown {} of {} with {} rows{}",
                cap.as_secs(),
                expected.matched,
                expected.total,
                facts.matched,
                facts.total,
                facts.ids.len(),
                if answered { "" } else { ", no new answer" }
            ));
        }
        waited += probe.advance();
    }
}

/// Waits until the detail pane has committed the detail of `wanted`.
///
/// # Errors
///
/// It did not within `cap`.
pub fn wait_detail(
    probe: &mut impl LibraryProbe,
    wanted: DetailSource<'_>,
    cap: Duration,
) -> Result<(), String> {
    let mut spent = Duration::ZERO;
    loop {
        let facts = probe.detail();
        let shown = DetailSource {
            id: facts.id,
            url: &facts.url,
            revision: &facts.revision,
            source_epoch: facts.source_epoch,
        };
        if detail_committed(wanted, shown) {
            return Ok(());
        }
        if spent >= cap {
            return Err(format!(
                "its detail never committed in {} s (detail id {}, revision {:?})",
                cap.as_secs(),
                facts.id,
                facts.revision
            ));
        }
        spent += probe.advance();
    }
}
