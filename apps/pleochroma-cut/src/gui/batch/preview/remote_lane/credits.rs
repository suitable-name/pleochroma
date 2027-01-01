//! The pure bookkeeping of a batched remote dispatcher: how many items it may have
//! outstanding and how big its next request is. No sockets, so it is testable on its own.
//!
//! A worker that advertises `batch_credits` accepts that many OUTSTANDING ITEMS across all of
//! a connection's batches (an item is outstanding from the send until its `BATCH_ITEM_DONE` or
//! `BATCH_ITEM_FAILED`; the unanswered items of a cancelled or refused batch return their
//! credits at its `BATCH_DONE`). A server that advertises `0` takes no batches.

use pleochroma_net::messages::MAX_BATCH_ITEMS;

/// The fewest items a credit-mode request carries while credits allow more (a request of one
/// item costs a whole scene encode for one picture).
const MIN_REQUEST_ITEMS: usize = 2;

/// Outstanding-item bookkeeping for one connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Credits {
    credits: usize,
    outstanding: usize,
}

impl Credits {
    /// A fresh ledger for a connection whose `WELCOME` advertised `credits`.
    #[must_use]
    pub(super) fn new(credits: u16) -> Self {
        Self {
            credits: usize::from(credits),
            outstanding: 0,
        }
    }

    /// Whether the ledger has credits: `false` before the first connect (the default ledger).
    #[must_use]
    pub(super) const fn active(&self) -> bool {
        self.credits > 0
    }

    /// The credits the worker advertised.
    #[must_use]
    pub(super) const fn total(&self) -> usize {
        self.credits
    }

    /// Items sent and not yet answered.
    #[cfg(test)]
    #[must_use]
    pub(super) const fn outstanding(&self) -> usize {
        self.outstanding
    }

    /// Credits not in use.
    #[must_use]
    pub(super) const fn room(&self) -> usize {
        self.credits.saturating_sub(self.outstanding)
    }

    /// The most items one request carries: `batch_size` within `1..=MAX_BATCH_ITEMS`
    /// and never above the credits.
    #[must_use]
    pub(super) fn request_cap(&self, batch_size: usize) -> usize {
        batch_size.clamp(1, MAX_BATCH_ITEMS).min(self.credits)
    }

    /// The size of the next request: `clamp(credits - outstanding, 2, batch_size)`, or
    /// `None` when the free credits do not reach the smallest request (or the ledger has no
    /// credits). Rounded to whole designs by the caller, never above the room.
    #[must_use]
    pub(super) fn want(&self, batch_size: usize) -> Option<usize> {
        let cap = self.request_cap(batch_size);
        let floor = cap.min(MIN_REQUEST_ITEMS);
        let room = self.room();
        (self.active() && room >= floor).then_some(room.clamp(floor, cap))
    }

    /// `items` were sent.
    pub(super) const fn sent(&mut self, items: usize) {
        self.outstanding = self.outstanding.saturating_add(items);
    }

    /// `items` were answered, or returned by a batch that ended without answering them.
    pub(super) const fn returned(&mut self, items: usize) {
        self.outstanding = self.outstanding.saturating_sub(items);
    }
}

/// Whether the look-ahead request may be built: only while the shared pool holds more than
/// twice the credits, so the local producers keep the tail of a run.
#[must_use]
pub(super) const fn lookahead_allowed(shared_len: usize, credits: usize) -> bool {
    shared_len > credits.saturating_mul(2)
}

/// How many pictures the next look-ahead step claims: one design's worth (`1` claims the first
/// picture and its sibling view), and none once the look-ahead holds a full request. Building the
/// look-ahead a design at a time keeps the run's polling of replies and deadlines responsive:
/// a build that resolves a whole request before the next poll would stall the lane.
#[must_use]
pub(super) fn lookahead_step_claim(ready_items: usize, request_cap: usize) -> usize {
    usize::from(ready_items < request_cap)
}

/// How many leading items of a request to keep so that it holds only whole designs and at
/// most `limit` items. `designs` names each item's design in order (a design's views are
/// neighbours). When not even the first design fits, the first `limit` items are kept: its
/// views are independent pictures, so splitting it is correct, only less tidy.
#[must_use]
pub(super) fn whole_designs_within(designs: &[i64], limit: usize) -> usize {
    let limit = limit.min(designs.len());
    let mut kept = 0;
    let mut start = 0;
    while let Some(&design) = designs.get(start) {
        let end = start
            + designs
                .iter()
                .skip(start)
                .take_while(|&&other| other == design)
                .count();
        if end > limit {
            break;
        }
        kept = end;
        start = end;
    }
    if kept == 0 { limit } else { kept }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drives the ledger like the dispatcher: `top_up` after every answered item.
    fn top_up(credits: &mut Credits, queue: &mut usize, batch_size: usize) -> Vec<usize> {
        let mut sent = Vec::new();
        while let Some(want) = credits.want(batch_size) {
            let take = want.min(*queue);
            if take == 0 {
                break;
            }
            *queue -= take;
            credits.sent(take);
            sent.push(take);
        }
        sent
    }

    #[test]
    fn a_ledger_without_credits_sends_nothing() {
        for credits in [Credits::default(), Credits::new(0)] {
            assert!(!credits.active());
            assert_eq!(credits.want(10), None);
            assert_eq!(credits.request_cap(10), 0);
        }
    }

    #[test]
    fn the_request_size_is_the_free_credits_clamped_to_two_and_the_batch_size() {
        let mut credits = Credits::new(12);
        assert_eq!(credits.want(10), Some(10));
        credits.sent(10);
        assert_eq!(credits.room(), 2);
        assert_eq!(credits.want(10), Some(2));
        credits.sent(2);
        assert_eq!(credits.want(10), None, "no credit left");
        credits.returned(1);
        assert_eq!(
            credits.want(10),
            None,
            "one free credit is below the minimum request"
        );
        credits.returned(1);
        assert_eq!(credits.want(10), Some(2));
        credits.returned(6);
        assert_eq!(credits.want(10), Some(8));
        // A batch size of one is honoured, and so are tiny credit counts.
        assert_eq!(Credits::new(12).want(1), Some(1));
        assert_eq!(Credits::new(1).want(10), Some(1));
        assert_eq!(Credits::new(40).want(100), Some(MAX_BATCH_ITEMS));
    }

    #[test]
    fn top_up_sends_again_as_each_item_is_answered() {
        let mut credits = Credits::new(4);
        let mut queue = 20;
        assert_eq!(top_up(&mut credits, &mut queue, 10), vec![4]);
        assert_eq!(credits.outstanding(), 4);
        // First answer: one free credit, still below the minimum request of two.
        credits.returned(1);
        assert_eq!(top_up(&mut credits, &mut queue, 10), [] as [usize; 0]);
        // Second answer: two free credits, the next request goes out at once.
        credits.returned(1);
        assert_eq!(top_up(&mut credits, &mut queue, 10), vec![2]);
        assert_eq!(credits.outstanding(), 4);
        assert_eq!(queue, 14);
        // Four answers at once free four credits: one request of four.
        credits.returned(4);
        assert_eq!(top_up(&mut credits, &mut queue, 10), vec![4]);
    }

    #[test]
    fn a_cancelled_batch_returns_its_unanswered_credits_at_its_end() {
        let mut credits = Credits::new(12);
        credits.sent(10);
        credits.returned(3); // three items answered before the cancel
        assert_eq!(credits.outstanding(), 7);
        credits.returned(7); // BATCH_DONE (cancelled): the seven unanswered items
        assert_eq!(credits.outstanding(), 0);
        assert_eq!(credits.room(), 12);
        // A late over-return never underflows.
        credits.returned(3);
        assert_eq!(credits.outstanding(), 0);
        assert_eq!(credits.room(), 12);
    }

    #[test]
    fn the_lookahead_waits_for_a_pool_larger_than_twice_the_credits() {
        assert!(!lookahead_allowed(0, 12));
        assert!(
            !lookahead_allowed(24, 12),
            "exactly twice leaves the tail to local lanes"
        );
        assert!(lookahead_allowed(25, 12));
    }

    /// The look-ahead grows one design per step and stops at a full request.
    #[test]
    fn the_lookahead_is_built_one_design_per_step_up_to_a_full_request() {
        assert_eq!(lookahead_step_claim(0, 10), 1);
        assert_eq!(lookahead_step_claim(9, 10), 1);
        assert_eq!(lookahead_step_claim(10, 10), 0);
        assert_eq!(lookahead_step_claim(12, 10), 0);
    }

    #[test]
    fn requests_are_rounded_to_whole_designs() {
        let designs = [1, 1, 2, 2, 3, 3];
        assert_eq!(whole_designs_within(&designs, 6), 6);
        assert_eq!(whole_designs_within(&designs, 5), 4);
        assert_eq!(whole_designs_within(&designs, 3), 2);
        assert_eq!(whole_designs_within(&designs, 2), 2);
        // Not even one design fits: its views are split rather than stalling the run.
        assert_eq!(whole_designs_within(&designs, 1), 1);
        assert_eq!(whole_designs_within(&designs, 0), 0);
        assert_eq!(whole_designs_within(&[], 5), 0);
        // A lone view is a design of one.
        assert_eq!(whole_designs_within(&[7, 8, 8], 2), 1);
    }
}
