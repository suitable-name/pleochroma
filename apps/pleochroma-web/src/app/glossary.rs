//! The glossary dialog (Help > Glossary): the terms of Appendix A of the manual, fetched
//! from next to the page when the dialog first opens.
//!
//! Trunk copies the manual's glossary file beside `index.html` (`index.html`'s copy-file
//! link), and this module fetches it by that relative name, so a site under a sub-path works.
//! The file is parsed and searched by `pleochroma_editor::help`: `parse_chapter` and
//! `parse_glossary` read its entries, `strip_chapter_references` drops the manual's chapter
//! citations (the browser has no manual), and `filter` ranks the matches. The terms fill
//! `ui/models/glossary_model.slint`'s `GlossaryModel`; the dialog itself is
//! `ui/components/glossary_dialog.slint`.
//!
//! The glossary is loaded once. A failed fetch, or an answer that holds no term (an error
//! page served with status 200, an empty file), leaves the dialog on its failure line and
//! is tried again on the next open.
//!
//! A lesson's `glossary_searched` step counts a search the terms answered. Words typed while
//! they load (or after a load failed) count once, when the terms arrive and the box still
//! holds words.

use crate::{AppWindow, GlossaryModel, GlossaryRow, app::Ctx};
use pleochroma_editor::{
    guide::viewing_events::GLOSSARY_SEARCHED,
    help::{
        glossary::{self, GlossaryEntry, parse_glossary},
        markdown::{parse_chapter, plain_text},
    },
};
use slint::{ComponentHandle, ModelRc, StyledText, VecModel};
use std::{cell::RefCell, future::Future, pin::Pin};

use crate::platform::{net, spawn_local};

/// The manual's glossary beside the page: relative to the page, so a site under a sub-path
/// works.
const GLOSSARY_FILE: &str = "appendix-a-glossary.md";

/// `GlossaryModel.status`: the glossary is loading.
const STATUS_LOADING: i32 = 0;
/// `GlossaryModel.status`: the terms are loaded.
const STATUS_READY: i32 = 1;
/// `GlossaryModel.status`: the glossary could not be loaded.
const STATUS_FAILED: i32 = 2;

/// Where the glossary's terms stand between opens.
enum GlossaryState {
    /// No open has asked for the glossary yet.
    Unloaded,
    /// A fetch is in flight.
    Loading,
    /// The terms, without chapter references.
    Ready(Vec<GlossaryEntry>),
    /// The fetch failed; the next open tries again.
    Failed,
}

/// What an open of the dialog asks for.
enum OpenAction {
    /// Fetch the glossary and show the loading state.
    Load,
    /// A fetch is already in flight: show the loading state.
    ShowLoading,
    /// The terms are loaded: list them for the current query.
    Refill,
}

/// What the page holds of the glossary between calls.
struct Glossary {
    /// The terms, or where their load stands.
    terms: GlossaryState,
    /// Words were searched that no terms have answered yet.
    unanswered: bool,
}

thread_local! {
    /// The glossary's state. The page is single-threaded and every callback runs on the UI
    /// thread, so a `thread_local` is the one store.
    static STATE: RefCell<Glossary> = const {
        RefCell::new(Glossary {
            terms: GlossaryState::Unloaded,
            unanswered: false,
        })
    };
}

/// Inline Markdown as Slint styled text, falling back to plain words when Slint's Markdown
/// subset refuses it (raw HTML tags, a leading `>`), as the desktop's help viewer does.
fn styled_text(markdown: &str) -> StyledText {
    StyledText::from_markdown(markdown)
        .unwrap_or_else(|_| StyledText::from_plain_text(&plain_text(markdown)))
}

/// The dialog's row for `entry`.
fn row_of(entry: &GlossaryEntry) -> GlossaryRow {
    GlossaryRow {
        term: entry.term.as_str().into(),
        text: styled_text(&entry.text),
        words: entry.plain.as_str().into(),
    }
}

/// The dialog's rows for `entries`, in order.
fn rows_of(entries: &[&GlossaryEntry]) -> ModelRc<GlossaryRow> {
    let rows: Vec<GlossaryRow> = entries.iter().map(|entry| row_of(entry)).collect();
    ModelRc::new(VecModel::from(rows))
}

/// The term count as a Slint `int`.
fn to_i32(count: usize) -> i32 {
    i32::try_from(count).unwrap_or(i32::MAX)
}

/// Shows the loading state: no rows, no total.
fn show_loading(ui: &AppWindow) {
    let model = ui.global::<GlossaryModel>();
    model.set_rows(ModelRc::default());
    model.set_total(0);
    model.set_status(STATUS_LOADING);
}

/// Shows the failure state: no rows, no total.
fn show_failed(ui: &AppWindow) {
    let model = ui.global::<GlossaryModel>();
    model.set_rows(ModelRc::default());
    model.set_total(0);
    model.set_status(STATUS_FAILED);
}

/// Fills the dialog from the loaded terms that match `query`. Does nothing unless the
/// terms are ready; returns whether they were.
fn refill_for(ui: &AppWindow, query: &str) -> bool {
    let shown = STATE.with(|cell| {
        let state = cell.borrow();
        let GlossaryState::Ready(entries) = &state.terms else {
            return None;
        };
        Some((
            rows_of(&glossary::filter(entries, query)),
            to_i32(entries.len()),
        ))
    });
    let Some((rows, total)) = shown else {
        return false;
    };
    let model = ui.global::<GlossaryModel>();
    model.set_rows(rows);
    model.set_total(total);
    model.set_status(STATUS_READY);
    true
}

/// Fills the dialog from the loaded terms for the query in its search box, and reports a
/// search that waited for them while the dialog still shows it.
fn refill(ctx: &Ctx, ui: &AppWindow) {
    let model = ui.global::<GlossaryModel>();
    let query = model.get_query().to_string();
    if !refill_for(ui, &query) || !model.get_open() {
        return;
    }
    let waited = STATE.with(|cell| std::mem::take(&mut cell.borrow_mut().unanswered));
    if waited && !query.trim().is_empty() {
        crate::editor::guide::raise(ctx, GLOSSARY_SEARCHED);
    }
}

/// The future that reads the glossary file.
type GlossaryFuture = Pin<Box<dyn Future<Output = Result<Vec<GlossaryEntry>, String>>>>;

/// The console sentence for the failure `error` of the glossary's request
/// (`platform::net::fetch_text`).
fn fetch_failure(error: &str) -> String {
    if error == "no browser window" {
        error.to_owned()
    } else if error.starts_with("HTTP ") {
        format!("the glossary request returned {error}.")
    } else {
        format!("the glossary {error}")
    }
}

/// Reads the glossary file next to the page: parsed into its entries with the manual's
/// chapter references stripped.
fn fetch_glossary() -> GlossaryFuture {
    Box::pin(async move {
        let source = net::fetch_text(GLOSSARY_FILE)
            .await
            .map_err(|error| fetch_failure(&error))?;
        let mut entries = parse_glossary(&parse_chapter(&source));
        for entry in &mut entries {
            entry.strip_chapter_references();
        }
        if entries.is_empty() {
            return Err("the glossary file holds no terms".to_owned());
        }
        Ok(entries)
    })
}

/// Fetches the glossary and fills the dialog when the fetch settles.
fn start_load(ctx: &Ctx) {
    let ctx = ctx.clone();
    spawn_local(async move {
        match fetch_glossary().await {
            Ok(entries) => {
                STATE.with(|cell| cell.borrow_mut().terms = GlossaryState::Ready(entries));
                if let Some(ui) = ctx.ui.upgrade() {
                    refill(&ctx, &ui);
                }
            }
            Err(error) => {
                STATE.with(|cell| cell.borrow_mut().terms = GlossaryState::Failed);
                crate::app::diagnostics::console_warn(&error);
                if let Some(ui) = ctx.ui.upgrade() {
                    show_failed(&ui);
                }
            }
        }
    });
}

/// The dialog opened (Help > Glossary): load the glossary once, or list the terms again
/// for the query in the search box. A failed load is tried again.
fn on_opened(ctx: &Ctx) {
    let action = STATE.with(|cell| {
        let mut state = cell.borrow_mut();
        let next = match &state.terms {
            GlossaryState::Unloaded | GlossaryState::Failed => OpenAction::Load,
            GlossaryState::Loading => OpenAction::ShowLoading,
            GlossaryState::Ready(_) => OpenAction::Refill,
        };
        if matches!(next, OpenAction::Load) {
            state.terms = GlossaryState::Loading;
        }
        next
    });
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    match action {
        OpenAction::Load => {
            show_loading(&ui);
            start_load(ctx);
        }
        OpenAction::ShowLoading => show_loading(&ui),
        OpenAction::Refill => refill(ctx, &ui),
    }
}

/// The search box changed to `query`: narrow the loaded terms, and report `glossary_searched`
/// to a lesson step when the trimmed query has words and the terms answered it. Words typed
/// before the terms are there wait for them; a later query, or a cleared box, replaces them.
fn on_search(ctx: &Ctx, query: &str) {
    let answered = ctx.ui.upgrade().is_some_and(|ui| refill_for(&ui, query));
    let words = !query.trim().is_empty();
    STATE.with(|cell| cell.borrow_mut().unanswered = words && !answered);
    if words && answered {
        crate::editor::guide::raise(ctx, GLOSSARY_SEARCHED);
    }
}

/// Registers the glossary dialog's callbacks (`GlossaryModel.opened` and `search`).
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<GlossaryModel>();

    let c = ctx.clone();
    model.on_opened(move || on_opened(&c));

    let c = ctx.clone();
    model.on_search(move |query| on_search(&c, query.as_str()));
}
