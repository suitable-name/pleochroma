//! Routes messages to the window where the cutter is working.

mod board;
#[cfg(any(test, feature = "ui-harness"))]
pub mod seams;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::atomic::{AtomicI32, Ordering},
    time::Duration,
};

use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::{
    ColorPatternWindow, CompareWindow, HelpWindow, LocateWindow, MainWindow,
    MaterialReferenceWindow, MessageModel, MessageRow, PathsWindow, RigWindow,
    RoughColourWindow, RoughPlannerWindow,
};

use super::{model_sync::sync_rows, window_local::window_local};
use board::MessageBoard;

const PASSING_TIME: Duration = Duration::from_millis(3500);
static NEXT_WINDOW: AtomicI32 = AtomicI32::new(1);

window_local! {
    static BOARDS: Boards, holds: |_| false;
}

#[derive(Default)]
struct Boards {
    joined: Vec<Joined>,
    working: i32,
    next_card: i32,
}

#[derive(Clone)]
struct Joined {
    id: i32,
    #[cfg(any(test, feature = "ui-harness"))]
    name: &'static str,
    board: Rc<RefCell<MessageBoard>>,
    gone: Rc<dyn Fn() -> bool>,
    open: Rc<dyn Fn() -> bool>,
    visible: Rc<dyn Fn() -> bool>,
    push: Rc<dyn Fn()>,
    publishing: Rc<Cell<PublishState>>,
}

/// A property or row update can call back into the board while it is being published.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum PublishState {
    #[default]
    Idle,
    Publishing,
    Dirty,
}

/// A cut window with its own message stack.
pub trait MessageWindow: ComponentHandle + 'static {
    const NAME: &'static str;

    fn messages(&self) -> MessageModel<'_>;
}

macro_rules! message_windows {
    ($($window:ty),+ $(,)?) => {
        $(
            impl MessageWindow for $window {
                const NAME: &'static str = stringify!($window);

                fn messages(&self) -> MessageModel<'_> {
                    self.global::<MessageModel>()
                }
            }
        )+
    };
}

message_windows!(
    MainWindow, RoughPlannerWindow, LocateWindow, RigWindow, RoughColourWindow,
    ColorPatternWindow, CompareWindow, PathsWindow, MaterialReferenceWindow, HelpWindow,
);

/// Joins the window once, giving its cards their own board and row model.
pub fn install<W: MessageWindow>(window: &W) {
    let model: MessageModel<'_> = window.messages();
    if model.get_window_id() != 0 {
        return;
    }
    let id = NEXT_WINDOW.fetch_add(1, Ordering::Relaxed);
    let joined = joined_window(window, id);
    BOARDS.with_mut(|boards| {
        boards.joined.retain(|entry| !(entry.gone)());
        boards.joined.push(joined);
    });

    model.on_drawn(move |card| start_time(id, card));
    model.on_dismiss(move |card| update_board(id, |board| board.dismiss(card)));
    model.on_dismiss_newest(move || update_board(id, MessageBoard::dismiss_newest));
    model.set_rows(ModelRc::new(VecModel::default()));
    model.set_window_id(id);

    #[cfg(not(feature = "ui-harness"))]
    if W::NAME != MainWindow::NAME {
        watch_focus(window, id);
    }
}

fn joined_window<W: MessageWindow>(window: &W, id: i32) -> Joined {
    let weak = window.as_weak();
    let gone = {
        let weak = weak.clone();
        Rc::new(move || weak.upgrade().is_none())
    };
    let open = {
        let weak = weak.clone();
        Rc::new(move || {
            weak.upgrade().is_some_and(|window| {
                window.window().is_visible() && !window.window().is_minimized()
            })
        })
    };
    let visible = {
        let weak = weak.clone();
        Rc::new(move || weak.upgrade().is_some_and(|window| window.messages().get_visible()))
    };
    let board = Rc::<RefCell<MessageBoard>>::default();
    let publishing = Rc::<Cell<PublishState>>::default();
    let push = {
        let board = Rc::clone(&board);
        let publishing = Rc::clone(&publishing);
        Rc::new(move || {
            if let Some(window) = weak.upgrade() {
                publish(&window.messages(), &board, &publishing);
            }
        })
    };
    Joined {
        id,
        #[cfg(any(test, feature = "ui-harness"))]
        name: W::NAME,
        board,
        gone,
        open,
        visible,
        push,
        publishing,
    }
}

fn entry_for(id: i32) -> Option<Joined> {
    BOARDS.peek(|boards| boards.joined.iter().find(|joined| joined.id == id).cloned())
}

fn start_time(window_id: i32, card: i32) {
    if let Some(entry) = entry_for(window_id)
        && entry.board.borrow_mut().start_time(card)
    {
        slint::Timer::single_shot(PASSING_TIME, move || {
            update_board(window_id, |board| board.expire(card));
        });
    }
}

fn update_board(window_id: i32, change: impl FnOnce(&mut MessageBoard) -> bool) {
    if let Some(entry) = entry_for(window_id) {
        let changed = change(&mut entry.board.borrow_mut());
        if changed {
            (entry.push)();
        }
    }
}

/// Shows a message in this window.
pub fn tell_in<W: MessageWindow>(window: &W, msg: &str, kind: MessageKind) {
    install(window);
    post_to(window.messages().get_window_id(), msg, kind);
}

#[cfg(test)]
pub fn dismiss_test_window(window: &MainWindow) {
    install(window);
    update_board(window.messages().get_window_id(), |board| {
        let had_cards = board.dismiss_newest();
        while board.dismiss_newest() {}
        had_cards
    });
}

fn post_to(window_id: i32, msg: &str, kind: MessageKind) {
    let Some(entry) = entry_for(window_id) else {
        return;
    };
    #[cfg(feature = "ui-harness")]
    crate::harness_support::note_message(entry.name, kind.as_slint(), msg);
    let next_card = BOARDS.with_mut(|boards| {
        boards.next_card += 1;
        boards.next_card
    });
    let visible = entry.publishing.get() != PublishState::Idle || (entry.visible)();
    let posted = entry.board.borrow_mut().post(next_card, visible, kind, msg);
    if posted == next_card {
        (entry.push)();
    }
}

fn publish(model: &MessageModel<'_>, board: &RefCell<MessageBoard>, state: &Cell<PublishState>) {
    if state.replace(PublishState::Publishing) != PublishState::Idle {
        state.set(PublishState::Dirty);
        return;
    }

    loop {
        let (rows, more) = {
            let board = board.borrow();
            let rows: Vec<_> = board.shown().iter().map(|card| MessageRow {
                id: card.id,
                kind: card.kind.as_slint().into(),
                text: card.text.as_str().into(),
            }).collect();
            let more = i32::try_from(board.more()).unwrap_or_default();
            (rows, more)
        };
        let newest = rows.first().cloned();
        sync_stack(model, rows);
        let current = || state.get() == PublishState::Publishing;
        if current() {
            model.set_text(newest.as_ref().map_or_else(Default::default, |row| row.text.clone()));
        }
        if current() {
            model.set_kind(newest.as_ref().map_or_else(
                || MessageKind::Info.as_slint().into(),
                |row| row.kind.clone(),
            ));
        }
        if current() {
            model.set_visible(newest.is_some());
        }
        if current() {
            model.set_more(more);
        }
        if state.replace(PublishState::Publishing) != PublishState::Dirty {
            state.set(PublishState::Idle);
            break;
        }
    }
}

fn sync_stack(model: &MessageModel<'_>, rows: Vec<MessageRow>) {
    let current = model.get_rows();
    let Some(list) = current.as_any().downcast_ref::<VecModel<MessageRow>>() else {
        // The window installs its VecModel before sending its first message.
        return;
    };
    // Retained cards never move relative to one another. Removing old IDs first
    // lets the shared sync keep all survivors, even across a large change.
    for index in (0..list.row_count()).rev() {
        if let Some(old) = list.row_data(index)
            && !rows.iter().any(|row| row.id == old.id)
        {
            list.remove(index);
        }
    }
    if list.row_count() != 0 {
        sync_rows(&current, rows, |row| row.id, |replacement| model.set_rows(replacement));
    } else if !rows.is_empty() {
        list.extend(rows);
    }
}

#[cfg(not(feature = "ui-harness"))]
fn watch_focus<W: MessageWindow>(window: &W, id: i32) {
    use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};

    window.window().on_winit_window_event(move |_, event| {
        if matches!(event, WindowEvent::Focused(true)) {
            BOARDS.with_mut(|boards| boards.working = id);
            crate::gui::editor::window_came_back();
        }
        EventResult::Propagate
    });
}

/// Makes the main window the destination for subsequent messages.
pub fn work_in_main() {
    BOARDS.with_mut(|boards| boards.working = 0);
}

/// Returns the last focused window while it is open, otherwise the main window.
pub fn working_window(main_id: i32, working: i32, open: impl Fn(i32) -> bool) -> i32 {
    if working != 0 && open(working) { working } else { main_id }
}

/// Shows a message in the working window.
pub fn tell(ui: &MainWindow, msg: &str, kind: MessageKind) {
    install(ui);
    let main_id = ui.messages().get_window_id();
    let working = BOARDS.peek(|boards| boards.working);
    let target = working_window(main_id, working, |id| {
        entry_for(id).is_some_and(|entry| (entry.open)())
    });
    post_to(target, msg, kind);
}


#[cfg(test)]
mod tests;

/// The outcome of a window action.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MessageKind {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

impl MessageKind {
    /// Whether the message waits for the cutter to dismiss it.
    #[must_use]
    pub const fn stays(self) -> bool {
        matches!(self, Self::Warning | Self::Error)
    }

    /// The name used by Slint and the harness log.
    #[must_use]
    pub const fn as_slint(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Success => "success",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }

    /// Reads a name sent by Slint or the harness.
    #[cfg(any(test, feature = "ui-harness"))]
    #[must_use]
    pub fn from_slint(name: &str) -> Option<Self> {
        match name {
            "info" => Some(Self::Info),
            "success" => Some(Self::Success),
            "warning" => Some(Self::Warning),
            "error" => Some(Self::Error),
            _ => None,
        }
    }
}
