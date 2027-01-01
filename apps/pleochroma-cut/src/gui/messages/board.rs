//! Keeps the messages of one window in newest-first order.

use super::MessageKind;

const SHOWN_CARDS: usize = 3;
const MAX_CARDS: usize = 20;

pub(super) struct Card {
    pub id: i32,
    pub kind: MessageKind,
    pub text: String,
    timed: bool,
}

#[derive(Default)]
pub(super) struct MessageBoard {
    cards: Vec<Card>,
}

impl MessageBoard {
    pub fn post(&mut self, id: i32, still_visible: bool, kind: MessageKind, text: &str) -> i32 {
        if !still_visible {
            self.cards.clear();
        }
        let equal = |card: &Card| card.kind == kind && card.text == text;
        if let Some(newest) = self.cards.first()
            && kind.stays()
            && equal(newest)
        {
            return newest.id;
        }
        self.cards.retain(|card| card.kind.stays() && !equal(card));
        self.cards.insert(0, Card {
            id,
            kind,
            text: text.to_owned(),
            timed: false,
        });
        if self.cards.len() > MAX_CARDS
            && let Some(oldest) = self.cards.pop()
        {
            tracing::warn!(dropped_text = %oldest.text, "Dropped the oldest window message");
        }
        id
    }

    pub fn start_time(&mut self, id: i32) -> bool {
        if let Some(card) = self.cards.iter_mut().find(|card| card.id == id)
            && !card.kind.stays()
            && !card.timed
        {
            card.timed = true;
            return true;
        }
        false
    }

    pub fn expire(&mut self, id: i32) -> bool {
        self.remove(|card| card.id == id && !card.kind.stays())
    }

    pub fn dismiss(&mut self, id: i32) -> bool {
        self.remove(|card| card.id == id)
    }

    pub fn dismiss_newest(&mut self) -> bool {
        self.cards.first().map(|card| card.id).is_some_and(|id| self.dismiss(id))
    }

    pub fn shown(&self) -> &[Card] {
        &self.cards[..self.cards.len().min(SHOWN_CARDS)]
    }

    pub const fn more(&self) -> usize {
        self.cards.len().saturating_sub(SHOWN_CARDS)
    }

    #[cfg(any(test, feature = "ui-harness"))]
    pub fn cards(&self) -> &[Card] {
        &self.cards
    }

    #[cfg(any(test, feature = "ui-harness"))]
    pub fn id_of(&self, text: &str) -> Option<i32> {
        self.cards.iter().find(|card| card.text == text).map(|card| card.id)
    }

    fn remove(&mut self, matches: impl FnMut(&Card) -> bool) -> bool {
        if let Some(index) = self.cards.iter().position(matches) {
            self.cards.remove(index);
            return true;
        }
        false
    }
}

#[cfg(any(test, feature = "ui-harness"))]
pub(super) fn newest_problem<'a>(cards: impl Iterator<Item = &'a Card>) -> Option<&'a Card> {
    cards.filter(|card| card.kind.stays()).max_by_key(|card| card.id)
}
