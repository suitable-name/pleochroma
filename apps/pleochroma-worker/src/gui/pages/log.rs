//! The Log page: the coordinator's log lines with a level filter, a search field, a live tail
//! and Copy visible lines / Open log folder.
//!
//! The page reads the process-wide ring of [`crate::settings::log`] (the lines this process
//! logged) and a [`subscribe`](crate::settings::log::subscribe_with_backlog) receiver for new
//! ones; a timer moves new lines into the page four times a second. The list follows the
//! newest line until the user scrolls up (that is in `log.slint`). Every line was scrubbed of
//! tokens, pairing links and private keys when it was logged.
//!
//! The search looks at what the page shows: the time, the level and the message of a line.
//! The rows are one ring model of `LogRow`, so a full list drops its oldest row in constant time.

use crate::{
    control::backend::CoordinatorStatus,
    gui::{
        app::{ActiveBackend, AppWindow, LogRow, LogState, ShellState},
        pages,
        util::{
            clipboard_thread,
            ring::RingModel,
            text::{group_count, size_text},
            timer,
            work::off_ui_thread,
        },
    },
    settings::log,
};
use pleochroma_net::admin::status::{LogCursor, LogLevel, LogLine};
use slint::{ComponentHandle, ModelRc, SharedString};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
    sync::{Arc, mpsc::Receiver},
};

/// How many ticks (of the status feed) pass between two reads of a remote coordinator's log (one second).
const REMOTE_TICKS: u32 = 4;

/// How many ticks a result ("Copied 24 lines") stays up.
const NOTICE_TICKS: u32 = 12;

/// How many ticks pass between two looks at the files' size.
const KEPT_TICKS: u32 = 40;

thread_local! {
    /// Ticks until the notice goes away (set when a copy answers).
    static NOTICE_LEFT: Cell<u32> = const { Cell::new(0) };
}

/// One line the page knows, with the text its search looks at made once.
struct Entry {
    /// Which line this is, to tell the same line in `all` and in `shown`.
    id: u64,
    line: LogLine,
    /// Time, level and message in lower case: what the page shows of the line.
    haystack: String,
}

/// What a read of a remote coordinator's log changed.
#[derive(Debug, PartialEq, Eq)]
enum Merge {
    /// The same lines as before.
    Unchanged,
    /// This many new lines were added after the ones the page had.
    Appended(usize),
    /// The lines did not continue the ones the page had: all were replaced.
    Replaced,
}

/// What the page holds besides what the window shows.
struct View {
    /// New lines from the ring.
    rx: Receiver<LogLine>,
    /// Every line the page knows, oldest first (at most the ring's capacity).
    all: VecDeque<Rc<Entry>>,
    /// The lines that pass the filter and the search, in the same order as the models.
    shown: VecDeque<Rc<Entry>>,
    /// The number the next entry gets.
    next_id: u64,
    /// The rows of the window: one model, so a row's time, level and text never disagree.
    rows: Rc<RingModel<LogRow>>,
    /// 0 Problems, 1 Info, 2 Details.
    filter: i32,
    /// The search text, trimmed and lower case.
    search: String,
    /// Ticks until the files' size is read again.
    kept_left: u32,
    /// True while the lines come from a remote coordinator instead of this process's log.
    remote: bool,
    /// Ticks until a remote coordinator's log is read again.
    remote_left: u32,
    /// The feed delivery the page saw last, to notice deliveries that passed while it was hidden.
    last_delivery: Option<u64>,
    /// What reads the files' size for the status line, on a helper thread.
    kept: KeptReader,
}

/// Reads the right-hand text of the status line (`true`: a remote coordinator is shown). It
/// lists the log folder, so it only ever runs on a helper thread.
pub type KeptReader = Arc<dyn Fn(bool) -> String + Send + Sync>;

#[cfg(test)]
thread_local! {
    /// How many search texts this thread made (a test counts them).
    static HAYSTACKS_MADE: Cell<usize> = const { Cell::new(0) };
}

/// The text of a line that the search looks at: what the page shows, in lower case.
fn haystack(line: &LogLine) -> String {
    #[cfg(test)]
    HAYSTACKS_MADE.with(|made| made.set(made.get() + 1));
    format!(
        "{} {} {}",
        log::clock(line.time),
        line.level.label(),
        line.message
    )
    .to_lowercase()
}

/// The window's row of `entry`: its time, level number and message.
fn row_of(entry: &Entry) -> LogRow {
    LogRow {
        time: SharedString::from(log::clock(entry.line.time)),
        level: level_number(entry.line.level),
        message: SharedString::from(entry.line.message.as_str()),
    }
}

impl View {
    fn new(rx: Receiver<LogLine>, backlog: Vec<LogLine>) -> Self {
        let mut view = Self {
            remote: false,
            remote_left: 0,
            rx,
            all: VecDeque::new(),
            shown: VecDeque::new(),
            next_id: 0,
            rows: Rc::new(RingModel::default()),
            filter: 1,
            search: String::new(),
            kept_left: 0,
            last_delivery: None,
            kept: Arc::new(kept_text),
        };
        view.all = backlog.into_iter().map(|line| view.entry(line)).collect();
        view
    }

    /// The entry of `line`, with the next number.
    fn entry(&mut self, line: LogLine) -> Rc<Entry> {
        self.next_id += 1;
        Rc::new(Entry {
            id: self.next_id,
            haystack: haystack(&line),
            line,
        })
    }

    /// True if `entry` passes the level filter and the search.
    fn passes(&self, entry: &Entry) -> bool {
        entry.line.level.passes(min_level(self.filter))
            && (self.search.is_empty() || entry.haystack.contains(&self.search))
    }

    /// Fills the models from `all` again (after a change of filter or search).
    fn rebuild(&mut self) {
        let shown: VecDeque<Rc<Entry>> = self
            .all
            .iter()
            .filter(|entry| self.passes(entry))
            .cloned()
            .collect();
        self.rows.set_vec(shown.iter().map(|e| row_of(e)).collect());
        self.shown = shown;
    }

    /// Removes the first row of the model.
    fn pop_shown(&mut self) {
        self.shown.pop_front();
        self.rows.pop_front();
    }

    /// Adds one new line to `all` and, when it passes, to the models. A line that falls out
    /// of `all` falls out of the list too, whatever the filter is.
    fn add(&mut self, line: LogLine) {
        if self.all.len() >= log::RING_CAPACITY
            && let Some(old) = self.all.pop_front()
            && self.shown.front().is_some_and(|first| first.id == old.id)
        {
            self.pop_shown();
        }
        let entry = self.entry(line);
        if self.passes(&entry) {
            self.rows.push(row_of(&entry));
            self.shown.push_back(Rc::clone(&entry));
        }
        self.all.push_back(entry);
    }

    /// Takes in a remote coordinator's lines (oldest first). Lines that continue the ones the
    /// page has are added at the end, so a reader who scrolled up keeps the place; anything
    /// else replaces them.
    fn take_remote(&mut self, lines: Vec<LogLine>) -> Merge {
        if self.all.iter().map(|e| &e.line).eq(lines.iter()) {
            return Merge::Unchanged;
        }
        let last = self
            .all
            .back()
            .map(|e| (e.line.run, e.line.seq))
            .filter(|(_, seq)| *seq > 0);
        if let Some(key) = last
            && let Some(at) = lines.iter().position(|l| (l.run, l.seq) == key)
        {
            let fresh = lines.len() - at - 1;
            for line in lines.into_iter().skip(at + 1) {
                self.add(line);
            }
            return Merge::Appended(fresh);
        }
        self.all = lines.into_iter().map(|line| self.entry(line)).collect();
        self.rebuild();
        Merge::Replaced
    }

    /// The place of the newest line held, for asking a remote coordinator only for newer ones.
    fn remote_cursor(&self) -> Option<LogCursor> {
        self.all
            .back()
            .map(|e| e.line.cursor())
            .filter(|c| c.seq > 0)
    }

    /// Takes in what `logs_after(remote_cursor())` returned: lines of the same run are added
    /// after the ones held; anything else (no lines, a restart) goes through `take_remote`.
    fn take_remote_after(&mut self, lines: Vec<LogLine>) -> Merge {
        let held = self.remote_cursor();
        let continues = held.is_some_and(|c| lines.first().is_some_and(|l| l.run == c.run));
        if lines.is_empty() && held.is_some() {
            return Merge::Unchanged;
        }
        if !continues {
            return self.take_remote(lines);
        }
        let fresh = lines.len();
        for line in lines {
            self.add(line);
        }
        Merge::Appended(fresh)
    }

    /// The count line under the list.
    fn count_text(&self) -> String {
        format!(
            "showing {} of {} lines · {}",
            group_count(self.shown.len()),
            group_count(self.all.len()),
            match self.filter {
                0 => "Problems only",
                1 => "Info and above",
                _ => "all details",
            }
        )
    }

    /// Puts the count line and the number of lines held on the page (the empty-list text
    /// picks "nothing logged" or "filter" from the latter).
    fn show_counts(&self, state: &LogState<'_>) {
        state.set_count_text(self.count_text().into());
        state.set_total_lines(i32::try_from(self.all.len()).unwrap_or(i32::MAX));
    }

    /// The visible lines as the text Copy puts on the clipboard, and how many there are.
    fn visible_text(&self) -> Option<(usize, String)> {
        let count = self.shown.len();
        (count > 0).then(|| {
            let text = self
                .shown
                .iter()
                .map(|e| log::plain_text(&e.line))
                .collect::<Vec<_>>()
                .join("\n");
            (count, text)
        })
    }

    /// Makes the page show the log of the coordinator that is selected: this process's own log
    /// (a live subscription) or, for a remote coordinator, the lines it pushed to this
    /// computer (read again once a second).
    fn follow(&mut self, remote: bool, backend: &ActiveBackend) {
        if remote {
            if !self.remote {
                // No local lines arrive any more: the sender is gone, so the receiver stays empty.
                self.rx = std::sync::mpsc::channel().1;
                self.remote = true;
                self.remote_left = 0;
                self.kept_left = 0;
            }
            if self.remote_left == 0 {
                self.remote_left = REMOTE_TICKS;
                let lines = backend.get().logs_after(
                    tracing::Level::TRACE,
                    self.remote_cursor(),
                    log::RING_CAPACITY,
                );
                self.take_remote_after(lines);
            }
            self.remote_left -= 1;
        } else if self.remote {
            let (backlog, rx) =
                log::subscribe_with_backlog(tracing::Level::TRACE, log::RING_CAPACITY, None);
            self.rx = rx;
            self.all = backlog.into_iter().map(|line| self.entry(line)).collect();
            self.remote = false;
            self.kept_left = 0;
            self.rebuild();
        }
    }

    /// What a feed delivery does before the page ticks: follows the selected coordinator and,
    /// when deliveries went by while the page was hidden (`delivery` is not the one after the
    /// last it saw), catches up through the cursor of its newest line, so nothing is lost.
    fn feed_tick(&mut self, delivery: u64, remote: bool, backend: &ActiveBackend) {
        let missed = missed_deliveries(self.last_delivery, delivery);
        self.last_delivery = Some(delivery);
        if missed {
            self.catch_up(remote);
        }
        self.follow(remote, backend);
    }

    /// Reads the lines after the cursor again: a remote coordinator at once, this process's
    /// log through a new subscription that starts after the newest line held.
    fn catch_up(&mut self, remote: bool) {
        if remote {
            self.remote_left = 0;
            return;
        }
        let after = self.all.back().map(|entry| entry.line.cursor());
        let (backlog, rx) =
            log::subscribe_with_backlog(tracing::Level::TRACE, log::RING_CAPACITY, after);
        self.rx = rx;
        for line in backlog {
            self.add(line);
        }
    }

    /// One feed tick: takes in new lines and refreshes the texts.
    fn tick(&mut self, window: &AppWindow, remote: bool) {
        let state = window.global::<LogState>();
        let fresh: Vec<LogLine> = self.rx.try_iter().collect();
        for line in fresh {
            self.add(line);
        }
        self.show_counts(&state);
        let left = NOTICE_LEFT.with(Cell::get);
        if left > 0 {
            NOTICE_LEFT.with(|cell| cell.set(left - 1));
            if left == 1 {
                state.set_notice(SharedString::new());
            }
        }
        if self.kept_left == 0 {
            self.kept_left = KEPT_TICKS;
            // The folder listing (and a network share) is read off the UI thread.
            let read = Arc::clone(&self.kept);
            let _ = off_ui_thread(
                &window.as_weak(),
                "log-kept-text",
                move || read(remote),
                |window, text| window.global::<LogState>().set_kept_text(text.into()),
            );
        }
        self.kept_left -= 1;
    }
}

/// Whether feed deliveries went by that the page did not see: `last` is the delivery it saw
/// last (`None` before the first), `now` the one it is handed.
const fn missed_deliveries(last: Option<u64>, now: u64) -> bool {
    matches!(last, Some(last) if now > last + 1)
}

/// The lowest severity a filter shows.
const fn min_level(filter: i32) -> LogLevel {
    match filter {
        0 => LogLevel::Warn,
        1 => LogLevel::Info,
        _ => LogLevel::Trace,
    }
}

/// The level as the page's number: 0 error, 1 warning, 2 info, 3 debug, 4 trace.
const fn level_number(level: LogLevel) -> i32 {
    match level {
        LogLevel::Error => 0,
        LogLevel::Warn => 1,
        LogLevel::Info => 2,
        LogLevel::Debug => 3,
        LogLevel::Trace => 4,
    }
}

/// The text the notice shows after a copy of `count` lines.
fn copy_notice(count: usize, copied: bool) -> String {
    if copied {
        format!("Copied {count} line{}", if count == 1 { "" } else { "s" })
    } else {
        "The clipboard is not available.".to_owned()
    }
}

/// Copies `text` (of `count` lines) on the clipboard thread, because the clipboard may wait for
/// another program, and says on the page how it went.
fn copy_on_helper(weak: &slint::Weak<AppWindow>, count: usize, text: String) {
    let started = clipboard_thread::copy_text(weak, text, move |window, copied| {
        show_notice(window, count, copied.is_ok());
    });
    if started.is_err()
        && let Some(window) = weak.upgrade()
    {
        show_notice(&window, count, false);
    }
}

/// Shows how a copy went and starts the countdown that removes the notice again.
fn show_notice(window: &AppWindow, count: usize, copied: bool) {
    window
        .global::<LogState>()
        .set_notice(copy_notice(count, copied).into());
    NOTICE_LEFT.with(|cell| cell.set(NOTICE_TICKS));
}

/// The folder the log files are written to: the one the file writer was installed with at
/// start-up. It is not worked out from the settings again, because a data folder chosen during
/// the run moves the files only at the next start.
fn log_folder() -> Option<std::path::PathBuf> {
    log::written_dir()
}

/// The folder the settings page shows for the log files: where the writer writes, or the
/// words the Log page uses when no file is written.
pub(super) fn log_folder_text() -> String {
    log_folder().map_or_else(
        || "Not saved to a file".to_owned(),
        |dir| dir.display().to_string(),
    )
}

/// The right-hand text of the status line.
fn kept_text(remote: bool) -> String {
    kept_text_for(remote, log_folder().as_deref())
}

/// [`kept_text`] for the log folder `folder` (`None`: no file is written).
fn kept_text_for(remote: bool, folder: Option<&std::path::Path>) -> String {
    if remote {
        // The remote coordinator's files are on its own computer.
        return "Times in UTC · Lines from the remote coordinator".to_owned();
    }
    folder.and_then(log::disk_usage).map_or_else(
        || "Times in UTC · Not saved to a file".to_owned(),
        |bytes| {
            format!(
                "Times in UTC · Kept for {} days · {}",
                log::KEEP_DAYS,
                size_text(bytes)
            )
        },
    )
}

/// Connects the Log page to the coordinator's log.
///
/// Page contract: called once by `gui::app::run_with_instance`. For this computer's coordinator the page shows
/// this process's own log; while a remote coordinator is selected it shows the lines that
/// coordinator sent (`backend.get().logs(..)`).
pub fn wire(window: &AppWindow, backend: &ActiveBackend) {
    wire_with(window, backend, Arc::new(kept_text));
}

/// [`wire`] with the reader of the files' size given, so a window check can hold the read and
/// see that the page keeps ticking while it is held.
pub fn wire_with(window: &AppWindow, backend: &ActiveBackend, kept: KeptReader) {
    let (backlog, rx) =
        log::subscribe_with_backlog(tracing::Level::TRACE, log::RING_CAPACITY, None);
    let view = Rc::new(RefCell::new(View::new(rx, backlog)));
    let state = window.global::<LogState>();
    {
        let mut view = view.borrow_mut();
        view.kept = kept;
        view.rebuild();
        state.set_rows(ModelRc::from(Rc::clone(&view.rows)));
        state.set_level_filter(view.filter);
        view.show_counts(&state);
        // The first tick reads the folder size, off the UI thread.
        view.kept_left = 0;
    }
    state.set_loaded(true);

    state.on_filter_changed({
        let view = Rc::clone(&view);
        let weak = window.as_weak();
        move |filter| {
            let mut view = view.borrow_mut();
            view.filter = filter;
            view.rebuild();
            if let Some(window) = weak.upgrade() {
                view.show_counts(&window.global::<LogState>());
            }
        }
    });
    state.on_search_changed({
        let view = Rc::clone(&view);
        let weak = window.as_weak();
        move |text| {
            let mut view = view.borrow_mut();
            view.search = text.trim().to_lowercase();
            view.rebuild();
            if let Some(window) = weak.upgrade() {
                view.show_counts(&window.global::<LogState>());
            }
        }
    });
    state.on_copy_visible({
        let view = Rc::clone(&view);
        let weak = window.as_weak();
        move || {
            if let Some((count, text)) = view.borrow().visible_text() {
                copy_on_helper(&weak, count, text);
            }
        }
    });
    state.on_open_folder({
        let weak = window.as_weak();
        move || {
            // The log files are on the coordinator's own computer: a remote one is not opened here.
            let remote = weak
                .upgrade()
                .is_none_or(|window| window.global::<ShellState>().get_remote());
            if remote {
                return;
            }
            if let Some(dir) = log_folder() {
                crate::gui::util::open_folder(&dir);
            }
        }
    });

    // The page ticks with the one status feed: only while it is shown and the window is
    // visible. A gap in the feed's deliveries means the page was hidden meanwhile, and it
    // catches up through its cursor before it ticks.
    let weak = window.as_weak();
    let backend = backend.clone();
    timer::register_page(
        pages::LOG,
        Rc::new(move |_status: &CoordinatorStatus| {
            if let Some(window) = weak.upgrade() {
                let mut view = view.borrow_mut();
                let remote = window.global::<ShellState>().get_remote();
                view.feed_tick(timer::deliveries(), remote, &backend);
                view.tick(&window, remote);
            }
        }),
    );
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod remote_tests;
