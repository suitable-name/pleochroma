//! The printed proportions of the Design sheet: the commit of one typed figure and the store of
//! the figures.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma::geometry::stone_metrics::ExternalProportions;
use pleochroma_editor::{
    printed_proportions::{PrintedFigure, parse_printed_proportions_field},
    session::SessionEditError,
};
use slint::{ComponentHandle, SharedString};

use super::settle::BUSY_EDIT_TEXT;
use crate::{
    EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::editor::{state::EditorState, view::refresh_editor_panel_finish_only},
};

const UNKNOWN_FIGURE_TEXT: &str = "This proportion does not exist.";

/// Stores the figures as one undo step and refreshes the panel. `Ok(false)`: the design has
/// them already, nothing was touched.
fn store_printed(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    st: &mut EditorState,
    printed: Option<ExternalProportions>,
) -> Result<bool, SessionEditError> {
    let before = st.current_design_id();
    if st.session.set_printed_proportions(printed)?.is_none() {
        return Ok(false);
    }
    // The figures change no geometry and no optics, so finished results stay current.
    st.keep_results_current(&before);
    refresh_editor_panel_finish_only(ui, render_ctx, st);
    Ok(true)
}

/// The commit of one typed figure: "" or the sentence why not.
fn commit_figure(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    key: &str,
    text: &str,
) -> SharedString {
    if !crate::gui::editor::drain_queued_edits(ui) {
        return BUSY_EDIT_TEXT.into();
    }
    let Some(figure) = PrintedFigure::from_key(key) else {
        return UNKNOWN_FIGURE_TEXT.into();
    };
    let value = match parse_printed_proportions_field(figure.label(), text) {
        Ok(value) => value,
        Err(sentence) => return sentence.into(),
    };
    let Ok(mut st) = state.try_borrow_mut() else {
        return BUSY_EDIT_TEXT.into();
    };
    let printed = figure.with(st.session.printed_proportions(), value);
    match store_printed(ui, render_ctx, &mut st, printed) {
        Ok(_) => SharedString::default(),
        Err(error) => error.to_string().into(),
    }
}

/// The commit callback of one printed figure.
pub(in crate::gui::editor) fn setup_printed_proportions_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let state_commit = Rc::clone(state);
    let render_ctx_commit = Arc::clone(render_ctx);
    let ui_weak_commit = ui.as_weak();
    ui.global::<EditorModel>()
        .on_commit_printed_proportion(move |key: SharedString, text: SharedString| {
            ui_weak_commit
                .upgrade()
                .map_or_else(SharedString::default, |ui| {
                    commit_figure(&ui, &state_commit, &render_ctx_commit, &key, &text)
                })
        });
}

#[cfg(test)]
mod tests;
