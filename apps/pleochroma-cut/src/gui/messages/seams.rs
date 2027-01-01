//! Observes or drives message boards in harnesses and unit tests.

use super::{
    BOARDS, Joined, MainWindow, MessageKind, MessageWindow, board::{Card, newest_problem},
    tell, update_board,
};

#[derive(Debug, PartialEq, Eq)]
pub struct SeenCard {
    pub window: &'static str,
    pub id: i32,
    pub kind: MessageKind,
    pub text: String,
}

impl SeenCard {
    fn new(entry: &Joined, card: &Card) -> Self {
        Self { window: entry.name, id: card.id, kind: card.kind, text: card.text.clone() }
    }
}

fn joined() -> Vec<Joined> {
    BOARDS.peek(|boards| boards.joined.clone())
}

fn visible() -> impl Iterator<Item = Joined> {
    joined().into_iter().filter(|entry| {
        (entry.visible)() && (entry.name == MainWindow::NAME || (entry.open)())
    })
}

pub fn visible_cards() -> Vec<SeenCard> {
    let mut cards = Vec::new();
    for entry in visible() {
        cards.extend(entry.board.borrow().cards().iter().map(|card| SeenCard::new(&entry, card)));
    }
    cards
}

pub fn visible_problem() -> Option<SeenCard> {
    visible().filter_map(|entry| {
        let board = entry.board.borrow();
        newest_problem(board.cards().iter()).map(|card| SeenCard::new(&entry, card))
    }).max_by_key(|card| card.id)
}

pub fn raise(ui: &MainWindow, kind: &str, text: &str) {
    if let Some(kind) = MessageKind::from_slint(kind) {
        tell(ui, text, kind);
    } else {
        tell(ui, &format!("Unknown message kind {kind:?}."), MessageKind::Error);
    }
}

pub fn work_in(name: &str) -> bool {
    let id = joined().iter().rev().find(|entry| entry.name == name && !(entry.gone)())
        .map(|entry| entry.id);
    if let Some(id) = id {
        BOARDS.with_mut(|boards| boards.working = id);
    }
    id.is_some()
}

pub fn dismiss_text(text: &str) -> bool {
    dismiss_latest(|entry| entry.board.borrow().id_of(text))
}

pub fn dismiss_logged(name: &str, kind: &str, text: &str) -> bool {
    dismiss_latest(|entry| {
        if entry.name != name {
            return None;
        }
        let board = entry.board.borrow();
        board.cards().iter().find(|card| {
            card.kind.as_slint() == kind && card.text == text
        }).map(|card| card.id)
    })
}

pub fn dismiss_card(id: i32) -> bool {
    dismiss_latest(|entry| {
        entry.board.borrow().cards().iter().any(|card| card.id == id).then_some(id)
    })
}

/// Dismisses every card of the visible stacks.
pub fn dismiss_visible() {
    for card in visible_cards() {
        dismiss_card(card.id);
    }
}

fn dismiss_latest(card_of: impl Fn(&Joined) -> Option<i32>) -> bool {
    let target = visible().filter_map(|entry| {
        card_of(&entry).map(|card| (entry.id, card))
    }).max_by_key(|&(_, card)| card);
    if let Some((window, card)) = target {
        update_board(window, |board| board.dismiss(card));
    }
    target.is_some()
}
