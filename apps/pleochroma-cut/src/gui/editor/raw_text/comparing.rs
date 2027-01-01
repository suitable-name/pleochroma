//! The comparison of the text in the box with another text: reading the other design off
//! the window thread, writing its text, showing the line diff, and ending every comparison
//! that is no longer wanted.

use crate::gui::messages::MessageKind;
use super::{Deps, live_deps};
use crate::{
    MainWindow, RawTextDiffRow, RawTextModel,
    gui::{
        editor::{callbacks::snapshot_for_compare, native_io, state::EditorState},
        show_toast,
        thread_start::{refusal_sentence, start_thread},
        tutorial_events::raise,
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    guide::solving_events::RAW_TEXT_DIFF_SHOWN,
    raw_text::{
        diff_lines,
        follow::{CompareAnswer, compare_answer},
        generate_text,
        view::{
            CompareSource, NO_BASELINE_TEXT, NOT_SAVED_TEXT, ORIGINAL_ASC_LABEL,
            ORIGINAL_DESIGN_LABEL, OTHER_DESIGN_TEXT, RowView, SavedInput, SavedKind,
            baseline_label, cannot_read_file, compare_failure_view, compare_title, compare_view,
            saved_compare_input, saved_file_label, with_embedded_material,
        },
    },
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{path::Path, rc::Rc, sync::Arc};

/// `rows` as the comparison list.
pub(super) fn rows_model(rows: &[RowView]) -> ModelRc<RawTextDiffRow> {
    ModelRc::new(VecModel::from(
        rows.iter()
            .map(|row| RawTextDiffRow {
                kind: row.kind,
                old_line: row.old_line.as_str().into(),
                new_line: row.new_line.as_str().into(),
                text: row.text.as_str().into(),
            })
            .collect::<Vec<_>>(),
    ))
}

/// Whether the comparison asked for as `token` is still to be shown. One of a text of another
/// design is ended with a sentence.
fn still_wanted(ui: &MainWindow, deps: &Deps, token: u64) -> bool {
    let answer = {
        let dialog = deps.dialog.borrow();
        compare_answer(
            dialog.open && dialog.compare_token == token,
            dialog.design.as_ref(),
            &deps.watch.now(),
        )
    };
    match answer {
        CompareAnswer::Show => true,
        CompareAnswer::Drop => false,
        CompareAnswer::OtherDesign => {
            abandon_compare(ui, deps, OTHER_DESIGN_TEXT);
            false
        }
    }
}

/// Swaps the box for a comparison of the text in it with the saved file (`source` 0) or the
/// snapshot.
pub(super) fn compare(ui: &MainWindow, deps: &Rc<Deps>, source: i32) {
    let now = deps.watch.now();
    let (token, answer) = {
        let mut dialog = deps.dialog.borrow_mut();
        if !dialog.open || dialog.base.is_none() {
            return;
        }
        dialog.compare_token = dialog.compare_token.wrapping_add(1);
        let token = dialog.compare_token;
        let wanted = dialog.open && dialog.compare_token == token;
        (
            token,
            compare_answer(wanted, dialog.design.as_ref(), &now),
        )
    };
    if answer == CompareAnswer::OtherDesign {
        abandon_compare(ui, deps, OTHER_DESIGN_TEXT);
        return;
    }
    let model = ui.global::<RawTextModel>();
    model.set_compare_open(true);
    model.set_compare_busy(true);
    model.set_compare_title(SharedString::new());
    model.set_compare_summary(SharedString::new());
    model.set_diff_rows(ModelRc::default());
    match CompareSource::from_index(source) {
        CompareSource::SavedFile => compare_with_saved_file(ui, deps, token),
        CompareSource::Baseline => compare_with_snapshot(ui, deps, token),
    }
}

/// Back to the text: the comparison closes and the answer that is still being made is old.
pub(super) fn leave_compare(ui: &MainWindow, deps: &Deps) {
    {
        let mut dialog = deps.dialog.borrow_mut();
        dialog.compare_token = dialog.compare_token.wrapping_add(1);
    }
    let model = ui.global::<RawTextModel>();
    model.set_compare_open(false);
    model.set_compare_busy(false);
}

/// Gives up on a comparison, with a toast saying why.
pub(super) fn abandon_compare(ui: &MainWindow, deps: &Deps, message: &str) {
    leave_compare(ui, deps);
    show_toast(ui, message, MessageKind::Info);
}

/// The saved design file at `path`, read for the comparison.
pub(super) fn read_saved(path: &Path) -> Result<SavedInput, String> {
    let text = std::fs::read_to_string(path).map_err(cannot_read_file)?;
    saved_compare_input(SavedKind::Design, &text)
}

/// Takes the other side of a comparison: a text is shown, a design is solved first and then
/// written, and a reason is shown in the place of the lines.
pub(super) fn compare_input(
    ui: &MainWindow,
    deps: &Deps,
    token: u64,
    label: &str,
    input: Result<SavedInput, String>,
) {
    match input {
        Ok(SavedInput::Design { design, embedded }) => {
            continue_compare(ui, deps, token, label, Arc::from(design), embedded);
        }
        Ok(SavedInput::Text(text)) => finish_compare(ui, deps, token, label, Ok(text)),
        Err(reason) => finish_compare(ui, deps, token, label, Err(reason)),
    }
}

/// The saved design file the design was opened from, or for a bare `.asc` design its
/// original text.
fn compare_with_saved_file(ui: &MainWindow, deps: &Deps, token: u64) {
    let model = ui.global::<RawTextModel>();
    let path = deps
        .with_state(|state| state.native_path().map(Path::to_path_buf))
        .flatten();
    if let Some(path) = path {
        let name = path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let label = saved_file_label(&name);
        model.set_compare_title(compare_title(&label).into());
        let weak = ui.as_weak();
        let started = start_thread("text-compare-read", move || {
            let loaded = read_saved(&path);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                if let Some(deps) = live_deps() {
                    compare_input(&ui, &deps, token, &label, loaded);
                }
            });
        });
        if let Err(error) = started {
            let what = "The saved file could not be read";
            abandon_compare(ui, deps, &refusal_sentence(what, &error));
        }
        return;
    }
    if let Some(snapshot) = deps.with_state(EditorState::compare_snapshot).flatten() {
        let label = ORIGINAL_DESIGN_LABEL;
        model.set_compare_title(compare_title(label).into());
        continue_compare(ui, deps, token, label, snapshot, None);
        return;
    }
    let original = deps
        .with_state(|state| state.original_asc_text.clone())
        .flatten();
    let Some(original) = original else {
        abandon_compare(ui, deps, NOT_SAVED_TEXT);
        return;
    };
    let label = ORIGINAL_ASC_LABEL;
    model.set_compare_title(compare_title(label).into());
    let input = saved_compare_input(SavedKind::Asc, &original);
    compare_input(ui, deps, token, label, input);
}

/// The Baseline kept by Set as Baseline.
fn compare_with_snapshot(ui: &MainWindow, deps: &Rc<Deps>, token: u64) {
    let Some((design, name)) = snapshot_for_compare() else {
        abandon_compare(ui, deps, NO_BASELINE_TEXT);
        return;
    };
    let label = baseline_label(&name);
    ui.global::<RawTextModel>()
        .set_compare_title(compare_title(&label).into());
    continue_compare(ui, deps, token, &label, Arc::new(design), None);
}

/// Solves the other design and writes its text, with the material its file carries.
fn continue_compare(
    ui: &MainWindow,
    deps: &Deps,
    token: u64,
    label: &str,
    design: Arc<Design>,
    embedded: Option<Box<GemMaterial>>,
) {
    if !still_wanted(ui, deps, token) {
        return;
    }
    let label = label.to_owned();
    native_io::resolve_solved_then(ui, design, move |ui, design, result| {
        // The dialog may be gone by the time the solve lands.
        let Some(deps) = live_deps() else {
            return;
        };
        let mut custom = Arc::clone(&deps.dialog.borrow().custom);
        if let Some(embedded) = embedded {
            with_embedded_material(Arc::make_mut(&mut custom), *embedded);
        }
        let text = result.and_then(|solved| generate_text(&design, &solved, &custom));
        finish_compare(ui, &deps, token, &label, text);
    });
}

/// Shows the comparison of `other` (the text of what the box is compared with, or why there
/// is none) with the text in the box.
pub(super) fn finish_compare(
    ui: &MainWindow,
    deps: &Deps,
    token: u64,
    label: &str,
    other: Result<String, String>,
) {
    if !still_wanted(ui, deps, token) {
        return;
    }
    let compared = other.is_ok();
    let view = match other {
        Ok(other) => {
            let edited = deps.dialog.borrow().edited_text.clone();
            compare_view(label, &diff_lines(&other, &edited))
        }
        Err(reason) => compare_failure_view(label, &reason),
    };
    let model = ui.global::<RawTextModel>();
    model.set_compare_busy(false);
    model.set_compare_title(view.title.into());
    model.set_compare_summary(view.summary.into());
    model.set_diff_rows(rows_model(&view.rows));
    if compared {
        raise(ui, RAW_TEXT_DIFF_SHOWN);
    }
}
