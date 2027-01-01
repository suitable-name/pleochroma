//! The typed texts of the Design sheet: title, further header lines, footnotes and the index
//! wheel's offset. Each is committed on its own, as one undo step, and answers "" or the
//! sentence why not. A typed gear or symmetry order that the sheet drops is named in a message.

use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma_cut_core::{Design, Edit};
use pleochroma_editor::{
    files::{join_title, split_title},
    index_offset::index_offset_from_text,
};
use slint::{ComponentHandle, SharedString};

use super::{
    design_forms::{EditHandles, apply_and_refresh},
    settle::BUSY_EDIT_TEXT,
};
use crate::{
    DesignSheetModel, EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{state::EditorState, view::SolidLastSolved},
        messages::MessageKind,
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
    },
};

/// Which of the design's details a typed text belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DetailsPart {
    Title,
    Headers,
    Footnotes,
    IndexOffset,
}

/// The lines of `display`, or `stored` itself when `display` is its joined text: a stored line
/// break or blank line is not rewritten by an unchanged field.
fn edited_lines(stored: &[String], display: &str) -> Vec<String> {
    if stored.join("\n") == display {
        stored.to_vec()
    } else if display.is_empty() {
        Vec::new()
    } else {
        display.split('\n').map(str::to_owned).collect()
    }
}

/// The header lines for this title and these further lines.
fn edited_headers(stored: &[String], title: &str, extra: &str) -> Vec<String> {
    let (old_title, old_extra) = split_title(stored);
    let extra = edited_lines(&old_extra, extra);
    if title == old_title && extra == old_extra {
        return stored.to_vec();
    }
    join_title(title, extra)
}

/// The edit a typed text of `part` is. `None`: the design has it already. `Err`: the sentence
/// why not.
fn typed_details_edit(
    design: &Design,
    part: DetailsPart,
    text: &str,
) -> Result<Option<Edit>, String> {
    let meta = &design.meta;
    let (title, further) = split_title(&meta.headers);
    let mut headers = meta.headers.clone();
    let mut footnotes = meta.footnotes.clone();
    let mut teeth = meta.gear_index_offset;
    match part {
        DetailsPart::Title => headers = edited_headers(&meta.headers, text, &further.join("\n")),
        DetailsPart::Headers => headers = edited_headers(&meta.headers, &title, text),
        DetailsPart::Footnotes => footnotes = edited_lines(&meta.footnotes, text),
        DetailsPart::IndexOffset => teeth = index_offset_from_text(text)?,
    }
    Ok(design.details_edit(headers, footnotes, teeth))
}

/// The commit of one typed detail: "" or the sentence why not. It shows no message.
fn commit_details(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    handles: &EditHandles,
    part: DetailsPart,
    text: &str,
) -> SharedString {
    if !crate::gui::editor::drain_queued_edits(ui) {
        return BUSY_EDIT_TEXT.into();
    }
    let Ok(mut st) = state.try_borrow_mut() else {
        return BUSY_EDIT_TEXT.into();
    };
    let edit = match typed_details_edit(&st.design, part, text) {
        Ok(Some(edit)) => edit,
        Ok(None) => return SharedString::default(),
        Err(sentence) => return sentence.into(),
    };
    // A new offset is an input of the tiers cut to a size; the texts move nothing.
    let moved = if part == DetailsPart::IndexOffset {
        st.design.tiers_moved_by_size()
    } else {
        BTreeSet::new()
    };
    match apply_and_refresh(ui, handles, &mut st, edit, &moved) {
        Ok(()) => SharedString::default(),
        Err(sentence) => sentence.into(),
    }
}

/// What the message says about a typed gear tooth count and symmetry order ("" for none) that
/// the sheet drops when it closes. `None`: nothing was dropped.
fn dropped_sentence(teeth: &str, order: &str) -> Option<String> {
    let gear = (!teeth.is_empty()).then(|| {
        format!(
            "The typed gear ({teeth} teeth) was not applied. Use Change Gear... in the Design \
             sheet."
        )
    });
    let symmetry = (!order.is_empty()).then(|| {
        format!(
            "The typed symmetry ({order}-fold) was not applied. Use Apply Symmetry in the \
             Design sheet."
        )
    });
    let sentences: Vec<String> = [gear, symmetry].into_iter().flatten().collect();
    (!sentences.is_empty()).then(|| sentences.join(" "))
}

/// The four commit callbacks of the design's details, and the message for what the closing sheet
/// drops.
pub(in crate::gui::editor) fn setup_design_sheet_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let handles = EditHandles {
        render_ctx: Arc::clone(render_ctx),
        preview_state: Arc::clone(preview_state),
        solid_last_solved: Arc::clone(solid_last_solved),
    };
    let commit = |part: DetailsPart| {
        let (weak, state, handles) = (ui.as_weak(), Rc::clone(state), handles.clone());
        move |text: SharedString| -> SharedString {
            weak.upgrade().map_or_else(SharedString::default, |ui| {
                commit_details(&ui, &state, &handles, part, &text)
            })
        }
    };
    let weak = ui.as_weak();
    ui.global::<DesignSheetModel>()
        .on_proposals_dropped(move |teeth: SharedString, order: SharedString| {
            if let Some(ui) = weak.upgrade()
                && let Some(sentence) = dropped_sentence(&teeth, &order)
            {
                show_toast(&ui, &sentence, MessageKind::Info);
            }
        });
    let model = ui.global::<EditorModel>();
    model.on_commit_design_title(commit(DetailsPart::Title));
    model.on_commit_design_headers(commit(DetailsPart::Headers));
    model.on_commit_design_footnotes(commit(DetailsPart::Footnotes));
    model.on_commit_index_offset(commit(DetailsPart::IndexOffset));
}

#[cfg(test)]
mod tests;
