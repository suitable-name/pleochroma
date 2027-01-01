//! The RI range field of the Design Settings sheet's MATERIAL section.
//!
//! The sheet's "RI range" row picks who states the range the cutting sheet prints:
//!
//! - Off: the design's own index, no range (the default when the file states none);
//! - From File: the range the file itself states (`.psdd` `[meta]`, or a `.gcs` `ri_min` /
//!   `ri_max` the importer carried in), offered only when it states one;
//! - Pleochroma estimate: the traced range as the worker knows it ([`super::admission_for`]),
//!   labelled as an estimate;
//! - Type: the user's own statement, printed plain, with an optional high end.
//!
//! The open design holds the choice (`Design::ri_range_choice`), so it is an ordinary undoable edit
//! ([`Edit::SetRiRangeChoice`]): Ctrl+Z reverts it and Ctrl+Y applies it again. The file keeps it
//! in the `[meta]` table (the three keys `ri_min`, `ri_max`, `ri_range_source`): opening a design
//! copies it into the design (`EditorState::replace_wholesale`) and every write copies it back
//! (`EditorState::file_extras_for_write`). The estimate is stored as the choice only, never as a
//! number: its number is traced when the sheet is written ([`super::export_wait`]). There is no
//! automatic prefill: the field is Off until a person picks another source.
//!
//! Setting the field is an edit that moves no geometry: a solve or an Optimize result that was
//! current stays current, as does the traced range (`EditorState::keep_results_current`), and no
//! re-solve runs (`resolve_after_edit` treats it like a design-details edit). The results and a
//! running solve are carried to the new generation by `view::refresh_after_range_change`. The
//! preview line under the row shows what the sheet's "RI range" row will print.
//!
//! [`setup`] registers every `RiFieldModel` callback. The sheet asks Rust to write the stored
//! choice back into the model (`refresh_requested`) when it opens and when another design is
//! underneath. Undo, Redo and a jump along the history call [`refresh`]
//! too, so an open sheet follows them.

use super::{Admission, DesignKey, Settled, WaitFor, admission_for, export_wait, when_settled};
use crate::{
    MainWindow, RiFieldModel, TypedDrafts,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            BUSY_EDIT_TEXT, auto_solve, state::EditorState, view::refresh_after_range_change,
        },
        window_local::window_local,
    },
};
use pleochroma_cut_core::{Design, Edit, native::RiRangeChoice};
use pleochroma_editor::{
    cut_sheet::{LINE_BREAK, ri_range_text},
    ri_range::{RiSource, RiStatement},
};
use slint::{ComponentHandle as _, SharedString};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
    sync::{Arc, Mutex},
};

/// `RiFieldModel.source_index` for Off.
const SOURCE_OFF: i32 = 0;
/// `RiFieldModel.source_index` for From File.
const SOURCE_FILE: i32 = 1;
/// `RiFieldModel.source_index` for the Pleochroma estimate.
const SOURCE_ESTIMATE: i32 = 2;
/// `RiFieldModel.source_index` for Type.
const SOURCE_TYPED: i32 = 3;

/// The lowest index a typed range may state (exclusive): a refractive index is above 1.
const LOWEST_TYPED_RI: f64 = 1.0;
/// The highest index a typed range may state: above every gem.
const HIGHEST_TYPED_RI: f64 = 4.0;

/// The range a file states, as `(low, high)`.
type StatedRange = (f64, Option<f64>);

window_local! {
    /// What the row keeps between two pushes.
    static FIELD: Field, holds: |_| false;
}

/// The state of the row that belongs to the window.
#[derive(Default)]
struct Field {
    /// The editor state, for the refresh that runs when the traced range lands. A weak handle:
    /// the window's own callbacks hold the strong ones.
    editor: Weak<RefCell<EditorState>>,
    /// Whether a refresh already waits for the traced range.
    waiting: bool,
}

/// What the preview says about the Pleochroma estimate.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Estimate {
    /// The worker has no result for the design yet.
    Computing,
    /// The design is not solved, so no range is traced.
    Unsolved,
    /// The trace found no range.
    NoRange,
    /// No range will come for the design: the trace failed or the design was replaced. A final
    /// state, so nothing waits for it.
    Unavailable,
    /// The traced range as the sheet would print it.
    Found(RiStatement),
}

/// Whether two stated ranges are the same numbers.
fn same_range(a: StatedRange, b: StatedRange) -> bool {
    let same_high = match (a.1, b.1) {
        (None, None) => true,
        (Some(x), Some(y)) => (x - y).abs() < 1e-9,
        _ => false,
    };
    (a.0 - b.0).abs() < 1e-9 && same_high
}

/// The segment shown as picked for the stored `choice`.
///
/// `current` is the segment shown now, or `None` when the model is written afresh (the sheet
/// opened, another design). While Type is shown it stays shown: its boxes are the user's to fill
/// even when nothing is stored yet, and a typed range equal to the file's stays Type.
fn source_for(choice: RiRangeChoice, file: Option<StatedRange>, current: Option<i32>) -> i32 {
    let typing = current == Some(SOURCE_TYPED);
    match choice {
        RiRangeChoice::Off if typing => SOURCE_TYPED,
        RiRangeChoice::Estimate => SOURCE_ESTIMATE,
        RiRangeChoice::Designer { low, high } => {
            if !typing && file.is_some_and(|stated| same_range(stated, (low, high))) {
                SOURCE_FILE
            } else {
                SOURCE_TYPED
            }
        }
        // Off, and any choice a newer format crate adds: no range is stated.
        _ => SOURCE_OFF,
    }
}

/// A number with at most four decimals and no trailing zeros (`1.63`, `2`).
fn number_text(value: f64) -> String {
    let text = format!("{value:.4}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The two typed boxes for the stored `choice`: the designer's range, else empty.
fn typed_texts(choice: RiRangeChoice) -> (String, String) {
    match choice {
        RiRangeChoice::Designer { low, high } => {
            (number_text(low), high.map_or_else(String::new, number_text))
        }
        // Off, Estimate and any newer choice: nothing is typed.
        _ => (String::new(), String::new()),
    }
}

/// One typed index: a number between [`LOWEST_TYPED_RI`] and [`HIGHEST_TYPED_RI`]. A comma works as
/// the decimal mark.
fn parse_index(what: &str, text: &str) -> Result<f64, String> {
    text.replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite() && *value > LOWEST_TYPED_RI && *value <= HIGHEST_TYPED_RI)
        .ok_or_else(|| {
            format!(
                "{what} must be a number above {LOWEST_TYPED_RI:.2} and at most \
                 {HIGHEST_TYPED_RI:.2}, such as 1.63."
            )
        })
}

/// What the two typed boxes state.
///
/// Both empty is [`RiRangeChoice::Off`] (Type is picked, nothing typed yet). The high end is
/// optional; one below the low end is refused.
fn parse_typed(low: &str, high: &str) -> Result<RiRangeChoice, String> {
    let low = typed_end("Lowest RI", low)?;
    let high = typed_end("Highest RI", high)?;
    range_of(low, high)
}

/// One typed box: `None` when it is empty.
fn typed_end(what: &str, text: &str) -> Result<Option<f64>, String> {
    let text = text.trim();
    if text.is_empty() {
        Ok(None)
    } else {
        parse_index(what, text).map(Some)
    }
}

/// The choice two ends state: none is Off, a high end alone or below the low one is refused.
fn range_of(low: Option<f64>, high: Option<f64>) -> Result<RiRangeChoice, String> {
    let Some(low) = low else {
        return if high.is_none() {
            Ok(RiRangeChoice::Off)
        } else {
            Err("Type the lowest RI too, or clear the highest.".to_string())
        };
    };
    if high.is_some_and(|high| high < low) {
        return Err("The highest RI cannot be below the lowest.".to_string());
    }
    Ok(RiRangeChoice::Designer { low, high })
}

/// One of the two ends of the typed range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Low,
    High,
}

impl End {
    /// "ri-high" is the high end, every other id the low one.
    fn of_draft(id: &str) -> Self {
        if id == "ri-high" { Self::High } else { Self::Low }
    }
}

/// The range when `text` was typed for `end`. `other` is the text typed for the other end, `None`
/// when that box shows what the design has; then the design's own number is taken, not its
/// shortened text.
fn choice_of_typed(
    end: End,
    text: &str,
    other: Option<&str>,
    stored: RiRangeChoice,
) -> Result<RiRangeChoice, String> {
    let (stored_low, stored_high) = match stored {
        RiRangeChoice::Designer { low, high } => (Some(low), high),
        _ => (None, None),
    };
    let (low_text, high_text) = match end {
        End::Low => (Some(text), other),
        End::High => (other, Some(text)),
    };
    let low = match low_text {
        Some(text) => typed_end("Lowest RI", text)?,
        None => stored_low,
    };
    let high = match high_text {
        Some(text) => typed_end("Highest RI", text)?,
        None => stored_high,
    };
    range_of(low, high)
}

/// What picking segment `index` stores, given what the file states and what is typed.
fn choice_for_source(
    index: i32,
    file: Option<StatedRange>,
    typed: (&str, &str),
) -> Result<RiRangeChoice, String> {
    match index {
        SOURCE_OFF => Ok(RiRangeChoice::Off),
        SOURCE_FILE => file
            .map(|(low, high)| RiRangeChoice::Designer { low, high })
            .ok_or_else(|| "This design's file states no RI range.".to_string()),
        SOURCE_ESTIMATE => Ok(RiRangeChoice::Estimate),
        SOURCE_TYPED => parse_typed(typed.0, typed.1),
        other => Err(format!("RI range source {other} does not exist.")),
    }
}

/// The preview line: the cutting sheet's "RI range" row of `design` on one line, or what the
/// Pleochroma estimate waits for. `n_d` is the design's effective refractive index.
fn preview_text(design: &Design, n_d: f64, estimate: Estimate) -> String {
    let statement = match design.ri_range_choice {
        RiRangeChoice::Designer { low, high } => Some(RiStatement {
            low,
            high,
            source: RiSource::Designer,
        }),
        RiRangeChoice::Estimate => match estimate {
            Estimate::Found(statement) => Some(statement),
            Estimate::Computing => return "Pleochroma estimate (computing...)".to_string(),
            Estimate::Unsolved => {
                return "Pleochroma estimate (shown once the design is solved)".to_string();
            }
            Estimate::NoRange => return "Pleochroma estimate (no range found)".to_string(),
            Estimate::Unavailable => return "Pleochroma estimate (unavailable)".to_string(),
        },
        // Off, and any choice a newer format crate adds: no range is stated.
        _ => None,
    };
    ri_range_text(design, n_d, statement).replace(LINE_BREAK, " ")
}

/// One undo step. `false` when the design already holds the choice or the edit is refused.
///
/// The edit moves the generation, so the design reads as unsaved and the autosave sees it. A
/// Deep Solve verdict or Optimize result that was current stays current
/// ([`EditorState::keep_results_current`]): the range changes no geometry.
fn apply_choice(st: &mut EditorState, choice: RiRangeChoice) -> bool {
    if st.design.ri_range_choice == choice {
        return false;
    }
    let before = st.current_design_id();
    let applied = st
        .session
        .apply(Edit::SetRiRangeChoice { choice })
        .is_ok();
    if applied {
        st.keep_results_current(&before);
    }
    applied
}

/// Writes the choice of `st` afresh into the model: the picked segment, the typed boxes, no error.
///
/// What Undo, Redo and a jump along the history call once the design has changed, so an open
/// Design Settings sheet shows the choice the design holds now.
pub(in crate::gui::editor) fn refresh(ui: &MainWindow, st: &EditorState) {
    push(ui, st, true);
}

/// What the worker has for the design now: an ended admission (design cleared or replaced)
/// is final, never "computing".
fn estimate_now(key: &DesignKey) -> Estimate {
    estimate_of(&admission_for(key))
}

/// The estimate an admission stands for.
fn estimate_of(admission: &Admission) -> Estimate {
    match admission {
        Admission::Ready(range) => range.statement().map_or(Estimate::NoRange, Estimate::Found),
        Admission::Wait(WaitFor::Trace) => Estimate::Computing,
        Admission::Wait(WaitFor::Solve) => Estimate::Unsolved,
        Admission::Ended => Estimate::Unavailable,
    }
}

/// The estimate a waiter's answer stands for: a landed range, or the final state of an ended wait.
fn estimate_after(settled: &Settled) -> Estimate {
    match settled {
        Settled::Ready(range) => range.statement().map_or(Estimate::NoRange, Estimate::Found),
        Settled::Ended(_) => Estimate::Unavailable,
    }
}

/// Whether the preview of `choice` shows `estimate` and must register a waiter for it: only a
/// computing estimate waits for an answer.
fn needs_waiter(choice: RiRangeChoice, estimate: Estimate) -> bool {
    choice == RiRangeChoice::Estimate && estimate == Estimate::Computing
}

/// Writes the stored choice of `st` into the model.
///
/// `reset` writes everything afresh: the picked segment, the typed boxes, no error. Without it the
/// segment on show stays (Type with empty boxes), and the boxes and the error are the user's.
fn push(ui: &MainWindow, st: &EditorState, reset: bool) {
    push_with(ui, st, reset, None);
}

/// [`push`] with the answer of a waiter: `answered` is the design the waiter asked about and what it
/// was told. When that is still the open design, the preview shows that final answer and no new
/// waiter is registered (a failed trace stays "unavailable", it does not wait again).
fn push_with(
    ui: &MainWindow,
    st: &EditorState,
    reset: bool,
    answered: Option<(DesignKey, Estimate)>,
) {
    let model = ui.global::<RiFieldModel>();
    let choice = st.design.ri_range_choice;
    let file = st.file_extras.file_ri_range;
    let current = (!reset).then(|| model.get_source_index());
    model.set_source_index(source_for(choice, file, current));
    model.set_file_states_range(file.is_some());
    if reset {
        push_boxes(&model, choice);
    }
    // The handle the setup stored; without one there are no custom materials.
    let materials = auto_solve::render_ctx()
        .map_or_else(Default::default, |ctx| RenderContext::custom_catalog(&ctx));
    let n_d = st.design.effective_refractive_index_with(&materials);
    let key = DesignKey::of(st);
    let estimate = match answered {
        Some((asked, estimate)) if asked == key => estimate,
        _ => estimate_now(&key),
    };
    model.set_preview(preview_text(&st.design, n_d, estimate).into());
    if needs_waiter(choice, estimate) {
        refresh_when_traced(ui, key);
    }
}

/// Writes the stored range into the two typed boxes and takes the error away.
fn push_boxes(model: &RiFieldModel<'_>, choice: RiRangeChoice) {
    let (low, high) = typed_texts(choice);
    model.set_typed_low(low.into());
    model.set_typed_high(high.into());
    model.set_error(SharedString::new());
}

/// Refreshes the preview once the worker lands the range, so "(computing...)" turns into the
/// number while the sheet is open. One waiter at a time.
fn refresh_when_traced(ui: &MainWindow, key: DesignKey) {
    // The borrow ends here: `when_settled` may run the waiter before it returns.
    if FIELD.with_mut(|field| std::mem::replace(&mut field.waiting, true)) {
        return;
    }
    when_settled(ui, key.clone(), move |ui, settled| {
        let Some(state) = state_after_settled(&settled) else {
            return;
        };
        if let Ok(st) = state.try_borrow() {
            push_with(ui, &st, false, Some((key, estimate_after(&settled))));
        }
    });
}

/// The editor to refresh once the waiter is answered. Whatever the answer is, the one
/// waiter slot is free again. An ended wait (a failed trace, a replaced document) refreshes the
/// same way as a landed range: the preview then shows what the estimate is now, and no waiter
/// stays registered. `None` when the editor is gone.
fn state_after_settled(_settled: &Settled) -> Option<Rc<RefCell<EditorState>>> {
    FIELD.with_mut(|field| {
        field.waiting = false;
        field.editor.upgrade()
    })
}

/// The design the range worker holds changed, or the open design moved without a solve: rewrites
/// the preview of the stored estimate. Does nothing for another choice, and while the editor is
/// gone or borrowed.
pub(in crate::gui::editor) fn standing_changed(ui: &MainWindow) {
    let Some(state) = FIELD.with(|field| field.editor.upgrade()) else {
        return;
    };
    if let Ok(st) = state.try_borrow()
        && st.design.ri_range_choice == RiRangeChoice::Estimate
    {
        push(ui, &st, false);
    }
}

/// Answers a pick of segment `index`.
fn on_source_chosen(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    index: i32,
) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Ok(mut st) = state.try_borrow_mut() else {
        return;
    };
    let model = ui.global::<RiFieldModel>();
    // Switching to Type shows the range the design states now, to edit.
    if index == SOURCE_TYPED
        && model.get_typed_low().is_empty()
        && model.get_typed_high().is_empty()
    {
        let (low, high) = typed_texts(st.design.ri_range_choice);
        model.set_typed_low(low.into());
        model.set_typed_high(high.into());
    }
    let (low, high) = (model.get_typed_low(), model.get_typed_high());
    let typed = (low.as_str(), high.as_str());
    match choice_for_source(index, st.file_extras.file_ri_range, typed) {
        Ok(choice) => {
            model.set_error(SharedString::new());
            model.set_source_index(index);
            let before = st.current_generation();
            if apply_choice(&mut st, choice) {
                refresh_after_range_change(ui, render_ctx, &st, before);
            }
            push(ui, &st, false);
        }
        Err(message) => {
            model.set_error(message.into());
            if index == SOURCE_TYPED {
                model.set_source_index(index);
            }
        }
    }
}

/// The commit of the text typed for one end (the draft `id`): "" or the sentence why not. The
/// text typed for the other end goes with it.
fn commit_end(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    id: &str,
    text: &str,
) -> SharedString {
    if !crate::gui::editor::drain_queued_edits(ui) {
        return BUSY_EDIT_TEXT.into();
    }
    let Ok(mut st) = state.try_borrow_mut() else {
        return BUSY_EDIT_TEXT.into();
    };
    let end = End::of_draft(id);
    let model = ui.global::<RiFieldModel>();
    let (other_id, saved) = match end {
        End::Low => ("ri-high", model.get_typed_high()),
        End::High => ("ri-low", model.get_typed_low()),
    };
    let shown = ui
        .global::<TypedDrafts>()
        .invoke_text(other_id.into(), saved.clone(), 0);
    let other = (shown != saved).then_some(shown.as_str());
    let choice = match choice_of_typed(end, text, other, st.design.ri_range_choice) {
        Ok(choice) => choice,
        Err(sentence) => return sentence.into(),
    };
    let before = st.current_generation();
    if apply_choice(&mut st, choice) {
        refresh_after_range_change(ui, render_ctx, &st, before);
    }
    push(ui, &st, false);
    push_boxes(&model, st.design.ri_range_choice);
    SharedString::default()
}

/// Registers every `RiFieldModel` callback against the editor `state`.
///
/// Called once from the editor's own set-up, which owns the state. The contract's common
/// `setup(ui, db, render_ctx, settings_store)` form cannot reach it.
pub(in crate::gui::editor) fn setup(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    FIELD.with_mut(|field| field.editor = Rc::downgrade(state));
    let model = ui.global::<RiFieldModel>();

    let (ui_weak, state_chosen, ctx_chosen) =
        (ui.as_weak(), Rc::clone(state), Arc::clone(render_ctx));
    model.on_source_chosen(move |index| {
        if let Some(ui) = ui_weak.upgrade() {
            on_source_chosen(&ui, &state_chosen, &ctx_chosen, index);
        }
    });

    let (ui_weak, state_typed, ctx_typed) =
        (ui.as_weak(), Rc::clone(state), Arc::clone(render_ctx));
    model.on_commit_ri_end(move |id, text| {
        ui_weak.upgrade().map_or_else(SharedString::default, |ui| {
            commit_end(&ui, &state_typed, &ctx_typed, &id, &text)
        })
    });

    let (ui_weak, state_refresh) = (ui.as_weak(), Rc::clone(state));
    model.on_refresh_requested(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        if let Ok(st) = state_refresh.try_borrow() {
            push(&ui, &st, true);
        }
    });

    let ui_weak = ui.as_weak();
    model.on_cancel_export_wait(move || {
        if let Some(ui) = ui_weak.upgrade() {
            export_wait::cancel(&ui);
        }
    });

    let ui_weak = ui.as_weak();
    model.on_skip_export_wait(move || {
        if let Some(ui) = ui_weak.upgrade() {
            export_wait::skip(&ui);
        }
    });
}

#[cfg(test)]
mod settled_tests;

#[cfg(test)]
mod tests;
