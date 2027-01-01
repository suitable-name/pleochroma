//! What a claim of a pairing link on the network shares with the Help another coordinator page
//! that asked for it.
//!
//! A code is redeemed once: Connect pressed again with the same link while its claim is still
//! out joins that claim ([`Ticket::join`]). A claim of another link runs beside it, and the
//! link asked for last is the one that stays saved ([`Ticket::save_if_newest`]).

use crate::{blocks::lock::lock, gui::util::write_queue::Latest};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

/// What a claim reports when a link asked for after it is saved already.
const SUPERSEDED: &str =
    "A link connected after this one is saved instead. This code is used up; make a new one.";

/// Who wants the claim.
struct Wanted {
    /// The newest preparation that asked for this link.
    number: u64,
    /// Nobody wanted the claim when it came to redeem: it redeems nothing.
    given_up: bool,
    /// The claim is saved.
    saved: bool,
}

/// One claim in flight; its clones share it.
#[derive(Clone)]
pub(super) struct Ticket {
    wanted: Arc<Mutex<Wanted>>,
    /// The preparations of the page.
    preparation: Latest,
    /// The number of the newest preparation whose claim is saved, shared by the claims of
    /// the page.
    newest_saved: Arc<AtomicU64>,
}

impl Ticket {
    /// The ticket of the claim that preparation `number` begins.
    pub(super) fn new(number: u64, preparation: Latest, newest_saved: Arc<AtomicU64>) -> Self {
        let wanted = Wanted {
            number,
            given_up: false,
            saved: false,
        };
        Self {
            wanted: Arc::new(Mutex::new(wanted)),
            preparation,
            newest_saved,
        }
    }

    /// Whether `other` is a clone of this ticket.
    pub(super) fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.wanted, &other.wanted)
    }

    /// The newest preparation that asked for this claim.
    pub(super) fn number(&self) -> u64 {
        lock(&self.wanted).number
    }

    /// Makes preparation `number` wait for this claim. False when the claim has already
    /// given up without redeeming, so a new one is needed.
    pub(super) fn join(&self, number: u64) -> bool {
        let saved = {
            let mut wanted = lock(&self.wanted);
            if wanted.given_up {
                return false;
            }
            wanted.number = number;
            wanted.saved
        };
        // `newest_saved` only ever rises, so it needs no lock of the ticket.
        if saved {
            self.newest_saved.fetch_max(number, Ordering::SeqCst);
        }
        true
    }

    /// Whether the code is to be redeemed: a preparation that asked for it is still the
    /// newest. A "no" is final ([`Self::join`] is refused after it).
    pub(super) fn redeem_wanted(&self) -> bool {
        let mut wanted = lock(&self.wanted);
        let yes = !wanted.given_up && self.preparation.is_latest(wanted.number);
        wanted.given_up = !yes;
        yes
    }

    /// Saves the claim with `save`, unless a link asked for after it is saved already. Call it
    /// on the write queue, where the saves run one after the other.
    ///
    /// # Errors
    ///
    /// The error of `save`, or the sentence that says a later link stays.
    pub(super) fn save_if_newest(
        &self,
        save: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        if self.newest_saved.load(Ordering::SeqCst) > self.number() {
            return Err(SUPERSEDED.to_owned());
        }
        save()?;
        let mut wanted = lock(&self.wanted);
        wanted.saved = true;
        self.newest_saved.fetch_max(wanted.number, Ordering::SeqCst);
        drop(wanted);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A claim that gave up redeems nothing and is joined by no one; one that was cancelled
    /// and joined before it came to redeem goes on. Fails when a claim that answered "no"
    /// can be joined (the joiner would be told the connection was cancelled).
    #[test]
    fn a_claim_is_joined_until_it_has_given_up() {
        let preparation = Latest::default();
        let newest = Arc::new(AtomicU64::new(0));

        let joined = Ticket::new(preparation.take(), preparation.clone(), Arc::clone(&newest));
        let _cancelled = preparation.take();
        assert!(joined.join(preparation.take()));
        assert!(joined.redeem_wanted(), "the joiner wants it");

        let given_up = Ticket::new(preparation.take(), preparation.clone(), newest);
        let _cancelled = preparation.take();
        assert!(!given_up.redeem_wanted());
        assert!(
            !given_up.join(preparation.take()),
            "a given-up claim was joined"
        );
        assert!(!given_up.redeem_wanted());
    }

    /// The link asked for last stays saved, whichever claim answers last; a joined claim
    /// counts from the join. Fails when the saves are taken in the order they arrive.
    #[test]
    fn the_link_asked_for_last_stays_saved() {
        let preparation = Latest::default();
        let newest = Arc::new(AtomicU64::new(0));
        let ticket = || Ticket::new(preparation.take(), preparation.clone(), Arc::clone(&newest));

        let (first, second) = (ticket(), ticket());
        assert_eq!(second.save_if_newest(|| Ok(())), Ok(()));
        assert_eq!(
            first.save_if_newest(|| panic!("an older link was saved over a newer one")),
            Err(SUPERSEDED.to_owned())
        );

        // The first link connected again: now it is the one asked for last.
        let (first, second) = (ticket(), ticket());
        assert!(first.join(preparation.take()));
        assert_eq!(second.save_if_newest(|| Ok(())), Ok(()));
        assert_eq!(first.save_if_newest(|| Ok(())), Ok(()));

        // Joined after its save: a claim asked for before the join does not replace it.
        let (kept, older) = (ticket(), ticket());
        assert_eq!(kept.save_if_newest(|| Ok(())), Ok(()));
        assert!(kept.join(preparation.take()));
        assert!(older.save_if_newest(|| Ok(())).is_err());
    }

    /// A save that fails does not count: the older link may still be saved.
    #[test]
    fn a_failed_save_leaves_the_older_link_its_turn() {
        let preparation = Latest::default();
        let newest = Arc::new(AtomicU64::new(0));
        let older = Ticket::new(preparation.take(), preparation.clone(), Arc::clone(&newest));
        let newer = Ticket::new(preparation.take(), preparation, newest);
        assert!(newer.save_if_newest(|| Err("full".to_owned())).is_err());
        assert_eq!(older.save_if_newest(|| Ok(())), Ok(()));
    }
}
