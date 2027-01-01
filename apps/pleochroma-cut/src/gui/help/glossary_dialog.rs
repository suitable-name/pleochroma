//! The glossary dialog of the main window: the rows built once with the manual, and which of
//! them its search box lists.

use super::{
    build_once::BuildOnce,
    glossary,
    viewer::{push_state, styled_text, to_i32},
    warmup::{self, BuildState},
};
use crate::{
    GlossaryRow, HelpModel, MainWindow,
    gui::{
        messages::{self, MessageKind},
        model_sync::sync_rows,
        tutorial_events::raise,
    },
};
use pleochroma_editor::{
    guide::viewing_events as events,
    help::glossary::{self as terms, GlossaryEntry},
};
use slint::ComponentHandle;
use std::{cell::RefCell, rc::Rc};

const GLOSSARY_UNAVAILABLE: &str = "The glossary could not be loaded.";

static ROWS: BuildOnce<Vec<GlossaryRow>> = BuildOnce::new();

/// One row per entry of the glossary, in its order; built at the first ask.
pub(super) fn rows() -> &'static [GlossaryRow] {
    ROWS.get_or_build(|| glossary::entries().iter().map(glossary_row).collect())
}

/// The rows when they are built already; never builds them.
pub(super) fn rows_if_built() -> Option<&'static [GlossaryRow]> {
    ROWS.get().map(Vec::as_slice)
}

fn glossary_row(entry: &GlossaryEntry) -> GlossaryRow {
    GlossaryRow {
        term: entry.term.as_str().into(),
        text: styled_text(&entry.text),
        words: entry.plain.as_str().into(),
    }
}

/// What the dialog lists for a query: how many terms the glossary has, and the positions of
/// those that match, best first.
#[derive(Default)]
struct GlossaryPlan {
    total: usize,
    rows: Vec<usize>,
}

fn glossary_plan(entries: Option<&[GlossaryEntry]>, query: &str) -> GlossaryPlan {
    entries.map_or_default(|entries| GlossaryPlan {
        total: entries.len(),
        rows: terms::filter_indices(entries, query),
    })
}

/// Lists the rows that match `query`; nothing while the glossary is not built. A row that stays
/// keeps its element.
fn apply_glossary(ui: &MainWindow, query: &str) {
    let built = glossary::entries_if_built().zip(rows_if_built());
    let plan = glossary_plan(built.map(|(entries, _)| entries), query);
    let picked: Vec<GlossaryRow> = built.map_or_default(|(_, rows)| {
        plan.rows
            .iter()
            .filter_map(|&at| rows.get(at).cloned())
            .collect()
    });
    let model = ui.global::<HelpModel>();
    model.set_glossary_total(to_i32(plan.total));
    sync_rows(
        &model.get_glossary_rows(),
        picked,
        |row| row.term.clone(),
        |new| model.set_glossary_rows(new),
    );
}

/// The query the dialog filters by for `term`: the glossary's own spelling when it knows the
/// term under another name (`RI`, `tiers`), otherwise the trimmed term.
fn glossary_query(entries: Option<&[GlossaryEntry]>, term: &str) -> String {
    entries
        .and_then(|entries| terms::lookup_in(entries, term))
        .map_or_else(|| term.trim().to_owned(), |entry| entry.term.clone())
}

/// The query after the glossary was built: a box the cutter has not edited since the dialog
/// opened (`current` is still the trimmed `opened` term) gets the alias mapping the open
/// could not do yet; edited words are kept.
fn settled_glossary_query(
    entries: Option<&[GlossaryEntry]>,
    opened: &str,
    current: &str,
) -> String {
    if current == opened.trim() {
        glossary_query(entries, opened)
    } else {
        current.to_owned()
    }
}

/// The glossary was built: refills the dialog for the words now in its search box, mapping
/// an alias `opened` term once if the box was not edited.
fn refresh_glossary(ui: &MainWindow, opened: &str) {
    let model = ui.global::<HelpModel>();
    let current = model.get_glossary_query();
    let query = settled_glossary_query(glossary::entries_if_built(), opened, current.as_str());
    if query != current.as_str() {
        model.set_glossary_query(query.as_str().into());
    }
    apply_glossary(ui, &query);
}

/// The build ended. `opened` is the term the dialog was opened with.
/// A failure is told only while the dialog waits for the glossary.
fn glossary_settled(ui: &MainWindow, state: BuildState, opened: &str) {
    let model = ui.global::<HelpModel>();
    push_state(&model, state);
    match state {
        BuildState::Ready => refresh_glossary(ui, opened),
        BuildState::Failed if model.get_glossary_open() => {
            messages::tell_in(ui, GLOSSARY_UNAVAILABLE, MessageKind::Error);
        }
        BuildState::Unread | BuildState::Building | BuildState::Failed => {}
    }
}

/// Opens the glossary dialog on the main window, filtered to `term` (every term when it
/// is empty). A term the glossary knows under another name (`RI`, `tiers`) is replaced by
/// the glossary's own spelling, so the dialog lists that entry first.
fn open_glossary(ui: &MainWindow, term: &str) {
    let query = glossary_query(glossary::entries_if_built(), term);
    // The glossary is read on a worker at the first open; the dialog shows a loading line
    // until [`refresh_glossary`] fills it.
    apply_glossary(ui, &query);
    let model = ui.global::<HelpModel>();
    model.set_glossary_query(query.into());
    model.set_glossary_open(true);
    let state = warmup::request();
    push_state(&model, state);
    if state == BuildState::Failed {
        messages::tell_in(ui, GLOSSARY_UNAVAILABLE, MessageKind::Error);
    }
}

/// Wires the dialog to the main window and to the build of the manual.
pub(super) fn setup(ui: &MainWindow) {
    let model = ui.global::<HelpModel>();
    // The term the dialog was opened with, for the alias mapping once the glossary is built.
    let opened: Rc<RefCell<String>> = Rc::default();

    let weak = ui.as_weak();
    let asked = Rc::clone(&opened);
    warmup::subscribe(move |state| {
        if let Some(ui) = weak.upgrade() {
            let term = asked.borrow().clone();
            glossary_settled(&ui, state, &term);
        }
    });

    let weak = ui.as_weak();
    model.on_open_glossary(move |term| {
        if let Some(ui) = weak.upgrade() {
            *opened.borrow_mut() = term.to_string();
            open_glossary(&ui, term.as_str());
        }
    });

    let weak = ui.as_weak();
    model.on_glossary_search(move |query| {
        if let Some(ui) = weak.upgrade() {
            apply_glossary(&ui, query.as_str());
            // A tutorial step waits for the search box to hold words.
            if !query.trim().is_empty() {
                raise(&ui, events::GLOSSARY_SEARCHED);
            }
        }
    });
}

#[cfg(test)]
mod tests;
