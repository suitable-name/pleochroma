//! The help window: the Slint half of the in-app help. The glossary dialog of the main window
//! is [`super::glossary_dialog`].
//!
//! The window is created on the first request, hidden (never destroyed) when it is closed
//! so Back and Forward survive, and closed together with the main window. It has its own
//! `HelpModel` (a Slint global exists once per window), which this module fills: the
//! chapter list, the open chapter's blocks, the search results.
//!
//! The main window's `HelpModel` only carries the requests that reach here
//! ([`setup_help_callbacks`]) and the glossary dialog's list. Both windows show the state of
//! the one build of the manual ([`super::warmup`]).

use super::{
    figure_jobs::FigureLoader,
    figures, glossary_dialog,
    history::Trail,
    manual::{self, NavRow, nav_rows},
    search::{self, Hit},
    topics::{self, Link},
    warmup::{self, BuildState},
};
use crate::{
    HelpBlock, HelpModel, HelpNavItem, HelpSearchHit, HelpWindow, MainWindow, ManualState,
    gui::{
        background::{Asked, Question},
        external_links,
        messages::{self, MessageKind, MessageWindow},
        model_sync::sync_rows,
        preferences, show_toast,
        tutorial_events::raise,
        window_front,
    },
};
use pleochroma_editor::{
    guide::viewing_events as events,
    help::markdown::{Block, BlockKind, plain_text},
};
use slint::{
    CloseRequestResponse, ComponentHandle, Image, Model, ModelRc, SharedString, StyledText,
    VecModel, Weak,
};
use std::{cell::RefCell, rc::Rc};

/// The most search results the window lists.
const MAX_HITS: usize = 50;

const TOPIC_MISSING: &str = "That page of the manual was not found. Showing the contents.";
const SECTION_MISSING: &str =
    "That part of the manual was not found. Showing the top of the chapter.";
const LINK_UNSUPPORTED: &str = "That link cannot be opened from the help window.";
const MANUAL_LOADING: &str = "Loading the manual...";
const MANUAL_UNAVAILABLE: &str = "The manual could not be loaded.";
const FILES_MISSING: &str = "The manual files are not installed next to the program. \
     This window shows the copy built into the program.";

/// A place in the manual: a chapter and a section of it (`0` is the chapter's top).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    chapter: usize,
    section: usize,
}

#[derive(Default)]
struct State {
    /// Where Back and Forward lead.
    trail: Trail<Place>,
    /// The chapter whose blocks the window holds, so moving inside a chapter does not
    /// rebuild the page.
    shown_chapter: Option<usize>,
}

/// Everything the help window's callbacks reach on the UI thread.
struct Host {
    window: HelpWindow,
    state: RefCell<State>,
    /// Decodes the open chapter's pictures off the UI thread.
    figures: FigureLoader,
    /// The topic asked for while the manual was still building; the newest ask wins.
    pending: RefCell<Option<String>>,
}

crate::gui::window_local::window_local! {
    /// The one help window of the session, once it was opened.
    static HELP: Option<Rc<Host>>, holds: Option::is_some;
}

/// Runs `f` with the help host; nothing happens when the window does not exist (never
/// opened, or closed with the main window). The host is cloned out first, so `f` may call
/// this again.
fn on_host(f: impl FnOnce(&Host)) {
    if let Some(host) = HELP.with(Clone::clone) {
        f(&host);
    }
}

/// The help window when it exists. UI harness and tests only.
#[cfg(any(test, feature = "ui-harness"))]
pub fn harness_window() -> Option<HelpWindow> {
    HELP.with(|cell| cell.as_ref().map(|host| host.window.clone_strong()))
}

pub(super) fn to_i32(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

// --- Converting parsed blocks for Slint ---------------------------------------------

/// Inline Markdown as Slint styled text. Text that Slint's Markdown subset refuses (raw
/// HTML tags, a leading `>`) is shown as plain words instead of being lost.
pub(super) fn styled_text(markdown: &str) -> StyledText {
    StyledText::from_markdown(markdown)
        .unwrap_or_else(|_| StyledText::from_plain_text(&plain_text(markdown)))
}

fn slint_block(block: &Block) -> HelpBlock {
    let rich = matches!(
        block.kind,
        BlockKind::Paragraph | BlockKind::ListItem | BlockKind::Quote
    );
    let plain: SharedString = match block.kind {
        BlockKind::Heading | BlockKind::Code | BlockKind::Figure => block.text.as_str().into(),
        BlockKind::Paragraph | BlockKind::ListItem | BlockKind::Quote => {
            plain_text(&block.text).into()
        }
        BlockKind::TableRow | BlockKind::Rule => SharedString::new(),
    };
    HelpBlock {
        kind: block.kind.code(),
        level: i32::from(block.level),
        indent: i32::from(block.indent),
        marker: block.marker.as_str().into(),
        text: if rich {
            styled_text(&block.text)
        } else {
            StyledText::default()
        },
        plain,
        cells: ModelRc::new(VecModel::from(
            block
                .cells
                .iter()
                .map(|cell| styled_text(cell))
                .collect::<Vec<_>>(),
        )),
        cell_words: ModelRc::new(VecModel::from(
            block
                .cells
                .iter()
                .map(|cell| SharedString::from(plain_text(cell)))
                .collect::<Vec<_>>(),
        )),
        weights: ModelRc::new(VecModel::from(block.weights.clone())),
        header: block.header,
        image: if block.kind == BlockKind::Figure {
            // Never decoded here: the worker fills the picture in ([`land_figure`]).
            figures::cached(&block.marker).unwrap_or_default()
        } else {
            Image::default()
        },
        section: to_i32(block.section),
    }
}

fn blocks_model(blocks: &[Block]) -> ModelRc<HelpBlock> {
    ModelRc::new(VecModel::from(
        blocks.iter().map(slint_block).collect::<Vec<_>>(),
    ))
}

fn nav_items(rows: &[NavRow]) -> Vec<HelpNavItem> {
    rows.iter()
        .map(|row| HelpNavItem {
            label: row.label.as_str().into(),
            topic: row.topic.as_str().into(),
            level: i32::from(row.level),
            open: row.open,
            current: row.current,
        })
        .collect()
}

/// Brings the chapter list up to date in place, so the pressed row keeps its element and the
/// keyboard.
fn show_nav(model: &HelpModel<'_>, rows: &[NavRow]) {
    sync_rows(
        &model.get_nav(),
        nav_items(rows),
        |row| (row.level, row.topic.clone(), row.label.clone()),
        |new| model.set_nav(new),
    );
}

fn hits_model(hits: &[Hit]) -> ModelRc<HelpSearchHit> {
    let chapters = manual::chapters();
    let rows: Vec<HelpSearchHit> = hits
        .iter()
        .filter_map(|hit| {
            let chapter = chapters.get(hit.chapter)?;
            let section = chapter.parsed.sections.get(hit.section)?;
            let on_title = hit.section == 0 || section.slug.is_empty();
            Some(HelpSearchHit {
                topic: if on_title {
                    chapter.stem.into()
                } else {
                    format!("{}#{}", chapter.stem, section.slug).into()
                },
                chapter: chapter.label.as_str().into(),
                section: if on_title {
                    SharedString::new()
                } else {
                    section.title.as_str().into()
                },
                snippet: hit.snippet.as_str().into(),
            })
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

// --- The state of the build ----------------------------------------------------------

/// The state of the build as the windows show it.
pub(super) const fn shown_state(state: BuildState) -> ManualState {
    match state {
        BuildState::Unread | BuildState::Building => ManualState::Loading,
        BuildState::Ready => ManualState::Ready,
        BuildState::Failed => ManualState::Failed,
    }
}

/// Gives one window's `HelpModel` the state of the build.
pub(super) fn push_state(model: &HelpModel<'_>, state: BuildState) {
    model.set_manual_state(shown_state(state));
}

/// The line under the toolbar while a topic waits for the manual. `Ready` reads as loading too:
/// the build ended a moment ago and its answer is on its way.
const fn waiting_line(state: BuildState) -> &'static str {
    if matches!(state, BuildState::Failed) {
        MANUAL_UNAVAILABLE
    } else {
        MANUAL_LOADING
    }
}

// --- The window ----------------------------------------------------------------------

fn set_status(host: &Host, text: &str) {
    host.window.global::<HelpModel>().set_status(text.into());
}

/// Shows `place`: loads its chapter if it is not the one on screen, marks it in the
/// chapter list and asks the page to scroll to its section. `record` adds it to the
/// Back trail (not when Back and Forward themselves moved).
fn show_place(host: &Host, place: Place, record: bool) {
    let chapters = manual::chapters();
    let Some(chapter) = chapters.get(place.chapter) else {
        return;
    };
    let (reload, can_back, can_forward) = {
        let mut state = host.state.borrow_mut();
        if record {
            state.trail.visit(place);
        }
        let reload = state.shown_chapter != Some(place.chapter);
        state.shown_chapter = Some(place.chapter);
        (
            reload,
            state.trail.can_go_back(),
            state.trail.can_go_forward(),
        )
    };
    let model = host.window.global::<HelpModel>();
    if reload {
        // The pictures of the chapter left behind are dropped before this one's are decoded.
        figures::keep_only(
            chapter
                .parsed
                .blocks
                .iter()
                .filter(|block| block.kind == BlockKind::Figure)
                .map(|block| block.marker.as_str()),
        );
        model.set_blocks(blocks_model(&chapter.parsed.blocks));
        model.set_chapter_title(chapter.label.as_str().into());
        // The page is up with captions; the pictures follow from the worker.
        let missing = figures::pending(
            chapter
                .parsed
                .blocks
                .iter()
                .filter(|block| block.kind == BlockKind::Figure)
                .map(|block| block.marker.as_str()),
        );
        host.figures.request(place.chapter, missing);
    }
    show_nav(&model, &nav_rows(chapters, place.chapter, place.section));
    model.set_scroll_section(to_i32(place.section));
    model.set_scroll_pending(true);
    model.set_can_back(can_back);
    model.set_can_forward(can_forward);
    model.set_searching(false);
    model.set_status(SharedString::new());
}

/// Puts a decoded picture into the page rows that show it, unless the window has moved on
/// to another chapter or a newer request since the picture was asked for.
fn land_figure(
    host: &Host,
    chapter: usize,
    generation: u64,
    name: &'static str,
    pixels: Option<figures::Pixels>,
) {
    if !host.figures.is_current(generation) || host.state.borrow().shown_chapter != Some(chapter) {
        return;
    }
    let Some(image) = figures::store(name, pixels) else {
        return;
    };
    let Some(shown) = manual::chapters().get(chapter) else {
        return;
    };
    let blocks = host.window.global::<HelpModel>().get_blocks();
    for (row, block) in shown.parsed.blocks.iter().enumerate() {
        if block.kind == BlockKind::Figure
            && figures::table_name(&block.marker) == name
            && let Some(mut data) = blocks.row_data(row)
        {
            data.image = image.clone();
            blocks.set_row_data(row, data);
        }
    }
}

/// The manual is not built yet: remembers `id` (the newest ask replaces an older one),
/// shows the loading line and asks for the build. [`manual_settled`] opens the topic.
fn wait_for_manual(host: &Host, id: &str) {
    *host.pending.borrow_mut() = Some(id.to_owned());
    let state = warmup::request();
    push_state(&host.window.global::<HelpModel>(), state);
    set_status(host, waiting_line(state));
}

/// The topic to show once the manual has arrived.
fn topic_after_build(pending: Option<String>, shown: bool) -> Option<String> {
    pending.or_else(|| (!shown).then(|| manual::CONTENTS_STEM.to_owned()))
}

/// The build ended. Open the topic asked for meanwhile, or the contents when no chapter is
/// on screen. Search for the current words. After a failure, forget the pending topic and
/// say the manual is unavailable.
fn manual_settled(host: &Host, state: BuildState) {
    let model = host.window.global::<HelpModel>();
    push_state(&model, state);
    match state {
        BuildState::Ready => {
            let pending = host.pending.borrow_mut().take();
            let shown = host.state.borrow().shown_chapter.is_some();
            if let Some(id) = topic_after_build(pending, shown) {
                go_to_topic(host, &id);
            } else if matches!(
                model.get_status().as_str(),
                MANUAL_UNAVAILABLE | MANUAL_LOADING
            ) {
                set_status(host, "");
            }
            run_search(host, model.get_search_text().as_str());
        }
        BuildState::Failed => {
            host.pending.borrow_mut().take();
            set_status(host, MANUAL_UNAVAILABLE);
        }
        BuildState::Unread | BuildState::Building => {}
    }
}

/// Opens the topic `id`. An id that names no chapter shows the contents, and one that
/// names no section the top of its chapter, each with a line saying so.
fn go_to_topic(host: &Host, id: &str) {
    if !warmup::is_ready() {
        wait_for_manual(host, id);
        return;
    }
    host.pending.borrow_mut().take();
    let (place, note) = topics::resolve(id).map_or(
        (
            Place {
                chapter: 0,
                section: 0,
            },
            TOPIC_MISSING,
        ),
        |target| {
            (
                Place {
                    chapter: target.chapter,
                    section: target.section,
                },
                if target.exact { "" } else { SECTION_MISSING },
            )
        },
    );
    show_place(host, place, true);
    set_status(host, note);
}

/// Back (`forward == false`) or Forward.
fn step(host: &Host, forward: bool) {
    let place = {
        let mut state = host.state.borrow_mut();
        if forward {
            state.trail.go_forward()
        } else {
            state.trail.go_back()
        }
    };
    if let Some(place) = place {
        show_place(host, place, false);
    }
}

/// A link in the page: another part of the manual, or a web address for the browser.
fn follow_link(host: &Host, link: &str) {
    let current = host
        .state
        .borrow()
        .shown_chapter
        .and_then(|index| manual::chapters().get(index))
        .map_or(manual::CONTENTS_STEM, |chapter| chapter.stem);
    match topics::classify_link(link, current) {
        Link::Topic(id) => go_to_topic(host, &id),
        Link::External(url) => {
            let problem = external_links::open_external_url(&url).err();
            set_status(host, problem.as_deref().unwrap_or_default());
        }
        Link::Unsupported => set_status(host, LINK_UNSUPPORTED),
    }
}

/// What a search for `query` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SearchStep {
    /// Too few characters: no search is shown.
    End,
    /// The index is not built yet: the words stay in the box until it is.
    Wait,
    /// The hits are listed.
    Run,
}

fn search_step(ready: bool, query: &str) -> SearchStep {
    if query.trim().chars().count() < search::MIN_QUERY_CHARS {
        SearchStep::End
    } else if ready {
        SearchStep::Run
    } else {
        SearchStep::Wait
    }
}

fn run_search(host: &Host, query: &str) {
    let model = host.window.global::<HelpModel>();
    match search_step(warmup::is_ready(), query) {
        SearchStep::End => {
            model.set_searching(false);
            model.set_hits(ModelRc::default());
        }
        SearchStep::Wait => {
            model.set_hits(ModelRc::default());
            model.set_searching(true);
        }
        SearchStep::Run => {
            model.set_hits(hits_model(&search::search(query, MAX_HITS)));
            model.set_searching(true);
        }
    }
}

/// "Open manual folder": the folder with the plain `.md` files, when the program is
/// installed next to them.
fn open_manual_files(host: &Host, asked: Asked) {
    external_links::open_folder(
        &host.window,
        asked,
        || {
            external_links::locate_manual_folder().ok_or_else(|| external_links::NotOpened {
                text: FILES_MISSING.to_owned(),
                kind: MessageKind::Info,
            })
        },
        |_, answer| {
            if let Err(problem) = &answer {
                problem.log();
            }
            let text = answer.err().map_or_default(|problem| problem.text);
            on_host(|host| set_status(host, &text));
        },
    );
}

fn close_window(host: &Host) {
    crate::gui::keyboard_home::hidden(&host.window);
    let _ = host.window.hide();
}

fn register_callbacks(window: &HelpWindow) {
    let model = window.global::<HelpModel>();
    model.on_open_topic(|id| on_host(|host| go_to_topic(host, id.as_str())));
    model.on_link_clicked(|link| on_host(|host| follow_link(host, link.as_str())));
    model.on_back(|| on_host(|host| step(host, false)));
    model.on_forward(|| on_host(|host| step(host, true)));
    model.on_search(|query| on_host(|host| run_search(host, query.as_str())));
    let folder_question = Question::default();
    model.on_open_manual_files(move || {
        let asked = folder_question.ask();
        on_host(|host| open_manual_files(host, asked));
    });
    model.on_close_window(|| on_host(close_window));
    // Closing hides the window; the host and its Back trail stay.
    let weak = window.as_weak();
    window.window().on_close_requested(move || {
        if let Some(window) = weak.upgrade() {
            crate::gui::keyboard_home::hidden(&window);
        }
        CloseRequestResponse::HideWindow
    });
}

fn create_host() -> Result<Rc<Host>, String> {
    let window =
        HelpWindow::new().map_err(|error| format!("Could not open the help window: {error}"))?;
    preferences::bind_window_theme(&window);
    crate::gui::keyboard_home::watch(&window);
    crate::gui::messages::install(&window);
    register_callbacks(&window);
    let host = Rc::new(Host {
        window,
        state: RefCell::new(State::default()),
        figures: FigureLoader::spawn(|chapter, generation, name, pixels| {
            let _ = slint::invoke_from_event_loop(move || {
                on_host(|host| land_figure(host, chapter, generation, name, pixels));
            });
        }),
        pending: RefCell::new(None),
    });
    HELP.set(Some(Rc::clone(&host)));
    Ok(host)
}

/// Opens the help window at the topic `topic` (see `help::topics`): creates it on the
/// first call, otherwise brings the existing one forward.
///
/// # Errors
///
/// A ready-to-toast message when the window cannot be created or shown.
pub fn open_topic(main: &MainWindow, topic: &str) -> Result<(), String> {
    let host = if let Some(host) = HELP.with(Clone::clone) {
        host
    } else {
        create_host()?
    };
    window_front::show_in_front(&host.window)
        .map_err(|error| format!("Could not show the help window: {error}"))?;
    // Show the window before loading the topic: Slint does not mount the page's blocks when
    // their model changes while the window is still hidden, which left the page pane empty on
    // a first open with the manual already built and on a topic set while reopening.
    push_state(&host.window.global::<HelpModel>(), warmup::state());
    go_to_topic(&host, topic);
    // A tutorial step may wait for the manual to open.
    raise(main, events::HELP_OPENED);
    Ok(())
}

/// Closes the help window for good, so that it never outlives the main window.
///
/// Every way that hides the main window calls it: the close of the main window and the release of
/// its state (both through `window_release::close_secondary_windows`) and, while the library is
/// not open, the close handler of the waiting screen.
pub fn close_help_window() {
    let Some(host) = HELP.take() else {
        return;
    };
    close_window(&host);
}

/// Makes the "?" buttons of a secondary window work: its own `HelpModel` hands the topic to the
/// main window, which owns the help window. Every place that creates a window calls it once.
pub(in crate::gui) fn wire_help_buttons<W>(window: &W, main: &Weak<MainWindow>)
where
    W: MessageWindow,
    for<'a> HelpModel<'a>: slint::Global<'a, W>,
{
    wire_help_buttons_with(window, main, open_topic);
}

/// [`wire_help_buttons`] with the opening of a topic handed in. A refusal is told in the window
/// whose button was pressed.
fn wire_help_buttons_with<W>(
    window: &W,
    main: &Weak<MainWindow>,
    open: impl Fn(&MainWindow, &str) -> Result<(), String> + 'static,
) where
    W: MessageWindow,
    for<'a> HelpModel<'a>: slint::Global<'a, W>,
{
    let own = window.as_weak();
    let main = main.clone();
    window.global::<HelpModel>().on_open_topic(move |topic| {
        let (Some(window), Some(main)) = (own.upgrade(), main.upgrade()) else {
            return;
        };
        if let Err(message) = open(&main, topic.as_str()) {
            messages::tell_in(&window, &message, MessageKind::Error);
        }
    });
}

/// Wires the main window's `HelpModel`: opening a topic in the help window (from the Help
/// menu, a "?" button or the planner), and the glossary dialog.
pub fn setup_help_callbacks(ui: &MainWindow) {
    let model = ui.global::<HelpModel>();

    let weak = ui.as_weak();
    model.on_open_topic(move |topic| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        if let Err(message) = open_topic(&ui, topic.as_str()) {
            show_toast(&ui, &message, MessageKind::Error);
        }
    });

    // Nothing is built here: the first open of the window or the dialog asks for it.
    warmup::subscribe(|state| on_host(|host| manual_settled(host, state)));
    glossary_dialog::setup(ui);

    super::context::setup_context_help(ui);
}

#[cfg(test)]
mod tests;
